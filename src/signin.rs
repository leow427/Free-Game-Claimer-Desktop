//! `lootnap signin <store>`: the store's own sign-in page in a window, in a process of its own that ends with the
//! window. Lootnap never sees the password. Upstream's scripts run in it only to record whether the store is signed in,
//! and once they do, it closes by itself.
//! `lootnap open <store>` is the same window to look around in, which stays open and changes no settings: the sign-in page
//! sends a signed-in user on to the store. On Epic the user may also claim by hand in it, which the attempt log follows. For Prime Gaming it opens on the offer to link the Epic account at, while that is
//! needed (src/claim/link.rs).
//! `lootnap redeem` is that window on the page that redeems a code of the user's list, by upstream's script, until the code has left the
//! list (src/claim/codes.rs).

pub mod popups;
mod way_in;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use popups::{Popups, Step};
use way_in::WayIn;
use serde_json::{Value, json};
use tauri::webview::NewWindowResponse;
use tauri::{Manager, RunEvent, Url, WebviewWindow, WindowEvent};

use crate::attempts::{self, Event, Log, Outcome, PageState, Tracker, now_ms};
use crate::claim::renewal::{self, WITH_GOOGLE_KEY};
use crate::claim::codes::{self, CODES_KEY, REDEEMED_KEY, Redeemable};
use crate::claim::{LAST_EPIC_CHECKOUT_KEY, fab, link, recheck, sign_ins};
use crate::epic_session;
use crate::flow::Pending;
use crate::pages;
use crate::storage::{BADGE_KEY, Storage};
use crate::store_window::{self, Handle, PageEvent};
use crate::tray;
use crate::upstream::{Store, UPSTREAM, epic_product_key, https_host, store_host};

const WINDOW: &str = "signin";
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Claim runs wait for the window to close, so one left open must not hold them up for good.
const TIME_LIMIT: Duration = Duration::from_secs(60 * 60);
/// They redeem codes, which is a claim run's work, and that of a window opened for it.
const REDEEM_SCRIPTS: [&str; 2] = ["microsoft", "legacygames"];

/// How long the store has to say "signed in" before the window closes: cookies are written up to 5 s late.
pub const CLOSE_AFTER: Duration = Duration::from_secs(5);
/// How long the page of a window the user closed has to answer once more.
const LAST_READING_LIMIT: Duration = Duration::from_secs(1);

/// What the window is opened for.
pub enum Purpose {
    SignIn,
    /// To look around in.
    Look,
    /// For the offer that upstream's warning about a missing link is about.
    Warned,
    Redeem(Redeemable),
}

/// What the window is there for at the moment, for its title.
#[derive(Clone, Copy)]
enum Showing {
    SignIn,
    /// To Epic, which wants a code of whoever comes with Google.
    SignInWithoutGoogle,
    SignedIn,
    Store,
    /// The offer to link the Epic account at.
    Link,
    Linked,
    /// An offer whose store is not linked to Amazon, which may be any.
    Unlinked,
    Code,
    Redeemed,
}

/// The user has closed the window. It lives on hidden for a moment, since the page may have a sign-in to tell.
struct Closed {
    at: Instant,
    /// The page has been read since.
    is_read: bool,
}

enum SigninEvent {
    /// `is_after_close`: asked for once the user had closed the window.
    Page { event: PageEvent, is_after_close: bool },
    Probed(String),
    Popup(Url),
    /// By the label of the popup's window.
    PopupStep(String, Step),
    CloseAsked,
    Destroyed,
}

pub fn run(context: tauri::Context, store: &'static Store, purpose: Purpose, data_dir: &Path, log: Log, mut storage: Storage) -> ! {
    let login_key = format!("local:{}", store.login_key);
    let (was_signed_in, was_signed_out) = (*storage.get(&login_key) == true, *storage.get(&login_key) == false);
    let is_sign_in = matches!(purpose, Purpose::SignIn);
    if is_sign_in {
        turn_on(store, &mut storage);
        forget_sign_in(store, &mut storage);
    }
    let link_page = if matches!(purpose, Purpose::Look) && store.id == "prime" { link::page(&storage) } else { None };
    let warned_page = if matches!(purpose, Purpose::Warned) { link::warned_page(&storage) } else { None };
    let code = if let Purpose::Redeem(code) = purpose { Some(code) } else { None };
    let url = link_page.clone().or(warned_page.clone()).or(code.as_ref().map(|code| code.page.clone()));
    let url = url.unwrap_or_else(|| if is_sign_in { sign_in_url(store, &storage) } else { page_url(store, &storage) });
    let data_dir = data_dir.to_path_buf();
    let (events, received) = mpsc::channel();
    let closed = events.clone();
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = crate::app_menu::with_menu(builder);
    #[cfg(target_os = "windows")]
    let builder = crate::alt_key::ignored_by(builder);
    let app = builder
        .setup(move |app| {
            // The Dock icon is the way back to a window that got covered or minimized.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Regular);
            let handle = Handle::new();
            let scripts: Vec<Value> = UPSTREAM
                .scripts
                .iter()
                .filter(|script| match &code {
                    Some(code) => code.is_for_script(&script.id),
                    None => script.platform == store.platform && !REDEEM_SCRIPTS.contains(&script.id.as_str()),
                })
                .map(|script| script.registration())
                .collect();
            let showing = match &link_page {
                _ if is_sign_in => sign_in_to(store, &storage),
                Some(_) => Showing::Link,
                None if warned_page.is_some() => Showing::Unlinked,
                None if code.is_some() => Showing::Code,
                None => Showing::Store,
            };
            let site = https_host(&url).map(String::from);
            let options = store_window::Options {
                label: WINDOW,
                title: &title(store, showing, https_host(&url)),
                url,
                // Until `show`.
                is_visible: false,
                is_dry_run: false,
                asks_sign_in: ["prime", "fab"].contains(&store.id.as_str()),
                handle: &handle,
                scripts: &scripts,
            };
            let (popups, pages) = (events.clone(), events.clone());
            // "Sign in with Google" and the like open a popup.
            let (opener, count) = (app.handle().clone(), AtomicU32::new(0));
            let on_popup = move |url, features| {
                let is_google = renewal::sign_in_service(&url).map(|service| service == renewal::GOOGLE);
                let _ = popups.send(SigninEvent::Popup(url));
                let label = format!("{}{}", store_window::POPUP_PREFIX, count.fetch_add(1, Ordering::Relaxed));
                let (steps, name) = (popups.clone(), label.clone());
                let on_page = move |url| drop(steps.send(SigninEvent::PopupStep(name.clone(), Step::At(url))));
                let response = store_window::open_popup(&opener, WINDOW, &label, features, true, on_page);
                if let NewWindowResponse::Create { .. } = response {
                    let _ = popups.send(SigninEvent::PopupStep(label, Step::Opened { is_google }));
                }
                response
            };
            let on_event = move |event| {
                let _ = pages.send(SigninEvent::Page { event, is_after_close: false });
            };
            let window = store_window::open(app.handle(), options, on_popup, on_event)?;
            let last = window.clone();
            std::thread::spawn(move || {
                let mut signin = Signin { store, is_sign_in, was_signed_in, was_signed_out, way_in: WayIn::default(), closed: None, showing, site, link_page, code, is_signed_out_here: false, data_dir, log, storage, window, handle, events, tracker: Tracker::default(), user_agent: None, signed_in_since: None, redeemed_since: None, confirmed: None, popups: Popups::default() };
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| signin.run(&received)));
                epic_session::keep_and_exit(last, i32::from(done.is_err()));
            });
            // The limit above needs the app to answer, which it does not while a page's file dialog is open.
            std::thread::spawn(|| {
                std::thread::sleep(TIME_LIMIT + Duration::from_secs(5 * 60));
                let _ = writeln!(std::io::stderr(), "lootnap: the store window did not end by itself");
                std::process::exit(1);
            });
            Ok(())
        })
        .build(context)
        .expect("the app starts");
    let code = app.run_return(move |app, event| match event {
        // Not before: macOS ignores it while the app still launches.
        RunEvent::Ready => {
            if let Some(window) = app.get_webview_window(WINDOW) {
                std::thread::spawn(move || store_window::show(&window));
            }
        }
        RunEvent::WindowEvent { label, event: WindowEvent::CloseRequested { api, .. }, .. } if label == WINDOW => {
            // With the thread above gone, nobody would close it later.
            if closed.send(SigninEvent::CloseAsked).is_ok() {
                api.prevent_close();
            }
        }
        RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } if label == WINDOW => {
            let _ = closed.send(SigninEvent::Destroyed);
        }
        RunEvent::WindowEvent { label, event, .. } if label.starts_with(store_window::POPUP_PREFIX) => {
            let step = match event {
                WindowEvent::CloseRequested { .. } => Step::CloseAsked,
                WindowEvent::Destroyed => Step::Gone,
                _ => return,
            };
            let _ = closed.send(SigninEvent::PopupStep(label, step));
        }
        // The thread above ends it, once the log is written.
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        _ => {}
    });
    std::process::exit(code)
}

/// `site`: the host of the page in the window, which has no address bar. In front, since a long title is cut at its end.
fn title(store: &Store, showing: Showing, site: Option<&str>) -> String {
    let name = &store.platform;
    let what = match showing {
        // Without the tick some stores forget the user within a day. GOG and IndieGala have none, and Epic shows it in Europe only (docs/plan.md).
        Showing::SignIn => match store.id.as_str() {
            "steam" => "Sign in to Steam with your account name and password, and tick \"Remember me\"".into(),
            "gog" => "Choose Sign in on GOG's page, then use your email and password".into(),
            "indiegala" => "Sign in to IndieGala with Google, or with your email and password".into(),
            "prime" => "Choose Sign in on Amazon's page, use your email and password, and tick \"Keep me signed in\"".into(),
            "fab" => "Sign in to Fab with your Epic Games email and password, and tick \"Remember me\" if you see it".into(),
            _ => format!("Sign in to {name} with your email and password, and tick \"Remember me\" if you see it: with Google, Epic signs you out after 8 hours"),
        },
        Showing::SignInWithoutGoogle => {
            format!("Sign in to {name} with your email and password, and tick \"Remember me\" if you see it: with Google, Epic may want a code each time")
        }
        Showing::SignedIn => return format!("Signed in to {name}. This window closes by itself."),
        Showing::Store => format!("{name} (Lootnap)"),
        Showing::Link => "Click \"Get game\", then agree on Epic's page to link your Epic account".into(),
        Showing::Unlinked => "Click \"Get game\", then link your account at the game's store to Amazon".into(),
        Showing::Code => "Lootnap redeems your code here. If the page asks for something, do it here".into(),
        Showing::Linked => return "Your Epic account is linked. You can close this window.".into(),
        Showing::Redeemed => return "Your code is redeemed. This window closes by itself.".into(),
    };
    site.map_or(what.clone(), |site| format!("{site} - {what}"))
}

fn sign_in_to(store: &Store, storage: &Storage) -> Showing {
    if store.platform == attempts::EPIC && renewal::wants_code(storage) { Showing::SignInWithoutGoogle } else { Showing::SignIn }
}

/// Since when the store has said that the user is signed in, now that its page `recorded` whether they are.
fn signed_in_since(before: Option<Instant>, recorded: &Value, now: Instant) -> Option<Instant> {
    (*recorded == true).then(|| before.unwrap_or(now))
}

/// Whether the window ends: by itself after a sign-in it was opened for, and in any case soon after the user closed it.
fn is_done(is_sign_in: bool, signed_in_since: Option<Instant>, closed: Option<&Closed>, now: Instant) -> bool {
    let may_lose_cookies = signed_in_since.is_some_and(|since| now.duration_since(since) < CLOSE_AFTER);
    let is_due = match closed {
        Some(closed) => closed.is_read || now.duration_since(closed.at) >= LAST_READING_LIMIT,
        None => is_sign_in && signed_in_since.is_some(),
    };
    is_due && !may_lose_cookies
}

/// Whether the window has to go back to the page it was opened for: the user has signed in on another one. `is_signed_out_here`: the store
/// has said so in this window.
fn is_way_back(is_signed_out_here: &mut bool, recorded: &Value, is_there: bool) -> bool {
    let was_signed_out = std::mem::replace(is_signed_out_here, *recorded == false);
    was_signed_out && *recorded == true && !is_there
}

/// Signing in also switches a store on, for whoever starts from the tray: upstream leaves all but Epic and Steam off. These are the switches its popup would turn on.
/// People sign in again and again, so of what belongs to the store only what they never chose themselves is switched on.
fn turn_on(store: &Store, storage: &mut Storage) {
    let toggles = if *storage.get("local:gogCheck") == true { &store.toggles_with_gog } else { &store.toggles };
    let is_epic_off = *storage.get("local:epicCheck") == false;
    let is_wanted = |toggle: &&String| {
        let is_open = storage.get(&format!("local:{toggle}")).is_null() && !(is_epic_off && *toggle == "primeGamingClaimEpic");
        **toggle == toggles[0] || is_open
    };
    let was_on = store.is_switched_on(storage);
    let is_new = store.id == "fab" && *storage.get("local:fabCheck") != true;
    for toggle in toggles.iter().filter(is_wanted).collect::<Vec<_>>() {
        if let Err(error) = storage.set(&format!("local:{toggle}"), json!(true)) {
            eprintln!("lootnap: could not switch {} on: {error}", store.platform);
        }
    }
    if is_new {
        show_in_lists(&store.platform, storage);
    }
    // For a window that is closed again without a word from the store.
    if !was_on && let Err(error) = recheck::note_switch(storage, &format!("local:{}", store.toggles[0]), now_ms()) {
        eprintln!("lootnap: could not have {} asked: {error}", store.platform);
    }
}

/// A choice of stores made in the main window before this one was there would hide its games: upstream's `handleFabSwitchOn`, whose
/// background does not run here.
fn show_in_lists(platform: &str, storage: &mut Storage) {
    for list in ["local:visiblePlatforms", "local:claimedVisiblePlatforms"] {
        let shown = storage.update(list, |storage| {
            let mut shown = storage.get(list).clone();
            if let Some(stores) = shown.as_array_mut().filter(|stores| !stores.iter().any(|store| store == platform)) {
                stores.push(json!(platform));
            }
            shown
        });
        if let Err(error) = shown {
            eprintln!("lootnap: could not show {platform} in {list}: {error}");
        }
    }
}

/// The sign-in pages of Steam and IndieGala record nothing for a signed-out visitor, so an outdated "signed in" would
/// stay for good. "Signed out" is kept: the tray's request to sign in rests on it.
fn forget_sign_in(store: &Store, storage: &mut Storage) {
    let login_key = format!("local:{}", store.login_key);
    if *storage.get(&login_key) == true
        && let Err(error) = storage.set(&login_key, Value::Null)
    {
        eprintln!("lootnap: could not clear {login_key}: {error}");
    }
}

/// Only a run records these again, so they would stay in the tray after the sign-in they asked for: upstream's "!",
/// "signed out" for Prime Gaming, whose page may not have said otherwise before the window closed, and once it has, that the
/// account has no Prime: it may be another account, and upstream reads no value as not known yet.
fn forget_problem(store: &Store, storage: &mut Storage) {
    let login_key = format!("local:{}", store.login_key);
    let forgotten: &[&str] = match storage.get(&login_key) {
        Value::Bool(true) if store.id == "prime" => &[BADGE_KEY, "local:primeGamingHasPrime"],
        Value::Bool(true) => &[BADGE_KEY],
        _ if store.id == "prime" => &[&login_key, BADGE_KEY],
        _ => &[],
    };
    for key in forgotten {
        if let Err(error) = storage.set(key, Value::Null) {
            eprintln!("lootnap: could not clear {key}: {error}");
        }
    }
}

/// Whether "signed in" is to be put back after a window that forgot it and heard nothing new: closed again, or left on Epic's form,
/// which some who are signed in see too. Epic's claim pages say "signed out" once it is so; Steam's and IndieGala's would not.
fn was_right(store: &Store, was_signed_in: bool, recorded: &Value) -> bool {
    store.platform == attempts::EPIC && was_signed_in && recorded.is_null()
}

/// Fab has no account of its own: its sign-in leads to Epic's page, with the same Google button.
fn has_epics_sign_in(store: &Store) -> bool {
    [attempts::EPIC, fab::FAB].contains(&store.platform.as_str())
}

/// Whether Epic's header says that the user is signed in, and nobody has said so yet. Upstream's script reads it once for each page and gives up
/// after 5 s; it took 7 s on the owner's server. "Signed out" says nothing: the page may still move on.
fn is_first_word(page: &PageState, signed_in_since: Option<Instant>) -> bool {
    signed_in_since.is_none() && renewal::shows_signed_in(page)
}

/// Keeps what `store` has just said in its window.
fn record(store: &Store, recorded: &Value, storage: &mut Storage, now: u64) {
    let key = sign_ins::login_key(store);
    if store.platform == attempts::EPIC
        && sign_ins::is_sign_out(storage, &key, recorded)
        && let Err(error) = sign_ins::count_sign_out(storage, now)
    {
        eprintln!("lootnap: could not count Epic's sign-out: {error}");
    }
    if let Err(error) = storage.set(&key, recorded.clone()) {
        eprintln!("lootnap: could not save {key}: {error}");
    }
    if let Some(is_signed_in) = recorded.as_bool()
        && let Err(error) = sign_ins::note(storage, store, is_signed_in, now)
    {
        eprintln!("lootnap: could not save {}: {error}", sign_ins::SEEN_KEY);
    }
}

/// Whether the user came to sign in, or did so in a window opened to look around.
fn is_about_sign_in(is_sign_in: bool, was_signed_out: bool, store: &Store, storage: &Storage) -> bool {
    is_sign_in || was_signed_out && *storage.get(&format!("local:{}", store.login_key)) == true
}

/// A checkout by hand counts for the time between two of Epic's, and a game claimed by hand waits for the user no more.
/// `address`: of the page that `events` are from. Only looked up, since the page itself gave it.
fn note_checkout(events: &[Event], address: &str, now: u64, storage: &mut Storage, data_dir: &Path) {
    if events.iter().any(|event| matches!(event, Event::CheckoutStarted { .. }))
        && let Err(error) = storage.set(LAST_EPIC_CHECKOUT_KEY, json!(now))
    {
        eprintln!("lootnap: could not save {LAST_EPIC_CHECKOUT_KEY}: {error}");
    }
    let is_claimed = events.iter().any(|event| matches!(event, Event::AttemptEnded { outcome: Outcome::Claimed, .. }));
    let Some(key) = epic_product_key(address).filter(|_| is_claimed) else {
        return;
    };
    let mut pending = Pending::read(data_dir);
    if pending.games.contains_key(&key) {
        pending.settle(&key);
        if let Err(error) = pending.save(data_dir) {
            eprintln!("lootnap: could not save what waits for the user: {error}");
        }
    }
}

/// utils/loginUrls.ts, storeLoginUrl: Prime Gaming's on the user's own Luna site once a run found it.
pub fn sign_in_url(store: &Store, storage: &Storage) -> Url {
    let regional = storage.get("local:primeGamingRegionalHost").as_str().map(|host| format!("https://{host}/claims/home"));
    let address = regional.filter(|address| store.id == "prime" && store_host(address).is_some());
    address.as_ref().unwrap_or(&store.login_url).parse().expect("upstream's sign-in addresses are valid")
}

/// Where a window to look around in begins.
fn page_url(store: &Store, storage: &Storage) -> Url {
    let page = store.page_url.as_ref().map(|page| page.parse().expect("upstream's addresses are valid"));
    page.unwrap_or_else(|| sign_in_url(store, storage))
}

struct Signin {
    store: &'static Store,
    /// Not so for a window only opened to look around.
    is_sign_in: bool,
    /// The store was recorded as signed in, or as signed out, when the window opened.
    was_signed_in: bool,
    was_signed_out: bool,
    way_in: WayIn,
    closed: Option<Closed>,
    /// The offer whose claim here shows that the Epic account is linked.
    link_page: Option<Url>,
    /// The one it redeems, and since when that is done.
    code: Option<Redeemable>,
    redeemed_since: Option<Instant>,
    /// What said so: its page and entry.
    confirmed: Option<(String, u64)>,
    /// Its page has said here that the user is signed out.
    is_signed_out_here: bool,
    showing: Showing,
    /// The host of the page in the window.
    site: Option<String>,
    data_dir: PathBuf,
    log: Log,
    storage: Storage,
    window: WebviewWindow,
    handle: Handle,
    events: Sender<SigninEvent>,
    tracker: Tracker,
    user_agent: Option<String>,
    signed_in_since: Option<Instant>,
    popups: Popups,
}

impl Signin {
    fn run(&mut self, received: &Receiver<SigninEvent>) {
        let store = self.store.platform.clone();
        self.log.record(&if self.is_sign_in { Event::SigninOpened { store } } else { Event::StoreOpened { store } });
        let started = Instant::now();
        let mut polled_at = None;
        let mut acks = Vec::new();
        let mut answers = Vec::new();
        while started.elapsed() < TIME_LIMIT && !self.is_done() {
            if polled_at.is_none_or(|at: Instant| at.elapsed() >= POLL_INTERVAL) {
                polled_at = Some(Instant::now());
                if tray::take_request(&self.data_dir, tray::SIGN_IN_REQUEST) {
                    self.closed = None;
                    store_window::show_with_popups(&self.window);
                    // "Try again", once more.
                    self.redeem_again();
                }
                // Before the exchange, whose answer may be the last thing this loop waits for.
                if has_epics_sign_in(self.store) {
                    let events = self.events.clone();
                    let _ = self.window.eval_with_callback(attempts::PROBE, move |raw| {
                        let _ = events.send(SigninEvent::Probed(raw));
                    });
                }
                let (events, is_after_close) = (self.events.clone(), self.closed.is_some());
                self.handle.exchange(&self.window, &acks, &answers, move |event| {
                    let _ = events.send(SigninEvent::Page { event, is_after_close });
                });
                answers.clear();
                if self.closed.is_some() {
                    store_window::close_popups(self.window.app_handle());
                } else {
                    store_window::close_finished_popups(self.window.app_handle());
                }
            }
            self.note_code();
            match received.recv_timeout(POLL_INTERVAL) {
                Ok(SigninEvent::Page { event: PageEvent::Exchanged(raw), is_after_close }) => {
                    let Some(exchange) = pages::parse_exchange(&raw, pages::MAX_STORE_BYTES) else {
                        continue;
                    };
                    self.note_site(&exchange.url);
                    self.note_link(&exchange.url);
                    if let Some(reply) = exchange.reply {
                        acks = reply.entries.iter().map(|entry| (entry.page.clone(), entry.id)).collect();
                        answers = reply.entries.iter().map(|entry| self.answer(&exchange.url, entry)).collect();
                        if let Some(closed) = &mut self.closed {
                            closed.is_read |= is_after_close;
                        }
                    }
                }
                Ok(SigninEvent::Probed(raw)) => self.observe(&raw),
                // Only the origin: a sign-in address carries tokens.
                Ok(SigninEvent::Popup(url)) => {
                    self.log.record(&Event::Popup { origin: url.origin().ascii_serialization() });
                }
                Ok(SigninEvent::PopupStep(label, step)) => {
                    if let Some(event) = self.popups.note(label, step, self.closed.is_some()) {
                        self.log.record(&event);
                        if let Event::PopupClosed { by: "page", .. } = event {
                            self.way_in = WayIn::default();
                        }
                    }
                }
                Ok(SigninEvent::CloseAsked) => {
                    self.closed.get_or_insert(Closed { at: Instant::now(), is_read: false });
                    let _ = self.window.hide();
                    polled_at = None;
                }
                Ok(SigninEvent::Page { .. }) | Err(RecvTimeoutError::Timeout) => {}
                Ok(SigninEvent::Destroyed) | Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        if is_about_sign_in(self.is_sign_in, self.was_signed_out, self.store, &self.storage) {
            forget_problem(self.store, &mut self.storage);
        }
        self.keep_sign_in();
        self.tracker.close().iter().chain(&self.popups.rest()).for_each(|event| self.log.record(event));
        self.log.record(&Event::WindowClosed);
    }

    fn is_done(&self) -> bool {
        let is_redeemed = self.redeemed_since.is_some_and(|since| since.elapsed() >= CLOSE_AFTER);
        is_redeemed || is_done(self.is_sign_in, self.signed_in_since, self.closed.as_ref(), Instant::now())
    }

    /// What the window leaves for later runs: that the user is still signed in, and whether Google is the way to do it again.
    fn keep_sign_in(&mut self) {
        let login_key = format!("local:{}", self.store.login_key);
        let recorded = self.storage.get(&login_key);
        // Put aside when the window opened, and nothing said since: the store has to be asked.
        let is_unanswered = self.was_signed_in && recorded.is_null();
        let was_stuck = *self.storage.get(WITH_GOOGLE_KEY) == renewal::STUCK;
        let is_epic_open = self.store.platform == fab::FAB && *recorded == true && *self.storage.get(&sign_ins::login_key(sign_ins::epic())) != true;
        let kept = if was_right(self.store, self.was_signed_in, recorded) {
            Some((login_key.as_str(), json!(true)))
        } else if has_epics_sign_in(self.store) && *recorded == true {
            self.way_in.way(self.popups.is_with_google, was_stuck).map(|way| (WITH_GOOGLE_KEY, way.stored()))
        } else {
            None
        };
        let is_way_known = kept.as_ref().is_some_and(|(key, _)| *key == WITH_GOOGLE_KEY);
        if let Some((key, value)) = kept
            && let Err(error) = self.storage.set(key, value)
        {
            eprintln!("lootnap: could not save {key}: {error}");
        }
        // Also in Fab's window, whose word is not Epic's own.
        if is_way_known
            && let Err(error) = renewal::forget_failures(&mut self.storage)
        {
            eprintln!("lootnap: could not clear {}: {error}", renewal::FAILED_KEY);
        }
        // Whoever has just signed in at Fab most likely is at Epic too.
        for store in [is_unanswered.then_some(self.store), is_epic_open.then(sign_ins::epic)].into_iter().flatten() {
            if let Err(error) = recheck::want(&mut self.storage, store, now_ms()) {
                eprintln!("lootnap: could not have {} asked: {error}", store.platform);
            }
        }
    }

    /// The next run would say so too, but until then the tray would still ask for the link.
    fn note_link(&mut self, url: &Url) {
        if self.link_page.take_if(|page| link::is_claimed_at(page, url)).is_none() {
            return;
        }
        let attempts = link::attempts_once_linked(&self.storage).map(|attempts| (link::ATTEMPTS_KEY, attempts));
        for (key, value) in attempts.into_iter().chain([(link::LINK_PAGE_KEY, Value::Null)]) {
            if let Err(error) = self.storage.set(key, value) {
                eprintln!("lootnap: could not save {key}: {error}");
            }
        }
        self.show(Showing::Linked);
    }

    fn note_code(&mut self) {
        // The user may have taken it off the list in the main window. A file that cannot be read now is read at the next turn.
        let _ = self.storage.refresh();
        let is_redeemed = self.code.as_ref().is_some_and(|code| !code.is_waiting(&self.storage));
        if !is_redeemed {
            self.redeemed_since = None;
        } else if self.redeemed_since.is_none() {
            self.redeemed_since = Some(Instant::now());
            self.show(Showing::Redeemed);
        }
    }

    /// Upstream's script redeems it as its page loads.
    fn redeem_again(&self) {
        if let Some(code) = self.code.as_ref().filter(|code| code.is_waiting(&self.storage)) {
            let _ = self.window.navigate(code.page.clone());
        }
    }

    /// What a page says that has to do with the code this window redeems.
    fn answer_about_code(&mut self, host: &str, entry: &pages::Entry) -> Option<Value> {
        let code = self.code.as_ref()?;
        let (key, value) = match entry.kind.as_str() {
            "storageGet" if entry.key == CODES_KEY => return code.read_by(host, &self.storage),
            "storageSet" if entry.key == CODES_KEY => {
                let list = code.written_by(host, &entry.value, &self.storage)?;
                (CODES_KEY, list)
            }
            // Read twice when Lootnap was late to say that it has it.
            "message" if self.confirmed == Some((entry.page.clone(), entry.id)) => return Some(json!(true)),
            "message" if entry.message["action"] == "claimConfirmed" => {
                let message = pages::check_message(host, &entry.message).ok()?;
                (REDEEMED_KEY, codes::with_redeemed(&self.storage, &message, &entry.url))
            }
            _ => return None,
        };
        match self.storage.set(key, value) {
            Ok(_) => {
                if entry.kind == "message" {
                    self.confirmed = Some((entry.page.clone(), entry.id));
                }
                Some(json!(true))
            }
            Err(error) => {
                eprintln!("lootnap: could not save {key}: {error}");
                None
            }
        }
    }

    fn show(&mut self, showing: Showing) {
        self.showing = showing;
        let _ = self.window.set_title(&title(self.store, showing, self.site.as_deref()));
    }

    fn note_site(&mut self, url: &Url) {
        if self.site.as_deref() != https_host(url) {
            self.site = https_host(url).map(String::from);
            self.show(self.showing);
        }
    }

    fn note_sign_in(&mut self, recorded: &Value) {
        let before = self.signed_in_since;
        // Signed out once more: how the user signed in before says nothing of the next time.
        if *recorded == false && before.is_some() {
            (self.way_in, self.popups.is_with_google) = (WayIn::default(), None);
        }
        self.signed_in_since = signed_in_since(before, recorded, Instant::now());
        if self.is_sign_in && self.signed_in_since.is_some() != before.is_some() {
            self.show(if self.signed_in_since.is_some() { Showing::SignedIn } else { sign_in_to(self.store, &self.storage) });
        }
    }

    /// The page that redeems the code sent the user to sign in, and the store does not lead back to it.
    fn note_way_back(&mut self, recorded: &Value, page: &str) {
        let is_there = self.code.as_ref().is_some_and(|code| code.page.as_str() == page);
        if is_way_back(&mut self.is_signed_out_here, recorded, is_there) {
            self.redeem_again();
        }
    }

    /// The scripts' own storage keys, and nothing for a message: no background runs here. An entry read twice does
    /// no harm, since a write only sets the same value again.
    fn answer(&mut self, page: &Url, entry: &pages::Entry) -> Value {
        let host = pages::entry_host(page, &entry.url).unwrap_or_default();
        let mut value = Value::Null;
        if let Some(answer) = self.answer_about_code(&host, entry) {
            value = answer;
        } else if entry.kind == "storageGet" && pages::may_read(&host, &entry.key) {
            value = self.storage.get(&entry.key).clone();
        } else if entry.kind == "storageSet" && pages::may_write(&host, &entry.key, &entry.value) {
            if entry.key == sign_ins::login_key(self.store) {
                self.hear(&entry.value, &entry.url);
            } else if let Err(error) = self.storage.set(&entry.key, entry.value.clone()) {
                eprintln!("lootnap: could not save {}: {error}", entry.key);
            }
        }
        json!({ "kind": "answer", "answer": { "page": entry.page, "id": entry.id, "value": value } })
    }

    /// The store's word on whether the user is signed in, from its page at `address`.
    fn hear(&mut self, recorded: &Value, address: &str) {
        record(self.store, recorded, &mut self.storage, now_ms());
        self.note_sign_in(recorded);
        self.note_way_back(recorded, address);
    }

    fn observe(&mut self, raw: &str) {
        let Some(probe) = attempts::parse_probe(raw) else {
            return;
        };
        // Not while the user is at a popup.
        let may_sign_in = (self.is_sign_in || self.was_signed_out || self.is_signed_out_here) && !self.popups.is_any_open();
        self.way_in.note_page(&probe.page, may_sign_in, Instant::now());
        // The rest is about Epic's own window.
        if self.store.platform != attempts::EPIC {
            return;
        }
        if self.user_agent.as_ref() != Some(&probe.user_agent) {
            self.log.record(&Event::UserAgent { value: probe.user_agent.clone() });
            self.user_agent = Some(probe.user_agent);
        }
        let (address, now) = (format!("{}{}", probe.page.origin, probe.page.path), now_ms());
        if is_first_word(&probe.page, self.signed_in_since) {
            self.hear(&json!(true), &address);
        }
        let events = self.tracker.observe(probe.page, now);
        events.iter().for_each(|event| self.log.record(event));
        note_checkout(&events, &address, now, &mut self.storage, &self.data_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(id: &str) -> &'static Store {
        UPSTREAM.stores.iter().find(|store| store.id == id).unwrap()
    }

    #[test]
    fn signing_in_switches_the_store_on_as_upstreams_popup_does() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        turn_on(store("prime"), &mut storage);
        assert_eq!(storage.get("local:primeGamingCheck"), true);
        assert_eq!(storage.get("local:primeGamingClaimEpic"), true);
        assert_eq!(storage.get("local:primeGamingClaimGog"), &Value::Null);
        turn_on(store("gog"), &mut storage);
        turn_on(store("prime"), &mut storage);
        assert_eq!(storage.get("local:primeGamingClaimGog"), true);
        assert_eq!(storage.get("local:indieGalaCheck"), &Value::Null);
        turn_on(store("epic"), &mut storage);
        assert_eq!(storage.get("local:fabCheck"), &Value::Null, "Fab's own switch only");
        turn_on(store("fab"), &mut storage);
        assert_eq!(storage.get("local:fabCheck"), true);
    }

    #[test]
    fn signing_in_again_leaves_what_the_user_chose() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        for (id, own, unticked) in [("indiegala", "indieGalaCheck", "indieGalaWheelCheck"), ("prime", "primeGamingCheck", "primeGamingClaimEpic")] {
            storage.set(&format!("local:{own}"), json!(false)).unwrap();
            storage.set(&format!("local:{unticked}"), json!(false)).unwrap();
            turn_on(store(id), &mut storage);
            assert_eq!(storage.get(&format!("local:{own}")), true);
            assert_eq!(storage.get(&format!("local:{unticked}")), false, "{unticked}");
        }
    }

    #[test]
    fn fab_shows_up_in_a_choice_of_stores_from_before_it() {
        let lists = ["local:visiblePlatforms", "local:claimedVisiblePlatforms"];
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        turn_on(store("fab"), &mut storage);
        assert!(lists.iter().all(|list| storage.get(list).is_null()), "nothing chosen: all are shown");

        storage.set("local:fabCheck", json!(false)).unwrap();
        storage.set(lists[0], json!(["Epic Games", "Steam"])).unwrap();
        storage.set(lists[1], json!(["GOG", "Fab"])).unwrap();
        turn_on(store("fab"), &mut storage);
        assert_eq!(storage.get(lists[0]), &json!(["Epic Games", "Steam", "Fab"]));
        assert_eq!(storage.get(lists[1]), &json!(["GOG", "Fab"]));

        storage.set(lists[0], json!(["Steam"])).unwrap();
        turn_on(store("fab"), &mut storage);
        assert_eq!(storage.get(lists[0]), &json!(["Steam"]), "it was on, and the user has hidden it since");
        turn_on(store("gog"), &mut storage);
        assert_eq!(storage.get(lists[0]), &json!(["Steam"]), "the older stores were there to choose");

        let source = include_str!("../upstream/wxt-dev-wxt/entrypoints/utils/platformFilter.ts");
        assert!(lists.iter().all(|list| source.contains(&format!("\"{}\"", &list["local:".len()..]))));
    }

    #[test]
    fn prime_gaming_brings_no_games_for_epic_while_epic_is_switched_off() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set("local:epicCheck", json!(false)).unwrap();
        turn_on(store("prime"), &mut storage);
        assert_eq!(storage.get("local:primeGamingCheck"), true);
        assert_eq!(storage.get("local:primeGamingClaimEpic"), &Value::Null);
    }

    #[test]
    fn opening_a_sign_in_window_forgets_only_that_stores_signed_in() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set("local:indieGalaLoggedIn", json!(true)).unwrap();
        storage.set("local:epicLoggedIn", json!(true)).unwrap();
        storage.set("local:steamLoggedIn", json!(false)).unwrap();
        forget_sign_in(store("steam"), &mut storage);
        assert_eq!(storage.get("local:steamLoggedIn"), false, "the tray still asks for the sign-in");
        forget_sign_in(store("indiegala"), &mut storage);
        assert_eq!(storage.get("local:indieGalaLoggedIn"), &Value::Null);
        assert_eq!(storage.get("local:epicLoggedIn"), true);
    }

    #[test]
    fn after_a_sign_in_on_the_way_the_code_is_tried_again_once() {
        let mut is_signed_out = false;
        assert!(!is_way_back(&mut is_signed_out, &json!(true), false), "signed in all along: the script is at it");
        assert!(!is_way_back(&mut is_signed_out, &json!(false), true));
        assert!(!is_way_back(&mut is_signed_out.clone(), &json!(true), true), "loaded again by the store itself");
        assert!(is_way_back(&mut is_signed_out, &json!(true), false));
        assert!(!is_way_back(&mut is_signed_out, &json!(true), false));
    }

    #[test]
    fn a_window_that_heard_nothing_new_leaves_epic_signed_in() {
        assert!(was_right(store("epic"), true, &Value::Null));
        assert!(!was_right(store("epic"), true, &json!(false)), "its page said otherwise");
        assert!(!was_right(store("epic"), false, &Value::Null), "nobody ever said so");
        assert!(!was_right(store("steam"), true, &Value::Null), "nothing would ever correct it");
    }

    #[test]
    fn signing_in_to_fab_says_how_epic_is_signed_in() {
        let ids: Vec<&str> = UPSTREAM.stores.iter().filter(|store| has_epics_sign_in(store)).map(|store| store.id.as_str()).collect();
        assert_eq!(ids, ["epic", "fab"]);
    }

    #[test]
    fn switching_a_store_on_by_its_window_has_it_asked() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        turn_on(store("gog"), &mut storage);
        turn_on(store("epic"), &mut storage);
        assert!(recheck::is_wanted(&storage, store("gog")));
        assert!(!recheck::is_wanted(&storage, store("epic")), "it was on");
    }

    #[test]
    fn epics_header_has_its_word_also_when_it_comes_late() {
        let page = |origin: &str, signed_in: Option<bool>| -> PageState {
            serde_json::from_value(json!({ "origin": origin, "path": "(other)", "signed_in": signed_in, "security_check": false, "captcha": false, "owned": 0 })).unwrap()
        };
        let epics = "https://store.epicgames.com";
        assert!(is_first_word(&page(epics, Some(true)), None));
        assert!(!is_first_word(&page(epics, Some(true)), Some(Instant::now())), "upstream's script was first");
        assert!(!is_first_word(&page(epics, Some(false)), None) && !is_first_word(&page(epics, None), None));
        assert!(!is_first_word(&page("https://www.epicgames.com", Some(true)), None));
    }

    #[test]
    fn a_word_in_a_stores_window_is_kept_with_all_that_belongs_to_it() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set(renewal::FAILED_KEY, json!(2)).unwrap();
        record(store("epic"), &json!(true), &mut storage, 5000);
        assert_eq!((storage.get("local:epicLoggedIn"), storage.get(sign_ins::SEEN_KEY)), (&json!(true), &json!({ "epic": 5000 })));
        assert_eq!(storage.get(renewal::FAILED_KEY), &Value::Null);
        record(store("epic"), &json!(false), &mut storage, 6000);
        record(store("epic"), &json!(false), &mut storage, 7000);
        assert_eq!((storage.get("local:epicLoggedIn"), storage.get(sign_ins::SEEN_KEY)), (&json!(false), &Value::Null));
        assert_eq!(storage.get("local:epicSignOuts").as_array().unwrap().len(), 1, "one sign-out");
    }

    #[test]
    fn the_badge_goes_unless_the_store_is_still_signed_out() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set(BADGE_KEY, json!("!")).unwrap();
        storage.set("local:epicLoggedIn", json!(true)).unwrap();
        storage.set("local:steamLoggedIn", json!(false)).unwrap();
        storage.set("local:primeGamingLoggedIn", json!(false)).unwrap();
        forget_problem(store("steam"), &mut storage);
        assert_eq!(storage.get(BADGE_KEY), "!");
        forget_problem(store("epic"), &mut storage);
        assert_eq!(storage.get(BADGE_KEY), &Value::Null, "the tray says by itself that Steam is signed out");
        storage.set(BADGE_KEY, json!("!")).unwrap();
        forget_problem(store("prime"), &mut storage);
        assert_eq!((storage.get(BADGE_KEY), storage.get("local:primeGamingLoggedIn")), (&Value::Null, &Value::Null));
    }

    #[test]
    fn prime_gamings_signed_in_stays_after_its_window() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set(BADGE_KEY, json!("!")).unwrap();
        storage.set("local:primeGamingLoggedIn", json!(true)).unwrap();
        forget_problem(store("prime"), &mut storage);
        assert_eq!((storage.get(BADGE_KEY), storage.get("local:primeGamingLoggedIn")), (&Value::Null, &json!(true)));
    }

    #[test]
    fn a_title_says_what_to_do_in_the_window() {
        let of = |id: &str, showing| title(store(id), showing, None);
        let sign_in = |id: &str| of(id, Showing::SignIn);
        assert_eq!(sign_in("epic"), "Sign in to Epic Games with your email and password, and tick \"Remember me\" if you see it: with Google, Epic signs you out after 8 hours");
        assert_eq!(sign_in("fab"), "Sign in to Fab with your Epic Games email and password, and tick \"Remember me\" if you see it");
        assert_eq!(sign_in("steam"), "Sign in to Steam with your account name and password, and tick \"Remember me\"");
        assert_eq!(sign_in("gog"), "Choose Sign in on GOG's page, then use your email and password");
        assert_eq!(sign_in("indiegala"), "Sign in to IndieGala with Google, or with your email and password");
        assert_eq!(sign_in("prime"), "Choose Sign in on Amazon's page, use your email and password, and tick \"Keep me signed in\"");
        assert_eq!(of("epic", Showing::SignedIn), "Signed in to Epic Games. This window closes by itself.");
        assert_eq!(of("epic", Showing::Store), "Epic Games (Lootnap)");
        assert!(of("prime", Showing::Link).starts_with("Click \"Get game\""));
        assert_eq!(of("prime", Showing::Linked), "Your Epic account is linked. You can close this window.");
    }

    #[test]
    fn a_title_leaves_google_out_once_epic_wants_a_code_with_it() {
        let titled = |id: &str, known: Value| {
            let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
            storage.keep_nothing();
            storage.set(WITH_GOOGLE_KEY, known).unwrap();
            title(store(id), sign_in_to(store(id), &storage), None)
        };
        let without = "Sign in to Epic Games with your email and password, and tick \"Remember me\" if you see it: with Google, Epic may want a code each time";
        assert_eq!(titled("epic", json!("code")), without);
        for known in [json!(true), json!(false), Value::Null] {
            assert_eq!(titled("epic", known.clone()), title(store("epic"), Showing::SignIn, None), "{known}");
        }
        assert_eq!(titled("fab", json!("code")), title(store("fab"), Showing::SignIn, None));
    }

    #[test]
    fn a_title_starts_with_the_site_that_asks_for_the_password() {
        let title = title(store("steam"), Showing::SignIn, Some("store.steampowered.com"));
        assert!(title.starts_with("store.steampowered.com - Sign in to Steam"), "{title}");
    }

    #[test]
    fn a_sign_in_window_closes_once_the_store_has_said_signed_in_for_a_while() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let (yes, no) = (json!(true), json!(false));
        let is_open_done = |since, now| is_done(true, since, None, now);
        assert!(!is_open_done(None, at(3600)), "nothing recorded");

        let since = signed_in_since(None, &yes, at(0));
        assert!(!is_open_done(since, at(4)), "the cookies may not be written yet");
        assert!(is_open_done(since, at(5)));
        assert!(!is_done(false, since, None, at(3600)), "\"Open store\" stays open");
        assert_eq!(signed_in_since(since, &yes, at(3)), since, "the next page says so too, which starts no new wait");

        let since = signed_in_since(since, &no, at(4));
        assert!(!is_open_done(since, at(60)), "signed out after all");
        let since = signed_in_since(since, &yes, at(60));
        assert!(!is_open_done(since, at(64)));
        assert!(is_open_done(since, at(65)));
    }

    #[test]
    fn a_window_the_user_closed_ends_once_its_page_was_read_and_the_cookies_are_written() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        for is_sign_in in [true, false] {
            let is_done = |since, is_read, now| is_done(is_sign_in, since, Some(&Closed { at: at(10), is_read }), now);
            assert!(!is_done(None, false, at(10)), "the page may have a sign-in to tell");
            assert!(is_done(None, true, at(10)), "it had none");
            assert!(is_done(None, false, at(11)), "it hangs");
            assert!(!is_done(Some(at(10)), true, at(14)), "signed in just before");
            assert!(is_done(Some(at(10)), true, at(15)));
            assert!(is_done(Some(at(10)), false, at(15)), "it hangs after that");
            assert!(!is_done(Some(at(2)), false, at(10)), "the page may take it back");
            assert!(is_done(Some(at(2)), true, at(10)), "signed in long ago");
        }
    }

    #[test]
    fn a_sign_in_while_looking_around_counts_too() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        let epic = store("epic");
        assert!(is_about_sign_in(true, false, epic, &storage));
        storage.set("local:epicLoggedIn", json!(false)).unwrap();
        assert!(!is_about_sign_in(false, true, epic, &storage), "still signed out");
        storage.set("local:epicLoggedIn", json!(true)).unwrap();
        assert!(is_about_sign_in(false, true, epic, &storage));
        assert!(!is_about_sign_in(false, false, epic, &storage), "the problem is another one");
    }

    #[test]
    fn a_new_sign_in_to_prime_gaming_may_have_prime() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set("local:primeGamingHasPrime", json!(false)).unwrap();
        forget_problem(store("prime"), &mut storage);
        assert_eq!(storage.get("local:primeGamingHasPrime"), false, "not signed in");
        storage.set("local:primeGamingLoggedIn", json!(true)).unwrap();
        storage.set("local:epicLoggedIn", json!(true)).unwrap();
        forget_problem(store("epic"), &mut storage);
        assert_eq!(storage.get("local:primeGamingHasPrime"), false, "another store");
        forget_problem(store("prime"), &mut storage);
        assert_eq!(storage.get("local:primeGamingHasPrime"), &Value::Null);
    }

    #[test]
    fn a_claim_by_hand_settles_the_game_and_counts_as_a_checkout() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-by-hand-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data_dir);
        let mut storage = Storage::open(data_dir.join("storage.json")).unwrap();
        let mut pending = Pending::default();
        pending.needs_user("p/some-game", "Some Game", None, true, 0);
        pending.needs_user("p/other-game", "Other Game", None, true, 0);
        pending.save(&data_dir).unwrap();
        let waiting = || Pending::read(&data_dir).games.into_keys().collect::<Vec<_>>();
        let mut tracker = Tracker::default();
        let mut see = |checkout_path: Value, owned: u32, now: u64| {
            let page = json!({
                "origin": "https://store.epicgames.com", "path": "/en-US/p/some-game", "signed_in": true, "security_check": false,
                "captcha": false, "checkout_path": checkout_path, "order": null, "done": null, "owned": owned, "user_agent": "UA",
            });
            let page = attempts::parse_probe(&json!(page.to_string()).to_string()).unwrap().page;
            let address = format!("{}{}", page.origin, page.path);
            note_checkout(&tracker.observe(page, now), &address, now, &mut storage, &data_dir);
            storage.get(LAST_EPIC_CHECKOUT_KEY).clone()
        };
        assert_eq!(see(Value::Null, 0, 1000), Value::Null);
        assert_eq!(see(json!("/purchase"), 0, 2000), 2000);
        assert_eq!(waiting(), ["p/other-game", "p/some-game"], "not claimed yet");
        assert_eq!(see(Value::Null, 1, 3000), 2000, "when it started");
        assert_eq!(waiting(), ["p/other-game"]);
        std::fs::remove_dir_all(&data_dir).unwrap();
    }

    #[test]
    fn prime_gaming_signs_in_on_the_users_own_luna_site() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set("local:primeGamingRegionalHost", json!("luna.amazon.de")).unwrap();
        assert_eq!(sign_in_url(store("prime"), &storage).as_str(), "https://luna.amazon.de/claims/home");
        assert_eq!(sign_in_url(store("gog"), &storage).as_str(), store("gog").login_url);
        assert_eq!(page_url(store("gog"), &storage), sign_in_url(store("gog"), &storage));
        assert_eq!(sign_in_url(store("fab"), &storage).as_str(), "https://www.fab.com/login");
        assert_eq!(page_url(store("fab"), &storage).as_str(), "https://www.fab.com/limited-time-free");
        storage.set("local:primeGamingRegionalHost", json!("evil.example")).unwrap();
        assert_eq!(sign_in_url(store("prime"), &storage).as_str(), store("prime").login_url);
    }
}
