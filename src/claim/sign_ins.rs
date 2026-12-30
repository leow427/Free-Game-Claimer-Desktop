//! Whether "Signed in" is still true. A run looks at each sign-in that nothing in it has proved, once upstream is done
//! (docs/signed-in.md).

use std::collections::{BTreeSet, VecDeque};
use std::io::{self, Write};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Host, fab};
use crate::attempts::{self, Event, now_ms};
use crate::pages::{self, Entry};
use crate::storage::Storage;
use crate::upstream::{Store, UPSTREAM};

/// By store, when it last said that the user is signed in, in Unix milliseconds.
pub const SEEN_KEY: &str = "lootnap:signInsSeen";
const HOUR_MS: u64 = 60 * 60 * 1000;
/// A little less than the time between two runs of the schedule a new user gets.
const LOOK_AFTER_MS: u64 = 5 * HOUR_MS;
/// For so long "signed in" is believed without a new proof.
const BELIEVED_MS: u64 = 24 * HOUR_MS;
/// When Steam last refused upstream, which then leaves it alone for so long: asking on may prolong a block (utils/steamGames.ts).
const STEAM_REFUSED_KEY: &str = "local:steamRefusedAt";
const STEAM_REST_MS: u64 = 23 * HOUR_MS;
const LOOK_TIMEOUT: Duration = Duration::from_secs(30);
const PROBE_INTERVAL: Duration = Duration::from_secs(1);

/// The page a look opens. Upstream's script says there whether the user is signed in.
fn front_page(store: &Store) -> Option<&'static str> {
    match store.id.as_str() {
        "epic" => Some("https://store.epicgames.com/"),
        "steam" => Some("https://store.steampowered.com/"),
        "gog" => Some("https://www.gog.com/"),
        "indiegala" => Some("https://freebies.indiegala.com/"),
        _ => None,
    }
}

/// The same, or None while the store is not to be asked.
fn page_to_open(store: &Store, storage: &Storage, now: u64) -> Option<&'static str> {
    let refused_at = storage.get(STEAM_REFUSED_KEY).as_str().and_then(attempts::parse_utc);
    let is_resting = store.id == "steam" && refused_at.is_some_and(|at| at <= now && now - at < STEAM_REST_MS);
    front_page(store).filter(|_| !is_resting)
}

fn login_key(store: &Store) -> String {
    format!("local:{}", store.login_key)
}

fn seen_at(storage: &Storage, store: &Store) -> Option<u64> {
    storage.get(SEEN_KEY)[&store.id].as_u64()
}

/// A time ahead of now means the clock was set back.
fn is_old(seen: Option<u64>, limit: u64, now: u64) -> bool {
    seen.is_none_or(|at| at > now || now - at >= limit)
}

/// `is_proven`: this run heard from the store. One that nobody ever signed in to is left alone.
fn needs_look(is_on: bool, recorded: &Value, seen: Option<u64>, is_proven: bool, now: u64) -> bool {
    let may_be_signed_in = *recorded == true || recorded.is_null() && seen.is_some();
    is_on && may_be_signed_in && !is_proven && is_old(seen, LOOK_AFTER_MS, now)
}

/// What is recorded after a look, and the store's time in `SEEN_KEY`. `answer`: None if there was none, which proves nothing.
fn after_look(recorded: &Value, seen: Option<u64>, answer: Option<bool>, now: u64) -> (Value, Option<u64>) {
    match answer {
        Some(true) => (json!(true), Some(now)),
        Some(false) => (json!(false), None),
        None if !is_old(seen, BELIEVED_MS, now) => (recorded.clone(), seen),
        // The next run is to look again, which it does only where there is a time.
        None => (Value::Null, seen.or(Some(0))),
    }
}

fn keep_time(storage: &mut Storage, store: &Store, at: Option<u64>) -> io::Result<()> {
    storage.update(SEEN_KEY, |storage| {
        let mut times = storage.get(SEEN_KEY).as_object().cloned().unwrap_or_default();
        match at {
            Some(at) => times.insert(store.id.clone(), json!(at)),
            None => times.remove(&store.id),
        };
        if times.is_empty() { Value::Null } else { json!(times) }
    })?;
    Ok(())
}

/// The store has just said whether the user is signed in.
pub fn note(storage: &mut Storage, store: &Store, is_signed_in: bool, now: u64) -> io::Result<()> {
    keep_time(storage, store, is_signed_in.then_some(now))
}

/// The stores whose "signed in" is old and that no run will look at: none comes by itself, or the store is switched off.
fn outdated(storage: &Storage, is_automatic: bool, is_running: bool, now: u64) -> Vec<&'static Store> {
    if is_running {
        return Vec::new();
    }
    let is_looked_at = |store: &Store| is_automatic && store.is_switched_on(storage);
    let is_outdated = |store: &Store| *storage.get(&login_key(store)) == true && is_old(seen_at(storage, store), BELIEVED_MS, now);
    UPSTREAM.stores.iter().filter(|store| is_outdated(store) && !is_looked_at(store)).collect()
}

/// For the tray.
pub fn forget_outdated(storage: &mut Storage, is_automatic: bool, is_running: bool, now: u64) -> io::Result<()> {
    for store in outdated(storage, is_automatic, is_running, now) {
        let (recorded, seen) = after_look(&json!(true), seen_at(storage, store), None, now);
        if storage.swap(&login_key(store), &json!(true), recorded)? {
            keep_time(storage, store, seen)?;
        }
    }
    Ok(())
}

/// What a page in a look's window may say: whether its store shows the user as signed in.
pub fn reported_sign_in(store: &Store, host: &str, entry: &Entry) -> Option<bool> {
    let is_report = entry.kind == "storageSet" && entry.key == login_key(store) && pages::may_write(host, &entry.key, &entry.value);
    entry.value.as_bool().filter(|_| is_report)
}

#[derive(Default)]
pub struct SignIns {
    /// The stores this run heard from, by id.
    proven: BTreeSet<&'static str>,
    /// Those still to look at. None until upstream is done.
    due: Option<VecDeque<&'static Store>>,
    open: Option<Look>,
    /// Those a look found signed out.
    pub signed_out: Vec<&'static str>,
}

struct Look {
    store: &'static Store,
    /// None: Fab's, which is a request of the background's.
    window: Option<u64>,
    since: Instant,
    probed_at: Option<Instant>,
    answer: Option<bool>,
}

impl SignIns {
    pub fn is_looking(&self) -> bool {
        self.due.is_some()
    }

    /// The store whose front page is open in that tab.
    pub fn store_in(&self, tab: u64) -> Option<&'static Store> {
        self.open.as_ref().filter(|look| look.window == Some(tab)).map(|look| look.store)
    }

    pub fn answer(&mut self, is_signed_in: bool) {
        if let Some(look) = &mut self.open {
            look.answer.get_or_insert(is_signed_in);
        }
    }

    /// Upstream records only a sign-in there, so its "signed out" is read from the answer itself.
    pub fn note_fetched(&mut self, host: &str, answer: &Value) {
        if host == fab::HOST && answer["status"] == 401 && self.open.as_ref().is_some_and(|look| look.store.platform == fab::FAB) {
            self.answer(false);
        }
    }
}

impl Host {
    /// Upstream's background or a store's page has written `key`.
    pub fn note_sign_in(&mut self, key: &str, is_signed_in: bool) {
        let Some(store) = UPSTREAM.stores.iter().find(|store| login_key(store) == key) else {
            return;
        };
        self.sign_ins.proven.insert(&store.id);
        if let Err(error) = note(&mut self.storage, store, is_signed_in, now_ms()) {
            let _ = writeln!(std::io::stderr(), "lootnap: could not save {SEEN_KEY}: {error}");
        }
    }

    /// Once upstream is done, in each turn of the run's loop. True: there is nothing left to look at.
    pub fn look_at_sign_ins(&mut self) -> bool {
        if self.sign_ins.due.is_none() {
            let due = self.sign_ins_to_look_at();
            if !due.is_empty() {
                // As at the end of a run. A look's page is never open beside another.
                self.close_all_tabs();
            }
            self.sign_ins.due = Some(due);
        }
        if self.renewal.is_some() {
            return false;
        }
        if self.sign_ins.open.is_some() {
            self.follow_look();
            return false;
        }
        match self.sign_ins.due.as_mut().and_then(VecDeque::pop_front) {
            Some(store) => {
                self.start_look(store);
                false
            }
            None => true,
        }
    }

    fn sign_ins_to_look_at(&self) -> VecDeque<&'static Store> {
        if self.is_for_one_game {
            return VecDeque::new();
        }
        let now = now_ms();
        let is_due = |store: &&Store| {
            let (recorded, is_proven) = (self.storage.get(&login_key(store)), self.sign_ins.proven.contains(store.id.as_str()));
            needs_look(store.is_switched_on(&self.storage), recorded, seen_at(&self.storage, store), is_proven, now)
        };
        let mut due: Vec<&Store> = UPSTREAM.stores.iter().filter(is_due).collect();
        // Last: upstream asks Fab again for a while when it does not answer, which would open its page beside the next store's.
        due.sort_by_key(|store| store.platform == fab::FAB);
        due.into()
    }

    fn start_look(&mut self, store: &'static Store) {
        let window = match page_to_open(store, &self.storage, now_ms()) {
            Some(page) => match self.open_window(page, "Lootnap", false, &store.registrations(), None, false) {
                Ok(id) => {
                    self.tabs.get_mut(&id).expect("the tab is open").is_look = true;
                    Some(id)
                }
                Err(_) => return self.end_look(store, None),
            },
            None if store.platform == fab::FAB => {
                self.eval_in_background("__lootnap.askFab()");
                None
            }
            // Prime Gaming's lookup records both answers, so it did not work. Or Steam is left alone.
            None => return self.record_look(store, None),
        };
        self.sign_ins.open = Some(Look { store, window, since: Instant::now(), probed_at: None, answer: None });
    }

    fn follow_look(&mut self) {
        let Some(look) = &mut self.sign_ins.open else {
            return;
        };
        // Upstream records Fab's "signed in" itself, and nothing had proved it before the look.
        let is_recorded = self.sign_ins.proven.contains(look.store.id.as_str());
        let answer = look.answer.or(self.storage.get(&login_key(look.store)).as_bool().filter(|_| is_recorded));
        // Closed, or its page crashed.
        let is_gone = look.window.is_some_and(|id| !self.tabs.contains_key(&id));
        if answer.is_some() || is_gone || look.since.elapsed() >= LOOK_TIMEOUT {
            let (store, window) = (look.store, look.window);
            self.sign_ins.open = None;
            if let Some(id) = window {
                self.close_tab(id);
            }
            return self.end_look(store, answer);
        }
        // Upstream's script gives up after 5 s, and Epic's header may take longer.
        if look.store.platform == attempts::EPIC && look.probed_at.is_none_or(|at| at.elapsed() >= PROBE_INTERVAL) {
            look.probed_at = Some(Instant::now());
            if let Some(id) = look.window {
                self.probe(id);
            }
        }
    }

    fn end_look(&mut self, store: &'static Store, answer: Option<bool>) {
        self.log.record(&Event::SignInChecked { store: store.platform.clone(), signed_in: answer });
        if answer == Some(false) && store.platform == attempts::EPIC && !self.is_renewal_tried {
            self.start_renewal(None);
        } else {
            self.record_look(store, answer);
        }
    }

    /// A renewal that a look started has failed.
    pub fn note_not_renewed(&mut self) {
        let epic = UPSTREAM.stores.iter().find(|store| store.platform == attempts::EPIC).expect("Epic is a store");
        self.record_look(epic, Some(false));
    }

    fn record_look(&mut self, store: &'static Store, answer: Option<bool>) {
        let key = login_key(store);
        let before = self.storage.get(&key).clone();
        let (recorded, seen) = after_look(&before, seen_at(&self.storage, store), answer, now_ms());
        if answer == Some(false) {
            self.sign_ins.signed_out.push(&store.platform);
        }
        let stored = if recorded == before { Ok(Value::Null) } else { self.store_for_page(&key, recorded) };
        if let Err(error) = stored.and_then(|_| keep_time(&mut self.storage, store, seen).map_err(|error| error.to_string())) {
            let _ = writeln!(std::io::stderr(), "lootnap: could not save {key}: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    fn store(id: &str) -> &'static Store {
        UPSTREAM.stores.iter().find(|store| store.id == id).unwrap()
    }

    fn storage(values: &[(&str, Value)]) -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        for (key, value) in values {
            storage.set(key, value.clone()).unwrap();
        }
        storage
    }

    #[test]
    fn a_sign_in_without_a_recent_proof_needs_a_look() {
        let old = Some(NOW - LOOK_AFTER_MS);
        assert!(needs_look(true, &json!(true), old, false, NOW));
        assert!(needs_look(true, &json!(true), None, false, NOW), "from before Lootnap kept the time");
        assert!(needs_look(true, &Value::Null, old, false, NOW), "an earlier look got no answer");
        assert!(needs_look(true, &json!(true), Some(NOW + HOUR_MS), false, NOW), "the clock was set back");
        assert!(!needs_look(true, &json!(true), Some(NOW - LOOK_AFTER_MS + 1), false, NOW));
        assert!(!needs_look(false, &json!(true), old, false, NOW), "switched off");
        assert!(!needs_look(true, &json!(false), old, false, NOW), "known already");
        assert!(!needs_look(true, &json!(true), old, true, NOW), "this run heard from it");
        assert!(!needs_look(true, &Value::Null, None, false, NOW), "nobody ever signed in there");
    }

    #[test]
    fn a_looks_answer_is_recorded_and_none_is_no_sign_out() {
        let young = Some(NOW - BELIEVED_MS + 1);
        let old = Some(NOW - BELIEVED_MS);
        for (recorded, seen) in [(json!(true), young), (json!(true), None), (Value::Null, old)] {
            assert_eq!(after_look(&recorded, seen, Some(true), NOW), (json!(true), Some(NOW)));
            assert_eq!(after_look(&recorded, seen, Some(false), NOW), (json!(false), None));
        }
        assert_eq!(after_look(&json!(true), young, None, NOW), (json!(true), young));
        assert_eq!(after_look(&Value::Null, young, None, NOW), (Value::Null, young));
        assert_eq!(after_look(&json!(true), old, None, NOW), (Value::Null, old));
    }

    #[test]
    fn a_sign_in_nobody_knows_any_more_is_looked_at_again() {
        let (recorded, seen) = after_look(&json!(true), None, None, NOW);
        assert_eq!(recorded, Value::Null);
        assert!(needs_look(true, &recorded, seen, false, NOW));
    }

    #[test]
    fn a_stores_word_is_kept_with_its_time() {
        let mut storage = storage(&[]);
        note(&mut storage, store("gog"), false, NOW).unwrap();
        assert_eq!(storage.get(SEEN_KEY), &Value::Null);
        note(&mut storage, store("epic"), true, NOW).unwrap();
        note(&mut storage, store("gog"), true, NOW + 1).unwrap();
        note(&mut storage, store("epic"), true, NOW + 2).unwrap();
        assert_eq!(storage.get(SEEN_KEY), &json!({ "epic": NOW + 2, "gog": NOW + 1 }));
        note(&mut storage, store("epic"), false, NOW + 3).unwrap();
        assert_eq!(storage.get(SEEN_KEY), &json!({ "gog": NOW + 1 }));
    }

    #[test]
    fn a_looks_page_may_only_write_its_own_stores_sign_in() {
        let report = |id: &str, host: &str, kind: &str, key: &str, value: Value| {
            let entry = json!({ "page": "a", "id": 1, "url": "", "kind": kind, "key": key, "value": value });
            reported_sign_in(store(id), host, &serde_json::from_value(entry).unwrap())
        };
        let gog = |kind: &str, key: &str, value: Value| report("gog", "www.gog.com", kind, key, value);
        assert_eq!(gog("storageSet", "local:gogLoggedIn", json!(true)), Some(true));
        assert_eq!(gog("storageSet", "local:gogLoggedIn", json!(false)), Some(false));
        assert_eq!(gog("storageSet", "local:gogLoggedIn", json!("true")), None);
        assert_eq!(gog("storageSet", "local:gogLoggedIn", Value::Null), None);
        assert_eq!(gog("message", "local:gogLoggedIn", json!(true)), None);
        assert_eq!(gog("storageGet", "local:gogLoggedIn", json!(true)), None);
        for (key, value) in [("local:gogGames", json!([])), ("local:counter", json!(1)), ("local:primeGamingLoggedIn", json!(true)), (SEEN_KEY, json!(true))] {
            assert_eq!(gog("storageSet", key, value), None, "{key}");
        }
        assert_eq!(report("gog", "store.epicgames.com", "storageSet", "local:gogLoggedIn", json!(true)), None);
        assert_eq!(report("gog", "store.epicgames.com", "storageSet", "local:epicLoggedIn", json!(true)), None, "not the store looked at");
    }

    #[test]
    fn signed_in_is_not_believed_for_good_while_no_run_comes() {
        let old = NOW - BELIEVED_MS;
        let stored = |login: Value, seen: Value| storage(&[("local:epicLoggedIn", login), (SEEN_KEY, seen)]);
        let ids = |storage: &Storage, is_automatic, is_running| -> Vec<&str> {
            outdated(storage, is_automatic, is_running, NOW).into_iter().map(|store| store.id.as_str()).collect()
        };
        let epic = stored(json!(true), json!({ "epic": old }));
        assert_eq!(ids(&epic, false, false), ["epic"]);
        assert_eq!(ids(&epic, true, false), [""; 0], "a run comes by itself");
        assert_eq!(ids(&epic, false, true), [""; 0], "it may just be finding out");
        assert_eq!(ids(&stored(json!(true), json!({ "epic": old + 1 })), false, false), [""; 0]);
        assert_eq!(ids(&stored(json!(true), json!({ "gog": NOW })), false, false), ["epic"], "from before Lootnap kept the time");
        for login in [json!(false), Value::Null] {
            assert_eq!(ids(&stored(login, json!({ "epic": old })), false, false), [""; 0]);
        }
    }

    #[test]
    fn an_outdated_sign_in_is_not_known_any_more() {
        let mut storage = storage(&[("local:epicLoggedIn", json!(true)), ("local:gogLoggedIn", json!(true)), (SEEN_KEY, json!({ "gog": NOW }))]);
        forget_outdated(&mut storage, false, false, NOW).unwrap();
        assert_eq!((storage.get("local:epicLoggedIn"), storage.get("local:gogLoggedIn")), (&Value::Null, &json!(true)));
        assert!(needs_look(true, storage.get("local:epicLoggedIn"), seen_at(&storage, store("epic")), false, NOW), "by the next run there is");
    }

    #[test]
    fn a_looks_page_has_a_script_that_says_whether_the_user_is_signed_in() {
        let with_page: Vec<&str> = UPSTREAM.stores.iter().filter(|store| front_page(store).is_some()).map(|store| store.id.as_str()).collect();
        assert_eq!(with_page, ["epic", "steam", "gog", "indiegala"]);
        for store in UPSTREAM.stores.iter().filter(|store| front_page(store).is_some()) {
            let host = crate::upstream::store_host(front_page(store).unwrap()).unwrap();
            assert!(pages::may_write(&host, &login_key(store), &json!(false)), "{host}");
        }
    }

    #[test]
    fn no_look_opens_steam_while_upstream_leaves_it_alone() {
        let page = |id: &str, refused_at: Value| page_to_open(store(id), &storage(&[(STEAM_REFUSED_KEY, refused_at)]), NOW);
        let ago = |ms: u64| json!(attempts::format_utc(NOW - ms));
        assert_eq!(page("steam", ago(0)), None, "refused in this very run");
        assert_eq!(page("steam", ago(STEAM_REST_MS - 1)), None);
        assert_eq!(page("gog", ago(0)), front_page(store("gog")), "Steam's alone");
        for no_rest in [ago(STEAM_REST_MS), json!(attempts::format_utc(NOW + 1)), json!("yesterday"), json!(NOW), Value::Null] {
            assert_eq!(page("steam", no_rest.clone()), front_page(store("steam")), "{no_rest}");
        }
    }

    #[test]
    fn upstream_still_leaves_steam_alone_as_lootnap_has_it() {
        let upstream = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/steamGames.ts");
        let key = STEAM_REFUSED_KEY.strip_prefix("local:").unwrap();
        assert!(upstream.contains(&format!("STEAM_REFUSED_AT_KEY = \"{key}\";")));
        assert_eq!(STEAM_REST_MS, 23 * 60 * 60_000);
        assert!(upstream.contains("STEAM_REFUSAL_PAUSE_MS = 23 * 60 * 60_000;"));
        assert!(upstream.contains("return age >= 0 && age < STEAM_REFUSAL_PAUSE_MS ?"));
    }

    #[test]
    fn a_store_that_is_off_is_not_believed_for_good_though_runs_come() {
        let old = json!({ "epic": NOW - BELIEVED_MS, "gog": NOW - BELIEVED_MS });
        let with_gog = |is_on: bool, seen: &Value| {
            storage(&[("local:epicLoggedIn", json!(true)), ("local:gogLoggedIn", json!(true)), ("local:gogCheck", json!(is_on)), (SEEN_KEY, seen.clone())])
        };
        let ids = |storage: &Storage, is_running| -> Vec<&str> {
            outdated(storage, true, is_running, NOW).into_iter().map(|store| store.id.as_str()).collect()
        };
        assert_eq!(ids(&with_gog(false, &old), false), ["gog"], "Epic is on, so a run looks there");
        assert_eq!(ids(&with_gog(true, &old), false), [""; 0]);
        assert_eq!(ids(&with_gog(false, &old), true), [""; 0], "something runs");
        assert_eq!(ids(&with_gog(false, &json!({ "gog": NOW - BELIEVED_MS + 1 })), false), [""; 0]);
    }

    #[test]
    fn upstream_still_asks_fab_as_lootnap_has_it_do() {
        let page = include_str!("../../page/background.ts");
        let known = page.split_once("{ __lootnap: {").unwrap().1.split_once('}').unwrap().0;
        assert!(known.split(',').any(|name| name.trim() == "askFab"));
        assert!(page.contains("background.recheckFabSignIn(null)"));
        let upstream = include_str!("../../upstream/wxt-dev-wxt/entrypoints/background.ts");
        assert!(upstream.contains("async recheckFabSignIn(uid: string | null)"));
        assert!(upstream.contains("if (response.status === 200) await recordLoginState(Platforms.Fab, true);"));
        let urls = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/fabGiveaway.ts");
        assert!(urls.contains("// Signed in it answers 200, signed out 401."));
    }
}
