//! What the schedule has to get right with an alarm upstream sets days ahead, for the moment an announced Epic game unlocks.

use super::*;

const HOUR: u64 = 60 * MINUTE_MS;
const DAY: u64 = 24 * HOUR;
const NOW: u64 = 1_800_000_000_000;

fn alarm(name: &str, at: u64, period_in_minutes: Option<f64>) -> Alarm {
    Alarm { name: name.into(), scheduled_time: at as f64, period_in_minutes }
}

/// Epic announces a game a week or two before it is free.
#[test]
fn an_announced_game_starts_no_run_before_it_unlocks() {
    for days in [2, 6, 13] {
        let alarms = [alarm("checkFreeGames", NOW + 5 * HOUR, Some(360.0)), alarm("epicUnlock", NOW + days * DAY, None)];
        assert!(!is_run_due(&alarms, false, None, NOW), "{days} days ahead");
        assert!(is_run_due(&alarms[1..], false, None, NOW + days * DAY), "{days} days ahead, once it unlocks");
    }
}

#[test]
fn the_menu_names_the_check_that_comes_first() {
    let unlock = alarm("epicUnlock", NOW + 6 * DAY, None);
    let check = alarm("checkFreeGames", NOW + 5 * HOUR, Some(360.0));
    assert_eq!(next_check(&[unlock, check.clone()], false, None, NOW), next_check(&[check], false, None, NOW));
}

/// The clock was ahead by months when the alarm was set, and is right now.
#[test]
fn an_unlock_set_by_a_wrong_clock_does_not_wait_for_months() {
    assert!(is_run_due(&[alarm("epicUnlock", NOW + 90 * DAY, None)], false, None, NOW));
}

/// The run that an unlock started uses up its alarm, and not the one set during that run for the next game.
#[test]
fn after_an_unlock_the_next_ones_alarm_stays() {
    let fired = alarm("epicUnlock", NOW, None);
    let next = alarm("epicUnlock", NOW + 6 * DAY, None);
    assert_eq!(after_run(vec![next.clone()], &[fired], false, NOW + 5 * MINUTE_MS), [next]);
}
