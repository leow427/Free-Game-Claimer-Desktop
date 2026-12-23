//! When the next quiet run is due. Upstream's background sets its alarms as in a browser; they are kept in storage
//! and read against the wall clock, so a time missed asleep or switched off is due at once. Upstream then decides
//! whether there is anything to do. Times are Unix milliseconds.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::storage::Storage;

pub const ALARMS_KEY: &str = "fgcd:alarms";
const MINUTE_MS: u64 = 60_000;
/// Between two runs the tray starts by itself, so one that keeps failing is not started over and over.
const MIN_GAP_MS: u64 = 15 * MINUTE_MS;
/// No alarm of upstream's that fires once is set further ahead.
const MAX_AHEAD_MS: u64 = 24 * 60 * MINUTE_MS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Alarm {
    pub name: String,
    pub scheduled_time: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_in_minutes: Option<f64>,
}

impl Alarm {
    fn period_ms(&self) -> Option<u64> {
        self.period_in_minutes.map(|minutes| (minutes * MINUTE_MS as f64) as u64)
    }

    pub fn is_due(&self, now: u64) -> bool {
        let at = self.scheduled_time as u64;
        // Further ahead than it can have been set: the clock was set back.
        at <= now || at - now > self.period_ms().unwrap_or(MAX_AHEAD_MS)
    }
}

pub fn alarms(stored: &Value) -> Vec<Alarm> {
    serde_json::from_value(stored.clone()).unwrap_or_default()
}

pub fn alarm(storage: &Storage, name: &str) -> Option<Alarm> {
    alarms(storage.get(ALARMS_KEY)).into_iter().find(|alarm| alarm.name == name)
}

/// The stored alarms with `alarm` in place of the one of its name.
pub fn with_alarm(storage: &Storage, alarm: Alarm) -> Value {
    let mut alarms = others(storage, &alarm.name);
    alarms.push(alarm);
    json!(alarms)
}

pub fn without_alarm(storage: &Storage, name: &str) -> Value {
    json!(others(storage, name))
}

fn others(storage: &Storage, name: &str) -> Vec<Alarm> {
    alarms(storage.get(ALARMS_KEY)).into_iter().filter(|alarm| alarm.name != name).collect()
}

/// "Once a day at": upstream looks every hour, on the hour. Its `hasClaimHour`: an hour chosen earlier stays stored
/// under the other schedules and means nothing there; no schedule stored is once a day.
pub fn is_on_the_hour(storage: &Storage) -> bool {
    let is_daily = storage.get("local:claimFrequency").as_str().is_none_or(|frequency| ["", "daily"].contains(&frequency));
    is_daily && storage.get("local:claimHour").as_u64().is_some_and(|hour| hour < 24)
}

/// After the run the due alarms started. Each of upstream's alarms makes the same check and its interval counts from
/// the last one, so whichever fired, all that repeat are set from now: one that comes early is skipped, and the
/// check waits for another whole interval. One that fired and does not repeat is gone. `is_on_the_hour`: a repeating
/// one keeps its minute.
// shortcut: with an hour chosen a webview starts every hour only for upstream to say "not yet", compare the hour here
// once Rust knows the local time.
pub fn after_run(mut alarms: Vec<Alarm>, fired: &[Alarm], is_on_the_hour: bool, now: u64) -> Vec<Alarm> {
    if fired.is_empty() {
        return alarms;
    }
    alarms.retain(|alarm| alarm.period_in_minutes.is_some() || !fired.contains(alarm));
    for alarm in &mut alarms {
        if let Some(period) = alarm.period_ms().filter(|period| *period > 0) {
            // Also when its time is still to come: another alarm, or a switch of Auto-claim, started this run.
            let past = if is_on_the_hour { (now as i64 - alarm.scheduled_time as i64).rem_euclid(period as i64) as u64 } else { 0 };
            alarm.scheduled_time = (now - past + period) as f64;
        }
    }
    alarms
}

/// `last_start`: when the tray last started a quiet run. `at_start_only`: upstream's "on browser start", for which it
/// sets no alarm that repeats; FGCD's own start counts as the browser's.
pub fn is_run_due(alarms: &[Alarm], at_start_only: bool, last_start: Option<u64>, now: u64) -> bool {
    let had_a_rest = last_start.is_none_or(|start| now < start || now - start >= MIN_GAP_MS);
    // No alarms at all: upstream's background has never run, and sets them when it does.
    let is_first = if at_start_only { last_start.is_none() } else { alarms.is_empty() };
    had_a_rest && (is_first || alarms.iter().any(|alarm| alarm.is_due(now)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 60 * MINUTE_MS;
    const NOW: u64 = 1_800_000_000_000;

    fn alarm(name: &str, at: u64, period_in_minutes: Option<f64>) -> Alarm {
        Alarm { name: name.into(), scheduled_time: at as f64, period_in_minutes }
    }

    #[test]
    fn due_at_its_time_and_after_a_night_asleep() {
        let alarms = [alarm("checkFreeGames", NOW, Some(360.0))];
        assert!(!is_run_due(&alarms, false, None, NOW - 1));
        assert!(is_run_due(&alarms, false, None, NOW));
        assert!(is_run_due(&alarms, false, None, NOW + 9 * HOUR));
    }

    #[test]
    fn a_clock_set_back_does_not_stop_the_runs() {
        assert!(is_run_due(&[alarm("checkFreeGames", NOW + 30 * 24 * HOUR, Some(360.0))], false, None, NOW));
        assert!(is_run_due(&[alarm("firstClaim", NOW + 30 * 24 * HOUR, None)], false, None, NOW));
        assert!(!is_run_due(&[alarm("firstClaim", NOW + HOUR / 2, None)], false, None, NOW));
        assert!(is_run_due(&[], false, Some(NOW + HOUR), NOW));
    }

    #[test]
    fn a_failing_run_is_not_started_over_and_over() {
        let alarms = [alarm("checkFreeGames", NOW, Some(360.0))];
        assert!(!is_run_due(&alarms, false, Some(NOW), NOW + MIN_GAP_MS - 1));
        assert!(is_run_due(&alarms, false, Some(NOW), NOW + MIN_GAP_MS));
        assert!(is_run_due(&[], false, None, NOW), "never ran");
    }

    #[test]
    fn after_a_run_repeating_alarms_are_set_again_and_others_gone() {
        let daily = alarm("checkFreeGames", NOW, Some(360.0));
        let first = alarm("firstClaim", NOW, None);
        // Set again by upstream during the run, so it is not the one that fired.
        let retry = alarm("retryAfterOffline", NOW + HOUR, None);
        let left = after_run(vec![daily.clone(), first.clone(), retry.clone()], &[daily, first], false, NOW + MINUTE_MS);
        assert_eq!(left, [alarm("checkFreeGames", NOW + MINUTE_MS + 6 * HOUR, Some(360.0)), retry]);
    }

    #[test]
    fn a_run_another_alarm_started_moves_the_repeating_one_too() {
        let check = alarm("checkFreeGames", NOW + 5 * HOUR, Some(360.0));
        for name in ["firstClaim", "retryAfterOffline"] {
            let once = alarm(name, NOW, None);
            let left = after_run(vec![check.clone(), once.clone()], &[once], false, NOW + MINUTE_MS);
            assert_eq!(left, [alarm("checkFreeGames", NOW + MINUTE_MS + 6 * HOUR, Some(360.0))]);
        }
        assert_eq!(after_run(vec![check.clone()], &[], false, NOW), [check], "no alarm started it");
    }

    #[test]
    fn an_hourly_look_stays_on_the_hour() {
        let look = alarm("checkFreeGames", NOW, Some(60.0));
        let left = after_run(vec![look.clone()], std::slice::from_ref(&look), true, NOW + 2 * HOUR + MINUTE_MS);
        assert_eq!(left, [alarm("checkFreeGames", NOW + 3 * HOUR, Some(60.0))]);
        let retry = alarm("retryAfterOffline", NOW + 15 * MINUTE_MS, None);
        let next = alarm("checkFreeGames", NOW + HOUR, Some(60.0));
        let left = after_run(vec![next.clone(), retry.clone()], &[retry], true, NOW + 17 * MINUTE_MS);
        assert_eq!(left, [next], "a retry in between does not move it");
    }

    fn storage(frequency: Value, hour: Value) -> Storage {
        let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set("local:claimFrequency", frequency).unwrap();
        storage.set("local:claimHour", hour).unwrap();
        storage
    }

    #[test]
    fn a_chosen_hour_counts_only_once_a_day() {
        for frequency in [json!("daily"), Value::Null] {
            assert!(is_on_the_hour(&storage(frequency.clone(), json!(18))));
            for hour in [Value::Null, json!(24), json!("18")] {
                assert!(!is_on_the_hour(&storage(frequency.clone(), hour)));
            }
        }
        for frequency in ["hourly", "every_6_hours", "every_12_hours", "browser_start"] {
            assert!(!is_on_the_hour(&storage(json!(frequency), json!(18))), "{frequency}");
        }
    }

    #[test]
    fn a_left_over_hour_skips_no_check() {
        for (frequency, hours) in [("hourly", 1), ("every_6_hours", 6), ("every_12_hours", 12)] {
            let storage = storage(json!(frequency), json!(18));
            let mut check = alarm("checkFreeGames", NOW, Some(hours as f64 * 60.0));
            for _ in 0..5 {
                // The tray starts the run a little late, and upstream notes the time once its page is there.
                let last_opened = check.scheduled_time as u64 + 7_000;
                let ended = last_opened + 2 * MINUTE_MS;
                let left = after_run(vec![check.clone()], std::slice::from_ref(&check), is_on_the_hour(&storage), ended);
                check = left[0].clone();
                assert!(check.scheduled_time as u64 - last_opened >= hours * HOUR, "{frequency}: upstream would skip it");
            }
        }
    }

    #[test]
    fn setting_or_clearing_an_alarm_leaves_the_others() {
        let mut storage = storage(Value::Null, Value::Null);
        for at in [NOW, NOW + HOUR] {
            for name in ["checkFreeGames", "firstClaim"] {
                storage.update(ALARMS_KEY, |stored| with_alarm(stored, alarm(name, at, None))).unwrap();
            }
        }
        let first = alarm("firstClaim", NOW + HOUR, None);
        assert_eq!(alarms(storage.get(ALARMS_KEY)), [alarm("checkFreeGames", NOW + HOUR, None), first.clone()]);
        storage.update(ALARMS_KEY, |stored| without_alarm(stored, "checkFreeGames")).unwrap();
        assert_eq!(alarms(storage.get(ALARMS_KEY)), [first]);
    }

    #[test]
    fn at_start_only_runs_once_and_for_a_one_time_alarm() {
        assert!(is_run_due(&[], true, None, NOW));
        assert!(!is_run_due(&[], true, Some(NOW - 9 * HOUR), NOW));
        assert!(is_run_due(&[alarm("retryAfterOffline", NOW, None)], true, Some(NOW - 9 * HOUR), NOW));
    }

    #[test]
    fn stored_alarms_are_read_back_and_anything_else_is_none() {
        let set = vec![alarm("checkFreeGames", NOW, Some(360.0)), alarm("firstClaim", NOW, None)];
        assert_eq!(alarms(&serde_json::to_value(&set).unwrap()), set);
        assert!(alarms(&json!("broken")).is_empty());
        assert!(alarms(&Value::Null).is_empty());
    }
}
