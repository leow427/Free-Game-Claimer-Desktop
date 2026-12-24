//! A webview window on a store's site, with FGCD's page bundle in it, for claim runs and for signing in.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use serde_json::{Value, json};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::{NewWindowFeatures, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

const CONTENT_BUNDLE: &str = include_str!("../dist/content.js");
/// Upstream's capture mode: walks Epic's checkout and stops before the order's click.
const CAPTURE_BUNDLE: &str = include_str!("../dist/content-capture.js");
const FRAME_BUNDLE: &str = include_str!("../dist/frame.js");

/// How the labels of `open_popup`'s windows start.
pub const POPUP_PREFIX: &str = "popup-";

pub enum PageEvent {
    /// A new page is in the window.
    Started(Url),
    Loaded,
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
        format!("(() => {{\nconst __fgcdConfig = {config};\n{bundle}\n}})();\n")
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
    /// Its Prime Gaming pages record whether the user is signed in, without a background to ask them.
    pub asks_sign_in: bool,
    pub handle: &'a Handle,
    /// Registrations of the content scripts that may run in it.
    pub scripts: &'a [Value],
}

/// A window for FGCD's pages and stores alike: opened behind what the user is doing, never slowed while hidden.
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
        // FGCD's own page is out of a store page's reach.
        .on_navigation(|url| !is_own_page(url))
        .on_new_window(on_popup)
        .on_page_load(move |_, payload| {
            on_event(match payload.event() {
                PageLoadEvent::Started => PageEvent::Started(payload.url().clone()),
                PageLoadEvent::Finished => PageEvent::Loaded,
            });
        })
        .build()
}

/// A popup a page asked for, tied to that page as in a browser: Epic's and Google's sign-ins answer to `window.opener`.
///
/// A window of FGCD's own. On macOS wry never closes the one it would make: `close_finished_popups` does. On Windows that one
/// stays open after FGCD's process has ended. On Linux it is 200 pixels high, with the whole address as its title.
pub fn open_popup(app: &AppHandle, label: &str, features: NewWindowFeatures) -> NewWindowResponse<Wry> {
    // The webview loads the popup's address by itself once it has the window.
    let blank = WebviewUrl::External(Url::parse("about:blank").expect("a valid address"));
    let popup = builder(app, label, blank)
        // "Sign in with Google" stays an empty page. A page that loads puts its own title here.
        .title("Stays empty? Close this and use your email and password")
        .focused(true)
        .window_features(features)
        .on_navigation(|url| !is_own_page(url))
        .on_document_title_changed(|window, title| {
            // An empty page has none, and it is the one that needs the title above.
            if !title.is_empty() {
                let _ = window.set_title(&title);
            }
        })
        .build();
    match popup {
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
            eprintln!("fgcd: the popup did not open: {error}");
            NewWindowResponse::Deny
        }
    }
}

/// Closes each popup that its page, or the page that opened it, asked to be closed. WebKit then says so in
/// `window.closed` and leaves the window to the program. A page that lies about it only closes its own popup.
pub fn close_finished_popups(app: &AppHandle) {
    for (_, popup) in app.webview_windows().into_iter().filter(|(label, _)| label.starts_with(POPUP_PREFIX)) {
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

/// In front of every app and kept there: FGCD has no Dock icon to find a covered window by, and macOS may refuse to
/// make an app active that the user did not just click.
pub fn raise(window: &WebviewWindow) {
    let _ = window.unminimize();
    // GNOME wants a token for it, which a click in the icon's menu comes without, but puts a window in front that is shown anew.
    #[cfg(target_os = "linux")]
    if !window.is_focused().unwrap_or(false) {
        let _ = window.hide();
    }
    let _ = window.show();
    let _ = window.set_visible_on_all_workspaces(true);
    let _ = window.set_always_on_top(true);
    let _ = window.set_focus();
}

/// The same, but only to get there: the user may cover it, and a sign-in's popup has to come over it.
pub fn show(window: &WebviewWindow) {
    raise(window);
    let _ = window.set_always_on_top(false);
    let _ = window.set_visible_on_all_workspaces(false);
}

pub const SCHEME: &str = "fgcd";

fn is_own_page(url: &Url) -> bool {
    // Windows serves a custom scheme as http://<scheme>.localhost.
    url.scheme() == SCHEME || url.host_str() == Some("fgcd.localhost")
}

/// 128 bits from the standard library's randomly keyed hasher; enough for names and secrets a page cannot guess.
fn random_hex() -> String {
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
        assert!(page.contains(&handle.secret) && page.find("__fgcdConfig").unwrap() < page.find("bundle").unwrap());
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
    fn a_store_page_cannot_open_fgcds_own() {
        for own in ["fgcd://localhost/", "http://fgcd.localhost/call"] {
            assert!(is_own_page(&Url::parse(own).unwrap()));
        }
        assert!(!is_own_page(&Url::parse("https://store.epicgames.com/").unwrap()));
    }
}
