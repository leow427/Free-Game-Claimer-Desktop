//! `fgcd claim`: one run of upstream's background.ts in a process of its own, which exits when it is done, since
//! WebKit's helper processes only go away when the app quits.
//!
//! background.ts runs in a hidden page of FGCD's own (page/background.ts) and decides everything about the stores.
//! This side is the browser around it: it answers that page's calls to the extension API, opens the tabs it asks
//! for as windows, and carries the messages between it and the content scripts in them. Every click in a store page
//! is upstream's.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::http::{Request, Response, header};
use tauri::{AppHandle, RunEvent, Url, UriSchemeResponder, UserAttentionType, WebviewUrl, WebviewWindow, WindowEvent};

use crate::attempts::{self, Event, Log, Mode, Outcome, now_ms};
use crate::flow::{self, Pending};
use crate::notify;
use crate::pages::{self, Entry};
use crate::schedule::{self, ALARMS_KEY, Alarm};
use crate::signin;
use crate::storage::{Storage, write_private};
use crate::store_window::{self, Handle, PageEvent, SCHEME};
use crate::upstream::{UPSTREAM, epic_product_key, store_host};

const BACKGROUND_WINDOW: &str = "background";
const BACKGROUND_BUNDLE: &str = include_str!("../dist/background.js");
const BACKGROUND_PAGE: &str = "<!DOCTYPE html><meta charset=\"utf-8\"><title>FGCD</title><script src=\"/background.js\"></script>";
/// The page runs its own script and calls Rust, nothing else.
const BACKGROUND_POLICY: &str = "default-src 'none'; script-src 'self'; connect-src 'self'";

const POLL_INTERVAL: Duration = Duration::from_millis(250);
/// How long one evaluation in a page may take before the page is asked again.
const EVAL_TIMEOUT: Duration = Duration::from_secs(5);
/// A video in a hidden page can keep it from ever finishing, and upstream gives a page up after 60 s. Not much sooner:
/// upstream's script gives Epic's page only 15 s to show its button once it is told to claim.
const LOAD_TIMEOUT: Duration = Duration::from_secs(45);
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// The webview says nothing of a page that fails to load, so a request tab that takes this long is given up. Short,
/// so that upstream's retries, 60 s in all, get a fresh one.
const REQUEST_TAB_TIMEOUT: Duration = Duration::from_secs(10);
/// A little more than page/handle.ts gives a request, so the page's own answer comes first.
const CALL_TIMEOUT: Duration = Duration::from_secs(65);
/// Once the background has nothing left to do, claim tabs it does not wait for (all but Epic's) get this long; a
/// page shown to the user stays longer.
const TAB_LEFT_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const SHOWN_TAB_LEFT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Epic's sign-in page signs the user in within seconds when it does so by itself.
const RENEWAL_TIMEOUT: Duration = Duration::from_secs(60);
/// More than any honest run: an Epic tab takes at most 15 minutes and there are a few.
const RUN_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);

/// What a browser says when a page has no listener for a message; upstream then sends it again.
const NOBODY_LISTENS: &str = "Receiving end does not exist";

pub const LAST_RUN_KEY: &str = "fgcd:lastRun";
pub const BADGE_KEY: &str = "fgcd:badge";
const EPIC_LOGIN_KEY: &str = "local:epicLoggedIn";
/// When upstream last tried each Epic game, by its link.
const EPIC_ATTEMPTS_KEY: &str = "local:epicClaimAttempts";
/// When the last Epic checkout started, whatever started its run.
const LAST_EPIC_CHECKOUT_KEY: &str = "fgcd:lastEpicCheckout";
/// When upstream last tried each Steam game, by its link.
const STEAM_ATTEMPTS_KEY: &str = "local:steamClaimAttempts";
const STEAM: &str = "Steam";
const LAST_OPENED_KEY: &str = "local:lastOpened";
const CLAIMED: &str = "claimed";
const SIGNED_OUT: &str = "signed out";
const NOT_REACHED: &str = "not tried, its page did not load or answer";
/// The upstream version the stored values are from; none before the first run.
pub const INSTALLED_KEY: &str = "fgcd:upstreamVersion";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trigger {
    /// By the tray's schedule: no window is shown.
    Scheduled,
    /// The user asked for it, so a claim's window is shown.
    ClaimNow,
    DryRun,
}

#[derive(Debug, PartialEq)]
pub struct ClaimOptions {
    pub trigger: Trigger,
    /// The one product to claim ("p/<slug>"); none: every listed free game.
    pub product: Option<String>,
    /// What the main window's button would send upstream's background, in place of "claim".
    pub message: Option<Value>,
}

pub fn parse_args(args: &[String]) -> Result<ClaimOptions, String> {
    let mut options = ClaimOptions { trigger: Trigger::ClaimNow, product: None, message: None };
    match args {
        [only] if only == "--epic" => {
            options.message = Some(json!({ "target": "background", "action": "retryEpicClaim" }));
            return Ok(options);
        }
        // Upstream claims it only if it is in that store's list.
        [listed, platform, link] if listed == "--listed" => {
            store_host(link).ok_or_else(|| format!("not a store's page: {link}"))?;
            let data = json!({ "platform": platform, "link": link });
            options.message = Some(json!({ "target": "background", "action": "claimListedGame", "data": data }));
            return Ok(options);
        }
        _ => {}
    }
    for arg in args {
        match arg.as_str() {
            "--dry-run" if options.trigger == Trigger::ClaimNow => options.trigger = Trigger::DryRun,
            "--scheduled" if options.trigger == Trigger::ClaimNow => options.trigger = Trigger::Scheduled,
            address if options.product.is_none() && !address.starts_with('-') => {
                let product = epic_product_key(address).ok_or_else(|| format!("not an Epic Games Store product page: {address}"))?;
                options.product = Some(product);
            }
            _ => return Err(format!("unexpected argument: {arg}")),
        }
    }
    if options.trigger == Trigger::Scheduled && options.product.is_some() {
        return Err("--scheduled takes no address".into());
    }
    Ok(options)
}

pub fn pending_path(data_dir: &Path) -> PathBuf {
    data_dir.join("pending.json")
}

/// Missing or unreadable is empty: it is only a note of what to ask the user, rebuilt by the next runs.
pub fn read_pending(data_dir: &Path) -> Pending {
    std::fs::read_to_string(pending_path(data_dir)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

enum HostEvent {
    /// The background page called Rust.
    Call(Value, UriSchemeResponder),
    Page(u64, PageEvent),
    /// A page's reply to exchange number `.1`.
    Exchanged(u64, u64, String),
    /// What `execute` returned for call `n`.
    Executed(u64, String),
    WindowGone(String),
}

pub fn run(context: tauri::Context, options: ClaimOptions, data_dir: &Path, log: Log, mut storage: Storage) -> ! {
    if options.trigger == Trigger::DryRun {
        storage.keep_nothing();
    }
    let (events, received) = mpsc::channel();
    let calls = events.clone();
    let builder = tauri::Builder::default().register_asynchronous_uri_scheme_protocol(SCHEME, move |context, request, responder| {
        answer_own_page(context.webview_label(), &request, responder, &calls);
    });
    // Not raised over the app the user is in.
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(false);
    let data_dir = data_dir.to_path_buf();
    let window_events = events.clone();
    // Tauri would reload the page: the background would run twice, and a store page would have lost its claim.
    #[cfg(target_os = "macos")]
    let builder = {
        let events = events.clone();
        builder.on_web_content_process_terminate(move |webview| {
            let _ = events.send(HostEvent::WindowGone(webview.label().into()));
        })
    };
    let app = builder
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let address = Url::parse(&format!("{SCHEME}://localhost/")).expect("FGCD's own address is valid");
            let background = store_window::builder(app.handle(), BACKGROUND_WINDOW, WebviewUrl::CustomProtocol(address))
                .visible(false)
                .build()?;
            let pending = read_pending(&data_dir);
            let host = Host::new(app.handle().clone(), background, options, data_dir, log, storage, pending, events);
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.run(&received))).unwrap_or(1);
                handle.exit(code);
            });
            // The run's own limit needs its thread to be alive and the app to answer it.
            std::thread::spawn(|| {
                std::thread::sleep(RUN_TIMEOUT + Duration::from_secs(5 * 60));
                // `eprintln!` panics when nobody reads stderr any more.
                let _ = writeln!(std::io::stderr(), "fgcd: the run did not end by itself");
                std::process::exit(1);
            });
            Ok(())
        })
        .build(context)
        .expect("the app starts");
    let code = app.run_return(move |_, event| match event {
        RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } => {
            let _ = window_events.send(HostEvent::WindowGone(label));
        }
        // A run between two claims may have no store window open.
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        _ => {}
    });
    std::process::exit(code)
}

/// FGCD's own pages and calls, for the background's window alone: a store page that asks gets nothing.
fn answer_own_page(label: &str, request: &Request<Vec<u8>>, responder: UriSchemeResponder, calls: &Sender<HostEvent>) {
    let respond = |status: u16, content_type: &str, body: &str| {
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, content_type)
            .header(header::CONTENT_SECURITY_POLICY, BACKGROUND_POLICY)
            .body(body.as_bytes().to_vec())
            .expect("the response is valid")
    };
    if label != BACKGROUND_WINDOW {
        return responder.respond(respond(403, "text/plain", ""));
    }
    match request.uri().path() {
        "/" => responder.respond(respond(200, "text/html", BACKGROUND_PAGE)),
        "/background.js" => responder.respond(respond(200, "text/javascript", BACKGROUND_BUNDLE)),
        "/call" => match serde_json::from_slice(request.body()) {
            Ok(call) => {
                let _ = calls.send(HostEvent::Call(call, responder));
            }
            Err(_) => responder.respond(respond(400, "text/plain", "")),
        },
        _ => responder.respond(respond(404, "text/plain", "")),
    }
}

pub fn respond(responder: UriSchemeResponder, result: Result<Value, String>) {
    let body = match result {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": error }),
    };
    let response = Response::builder().header(header::CONTENT_TYPE, "application/json").body(body.to_string().into_bytes());
    responder.respond(response.expect("the response is valid"));
}

/// A claim tab's attempt, for the log and the run's summary.
struct Claim {
    store: String,
    title: String,
    /// Epic's product, "p/<slug>".
    key: Option<String>,
    ends_at: Option<u64>,
    path: String,
    /// The page took upstream's message to claim.
    is_told: bool,
    started_at: Option<String>,
    captcha: bool,
    captcha_passed: bool,
    is_confirmed: bool,
    is_owned: bool,
    needs_user: bool,
    report: Option<&'static str>,
}

struct Tab {
    window: WebviewWindow,
    url: Url,
    /// The address it was opened with, which names the claim: `url` follows the store's redirects.
    opened_url: Url,
    /// A page has come; wry drops an evaluation made before that.
    has_page: bool,
    is_loaded: bool,
    /// Upstream's script takes messages in it.
    is_listening: bool,
    loading_since: Instant,
    is_shown: bool,
    /// The host it makes the background's requests to; such a tab is no tab to upstream.
    fetches_for: Option<String>,
    /// Epic's sign-in page, opened to renew the sign-in; no tab to upstream either.
    is_renewal: bool,
    /// Loaded again after a renewal, and its new page is yet to be told to claim.
    reload: Option<Reload>,
    /// An `exchange` is out since then, with these items.
    asked_at: Option<Instant>,
    /// The number of the last exchange, so a reply that comes after its timeout is not taken for the next one's.
    asked: u64,
    /// The last exchange ended then; the next waits `POLL_INTERVAL`.
    exchanged_at: Option<Instant>,
    sent: Vec<Value>,
    queue: Vec<Value>,
    acks: Vec<(String, u64)>,
    seen: HashSet<(String, u64)>,
    claim: Option<Claim>,
}

impl Tab {
    fn is_upstreams(&self) -> bool {
        self.fetches_for.is_none() && !self.is_renewal
    }
}

struct Reload {
    /// The number of the message that tells the page to claim.
    n: u64,
    since: Instant,
}

/// A checked message from a store page to the background.
struct PageMessage {
    tab: u64,
    host: String,
    message: Value,
    sender: Value,
    answer_to: (u64, String, u64),
}

/// Epic's sign-in page is open in `window` to sign the user in by itself (docs/renew-epic-sign-in.md).
struct Renewal {
    window: u64,
    since: Instant,
    /// The claim tab's "signed out", kept back until this has failed.
    kept: PageMessage,
}

/// A call of the background's that a page has yet to answer.
struct OpenCall {
    tab: u64,
    responder: UriSchemeResponder,
    deadline: Instant,
}

struct Host {
    app: AppHandle,
    background: WebviewWindow,
    trigger: Trigger,
    product: Option<String>,
    message: Option<Value>,
    data_dir: PathBuf,
    log: Log,
    storage: Storage,
    pending: Pending,
    events: Sender<HostEvent>,
    handle: Handle,
    tabs: HashMap<u64, Tab>,
    open_calls: HashMap<u64, OpenCall>,
    /// Messages handed to the background: the tab and entry each answer goes to.
    open_messages: HashMap<u64, (u64, String, u64)>,
    renewal: Option<Renewal>,
    /// Once per run.
    is_renewal_tried: bool,
    registered: Vec<Value>,
    fired: Vec<Alarm>,
    /// Upstream's time of the last run it counts, as it was before this one.
    last_opened: Value,
    last_number: u64,
    is_started: bool,
    /// Messages and storage changes.
    sent_to_background: u64,
    idle_since: Option<Instant>,
    /// Claim tabs that ended: title and how.
    results: Vec<(String, &'static str)>,
    failure: Option<String>,
}

impl Host {
    #[allow(clippy::too_many_arguments)]
    fn new(
        app: AppHandle,
        background: WebviewWindow,
        options: ClaimOptions,
        data_dir: PathBuf,
        log: Log,
        storage: Storage,
        pending: Pending,
        events: Sender<HostEvent>,
    ) -> Host {
        let last_opened = storage.get(LAST_OPENED_KEY).clone();
        Host {
            app,
            background,
            trigger: options.trigger,
            product: options.product,
            message: options.message,
            data_dir,
            log,
            storage,
            pending,
            last_opened,
            events,
            handle: Handle::new(),
            tabs: HashMap::new(),
            open_calls: HashMap::new(),
            open_messages: HashMap::new(),
            renewal: None,
            is_renewal_tried: false,
            registered: Vec::new(),
            fired: Vec::new(),
            last_number: 0,
            is_started: false,
            sent_to_background: 0,
            idle_since: None,
            results: Vec::new(),
            failure: None,
        }
    }

    fn run(mut self, received: &Receiver<HostEvent>) -> i32 {
        let trigger = match self.trigger {
            Trigger::Scheduled => "scheduled",
            Trigger::ClaimNow => "claim now",
            Trigger::DryRun => "dry run",
        };
        self.log.record(&Event::ClaimRunStarted { trigger, product: self.product.clone() });
        for title in self.pending.expire(now_ms()) {
            self.log.record(&Event::GiveawayMissed { title });
        }
        self.save_pending();

        let started = Instant::now();
        loop {
            match received.recv_timeout(POLL_INTERVAL) {
                Ok(event) => {
                    self.handle_event(event);
                    while let Ok(event) = received.try_recv() {
                        self.handle_event(event);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.announce_changes();
            self.expire_calls();
            self.close_stuck_request_tabs();
            self.expire_renewal();
            self.exchange_with_pages();
            if !self.is_started && started.elapsed() >= START_TIMEOUT {
                self.failure = Some("upstream's background did not start".into());
            }
            if started.elapsed() >= RUN_TIMEOUT {
                self.failure = Some("the run's time limit was reached".into());
            }
            if self.failure.is_some() || self.is_over() {
                break;
            }
        }
        self.finish()
    }

    fn is_over(&mut self) -> bool {
        let Some(idle_since) = self.idle_since else {
            return false;
        };
        // `fgcd claim <address>`: the list is read, so upstream can be asked for that one game.
        if let Some(product) = self.product.take() {
            return !self.claim_listed(&product);
        }
        let shown = self.tabs.values().any(|tab| tab.is_shown);
        let has_tabs = self.tabs.values().any(Tab::is_upstreams);
        let limit = if shown { SHOWN_TAB_LEFT_TIMEOUT } else { TAB_LEFT_TIMEOUT };
        !has_tabs || idle_since.elapsed() >= limit
    }

    fn claim_listed(&mut self, product: &str) -> bool {
        let games = self.storage.get("local:epicGames").as_array().cloned().unwrap_or_default();
        let link = games.iter().filter_map(|game| game["link"].as_str()).find(|link| epic_product_key(link).as_deref() == Some(product));
        let Some(link) = link else {
            self.failure = Some(format!("{product} is not in Epic's list of free games"));
            return false;
        };
        let data = json!({ "platform": attempts::EPIC, "link": link });
        self.send_to_background(&json!({ "target": "background", "action": "claimListedGame", "data": data }), &json!({}), None);
        true
    }

    fn finish(mut self) -> i32 {
        let open: Vec<u64> = self.tabs.keys().copied().collect();
        open.into_iter().for_each(|id| self.close_tab(id));
        // The first run counts for upstream's interval even when the user started it, as one its alarms start does.
        let is_counted = *self.storage.get(LAST_OPENED_KEY) != self.last_opened;
        let fired = std::mem::take(&mut self.fired);
        self.update_alarms(|storage| {
            let alarms = schedule::alarms(storage.get(ALARMS_KEY));
            let fired = if is_counted { alarms.clone() } else { fired };
            json!(schedule::after_run(alarms, &fired, schedule::is_on_the_hour(storage), now_ms()))
        });
        let summary = match &self.failure {
            Some(failure) => format!("{}; {failure}", summarize(&self.results)),
            None => summarize(&self.results),
        };
        // A scheduled run mostly finds nothing to claim, which would soon hide what the last one claimed.
        let is_empty = self.results.is_empty() && self.failure.is_none();
        if !is_empty || self.trigger != Trigger::Scheduled || self.storage.get(LAST_RUN_KEY)["claimed"] != true {
            let has_claimed = self.failure.is_none() && self.results.iter().any(|(_, result)| *result == CLAIMED);
            self.store(LAST_RUN_KEY, json!({ "at": now_ms(), "summary": summary, "claimed": has_claimed }));
        }
        self.log.record(&Event::ClaimRunEnded { summary: summary.clone() });
        let mode = if self.trigger == Trigger::DryRun { " --dry-run (nothing ordered)" } else { "" };
        // Not `println!`, which panics when nobody reads stdout any more.
        let _ = writeln!(std::io::stdout(), "fgcd claim{mode}: {summary}");
        i32::from(self.failure.is_some())
    }

    fn handle_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::Call(call, responder) => self.handle_call(&call, responder),
            HostEvent::Page(id, event) => self.handle_page_event(id, event),
            HostEvent::Exchanged(id, number, raw) => self.handle_reply(id, number, &raw),
            HostEvent::Executed(n, raw) => self.handle_executed(n, &raw),
            HostEvent::WindowGone(label) => {
                if label == BACKGROUND_WINDOW {
                    self.failure.get_or_insert("upstream's background page is gone".into());
                }
                // Closed by the user, its page crashed, or `close_tab` closed it a moment ago and now finds nothing.
                if let Some(id) = label.strip_prefix("tab-").and_then(|id| id.parse().ok()) {
                    self.close_tab(id);
                }
            }
        }
    }

    // The background's calls (page/background-browser.ts, page/host.ts)

    fn handle_call(&mut self, call: &Value, responder: UriSchemeResponder) {
        match call["op"].as_str() {
            Some("fetch") => self.start_fetch(call, responder),
            Some("execute") => self.start_execute(call, responder),
            Some("tabMessage") => self.start_message(call, responder),
            _ => {
                let result = self.answer_call(call);
                respond(responder, result);
            }
        }
    }

    fn answer_call(&mut self, call: &Value) -> Result<Value, String> {
        let text = |name: &str| call[name].as_str().ok_or(format!("no {name}"));
        match text("op")? {
            "start" => Ok(self.start()),
            "idle" => {
                // Said before it got the last thing it was sent: it will say so again.
                if call["received"].as_u64() == Some(self.sent_to_background) {
                    self.idle_since = Some(Instant::now());
                }
                Ok(Value::Null)
            }
            "failed" => {
                self.failure = Some(format!("upstream's background failed: {}", text("reason")?));
                Ok(Value::Null)
            }
            "reply" => {
                self.reply_to_page(call);
                Ok(Value::Null)
            }
            // `fgcd claim <address>`: the run before it only lists.
            "storageGet" if call["key"] == "local:listOnly" && self.product.is_some() => Ok(json!(true)),
            "storageGet" => Ok(self.storage.get(extension_key(text("key")?)?).clone()),
            "storageSet" => self.store_for_page(extension_key(text("key")?)?, call["value"].clone()),
            "badge" => {
                self.store(BADGE_KEY, json!(text("text")?));
                Ok(Value::Null)
            }
            "notify" => {
                notify::show(text("title")?, text("message")?);
                Ok(Value::Null)
            }
            "hasPermission" => Ok(json!(is_permitted(call))),
            "alarmCreate" => {
                let alarm: Alarm = serde_json::from_value(call["alarm"].clone()).map_err(|error| error.to_string())?;
                self.update_alarms(|storage| schedule::with_alarm(storage, alarm));
                Ok(Value::Null)
            }
            "alarmGet" => {
                let name = text("name")?;
                Ok(json!(schedule::alarms(self.storage.get(ALARMS_KEY)).into_iter().find(|alarm| alarm.name == name)))
            }
            "alarmClear" => {
                let name = text("name")?;
                self.update_alarms(|storage| schedule::without_alarm(storage, name));
                Ok(json!(true))
            }
            "registeredScripts" => Ok(json!(self.registered)),
            "registerScripts" => {
                for script in call["scripts"].as_array().into_iter().flatten() {
                    if !UPSTREAM.scripts.iter().any(|known| script["id"] == known.id.as_str()) {
                        return Err("unknown content script".into());
                    }
                    self.registered.push(script.clone());
                }
                Ok(Value::Null)
            }
            "unregisterScripts" => {
                let ids = call["ids"].as_array().cloned().unwrap_or_default();
                self.registered.retain(|script| !ids.contains(&script["id"]));
                Ok(Value::Null)
            }
            "tabCreate" => self.create_tab(text("url")?),
            "tabGet" => self.describe_tab(call),
            "tabQuery" => Ok(self.query_tabs(call)),
            "tabUpdate" => {
                if call["active"] == true {
                    self.show_tab(tab_id(call));
                }
                self.describe_tab(call)
            }
            "tabRemove" => {
                self.describe_tab(call)?;
                self.close_tab(tab_id(call));
                Ok(Value::Null)
            }
            // Upstream asks whether the user is in the browser before it selects a tab in a quiet run. FGCD shows
            // none there, so the answer is yes, which is also upstream's when it cannot tell.
            "lastFocusedWindow" => Ok(json!({ "focused": true })),
            "windowUpdate" => {
                let tab = self.tabs.get(&call["windowId"].as_u64().unwrap_or(0)).filter(|tab| tab.is_shown);
                if let Some(tab) = tab.filter(|_| call["drawAttention"] == true) {
                    let _ = tab.window.request_user_attention(Some(UserAttentionType::Informational));
                }
                Ok(Value::Null)
            }
            op => Err(format!("unknown call {op}")),
        }
    }

    fn start(&mut self) -> Value {
        self.is_started = true;
        // Upstream's default is once a day, on a new date. Its own rule that a game is tried again only a day later
        // (three hours when it ends soon) then often skips the next day's run, so FGCD looks more often.
        if self.storage.get("local:claimFrequency").is_null() {
            self.store("local:claimFrequency", json!(UPSTREAM.claim_frequency));
        }
        let installed = match self.storage.get(INSTALLED_KEY).as_str() {
            Some(version) if version == UPSTREAM.version => None,
            Some(version) => Some(json!({ "reason": "update", "previousVersion": version })),
            None => Some(json!({ "reason": "install" })),
        };
        self.store(INSTALLED_KEY, json!(UPSTREAM.version));

        let is_scheduled = self.trigger == Trigger::Scheduled;
        if is_scheduled {
            let now = now_ms();
            self.fired = schedule::alarms(self.storage.get(ALARMS_KEY)).into_iter().filter(|alarm| alarm.is_due(now)).collect();
        }
        // A dry run is Epic's alone: no other store's script has a mode that stops before the claim.
        let action = match (self.trigger, &self.product) {
            (Trigger::Scheduled, _) => None,
            (Trigger::ClaimNow, None) => Some("claim"),
            (Trigger::DryRun, _) | (_, Some(_)) => Some("retryEpicClaim"),
        };
        let message = self.message.take().or(action.map(|action| json!({ "target": "background", "action": action })));
        json!({ "installed": installed, "message": message, "alarms": self.fired, "startup": is_scheduled })
    }

    /// A value the background or a page wrote, announced to the background as a browser does.
    fn store_for_page(&mut self, key: &str, value: Value) -> Result<Value, String> {
        let old = self.storage.set(key, value.clone()).map_err(|error| error.to_string())?;
        if let Some(old) = old {
            self.announce(key, &old, &value);
        }
        Ok(Value::Null)
    }

    fn announce(&mut self, key: &str, old: &Value, new: &Value) {
        if let Some(name) = key.strip_prefix("local:") {
            let changes = json!({ name: { "oldValue": old, "newValue": new } });
            self.eval_in_background(&format!("__fgcd.storageChanged({changes})"));
        }
    }

    /// Settings the user changes in the main window during the run.
    fn announce_changes(&mut self) {
        // One that fails is tried again at the next turn.
        for change in self.storage.refresh().unwrap_or_default() {
            self.announce(&change.key, &change.old, &change.new);
        }
    }

    /// FGCD's own values.
    fn store(&mut self, key: &str, value: Value) {
        self.update(key, |_| value);
    }

    /// The main window sets them too.
    fn update_alarms(&mut self, change: impl FnOnce(&Storage) -> Value) {
        self.update(ALARMS_KEY, change);
    }

    fn update(&mut self, key: &str, change: impl FnOnce(&Storage) -> Value) {
        if let Err(error) = self.storage.update(key, change) {
            let _ = writeln!(std::io::stderr(), "fgcd: could not save {key}: {error}");
        }
    }

    fn save_pending(&self) {
        if self.trigger == Trigger::DryRun {
            return;
        }
        let text = serde_json::to_string_pretty(&self.pending).expect("the record serializes");
        if let Err(error) = write_private(&pending_path(&self.data_dir), &text) {
            let _ = writeln!(std::io::stderr(), "fgcd: could not save the pending games: {error}");
        }
    }

    fn eval_in_background(&mut self, script: &str) {
        self.idle_since = None;
        self.sent_to_background += 1;
        let _ = self.background.eval(script);
    }

    /// `answer_to`: the tab, page and entry that wait for the answer.
    fn send_to_background(&mut self, message: &Value, sender: &Value, answer_to: Option<(u64, String, u64)>) {
        let key = self.next_number();
        if let Some(answer_to) = answer_to {
            self.open_messages.insert(key, answer_to);
        }
        self.eval_in_background(&format!("__fgcd.receive({})", json!({ "key": key, "message": message, "sender": sender })));
    }

    fn reply_to_page(&mut self, call: &Value) {
        let Some((tab, page, id)) = call["key"].as_u64().and_then(|key| self.open_messages.remove(&key)) else {
            return;
        };
        let answer = match call["error"].as_str() {
            Some(error) => json!({ "page": page, "id": id, "error": error }),
            None => json!({ "page": page, "id": id, "value": call["value"] }),
        };
        self.answer_entry(tab, answer);
    }

    fn answer_entry(&mut self, tab: u64, answer: Value) {
        if let Some(tab) = self.tabs.get_mut(&tab) {
            tab.queue.push(json!({ "kind": "answer", "answer": answer }));
        }
    }

    fn next_number(&mut self) -> u64 {
        self.last_number += 1;
        self.last_number
    }

    // Tabs

    fn create_tab(&mut self, address: &str) -> Result<Value, String> {
        // Upstream also opens its own website, after an install.
        let host = store_host(address).ok_or("FGCD opens only the stores' pages")?;
        let key = epic_product_key(address);
        if let Some(key) = key.as_ref().filter(|_| self.trigger == Trigger::Scheduled)
            && !self.pending.may_try_quietly(key, now_ms())
        {
            self.log.record(&Event::LeftForUser { product: key.clone() });
            return Err("left for the user".into());
        }
        if let Some(key) = key.as_ref().filter(|_| self.trigger == Trigger::Scheduled) {
            let ends_at = Url::parse(address).ok().and_then(|url| end_of(find_game(&self.storage, &url)?));
            let last_checkout = self.storage.get(LAST_EPIC_CHECKOUT_KEY).as_u64();
            let claim_frequency = self.storage.get("local:claimFrequency").as_str().unwrap_or_default();
            if flow::is_held(last_checkout, ends_at, claim_frequency, now_ms()) {
                // Upstream noted the attempt just before it asked for the tab, and would wait a day to try again.
                let attempts =
                    without_attempts(self.storage.get(EPIC_ATTEMPTS_KEY), |link| epic_product_key(link).as_ref() == Some(key));
                self.store_for_page(EPIC_ATTEMPTS_KEY, attempts)?;
                self.log.record(&Event::HeldForNextRun { product: key.clone() });
                return Err("held for the next run".into());
            }
        }
        // Only Epic's checkout may need the user, and it is slowed while hidden.
        let is_shown = self.trigger != Trigger::Scheduled && key.is_some();
        let scripts: Vec<Value> = UPSTREAM
            .scripts
            .iter()
            .filter(|script| !script.is_runtime || self.registered.iter().any(|registered| registered["id"] == script.id.as_str()))
            .map(|script| script.registration())
            .collect();
        let id = self.open_window(address, &format!("Free Game Claimer Desktop: {host}"), is_shown, &scripts, None)?;
        // Before upstream's message, which a page that does not load never gets.
        if is_claim_page(&self.storage, &self.tabs[&id].opened_url) {
            let claim = self.new_claim(id);
            self.tabs.get_mut(&id).expect("the tab is open").claim = Some(claim);
        }
        self.describe_tab(&json!({ "tabId": id }))
    }

    fn open_window(
        &mut self,
        address: &str,
        title: &str,
        is_shown: bool,
        scripts: &[Value],
        fetches_for: Option<String>,
    ) -> Result<u64, String> {
        let url = Url::parse(address).map_err(|error| error.to_string())?;
        let id = self.next_number();
        let events = self.events.clone();
        let on_event = move |event| {
            let _ = events.send(HostEvent::Page(id, event));
        };
        let options = store_window::Options {
            label: &format!("tab-{id}"),
            title,
            url: url.clone(),
            is_visible: is_shown,
            is_dry_run: self.trigger == Trigger::DryRun,
            handle: &self.handle,
            scripts,
        };
        let window = store_window::open(&self.app, options, |_| false, on_event).map_err(|error| error.to_string())?;
        let tab = Tab {
            window,
            opened_url: url.clone(),
            url,
            has_page: false,
            is_loaded: false,
            is_listening: false,
            loading_since: Instant::now(),
            is_shown,
            fetches_for,
            is_renewal: false,
            reload: None,
            asked_at: None,
            asked: 0,
            exchanged_at: None,
            sent: Vec::new(),
            queue: Vec::new(),
            acks: Vec::new(),
            seen: HashSet::new(),
            claim: None,
        };
        self.tabs.insert(id, tab);
        Ok(id)
    }

    fn describe_tab(&self, call: &Value) -> Result<Value, String> {
        let id = tab_id(call);
        let tab = self.tabs.get(&id).filter(|tab| tab.is_upstreams()).ok_or("No tab with that id")?;
        Ok(describe(id, tab))
    }

    /// Each tab is a window of its own, with the same id.
    fn query_tabs(&self, query: &Value) -> Value {
        let url_start = query["url"].as_str().map(|pattern| pattern.trim_end_matches('*'));
        let found: Vec<Value> = self
            .tabs
            .iter()
            .filter(|(id, tab)| {
                tab.is_upstreams()
                    && url_start.is_none_or(|start| tab.url.as_str().starts_with(start))
                    && query["windowId"].as_u64().is_none_or(|window| window == **id)
                    && query["active"].as_bool().is_none_or(|active| active == tab.is_shown)
            })
            .map(|(id, tab)| describe(*id, tab))
            .collect();
        json!(found)
    }

    /// Shown, not raised over what the user is doing. Never in a scheduled run.
    fn show_tab(&mut self, id: u64) {
        if self.trigger == Trigger::Scheduled {
            return;
        }
        if let Some(tab) = self.tabs.get_mut(&id) {
            tab.is_shown = true;
            let _ = tab.window.unminimize();
            let _ = tab.window.show();
            let store = tab.claim.as_ref().map_or(String::new(), |claim| claim.store.clone());
            self.log.record(&Event::WindowShown { store });
        }
    }

    fn close_tab(&mut self, id: u64) {
        // First, while the claim tab is still there to note that it was signed out.
        if self.renewal.as_ref().is_some_and(|renewal| [renewal.window, renewal.kept.tab].contains(&id)) {
            self.end_renewal(None);
        }
        let Some(tab) = self.tabs.remove(&id) else {
            return;
        };
        let _ = tab.window.destroy();
        let calls: Vec<u64> = self.open_calls.iter().filter(|(_, call)| call.tab == id).map(|(n, _)| *n).collect();
        for n in calls {
            self.settle_call(n, Err("the tab was closed".into()));
        }
        if let Some(claim) = tab.claim {
            self.end_claim(claim, &tab.opened_url);
        }
    }

    fn end_claim(&mut self, claim: Claim, opened_url: &Url) {
        let is_dry_run = self.trigger == Trigger::DryRun;
        let is_signed_out = || {
            let store = UPSTREAM.stores.iter().find(|store| store.platform == claim.store);
            store.is_some_and(|store| *self.storage.get(&format!("local:{}", store.login_key)) == false)
        };
        let result = if claim.is_confirmed {
            CLAIMED
        } else if claim.is_owned {
            "already owned"
        } else if let Some(report) = claim.report {
            report
        } else if !claim.is_told {
            NOT_REACHED
        } else if is_signed_out() {
            SIGNED_OUT
        } else {
            "its page ended without a report"
        };
        if result == NOT_REACHED {
            self.log.record(&Event::PageNotReached { store: claim.store.clone(), path: claim.path.clone() });
        }
        // Upstream noted the attempts at all the run's games before it opened the first, and would wait a day to try them
        // again. Signed out, it opens no more of them, so all are forgotten, as it does itself for IndieGala. No loop:
        // runs are at least 15 minutes apart, and a scheduled one opens no Steam tab while the store is signed out.
        if claim.store == STEAM && [NOT_REACHED, SIGNED_OUT].contains(&result) {
            let is_untried = |link: &str| result == SIGNED_OUT || Url::parse(link).is_ok_and(|link| link == *opened_url);
            let attempts = without_attempts(self.storage.get(STEAM_ATTEMPTS_KEY), is_untried);
            if let Err(error) = self.store_for_page(STEAM_ATTEMPTS_KEY, attempts) {
                let _ = writeln!(std::io::stderr(), "fgcd: could not save {STEAM_ATTEMPTS_KEY}: {error}");
            }
        }
        if let Some(checkout_at) = claim.started_at {
            self.log.record(&Event::AttemptEnded {
                mode: Mode::Auto,
                dry_run: is_dry_run,
                store: claim.store,
                checkout_at,
                captcha: claim.captcha,
                captcha_passed: claim.captcha_passed,
                outcome: if claim.is_confirmed || claim.is_owned { Outcome::Claimed } else { Outcome::NotClaimed },
                claimed_by: None,
                report: (!claim.is_confirmed && !claim.is_owned).then(|| result.to_string()),
            });
        }
        if let Some(key) = claim.key {
            if claim.is_confirmed || claim.is_owned {
                self.pending.settle(&key);
            } else if claim.needs_user && !is_dry_run {
                let is_quiet = self.trigger == Trigger::Scheduled;
                self.pending.needs_user(&key, &claim.title, claim.ends_at, is_quiet, now_ms());
                self.log.record(&Event::NeedsUser { product: key, quiet: is_quiet });
            }
            self.save_pending();
        }
        self.results.push((claim.title, result));
    }

    // Renewing Epic's sign-in

    fn start_renewal(&mut self, kept: PageMessage) {
        self.is_renewal_tried = true;
        self.log.record(&Event::RenewalStarted { store: attempts::EPIC.into() });
        let store = UPSTREAM.stores.iter().find(|store| store.platform == attempts::EPIC).expect("Epic is a store");
        let url = signin::sign_in_url(store, &self.storage);
        let scripts: Vec<Value> =
            UPSTREAM.scripts.iter().filter(|script| script.platform == store.platform).map(|script| script.registration()).collect();
        match self.open_window(url.as_str(), "FGCD", false, &scripts, None) {
            Ok(window) => {
                self.tabs.get_mut(&window).expect("the tab is open").is_renewal = true;
                self.renewal = Some(Renewal { window, since: Instant::now(), kept });
            }
            Err(_) => {
                self.log.record(&Event::RenewalEnded { store: attempts::EPIC.into(), renewed: false });
                self.pass_on(kept);
            }
        }
    }

    /// `signed_in`: the tab whose page showed the user signed in, the claim tab when the user did it there by hand.
    fn end_renewal(&mut self, signed_in: Option<u64>) {
        // Taken before the window closes, which `close_tab` would take for a failure.
        let Some(Renewal { window, kept, .. }) = self.renewal.take() else {
            return;
        };
        // The log is to tell how often Epic does it alone.
        self.log.record(&Event::RenewalEnded { store: attempts::EPIC.into(), renewed: signed_in == Some(window) });
        self.close_tab(window);
        if signed_in.is_some() {
            self.reload_claim(kept.tab);
        } else {
            self.pass_on(kept);
        }
    }

    fn reload_claim(&mut self, id: u64) {
        // Not told yet, and nothing the page before it reported counts.
        let claim = self.new_claim(id);
        let n = self.next_number();
        let tab = self.tabs.get_mut(&id).expect("a renewal ends with its claim tab");
        tab.claim = Some(claim);
        tab.reload = Some(Reload { n, since: Instant::now() });
        // The old page is asked nothing more, and a reply it still owes is dropped.
        tab.has_page = false;
        tab.asked_at = None;
        let _ = tab.window.navigate(tab.opened_url.clone());
    }

    fn expire_renewal(&mut self) {
        if self.renewal.as_ref().is_some_and(|renewal| renewal.since.elapsed() >= RENEWAL_TIMEOUT) {
            self.end_renewal(None);
        }
        let is_late = |tab: &Tab| tab.reload.as_ref().is_some_and(|reload| reload.since.elapsed() >= CALL_TIMEOUT);
        let late: Vec<u64> = self.tabs.iter().filter(|(_, tab)| is_late(tab)).map(|(id, _)| *id).collect();
        late.into_iter().for_each(|id| self.close_tab(id));
    }

    // Calls a page has to answer

    fn open_call(&mut self, tab: u64, responder: UriSchemeResponder) -> u64 {
        let n = self.next_number();
        self.open_calls.insert(n, OpenCall { tab, responder, deadline: Instant::now() + CALL_TIMEOUT });
        n
    }

    fn settle_call(&mut self, n: u64, result: Result<Value, String>) {
        if let Some(call) = self.open_calls.remove(&n) {
            respond(call.responder, result);
        }
    }

    fn expire_calls(&mut self) {
        let now = Instant::now();
        let late: Vec<u64> = self.open_calls.iter().filter(|(_, call)| now >= call.deadline).map(|(n, _)| *n).collect();
        for n in late {
            // Gone when closing the tab of the one before settled it.
            let Some(id) = self.open_calls.get(&n).map(|call| call.tab) else {
                continue;
            };
            self.settle_call(n, Err("the page did not answer".into()));
            let Some(tab) = self.tabs.get_mut(&id) else {
                continue;
            };
            // A request tab's own time limit is shorter, so its answers no longer come through. A store page that has
            // not even taken a message by now hangs, and upstream would send it the same one up to 20 times.
            let is_untaken = tab.queue.iter().chain(&tab.sent).any(|item| item["n"] == n);
            if tab.fetches_for.is_some() || is_untaken {
                self.close_tab(id);
            }
        }
    }

    fn close_stuck_request_tabs(&mut self) {
        let is_stuck =
            |tab: &Tab| tab.fetches_for.is_some() && !tab.is_loaded && tab.loading_since.elapsed() >= REQUEST_TAB_TIMEOUT;
        let stuck: Vec<u64> = self.tabs.iter().filter(|(_, tab)| is_stuck(tab)).map(|(id, _)| *id).collect();
        stuck.into_iter().for_each(|id| self.close_tab(id));
    }

    /// The background's `fetch`: a hidden page of that very host makes the request, so it carries the store's
    /// cookies, is no cross-site request and can reach no other site.
    fn start_fetch(&mut self, call: &Value, responder: UriSchemeResponder) {
        let Some(host) = call["url"].as_str().and_then(store_host) else {
            return respond(responder, Err("not a store's address".into()));
        };
        let open = self.tabs.iter().find(|(_, tab)| tab.fetches_for.as_deref() == Some(&host)).map(|(id, _)| *id);
        // A page that is small on most sites, with no scripts of the store's. IndieGala answers it with a page of its
        // own, scripts included.
        let tab = match open {
            Some(id) => Ok(id),
            None => self.open_window(&format!("https://{host}/robots.txt"), "FGCD", false, &[], Some(host)),
        };
        match tab {
            Ok(id) => {
                let n = self.open_call(id, responder);
                let item = json!({ "kind": "fetch", "n": n, "url": call["url"], "init": call["init"] });
                self.tabs.get_mut(&id).expect("the tab is open").queue.push(item);
            }
            Err(error) => respond(responder, Err(error)),
        }
    }

    fn start_message(&mut self, call: &Value, responder: UriSchemeResponder) {
        let id = tab_id(call);
        if let Err(error) = self.describe_tab(call) {
            return respond(responder, Err(error));
        }
        if matches!(call["message"]["action"].as_str(), Some("claimGames")) {
            let claim = self.new_claim(id);
            let tab = self.tabs.get_mut(&id).expect("the tab is open");
            // Sent again when the page was not listening yet.
            tab.claim.get_or_insert(claim);
        }
        if !self.tabs[&id].has_page {
            return respond(responder, Err(NOBODY_LISTENS.into()));
        }
        let n = self.open_call(id, responder);
        let item = json!({ "kind": "message", "n": n, "message": call["message"] });
        self.tabs.get_mut(&id).expect("the tab is open").queue.push(item);
    }

    fn new_claim(&self, id: u64) -> Claim {
        let url = &self.tabs[&id].opened_url;
        let host = url.host_str().unwrap_or_default();
        let store = crate::upstream::scripts_on(host).next().map_or(host.to_string(), |script| script.platform.clone());
        let key = epic_product_key(url.as_str());
        let path = key.clone().unwrap_or_else(|| format!("{host}{}", url.path()));
        let game = find_game(&self.storage, url);
        let title = game.and_then(|game| game["title"].as_str()).unwrap_or(&path).to_string();
        let ends_at = game.and_then(end_of);
        Claim {
            store,
            title,
            key,
            ends_at,
            path,
            is_told: false,
            started_at: None,
            captcha: false,
            captcha_passed: false,
            is_confirmed: false,
            is_owned: false,
            needs_user: false,
            report: None,
        }
    }

    fn start_execute(&mut self, call: &Value, responder: UriSchemeResponder) {
        let id = tab_id(call);
        if let Err(error) = self.describe_tab(call) {
            return respond(responder, Err(error));
        }
        if let Some(source) = call["source"].as_str() {
            // As a browser without host permission: never on a page that has left the stores.
            if store_host(self.tabs[&id].url.as_str()).is_none() {
                return respond(responder, Err("Cannot access contents of the page".into()));
            }
            let n = self.open_call(id, responder);
            let events = self.events.clone();
            self.handle.execute(&self.tabs[&id].window, n, source, &call["args"], move |raw| {
                let _ = events.send(HostEvent::Executed(n, raw));
            });
            return;
        }
        for file in call["files"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let script = file.trim_start_matches("content-scripts/").trim_end_matches(".js");
            self.tabs.get_mut(&id).expect("the tab is open").queue.push(json!({ "kind": "run", "script": script }));
        }
        respond(responder, Ok(Value::Null));
    }

    fn handle_executed(&mut self, n: u64, raw: &str) {
        let outcome = serde_json::from_str::<(String, Option<String>)>(raw)
            .ok()
            .and_then(|(_, json)| serde_json::from_str::<Value>(&json?).ok());
        match outcome {
            // Its promise's result comes as an entry.
            Some(outcome) if outcome["pending"] == true => {}
            Some(outcome) if outcome["error"].is_string() => self.settle_call(n, Err(outcome["error"].to_string())),
            Some(outcome) => self.settle_call(n, Ok(outcome["value"].clone())),
            None => self.settle_call(n, Err("the page did not run it".into())),
        }
    }

    // Store pages

    fn exchange_with_pages(&mut self) {
        let ids: Vec<u64> = self.tabs.keys().copied().collect();
        for id in ids {
            let tab = self.tabs.get_mut(&id).expect("nothing here closes a tab");
            if !tab.has_page {
                continue;
            }
            if let Some(asked_at) = tab.asked_at {
                if asked_at.elapsed() < EVAL_TIMEOUT {
                    continue;
                }
                // The page is busy and may still take these. They keep their numbers, so it takes each only once.
                tab.asked_at = None;
                tab.exchanged_at = Some(Instant::now());
                tab.sent.append(&mut tab.queue);
                tab.queue = std::mem::take(&mut tab.sent);
            }
            if tab.exchanged_at.is_some_and(|at| at.elapsed() < POLL_INTERVAL) {
                continue;
            }
            // A request waits for the page of its host; one that landed elsewhere must not get it.
            let is_ready = match &tab.fetches_for {
                Some(host) => tab.is_loaded && store_host(tab.url.as_str()).as_ref() == Some(host),
                None => true,
            };
            // As upstream does it: once the page has loaded, and again until a page takes it.
            if let Some(Reload { n, .. }) = tab.reload
                && tab.is_listening
                && is_complete(tab.is_loaded, tab.is_listening, tab.loading_since.elapsed())
                && !tab.queue.iter().any(|item| item["n"] == n)
            {
                let message = json!({ "target": "content", "action": "claimGames" });
                tab.queue.push(json!({ "kind": "message", "n": n, "message": message }));
            }
            if is_ready {
                tab.sent = std::mem::take(&mut tab.queue);
            }
            tab.asked_at = Some(Instant::now());
            tab.asked += 1;
            let number = tab.asked;
            let events = self.events.clone();
            self.handle.exchange(&tab.window, &tab.acks, &tab.sent, move |event| {
                if let PageEvent::Exchanged(raw) = event {
                    let _ = events.send(HostEvent::Exchanged(id, number, raw));
                }
            });
        }
    }

    fn handle_page_event(&mut self, id: u64, event: PageEvent) {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        match event {
            PageEvent::Started(url) => {
                tab.url = url;
                tab.has_page = true;
                tab.is_loaded = false;
                tab.is_listening = false;
                tab.loading_since = Instant::now();
            }
            PageEvent::Loaded => {
                tab.is_loaded = true;
                // A request tab that landed on another site is of no use: the next request opens a fresh one.
                if tab.fetches_for.as_ref().is_some_and(|host| store_host(tab.url.as_str()).as_ref() != Some(host)) {
                    self.close_tab(id);
                }
            }
            // Comes only from `exchange`, as `HostEvent::Exchanged`.
            PageEvent::Exchanged(_) => {}
        }
    }

    fn handle_reply(&mut self, id: u64, number: u64, raw: &str) {
        let Some(tab) = self.tabs.get_mut(&id).filter(|tab| tab.asked_at.is_some() && tab.asked == number) else {
            return;
        };
        tab.asked_at = None;
        tab.exchanged_at = Some(Instant::now());
        let sent = std::mem::take(&mut tab.sent);
        let max_bytes = if tab.fetches_for.is_some() { pages::MAX_FETCH_BYTES } else { pages::MAX_STORE_BYTES };
        let exchange = pages::parse_exchange(raw, max_bytes);
        let reply = exchange.as_ref().and_then(|exchange| exchange.reply.as_ref());
        tab.is_listening = reply.is_some_and(|reply| reply.listening);
        self.handle_exchange(id, sent, exchange);
    }

    fn handle_exchange(&mut self, id: u64, sent: Vec<Value>, exchange: Option<pages::Exchange>) {
        let (url, reply) = match exchange {
            Some(pages::Exchange { url, reply: Some(reply) }) => (url, reply),
            _ => {
                // No handle: the page is not there yet. A message then has nobody to take it, as in a browser.
                for item in sent {
                    if item["kind"] == "message" {
                        self.settle_call(item["n"].as_u64().unwrap_or(0), Err(NOBODY_LISTENS.into()));
                    } else if let Some(tab) = self.tabs.get_mut(&id) {
                        tab.queue.push(item);
                    }
                }
                return;
            }
        };
        for item in sent.iter().filter(|item| item["kind"] == "message") {
            let n = item["n"].as_u64().unwrap_or(0);
            if reply.delivered.contains(&n) {
                self.settle_call(n, Ok(Value::Null));
                if item["message"]["action"] == "claimGames" {
                    self.note_claim_sent(id);
                }
            } else {
                self.settle_call(n, Err(NOBODY_LISTENS.into()));
            }
        }
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        // What was acknowledged is gone from the page's outbox, so what it still holds is to be acknowledged.
        tab.acks = reply.entries.iter().map(|entry| (entry.page.clone(), entry.id)).collect();
        let new: Vec<Entry> =
            reply.entries.into_iter().filter(|entry| tab.seen.insert((entry.page.clone(), entry.id))).collect();
        for entry in new {
            self.handle_entry(id, &url, entry);
        }
    }

    fn handle_entry(&mut self, id: u64, page: &Url, entry: Entry) {
        if entry.kind == "fetched" || entry.kind == "executed" {
            // Only a call made to this very tab can be answered by it.
            if self.open_calls.get(&entry.n).is_some_and(|call| call.tab == id) {
                self.settle_call(entry.n, entry.error.map_or(Ok(entry.value), Err));
            }
            return;
        }
        let Some(tab) = self.tabs.get(&id).filter(|tab| tab.fetches_for.is_none()) else {
            return;
        };
        let Some(host) = pages::entry_host(page, &entry.url) else {
            return self.refuse(id, &entry, "entry from a page of another site");
        };
        let answer = |value: Value| json!({ "page": entry.page, "id": entry.id, "value": value });
        let sign_in = reported_sign_in(&host, &entry);
        let is_in_renewal = self.renewal.as_ref().is_some_and(|renewal| [renewal.window, renewal.kept.tab].contains(&id));
        if is_in_renewal && sign_in == Some(true) {
            if let Err(error) = self.store_for_page(&entry.key, entry.value) {
                let _ = writeln!(std::io::stderr(), "fgcd: could not save {EPIC_LOGIN_KEY}: {error}");
            }
            return self.end_renewal(Some(id));
        }
        if tab.is_renewal {
            return match sign_in {
                // The page may still move on.
                Some(_) => self.answer_entry(id, answer(Value::Null)),
                None => self.refuse(id, &entry, "entry from the sign-in page that is not its sign-in state"),
            };
        }
        match entry.kind.as_str() {
            "message" => match pages::check_message(&host, &entry.message) {
                Ok(message) => {
                    let sender = json!({ "url": entry.url, "tab": describe(id, tab) });
                    let may_renew = message["action"] == "epicClaimSignedOut" && tab.claim.is_some() && !self.is_renewal_tried;
                    let message = PageMessage { tab: id, host, message, sender, answer_to: (id, entry.page, entry.id) };
                    if may_renew {
                        self.start_renewal(message);
                    } else {
                        self.pass_on(message);
                    }
                }
                Err(reason) => self.refuse(id, &entry, reason),
            },
            "storageGet" if pages::may_read(&host, &entry.key) => {
                let value = self.storage.get(&entry.key).clone();
                self.answer_entry(id, answer(value));
            }
            "storageSet" if pages::may_write(&host, &entry.key, &entry.value) => {
                let stored = self.store_for_page(&entry.key, entry.value.clone());
                self.answer_entry(id, match stored {
                    Ok(value) => answer(value),
                    Err(error) => json!({ "page": entry.page, "id": entry.id, "error": error }),
                });
            }
            _ => self.refuse(id, &entry, "storage key or request not on this store's list"),
        }
    }

    fn pass_on(&mut self, PageMessage { tab, host, message, sender, answer_to }: PageMessage) {
        self.send_to_background(&message, &sender, Some(answer_to));
        self.follow_claim(tab, &host, &message);
    }

    /// Logged, and answered with nothing so upstream's script does not wait for good.
    fn refuse(&mut self, id: u64, entry: &Entry, reason: &str) {
        self.log.record(&Event::Rejected { reason: reason.into() });
        self.answer_entry(id, json!({ "page": entry.page, "id": entry.id, "value": null }));
    }

    // The attempt log and the captcha flow, read from what the content scripts report

    fn note_claim_sent(&mut self, id: u64) {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        tab.reload = None;
        let Some(claim) = tab.claim.as_mut() else {
            return;
        };
        claim.is_told = true;
        if claim.store != attempts::EPIC {
            self.start_attempt(id);
        }
    }

    fn start_attempt(&mut self, id: u64) {
        let dry_run = self.trigger == Trigger::DryRun;
        if let Some(claim) = self.tabs.get_mut(&id).and_then(|tab| tab.claim.as_mut()).filter(|claim| claim.started_at.is_none()) {
            let now = now_ms();
            claim.started_at = Some(attempts::format_utc(now));
            let event = Event::CheckoutStarted { mode: Mode::Auto, dry_run, store: claim.store.clone(), path: claim.path.clone() };
            let is_epic = claim.store == attempts::EPIC;
            self.log.record(&event);
            if is_epic {
                self.store(LAST_EPIC_CHECKOUT_KEY, json!(now));
            }
        }
    }

    fn follow_claim(&mut self, id: u64, host: &str, message: &Value) {
        let action = message["action"].as_str().unwrap_or_default();
        // Upstream's own words only: anything else in these fields is the page's.
        let known = |list: &[String], value: &Value| list.iter().find(|known| value == known.as_str()).cloned();
        let problem = known(&UPSTREAM.health_problems, &message["data"]["problem"]);
        let detail_key = known(&UPSTREAM.health_detail_keys, &message["data"]["detailKey"]);
        let steps = checkout_steps(message["data"]["note"].as_str().unwrap_or_default());
        let claim = self.tabs.get_mut(&id).and_then(|tab| tab.claim.as_mut());
        self.log.record(&Event::Report {
            store: crate::upstream::scripts_on(host).next().map_or(String::new(), |script| script.platform.clone()),
            product: claim.as_ref().map(|claim| claim.path.clone()),
            action: action.into(),
            problem: problem.clone(),
            detail_key: detail_key.clone(),
            steps: steps.clone(),
        });
        let Some(claim) = claim else {
            return;
        };
        // The check passed, and the page behind it settled the claim.
        if action.starts_with("epicClaim") {
            claim.needs_user = false;
        }
        match action {
            "epicCheckoutStarted" => self.start_attempt(id),
            "claimConfirmed" => {
                claim.is_confirmed = true;
                claim.captcha_passed |= claim.captcha;
            }
            "epicClaimed" => claim.is_owned = true,
            // Settled, so a quiet run no longer waits for the user over it.
            "epicClaimUnavailable" => {
                claim.report = Some("not available in this region");
                if let Some(key) = claim.key.clone() {
                    self.pending.settle(&key);
                }
            }
            "epicClaimSignedOut" | "wheelSignedOut" => claim.report = Some(SIGNED_OUT),
            "epicClaimNoProductPage" => claim.report = Some("Epic showed no product page"),
            "epicClaimPageError" => claim.report = Some("Epic showed its content-unavailable page"),
            "epicClaimNotFree" => claim.report = Some("the checkout showed a price, so nothing was ordered"),
            "epicClaimPriced" => claim.report = Some("Epic sells it"),
            "steamClaimNoFreeOffer" => claim.report = Some("Steam shows no free offer"),
            "indieGalaClaimResult" => match message["data"]["outcome"].as_str() {
                Some("claimed" | "already-claimed") => claim.is_owned = true,
                Some("signed-out" | "unauthorized") => claim.report = Some(SIGNED_OUT),
                _ => claim.report = Some("IndieGala did not add it"),
            },
            "reportHealth" => {
                let Some(problem) = problem else {
                    return;
                };
                let needs_user = problem == "captcha" || problem == "action";
                if problem == "captcha" {
                    claim.captcha = true;
                }
                // A captcha that is gone may have expired; only what comes after it says that it was passed.
                let is_free_order = steps.iter().any(|step| step.starts_with(DRY_RUN_STOP));
                claim.captcha_passed = claim.captcha && is_free_order;
                claim.needs_user = needs_user;
                claim.report = Some(report_text(&problem, detail_key.as_deref(), is_free_order));
                let title = claim.title.clone();
                if needs_user && self.trigger == Trigger::Scheduled {
                    // Upstream waits 10 minutes, then closes the page.
                    if !may_pass_by_itself(&problem, detail_key.as_deref()) {
                        self.close_tab(id);
                    }
                } else if needs_user && let Some(tab) = self.tabs.get_mut(&id) {
                    tab.is_shown = true;
                    store_window::raise(&tab.window);
                    let what = if problem == "captcha" { "a captcha" } else { "a check" };
                    notify::show("FGCD needs you", &format!("{title}: the store shows {what}. Its window is in front."));
                }
            }
            _ => {}
        }
    }
}

/// Whether Epic shows the user as signed in, if the entry says that: all a page in the renewal's window may say.
fn reported_sign_in(host: &str, entry: &Entry) -> Option<bool> {
    let is_report = entry.kind == "storageSet" && entry.key == EPIC_LOGIN_KEY && pages::may_write(host, &entry.key, &entry.value);
    entry.value.as_bool().filter(|_| is_report)
}

/// The listed game a claim tab was opened for, by its address without the query. None for a page several games share,
/// as Prime Gaming's do.
fn find_game<'a>(storage: &'a Storage, url: &Url) -> Option<&'a Value> {
    let same_page = |link: &str| {
        let key = epic_product_key(link);
        if key.is_some() {
            return key == epic_product_key(url.as_str());
        }
        Url::parse(link).is_ok_and(|link| link.host() == url.host() && link.path() == url.path())
    };
    let mut games = ["local:epicGames", "local:steamGames", "local:gogGames", "local:indieGalaGames", "local:primeGamingGames"]
        .into_iter()
        .filter_map(|key| storage.get(key).as_array())
        .flatten()
        .filter(|game| game["link"].as_str().is_some_and(same_page));
    let game = games.next()?;
    games.all(|other| other["title"] == game["title"]).then_some(game)
}

/// Whether upstream opens this address to claim: it does not say so with the tab. A listed game's own page is opened for
/// nothing else, but a store's front page, which a game without a page of its own links to, also for the list.
fn is_claim_page(storage: &Storage, url: &Url) -> bool {
    let is_front_page = url.path() == "/" || url.path().ends_with("/home");
    epic_product_key(url.as_str()).is_some() || !is_front_page && find_game(storage, url).is_some()
}

fn end_of(game: &Value) -> Option<u64> {
    game["endDate"].as_str().and_then(attempts::parse_utc).filter(|at| *at > 0)
}

/// As upstream's `forgetEpicClaimAttempt`, which it uses itself for a game that was not really tried.
fn without_attempts(attempts: &Value, is_untried: impl Fn(&str) -> bool) -> Value {
    let mut attempts = attempts.clone();
    if let Some(attempts) = attempts.as_object_mut() {
        attempts.retain(|link, _| !is_untried(link));
    }
    attempts
}

/// Upstream's scripts need only the parsed document, so a page that never finishes counts as loaded after a while.
fn is_complete(is_loaded: bool, is_listening: bool, loading_for: Duration) -> bool {
    is_loaded || is_listening && loading_for >= LOAD_TIMEOUT
}

fn describe(id: u64, tab: &Tab) -> Value {
    let status = if is_complete(tab.is_loaded, tab.is_listening, tab.loading_since.elapsed()) { "complete" } else { "loading" };
    json!({ "id": id, "windowId": id, "url": tab.url.as_str(), "status": status, "active": tab.is_shown })
}

fn tab_id(call: &Value) -> u64 {
    call["tabId"].as_u64().unwrap_or(0)
}

/// Upstream's values only; FGCD's own are not the background's to change.
pub fn extension_key(key: &str) -> Result<&str, String> {
    if key.starts_with("local:") { Ok(key) } else { Err(format!("not a storage key: {key}")) }
}

/// What a browser's user would grant: every host on upstream's list, and notifications.
pub fn is_permitted(call: &Value) -> bool {
    let all = |name: &str, is_granted: fn(&str) -> bool| {
        call[name].as_array().is_some_and(|asked| asked.iter().all(|item| item.as_str().is_some_and(is_granted)))
    };
    all("origins", |origin| store_host(&origin.replace('*', "")).is_some()) && all("permissions", |name| name == "notifications")
}

/// Upstream's step for a dry run that found the free order and left it.
const DRY_RUN_STOP: &str = "captured, not ordered";

/// The steps in a checkout's note ("Get 0s > captcha 4s; 6s in all; ..."), only those on this list.
fn checkout_steps(note: &str) -> Vec<String> {
    const KNOWN: [&str; 9] = [
        "Get",
        "captcha",
        "captcha passed",
        "Device not supported",
        "brought forward",
        "not brought forward",
        "not clicked",
        "paid total",
        DRY_RUN_STOP,
    ];
    let steps = note.split("; ").next().unwrap_or_default().split(" > ");
    steps
        .filter_map(|part| {
            let (step, time) = part.split(" ×").next()?.rsplit_once(' ')?;
            let seconds: u32 = time.strip_suffix('s')?.parse().ok()?;
            KNOWN.contains(&step).then(|| format!("{step} {seconds}s"))
        })
        .collect()
}

/// A captcha or Cloudflare's check (docs/plan.md). Epic's gate, an age or a PIN, is only the user's to pass.
fn may_pass_by_itself(problem: &str, detail_key: Option<&str>) -> bool {
    matches!((problem, detail_key), ("captcha", _) | ("action", Some("healthEpicSecurityCheck")))
}

fn report_text(problem: &str, detail_key: Option<&str>, is_free_order: bool) -> &'static str {
    match (problem, detail_key) {
        ("captcha", _) => "a captcha needs you",
        ("action", _) => "the store's age gate or security check needs you",
        ("unfinished", _) => "the checkout did not finish in time",
        ("notFree", _) => "the checkout showed a price, so nothing was ordered",
        ("network", _) => "the store did not answer",
        ("changed", Some("healthEpicOrderUnchecked")) if is_free_order => "reached the free order, not ordered",
        ("changed", Some("healthEpicOrderUnchecked")) => "stopped in the checkout: no free order to click",
        ("changed", Some("healthEpicGetButtonMissing")) => "no Get button on the page",
        _ => "upstream's script did not recognise the page",
    }
}

/// "claimed: A, B; signed out: C", in the order the results first came up.
fn summarize(results: &[(String, &'static str)]) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (title, result) in results {
        match groups.iter_mut().find(|(known, _)| known == result) {
            Some((_, titles)) => titles.push(title),
            None => groups.push((result, vec![title])),
        }
    }
    if groups.is_empty() {
        return "nothing to claim".into();
    }
    groups.iter().map(|(result, titles)| format!("{result}: {}", titles.join(", "))).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<ClaimOptions, String> {
        parse_args(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn claim_arguments_are_read() {
        assert_eq!(parse(&[]).unwrap(), ClaimOptions { trigger: Trigger::ClaimNow, product: None, message: None });
        assert_eq!(parse(&["--epic"]).unwrap().message.unwrap()["action"], "retryEpicClaim");
        let listed = parse(&["--listed", "Steam", "https://store.steampowered.com/app/1/A/"]).unwrap();
        assert_eq!((listed.trigger, &listed.message.unwrap()["data"]["platform"]), (Trigger::ClaimNow, &json!("Steam")));
        assert_eq!(parse(&["--scheduled"]).unwrap().trigger, Trigger::Scheduled);
        let options = parse(&["--dry-run", "https://store.epicgames.com/en-US/p/some-game"]).unwrap();
        assert_eq!(options, ClaimOptions { trigger: Trigger::DryRun, product: Some("p/some-game".into()), message: None });
        for args in [
            &["--nope"][..],
            &["--listed", "Steam", "https://evil.example/app/1"],
            &["--epic", "--scheduled"],
            &["https://example.com/p/x"],
            &["--dry-run", "--scheduled"],
            &["--scheduled", "https://store.epicgames.com/p/a"],
            &["https://store.epicgames.com/p/a", "https://store.epicgames.com/p/b"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn permissions_are_the_store_hosts_and_notifications() {
        assert!(is_permitted(&json!({ "origins": ["https://www.gog.com/*"], "permissions": [] })));
        assert!(is_permitted(&json!({ "origins": [], "permissions": ["notifications"] })));
        assert!(!is_permitted(&json!({ "origins": ["https://www.gog.com/*", "https://evil.example/*"], "permissions": [] })));
        assert!(!is_permitted(&json!({ "origins": [], "permissions": ["tabs"] })));
    }

    #[test]
    fn the_summary_groups_games_by_result() {
        assert_eq!(summarize(&[]), "nothing to claim");
        let results = [("A".into(), "claimed"), ("B".into(), "signed out"), ("C".into(), "claimed")];
        assert_eq!(summarize(&results), "claimed: A, C; signed out: B");
    }

    #[test]
    fn a_claim_is_named_after_the_one_game_on_its_page() {
        let mut storage = Storage::open(std::env::temp_dir().join("fgcd-claim-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        let game = |title: &str, link: &str| json!({ "title": title, "link": link });
        storage.set("local:epicGames", json!([game("A", "https://store.epicgames.com/p/a")])).unwrap();
        let home = "https://gaming.amazon.com/home";
        let prime = json!([game("B", home), game("C", home), game("D", "https://luna.amazon.com/claims/d/dp/1?x=1")]);
        storage.set("local:primeGamingGames", prime).unwrap();
        let title = |address: &str| {
            find_game(&storage, &Url::parse(address).unwrap()).map(|game| game["title"].as_str().unwrap().to_string())
        };
        assert_eq!(title("https://store.epicgames.com/en-US/p/a").as_deref(), Some("A"));
        assert_eq!(title("https://luna.amazon.com/claims/d/dp/1").as_deref(), Some("D"));
        assert_eq!(title(home), None);
        assert_eq!(title("https://store.steampowered.com/app/1"), None);
    }

    #[test]
    fn a_game_held_for_the_next_run_was_not_tried() {
        let attempts = json!({
            "https://store.epicgames.com/en-US/p/a": "2026-12-22T00:00:00.000Z",
            "https://store.epicgames.com/en-US/p/b": "2026-12-22T00:01:00.000Z",
        });
        let left = json!({ "https://store.epicgames.com/en-US/p/a": "2026-12-22T00:00:00.000Z" });
        let is_b = |link: &str| epic_product_key(link).as_deref() == Some("p/b");
        assert_eq!(without_attempts(&attempts, is_b), left);
        assert_eq!(without_attempts(&attempts, |_| true), json!({}));
        assert_eq!(without_attempts(&Value::Null, is_b), Value::Null);
    }

    #[test]
    fn the_sign_in_page_may_only_report_the_sign_in() {
        let report = |host: &str, kind: &str, key: &str, value: Value| {
            let entry = json!({ "page": "a", "id": 1, "url": "", "kind": kind, "key": key, "value": value });
            reported_sign_in(host, &serde_json::from_value(entry).unwrap())
        };
        let epic = "store.epicgames.com";
        assert_eq!(report(epic, "storageSet", EPIC_LOGIN_KEY, json!(true)), Some(true));
        assert_eq!(report(epic, "storageSet", EPIC_LOGIN_KEY, json!(false)), Some(false));
        assert_eq!(report(epic, "storageSet", EPIC_LOGIN_KEY, json!("true")), None);
        assert_eq!(report(epic, "storageSet", "local:counter", json!(1)), None);
        assert_eq!(report(epic, "message", EPIC_LOGIN_KEY, json!(true)), None);
        assert_eq!(report("www.gog.com", "storageSet", EPIC_LOGIN_KEY, json!(true)), None);
    }

    #[test]
    fn a_page_that_never_finishes_counts_as_loaded_once_its_script_listens() {
        let [early, late] = [LOAD_TIMEOUT / 2, LOAD_TIMEOUT];
        assert!(is_complete(true, false, Duration::ZERO), "a page that finishes does not wait");
        assert!(is_complete(false, true, late));
        assert!(!is_complete(false, true, early));
        assert!(!is_complete(false, false, late * 10), "still being read, or no page upstream has a script for");
    }

    #[test]
    fn a_listed_games_own_page_is_opened_to_claim() {
        let mut storage = Storage::open(std::env::temp_dir().join("fgcd-claim-page-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        let game = |link: &str| json!([{ "title": "A", "link": link }]);
        storage.set("local:steamGames", game("https://store.steampowered.com/app/1/A/?snr=1")).unwrap();
        storage.set("local:gogGames", game("https://www.gog.com/")).unwrap();
        storage.set("local:primeGamingGames", game("https://luna.amazon.com/claims/home")).unwrap();
        let is_claim = |address: &str| is_claim_page(&storage, &Url::parse(address).unwrap());
        assert!(is_claim("https://store.steampowered.com/app/1/A/?snr=1"));
        assert!(is_claim("https://store.epicgames.com/en-US/p/a?lang=en-US"));
        for other in [
            "https://store.steampowered.com/search/?maxprice=free",
            "https://store.steampowered.com/account/registerkey?key=A",
            "https://www.gog.com/",
            "https://luna.amazon.com/claims/home",
        ] {
            assert!(!is_claim(other), "{other}");
        }
    }

    #[test]
    fn a_quiet_run_waits_only_for_a_check_that_may_pass_by_itself() {
        assert!(may_pass_by_itself("captcha", None));
        assert!(may_pass_by_itself("action", Some("healthEpicSecurityCheck")));
        assert!(!may_pass_by_itself("action", Some("healthEpicGate")));
        assert!(!may_pass_by_itself("action", None));
        // The names are upstream's, and an unknown one is dropped before it gets here.
        assert!(UPSTREAM.health_detail_keys.iter().any(|key| key == "healthEpicSecurityCheck"));
    }

    #[test]
    fn a_dry_run_that_found_no_free_order_says_so() {
        let text = |is_free_order| report_text("changed", Some("healthEpicOrderUnchecked"), is_free_order);
        assert_eq!(text(true), "reached the free order, not ordered");
        assert_eq!(text(false), "stopped in the checkout: no free order to click");
    }

    #[test]
    fn only_known_steps_are_taken_from_a_checkouts_note() {
        let note = "Get 0s > captcha 4s > Hello Leo 5s > Device not supported 6s ×2 > captured, not ordered 7s; 7s in all; labels: page";
        assert_eq!(checkout_steps(note), ["Get 0s", "captcha 4s", "Device not supported 6s", "captured, not ordered 7s"]);
        assert!(checkout_steps("captcha soon; captured, not ordered 7s").is_empty());
    }

    /// Names the bundle does not check: upstream's code runs on without them, and only claims stop or go unseen.
    #[test]
    fn upstream_still_uses_the_names_fgcd_relies_on() {
        let sources = std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap();
        let mut keys: Vec<String> = Vec::new();
        for file in sources {
            let source = std::fs::read_to_string(file.unwrap().path()).unwrap();
            let code = source.split("\nmod tests").next().unwrap();
            keys.extend(code.split("\"local:").skip(1).filter_map(|rest| rest.split('"').next()).map(String::from));
        }
        keys.retain(|key| !key.is_empty() && !key.contains('{'));
        assert!(keys.iter().any(|key| key == "epicClaimAttempts"), "the search for keys works");
        keys.extend(UPSTREAM.stores.iter().map(|store| store.toggles[0].clone()));
        for key in keys {
            assert!(BACKGROUND_BUNDLE.contains(&format!("\"{key}\"")), "storage key {key}");
        }
        for code in [
            // The messages FGCD sends upstream's background, and the one it takes a claim's start from.
            r#"request.action === "claim")"#,
            r#"request.action === "retryEpicClaim")"#,
            r#"request.action === "claimListedGame")"#,
            r#""claimGames")"#,
            // The fields read from the pages' messages and from the listed games.
            "request.data?.freeGames",
            "request.data?.problem",
            "request.data?.platform",
            "request.data?.note",
            "request.data?.detailKey",
            // page/background.ts ends the run, between two claims too, when this is not true.
            "isRunInProgress: false",
        ] {
            assert!(BACKGROUND_BUNDLE.contains(code), "not in dist/background.js: {code}; did upstream rename it, or only write it differently?");
        }
        let game = include_str!("../upstream/wxt-dev-wxt/entrypoints/types/freeGame.ts");
        for field in ["title: ", "platform: ", "link: ", "endDate?: "] {
            assert!(game.contains(&format!("\n    {field}")), "FreeGame has no {field}");
        }
        for problem in ["captcha", "action"] {
            assert!(UPSTREAM.health_problems.iter().any(|known| known == problem), "{problem}");
        }
        // Without upstream's capture mode a dry run would place the order.
        let order_step = |bundle: &'static str| bundle.split_once("clickOnce(order.button").unwrap().0.rsplit("if (").nth(1).unwrap();
        let [capture, normal] = [include_str!("../dist/content-capture.js"), include_str!("../dist/content.js")].map(order_step);
        let is_stop = capture.starts_with("true)") && capture.contains(DRY_RUN_STOP) && capture.contains("return");
        assert!(is_stop && normal.starts_with("false)"), "claim --dry-run may place a real order: read orderStep in epic.content.ts:\n{capture}");
    }
}
