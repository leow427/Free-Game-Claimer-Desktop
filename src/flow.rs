//! What happens to a game whose claim needs the user (docs/plan.md, "The flow for one game"): quiet retries, the
//! pending state, the notice and the miss. Times are Unix milliseconds. `fgcd claim` keeps the record; the tray
//! reads it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

const HOUR_MS: u64 = 60 * 60 * 1000;
/// The first attempt and two quiet retries.
const MAX_QUIET_ATTEMPTS: u32 = 3;
/// "The next day", with room for a run that comes a little earlier than the one before.
const QUIET_RETRY_AFTER_MS: u64 = 20 * HOUR_MS;
const ENDS_SOON_MS: u64 = 48 * HOUR_MS;
const NOTICE_EVERY_MS: u64 = 24 * HOUR_MS;
/// A game with no known end is dropped this long after its last attempt.
const FORGET_AFTER_MS: u64 = 14 * 24 * HOUR_MS;

pub fn ends_soon(ends_at: Option<u64>, now: u64) -> bool {
    ends_at.is_some_and(|ends_at| ends_at > now && ends_at - now < ENDS_SOON_MS)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingGame {
    pub title: String,
    pub quiet_attempts: u32,
    pub last_attempt_at: u64,
    pub ends_at: Option<u64>,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    /// By upstream's product key, "p/<slug>".
    pub games: BTreeMap<String, PendingGame>,
    /// Giveaways that ended unclaimed, by key: title and when.
    pub missed: BTreeMap<String, (String, u64)>,
}

impl Pending {
    /// A claim met a captcha or another check only the user can pass.
    pub fn needs_user(&mut self, key: &str, title: &str, ends_at: Option<u64>, is_quiet: bool, now: u64) {
        let game = self.games.entry(key.into()).or_insert(PendingGame {
            title: title.into(),
            quiet_attempts: 0,
            last_attempt_at: now,
            ends_at,
        });
        game.quiet_attempts += u32::from(is_quiet);
        game.last_attempt_at = now;
        game.ends_at = ends_at.or(game.ends_at);
    }

    /// Claimed, owned, or not claimable after all.
    pub fn settle(&mut self, key: &str) {
        self.games.remove(key);
    }

    pub fn may_try_quietly(&self, key: &str, now: u64) -> bool {
        self.games.get(key).is_none_or(|game| {
            // A time ahead of now means the clock was set back.
            let is_next_day = now < game.last_attempt_at || now - game.last_attempt_at >= QUIET_RETRY_AFTER_MS;
            game.quiet_attempts < MAX_QUIET_ATTEMPTS && is_next_day
        })
    }

    /// Moves the giveaways that are over to the misses; gives the new ones' titles.
    pub fn expire(&mut self, now: u64) -> Vec<String> {
        let is_over = |game: &PendingGame| match game.ends_at {
            Some(ends_at) => ends_at <= now,
            None => now.saturating_sub(game.last_attempt_at) >= FORGET_AFTER_MS,
        };
        let over: Vec<(String, PendingGame)> = self.games.extract_if(.., |_, game| is_over(game)).collect();
        self.missed.retain(|_, (_, at)| now.saturating_sub(*at) < FORGET_AFTER_MS);
        over.into_iter()
            .map(|(key, game)| {
                self.missed.insert(key, (game.title.clone(), now));
                game.title
            })
            .collect()
    }

    /// Games the quiet retries are over for, or that end soon.
    fn urgent(&self, now: u64) -> Vec<&str> {
        self.games
            .values()
            .filter(|game| {
                let is_over = game.ends_at.is_some_and(|ends_at| ends_at <= now);
                !is_over && (ends_soon(game.ends_at, now) || game.quiet_attempts >= MAX_QUIET_ATTEMPTS)
            })
            .map(|game| game.title.as_str())
            .collect()
    }
}

/// What the user has been told; the tray keeps it.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Told {
    pub last_notice_at: u64,
    pub missed: Vec<String>,
}

/// The one notification that may be due: at most one a day, and only while the user is at the computer, since one
/// shown to nobody is gone.
pub fn notice(pending: &Pending, told: &mut Told, is_user_present: bool, now: u64) -> Option<String> {
    let is_today = told.last_notice_at <= now && now - told.last_notice_at < NOTICE_EVERY_MS;
    if !is_user_present || is_today {
        return None;
    }
    let urgent = pending.urgent(now);
    let untold: Vec<(&String, &(String, u64))> =
        pending.missed.iter().filter(|(key, _)| !told.missed.contains(key)).collect();
    let mut lines = Vec::new();
    if !urgent.is_empty() {
        lines.push(format!("{} needs you to pass a check. Choose it in FGCD's menu.", urgent.join(", ")));
    }
    if !untold.is_empty() {
        let titles: Vec<&str> = untold.iter().map(|(_, (title, _))| title.as_str()).collect();
        lines.push(format!("The giveaway ended before it was claimed: {}.", titles.join(", ")));
    }
    if lines.is_empty() {
        return None;
    }
    told.last_notice_at = now;
    told.missed = pending.missed.keys().cloned().collect();
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * HOUR_MS;
    const NOW: u64 = 1_000 * DAY;
    const KEY: &str = "p/some-game";

    fn pending_after(attempts: u32, ends_at: Option<u64>) -> Pending {
        let mut pending = Pending::default();
        for day in 0..attempts {
            pending.needs_user(KEY, "Some Game", ends_at, true, NOW + u64::from(day) * DAY);
        }
        pending
    }

    #[test]
    fn two_quiet_retries_a_day_apart() {
        let pending = pending_after(1, None);
        assert!(!pending.may_try_quietly(KEY, NOW + 3 * HOUR_MS));
        assert!(pending.may_try_quietly(KEY, NOW + DAY));
        assert!(pending.may_try_quietly(KEY, NOW - HOUR_MS), "the clock was set back");
        assert!(pending_after(2, None).may_try_quietly(KEY, NOW + 2 * DAY));
        assert!(!pending_after(3, None).may_try_quietly(KEY, NOW + 30 * DAY));
        assert!(pending_after(3, None).may_try_quietly("p/another", NOW));
    }

    #[test]
    fn no_notice_until_the_retries_fail_or_the_end_is_near() {
        let mut told = Told::default();
        assert_eq!(notice(&pending_after(1, Some(NOW + 6 * DAY)), &mut told, true, NOW), None);
        assert_eq!(told, Told::default());
        assert!(notice(&pending_after(1, Some(NOW + DAY)), &mut Told::default(), true, NOW).is_some());
        assert!(notice(&pending_after(3, Some(NOW + 9 * DAY)), &mut Told::default(), true, NOW + 2 * DAY).is_some());
        assert_eq!(notice(&pending_after(3, Some(NOW + DAY)), &mut Told::default(), true, NOW + 2 * DAY), None, "over");
    }

    #[test]
    fn one_notice_a_day_and_only_to_someone() {
        let pending = pending_after(3, None);
        let mut told = Told::default();
        assert_eq!(notice(&pending, &mut told, false, NOW), None);
        assert!(notice(&pending, &mut told, true, NOW).is_some());
        assert_eq!(notice(&pending, &mut told, true, NOW + DAY - 1), None);
        assert!(notice(&pending, &mut told, true, NOW + DAY).is_some());
        told.last_notice_at = NOW + 400 * DAY;
        assert!(notice(&pending, &mut told, true, NOW).is_some(), "the clock was set back");
    }

    #[test]
    fn a_miss_is_told_once() {
        let mut pending = pending_after(1, Some(NOW + DAY));
        assert!(pending.expire(NOW).is_empty());
        assert_eq!(pending.expire(NOW + DAY), ["Some Game"]);
        assert!(pending.expire(NOW + DAY).is_empty());
        let mut told = Told::default();
        assert!(notice(&pending, &mut told, true, NOW + DAY).unwrap().contains("ended before"));
        assert_eq!(notice(&pending, &mut told, true, NOW + 3 * DAY), None);
    }

    /// The tray expires a copy at every look; the file changes only when a claim run does the same.
    #[test]
    fn a_miss_the_tray_saw_first_is_not_told_again_after_the_run() {
        let stored = || {
            let mut pending = pending_after(1, Some(NOW + DAY));
            pending.needs_user("p/another", "Another", None, true, NOW);
            pending
        };
        let mut told = Told::default();
        let looked_at = |mut pending: Pending, told: &mut Told, now: u64| {
            pending.expire(now);
            notice(&pending, told, true, now)
        };
        assert!(looked_at(stored(), &mut told, NOW + DAY).unwrap().contains("Some Game"));
        assert_eq!(looked_at(stored(), &mut told, NOW + 3 * DAY), None, "no run yet");

        let mut recorded = stored();
        recorded.expire(NOW + 3 * DAY);
        recorded.games.get_mut("p/another").unwrap().quiet_attempts = MAX_QUIET_ATTEMPTS;
        let next = looked_at(recorded, &mut told, NOW + 4 * DAY).unwrap();
        assert!(next.contains("Another") && !next.contains("Some Game"), "{next}");
        assert_eq!(told.missed, [KEY], "replaced by the current keys");
    }

    #[test]
    fn a_claim_settles_it() {
        let mut pending = pending_after(3, None);
        pending.settle(KEY);
        assert!(pending.may_try_quietly(KEY, NOW));
        assert_eq!(pending, Pending::default());
    }
}
