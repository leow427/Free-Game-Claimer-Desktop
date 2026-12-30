//! When the tray has the stores asked again whether the user is still signed in, by a run that does nothing else, and which stores the
//! window calls "Checking…" until they have answered (docs/signed-in.md).

use std::collections::BTreeMap;
use std::io;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::sign_ins::{is_left_alone, login_key, seen_at};
use crate::storage::Storage;
use crate::upstream::{Store, UPSTREAM};

const MINUTE_MS: u64 = 60_000;
/// A proof is not older when the user comes to look, and no store is asked twice within it: upstream's LOGIN_RECHECK_MIN_GAP_MS.
pub const FRESH_MS: u64 = 2 * MINUTE_MS;
/// So old is an answer when somebody who comes back to an open window has the store asked again. So long after one the icon's menu, for
/// which no store is asked, says "signed in".
const STALE_MS: u64 = 60 * MINUTE_MS;
/// By store, when a look last ended without an answer.
const UNANSWERED_KEY: &str = "lootnap:signInsUnanswered";
/// By store, when something happened that may have changed its sign-in. It is asked at once, also one nobody ever signed in to.
const WANTED_KEY: &str = "lootnap:signInsWanted";
/// For the page: the names of the stores that are being asked. In no storage.
pub const CHECKING_KEY: &str = "lootnap:checking";
/// The same with those of `without_answer`.
pub const UNCONFIRMED_KEY: &str = "lootnap:unconfirmed";

/// What the tray knows of these runs, for the window too.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asking {
    /// The stores of the one that goes on, by id.
    pub running: Vec<String>,
    /// By store, when a run was last started for it. One that got no answer is not asked again for that.
    pub tried: BTreeMap<String, u64>,
    /// Nothing keeps the next one away for long.
    pub may_start: bool,
}

/// When the user last came to look, at Lootnap's window or a page of the container's.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Visits {
    /// It was newly opened.
    pub opened: Option<u64>,
    /// They came back to one that was open.
    pub back: Option<u64>,
}

impl Visits {
    /// Each with how old an answer is then too old. The age counts at that moment and never later (the owner, Dec 30 2026): an open window
    /// alone asks nobody. A time ahead of now means that the clock was set back.
    fn moments(self, now: u64) -> impl Iterator<Item = (u64, u64)> {
        let all = [(self.opened, FRESH_MS), (self.back, STALE_MS)];
        all.into_iter().filter_map(move |(at, limit)| Some((at.filter(|at| *at <= now)?, limit)))
    }

    /// Whether one of them asks a store with that proof.
    fn ask(self, proof: Option<u64>, now: u64) -> bool {
        self.moments(now).any(|(at, limit)| proof.is_none_or(|proof| proof + limit <= at))
    }

    /// The same if it still has to: not once it was tried since, nor right after a try.
    fn still_ask(self, proof: Option<u64>, tried: Option<u64>, now: u64) -> bool {
        self.moments(now).any(|(at, limit)| proof.is_none_or(|proof| proof + limit <= at) && tried.is_none_or(|tried| tried + FRESH_MS <= at))
    }
}

fn wanted_at(storage: &Storage, store: &Store) -> Option<u64> {
    storage.get(WANTED_KEY)[&store.id].as_u64()
}

pub fn is_wanted(storage: &Storage, store: &Store) -> bool {
    wanted_at(storage, store).is_some()
}

fn keep_wanted(storage: &mut Storage, store: &Store, at: Option<u64>) -> io::Result<()> {
    storage.update(WANTED_KEY, |storage| {
        let mut wanted = storage.get(WANTED_KEY).as_object().cloned().unwrap_or_default();
        match at {
            Some(at) => wanted.insert(store.id.clone(), json!(at)),
            None => wanted.remove(&store.id),
        };
        if wanted.is_empty() { Value::Null } else { json!(wanted) }
    })?;
    Ok(())
}

/// Not where the store has only just said that the user is signed in.
pub fn want(storage: &mut Storage, store: &Store, now: u64) -> io::Result<()> {
    let is_fresh = *storage.get(&login_key(store)) == true && seen_at(storage, store).is_some_and(|at| at <= now && now - at < FRESH_MS);
    if is_fresh { Ok(()) } else { keep_wanted(storage, store, Some(now)) }
}

/// It has answered, or a run has tried.
pub fn note_asked(storage: &mut Storage, store: &Store) -> io::Result<()> {
    if is_wanted(storage, store) { keep_wanted(storage, store, None) } else { Ok(()) }
}

/// `key` has just been switched on. The extension then asks Amazon at once if it is Prime Gaming's.
pub fn note_switch(storage: &mut Storage, key: &str, now: u64) -> io::Result<()> {
    let is_its = |store: &Store| key.strip_prefix("local:") == Some(&store.toggles[0]);
    // Fab goes on with Epic's too.
    let is_on_now = |store: &&Store| store.is_switched_on(storage) && (is_its(store) || store.id == "fab" && key == "local:epicCheck");
    let switched_on: Vec<&Store> = UPSTREAM.stores.iter().filter(is_on_now).collect();
    switched_on.into_iter().try_for_each(|store| want(storage, store, now))
}

/// The stores that a run could ask now, but for one nobody ever signed in to.
fn stores(storage: &Storage, now: u64) -> impl Iterator<Item = &'static Store> {
    UPSTREAM.stores.iter().filter(move |store| {
        let recorded = storage.get(&login_key(store));
        let may_be_signed_in = *recorded == true || recorded.is_null() && seen_at(storage, store).is_some() || is_wanted(storage, store);
        may_be_signed_in && store.is_switched_on(storage) && !is_left_alone(store, storage, now)
    })
}

/// The last look without an answer, in any run.
fn unanswered_at(storage: &Storage, store: &Store) -> Option<u64> {
    storage.get(UNANSWERED_KEY)[&store.id].as_u64()
}

fn is_due(store: &Store, storage: &Storage, asking: &Asking, visits: Visits, now: u64) -> bool {
    let is_past = |at: &u64| *at <= now;
    let started = asking.tried.get(&store.id).copied().filter(is_past);
    let is_wanted_due = wanted_at(storage, store).filter(is_past).is_some_and(|at| started.is_none_or(|started| started < at));
    let tried = started.max(unanswered_at(storage, store).filter(is_past));
    is_wanted_due || visits.still_ask(seen_at(storage, store).filter(is_past), tried, now)
}

/// The stores to ask now, in a run that does nothing else.
pub fn due(storage: &Storage, asking: &Asking, visits: Visits, now: u64) -> Vec<&'static Store> {
    stores(storage, now).filter(|store| is_due(store, storage, asking, visits, now)).collect()
}

/// The stores not recorded as signed out whose answer is on its way. Without one they are what `is_without_answer` says.
pub fn checking(storage: &Storage, asking: &Asking, visits: Visits, now: u64) -> Vec<&'static str> {
    let is_being_asked = |store: &Store| {
        let said = seen_at(storage, store).filter(|at| *at <= now).max(unanswered_at(storage, store));
        asking.running.contains(&store.id) && said.is_none_or(|said| asking.tried.get(&store.id).is_some_and(|started| said < *started))
    };
    let is_awaited = |store: &&Store| is_being_asked(store) || asking.may_start && is_due(store, storage, asking, visits, now);
    let may_be_signed_in = |store: &&Store| *storage.get(&login_key(store)) != false;
    stores(storage, now).filter(may_be_signed_in).filter(is_awaited).map(|store| store.platform.as_str()).collect()
}

/// `at`: when a look ended without an answer.
pub fn note_unanswered(storage: &mut Storage, store: &Store, at: u64) -> io::Result<()> {
    storage.update(UNANSWERED_KEY, |storage| {
        let mut times = storage.get(UNANSWERED_KEY).as_object().cloned().unwrap_or_default();
        times.insert(store.id.clone(), json!(at));
        json!(times)
    })?;
    Ok(())
}

/// The store's last proof, unless a look after it went without an answer. None also if nobody knows when that was.
fn standing_proof(storage: &Storage, store: &Store, now: u64) -> Option<u64> {
    let unanswered = unanswered_at(storage, store);
    seen_at(storage, store).filter(|seen| *seen <= now && unanswered.is_none_or(|at| at <= *seen))
}

/// Whether the icon's menu may say "signed in". Only for what is shown, as below: upstream and a claim run go by what is recorded.
pub fn is_confirmed(storage: &Storage, store: &Store, now: u64) -> bool {
    *storage.get(&login_key(store)) == true && standing_proof(storage, store, now).is_some_and(|at| now - at < STALE_MS)
}

/// Whether the window has no "Signed in" for a store recorded so: it gave no answer when the user came, whatever kept it from being asked, or
/// to a later look. Not because of its age, since an open window asks no more.
pub fn is_without_answer(storage: &Storage, store: &Store, visits: Visits, now: u64) -> bool {
    let proof = standing_proof(storage, store, now);
    *storage.get(&login_key(store)) == true && (proof.is_none() || visits.ask(proof, now))
}

/// Their names, each with when it last said "signed in": null if that is not known.
pub fn without_answer(storage: &Storage, visits: Visits, now: u64) -> Map<String, Value> {
    // 0 stands for no time.
    let said_at = |store: &Store| seen_at(storage, store).filter(|at| (1..=now).contains(at));
    let stores = UPSTREAM.stores.iter().filter(|store| is_without_answer(storage, store, visits, now));
    stores.map(|store| (store.platform.clone(), json!(said_at(store)))).collect()
}

#[cfg(test)]
mod tests {
    use super::super::sign_ins::{SEEN_KEY, note};
    use super::*;
    use crate::attempts;

    const NOW: u64 = 1_800_000_000_000;
    const HOUR_MS: u64 = 60 * MINUTE_MS;
    const OLD_MS: u64 = 30 * MINUTE_MS;

    /// Every store switched on, and signed in with a proof of that time.
    fn storage(seen: impl Fn(&str) -> Option<u64>) -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        set_all(&mut storage, json!(true), json!(true));
        let times: serde_json::Map<String, Value> = UPSTREAM.stores.iter().filter_map(|store| Some((store.id.clone(), json!(seen(&store.id)?)))).collect();
        storage.set(SEEN_KEY, json!(times)).unwrap();
        storage
    }

    fn set_all(storage: &mut Storage, switch: Value, login: Value) {
        for store in &UPSTREAM.stores {
            storage.set(&format!("local:{}", store.toggles[0]), switch.clone()).unwrap();
            storage.set(&login_key(store), login.clone()).unwrap();
        }
    }

    fn store(id: &str) -> &'static Store {
        UPSTREAM.stores.iter().find(|store| store.id == id).unwrap()
    }

    fn all() -> Vec<&'static str> {
        UPSTREAM.stores.iter().map(|store| store.platform.as_str()).collect()
    }

    const CAN: Asking = Asking { running: Vec::new(), tried: BTreeMap::new(), may_start: true };
    const NOBODY: Visits = Visits { opened: None, back: None };

    fn opened(at: u64) -> Visits {
        Visits { opened: Some(at), back: None }
    }

    /// To a window that was opened long ago.
    fn back(at: u64) -> Visits {
        Visits { opened: Some(NOW - 24 * HOUR_MS), back: Some(at) }
    }

    /// A run for all stores was started then.
    fn tried(at: u64) -> Asking {
        Asking { tried: UPSTREAM.stores.iter().map(|store| (store.id.clone(), at)).collect(), ..CAN }
    }

    fn running(at: u64) -> Asking {
        Asking { running: UPSTREAM.stores.iter().map(|store| store.id.clone()).collect(), may_start: false, ..tried(at) }
    }

    fn ids(storage: &Storage, asking: &Asking, visits: Visits, now: u64) -> Vec<&'static str> {
        due(storage, asking, visits, now).into_iter().map(|store| store.id.as_str()).collect()
    }

    #[test]
    fn opening_the_window_asks_once_unless_the_proof_is_fresh() {
        let of = |age: u64| storage(|_| Some(NOW - age));
        assert!(ids(&of(FRESH_MS - 1), &CAN, opened(NOW), NOW).is_empty());
        assert_eq!(ids(&of(FRESH_MS), &CAN, opened(NOW), NOW).len(), all().len());
        assert_eq!(ids(&storage(|_| None), &CAN, opened(NOW), NOW).len(), all().len(), "a sign-in without a time");
        // However long it stays open, answered or not.
        let (old, answered) = (of(OLD_MS), storage(|_| Some(NOW + 4_000)));
        for later in [5_000, 5 * MINUTE_MS, 6 * HOUR_MS] {
            assert!(ids(&answered, &tried(NOW), opened(NOW), NOW + later).is_empty());
            assert!(ids(&old, &tried(NOW), opened(NOW), NOW + later).is_empty(), "it was tried");
            assert_eq!(ids(&old, &CAN, opened(NOW), NOW + later).len(), all().len(), "offline until then, or a click ended it");
        }
    }

    #[test]
    fn a_second_page_asks_again_only_after_two_minutes() {
        let (answered, old) = (storage(|_| Some(NOW)), storage(|_| Some(NOW - OLD_MS)));
        for (minutes, count) in [(1, 0), (3, all().len())] {
            let at = NOW + minutes * MINUTE_MS;
            assert_eq!(ids(&answered, &tried(NOW), opened(at), at).len(), count);
            assert_eq!(ids(&old, &tried(NOW), opened(at), at).len(), count, "no answer the last time");
        }
    }

    #[test]
    fn coming_back_asks_only_the_stores_whose_answer_is_over_an_hour_old() {
        let of = |id: &'static str, minutes: u64| storage(move |store| Some(NOW - if store == id { minutes } else { 20 } * MINUTE_MS));
        assert!(ids(&of("epic", 59), &tried(NOW - 59 * MINUTE_MS), back(NOW), NOW).is_empty());
        assert_eq!(ids(&of("epic", 61), &tried(NOW - 61 * MINUTE_MS), back(NOW), NOW), ["epic"]);
        assert_eq!(checking(&of("epic", 61), &CAN, back(NOW), NOW), ["Epic Games"]);
        // The hour passes while the user stays.
        for hours in 1..6 {
            assert!(ids(&of("epic", 59), &CAN, back(NOW), NOW + hours * HOUR_MS).is_empty());
            assert!(names(&of("epic", 59), back(NOW), NOW + hours * HOUR_MS).is_empty(), "nor does a line change");
        }
        // Offline then, or a claim run went on.
        assert_eq!(ids(&of("epic", 61), &CAN, back(NOW), NOW + 3 * HOUR_MS), ["epic"]);
        assert!(ids(&of("epic", 61), &tried(NOW + 3 * HOUR_MS), back(NOW), NOW + 3 * HOUR_MS).is_empty(), "once");
    }

    #[test]
    fn coming_back_again_and_again_asks_a_store_without_an_answer_only_every_two_minutes() {
        let mut old = storage(|id| Some(NOW - if id == "gog" { 2 * HOUR_MS } else { 0 }));
        assert_eq!(ids(&old, &CAN, back(NOW), NOW), ["gog"]);
        note_unanswered(&mut old, store("gog"), NOW + 30_000).unwrap();
        for (seconds, expected) in [(31, &[][..]), (60, &[]), (180, &["gog"])] {
            let at = NOW + seconds * 1000;
            assert_eq!(ids(&old, &tried(NOW), back(at), at), expected, "{seconds}");
        }
    }

    /// The run that claims asks them then.
    #[test]
    fn with_no_window_open_no_store_is_due_by_its_age() {
        for age in [0, 6 * HOUR_MS, 48 * HOUR_MS] {
            for is_automatic in [true, false] {
                let mut old = storage(|_| Some(NOW - age));
                old.set("local:active", json!(is_automatic)).unwrap();
                assert!(ids(&old, &CAN, NOBODY, NOW).is_empty(), "{age} {is_automatic}");
                assert!(checking(&old, &CAN, NOBODY, NOW).is_empty());
                note_switch(&mut old, "local:gogCheck", NOW + FRESH_MS).unwrap();
                assert_eq!(ids(&old, &CAN, NOBODY, NOW + FRESH_MS), ["gog"], "it was just switched on");
            }
        }
        assert!(ids(&storage(|_| None), &CAN, NOBODY, NOW).is_empty(), "a sign-in without a time");
    }

    #[test]
    fn a_clock_set_back_neither_stops_nor_repeats_the_looks() {
        let ahead = storage(|_| Some(NOW + OLD_MS));
        assert_eq!(ids(&ahead, &tried(NOW + OLD_MS), opened(NOW), NOW).len(), all().len());
        for later in [1000, FRESH_MS, OLD_MS - 1] {
            assert!(ids(&ahead, &tried(NOW), opened(NOW + OLD_MS), NOW + later).is_empty());
        }
    }

    #[test]
    fn only_a_store_that_is_on_and_was_signed_in_to_is_asked() {
        for (switch, login) in [(json!(false), json!(true)), (json!(true), json!(false))] {
            let mut storage = storage(|_| Some(0));
            set_all(&mut storage, switch.clone(), login.clone());
            assert!(ids(&storage, &CAN, opened(NOW), NOW).is_empty(), "{switch} {login}");
            assert!(checking(&storage, &CAN, opened(NOW), NOW).is_empty());
        }
        let mut storage = storage(|id| (id == "gog").then_some(0));
        set_all(&mut storage, json!(true), Value::Null);
        assert_eq!(checking(&storage, &CAN, opened(NOW), NOW), ["GOG"], "its sign-in is no longer believed, so it is asked");
        storage.set(SEEN_KEY, Value::Null).unwrap();
        assert!(ids(&storage, &CAN, opened(NOW), NOW).is_empty(), "nobody ever signed in anywhere");
    }

    #[test]
    fn switching_a_store_on_asks_it_at_once() {
        for id in UPSTREAM.stores.iter().map(|store| &store.id) {
            for login in [Value::Null, json!(false)] {
                let mut storage = storage(|_| None);
                set_all(&mut storage, json!(true), login.clone());
                storage.set("local:active", json!(false)).unwrap();
                let key = format!("local:{}", store(id).toggles[0]);
                assert!(ids(&storage, &CAN, NOBODY, NOW).is_empty(), "{id}");
                note_switch(&mut storage, &key, NOW).unwrap();
                let expected = if id == "epic" { vec!["epic", "fab"] } else { vec![id.as_str()] };
                assert_eq!(ids(&storage, &tried(NOW - 1000), NOBODY, NOW), expected, "{login}: a run has only just been");
                assert!(ids(&storage, &tried(NOW + 1), NOBODY, NOW + 1).is_empty(), "{id}: once");
                UPSTREAM.stores.iter().for_each(|store| note_asked(&mut storage, store).unwrap());
                assert!(ids(&storage, &CAN, opened(NOW), NOW + OLD_MS).is_empty(), "{id}: it has answered");
            }
        }
        let mut fresh = storage(|_| Some(NOW - MINUTE_MS));
        note_switch(&mut fresh, "local:gogCheck", NOW).unwrap();
        note_switch(&mut fresh, "local:notifyNewGames", NOW + OLD_MS).unwrap();
        assert_eq!(fresh.get(WANTED_KEY), &Value::Null);
        note_switch(&mut fresh, "local:gogCheck", NOW + FRESH_MS).unwrap();
        assert!(is_wanted(&fresh, store("gog")));
        note(&mut fresh, store("gog"), true, NOW + FRESH_MS).unwrap();
        assert_eq!(fresh.get(WANTED_KEY), &Value::Null, "its word came by itself");
    }

    #[test]
    fn an_old_answer_is_not_shown_while_a_new_one_comes() {
        let old = storage(|_| Some(NOW - OLD_MS));
        assert_eq!(checking(&old, &CAN, opened(NOW), NOW), all(), "from the first paint");
        assert_eq!(checking(&old, &running(NOW), opened(NOW), NOW + 9_000), all());
        let answered = storage(|id| Some(if id == "epic" { NOW + 4_000 } else { NOW - OLD_MS }));
        assert_eq!(checking(&answered, &running(NOW), opened(NOW), NOW + 9_000), all()[1..], "each as it answers");
        let fresh = storage(|_| Some(NOW - FRESH_MS + 1));
        assert!(checking(&fresh, &CAN, opened(NOW), NOW).is_empty());
        let mut unanswered = old;
        note_unanswered(&mut unanswered, store("epic"), NOW + 8_000).unwrap();
        assert_eq!(checking(&unanswered, &running(NOW), opened(NOW), NOW + 9_000), all()[1..], "its look is over");
    }

    #[test]
    fn a_run_for_a_store_just_switched_on_leaves_the_others_as_they_are() {
        let mut wanted = storage(|_| Some(NOW - 3 * HOUR_MS));
        note_switch(&mut wanted, "local:gogCheck", NOW).unwrap();
        let asking = Asking { running: vec!["gog".into()], tried: [("gog".to_string(), NOW)].into(), may_start: true };
        for asking in [&asking, &CAN] {
            assert_eq!(checking(&wanted, asking, opened(NOW - 3 * HOUR_MS), NOW), ["GOG"]);
        }
        assert_eq!(ids(&wanted, &asking, back(NOW), NOW).len(), all().len() - 1, "nor does it count as their try");
    }

    #[test]
    fn a_store_that_cannot_be_asked_is_what_was_recorded() {
        let mut old = storage(|_| Some(NOW - OLD_MS));
        assert!(checking(&old, &Asking::default(), opened(NOW), NOW).is_empty(), "offline, or a store's window is open");
        let over = tried(NOW);
        assert!(checking(&old, &over, opened(NOW), NOW + MINUTE_MS).is_empty(), "the run got no answer");
        old.set("local:steamRefusedAt", json!(attempts::format_utc(NOW - 60 * MINUTE_MS))).unwrap();
        let but_steam: Vec<&str> = all().into_iter().filter(|name| *name != "Steam").collect();
        assert_eq!(checking(&old, &CAN, opened(NOW), NOW), but_steam);
        old.set("local:active", json!(false)).unwrap();
        assert!(checking(&old, &CAN, NOBODY, NOW).is_empty(), "nobody looks");
    }

    fn names(storage: &Storage, visits: Visits, now: u64) -> Vec<String> {
        without_answer(storage, visits, now).into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn the_menu_says_signed_in_for_an_hour_after_a_proof() {
        let of = |minutes: u64| storage(|_| Some(NOW - minutes * MINUTE_MS));
        let gog = store("gog");
        assert!(is_confirmed(&of(59), gog, NOW) && !is_confirmed(&of(61), gog, NOW));
        let mut young = of(10);
        note_unanswered(&mut young, gog, NOW - 11 * MINUTE_MS).unwrap();
        assert!(is_confirmed(&young, gog, NOW), "it has answered since");
        note_unanswered(&mut young, gog, NOW).unwrap();
        assert!(!is_confirmed(&young, gog, NOW) && is_confirmed(&young, store("epic"), NOW));
    }

    #[test]
    fn the_window_says_signed_in_only_where_the_store_answered() {
        let fresh = storage(|_| Some(NOW + 4_000));
        assert!(names(&fresh, opened(NOW), NOW + 3 * HOUR_MS).is_empty(), "open for hours, and nobody asks any more");
        assert!(names(&storage(|_| Some(NOW - MINUTE_MS)), opened(NOW), NOW).is_empty(), "too fresh to ask");

        let mut resting = storage(|id| Some(if id == "steam" { NOW - 3 * HOUR_MS } else { NOW }));
        resting.set("local:steamRefusedAt", json!(attempts::format_utc(NOW - 3 * HOUR_MS))).unwrap();
        assert!(checking(&resting, &CAN, opened(NOW), NOW).is_empty());
        assert_eq!(names(&resting, opened(NOW), NOW), ["Steam"]);
        assert_eq!(without_answer(&resting, opened(NOW), NOW)["Steam"], json!(NOW - 3 * HOUR_MS));

        assert_eq!(names(&resting, back(NOW), NOW), ["Steam"], "it gave its last answer three hours ago");

        let old = storage(|_| Some(NOW - 3 * HOUR_MS));
        assert!(checking(&old, &Asking::default(), opened(NOW), NOW).is_empty());
        assert_eq!(names(&old, opened(NOW), NOW).len(), all().len(), "offline");

        let mut open = fresh;
        note_unanswered(&mut open, store("gog"), NOW + HOUR_MS).unwrap();
        assert_eq!(names(&open, opened(NOW), NOW + 3 * HOUR_MS), ["GOG"], "an automatic run got no answer meanwhile");
        note(&mut open, store("gog"), true, NOW + 2 * HOUR_MS).unwrap();
        assert!(names(&open, opened(NOW), NOW + 3 * HOUR_MS).is_empty(), "and the next one did");
        for unknown in [storage(|_| None), storage(|_| Some(0)), storage(|_| Some(NOW + 1))] {
            assert_eq!(without_answer(&unknown, opened(NOW), NOW)["GOG"], Value::Null, "nobody knows when");
        }
        for login in [json!(false), Value::Null] {
            let mut storage = storage(|_| Some(0));
            set_all(&mut storage, json!(true), login);
            assert!(names(&storage, opened(NOW), NOW).is_empty());
        }
    }

    #[test]
    fn upstream_still_leaves_as_long_between_two_rechecks() {
        let source = include_str!("../../upstream/wxt-dev-wxt/entrypoints/background.ts");
        assert!(source.contains("LOGIN_RECHECK_MIN_GAP_MS = 120_000;") && FRESH_MS == 120_000);
    }
}
