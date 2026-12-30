//! The tabs upstream's background opens: each is a window of its own, and upstream knows both by the tab's id.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::webview::NewWindowResponse;
use tauri::{Url, WebviewWindow};

use super::game::Claim;
use super::mailbox::Mailbox;
use super::options::Trigger;
use super::page::Page;
use super::renewal::{End, is_google_sign_in};
use super::summary::HELD;
use super::{Host, HostEvent, fab, listed};
use crate::attempts::{Event, now_ms};
use crate::extension::respond;
use crate::flow::QuietTry;
use crate::signin::popups::Step;
use crate::{container, store_window};
use crate::upstream::{UPSTREAM, epic_product_key, https_host, store_host};

/// When upstream last tried each Epic game, by its link.
pub const EPIC_ATTEMPTS_KEY: &str = "local:epicClaimAttempts";
/// When the last Epic checkout started, whatever started its run.
pub const LAST_EPIC_CHECKOUT_KEY: &str = "lootnap:lastEpicCheckout";
/// The webview says nothing of a page that fails to load, so a request tab that takes this long is given up. Short,
/// so that upstream's retries, 60 s in all, get a fresh one.
const REQUEST_TAB_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a request tab stays after an answer: upstream asks a host several things, some 5 s apart.
const REQUEST_TAB_SPARE_TIME: Duration = Duration::from_secs(7);
/// The same after a request that failed: a little longer than upstream ever waits before it asks again, so that a store in
/// trouble does not get a page load with each retry.
const RETRY_SPARE_TIME: Duration = Duration::from_secs(12);
/// How long an open page keeps upstream's next one waiting: as long as upstream itself gives a page to load.
const HOLD_UP_LIMIT: Duration = Duration::from_secs(60);

pub struct Tab {
    pub window: WebviewWindow,
    pub page: Page,
    /// The address it was opened with, which names the claim: the page's own follows the store's redirects.
    pub opened_url: Url,
    pub is_shown: bool,
    /// In front of everything, since the user is to do something in it.
    pub is_raised: bool,
    /// The host it makes the background's requests to; such a tab is no tab to upstream.
    pub fetches_for: Option<String>,
    /// Stays when a renewal gives the tab a new window.
    opened_at: Instant,
    /// How long it stays for the next request, if it is a request tab.
    pub kept_until: Instant,
    /// Epic's sign-in page, opened to renew the sign-in; no tab to upstream either.
    pub is_renewal: bool,
    /// A store's front page, opened to see whether the user is signed in; no tab to upstream either.
    pub is_look: bool,
    /// Loaded again, after a renewal or by itself, and its new page is yet to be told to claim.
    pub reload: Option<Reload>,
    pub mailbox: Mailbox,
    pub claim: Option<Claim>,
    /// Its page and the message after whose answer the tab closes: the page is gone, and upstream may still look where it went.
    pub last_word: Option<(String, u64)>,
}

impl Tab {
    pub fn is_upstreams(&self) -> bool {
        self.fetches_for.is_none() && !self.is_renewal && !self.is_look
    }

    pub fn is_fabs(&self) -> bool {
        self.is_upstreams() && https_host(&self.opened_url) == Some(fab::HOST)
    }

    /// The run waits for it. The background no longer does.
    pub fn is_waited_for(&self) -> bool {
        is_waited_for(self.is_upstreams(), self.claim.as_ref())
    }

    fn holds_up_next(&self, has_open_message: bool) -> bool {
        holds_up_next(self.is_upstreams(), self.claim.as_ref(), has_open_message, self.opened_at.elapsed())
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
    /// Upstream waits only for Epic's pages to close before it asks for the next one, and each page is a webview of its own.
    pub fn open_next_tab(&mut self) {
        // The run is over but for its looks at the sign-ins: what upstream still asks for is left to the next one.
        if self.sign_ins.is_looking() {
            return;
        }
        let has_open_message = |id: u64| self.open_messages.values().any(|(tab, ..)| *tab == id);
        if self.tabs.iter().any(|(id, tab)| tab.holds_up_next(has_open_message(*id))) {
            return;
        }
        if let Some((address, responder)) = self.tabs_to_open.pop_front() {
            let result = self.create_tab(&address);
            respond(responder, result);
        }
    }

    fn create_tab(&mut self, address: &str) -> Result<Value, String> {
        if !self.trigger.may_open(address) {
            return Err("a dry run claims nothing there".into());
        }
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
        let id = self.open_window(address, &title, is_shown, &scripts, None, false)?;
        // Before upstream's message, which a page that does not load never gets.
        let tab = self.tabs.get_mut(&id).expect("the tab is open");
        self.opened.push(tab.opened_url.clone());
        if listed::is_claim_page(&self.storage, &tab.opened_url) {
            tab.claim = Some(Claim::new(&self.storage, &tab.opened_url));
        }
        self.describe_tab(&json!({ "tabId": id }))
    }

    /// `tabs.update` with an address: Fab's tab goes on to an asset's own page, for its checkout.
    pub fn send_tab(&mut self, id: u64, address: &str) -> Result<(), String> {
        let tab = self.tabs.get_mut(&id).filter(|tab| tab.is_upstreams()).ok_or("No tab with that id")?;
        let url = next_address(&tab.opened_url, address).ok_or("Lootnap sends a tab only on within its store")?;
        if fab::is_listing(&url) {
            self.fab.checkouts.extend(tab.claim.take());
            if self.trigger == Trigger::Scheduled
                && let Some(product) = self.fab.hold(&self.storage, &url, now_ms())
            {
                self.log.record(&Event::HeldForNextRun { product });
                // The tab stays, for the assets after it.
                return Err("held for the next run".into());
            }
            let tab = self.tabs.get_mut(&id).expect("the tab is open");
            let mut claim = Claim::new(&self.storage, &url);
            claim.is_told = true;
            tab.claim = Some(claim);
        }
        self.tabs[&id].window.navigate(url).map_err(|error| error.to_string())
    }

    /// The title of a window for a store's page, and the scripts that may run in it.
    pub fn store_page(&self, address: &str) -> Result<(String, Vec<Value>), String> {
        let host = store_host(address).ok_or("Lootnap opens only the stores' pages")?;
        let scripts = UPSTREAM
            .scripts
            .iter()
            .filter(|script| !script.is_runtime || self.registered.iter().any(|registered| registered["id"] == script.id.as_str()))
            .map(|script| script.registration())
            .collect();
        Ok((container::working_title(&host), scripts))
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
        may_open_google: bool,
    ) -> Result<u64, String> {
        let url = Url::parse(address).map_err(|error| error.to_string())?;
        let id = self.next_number();
        let window = self.build_window(id, url.clone(), title, is_shown, scripts, may_open_google)?;
        let tab = Tab {
            window,
            opened_url: url.clone(),
            page: Page::awaited(url),
            is_shown,
            is_raised: false,
            fetches_for,
            opened_at: Instant::now(),
            kept_until: Instant::now() + REQUEST_TAB_SPARE_TIME,
            is_renewal: false,
            is_look: false,
            reload: None,
            mailbox: Mailbox::default(),
            claim: None,
            last_word: None,
        };
        self.tabs.insert(id, tab);
        Ok(id)
    }

    /// A window for tab `id`. Its label is its own: the window the tab had before may not be gone yet. `may_open_google`: its one
    /// popup, which stays hidden. A page gets no other.
    pub fn build_window(
        &mut self,
        id: u64,
        url: Url,
        title: &str,
        is_shown: bool,
        scripts: &[Value],
        may_open_google: bool,
    ) -> Result<WebviewWindow, String> {
        let label = format!("tab-{}", self.next_number());
        let events = self.events.clone();
        let on_event = move |event| {
            let _ = events.send(HostEvent::Page(id, event));
        };
        let popups = self.events.clone();
        let (app, opener) = (self.app.clone(), label.clone());
        let on_popup = move |url: Url, features| {
            let is_google = may_open_google && is_google_sign_in(&url);
            let _ = popups.send(HostEvent::Popup(id, url));
            if !is_google {
                return NewWindowResponse::Deny;
            }
            let label = format!("{}google", store_window::POPUP_PREFIX);
            let (steps, name) = (popups.clone(), label.clone());
            let on_page = move |url| drop(steps.send(HostEvent::PopupStep(name.clone(), Step::At(url))));
            let response = store_window::open_popup(&app, &opener, &label, features, false, on_page);
            if let NewWindowResponse::Create { .. } = response {
                let _ = popups.send(HostEvent::PopupStep(label, Step::Opened { is_google: Some(true) }));
            }
            response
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
        let found: Vec<Value> = self
            .tabs
            .iter()
            .filter(|(id, tab)| {
                tab.is_upstreams()
                    && matches_query(&query["url"], &tab.page.url)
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
            let store = tab.claim.as_ref().map_or(String::new(), |claim| claim.store.clone());
            let is_due = !tab.is_raised && tab.claim.as_ref().is_some_and(|claim| claim.needs_user);
            // `raise_tab` shows it itself. On Linux twice in a row may lose it (`show` in src/store_window.rs).
            if !is_due {
                let _ = tab.window.unminimize();
                let _ = tab.window.show();
            }
            self.log.record(&Event::WindowShown { store });
            // Its turn, now that the one before it needs the user no more.
            if is_due {
                self.raise_tab(id);
            }
        }
    }

    pub fn close_tab(&mut self, id: u64) {
        // First, while the claim tab is still there to note that it was signed out.
        if self.renewal.as_ref().is_some_and(|renewal| renewal.window == id || renewal.kept.as_ref().is_some_and(|kept| kept.tab == id)) {
            self.end_renewal(End::WindowGone);
        }
        let Some(tab) = self.tabs.remove(&id) else {
            return;
        };
        let _ = tab.window.destroy();
        let calls: Vec<u64> = self.open_calls.iter().filter(|(_, call)| call.tab == id).map(|(n, _)| *n).collect();
        for n in calls {
            self.settle_call(n, Err("the tab was closed".into()));
        }
        if tab.is_upstreams() {
            self.eval_in_background(&format!("__lootnap.tabRemoved({id})"));
        }
        if let Some(claim) = tab.claim {
            if claim.store == fab::FAB {
                return self.fab.checkouts.push(claim);
            }
            self.end_claim(claim, &tab.opened_url, self.is_quiet(tab.is_shown));
        }
    }

    /// Each is a webview of its own, so none stays that is stuck or has nothing left to do.
    pub fn close_spent_request_tabs(&mut self) {
        let now = Instant::now();
        let is_unused = |id: u64, tab: &Tab| {
            let has_call = self.open_calls.values().any(|call| call.tab == id);
            tab.fetches_for.is_some() && is_spare(has_call, tab.kept_until, now)
        };
        let spent: Vec<u64> = self.tabs.iter().filter(|(id, tab)| tab.is_stuck() || is_unused(**id, tab)).map(|(id, _)| *id).collect();
        spent.into_iter().for_each(|id| self.close_tab(id));
    }
}

/// Where a tab that was opened at `opened_url` may be sent: within its store, or to an empty page, which ends a script in it.
fn next_address(opened_url: &Url, address: &str) -> Option<Url> {
    let is_allowed = address == "about:blank" || store_host(address).is_some_and(|host| https_host(opened_url) == Some(&host));
    Url::parse(address).ok().filter(|_| is_allowed)
}

fn is_waited_for(is_upstreams: bool, claim: Option<&Claim>) -> bool {
    is_upstreams && !claim.is_some_and(Claim::is_over)
}

/// Whether upstream's next page waits for this tab, whose page may hang. `has_open_message`: the page waits for the
/// background's answer. One that claims nothing may have asked for the next page that way, as one that lists a store's games
/// does, and closes only after that has opened. A claim's page asks for none.
fn holds_up_next(is_upstreams: bool, claim: Option<&Claim>, has_open_message: bool, open_for: Duration) -> bool {
    let may_be_opener = claim.is_none() && has_open_message;
    is_waited_for(is_upstreams, claim) && !may_be_opener && open_for < HOLD_UP_LIMIT
}

/// `Tab::kept_until` once a call to it was settled at `now`. Another one that failed before may still be asked again.
pub fn kept_until(before: Instant, result: &Result<Value, String>, now: Instant) -> Instant {
    let has_failed = result.as_ref().map_or(true, |answer| answer["status"].as_u64().is_some_and(|status| status >= 400));
    before.max(now + if has_failed { RETRY_SPARE_TIME } else { REQUEST_TAB_SPARE_TIME })
}

/// Whether a request tab has had no call for long enough to be closed.
fn is_spare(has_call: bool, kept_until: Instant, now: Instant) -> bool {
    !has_call && now >= kept_until
}

/// The tab that has lost its window `label`: each comes with its window's label. None if Lootnap closed that window itself, with
/// its tab or for a renewal.
pub fn tab_without_window<'a>(tabs: impl IntoIterator<Item = (u64, &'a str, &'a Page)>, label: &str) -> Option<u64> {
    tabs.into_iter().find(|(_, window, page)| *window == label && !page.is_left()).map(|(id, ..)| id)
}

/// `patterns`: one address with a `*` at its end, a list of them, or null for any.
fn matches_query(patterns: &Value, url: &Url) -> bool {
    let is_match = |pattern: &Value| pattern.as_str().is_some_and(|pattern| url.as_str().starts_with(pattern.trim_end_matches('*')));
    match patterns {
        Value::Null => true,
        Value::Array(patterns) => patterns.iter().any(is_match),
        pattern => is_match(pattern),
    }
}

pub fn tab_id(call: &Value) -> u64 {
    call["tabId"].as_u64().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::super::game::Report;
    use super::*;
    use crate::storage::Storage;

    #[test]
    fn a_request_tab_is_closed_once_it_had_no_call_for_a_while() {
        let opened = Instant::now();
        let moment = Duration::from_millis(1);
        assert!(!is_spare(true, opened, opened + REQUEST_TAB_SPARE_TIME * 20), "its first call takes long");
        let answer = Ok(json!({ "status": 200 }));
        let settled = opened + REQUEST_TAB_SPARE_TIME * 20;
        let until = kept_until(opened, &answer, settled);
        assert!(!is_spare(false, until, settled), "just answered");
        assert!(!is_spare(false, until, settled + REQUEST_TAB_SPARE_TIME - moment));
        assert!(is_spare(false, until, settled + REQUEST_TAB_SPARE_TIME));
        assert!(!is_spare(true, until, settled + REQUEST_TAB_SPARE_TIME), "asked again meanwhile");
        let again = settled + REQUEST_TAB_SPARE_TIME;
        let until = kept_until(until, &answer, again);
        assert!(!is_spare(false, until, again + REQUEST_TAB_SPARE_TIME - moment), "the wait starts anew");
        assert!(is_spare(false, until, again + REQUEST_TAB_SPARE_TIME));
    }

    #[test]
    fn a_request_tab_waits_for_upstream_to_ask_again() {
        /// The longest of the waits, in milliseconds, that upstream's code has between the two.
        fn longest(code: &str, from: &str, to: char) -> Duration {
            let waits = code.split_once(from).unwrap().1.split_once(to).unwrap().0;
            Duration::from_millis(waits.split(',').map(|wait| wait.trim().replace('_', "").parse().unwrap()).max().unwrap())
        }
        let retries = longest(include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/network.ts"), "RETRY_DELAYS_MS = [", ']');
        let keys = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/steamKeyFlow.ts");
        let look_ups = longest(keys, "GIFT_LOOKUP_INTERVAL_MS = ", ';');
        // A hidden page's timer may come a second late.
        let late = Duration::from_secs(1);
        let now = Instant::now();
        let refused = |status: u16| Ok(json!({ "status": status }));
        for failed in [refused(429), refused(503), Err("the page did not answer".into())] {
            let until = kept_until(now, &failed, now);
            assert!(until > now + retries + late, "{failed:?}");
            assert_eq!(kept_until(until, &refused(200), now), until, "another request, answered meanwhile");
        }
        assert!(kept_until(now, &refused(200), now) > now + look_ups + late);
    }

    #[test]
    fn a_page_of_upstreams_holds_up_the_next_until_it_is_done_or_a_minute_old() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        let mut claim = Claim::new(&storage, &"https://luna.amazon.com/claims/a-windows/dp/1".parse().unwrap());
        let young = Duration::from_secs(5);
        let moment = Duration::from_millis(1);
        assert!(holds_up_next(true, None, false, young), "a page that lists or the wheel's, before it said anything");
        assert!(!holds_up_next(true, None, true, young), "it may wait for the very page that is next");
        assert!(holds_up_next(true, Some(&claim), true, young), "Steam's, while its game is added");
        assert!(holds_up_next(true, Some(&claim), false, young));
        assert!(holds_up_next(true, Some(&claim), false, HOLD_UP_LIMIT - moment));
        assert!(!holds_up_next(true, Some(&claim), false, HOLD_UP_LIMIT));
        assert!(!holds_up_next(false, None, false, young), "a request page, or the renewal's sign-in page");
        claim.follow(&Report::read(&json!({ "action": "pendingRedemption", "data": { "add": { "code": "", "platform": "Windows" } } })));
        assert!(claim.is_over());
        assert!(!holds_up_next(true, Some(&claim), false, young), "left open for the user");
    }

    #[test]
    fn tabs_are_found_by_one_address_or_any_of_several() {
        let is_found = |patterns: Value| matches_query(&patterns, &"https://luna.amazon.de/claims/home".parse().unwrap());
        assert!(is_found(Value::Null));
        assert!(is_found(json!("https://luna.amazon.de/*")) && !is_found(json!("https://store.epicgames.com/*")));
        assert!(is_found(json!(["https://luna.amazon.fr/*", "https://luna.amazon.de/*"])));
        assert!(!is_found(json!(["https://luna.amazon.fr/*", "https://luna.amazon.it/*"])));
        assert!(!is_found(json!([])));
    }

    #[test]
    fn a_tab_is_sent_on_only_within_its_store() {
        let sent = |address: &str| next_address(&"https://www.fab.com/limited-time-free".parse().unwrap(), address).is_some();
        assert!(sent("https://www.fab.com/listings/0f0f0f0f-1111-4222-8333-444444444444") && sent("about:blank"));
        for address in ["https://store.epicgames.com/p/a", "https://evil.example/", "http://www.fab.com/", "javascript:alert(1)", ""] {
            assert!(!sent(address), "{address}");
        }
    }

    #[test]
    fn only_a_window_lootnap_did_not_close_takes_its_tab_along() {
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
