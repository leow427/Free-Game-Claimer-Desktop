//! Epic's sign-in page, opened once a run in a hidden window to sign the user in by itself (docs/renew-epic-sign-in.md).

use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::Url;

use super::game::Claim;
use super::page::Page;
use super::store_pages::PageMessage;
use super::tabs::{Reload, Tab};
use super::{CALL_TIMEOUT, Host, HostEvent};
use crate::attempts::{self, Event, Tracker, now_ms};
use crate::pages::{self, Entry};
use crate::signin;
use crate::storage::Storage;
use crate::upstream::{UPSTREAM, epic_product_key};

pub const EPIC_LOGIN_KEY: &str = "local:epicLoggedIn";
/// When upstream last had a claim tab find out whether Epic is signed in after all.
pub const SIGN_IN_RECHECK_KEY: &str = "local:epicSignInRecheckAt";
/// Whether a run ever started with Epic signed in. Before that a renewal would only keep a new user waiting for a minute.
pub const WAS_SIGNED_IN_KEY: &str = "lootnap:epicWasSignedIn";
/// Epic's sign-in page signs the user in within seconds when it does so by itself.
const RENEWAL_TIMEOUT: Duration = Duration::from_secs(60);
const PROBE_INTERVAL: Duration = Duration::from_secs(1);

/// The page is open in `window`.
pub struct Renewal {
    pub window: u64,
    since: Instant,
    probed_at: Option<Instant>,
    /// Logs what the page shows, the only sign of why a renewal failed.
    tracker: Tracker,
    /// The claim tab's "signed out", kept back until this has failed.
    pub kept: PageMessage,
}

impl Host {
    pub fn start_renewal(&mut self, kept: PageMessage) {
        self.is_renewal_tried = true;
        self.log.record(&Event::RenewalStarted { store: attempts::EPIC.into() });
        let store = UPSTREAM.stores.iter().find(|store| store.platform == attempts::EPIC).expect("Epic is a store");
        let url = signin::sign_in_url(store, &self.storage);
        let scripts: Vec<Value> =
            UPSTREAM.scripts.iter().filter(|script| script.platform == store.platform).map(|script| script.registration()).collect();
        match self.open_window(url.as_str(), "Lootnap", false, &scripts, None) {
            Ok(window) => {
                self.tabs.get_mut(&window).expect("the tab is open").is_renewal = true;
                // The page only waits for its answer, and Epic's two pages at once are the most memory Lootnap ever takes. Not
                // sent to an empty page instead: WebKit may keep the one before it.
                if let Some(tab) = self.tabs.get_mut(&kept.tab) {
                    let (_, page, id) = &kept.answer_to;
                    tab.page.leave((page.clone(), *id));
                    tab.mailbox.leave_page();
                    let _ = tab.window.destroy();
                }
                self.renewal = Some(Renewal { window, since: Instant::now(), probed_at: None, tracker: Tracker::default(), kept });
            }
            Err(_) => {
                self.log.record(&Event::RenewalEnded { store: attempts::EPIC.into(), renewed: false });
                self.pass_on(kept);
            }
        }
    }

    pub fn end_renewal(&mut self, renewed: bool) {
        // Taken before the window closes, which `close_tab` would take for a failure.
        let Some(Renewal { window, kept, .. }) = self.renewal.take() else {
            return;
        };
        self.log.record(&Event::RenewalEnded { store: attempts::EPIC.into(), renewed });
        self.close_tab(window);
        if renewed {
            self.reload_claim(kept.tab);
        } else {
            self.pass_on(kept);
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
            .and_then(|(title, scripts)| self.build_window(id, url.clone(), &title, is_shown, &scripts));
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
        if let Some(tab) = self.tabs.get(&renewal.window) {
            let events = self.events.clone();
            let _ = tab.window.eval_with_callback(attempts::PROBE, move |raw| {
                let _ = events.send(HostEvent::Probed(raw));
            });
        }
    }

    pub fn log_renewal_page(&mut self, raw: &str) {
        if let (Some(renewal), Some(probe)) = (&mut self.renewal, attempts::parse_probe(raw)) {
            renewal.tracker.observe(probe.page, now_ms()).iter().for_each(|event| self.log.record(event));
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

/// Whether Epic is or ever was signed in, so that there is something to renew.
pub fn was_signed_in(storage: &Storage) -> bool {
    // For a sign-in from before Lootnap kept the second key.
    let claims = storage.get("local:claimHistory").as_array();
    let has_claimed = claims.is_some_and(|claims| claims.iter().any(|claim| claim["platform"] == attempts::EPIC));
    has_claimed || [EPIC_LOGIN_KEY, WAS_SIGNED_IN_KEY].iter().any(|key| *storage.get(key) == true)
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
        storage.set("local:claimHistory", json!([{ "title": "A", "platform": "Steam" }])).unwrap();
        assert!(!was_signed_in(&storage));
        storage.set("local:claimHistory", json!([{ "title": "A", "platform": "Epic Games" }])).unwrap();
        assert!(was_signed_in(&storage), "signed out before Lootnap kept that key");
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
