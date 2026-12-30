//! The attempt log: what Lootnap, upstream's scripts in claim runs and the owner's own checkouts did, one JSON object per
//! line. `tracker` follows a checkout by hand in the sign-in window, `summary` is what `lootnap log` prints.

#[cfg(test)]
mod acceptance;
mod summary;
mod tracker;

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;

pub use summary::summarize;
pub use tracker::PageState;
pub use tracker::{Tracker, parse_probe};

/// Reads an Epic page's state, for `parse_probe`.
pub const PROBE: &str = include_str!("probe.js");
/// The only store whose checkout it can follow.
pub const EPIC: &str = "Epic Games";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Claimed,
    Abandoned,
    /// An automated attempt upstream's script ended without a claim; `report` says why.
    NotClaimed,
    Unknown,
}

/// Who drove the checkout: the owner by hand in the sign-in window, or upstream's script in `lootnap claim`.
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
    Updated { version: String },
    /// There is a newer version, but it could not be put in place. `reason`: never the updater's own words, which can
    /// name a signed address or the user's home.
    UpdateFailed { version: String, reason: &'static str },
    SigninOpened { store: String },
    StoreOpened { store: String },
    WindowClosed,
    UserAgent { value: String },
    Popup { origin: String },
    /// `site`: the last one it was on, none if it stayed empty. `by`: "page", "user", or "window" if the window that opened
    /// it took it along.
    PopupClosed { site: Option<String>, by: &'static str },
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
    /// checkout steps Lootnap knows from its note. Never the rest of that free text.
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
    /// The process of its claim page crashed.
    PageCrashed { store: String, path: String },
    /// A claim there needs the user's Epic account linked to the store's.
    LinkNeeded { store: String },
    /// Epic's sign-in page was opened hidden, to sign the user in by itself.
    /// `with_google`: that is the known way in, so its button may be pressed.
    RenewalStarted { store: String, with_google: bool },
    /// Lootnap pressed the Google button there, for a user who signs in that way.
    GooglePressed { store: String },
    /// `reason`: why it did not work (`why_not` in src/claim/renewal.rs).
    RenewalEnded {
        store: String,
        renewed: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<&'static str>,
    },
    /// Whether a store's own page, or Fab's answer, showed the user as signed in; null if neither came.
    SignInChecked { store: String, signed_in: Option<bool> },
    GiveawayMissed { title: String },
    ClaimRunEnded { summary: String },
}

/// Years of claim runs.
const MAX_BYTES: u64 = 5_000_000;
/// Half at most: `trim_file` copies the newest part over the oldest, and the two may not overlap.
const KEPT_BYTES: u64 = MAX_BYTES / 2;

/// The attempt log file, user-only. Every line also goes to stdout.
pub struct Log {
    file: File,
    path: PathBuf,
}

impl Log {
    pub fn open(path: &Path) -> std::io::Result<Log> {
        fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        // Windows locks no file that is open for appending only.
        let file = OpenOptions::new().create(true).read(true).append(true).open(path)?;
        // Also tightens a log created by an earlier run.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        Ok(Log { file, path: path.into() })
    }

    pub fn record(&mut self, event: &Event) {
        let line = log_line(event, now_ms());
        if let Err(error) = self.append(&line) {
            eprintln!("lootnap: could not write the attempt log: {error}");
        }
        // println! panics, and so ends a claim run, once nobody reads stdout.
        let _ = writeln!(std::io::stdout(), "{line}");
    }

    /// One write per line: the tray app and a claim run it started append to the same file.
    fn append(&mut self, line: &str) -> std::io::Result<()> {
        // Against `trim`, and against a line of another process between the look at the end and the write. A file system
        // without locks still gets its lines.
        let _ = self.file.lock();
        // A full disk or a power cut can tear a line, which would take this one with it.
        let gap = if self.ends_torn() { "\n" } else { "" };
        let written = self.file.write_all(format!("{gap}{line}\n").as_bytes());
        let _ = self.file.unlock();
        written
    }

    /// Moves only where the file is read: appending goes to its end all the same.
    fn ends_torn(&mut self) -> bool {
        let mut last = [0];
        // Fails for an empty file, which has no line to tear.
        self.file.seek(SeekFrom::End(-1)).and_then(|_| self.file.read_exact(&mut last)).is_ok() && last != *b"\n"
    }

    /// Drops the oldest lines of a log that has grown too large.
    pub fn trim(&self) {
        if let Err(error) = trim_file(&self.path) {
            eprintln!("lootnap: could not shorten the attempt log: {error}");
        }
    }
}

/// In place, since other processes have the file open: after a rename they would write to one nobody reads. They append,
/// so their next line goes to the new end, and the lock keeps them from writing meanwhile. What can go wrong: a run
/// started by a Lootnap from before the lock may lose a line written in these milliseconds; stopped halfway, the
/// file keeps its newest lines and has a torn line and some lines twice.
fn trim_file(path: &Path) -> std::io::Result<()> {
    // Not the log's own handle, which can write at the end only.
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    file.lock()?;
    if file.metadata()?.len() <= MAX_BYTES {
        return Ok(());
    }
    file.seek(SeekFrom::End(-(KEPT_BYTES as i64)))?;
    let mut newest = Vec::new();
    file.read_to_end(&mut newest)?;
    let newest = whole_lines(&newest);
    file.rewind()?;
    file.write_all(newest)?;
    file.set_len(newest.len() as u64)
}

/// The newest whole lines of the log at `path`, `max` bytes at most.
pub fn newest_lines(path: &Path, max: u64) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    // Only against `trim_file`, as in `append`.
    let _ = file.lock_shared();
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(max)))?;
    let mut newest = Vec::new();
    file.read_to_end(&mut newest)?;
    let newest = if length > max { whole_lines(&newest) } else { &newest };
    Ok(String::from_utf8_lossy(newest).trim_end().into())
}

/// Without the first line, which the cut may have torn.
fn whole_lines(tail: &[u8]) -> &[u8] {
    let end = tail.iter().position(|byte| *byte == b'\n').map_or(tail.len(), |at| at + 1);
    &tail[end..]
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
    use serde_json::json;

    #[test]
    fn log_line_is_flat_json_with_time() {
        let line = log_line(&Event::CheckoutStarted { mode: Mode::Manual, dry_run: false, store: EPIC.into(), path: "/purchase".into() }, 0);
        assert_eq!(
            line,
            r#"{"at":"1970-01-01T00:00:00.000Z","event":"checkout_started","mode":"manual","path":"/purchase","store":"Epic Games"}"#
        );
        let page = json!({ "origin": "null", "path": "/", "signed_in": true, "security_check": false, "captcha": false, "owned": 0 });
        let page: Value = serde_json::from_str(&log_line(&Event::Page(serde_json::from_value(page).unwrap()), 0)).unwrap();
        assert_eq!(page["event"], "page");
        assert_eq!(page["signed_in"], true);
    }

    #[test]
    fn a_look_without_an_answer_is_logged_as_one() {
        let line = log_line(&Event::SignInChecked { store: "GOG".into(), signed_in: None }, 0);
        assert_eq!(line, r#"{"at":"1970-01-01T00:00:00.000Z","event":"sign_in_checked","signed_in":null,"store":"GOG"}"#);
    }

    #[test]
    fn a_renewal_says_how_it_began_and_only_a_failed_one_why() {
        let line = |event: Event| log_line(&event, 0).replace(r#""at":"1970-01-01T00:00:00.000Z","#, "");
        let ended = |renewed, reason| line(Event::RenewalEnded { store: EPIC.into(), renewed, reason });
        assert_eq!(line(Event::RenewalStarted { store: EPIC.into(), with_google: true }), r#"{"event":"renewal_started","store":"Epic Games","with_google":true}"#);
        assert_eq!(ended(true, None), r#"{"event":"renewal_ended","renewed":true,"store":"Epic Games"}"#);
        assert_eq!(ended(false, Some("no_popup")), r#"{"event":"renewal_ended","reason":"no_popup","renewed":false,"store":"Epic Games"}"#);
    }

    #[test]
    fn a_cut_log_starts_with_a_whole_line() {
        assert_eq!(whole_lines(b"rn\"}\n{\"a\":1}\n{\"b\":2}\n"), b"{\"a\":1}\n{\"b\":2}\n");
        assert_eq!(whole_lines(b"\n{\"a\":1}\n"), b"{\"a\":1}\n");
        assert_eq!(whole_lines(b"torn"), b"");
    }

    #[test]
    fn the_newest_lines_of_the_log_are_whole() {
        let directory = std::env::temp_dir().join(format!("lootnap-newest-test-{}", std::process::id()));
        let path = directory.join("attempts.jsonl");
        assert!(newest_lines(&path, 100).is_err(), "no log yet");
        fs::create_dir_all(&directory).unwrap();
        let lines: Vec<String> = (0..50).map(|n| format!("{{\"title\":\"é\",\"n\":{n}}}")).collect();
        fs::write(&path, format!("{}\n", lines.join("\n"))).unwrap();
        assert_eq!(newest_lines(&path, 1_000_000).unwrap(), lines.join("\n"), "all of a short one");
        for max in 0..200 {
            let newest = newest_lines(&path, max).unwrap();
            assert!(newest.len() as u64 <= max);
            let kept = newest.lines().count();
            assert_eq!(newest, lines[lines.len() - kept..].join("\n"));
        }
        assert!(newest_lines(&path, 200).unwrap().lines().count() > 5);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_line_after_a_torn_one_starts_anew() {
        let directory = std::env::temp_dir().join(format!("lootnap-append-test-{}", std::process::id()));
        let path = directory.join("attempts.jsonl");
        let mut log = Log::open(&path).unwrap();
        log.append("1").unwrap();
        log.append("2").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "1\n2\n", "an empty file and a whole line need nothing");
        fs::write(&path, "1\n{\"torn\":\"\u{e9}").unwrap();
        log.append("3").unwrap();
        log.append("4").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "1\n{\"torn\":\"\u{e9}\n3\n4\n");
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn trimming_keeps_the_newest_lines_and_loses_none_written_meanwhile() {
        let directory = std::env::temp_dir().join(format!("lootnap-log-test-{}", std::process::id()));
        let path = directory.join("attempts.jsonl");
        let log = Log::open(&path).unwrap();
        fs::write(&path, "{\"small\":true}\n").unwrap();
        log.trim();
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"small\":true}\n", "nothing to trim");

        let old: String = (0..400_000).map(|n| format!("{{\"old\":{n}}}\n")).collect();
        assert!(old.len() as u64 > MAX_BYTES);
        fs::write(&path, &old).unwrap();
        // Each with a handle of its own, as other processes have.
        let writers: Vec<_> = (0..4)
            .map(|writer| {
                let mut log = Log::open(&path).unwrap();
                std::thread::spawn(move || (0..2_000).for_each(|n| log.append(&format!("{{\"new\":[{writer},{n}]}}")).unwrap()))
            })
            .collect();
        log.trim();
        writers.into_iter().for_each(|writer| writer.join().unwrap());

        let text = fs::read_to_string(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        drop(log);
        fs::remove_dir_all(&directory).unwrap();
        assert!((text.len() as u64) < MAX_BYTES);
        let lines: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).expect("no line is torn")).collect();
        let kept: Vec<u64> = lines.iter().filter_map(|line| line["old"].as_u64()).collect();
        assert!(kept.iter().copied().eq(400_000 - kept.len() as u64..400_000), "the newest, each once and in order");
        assert_eq!(lines.iter().filter(|line| line["new"].is_array()).count(), 4 * 2_000);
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
