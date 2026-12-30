//! When the tray has the stores asked again whether the user is still signed in, by a run that does nothing else, and which stores the
//! window calls "Checking…" until they have answered (docs/signed-in.md).

use std::io;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::sign_ins::{is_left_alone, login_key, seen_at};
use crate::storage::Storage;
use crate::upstream::{Store, UPSTREAM};

const MINUTE_MS: u64 = 60_000;
/// A proof is not older when the user comes to look, and no store is asked twice within it: upstream's LOGIN_RECHECK_MIN_GAP_MS.
pub const FRESH_MS: u64 = 2 * MINUTE_MS;
/// While the user can see the window.
const LOOKED_AT_MS: u64 = 5 * MINUTE_MS;
/// So long an answer stays on screen while the next one is on its way. Else every store's line would change every five minutes.
const SHOWN_MS: u64 = 2 * LOOKED_AT_MS;
/// While nobody looks and Lootnap claims by itself.
pub const UNSEEN_MS: u64 = 30 * MINUTE_MS;
/// By store, when something happened that may have changed its sign-in. It is asked at once, also one nobody ever signed in to.
const WANTED_KEY: &str = "lootnap:signInsWanted";
/// For the page: the names of the stores that are being asked. In no storage.
pub const CHECKING_KEY: &str = "lootnap:checking";

/// What the tray knows of these runs, for the window too.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asking {
    pub is_running: bool,
    /// When the last one started. One that got no answer comes no sooner again than one that did.
    pub started: Option<u64>,
    /// Nothing keeps the next one away for long.
    pub may_start: bool,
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

/// `last`: the store's last proof, or the last try if that is later. `looking_since`: when the user came to look, none while nobody does.
fn is_store_due(last: Option<u64>, looking_since: Option<u64>, is_automatic: bool, now: u64) -> bool {
    match (looking_since, last) {
        (None, _) if !is_automatic => false,
        (_, None) => true,
        (Some(since), Some(last)) => last + FRESH_MS <= since.min(now) || last + LOOKED_AT_MS <= now,
        (None, Some(last)) => last + UNSEEN_MS <= now,
    }
}

fn is_due(store: &Store, storage: &Storage, started: Option<u64>, looking_since: Option<u64>, now: u64) -> bool {
    // A time ahead of now means that the clock was set back.
    let is_past = |at: &u64| *at <= now;
    if wanted_at(storage, store).filter(is_past).is_some_and(|at| started.filter(is_past).is_none_or(|started| started < at)) {
        return true;
    }
    // utils/scheduling.ts, isActive.
    let is_automatic = *storage.get("local:active") != false;
    let last = [seen_at(storage, store), started].into_iter().flatten().filter(is_past).max();
    is_store_due(last, looking_since, is_automatic, now)
}

/// Whether to ask at least one store now. The run then asks all that have no fresh proof, so that they stay together.
pub fn is_any_due(storage: &Storage, started: Option<u64>, looking_since: Option<u64>, now: u64) -> bool {
    stores(storage, now).any(|store| is_due(store, storage, started, looking_since, now))
}

/// The stores not recorded as signed out whose proof is old and whose answer is on its way. Without an answer they are what is recorded
/// once the run is over.
pub fn checking(storage: &Storage, asking: &Asking, looking_since: Option<u64>, now: u64) -> Vec<&'static str> {
    let is_awaited = |store: &&Store| match asking.started.filter(|_| asking.is_running) {
        Some(started) => seen_at(storage, store).is_none_or(|at| at > now || at + FRESH_MS <= started),
        None => asking.may_start && is_due(store, storage, asking.started, looking_since, now),
    };
    let is_too_old = |store: &&Store| is_wanted(storage, store) || seen_at(storage, store).is_none_or(|at| at > now || at + SHOWN_MS <= now);
    let may_be_signed_in = |store: &&Store| *storage.get(&login_key(store)) != false;
    stores(storage, now).filter(may_be_signed_in).filter(is_too_old).filter(is_awaited).map(|store| store.platform.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::super::sign_ins::{SEEN_KEY, note};
    use super::*;
    use crate::attempts;

    const NOW: u64 = 1_800_000_000_000;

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

    const CAN: Asking = Asking { is_running: false, started: None, may_start: true };

    #[test]
    fn opening_the_window_asks_at_once_unless_the_proof_is_fresh() {
        let is_due = |age: u64| is_store_due(Some(NOW - age), Some(NOW), false, NOW);
        assert!(!is_due(0) && !is_due(FRESH_MS - 1));
        assert!(is_due(FRESH_MS));
        assert!(is_store_due(None, Some(NOW), false, NOW), "a sign-in without a time");
    }

    #[test]
    fn an_open_window_asks_again_every_five_minutes() {
        let is_due = |age: u64| is_store_due(Some(NOW - age), Some(NOW - 60 * MINUTE_MS), false, NOW);
        assert!(!is_due(FRESH_MS) && !is_due(LOOKED_AT_MS - 1));
        assert!(is_due(LOOKED_AT_MS));
        assert!(!is_store_due(Some(NOW - 3 * MINUTE_MS), Some(NOW - 3 * MINUTE_MS - 1), true, NOW), "asked when the user had just come");
    }

    #[test]
    fn with_nobody_looking_it_is_every_half_hour_and_never_without_claim_automatically() {
        let is_due = |age: u64, is_automatic: bool| is_store_due(Some(NOW - age), None, is_automatic, NOW);
        assert!(!is_due(UNSEEN_MS - 1, true) && is_due(UNSEEN_MS, true));
        assert!(!is_due(100 * UNSEEN_MS, false) && !is_store_due(None, None, false, NOW));
        assert!(is_store_due(None, None, true, NOW));
    }

    #[test]
    fn a_try_without_an_answer_is_not_repeated_at_every_tick() {
        let old = storage(|_| Some(NOW - 9 * UNSEEN_MS));
        let opened = Some(NOW);
        assert!(is_any_due(&old, None, opened, NOW));
        assert!(!is_any_due(&old, Some(NOW), opened, NOW + 1000), "as offline");
        assert!(!is_any_due(&old, Some(NOW), opened, NOW + LOOKED_AT_MS - 1));
        assert!(is_any_due(&old, Some(NOW), opened, NOW + LOOKED_AT_MS));
        assert!(!is_any_due(&old, Some(NOW), None, NOW + UNSEEN_MS - 1));
        assert!(is_any_due(&old, Some(NOW), None, NOW + UNSEEN_MS));
        let second = NOW + MINUTE_MS;
        assert!(!is_any_due(&old, Some(NOW), Some(second), second), "a second page makes no second run");
    }

    #[test]
    fn a_clock_set_back_neither_stops_nor_repeats_the_looks() {
        let ahead = storage(|_| Some(NOW + UNSEEN_MS));
        assert!(is_any_due(&ahead, Some(NOW + UNSEEN_MS), Some(NOW), NOW));
        assert!(!is_any_due(&ahead, Some(NOW), Some(NOW + UNSEEN_MS), NOW + 1000));
    }

    #[test]
    fn only_a_store_that_is_on_and_was_signed_in_to_is_asked() {
        for (switch, login) in [(json!(false), json!(true)), (json!(true), json!(false))] {
            let mut storage = storage(|_| Some(0));
            set_all(&mut storage, switch.clone(), login.clone());
            assert!(!is_any_due(&storage, None, Some(NOW), NOW), "{switch} {login}");
            assert!(checking(&storage, &CAN, Some(NOW), NOW).is_empty());
        }
        let mut storage = storage(|id| (id == "gog").then_some(0));
        set_all(&mut storage, json!(true), Value::Null);
        assert_eq!(checking(&storage, &CAN, Some(NOW), NOW), ["GOG"], "its sign-in is no longer believed, so it is asked");
        storage.set(SEEN_KEY, Value::Null).unwrap();
        assert!(!is_any_due(&storage, None, Some(NOW), NOW), "nobody ever signed in anywhere");
    }

    #[test]
    fn switching_a_store_on_asks_it_at_once() {
        for id in UPSTREAM.stores.iter().map(|store| &store.id) {
            for login in [Value::Null, json!(false)] {
                let mut storage = storage(|_| None);
                set_all(&mut storage, json!(true), login.clone());
                storage.set("local:active", json!(false)).unwrap();
                let key = format!("local:{}", store(id).toggles[0]);
                assert!(!is_any_due(&storage, None, None, NOW), "{id}");
                note_switch(&mut storage, &key, NOW).unwrap();
                assert!(is_any_due(&storage, Some(NOW - 1000), None, NOW), "{id} {login}: a run has only just been");
                assert!(!is_any_due(&storage, Some(NOW + 1), None, NOW + 1), "{id}: once");
                UPSTREAM.stores.iter().for_each(|store| note_asked(&mut storage, store).unwrap());
                assert!(!is_any_due(&storage, None, Some(NOW), NOW + UNSEEN_MS), "{id}: it has answered");
            }
        }
        let mut fresh = storage(|_| Some(NOW - MINUTE_MS));
        note_switch(&mut fresh, "local:gogCheck", NOW).unwrap();
        note_switch(&mut fresh, "local:notifyNewGames", NOW + UNSEEN_MS).unwrap();
        assert_eq!(fresh.get(WANTED_KEY), &Value::Null);
        note_switch(&mut fresh, "local:gogCheck", NOW + FRESH_MS).unwrap();
        assert!(is_wanted(&fresh, store("gog")));
        note(&mut fresh, store("gog"), true, NOW + FRESH_MS).unwrap();
        assert_eq!(fresh.get(WANTED_KEY), &Value::Null, "its word came by itself");
    }

    #[test]
    fn an_old_answer_is_not_shown_while_a_new_one_comes() {
        let old = storage(|_| Some(NOW - UNSEEN_MS));
        assert_eq!(checking(&old, &CAN, Some(NOW), NOW), all(), "from the first paint");
        let running = Asking { is_running: true, started: Some(NOW), may_start: false };
        assert_eq!(checking(&old, &running, Some(NOW), NOW + 9_000), all());
        let answered = storage(|id| Some(if id == "epic" { NOW + 4_000 } else { NOW - UNSEEN_MS }));
        assert_eq!(checking(&answered, &running, Some(NOW), NOW + 9_000), all()[1..], "each as it answers");
        let fresh = storage(|_| Some(NOW - FRESH_MS + 1));
        assert!(checking(&fresh, &CAN, Some(NOW), NOW).is_empty());
        assert!(checking(&fresh, &running, Some(NOW), NOW + LOOKED_AT_MS).is_empty(), "that run leaves it alone");
    }

    #[test]
    fn an_answer_of_a_few_minutes_ago_stays_until_the_next_one() {
        let running = Asking { is_running: true, started: Some(NOW), may_start: false };
        let shown = |age: u64, asking: &Asking| checking(&storage(|_| Some(NOW - age)), asking, Some(NOW - 60 * MINUTE_MS), NOW + MINUTE_MS);
        for asking in [&running, &CAN] {
            assert!(shown(LOOKED_AT_MS, asking).is_empty(), "the look of an open window");
            assert_eq!(shown(SHOWN_MS, asking), all());
        }
        let mut wanted = storage(|_| Some(NOW - LOOKED_AT_MS));
        note_switch(&mut wanted, "local:gogCheck", NOW).unwrap();
        assert_eq!(checking(&wanted, &running, Some(NOW), NOW), ["GOG"], "something has happened to it");
    }

    #[test]
    fn a_store_that_cannot_be_asked_is_what_was_recorded() {
        let mut old = storage(|_| Some(NOW - UNSEEN_MS));
        assert!(checking(&old, &Asking::default(), Some(NOW), NOW).is_empty(), "offline, or a store's window is open");
        let over = Asking { started: Some(NOW), ..CAN };
        assert!(checking(&old, &over, Some(NOW), NOW + MINUTE_MS).is_empty(), "the run got no answer");
        old.set("local:steamRefusedAt", json!(attempts::format_utc(NOW - 60 * MINUTE_MS))).unwrap();
        let but_steam: Vec<&str> = all().into_iter().filter(|name| *name != "Steam").collect();
        assert_eq!(checking(&old, &CAN, Some(NOW), NOW), but_steam);
        old.set("local:active", json!(false)).unwrap();
        assert!(checking(&old, &CAN, None, NOW).is_empty(), "nobody looks, and Lootnap does nothing by itself");
    }

    #[test]
    fn upstream_still_leaves_as_long_between_two_rechecks() {
        let source = include_str!("../../upstream/wxt-dev-wxt/entrypoints/background.ts");
        assert!(source.contains("LOGIN_RECHECK_MIN_GAP_MS = 120_000;") && FRESH_MS == 120_000);
    }
}
