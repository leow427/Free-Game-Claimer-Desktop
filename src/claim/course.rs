//! The claim run that is going on, as storage has it for the tray: whether it claims something yet. One that is killed or crashes cannot say
//! so itself: what it leaves behind is found here and put right.

use std::io;

use serde_json::{Value, json};

use super::renewal::{self, EPIC_LOGIN_KEY};
use crate::attempts::parse_utc;
use crate::storage::{BADGE_KEY, Storage};

pub const RUN_KEY: &str = "lootnap:run";
/// Upstream's badge from the start of a run to its end.
const RUNNING_BADGE: &str = "…";
const PROGRESS_KEY: &str = "local:claimProgress";

/// Upstream's time of the last check that reached a store.
pub fn checked_at(storage: &Storage) -> Option<u64> {
    storage.get("local:lastCheckAt").as_str().and_then(parse_utc)
}

/// For the start of a run. The badge is kept, which upstream's own for a run is about to replace.
pub fn begun(storage: &Storage, now: u64) -> Value {
    let before = storage.get(RUN_KEY);
    let badge = Some(storage.get(BADGE_KEY)).filter(|badge| **badge != RUNNING_BADGE).unwrap_or(&before["badge"]);
    json!({ "startedAt": now, "badge": badge, "cutOffAt": last_sign(storage).or(cut_off_at(storage)) })
}

pub fn claiming(storage: &Storage) -> Value {
    let mut run = storage.get(RUN_KEY).clone();
    if run["startedAt"].is_u64() {
        run["isClaiming"] = json!(true);
    }
    run
}

pub fn is_claiming(storage: &Storage) -> bool {
    storage.get(RUN_KEY)["isClaiming"] == true
}

/// The game whose page the run has open for the user to go on in, as `Pending` names it. Empty for a page that is none of those games'.
pub fn waiting_game(storage: &Storage) -> Option<&str> {
    storage.get(RUN_KEY)["waits"].as_str()
}

/// For the run, once that is another one, or after `ask_to_show`.
pub fn waiting(storage: &Storage, game: Option<&str>) -> Value {
    let mut run = storage.get(RUN_KEY).clone();
    if run["startedAt"].is_u64() {
        run["waits"] = json!(game);
        run["isShowAsked"] = Value::Null;
    }
    run
}

/// For a click of the user's, who wants to go on in that page if it is one that `is_meant`. False: there is none.
pub fn ask_to_show(storage: &mut Storage, is_meant: impl Fn(&str) -> bool) -> io::Result<bool> {
    let mut is_asked = false;
    storage.update(RUN_KEY, |storage| {
        let mut run = storage.get(RUN_KEY).clone();
        is_asked = waiting_game(storage).is_some_and(is_meant);
        if is_asked {
            run["isShowAsked"] = json!(true);
        }
        run
    })?;
    Ok(is_asked)
}

pub fn is_show_asked(storage: &Storage) -> bool {
    storage.get(RUN_KEY)["isShowAsked"] == true
}

/// For the end of a run.
pub fn over(storage: &Storage) -> Value {
    cut_off_at(storage).map_or(Value::Null, |at| json!({ "cutOffAt": at }))
}

/// When the last run was going that did not get to its end.
pub fn cut_off_at(storage: &Storage) -> Option<u64> {
    storage.get(RUN_KEY)["cutOffAt"].as_u64()
}

/// The last that is known of the run that has not ended.
fn last_sign(storage: &Storage) -> Option<u64> {
    let started = storage.get(RUN_KEY)["startedAt"].as_u64()?;
    Some(checked_at(storage).map_or(started, |checked| checked.max(started)))
}

/// Once no run is going any more. `isClaiming` stays as it is: upstream puts right what it kept itself at its next start, and only if it
/// finds that set.
pub fn tidy(storage: &mut Storage) -> io::Result<()> {
    let Some(at) = last_sign(storage) else {
        return Ok(());
    };
    let badge = storage.get(RUN_KEY)["badge"].clone();
    storage.update(BADGE_KEY, |storage| if *storage.get(BADGE_KEY) == RUNNING_BADGE { badge } else { storage.get(BADGE_KEY).clone() })?;
    storage.set(PROGRESS_KEY, Value::Null)?;
    if renewal::is_signed_out(storage) {
        storage.swap(EPIC_LOGIN_KEY, &Value::Null, json!(false))?;
    }
    storage.set(RUN_KEY, json!({ "cutOffAt": at })).map(drop)
}

/// The run that began then died, maybe before it could store anything.
pub fn note_death(storage: &mut Storage, started: u64) -> io::Result<()> {
    if last_sign(storage).is_some() {
        return tidy(storage);
    }
    storage.set(RUN_KEY, json!({ "cutOffAt": started })).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attempts::format_utc;

    const NOW: u64 = 1_800_000_000_000;

    fn storage(values: &[(&str, Value)]) -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        for (key, value) in values {
            storage.set(key, value.clone()).unwrap();
        }
        storage
    }

    fn begin(storage: &mut Storage, now: u64) {
        let run = begun(storage, now);
        storage.set(RUN_KEY, run).unwrap();
        storage.set(BADGE_KEY, json!(RUNNING_BADGE)).unwrap();
    }

    #[test]
    fn a_run_that_was_cut_off_leaves_the_badge_from_before_it_and_no_progress() {
        let mut storage = storage(&[(BADGE_KEY, json!("!")), ("local:isClaiming", json!(true)), (PROGRESS_KEY, json!({ "current": 3, "total": 5 }))]);
        begin(&mut storage, NOW);
        tidy(&mut storage).unwrap();
        assert_eq!((storage.get(BADGE_KEY), storage.get(PROGRESS_KEY)), (&json!("!"), &Value::Null));
        assert_eq!(*storage.get("local:isClaiming"), true, "by which upstream tries the game again that it cut short");
        assert_eq!(cut_off_at(&storage), Some(NOW));
        begin(&mut storage, NOW + 1);
        storage.set(BADGE_KEY, json!("")).unwrap();
        tidy(&mut storage).unwrap();
        assert_eq!(*storage.get(BADGE_KEY), "", "the window was opened during it");
    }

    #[test]
    fn a_click_shows_the_page_that_waits_and_no_other() {
        let mut storage = storage(&[]);
        let tell = |storage: &mut Storage, game| {
            let run = waiting(storage, game);
            storage.set(RUN_KEY, run).unwrap();
        };
        assert!(!ask_to_show(&mut storage, |_| true).unwrap(), "nothing runs");
        begin(&mut storage, NOW);
        assert!(!ask_to_show(&mut storage, |_| true).unwrap(), "it waits for nobody");
        tell(&mut storage, Some("p/a"));
        assert!(!ask_to_show(&mut storage, |game| game == "p/b").unwrap() && !is_show_asked(&storage));
        assert!(ask_to_show(&mut storage, |game| game == "p/a").unwrap() && is_show_asked(&storage));
        tell(&mut storage, Some("p/a"));
        assert_eq!((waiting_game(&storage), is_show_asked(&storage)), (Some("p/a"), false), "shown, once for each click");
        assert!(ask_to_show(&mut storage, |_| true).unwrap(), "again, if it is behind another window by now");
        tell(&mut storage, None);
        assert_eq!((waiting_game(&storage), is_show_asked(&storage)), (None, false), "the captcha went away");

        tell(&mut storage, Some("p/a"));
        tidy(&mut storage).unwrap();
        assert_eq!(waiting_game(&storage), None, "the run was killed");
    }

    #[test]
    fn a_run_that_was_killed_while_a_page_was_to_find_out_leaves_epic_signed_out() {
        let left = |failed: Value| {
            let mut storage = storage(&[(EPIC_LOGIN_KEY, json!(false)), ("lootnap:epicRenewalsFailed", failed)]);
            begin(&mut storage, NOW);
            // Upstream's, right before it opens the page.
            storage.set(EPIC_LOGIN_KEY, Value::Null).unwrap();
            tidy(&mut storage).unwrap();
            storage.get(EPIC_LOGIN_KEY).clone()
        };
        assert_eq!(left(json!(1)), false, "or the user is told once more");
        assert_eq!(left(Value::Null), Value::Null, "nothing says that it is signed out");
    }

    #[test]
    fn a_run_that_ended_leaves_nothing() {
        let mut storage = storage(&[]);
        begin(&mut storage, NOW);
        let run = over(&storage);
        storage.set(RUN_KEY, run).unwrap();
        tidy(&mut storage).unwrap();
        assert_eq!((storage.get(RUN_KEY), cut_off_at(&storage)), (&Value::Null, None));
    }

    #[test]
    fn a_run_that_starts_after_one_that_was_cut_off_unseen_knows_its_badge() {
        let mut storage = storage(&[(BADGE_KEY, json!("!"))]);
        begin(&mut storage, NOW);
        storage.set("local:lastCheckAt", json!(format_utc(NOW + 60_000))).unwrap();
        begin(&mut storage, NOW + 120_000);
        assert_eq!(cut_off_at(&storage), Some(NOW + 60_000), "it was going until then at least");
        assert_eq!(over(&storage)["cutOffAt"], NOW + 60_000, "a run that asked no store does not make up for it");
        tidy(&mut storage).unwrap();
        assert_eq!(*storage.get(BADGE_KEY), "!");
    }

    #[test]
    fn a_run_claims_once_it_says_so() {
        let mut storage = storage(&[]);
        assert_eq!(claiming(&storage), Value::Null, "no run");
        begin(&mut storage, NOW);
        assert!(!is_claiming(&storage));
        let run = claiming(&storage);
        storage.set(RUN_KEY, run).unwrap();
        assert!(is_claiming(&storage));
        begin(&mut storage, NOW + 1);
        assert!(!is_claiming(&storage), "that was the one before");
    }

    #[test]
    fn a_run_that_died_before_it_stored_anything_is_known_too() {
        let mut storage = storage(&[]);
        note_death(&mut storage, NOW).unwrap();
        assert_eq!(cut_off_at(&storage), Some(NOW));
        begin(&mut storage, NOW + 1);
        note_death(&mut storage, NOW).unwrap();
        assert_eq!(cut_off_at(&storage), Some(NOW + 1));
    }
}
