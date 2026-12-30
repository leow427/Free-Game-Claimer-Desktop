//! The summary of the attempt log that `lootnap log` prints.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{EPIC, parse_utc};
use crate::flow::CHECKOUT_SPACING_MS;

/// How much later than the time an attempt keeps the line of its start can be.
const START_LINE_DELAY_MS: u64 = 1000;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub attempts: u32,
    pub captcha: u32,
    pub captcha_passed: u32,
    pub claimed: u32,
    pub abandoned: u32,
    pub not_claimed: u32,
    pub unknown: u32,
    /// Checkouts whose end was never logged: the app stopped without quitting.
    pub unfinished: u32,
    /// The times of the starts without an end so far.
    open: Vec<u64>,
}

impl Summary {
    /// `started_at`: none in old lines, whose start is taken for the last one.
    fn end_checkout(&mut self, started_at: Option<u64>) {
        let start = match started_at {
            Some(time) => self.open.iter().position(|at| (time..time + START_LINE_DELAY_MS).contains(at)),
            None => self.open.len().checked_sub(1),
        };
        // Without one: it went with the log's oldest lines.
        if let Some(start) = start {
            self.open.remove(start);
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rate {
    pub checkouts: u32,
    pub captcha: u32,
}

/// Kept apart, since the captcha rate of automated claims is the number that decides the captcha plan, and a dry
/// run never orders.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summaries {
    /// The day of the oldest line: an old log has lost those before it (`Log::trim`).
    since: Option<String>,
    pub manual: Summary,
    /// This and `dry_run` by store.
    pub auto: BTreeMap<String, Summary>,
    pub dry_run: BTreeMap<String, Summary>,
    /// Epic's automatic checkouts, dry runs included: those less than `CHECKOUT_SPACING_MS` after the one before, and
    /// the rest.
    pub close: Rate,
    pub apart: Rate,
}

pub fn summarize(log: &str) -> Summaries {
    let mut summaries = Summaries::default();
    let mut epic_starts: Vec<u64> = Vec::new();
    for entry in log.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()) {
        if summaries.since.is_none() {
            summaries.since = entry["at"].as_str().and_then(|at| at.get(..10)).map(String::from);
        }
        // Lines from before claim runs existed have no mode: the owner clicked.
        // Lines from before the other stores existed name none: Epic's.
        let store = entry["store"].as_str().unwrap_or(EPIC).to_string();
        let time = |name: &str| entry[name].as_str().and_then(parse_utc);
        if store == EPIC {
            match entry["event"].as_str() {
                Some("checkout_started") => epic_starts.extend(time("at")),
                Some("attempt_ended") if entry["mode"] == "auto" => {
                    if let Some(start) = time("checkout_at") {
                        // Its own line was written at `start` or just after.
                        let is_close = epic_starts.iter().any(|at| *at < start && start - at < CHECKOUT_SPACING_MS);
                        let rate = if is_close { &mut summaries.close } else { &mut summaries.apart };
                        rate.checkouts += 1;
                        rate.captcha += u32::from(entry["captcha"] == true);
                    }
                }
                _ => {}
            }
        }
        let summary = match (entry["mode"].as_str(), entry["dry_run"] == true) {
            (Some("auto"), true) => summaries.dry_run.entry(store).or_default(),
            (Some("auto"), false) => summaries.auto.entry(store).or_default(),
            _ => &mut summaries.manual,
        };
        match entry["event"].as_str() {
            Some("checkout_started") => summary.open.push(time("at").unwrap_or_default()),
            Some("attempt_ended") => {
                summary.end_checkout(time("checkout_at"));
                summary.attempts += 1;
                summary.captcha += u32::from(entry["captcha"] == true);
                summary.captcha_passed += u32::from(entry["captcha_passed"] == true);
                match entry["outcome"].as_str() {
                    Some("claimed") => summary.claimed += 1,
                    Some("abandoned") => summary.abandoned += 1,
                    Some("not_claimed") => summary.not_claimed += 1,
                    _ => summary.unknown += 1,
                }
            }
            _ => {}
        }
    }
    for summary in std::iter::once(&mut summaries.manual).chain(summaries.auto.values_mut()).chain(summaries.dry_run.values_mut()) {
        summary.unfinished = summary.open.len() as u32;
    }
    summaries
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        writeln!(f, "  attempts: {}", self.attempts)?;
        writeln!(f, "  met a captcha: {} (passed: {})", self.captcha, self.captcha_passed)?;
        writeln!(f, "  claimed: {}", self.claimed)?;
        writeln!(f, "  abandoned: {}", self.abandoned)?;
        writeln!(f, "  not claimed: {}", self.not_claimed)?;
        writeln!(f, "  unknown: {}", self.unknown)?;
        write!(f, "  checkouts with no logged end: {}", self.unfinished)
    }
}

impl std::fmt::Display for Summaries {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if let Some(since) = &self.since {
            writeln!(f, "since {since}, the log's oldest line:")?;
        }
        write!(f, "manual (the owner clicked):\n{}", self.manual)?;
        for (store, summary) in &self.auto {
            write!(f, "\nauto, {store} (lootnap claim):\n{summary}")?;
        }
        for (store, summary) in &self.dry_run {
            write!(f, "\nauto dry runs, {store} (lootnap claim --dry-run, stop before ordering):\n{summary}")?;
        }
        let (close, apart, hours) = (&self.close, &self.apart, CHECKOUT_SPACING_MS / 3_600_000);
        write!(f, "\nEpic's automatic checkouts that met a captcha, dry runs included:")?;
        write!(f, "\n  less than {hours} hours after the checkout before: {} of {}", close.captcha, close.checkouts)?;
        write!(f, "\n  later, or the first: {} of {}", apart.captcha, apart.checkouts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attempts::{Event, Mode, Outcome, format_utc, log_line};

    fn ended_line(mode: Mode, dry_run: bool, captcha: bool, captcha_passed: bool, outcome: Outcome) -> String {
        let event = Event::AttemptEnded {
            mode,
            dry_run,
            store: EPIC.into(),
            checkout_at: String::new(),
            captcha,
            captcha_passed,
            outcome,
            claimed_by: None,
            report: None,
        };
        log_line(&event, 0)
    }

    fn started_line(mode: Mode, dry_run: bool) -> String {
        log_line(&Event::CheckoutStarted { mode, dry_run, store: EPIC.into(), path: "/purchase".into() }, 0)
    }

    #[test]
    fn summary_counts_ended_attempts() {
        let manual = |captcha, captcha_passed, outcome| ended_line(Mode::Manual, false, captcha, captcha_passed, outcome);
        let start = started_line(Mode::Manual, false);
        let log = [
            start.clone(),
            manual(false, false, Outcome::Claimed),
            start.clone(),
            manual(true, true, Outcome::Claimed),
            start.clone(),
            manual(true, false, Outcome::Abandoned),
            start,
            log_line(&Event::RenewalStarted { store: EPIC.into(), with_google: true }, 0),
            log_line(&Event::RenewalEnded { store: EPIC.into(), renewed: true, reason: None }, 0),
            // From before these had more to say.
            r#"{"at":"2026-12-30T10:46:00.000Z","event":"renewal_started","store":"Epic Games"}"#.into(),
            r#"{"at":"2026-12-30T10:47:00.000Z","event":"renewal_ended","renewed":false,"store":"Epic Games"}"#.into(),
            "not json".into(),
        ]
        .join("\n");
        let summaries = summarize(&log);
        assert_eq!(
            summaries.manual,
            Summary {
                attempts: 3,
                captcha: 2,
                captcha_passed: 1,
                claimed: 2,
                abandoned: 1,
                not_claimed: 0,
                unknown: 0,
                unfinished: 1,
                open: vec![0],
            }
        );
        assert!(summaries.auto.is_empty());
    }

    #[test]
    fn an_end_belongs_to_the_start_at_its_time() {
        let unfinished = |starts: &[u64], ends: &[Option<u64>]| {
            let mut summary = Summary { open: starts.to_vec(), ..Summary::default() };
            ends.iter().for_each(|end| summary.end_checkout(*end));
            summary.open
        };
        assert_eq!(unfinished(&[5001, 9000], &[Some(5000)]), [9000], "its line may be a moment later");
        assert_eq!(unfinished(&[5000, 5400], &[Some(5400), Some(5000)]), [0; 0], "two at once, the later one ends first");
        assert_eq!(unfinished(&[5000], &[Some(1000)]), [5000], "its start was cut off");
        assert_eq!(unfinished(&[5000], &[Some(5001)]), [5000], "a start is never before its attempt");
        assert_eq!(unfinished(&[5000, 9000], &[None]), [5000], "an old line without the time");
        assert_eq!(unfinished(&[], &[None, Some(1000)]), [0; 0]);
    }

    #[test]
    fn summary_keeps_manual_auto_and_dry_runs_apart() {
        let old_manual_start = r#"{"at":"2026-12-20T18:05:09.123Z","event":"checkout_started","path":"/purchase"}"#;
        let old_manual_end = r#"{"at":"2026-12-20T18:06:09.123Z","event":"attempt_ended","checkout_at":"","captcha":false,"captcha_passed":false,"outcome":"claimed","claimed_by":"In Library"}"#;
        let old_auto_end = r#"{"at":"2026-12-20T18:06:09.123Z","event":"attempt_ended","mode":"auto","checkout_at":"","captcha":false,"captcha_passed":false,"outcome":"claimed","claimed_by":null}"#;
        let steam_end = ended_line(Mode::Auto, false, false, false, Outcome::Claimed).replace(EPIC, "Steam");
        let log = [
            steam_end,
            started_line(Mode::Auto, false),
            old_auto_end.to_string(),
            old_manual_start.to_string(),
            old_manual_end.to_string(),
            started_line(Mode::Auto, false),
            ended_line(Mode::Auto, false, true, false, Outcome::NotClaimed),
            started_line(Mode::Auto, false),
            ended_line(Mode::Auto, false, false, false, Outcome::Claimed),
            started_line(Mode::Auto, true),
            ended_line(Mode::Auto, true, true, true, Outcome::NotClaimed),
            started_line(Mode::Auto, false),
        ]
        .join("\n");
        let summaries = summarize(&log);
        assert_eq!((summaries.manual.attempts, summaries.manual.claimed), (1, 1));
        let epic = &summaries.auto[EPIC];
        assert_eq!((epic.attempts, epic.captcha, epic.claimed, epic.not_claimed, epic.unfinished), (3, 1, 2, 1, 1));
        assert_eq!(summaries.auto["Steam"].claimed, 1);
        assert_eq!((summaries.dry_run[EPIC].attempts, summaries.dry_run[EPIC].captcha_passed), (1, 1));
        assert!(!summaries.dry_run.contains_key("Steam"));
        let printed = summaries.to_string();
        assert!(printed.starts_with("since 1970-01-01, the log's oldest line:\nmanual (the owner clicked):\n  attempts: 1\n"));
        assert!(printed.contains("auto, Epic Games (lootnap claim):\n  attempts: 3\n  met a captcha: 1 (passed: 0)\n"));
        assert!(printed.contains("\nauto, Steam (lootnap claim):\n  attempts: 1\n"));
        assert!(printed.contains("\nauto dry runs, Epic Games (lootnap claim --dry-run, stop before ordering):\n  attempts: 1\n  met a captcha: 1 (passed: 1)\n"));
    }

    #[test]
    fn summary_compares_captchas_by_the_time_since_the_checkout_before() {
        const HOUR: u64 = 60 * 60 * 1000;
        let checkout = |mode, dry_run, store: &str, at: u64, captcha| {
            let started = Event::CheckoutStarted { mode, dry_run, store: store.into(), path: "p/a".into() };
            let ended = Event::AttemptEnded {
                mode,
                dry_run,
                store: store.into(),
                checkout_at: format_utc(at),
                captcha,
                captcha_passed: false,
                outcome: Outcome::NotClaimed,
                claimed_by: None,
                report: None,
            };
            // The line may be a moment later than the time the attempt keeps.
            format!("{}\n{}", log_line(&started, at + 1), log_line(&ended, at + HOUR / 60))
        };
        let log = [
            checkout(Mode::Auto, false, EPIC, 0, false),
            checkout(Mode::Auto, false, EPIC, 3 * HOUR + 1, true),
            checkout(Mode::Auto, true, EPIC, 4 * HOUR, true),
            checkout(Mode::Auto, false, "Steam", 9 * HOUR, false),
            checkout(Mode::Auto, false, EPIC, 10 * HOUR, false),
            checkout(Mode::Manual, false, EPIC, 20 * HOUR, true),
            checkout(Mode::Auto, false, EPIC, 21 * HOUR, false),
        ]
        .join("\n");
        let summaries = summarize(&log);
        assert_eq!(summaries.close, Rate { checkouts: 2, captcha: 1 }, "a dry run, and one after a manual checkout");
        assert_eq!(summaries.apart, Rate { checkouts: 3, captcha: 1 }, "the first, and not Steam's");
        assert!(summaries.to_string().ends_with(
            "\n  less than 3 hours after the checkout before: 1 of 2\n  later, or the first: 1 of 3"
        ));
    }
}
