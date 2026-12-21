//! A webview window on a store's site, with FGCD's page bundle in it, for claim runs and for signing in.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use serde_json::{Value, json};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const CONTENT_BUNDLE: &str = include_str!("../dist/content.js");
/// Upstream's capture mode: walks Epic's checkout and stops before the order's click.
const CAPTURE_BUNDLE: &str = include_str!("../dist/content-capture.js");
const FRAME_BUNDLE: &str = include_str!("../dist/frame.js");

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
    fn script(&self, bundle: &str, is_frame: bool, scripts: &[Value]) -> String {
        let secret = if is_frame { "" } else { &self.secret };
        let config = json!({ "handle": self.name, "secret": secret, "frameToken": self.frame_token, "scripts": scripts });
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
    on_popup: impl Fn(Url) -> bool + Send + 'static,
    on_event: impl Fn(PageEvent) + Send + Sync + 'static,
) -> tauri::Result<WebviewWindow> {
    let bundle = if options.is_dry_run { CAPTURE_BUNDLE } else { CONTENT_BUNDLE };
    let mut builder = builder(app, options.label, WebviewUrl::External(options.url))
        .title(options.title)
        .visible(options.is_visible)
        .initialization_script(options.handle.script(bundle, false, options.scripts));
    if options.scripts.iter().any(|script| script["allFrames"] == true) {
        builder = builder.initialization_script_for_all_frames(options.handle.script(FRAME_BUNDLE, true, options.scripts));
    }
    builder
        // FGCD's own page is out of a store page's reach.
        .on_navigation(|url| !is_own_page(url))
        .on_new_window(move |url, _| if on_popup(url) { NewWindowResponse::Allow } else { NewWindowResponse::Deny })
        .on_page_load(move |_, payload| {
            on_event(match payload.event() {
                PageLoadEvent::Started => PageEvent::Started(payload.url().clone()),
                PageLoadEvent::Finished => PageEvent::Loaded,
            });
        })
        .build()
}

/// In front of every app and kept there: FGCD has no Dock icon to find a covered window by, and macOS may refuse to
/// make an app active that the user did not just click.
pub fn raise(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_visible_on_all_workspaces(true);
    let _ = window.set_always_on_top(true);
    let _ = window.set_focus();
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
        let frame = handle.script("bundle", true, &scripts);
        assert!(!frame.contains(&handle.secret));
        assert!(frame.contains(&handle.frame_token));
        let page = handle.script("bundle", false, &scripts);
        assert!(page.contains(&handle.secret) && page.find("__fgcdConfig").unwrap() < page.find("bundle").unwrap());
        assert_ne!(Handle::new().secret, handle.secret);
    }

    #[test]
    fn a_store_page_cannot_open_fgcds_own() {
        for own in ["fgcd://localhost/", "http://fgcd.localhost/call"] {
            assert!(is_own_page(&Url::parse(own).unwrap()));
        }
        assert!(!is_own_page(&Url::parse("https://store.epicgames.com/").unwrap()));
    }
}
