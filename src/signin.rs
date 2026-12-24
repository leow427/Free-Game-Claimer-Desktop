//! `fgcd signin <store>`: the store's own sign-in page in a window, in a process of its own that ends with the
//! window. FGCD never sees the password. Upstream's scripts run in it only to record whether the store is signed in,
//! and once they do, it closes by itself.
//! `fgcd open <store>` is the same window to look around in, which stays open and changes no settings: the sign-in page
//! sends a signed-in user on to the store. On Epic the user may also claim by hand in it, which the attempt log follows. For Prime Gaming it opens on the offer to link the Epic account at, while that is
//! needed (src/claim/link.rs).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::{Manager, RunEvent, Url, WebviewWindow, WindowEvent};

use crate::attempts::{self, Event, Log, Tracker, now_ms};
use crate::claim::link;
use crate::pages;
use crate::storage::{BADGE_KEY, Storage};
use crate::store_window::{self, Handle, PageEvent};
use crate::tray;
use crate::upstream::{Store, UPSTREAM, https_host, store_host};

const WINDOW: &str = "signin";
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Claim runs wait for the window to close, so one left open must not hold them up for good.
const TIME_LIMIT: Duration = Duration::from_secs(60 * 60);
/// They redeem codes, which is a claim run's work.
const REDEEM_SCRIPTS: [&str; 2] = ["microsoft", "legacygames"];

/// How long the store has to say "signed in" before the window closes: cookies are written up to 5 s late.
const CLOSE_AFTER: Duration = Duration::from_secs(5);

/// What the window is there for at the moment, for its title.
#[derive(Clone, Copy)]
enum Showing {
    SignIn,
    SignedIn,
    Store,
    /// The offer to link the Epic account at.
    Link,
    Linked,
}

enum SigninEvent {
    Page(PageEvent),
    Probed(String),
    Popup(Url),
    Closed,
}

pub fn run(context: tauri::Context, store: &'static Store, is_sign_in: bool, data_dir: &Path, log: Log, mut storage: Storage) -> ! {
    if is_sign_in {
        turn_on(store, &mut storage);
        forget_sign_in(store, &mut storage);
    }
    let link_page = if !is_sign_in && store.id == "prime" { link::page(&storage) } else { None };
    let url = link_page.clone().unwrap_or_else(|| sign_in_url(store, &storage));
    let data_dir = data_dir.to_path_buf();
    let (events, received) = mpsc::channel();
    let closed = events.clone();
    let app = tauri::Builder::default()
        .setup(move |app| {
            // The Dock icon is the way back to a window that got covered or minimized.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Regular);
            let handle = Handle::new();
            let scripts: Vec<Value> = UPSTREAM
                .scripts
                .iter()
                .filter(|script| script.platform == store.platform && !REDEEM_SCRIPTS.contains(&script.id.as_str()))
                .map(|script| script.registration())
                .collect();
            let showing = match &link_page {
                _ if is_sign_in => Showing::SignIn,
                Some(_) => Showing::Link,
                None => Showing::Store,
            };
            let site = https_host(&url).map(String::from);
            let options = store_window::Options {
                label: WINDOW,
                title: &title(store, showing, https_host(&url)),
                url,
                is_visible: true,
                is_dry_run: false,
                asks_sign_in: store.id == "prime",
                handle: &handle,
                scripts: &scripts,
            };
            let (popups, pages) = (events.clone(), events.clone());
            // "Sign in with Google" and the like open a popup.
            let (opener, count) = (app.handle().clone(), AtomicU32::new(0));
            let on_popup = move |url, features| {
                let _ = popups.send(SigninEvent::Popup(url));
                let label = format!("{}{}", store_window::POPUP_PREFIX, count.fetch_add(1, Ordering::Relaxed));
                store_window::open_popup(&opener, WINDOW, &label, features)
            };
            let on_event = move |event| {
                let _ = pages.send(SigninEvent::Page(event));
            };
            let window = store_window::open(app.handle(), options, on_popup, on_event)?;
            let app = app.handle().clone();
            std::thread::spawn(move || {
                let mut signin = Signin { store, is_sign_in, showing, site, link_page, data_dir, log, storage, window, handle, events, tracker: Tracker::default(), user_agent: None, signed_in_since: None };
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| signin.run(&received)));
                app.exit(i32::from(done.is_err()));
            });
            // The limit above needs the app to answer, which it does not while a page's file dialog is open.
            std::thread::spawn(|| {
                std::thread::sleep(TIME_LIMIT + Duration::from_secs(5 * 60));
                let _ = writeln!(std::io::stderr(), "fgcd: the store window did not end by itself");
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
                store_window::show(&window);
            }
        }
        RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } if label == WINDOW => {
            let _ = closed.send(SigninEvent::Closed);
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
        // Without the tick some stores forget the user within a day. GOG and IndieGala have none.
        Showing::SignIn => match store.id.as_str() {
            "steam" => "Sign in to Steam with your account name and password, and tick \"Remember me\"".into(),
            "gog" => "Choose Sign in on GOG's page, then use your email and password".into(),
            "indiegala" => "Sign in to IndieGala with your email and password".into(),
            "prime" => "Choose Sign in on Amazon's page, use your email and password, and tick \"Keep me signed in\"".into(),
            _ => format!("Sign in to {name} with your email and password, and tick \"Remember me\""),
        },
        Showing::SignedIn => return format!("Signed in to {name}. This window closes by itself."),
        Showing::Store => format!("{name} (Free Game Claimer Desktop)"),
        Showing::Link => "Click \"Get game\", then agree on Epic's page to link your Epic account".into(),
        Showing::Linked => return "Your Epic account is linked. You can close this window.".into(),
    };
    site.map_or(what.clone(), |site| format!("{site} - {what}"))
}

/// Since when the store has said that the user is signed in, now that its page `recorded` whether they are.
fn signed_in_since(before: Option<Instant>, is_sign_in: bool, recorded: &Value, now: Instant) -> Option<Instant> {
    (is_sign_in && *recorded == true).then(|| before.unwrap_or(now))
}

fn is_done(signed_in_since: Option<Instant>, now: Instant) -> bool {
    signed_in_since.is_some_and(|since| now.duration_since(since) >= CLOSE_AFTER)
}

/// Signing in also switches a store on, for whoever starts from the tray: upstream leaves all but Epic and Steam off. These are the switches its popup would turn on.
fn turn_on(store: &Store, storage: &mut Storage) {
    let toggles = if *storage.get("local:gogCheck") == true { &store.toggles_with_gog } else { &store.toggles };
    for toggle in toggles {
        if let Err(error) = storage.set(&format!("local:{toggle}"), json!(true)) {
            eprintln!("fgcd: could not switch {} on: {error}", store.platform);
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
        eprintln!("fgcd: could not clear {login_key}: {error}");
    }
}

/// Only a run records these again, so they would stay in the tray after the sign-in they asked for: upstream's "!",
/// and "signed out" for Prime Gaming, whose page may not have said otherwise before the window closed.
fn forget_problem(store: &Store, storage: &mut Storage) {
    let login_key = format!("local:{}", store.login_key);
    let forgotten: &[&str] = match storage.get(&login_key) {
        Value::Bool(true) => &[BADGE_KEY],
        _ if store.id == "prime" => &[&login_key, BADGE_KEY],
        _ => &[],
    };
    for key in forgotten {
        if let Err(error) = storage.set(key, Value::Null) {
            eprintln!("fgcd: could not clear {key}: {error}");
        }
    }
}

/// utils/loginUrls.ts, storeLoginUrl: Prime Gaming's on the user's own Luna site once a run found it.
pub fn sign_in_url(store: &Store, storage: &Storage) -> Url {
    let regional = storage.get("local:primeGamingRegionalHost").as_str().map(|host| format!("https://{host}/claims/home"));
    let address = regional.filter(|address| store.id == "prime" && store_host(address).is_some());
    address.as_ref().unwrap_or(&store.login_url).parse().expect("upstream's sign-in addresses are valid")
}

struct Signin {
    store: &'static Store,
    /// Not so for a window only opened to look around.
    is_sign_in: bool,
    /// The offer whose claim here shows that the Epic account is linked.
    link_page: Option<Url>,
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
}

impl Signin {
    fn run(&mut self, received: &Receiver<SigninEvent>) {
        let store = self.store.platform.clone();
        self.log.record(&if self.is_sign_in { Event::SigninOpened { store } } else { Event::StoreOpened { store } });
        let started = Instant::now();
        let mut polled_at = None;
        let mut acks = Vec::new();
        let mut answers = Vec::new();
        while started.elapsed() < TIME_LIMIT && !is_done(self.signed_in_since, Instant::now()) {
            if polled_at.is_none_or(|at: Instant| at.elapsed() >= POLL_INTERVAL) {
                polled_at = Some(Instant::now());
                let events = self.events.clone();
                self.handle.exchange(&self.window, &acks, &answers, move |event| {
                    let _ = events.send(SigninEvent::Page(event));
                });
                answers.clear();
                store_window::close_finished_popups(self.window.app_handle());
                if tray::take_request(&self.data_dir, tray::SIGN_IN_REQUEST) {
                    store_window::show_with_popups(&self.window);
                }
                if self.store.platform == attempts::EPIC {
                    let events = self.events.clone();
                    let _ = self.window.eval_with_callback(attempts::PROBE, move |raw| {
                        let _ = events.send(SigninEvent::Probed(raw));
                    });
                }
            }
            match received.recv_timeout(POLL_INTERVAL) {
                Ok(SigninEvent::Page(PageEvent::Exchanged(raw))) => {
                    let Some(exchange) = pages::parse_exchange(&raw, pages::MAX_STORE_BYTES) else {
                        continue;
                    };
                    self.note_site(&exchange.url);
                    self.note_link(&exchange.url);
                    if let Some(reply) = exchange.reply {
                        acks = reply.entries.iter().map(|entry| (entry.page.clone(), entry.id)).collect();
                        answers = reply.entries.iter().map(|entry| self.answer(&exchange.url, entry)).collect();
                    }
                }
                Ok(SigninEvent::Probed(raw)) => self.observe(&raw),
                // Only the origin: a sign-in address carries tokens.
                Ok(SigninEvent::Popup(url)) => self.log.record(&Event::Popup { origin: url.origin().ascii_serialization() }),
                Ok(SigninEvent::Page(_)) | Err(RecvTimeoutError::Timeout) => {}
                Ok(SigninEvent::Closed) | Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        if self.is_sign_in {
            forget_problem(self.store, &mut self.storage);
        }
        self.tracker.close().iter().for_each(|event| self.log.record(event));
        self.log.record(&Event::WindowClosed);
    }

    /// The next run would say so too, but until then the tray would still ask for the link.
    fn note_link(&mut self, url: &Url) {
        if self.link_page.take_if(|page| link::is_claimed_at(page, url)).is_none() {
            return;
        }
        let attempts = link::attempts_once_linked(&self.storage).map(|attempts| (link::ATTEMPTS_KEY, attempts));
        for (key, value) in attempts.into_iter().chain([(link::LINK_PAGE_KEY, Value::Null)]) {
            if let Err(error) = self.storage.set(key, value) {
                eprintln!("fgcd: could not save {key}: {error}");
            }
        }
        self.show(Showing::Linked);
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
        self.signed_in_since = signed_in_since(before, self.is_sign_in, recorded, Instant::now());
        if self.signed_in_since.is_some() != before.is_some() {
            self.show(if self.signed_in_since.is_some() { Showing::SignedIn } else { Showing::SignIn });
        }
    }

    /// The scripts' own storage keys, and nothing for a message: no background runs here. An entry read twice does
    /// no harm, since a write only sets the same value again.
    fn answer(&mut self, page: &Url, entry: &pages::Entry) -> Value {
        let host = pages::entry_host(page, &entry.url).unwrap_or_default();
        let mut value = Value::Null;
        if entry.kind == "storageGet" && pages::may_read(&host, &entry.key) {
            value = self.storage.get(&entry.key).clone();
        } else if entry.kind == "storageSet" && pages::may_write(&host, &entry.key, &entry.value) {
            if let Err(error) = self.storage.set(&entry.key, entry.value.clone()) {
                eprintln!("fgcd: could not save {}: {error}", entry.key);
            }
            if entry.key.strip_prefix("local:") == Some(&self.store.login_key) {
                self.note_sign_in(&entry.value);
            }
        }
        json!({ "kind": "answer", "answer": { "page": entry.page, "id": entry.id, "value": value } })
    }

    fn observe(&mut self, raw: &str) {
        let Some(probe) = attempts::parse_probe(raw) else {
            return;
        };
        if self.user_agent.as_ref() != Some(&probe.user_agent) {
            self.log.record(&Event::UserAgent { value: probe.user_agent.clone() });
            self.user_agent = Some(probe.user_agent);
        }
        self.tracker.observe(probe.page, now_ms()).iter().for_each(|event| self.log.record(event));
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
        let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
        storage.keep_nothing();
        turn_on(store("prime"), &mut storage);
        assert_eq!(storage.get("local:primeGamingCheck"), true);
        assert_eq!(storage.get("local:primeGamingClaimEpic"), true);
        assert_eq!(storage.get("local:primeGamingClaimGog"), &Value::Null);
        turn_on(store("gog"), &mut storage);
        turn_on(store("prime"), &mut storage);
        assert_eq!(storage.get("local:primeGamingClaimGog"), true);
        assert_eq!(storage.get("local:indieGalaCheck"), &Value::Null);
    }

    #[test]
    fn opening_a_sign_in_window_forgets_only_that_stores_signed_in() {
        let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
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
    fn the_badge_goes_unless_the_store_is_still_signed_out() {
        let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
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
        let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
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
        assert_eq!(sign_in("epic"), "Sign in to Epic Games with your email and password, and tick \"Remember me\"");
        assert_eq!(sign_in("steam"), "Sign in to Steam with your account name and password, and tick \"Remember me\"");
        assert_eq!(sign_in("gog"), "Choose Sign in on GOG's page, then use your email and password");
        assert_eq!(sign_in("indiegala"), "Sign in to IndieGala with your email and password");
        assert_eq!(sign_in("prime"), "Choose Sign in on Amazon's page, use your email and password, and tick \"Keep me signed in\"");
        assert_eq!(of("epic", Showing::SignedIn), "Signed in to Epic Games. This window closes by itself.");
        assert_eq!(of("epic", Showing::Store), "Epic Games (Free Game Claimer Desktop)");
        assert!(of("prime", Showing::Link).starts_with("Click \"Get game\""));
        assert_eq!(of("prime", Showing::Linked), "Your Epic account is linked. You can close this window.");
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
        assert!(!is_done(None, at(3600)), "nothing recorded");

        let since = signed_in_since(None, true, &yes, at(0));
        assert!(!is_done(since, at(4)), "the cookies may not be written yet");
        assert!(is_done(since, at(5)));
        assert_eq!(signed_in_since(since, true, &yes, at(3)), since, "the next page says so too, which starts no new wait");

        let since = signed_in_since(since, true, &no, at(4));
        assert!(!is_done(since, at(60)), "signed out after all");
        let since = signed_in_since(since, true, &yes, at(60));
        assert!(!is_done(since, at(64)));
        assert!(is_done(since, at(65)));

        assert_eq!(signed_in_since(None, false, &yes, at(0)), None, "\"Open store\" stays open");
    }

    #[test]
    fn prime_gaming_signs_in_on_the_users_own_luna_site() {
        let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set("local:primeGamingRegionalHost", json!("luna.amazon.de")).unwrap();
        assert_eq!(sign_in_url(store("prime"), &storage).as_str(), "https://luna.amazon.de/claims/home");
        assert_eq!(sign_in_url(store("gog"), &storage).as_str(), store("gog").login_url);
        storage.set("local:primeGamingRegionalHost", json!("evil.example")).unwrap();
        assert_eq!(sign_in_url(store("prime"), &storage).as_str(), store("prime").login_url);
    }
}
