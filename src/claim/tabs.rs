//! The tabs upstream's background opens: each is a window of its own, with the same id.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::webview::NewWindowResponse;
use tauri::{Url, WebviewWindow};

use super::game::Claim;
use super::mailbox::Mailbox;
use super::options::Trigger;
use super::summary::HELD;
use super::{Host, HostEvent, listed};
use crate::attempts::{Event, now_ms};
use crate::flow::QuietTry;
use crate::store_window;
use crate::upstream::{UPSTREAM, epic_product_key, store_host};

/// When upstream last tried each Epic game, by its link.
pub const EPIC_ATTEMPTS_KEY: &str = "local:epicClaimAttempts";
/// When the last Epic checkout started, whatever started its run.
pub const LAST_EPIC_CHECKOUT_KEY: &str = "fgcd:lastEpicCheckout";
/// A video in a hidden page can keep it from ever finishing, and upstream gives a page up after 60 s. Not much sooner:
/// upstream's script gives Epic's page only 15 s to show its button once it is told to claim.
const LOAD_TIMEOUT: Duration = Duration::from_secs(45);
/// The webview says nothing of a page that fails to load, so a request tab that takes this long is given up. Short,
/// so that upstream's retries, 60 s in all, get a fresh one.
const REQUEST_TAB_TIMEOUT: Duration = Duration::from_secs(10);

pub struct Tab {
    pub window: WebviewWindow,
    pub url: Url,
    /// The address it was opened with, which names the claim: `url` follows the store's redirects.
    pub opened_url: Url,
    /// A page has come; wry drops an evaluation made before that.
    pub has_page: bool,
    pub is_loaded: bool,
    /// Upstream's script takes messages in it.
    pub is_listening: bool,
    loading_since: Instant,
    pub is_shown: bool,
    /// The host it makes the background's requests to; such a tab is no tab to upstream.
    pub fetches_for: Option<String>,
    /// Epic's sign-in page, opened to renew the sign-in; no tab to upstream either.
    pub is_renewal: bool,
    /// Loaded again after a renewal, and its new page is yet to be told to claim.
    pub reload: Option<Reload>,
    pub mailbox: Mailbox,
    pub claim: Option<Claim>,
}

impl Tab {
    pub fn is_upstreams(&self) -> bool {
        self.fetches_for.is_none() && !self.is_renewal
    }

    pub fn start_page(&mut self, url: Url) {
        self.url = url;
        self.has_page = true;
        self.is_loaded = false;
        self.is_listening = false;
        self.loading_since = Instant::now();
    }

    pub fn is_complete(&self) -> bool {
        is_complete(self.is_loaded, self.is_listening, self.loading_since.elapsed())
    }

    /// A request tab that landed on another site.
    pub fn is_elsewhere(&self) -> bool {
        self.fetches_for.as_ref().is_some_and(|host| store_host(self.url.as_str()).as_ref() != Some(host))
    }

    /// A request waits for the page of its host; one that landed elsewhere must not get it.
    pub fn takes_items(&self) -> bool {
        self.fetches_for.is_none() || self.is_loaded && !self.is_elsewhere()
    }

    fn is_stuck(&self) -> bool {
        self.fetches_for.is_some() && !self.is_loaded && self.loading_since.elapsed() >= REQUEST_TAB_TIMEOUT
    }

    /// As a browser gives it to upstream.
    pub fn describe(&self, id: u64) -> Value {
        let status = if self.is_complete() { "complete" } else { "loading" };
        json!({ "id": id, "windowId": id, "url": self.url.as_str(), "status": status, "active": self.is_shown })
    }
}

pub struct Reload {
    /// The number of the message that tells the page to claim.
    pub n: u64,
    pub since: Instant,
}

impl Host {
    pub fn create_tab(&mut self, address: &str) -> Result<Value, String> {
        // Upstream also opens its own website, after an install.
        let host = store_host(address).ok_or("FGCD opens only the stores' pages")?;
        let key = epic_product_key(address);
        if self.trigger == Trigger::Scheduled
            && let Some(key) = &key
        {
            self.try_quietly(key, address)?;
        }
        // Only Epic's checkout may need the user, and it is slowed while hidden.
        let is_shown = self.trigger != Trigger::Scheduled && key.is_some();
        let scripts: Vec<Value> = UPSTREAM
            .scripts
            .iter()
            .filter(|script| !script.is_runtime || self.registered.iter().any(|registered| registered["id"] == script.id.as_str()))
            .map(|script| script.registration())
            .collect();
        let id = self.open_window(address, &format!("Free Game Claimer Desktop: {host}"), is_shown, &scripts, None)?;
        // Before upstream's message, which a page that does not load never gets.
        let tab = self.tabs.get_mut(&id).expect("the tab is open");
        if listed::is_claim_page(&self.storage, &tab.opened_url) {
            tab.claim = Some(Claim::new(&self.storage, &tab.opened_url));
        }
        self.describe_tab(&json!({ "tabId": id }))
    }

    /// Whether a scheduled run may open this Epic game's page now, or why not.
    fn try_quietly(&mut self, key: &str, address: &str) -> Result<(), String> {
        let game = Url::parse(address).ok().and_then(|url| listed::find_game(&self.storage, &url));
        let ends_at = game.and_then(listed::end_of);
        let title = game.and_then(|game| game["title"].as_str()).unwrap_or(key).to_string();
        let last_checkout = self.storage.get(LAST_EPIC_CHECKOUT_KEY).as_u64();
        let claim_frequency = self.storage.get("local:claimFrequency").as_str().unwrap_or_default();
        match self.pending.quiet_try(key, last_checkout, ends_at, claim_frequency, now_ms()) {
            QuietTry::Open => Ok(()),
            QuietTry::LeaveForUser => {
                self.log.record(&Event::LeftForUser { product: key.into() });
                Err("left for the user".into())
            }
            QuietTry::HoldForNextRun => {
                // Upstream noted the attempt just before it asked for the tab, and would wait a day to try again.
                let attempts = listed::without_epic_attempt(self.storage.get(EPIC_ATTEMPTS_KEY), key);
                self.store_for_page(EPIC_ATTEMPTS_KEY, attempts)?;
                self.log.record(&Event::HeldForNextRun { product: key.into() });
                self.results.push((title, HELD));
                Err("held for the next run".into())
            }
        }
    }

    pub fn open_window(
        &mut self,
        address: &str,
        title: &str,
        is_shown: bool,
        scripts: &[Value],
        fetches_for: Option<String>,
    ) -> Result<u64, String> {
        let url = Url::parse(address).map_err(|error| error.to_string())?;
        let id = self.next_number();
        let events = self.events.clone();
        let on_event = move |event| {
            let _ = events.send(HostEvent::Page(id, event));
        };
        let popups = self.events.clone();
        let on_popup = move |url, _| {
            let _ = popups.send(HostEvent::Popup(id, url));
            NewWindowResponse::Deny
        };
        let options = store_window::Options {
            label: &format!("tab-{id}"),
            title,
            url: url.clone(),
            is_visible: is_shown,
            is_dry_run: self.trigger == Trigger::DryRun,
            asks_sign_in: false,
            handle: &self.handle,
            scripts,
        };
        let window = store_window::open(&self.app, options, on_popup, on_event).map_err(|error| error.to_string())?;
        let tab = Tab {
            window,
            opened_url: url.clone(),
            url,
            has_page: false,
            is_loaded: false,
            is_listening: false,
            loading_since: Instant::now(),
            is_shown,
            fetches_for,
            is_renewal: false,
            reload: None,
            mailbox: Mailbox::default(),
            claim: None,
        };
        self.tabs.insert(id, tab);
        Ok(id)
    }

    pub fn describe_tab(&self, call: &Value) -> Result<Value, String> {
        let id = tab_id(call);
        let tab = self.tabs.get(&id).filter(|tab| tab.is_upstreams()).ok_or("No tab with that id")?;
        Ok(tab.describe(id))
    }

    pub fn query_tabs(&self, query: &Value) -> Value {
        let url_start = query["url"].as_str().map(|pattern| pattern.trim_end_matches('*'));
        let found: Vec<Value> = self
            .tabs
            .iter()
            .filter(|(id, tab)| {
                tab.is_upstreams()
                    && url_start.is_none_or(|start| tab.url.as_str().starts_with(start))
                    && query["windowId"].as_u64().is_none_or(|window| window == **id)
                    && query["active"].as_bool().is_none_or(|active| active == tab.is_shown)
            })
            .map(|(id, tab)| tab.describe(*id))
            .collect();
        json!(found)
    }

    /// Shown, not raised over what the user is doing. Never in a scheduled run.
    pub fn show_tab(&mut self, id: u64) {
        if self.trigger == Trigger::Scheduled {
            return;
        }
        if let Some(tab) = self.tabs.get_mut(&id) {
            tab.is_shown = true;
            let _ = tab.window.unminimize();
            let _ = tab.window.show();
            let store = tab.claim.as_ref().map_or(String::new(), |claim| claim.store.clone());
            self.log.record(&Event::WindowShown { store });
        }
    }

    pub fn close_tab(&mut self, id: u64) {
        // First, while the claim tab is still there to note that it was signed out.
        if self.renewal.as_ref().is_some_and(|renewal| [renewal.window, renewal.kept.tab].contains(&id)) {
            self.end_renewal(false);
        }
        let Some(tab) = self.tabs.remove(&id) else {
            return;
        };
        let _ = tab.window.destroy();
        let calls: Vec<u64> = self.open_calls.iter().filter(|(_, call)| call.tab == id).map(|(n, _)| *n).collect();
        for n in calls {
            self.settle_call(n, Err("the tab was closed".into()));
        }
        if let Some(claim) = tab.claim {
            self.end_claim(claim, &tab.opened_url);
        }
    }

    pub fn close_stuck_request_tabs(&mut self) {
        let stuck: Vec<u64> = self.tabs.iter().filter(|(_, tab)| tab.is_stuck()).map(|(id, _)| *id).collect();
        stuck.into_iter().for_each(|id| self.close_tab(id));
    }
}

/// Upstream's scripts need only the parsed document, so a page that never finishes counts as loaded after a while.
fn is_complete(is_loaded: bool, is_listening: bool, loading_for: Duration) -> bool {
    is_loaded || is_listening && loading_for >= LOAD_TIMEOUT
}

pub fn tab_id(call: &Value) -> u64 {
    call["tabId"].as_u64().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_never_finishes_counts_as_loaded_once_its_script_listens() {
        let [early, late] = [LOAD_TIMEOUT / 2, LOAD_TIMEOUT];
        assert!(is_complete(true, false, Duration::ZERO), "a page that finishes does not wait");
        assert!(is_complete(false, true, late));
        assert!(!is_complete(false, true, early));
        assert!(!is_complete(false, false, late * 10), "still being read, or no page upstream has a script for");
    }
}
