//! Epic's sign-in page, opened once a run in a hidden window to sign the user in by itself (docs/renew-epic-sign-in.md).

use std::io::{self, Write};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::Url;

use super::game::Claim;
use super::page::Page;
use super::store_pages::PageMessage;
use super::options::Trigger;
use super::tabs::{Reload, Tab};
use super::{CALL_TIMEOUT, Host, HostEvent, sign_ins};
use crate::attempts::{self, Event, PageState, Tracker, now_ms};
use crate::pages::{self, Entry};
use crate::signin::{self, popups::{Popups, Step}};
use crate::storage::Storage;
use crate::store_window;
use crate::upstream::{epic_product_key, https_host};

pub const EPIC_LOGIN_KEY: &str = "local:epicLoggedIn";
/// When upstream last had a claim tab find out whether Epic is signed in after all.
pub const SIGN_IN_RECHECK_KEY: &str = "local:epicSignInRecheckAt";
/// Whether a run ever started with Epic signed in. Before that a renewal would only keep a new user waiting for a minute.
pub const WAS_SIGNED_IN_KEY: &str = "lootnap:epicWasSignedIn";
/// Whether the user last signed in to Epic with Google. Epic ends such a sign-in after 8 hours and has no "Remember me" for it. Only `true` has the
/// button pressed, since each press may have Epic send a code. `CODE`: it asked for one. `STUCK`: it let the user no further than its sign-in
/// page, most likely for a code too, but at a page that Lootnap does not know.
pub const WITH_GOOGLE_KEY: &str = "lootnap:epicSignedInWithGoogle";
pub const CODE: &str = "code";
pub const STUCK: &str = "stuck";
/// How many renewals were begun since Epic last knew the user, and did not bring that back (`tries_kept`). No value: none.
pub const FAILED_KEY: &str = "lootnap:epicRenewalsFailed";
/// After a failure so many runs try again: the network may have been gone, or Google in trouble. Then only the user can help.
const MAX_RETRIES: u64 = 3;
pub const EPIC_STORE: &str = "https://store.epicgames.com";
/// As `sign_in_service` names it.
pub const GOOGLE: &str = "google";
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
    /// What `FAILED_KEY` was before it.
    tries_before: u64,
    since: Instant,
    probed_at: Option<Instant>,
    /// Google is the known way in.
    is_with_google: bool,
    /// From when on the Google button is to be pressed. None for a user who signs in another way, and once it is pressed.
    google_at: Option<Instant>,
    is_google_pressed: bool,
    pub popups: Popups,
    has_had_popup: bool,
    /// Its page showed a security check or a captcha when it was last read.
    is_check_shown: bool,
    /// Its page was Epic's store when it was last read, so Epic had let the user go on.
    is_at_store: bool,
    /// Logs what the page shows, the only sign of why a renewal failed.
    tracker: Tracker,
    /// The claim tab's "signed out", kept back until this has failed. None: a look at the sign-in found it out.
    pub kept: Option<PageMessage>,
    /// Epic's last proof before it.
    seen: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum End {
    Renewed,
    TimedOut,
    /// Epic has sent the user a code and waits for it.
    CodeWanted,
    /// Its window or its claim tab went away, or it did not open.
    WindowGone,
    /// The run ends, so nobody knows whether it would have worked.
    CutOff,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum GooglePopup {
    None,
    Open,
    Closed,
    /// It closed, and Epic led on to its store.
    LedOn,
}

impl Renewal {
    fn why_not(&self, end: End) -> &'static str {
        let popup = match (self.has_had_popup, self.popups.is_any_open()) {
            (false, _) => GooglePopup::None,
            (true, true) => GooglePopup::Open,
            (true, false) if self.is_at_store => GooglePopup::LedOn,
            (true, false) => GooglePopup::Closed,
        };
        why_not(end, self.is_check_shown, self.is_with_google, self.is_google_pressed, popup)
    }
}

impl Host {
    pub fn start_renewal(&mut self, kept: Option<PageMessage>) {
        self.is_renewal_tried = true;
        let store = sign_ins::epic();
        let seen = sign_ins::seen_at(&self.storage, store);
        let url = signin::sign_in_url(store, &self.storage);
        let is_with_google = *self.storage.get(WITH_GOOGLE_KEY) == true;
        self.log.record(&Event::RenewalStarted { store: attempts::EPIC.into(), with_google: is_with_google });
        let tries_before = failures(&self.storage);
        self.keep_tries(tries_at_start(tries_before));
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
                self.renewal = Some(Renewal {
                    window,
                    tries_before,
                    since,
                    probed_at: None,
                    is_with_google,
                    google_at,
                    is_google_pressed: false,
                    popups: Popups::default(),
                    has_had_popup: false,
                    is_check_shown: false,
                    is_at_store: false,
                    tracker: Tracker::default(),
                    kept,
                    seen,
                });
            }
            Err(_) => {
                let reason = Some(why_not(End::WindowGone, false, is_with_google, false, GooglePopup::None));
                self.log.record(&Event::RenewalEnded { store: attempts::EPIC.into(), renewed: false, reason });
                self.keep_tries(tries_after(tries_before, End::WindowGone, is_with_google));
                self.note_not_signed_in(kept);
            }
        }
    }

    /// Epic's page in the renewal's window shows the user as signed in.
    pub fn note_renewed(&mut self) {
        if let Err(error) = self.store_for_page(EPIC_LOGIN_KEY, json!(true)) {
            let _ = writeln!(io::stderr(), "lootnap: could not save {EPIC_LOGIN_KEY}: {error}");
        }
        self.end_renewal(End::Renewed);
    }

    pub fn end_renewal(&mut self, end: End) {
        // Taken before the window closes, which `close_tab` would take for a failure.
        let Some(mut renewal) = self.renewal.take() else {
            return;
        };
        let renewed = end == End::Renewed;
        let reason = (!renewed).then(|| renewal.why_not(end));
        renewal.popups.rest().iter().for_each(|event| self.log.record(event));
        self.log.record(&Event::RenewalEnded { store: attempts::EPIC.into(), renewed, reason });
        // First, or a run that is killed in between would leave Google as the way in with no failure at all.
        if let Some(news) = news_of_google(renewal.is_with_google, reason) {
            self.store(WITH_GOOGLE_KEY, json!(news));
        }
        self.keep_tries(tries_kept(renewal.tries_before, end, renewal.is_with_google, reason, renewal.is_google_pressed));
        let Renewal { window, kept, seen, .. } = renewal;
        if end == End::CutOff {
            // Epic stays recorded as it was, and the run closes the windows.
            if let Some(claim) = kept.and_then(|kept| self.tabs.get_mut(&kept.tab)).and_then(|tab| tab.claim.as_mut()) {
                claim.cut_off();
            }
            return;
        }
        self.renewed = renewed.then(|| (Instant::now(), seen));
        store_window::close_popups(&self.app);
        self.close_tab(window);
        match kept {
            _ if !renewed => self.note_not_signed_in(kept),
            Some(kept) => self.reload_claim(kept.tab),
            None => {}
        }
    }

    fn keep_tries(&mut self, tries: u64) {
        if let Err(error) = keep_tries(&mut self.storage, tries) {
            let _ = writeln!(io::stderr(), "lootnap: could not save {FAILED_KEY}: {error}");
        }
    }

    /// Of the popup to Google. One that asks to be closed is, as in a sign-in window.
    pub fn note_popup_step(&mut self, label: String, step: Step) {
        let Some(renewal) = &mut self.renewal else {
            return;
        };
        renewal.has_had_popup = true;
        if let Some(event) = renewal.popups.note(label, step, false) {
            self.log.record(&event);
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
        store_window::close_finished_popups(&self.app);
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
        let has_signed_in = shows_signed_in(&probe.page);
        let is_code_wanted = is_code_page(&probe.page);
        renewal.is_check_shown = probe.page.security_check || probe.page.captcha;
        renewal.is_at_store = probe.page.origin == EPIC_STORE;
        let is_due = is_google_due(renewal.google_at, &probe.page, Instant::now());
        renewal.tracker.observe(probe.page, now_ms()).iter().for_each(|event| self.log.record(event));
        // Upstream's script there gives up after 5 s, and Epic's header may take longer.
        if has_signed_in {
            return self.note_renewed();
        }
        if is_code_wanted {
            return self.end_renewal(End::CodeWanted);
        }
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
                renewal.is_google_pressed = true;
                self.log.record(&Event::GooglePressed { store: attempts::EPIC.into() });
            } else {
                // The page is not there yet.
                renewal.google_at = Some(Instant::now());
            }
        }
    }

    pub fn expire_renewal(&mut self) {
        if self.renewal.as_ref().is_some_and(|renewal| renewal.since.elapsed() >= RENEWAL_TIMEOUT) {
            self.end_renewal(End::TimedOut);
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

/// Upstream's `isEpicSignInPage`.
pub fn is_sign_in_page(url: &Url) -> bool {
    https_host(url) == Some("www.epicgames.com") && (url.path() == "/id/login" || url.path().starts_with("/id/login/"))
}

/// The service a popup of Epic's sign-in page leads to. None: it is no such popup.
pub fn sign_in_service(popup: &Url) -> Option<&str> {
    let (service, _) = popup.path().strip_prefix("/id/login/")?.split_once('/')?;
    (https_host(popup) == Some("www.epicgames.com") && !service.is_empty()).then_some(service)
}

/// Whether a popup is the one of Epic's Google button.
pub fn is_google_sign_in(popup: &Url) -> bool {
    sign_in_service(popup) == Some(GOOGLE)
}

/// Whether the renewal has worked, by what its page shows. "Signed out" says nothing: the page may still move on.
pub fn shows_signed_in(page: &PageState) -> bool {
    page.origin == EPIC_STORE && page.signed_in == Some(true)
}

/// Whether Epic asks for a code of its own there, by the path that probe.js gives the page.
pub fn is_code_page(page: &PageState) -> bool {
    page.origin == "https://www.epicgames.com" && page.path == "/id/login/mfa"
}

/// What a renewal has found out about Google as the way in, for `WITH_GOOGLE_KEY`. Somebody who never used it is left as they are.
fn news_of_google(is_with_google: bool, reason: Option<&str>) -> Option<&'static str> {
    match reason {
        Some("code_wanted") if is_with_google => Some(CODE),
        Some("popup_closed") if is_with_google => Some(STUCK),
        _ => None,
    }
}

/// Whether Epic wants more than Google of this user, as a rule a code.
pub fn wants_code(storage: &Storage) -> bool {
    let known = storage.get(WITH_GOOGLE_KEY);
    *known == CODE || *known == STUCK
}

/// The log's word for why a renewal did not work. A check explains more than what was or was not pressed under it.
fn why_not(end: End, is_check_shown: bool, is_with_google: bool, is_pressed: bool, popup: GooglePopup) -> &'static str {
    match (end, popup) {
        (End::CutOff, _) => "cut_off",
        (End::CodeWanted, _) => "code_wanted",
        (End::WindowGone, _) => "window_gone",
        _ if is_check_shown => "check_shown",
        _ if !is_with_google => "not_with_google",
        (_, GooglePopup::Open) => "popup_left_open",
        (_, GooglePopup::Closed) => "popup_closed",
        (_, GooglePopup::LedOn) => "store_silent",
        _ if is_pressed => "no_popup",
        _ => "no_button",
    }
}

fn failures(storage: &Storage) -> u64 {
    storage.get(FAILED_KEY).as_u64().unwrap_or(0)
}

/// The count while one goes on. A process that is killed in it leaves this, so the next run that claims tries again.
fn tries_at_start(before: u64) -> u64 {
    before + 1
}

/// The count once it has ended. One that was cut off, by a click of the user's maybe, uses none up, but the next run that claims tries again. Only Google's way fails for now: it asks nothing of the user, while any other needs them.
fn tries_after(before: u64, end: End, is_with_google: bool) -> u64 {
    match end {
        End::Renewed => 0,
        End::CutOff => before.max(1),
        End::TimedOut | End::WindowGone if is_with_google => before + 1,
        End::TimedOut | End::WindowGone => 0,
        // Another one may come with each look at Epic's page, so that is left alone until the user signs in.
        End::CodeWanted => MAX_RETRIES + 1,
    }
}

/// The same, once it is known why it failed. If Google let the user in and Epic kept them at its sign-in page, another try would only ask once more for
/// whatever it wants.
fn tries_kept(before: u64, end: End, is_with_google: bool, reason: Option<&str>, is_pressed: bool) -> u64 {
    match end {
        End::TimedOut if reason == Some("popup_closed") => MAX_RETRIES + 1,
        // Epic may have sent a code by then, and a click of the user's can cut off the next one too.
        End::CutOff if is_pressed => before + 1,
        _ => tries_after(before, end, is_with_google),
    }
}

fn keep_tries(storage: &mut Storage, tries: u64) -> io::Result<()> {
    storage.set(FAILED_KEY, if tries == 0 { Value::Null } else { json!(tries) })?;
    Ok(())
}

/// The user is signed in again.
pub fn forget_failures(storage: &mut Storage) -> io::Result<()> {
    storage.set(FAILED_KEY, Value::Null)?;
    Ok(())
}

/// Whether a run may renew the sign-in: there was one, and it has not failed too often.
pub fn may_renew(storage: &Storage) -> bool {
    was_signed_in(storage) && failures(storage) <= MAX_RETRIES
}

/// Whether a run looks at Epic although that is recorded as signed out: a renewal through Google failed, and may work by now, or one was cut off.
pub fn is_tried_again(storage: &Storage, trigger: Trigger) -> bool {
    let is_claiming = matches!(trigger, Trigger::Scheduled | Trigger::ClaimNow);
    is_claiming && (1..=MAX_RETRIES).contains(&failures(storage))
}

/// Before upstream's background starts. A run that tries again does so in the page of the first game that waits, so that the game is claimed
/// in it: upstream opens that page itself, but only when its last such check is 12 hours old. With no game waiting the look does it.
pub fn have_upstream_check(storage: &mut Storage, trigger: Trigger) -> io::Result<()> {
    if may_renew(storage) && is_tried_again(storage, trigger) {
        storage.set(SIGN_IN_RECHECK_KEY, Value::Null)?;
    }
    Ok(())
}

/// Whether Epic is signed out while no page is about to find out. A run that was killed may have left it as "not known" (`is_still_signed_out`).
pub fn is_signed_out(storage: &Storage) -> bool {
    let recorded = storage.get(EPIC_LOGIN_KEY);
    *recorded == false || recorded.is_null() && has_failed(storage)
}

/// A renewal has failed or was cut off since Epic last knew the user. So only Epic's own word ends "signed out".
pub fn has_failed(storage: &Storage) -> bool {
    failures(storage) > 0
}

/// Whether Epic is or ever was signed in, so that there is something to renew.
pub fn was_signed_in(storage: &Storage) -> bool {
    // For a sign-in from before Lootnap kept the second key.
    let claims = storage.get("local:claimHistory").as_array();
    let has_claimed = claims.is_some_and(|claims| claims.iter().any(|claim| claim["platform"] == attempts::EPIC));
    // The tray no longer believes an old sign-in, but there was one.
    let was_seen = sign_ins::seen_at(storage, sign_ins::epic()).is_some();
    // The third may be from Fab's sign-in window, which leads through the same account.
    has_claimed || was_seen || wants_code(storage) || [EPIC_LOGIN_KEY, WAS_SIGNED_IN_KEY, WITH_GOOGLE_KEY].iter().any(|key| *storage.get(key) == true)
}

/// Whether Epic is to be recorded as signed out again after a run. Upstream forgets that right before it asks for the tab that
/// is to find out, which Lootnap may not have opened. `opened`: the pages it did. `is_certain`: a silent page changes nothing, since the run
/// was cut off or a renewal has failed before.
pub fn is_still_signed_out(was_signed_out: bool, recorded: &Value, opened: &[Url], is_certain: bool) -> bool {
    was_signed_out && recorded.is_null() && (is_certain || !opened.iter().any(|url| epic_product_key(url.as_str()).is_some()))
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
        storage.set(WITH_GOOGLE_KEY, json!(CODE)).unwrap();
        assert!(was_signed_in(&storage), "in Fab's window, with a code");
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

    fn empty() -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage
    }

    #[test]
    fn a_renewal_through_google_is_tried_again_three_times() {
        let mut storage = empty();
        storage.set(WITH_GOOGLE_KEY, json!(true)).unwrap();
        storage.set(EPIC_LOGIN_KEY, json!(false)).unwrap();
        assert!(may_renew(&storage) && !is_tried_again(&storage, Trigger::Scheduled), "signed out before Lootnap counted, or by the user");
        for count in 1..=4 {
            let end = if count == 2 { End::WindowGone } else { End::TimedOut };
            let tries = tries_after(failures(&storage), end, true);
            keep_tries(&mut storage, tries).unwrap();
            assert_eq!(storage.get(FAILED_KEY), count);
            for trigger in [Trigger::Scheduled, Trigger::ClaimNow] {
                assert_eq!(is_tried_again(&storage, trigger), count <= 3, "{count}");
            }
            assert!(!is_tried_again(&storage, Trigger::SignIns) && !is_tried_again(&storage, Trigger::DryRun));
            assert_eq!(may_renew(&storage), count <= 3, "{count}");
        }
        forget_failures(&mut storage).unwrap();
        assert!(may_renew(&storage) && storage.get(FAILED_KEY).is_null());
    }

    #[test]
    fn epic_never_sends_a_second_code_for_a_renewal() {
        let mut storage = empty();
        storage.set(WITH_GOOGLE_KEY, json!(true)).unwrap();
        storage.set(EPIC_LOGIN_KEY, json!(false)).unwrap();
        let mut end_with = |before: u64, end: End, popup: GooglePopup| {
            let reason = why_not(end, false, true, true, popup);
            keep_tries(&mut storage, tries_kept(before, end, true, Some(reason), true)).unwrap();
            (is_tried_again(&storage, Trigger::Scheduled), may_renew(&storage))
        };
        for before in 0..=3 {
            assert_eq!(end_with(before, End::TimedOut, GooglePopup::Closed), (false, false), "a page for the code that Lootnap does not know");
            assert_eq!(end_with(before, End::CodeWanted, GooglePopup::Closed), (false, false));
        }
        for (end, popup) in [
            (End::TimedOut, GooglePopup::Open),
            (End::TimedOut, GooglePopup::None),
            // Epic was only slow to say who is there.
            (End::TimedOut, GooglePopup::LedOn),
            (End::WindowGone, GooglePopup::Closed),
            (End::CutOff, GooglePopup::Closed),
        ] {
            assert_eq!(end_with(0, end, popup), (true, true), "{end:?} {popup:?}");
        }
        assert_eq!(tries_kept(2, End::TimedOut, true, Some("check_shown"), true), 3);
        let mut presses = 0;
        let mut count = 0;
        while count <= MAX_RETRIES && presses < 10 {
            count = tries_kept(count, End::CutOff, true, Some("cut_off"), true);
            presses += 1;
        }
        assert_eq!(presses, 4, "a click of the user's cuts it off again and again");
        let unpressed = |before| tries_kept(before, End::CutOff, true, Some("cut_off"), false);
        assert_eq!((unpressed(3), unpressed(0)), (3, 1), "nothing was pressed yet");
        assert_eq!((tries_kept(2, End::Renewed, true, None, true), tries_kept(1, End::TimedOut, false, Some("not_with_google"), false)), (0, 0));
    }

    #[test]
    fn a_code_is_remembered_of_google_only() {
        assert_eq!([Some("code_wanted"), Some("popup_closed")].map(|reason| news_of_google(true, reason)), [Some("code"), Some("stuck")]);
        assert_eq!(news_of_google(false, Some("code_wanted")), None, "a password is still the way in");
        for reason in [None, Some("cut_off"), Some("window_gone"), Some("check_shown"), Some("popup_left_open"), Some("store_silent"), Some("no_popup"), Some("no_button")] {
            assert_eq!(news_of_google(true, reason), None, "{reason:?}");
        }
        let wants = |value: Value| {
            let mut storage = empty();
            storage.set(WITH_GOOGLE_KEY, value).unwrap();
            wants_code(&storage)
        };
        assert!(wants(json!("code")) && wants(json!("stuck")) && !wants(json!(true)) && !wants(json!(false)) && !wants(Value::Null));
    }

    #[test]
    fn epics_page_for_a_code_is_known_by_its_path() {
        let is_code = |origin: &str, path: &str| {
            let page = json!({ "origin": origin, "path": path, "signed_in": null, "security_check": false, "captcha": false, "owned": 0 });
            is_code_page(&serde_json::from_value(page).unwrap())
        };
        assert!(is_code("https://www.epicgames.com", "/id/login/mfa"));
        assert!(!is_code("https://www.epicgames.com", "/id/login") && !is_code("https://store.epicgames.com", "/id/login/mfa"));
    }

    #[test]
    fn another_try_is_made_in_the_page_of_a_game_that_waits() {
        let is_check_due = |failed: u64, trigger: Trigger, was_signed_in: bool| {
            let mut storage = empty();
            storage.set(WITH_GOOGLE_KEY, json!(was_signed_in)).unwrap();
            storage.set(EPIC_LOGIN_KEY, json!(false)).unwrap();
            storage.set(FAILED_KEY, if failed == 0 { Value::Null } else { json!(failed) }).unwrap();
            storage.set(SIGN_IN_RECHECK_KEY, json!("2026-12-30T12:00:00.000Z")).unwrap();
            have_upstream_check(&mut storage, trigger).unwrap();
            storage.get(SIGN_IN_RECHECK_KEY).is_null()
        };
        for failed in 1..=3 {
            assert!(is_check_due(failed, Trigger::Scheduled, true) && is_check_due(failed, Trigger::ClaimNow, true), "{failed}");
        }
        assert!(!is_check_due(0, Trigger::Scheduled, true), "no renewal has failed");
        assert!(!is_check_due(4, Trigger::Scheduled, true), "too often: upstream's own check every 12 hours is left");
        assert!(!is_check_due(1, Trigger::SignIns, true) && !is_check_due(1, Trigger::DryRun, true), "it claims nothing");
        assert!(!is_check_due(1, Trigger::Scheduled, false), "there is nothing to renew");
    }

    #[test]
    fn a_failed_renewal_keeps_epic_signed_out_also_after_a_run_that_was_killed() {
        let signed_out = |recorded: Value, failed: Value| {
            let mut storage = empty();
            storage.set(EPIC_LOGIN_KEY, recorded).unwrap();
            storage.set(FAILED_KEY, failed).unwrap();
            is_signed_out(&storage)
        };
        assert!(signed_out(json!(false), Value::Null) && signed_out(json!(false), json!(1)));
        assert!(signed_out(Value::Null, json!(1)), "killed while a page was to find out");
        assert!(!signed_out(Value::Null, Value::Null) && !signed_out(json!(true), json!(1)));
    }

    #[test]
    fn a_renewal_that_did_not_get_to_its_end_is_tried_again() {
        for is_with_google in [true, false] {
            let mut storage = empty();
            storage.set(EPIC_LOGIN_KEY, json!(false)).unwrap();
            storage.set(WAS_SIGNED_IN_KEY, json!(true)).unwrap();
            // As it begins. Then the process is killed.
            keep_tries(&mut storage, tries_at_start(0)).unwrap();
            assert!(is_tried_again(&storage, Trigger::Scheduled) && may_renew(&storage), "killed");
            keep_tries(&mut storage, tries_after(0, End::CutOff, is_with_google)).unwrap();
            assert!(is_tried_again(&storage, Trigger::Scheduled), "stopped");
        }
        let killed = (0..4).fold(0, |tries, _| tries_at_start(tries));
        assert_eq!(killed, MAX_RETRIES + 1, "one that crashes Lootnap each time ends too");
        let clicked_away = (0..9).fold(0, |tries, _| tries_after(tries, End::CutOff, true));
        assert_eq!(clicked_away, 1, "but not for clicks of the user's that ended it");
        assert_eq!(tries_after(2, End::CutOff, true), 2);
    }

    #[test]
    fn only_a_failure_of_googles_way_counts() {
        assert_eq!(tries_after(0, End::TimedOut, false), 0);
        assert_eq!(tries_after(1, End::TimedOut, false), 0, "it was cut off before, and has now had its try");
        assert_eq!(tries_after(2, End::Renewed, true), 0);
        assert_eq!((tries_after(0, End::TimedOut, true), tries_after(2, End::WindowGone, true)), (1, 3));
        let mut storage = empty();
        keep_tries(&mut storage, 2).unwrap();
        assert_eq!(storage.get(FAILED_KEY), 2);
        keep_tries(&mut storage, 0).unwrap();
        assert_eq!(storage.get(FAILED_KEY), &Value::Null);
    }

    #[test]
    fn the_log_says_why_a_renewal_failed() {
        use GooglePopup::{Closed, LedOn, None, Open};
        // The end, a check, Google is the way in, pressed, its popup.
        for (end, is_check, is_google, is_pressed, popup, why) in [
            (End::TimedOut, false, false, false, None, "not_with_google"),
            (End::TimedOut, true, false, false, None, "check_shown"),
            (End::TimedOut, false, true, false, None, "no_button"),
            (End::TimedOut, true, true, false, None, "check_shown"),
            (End::TimedOut, false, true, true, None, "no_popup"),
            (End::TimedOut, false, true, true, Open, "popup_left_open"),
            (End::TimedOut, false, true, false, Open, "popup_left_open"),
            (End::TimedOut, false, true, true, Closed, "popup_closed"),
            (End::TimedOut, true, true, true, Closed, "check_shown"),
            (End::TimedOut, false, true, true, LedOn, "store_silent"),
            (End::TimedOut, true, true, true, LedOn, "check_shown"),
            (End::CodeWanted, false, true, true, Closed, "code_wanted"),
            (End::CodeWanted, true, true, true, Open, "code_wanted"),
            (End::CodeWanted, false, false, false, None, "code_wanted"),
            (End::WindowGone, true, true, true, Open, "window_gone"),
            (End::WindowGone, false, false, false, None, "window_gone"),
            (End::CutOff, true, true, true, Open, "cut_off"),
            (End::CutOff, false, false, false, None, "cut_off"),
        ] {
            assert_eq!(why_not(end, is_check, is_google, is_pressed, popup), why, "{end:?} {is_check} {is_google} {is_pressed} {popup:?}");
        }
    }

    #[test]
    fn the_renewal_has_worked_once_epics_store_shows_the_user_as_signed_in() {
        let shows = |origin: &str, signed_in: Option<bool>| {
            let page = json!({ "origin": origin, "path": "(other)", "signed_in": signed_in, "security_check": false, "captcha": false, "owned": 0 });
            shows_signed_in(&serde_json::from_value(page).unwrap())
        };
        assert!(shows("https://store.epicgames.com", Some(true)));
        assert!(!shows("https://store.epicgames.com", Some(false)) && !shows("https://store.epicgames.com", None));
        for other in ["https://www.epicgames.com", "http://store.epicgames.com", "https://store.epicgames.com.example", "null"] {
            assert!(!shows(other, Some(true)), "{other}");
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
        let service = |address: &str| sign_in_service(&Url::parse(address).unwrap()).map(String::from);
        assert_eq!(service("https://www.epicgames.com/id/login/steam/forward?x=y").as_deref(), Some("steam"));
        for other in ["https://www.epicgames.com/id/login", "https://www.epicgames.com/id/login//x", "https://www.epicgames.com/help/google/x", "https://store.epicgames.com/id/login/google/x"] {
            assert_eq!(service(other), None, "{other}");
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
        assert!(is_still_signed_out(true, &Value::Null, &opened(&["https://www.gog.com/"]), false), "nobody asked Epic");
        assert!(!is_still_signed_out(true, &Value::Null, &opened(&["https://store.epicgames.com/p/a"]), false), "its page may say so later");
        assert!(is_still_signed_out(true, &Value::Null, &opened(&["https://store.epicgames.com/p/a"]), true), "cut off before it could");
        assert!(!is_still_signed_out(false, &Value::Null, &opened(&["https://store.epicgames.com/p/a"]), true));
        assert!(!is_still_signed_out(true, &json!(true), &[], true), "signed in meanwhile");
        assert!(!is_still_signed_out(false, &Value::Null, &[], false), "not known before either");
    }
}
