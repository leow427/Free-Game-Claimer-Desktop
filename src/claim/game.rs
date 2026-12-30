//! One game's claim in a tab, as upstream's content script there reports it: plain values in, and what they mean for the
//! log, the summary and the host (src/claim.rs) out.

use serde_json::{Value, json};
use tauri::Url;

use super::fab::FAB;
use super::link::{self, LINK_DETAIL_KEY};
use super::renewal::is_sign_in_page;
use super::{codes, listed};
use crate::attempts::{self, Event, Mode, Outcome};
use crate::storage::Storage;
use crate::upstream::{DRY_RUN_STOP, UPSTREAM, epic_product_key, scripts_on};

const STEAM: &str = "Steam";
const PRIME: &str = "Prime Gaming";
/// Upstream's name for Epic in what it says of Prime Gaming's offers (EXTERNAL_PLATFORM_STORE_NAMES).
const EPIC_AT_AMAZON: &str = "Epic Games Store";
/// When upstream last tried the games of these stores, by their links.
pub const OTHER_ATTEMPTS_KEYS: [(&str, &str); 2] = [("IndieGala", "local:indieGalaClaimAttempts"), (PRIME, link::ATTEMPTS_KEY)];
/// GOG has one giveaway at a time, so this holds one try.
const GOG_ATTEMPT_KEY: &str = "local:gogClaimAttempt";
pub const CLAIMED: &str = "claimed";
pub const SIGNED_OUT: &str = "signed out";
pub const NOT_REACHED: &str = "not tried, its page did not load or answer";
pub const OWNED: &str = "already owned";
const CRASHED: &str = "its page crashed";
const NOT_LINKED: &str = "needs your Epic account linked at Amazon";
const NOT_FREE: &str = "the checkout showed a price, so nothing was ordered";
const UNFINISHED: &str = "the checkout did not finish in time";
const CODE_WAITS: &str = "claimed at Amazon, its code waits for you";

/// A claim tab's attempt, for the log and the run's summary.
#[derive(Debug, Default)]
pub struct Claim {
    pub store: String,
    pub title: String,
    /// Epic's product, "p/<slug>".
    pub key: Option<String>,
    pub ends_at: Option<u64>,
    pub path: String,
    /// The page took upstream's message to claim.
    pub is_told: bool,
    /// The check on its page is one only the user can pass.
    pub needs_user: bool,
    /// That check never passes by itself.
    pub has_gate: bool,
    /// Its tab was opened then. Upstream counts from there when the game may be tried again.
    pub opened_at: u64,
    started_at: Option<String>,
    captcha: bool,
    captcha_passed: bool,
    is_confirmed: bool,
    is_owned: bool,
    /// Its store sent the user to Epic to link the account there.
    needs_link: bool,
    /// What its window asks the user for, once it does.
    pub asks_for: &'static str,
    has_crashed: bool,
    /// Its page went elsewhere in the middle of its checkout. Upstream says so, but closes the tab only on Epic's sign-in page.
    pub has_left: bool,
    /// The code that Amazon's page put on the user's list and hands on to the store that redeems it.
    sent_code: Option<String>,
    report: Option<&'static str>,
}

/// What a content script reports of its claim.
#[derive(Debug, PartialEq)]
pub struct Report {
    action: String,
    /// Upstream's own words only, in these three: anything else in the message's fields is the page's.
    problem: Option<String>,
    detail_key: Option<String>,
    steps: Vec<String>,
    /// IndieGala's, or how Fab's checkout ended. Only compared, since it may be the page's.
    outcome: Option<String>,
    /// A code of Prime Gaming's that went on the user's list, or "" if its page showed none. Not Legacy Games', whose script puts
    /// it there before it sends its form. Only compared.
    kept_code: Option<String>,
    /// The same, if it is there for the page that redeems it.
    sent_code: Option<String>,
}

/// What a report asks of the host.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// Epic's checkout is open.
    StartAttempt,
    /// Settled, so a quiet run no longer waits for the user over it.
    Settle,
    /// The store shows `what`, which needs the user unless it may pass by itself.
    AskUser { what: &'static str, may_pass_by_itself: bool },
}

impl Report {
    pub fn read(message: &Value) -> Report {
        let known = |list: &[String], value: &Value| list.iter().find(|known| value == known.as_str()).cloned();
        let data = &message["data"];
        Report {
            action: message["action"].as_str().unwrap_or_default().into(),
            problem: known(&UPSTREAM.health_problems, &data["problem"]),
            detail_key: known(&UPSTREAM.health_detail_keys, &data["detailKey"]),
            steps: checkout_steps(data["note"].as_str().unwrap_or_default()),
            outcome: data["outcome"].as_str().or(data["kind"].as_str()).map(String::from),
            kept_code: (message["action"] == "pendingRedemption" && data["add"]["platform"] != "Legacy")
                .then(|| data["add"]["code"].as_str().map(String::from))
                .flatten(),
            sent_code: codes::handed_on(&data["add"]),
        }
    }

    /// Said every few seconds while a page waits. The log has what began the wait and what ended it.
    pub fn is_repeated(&self) -> bool {
        ["epicGateWaiting", "epicCheckoutTurn"].contains(&self.action.as_str())
    }

    /// The log's line for it. `claim`: the one of its tab, if that is a claim tab.
    pub fn event(&self, host: &str, claim: Option<&Claim>) -> Event {
        Event::Report {
            store: scripts_on(host).next().map_or(String::new(), |script| script.platform.clone()),
            product: claim.map(|claim| claim.path.clone()),
            action: self.action.clone(),
            problem: self.problem.clone(),
            detail_key: self.detail_key.clone(),
            steps: self.steps.clone(),
        }
    }
}

impl Claim {
    /// `url`: the address its tab was opened with.
    pub fn new(storage: &Storage, url: &Url) -> Claim {
        let host = url.host_str().unwrap_or_default();
        let store = scripts_on(host).next().map_or(host.to_string(), |script| script.platform.clone());
        let key = epic_product_key(url.as_str());
        let path = key.clone().unwrap_or_else(|| format!("{host}{}", url.path()));
        let game = listed::find_game(storage, url);
        let title = game.and_then(|game| game["title"].as_str()).unwrap_or(&path).to_string();
        let ends_at = game.and_then(listed::end_of);
        Claim { store, title, key, ends_at, path, opened_at: attempts::now_ms(), ..Claim::default() }
    }

    pub fn is_epics(&self) -> bool {
        self.store == attempts::EPIC
    }

    /// Fab's checkout is Epic's.
    pub fn is_in_epics_checkout(&self) -> bool {
        self.is_epics() || self.store == FAB
    }

    /// Its script has nothing left to do, but leaves the page open for a user who sees it. Lootnap leads to the link elsewhere.
    pub fn is_over(&self) -> bool {
        [CODE_WAITS, NOT_LINKED].iter().any(|end| self.report == Some(end))
    }

    /// Whether `url`, which its tab goes to, is its product page once more, and the page that was told to claim had neither
    /// started nor said a word: the new one knows nothing of it. Told twice does no harm, upstream's script takes only the first.
    pub fn is_order_lost(&self, url: &Url) -> bool {
        let is_silent = self.started_at.is_none() && self.report.is_none() && !self.has_game();
        self.is_told && is_silent && self.key.is_some() && self.key == epic_product_key(url.as_str())
    }

    /// Whether `url`, which its tab is at now, is Epic's sign-in page, and "Get" led there: Epic no longer takes the session.
    pub fn has_gone_to_sign_in(&self, url: &Url) -> bool {
        let is_silent = self.report.is_none() && !self.has_game();
        self.is_epics() && self.started_at.is_some() && is_silent && is_sign_in_page(url)
    }

    /// Claimed, now or earlier.
    pub fn has_game(&self) -> bool {
        self.is_confirmed || self.is_owned
    }

    /// The log's line for the start of the attempt, which happens once.
    pub fn start(&mut self, dry_run: bool, now: u64) -> Option<Event> {
        if self.started_at.is_some() {
            return None;
        }
        self.started_at = Some(attempts::format_utc(now));
        Some(Event::CheckoutStarted { mode: Mode::Auto, dry_run, store: self.store.clone(), path: self.path.clone() })
    }

    pub fn follow(&mut self, report: &Report) -> Option<Next> {
        // The check passed, and the page behind it settled the claim.
        if report.action.starts_with("epicClaim") {
            self.needs_user = false;
        }
        match report.action.as_str() {
            "epicCheckoutStarted" | "fabCheckoutStarted" => {
                self.needs_user = false;
                return Some(Next::StartAttempt);
            }
            // Past the gate, and only its turn to come.
            "epicCheckoutTurn" => self.needs_user = false,
            // Upstream clicks nothing under a captcha.
            "epicOrderPlaced" => {
                self.needs_user = false;
                self.captcha_passed = self.captcha;
            }
            "fabCheckoutCaptcha" => {
                self.captcha = true;
                self.captcha_passed = false;
                return self.ask("captcha", None);
            }
            "fabCheckoutEnd" => {
                self.needs_user = false;
                self.report = Some(match report.outcome.as_deref() {
                    Some("ordered") => "ordered, but not in the library yet",
                    Some("notFree") => NOT_FREE,
                    Some("captcha") => report_text("captcha", None, false),
                    Some("changed") => report_text("changed", None, false),
                    _ => UNFINISHED,
                });
            }
            "claimConfirmed" => {
                self.is_confirmed = true;
                self.captcha_passed |= self.captcha;
            }
            "epicClaimed" => self.is_owned = true,
            "epicClaimUnavailable" => {
                self.report = Some("not available in this region");
                return Some(Next::Settle);
            }
            "epicClaimSignedOut" | "wheelSignedOut" => self.report = Some(SIGNED_OUT),
            "epicClaimPageLeft" => {
                self.has_left = true;
                self.needs_user = self.captcha && !self.captcha_passed;
                self.report = Some(UNFINISHED);
            }
            "epicClaimNoProductPage" => self.report = Some("Epic showed no product page"),
            "epicClaimPageError" => self.report = Some("Epic showed its content-unavailable page"),
            "epicClaimNotFree" => {
                self.report = Some(NOT_FREE);
                return Some(Next::Settle);
            }
            "epicClaimPriced" => {
                self.report = Some("Epic sells it");
                return Some(Next::Settle);
            }
            "steamClaimNoFreeOffer" => self.report = Some("Steam shows no free offer"),
            "indieGalaClaimResult" => match report.outcome.as_deref() {
                Some("claimed" | "already-claimed") => self.is_owned = true,
                Some("signed-out" | "unauthorized") => self.report = Some(SIGNED_OUT),
                _ => self.report = Some("IndieGala did not add it"),
            },
            "pendingRedemption" if self.sent_code.is_none() && report.sent_code.is_some() => self.sent_code = report.sent_code.clone(),
            "pendingRedemption" if self.is_last_word(report) => self.report = Some(CODE_WAITS),
            "reportHealth" => return self.follow_problem(report),
            _ => {}
        }
        None
    }

    fn is_last_word(&self, report: &Report) -> bool {
        report.kept_code.is_some() && (self.sent_code.is_none() || self.sent_code == report.kept_code)
    }

    fn follow_problem(&mut self, report: &Report) -> Option<Next> {
        let problem = report.problem.as_deref()?;
        let detail_key = report.detail_key.as_deref();
        if problem == "captcha" {
            self.captcha = true;
            self.captcha_passed = false;
        }
        // A captcha that is gone may have expired; only what comes after it says that it was passed.
        let is_free_order = report.steps.iter().any(|step| step.starts_with(DRY_RUN_STOP));
        self.captcha_passed |= self.captcha && is_free_order;
        self.report = Some(report_text(problem, detail_key, is_free_order));
        let shows_check = problem == "captcha" || problem == "action" && detail_key != Some(LINK_DETAIL_KEY);
        // A captcha takes from upstream's two minutes for the checkout, and may leave too little of them.
        let ran_out = self.captcha && !self.captcha_passed && ["unfinished", "changed"].contains(&problem);
        self.needs_user = ran_out;
        shows_check.then(|| self.ask(problem, detail_key))?
    }

    fn ask(&mut self, problem: &str, detail_key: Option<&str>) -> Option<Next> {
        self.needs_user = true;
        self.asks_for = if problem == "captcha" { "a captcha" } else { "a check" };
        let may_pass_by_itself = may_pass_by_itself(problem, detail_key);
        self.has_gate = !may_pass_by_itself;
        Some(Next::AskUser { what: self.asks_for, may_pass_by_itself })
    }

    /// What upstream's records say of it once the run is over.
    pub fn settle(&mut self, result: &'static str) {
        self.is_confirmed = result == CLAIMED;
        self.is_owned = result == OWNED;
        self.captcha_passed |= self.is_confirmed && self.captcha;
    }

    /// The run ended while Epic's sign-in was being renewed for it. The next run tries it again.
    pub fn cut_off(&mut self) {
        self.is_told = false;
    }

    /// The process of its page crashed. Gives the log's line.
    pub fn crash(&mut self) -> Event {
        self.has_crashed = true;
        // Tried again in the next run (`was_not_tried`), so it does not wait for the user too.
        self.needs_user &= self.started_at.is_some();
        Event::PageCrashed { store: self.store.clone(), path: self.path.clone() }
    }

    /// The page asked for a popup at `url`. Gives the log's line, once, if that means that the Epic account is not linked.
    pub fn meet_popup(&mut self, url: &Url) -> Option<Event> {
        let is_new = self.store == PRIME && !self.needs_link && link::is_epics(url);
        self.needs_link |= is_new;
        is_new.then(|| Event::LinkNeeded { store: self.store.clone() })
    }

    /// A page's `message` as upstream's background is to hear it. Its script tells a missing link by the page that Amazon leads to, but that
    /// one comes as a popup, which Lootnap refuses: the script then only sees that the claim did not finish.
    pub fn with_missing_link(&self, mut message: Value) -> Value {
        let data = &message["data"];
        if self.needs_link && message["action"] == "reportHealth" && data["platform"] == PRIME && data["problem"] == "unfinished" {
            for (field, word) in [("problem", "action"), ("detailKey", LINK_DETAIL_KEY), ("note", EPIC_AT_AMAZON)] {
                message["data"][field] = json!(word);
            }
        }
        message
    }

    /// How it ended. `is_signed_out`: what storage says of its store.
    pub fn result(&self, is_signed_out: bool) -> &'static str {
        if self.is_confirmed {
            CLAIMED
        } else if self.is_owned {
            OWNED
        } else if self.has_crashed {
            CRASHED
        } else if self.needs_link {
            NOT_LINKED
        } else if self.has_left && is_signed_out {
            SIGNED_OUT
        } else if let Some(report) = self.report {
            report
        } else if self.sent_code.is_some() {
            CODE_WAITS
        } else if !self.is_told {
            NOT_REACHED
        } else if is_signed_out {
            SIGNED_OUT
        } else {
            "its page ended without a report"
        }
    }

    /// Whether it is left for the user, now that it ended with `result`. Signed out, the store is what needs them.
    pub fn waits_for_user(&self, result: &str) -> bool {
        self.needs_user && !self.has_game() && result != SIGNED_OUT
    }

    /// The log's line for the end of the attempt, if there was one.
    pub fn end(&self, result: &str, dry_run: bool) -> Option<Event> {
        Some(Event::AttemptEnded {
            mode: Mode::Auto,
            dry_run,
            store: self.store.clone(),
            checkout_at: self.started_at.clone()?,
            captcha: self.captcha,
            captcha_passed: self.captcha_passed,
            outcome: if self.has_game() { Outcome::Claimed } else { Outcome::NotClaimed },
            claimed_by: None,
            report: (!self.has_game()).then(|| result.to_string()),
        })
    }

    /// Its page never took upstream's message, or crashed before the attempt began. From then on the order may be out: a
    /// Steam page may ask for the license any time after the message, an Epic one goes on by itself from its checkout.
    /// A second try then waits out upstream's day.
    fn was_not_tried(&self, result: &str) -> bool {
        result == NOT_REACHED || result == CRASHED && self.started_at.is_none()
    }

    /// What is left of upstream's `attempts` at Steam's games when this one was not really tried.
    ///
    /// Upstream noted the attempts at all the run's games before it opened the first, and would wait a day to try them
    /// again. Signed out, it opens no more of them, so all are forgotten, as it does itself for IndieGala. No loop:
    /// runs are at least 15 minutes apart, and a scheduled one opens no Steam tab while the store is signed out.
    pub fn steam_attempts_left(&self, result: &str, opened_url: &Url, attempts: &Value) -> Option<Value> {
        if self.store != STEAM || !(result == SIGNED_OUT || self.was_not_tried(result)) {
            return None;
        }
        let is_untried = |link: &str| result == SIGNED_OUT || Url::parse(link).is_ok_and(|link| link == *opened_url);
        Some(listed::without_attempts(attempts, is_untried))
    }

    /// The same for Epic's games. Upstream notes each just before it opens it, and forgets one that found the store
    /// signed out itself.
    pub fn epic_attempts_left(&self, result: &str, attempts: &Value) -> Option<Value> {
        let key = self.key.as_deref().filter(|_| self.was_not_tried(result))?;
        Some(listed::without_epic_attempt(attempts, key))
    }

    /// The same for the other three stores: the key and what it is to hold.
    pub fn other_attempts_left(&self, result: &str, opened_url: &Url, storage: &Storage) -> Option<(&'static str, Value)> {
        if !self.was_not_tried(result) {
            return None;
        }
        if self.store == "GOG" {
            return Some((GOG_ATTEMPT_KEY, Value::Null));
        }
        let (_, key) = OTHER_ATTEMPTS_KEYS.into_iter().find(|(store, _)| self.store == *store)?;
        let is_untried = |link: &str| Url::parse(link).is_ok_and(|link| link == *opened_url);
        Some((key, listed::without_attempts(storage.get(key), is_untried)))
    }

    /// What `link::LINK_PAGE_KEY` is to hold from now on, if this claim tells: its page, or nothing once an offer for
    /// Epic was claimed.
    pub fn link_page(&self, result: &str) -> Option<Value> {
        if result == NOT_LINKED {
            return Some(json!(format!("https://{}", self.path)));
        }
        let is_for_epic = self.store == PRIME && link::is_for_epic(&self.path);
        (is_for_epic && self.has_game()).then_some(Value::Null)
    }
}

const PAGE_LEFT: &str = "page left";

/// The steps in a checkout's note ("Get 0s > captcha 4s; 6s in all; ..."), only those on this list.
fn checkout_steps(note: &str) -> Vec<String> {
    const KNOWN: [&str; 11] = [
        "Get",
        "Buy",
        "captcha",
        "captcha passed",
        "Device not supported",
        "brought forward",
        "not brought forward",
        "not clicked",
        "paid total",
        PAGE_LEFT,
        DRY_RUN_STOP,
    ];
    // Fab's begins with the licence.
    let steps = note.split("; ").find(|part| ["Get ", "Buy "].iter().any(|first| part.starts_with(first))).unwrap_or(note);
    steps
        .split("; ")
        .next()
        .unwrap_or_default()
        .split(" > ")
        .filter_map(|part| {
            let (step, time) = part.split(" ×").next()?.rsplit_once(' ')?;
            let seconds: u32 = time.strip_suffix('s')?.parse().ok()?;
            KNOWN.contains(&step).then(|| format!("{step} {seconds}s"))
        })
        .collect()
}

/// A captcha or Cloudflare's check (docs/plan.md). Epic's gate, an age or a PIN, is only the user's to pass.
fn may_pass_by_itself(problem: &str, detail_key: Option<&str>) -> bool {
    matches!((problem, detail_key), ("captcha", _) | ("action", Some("healthEpicSecurityCheck")))
}

pub fn report_text(problem: &str, detail_key: Option<&str>, is_free_order: bool) -> &'static str {
    match (problem, detail_key) {
        ("captcha", _) => "a captcha needs you",
        ("action", Some(LINK_DETAIL_KEY)) => NOT_LINKED,
        ("action", Some("healthFabTerms")) => "Fab's licence agreement waits for you on fab.com",
        ("action", _) => "the store's age gate or security check needs you",
        ("unfinished", _) => UNFINISHED,
        ("notFree", _) => NOT_FREE,
        ("network", _) => "the store did not answer",
        ("changed", Some("healthEpicOrderUnchecked")) if is_free_order => "reached the free order, not ordered",
        ("changed", Some("healthEpicOrderUnchecked")) => "stopped in the checkout: no free order to click",
        ("changed", Some("healthEpicGetButtonMissing")) => "no Get button on the page",
        _ => "upstream's script did not recognise the page",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn claim(address: &str) -> Claim {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-game-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        let mut claim = Claim::new(&storage, &Url::parse(address).unwrap());
        claim.is_told = true;
        claim
    }

    fn epic() -> Claim {
        claim("https://store.epicgames.com/en-US/p/a")
    }

    fn report(action: &str, data: Value) -> Report {
        Report::read(&json!({ "target": "background", "action": action, "data": data }))
    }

    fn health(problem: &str, detail_key: &str, note: &str) -> Report {
        report("reportHealth", json!({ "platform": "Epic Games", "problem": problem, "detailKey": detail_key, "note": note }))
    }

    #[test]
    fn a_claim_ends_as_its_last_report_says() {
        let result = |reports: &[Report]| {
            let mut claim = epic();
            for report in reports {
                claim.follow(report);
            }
            claim.result(false)
        };
        let plain = |action: &str| report(action, Value::Null);
        assert_eq!(result(&[plain("epicCheckoutStarted"), plain("claimConfirmed")]), CLAIMED);
        assert_eq!(result(&[plain("epicClaimed")]), "already owned");
        assert_eq!(result(&[plain("epicClaimSignedOut")]), SIGNED_OUT);
        assert_eq!(result(&[plain("epicClaimNotFree")]), "the checkout showed a price, so nothing was ordered");
        assert_eq!(result(&[health("network", "", ""), plain("closeTab")]), "the store did not answer");
        assert_eq!(result(&[health("network", "", ""), health("unfinished", "", "")]), "the checkout did not finish in time");
        assert_eq!(result(&[health("captcha", "", ""), plain("claimConfirmed")]), CLAIMED, "over any problem before it");
        let outcome = |outcome: &str| result(&[report("indieGalaClaimResult", json!({ "outcome": outcome }))]);
        assert_eq!(outcome("already-claimed"), "already owned");
        assert_eq!(outcome("unauthorized"), SIGNED_OUT);
        assert_eq!(outcome("something new"), "IndieGala did not add it");
    }

    #[test]
    fn a_claim_without_a_report_says_how_far_it_came() {
        let mut claim = epic();
        assert_eq!(claim.result(false), "its page ended without a report");
        assert_eq!(claim.result(true), SIGNED_OUT);
        claim.is_told = false;
        assert_eq!(claim.result(true), NOT_REACHED, "it was never asked, so the sign-in says nothing");
    }

    #[test]
    fn a_check_in_a_claims_way_asks_for_the_user_until_the_claim_goes_on() {
        let mut claim = epic();
        let captcha = Next::AskUser { what: "a captcha", may_pass_by_itself: true };
        assert_eq!(claim.follow(&health("captcha", "", "")), Some(captcha));
        assert!(claim.needs_user);
        assert_eq!(claim.follow(&report("epicClaimUnavailable", Value::Null)), Some(Next::Settle));
        assert!(!claim.needs_user);
        let gate = Next::AskUser { what: "a check", may_pass_by_itself: false };
        assert_eq!(claim.follow(&health("action", "healthEpicGate", "")), Some(gate));
        assert_eq!(claim.follow(&health("network", "", "")), None);
        assert!(!claim.needs_user, "the last problem is no check");
        assert_eq!(claim.follow(&health("a page's own word", "", "")), None);
        assert_eq!(claim.result(false), "the store did not answer", "a problem upstream does not have changes nothing");
    }

    #[test]
    fn a_captcha_counts_as_passed_only_by_what_comes_after_it() {
        let is_passed = |reports: &[Report]| {
            let mut claim = epic();
            claim.start(false, 0);
            for report in reports {
                claim.follow(report);
            }
            match claim.end("", false) {
                Some(Event::AttemptEnded { captcha, captcha_passed, .. }) => (captcha, captcha_passed),
                other => panic!("{other:?}"),
            }
        };
        let captcha = || health("captcha", "", "");
        let free_order = health("changed", "healthEpicOrderUnchecked", "captcha 4s > captured, not ordered 7s; 7s in all");
        let confirmed = || report("claimConfirmed", Value::Null);
        assert_eq!(is_passed(&[confirmed()]), (false, false));
        assert_eq!(is_passed(&[captcha()]), (true, false));
        assert_eq!(is_passed(&[captcha(), health("unfinished", "", "")]), (true, false));
        assert_eq!(is_passed(&[captcha(), confirmed()]), (true, true));
        assert_eq!(is_passed(&[captcha(), free_order]), (true, true), "a dry run's end");
    }

    #[test]
    fn an_attempt_is_logged_from_its_one_start_to_its_end() {
        let mut claim = epic();
        assert_eq!(claim.end("x", false), None, "no checkout, no attempt");
        let started = Event::CheckoutStarted { mode: Mode::Auto, dry_run: true, store: attempts::EPIC.into(), path: "p/a".into() };
        assert_eq!(claim.start(true, 0), Some(started));
        assert_eq!(claim.start(true, 5000), None);
        let ended = |outcome, report: Option<&str>| {
            Some(Event::AttemptEnded {
                mode: Mode::Auto,
                dry_run: true,
                store: attempts::EPIC.into(),
                checkout_at: attempts::format_utc(0),
                captcha: false,
                captcha_passed: false,
                outcome,
                claimed_by: None,
                report: report.map(String::from),
            })
        };
        assert_eq!(claim.end("why", true), ended(Outcome::NotClaimed, Some("why")));
        claim.follow(&report("epicClaimed", Value::Null));
        assert_eq!(claim.end("already owned", true), ended(Outcome::Claimed, None));
    }

    #[test]
    fn the_log_gets_only_upstreams_words() {
        let event = health("a name", "another", "Hello Leo 5s > captcha 4s").event("store.epicgames.com", Some(&epic()));
        let expected = Event::Report {
            store: attempts::EPIC.into(),
            product: Some("p/a".into()),
            action: "reportHealth".into(),
            problem: None,
            detail_key: None,
            steps: vec!["captcha 4s".into()],
        };
        assert_eq!(event, expected);
    }

    #[test]
    fn steam_games_that_were_not_tried_are_tried_again() {
        let [a, b] = ["https://store.steampowered.com/app/1/A/", "https://store.steampowered.com/app/2/B/"];
        let attempts = json!({ a: "2026-12-22T00:00:00.000Z", b: "2026-12-22T00:01:00.000Z" });
        let left = |claim: &Claim, result| claim.steam_attempts_left(result, &Url::parse(a).unwrap(), &attempts);
        let steam = claim(a);
        assert_eq!(left(&steam, NOT_REACHED), Some(json!({ b: "2026-12-22T00:01:00.000Z" })), "only the one whose page did not come");
        assert_eq!(left(&steam, SIGNED_OUT), Some(json!({})), "upstream opens no more of them");
        assert_eq!(left(&steam, CLAIMED), None);
        assert_eq!(left(&epic(), NOT_REACHED), None);
    }

    #[test]
    fn an_epic_game_whose_page_did_not_come_is_tried_again() {
        // Noted as in Epic's list, opened with upstream's language added.
        let opened = || claim("https://store.epicgames.com/p/a?lang=en-US");
        let [a, b] = ["https://store.epicgames.com/p/a", "https://store.epicgames.com/p/b"];
        let attempts = json!({ a: "2026-12-22T00:00:00.000Z", b: "2026-12-22T00:01:00.000Z" });
        let left = |claim: &Claim, result| claim.epic_attempts_left(result, &attempts);
        assert_eq!(left(&opened(), NOT_REACHED), Some(json!({ b: "2026-12-22T00:01:00.000Z" })));
        for tried in [CLAIMED, SIGNED_OUT, "a captcha needs you", "its page ended without a report"] {
            assert_eq!(left(&opened(), tried), None, "{tried}: upstream's note stays as upstream left it");
        }
        assert_eq!(left(&claim("https://store.steampowered.com/app/1/A/"), NOT_REACHED), None);
    }

    #[test]
    fn a_claim_whose_renewal_was_cut_off_is_not_said_to_be_signed_out_and_is_tried_again() {
        let mut claim = epic();
        claim.start(false, 0);
        claim.cut_off();
        assert_eq!(claim.result(false), NOT_REACHED);
        assert_eq!(claim.epic_attempts_left(NOT_REACHED, &json!({ "https://store.epicgames.com/p/a": "2026-12-22T00:00:00.000Z" })), Some(json!({})));
    }

    const EPIC_OFFER: &str = "https://luna.amazon.com/claims/a-epic/dp/1?ref=x";

    #[test]
    fn a_popup_on_epics_site_says_that_the_account_is_not_linked() {
        let epics = Url::parse("https://www.epicgames.com/id/authorize?state=secret").unwrap();
        let mut offer = claim(EPIC_OFFER);
        assert_eq!(offer.meet_popup(&Url::parse("https://www.amazon.com/").unwrap()), None);
        assert_eq!(offer.result(false), "its page ended without a report");
        assert_eq!(offer.meet_popup(&epics), Some(Event::LinkNeeded { store: PRIME.into() }));
        assert_eq!(offer.meet_popup(&epics), None, "logged once");
        assert_eq!(offer.result(true), NOT_LINKED);
        offer.follow(&report("claimConfirmed", Value::Null));
        assert_eq!(offer.result(false), CLAIMED);
        let mut other = epic();
        assert_eq!(other.meet_popup(&epics), None, "Epic's own popups mean something else");
        assert_eq!(other.result(false), "its page ended without a report");
    }

    #[test]
    fn a_crash_ends_a_claim_that_was_not_confirmed() {
        let mut offer = epic();
        offer.follow(&health("captcha", "", ""));
        assert_eq!(offer.crash(), Event::PageCrashed { store: attempts::EPIC.into(), path: "p/a".into() });
        assert_eq!(offer.result(false), CRASHED);
        offer.is_told = false;
        assert_eq!(offer.result(true), CRASHED, "not one that never loaded");
        offer.follow(&report("claimConfirmed", Value::Null));
        assert_eq!(offer.result(false), CLAIMED);
    }

    #[test]
    fn a_game_whose_page_crashed_is_tried_again_unless_its_order_may_be_out() {
        let [epics, steams] = ["https://store.epicgames.com/p/a", "https://store.steampowered.com/app/1/A/"];
        let is_given_back = |address: &str, has_started: bool| {
            let mut claim = claim(address);
            if has_started {
                claim.start(false, 0);
            }
            claim.crash();
            let attempts = json!({ address: "2026-12-22T00:00:00.000Z" });
            let steam = claim.steam_attempts_left(claim.result(false), &Url::parse(address).unwrap(), &attempts);
            steam.or(claim.epic_attempts_left(claim.result(false), &attempts)) == Some(json!({}))
        };
        for address in [epics, steams] {
            assert!(is_given_back(address, false), "{address}");
            assert!(!is_given_back(address, true), "{address}: upstream finds out at its own pace");
        }
    }

    #[test]
    fn the_page_to_link_at_is_kept_until_an_offer_for_epic_is_claimed() {
        assert_eq!(claim(EPIC_OFFER).link_page(NOT_LINKED), Some(json!("https://luna.amazon.com/claims/a-epic/dp/1")), "no query");
        assert_eq!(claim(EPIC_OFFER).link_page(SIGNED_OUT), None);
        let claimed = |address: &str| {
            let mut claim = claim(address);
            claim.follow(&report("claimConfirmed", Value::Null));
            claim.link_page(CLAIMED)
        };
        assert_eq!(claimed(EPIC_OFFER), Some(Value::Null));
        assert_eq!(claimed("https://luna.amazon.com/claims/b-aga/dp/2"), None, "for Amazon Games, which needs no link");
        assert_eq!(claimed("https://store.epicgames.com/p/a"), None);
    }

    #[test]
    fn a_quiet_run_waits_only_for_a_check_that_may_pass_by_itself() {
        assert!(may_pass_by_itself("captcha", None));
        assert!(may_pass_by_itself("action", Some("healthEpicSecurityCheck")));
        assert!(!may_pass_by_itself("action", Some("healthEpicGate")));
        assert!(!may_pass_by_itself("action", None));
        // The names are upstream's, and an unknown one is dropped before it gets here.
        assert!(UPSTREAM.health_detail_keys.iter().any(|key| key == "healthEpicSecurityCheck"));
    }

    #[test]
    fn a_dry_run_that_found_no_free_order_says_so() {
        let text = |is_free_order| report_text("changed", Some("healthEpicOrderUnchecked"), is_free_order);
        assert_eq!(text(true), "reached the free order, not ordered");
        assert_eq!(text(false), "stopped in the checkout: no free order to click");
    }

    #[test]
    fn only_known_steps_are_taken_from_a_checkouts_note() {
        let note = "Get 0s > captcha 4s > Hello Leo 5s > Device not supported 6s ×2 > captured, not ordered 7s; 7s in all; labels: page";
        assert_eq!(checkout_steps(note), ["Get 0s", "captcha 4s", "Device not supported 6s", "captured, not ordered 7s"]);
        assert!(checkout_steps("captcha soon; captured, not ordered 7s").is_empty());
    }

    /// F9.1: upstream's last word when a store's own page did not take the code.
    #[test]
    fn a_code_that_waits_for_the_user_is_named_so() {
        let mut offer = claim("https://luna.amazon.com/claims/a-gog/dp/1");
        offer.start(false, 0);
        let entry = json!({ "code": "A", "platform": "GOG" });
        assert_eq!(offer.follow(&report("pendingRedemption", json!({ "add": entry }))), None);
        assert_eq!(offer.result(false), "claimed at Amazon, its code waits for you");
        offer.follow(&report("claimConfirmed", Value::Null));
        offer.follow(&report("pendingRedemption", json!({ "remove": "A" })));
        assert_eq!(offer.result(false), CLAIMED);
        let mut other = claim("https://luna.amazon.com/claims/a-gog/dp/1");
        other.follow(&report("pendingRedemption", json!({ "remove": "A" })));
        assert_eq!(other.result(false), "its page ended without a report");
    }

    /// U27.1: since the extension's 4.4.1 a code goes on the list before the page that redeems it is opened.
    #[test]
    fn a_claim_goes_on_once_its_code_is_on_the_list() {
        for platform in ["GOG", "Windows", "Legacy"] {
            let sent = || {
                let mut offer = claim("https://luna.amazon.com/claims/a-gog/dp/1");
                let entry = json!({ "code": "A", "platform": platform, "redeemUrl": "https://www.gog.com/en/redeem?extRedeem=1" });
                offer.follow(&report("pendingRedemption", json!({ "add": entry })));
                (offer, report("pendingRedemption", json!({ "add": entry })))
            };
            let (mut redeemed, _) = sent();
            assert!(!redeemed.is_over(), "{platform}: its page is about to redeem it");
            assert_eq!(redeemed.result(false), CODE_WAITS, "{platform}: that page never came");
            redeemed.follow(&report("pendingRedemption", json!({ "remove": "A" })));
            redeemed.follow(&report("claimConfirmed", Value::Null));
            assert_eq!(redeemed.result(false), CLAIMED, "{platform}");
            let (mut refused, again) = sent();
            refused.follow(&again);
            assert_eq!(refused.is_over(), platform != "Legacy", "{platform}: Legacy Games' page says it before it sends its form too");
        }
    }

    /// Microsoft's page first puts a code on the list that an earlier visit left unread, and then redeems its own.
    #[test]
    fn an_earlier_code_is_not_the_last_word_of_a_page() {
        let mut offer = claim("https://luna.amazon.com/claims/a-windows/dp/1");
        let page = "https://account.microsoft.com/billing/redeem?extRedeem=";
        let kept = |code: &str| report("pendingRedemption", json!({ "add": { "code": code, "platform": "Windows", "redeemUrl": format!("{page}{code}") } }));
        offer.follow(&kept("NEW"));
        offer.follow(&kept("EARLIER"));
        assert!(!offer.is_over());
        assert_eq!(offer.result(false), CODE_WAITS, "its own went on the list before Amazon's page left");
        offer.follow(&kept("NEW"));
        assert!(offer.is_over());
        let mut shown_none = claim("https://luna.amazon.com/claims/a-windows/dp/1");
        shown_none.follow(&kept(""));
        assert!(shown_none.is_over(), "Amazon's page showed no code, so it went nowhere");
    }

    /// F10.1
    #[test]
    fn a_checkout_that_starts_has_the_check_behind_it() {
        let mut claim = epic();
        claim.follow(&health("action", "healthEpicSecurityCheck", ""));
        assert!(claim.needs_user);
        assert_eq!(claim.follow(&report("epicCheckoutStarted", Value::Null)), Some(Next::StartAttempt));
        assert!(!claim.needs_user);
    }

    #[test]
    fn a_gate_is_told_apart_from_a_check_that_may_pass_by_itself() {
        let mut claim = epic();
        claim.follow(&health("action", "healthEpicSecurityCheck", ""));
        assert!(claim.needs_user && !claim.has_gate);
        claim.follow(&health("action", "healthEpicGate", ""));
        assert!(claim.needs_user && claim.has_gate);
        claim.follow(&report("epicCheckoutStarted", Value::Null));
        claim.follow(&health("captcha", "", ""));
        assert!(claim.needs_user && !claim.has_gate, "the gate is behind it");
    }

    /// F12.1: its try is given back, so it is not left for the user as well.
    #[test]
    fn a_crash_before_the_checkout_leaves_nothing_for_the_user() {
        let mut claim = epic();
        claim.follow(&health("action", "healthEpicSecurityCheck", ""));
        claim.crash();
        assert!(!claim.needs_user);
        let mut started = epic();
        started.start(false, 0);
        started.follow(&health("captcha", "", ""));
        started.crash();
        assert!(started.needs_user, "the captcha was in the checkout, and the try counts");
    }

    /// U19.1: upstream's two minutes were over just as the captcha went away.
    #[test]
    fn a_checkout_a_captcha_used_up_is_left_for_the_user() {
        for (problem, detail_key) in [("unfinished", "healthEpicCheckoutUnfinished"), ("changed", "healthEpicOrderUnchecked")] {
            let mut claim = epic();
            assert_eq!(claim.follow(&health(problem, detail_key, "")), None);
            assert!(!claim.needs_user, "{problem}: no captcha");
            claim.follow(&health("captcha", "", ""));
            assert_eq!(claim.follow(&health(problem, detail_key, "")), None, "{problem}: its page is about to close");
            assert!(claim.needs_user, "{problem}");
        }
        let mut dry_run = epic();
        dry_run.follow(&health("captcha", "", ""));
        dry_run.follow(&health("changed", "healthEpicOrderUnchecked", "Get 0s > captcha 4s > captured, not ordered 7s"));
        assert!(!dry_run.needs_user);
    }

    /// F11.2
    #[test]
    fn a_game_the_store_sells_waits_for_nobody() {
        for action in ["epicClaimPriced", "epicClaimNotFree", "epicClaimUnavailable"] {
            assert_eq!(epic().follow(&report(action, Value::Null)), Some(Next::Settle), "{action}");
        }
        assert_eq!(epic().follow(&report("epicClaimPageError", Value::Null)), None, "that goes away");
    }

    /// U14.2
    #[test]
    fn a_page_that_left_its_checkout_is_told_apart_from_one_that_ended_it() {
        let mut ended = epic();
        ended.follow(&health("unfinished", "healthEpicCheckoutUnfinished", "Get 0s; 120s in all"));
        assert!(!ended.has_left);
        let mut left = epic();
        left.start(false, 0);
        assert_eq!(left.follow(&report("epicClaimPageLeft", json!({ "note": "Get 0s > page left 12s" }))), None);
        assert!(left.has_left && !left.needs_user);
        assert_eq!(left.result(false), "the checkout did not finish in time");
        assert_eq!(left.result(true), SIGNED_OUT, "the background saw it land on Epic's sign-in page");
        let mut after_captcha = epic();
        after_captcha.follow(&health("captcha", "", ""));
        after_captcha.follow(&report("epicClaimPageLeft", json!({ "note": "Get 0s > captcha 4s > page left 12s" })));
        assert!(after_captcha.needs_user, "as when a captcha used the checkout up");
        assert!(after_captcha.waits_for_user("the checkout did not finish in time"));
        assert!(!after_captcha.waits_for_user(SIGNED_OUT), "a sign-in is what it needs, and the menu says that");
    }

    #[test]
    fn a_game_that_was_ordered_does_not_wait_for_the_user_over_the_captcha_before_it() {
        let ends = [report("epicClaimPageLeft", json!({ "note": "" })), health("unfinished", "healthEpicCheckoutUnfinished", ""), health("changed", "", "")];
        for end in ends {
            let mut ordered = epic();
            for said in [health("captcha", "", ""), report("epicOrderPlaced", Value::Null)] {
                ordered.follow(&said);
            }
            ordered.follow(&end);
            assert!(!ordered.needs_user && ordered.captcha_passed, "{end:?}");
            ordered.follow(&health("captcha", "", ""));
            assert!(ordered.needs_user && !ordered.captcha_passed, "another one, not passed");
        }
    }

    /// What a page says as it goes to another host is lost (page/handle.ts).
    #[test]
    fn a_checkout_that_ends_at_epics_sign_in_page_is_seen_from_outside() {
        let at = |address: &str| Url::parse(address).unwrap();
        let sign_in = at("https://www.epicgames.com/id/login?redirectUrl=x");
        let started = || {
            let mut claim = epic();
            claim.start(false, 0);
            claim
        };
        assert!(started().has_gone_to_sign_in(&sign_in));
        assert!(started().has_gone_to_sign_in(&at("https://www.epicgames.com/id/login/epic")));
        for other in ["https://www.epicgames.com/id/loginhelp", "https://www.epicgames.com/", "https://store.epicgames.com/p/a", "https://evil.example/id/login"] {
            assert!(!started().has_gone_to_sign_in(&at(other)), "{other}");
        }
        assert!(!epic().has_gone_to_sign_in(&sign_in), "before \"Get\", the page says itself that it is signed out");
        for said in [report("claimConfirmed", Value::Null), health("captcha", "", ""), report("epicClaimPageLeft", json!({ "note": "" }))] {
            let mut claim = started();
            claim.follow(&said);
            assert!(!claim.has_gone_to_sign_in(&sign_in), "{said:?}");
        }
        let source = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/loginUrls.ts");
        assert!(source.contains(r#"if (host === "www.epicgames.com") return pathname === "/id/login" || pathname.startsWith("/id/login/");"#));
    }

    #[test]
    fn a_claim_that_did_not_finish_for_a_missing_link_is_told_in_upstreams_words() {
        let message = |action: &str, data: Value| json!({ "target": "background", "action": action, "data": data });
        let unfinished = message("reportHealth", json!({ "platform": PRIME, "problem": "unfinished", "offerUrl": EPIC_OFFER, "note": "Get game had no effect" }));
        let mut offer = claim(EPIC_OFFER);
        assert_eq!(offer.with_missing_link(unfinished.clone()), unfinished, "nothing says that the link is missing");
        offer.meet_popup(&Url::parse("https://www.epicgames.com/id/authorize?state=secret").unwrap());
        let told = offer.with_missing_link(unfinished.clone());
        let expected = json!({ "platform": PRIME, "problem": "action", "offerUrl": EPIC_OFFER, "detailKey": "healthPrimeLinkAccount", "note": "Epic Games Store" });
        assert_eq!(told, message("reportHealth", expected));
        assert_eq!(offer.follow(&Report::read(&told)), None, "no window comes up");
        assert!(offer.is_over() && !offer.needs_user);
        assert_eq!(offer.result(false), NOT_LINKED);

        for other in [
            message("reportHealth", json!({ "platform": PRIME, "offerUrl": EPIC_OFFER })),
            message("reportHealth", json!({ "platform": PRIME, "problem": "captcha", "offerUrl": EPIC_OFFER })),
            message("reportHealth", json!({ "platform": "GOG", "problem": "unfinished" })),
            message("primeClaimNotTried", json!({ "offerUrl": EPIC_OFFER })),
            json!({ "target": "background", "action": "closeTab" }),
        ] {
            assert_eq!(offer.with_missing_link(other.clone()), other);
        }
        let mut epics = epic();
        epics.meet_popup(&Url::parse("https://www.epicgames.com/id/login/google").unwrap());
        assert_eq!(epics.with_missing_link(unfinished.clone()), unfinished);

        let script = include_str!("../../upstream/wxt-dev-wxt/entrypoints/primegaming.content.ts");
        assert!(script.contains(r#"reportHealth(offerUrl, "action", { detailKey: "healthPrimeLinkAccount", note: platform ? EXTERNAL_PLATFORM_STORE_NAMES[platform]"#));
        let names = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/primeGamingGiveaway.ts");
        assert!(names.contains(r#"  Epic: "Epic Games Store","#));
    }

    /// Amazon's page has nothing on it that the user could pass: its popup is refused, and the menu leads to the link.
    #[test]
    fn an_offer_whose_account_is_not_linked_is_over_and_raises_no_window() {
        let mut offer = claim(EPIC_OFFER);
        assert_eq!(offer.follow(&health("action", "healthPrimeLinkAccount", "Epic Games")), None);
        assert!(offer.is_over() && !offer.needs_user);
        assert_eq!(offer.result(false), NOT_LINKED);
    }

    #[test]
    fn what_a_page_says_again_and_again_is_no_news() {
        for action in ["epicGateWaiting", "epicCheckoutTurn"] {
            assert!(report(action, Value::Null).is_repeated(), "{action}");
        }
        assert!(!report("epicGateLeft", Value::Null).is_repeated());
        let source = include_str!("../../upstream/wxt-dev-wxt/entrypoints/epic.content.ts");
        assert!(source.contains("action: 'epicGateWaiting'") && source.contains("action: 'epicCheckoutTurn'"));
    }

    /// U14.1
    #[test]
    fn a_product_page_that_loads_again_before_it_did_anything_is_told_again() {
        let page = Url::parse("https://store.epicgames.com/en-US/p/a").unwrap();
        assert!(epic().is_order_lost(&page));
        assert!(!epic().is_order_lost(&Url::parse("https://store.epicgames.com/en-US/p/b").unwrap()));
        assert!(!epic().is_order_lost(&Url::parse("https://www.epicgames.com/id/login").unwrap()));
        let mut untold = epic();
        untold.is_told = false;
        assert!(!untold.is_order_lost(&page), "upstream is about to tell it");
        let mut started = epic();
        started.start(false, 0);
        assert!(!started.is_order_lost(&page), "its order may be out");
        let mut checked = epic();
        checked.follow(&health("action", "healthEpicSecurityCheck", ""));
        assert!(!checked.is_order_lost(&page), "upstream's script goes on by itself after a check");
        let steam = "https://store.steampowered.com/app/1/A/";
        assert!(!claim(steam).is_order_lost(&Url::parse(steam).unwrap()));
    }

    /// F12.2
    #[test]
    fn a_game_of_any_store_whose_page_did_not_come_is_tried_again() {
        let [a, b] = ["https://luna.amazon.com/claims/a-aga/dp/1", "https://luna.amazon.com/claims/b-aga/dp/2"];
        let freebie = "https://freebies.indiegala.com/a";
        let gog = "https://www.gog.com/";
        let at = "2026-12-22T00:00:00.000Z";
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-attempts-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        storage.set("local:primeGamingClaimAttempts", json!({ a: at, b: at })).unwrap();
        storage.set("local:indieGalaClaimAttempts", json!({ freebie: at })).unwrap();
        storage.set("local:gogClaimAttempt", json!({ "title": "A", "at": at })).unwrap();
        let left = |address: &str, result| claim(address).other_attempts_left(result, &Url::parse(address).unwrap(), &storage);
        assert_eq!(left(a, NOT_REACHED), Some(("local:primeGamingClaimAttempts", json!({ b: at }))));
        assert_eq!(left(freebie, NOT_REACHED), Some(("local:indieGalaClaimAttempts", json!({}))));
        assert_eq!(left(gog, NOT_REACHED), Some(("local:gogClaimAttempt", Value::Null)));
        for address in [a, freebie, gog] {
            assert_eq!(left(address, CLAIMED), None);
            assert_eq!(left(address, "its page ended without a report"), None);
        }
        assert_eq!(left("https://store.steampowered.com/app/1/A/", NOT_REACHED), None);
        let background = include_str!("../../upstream/wxt-dev-wxt/entrypoints/background.ts");
        assert!(background.contains(r#""gogClaimAttempt""#) && background.contains(r#""primeGamingClaimAttempts""#));
        assert!(include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/indieGalaGiveaway.ts").contains(r#""indieGalaClaimAttempts""#));
    }

    #[test]
    fn a_fab_assets_checkout_is_followed_from_buy_to_its_end() {
        let start = || {
            let mut fab = claim("https://www.fab.com/listings/0f0f0f0f-1111-4222-8333-444444444444");
            assert_eq!((fab.store.as_str(), &fab.key), ("Fab", &None));
            assert_eq!(fab.follow(&report("fabCheckoutStarted", Value::Null)), Some(Next::StartAttempt));
            assert!(fab.start(false, 0).is_some());
            fab
        };
        let end = |kind: &str| report("fabCheckoutEnd", json!({ "kind": kind, "note": "one licence; Buy 0s > captcha 4s; 9s in all" }));
        let mut fab = start();
        let asked = fab.follow(&report("fabCheckoutCaptcha", Value::Null));
        assert_eq!(asked, Some(Next::AskUser { what: "a captcha", may_pass_by_itself: true }));
        assert!(fab.needs_user);
        fab.follow(&report("epicOrderPlaced", Value::Null));
        assert!(!fab.needs_user && fab.captcha_passed, "nothing is ordered under a captcha");
        fab.follow(&end("ordered"));
        assert_eq!(fab.result(false), "ordered, but not in the library yet");
        fab.settle(CLAIMED);
        assert_eq!(fab.result(false), CLAIMED);
        for (kind, result) in [
            ("notFree", "the checkout showed a price, so nothing was ordered"),
            ("unfinished", UNFINISHED),
            ("captcha", "a captcha needs you"),
            ("changed", "upstream's script did not recognise the page"),
        ] {
            let mut fab = start();
            fab.follow(&end(kind));
            assert_eq!((fab.result(false), fab.needs_user), (result, false), "{kind}");
        }
        let event = end("ordered").event("www.fab.com", Some(&fab));
        let line = serde_json::to_value(&event).unwrap();
        assert_eq!((&line["store"], &line["steps"]), (&json!("Fab"), &json!(["Buy 0s", "captcha 4s"])));
    }

    #[test]
    fn a_claim_past_its_gate_needs_the_user_no_more() {
        let mut epic = epic();
        epic.follow(&health("action", "healthEpicGate", ""));
        assert!(epic.needs_user);
        epic.follow(&report("epicCheckoutTurn", Value::Null));
        assert!(!epic.needs_user, "it waits for its turn, and the next window may come forward");
    }
}
