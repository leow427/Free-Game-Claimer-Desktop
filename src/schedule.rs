//! When the next quiet run is due. Upstream's background sets its alarms as in a browser; they are kept in storage
//! and read against the wall clock, so a time missed asleep or switched off is due at once. Upstream then decides
//! whether there is anything to do. Times are Unix milliseconds.

#[cfg(test)]
mod acceptance;

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::container;
use crate::storage::{INSTALLED_KEY, Storage};

pub const ALARMS_KEY: &str = "lootnap:alarms";
const MINUTE_MS: u64 = 60_000;
/// Between two runs the tray starts by itself, so one that keeps failing is not started over and over.
const MIN_GAP_MS: u64 = 15 * MINUTE_MS;
/// When a check that failed comes again.
const RETRY_AFTER_MS: u64 = 60 * MINUTE_MS;
/// No alarm of upstream's that fires once is set further ahead, but for the one of an unlock: Epic announces a game a week or
/// two before.
const MAX_AHEAD_MS: u64 = 24 * 60 * MINUTE_MS;
const MAX_UNLOCK_AHEAD_MS: u64 = 31 * MAX_AHEAD_MS;
/// Upstream's, for the moment an announced Epic game is free.
const UNLOCK_ALARM: &str = "epicUnlock";
/// After a wake the network takes a while, and macOS may sleep again within seconds.
const AWAKE_FOR: Duration = Duration::from_secs(60);
/// In case macOS is wrong about the network.
const OFFLINE_LIMIT: Duration = Duration::from_secs(60 * 60);
const SLEPT_FOR: Duration = Duration::from_secs(10);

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

    fn is_unlock(&self) -> bool {
        self.name == UNLOCK_ALARM
    }

    pub fn is_due(&self, now: u64) -> bool {
        let at = self.scheduled_time as u64;
        // Further ahead than it can have been set: the clock was set back.
        at <= now || at - now > self.period_ms().unwrap_or(if self.is_unlock() { MAX_UNLOCK_AHEAD_MS } else { MAX_AHEAD_MS })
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

/// "Every day at": upstream looks every hour, on the hour. Its `hasClaimHour`: an hour chosen earlier stays stored
/// under the other schedules and means nothing there; no schedule stored is once a day.
pub fn is_on_the_hour(storage: &Storage) -> bool {
    chosen_hour(storage).is_some()
}

fn chosen_hour(storage: &Storage) -> Option<u64> {
    let is_daily = storage.get("local:claimFrequency").as_str().is_none_or(|frequency| ["", "daily"].contains(&frequency));
    storage.get("local:claimHour").as_u64().filter(|hour| is_daily && *hour < 24)
}

/// After the run the due alarms started. Each of upstream's alarms makes the same check and its interval counts from
/// the last one, so whichever fired, all that repeat are set from now: one that comes early is skipped, and the
/// check waits for another whole interval. Only an unlock's makes none once its game is no longer new, so by itself it
/// moves none (`used_up` has the others when it did). One that fired and does not repeat is gone. `is_on_the_hour`: a repeating
/// one keeps its minute.
// shortcut: with an hour chosen a webview starts every hour only for upstream to say "not yet", compare the hour here
// once Rust knows the local time.
pub fn after_run(mut alarms: Vec<Alarm>, fired: &[Alarm], is_on_the_hour: bool, now: u64) -> Vec<Alarm> {
    if fired.is_empty() {
        return alarms;
    }
    alarms.retain(|alarm| alarm.period_in_minutes.is_some() || !fired.contains(alarm));
    let was_check_due = fired.iter().any(|alarm| !alarm.is_unlock());
    for alarm in alarms.iter_mut().filter(|_| was_check_due) {
        if let Some(period) = alarm.period_ms().filter(|period| *period > 0) {
            // Also when its time is still to come: another alarm, or a switch of Auto-claim, started this run.
            let past = if is_on_the_hour { (now as i64 - alarm.scheduled_time as i64).rem_euclid(period as i64) as u64 } else { 0 };
            alarm.scheduled_time = (now - past + period) as f64;
        }
    }
    alarms
}

/// Which of `alarms` a run used up, `fired` being those that were due at its start. `is_counted`: it made the check all of
/// them ask for, but the one of an unlock still to come asks for another.
pub fn used_up(alarms: &[Alarm], fired: Vec<Alarm>, is_counted: bool) -> Vec<Alarm> {
    if !is_counted {
        return fired;
    }
    alarms.iter().filter(|alarm| !alarm.is_unlock() || fired.contains(alarm)).cloned().collect()
}

/// The same after a run that failed before upstream was done: the check is still due, but comes soon, not at once.
pub fn after_failed_run(alarms: Vec<Alarm>, fired: &[Alarm], is_on_the_hour: bool, now: u64) -> Vec<Alarm> {
    let mut alarms = after_run(alarms, fired, is_on_the_hour, now);
    for alarm in alarms.iter_mut().filter(|alarm| !fired.is_empty() && alarm.period_in_minutes.is_some()) {
        alarm.scheduled_time = alarm.scheduled_time.min((now + RETRY_AFTER_MS) as f64);
    }
    alarms
}

/// `last_start`: when the tray last started a quiet run, or tried to. `is_first`: see `is_first_due`.
pub fn is_run_due(alarms: &[Alarm], is_first: bool, last_start: Option<u64>, now: u64) -> bool {
    let had_a_rest = last_start.is_none_or(|start| now < start || now - start >= MIN_GAP_MS);
    had_a_rest && (is_first || alarms.iter().any(|alarm| alarm.is_due(now)))
}

/// Whether a run is due without an alarm. `is_start_checked`: a quiet run has run since Lootnap's start, which counts as the
/// browser's for upstream's "on browser start", for which it sets no alarm that repeats.
pub fn is_first_due(storage: &Storage, is_start_checked: bool) -> bool {
    if is_at_start_only(storage) { !is_start_checked } else { !has_run(storage) || alarms(storage.get(ALARMS_KEY)).is_empty() }
}

/// Whether upstream's background ever ran. The main window can set alarms before that.
fn has_run(storage: &Storage) -> bool {
    !storage.get(INSTALLED_KEY).is_null()
}

/// Since when a run that is due waits for a network. `since`: the same at the last look.
pub fn offline_since(is_waiting: bool, is_online: bool, since: Option<Instant>) -> Option<Instant> {
    (is_waiting && !is_online).then(|| since.unwrap_or_else(Instant::now))
}

/// Whether a run or an update check that is due may start now. `is_asked`: by the user. `awake_for`: since the last sleep,
/// none if there was none since Lootnap's start. `held_for`: how long it has been due without a network.
pub fn may_start(is_asked: bool, awake_for: Option<Duration>, is_online: bool, held_for: Duration) -> bool {
    is_asked || (awake_for.is_none_or(|awake| awake >= AWAKE_FOR) && (is_online || held_for >= OFFLINE_LIMIT))
}

/// A clock that stands still during sleep. `Instant` does on macOS and Linux (std uses CLOCK_UPTIME_RAW and CLOCK_MONOTONIC).
#[cfg(not(target_os = "windows"))]
pub fn awake_time() -> Duration {
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    START.elapsed()
}

#[cfg(target_os = "windows")]
pub fn awake_time() -> Duration {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryUnbiasedInterruptTime(time: *mut u64) -> i32;
    }
    let mut time = 0;
    // SAFETY: the number outlives the call, which fails for no other reason than a null pointer.
    unsafe { QueryUnbiasedInterruptTime(&mut time) };
    // It counts in steps of 100 nanoseconds.
    Duration::from_micros(time / 10)
}

/// Both clocks as they were at the last look.
pub struct Clocks {
    wall: u64,
    awake: Duration,
}

impl Clocks {
    pub fn new(now: u64) -> Clocks {
        Clocks { wall: now, awake: awake_time() }
    }

    /// Whether the computer has slept since the last look.
    pub fn have_slept(&mut self, now: u64) -> bool {
        let before = std::mem::replace(self, Clocks::new(now));
        has_slept(Duration::from_millis(now.saturating_sub(before.wall)), self.awake.saturating_sub(before.awake))
    }
}

/// Between two looks at both clocks: the steps of the wall clock and of `awake_time`.
fn has_slept(wall: Duration, awake: Duration) -> bool {
    wall.saturating_sub(awake) > SLEPT_FOR
}

#[cfg(target_os = "macos")]
pub fn is_online() -> bool {
    use std::ffi::c_void;
    use std::ptr::null;
    #[link(name = "SystemConfiguration", kind = "framework")]
    unsafe extern "C" {
        fn SCNetworkReachabilityCreateWithAddress(allocator: *const c_void, address: *const [u32; 4]) -> *const c_void;
        fn SCNetworkReachabilityGetFlags(target: *const c_void, flags: *mut u32) -> u8;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
    }
    // A sockaddr_in for 0.0.0.0, which stands for any network: its length, AF_INET, and zeros.
    let address = [u32::from_ne_bytes([16, 2, 0, 0]), 0, 0, 0];
    let mut flags = 0;
    // SAFETY: the address and the flags outlive the calls, and the target is released once, if there is one.
    let is_known = unsafe {
        let target = SCNetworkReachabilityCreateWithAddress(null(), &address);
        !target.is_null() && {
            let is_known = SCNetworkReachabilityGetFlags(target, &mut flags) != 0;
            CFRelease(target);
            is_known
        }
    };
    !is_known || is_reachable(flags)
}

#[cfg(target_os = "linux")]
pub fn is_online() -> bool {
    let read = |table: &str| std::fs::read_to_string(format!("/proc/net/{table}"));
    // Without the first table nothing is known. The second is missing where IPv6 is switched off.
    read("route").map_or(true, |ipv4| has_way_out(&ipv4, &read("ipv6_route").unwrap_or_default()))
}

/// Also true where only a virtual network of the computer's own is up: Windows then knows of a connection.
#[cfg(target_os = "windows")]
pub fn is_online() -> bool {
    #[link(name = "wininet")]
    unsafe extern "system" {
        fn InternetGetConnectedState(flags: *mut u32, reserved: u32) -> i32;
    }
    let mut flags = 0;
    // SAFETY: the flags outlive the call, and the second number has to be 0.
    unsafe { InternetGetConnectedState(&mut flags, 0) != 0 }
}

/// Whether one of Linux's routes leads to any address, as on every network that has the internet behind it.
#[cfg(any(target_os = "linux", test))]
fn has_way_out(ipv4: &str, ipv6: &str) -> bool {
    const UP: u32 = 0x1;
    const REJECT: u32 = 0x200;
    // The columns of the destination, its mask or length, and the flags.
    let has_default = |table: &str, [destination, mask, flags]: [usize; 3]| {
        table.lines().any(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let is_zero = |column: usize| fields.get(column).is_some_and(|field| field.bytes().all(|byte| byte == b'0'));
            let flags = fields.get(flags).and_then(|flags| u32::from_str_radix(flags, 16).ok()).unwrap_or_default();
            is_zero(destination) && is_zero(mask) && flags & (UP | REJECT) == UP
        })
    };
    has_default(ipv4, [1, 7, 3]) || has_default(ipv6, [0, 1, 8])
}

/// `flags`: SCNetworkReachabilityFlags.
#[cfg(any(target_os = "macos", test))]
fn is_reachable(flags: u32) -> bool {
    const REACHABLE: u32 = 1 << 1;
    const CONNECTION_REQUIRED: u32 = 1 << 2;
    flags & (REACHABLE | CONNECTION_REQUIRED) == REACHABLE
}

/// For the menu and the window.
pub fn next_check_line(storage: &Storage, is_online: bool, now: u64) -> String {
    let alarms = if has_run(storage) { alarms(storage.get(ALARMS_KEY)) } else { Vec::new() };
    line_at(alarms, is_at_start_only(storage), chosen_hour(storage), is_online, local_minute(), now)
}

/// `minute`: how many of the day have passed where the user is.
fn line_at(mut alarms: Vec<Alarm>, at_start_only: bool, mut chosen_hour: Option<u64>, is_online: bool, minute: u64, now: u64) -> String {
    const DAY: u64 = 24 * 60;
    if let Some(hour) = chosen_hour {
        let wait = (hour * 60 + DAY - minute % DAY) % DAY * MINUTE_MS;
        let is_first = |alarm: &Alarm| alarm.is_unlock() && (alarm.is_due(now) || (alarm.scheduled_time as u64) < now + wait);
        if alarms.iter().any(is_first) {
            alarms.retain(|alarm| alarm.period_in_minutes.is_none());
            chosen_hour = None;
        }
    }
    let line = next_check(&alarms, at_start_only, chosen_hour, now);
    if line == SOON && !is_online { offline_line(container::is_inside()).into() } else { line }
}

/// The local time of day, in minutes.
#[cfg(unix)]
fn local_minute() -> u64 {
    use std::ffi::{c_int, c_long};
    // <time.h>: more of them than any system's `tm` has room for. It starts with the second, the minute and the hour.
    type Tm = [c_long; 16];
    unsafe extern "C" {
        fn time(time: *mut i64) -> i64;
        fn localtime_r(time: *const i64, tm: *mut Tm) -> *mut Tm;
    }
    let mut tm: Tm = [0; 16];
    // SAFETY: both pointers are to values that outlive the calls, and `tm` is larger and as well aligned as the system's.
    let numbers = unsafe {
        let now = time(std::ptr::null_mut());
        localtime_r(&now, &mut tm);
        *tm.as_ptr().cast::<[c_int; 3]>()
    };
    (numbers[2] * 60 + numbers[1]).try_into().unwrap_or(0)
}

#[cfg(windows)]
fn local_minute() -> u64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut [u16; 8]);
    }
    let mut time = [0; 8];
    // SAFETY: a SYSTEMTIME is eight numbers of 16 bits, and this one outlives the call.
    unsafe { GetLocalTime(&mut time) };
    u64::from(time[4]) * 60 + u64::from(time[5])
}

const SOON: &str = "Next check within the hour";

/// A server's is read on other computers, which do have it.
pub fn offline_line(is_server: bool) -> &'static str {
    if is_server { "The next check waits until the server has internet" } else { "The next check waits for the internet" }
}

pub fn is_at_start_only(storage: &Storage) -> bool {
    *storage.get("local:claimFrequency") == "browser_start"
}

/// In whole hours, so that the menu is rarely built again. `chosen_hour`: with one, the alarm that repeats only looks
/// whether it is that hour yet. An unlock's is left out then: `line_at` knows when it comes before that hour.
fn next_check(alarms: &[Alarm], at_start_only: bool, chosen_hour: Option<u64>, now: u64) -> String {
    const HOUR_MS: u64 = 60 * MINUTE_MS;
    let next = alarms
        .iter()
        .filter(|alarm| chosen_hour.is_none() || alarm.period_in_minutes.is_none() && !alarm.is_unlock())
        .map(|alarm| if alarm.is_due(now) { 0 } else { alarm.scheduled_time as u64 - now })
        .min();
    match (next, chosen_hour) {
        (Some(wait), _) if wait >= HOUR_MS => {
            let hours = (wait + HOUR_MS / 2) / HOUR_MS;
            format!("Next check in about {hours} hour{}", if hours == 1 { "" } else { "s" })
        }
        (None, Some(hour)) if !alarms.is_empty() => format!("Next check at {hour}:00"),
        (None, _) if at_start_only => "Next check when Lootnap starts".into(),
        _ => SOON.into(),
    }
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
    fn linux_is_online_with_a_route_to_anywhere() {
        const HEAD: &str = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n";
        const DOCKER: &str = "docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\n";
        const DEFAULT: &str = "enp5s0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n";
        let zeros = "0".repeat(32);
        let ipv6 = |flags: &str, device: &str| format!("{zeros} 00 {zeros} 00 {zeros} ffffffff 00000001 00000000 {flags} {device}\n");
        // Linux always has this one.
        let none = ipv6("00200200", "lo");
        assert!(!has_way_out(HEAD, &none));
        assert!(!has_way_out(&format!("{HEAD}{DOCKER}"), &none), "a network of its own");
        assert!(has_way_out(&format!("{HEAD}{DOCKER}{DEFAULT}"), &none));
        assert!(has_way_out(HEAD, &(none + &ipv6("00450003", "enp5s0"))), "IPv6 only");
    }

    #[test]
    fn due_at_its_time_and_after_a_night_asleep() {
        let alarms = [alarm("checkFreeGames", NOW, Some(360.0))];
        assert!(!is_run_due(&alarms, false, None, NOW - 1));
        assert!(is_run_due(&alarms, false, None, NOW));
        assert!(is_run_due(&alarms, false, None, NOW + 9 * HOUR));
    }

    const AN_HOUR: Duration = Duration::from_secs(60 * 60);
    const A_MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn a_run_waits_until_the_computer_is_awake_and_online() {
        assert!(may_start(false, None, true, Duration::ZERO), "Lootnap just started");
        assert!(may_start(false, Some(A_MINUTE), true, Duration::ZERO), "awake long enough");
        assert!(!may_start(false, Some(A_MINUTE - Duration::from_secs(1)), true, Duration::ZERO), "just woken");
        assert!(!may_start(false, None, false, AN_HOUR - Duration::from_secs(1)), "no network");
        assert!(may_start(false, None, false, AN_HOUR), "no network for an hour");
        assert!(!may_start(false, Some(Duration::ZERO), false, AN_HOUR), "just woken, and no network for an hour");
        assert!(may_start(true, Some(Duration::ZERO), false, Duration::ZERO), "asked by the user");
    }

    #[test]
    fn a_jump_of_the_clock_is_a_sleep() {
        let tick = Duration::from_secs(5);
        assert!(!has_slept(tick, tick));
        assert!(!has_slept(tick + Duration::from_secs(10), tick));
        assert!(has_slept(tick + Duration::from_secs(11), tick));
        assert!(!has_slept(Duration::ZERO, tick), "the clock was set back");
    }

    #[test]
    fn the_clock_for_it_goes_on_while_the_computer_is_awake() {
        let before = awake_time();
        std::thread::sleep(Duration::from_millis(60));
        let step = awake_time() - before;
        assert!(step >= Duration::from_millis(40) && step < Duration::from_secs(10), "{step:?}");
    }

    #[test]
    fn a_network_that_must_be_dialled_first_is_none() {
        assert!(is_reachable(0b10));
        assert!(!is_reachable(0));
        assert!(!is_reachable(0b110));
    }

    #[test]
    fn the_next_check_is_told_in_whole_hours() {
        let after = |ms: u64| next_check(&[alarm("checkFreeGames", NOW + ms, Some(360.0))], false, None, NOW);
        assert_eq!(after(0), "Next check within the hour");
        assert_eq!(after(HOUR - 1), "Next check within the hour");
        assert_eq!(after(HOUR), "Next check in about 1 hour");
        assert_eq!(after(4 * HOUR - MINUTE_MS), "Next check in about 4 hours");
        assert_eq!(after(4 * HOUR + MINUTE_MS), "Next check in about 4 hours");
        assert_eq!(after(30 * 24 * HOUR), "Next check within the hour", "the clock was set back, so it is due");
        assert_eq!(next_check(&[], false, None, NOW), "Next check within the hour", "never ran");
        let soonest = [alarm("checkFreeGames", NOW + 6 * HOUR, Some(360.0)), alarm("firstClaim", NOW + 2 * HOUR, None)];
        assert_eq!(next_check(&soonest, false, None, NOW), "Next check in about 2 hours");
    }

    #[test]
    fn the_next_check_may_be_at_a_start_or_a_chosen_hour() {
        let retry = alarm("retryAfterOffline", NOW + 2 * HOUR, None);
        assert_eq!(next_check(&[], true, None, NOW), "Next check when Lootnap starts");
        assert_eq!(next_check(std::slice::from_ref(&retry), true, None, NOW), "Next check in about 2 hours");
        // Upstream looks every hour then, only to see whether it is time.
        let look = alarm("checkFreeGames", NOW + HOUR / 2, Some(60.0));
        assert_eq!(next_check(std::slice::from_ref(&look), false, Some(18), NOW), "Next check at 18:00");
        assert_eq!(next_check(&[look, retry], false, Some(18), NOW), "Next check in about 2 hours");
    }

    #[test]
    fn a_clock_set_back_does_not_stop_the_runs() {
        assert!(is_run_due(&[alarm("checkFreeGames", NOW + 30 * 24 * HOUR, Some(360.0))], false, None, NOW));
        assert!(is_run_due(&[alarm("firstClaim", NOW + 30 * 24 * HOUR, None)], false, None, NOW));
        assert!(!is_run_due(&[alarm("firstClaim", NOW + HOUR / 2, None)], false, None, NOW));
        assert!(is_run_due(&[], true, Some(NOW + HOUR), NOW));
    }

    #[test]
    fn a_failing_run_is_not_started_over_and_over() {
        let alarms = [alarm("checkFreeGames", NOW, Some(360.0))];
        assert!(!is_run_due(&alarms, false, Some(NOW), NOW + MIN_GAP_MS - 1));
        assert!(is_run_due(&alarms, false, Some(NOW), NOW + MIN_GAP_MS));
        assert!(is_run_due(&[], true, None, NOW), "never ran");
        assert!(!is_run_due(&[], true, Some(NOW), NOW + MIN_GAP_MS - 1), "never ran, and it does not start");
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
    fn a_check_leaves_the_alarm_of_the_next_unlock() {
        let check = alarm("checkFreeGames", NOW + 5 * HOUR, Some(360.0));
        let first = alarm("firstClaim", NOW + HOUR, None);
        let [fired, next] = [NOW, NOW + 6 * 24 * HOUR].map(|at| alarm(UNLOCK_ALARM, at, None));
        let set = [check.clone(), first.clone(), next.clone()];
        assert_eq!(used_up(&set, vec![], true), [check.clone(), first], "one the user started, and it counts");
        assert_eq!(used_up(&set, vec![fired.clone()], false), vec![fired.clone()], "it made no check");
        // Upstream sets no other when that game was the last one announced and its list lags.
        let set = [check.clone(), fired.clone()];
        assert_eq!(used_up(&set, vec![fired.clone()], true), [check, fired]);
    }

    #[test]
    fn an_unlock_that_led_to_no_check_does_not_put_off_the_ordinary_one() {
        let check = alarm("checkFreeGames", NOW + HOUR, Some(360.0));
        let unlock = alarm(UNLOCK_ALARM, NOW, None);
        assert_eq!(after_run(vec![check.clone(), unlock.clone()], &[unlock], false, NOW + MINUTE_MS), [check]);
    }

    #[test]
    fn an_unlock_before_the_chosen_hour_is_the_next_check() {
        let look = alarm("checkFreeGames", NOW + HOUR / 2, Some(60.0));
        // It is 10:30 where the user is.
        let line = |unlock_in: u64, hour: u64| {
            line_at(vec![look.clone(), alarm(UNLOCK_ALARM, NOW + unlock_in, None)], false, Some(hour), true, 10 * 60 + 30, NOW)
        };
        assert_eq!(line(5 * HOUR, 18), "Next check in about 5 hours");
        assert_eq!(line(10 * MINUTE_MS, 18), "Next check within the hour");
        assert_eq!(line(8 * HOUR, 18), "Next check at 18:00");
        assert_eq!(line(8 * HOUR, 9), "Next check in about 8 hours", "nine o'clock is tomorrow");
        assert_eq!(line(23 * HOUR, 9), "Next check at 9:00");
        assert!(local_minute() < 24 * 60);
    }

    /// Days before the unlock.
    #[test]
    fn a_chosen_hour_is_told_whatever_is_announced() {
        let look = alarm("checkFreeGames", NOW + HOUR / 2, Some(60.0));
        let unlock = alarm(UNLOCK_ALARM, NOW + 6 * 24 * HOUR, None);
        assert_eq!(next_check(&[look, unlock], false, Some(18), NOW), "Next check at 18:00");
    }

    #[test]
    fn upstream_still_names_its_alarms_so() {
        let source = include_str!("../upstream/wxt-dev-wxt/entrypoints/utils/scheduling.ts");
        assert!(source.contains(&format!("EPIC_UNLOCK_ALARM = \"{UNLOCK_ALARM}\"")));
        // page/background.ts leaves these two to the browser's start, which makes the same check.
        for code in ["ALARM_NAME = \"checkFreeGames\"", "OFFLINE_RETRY_ALARM = \"retryAfterOffline\""] {
            assert!(source.contains(code), "{code}");
        }
        // Git gives Windows other line ends.
        let background = include_str!("../upstream/wxt-dev-wxt/entrypoints/background.ts").replace('\r', "");
        let same = "if (alarm.name === ALARM_NAME || alarm.name === OFFLINE_RETRY_ALARM) {\n        void this.checkIfActiveAndDue();";
        assert!(background.contains(same));
        let start = background.split_once("async handleStartup() {").unwrap().1.split_once("\n  },").unwrap().0;
        assert!(start.contains("return this.checkIfActiveAndDue();"));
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
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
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
        let storage = storage(json!("browser_start"), Value::Null);
        assert!(is_run_due(&[], is_first_due(&storage, false), None, NOW));
        assert!(!is_run_due(&[], is_first_due(&storage, true), Some(NOW - 9 * HOUR), NOW));
        assert!(is_run_due(&[alarm("retryAfterOffline", NOW, None)], is_first_due(&storage, true), Some(NOW - 9 * HOUR), NOW));
    }

    #[test]
    fn a_start_whose_check_did_not_run_is_checked_after_the_rest() {
        let is_first = is_first_due(&storage(json!("browser_start"), Value::Null), false);
        assert!(!is_run_due(&[], is_first, Some(NOW), NOW + MIN_GAP_MS - 1));
        assert!(is_run_due(&[], is_first, Some(NOW), NOW + MIN_GAP_MS));
    }

    #[test]
    fn an_alarm_set_before_the_first_run_does_not_put_it_off() {
        let mut storage = storage(json!("every_6_hours"), Value::Null);
        assert!(is_first_due(&storage, false), "a new user");
        storage.set(ALARMS_KEY, json!([alarm("checkFreeGames", NOW + 6 * HOUR, Some(360.0))])).unwrap();
        assert!(is_first_due(&storage, false), "the main window set it");
        assert_eq!(next_check_line(&storage, true, NOW), SOON);
        storage.set(INSTALLED_KEY, json!("4.3.3")).unwrap();
        assert!(!is_first_due(&storage, false));
        assert_eq!(next_check_line(&storage, true, NOW), "Next check in about 6 hours");
        storage.set(ALARMS_KEY, Value::Null).unwrap();
        assert!(is_first_due(&storage, true), "the first run was stopped before upstream set any");
    }

    #[test]
    fn an_old_wait_for_a_network_does_not_count() {
        let long_ago = Some(Instant::now());
        assert_eq!(offline_since(true, false, long_ago), long_ago, "still waiting");
        assert!(offline_since(true, false, None).is_some());
        assert_eq!(offline_since(true, true, long_ago), None);
        assert_eq!(offline_since(false, false, long_ago), None, "claiming was switched off, or something runs");
    }

    #[test]
    fn stored_alarms_are_read_back_and_anything_else_is_none() {
        let set = vec![alarm("checkFreeGames", NOW, Some(360.0)), alarm("firstClaim", NOW, None)];
        assert_eq!(alarms(&serde_json::to_value(&set).unwrap()), set);
        assert!(alarms(&json!("broken")).is_empty());
        assert!(alarms(&Value::Null).is_empty());
    }

    /// F1.2
    #[test]
    fn a_check_that_failed_comes_again_within_the_hour() {
        let check = alarm("checkFreeGames", NOW, Some(360.0));
        let once = alarm("retryAfterOffline", NOW, None);
        let fired = [check.clone(), once.clone()];
        let left = after_failed_run(vec![check.clone(), once], &fired, false, NOW + MINUTE_MS);
        assert_eq!(left, [alarm("checkFreeGames", NOW + MINUTE_MS + HOUR, Some(360.0))]);
        assert_eq!(after_failed_run(vec![check.clone()], &[], false, NOW), [check], "no alarm started it");
        let look = alarm("checkFreeGames", NOW, Some(60.0));
        let left = after_failed_run(vec![look.clone()], std::slice::from_ref(&look), true, NOW + 20 * MINUTE_MS);
        assert_eq!(left, [alarm("checkFreeGames", NOW + HOUR, Some(60.0))], "it keeps its minute");
    }
}
