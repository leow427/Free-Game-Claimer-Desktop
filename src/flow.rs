//! What happens to a game whose claim needs the user (docs/plan.md, "The flow for one game"): quiet retries, the
//! pending state, the notice and the miss. Times are Unix milliseconds. `lootnap claim` keeps the record; the tray
//! reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::attempts::EPIC;
use crate::notify::{Notice, in_menu};
use crate::storage::write_private;

const HOUR_MS: u64 = 60 * 60 * 1000;
/// The first attempt and two quiet retries.
const MAX_QUIET_ATTEMPTS: u32 = 3;
/// "The next day", with room for a run that comes a little earlier than the one before.
const QUIET_RETRY_AFTER_MS: u64 = 20 * HOUR_MS;
/// For a giveaway that ends within a day of the last attempt. As upstream's `epicRetryIntervalMs`.
const SHORT_RETRY_AFTER_MS: u64 = 3 * HOUR_MS;
/// Epic checkouts closer together than this nearly all met a captcha (docs/plan.md).
pub const CHECKOUT_SPACING_MS: u64 = 3 * HOUR_MS;
const ENDS_SOON_MS: u64 = 48 * HOUR_MS;
const LOOK_EVERY_MS: u64 = 24 * HOUR_MS;
const NOTICE_EVERY_MS: u64 = 24 * HOUR_MS;
/// A game with no known end is dropped this long after its last attempt.
const FORGET_AFTER_MS: u64 = 14 * 24 * HOUR_MS;

fn ends_soon(ends_at: Option<u64>, now: u64) -> bool {
    ends_at.is_some_and(|ends_at| ends_at > now && ends_at - now < ENDS_SOON_MS)
}

/// Whether a scheduled run leaves an Epic game, or an asset of Fab's, for a later one, to keep it apart from the last checkout. Only with room
/// for two more checks before its end: a last chance is worth a captcha. With no known end, any chance may be the last.
/// `claim_frequency`: upstream's setting.
// shortcut: a computer off for longer than the room misses a held game, ask for more when the log shows one missed.
pub fn is_held(last_checkout: Option<u64>, ends_at: Option<u64>, claim_frequency: &str, now: u64) -> bool {
    // Two checks of enums/claimFrequency.ts, but for hourly ones enough that a night asleep fits.
    let room = match claim_frequency {
        "hourly" | "every_6_hours" => 12 * HOUR_MS,
        "every_12_hours" => 24 * HOUR_MS,
        _ => 48 * HOUR_MS,
    };
    // A time ahead of now means the clock was set back.
    let is_close = last_checkout.is_some_and(|at| at <= now && now - at < CHECKOUT_SPACING_MS);
    is_close && ends_at.is_some_and(|ends_at| ends_at > now + room)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingGame {
    pub title: String,
    pub quiet_attempts: u32,
    pub last_attempt_at: u64,
    pub ends_at: Option<u64>,
    /// An age or PIN gate, which no quiet try gets past.
    #[serde(default)]
    pub has_gate: bool,
    /// When a look last opened its page to see whether the user has the game by now (src/claim/sign_ins.rs).
    #[serde(default)]
    pub looked_at: Option<u64>,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    /// By upstream's product key, "p/<slug>".
    pub games: BTreeMap<String, PendingGame>,
    /// Giveaways that ended unclaimed, by key: title and when.
    pub missed: BTreeMap<String, (String, u64)>,
}

/// What a scheduled run does with an Epic game upstream wants to claim.
#[derive(Debug, PartialEq)]
pub enum QuietTry {
    Open,
    /// Its quiet retries are used up, or the next is not due.
    LeaveForUser,
    /// Too close to the last checkout.
    HoldForNextRun,
}

impl Pending {
    fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("pending.json")
    }

    /// Missing or unreadable is empty: it is only a note of what to ask the user, rebuilt by the next runs.
    pub fn read(data_dir: &Path) -> Pending {
        std::fs::read_to_string(Pending::path(data_dir)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        write_private(&Pending::path(data_dir), &serde_json::to_string_pretty(self).expect("the record serializes"))
    }

    /// `last_checkout`, `ends_at`, `claim_frequency`: see `is_held`.
    pub fn quiet_try(&self, key: &str, last_checkout: Option<u64>, ends_at: Option<u64>, claim_frequency: &str, now: u64) -> QuietTry {
        if !self.may_try_quietly(key, now) {
            QuietTry::LeaveForUser
        } else if is_held(last_checkout, ends_at, claim_frequency, now) {
            QuietTry::HoldForNextRun
        } else {
            QuietTry::Open
        }
    }

    /// A claim met a captcha or another check only the user can pass. `now`: when its tab opened. Upstream counts from there
    /// too, and a retry that is due for it alone would use up the note of the try.
    pub fn needs_user(&mut self, key: &str, title: &str, ends_at: Option<u64>, is_quiet: bool, now: u64) -> &mut PendingGame {
        let game = self.games.entry(key.into()).or_insert(PendingGame {
            title: title.into(),
            quiet_attempts: 0,
            last_attempt_at: now,
            ends_at,
            has_gate: false,
            looked_at: None,
        });
        game.quiet_attempts += u32::from(is_quiet);
        game.last_attempt_at = now;
        game.ends_at = ends_at.or(game.ends_at);
        game
    }

    /// The game to look at now, noted as looked at: they take turns, each once a day.
    pub fn next_look(&mut self, now: u64) -> Option<String> {
        // A time ahead of now means the clock was set back.
        let is_due = |game: &PendingGame| game.looked_at.is_none_or(|at| at > now || now - at >= LOOK_EVERY_MS);
        let (key, game) = self.games.iter_mut().filter(|(_, game)| is_due(game)).min_by_key(|(_, game)| game.looked_at)?;
        game.looked_at = Some(now);
        Some(key.clone())
    }

    /// Claimed, owned, or not claimable after all.
    pub fn settle(&mut self, key: &str) {
        self.games.remove(key);
    }

    /// The same for each game that upstream has on record as claimed or not available: it never opens them again.
    pub fn settle_noted(&mut self, is_noted: impl Fn(&str) -> bool) {
        self.games.retain(|key, _| !is_noted(key));
    }

    fn may_try_quietly(&self, key: &str, now: u64) -> bool {
        self.games.get(key).is_none_or(|game| {
            let is_short = game.ends_at.is_some_and(|at| at.saturating_sub(game.last_attempt_at) < 24 * HOUR_MS);
            let retry_after = if is_short { SHORT_RETRY_AFTER_MS } else { QUIET_RETRY_AFTER_MS };
            // A time ahead of now means the clock was set back.
            let is_rested = now < game.last_attempt_at || now - game.last_attempt_at >= retry_after;
            !game.has_gate && game.quiet_attempts < MAX_QUIET_ATTEMPTS && is_rested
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

    /// Games that quiet retries are over or no use for, or that end soon.
    fn urgent(&self, now: u64) -> Vec<&PendingGame> {
        self.games
            .values()
            .filter(|game| {
                let is_over = game.ends_at.is_some_and(|ends_at| ends_at <= now);
                !is_over && (ends_soon(game.ends_at, now) || game.has_gate || game.quiet_attempts >= MAX_QUIET_ATTEMPTS)
            })
            .collect()
    }
}

/// What the user has been told; the tray keeps it.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Told {
    pub last_notice_at: u64,
    pub missed: Vec<String>,
    /// That the Epic account is to be linked at Amazon.
    #[serde(default)]
    pub link: bool,
    /// Stores that are signed out now and the user was told so, once per sign-out.
    #[serde(default)]
    pub signed_out: BTreeSet<String>,
    /// That Epic, signed out now, may want a code of whoever comes with Google.
    #[serde(default)]
    pub code: bool,
    /// Games whose code waits for the user to redeem it, as long as it does.
    #[serde(default)]
    pub codes: BTreeSet<String>,
    /// That Lootnap keeps running when its window is closed.
    #[serde(default)]
    pub background: bool,
}

/// Shows the notice that is due, if any. What it counts as told is kept only if `show` says it was shown, so otherwise it
/// stays due. Gives whether `told` changed.
pub fn tell(told: &mut Told, notice: impl FnOnce(&mut Told) -> Option<Notice>, show: impl FnOnce(&Notice) -> bool) -> bool {
    let mut next = told.clone();
    let is_kept = notice(&mut next).is_none_or(|notice| show(&notice)) && next != *told;
    if is_kept {
        *told = next;
    }
    is_kept
}

/// The one notification that may be due: at most one a day, and only while the user is at the computer, since one
/// shown to nobody is gone. `pending`: none while Epic is switched off, which changes nothing of what was told.
pub fn notice(pending: Option<&Pending>, told: &mut Told, is_user_present: bool, now: u64) -> Option<Notice> {
    let pending = pending?;
    told.missed.retain(|key| pending.missed.contains_key(key));
    let is_today = told.last_notice_at <= now && now - told.last_notice_at < NOTICE_EVERY_MS;
    if !is_user_present || is_today {
        return None;
    }
    let urgent = pending.urgent(now);
    let untold: Vec<(&String, &(String, u64))> =
        pending.missed.iter().filter(|(key, _)| !told.missed.contains(key)).collect();
    let mut notices = Vec::new();
    if !urgent.is_empty() {
        let titles: Vec<&str> = urgent.iter().map(|game| game.title.as_str()).collect();
        let (title, choice) = if let [title] = titles[..] {
            (format!("{title} needs you"), format!("Choose \"Claim {title}\""))
        } else {
            (format!("{} games need you", titles.len()), format!("Claim {}", titles.join(", ")))
        };
        let why = if urgent.iter().any(|game| game.has_gate) {
            "The store has a check only you can pass, such as your age."
        } else {
            "The store wants to see that you're human."
        };
        notices.push(Notice::new(title, format!("{} {why}", in_menu(&choice))));
    }
    if !untold.is_empty() {
        let titles: Vec<&str> = untold.iter().map(|(_, (title, _))| title.as_str()).collect();
        let body = format!("Lootnap didn't claim these before the giveaway ended: {}.", titles.join(", "));
        notices.push(Notice::new("A giveaway is over", body));
    }
    let notice = notices.into_iter().reduce(|first, second| Notice::new(first.title, format!("{}\n{}", first.body, second.body)))?;
    told.last_notice_at = now;
    told.missed = pending.missed.keys().cloned().collect();
    Some(notice)
}

/// Whether to tell the user now that the Epic account is to be linked: once, until that is no longer `needed`.
pub fn is_link_notice_due(needed: bool, told: &mut Told, is_user_present: bool) -> bool {
    let is_due = needed && !told.link && is_user_present;
    told.link = needed && (told.link || is_due);
    is_due
}

/// Tells the user that nothing is claimed at the stores in `signed_out`, which are switched on. `wants_code`: Epic does of whoever comes with
/// Google (`renewal::wants_code`).
pub fn signed_out_notice(signed_out: &[&str], wants_code: bool, told: &mut Told, is_user_present: bool) -> Option<Notice> {
    // Signed in again or switched off: the next time is news.
    told.signed_out.retain(|store| signed_out.contains(&store.as_str()));
    let wants_code = wants_code && signed_out.contains(&EPIC);
    told.code &= wants_code;
    if !is_user_present {
        return None;
    }
    // The first try to sign in there again may have failed before Epic wanted one.
    if wants_code && !told.code {
        told.signed_out.remove(EPIC);
    }
    told.code = wants_code;
    let due: Vec<&str> = signed_out.iter().copied().filter(|store| told.signed_out.insert(store.to_string())).collect();
    (!due.is_empty()).then(|| {
        let mut body = format!("{} Lootnap can't claim there until you do.", in_menu("Choose \"Sign in\""));
        if wants_code && due.contains(&EPIC) {
            body += " With Google, Epic may want a code each time. Use your email and password, tick \"Remember me\" if you see it, and you stay signed in for longer.";
        }
        Notice::new(format!("Sign in to {}", due.join(", ")), body)
    })
}

/// Tells the user of codes that only they can redeem, once each: they expire. `codes`: the games' titles.
pub fn code_notice(codes: &[&str], told: &mut Told, is_user_present: bool) -> Option<Notice> {
    told.codes.retain(|title| codes.contains(&title.as_str()));
    if !is_user_present {
        return None;
    }
    let due: Vec<&str> = codes.iter().copied().filter(|title| told.codes.insert(title.to_string())).collect();
    (!due.is_empty()).then(|| {
        let body = format!("{} Lootnap can't do it for you.", in_menu("Choose \"Codes to redeem yourself\""));
        Notice::new(format!("Redeem your code for {}", due.join(", ")), body)
    })
}

/// Whether to tell the user now that Lootnap goes on without its window, which they just closed: once ever.
pub fn is_background_notice_due(was_closed: bool, told: &mut Told, is_user_present: bool) -> bool {
    let is_due = was_closed && !told.background && is_user_present;
    told.background |= is_due;
    is_due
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
    fn games_that_wait_are_looked_at_in_turn_and_once_a_day() {
        let mut pending = Pending::default();
        assert_eq!(pending.next_look(NOW), None);
        for key in ["p/a", "p/b"] {
            pending.needs_user(key, key, None, true, NOW);
        }
        let before = pending.games["p/a"].clone();
        assert_eq!(pending.next_look(NOW).as_deref(), Some("p/a"));
        assert_eq!(pending.games["p/a"], PendingGame { looked_at: Some(NOW), ..before }, "it is no try");
        assert_eq!(pending.next_look(NOW + 1).as_deref(), Some("p/b"));
        assert_eq!(pending.next_look(NOW + DAY - 1), None);
        assert_eq!(pending.next_look(NOW + 2 * DAY).as_deref(), Some("p/a"));
        assert_eq!(pending.next_look(NOW + 2 * DAY).as_deref(), Some("p/b"));
        assert_eq!(pending.next_look(NOW).as_deref(), Some("p/a"), "the clock was set back");
    }

    #[test]
    fn a_sign_out_is_told_once_until_the_store_is_signed_in_again() {
        let mut told = Told::default();
        let mut notice = |stores: &[&str], is_user_present| signed_out_notice(stores, false, &mut told, is_user_present);
        assert_eq!(notice(&[], true), None);
        assert_eq!(notice(&["Epic Games"], false), None, "nobody there");
        let first = notice(&["Epic Games"], true).unwrap();
        assert_eq!(first.title, "Sign in to Epic Games");
        assert!(first.body.starts_with("Choose \"Sign in\" in Lootnap's menu: "), "the rest may be cut");
        assert_eq!(notice(&["Epic Games"], true), None, "just told");
        let news = notice(&["Epic Games", "Steam"], true).unwrap().title;
        assert!(news.contains("Steam") && !news.contains("Epic Games"), "{news}");
        assert_eq!(notice(&["Steam"], true), None, "signed in to Epic again");
        assert!(notice(&["Epic Games", "Steam"], true).unwrap().title.contains("Epic Games"), "signed out once more");
    }

    #[test]
    fn a_sign_out_of_epic_says_what_to_do_about_a_code() {
        let body = |stores: &[&str], wants_code: bool| signed_out_notice(stores, wants_code, &mut Told::default(), true).unwrap();
        let advice = " With Google, Epic may want a code each time. Use your email and password, tick \"Remember me\" if you see it, and you stay signed in for longer.";
        let plain = body(&["Epic Games"], false);
        assert!(!plain.body.contains("Google"), "{}", plain.body);
        let advised = body(&["Epic Games"], true);
        assert_eq!((&advised.title, advised.body), (&plain.title, format!("{}{advice}", plain.body)));
        assert!(body(&["Steam", "Epic Games"], true).body.ends_with(advice));
        assert!(!body(&["Steam"], true).body.contains("Google"), "it is not about Epic");
        let mut told = Told::default();
        signed_out_notice(&["Epic Games"], true, &mut told, true).unwrap();
        let later = signed_out_notice(&["Epic Games", "Steam"], true, &mut told, true).unwrap();
        assert!(!later.body.contains("Google"), "that was told before: {}", later.body);
    }

    #[test]
    fn a_code_is_told_once_more_to_who_only_heard_of_the_sign_out() {
        let mut told = Told::default();
        let mut notice = |stores: &[&str], wants_code: bool, is_user_present: bool| {
            signed_out_notice(stores, wants_code, &mut told, is_user_present).map(|notice| (notice.title, notice.body.contains("Google")))
        };
        let of_epic = |is_advised: bool| Some(("Sign in to Epic Games".to_string(), is_advised));
        assert_eq!(notice(&["Epic Games"], false, true), of_epic(false));
        assert_eq!(notice(&["Epic Games"], true, false), None, "nobody there");
        assert_eq!(notice(&["Epic Games", "Steam"], true, true), Some(("Sign in to Epic Games, Steam".into(), true)));
        assert_eq!(notice(&["Epic Games", "Steam"], true, true), None, "once");
        assert_eq!(notice(&["Steam"], true, true), None);
        assert_eq!(notice(&["Epic Games"], true, true), of_epic(true), "signed out once more");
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
    fn a_giveaway_that_ends_within_a_day_is_retried_after_three_hours() {
        let pending = pending_after(1, Some(NOW + DAY - 1));
        assert!(!pending.may_try_quietly(KEY, NOW + 3 * HOUR_MS - 1));
        assert!(pending.may_try_quietly(KEY, NOW + 3 * HOUR_MS));
        assert!(!pending_after(1, Some(NOW + DAY)).may_try_quietly(KEY, NOW + 3 * HOUR_MS));
        let mut spent = pending_after(1, Some(NOW + DAY - 1));
        spent.needs_user(KEY, "Some Game", None, true, NOW + 3 * HOUR_MS);
        spent.needs_user(KEY, "Some Game", None, true, NOW + 6 * HOUR_MS);
        assert!(!spent.may_try_quietly(KEY, NOW + 12 * HOUR_MS), "three quiet tries at most");
    }

    #[test]
    fn a_game_is_held_only_close_to_the_last_checkout() {
        let is_held_after = |last_checkout| is_held(last_checkout, Some(NOW + 6 * DAY), "every_6_hours", NOW);
        assert!(!is_held_after(None));
        assert!(is_held_after(Some(NOW)));
        assert!(is_held_after(Some(NOW - 3 * HOUR_MS + 1)));
        assert!(!is_held_after(Some(NOW - 3 * HOUR_MS)));
        assert!(!is_held_after(Some(NOW + 1)), "the clock was set back");
    }

    #[test]
    fn a_game_is_held_only_with_room_for_two_more_checks() {
        let rooms = [
            ("hourly", 12),
            ("every_6_hours", 12),
            ("every_12_hours", 24),
            ("daily", 48),
            ("browser_start", 48),
            ("", 48),
        ];
        let frequencies = include_str!("../upstream/wxt-dev-wxt/entrypoints/enums/claimFrequency.ts");
        let mut upstreams: Vec<&str> = frequencies.split(" = \"").skip(1).filter_map(|rest| rest.split('"').next()).collect();
        let mut known: Vec<&str> = rooms.iter().map(|(frequency, _)| *frequency).filter(|frequency| !frequency.is_empty()).collect();
        upstreams.sort();
        known.sort();
        assert_eq!(upstreams, known, "upstream's claim frequencies; the tray also reads browser_start");
        for (frequency, hours) in rooms {
            let is_held_until = |ends_at| is_held(Some(NOW), ends_at, frequency, NOW);
            let room = NOW + hours * HOUR_MS;
            assert!(is_held_until(Some(room + 1)), "{frequency}");
            assert!(!is_held_until(Some(room)), "{frequency}");
            assert!(!is_held_until(None), "{frequency}: it could be held for good");
        }
    }

    #[test]
    fn a_quiet_run_leaves_a_game_for_the_user_before_it_holds_one() {
        let ends_at = Some(NOW + 6 * DAY);
        let quiet_try = |pending: &Pending, last_checkout| pending.quiet_try(KEY, last_checkout, ends_at, "every_6_hours", NOW + HOUR_MS);
        assert_eq!(quiet_try(&Pending::default(), None), QuietTry::Open);
        assert_eq!(quiet_try(&Pending::default(), Some(NOW)), QuietTry::HoldForNextRun);
        // Held, it would lose upstream's note of the attempt and be asked for again at every check.
        assert_eq!(quiet_try(&pending_after(1, ends_at), Some(NOW)), QuietTry::LeaveForUser);
    }

    #[test]
    fn the_record_is_kept_in_the_data_directory() {
        let directory = std::env::temp_dir().join(format!("lootnap-flow-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        assert_eq!(Pending::read(&directory), Pending::default(), "none yet");
        let pending = pending_after(1, Some(NOW + DAY));
        pending.save(&directory).unwrap();
        assert_eq!(Pending::read(&directory), pending);
        std::fs::write(Pending::path(&directory), "{").unwrap();
        assert_eq!(Pending::read(&directory), Pending::default(), "torn");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn no_notice_until_the_retries_fail_or_the_end_is_near() {
        let mut told = Told::default();
        assert_eq!(notice(Some(&pending_after(1, Some(NOW + 6 * DAY))), &mut told, true, NOW), None);
        assert_eq!(told, Told::default());
        assert!(notice(Some(&pending_after(1, Some(NOW + DAY))), &mut Told::default(), true, NOW).is_some());
        assert!(notice(Some(&pending_after(3, Some(NOW + 9 * DAY))), &mut Told::default(), true, NOW + 2 * DAY).is_some());
        assert_eq!(notice(Some(&pending_after(3, Some(NOW + DAY))), &mut Told::default(), true, NOW + 2 * DAY), None, "over");
    }

    #[test]
    fn a_gate_needs_the_user_from_the_first_time() {
        let mut pending = pending_after(1, Some(NOW + 6 * DAY));
        pending.games.get_mut(KEY).unwrap().has_gate = true;
        assert!(!pending.may_try_quietly(KEY, NOW + DAY));
        let told = notice(Some(&pending), &mut Told::default(), true, NOW).unwrap();
        assert_eq!(told.title, "Some Game needs you");
        assert!(told.body.ends_with(" The store has a check only you can pass, such as your age."), "no captcha: {}", told.body);
        // As a Lootnap from before the gate wrote it.
        let before = r#"{ "title": "A", "quiet_attempts": 1, "last_attempt_at": 1, "ends_at": null }"#;
        assert!(!serde_json::from_str::<PendingGame>(before).unwrap().has_gate);
    }

    #[test]
    fn one_notice_a_day_and_only_to_someone() {
        let pending = pending_after(3, None);
        let mut told = Told::default();
        assert_eq!(notice(Some(&pending), &mut told, false, NOW), None);
        assert!(notice(Some(&pending), &mut told, true, NOW).is_some());
        assert_eq!(notice(Some(&pending), &mut told, true, NOW + DAY - 1), None);
        assert!(notice(Some(&pending), &mut told, true, NOW + DAY).is_some());
        told.last_notice_at = NOW + 400 * DAY;
        assert!(notice(Some(&pending), &mut told, true, NOW).is_some(), "the clock was set back");
    }

    #[test]
    fn a_miss_is_told_once() {
        let mut pending = pending_after(1, Some(NOW + DAY));
        assert!(pending.expire(NOW).is_empty());
        assert_eq!(pending.expire(NOW + DAY), ["Some Game"]);
        assert!(pending.expire(NOW + DAY).is_empty());
        let mut told = Told::default();
        let told_of = notice(Some(&pending), &mut told, true, NOW + DAY).unwrap();
        assert_eq!(told_of.title, "A giveaway is over");
        assert_eq!(told_of.body, "Lootnap didn't claim these before the giveaway ended: Some Game.");
        assert_eq!(notice(Some(&pending), &mut told, true, NOW + 3 * DAY), None);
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
            notice(Some(&pending), told, true, now)
        };
        assert!(looked_at(stored(), &mut told, NOW + DAY).unwrap().body.contains("Some Game"));
        assert_eq!(looked_at(stored(), &mut told, NOW + 3 * DAY), None, "no run yet");

        let mut recorded = stored();
        recorded.expire(NOW + 3 * DAY);
        recorded.games.get_mut("p/another").unwrap().quiet_attempts = MAX_QUIET_ATTEMPTS;
        let next = looked_at(recorded, &mut told, NOW + 4 * DAY).unwrap();
        assert!(next.title.contains("Another") && !next.body.contains("Some Game"), "{next:?}");
        assert_eq!(told.missed, [KEY], "replaced by the current keys");
    }

    #[test]
    fn the_link_is_asked_for_once_each_time_it_is_needed() {
        // As a Lootnap from before the link wrote it.
        let mut told: Told = serde_json::from_str(r#"{ "last_notice_at": 1, "missed": [] }"#).unwrap();
        assert!(!is_link_notice_due(false, &mut told, true));
        assert!(!is_link_notice_due(true, &mut told, false), "nobody there");
        assert!(is_link_notice_due(true, &mut told, true));
        assert!(!is_link_notice_due(true, &mut told, true));
        assert!(!is_link_notice_due(true, &mut told, false));
        assert!(!is_link_notice_due(false, &mut told, true), "linked");
        assert!(is_link_notice_due(true, &mut told, true), "no longer linked");
    }

    #[test]
    fn a_code_to_redeem_is_told_once() {
        let mut told = Told::default();
        assert_eq!(code_notice(&["A"], &mut told, false), None, "nobody there");
        assert_eq!(code_notice(&["A"], &mut told, true).unwrap().title, "Redeem your code for A");
        assert_eq!(code_notice(&["A"], &mut told, true), None);
        assert_eq!(code_notice(&["A", "B"], &mut told, true).unwrap().title, "Redeem your code for B");
        assert_eq!(code_notice(&[], &mut told, true), None);
        assert!(told.codes.is_empty(), "redeemed");
    }

    #[test]
    fn the_captcha_notice_says_where_to_click() {
        let mut pending = pending_after(3, None);
        let one = notice(Some(&pending), &mut Told::default(), true, NOW).unwrap();
        assert_eq!(one.title, "Some Game needs you");
        assert_eq!(
            one.body,
            format!("{} The store wants to see that you're human.", in_menu("Choose \"Claim Some Game\""))
        );
        for _ in 0..3 {
            pending.needs_user("p/another", "Another", None, true, NOW);
        }
        let two = notice(Some(&pending), &mut Told::default(), true, NOW).unwrap();
        assert_eq!(two.title, "2 games need you");
        assert_eq!(
            two.body,
            format!("{} The store wants to see that you're human.", in_menu("Claim Another, Some Game"))
        );
    }

    #[test]
    fn only_what_was_shown_counts_as_told() {
        let pending = pending_after(3, None);
        let mut told = Told::default();
        assert!(!tell(&mut told, |told| notice(Some(&pending), told, true, NOW), |_| false));
        assert_eq!(told, Told::default(), "still due");
        assert!(tell(&mut told, |told| notice(Some(&pending), told, true, NOW), |notice| notice.title.contains("Some Game")));
        assert_eq!(told.last_notice_at, NOW);
        assert!(!tell(&mut told, |told| notice(Some(&pending), told, true, NOW), |_| panic!("told already")));

        told.link = true;
        let is_changed = tell(&mut told, |told| is_link_notice_due(false, told, true).then(|| Notice::new("", "")), |_| panic!("nothing to say"));
        assert!(is_changed && !told.link, "what is forgotten needs no notification");
    }

    #[test]
    fn that_lootnap_keeps_running_is_told_once_ever() {
        // As a Lootnap from before this notice wrote it.
        let mut told: Told = serde_json::from_str(r#"{ "last_notice_at": 1, "missed": [] }"#).unwrap();
        assert!(!is_background_notice_due(false, &mut told, true), "the window is open, or ended with an error");
        assert!(!is_background_notice_due(true, &mut told, false), "nobody there");
        assert!(is_background_notice_due(true, &mut told, true));
        assert!(!is_background_notice_due(true, &mut told, true));
        assert!(!is_background_notice_due(false, &mut told, true));
        assert!(!is_background_notice_due(true, &mut told, true), "once ever");
    }

    #[test]
    fn a_claim_settles_it() {
        let mut pending = pending_after(3, None);
        pending.settle(KEY);
        assert!(pending.may_try_quietly(KEY, NOW));
        assert_eq!(pending, Pending::default());
    }

    /// F22.1
    #[test]
    fn a_game_missed_once_more_is_news_again() {
        let mut told = Told { missed: vec![KEY.into()], last_notice_at: NOW, ..Told::default() };
        assert!(tell(&mut told, |told| notice(Some(&Pending::default()), told, false, NOW), |_| true), "kept");
        assert_eq!(told.missed, Vec::<String>::new());
    }

    #[test]
    fn a_miss_stays_told_while_epic_is_switched_off() {
        let mut pending = pending_after(1, Some(NOW + DAY));
        pending.expire(NOW + DAY);
        let mut told = Told::default();
        assert!(notice(Some(&pending), &mut told, true, NOW + DAY).is_some());
        assert_eq!(notice(None, &mut told, true, NOW + 2 * DAY), None, "off");
        assert_eq!(notice(Some(&pending), &mut told, true, NOW + 3 * DAY), None, "on again");
    }

    /// F11.6: the run that claimed it was cut off before it could say so here.
    #[test]
    fn a_game_upstream_is_done_with_waits_for_nobody() {
        let mut pending = pending_after(3, Some(NOW + DAY));
        pending.settle_noted(|key| key == "p/another");
        assert_eq!(pending.games.len(), 1);
        pending.settle_noted(|key| key == KEY);
        assert_eq!(pending, Pending::default());
    }
}
