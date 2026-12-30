//! The store pages in the tabs: what they are handed, what they say, and what that means for the claims in them.

use std::io::Write;
use std::time::Instant;

use serde_json::{Value, json};
use tauri::Url;

use super::codes::{self, CODES_KEY};
use super::game::{Claim, NOT_REACHED, Next, OTHER_ATTEMPTS_KEYS, Report};
use super::{link, listed, sign_ins};
use super::options::Trigger;
use super::renewal::reported_sign_in;
use super::tabs::{EPIC_ATTEMPTS_KEY, LAST_EPIC_CHECKOUT_KEY, Reload};
use super::{Host, HostEvent, NOBODY_LISTENS};
use crate::attempts::{Event, now_ms};
use crate::{container, notify};
use crate::pages::{self, Entry};
use crate::store_window::{self, PageEvent};
use crate::upstream::{UPSTREAM, https_host};

/// When upstream last tried each Steam game, by its link.
const STEAM_ATTEMPTS_KEY: &str = "local:steamClaimAttempts";

/// Like a sign-in window's: the site first, then what to do.
fn asking_title(page: &Url, game: &str, what: &str) -> String {
    let site = page.host_str().unwrap_or_default();
    format!("{site} - {game}: the store shows {what}. Lootnap goes on by itself once it's done")
}

/// Whether the user is at the window of another tab than `id`. `tabs`: each with whether its window is raised.
fn is_another_raised(tabs: impl IntoIterator<Item = (u64, bool)>, id: u64) -> bool {
    tabs.into_iter().any(|(other, is_raised)| is_raised && other != id)
}

/// A checked message from a store page to the background.
pub struct PageMessage {
    pub tab: u64,
    host: String,
    message: Value,
    sender: Value,
    pub answer_to: (u64, String, u64),
}

impl Host {
    pub fn exchange_with_pages(&mut self) {
        let ids: Vec<u64> = self.tabs.keys().copied().collect();
        for id in ids {
            let tab = self.tabs.get_mut(&id).expect("nothing here closes a tab");
            if !tab.page.is_here() || !tab.mailbox.is_due(Instant::now()) {
                continue;
            }
            // As upstream does it: once the page has loaded, and again until a page takes it.
            if let Some(Reload { n, .. }) = tab.reload
                && tab.page.is_listening
                && tab.page.is_complete()
                && !tab.mailbox.holds(n)
            {
                let message = json!({ "target": "content", "action": "claimGames" });
                tab.mailbox.push(json!({ "kind": "message", "n": n, "message": message }));
            }
            let is_ready = tab.takes_items();
            let (number, acks, items) = tab.mailbox.ask(is_ready, Instant::now());
            let events = self.events.clone();
            self.handle.exchange(&tab.window, acks, items, move |event| {
                if let PageEvent::Exchanged(raw) = event {
                    let _ = events.send(HostEvent::Exchanged(id, number, raw));
                }
            });
        }
    }

    pub fn handle_page_event(&mut self, id: u64, event: PageEvent) {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        match event {
            PageEvent::Started(url) => {
                // An order on its way (`reload`) goes to whichever page comes.
                let is_order_lost = !tab.page.is_left() && tab.reload.is_none() && tab.claim.as_ref().is_some_and(|claim| claim.is_order_lost(&url));
                tab.page.start(url);
                if is_order_lost {
                    self.order_again(id);
                }
                self.note_sign_in_page(id);
            }
            PageEvent::Loaded(url) => {
                tab.page.finish(url);
                // A request tab that landed on another site is of no use: the next request opens a fresh one.
                if tab.is_elsewhere() {
                    self.close_tab(id);
                }
                self.note_sign_in_page(id);
            }
            // Comes only from `exchange`, as `HostEvent::Exchanged`.
            PageEvent::Exchanged(_) => {}
        }
    }

    /// "Get" led to Epic's sign-in page. The page before it said that it was left, but nobody hears that from another host
    /// (`keepUnsent` in page/handle.ts), and upstream would wait for this tab for 15 minutes. So the host says for it what a
    /// product page says that finds itself signed out.
    fn note_sign_in_page(&mut self, id: u64) {
        let Some(tab) = self.tabs.get_mut(&id).filter(|tab| !tab.page.is_left()) else {
            return;
        };
        if !tab.claim.as_ref().is_some_and(|claim| claim.has_gone_to_sign_in(&tab.page.url)) {
            return;
        }
        tab.last_word = Some((String::new(), 0));
        let sender = json!({ "url": tab.opened_url.as_str(), "tab": tab.describe(id) });
        self.pass_on_or_renew(PageMessage {
            tab: id,
            host: "store.epicgames.com".into(),
            message: json!({ "target": "background", "action": "epicClaimSignedOut" }),
            sender,
            answer_to: (id, String::new(), 0),
        });
    }

    pub fn handle_reply(&mut self, id: u64, number: u64, raw: &str) {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        let Some(sent) = tab.mailbox.end(number, Instant::now()) else {
            return;
        };
        let max_bytes = if tab.fetches_for.is_some() { pages::MAX_FETCH_BYTES } else { pages::MAX_STORE_BYTES };
        let exchange = pages::parse_exchange(raw, max_bytes);
        let reply = exchange.as_ref().and_then(|exchange| exchange.reply.as_ref());
        tab.page.is_listening = reply.is_some_and(|reply| reply.listening);
        self.handle_exchange(id, sent, exchange);
    }

    fn handle_exchange(&mut self, id: u64, sent: Vec<Value>, exchange: Option<pages::Exchange>) {
        let (url, reply) = match exchange {
            Some(pages::Exchange { url, reply: Some(reply) }) => (url, reply),
            _ => {
                // No handle: the page is not there yet. A message then has nobody to take it, as in a browser.
                for item in sent {
                    if item["kind"] == "message" {
                        self.settle_call(item["n"].as_u64().unwrap_or(0), Err(NOBODY_LISTENS.into()));
                    } else if let Some(tab) = self.tabs.get_mut(&id) {
                        tab.mailbox.push(item);
                    }
                }
                return;
            }
        };
        for item in sent.iter().filter(|item| item["kind"] == "fetch") {
            self.restart_call(item["n"].as_u64().unwrap_or(0));
        }
        for item in sent.iter().filter(|item| item["kind"] == "message") {
            let n = item["n"].as_u64().unwrap_or(0);
            if reply.delivered.contains(&n) {
                self.settle_call(n, Ok(Value::Null));
                if item["message"]["action"] == "claimGames" {
                    self.note_claim_sent(id);
                }
            } else {
                self.settle_call(n, Err(NOBODY_LISTENS.into()));
            }
        }
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        for entry in tab.mailbox.take_new(reply.entries) {
            self.handle_entry(id, &url, entry);
        }
    }

    fn handle_entry(&mut self, id: u64, page: &Url, entry: Entry) {
        if entry.kind == "fetched" || entry.kind == "executed" {
            // Only a call made to this very tab can be answered by it.
            if self.open_calls.get(&entry.n).is_some_and(|call| call.tab == id) {
                self.settle_call(entry.n, entry.error.map_or(Ok(entry.value), Err));
            }
            return;
        }
        let Some(tab) = self.tabs.get(&id).filter(|tab| tab.fetches_for.is_none()) else {
            return;
        };
        let Some(host) = pages::entry_host(page, &entry.url) else {
            return self.refuse(id, &entry, "entry from a page of another site");
        };
        let answer = |value: Value| json!({ "page": entry.page, "id": entry.id, "value": value });
        if tab.is_renewal {
            return match reported_sign_in(&host, &entry) {
                Some(true) => self.note_renewed(),
                // The page may still move on.
                Some(false) => self.answer_entry(id, answer(Value::Null)),
                None => self.refuse(id, &entry, "entry from the sign-in page that is not its sign-in state"),
            };
        }
        if let Some(store) = self.sign_ins.store_in(id) {
            if let Some((key, is_owned)) = self.sign_ins.read_product(page, &entry) {
                self.note_product(&key, is_owned);
                return self.answer_entry(id, answer(Value::Null));
            }
            return match sign_ins::reported_sign_in(store, &host, &entry) {
                Some(is_signed_in) => self.sign_ins.answer(is_signed_in),
                None => self.refuse(id, &entry, "entry from a look's page that is not its sign-in state"),
            };
        }
        let listed = listed::listed_in(&entry);
        match entry.kind.as_str() {
            "message" => match pages::check_message(&host, &entry.message) {
                Ok(message) => {
                    self.listed_by_page.extend(listed);
                    // Upstream takes a checkout's messages only from the page itself.
                    let frame = if https_host(page) == Some(&host) { 0 } else { 1 };
                    let sender = json!({ "url": entry.url, "tab": tab.describe(id), "frameId": frame });
                    self.pass_on_or_renew(PageMessage { tab: id, host, message, sender, answer_to: (id, entry.page, entry.id) });
                }
                Err(reason) => self.refuse(id, &entry, reason),
            },
            "storageGet" if entry.key == CODES_KEY && !pages::codes_for(&host).is_empty() => {
                let value = codes::of(pages::codes_for(&host), self.storage.get(CODES_KEY));
                self.answer_entry(id, answer(value));
            }
            "storageGet" if pages::may_read(&host, &entry.key) => {
                let value = self.storage.get(&entry.key).clone();
                self.answer_entry(id, answer(value));
            }
            "storageSet" if pages::may_write(&host, &entry.key, &entry.value) => {
                let stored = self.store_for_page(&entry.key, entry.value.clone());
                self.listed_by_page.extend(listed);
                self.answer_entry(id, match stored {
                    Ok(value) => answer(value),
                    Err(error) => json!({ "page": entry.page, "id": entry.id, "error": error }),
                });
            }
            _ => self.refuse(id, &entry, "storage key or request not on this store's list"),
        }
    }

    fn pass_on_or_renew(&mut self, message: PageMessage) {
        let is_claims = self.tabs.get(&message.tab).is_some_and(|tab| tab.claim.is_some());
        if message.message["action"] == "epicClaimSignedOut" && is_claims && !self.is_renewal_tried {
            self.start_renewal(Some(message));
        } else {
            self.pass_on(message);
        }
    }

    pub fn pass_on(&mut self, PageMessage { tab, host, message, sender, answer_to }: PageMessage) {
        let (_, page, id) = answer_to.clone();
        let message = match self.tabs.get(&tab).and_then(|tab| tab.claim.as_ref()) {
            Some(claim) => claim.with_missing_link(message),
            None => message,
        };
        self.send_to_background(&message, &sender, Some(answer_to));
        self.follow_claim(tab, &host, &message);
        // Upstream would wait for this tab for 15 minutes. A user who sees it may go on in it.
        let is_quiet = self.tabs.get(&tab).is_some_and(|tab| self.is_quiet(tab.is_shown));
        if let Some(tab) = self.tabs.get_mut(&tab).filter(|tab| is_quiet && tab.claim.as_ref().is_some_and(|claim| claim.has_left)) {
            tab.last_word.get_or_insert((page, id));
        }
    }

    /// Logged, and answered with nothing so upstream's script does not wait for good.
    fn refuse(&mut self, id: u64, entry: &Entry, reason: &str) {
        self.log.record(&Event::Rejected { reason: reason.into() });
        self.answer_entry(id, json!({ "page": entry.page, "id": entry.id, "value": null }));
    }

    // The attempt log and the captcha flow, read from what the content scripts report

    fn note_claim_sent(&mut self, id: u64) {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        tab.reload = None;
        let Some(claim) = tab.claim.as_mut() else {
            return;
        };
        claim.is_told = true;
        if !claim.is_epics() {
            self.start_attempt(id);
        }
    }

    pub fn note_crash(&mut self, id: u64) {
        if let Some(claim) = self.tabs.get_mut(&id).and_then(|tab| tab.claim.as_mut()) {
            self.log.record(&claim.crash());
        }
    }

    pub fn note_popup(&mut self, id: u64, url: &Url) {
        let claim = self.tabs.get_mut(&id).and_then(|tab| tab.claim.as_mut());
        if let Some(event) = claim.and_then(|claim| claim.meet_popup(url)) {
            self.log.record(&event);
        }
    }

    fn start_attempt(&mut self, id: u64) {
        let dry_run = self.trigger == Trigger::DryRun;
        let now = now_ms();
        let Some(claim) = self.tabs.get_mut(&id).and_then(|tab| tab.claim.as_mut()) else {
            return;
        };
        if let Some(event) = claim.start(dry_run, now) {
            let is_in_epics_checkout = claim.is_in_epics_checkout();
            self.log.record(&event);
            if is_in_epics_checkout {
                self.store(LAST_EPIC_CHECKOUT_KEY, json!(now));
            }
        }
    }

    fn follow_claim(&mut self, id: u64, host: &str, message: &Value) {
        let report = Report::read(message);
        let is_quiet = self.tabs.get(&id).is_some_and(|tab| self.is_quiet(tab.is_shown));
        let claim = self.tabs.get_mut(&id).and_then(|tab| tab.claim.as_mut());
        if !report.is_repeated() {
            self.log.record(&report.event(host, claim.as_deref()));
        }
        let Some(claim) = claim else {
            return;
        };
        let was_asked = claim.needs_user;
        let next = claim.follow(&report);
        let is_done_asking = was_asked && !claim.needs_user;
        match next {
            Some(Next::StartAttempt) => self.start_attempt(id),
            Some(Next::Settle) => {
                if let Some(key) = &claim.key {
                    self.pending.settle(key);
                }
            }
            Some(Next::AskUser { may_pass_by_itself, .. }) if is_quiet => {
                // Upstream waits 10 minutes, then closes the page. Until then the user may ask for it (`show_waiting`).
                if !may_pass_by_itself {
                    self.close_tab(id);
                }
            }
            // The user may be typing in the other one. Upstream brings this one forward when it is its turn (`show_tab`).
            Some(Next::AskUser { .. }) if is_another_raised(self.tabs.iter().map(|(id, tab)| (*id, tab.is_raised)), id) => {}
            Some(Next::AskUser { .. }) => self.raise_tab(id),
            None => {}
        }
        if is_done_asking {
            self.lower_tab(id);
        }
    }

    /// In front of everything, for a check only the user can pass.
    pub fn raise_tab(&mut self, id: u64) {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        let Some(Claim { title, asks_for: what, .. }) = &tab.claim else {
            return;
        };
        tab.is_shown = true;
        tab.is_raised = true;
        store_window::raise(&tab.window);
        let _ = tab.window.set_title(&asking_title(&tab.page.url, title, what));
        // The page shows the window as large as the user's screen allows, which may be a phone's.
        if container::is_inside() {
            let _ = tab.window.maximize();
        }
        let place = if container::is_inside() { "Do it on Lootnap's page." } else { "Its window is in front." };
        notify::show("Lootnap needs you", &format!("{title}: the store shows {what}. {place}"));
    }

    fn lower_tab(&mut self, id: u64) {
        let Some(tab) = self.tabs.get_mut(&id).filter(|tab| tab.is_raised) else {
            return;
        };
        tab.is_raised = false;
        store_window::lower(&tab.window);
        let _ = tab.window.set_title(&container::working_title(tab.page.url.host_str().unwrap_or_default()));
        // Back to the size a claim has everywhere.
        if container::is_inside() {
            let _ = tab.window.unmaximize();
        }
    }

    /// `is_quiet`: nobody saw its page.
    pub fn end_claim(&mut self, claim: Claim, opened_url: &Url, is_quiet: bool) {
        let is_dry_run = self.trigger == Trigger::DryRun;
        let store = UPSTREAM.stores.iter().find(|store| store.platform == claim.store);
        let is_signed_out = store.is_some_and(|store| *self.storage.get(&format!("local:{}", store.login_key)) == false);
        let result = claim.result(is_signed_out);
        if result == NOT_REACHED {
            self.log.record(&Event::PageNotReached { store: claim.store.clone(), path: claim.path.clone() });
        }
        let link_page = claim.link_page(result);
        let is_linked = link_page == Some(Value::Null);
        let attempts_left = [
            (STEAM_ATTEMPTS_KEY, claim.steam_attempts_left(result, opened_url, self.storage.get(STEAM_ATTEMPTS_KEY))),
            (EPIC_ATTEMPTS_KEY, claim.epic_attempts_left(result, self.storage.get(EPIC_ATTEMPTS_KEY))),
            (link::ATTEMPTS_KEY, is_linked.then(|| link::attempts_once_linked(&self.storage)).flatten()),
        ];
        let others_left = claim.other_attempts_left(result, opened_url, &self.storage);
        let attempts_left = attempts_left.into_iter().filter_map(|(key, attempts)| Some((key, attempts?)));
        for (key, attempts) in attempts_left.chain(others_left) {
            self.save_attempts(key, attempts);
        }
        if let Some(page) = link_page {
            self.store(link::LINK_PAGE_KEY, page);
        }
        if let Some(event) = claim.end(result, is_dry_run) {
            self.log.record(&event);
        }
        if let Some(key) = &claim.key {
            if claim.has_game() {
                self.pending.settle(key);
            } else if claim.waits_for_user(result) && !is_dry_run {
                self.pending.needs_user(key, &claim.title, claim.ends_at, is_quiet, claim.opened_at).has_gate = claim.has_gate;
                self.log.record(&Event::NeedsUser { product: key.clone(), quiet: is_quiet });
            }
            self.save_pending();
        }
        self.results.push((claim.title, result));
    }

    pub fn save_attempts(&mut self, key: &str, attempts: Value) {
        if let Err(error) = self.store_for_page(key, attempts) {
            let _ = writeln!(std::io::stderr(), "lootnap: could not save {key}: {error}");
        }
    }

    /// At the end of a run. One that is cut off never opened the page that waited for its turn, nor those upstream was yet to
    /// ask for: it notes the attempts at all of Steam's and IndieGala's games before it opens the first.
    pub fn forget_unopened(&mut self) {
        for (address, _) in std::mem::take(&mut self.tabs_to_open) {
            let url = Url::parse(&address).ok().filter(|url| listed::is_claim_page(&self.storage, url));
            if let Some(url) = url {
                self.end_claim(Claim::new(&self.storage, &url), &url, self.is_quiet(false));
            }
        }
        if self.failure.is_none() {
            return;
        }
        for key in OTHER_ATTEMPTS_KEYS.map(|(_, key)| key).into_iter().chain([STEAM_ATTEMPTS_KEY]) {
            let left = listed::without_unopened(self.storage.get(key), self.started_at, &self.opened);
            if left != *self.storage.get(key) {
                self.save_attempts(key, left);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_does_not_cover_the_one_the_user_is_at() {
        assert!(!is_another_raised([(1, false), (2, false)], 2), "the first to ask");
        assert!(is_another_raised([(1, true), (2, false)], 2));
        assert!(!is_another_raised([(1, true), (2, false)], 1), "asked again in the same one");
    }
}
