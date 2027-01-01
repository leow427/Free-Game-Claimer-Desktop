//! Epic's sign-in outlasts its first 8 hours only with cookies that have no end date, and a browser drops those as it closes. Each of Lootnap's
//! processes is a browser of its own, so it gives them one (docs/renew-epic-sign-in.md, "What a browser drops as it closes").
//! They stay in the browser engine's own store. Nothing here logs them or puts them anywhere else.

use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

use tauri::webview::Cookie;
use tauri::webview::cookie::time::{Duration as Days, OffsetDateTime};
use tauri::{Manager, WebviewWindow};

/// Epic's account session, and the "Remember me" beside it, which has no end date for some.
const NAMES: [&str; 2] = ["EPIC_SESSION_AP", "EPIC_SSO_RM"];
/// For Epic's subdomains too, which takes a leading dot. `Cookie::domain`, which the webview reads it with, leaves one out.
const DOMAIN: &str = "..epicgames.com";
/// From the last time that Epic sent them, which it does with every answer of its account pages.
const KEPT_FOR: Days = Days::days(30);
/// For the engine to answer as a process ends.
pub const LIMIT: Duration = Duration::from_secs(5);
/// By then the engine never answers, and the main thread, which waits for it, does nothing else.
const HANGS_AFTER: Duration = Duration::from_secs(30);

/// A page has loaded in `window` or in a popup of its. Epic's account pages send the cookies anew and may lead on to another site at once, and
/// the process may be killed before it ends.
// shortcut: lost if it is killed between Epic's answer and the next page, keep them as they change if that ever signs somebody out.
pub fn note_loaded(window: &WebviewWindow) {
    let window = window.clone();
    // From another thread it waits its turn. Here the engine is still busy with the page.
    std::thread::spawn(move || keep(window, || {}));
}

/// Ends the app with `code` once they are kept. `window` may be any that is still there, since all share one store.
pub fn keep_and_exit(window: WebviewWindow, code: i32) {
    let app = window.app_handle().clone();
    let (done, is_done) = mpsc::channel();
    keep(window, move || {
        let _ = done.send(());
    });
    // An engine that hangs would hold up this process for hours, and the tray with it.
    if is_done.recv_timeout(LIMIT).is_err() {
        std::process::exit(code);
    }
    app.exit(code);
}

/// In one go on the main thread, so that hardly anything newer of Epic's comes between reading and writing them.
fn keep(window: WebviewWindow, done: impl FnOnce() + Send + 'static) {
    let _ = window.clone().run_on_main_thread(move || {
        let (waiting, is_over) = mpsc::channel();
        // Not from the start of `keep`: its turn may come late, such as after a page's file dialog.
        std::thread::spawn(move || {
            if is_endless(&is_over, HANGS_AFTER) {
                let _ = writeln!(std::io::stderr(), "lootnap: the browser engine did not answer about its cookies");
                std::process::exit(1);
            }
        });
        // Anything else of the stores' is dropped unread.
        let cookies = window.cookies().unwrap_or_default();
        for cookie in cookies.into_iter().filter_map(|cookie| lasting(cookie, OffsetDateTime::now_utc())) {
            let _ = window.set_cookie(cookie);
        }
        // On Windows setting one does not wait for the engine. This does, and comes after them.
        let _ = window.cookies();
        drop(waiting);
        done();
    });
}

/// Whether `limit` goes by before the sender of `is_over` is dropped.
fn is_endless(is_over: &mpsc::Receiver<()>, limit: Duration) -> bool {
    is_over.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout)
}

/// The cookie with an end date, if it is one of Epic's two and has none.
fn lasting(mut cookie: Cookie<'static>, now: OffsetDateTime) -> Option<Cookie<'static>> {
    let is_epics = cookie.domain() == Some("epicgames.com") && NAMES.contains(&cookie.name());
    if !is_epics || cookie.expires_datetime().is_some() || cookie.max_age().is_some() {
        return None;
    }
    cookie.set_domain(DOMAIN);
    cookie.set_expires(now + KEPT_FOR);
    Some(cookie)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::webview::cookie::SameSite;

    const SESSION: &str = "EPIC_SESSION_AP=made-up; Domain=.epicgames.com; Path=/id; HttpOnly; Secure; SameSite=None";

    fn kept(cookie: &str) -> Option<Cookie<'static>> {
        let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        lasting(Cookie::parse(cookie.to_string()).unwrap(), now)
    }

    #[test]
    fn epics_session_gets_an_end_date_and_stays_as_it_is_otherwise() {
        let session = kept(SESSION).unwrap();
        assert_eq!(session.expires_datetime().unwrap().unix_timestamp(), 1_800_000_000 + 30 * 24 * 60 * 60);
        assert_eq!(session.domain(), Some(".epicgames.com"), "without the dot it would be for no other host");
        let rest = (session.name_value(), session.path(), session.http_only(), session.secure(), session.same_site());
        assert_eq!(rest, (("EPIC_SESSION_AP", "made-up"), Some("/id"), Some(true), Some(true), Some(SameSite::None)));
        assert!(kept("EPIC_SSO_RM=made-up; Domain=.epicgames.com; Path=/").is_some());
    }

    #[test]
    fn what_has_an_end_date_or_is_not_epics_session_is_left_alone() {
        for other in [
            "EPIC_SESSION_AP=made-up; Domain=.epicgames.com; Path=/id; Expires=Sun, 14 Feb 2027 08:00:00 GMT",
            "EPIC_SSO_RM=made-up; Domain=.epicgames.com; Path=/; Max-Age=60",
            "XSRF-TOKEN=made-up; Domain=www.epicgames.com; Path=/id",
            "EPIC_SESSION_AP=made-up; Domain=.example.com; Path=/id",
            "EPIC_SESSION_AP=made-up; Path=/id",
        ] {
            assert_eq!(kept(other), None, "{other}");
        }
    }

    #[test]
    fn a_wait_is_endless_only_while_nobody_ends_it() {
        let (waiting, is_over) = mpsc::channel();
        assert!(is_endless(&is_over, Duration::from_millis(1)));
        drop(waiting);
        assert!(!is_endless(&is_over, Duration::from_secs(60)));
    }
}
