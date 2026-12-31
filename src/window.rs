//! `lootnap window`: the main window, upstream's popup (page/window.ts), in a process of its own that ends with it, so the
//! tray app stays without a webview. This side is the browser around the popup: storage, links and its messages.
//!
//! The tray starts it and holds both ends: a line on standard output is a click for the tray (`Tray::click`), a line on
//! standard input is a `Word`, and the end of standard input closes the window. In the container it has no window: the page is then
//! in the user's browsers (src/web.rs), as often as they open it.
//!
//! On a computer that is connected to a server the same window shows that server's Lootnap (src/server/window.rs), and it changes
//! from one to the other while it is open.

use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tauri::http::{Response, header};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::window::Color;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalRect, PhysicalSize, RunEvent, Theme, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::attempts::{self, now_ms};
use crate::claim::codes::{self, Redeemable};
use crate::claim::fab::FAB;
use crate::claim::{course, link};
use crate::claim::recheck::{self, Asking, CHECKING_KEY, UNCONFIRMED_KEY, Visits};
use crate::claim::sign_ins;
use crate::extension::{extension_key, is_permitted, respond, uses_indiegala};
use crate::schedule::{self, ALARMS_KEY, Alarm};
use crate::signin::sign_in_url;
use crate::server::window::ServerPage;
use crate::storage::{BADGE_KEY, Change, INSTALLED_KEY, LAST_RUN_KEY, Storage, write_private};
use crate::store_window::{self, SCHEME};
use crate::tray::{CAME_BACK, OPENED, View, unreadable_text};
use crate::upstream::{Store, UPSTREAM, https_host, store_host};
use crate::{autostart, container, news, notify, report, server, tray};

/// From the tray.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[expect(clippy::large_enum_variant, reason = "a few a minute, and none is kept")]
pub enum Word {
    /// Come to the front.
    Show,
    /// The same, with the form for a bug report open.
    Report,
    /// The same, for a click that opens a store's window of the server's. It may be there already, behind another.
    Store,
    State(State),
    /// What the gift box's menu shows. Only for the container's page, where there is no gift box.
    Menu(View),
    /// What became of a click in the window, for the user.
    Say(String),
    /// A run the user started is over. The window has shown how it ended, but may be covered.
    Finished,
    /// This computer has been connected to a server, or is no longer.
    Connection,
}

/// What the tray's one claim run or sign-in window is doing.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub is_busy: bool,
    pub is_claiming: bool,
    /// The store whose sign-in window is open, by its id.
    pub signing_in: Option<String>,
    /// None where there is no such thing (src/autostart.rs).
    pub starts_at_login: Option<bool>,
    pub asking: Asking,
}

pub const WINDOW: &str = "main";
const TITLE: &str = "Lootnap";
/// Its own files, the games' images from the stores and the inbox for bug reports (page/window-report.tsx), nothing else;
/// `blob:` is the Claimed tab's CSV.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' https:; connect-src 'self' blob: https://formspree.io/f/mjyyanzn";
/// The page's cache of game images, apart from the stores' sessions, which only one process may have open.
pub const PROFILE: [u8; 16] = *b"lootnap's window";
/// See `MainWindow::show_unreadable`.
const UNREADABLE_AFTER: Duration = Duration::from_secs(2);
const REFRESH_INTERVAL: Duration = Duration::from_millis(250);
/// In the container, with the page open nowhere.
const UNWATCHED_INTERVAL: Duration = Duration::from_secs(5);
/// Between two looks at the container's desktop while it may have a window.
const DESKTOP_INTERVAL: Duration = Duration::from_millis(500);
/// The popup's own background, so that nothing flashes before the page is there.
pub const BACKGROUND: Color = Color(0x1f, 0x20, 0x23, 0xff);
/// The tray's word for it, not storage's: a run that was killed leaves that set.
pub const IS_CLAIMING_KEY: &str = "local:isClaiming";
/// For the switch of page/window-start-at-login.tsx. Not in storage either: the system has it.
pub const STARTS_AT_LOGIN_KEY: &str = "lootnap:startsAtLogin";

pub const REPOSITORY: &str = "https://github.com/leow427/Lootnap";
// shortcut: shows the profile until GitHub Sponsors is on for the account, change it if donations go elsewhere.
const DONATE_URL: &str = "https://github.com/sponsors/leow427";

type Reply = Box<dyn FnOnce(Result<Value, String>) + Send>;

#[allow(clippy::large_enum_variant, reason = "a few a minute, and none is kept")]
pub enum WindowEvent {
    Call(Value, Reply),
    /// A page wants the script with what it starts with.
    Start(Box<dyn FnOnce(String) + Send>),
    Loaded(Page),
    Tray(State),
    #[cfg(unix)]
    Menu(View),
    Say(String),
    Report,
    /// See `Word::Finished`.
    #[cfg(unix)]
    Finished,
    /// The user is back at Lootnap's own window: it has the focus again, or was shown. A page says so itself.
    CameBack,
    Connection,
}

/// Where the page is open: Lootnap's own window, or a browser that shows the container's page.
pub struct Page {
    /// Comes with its writes too (page/window-storage.ts). Empty in Lootnap's window, the only page there.
    id: String,
    tell: Tell,
}

type Tell = Box<dyn Fn(&str, &[Value]) -> bool + Send>;

impl Page {
    pub fn new(id: String, tell: impl Fn(&str, &[Value]) -> bool + Send + 'static) -> Page {
        Page { id, tell: Box::new(tell) }
    }

    /// Calls that function of `__lootnap` in the page. False: the page is gone.
    pub fn tell(&self, name: &str, args: &[Value]) -> bool {
        (self.tell)(name, args)
    }
}

/// The main window's page, of this computer's own Lootnap or of a server's: `style` and `scripts` are names of files.
pub fn page(style: &str, scripts: &[&str]) -> String {
    let scripts: String = scripts.iter().map(|script| format!("<script src=\"/{script}.js\"></script>")).collect();
    format!(
        "<!DOCTYPE html><html lang=\"en\"><meta charset=\"utf-8\"><title>{TITLE}</title>\
         <link rel=\"stylesheet\" href=\"/{style}.css\"><div id=\"root\"></div>{scripts}</html>"
    )
}

/// What makes the window look as it does, here and on a computer that is connected to this Lootnap.
pub fn window_file(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/window.js" => ("text/javascript", include_bytes!("../dist/window.js")),
        "/window.css" => ("text/css", include_bytes!("../dist/window.css")),
        _ => return None,
    })
}

/// A file of the page, by its address: its type and what is in it.
pub fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/schedule.js" => ("text/javascript", include_bytes!("../dist/schedule.js")),
        // Upstream's names for its own icon, in the header and in place of a game's missing image.
        "/icon/48.png" | "/icon/128.png" => ("image/svg+xml", include_bytes!("../dist/logo.svg")),
        _ => return None,
    })
}

/// What the window shows.
enum Shown {
    Own(Box<MainWindow>),
    Server(Box<ServerPage>),
}

impl Shown {
    fn new(app: &AppHandle, open_storage: &impl Fn() -> Storage, log_path: &Path) -> Shown {
        let starts_at_login = autostart::is_on(&app.config().identifier);
        match server::connection(data_dir(log_path)) {
            None => {
                // Until the tray's first word, or an old "Signed in" would show for a moment.
                let asking = Asking { may_start: schedule::is_online(), ..Asking::default() };
                let state = State { starts_at_login, asking, ..State::default() };
                Shown::Own(Box::new(MainWindow::new(Some(app.clone()), open_storage(), log_path.into(), state)))
            }
            Some(connection) => Shown::Server(Box::new(ServerPage::new(app, connection, starts_at_login, data_dir(log_path)))),
        }
    }

    fn address(&self) -> Url {
        // Windows serves a custom scheme there, and takes a window to no other address of it.
        let own = if cfg!(target_os = "windows") { "http://lootnap.localhost/".into() } else { format!("{SCHEME}://localhost/") };
        match self {
            Shown::Own(_) => Url::parse(&own).expect("Lootnap's own address is valid"),
            Shown::Server(server) => server.address(),
        }
    }

    /// Of the window, until the user makes it another.
    fn size(&self) -> LogicalSize<f64> {
        match self {
            Shown::Server(server) if server.is_wide() => LogicalSize::new(1100.0, 760.0),
            _ => LogicalSize::new(360.0, 680.0),
        }
    }

    /// Until this computer has another connection, or none any more.
    fn run(self, received: &Receiver<WindowEvent>, log_path: &Path) {
        match self {
            Shown::Own(main) => main.run(received),
            Shown::Server(server) => server.run(received, data_dir(log_path)),
        }
    }
}

fn data_dir(log_path: &Path) -> &Path {
    log_path.parent().expect("the log is in the data folder")
}

/// Whether the main window may go there. `port`: the one its page comes from, or 0 for this computer's own.
fn may_go_to(url: &Url, port: u16) -> bool {
    if port == 0 { store_window::is_own_page(url) } else { server::window::is_from(url, port) }
}

/// Where the page of a window goes that is to be `wanted` large, and how large it can be: in the middle of the screen's `area` and not over
/// its edges. `frame`: what the window has around its page.
fn in_the_middle(area: &PhysicalRect<i32, u32>, frame: PhysicalSize<u32>, wanted: PhysicalSize<u32>) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
    let fit = |start: i32, room: u32, frame: u32, wanted: u32| {
        let length = wanted.min(room.saturating_sub(frame));
        (start + (room.saturating_sub(length + frame) / 2) as i32, length)
    };
    let (x, width) = fit(area.position.x, area.size.width, frame.width, wanted.width);
    let (y, height) = fit(area.position.y, area.size.height, frame.height, wanted.height);
    (PhysicalPosition::new(x, y), PhysicalSize::new(width, height))
}

/// For another page than the one it was made for. A window that fills the screen stays as it is.
/// shortcut: to macOS that is also one made wide on a screen no wider than that, keep the user's own choice if somebody has such a screen.
fn resize(window: &WebviewWindow, size: LogicalSize<f64>) -> tauri::Result<()> {
    if window.is_fullscreen()? || window.is_maximized()? {
        return Ok(());
    }
    let Some(screen) = window.current_monitor()? else { return Ok(()) };
    let (outer, inner) = (window.outer_size()?, window.inner_size()?);
    let frame = PhysicalSize::new(outer.width.saturating_sub(inner.width), outer.height.saturating_sub(inner.height));
    let (position, size) = in_the_middle(screen.work_area(), frame, size.to_physical(screen.scale_factor()));
    window.set_size(size)?;
    window.set_position(position)
}

/// `log_path`: the attempt log, for a bug report.
pub fn run(context: tauri::Context, open_storage: impl Fn() -> Storage + Send + 'static, log_path: PathBuf) -> ! {
    let (events, received) = mpsc::channel();
    let (calls, loads) = (events.clone(), events.clone());
    let builder = tauri::Builder::default().register_asynchronous_uri_scheme_protocol(SCHEME, move |_, request, responder| {
        if request.uri().path() == "/call" {
            if let Ok(call) = serde_json::from_slice(request.body()) {
                let _ = calls.send(WindowEvent::Call(call, Box::new(move |result| respond(responder, result))));
            }
            return;
        }
        let answer = |content_type: &str, body: &[u8]| {
            let response = Response::builder().header(header::CONTENT_TYPE, content_type);
            response.header(header::CONTENT_SECURITY_POLICY, POLICY).body(body.to_vec()).expect("the response is valid")
        };
        if request.uri().path() == "/start.js" {
            let _ = calls.send(WindowEvent::Start(Box::new(move |script| responder.respond(answer("text/javascript", script.as_bytes())))));
            return;
        }
        responder.respond(match request.uri().path() {
            "/" => answer("text/html", page("window", &["start", "window"]).as_bytes()),
            path if let Some((content_type, body)) = window_file(path).or_else(|| file(path)) => answer(content_type, body),
            _ => Response::builder().status(404).body(Vec::new()).expect("the response is valid"),
        });
    });
    // Tauri would load the page again, without a word to `MainWindow`.
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| webview.app_handle().exit(1));
    #[cfg(target_os = "windows")]
    let builder = crate::alt_key::ignored_by(builder);
    let app = builder
        .setup(move |app| {
            // It has a Dock icon and a menu while it is open; the bundle says it has none.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Regular);
            // GTK's settings are read on the main thread only.
            LazyLock::force(&CLOCK);
            let handle = app.handle().clone();
            let mut shown = Shown::new(&handle, &open_storage, &log_path);
            let port = Arc::new(AtomicU16::new(shown.address().port().unwrap_or(0)));
            let allowed = port.clone();
            let mut size = shown.size();
            let builder = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::CustomProtocol(shown.address()))
                .title(TITLE)
                // Until `show`.
                .visible(false)
                .inner_size(size.width, size.height)
                .min_inner_size(360.0, 320.0)
                // A small or enlarged screen may be lower than that. Windows would then still place it too far down.
                .prevent_overflow()
                .center()
                .theme(Some(Theme::Dark))
                .background_color(BACKGROUND)
                .profile_identifier(PROFILE)
                .on_navigation(move |url| may_go_to(url, allowed.load(Ordering::Relaxed)))
                // Every link goes through Rust (page/window-links.ts).
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .on_page_load(move |window, payload| {
                    if payload.event() == PageLoadEvent::Finished {
                        let tell = move |name: &str, args: &[Value]| {
                            let args: Vec<String> = args.iter().map(Value::to_string).collect();
                            // The page that says that a server is away has none (src/server/tunnel.rs).
                            let _ = window.eval(format!("globalThis.__lootnap?.{name}({})", args.join(", ")));
                            true
                        };
                        let _ = loads.send(WindowEvent::Loaded(Page::new(String::new(), tell)));
                    }
                });
            // It has no profiles, and two processes on the stores' cookie file could lose a sign-in.
            #[cfg(target_os = "linux")]
            let builder = builder.data_directory(profile_dir(&handle)?);
            let window = builder.build()?;
            let focused = events.clone();
            window.on_window_event(move |event| {
                if let tauri::WindowEvent::Focused(true) = event {
                    let _ = focused.send(WindowEvent::CameBack);
                }
            });
            listen_to_tray(window.clone(), events);
            std::thread::spawn(move || {
                loop {
                    shown.run(&received, &log_path);
                    shown = Shown::new(&handle, &open_storage, &log_path);
                    port.store(shown.address().port().unwrap_or(0), Ordering::Relaxed);
                    if shown.size() != size {
                        size = shown.size();
                        let _ = resize(&window, size);
                    }
                    let _ = window.navigate(shown.address());
                }
            });
            Ok(())
        })
        .build(context)
        .expect("the app starts");
    let code = app.run_return(|app, event| {
        let Some(window) = app.get_webview_window(WINDOW) else { return };
        match event {
            // Not before: macOS ignores it while the app still launches.
            RunEvent::Ready => drop(std::thread::spawn(move || store_window::show(&window))),
            // A store's window of a server's stays, as this computer's own do. This process then ends with it (src/server/window.rs).
            RunEvent::WindowEvent { label, event: tauri::WindowEvent::CloseRequested { api, .. }, .. }
                if label == WINDOW && app.webview_windows().len() > 1 =>
            {
                api.prevent_close();
                let _ = window.hide();
            }
            _ => {}
        }
    });
    std::process::exit(code)
}

/// The main window's, which a store's window of a server's shares.
#[cfg(target_os = "linux")]
pub fn profile_dir(app: &AppHandle) -> tauri::Result<PathBuf> {
    Ok(app.path().app_local_data_dir()?.join("window"))
}

/// In the container: the page for the user's browsers, on a socket for the container's web server.
#[cfg(unix)]
pub fn serve(storage: Storage, log_path: PathBuf) -> ! {
    let sockets = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").expect("the container has a folder for it"));
    let listen = |name: &str| {
        let socket = sockets.join(name);
        // Of the process before this one.
        let _ = std::fs::remove_file(&socket);
        std::os::unix::net::UnixListener::bind(&socket).expect("the page has its sockets")
    };
    let (listener, viewers) = (listen("lootnap.sock"), listen("lootnap-desktop.sock"));
    let (events, received) = mpsc::channel();
    let words = events.clone();
    std::thread::spawn(move || {
        read_words(|word| {
            let _ = words.send(match word {
                Word::Show | Word::Store => return drop(tell_tray("shown")),
                Word::Report => WindowEvent::Report,
                Word::State(state) => WindowEvent::Tray(state),
                Word::Menu(menu) => WindowEvent::Menu(menu),
                Word::Say(text) => WindowEvent::Say(text),
                Word::Finished => WindowEvent::Finished,
                Word::Connection => return,
            });
        });
        std::process::exit(0);
    });
    let computers = crate::computers::Computers::open(data_dir(&log_path));
    let desktop = computers.desktop.clone();
    std::thread::spawn(move || desktop.serve(&viewers));
    std::thread::spawn(move || crate::web::serve(&listener, &events, computers));
    MainWindow::new(None, storage, log_path, State::default()).run(&received);
    std::process::exit(1)
}

/// Up to the end of standard input.
fn read_words(mut take: impl FnMut(Word)) {
    std::io::stdin().lock().lines().map_while(Result::ok).filter_map(|line| serde_json::from_str(&line).ok()).for_each(&mut take);
}

fn listen_to_tray(window: WebviewWindow, events: Sender<WindowEvent>) {
    std::thread::spawn(move || {
        read_words(|word| {
            let event = match word {
                Word::Show | Word::Report | Word::Store => {
                    store_window::show(&window);
                    if word == Word::Store {
                        server::window::bring_store(window.app_handle());
                    }
                    // Nothing answers for a window that was just closed. Whether it is visible does not matter.
                    if window.is_visible().is_ok() {
                        let _ = tell_tray("shown");
                    }
                    if word == Word::Report { WindowEvent::Report } else { WindowEvent::CameBack }
                }
                Word::Finished => {
                    if !window.is_focused().unwrap_or(false) {
                        let _ = tell_tray("unseen");
                    }
                    return;
                }
                Word::State(state) => WindowEvent::Tray(state),
                Word::Connection => WindowEvent::Connection,
                Word::Menu(_) => return,
                Word::Say(text) => {
                    // The click may have been in the tray's menu, with this window behind another.
                    store_window::show(&window);
                    WindowEvent::Say(text)
                }
            };
            let _ = events.send(event);
        });
        window.app_handle().exit(0);
    });
}

/// No run has been yet. The page then counts upstream's "What's new" as seen, as that run will (page/window-new-user.ts).
fn is_new_user(storage: &Storage) -> bool {
    storage.get(INSTALLED_KEY).is_null()
}

fn is_shown(key: &str) -> bool {
    key.starts_with("local:") && key != IS_CLAIMING_KEY
}

/// The page's values: the extension's, not Lootnap's own. Until the first run has stored them, it gets what that run
/// will store: the welcome card and Lootnap's schedule, not upstream's.
fn page_values(storage: &Storage) -> Map<String, Value> {
    let shown = storage.values().iter().filter(|(key, _)| is_shown(key));
    let mut values: Map<String, Value> = shown.map(|(key, value)| (key.clone(), value.clone())).collect();
    if is_new_user(storage) {
        values.entry("local:welcomePending").or_insert(json!(true));
        values.entry("local:claimFrequency").or_insert(json!(UPSTREAM.claim_frequency));
    }
    values
}

/// What the page starts with, which is just being opened. The switch for Start at login would show off until the tray's first word.
fn first_values(storage: &Storage, state: &State, now: u64) -> Map<String, Value> {
    let just_opened = Visits { opened: Some(now), back: None };
    let mut values = page_values(storage);
    values.insert(CHECKING_KEY.into(), json!(recheck::checking(storage, &state.asking, just_opened, now)));
    values.insert(UNCONFIRMED_KEY.into(), json!(recheck::without_answer(storage, just_opened, now)));
    values.insert(STARTS_AT_LOGIN_KEY.into(), json!(state.starts_at_login));
    values
}

/// Whether each store is signed in, for the page. Not that a store is signed out while its sign-in window is open: the warning
/// would come up just as the user signs in.
fn login_values<'a>(storage: &'a Storage, signing_in: Option<&'a str>) -> impl Iterator<Item = (String, Value)> + 'a {
    UPSTREAM.stores.iter().map(move |store| {
        let key = format!("local:{}", store.login_key);
        let value = storage.get(&key).clone();
        let is_known = value == false && signing_in == Some(&store.id);
        (key, if is_known { Value::Null } else { value })
    })
}

/// A store in the menu of the container's page. Not from the tray's menu, which comes later: an old "Signed in" would show between
/// "Checking…" and the answer.
fn store_values(storage: &Storage, store: &Store, signing_in: Option<&str>, checking: &[&str], visits: Visits, now: u64) -> Value {
    let recorded = storage.get(&sign_ins::login_key(store));
    let is_on = store.is_switched_on(storage);
    json!({
        "id": store.id, "name": store.platform, "signedIn": recorded, "isOn": is_on,
        "isSigningIn": signing_in == Some(&store.id), "isChecking": checking.contains(&store.platform.as_str()),
        // The user was signed in, and the store has not said for long whether that is still so. None and no time: nobody ever signed in.
        "isUnknown": match recorded {
            Value::Null => sign_ins::seen_at(storage, store).is_some(),
            _ if is_on => recheck::is_without_answer(storage, store, visits, now),
            // Nobody asks it, so the age counts.
            _ => *recorded == true && !recheck::is_confirmed(storage, store, now),
        },
    })
}

/// What the page is told of `changes`: what is stored by now, since a write of the page's own may have come after them.
fn changed_values(changes: &[Change], storage: &Storage, signing_in: Option<&str>) -> Map<String, Value> {
    let mut stored = page_values(storage);
    stored.extend(login_values(storage, signing_in));
    let shown = changes.iter().map(|change| &change.key).filter(|key| is_shown(key));
    shown.map(|key| (key.clone(), stored.get(key).cloned().unwrap_or_default())).collect()
}

/// How the last run among `changes` ended that is worth a word: a check nobody asked for mostly finds nothing.
fn finished_run(changes: &[Change]) -> Option<String> {
    let mut runs = changes.iter().filter(|change| change.key == LAST_RUN_KEY && change.new["isQuiet"] != true);
    runs.next_back().and_then(|run| finished_text(&run.new))
}

/// Whether upstream's background is at its checks, in the claim run. The tray's word alone may be a second old, and storage's
/// is left behind by a run that was killed.
fn is_checking(state: &State, storage: &Storage) -> bool {
    state.is_claiming && *storage.get(IS_CLAIMING_KEY) == true
}

/// Under upstream's line of the last and the next check, which does not know that a check waits for the internet. Empty otherwise.
fn next_check(storage: &Storage, is_claiming: bool, is_online: bool, now: u64) -> String {
    let is_waiting = !is_claiming && *storage.get("local:active") != false;
    let line = is_waiting.then(|| schedule::next_check_line(storage, is_online, now));
    line.filter(|line| line == schedule::offline_line(container::is_inside())).unwrap_or_default()
}

/// Tells a page that is newly there from one that has connected anew: after it was hidden, a sleep or a lost connection it keeps its id.
#[derive(Default)]
struct Openings {
    /// Pages that got what they start with and are not there yet.
    expected: Vec<String>,
}

impl Openings {
    fn expect(&mut self, page: String) {
        self.expected.push(page);
        // One that only asks whether the server is back never comes (page/web-live.ts).
        if self.expected.len() > 100 {
            self.expected.remove(0);
        }
    }

    fn is_one(&mut self, page: &str) -> bool {
        let count = self.expected.len();
        self.expected.retain(|expected| expected != page);
        self.expected.len() < count
    }
}

struct MainWindow {
    /// Of Lootnap's own window. None in the container.
    app: Option<AppHandle>,
    /// Those that can be told something. Lootnap's window has one, once it has loaded.
    pages: Vec<Page>,
    storage: Storage,
    log_path: PathBuf,
    /// Every key a page may have a value of, also one that has gone since.
    known_keys: BTreeSet<String>,
    state: State,
    openings: Openings,
    visits: Visits,
    clocks: schedule::Clocks,
    /// What the page shows as "Checking…".
    checking: Vec<&'static str>,
    /// What it shows as "No answer lately", unless it is one of those.
    unconfirmed: Map<String, Value>,
    /// What the page shows of the schedule.
    next_check: String,
    /// Since when storage.json cannot be read, and what the page says of it. What it shows is from before.
    unreadable_since: Option<Instant>,
    unreadable: String,
    /// An answer from before the page could show it.
    unsaid: Option<String>,
    /// The form was asked for before the page could show it.
    is_report_asked: bool,
    /// A card's Claim was clicked, and the tray has yet to say what came of it.
    is_claim_asked: bool,
    /// By a page's id: its number for its last write that is done, also one from before it could be told anything.
    last_writes: HashMap<String, u64>,
    /// The container's page only, as all below.
    menu: View,
    desktop: Vec<container::StoreWindow>,
    looked_at_desktop: Option<Instant>,
    /// What the pages show of `menu` and of `desktop`.
    told: [Value; 3],
}

impl MainWindow {
    fn new(app: Option<AppHandle>, storage: Storage, log_path: PathBuf, state: State) -> MainWindow {
        MainWindow {
            app,
            pages: Vec::new(),
            known_keys: page_values(&storage).into_iter().map(|(key, _)| key).collect(),
            storage,
            log_path,
            state,
            openings: Openings::default(),
            visits: Visits::default(),
            clocks: schedule::Clocks::new(now_ms()),
            checking: Vec::new(),
            unconfirmed: Map::new(),
            next_check: String::new(),
            unreadable_since: None,
            unreadable: String::new(),
            unsaid: None,
            is_report_asked: false,
            is_claim_asked: false,
            last_writes: HashMap::new(),
            menu: View::default(),
            desktop: Vec::new(),
            looked_at_desktop: None,
            told: Default::default(),
        }
    }

    /// What the page needs before its own script runs. `page`: its id. A connected computer writes over some of it (src/server/window.rs).
    fn start_script(&self, page: &str) -> String {
        let is_web = self.app.is_none();
        let values = [
            ("Storage", json!(first_values(&self.storage, &self.state, now_ms()))),
            ("Page", json!(page)),
            ("GiftBox", json!((!is_web).then_some(notify::GIFT_BOX))),
            ("StartsAtLogin", json!(self.state.starts_at_login)),
            ("Clock", json!(*CLOCK)),
            ("IsNew", json!(is_new_user(&self.storage))),
            ("StoreLinks", json!(is_web.then(|| store_links(&self.storage)))),
        ];
        values.map(|(name, value)| format!("var __lootnap{name} = {value};\n")).concat()
    }

    fn run(mut self, received: &Receiver<WindowEvent>) {
        loop {
            // With nobody at the container's page there is nothing to show.
            let is_watched = self.app.is_some() || !self.pages.is_empty();
            match received.recv_timeout(if is_watched { REFRESH_INTERVAL } else { UNWATCHED_INTERVAL }) {
                Ok(WindowEvent::Call(call, reply)) if self.app.is_some() && call["op"] == "connectServer" => self.connect_server(&call, reply),
                Ok(WindowEvent::Call(call, reply)) => {
                    let result = self.answer(&call);
                    reply(result);
                }
                Ok(WindowEvent::Start(reply)) => {
                    // The other pages would never hear of what this page starts with.
                    self.show_changes();
                    let page = if self.app.is_some() { String::new() } else { store_window::random_hex() };
                    reply(self.start_script(&page));
                    self.openings.expect(page);
                }
                Ok(WindowEvent::Loaded(page)) => {
                    if self.openings.is_one(&page.id) {
                        self.visits.opened = Some(now_ms());
                        let _ = tell_tray(OPENED);
                    }
                    self.pages.retain(|known| known.id != page.id);
                    self.pages.push(page);
                    self.told = Default::default();
                    self.next_check.clear();
                    self.unreadable.clear();
                    let changes = self.read_changes();
                    // Before the values, and also if nothing changed: the page would show an old "Signed in" until the end of this round.
                    self.find_checking();
                    self.tell_checking();
                    self.show_all();
                    let finished = finished_run(&changes);
                    self.show_state();
                    let said: Vec<String> = finished.into_iter().chain(self.unsaid.take()).collect();
                    if !said.is_empty() {
                        self.say(&said.join(" "));
                    }
                    if std::mem::take(&mut self.is_report_asked) {
                        self.open_report();
                    }
                }
                Ok(WindowEvent::Tray(state)) => {
                    self.state = state;
                    self.is_claim_asked = false;
                    self.show_state();
                }
                #[cfg(unix)]
                Ok(WindowEvent::Menu(menu)) => self.menu = menu,
                #[cfg(unix)]
                Ok(WindowEvent::Finished) => {
                    // Also shows who is still there: one who has left is only noticed as they are told something.
                    self.tell("runEnded", &[]);
                    if self.pages.is_empty() {
                        let _ = tell_tray("unseen");
                    }
                }
                Ok(WindowEvent::Say(text)) => {
                    self.say(&text);
                    // The user has left the container's page since their click.
                    if self.app.is_none() && self.pages.is_empty() {
                        notify::show_answer(TITLE, &text);
                        self.unsaid = Some(text);
                    }
                }
                Ok(WindowEvent::Report) => self.open_report(),
                Ok(WindowEvent::CameBack) => self.note_back(),
                Ok(WindowEvent::Connection) if server::connection(data_dir(&self.log_path)).is_some() => return,
                Ok(WindowEvent::Connection) => {}
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.note_waking();
            self.show_changes();
            self.show_checking();
            self.show_next_check();
            self.show_unreadable();
            if self.app.is_none() {
                self.show_menu();
                self.show_desktop();
            }
        }
    }

    /// Also right after the opening, when it changes nothing.
    fn note_back(&mut self) {
        self.visits.back = Some(now_ms());
        let _ = tell_tray(CAME_BACK);
    }

    /// Woken with the window in front, the user is back at it, and no system says so. macOS does: it hides the page while the screen is off.
    /// A page in a browser says it itself.
    fn note_waking(&mut self) {
        let has_slept = self.clocks.have_slept(now_ms());
        let is_shown = |app: &AppHandle| app.get_webview_window(WINDOW).is_some_and(|window| !window.is_minimized().unwrap_or(false));
        if has_slept && cfg!(not(target_os = "macos")) && self.app.as_ref().is_some_and(is_shown) {
            self.note_back();
        }
    }

    fn show_checking(&mut self) {
        if self.may_tell() && self.find_checking() {
            self.tell_checking();
        }
    }

    /// Whether that is news.
    fn find_checking(&mut self) -> bool {
        let now = now_ms();
        let checking = recheck::checking(&self.storage, &self.state.asking, self.visits, now);
        let unconfirmed = recheck::without_answer(&self.storage, self.visits, now);
        let is_news = checking != self.checking || unconfirmed != self.unconfirmed;
        (self.checking, self.unconfirmed) = (checking, unconfirmed);
        is_news
    }

    fn tell_checking(&mut self) {
        let shown = [(CHECKING_KEY, json!(self.checking)), (UNCONFIRMED_KEY, json!(self.unconfirmed))];
        self.tell_page(&Map::from_iter(shown.map(|(key, value)| (key.to_string(), value))));
    }

    fn tell(&mut self, name: &str, args: &[Value]) {
        self.pages.retain(|page| page.tell(name, args));
    }

    fn tell_page(&mut self, changes: &Map<String, Value>) {
        if !changes.is_empty() {
            let last_writes = &self.last_writes;
            self.pages.retain(|page| page.tell("storageChanged", &[json!(changes), json!(last_writes.get(&page.id).unwrap_or(&0))]));
        }
    }

    /// Not before the page in Lootnap's window has loaded: what comes until then waits for it. The container's page comes and goes.
    fn may_tell(&self) -> bool {
        self.app.is_none() || !self.pages.is_empty()
    }

    /// The answer to a click, where the user is looking.
    fn say(&mut self, text: &str) {
        if self.may_tell() {
            self.tell("notice", &[json!(text)]);
        } else {
            self.unsaid = Some(text.into());
        }
    }

    fn open_report(&mut self) {
        if self.may_tell() {
            self.tell("report", &[]);
        } else {
            self.is_report_asked = true;
        }
    }

    fn show_state(&mut self) {
        if self.may_tell() {
            let is_claiming = (IS_CLAIMING_KEY.to_string(), json!(self.state.is_claiming));
            // None: nothing to say, or it would hide the switch of a connected computer, which has its own.
            let starts_at_login = self.state.starts_at_login.map(|is_on| (STARTS_AT_LOGIN_KEY.to_string(), json!(is_on)));
            let logins = login_values(&self.storage, self.state.signing_in.as_deref());
            let values = logins.chain([is_claiming]).chain(starts_at_login).collect();
            self.tell_page(&values);
            if !self.state.is_claiming && !self.is_claim_asked {
                self.tell("runEnded", &[]);
            }
        }
    }

    fn show_next_check(&mut self) {
        let next_check = next_check(&self.storage, self.state.is_claiming, schedule::is_online(), now_ms());
        if self.may_tell() && next_check != self.next_check {
            self.tell("nextCheck", &[json!(next_check)]);
            self.next_check = next_check;
        }
    }

    /// None while the file cannot be read.
    fn read_changes(&mut self) -> Vec<Change> {
        match self.storage.refresh() {
            Ok(changes) => {
                self.unreadable_since = None;
                changes
            }
            Err(_) => {
                self.unreadable_since.get_or_insert_with(Instant::now);
                Vec::new()
            }
        }
    }

    /// The window does not open without that file, and says why. One that is open goes on.
    fn show_unreadable(&mut self) {
        // It may only be being replaced.
        let is_unreadable = self.unreadable_since.is_some_and(|since| since.elapsed() >= UNREADABLE_AFTER);
        let text = if is_unreadable { unreadable_text(self.storage.is_file_damaged()) } else { String::new() };
        if self.may_tell() && text != self.unreadable {
            self.tell("stay", &[json!(text)]);
            self.unreadable = text;
        }
    }

    fn show_menu(&mut self) {
        let stores: Vec<Value> = UPSTREAM
            .stores
            .iter()
            .map(|store| {
                let mut shown = store_values(&self.storage, store, self.state.signing_in.as_deref(), &self.checking, self.visits, now_ms());
                shown["needsEpic"] = json!(self.menu.needs_epic(store));
                shown
            })
            .collect();
        self.tell_news(0, "menu", json!({ "menu": self.menu, "stores": stores }));
        // A run may have left a code since the page came.
        self.tell_news(2, "storeLinks", json!(store_links(&self.storage)));
    }

    fn show_desktop(&mut self) {
        // Only what the tray started has windows. Its word comes first, and may be over before the window is.
        let may_have_windows = self.state.is_busy || !self.desktop.is_empty();
        if !self.pages.is_empty() && may_have_windows && self.looked_at_desktop.is_none_or(|at| at.elapsed() >= DESKTOP_INTERVAL) {
            self.desktop = container::store_windows();
            self.looked_at_desktop = Some(Instant::now());
        }
        let is_opening = self.state.is_busy && !self.state.is_claiming;
        self.tell_news(1, "desktop", json!({ "windows": self.desktop, "isOpening": is_opening }));
    }

    fn tell_news(&mut self, place: usize, name: &str, value: Value) {
        if self.told[place] != value {
            self.tell(name, std::slice::from_ref(&value));
            self.told[place] = value;
        }
    }

    /// Loaded again, the page has the values it first started with.
    fn show_all(&mut self) {
        let mut values: Map<String, Value> = self.known_keys.iter().map(|key| (key.clone(), Value::Null)).collect();
        values.extend(page_values(&self.storage));
        self.known_keys.extend(values.keys().cloned());
        self.tell_page(&values);
    }

    fn show_changes(&mut self) {
        // Those from before the page could take them wait in `storage` until it has loaded.
        if self.may_tell() {
            let changes = self.read_changes();
            if let Some(text) = finished_run(&changes) {
                self.say(&text);
            }
            let changed = changed_values(&changes, &self.storage, self.state.signing_in.as_deref());
            self.known_keys.extend(changed.keys().cloned());
            self.tell_page(&changed);
        }
    }

    /// Ends a write of the page's. The page has shown its value already, so it hears what is stored: the write may have failed.
    fn end_write<T>(&mut self, call: &Value, key: &str, result: std::io::Result<T>) -> Result<T, String> {
        if let (Some(page), Some(n)) = (call["page"].as_str(), call["n"].as_u64()) {
            self.last_writes.insert(page.into(), n);
        }
        self.known_keys.insert(key.into());
        let stored = page_values(&self.storage).remove(key).unwrap_or_default();
        self.tell_page(&Map::from_iter([(key.to_string(), stored)]));
        result.map_err(|error| {
            self.say(&format!("Your change was not saved: {error}."));
            error.to_string()
        })
    }

    /// Of page/window-server.tsx. Not here: the server may take its time. The tray then has this window show the server's page.
    fn connect_server(&self, call: &Value, reply: Reply) {
        let link = call["link"].as_str().unwrap_or_default().to_string();
        let data_dir = data_dir(&self.log_path).to_path_buf();
        std::thread::spawn(move || {
            let connected = server::connect(&link, &data_dir);
            let is_connected = connected.is_ok();
            reply(connected.map(|server| json!(server.name())));
            if is_connected {
                let _ = tell_tray("connected");
            }
        });
    }

    /// The calls of page/window-browser.ts, page/window-storage.ts, page/window-report.tsx and page/window.ts, and those
    /// upstream's alarm rules make through the background's stand-ins.
    fn answer(&mut self, call: &Value) -> Result<Value, String> {
        let text = |name: &str| call[name].as_str().ok_or(format!("no {name}"));
        match text("op")? {
            "storageGet" => {
                self.show_changes();
                Ok(page_values(&self.storage).remove(extension_key(text("key")?)?).unwrap_or_default())
            }
            "storageSet" => {
                let key = extension_key(text("key")?)?;
                // Before macOS has asked the user, the page hears that it may (page/window-browser.ts).
                #[cfg(target_os = "macos")]
                if key == "local:notifyNewGames" && call["value"] == true {
                    notify::ask_permission();
                }
                let value = &call["value"];
                let is_switched_on = *value == true && *self.storage.get(key) != true;
                let result = self.storage.set(key, value.clone());
                if result.is_ok() && is_switched_on && let Err(error) = recheck::note_switch(&mut self.storage, key, now_ms()) {
                    eprintln!("lootnap: could not have the store asked: {error}");
                }
                self.end_write(call, key, result).map(|_| Value::Null)
            }
            // For a value made from `old`, which another process may have replaced since: false, and the page makes it anew.
            "storageSwap" => {
                let key = extension_key(text("key")?)?;
                let result = self.storage.swap(key, &call["old"], call["new"].clone());
                self.end_write(call, key, result).map(Value::from)
            }
            "isChecking" => {
                self.show_changes();
                Ok(json!(is_checking(&self.state, &self.storage)))
            }
            // The page can be seen again, or has the focus (page/window-visits.ts).
            "visible" => {
                self.note_back();
                Ok(Value::Null)
            }
            "mayNotify" => Ok(json!(!notify::is_denied())),
            "badge" => self.store(BADGE_KEY, json!(text("text")?)),
            "alarmGet" => {
                let name = text("name")?;
                Ok(json!(schedule::alarm(&self.storage, name)))
            }
            "alarmCreate" => {
                let alarm: Alarm = serde_json::from_value(call["alarm"].clone()).map_err(|error| error.to_string())?;
                self.update(ALARMS_KEY, |storage| schedule::with_alarm(storage, alarm))
            }
            "alarmClear" => {
                let name = text("name")?;
                self.update(ALARMS_KEY, |storage| schedule::without_alarm(storage, name))
            }
            "hasPermission" => Ok(json!(is_permitted(call, uses_indiegala(&self.storage), || !notify::is_denied()))),
            "claim" => self.ask_tray("claim"),
            "retryEpicClaim" => self.retry(text("platform")? == FAB),
            "claimListedGame" => {
                let (platform, link) = (text("platform")?, text("link")?);
                if !UPSTREAM.stores.iter().any(|store| store.platform == platform) || !is_one_word(link) || store_host(link).is_none() {
                    return Err("not a store's game".into());
                }
                self.ask_tray(&format!("listed {platform} {link}"))?;
                self.is_claim_asked = true;
                Ok(Value::Null)
            }
            "startAtLogin" => tell_tray(if call["on"] == true { "login-on" } else { "login-off" }),
            // The tray sees the new alarms by itself.
            "updateFrequency" => Ok(Value::Null),
            // Switched on, a check that is due starts at once, not only at the next alarm.
            "updateActive" if *self.storage.get("local:active") != false => tell_tray("check"),
            "updateActive" => Ok(Value::Null),
            "open" => match destination(text("url")?, &self.storage).ok_or("not a web address")? {
                Destination::SignIn(store) => tell_tray(&format!("signin-{store}")),
                Destination::Visit(store) => tell_tray(&format!("visit-{store}")),
                Destination::Click(id) => tell_tray(&id),
                Destination::Browser(url) => match &self.app {
                    // It is the user's browser that asks, and opens it itself.
                    None => Ok(json!(url)),
                    Some(app) => open_in_browser(app, &url),
                },
            },
            // The container's page, with what it has of the menu.
            "click" => match text("id")? {
                id if self.menu.offers(id) => tell_tray(id),
                id => Err(format!("the menu has no {id}")),
            },
            "closeWindow" => {
                let id = text("id")?;
                let is_open = self.desktop.iter().any(|window| window.id == id);
                if is_open {
                    container::close(id);
                }
                Ok(json!(is_open))
            }
            // Of a connected computer (src/server.rs), every half a minute.
            "status" => Ok(json!(server::Status { version: env!("CARGO_PKG_VERSION").into(), now: now_ms(), menu: self.menu.clone(), news: news::kept() })),
            "report" => {
                let draft: report::Draft = serde_json::from_value(call["draft"].clone()).map_err(|error| error.to_string())?;
                let log = draft.includes_log.then(|| attempts::newest_lines(&self.log_path, report::MAX_LOG_BYTES).unwrap_or_default());
                Ok(json!(report::make(&draft, log.as_deref())))
            }
            "saveCsv" => {
                let saved = save_csv(text("text")?);
                self.say(&match &saved {
                    Ok(name) => format!("Saved {name} in Downloads."),
                    Err(error) => format!("The list was not saved: {error}."),
                });
                saved.map(Value::from)
            }
            op => Err(format!("unknown call {op}")),
        }
    }

    fn store(&mut self, key: &str, value: Value) -> Result<Value, String> {
        self.update(key, |_| value)
    }

    fn update(&mut self, key: &str, change: impl FnOnce(&Storage) -> Value) -> Result<Value, String> {
        self.storage.update(key, change).map(|_| Value::Null).map_err(|error| error.to_string())
    }

    /// "Try again" in Epic's or Fab's warning, which may be there because of the very run that is going on (scripts/bundle.mjs, `retryAnytime`).
    /// Gives true if a page that waits comes to the front: the user may have put its window away (`showStore` in page/web.ts and
    /// page/computer.ts).
    fn retry(&mut self, is_fabs: bool) -> Result<Value, String> {
        // Not by storage alone, where a run that was killed may have left it.
        if self.state.is_claiming && course::ask_to_show(&mut self.storage, |game| (game == FAB) == is_fabs).map_err(|error| error.to_string())? {
            return Ok(json!(true));
        }
        // It starts one, or says what that has to wait for.
        tell_tray(if is_fabs { "claim" } else { "retry-epic" })
    }

    fn ask_tray(&mut self, click: &str) -> Result<Value, String> {
        if self.state.is_busy {
            self.say(busy_text(self.state.is_claiming));
            return Err("busy".into());
        }
        tell_tray(click)
    }
}

pub static CLOCK: LazyLock<Option<&'static str>> = LazyLock::new(clock);

/// GNOME's own choice of 12 or 24 hours, as the page names it: WebKitGTK goes by the language alone.
#[cfg(target_os = "linux")]
fn clock() -> Option<&'static str> {
    use gtk::gio::{Settings, SettingsSchemaSource, prelude::SettingsExt};
    const INTERFACE: &str = "org.gnome.desktop.interface";
    // Without the look first, a missing schema ends the program. Other desktops have it too, and a clock of their own.
    SettingsSchemaSource::default()?.lookup(INTERFACE, true).filter(|schema| schema.has_key("clock-format"))?;
    std::env::var("XDG_CURRENT_DESKTOP").ok().filter(|desktop| desktop.contains("GNOME"))?;
    Some(if Settings::new(INTERFACE).string("clock-format") == "12h" { "h12" } else { "h23" })
}

#[cfg(not(target_os = "linux"))]
fn clock() -> Option<&'static str> {
    None
}

/// For a click in a window of `app`'s. `page`: as for the tray's own.
pub fn open_in_browser(_app: &AppHandle, page: &str) -> Result<Value, String> {
    #[cfg(target_os = "linux")]
    tray::xdg_open(page, activation_token(_app).as_deref()).map_err(|error| error.to_string())?;
    #[cfg(not(target_os = "linux"))]
    tray::open_in_browser(page);
    Ok(Value::Null)
}

/// Has a program that a click in this window starts come to the front. Without it GNOME leaves an open browser where it is.
#[cfg(target_os = "linux")]
fn activation_token(app: &AppHandle) -> Option<String> {
    use gtk::gio::{AppInfo, prelude::AppLaunchContextExt};
    let (sender, receiver) = std::sync::mpsc::channel();
    let ask = move || {
        let context = gtk::gdk::Display::default().and_then(|display| display.app_launch_context());
        let token = context.and_then(|context| context.startup_notify_id(AppInfo::default_for_uri_scheme("https").as_ref(), &[]));
        let _ = sender.send(token.map(String::from));
    };
    app.run_on_main_thread(ask).ok()?;
    receiver.recv_timeout(Duration::from_secs(1)).ok()?
}

/// What the user hears of `run`, the last one.
pub fn finished_text(run: &Value) -> Option<String> {
    run["summary"].as_str().map(|summary| format!("Check finished: {summary}."))
}

fn busy_text(is_claiming: bool) -> &'static str {
    if is_claiming { "Lootnap is still checking the stores. Try again when it's done." } else { "Lootnap is busy. Close the store's window if one is open, or try again in a few minutes." }
}

/// The tray keeps a sign-in or a check that comes while it is busy for later.
pub fn tell_tray(click: &str) -> Result<Value, String> {
    let mut output = std::io::stdout();
    writeln!(output, "{click}").and_then(|()| output.flush()).map(|()| Value::Null).map_err(|error| error.to_string())
}

/// A line to the tray is one click.
fn is_one_word(text: &str) -> bool {
    !text.contains(char::is_whitespace)
}

#[derive(Debug, PartialEq)]
enum Destination {
    /// A store's id.
    SignIn(&'static str),
    /// The same, for its window to look around in.
    Visit(&'static str),
    /// Another click of the menu's that opens a store's window.
    Click(String),
    Browser(String),
}

/// The links that lead to a store window. In a browser the page has to know before it asks.
fn store_links(storage: &Storage) -> Vec<String> {
    let sign_ins = UPSTREAM.stores.iter().map(|store| sign_in_url(store, storage).into());
    let pages = UPSTREAM.stores.iter().filter_map(|store| store.page_url.clone());
    sign_ins.chain(pages).chain(link::warned_page(storage).map(String::from)).chain(codes::pages(storage)).collect()
}

/// Where a link of the popup's leads. A store's sign-in page opens in Lootnap's own window, whose session the claims use.
/// Upstream's links for support and donations lead to Lootnap's developer, who answers for this app.
fn destination(address: &str, storage: &Storage) -> Option<Destination> {
    let url = Url::parse(address).ok()?;
    let host = https_host(&url)?;
    if let Some(store) = UPSTREAM.stores.iter().find(|store| sign_in_url(store, storage) == url) {
        return Some(Destination::SignIn(&store.id));
    }
    if let Some(store) = UPSTREAM.stores.iter().find(|store| store.page_url.as_deref() == Some(url.as_str())) {
        return Some(Destination::Visit(&store.id));
    }
    // "Open" in Prime Gaming's warning that an account is not linked to Amazon.
    if link::warned_page(storage).as_ref() == Some(&url) {
        let is_epics = link::is_for_epic(url.path()) && link::page(storage).is_some();
        return Some(if is_epics { Destination::Visit("prime") } else { Destination::Click("link-store".into()) });
    }
    // "Try again" at a code.
    if Redeemable::on(storage, url.as_str()).is_some() {
        return Some(Destination::Click(format!("code-{url}")));
    }
    let browser = |address: &str| Some(Destination::Browser(address.into()));
    match (host, url.path()) {
        ("svitspindler.com", "/donate") => browser(DONATE_URL),
        ("svitspindler.com", "/contact") | ("github.com", "/spin311/epic-free-games-claim/issues/new") => browser(&format!("{REPOSITORY}/issues/new")),
        // The welcome card's "How it works", and "Why?" where Epic keeps signing the user out: upstream's answer is about browsers.
        ("svitspindler.com", "/free-game-claimer") if matches!(url.fragment(), Some("setup" | "epic-sign-in")) => browser(&format!("{REPOSITORY}#use")),
        ("github.com", "/spin311/epic-free-games-claim") => browser(REPOSITORY),
        _ => browser(url.as_str()),
    }
}

/// Gives the file's name.
pub fn save_csv(text: &str) -> Result<String, String> {
    let directory = dirs::download_dir().ok_or("no Downloads folder")?;
    // Its name is upstream's.
    let mut names = std::iter::once("claimed-games.csv".into()).chain((2..).map(|n| format!("claimed-games {n}.csv")));
    let name: String = names.find(|name| !directory.join(name).exists()).expect("the names never end");
    write_private(&directory.join(&name), text).map(|()| name).map_err(|error| error.to_string())
}

/// For src/server/acceptance.rs.
#[cfg(all(test, unix))]
pub use tests::served;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::course::RUN_KEY;

    fn storage() -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage
    }

    fn opened(address: &str) -> String {
        match destination(address, &storage()) {
            Some(Destination::Browser(url)) => url,
            other => panic!("{address}: {other:?}"),
        }
    }

    #[test]
    fn a_window_of_another_size_is_in_the_middle_of_its_screen_and_whole() {
        // The second of two screens, with a bar of 40 at its top.
        let area = PhysicalRect { position: PhysicalPosition::new(-1280, 40), size: PhysicalSize::new(1280, 760) };
        let frame = PhysicalSize::new(0, 30);
        let place = |width, height| in_the_middle(&area, frame, PhysicalSize::new(width, height));
        assert_eq!(place(360, 680), (PhysicalPosition::new(-820, 65), PhysicalSize::new(360, 680)));
        assert_eq!(place(1100, 760), (PhysicalPosition::new(-1190, 40), PhysicalSize::new(1100, 730)));
        assert_eq!(place(2000, 10), (PhysicalPosition::new(-1280, 400), PhysicalSize::new(1280, 10)));
    }

    #[test]
    fn sign_in_links_open_lootnaps_own_window() {
        let mut storage = storage();
        for store in &UPSTREAM.stores {
            assert_eq!(destination(&store.login_url, &storage), Some(Destination::SignIn(&store.id)));
        }
        storage.set("local:primeGamingRegionalHost", json!("luna.amazon.de")).unwrap();
        assert_eq!(destination("https://luna.amazon.de/claims/home", &storage), Some(Destination::SignIn("prime")));
    }

    /// Fab's terms and its browser check count for the session they are passed in, which is Lootnap's.
    #[test]
    fn open_fab_com_opens_lootnaps_own_window() {
        let source = include_str!("../upstream/wxt-dev-wxt/entrypoints/utils/fabGiveaway.ts");
        let page = "https://www.fab.com/limited-time-free";
        assert!(source.contains(&format!("FAB_FREE_PAGE_URL = \"{page}\"")));
        assert_eq!(destination(page, &storage()), Some(Destination::Visit("fab")));
        let asset = "https://www.fab.com/listings/0f0f0f0f-1111-4222-8333-444444444444";
        assert_eq!(opened(asset), asset, "a card's link");
        assert!(store_links(&storage()).iter().any(|link| link == page), "the container's page has to know it too");
    }

    #[test]
    fn what_waits_at_a_store_opens_lootnaps_own_window() {
        let mut storage = storage();
        let code = |platform: &str, page: &str| json!({ "code": "a", "platform": platform, "title": "A", "redeemUrl": page });
        let (gog, steam) = ("https://www.gog.com/en/redeem?extRedeem=1", "https://store.steampowered.com/account/registerkey?key=a");
        storage.set("local:pendingRedemptions", json!([code("GOG", gog), code("Steam", steam)])).unwrap();
        assert_eq!(destination(gog, &storage), Some(Destination::Click(format!("code-{gog}"))));
        assert_eq!(destination(steam, &storage), Some(Destination::Browser(steam.into())), "nothing redeems it there");
        assert_eq!(destination("https://www.gog.com/en/redeem?extRedeem=2", &storage), Some(Destination::Browser("https://www.gog.com/en/redeem?extRedeem=2".into())));
        assert!(store_links(&storage).iter().any(|link| link == gog) && !store_links(&storage).iter().any(|link| link == steam));

        let mut warned = |offer: &str| {
            let error = json!({ "problem": "action", "detailKey": link::LINK_DETAIL_KEY, "game": offer });
            storage.set("local:primeGamingClaimHealth", json!({ "lastError": error })).unwrap();
            let page = format!("https://luna.amazon.com/claims/{offer}");
            assert!(store_links(&storage).contains(&page), "the container's page has to know it too");
            destination(&page, &storage)
        };
        assert_eq!(warned("a-gog/dp/1"), Some(Destination::Click("link-store".into())));
        assert_eq!(warned("a-epic/dp/1"), Some(Destination::Click("link-store".into())), "its page is not known");
        for (key, value) in [
            (link::LINK_PAGE_KEY, json!("https://luna.amazon.com/claims/a-epic/dp/1")),
            ("local:primeGamingCheck", json!(true)),
            ("local:primeGamingClaimEpic", json!(true)),
            ("local:primeGamingGames", json!([{ "title": "A", "link": "https://luna.amazon.com/claims/a-epic/dp/1" }])),
        ] {
            storage.set(key, value).unwrap();
        }
        assert_eq!(destination("https://luna.amazon.com/claims/a-epic/dp/1", &storage), Some(Destination::Visit("prime")), "as the menu's item");
    }

    #[test]
    fn support_and_donations_go_to_lootnaps_developer() {
        assert_eq!(opened("https://svitspindler.com/donate?src=epic-free-games-claim-popup#how-to-donate"), DONATE_URL);
        assert_eq!(opened("https://github.com/spin311/epic-free-games-claim"), REPOSITORY);
        assert!(opened("https://svitspindler.com/contact").starts_with(REPOSITORY));
        assert!(opened("https://github.com/spin311/epic-free-games-claim/issues/new").starts_with(REPOSITORY));
        // The form's way out when a report cannot be sent (src/report.rs).
        let issue = format!("{REPOSITORY}/issues/new?title=&body=What+happened%0AA%26B");
        assert_eq!(opened(&issue), issue);
    }

    #[test]
    fn what_an_app_does_differently_is_explained_by_lootnap() {
        for part in ["?welcome=1#setup", "#setup", "#epic-sign-in"] {
            assert_eq!(opened(&format!("https://svitspindler.com/free-game-claimer{part}")), format!("{REPOSITORY}#use"), "{part}");
        }
        let news = "https://svitspindler.com/free-game-claimer#whats-new";
        assert_eq!(opened(news), news, "it is the extension's");
    }

    #[test]
    fn the_page_connects_to_the_inbox_for_bug_reports_and_nowhere_else_outside() {
        let connections = POLICY.split("; ").find_map(|rule| rule.strip_prefix("connect-src ")).unwrap();
        let outside: Vec<&str> = connections.split(' ').filter(|source| !["'self'", "blob:"].contains(source)).collect();
        assert_eq!(outside, ["https://formspree.io/f/mjyyanzn"]);
        assert!(include_str!("../dist/window.js").contains(outside[0]), "it is the address the form sends to");
    }

    #[test]
    fn only_web_addresses_are_opened() {
        assert_eq!(opened("https://store.steampowered.com/app/1/A/"), "https://store.steampowered.com/app/1/A/");
        for address in ["file:///etc/passwd", "javascript:alert(1)", "http://www.gog.com/", "lootnap://localhost/", "x"] {
            assert_eq!(destination(address, &storage()), None, "{address}");
        }
    }

    #[test]
    fn the_page_takes_the_words_for_the_gift_boxs_place_from_here() {
        let page = include_str!("../dist/window.js");
        for words in ["your Mac", "menu bar", "taskbar", "system tray"] {
            assert!(!page.contains(words), "\"{words}\" is not true on every system");
        }
        assert!(page.contains("__lootnapGiftBox"));
        assert_eq!(notify::GIFT_BOX.contains("menu bar"), cfg!(target_os = "macos"));
    }

    /// page/window-layout.ts asks for upstream's layout of a whole page by its class. Without it the window has the size of a popup.
    #[test]
    fn upstream_still_has_the_layout_the_window_asks_for() {
        assert!(include_str!("../dist/window.js").contains("documentElement.classList.add(\"phone\")"));
        for page in [include_str!("../dist/window.css"), include_str!("../dist/web.css")] {
            assert!(page.contains(".phone body{"));
        }
    }

    #[test]
    fn the_switch_for_start_at_login_shows_what_the_tray_says() {
        let page = include_str!("../dist/window.js");
        assert!(page.contains(&format!("\"{STARTS_AT_LOGIN_KEY}\"")) && page.contains("__lootnapStartsAtLogin"));
        let storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        for (starts_at_login, shown) in [(Some(true), json!(true)), (Some(false), json!(false)), (None, Value::Null)] {
            let state = State { starts_at_login, ..State::default() };
            assert_eq!(first_values(&storage, &state, 0)[STARTS_AT_LOGIN_KEY], shown, "from the first moment on");
        }
    }

    #[test]
    fn the_first_paint_shows_no_old_sign_in() {
        const NOW: u64 = 1_800_000_000_000;
        let mut storage = storage();
        storage.set("local:epicLoggedIn", json!(true)).unwrap();
        storage.set("lootnap:signInsSeen", json!({ "epic": NOW - 60 * 60_000 })).unwrap();
        let shown = |may_start: bool| {
            let state = State { asking: Asking { may_start, ..Asking::default() }, ..State::default() };
            first_values(&storage, &state, NOW)[CHECKING_KEY].clone()
        };
        assert_eq!(shown(true), json!(["Epic Games"]));
        assert_eq!(shown(false), json!([]), "offline: what was recorded, not \"Checking…\" for as long as that lasts");
        let unconfirmed = first_values(&storage, &State::default(), NOW)[UNCONFIRMED_KEY].clone();
        assert_eq!(unconfirmed, json!({ "Epic Games": NOW - 60 * 60_000 }), "and that is not \"Signed in\" either");
        for key in [CHECKING_KEY, UNCONFIRMED_KEY] {
            assert!(include_str!("../dist/window.js").contains(&format!("\"{key}\"")));
        }
    }

    #[test]
    fn a_page_that_connects_anew_is_no_opening() {
        let mut openings = Openings::default();
        openings.expect("a".into());
        assert!(openings.is_one("a") && !openings.is_one("a"), "hidden and shown again, asleep, or the connection was lost");
        openings.expect("only a question".into());
        assert!(!openings.is_one("a") && !openings.is_one("from before this process"));
        (0..200).for_each(|n| openings.expect(n.to_string()));
        assert!(openings.is_one("199") && openings.expected.len() < 101);
    }

    #[test]
    fn a_store_that_is_not_known_or_being_asked_is_not_told_as_never_signed_in() {
        const NOW: u64 = 1_800_000_000_000;
        let mut storage = storage();
        let gog = UPSTREAM.stores.iter().find(|store| store.id == "gog").unwrap();
        let flags = |storage: &Storage, checking: &[&str]| {
            let shown = store_values(storage, gog, None, checking, Visits { opened: Some(NOW), back: None }, NOW);
            (shown["signedIn"].clone(), shown["isUnknown"] == true, shown["isChecking"] == true)
        };
        assert_eq!(flags(&storage, &[]), (Value::Null, false, false), "nobody ever signed in");
        storage.set("lootnap:signInsSeen", json!({ "gog": 5 })).unwrap();
        assert_eq!(flags(&storage, &[]), (Value::Null, true, false));
        assert_eq!(flags(&storage, &["Steam"]), (Value::Null, true, false));
        assert_eq!(flags(&storage, &["GOG"]), (Value::Null, true, true));
        storage.set("local:gogLoggedIn", json!(false)).unwrap();
        assert_eq!(flags(&storage, &[]), (json!(false), false, false));
        storage.set("local:gogLoggedIn", json!(true)).unwrap();
        assert_eq!(flags(&storage, &[]), (json!(true), true, false), "it said so long ago");
        storage.set("lootnap:signInsSeen", json!({ "gog": NOW - 1 })).unwrap();
        assert_eq!(flags(&storage, &[]), (json!(true), false, false));
        let shown = |storage: &Storage| store_values(storage, gog, None, &[], Visits { opened: Some(NOW - 60 * 60_000), back: None }, NOW)["isUnknown"] == true;
        storage.set("lootnap:signInsSeen", json!({ "gog": NOW - 61 * 60_000 })).unwrap();
        assert!(shown(&storage), "switched off, so nobody has asked it for an hour");
        storage.set("local:gogCheck", json!(true)).unwrap();
        assert!(!shown(&storage), "it was fresh when the window was opened");
    }

    #[test]
    fn a_store_the_user_is_signing_in_to_is_not_called_signed_out() {
        let mut storage = storage();
        storage.set("local:gogLoggedIn", json!(false)).unwrap();
        storage.set("local:epicLoggedIn", json!(false)).unwrap();
        let shown = |storage: &Storage, signing_in| {
            let values: Map<String, Value> = login_values(storage, signing_in).collect();
            (values["local:gogLoggedIn"].clone(), values["local:epicLoggedIn"].clone())
        };
        assert_eq!(shown(&storage, None), (json!(false), json!(false)));
        assert_eq!(shown(&storage, Some("gog")), (Value::Null, json!(false)));
        storage.set("local:gogLoggedIn", json!(true)).unwrap();
        assert_eq!(shown(&storage, Some("gog")).0, json!(true));
    }

    #[test]
    fn the_window_says_that_the_next_check_waits_for_the_internet() {
        let mut storage = storage();
        assert_eq!(next_check(&storage, false, true, 0), "", "upstream's line says when");
        assert_eq!(next_check(&storage, false, false, 0), "The next check waits for the internet");
        assert_eq!(next_check(&storage, true, false, 0), "");
        storage.set("local:active", json!(false)).unwrap();
        assert_eq!(next_check(&storage, false, false, 0), "", "it would not come");
    }

    #[test]
    fn the_trays_words_arrive_as_one_line_each() {
        for word in [Word::Show, Word::Report, Word::Store, Word::Connection, Word::State(State { is_busy: true, is_claiming: false, signing_in: Some("gog".into()), starts_at_login: Some(true), asking: Asking { running: vec!["epic".into()], tried: [("epic".to_string(), 5)].into(), may_start: true } }), Word::Say("a\nb".into()), Word::Finished] {
            let line = serde_json::to_string(&word).unwrap();
            assert!(!line.contains('\n'));
            assert_eq!(serde_json::from_str::<Word>(&line).unwrap(), word);
        }
    }

    /// The page's process and a claim run's, on one file.
    fn window_and_run(name: &str) -> (PathBuf, Storage, Storage) {
        let directory = std::env::temp_dir().join(format!("lootnap-window-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let open = || Storage::open(directory.join("storage.json")).unwrap();
        (directory.clone(), open(), open())
    }

    #[test]
    fn a_change_that_the_page_wrote_over_is_no_news() {
        let (directory, mut window, mut run) = window_and_run("overlap");
        run.set("local:claimFrequency", json!("daily")).unwrap();
        run.set("local:counter", json!(1)).unwrap();
        run.set("local:epicLoggedIn", json!(false)).unwrap();
        run.set("local:gogLoggedIn", json!(false)).unwrap();
        run.set(IS_CLAIMING_KEY, json!(true)).unwrap();
        window.set("local:claimFrequency", json!("hourly")).unwrap();
        window.set(ALARMS_KEY, json!([])).unwrap();
        run.set(ALARMS_KEY, json!([1])).unwrap();
        let changes = window.refresh().unwrap();
        let expected = json!({
            "local:claimFrequency": "hourly", "local:counter": 1, "local:epicLoggedIn": false, "local:gogLoggedIn": null,
        });
        assert_eq!(json!(changed_values(&changes, &window, Some("gog"))), expected);
        run.set("local:counter", Value::Null).unwrap();
        let changes = window.refresh().unwrap();
        assert_eq!(json!(changed_values(&changes, &window, None)), json!({ "local:counter": null }));
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_run_that_ended_before_the_page_loaded_is_told_after_it() {
        let (directory, mut window, mut run) = window_and_run("finished");
        run.set(LAST_RUN_KEY, json!({ "at": 1, "summary": "nothing new" })).unwrap();
        // The page's own write, as it starts.
        window.set("local:activeTab", json!("main")).unwrap();
        run.set(LAST_RUN_KEY, json!({ "at": 2, "summary": "claimed Some Game" })).unwrap();
        run.set("local:counter", json!(1)).unwrap();
        assert_eq!(finished_run(&window.refresh().unwrap()).unwrap(), "Check finished: claimed Some Game.");
        assert_eq!(finished_run(&window.refresh().unwrap()), None, "once");
        run.set(LAST_RUN_KEY, json!({ "at": 3, "summary": "nothing new", "isQuiet": true })).unwrap();
        assert_eq!(finished_run(&window.refresh().unwrap()), None, "nobody asked for it");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    /// The container's page as its own process has it: where what happens goes.
    pub fn served(storage: Storage) -> Sender<WindowEvent> {
        let (events, received) = mpsc::channel();
        let main = MainWindow::new(None, storage, PathBuf::new(), State::default());
        std::thread::spawn(move || main.run(&received));
        events
    }

    /// The page in one more browser: what it hears.
    fn visited(events: &Sender<WindowEvent>, id: &str) -> Receiver<(String, Value)> {
        let (heard, hears) = mpsc::channel();
        let page = Page::new(id.into(), move |name, args| heard.send((name.into(), json!(args))).is_ok());
        events.send(WindowEvent::Loaded(page)).unwrap();
        hears
    }

    fn asked(events: &Sender<WindowEvent>, call: Value) -> Result<Value, String> {
        let (reply, replied) = mpsc::channel();
        events.send(WindowEvent::Call(call, Box::new(move |result| drop(reply.send(result))))).unwrap();
        replied.recv_timeout(Duration::from_secs(5)).expect("an answer at once")
    }

    /// What the page has heard by now of `name`.
    fn heard(events: &Sender<WindowEvent>, hears: &Receiver<(String, Value)>, name: &str) -> Vec<Value> {
        // Answered after all that came before it.
        asked(events, json!({ "op": "mayNotify" })).unwrap();
        hears.try_iter().filter(|(told, _)| told == name).map(|(_, args)| args).collect()
    }

    /// Has a page start, load, and be told all that it is told then. What it shows of Epic at each step, as page/window-login-status.tsx does.
    fn labels_of_an_opening(events: &Sender<WindowEvent>) -> Vec<&'static str> {
        let (reply, script) = mpsc::channel();
        events.send(WindowEvent::Start(Box::new(move |script| reply.send(script).unwrap()))).unwrap();
        let script = script.recv().unwrap();
        let start = |name: &str| -> Value {
            let line = script.lines().find_map(|line| line.strip_prefix(&format!("var __lootnap{name} = "))).unwrap();
            serde_json::from_str(line.trim_end_matches(';')).unwrap()
        };
        let mut values = start("Storage").as_object().unwrap().clone();
        let label = |values: &Map<String, Value>| {
            if values[CHECKING_KEY].as_array().unwrap().contains(&json!("Epic Games")) {
                "Checking…"
            } else if values[UNCONFIRMED_KEY].get("Epic Games").is_some() {
                "No answer lately"
            } else if values["local:epicLoggedIn"] == true {
                "Signed in"
            } else {
                "Signed out"
            }
        };
        let mut labels = vec![label(&values)];
        let hears = visited(events, start("Page").as_str().unwrap());
        for told in heard(events, &hears, "storageChanged") {
            values.extend(told[0].as_object().unwrap().clone());
            labels.push(label(&values));
        }
        labels
    }

    #[test]
    fn a_page_that_opens_never_shows_an_old_signed_in() {
        let last_said_an_hour_ago = || {
            let mut storage = storage();
            storage.set("local:epicLoggedIn", json!(true)).unwrap();
            storage.set("lootnap:signInsSeen", json!({ "epic": now_ms() - 61 * 60_000 })).unwrap();
            served(storage)
        };
        let is_right = |labels: &[&str]| labels.len() > 2 && labels.iter().all(|label| *label == "No answer lately");
        let first = labels_of_an_opening(&last_said_an_hour_ago());

        let events = last_said_an_hour_ago();
        // Its answer was new when it opened, and it has only connected anew.
        let open = visited(&events, "open since the morning");
        heard(&events, &open, "storageChanged");
        let second = labels_of_an_opening(&events);
        assert!(is_right(&first) && is_right(&second), "the first page: {first:?}, one beside another: {second:?}");
    }

    #[test]
    fn a_click_on_a_cards_claim_is_answered_at_once_and_its_end_is_told() {
        let events = served(storage());
        let hears = visited(&events, "a");
        heard(&events, &hears, "runEnded");
        let store = &UPSTREAM.stores[0].platform;
        let claim = json!({ "op": "claimListedGame", "platform": store, "link": "https://store.epicgames.com/en-US/p/a" });
        // The web server in between waits a minute, and a claim may take longer.
        assert_eq!(asked(&events, claim), Ok(Value::Null));
        events.send(WindowEvent::Tray(State { is_busy: true, is_claiming: true, ..State::default() })).unwrap();
        assert!(heard(&events, &hears, "runEnded").is_empty(), "it is going");
        events.send(WindowEvent::Tray(State::default())).unwrap();
        assert_eq!(heard(&events, &hears, "runEnded").len(), 1);
        // It may have ended while the page was away.
        assert_eq!(heard(&events, &visited(&events, "a"), "runEnded").len(), 1);
    }

    #[test]
    fn try_again_shows_the_captcha_of_the_run_that_is_going_on() {
        let (directory, window, mut run) = window_and_run("try-again");
        run.set(RUN_KEY, json!({ "startedAt": 1, "waits": "p/a" })).unwrap();
        let events = served(window);
        let try_again = json!({ "op": "retryEpicClaim", "platform": UPSTREAM.stores[0].platform });
        let mut is_asked = || {
            run.refresh().unwrap();
            course::is_show_asked(&run)
        };
        assert_eq!(asked(&events, try_again.clone()), Ok(Value::Null));
        assert!(!is_asked(), "that run was killed, so the tray starts another");
        events.send(WindowEvent::Tray(State { is_busy: true, is_claiming: true, ..State::default() })).unwrap();
        assert_eq!(asked(&events, try_again.clone()), Ok(json!(true)), "not refused as busy");
        assert!(is_asked());
        let mut fabs = Storage::open(directory.join("storage.json")).unwrap();
        fabs.set(RUN_KEY, json!({ "startedAt": 1, "waits": FAB })).unwrap();
        assert_eq!(asked(&events, try_again), Ok(Value::Null), "Epic's is another");
        fabs.refresh().unwrap();
        assert!(!course::is_show_asked(&fabs));
        assert_eq!(asked(&events, json!({ "op": "retryEpicClaim", "platform": FAB })), Ok(json!(true)));
        fabs.refresh().unwrap();
        assert!(course::is_show_asked(&fabs));
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_click_before_the_page_can_be_told_anything_does_not_count_as_a_run_that_ended() {
        let events = served(storage());
        let store = &UPSTREAM.stores[0].platform;
        asked(&events, json!({ "op": "claimListedGame", "platform": store, "link": "https://store.epicgames.com/en-US/p/a" })).unwrap();
        let hears = visited(&events, "a");
        assert!(heard(&events, &hears, "runEnded").is_empty(), "the tray has yet to start it");
        // The tray's word on each click: here it started none.
        events.send(WindowEvent::Tray(State::default())).unwrap();
        assert_eq!(heard(&events, &hears, "runEnded").len(), 1);
    }

    #[test]
    fn a_write_from_before_the_page_has_loaded_is_counted_too() {
        let events = served(storage());
        asked(&events, json!({ "op": "storageSet", "key": "local:active", "value": false, "page": "a", "n": 3 })).unwrap();
        let hears = visited(&events, "a");
        let told = heard(&events, &hears, "storageChanged");
        assert!(!told.is_empty() && told.iter().all(|args| args[1] == 3), "{told:?}");
        assert!(heard(&events, &visited(&events, "b"), "storageChanged").iter().all(|args| args[1] == 0), "another page counts its own");
    }

    #[test]
    fn a_page_that_starts_takes_no_news_from_another() {
        let (directory, window, mut run) = window_and_run("start");
        let events = served(window);
        let hears = visited(&events, "a");
        heard(&events, &hears, "notice");
        run.set(LAST_RUN_KEY, json!({ "at": 1, "summary": "claimed Some Game" })).unwrap();
        let (reply, script) = mpsc::channel();
        events.send(WindowEvent::Start(Box::new(move |script| reply.send(script).unwrap()))).unwrap();
        script.recv().unwrap();
        assert_eq!(heard(&events, &hears, "notice"), [json!(["Check finished: claimed Some Game."])]);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_change_is_not_called_saved_while_the_file_cannot_be_read() {
        let (directory, ..) = window_and_run("unread");
        let path = directory.join("storage.json");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(&path, "{ damaged").unwrap();
        let events = served(Storage::open_or_wait(path.clone()));
        let hears = visited(&events, "a");
        let write = json!({ "op": "storageSet", "key": "local:active", "value": false, "page": "a", "n": 1 });
        assert!(asked(&events, write.clone()).is_err());
        assert!(heard(&events, &hears, "notice")[0][0].as_str().unwrap().starts_with("Your change was not saved: "));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ damaged");
        // Once it can be read, all is well again.
        std::fs::write(&path, r#"{ "local:counter": 7 }"#).unwrap();
        assert!(asked(&events, write).is_ok());
        let told = heard(&events, &hears, "storageChanged");
        assert!(told.iter().any(|args| args[0]["local:counter"] == 7), "{told:?}");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_open_window_says_that_its_settings_cannot_be_read_any_more() {
        let (directory, window, mut run) = window_and_run("lost");
        run.set("local:counter", json!(1)).unwrap();
        let events = served(window);
        let hears = visited(&events, "a");
        let path = directory.join("storage.json");
        let hear = || {
            let end = Instant::now() + UNREADABLE_AFTER * 3;
            std::iter::from_fn(|| hears.recv_timeout(end.saturating_duration_since(Instant::now())).ok()).find(|(name, _)| name == "stay").map(|(_, args)| args)
        };
        std::fs::write(&path, "{ damaged").unwrap();
        let said = hear().expect("the window says so")[0].as_str().unwrap().to_string();
        assert!(said.starts_with("Lootnap claims nothing now. ") && said.contains("damaged"), "{said}");
        std::fs::write(&path, r#"{ "local:counter": 7 }"#).unwrap();
        assert_eq!(hear().unwrap(), json!([""]), "all is well again");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    /// Imported by its address, so the bundler does not notice one that is missing.
    #[test]
    fn the_window_finds_upstreams_rules_that_it_loads_only_when_needed() {
        let (page, rules) = (include_str!("../dist/window.js"), include_str!("../dist/schedule.js"));
        let exported = &rules[rules.rfind("export{").unwrap()..];
        for name in ["initializeAlarms", "handleNotifySwitch", "showRunResult"] {
            assert!(page.contains(&format!(".{name}(")) && exported.contains(name), "{name}");
        }
    }

    #[test]
    fn a_run_is_checking_only_while_both_say_so() {
        let mut storage = storage();
        let claiming = State { is_claiming: true, ..State::default() };
        assert!(!is_checking(&claiming, &storage), "over, and the tray has not seen it yet");
        storage.set(IS_CLAIMING_KEY, json!(true)).unwrap();
        assert!(is_checking(&claiming, &storage));
        assert!(!is_checking(&State::default(), &storage), "killed");
    }

    #[test]
    fn a_new_user_gets_no_whats_new() {
        let mut storage = storage();
        storage.set("local:welcomePending", json!(false)).unwrap();
        assert!(is_new_user(&storage), "also with the welcome answered");
        storage.set(INSTALLED_KEY, json!("4.3.3")).unwrap();
        assert!(!is_new_user(&storage));
        assert!(include_str!("../dist/window.js").contains("__lootnapIsNew"));
    }

    #[test]
    fn the_user_hears_how_a_run_ended() {
        let run = json!({ "at": 1, "summary": "claimed Some Game" });
        assert_eq!(finished_text(&run).unwrap(), "Check finished: claimed Some Game.");
        assert_eq!(finished_text(&Value::Null), None);
    }

    #[test]
    fn a_refused_click_says_what_to_wait_for() {
        assert!(busy_text(true).contains("checking"));
        assert!(busy_text(false).contains("if one is open"), "it may also be an update");
    }

    #[test]
    fn the_page_gets_the_extensions_values_only() {
        let mut storage = storage();
        storage.set(ALARMS_KEY, json!([])).unwrap();
        storage.set(INSTALLED_KEY, json!("4.3.3")).unwrap();
        storage.set(IS_CLAIMING_KEY, json!(true)).unwrap();
        storage.set("local:counter", json!(3)).unwrap();
        assert_eq!(page_values(&storage), Map::from_iter([("local:counter".to_string(), json!(3))]));
    }

    #[test]
    fn before_the_first_run_the_page_gets_the_welcome_and_lootnaps_schedule() {
        let mut storage = storage();
        let shown = |storage: &Storage| {
            let values = page_values(storage);
            (values.get("local:welcomePending").cloned(), values.get("local:claimFrequency").cloned())
        };
        assert_eq!(shown(&storage), (Some(json!(true)), Some(json!("every_6_hours"))));
        assert!(storage.values().is_empty(), "it is not stored");
        storage.set("local:welcomePending", json!(false)).unwrap();
        storage.set("local:claimFrequency", json!("hourly")).unwrap();
        assert_eq!(shown(&storage), (Some(json!(false)), Some(json!("hourly"))), "the user's choice stays");
        storage.set("local:welcomePending", Value::Null).unwrap();
        storage.set(INSTALLED_KEY, json!("4.3.3")).unwrap();
        assert_eq!(shown(&storage), (None, Some(json!("hourly"))));
    }
}
