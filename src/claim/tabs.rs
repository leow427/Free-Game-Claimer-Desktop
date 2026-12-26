//! The tabs upstream's background opens: each is a window of its own, and upstream knows both by the tab's id.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::webview::NewWindowResponse;
use tauri::{Url, WebviewWindow};

use super::game::Claim;
use super::mailbox::Mailbox;
use super::options::Trigger;
use super::page::Page;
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
/// The webview says nothing of a page that fails to load, so a request tab that takes this long is given up. Short,
/// so that upstream's retries, 60 s in all, get a fresh one.
const REQUEST_TAB_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a request tab stays without a request: upstream asks a host several things, each after the answer before it.
const REQUEST_TAB_SPARE_TIME: Duration = Duration::from_secs(3);

pub struct Tab {
    pub window: WebviewWindow,
    pub page: Page,
    /// The address it was opened with, which names the claim: the page's own follows the store's redirects.
    pub opened_url: Url,
    pub is_shown: bool,
    /// The host it makes the background's requests to; such a tab is no tab to upstream.
    pub fetches_for: Option<String>,
    /// When the last call to it was settled; until then, when it opened.
    pub settled_at: Instant,
    /// Epic's sign-in page, opened to renew the sign-in; no tab to upstream either.
    pub is_renewal: bool,
    /// Loaded again, after a renewal or by itself, and its new page is yet to be told to claim.
    pub reload: Option<Reload>,
    pub mailbox: Mailbox,
    pub claim: Option<Claim>,
}

impl Tab {
    pub fn is_upstreams(&self) -> bool {
        self.fetches_for.is_none() && !self.is_renewal
    }

    /// The run waits for it. The background no longer does.
    pub fn is_waited_for(&self) -> bool {
        self.is_upstreams() && !self.claim.as_ref().is_some_and(Claim::is_over)
    }

    /// A request tab that landed on another site.
    pub fn is_elsewhere(&self) -> bool {
        self.fetches_for.as_ref().is_some_and(|host| store_host(self.page.url.as_str()).as_ref() != Some(host))
    }

    /// A request waits for the page of its host; one that landed elsewhere must not get it.
    pub fn takes_items(&self) -> bool {
        self.fetches_for.is_none() || self.page.is_loaded && !self.is_elsewhere()
    }

    fn is_stuck(&self) -> bool {
        self.fetches_for.is_some() && self.page.is_loading_for(REQUEST_TAB_TIMEOUT)
    }

    /// As a browser gives it to upstream.
    pub fn describe(&self, id: u64) -> Value {
        let status = if self.page.is_complete() { "complete" } else { "loading" };
        json!({ "id": id, "windowId": id, "url": self.page.url.as_str(), "status": status, "active": self.is_shown })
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
        let (title, scripts) = self.store_page(address)?;
        let key = epic_product_key(address);
        if self.trigger == Trigger::Scheduled
            && let Some(key) = &key
        {
            self.try_quietly(key, address)?;
        }
        // Only Epic's checkout may need the user, and it is slowed while hidden.
        let is_shown = self.trigger != Trigger::Scheduled && key.is_some();
        let id = self.open_window(address, &title, is_shown, &scripts, None)?;
        // Before upstream's message, which a page that does not load never gets.
        let tab = self.tabs.get_mut(&id).expect("the tab is open");
        if listed::is_claim_page(&self.storage, &tab.opened_url) {
            tab.claim = Some(Claim::new(&self.storage, &tab.opened_url));
        }
        self.describe_tab(&json!({ "tabId": id }))
    }

    /// The title of a window for a store's page, and the scripts that may run in it.
    pub fn store_page(&self, address: &str) -> Result<(String, Vec<Value>), String> {
        let host = store_host(address).ok_or("FGCD opens only the stores' pages")?;
        let scripts = UPSTREAM
            .scripts
            .iter()
            .filter(|script| !script.is_runtime || self.registered.iter().any(|registered| registered["id"] == script.id.as_str()))
            .map(|script| script.registration())
            .collect();
        Ok((format!("Free Game Claimer Desktop: {host}"), scripts))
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
        let window = self.build_window(id, url.clone(), title, is_shown, scripts)?;
        let tab = Tab {
            window,
            opened_url: url.clone(),
            page: Page::awaited(url),
            is_shown,
            fetches_for,
            settled_at: Instant::now(),
            is_renewal: false,
            reload: None,
            mailbox: Mailbox::default(),
            claim: None,
        };
        self.tabs.insert(id, tab);
        Ok(id)
    }

    /// A window for tab `id`. Its label is its own: the window the tab had before may not be gone yet.
    pub fn build_window(&mut self, id: u64, url: Url, title: &str, is_shown: bool, scripts: &[Value]) -> Result<WebviewWindow, String> {
        let label = format!("tab-{}", self.next_number());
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
            label: &label,
            title,
            url,
            is_visible: is_shown,
            is_dry_run: self.trigger == Trigger::DryRun,
            asks_sign_in: false,
            handle: &self.handle,
            scripts,
        };
        store_window::open(&self.app, options, on_popup, on_event).map_err(|error| error.to_string())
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
                    && url_start.is_none_or(|start| tab.page.url.as_str().starts_with(start))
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

    /// Each is a webview of its own, so none stays that is stuck or has nothing left to do.
    pub fn close_spent_request_tabs(&mut self) {
        let now = Instant::now();
        let is_unused = |id: u64, tab: &Tab| {
            let has_call = self.open_calls.values().any(|call| call.tab == id);
            tab.fetches_for.is_some() && is_spare(has_call, tab.settled_at, now)
        };
        let spent: Vec<u64> = self.tabs.iter().filter(|(id, tab)| tab.is_stuck() || is_unused(**id, tab)).map(|(id, _)| *id).collect();
        spent.into_iter().for_each(|id| self.close_tab(id));
    }
}

/// Whether a request tab has had no call for long enough to be closed.
fn is_spare(has_call: bool, settled_at: Instant, now: Instant) -> bool {
    !has_call && now - settled_at >= REQUEST_TAB_SPARE_TIME
}

/// The tab that has lost its window `label`: each comes with its window's label. None if FGCD closed that window itself, with
/// its tab or for a renewal.
pub fn tab_without_window<'a>(tabs: impl IntoIterator<Item = (u64, &'a str, &'a Page)>, label: &str) -> Option<u64> {
    tabs.into_iter().find(|(_, window, page)| *window == label && !page.is_left()).map(|(id, ..)| id)
}

pub fn tab_id(call: &Value) -> u64 {
    call["tabId"].as_u64().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_tab_is_closed_once_it_had_no_call_for_a_while() {
        let opened = Instant::now();
        let moment = Duration::from_millis(1);
        assert!(!is_spare(true, opened, opened + REQUEST_TAB_SPARE_TIME * 20), "its first call takes long");
        let settled = opened + REQUEST_TAB_SPARE_TIME * 20;
        assert!(!is_spare(false, settled, settled), "just answered");
        assert!(!is_spare(false, settled, settled + REQUEST_TAB_SPARE_TIME - moment));
        assert!(is_spare(false, settled, settled + REQUEST_TAB_SPARE_TIME));
        assert!(!is_spare(true, settled, settled + REQUEST_TAB_SPARE_TIME), "asked again meanwhile");
        let again = settled + REQUEST_TAB_SPARE_TIME;
        assert!(!is_spare(false, again, again + REQUEST_TAB_SPARE_TIME - moment), "the wait starts anew");
        assert!(is_spare(false, again, again + REQUEST_TAB_SPARE_TIME));
    }

    #[test]
    fn only_a_window_fgcd_did_not_close_takes_its_tab_along() {
        let url: Url = "https://store.epicgames.com/p/a".parse().unwrap();
        let (mut page, other) = (Page::awaited(url.clone()), Page::awaited(url.clone()));
        page.start(url.clone());
        let gone = |label: &str, window: &str, page: &Page| tab_without_window([(1, window, page), (3, "tab-4", &other)], label);
        assert_eq!(gone("tab-2", "tab-2", &page), Some(1), "closed by the user, or crashed");
        assert_eq!(gone("tab-4", "tab-2", &page), Some(3));
        assert_eq!(gone("tab-1", "tab-2", &page), None, "a tab's number is not its window's");
        page.leave(("a".into(), 1));
        assert_eq!(gone("tab-2", "tab-2", &page), None, "closed for the renewal");
        assert_eq!(gone("tab-4", "tab-2", &page), Some(3), "the sign-in page's window");
        let next = Page::awaited(url);
        assert_eq!(gone("tab-2", "tab-5", &next), None, "the old window's end is told only now");
        assert_eq!(gone("tab-5", "tab-5", &next), Some(1));
    }
}
