//! Fab in a claim run. Upstream claims all its assets in one tab: by requests that tab's page makes, or, for one on sale, by
//! Epic's checkout on the asset's own page in the same tab. It records how that went only at the end of it all, so what became
//! of them is read from storage once the run is over.

use std::collections::BTreeSet;

use serde_json::Value;
use tauri::Url;

use super::game::{CLAIMED, Claim, NOT_REACHED, OWNED, SIGNED_OUT, report_text};
use super::listed;
use super::summary::{GameResult, HELD};
use super::tabs::LAST_EPIC_CHECKOUT_KEY;
use crate::attempts::{self, Event, parse_utc};
use crate::flow;
use crate::storage::Storage;
use crate::upstream::{UPSTREAM, https_host};

pub const FAB: &str = "Fab";
pub const HOST: &str = "www.fab.com";
/// When upstream last tried each asset, by its link.
pub const ATTEMPTS_KEY: &str = "local:fabClaimAttempts";

/// Whether an asset's own page is at `url`. Upstream opens one only for its checkout.
pub fn is_listing(url: &Url) -> bool {
    https_host(url) == Some(HOST) && url.path().starts_with("/listings/")
}

/// The run's assets and what became of them.
#[derive(Default)]
pub struct Fab {
    /// By their links. Upstream forgets the attempts of one that found Fab signed out, so they are kept here.
    tried: BTreeSet<String>,
    held: BTreeSet<String>,
    /// The tab's page got its first request.
    asked_at: Option<u64>,
    /// Those whose own page was opened for the checkout.
    pub checkouts: Vec<Claim>,
}

/// What is to be said and stored of them.
pub struct End {
    pub events: Vec<Event>,
    pub results: Vec<GameResult>,
    /// What `ATTEMPTS_KEY` is to hold.
    pub attempts: Value,
}

impl Fab {
    /// Upstream notes the attempts right before it opens the tab or, if the tab had to read the list, before its first claim.
    /// `since`: when the run began.
    fn note_tried(&mut self, storage: &Storage, since: u64) {
        let attempts = storage.get(ATTEMPTS_KEY).as_object().into_iter().flatten();
        let is_new = |at: &Value| at.as_str().and_then(parse_utc).is_some_and(|at| at >= since);
        self.tried.extend(attempts.filter(|(_, at)| is_new(at)).map(|(link, _)| link.clone()));
    }

    pub fn note_request(&mut self, storage: &Storage, since: u64, now: u64) {
        self.note_tried(storage, since);
        self.asked_at.get_or_insert(now);
    }

    /// The assets still to come in the tab.
    fn left<'a>(&'a self, storage: &'a Storage) -> impl Iterator<Item = &'a Value> {
        let games = storage.get("local:fabGames").as_array().into_iter().flatten();
        games.filter(|game| {
            let link = game["link"].as_str().unwrap_or_default();
            let is_done = self.checkouts.iter().any(|claim| link.ends_with(&claim.path));
            self.tried.contains(link) && !is_done && !is_claimed(storage, link)
        })
    }

    /// Whether a scheduled run leaves the assets still to come for a later one: Fab's checkout is Epic's, with its account and its
    /// captcha, so it keeps the same distance. Gives their products for the log, none if it goes on: one that ends soon does not
    /// wait. One that Fab adds without a checkout waits along.
    pub fn hold(&mut self, storage: &Storage, now: u64) -> Vec<String> {
        let last_checkout = storage.get(LAST_EPIC_CHECKOUT_KEY).as_u64();
        let claim_frequency = storage.get("local:claimFrequency").as_str().unwrap_or_default();
        let is_held = |game: &Value| flow::is_held(last_checkout, listed::end_of(game), claim_frequency, now);
        let left: Vec<String> = self.left(storage).filter_map(|game| game["link"].as_str()).map(String::from).collect();
        if !self.left(storage).all(is_held) {
            return Vec::new();
        }
        self.held.extend(left.iter().cloned());
        left.iter().map(|link| link.trim_start_matches("https://").to_string()).collect()
    }

    /// At the end of the run, which began at `since`.
    pub fn end(mut self, storage: &Storage, since: u64) -> End {
        self.note_tried(storage, since);
        let is_reached = self.asked_at.is_some();
        let attempts = listed::without_attempts(storage.get(ATTEMPTS_KEY), |link| self.held.contains(link) || !is_reached && self.tried.contains(link));
        let mut end = End { events: Vec::new(), results: Vec::new(), attempts };
        for link in &self.tried {
            let Ok(url) = Url::parse(link) else {
                continue;
            };
            let checkout = self.checkouts.iter().rposition(|claim| link.ends_with(&claim.path)).map(|at| self.checkouts.swap_remove(at));
            let checkout_result = checkout.as_ref().map(|claim| claim.result(false));
            let mut claim = checkout.unwrap_or_else(|| Claim::new(storage, &url));
            let result = if is_claimed(storage, link) {
                if is_in_history(storage, link, since) { CLAIMED } else { OWNED }
            } else if self.held.contains(link) {
                HELD
            } else if !is_reached {
                NOT_REACHED
            } else if *storage.get("local:fabLoggedIn") == false {
                SIGNED_OUT
            } else {
                checkout_result.or_else(|| problem(storage, since)).unwrap_or("Fab did not add it")
            };
            if let Some(asked_at) = self.asked_at.filter(|_| checkout_result.is_none() && result != HELD) {
                claim.start(false, asked_at);
            }
            claim.settle(result);
            end.events.extend(claim.end(result, false));
            end.results.push((claim.title, result));
        }
        end
    }
}

fn is_claimed(storage: &Storage, link: &str) -> bool {
    let uid = link.rsplit('/').next().unwrap_or_default();
    let claimed = storage.get("local:fabClaimed").as_array().into_iter().flatten().filter_map(Value::as_str);
    claimed.into_iter().any(|claimed| claimed.eq_ignore_ascii_case(uid))
}

/// Upstream puts what a run claimed in its history, and not what the account had already.
fn is_in_history(storage: &Storage, link: &str, since: u64) -> bool {
    let is_it = |claim: &Value| claim["link"] == link && claim["claimedAt"].as_str().and_then(parse_utc).is_some_and(|at| at >= since);
    storage.get("local:claimHistory").as_array().is_some_and(|claims| claims.iter().any(is_it))
}

/// What upstream says kept this run's claims from going through.
fn problem(storage: &Storage, since: u64) -> Option<&'static str> {
    let store = UPSTREAM.stores.iter().find(|store| store.platform == FAB)?;
    let error = &storage.get(&format!("local:{}", store.claim_health_key))["lastError"];
    error["at"].as_str().and_then(attempts::parse_utc).filter(|at| *at >= since)?;
    Some(report_text(error["problem"].as_str()?, error["detailKey"].as_str(), false))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::claim::game::Report;

    const A: &str = "https://www.fab.com/listings/0f0f0f0f-1111-4222-8333-aaaaaaaaaaaa";
    const B: &str = "https://www.fab.com/listings/0f0f0f0f-1111-4222-8333-bbbbbbbbbbbb";
    const START: u64 = 1_800_000_000_000;
    const HOUR: u64 = 60 * 60 * 1000;

    fn at(time: u64) -> Value {
        json!(attempts::format_utc(time))
    }

    /// A run that began at START and tried both assets, which are free for another three days.
    fn storage(changes: &[(&str, Value)]) -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        let game = |title: &str, link: &str| json!({ "title": title, "platform": FAB, "link": link, "endDate": at(START + 72 * HOUR) });
        let stored = [
            ("local:fabGames", json!([game("A", A), game("B", B)])),
            (ATTEMPTS_KEY, json!({ A: at(START + 1000), B: at(START + 1000) })),
            ("local:claimFrequency", json!("every_6_hours")),
        ];
        for (key, value) in stored.iter().chain(changes) {
            storage.set(key, value.clone()).unwrap();
        }
        storage
    }

    fn asked(storage: &Storage) -> Fab {
        let mut fab = Fab::default();
        fab.note_request(storage, START, START + 2000);
        fab
    }

    fn checkout(storage: &Storage, link: &str, kind: &str) -> Claim {
        let mut claim = Claim::new(storage, &link.parse().unwrap());
        claim.is_told = true;
        claim.start(false, START + 3000);
        claim.follow(&Report::read(&json!({ "action": "fabCheckoutEnd", "data": { "kind": kind, "note": "" } })));
        claim
    }

    fn results(end: &End) -> Vec<(&str, &str)> {
        end.results.iter().map(|(title, result)| (title.as_str(), *result)).collect()
    }

    #[test]
    fn what_upstream_records_says_how_each_asset_ended() {
        let history = json!([{ "title": "A", "platform": FAB, "link": A, "claimedAt": at(START + 9000) }]);
        let storage = storage(&[("local:claimHistory", history), ("local:fabClaimed", json!([&A[29..], &B[29..]]))]);
        let mut fab = asked(&storage);
        fab.checkouts.push(checkout(&storage, A, "ordered"));
        let end = fab.end(&storage, START);
        assert_eq!(results(&end), [("A", CLAIMED), ("B", OWNED)]);
        let lines: Vec<Value> = end.events.iter().map(|event| serde_json::to_value(event).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|line| line["store"] == FAB && line["outcome"] == "claimed"), "{lines:?}");
        assert_eq!(lines[0]["checkout_at"], at(START + 3000), "from its checkout");
        assert_eq!(&end.attempts, storage.get(ATTEMPTS_KEY));
    }

    #[test]
    fn an_asset_that_was_not_claimed_says_why() {
        let nothing = storage(&[]);
        let mut fab = asked(&nothing);
        fab.checkouts.push(checkout(&nothing, A, "notFree"));
        let end = fab.end(&nothing, START);
        assert_eq!(results(&end), [("A", "the checkout showed a price, so nothing was ordered"), ("B", "Fab did not add it")]);
        assert_eq!(&end.attempts, nothing.get(ATTEMPTS_KEY), "upstream tries it again in a day");
        let error = |time: u64| json!({ "lastError": { "problem": "action", "detailKey": "healthFabTerms", "at": at(time) } });
        let of = |health: Value| {
            let storage = storage(&[("local:fabClaimHealth", health)]);
            asked(&storage).end(&storage, START).results[0].1
        };
        assert_eq!(of(error(START + 5000)), "Fab's licence agreement waits for you on fab.com");
        assert_eq!(of(error(START - 5000)), "Fab did not add it", "an earlier run's");
        assert!(["healthFabTerms", "healthFabSecurityCheck"].iter().all(|key| UPSTREAM.health_detail_keys.iter().any(|known| known == key)));
    }

    #[test]
    fn signed_out_is_said_though_upstream_forgot_the_attempts() {
        let mut storage = storage(&[]);
        let fab = asked(&storage);
        storage.set(ATTEMPTS_KEY, json!({})).unwrap();
        storage.set("local:fabLoggedIn", json!(false)).unwrap();
        assert_eq!(results(&fab.end(&storage, START)), [("A", SIGNED_OUT), ("B", SIGNED_OUT)]);
    }

    #[test]
    fn assets_whose_tab_never_answered_are_tried_again_in_the_next_run() {
        let old = "https://www.fab.com/listings/0f0f0f0f-1111-4222-8333-cccccccccccc";
        let storage = storage(&[(ATTEMPTS_KEY, json!({ A: at(START + 1000), old: at(START - 1000) }))]);
        let end = Fab::default().end(&storage, START);
        assert_eq!(results(&end), [("A", NOT_REACHED)]);
        assert_eq!(end.attempts, json!({ old: at(START - 1000) }));
        assert!(end.events.is_empty(), "nothing was tried");
    }

    #[test]
    fn fabs_checkout_keeps_the_distance_epics_do() {
        let now = START + 60_000;
        let held = |changes: &[(&str, Value)]| {
            let storage = storage(changes);
            asked(&storage).hold(&storage, now)
        };
        assert!(held(&[]).is_empty(), "no checkout yet");
        let recent = (LAST_EPIC_CHECKOUT_KEY, json!(now - HOUR));
        assert_eq!(held(std::slice::from_ref(&recent)), [&A[8..], &B[8..]]);
        assert!(held(&[(LAST_EPIC_CHECKOUT_KEY, json!(now - 3 * HOUR))]).is_empty());
        let ends_soon = json!([{ "title": "A", "link": A, "endDate": at(now + 5 * HOUR) }, { "title": "B", "link": B, "endDate": at(now + 72 * HOUR) }]);
        assert!(held(&[recent.clone(), ("local:fabGames", ends_soon)]).is_empty(), "a last chance is worth a captcha");

        // The checkout this very run just had counts too.
        let storage = storage(&[recent]);
        let mut fab = asked(&storage);
        fab.checkouts.push(checkout(&storage, A, "unfinished"));
        assert_eq!(fab.hold(&storage, now), [&B[8..]]);
        let end = fab.end(&storage, START);
        assert_eq!(results(&end), [("A", "the checkout did not finish in time"), ("B", HELD)]);
        assert_eq!(end.attempts, json!({ A: at(START + 1000) }), "the held one is due in the next run");
    }

    #[test]
    fn only_an_assets_own_page_is_opened_for_its_checkout() {
        assert!(is_listing(&A.parse().unwrap()));
        for address in ["https://www.fab.com/limited-time-free", "https://www.fab.com.evil.example/listings/a", "about:blank"] {
            assert!(!is_listing(&address.parse().unwrap()), "{address}");
        }
    }
}
