//! One game's claim in a tab, as upstream's content script there reports it: plain values in, and what they mean for the
//! log, the summary and the host (src/claim.rs) out.

use serde_json::{Value, json};
use tauri::Url;

use super::{link, listed};
use crate::attempts::{self, Event, Mode, Outcome};
use crate::storage::Storage;
use crate::upstream::{DRY_RUN_STOP, UPSTREAM, epic_product_key, scripts_on};

const STEAM: &str = "Steam";
const PRIME: &str = "Prime Gaming";
pub const CLAIMED: &str = "claimed";
pub const SIGNED_OUT: &str = "signed out";
pub const NOT_REACHED: &str = "not tried, its page did not load or answer";
const CRASHED: &str = "its page crashed";
const NOT_LINKED: &str = "needs your Epic account linked at Amazon";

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
    started_at: Option<String>,
    captcha: bool,
    captcha_passed: bool,
    is_confirmed: bool,
    is_owned: bool,
    /// Its store sent the user to Epic to link the account there.
    needs_link: bool,
    has_crashed: bool,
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
    /// IndieGala's. Only compared, since it may be the page's.
    outcome: Option<String>,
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
            outcome: data["outcome"].as_str().map(String::from),
        }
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
        Claim { store, title, key, ends_at, path, ..Claim::default() }
    }

    pub fn is_epics(&self) -> bool {
        self.store == attempts::EPIC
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
            "epicCheckoutStarted" => return Some(Next::StartAttempt),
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
            "epicClaimNoProductPage" => self.report = Some("Epic showed no product page"),
            "epicClaimPageError" => self.report = Some("Epic showed its content-unavailable page"),
            "epicClaimNotFree" => self.report = Some("the checkout showed a price, so nothing was ordered"),
            "epicClaimPriced" => self.report = Some("Epic sells it"),
            "steamClaimNoFreeOffer" => self.report = Some("Steam shows no free offer"),
            "indieGalaClaimResult" => match report.outcome.as_deref() {
                Some("claimed" | "already-claimed") => self.is_owned = true,
                Some("signed-out" | "unauthorized") => self.report = Some(SIGNED_OUT),
                _ => self.report = Some("IndieGala did not add it"),
            },
            "reportHealth" => return self.follow_problem(report),
            _ => {}
        }
        None
    }

    fn follow_problem(&mut self, report: &Report) -> Option<Next> {
        let problem = report.problem.as_deref()?;
        let detail_key = report.detail_key.as_deref();
        if problem == "captcha" {
            self.captcha = true;
        }
        // A captcha that is gone may have expired; only what comes after it says that it was passed.
        let is_free_order = report.steps.iter().any(|step| step.starts_with(DRY_RUN_STOP));
        self.captcha_passed = self.captcha && is_free_order;
        self.needs_user = problem == "captcha" || problem == "action";
        self.report = Some(report_text(problem, detail_key, is_free_order));
        let what = if problem == "captcha" { "a captcha" } else { "a check" };
        self.needs_user.then(|| Next::AskUser { what, may_pass_by_itself: may_pass_by_itself(problem, detail_key) })
    }

    /// The process of its page crashed. Gives the log's line.
    pub fn crash(&mut self) -> Event {
        self.has_crashed = true;
        Event::PageCrashed { store: self.store.clone(), path: self.path.clone() }
    }

    /// The page asked for a popup at `url`. Gives the log's line, once, if that means that the Epic account is not linked.
    pub fn meet_popup(&mut self, url: &Url) -> Option<Event> {
        let is_new = self.store == PRIME && !self.needs_link && link::is_epics(url);
        self.needs_link |= is_new;
        is_new.then(|| Event::LinkNeeded { store: self.store.clone() })
    }

    /// How it ended. `is_signed_out`: what storage says of its store.
    pub fn result(&self, is_signed_out: bool) -> &'static str {
        if self.is_confirmed {
            CLAIMED
        } else if self.is_owned {
            "already owned"
        } else if self.has_crashed {
            CRASHED
        } else if self.needs_link {
            NOT_LINKED
        } else if let Some(report) = self.report {
            report
        } else if !self.is_told {
            NOT_REACHED
        } else if is_signed_out {
            SIGNED_OUT
        } else {
            "its page ended without a report"
        }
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

/// The steps in a checkout's note ("Get 0s > captcha 4s; 6s in all; ..."), only those on this list.
fn checkout_steps(note: &str) -> Vec<String> {
    const KNOWN: [&str; 9] = [
        "Get",
        "captcha",
        "captcha passed",
        "Device not supported",
        "brought forward",
        "not brought forward",
        "not clicked",
        "paid total",
        DRY_RUN_STOP,
    ];
    let steps = note.split("; ").next().unwrap_or_default().split(" > ");
    steps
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

fn report_text(problem: &str, detail_key: Option<&str>, is_free_order: bool) -> &'static str {
    match (problem, detail_key) {
        ("captcha", _) => "a captcha needs you",
        ("action", _) => "the store's age gate or security check needs you",
        ("unfinished", _) => "the checkout did not finish in time",
        ("notFree", _) => "the checkout showed a price, so nothing was ordered",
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
        let mut storage = Storage::open(std::env::temp_dir().join("fgcd-game-test-missing/storage.json")).unwrap();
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
}
