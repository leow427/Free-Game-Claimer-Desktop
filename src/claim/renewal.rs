//! Epic's sign-in page, opened once a run in a hidden window to sign the user in by itself (docs/renew-epic-sign-in.md).

use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::Url;

use super::game::Claim;
use super::page::Page;
use super::store_pages::PageMessage;
use super::tabs::{Reload, Tab};
use super::{CALL_TIMEOUT, Host, HostEvent, sign_ins};
use crate::attempts::{self, Event, PageState, Tracker, now_ms};
use crate::pages::{self, Entry};
use crate::signin;
use crate::storage::Storage;
use crate::store_window;
use crate::upstream::{epic_product_key, https_host};

pub const EPIC_LOGIN_KEY: &str = "local:epicLoggedIn";
/// When upstream last had a claim tab find out whether Epic is signed in after all.
pub const SIGN_IN_RECHECK_KEY: &str = "local:epicSignInRecheckAt";
/// Whether a run ever started with Epic signed in. Before that a renewal would only keep a new user waiting for a minute.
pub const WAS_SIGNED_IN_KEY: &str = "lootnap:epicWasSignedIn";
/// Whether the user last signed in to Epic with Google. Epic ends such a sign-in after 8 hours and has no "Remember me" for it.
pub const WITH_GOOGLE_KEY: &str = "lootnap:epicSignedInWithGoogle";
/// Epic's sign-in page signs the user in within seconds when it does so by itself. Google gets as long again.
const RENEWAL_TIMEOUT: Duration = Duration::from_secs(60);
const PROBE_INTERVAL: Duration = Duration::from_secs(1);
/// A sign-in that Epic remembers comes first. It took up to 9 s.
const GOOGLE_AFTER: Duration = Duration::from_secs(10);
/// The one click of Lootnap's own in a store's page, by the owner's decision (AGENTS.md). Google asks nothing of a user it still knows.
const PRESS_GOOGLE: &str = r#"(() => {
    const isSignInPage = location.origin === "https://www.epicgames.com" && location.pathname.startsWith("/id/login");
    const button = isSignInPage && document.getElementById("login-with-google");
    if (!button) return false;
    button.click();
    return true;
})()"#;

/// The page is open in `window`.
pub struct Renewal {
    pub window: u64,
    since: Instant,
    probed_at: Option<Instant>,
    /// From when on the Google button is to be pressed. None for a user who signs in another way, and once it is pressed.
    google_at: Option<Instant>,
    /// Logs what the page shows, the only sign of why a renewal failed.
    tracker: Tracker,
    /// The claim tab's "signed out", kept back until this has failed. None: a look at the sign-in found it out.
    pub kept: Option<PageMessage>,
    /// Epic's last proof before it.
    seen: Option<u64>,
}

impl Host {
    pub fn start_renewal(&mut self, kept: Option<PageMessage>) {
        self.is_renewal_tried = true;
        self.log.record(&Event::RenewalStarted { store: attempts::EPIC.into() });
        let store = sign_ins::epic();
        let seen = sign_ins::seen_at(&self.storage, store);
        let url = signin::sign_in_url(store, &self.storage);
        let is_with_google = *self.storage.get(WITH_GOOGLE_KEY) == true;
        match self.open_window(url.as_str(), "Lootnap", false, &store.registrations(), None, is_with_google) {
            Ok(window) => {
                self.tabs.get_mut(&window).expect("the tab is open").is_renewal = true;
                // The page only waits for its answer, and Epic's two pages at once are the most memory Lootnap ever takes. Not
                // sent to an empty page instead: WebKit may keep the one before it.
                if let Some(kept) = &kept
                    && let Some(tab) = self.tabs.get_mut(&kept.tab)
                {
                    let (_, page, id) = &kept.answer_to;
                    tab.page.leave((page.clone(), *id));
                    tab.mailbox.leave_page();
                    let _ = tab.window.destroy();
                }
                let since = Instant::now();
                let google_at = is_with_google.then(|| since + GOOGLE_AFTER);
                self.renewal = Some(Renewal { window, since, probed_at: None, google_at, tracker: Tracker::default(), kept, seen });
            }
            Err(_) => {
                self.log.record(&Event::RenewalEnded { store: attempts::EPIC.into(), renewed: false });
                self.note_not_signed_in(kept);
            }
        }
    }

    pub fn end_renewal(&mut self, renewed: bool) {
        // Taken before the window closes, which `close_tab` would take for a failure.
        let Some(Renewal { window, kept, seen, .. }) = self.renewal.take() else {
            return;
        };
        self.renewed = renewed.then(|| (Instant::now(), seen));
        self.log.record(&Event::RenewalEnded { store: attempts::EPIC.into(), renewed });
        store_window::close_popups(&self.app);
        self.close_tab(window);
        match kept {
            _ if !renewed => self.note_not_signed_in(kept),
            Some(kept) => self.reload_claim(kept.tab),
            None => {}
        }
    }

    fn note_not_signed_in(&mut self, kept: Option<PageMessage>) {
        match kept {
            Some(kept) => self.pass_on(kept),
            None => self.note_not_renewed(),
        }
    }

    /// The tab's next page is told to claim, as upstream told the one before it.
    pub fn order_again(&mut self, id: u64) {
        let n = self.next_number();
        if let Some(tab) = self.tabs.get_mut(&id) {
            tab.reload = Some(Reload { n, since: Instant::now() });
            if let Some(claim) = &mut tab.claim {
                claim.is_told = false;
            }
        }
    }

    fn reload_claim(&mut self, id: u64) {
        self.order_again(id);
        let tab = self.tabs.get_mut(&id).expect("a renewal ends with its claim tab");
        // Not told yet, and nothing the page before it reported counts.
        let mut claim = Claim::new(&self.storage, &tab.opened_url);
        if let Some(before) = &tab.claim {
            claim.opened_at = before.opened_at;
        }
        tab.claim = Some(claim);
        let (url, is_shown) = (tab.opened_url.clone(), tab.is_shown);
        let window = self
            .store_page(url.as_str())
            .and_then(|(title, scripts)| self.build_window(id, url.clone(), &title, is_shown, &scripts, false));
        match (window, self.tabs.get_mut(&id)) {
            (Ok(window), Some(tab)) => {
                tab.window = window;
                tab.is_raised = false;
                tab.last_word = None;
                tab.page = Page::awaited(url);
            }
            _ => self.close_tab(id),
        }
    }

    pub fn probe_renewal(&mut self) {
        let Some(renewal) = self.renewal.as_mut().filter(|it| it.probed_at.is_none_or(|at| at.elapsed() >= PROBE_INTERVAL)) else {
            return;
        };
        renewal.probed_at = Some(Instant::now());
        let window = renewal.window;
        self.probe(window);
    }

    pub fn probe(&self, id: u64) {
        if let Some(tab) = self.tabs.get(&id) {
            let events = self.events.clone();
            let _ = tab.window.eval_with_callback(attempts::PROBE, move |raw| {
                let _ = events.send(HostEvent::Probed(id, raw));
            });
        }
    }

    pub fn note_probe(&mut self, id: u64, raw: &str) {
        let Some(probe) = attempts::parse_probe(raw) else {
            return;
        };
        let is_usable = self.tabs.get(&id).is_some_and(|tab| tab.page.is_usable_after(sign_ins::FAB_LOADS));
        self.sign_ins.note_page(id, &probe.page, is_usable);
        // A look's page may answer only once it is closed, and the renewal it led to is open.
        let Some(renewal) = self.renewal.as_mut().filter(|renewal| renewal.window == id) else {
            return;
        };
        let is_due = is_google_due(renewal.google_at, &probe.page, Instant::now());
        renewal.tracker.observe(probe.page, now_ms()).iter().for_each(|event| self.log.record(event));
        if let Some(tab) = self.tabs.get(&renewal.window).filter(|_| is_due) {
            // Before the answer, so that the next look at the page does not press it again.
            renewal.google_at = None;
            let events = self.events.clone();
            let _ = tab.window.eval_with_callback(PRESS_GOOGLE, move |raw| {
                let _ = events.send(HostEvent::GooglePressed(raw == "true"));
            });
        }
    }

    pub fn note_google_pressed(&mut self, is_pressed: bool) {
        if let Some(renewal) = &mut self.renewal {
            if is_pressed {
                renewal.since = Instant::now();
                self.log.record(&Event::GooglePressed { store: attempts::EPIC.into() });
            } else {
                // The page is not there yet.
                renewal.google_at = Some(Instant::now());
            }
        }
    }

    pub fn expire_renewal(&mut self) {
        if self.renewal.as_ref().is_some_and(|renewal| renewal.since.elapsed() >= RENEWAL_TIMEOUT) {
            self.end_renewal(false);
        }
        let is_late = |tab: &Tab| tab.reload.as_ref().is_some_and(|reload| reload.since.elapsed() >= CALL_TIMEOUT);
        let late: Vec<u64> = self.tabs.iter().filter(|(_, tab)| is_late(tab)).map(|(id, _)| *id).collect();
        late.into_iter().for_each(|id| self.close_tab(id));
    }
}

/// Whether to press the Google button now. A security check or a captcha is the user's to answer.
fn is_google_due(google_at: Option<Instant>, page: &PageState, now: Instant) -> bool {
    google_at.is_some_and(|at| now >= at) && !page.security_check && !page.captcha
}

/// Whether a popup is the one of Epic's Google button.
pub fn is_google_sign_in(popup: &Url) -> bool {
    https_host(popup) == Some("www.epicgames.com") && popup.path().starts_with("/id/login/google/")
}

/// Whether Epic is or ever was signed in, so that there is something to renew.
pub fn was_signed_in(storage: &Storage) -> bool {
    // For a sign-in from before Lootnap kept the second key.
    let claims = storage.get("local:claimHistory").as_array();
    let has_claimed = claims.is_some_and(|claims| claims.iter().any(|claim| claim["platform"] == attempts::EPIC));
    // The tray no longer believes an old sign-in, but there was one.
    let was_seen = sign_ins::seen_at(storage, sign_ins::epic()).is_some();
    // The third may be from Fab's sign-in window, which leads through the same account.
    has_claimed || was_seen || [EPIC_LOGIN_KEY, WAS_SIGNED_IN_KEY, WITH_GOOGLE_KEY].iter().any(|key| *storage.get(key) == true)
}

/// Whether Epic is to be recorded as signed out again after a run. Upstream forgets that right before it asks for the tab that
/// is to find out, which Lootnap may not have opened. `opened`: the pages it did.
pub fn is_still_signed_out(was_signed_out: bool, recorded: &Value, opened: &[Url]) -> bool {
    was_signed_out && recorded.is_null() && !opened.iter().any(|url| epic_product_key(url.as_str()).is_some())
}

/// What a page in the renewal's window may say: whether Epic shows the user as signed in.
pub fn reported_sign_in(host: &str, entry: &Entry) -> Option<bool> {
    let is_report = entry.kind == "storageSet" && entry.key == EPIC_LOGIN_KEY && pages::may_write(host, &entry.key, &entry.value);
    entry.value.as_bool().filter(|_| is_report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::sign_ins::SEEN_KEY;
    use serde_json::json;

    #[test]
    fn a_sign_in_that_never_was_is_not_renewed() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        assert!(!was_signed_in(&storage));
        storage.set(EPIC_LOGIN_KEY, json!(false)).unwrap();
        assert!(!was_signed_in(&storage), "a new user's second run");
        storage.set(EPIC_LOGIN_KEY, json!(true)).unwrap();
        assert!(was_signed_in(&storage));
        storage.set(EPIC_LOGIN_KEY, json!(false)).unwrap();
        storage.set(WAS_SIGNED_IN_KEY, json!(true)).unwrap();
        assert!(was_signed_in(&storage), "signed out since; Epic may still know the user");
        storage.set(WAS_SIGNED_IN_KEY, Value::Null).unwrap();
        storage.set(WITH_GOOGLE_KEY, json!(true)).unwrap();
        assert!(was_signed_in(&storage), "in Fab's window");
        storage.set(WITH_GOOGLE_KEY, json!(false)).unwrap();
        storage.set("local:claimHistory", json!([{ "title": "A", "platform": "Steam" }])).unwrap();
        assert!(!was_signed_in(&storage));
        storage.set("local:claimHistory", json!([{ "title": "A", "platform": "Epic Games" }])).unwrap();
        assert!(was_signed_in(&storage), "signed out before Lootnap kept that key");
    }

    #[test]
    fn a_sign_in_nobody_knows_any_more_is_renewed() {
        for (seen, is_known) in [(json!({ "epic": 0 }), true), (json!({ "epic": 5 }), true), (json!({ "gog": 5 }), false)] {
            let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
            storage.keep_nothing();
            storage.set(SEEN_KEY, seen.clone()).unwrap();
            assert_eq!(was_signed_in(&storage), is_known, "{seen}");
        }
    }

    #[test]
    fn google_is_asked_once_epic_had_its_time_and_never_past_a_check() {
        let page = |security_check: bool, captcha: bool| PageState {
            origin: "https://www.epicgames.com".into(),
            path: "(other)".into(),
            signed_in: None,
            security_check,
            captcha,
            checkout_path: None,
            order: None,
            done: None,
            owned: 0,
        };
        let now = Instant::now();
        let soon = now + Duration::from_secs(1);
        assert!(is_google_due(Some(now), &page(false, false), now));
        assert!(!is_google_due(Some(soon), &page(false, false), now), "Epic may still remember the user");
        assert!(!is_google_due(None, &page(false, false), now), "another way in, or pressed already");
        assert!(!is_google_due(Some(now), &page(true, false), now));
        assert!(!is_google_due(Some(now), &page(false, true), now));
    }

    #[test]
    fn only_epics_way_to_google_opens_as_a_popup() {
        let is_google = |address: &str| is_google_sign_in(&Url::parse(address).unwrap());
        assert!(is_google("https://www.epicgames.com/id/login/google/forward?extLoginState=x&lang=en-US"));
        for other in [
            "https://www.epicgames.com/id/login/steam/forward",
            "https://www.epicgames.com/id/login",
            "https://www.epicgames.com.example/id/login/google/forward",
            "http://www.epicgames.com/id/login/google/forward",
            "https://accounts.google.com/id/login/google/forward",
            "about:blank",
        ] {
            assert!(!is_google(other), "{other}");
        }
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
    fn a_tab_lootnap_did_not_open_leaves_epic_signed_out() {
        let opened = |addresses: &[&str]| -> Vec<Url> { addresses.iter().map(|address| address.parse().unwrap()).collect() };
        assert!(is_still_signed_out(true, &Value::Null, &opened(&["https://www.gog.com/"])), "nobody asked Epic");
        assert!(!is_still_signed_out(true, &Value::Null, &opened(&["https://store.epicgames.com/p/a"])), "its page may say so later");
        assert!(!is_still_signed_out(true, &json!(true), &[]), "signed in meanwhile");
        assert!(!is_still_signed_out(false, &Value::Null, &[]), "not known before either");
    }
}
