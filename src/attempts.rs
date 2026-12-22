//! The attempt log: the store window's state as the probe reads it, claim attempts tracked from a
//! sequence of those states, upstream's reports from claim runs, one JSON object per log line, and the
//! summary `fgcd log` prints.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Url;

use crate::flow::CHECKOUT_SPACING_MS;

/// How long a closed checkout gets to show a claim ("In Library" can follow the frame closing).
const CHECKOUT_GONE_GRACE_MS: u64 = 15_000;

/// The only store whose checkout the probe (probe.js) can follow.
pub const EPIC: &str = "Epic Games";

/// Several times what the probe sends.
const MAX_PROBE_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageState {
    pub origin: String,
    pub path: String,
    /// `None`: Epic's header has not said yet, or this is no store page.
    pub signed_in: Option<bool>,
    pub security_check: bool,
    pub captcha: bool,
    pub checkout_path: Option<String>,
    /// "free" or "paid", as the checkout's order button says.
    pub order: Option<String>,
    /// "confirmed" or "launcher prompt".
    pub done: Option<String>,
    /// Buy buttons reading "In Library".
    pub owned: u32,
}

#[derive(Debug, Deserialize)]
pub struct Probe {
    #[serde(flatten)]
    pub page: PageState,
    pub user_agent: String,
}

/// The probe returns a JSON string, which the webview hands over JSON-encoded once more. It runs in the page's own
/// world, so the page can change what it returns: only what probe.js can send is taken.
pub fn parse_probe(raw: &str) -> Option<Probe> {
    if raw.len() > MAX_PROBE_BYTES {
        return None;
    }
    let json: String = serde_json::from_str(raw).ok()?;
    let probe: Probe = serde_json::from_str(&json).ok()?;
    let page = &probe.page;
    let is_path = |path: &str| path.starts_with('/') && !path.contains(['?', '#', '@']);
    let is_known = is_page_origin(&page.origin)
        && (page.path == "(other)" || is_path(&page.path))
        && page.checkout_path.as_deref().is_none_or(is_path)
        && matches!(page.order.as_deref(), None | Some("free" | "paid"))
        && matches!(page.done.as_deref(), None | Some("confirmed" | "launcher prompt"));
    is_known.then_some(probe)
}

/// `location.origin`, which is "null" on about:blank.
fn is_page_origin(origin: &str) -> bool {
    let is_bare = |url: Url| ["http", "https"].contains(&url.scheme()) && url.origin().ascii_serialization() == origin;
    origin == "null" || Url::parse(origin).is_ok_and(is_bare)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Claimed,
    Abandoned,
    /// An automated attempt upstream's script ended without a claim; `report` says why.
    NotClaimed,
    Unknown,
}

/// Who drove the checkout: the owner by hand in the sign-in window, or upstream's script in `fgcd claim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Manual,
    Auto,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    AppStarted { version: String },
    AppQuit,
    SigninOpened { store: String },
    WindowClosed,
    UserAgent { value: String },
    Popup { origin: String },
    Page(PageState),
    /// `path`: the checkout's path for a manual attempt; for an automated one Epic's product ("p/<slug>") or the
    /// page's address without its query. An Epic attempt starts with its checkout, another store's as its claim
    /// tab is told to claim.
    CheckoutStarted {
        mode: Mode,
        #[serde(skip_serializing_if = "is_false")]
        dry_run: bool,
        store: String,
        path: String,
    },
    CaptchaShown,
    CaptchaCleared,
    AttemptEnded {
        mode: Mode,
        #[serde(skip_serializing_if = "is_false")]
        dry_run: bool,
        store: String,
        checkout_at: String,
        captcha: bool,
        captcha_passed: bool,
        outcome: Outcome,
        claimed_by: Option<String>,
        /// Automated attempts: why it ended, from upstream's last report.
        #[serde(skip_serializing_if = "Option::is_none")]
        report: Option<String>,
    },
    ClaimRunStarted { trigger: &'static str, product: Option<String> },
    /// A message upstream's script sent: its action and, for `reportHealth`, the problem, the detail key and the
    /// checkout steps FGCD knows from its note. Never the rest of that free text.
    Report {
        store: String,
        product: Option<String>,
        action: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail_key: Option<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        steps: Vec<String>,
    },
    /// Something from a page that was not acted on.
    Rejected { reason: String },
    WindowShown { store: String },
    /// A claim met a check only the user can pass.
    NeedsUser { product: String, quiet: bool },
    /// Not opened in a quiet run: its quiet retries are used up, or the next is not due.
    LeftForUser { product: String },
    /// Not opened in a quiet run: too close to the last Epic checkout.
    HeldForNextRun { product: String },
    /// Its claim page closed before upstream's script there was told to claim.
    PageNotReached { store: String, path: String },
    /// Epic's sign-in page was opened hidden, to sign the user in by itself.
    RenewalStarted { store: String },
    /// `renewed`: Epic did it, not the user in the claim's window meanwhile.
    RenewalEnded { store: String, renewed: bool },
    GiveawayMissed { title: String },
    ClaimRunEnded { summary: String },
}

/// The attempt log file, user-only. Every line also goes to stdout.
pub struct Log(File);

impl Log {
    pub fn open(path: &Path) -> std::io::Result<Log> {
        fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        // Also tightens a log created by an earlier run.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        Ok(Log(file))
    }

    pub fn record(&mut self, event: &Event) {
        let line = log_line(event, now_ms());
        // One write per line: the tray app and a claim run it started append to the same file.
        if let Err(error) = self.0.write_all(format!("{line}\n").as_bytes()) {
            eprintln!("fgcd: could not write the attempt log: {error}");
        }
        // println! panics, and so ends a claim run, once nobody reads stdout.
        let _ = writeln!(std::io::stdout(), "{line}");
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

pub fn log_line(event: &Event, now_ms: u64) -> String {
    let mut entry = serde_json::to_value(event).expect("events serialize");
    entry
        .as_object_mut()
        .expect("events are objects")
        .insert("at".into(), Value::String(format_utc(now_ms)));
    entry.to_string()
}

struct Attempt {
    checkout_at: String,
    page_path: String,
    owned_at_start: u32,
    captcha: bool,
    captcha_up: bool,
    captcha_passed: bool,
    checkout_gone_at: Option<u64>,
}

#[derive(Default)]
pub struct Tracker {
    last: Option<PageState>,
    attempt: Option<Attempt>,
}

impl Tracker {
    pub fn observe(&mut self, page: PageState, now_ms: u64) -> Vec<Event> {
        let mut events = Vec::new();
        if self.last.as_ref() != Some(&page) {
            events.push(Event::Page(page.clone()));
        }
        let owned_before = self.last.as_ref().map_or(page.owned, |last| last.owned);

        if self.attempt.is_none()
            && let Some(path) = &page.checkout_path
        {
            self.attempt = Some(Attempt {
                checkout_at: format_utc(now_ms),
                page_path: page.path.clone(),
                owned_at_start: owned_before,
                captcha: false,
                captcha_up: false,
                captcha_passed: false,
                checkout_gone_at: None,
            });
            events.push(Event::CheckoutStarted { mode: Mode::Manual, dry_run: false, store: EPIC.into(), path: path.clone() });
        }

        if let Some(attempt) = &mut self.attempt {
            if page.captcha && !attempt.captcha_up {
                attempt.captcha = true;
                attempt.captcha_up = true;
                attempt.captcha_passed = false;
                events.push(Event::CaptchaShown);
            } else if !page.captcha && attempt.captcha_up {
                attempt.captcha_up = false;
                // Gone with the checkout still there means solved; gone with it means the checkout was closed.
                attempt.captcha_passed = page.checkout_path.is_some() || page.done.is_some();
                events.push(Event::CaptchaCleared);
            }

            let claimed_by = page
                .done
                .clone()
                .or_else(|| (page.owned > attempt.owned_at_start).then(|| "In Library".to_string()));
            if let Some(claimed_by) = claimed_by {
                if attempt.captcha_up {
                    attempt.captcha_passed = true;
                }
                events.push(self.end(Outcome::Claimed, Some(claimed_by)));
            } else if page.checkout_path.is_some() {
                attempt.checkout_gone_at = None;
            } else {
                let gone_at = *attempt.checkout_gone_at.get_or_insert(now_ms);
                if now_ms.saturating_sub(gone_at) >= CHECKOUT_GONE_GRACE_MS {
                    let outcome = if page.path == attempt.page_path {
                        Outcome::Abandoned
                    } else {
                        Outcome::Unknown
                    };
                    events.push(self.end(outcome, None));
                }
            }
        }

        self.last = Some(page);
        events
    }

    /// The window closed or the app quit: an open attempt ends unknown.
    pub fn close(&mut self) -> Vec<Event> {
        self.last = None;
        if self.attempt.is_some() {
            vec![self.end(Outcome::Unknown, None)]
        } else {
            Vec::new()
        }
    }

    fn end(&mut self, outcome: Outcome, claimed_by: Option<String>) -> Event {
        let attempt = self.attempt.take().expect("an attempt is open");
        Event::AttemptEnded {
            mode: Mode::Manual,
            dry_run: false,
            store: EPIC.into(),
            checkout_at: attempt.checkout_at,
            captcha: attempt.captcha,
            captcha_passed: attempt.captcha_passed,
            outcome,
            claimed_by,
            report: None,
        }
    }
}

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
    started: u32,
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
        // Lines from before claim runs existed have no mode: the owner clicked.
        // Lines from before the other stores existed name none: Epic's.
        let store = entry["store"].as_str().unwrap_or(EPIC).to_string();
        if store == EPIC {
            let time = |name: &str| entry[name].as_str().and_then(parse_utc);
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
            Some("checkout_started") => summary.started += 1,
            Some("attempt_ended") => {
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
        summary.unfinished = summary.started.saturating_sub(summary.attempts);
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
        write!(f, "manual (the owner clicked):\n{}", self.manual)?;
        for (store, summary) in &self.auto {
            write!(f, "\nauto, {store} (fgcd claim):\n{summary}")?;
        }
        for (store, summary) in &self.dry_run {
            write!(f, "\nauto dry runs, {store} (fgcd claim --dry-run, stop before ordering):\n{summary}")?;
        }
        let (close, apart, hours) = (&self.close, &self.apart, CHECKOUT_SPACING_MS / 3_600_000);
        write!(f, "\nEpic's automatic checkouts that met a captcha, dry runs included:")?;
        write!(f, "\n  less than {hours} hours after the checkout before: {} of {}", close.captcha, close.checkouts)?;
        write!(f, "\n  later, or the first: {} of {}", apart.captcha, apart.checkouts)
    }
}

/// "2026-12-20T18:05:09.123Z"
pub fn format_utc(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, day_secs) = (secs / 86_400, secs % 86_400);
    // Howard Hinnant's civil_from_days, for days since 1970-01-01.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        day_secs / 3600,
        day_secs / 60 % 60,
        day_secs % 60,
        ms % 1000
    )
}

/// The other way round, for the times upstream stores: `Date.toISOString()`.
pub fn parse_utc(text: &str) -> Option<u64> {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    if text.len() != 24 || !text.ends_with('Z') {
        return None;
    }
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    // Howard Hinnant's days_from_civil.
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let secs = days * 86_400 + number(11, 13)? * 3600 + number(14, 16)? * 60 + number(17, 19)?;
    u64::try_from(secs * 1000 + number(20, 23)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product_page() -> PageState {
        PageState {
            origin: "https://store.epicgames.com".into(),
            path: "/en-US/p/some-game".into(),
            signed_in: Some(true),
            security_check: false,
            captcha: false,
            checkout_path: None,
            order: None,
            done: None,
            owned: 0,
        }
    }

    fn in_checkout(page: &PageState) -> PageState {
        PageState {
            checkout_path: Some("/purchase".into()),
            order: Some("free".into()),
            ..page.clone()
        }
    }

    fn ended(events: &[Event]) -> Option<&Event> {
        events.iter().find(|event| matches!(event, Event::AttemptEnded { .. }))
    }

    #[test]
    fn page_state_is_logged_only_when_it_changes() {
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(product_page(), 0), vec![Event::Page(product_page())]);
        assert!(tracker.observe(product_page(), 1000).is_empty());
    }

    #[test]
    fn claim_without_captcha_ends_claimed_by_in_library() {
        let mut tracker = Tracker::default();
        let page = product_page();
        tracker.observe(page.clone(), 0);
        let started = tracker.observe(in_checkout(&page), 1000);
        assert!(started.contains(&Event::CheckoutStarted { mode: Mode::Manual, dry_run: false, store: EPIC.into(), path: "/purchase".into() }));
        let events = tracker.observe(PageState { owned: 1, ..page }, 2000);
        assert_eq!(
            ended(&events),
            Some(&Event::AttemptEnded {
                mode: Mode::Manual,
                dry_run: false,
                store: EPIC.into(),
                checkout_at: format_utc(1000),
                captcha: false,
                captcha_passed: false,
                outcome: Outcome::Claimed,
                claimed_by: Some("In Library".into()),
                report: None,
            })
        );
    }

    #[test]
    fn captcha_solved_then_confirmed_counts_as_passed() {
        let mut tracker = Tracker::default();
        let page = product_page();
        let checkout = in_checkout(&page);
        tracker.observe(page.clone(), 0);
        tracker.observe(checkout.clone(), 1000);
        let shown = tracker.observe(PageState { captcha: true, ..checkout.clone() }, 2000);
        assert!(shown.contains(&Event::CaptchaShown));
        let cleared = tracker.observe(checkout.clone(), 3000);
        assert!(cleared.contains(&Event::CaptchaCleared));
        let events = tracker.observe(PageState { done: Some("confirmed".into()), ..checkout }, 4000);
        assert!(matches!(
            ended(&events),
            Some(Event::AttemptEnded { captcha: true, captcha_passed: true, outcome: Outcome::Claimed, .. })
        ));
    }

    #[test]
    fn checkout_closed_under_captcha_is_abandoned_after_the_grace() {
        let mut tracker = Tracker::default();
        let page = product_page();
        tracker.observe(page.clone(), 0);
        tracker.observe(PageState { captcha: true, ..in_checkout(&page) }, 1000);
        assert!(ended(&tracker.observe(page.clone(), 2000)).is_none());
        let events = tracker.observe(page, 2000 + CHECKOUT_GONE_GRACE_MS);
        assert!(matches!(
            ended(&events),
            Some(Event::AttemptEnded { captcha: true, captcha_passed: false, outcome: Outcome::Abandoned, .. })
        ));
    }

    #[test]
    fn checkout_closed_then_page_left_is_unknown() {
        let mut tracker = Tracker::default();
        let page = product_page();
        tracker.observe(page.clone(), 0);
        tracker.observe(in_checkout(&page), 1000);
        let elsewhere = PageState { path: "/en-US/free-games".into(), ..page };
        tracker.observe(elsewhere.clone(), 2000);
        let events = tracker.observe(elsewhere, 2000 + CHECKOUT_GONE_GRACE_MS);
        assert!(matches!(ended(&events), Some(Event::AttemptEnded { outcome: Outcome::Unknown, .. })));
    }

    #[test]
    fn closing_the_window_mid_checkout_ends_unknown() {
        let mut tracker = Tracker::default();
        let page = product_page();
        tracker.observe(page.clone(), 0);
        tracker.observe(in_checkout(&page), 1000);
        assert!(matches!(
            tracker.close().as_slice(),
            [Event::AttemptEnded { outcome: Outcome::Unknown, .. }]
        ));
        assert!(tracker.close().is_empty());
    }

    #[test]
    fn log_line_is_flat_json_with_time() {
        let line = log_line(&Event::CheckoutStarted { mode: Mode::Manual, dry_run: false, store: EPIC.into(), path: "/purchase".into() }, 0);
        assert_eq!(
            line,
            r#"{"at":"1970-01-01T00:00:00.000Z","event":"checkout_started","mode":"manual","path":"/purchase","store":"Epic Games"}"#
        );
        let page: Value = serde_json::from_str(&log_line(&Event::Page(product_page()), 0)).unwrap();
        assert_eq!(page["event"], "page");
        assert_eq!(page["signed_in"], true);
    }

    #[test]
    fn probe_result_is_parsed_from_its_doubly_encoded_string() {
        let inner = r#"{"origin":"https://store.epicgames.com","path":"/en-US/free-games","signed_in":null,"security_check":false,"captcha":false,"checkout_path":null,"order":null,"done":null,"owned":0,"user_agent":"UA"}"#;
        let probe = parse_probe(&serde_json::to_string(inner).unwrap()).unwrap();
        assert_eq!(probe.page.path, "/en-US/free-games");
        assert_eq!(probe.page.signed_in, None);
        assert_eq!(probe.user_agent, "UA");
        assert!(parse_probe("").is_none());
        assert!(parse_probe("null").is_none());
    }

    #[test]
    fn only_what_the_probe_can_send_is_taken() {
        let parse = |field: &str, value: Value| {
            let mut probe = serde_json::to_value(product_page()).unwrap();
            probe["user_agent"] = "UA".into();
            probe[field] = value;
            parse_probe(&serde_json::to_string(&probe.to_string()).unwrap())
        };
        for (field, value) in [
            ("origin", "null"),
            ("origin", "http://localhost:8080"),
            ("path", "(other)"),
            ("path", "/"),
            ("checkout_path", "/en-US/purchase"),
            ("order", "free"),
            ("order", "paid"),
            ("done", "confirmed"),
            ("done", "launcher prompt"),
        ] {
            assert!(parse(field, value.into()).is_some(), "{field}: {value}");
        }
        for (field, value) in [
            ("origin", ""),
            ("origin", "https://store.epicgames.com/"),
            ("origin", "https://store.epicgames.com/u/some-name"),
            ("origin", "https://name@store.epicgames.com"),
            ("origin", "file:///etc"),
            ("path", ""),
            ("path", "some-name"),
            ("path", "/en-US/p/some-game?token=1"),
            ("path", "/en-US/p/some-game#token"),
            ("path", "/p/name@mail.example"),
            ("checkout_path", "/purchase?token=1"),
            ("order", "some-name"),
            ("done", ""),
            ("user_agent", &"x".repeat(MAX_PROBE_BYTES)),
        ] {
            assert!(parse(field, value.into()).is_none(), "{field}: {value}");
        }
    }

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
            log_line(&Event::RenewalStarted { store: EPIC.into() }, 0),
            log_line(&Event::RenewalEnded { store: EPIC.into(), renewed: true }, 0),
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
                started: 4,
            }
        );
        assert!(summaries.auto.is_empty());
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
        assert!(printed.starts_with("manual (the owner clicked):\n  attempts: 1\n"));
        assert!(printed.contains("auto, Epic Games (fgcd claim):\n  attempts: 3\n  met a captcha: 1 (passed: 0)\n"));
        assert!(printed.contains("\nauto, Steam (fgcd claim):\n  attempts: 1\n"));
        assert!(printed.contains("\nauto dry runs, Epic Games (fgcd claim --dry-run, stop before ordering):\n  attempts: 1\n  met a captcha: 1 (passed: 1)\n"));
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

    #[test]
    fn format_utc_matches_known_dates() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(format_utc(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(format_utc(1_798_221_909_123), "2026-12-25T18:05:09.123Z");
        for ms in [0, 951_782_400_000, 1_798_221_909_123, 1_772_323_199_999] {
            assert_eq!(parse_utc(&format_utc(ms)), Some(ms));
        }
        for text in ["", "tomorrow", "2026-12-25", "2026-12-25T18:05:09.123+", "ééééééééééé2"] {
            assert_eq!(parse_utc(text), None, "{text}");
        }
    }
}
