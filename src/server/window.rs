//! What the main window shows on a computer that is connected to a server (docs/server.md): that server's Lootnap, on the page and in the
//! window that this computer's own has too (src/window.rs). A store's window, which is on the server's desktop, gets one here as well.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use tauri::async_runtime::JoinHandle;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Theme, Url, WebviewUrl, WindowEvent as SystemEvent};

use super::tunnel::Tunnel;
use super::{Client, Connection, Server};
use crate::container::StoreWindow;
use crate::storage::Storage;
use crate::window::{BACKGROUND, CLOCK, PROFILE, Page, STARTS_AT_LOGIN_KEY, WINDOW, WindowEvent, open_in_browser, save_csv, tell_tray};
use crate::{notify, secret, store_window};

const STORE: &str = "store";
/// How long a window the user has closed may take to be gone on the server as well: longer than the call for it (src/server/client.rs).
const CLOSING: Duration = Duration::from_secs(30);

pub struct ServerPage {
    app: AppHandle,
    connection: Connection,
    /// The tunnel's, without the word that lets the window in.
    port: u16,
    word: String,
    tunnel: JoinHandle<()>,
    starts_at_login: Arc<Mutex<Option<bool>>>,
    /// See `in_turn`.
    is_over: Arc<Mutex<bool>>,
    /// None until it has loaded.
    page: Option<Page>,
    /// What came until then: a function of the page's, and what it gets.
    untold: Vec<(&'static str, Value)>,
}

/// The stores' windows on the server's desktop, as far as they matter here.
#[derive(Default)]
struct Desktop {
    /// Those that need the user, the one in front last.
    needed: Vec<String>,
    /// Those the user has closed here, until they are gone there too.
    closed: Vec<String>,
    closed_at: Option<Instant>,
}

impl Desktop {
    /// Gives the title of the one to show.
    fn hear(&mut self, windows: &[StoreWindow], now: Instant) -> Option<String> {
        let needed = || windows.iter().filter(|window| window.needs_user);
        self.needed = needed().map(|window| window.id.clone()).collect();
        self.closed.retain(|id| self.needed.contains(id));
        // The id may be another window's by now: the desktop gives it to the next one, and the list without it may have reached nobody.
        if self.closed_at.is_some_and(|at| now.duration_since(at) >= CLOSING) {
            self.closed.clear();
        }
        needed().rfind(|window| !self.closed.contains(&window.id)).map(|window| window.title.clone())
    }

    /// The user has closed the window that shows them. Gives those for the server to close, a popup before the window it belongs to.
    fn close(&mut self, now: Instant) -> Vec<String> {
        self.closed.clone_from(&self.needed);
        self.closed_at = Some(now);
        self.needed.iter().rev().cloned().collect()
    }
}

/// The user is back at the window. Before its page has loaded there is nothing to tell: that is an opening.
fn come_back(page: Option<&Page>) {
    if let Some(page) = page {
        page.tell("cameBack", &[]);
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().expect("no thread ends with it")
}

/// One at a time, or two calls would each open a window for the store. And none once the connection is over. Not for the main thread, which
/// `show` waits for.
fn in_turn<T>(is_over: &Mutex<bool>, show: impl FnOnce() -> T) -> Option<T> {
    let is_over = lock(is_over);
    (!*is_over).then(show)
}

/// In front of this computer's other windows, if it is there already.
pub fn bring_store(app: &AppHandle) {
    app.get_webview_window(STORE).iter().for_each(store_window::show);
}

/// Whether that is a page of the tunnel at `port`.
pub fn is_from(url: &Url, port: u16) -> bool {
    url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port() == Some(port)
}

fn address(port: u16, word: &str, path: &str) -> Url {
    Url::parse(&format!("http://{}:{port}/{word}{path}", Ipv4Addr::LOCALHOST)).expect("the tunnel's address is valid")
}

impl ServerPage {
    pub fn new(app: &AppHandle, connection: Connection, starts_at_login: Option<bool>, data_dir: &Path) -> ServerPage {
        let server = match &connection {
            Connection::To(server) => Some(server.clone()),
            Connection::Damaged => None,
        };
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port for the window");
        listener.set_nonblocking(true).expect("a listener need not block");
        let port = listener.local_addr().expect("the port is known").port();
        let word = secret::random();
        let (starts_at_login, is_over) = (Arc::new(Mutex::new(starts_at_login)), Arc::new(Mutex::new(false)));
        let own = {
            let (app, server, starts_at_login, is_over) = (app.clone(), server.clone(), starts_at_login.clone(), is_over.clone());
            let data_dir = data_dir.to_path_buf();
            let (store, desktop) = (address(port, &word, "/store"), Arc::new(Mutex::new(Desktop::default())));
            move |call: &Value| {
                let text = |name: &str| call[name].as_str().ok_or(format!("no {name}"));
                // The server may not have this computer start anything else.
                match text("op")? {
                    "start" => Ok(json!(start_script(server.as_ref(), *lock(&starts_at_login), &claimed(&data_dir)))),
                    "open" => match Url::parse(text("url")?) {
                        Ok(url) if url.scheme() == "https" => open_in_browser(&app, url.as_str()),
                        _ => Err("not a web address".into()),
                    },
                    "saveCsv" => save_csv(text("text")?).map(Value::from),
                    "startAtLogin" => tell_tray(if call["on"] == true { "login-on" } else { "login-off" }),
                    // As its item in the menu. The tray then has this window show this computer's own page (`run`).
                    "disconnect" => tell_tray("disconnect"),
                    // The tray then has this window show the other page (`run`).
                    "wideLayout" => super::set_wide(call["on"] == true, &data_dir).and_then(|()| tell_tray("connected")),
                    "showStore" => {
                        bring_store(&app);
                        Ok(Value::Null)
                    }
                    "desktop" => {
                        let windows: Vec<StoreWindow> = serde_json::from_value(call["windows"].clone()).map_err(|error| error.to_string())?;
                        let client = server.clone().map(Client::new).ok_or("no server")?;
                        let shown = in_turn(&is_over, || {
                            // Not locked any more while the main thread is asked for a window: a click on its cross waits for this there.
                            let title = lock(&desktop).hear(&windows, Instant::now());
                            show_store(&app, title, &store, client, &desktop)
                        });
                        shown.unwrap_or(Ok(())).map(|()| Value::Null).map_err(|error| error.to_string())
                    }
                    op => Err(format!("unknown call {op}")),
                }
            }
        };
        let tunnel = Arc::new(Tunnel { client: server.map(Client::new), word: word.clone(), own: Box::new(own) });
        let tunnel = tauri::async_runtime::spawn(async move {
            tunnel.serve(tokio::net::TcpListener::from_std(listener).expect("it does not block")).await;
        });
        ServerPage { app: app.clone(), connection, port, word, tunnel, starts_at_login, is_over, page: None, untold: Vec::new() }
    }

    pub fn address(&self) -> Url {
        address(self.port, &self.word, "")
    }

    pub fn is_wide(&self) -> bool {
        matches!(&self.connection, Connection::To(server) if server.is_wide)
    }

    /// Until this computer has another connection, or none any more.
    pub fn run(mut self, received: &Receiver<WindowEvent>, data_dir: &Path) {
        for event in received {
            match event {
                WindowEvent::Loaded(page) => {
                    for (name, value) in self.untold.drain(..) {
                        page.tell(name, &[value]);
                    }
                    self.page = Some(page);
                }
                WindowEvent::Tray(state) => {
                    *lock(&self.starts_at_login) = state.starts_at_login;
                    self.tell("storageChanged", json!(Map::from_iter([(STARTS_AT_LOGIN_KEY.to_string(), json!(state.starts_at_login))])));
                }
                WindowEvent::Say(text) => self.tell("notice", json!(text)),
                WindowEvent::Report => self.tell("report", Value::Null),
                WindowEvent::CameBack => come_back(self.page.as_ref()),
                // Of this computer's own page, which is just making way.
                WindowEvent::Call(_, reply) => reply(Err("this computer is connected to a server".into())),
                WindowEvent::Connection if super::connection(data_dir).as_ref() != Some(&self.connection) => break,
                _ => {}
            }
        }
        self.tunnel.abort();
        // A call may still be at work. Its window is there after this, and none comes any more.
        *lock(&self.is_over) = true;
        if let Some(store) = self.app.get_webview_window(STORE) {
            let _ = store.destroy();
            end_if_closed(&self.app);
        }
    }

    fn tell(&mut self, name: &'static str, value: Value) {
        match &self.page {
            Some(page) => drop(page.tell(name, &[value])),
            None => self.untold.push((name, value)),
        }
    }
}

/// What this computer claimed itself, before it had a server. The page adds it to what that one has (page/window-own-claims.ts).
fn claimed(data_dir: &Path) -> Value {
    Storage::open(data_dir.join("storage.json"))
        .map_or(Value::Null, |storage| json!({ "counter": storage.get("local:counter"), "history": storage.get("local:claimHistory") }))
}

/// After the server's: what is of this computer in the values that the page starts with (`start_script` in src/window.rs).
fn start_script(server: Option<&Server>, starts_at_login: Option<bool>, claimed: &Value) -> String {
    let values = [
        ("GiftBox", json!(notify::GIFT_BOX)),
        ("StartsAtLogin", json!(starts_at_login)),
        ("Clock", json!(*CLOCK)),
        ("Server", json!(server.map(Server::name))),
        ("IsWide", json!(server.is_some_and(|server| server.is_wide))),
        ("Claimed", json!(claimed)),
    ];
    let values = values.map(|(name, value)| format!("var __lootnap{name} = {value};\n")).concat();
    format!("{values}__lootnapStorage[{}] = {};\n", json!(STARTS_AT_LOGIN_KEY), json!(starts_at_login))
}

/// Once a store's window is gone: the user may have closed the main one before it, which only hides that (src/window.rs).
fn end_if_closed(app: &AppHandle) {
    // On macOS a window in the Dock is not visible either.
    let is_closed = |main: tauri::WebviewWindow| !main.is_visible().unwrap_or(true) && !main.is_minimized().unwrap_or(true);
    if app.get_webview_window(WINDOW).is_some_and(is_closed) {
        app.exit(0);
    }
}

/// `title`: of the store's window that needs the user. None: there is none, or no longer.
fn show_store(app: &AppHandle, title: Option<String>, address: &Url, client: Client, desktop: &Arc<Mutex<Desktop>>) -> tauri::Result<()> {
    let (title, open) = (title, app.get_webview_window(STORE));
    let title = match (title, open) {
        (Some(title), None) => title,
        (Some(title), Some(window)) => return window.set_title(&title),
        (None, Some(window)) => {
            window.destroy()?;
            end_if_closed(app);
            return Ok(());
        }
        (None, None) => return Ok(()),
    };
    let port = address.port().unwrap_or_default();
    let builder = store_window::builder(app, STORE, WebviewUrl::External(address.clone()))
        .title(title)
        // Until `show`.
        .visible(false)
        .prevent_overflow()
        .theme(Some(Theme::Dark))
        .background_color(BACKGROUND)
        .profile_identifier(PROFILE)
        .on_navigation(move |url| is_from(url, port))
        .on_new_window(|_, _| NewWindowResponse::Deny);
    #[cfg(target_os = "linux")]
    let builder = builder.data_directory(crate::window::profile_dir(app)?);
    let window = builder.build()?;
    let (app, client, desktop) = (app.clone(), Arc::new(client), desktop.clone());
    window.on_window_event(move |event| {
        // Only the user's: `destroy` asks nobody.
        if let SystemEvent::CloseRequested { .. } = event {
            let ids = lock(&desktop).close(Instant::now());
            let (app, client, desktop) = (app.clone(), client.clone(), desktop.clone());
            std::thread::spawn(move || {
                let is_told = ids.iter().all(|id| client.call(&json!({ "op": "closeWindow", "id": id })).is_ok());
                if !is_told {
                    // They are still there, and may come up again.
                    lock(&desktop).closed.clear();
                }
                // Not before the server knows.
                end_if_closed(&app);
            });
        }
    });
    store_window::show(&window);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: &str, needs_user: bool) -> StoreWindow {
        StoreWindow { id: id.into(), title: format!("Window {id}"), needs_user }
    }

    #[test]
    fn a_stores_window_shows_while_one_needs_the_user() {
        let (mut desktop, now) = (Desktop::default(), Instant::now());
        assert_eq!(desktop.hear(&[], now), None);
        assert_eq!(desktop.hear(&[window("a", false)], now), None, "a claim at work");
        assert_eq!(desktop.hear(&[window("a", true)], now).as_deref(), Some("Window a"));
        assert_eq!(desktop.hear(&[window("a", true), window("b", true)], now).as_deref(), Some("Window b"), "the one in front");
        assert_eq!(desktop.hear(&[window("a", true), window("c", false)], now).as_deref(), Some("Window a"));
        assert_eq!(desktop.hear(&[window("a", false)], now), None, "the captcha is solved");
    }

    #[test]
    fn a_window_the_user_closed_does_not_come_back() {
        let (mut desktop, now) = (Desktop::default(), Instant::now());
        let (page, popup) = (window("a", true), window("b", true));
        desktop.hear(&[page.clone(), popup.clone()], now);
        assert_eq!(desktop.close(now), ["b", "a"]);
        assert_eq!(desktop.hear(&[page.clone(), popup], now), None, "the server is still closing them");
        assert_eq!(desktop.hear(std::slice::from_ref(&page), now), None);
        assert_eq!(desktop.hear(&[page.clone(), window("c", true)], now).as_deref(), Some("Window c"), "another one");
        desktop.hear(&[], now);
        assert!(desktop.hear(&[page], now).is_some(), "asked for again");
    }

    /// The next store's window can have the id of the last one. Nobody may have heard that this one was gone: the page listens only while
    /// it can be seen.
    #[test]
    fn a_closed_windows_id_counts_again_once_the_server_had_time_to_close_it() {
        let (mut desktop, now) = (Desktop::default(), Instant::now());
        desktop.hear(&[window("a", true)], now);
        desktop.close(now);
        assert_eq!(desktop.hear(&[window("a", true)], now + CLOSING / 2), None);
        assert_eq!(desktop.hear(&[window("a", true)], now + CLOSING).as_deref(), Some("Window a"), "a captcha hours later");
    }

    #[test]
    fn a_stores_window_is_shown_by_one_call_at_a_time_and_by_none_after_the_end() {
        let (is_over, at_work) = (Mutex::new(false), Mutex::new(()));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    in_turn(&is_over, || {
                        let _alone = at_work.try_lock().expect("another call is at it");
                        std::thread::sleep(Duration::from_millis(20));
                    })
                });
            }
        });
        *lock(&is_over) = true;
        assert_eq!(in_turn(&is_over, || "a window"), None);
    }

    #[test]
    fn the_page_starts_with_what_is_of_this_computer() {
        let server = Server { host: "nas".into(), port: 5800, certificate: None, key: "secret".into(), is_wide: true };
        let data_dir = std::env::temp_dir().join(format!("lootnap-own-claims-test-{}", std::process::id()));
        let mut storage = Storage::open(data_dir.join("storage.json")).unwrap();
        storage.set("local:counter", json!(39)).unwrap();
        storage.set("local:claimHistory", json!([{ "title": "A" }])).unwrap();
        let script = start_script(Some(&server), Some(true), &claimed(&data_dir));
        assert!(script.contains("var __lootnapClaimed = {\"counter\":39,\"history\":[{\"title\":\"A\"}]};\n"), "{script}");
        std::fs::write(data_dir.join("storage.json"), "damaged").unwrap();
        assert_eq!(claimed(&data_dir), Value::Null);
        std::fs::remove_dir_all(data_dir).unwrap();
        assert!(script.contains("var __lootnapServer = \"nas:5800\";\n") && script.contains(notify::GIFT_BOX));
        assert!(script.ends_with("__lootnapStorage[\"lootnap:startsAtLogin\"] = true;\n"), "{script}");
        assert!(script.contains("var __lootnapIsWide = true;\n") && !script.contains("secret"));
        for page in [include_str!("../../dist/window.js"), include_str!("../../dist/web.js")] {
            assert!(["Server", "IsWide", "Claimed"].iter().all(|name| page.contains(&format!("__lootnap{name}"))));
            assert!(page.contains("(\"disconnect\",{})"), "its button in the settings");
        }
    }

    #[test]
    fn the_page_hears_that_the_user_is_back() {
        let (heard, hears) = std::sync::mpsc::channel();
        come_back(None);
        come_back(Some(&Page::new(String::new(), move |name, args| heard.send((name.to_string(), args.len())).is_ok())));
        assert_eq!(hears.try_iter().collect::<Vec<_>>(), [("cameBack".to_string(), 0)]);
        assert!(include_str!("../../dist/window.js").contains("cameBack:"));
    }

    #[test]
    fn the_window_goes_to_the_tunnel_and_nowhere_else() {
        assert!(is_from(&address(5, "word", "/store"), 5));
        for other in ["http://127.0.0.1:6/", "https://127.0.0.1:5/", "http://127.0.0.1/", "http://localhost:5/", "lootnap://localhost/", "about:blank"] {
            assert!(!is_from(&Url::parse(other).unwrap(), 5), "{other}");
        }
    }
}
