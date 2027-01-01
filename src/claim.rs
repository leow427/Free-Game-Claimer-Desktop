//! `lootnap claim`: one run of upstream's background.ts in a process of its own, which exits when it is done, since
//! WebKit's helper processes only go away when the app quits.
//!
//! background.ts runs in a hidden page of Lootnap's own (page/background.ts) and decides everything about the stores.
//! This side is the browser around it: it answers that page's calls to the extension API, opens the tabs it asks
//! for as windows, and carries the messages between it and the content scripts in them. Every click in a store page
//! is upstream's.
//!
//! Here are the process, the run's loop and what the `Host` keeps. The rest of the host is in the modules below:
//! `calls` answers the background, `tabs` holds the windows, `store_pages` listens to them, `renewal` renews Epic's
//! sign-in, `sign_ins` looks whether "signed in" is still true. What they decide is in `background`, `options`, `game`,
//! `course`, `link`, `listed`, `mailbox`, `page`, `recheck`, `summary` and src/flow.rs, which work on plain values, so that a test can reach it
//! without a window.

mod background;
mod calls;
pub mod codes;
pub mod course;
pub mod fab;
mod game;
pub mod link;
mod listed;
mod mailbox;
mod options;
mod page;
pub mod recheck;
pub mod renewal;
pub mod sign_ins;
mod store_pages;
pub mod summary;
mod tabs;

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::http::{Request, Response, header};
use tauri::{AppHandle, RunEvent, Url, UriSchemeResponder, WebviewUrl, WebviewWindow, WindowEvent};

use crate::attempts::{self, Event, Log, now_ms};
use crate::epic_session;
use crate::flow::Pending;
use crate::schedule::{self, ALARMS_KEY, Alarm};
use crate::signin::{self, popups::Step};
use crate::storage::{LAST_RUN_KEY, Storage};
use crate::store_window::{self, Handle, PageEvent, SCHEME};
use background::BackgroundState;
use calls::OpenCall;
use fab::Fab;
pub use options::parse_args;
use options::{ClaimOptions, Trigger};
use renewal::{End, Renewal};
use sign_ins::SignIns;
use summary::{GameResult, Stores};
pub use tabs::LAST_EPIC_CHECKOUT_KEY;
use tabs::Tab;

const BACKGROUND_WINDOW: &str = "background";
const BACKGROUND_BUNDLE: &str = include_str!("../dist/background.js");
const BACKGROUND_PAGE: &str = "<!DOCTYPE html><meta charset=\"utf-8\"><title>Lootnap</title><script src=\"/background.js\"></script>";
/// The page runs its own script and calls Rust, nothing else.
const BACKGROUND_POLICY: &str = "default-src 'none'; script-src 'self'; connect-src 'self'";

const POLL_INTERVAL: Duration = Duration::from_millis(250);
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// A little more than page/handle.ts gives a request, so the page's own answer comes first. Counted anew once a page has
/// taken the request: the page's time starts only then.
const CALL_TIMEOUT: Duration = Duration::from_secs(65);
/// Once the background has nothing left to do, claim tabs it does not wait for (all but Epic's) get this long; a
/// page shown to the user stays longer.
const TAB_LEFT_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const SHOWN_TAB_LEFT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// More than any honest run: an Epic tab takes at most 15 minutes and there are a few, upstream lets three of their orders
/// through in 5 minutes, one at Epic's gate waits for the user beside them for half an hour, and any other tab holds up the
/// next for at most a minute.
const RUN_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);

/// What a browser says when a page has no listener for a message; upstream then sends it again.
const NOBODY_LISTENS: &str = "Receiving end does not exist";

/// The process's exit code when it ended without `finish`, so nothing says how the run went.
pub const EXIT_NO_RESULT: i32 = 6;

const LAST_OPENED_KEY: &str = "local:lastOpened";
/// What IndieGala's wheel gave last, as its page put it.
const WHEEL_PRIZE_KEY: &str = "local:indieGalaWheelLastPrize";

enum HostEvent {
    /// The background page called Rust.
    Call(Value, UriSchemeResponder),
    Page(u64, PageEvent),
    /// A page asked for a popup and got none, unless it was Epic's sign-in page on its way to Google.
    Popup(u64, Url),
    /// A page's reply to exchange number `.1`.
    Exchanged(u64, u64, String),
    /// What `execute` returned for call `n`.
    Executed(u64, String),
    /// What the page in that tab looks like, a renewal's or a look's.
    Probed(u64, String),
    /// Whether the renewal's page had a Google button to press.
    GooglePressed(bool),
    /// The tray wants the stores' webview for something else.
    Stop,
    WindowGone { label: String, has_crashed: bool },
    /// Of a renewal's popup, by the label of its window.
    PopupStep(String, Step),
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
    let builder = crate::app_menu::with_menu(builder.activate_ignoring_other_apps(false));
    #[cfg(target_os = "windows")]
    let builder = crate::alt_key::ignored_by(builder);
    if options.trigger == Trigger::SignIns {
        stop_with_the_tray(events.clone());
    }
    let data_dir = data_dir.to_path_buf();
    // While the run lasts, a click on what it shows opens Lootnap's window, as one on the tray's does.
    #[cfg(not(target_os = "macos"))]
    {
        let (clicks, clicked) = mpsc::channel();
        crate::notify::open_on_click(clicks);
        let data_dir = data_dir.clone();
        std::thread::spawn(move || clicked.iter().for_each(|_| crate::tray::ask_to_open(&data_dir)));
    }
    let window_events = events.clone();
    // Tauri would reload the page: the background would run twice, and a store page would have lost its claim.
    // shortcut: elsewhere a crashed page is only given up as one that hangs, use wry's event there once it has one.
    #[cfg(target_os = "macos")]
    let builder = {
        let events = events.clone();
        builder.on_web_content_process_terminate(move |webview| {
            let _ = events.send(HostEvent::WindowGone { label: webview.label().into(), has_crashed: true });
        })
    };
    let app = builder
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let address = Url::parse(&format!("{SCHEME}://localhost/")).expect("Lootnap's own address is valid");
            let background = store_window::builder(app.handle(), BACKGROUND_WINDOW, WebviewUrl::CustomProtocol(address))
                .visible(false)
                .build()?;
            let last = background.clone();
            let host = Host::new(app.handle().clone(), background, options, data_dir, log, storage, events);
            std::thread::spawn(move || {
                let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.run(&received))).unwrap_or(EXIT_NO_RESULT);
                epic_session::keep_and_exit(last, code);
            });
            // The run's own limit needs its thread to be alive and the app to answer it.
            std::thread::spawn(|| {
                std::thread::sleep(RUN_TIMEOUT + Duration::from_secs(5 * 60));
                // `eprintln!` panics when nobody reads stderr any more.
                let _ = writeln!(std::io::stderr(), "lootnap: the run did not end by itself");
                std::process::exit(EXIT_NO_RESULT);
            });
            Ok(())
        })
        .build(context)
        .expect("the app starts");
    let code = app.run_return(move |_, event| match event {
        RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } if label.starts_with(store_window::POPUP_PREFIX) => {
            let _ = window_events.send(HostEvent::PopupStep(label, Step::Gone));
        }
        RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } => {
            let _ = window_events.send(HostEvent::WindowGone { label, has_crashed: false });
        }
        // A run between two claims may have no store window open.
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        _ => {}
    });
    std::process::exit(code)
}

/// The tray holds the other end of standard input and lets go of it to end the run, also when it quits or dies. It writes a line first: with
/// none, somebody else started this, whose input may well be empty.
fn stop_with_the_tray(events: Sender<HostEvent>) {
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        if input.read_line(&mut String::new()).is_ok_and(|length| length > 0) {
            let _ = std::io::copy(&mut input, &mut std::io::sink());
            let _ = events.send(HostEvent::Stop);
        }
    });
}

/// Lootnap's own pages and calls, for the background's window alone: a store page that asks gets nothing.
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

struct Host {
    app: AppHandle,
    background: WebviewWindow,
    trigger: Trigger,
    product: Option<String>,
    is_for_one_game: bool,
    /// See `ClaimOptions`.
    stores_to_ask: Vec<String>,
    message: Option<Value>,
    data_dir: PathBuf,
    log: Log,
    storage: Storage,
    pending: Pending,
    events: Sender<HostEvent>,
    handle: Handle,
    tabs: HashMap<u64, Tab>,
    /// The addresses upstream asked to open, in its order. It waits for each answer without a time limit.
    tabs_to_open: VecDeque<(String, UriSchemeResponder)>,
    /// Those it got a tab for in this run, which began at `started_at`.
    opened: Vec<Url>,
    started_at: u64,
    open_calls: HashMap<u64, OpenCall>,
    /// The hosts asked for the background, and whether they ever answered.
    asked_hosts: HashMap<String, bool>,
    /// The stores whose games a page of theirs told in this run.
    listed_by_page: HashSet<&'static str>,
    /// Upstream asked a store for its games. None until the looks begin, which ask some too.
    has_asked: Option<bool>,
    /// Messages handed to the background: the tab and entry each answer goes to.
    open_messages: HashMap<u64, (u64, String, u64)>,
    fab: Fab,
    renewal: Option<Renewal>,
    /// Once per run. Also set when there is nothing to renew, or it failed too often.
    is_renewal_tried: bool,
    /// When it signed the user in, and Epic's last proof before that.
    renewed: Option<(Instant, Option<u64>)>,
    /// When the last look at a store ended.
    looked_at: Option<Instant>,
    sign_ins: SignIns,
    registered: Vec<Value>,
    /// The list of codes as the background last read it.
    codes_read: Value,
    fired: Vec<Alarm>,
    /// Epic was signed out when the run began (`renewal::is_signed_out`).
    was_signed_out: bool,
    /// Upstream's time of the last run it counts, as it was before this one.
    last_opened: Value,
    /// The wheel's last prize, as it was before this run.
    last_prize: Value,
    last_number: u64,
    background_state: BackgroundState,
    results: Vec<GameResult>,
    failure: Option<String>,
    is_stopped: bool,
}

impl Host {
    fn new(
        app: AppHandle,
        background: WebviewWindow,
        options: ClaimOptions,
        data_dir: PathBuf,
        log: Log,
        storage: Storage,
        events: Sender<HostEvent>,
    ) -> Host {
        let last_opened = storage.get(LAST_OPENED_KEY).clone();
        let last_prize = storage.get(WHEEL_PRIZE_KEY).clone();
        let was_signed_in = renewal::was_signed_in(&storage);
        let was_signed_out = renewal::is_signed_out(&storage);
        let is_renewal_tried = !renewal::may_renew(&storage);
        let mut host = Host {
            app,
            background,
            trigger: options.trigger,
            is_for_one_game: options.is_for_one_game(),
            stores_to_ask: options.stores,
            product: options.product,
            message: options.message,
            pending: Pending::read(&data_dir),
            data_dir,
            log,
            storage,
            was_signed_out,
            last_opened,
            last_prize,
            events,
            handle: Handle::new(),
            tabs: HashMap::new(),
            tabs_to_open: VecDeque::new(),
            opened: Vec::new(),
            started_at: now_ms(),
            open_calls: HashMap::new(),
            asked_hosts: HashMap::new(),
            listed_by_page: HashSet::new(),
            has_asked: None,
            open_messages: HashMap::new(),
            fab: Fab::default(),
            renewal: None,
            is_renewal_tried,
            renewed: None,
            looked_at: None,
            sign_ins: SignIns::default(),
            registered: Vec::new(),
            codes_read: Value::Null,
            fired: Vec::new(),
            last_number: 0,
            background_state: BackgroundState::default(),
            results: Vec::new(),
            failure: None,
            is_stopped: false,
        };
        if let Err(error) = renewal::have_upstream_check(&mut host.storage, host.trigger) {
            let _ = writeln!(std::io::stderr(), "lootnap: could not clear {}: {error}", renewal::SIGN_IN_RECHECK_KEY);
        }
        if was_signed_in {
            host.store(renewal::WAS_SIGNED_IN_KEY, json!(true));
        }
        host
    }

    fn run(mut self, received: &Receiver<HostEvent>) -> i32 {
        self.log.record(&Event::ClaimRunStarted { trigger: self.trigger.name(), product: self.product.clone() });
        if self.trigger != Trigger::SignIns {
            self.update(course::RUN_KEY, |storage| course::begun(storage, now_ms()));
            self.settle_pending();
        }

        let started = Instant::now();
        let mut turned_at = started;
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
            self.show_waiting();
            self.expire_calls();
            self.close_spent_request_tabs();
            self.probe_renewal();
            self.expire_renewal();
            // After all that closes a tab, and before `is_over`, which counts the open ones.
            self.open_next_tab();
            self.exchange_with_pages();
            if let Some(reason) = overdue(self.background_state.is_started, started.elapsed()) {
                // Upstream was done in time.
                if self.sign_ins.is_looking() {
                    break;
                }
                self.failure = Some(reason.into());
            }
            let turn = turned_at.elapsed();
            turned_at += turn;
            if self.background_state.is_silent_after(turn) {
                self.failure.get_or_insert("upstream's background stopped answering".into());
            }
            if self.failure.is_some() || self.is_stopped || self.is_finished() {
                break;
            }
        }
        if self.trigger == Trigger::SignIns { self.finish_sign_ins() } else { self.finish() }
    }

    fn settle_pending(&mut self) {
        // A run that was cut off may have claimed one without saying so in `pending`.
        self.pending.settle_noted(|product| listed::is_noted(&self.storage, product));
        for title in self.pending.expire(now_ms()) {
            // A dry run does not keep it, so the next run finds it again.
            if self.trigger != Trigger::DryRun {
                self.log.record(&Event::GiveawayMissed { title });
            }
        }
        self.save_pending();
    }

    /// Upstream is done, then the looks, and then upstream with what those told it: it counts Epic's sign-outs.
    fn is_finished(&mut self) -> bool {
        let is_over = !self.sign_ins.is_looking() && self.is_over();
        if self.sign_ins.has_turn(is_over) && self.look_at_sign_ins() {
            self.sign_ins.end();
        }
        // A store may have given new cookies in a look too.
        self.sign_ins.is_done() && self.is_over() && !self.may_lose_cookies() && self.looked_at.is_none_or(|at| at.elapsed() >= signin::CLOSE_AFTER)
    }

    fn is_over(&mut self) -> bool {
        let Some(idle_for) = self.background_state.idle_for() else {
            return false;
        };
        // `lootnap claim <address>`: the list is read, so upstream can be asked for that one game.
        if let Some(product) = self.product.take() {
            return !self.claim_listed(&product);
        }
        let is_shown = self.tabs.values().any(|tab| tab.is_shown);
        let has_tabs = self.tabs.values().any(Tab::is_waited_for);
        has_waited_enough(idle_for, has_tabs, is_shown)
    }

    fn claim_listed(&mut self, product: &str) -> bool {
        let link = match listed::epic_link_to_claim(&self.storage, product) {
            Ok(link) => link,
            Err(reason) => {
                self.failure = Some(reason);
                return false;
            }
        };
        let data = json!({ "platform": attempts::EPIC, "link": link });
        self.send_to_background(&json!({ "target": "background", "action": "claimListedGame", "data": data }), &json!({}), None);
        true
    }

    fn close_all_tabs(&mut self) {
        let open: Vec<u64> = self.tabs.keys().copied().collect();
        open.into_iter().for_each(|id| self.close_tab(id));
    }

    fn may_lose_cookies(&self) -> bool {
        self.renewed.is_some_and(|(at, _)| at.elapsed() < signin::CLOSE_AFTER)
    }

    /// Of a run that only looked: nothing of what the last claim run left is touched.
    fn finish_sign_ins(mut self) -> i32 {
        // It is no failed one: Epic stays as it was, so the next run looks and renews anew.
        self.end_renewal(End::CutOff);
        if self.is_stopped {
            // So does it after one whose cookies may not be written yet.
            if let Some((_, before)) = self.renewed.filter(|_| self.may_lose_cookies())
                && let Err(error) = sign_ins::keep_time(&mut self.storage, sign_ins::epic(), before.or(Some(0)))
            {
                let _ = writeln!(std::io::stderr(), "lootnap: could not save {}: {error}", sign_ins::SEEN_KEY);
            }
        } else {
            self.close_all_tabs();
        }
        let summary = summary::sign_ins(&self.sign_ins.signed_out, self.failure.as_deref(), self.is_stopped);
        self.log.record(&Event::ClaimRunEnded { summary: summary.clone() });
        // There is one of these each time somebody opens the window, and the tray may run for months.
        self.log.trim();
        let _ = writeln!(std::io::stdout(), "lootnap claim --sign-ins: {summary}");
        i32::from(self.failure.is_some())
    }

    fn finish(mut self) -> i32 {
        let is_cut_off = self.failure.is_some() || self.is_stopped || self.renewal.is_some();
        self.end_renewal(End::CutOff);
        self.close_all_tabs();
        self.forget_unopened();
        if let Some(page) = link::warned_of(&self.storage, self.started_at) {
            self.store(link::LINK_PAGE_KEY, page);
        }
        let fab = std::mem::take(&mut self.fab).end(&self.storage, self.started_at);
        fab.events.iter().for_each(|event| self.log.record(event));
        self.results.extend(fab.results);
        if fab.attempts != *self.storage.get(fab::ATTEMPTS_KEY) {
            self.save_attempts(fab::ATTEMPTS_KEY, fab.attempts);
        }
        let is_certain = is_cut_off || renewal::has_failed(&self.storage);
        if renewal::is_still_signed_out(self.was_signed_out, self.storage.get(renewal::EPIC_LOGIN_KEY), &self.opened, is_certain) {
            self.store(renewal::EPIC_LOGIN_KEY, json!(false));
            self.store(renewal::SIGN_IN_RECHECK_KEY, Value::Null);
        }
        // The first run counts for upstream's interval even when the user started it, as one its alarms start does.
        let is_counted = *self.storage.get(LAST_OPENED_KEY) != self.last_opened;
        let fired = std::mem::take(&mut self.fired);
        let after = if self.failure.is_some() && !is_counted { schedule::after_failed_run } else { schedule::after_run };
        self.update_alarms(|storage| {
            let alarms = schedule::alarms(storage.get(ALARMS_KEY));
            let fired = schedule::used_up(&alarms, fired, is_counted);
            json!(after(alarms, &fired, schedule::is_on_the_hour(storage), now_ms()))
        });
        let prize = summary::won_prize(&self.last_prize, self.storage.get(WHEEL_PRIZE_KEY));
        // It is the page's own text and may be a code, so the log only says that there was one.
        let logged = summary::with_prize(&self.results, prize.as_ref().map(|_| "a prize"));
        let results = summary::with_prize(&self.results, prize.as_deref());
        let (unreached, unchecked) = summary::unanswered(&self.asked_hosts, &self.listed_by_page, &self.storage);
        let stores = Stores {
            unclaimed: listed::unclaimed(&self.storage, now_ms()),
            // It asked no other store.
            unchecked: if self.is_for_one_game { Vec::new() } else { unchecked },
            unreached,
            signed_out: crate::tray::signed_out(&self.storage),
            found_signed_out: std::mem::take(&mut self.sign_ins.signed_out),
        };
        let summary = summary::summary(&results, self.failure.as_deref(), &stores);
        let is_scheduled = self.trigger == Trigger::Scheduled;
        let has_asked = is_counted || self.has_asked.unwrap_or(!self.asked_hosts.is_empty());
        let before = self.storage.get(LAST_RUN_KEY);
        if let Some(run) = summary::last_run(&results, self.failure.as_deref(), &stores, is_scheduled, has_asked, before, now_ms()) {
            self.store(LAST_RUN_KEY, run);
        }
        self.update(course::RUN_KEY, course::over);
        self.log.record(&Event::ClaimRunEnded { summary: summary::summary(&logged, self.failure.as_deref(), &stores) });
        let mode = if self.trigger == Trigger::DryRun { " --dry-run (nothing ordered)" } else { "" };
        // Not `println!`, which panics when nobody reads stdout any more.
        let _ = writeln!(std::io::stdout(), "lootnap claim{mode}: {summary}");
        i32::from(self.failure.is_some())
    }

    fn handle_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::Call(call, responder) => self.handle_call(&call, responder),
            HostEvent::Page(id, event) => self.handle_page_event(id, event),
            HostEvent::Popup(id, url) => self.note_popup(id, &url),
            HostEvent::Exchanged(id, number, raw) => self.handle_reply(id, number, &raw),
            HostEvent::Executed(n, raw) => self.handle_executed(n, &raw),
            HostEvent::Probed(id, raw) => self.note_probe(id, &raw),
            HostEvent::GooglePressed(is_pressed) => self.note_google_pressed(is_pressed),
            HostEvent::Stop => self.is_stopped = true,
            HostEvent::PopupStep(label, step) => self.note_popup_step(label, step),
            HostEvent::WindowGone { label, has_crashed } => {
                if label == BACKGROUND_WINDOW {
                    self.failure.get_or_insert("upstream's background page is gone".into());
                }
                // Closed by the user, or its page crashed.
                let tabs = self.tabs.iter().map(|(id, tab)| (*id, tab.window.label(), &tab.page));
                if let Some(id) = tabs::tab_without_window(tabs, &label) {
                    if has_crashed {
                        self.note_crash(id);
                    }
                    self.close_tab(id);
                }
            }
        }
    }

    // Storage, and what the background hears

    /// A value the background or a page wrote, announced to the background as a browser does.
    fn store_for_page(&mut self, key: &str, value: Value) -> Result<Value, String> {
        let is_signed_in = value.as_bool();
        let stored = self.update_for_page(key, |_| value)?;
        if let Some(is_signed_in) = is_signed_in {
            self.note_sign_in(key, is_signed_in);
        }
        Ok(stored)
    }

    fn update_for_page(&mut self, key: &str, change: impl FnOnce(&Storage) -> Value) -> Result<Value, String> {
        let mut is_unheard = false;
        let old = self.storage.update(key, |storage| {
            let new = change(storage);
            is_unheard = sign_ins::is_unheard_sign_out(storage, key, &new);
            new
        });
        if let Some(old) = old.map_err(|error| error.to_string())? {
            let old = if is_unheard { json!(true) } else { old };
            let new = self.storage.get(key).clone();
            self.announce(key, &old, &new);
        }
        Ok(Value::Null)
    }

    fn announce(&mut self, key: &str, old: &Value, new: &Value) {
        if let Some(name) = key.strip_prefix("local:") {
            let changes = json!({ name: { "oldValue": old, "newValue": new } });
            self.eval_in_background(&format!("__lootnap.storageChanged({changes})"));
        }
    }

    /// Settings the user changes in the main window during the run.
    fn announce_changes(&mut self) {
        // One that fails is tried again at the next turn.
        for change in self.storage.refresh().unwrap_or_default() {
            self.announce(&change.key, &change.old, &change.new);
        }
    }

    /// A page that waits for the user is hidden in a scheduled run, but the main window has a warning of it already, and the menu may have the
    /// game. They know from this that it is there, and a click there brings it to the front.
    fn show_waiting(&mut self) {
        let waiting = self.tabs.iter().filter_map(|(id, tab)| Some((*id, tab.is_raised, tab.claim.as_ref().filter(|claim| claim.needs_user)?)));
        // The one in front, or else the one that came first.
        let waiting = waiting.max_by_key(|(id, is_raised, _)| (*is_raised, Reverse(*id)));
        let (id, game) = waiting.map(|(id, _, claim)| (id, claim.key.as_ref().unwrap_or(&claim.store).clone())).unzip();
        let is_asked = course::is_show_asked(&self.storage);
        if let Some(id) = id.filter(|_| is_asked) {
            self.raise_tab(id);
        }
        if is_asked || course::waiting_game(&self.storage) != game.as_deref() {
            self.update(course::RUN_KEY, |storage| course::waiting(storage, game.as_deref()));
        }
    }

    /// Nobody is to see anything of a page that is not shown (yet).
    fn is_quiet(&self, is_shown: bool) -> bool {
        self.trigger == Trigger::Scheduled && !is_shown
    }

    /// Lootnap's own values.
    fn store(&mut self, key: &str, value: Value) {
        self.update(key, |_| value);
    }

    /// The main window sets them too.
    fn update_alarms(&mut self, change: impl FnOnce(&Storage) -> Value) {
        self.update(ALARMS_KEY, change);
    }

    fn update(&mut self, key: &str, change: impl FnOnce(&Storage) -> Value) {
        if let Err(error) = self.storage.update(key, change) {
            let _ = writeln!(std::io::stderr(), "lootnap: could not save {key}: {error}");
        }
    }

    fn save_pending(&self) {
        if self.trigger == Trigger::DryRun {
            return;
        }
        if let Err(error) = self.pending.save(&self.data_dir) {
            let _ = writeln!(std::io::stderr(), "lootnap: could not save the pending games: {error}");
        }
    }

    fn eval_in_background(&mut self, script: &str) {
        if self.background_state.tell() {
            let _ = self.background.eval(script);
        }
    }

    /// `answer_to`: the tab, page and entry that wait for the answer.
    fn send_to_background(&mut self, message: &Value, sender: &Value, answer_to: Option<(u64, String, u64)>) {
        let key = self.next_number();
        if let Some(answer_to) = answer_to {
            self.open_messages.insert(key, answer_to);
        }
        self.eval_in_background(&format!("__lootnap.receive({})", json!({ "key": key, "message": message, "sender": sender })));
    }

    fn reply_to_page(&mut self, call: &Value) {
        let Some((tab, page, id)) = call["key"].as_u64().and_then(|key| self.open_messages.remove(&key)) else {
            return;
        };
        // Upstream has noted what the page said, which is gone and can no longer ask to close its tab.
        let is_last = |tab: &Tab| tab.page.is_over_with(&page, id) || tab.last_word.as_ref().is_some_and(|(last, n)| *last == page && *n == id);
        if self.tabs.get(&tab).is_some_and(is_last) {
            return self.close_tab(tab);
        }
        let answer = match call["error"].as_str() {
            Some(error) => json!({ "page": page, "id": id, "error": error }),
            None => json!({ "page": page, "id": id, "value": call["value"] }),
        };
        self.answer_entry(tab, answer);
    }

    fn answer_entry(&mut self, tab: u64, answer: Value) {
        if let Some(tab) = self.tabs.get_mut(&tab) {
            tab.mailbox.push(json!({ "kind": "answer", "answer": answer }));
        }
    }

    fn next_number(&mut self) -> u64 {
        self.last_number += 1;
        self.last_number
    }
}

/// Why a run ends that did not start or does not end by itself.
fn overdue(is_started: bool, running_for: Duration) -> Option<&'static str> {
    if running_for >= RUN_TIMEOUT {
        Some("the run's time limit was reached")
    } else if !is_started && running_for >= START_TIMEOUT {
        Some("upstream's background did not start")
    } else {
        None
    }
}

/// Whether the run is over once the background has had nothing to do for `idle_for`. `has_tabs`: upstream's, still open.
fn has_waited_enough(idle_for: Duration, has_tabs: bool, is_shown: bool) -> bool {
    let limit = if is_shown { SHOWN_TAB_LEFT_TIMEOUT } else { TAB_LEFT_TIMEOUT };
    !has_tabs || idle_for >= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_does_not_start_or_end_is_stopped() {
        assert_eq!(overdue(false, START_TIMEOUT - POLL_INTERVAL), None);
        assert_eq!(overdue(false, START_TIMEOUT), Some("upstream's background did not start"));
        assert_eq!(overdue(true, RUN_TIMEOUT - POLL_INTERVAL), None);
        for is_started in [false, true] {
            assert_eq!(overdue(is_started, RUN_TIMEOUT), Some("the run's time limit was reached"));
        }
    }

    #[test]
    fn an_idle_run_waits_for_its_tabs_and_longer_for_one_the_user_sees() {
        assert!(has_waited_enough(Duration::ZERO, false, false));
        assert!(!has_waited_enough(TAB_LEFT_TIMEOUT - POLL_INTERVAL, true, false));
        assert!(has_waited_enough(TAB_LEFT_TIMEOUT, true, false));
        assert!(!has_waited_enough(TAB_LEFT_TIMEOUT, true, true));
        assert!(has_waited_enough(SHOWN_TAB_LEFT_TIMEOUT, true, true));
    }
}
