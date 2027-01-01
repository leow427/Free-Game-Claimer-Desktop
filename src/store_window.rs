//! A webview window on a store's site, with Lootnap's page bundle in it, for claim runs and for signing in.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::Mutex;

use serde_json::{Value, json};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::{NewWindowFeatures, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

use crate::{container, epic_session};

const CONTENT_BUNDLE: &str = include_str!("../dist/content.js");
/// Upstream's capture mode: walks Epic's checkout and stops before the order's click.
const CAPTURE_BUNDLE: &str = include_str!("../dist/content-capture.js");
const FRAME_BUNDLE: &str = include_str!("../dist/frame.js");

/// How the labels of `open_popup`'s windows start.
pub const POPUP_PREFIX: &str = "popup-";

pub enum PageEvent {
    /// A new page is in the window.
    Started(Url),
    /// The page has loaded. On Windows now and then the only word of it.
    Loaded(Url),
    /// The raw result of an `exchange`.
    Exchanged(String),
}

/// How Rust reaches the handle page/handle.ts installs. New for each run.
#[derive(Clone)]
pub struct Handle {
    name: String,
    secret: String,
    frame_token: String,
}

impl Handle {
    pub fn new() -> Handle {
        Handle { name: format!("_{}", random_hex()), secret: random_hex(), frame_token: random_hex() }
    }

    /// The bundle wrapped with the configuration it expects. A frame never gets the secret.
    fn script(&self, bundle: &str, is_frame: bool, asks_sign_in: bool, scripts: &[Value]) -> String {
        let secret = if is_frame { "" } else { &self.secret };
        let config = json!({
            "handle": self.name,
            "secret": secret,
            "frameToken": self.frame_token,
            "scripts": scripts,
            "asksSignIn": asks_sign_in,
        });
        format!("(() => {{\nconst __lootnapConfig = {config};\n{bundle}\n}})();\n")
    }

    /// The address is read in the same evaluation, so it is the page's that answered. `location` cannot be replaced
    /// by the page, and an array literal goes back without any of the page's code.
    fn call(&self, method: &str, args: &str) -> String {
        format!("[location.href, window[{0}] ? window[{0}].{method}({1}, {args}) : null]", json!(self.name), json!(self.secret))
    }

    /// Takes the page's outbox and hands it what is waiting for it.
    pub fn exchange(&self, window: &WebviewWindow, ack: &[(String, u64)], items: &[Value], done: impl Fn(PageEvent) + Send + 'static) {
        let request = json!({ "ack": ack, "items": items }).to_string();
        let _ = window.eval_with_callback(self.call("exchange", &json!(request).to_string()), move |raw| {
            done(PageEvent::Exchanged(raw));
        });
    }

    /// Runs a function of upstream's background in the page, as `scripting.executeScript` does.
    pub fn execute(&self, window: &WebviewWindow, n: u64, source: &str, args: &Value, done: impl Fn(String) + Send + 'static) {
        let _ = window.eval_with_callback(self.call("execute", &format!("{n}, ({source}), {args}")), done);
    }
}

pub struct Options<'a> {
    pub label: &'a str,
    pub title: &'a str,
    pub url: Url,
    pub is_visible: bool,
    pub is_dry_run: bool,
    /// Its pages of Prime Gaming or Fab record whether the user is signed in, without a background to ask them.
    pub asks_sign_in: bool,
    pub handle: &'a Handle,
    /// Registrations of the content scripts that may run in it.
    pub scripts: &'a [Value],
}

/// A window for Lootnap's pages and stores alike: opened behind what the user is doing, never slowed while hidden.
pub fn builder<'a>(app: &'a AppHandle, label: &str, url: WebviewUrl) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    WebviewWindowBuilder::new(app, label, url)
        .inner_size(1200.0, 850.0)
        .focused(false)
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
}

pub fn open(
    app: &AppHandle,
    options: Options,
    on_popup: impl Fn(Url, NewWindowFeatures) -> NewWindowResponse<Wry> + Send + 'static,
    on_event: impl Fn(PageEvent) + Send + Sync + 'static,
) -> tauri::Result<WebviewWindow> {
    let bundle = if options.is_dry_run { CAPTURE_BUNDLE } else { CONTENT_BUNDLE };
    let mut builder = builder(app, options.label, WebviewUrl::External(options.url))
        .title(options.title)
        .visible(options.is_visible)
        .initialization_script(options.handle.script(bundle, false, options.asks_sign_in, options.scripts));
    if options.scripts.iter().any(|script| script["allFrames"] == true) {
        builder = builder.initialization_script_for_all_frames(options.handle.script(FRAME_BUNDLE, true, false, options.scripts));
    }
    builder
        // Lootnap's own page is out of a store page's reach.
        .on_navigation(|url| !is_own_page(url))
        .on_new_window(on_popup)
        .on_page_load(move |window, payload| {
            on_event(match payload.event() {
                PageLoadEvent::Started => PageEvent::Started(payload.url().clone()),
                PageLoadEvent::Finished => {
                    epic_session::note_loaded(&window);
                    PageEvent::Loaded(payload.url().clone())
                }
            });
        })
        .build()
}

/// A popup a page asked for, tied to that page as in a browser: Epic's and Google's sign-ins answer to `window.opener`.
///
/// A window of Lootnap's own. On macOS wry never closes the one it would make: `close_finished_popups` does. On Windows that one
/// stays open after Lootnap's process has ended. On Linux it is 200 pixels high, with the whole address as its title.
/// `opener` is the label of the window that asked for it. A renewal's is not visible, like the page it belongs to. `on_page` hears of
/// each page in the popup, now and then twice.
pub fn open_popup(
    app: &AppHandle,
    opener: &str,
    label: &str,
    features: NewWindowFeatures,
    is_visible: bool,
    on_page: impl Fn(Url) + Send + Sync + 'static,
) -> NewWindowResponse<Wry> {
    // The webview loads the popup's address by itself once it has the window.
    let blank = WebviewUrl::External(Url::parse("about:blank").expect("a valid address"));
    let has_position = features.position().is_some();
    let page_of = opener.to_owned();
    let builder = builder(app, label, blank)
        // "Sign in with Google" stays an empty page. A page that loads puts its own title here.
        .title("Stays empty? Close this and use your email and password")
        .visible(is_visible)
        .focused(is_visible)
        .window_features(features)
        .on_navigation(|url| !is_own_page(url))
        .on_page_load(move |popup, payload| {
            // Not the popup itself: on Windows the app hangs for good if its page closes it before it has answered.
            if payload.event() == PageLoadEvent::Finished
                && let Some(opener) = Some(popup.clone()).filter(|_| !page_of.is_empty())
            {
                epic_session::note_loaded(&opener);
            }
            on_page(payload.url().clone());
        })
        .on_document_title_changed(|window, title| {
            // An empty page has none, and it is the one that needs the title above.
            if !title.is_empty() {
                // The container's page shows a title as its own words, so the site comes first there, as for every other window.
                let site = window.url().ok().filter(|_| container::is_inside());
                let _ = window.set_title(&site.map_or(title.clone(), |url| format!("{} - {title}", url.host_str().unwrap_or_default())));
            }
        });
    match keep_above(builder, app.get_webview_window(opener), has_position).build() {
        Ok(window) => {
            // A page that closes itself takes only the webview with it there.
            #[cfg(target_os = "linux")]
            {
                use gtk::prelude::WidgetExt;
                let popup = window.clone();
                let _ = window.with_webview(move |webview| {
                    webview.inner().connect_destroy(move |_| {
                        let _ = popup.destroy();
                    });
                });
            }
            NewWindowResponse::Create { window }
        }
        Err(error) => {
            eprintln!("lootnap: the popup did not open: {error}");
            NewWindowResponse::Deny
        }
    }
}

/// Keeps a popup above the window that asked for it. It opens without that if it has to: `parent` does the same, but takes
/// the builder with it when it fails. Not on macOS, where the popup would move along with its opener.
#[cfg_attr(not(target_os = "windows"), expect(unused_variables))]
fn keep_above<'a>(
    popup: WebviewWindowBuilder<'a, Wry, AppHandle>,
    opener: Option<WebviewWindow>,
    has_position: bool,
) -> WebviewWindowBuilder<'a, Wry, AppHandle> {
    #[cfg(target_os = "windows")]
    if let Some(owner) = opener.and_then(|opener| opener.hwnd().ok()) {
        // Windows gives an owned window no taskbar button, so a minimised one would be hard to find again.
        let popup = popup.owner_raw(owner).minimizable(false);
        // Windows puts an owned window in the screen's corner by default.
        return if has_position { popup } else { popup.center() };
    }
    #[cfg(target_os = "linux")]
    if let Some(opener) = opener.and_then(|opener| opener.gtk_window().ok()) {
        return popup.transient_for_raw(&opener);
    }
    popup
}

fn popups(app: &AppHandle) -> impl Iterator<Item = WebviewWindow> {
    app.webview_windows().into_iter().filter(|(label, _)| label.starts_with(POPUP_PREFIX)).map(|(_, popup)| popup)
}

/// Closes each popup that its page, or the page that opened it, asked to be closed. WebKit then says so in
/// `window.closed` and leaves the window to the program. A page that lies about it only closes its own popup.
pub fn close_finished_popups(app: &AppHandle) {
    for popup in popups(app) {
        #[cfg(target_os = "windows")]
        if is_empty(&popup) {
            let _ = popup.destroy();
            continue;
        }
        let window = popup.clone();
        let _ = popup.eval_with_callback("window.closed", move |raw| {
            if raw == "true" {
                let _ = window.destroy();
            }
        });
    }
}

pub fn close_popups(app: &AppHandle) {
    for popup in popups(app) {
        let _ = popup.destroy();
    }
}

/// Whether a popup's page has closed itself: wry then takes away the webview, the window's one child, and leaves the window.
#[cfg(target_os = "windows")]
fn is_empty(popup: &WebviewWindow) -> bool {
    use std::ffi::c_void;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindow(window: *mut c_void, command: u32) -> *mut c_void;
    }
    const GW_CHILD: u32 = 5;
    // SAFETY: it takes any handle, and gives none for a window that is gone.
    popup.hwnd().is_ok_and(|window| unsafe { GetWindow(window.0, GW_CHILD) }.is_null())
}

/// In front of every app and kept there: Lootnap has no Dock icon to find a covered window by, and macOS may refuse to
/// make an app active that the user did not just click. Not for the main thread, which has to bring the window up meanwhile.
pub fn raise(window: &WebviewWindow) {
    // GNOME wants a token for it, which a click in the icon's menu comes without, but puts a window in front that is shown anew.
    // Before `unminimize`, which only asks the desktop: GTK shows a window again as it was hidden, and until then that is minimized.
    #[cfg(target_os = "linux")]
    if !window.is_focused().unwrap_or(false) {
        let _ = window.hide();
    }
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_visible_on_all_workspaces(true);
    let _ = window.set_always_on_top(true);
    let _ = window.set_focus();
    #[cfg(target_os = "linux")]
    wait_for_focus(window);
}

/// The same, but only to get there: the user may cover it, and a sign-in's popup has to come over it.
///
/// A new window is made hidden for this. On Linux one that is visible at once, and that `raise` then hides and shows again while the desktop
/// still takes it in, now and then never appears.
pub fn show(window: &WebviewWindow) {
    // One at a time: the next then finds the window in use, and does not hide it again.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock();
    raise(window);
    // On Linux not before it is in use: Openbox puts a window that is no longer above the others behind the one that is.
    lower(window);
}

/// A window takes the focus only once it is there and, if it was made without (`builder`), once it is drawn. A desktop may also refuse it.
#[cfg(target_os = "linux")]
fn wait_for_focus(window: &WebviewWindow) {
    for _ in 0..50 {
        if window.is_focused().unwrap_or(true) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        let _ = window.set_focus();
    }
}

/// A raised window no longer needs to be over the others.
pub fn lower(window: &WebviewWindow) {
    let _ = window.set_always_on_top(false);
    let _ = window.set_visible_on_all_workspaces(false);
}

/// For a window that may have popups, which `show` alone would cover.
pub fn show_with_popups(window: &WebviewWindow) {
    show(window);
    for popup in popups(window.app_handle()) {
        // Hiding the opener, as `raise` does, unties the two on Wayland. A popup shown anew is tied again.
        #[cfg(target_os = "linux")]
        let _ = popup.hide();
        show(&popup);
    }
}

pub const SCHEME: &str = "lootnap";

pub fn is_own_page(url: &Url) -> bool {
    // Windows serves a custom scheme as http://<scheme>.localhost.
    url.scheme() == SCHEME || url.host_str() == Some("lootnap.localhost")
}

/// 128 bits from the standard library's randomly keyed hasher; enough for names and secrets a page cannot guess.
pub fn random_hex() -> String {
    let random = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", random(), random())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_gets_no_secret() {
        let handle = Handle::new();
        let scripts = [json!({ "id": "microsoft" })];
        let frame = handle.script("bundle", true, false, &scripts);
        assert!(!frame.contains(&handle.secret));
        assert!(frame.contains(&handle.frame_token));
        let page = handle.script("bundle", false, false, &scripts);
        assert!(page.contains(&handle.secret) && page.find("__lootnapConfig").unwrap() < page.find("bundle").unwrap());
        assert_ne!(Handle::new().secret, handle.secret);
    }

    #[test]
    fn a_page_is_told_whether_to_ask_for_the_sign_in() {
        let handle = Handle::new();
        assert!(handle.script("bundle", false, true, &[]).contains(r#""asksSignIn":true"#));
        assert!(handle.script("bundle", false, false, &[]).contains(r#""asksSignIn":false"#));
    }

    /// The fake store reaches a test copy from outside (fake-store/). Were a way to it in the program, a store page could be
    /// anyone's.
    #[test]
    fn nothing_in_the_program_leads_to_the_fake_store() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let entries = |dir: &std::path::Path| std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()).collect::<Vec<_>>();
        let mut left: Vec<_> = ["src", "page", "build.rs", "Cargo.toml"].map(|name| root.join(name)).into();
        left.extend(entries(root).into_iter().filter(|path| path.to_string_lossy().ends_with(".conf.json")));
        let mut read = 0;
        while let Some(path) = left.pop() {
            if path.is_dir() {
                left.extend(entries(&path));
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            // Rust, Cargo and Tauri's configuration write the same name in three ways.
            let program = text.split("#[cfg(test)]").next().unwrap().to_lowercase().replace(['-', '_'], "");
            for word in ["fakestore", "proxyurl", "macosproxy", "proxyconfig", "authenticationchallenge", "browserarg", "ignorecert"] {
                assert!(!program.contains(word), "{word} in {}", path.display());
            }
            read += 1;
        }
        assert!(read > 30, "read only {read} files");
    }

    #[test]
    fn a_store_page_cannot_open_lootnaps_own() {
        for own in ["lootnap://localhost/", "http://lootnap.localhost/call"] {
            assert!(is_own_page(&Url::parse(own).unwrap()));
        }
        assert!(!is_own_page(&Url::parse("https://store.epicgames.com/").unwrap()));
    }

    /// The opener comes to the front, as after a click in it. GitHub's machine runs this: real windows do not belong on
    /// the screen of someone who only runs the tests.
    #[cfg(target_os = "windows")]
    #[test]
    fn a_popup_stays_above_its_opener() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use tauri::RunEvent;

        if std::env::var_os("CI").is_none() {
            return;
        }
        let mut context = tauri::generate_context!();
        // Never the data store with the user's sessions.
        context.config_mut().identifier.push_str(".popup-test");
        let app = tauri::Builder::default().any_thread().build(context).unwrap();
        let (handle, count) = (app.handle().clone(), AtomicU32::new(0));
        let opener = builder(app.handle(), "opener", WebviewUrl::External("about:blank".parse().unwrap()))
            .on_new_window(move |_, features| {
                open_popup(&handle, "opener", &format!("{POPUP_PREFIX}{}", count.fetch_add(1, Ordering::Relaxed)), features, true, |_| {})
            })
            .build()
            .unwrap();
        let checks = std::thread::spawn(move || {
            let app = opener.app_handle().clone();
            let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_popups(&opener)));
            app.exit(0);
            checked
        });
        app.run_return(|_, event| {
            if let RunEvent::ExitRequested { api, code: None, .. } = event {
                api.prevent_exit();
            }
        });
        if let Err(panic) = checks.join().unwrap() {
            std::panic::resume_unwind(panic);
        }
    }

    #[cfg(target_os = "windows")]
    fn check_popups(opener: &WebviewWindow) {
        use std::ffi::c_void;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetWindow(window: *mut c_void, command: u32) -> *mut c_void;
            fn SetWindowPos(window: *mut c_void, after: *mut c_void, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
        }
        const GW_HWNDPREV: u32 = 3;
        const GW_OWNER: u32 = 4;
        const HWND_TOP: *mut c_void = std::ptr::null_mut();
        const SWP_NOSIZE_NOMOVE_NOACTIVATE: u32 = 0x13;

        let app = opener.app_handle();
        let wait_for = |what: &str, is_so: &dyn Fn() -> bool| {
            let started = Instant::now();
            while !is_so() {
                assert!(started.elapsed() < Duration::from_secs(60), "waited too long for {what}");
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        let open = |label: &str| {
            opener.eval("window.open('about:blank', '', 'width=400,height=300')").unwrap();
            wait_for("the popup", &|| app.get_webview_window(label).is_some_and(|popup| popup.is_visible().unwrap_or(false)));
            app.get_webview_window(label).unwrap()
        };
        let popup = open("popup-0");
        let (below, above) = (opener.hwnd().unwrap().0, popup.hwnd().unwrap().0);
        // SAFETY: these take any handle.
        let next_above = |window| unsafe { GetWindow(window, GW_HWNDPREV) };
        let is_above = || std::iter::successors(Some(below), |window| Some(next_above(*window)).filter(|next| !next.is_null())).any(|window| window == above);

        assert_ne!(unsafe { SetWindowPos(below, HWND_TOP, 0, 0, 0, 0, SWP_NOSIZE_NOMOVE_NOACTIVATE) }, 0);
        assert!(is_above(), "the opener covers its popup");
        assert_eq!(unsafe { GetWindow(above, GW_OWNER) }, below);
        assert!(!popup.is_minimizable().unwrap());
        assert!(popup.outer_position().unwrap().y > 0, "the popup is in the screen's corner");

        // The popup is not linked to its opener from its very first moment.
        wait_for("window.opener", &|| {
            let (answers, answered) = mpsc::channel();
            popup.eval_with_callback("window.opener !== null", move |raw| drop(answers.send(raw))).unwrap();
            answered.recv_timeout(Duration::from_secs(60)).unwrap() == "true"
        });

        popup.eval("window.close()").unwrap();
        wait_for("a finished popup to close", &|| {
            close_finished_popups(app);
            app.get_webview_window("popup-0").is_none()
        });
        open("popup-1");
        opener.destroy().unwrap();
        wait_for("the popup to close with its opener", &|| app.get_webview_window("popup-1").is_none());
    }
}
