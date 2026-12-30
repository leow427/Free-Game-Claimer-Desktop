//! What a claim run says at its end, on the command line and in the tray.

use std::collections::HashMap;

use serde_json::{Value, json};
use tauri::Url;

use super::game::{CLAIMED, SIGNED_OUT};
use crate::storage::Storage;
use crate::upstream::{Store, UPSTREAM};

/// Not tried yet, to keep Epic's checkouts apart (`Pending::quiet_try`).
pub const HELD: &str = "saved for a later check";

/// A claim tab that ended: its game's title and how.
pub type GameResult = (String, &'static str);

const WON: &str = "won on IndieGala's wheel";
/// The page may write a prize of any length.
const MAX_PRIZE_CHARS: usize = 60;

/// The prize this run won, by what is stored of the last one `before` the run and `now`.
pub fn won_prize(before: &Value, now: &Value) -> Option<String> {
    let label = now["label"].as_str().filter(|_| now != before)?;
    let label: String = label.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_PRIZE_CHARS).collect();
    (!label.is_empty()).then_some(label)
}

pub fn with_prize(results: &[GameResult], prize: Option<&str>) -> Vec<GameResult> {
    results.iter().cloned().chain(prize.map(|prize| (prize.into(), WON))).collect()
}

/// The stores that answered none of a run's requests. `asked`: by host, whether it ever answered. Upstream looks up Epic's
/// and Steam's games also when the user has switched them off, who then does not care.
pub fn unreached(asked: &HashMap<String, bool>, storage: &Storage) -> Vec<&'static str> {
    // "epicgames", which all of Epic's hosts have in them; Amazon's differ by country.
    let name_of = |host: &str| host.rsplit('.').nth(1).unwrap_or_default().to_string();
    let answers = |store: &Store| -> Vec<bool> {
        let name = store.login_url.parse::<Url>().ok().and_then(|url| url.host_str().map(name_of)).unwrap_or_default();
        asked.iter().filter(|(host, _)| host.split('.').any(|part| part == name)).map(|(_, answered)| *answered).collect()
    };
    let is_silent = |store: &&Store| matches!(&answers(store)[..], answers if !answers.is_empty() && !answers.contains(&true));
    UPSTREAM.stores.iter().filter(|store| store.is_switched_on(storage)).filter(is_silent).map(|store| store.platform.as_str()).collect()
}

/// How a run left the stores.
#[derive(Default)]
pub struct Stores {
    /// The store of each listed game that could still be claimed.
    pub unclaimed: Vec<&'static str>,
    pub unreached: Vec<&'static str>,
    /// Switched on, but nobody is signed in.
    pub signed_out: Vec<&'static str>,
    /// Those of them that a look of this run found signed out.
    pub found_signed_out: Vec<&'static str>,
}

pub fn summary(results: &[GameResult], failure: Option<&str>, stores: &Stores) -> String {
    let unreached = (!stores.unreached.is_empty()).then(|| format!("could not reach {}", stores.unreached.join(", ")));
    // "nothing to claim" would be a guess.
    let is_blind = results.is_empty() && stores.unclaimed.is_empty() && unreached.is_some();
    let done = (!is_blind).then(|| summarize(results, stores.unclaimed.len()));
    // GOG's and Prime Gaming's games are not even tried then, so there is no result that says it.
    let is_missed = |store: &&str| results.is_empty() && stores.unclaimed.contains(store);
    let signed_out: Vec<_> =
        stores.signed_out.iter().copied().filter(|store| is_missed(store) || stores.found_signed_out.contains(store)).collect();
    let sign_in = (!signed_out.is_empty()).then(|| format!("sign in to {}", signed_out.join(", ")));
    done.into_iter().chain(sign_in).chain(unreached).chain(failure.map(String::from)).collect::<Vec<_>>().join("; ")
}

/// "claimed: A, B; saved for a later check: C", in the order the results first came up.
fn summarize(results: &[GameResult], unclaimed: usize) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (title, result) in results {
        match groups.iter_mut().find(|(known, _)| known == result) {
            Some((_, titles)) => titles.push(title),
            None => groups.push((result, vec![title])),
        }
    }
    if groups.is_empty() {
        return match unclaimed {
            0 => "nothing to claim".into(),
            1 => "found 1 free game, claimed none".into(),
            _ => format!("found {unclaimed} free games, claimed none"),
        };
    }
    // "signed out: A" would read as if the game were.
    let label = |result| if result == SIGNED_OUT { "not signed in, so not claimed" } else { result };
    groups.iter().map(|(result, titles)| format!("{}: {}", label(*result), titles.join(", "))).collect::<Vec<_>>().join("; ")
}

/// What the log says of a run that only asked the stores whether the user is still signed in. `signed_out`: where that is over.
pub fn sign_ins(signed_out: &[&str], failure: Option<&str>, is_stopped: bool) -> String {
    let found = (!signed_out.is_empty()).then(|| format!("signed out of {}", signed_out.join(", ")));
    let stopped = is_stopped.then(|| "stopped for something else".to_string());
    let said: Vec<String> = found.into_iter().chain(stopped).chain(failure.map(String::from)).collect();
    if said.is_empty() { "signed out of nothing".into() } else { said.join("; ") }
}

/// The run as the tray shows it, or none to leave it the one `before`: a scheduled run mostly claims nothing,
/// which would soon hide what the last one claimed. `has_asked`: upstream asked a store for its games, as it does not where its own
/// interval has not passed.
pub fn last_run(
    results: &[GameResult],
    failure: Option<&str>,
    stores: &Stores,
    is_scheduled: bool,
    has_asked: bool,
    before: &Value,
    now: u64,
) -> Option<Value> {
    let is_news = failure.is_some() || results.iter().any(|(_, result)| *result != HELD);
    if !is_news && is_scheduled && (!has_asked || before["claimed"] == true) {
        return None;
    }
    let has_claimed = failure.is_none() && results.iter().any(|(_, result)| [CLAIMED, WON].contains(result));
    Some(json!({ "at": now, "summary": summary(results, failure, stores), "claimed": has_claimed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(unclaimed: usize) -> Stores {
        Stores { unclaimed: vec!["Steam"; unclaimed], ..Stores::default() }
    }

    #[test]
    fn the_summary_groups_games_by_result() {
        assert_eq!(summarize(&[], 0), "nothing to claim");
        let results = [("A".into(), "claimed"), ("B".into(), "signed out"), ("C".into(), "claimed")];
        assert_eq!(summarize(&results, 2), "claimed: A, C; not signed in, so not claimed: B");
    }

    #[test]
    fn a_run_that_claimed_nothing_says_what_it_found() {
        assert_eq!(summarize(&[], 1), "found 1 free game, claimed none");
        assert_eq!(summarize(&[], 5), "found 5 free games, claimed none");
        assert_eq!(summary(&[], Some("why"), &found(5)), "found 5 free games, claimed none; why");
        assert_eq!(last_run(&[], None, &found(5), true, true, &Value::Null, 2).unwrap()["summary"], "found 5 free games, claimed none");
    }

    #[test]
    fn a_run_that_claimed_nothing_says_where_to_sign_in() {
        let signed_out = |unclaimed: &[&'static str], signed_out: &[&'static str]| Stores {
            unclaimed: unclaimed.to_vec(),
            signed_out: signed_out.to_vec(),
            ..Stores::default()
        };
        assert_eq!(summary(&[], None, &signed_out(&["GOG"], &["GOG"])), "found 1 free game, claimed none; sign in to GOG");
        let both = ["GOG", "Prime Gaming"];
        assert_eq!(summary(&[], None, &signed_out(&both, &both)), "found 2 free games, claimed none; sign in to GOG, Prime Gaming");
        assert_eq!(summary(&[], None, &signed_out(&["Epic Games"], &["GOG"])), "found 1 free game, claimed none", "GOG has nothing");
        assert_eq!(summary(&[], None, &signed_out(&["Epic Games", "GOG"], &both)), "found 2 free games, claimed none; sign in to GOG");
        assert_eq!(summary(&[], None, &signed_out(&[], &["GOG"])), "nothing to claim", "the menu asks for the sign-in");
        let results = [("B".into(), SIGNED_OUT)];
        assert_eq!(summary(&results, None, &signed_out(&["Epic Games"], &["Epic Games"])), "not signed in, so not claimed: B", "said once");
    }

    #[test]
    fn a_sign_out_this_run_found_is_said_though_nothing_is_free() {
        let stores = |signed_out: &[&'static str], found: &[&'static str]| Stores {
            signed_out: signed_out.to_vec(),
            found_signed_out: found.to_vec(),
            ..Stores::default()
        };
        assert_eq!(summary(&[], None, &stores(&["Epic Games", "GOG"], &["Epic Games"])), "nothing to claim; sign in to Epic Games");
        assert_eq!(summary(&[("A".into(), CLAIMED)], None, &stores(&["GOG"], &["GOG"])), "claimed: A; sign in to GOG");
        assert_eq!(summary(&[], None, &stores(&[], &["GOG"])), "nothing to claim", "games are only listed, so no store needs it");
    }

    #[test]
    fn a_store_that_never_answered_is_named() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set("local:primeGamingCheck", json!(true)).unwrap();
        let asked = |hosts: &[(&str, bool)]| hosts.iter().map(|(host, answered)| (host.to_string(), *answered)).collect();
        let (epic, search) = ("store-site-backend-static-ipv4.ak.epicgames.com", "store.epicgames.com");
        assert_eq!(unreached(&asked(&[(epic, false), ("store.steampowered.com", false)]), &storage), ["Epic Games", "Steam"]);
        assert_eq!(unreached(&asked(&[(epic, true), (search, false)]), &storage), [""; 0], "it answered once");
        assert_eq!(unreached(&asked(&[("luna.amazon.co.uk", false)]), &storage), ["Prime Gaming"]);
        assert_eq!(unreached(&asked(&[]), &storage), [""; 0]);
        storage.set("local:steamCheck", json!(false)).unwrap();
        assert_eq!(unreached(&asked(&[(epic, false), ("store.steampowered.com", false)]), &storage), ["Epic Games"], "Steam is off");
    }

    #[test]
    fn a_run_that_reached_no_store_does_not_say_there_is_nothing() {
        let silent = |unclaimed| Stores { unreached: vec!["Epic Games", "Steam"], ..found(unclaimed) };
        assert_eq!(summary(&[], None, &silent(0)), "could not reach Epic Games, Steam");
        assert_eq!(summary(&[], None, &silent(2)), "found 2 free games, claimed none; could not reach Epic Games, Steam");
        assert_eq!(summary(&[("A".into(), CLAIMED)], Some("why"), &silent(0)), "claimed: A; could not reach Epic Games, Steam; why");
        let claimed = json!({ "at": 1, "summary": "claimed: A", "claimed": true });
        assert_eq!(last_run(&[], None, &silent(0), true, true, &claimed, 2), None, "often over by the next check");
        assert_eq!(last_run(&[], None, &silent(0), true, true, &Value::Null, 2).unwrap()["claimed"], false);
    }

    #[test]
    fn games_kept_for_later_are_named_but_do_not_hide_the_last_claim() {
        let results = [("A".into(), CLAIMED), ("B".into(), HELD), ("C".into(), HELD)];
        assert_eq!(summarize(&results, 2), "claimed: A; saved for a later check: B, C");
        let claimed = json!({ "at": 1, "summary": "claimed: A", "claimed": true });
        assert_eq!(last_run(&results[1..], None, &found(2), true, true, &claimed, 2), None);
        assert!(last_run(&results[1..], None, &found(2), true, true, &Value::Null, 2).is_some());
        assert!(last_run(&results[1..], None, &found(2), false, true, &claimed, 2).is_some(), "the user asked for it");
    }

    #[test]
    fn a_prize_is_named_by_the_run_that_won_it() {
        let prize = |label: &str, at: &str| json!({ "label": label, "text": "Code: X-1", "wonAt": at });
        let yesterdays = prize("10 GalaSilver", "2026-12-22T00:00:00.000Z");
        let todays = prize("💿 10\n GalaSilver", "2026-12-23T00:00:00.000Z");
        assert_eq!(won_prize(&yesterdays, &yesterdays), None, "no spin in this run");
        assert_eq!(won_prize(&Value::Null, &Value::Null), None);
        assert_eq!(won_prize(&yesterdays, &json!({ "wonAt": "x" })), None, "no label");
        assert_eq!(won_prize(&yesterdays, &todays).as_deref(), Some("💿 10 GalaSilver"));
        assert_eq!(won_prize(&Value::Null, &prize(&"é".repeat(99), "x")).unwrap().chars().count(), MAX_PRIZE_CHARS);
        let results = with_prize(&[("A".into(), CLAIMED)], Some("10 GalaSilver"));
        assert_eq!(summarize(&results, 0), "claimed: A; won on IndieGala's wheel: 10 GalaSilver");
        assert_eq!(last_run(&with_prize(&[], Some("x")), None, &found(0), true, true, &Value::Null, 2).unwrap()["claimed"], true, "kept in the tray");
        assert_eq!(summarize(&with_prize(&[], None), 0), "nothing to claim");
    }

    #[test]
    fn a_quiet_run_that_found_nothing_does_not_hide_the_last_claim() {
        let claimed = json!({ "at": 1, "summary": "claimed: A", "claimed": true });
        let nothing = json!({ "at": 2, "summary": "nothing to claim", "claimed": false });
        assert_eq!(last_run(&[], None, &found(0), true, true, &claimed, 2), None);
        assert_eq!(last_run(&[], None, &found(0), true, true, &Value::Null, 2), Some(nothing.clone()), "the first run");
        assert_eq!(last_run(&[], None, &found(0), false, true, &claimed, 2), Some(nothing), "the user asked for it");
        let failed = json!({ "at": 2, "summary": "nothing to claim; why", "claimed": false });
        assert_eq!(last_run(&[], Some("why"), &found(0), true, true, &claimed, 2), Some(failed));
        let results = [("B".into(), CLAIMED)];
        let next = json!({ "at": 2, "summary": "claimed: B", "claimed": true });
        assert_eq!(last_run(&results, None, &found(0), true, true, &claimed, 2), Some(next));
        let cut_short = json!({ "at": 2, "summary": "claimed: B; why", "claimed": false });
        assert_eq!(last_run(&results, Some("why"), &found(0), true, true, &claimed, 2), Some(cut_short), "its failure may be hidden by the next");
    }

    #[test]
    fn a_run_in_which_upstream_asked_nobody_says_nothing() {
        let unreached = json!({ "at": 1, "summary": "could not reach Epic Games", "claimed": false });
        assert_eq!(last_run(&[], None, &found(0), true, false, &unreached, 2), None);
        assert_eq!(last_run(&[], None, &found(0), true, false, &Value::Null, 2), None);
        assert!(last_run(&[], None, &found(0), true, true, &unreached, 2).is_some(), "it asked");
        assert!(last_run(&[], Some("why"), &found(0), true, false, &unreached, 2).is_some(), "it failed");
        assert!(last_run(&[("A".into(), CLAIMED)], None, &found(0), true, false, &unreached, 2).is_some());
        assert!(last_run(&[], None, &found(0), false, false, &unreached, 2).is_some(), "the user asked for it");
    }

    #[test]
    fn a_look_at_the_sign_ins_never_says_that_there_was_nothing_to_claim() {
        assert_eq!(sign_ins(&[], None, false), "signed out of nothing");
        assert_eq!(sign_ins(&["Epic Games", "GOG"], None, false), "signed out of Epic Games, GOG");
        assert_eq!(sign_ins(&["GOG"], Some("why"), true), "signed out of GOG; stopped for something else; why");
    }
}
