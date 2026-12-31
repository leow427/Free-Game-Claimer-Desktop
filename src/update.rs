//! `lootnap update`: looks for a newer Lootnap and puts it in this one's place, in a process of its own like all that is not
//! the tray. The tray starts it once a day, and then starts itself again. Only what is signed with the key whose public
//! half is in tauri.conf.json gets installed. How it takes the old one's place is each system's own, in `platform`.

#[cfg_attr(target_os = "macos", path = "update/macos.rs")]
#[cfg_attr(target_os = "windows", path = "update/windows.rs")]
#[cfg_attr(target_os = "linux", path = "update/linux.rs")]
mod platform;

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tauri_plugin_updater::{Error, UpdaterExt};

use crate::attempts::{Event, Log};
pub use platform::is_installed;
#[cfg(not(target_os = "macos"))]
pub use platform::{clean_up, hand_over};

/// A newer version is in place.
pub const EXIT_UPDATED: i32 = 4;
/// There is a newer version, but it could not be installed.
pub const EXIT_NOT_INSTALLED: i32 = 5;

/// For the look-up and the download each.
const NETWORK_LIMIT: Duration = Duration::from_secs(10 * 60);
/// For the two together: no claim run starts meanwhile, also when Lootnap is quit and opened again. Longer than their own.
const LIMIT: Duration = Duration::from_secs(25 * 60);
/// For each step of putting it in place that may wait for something: from there on the process is never ended halfway.
const STEP_LIMIT: Duration = Duration::from_secs(5 * 60);
/// For a program to say its version. A virus scanner may look through a new one first.
const ANSWER_LIMIT: Duration = Duration::from_secs(30);

const INTERVAL_MS: u64 = 24 * 60 * 60 * 1000;

/// Without an answer or a whole download: right after waking there is often no network yet.
const RETRY_MS: u64 = 60 * 60 * 1000;

/// The time from which the next check is counted, for one at `at` that ended with `code`.
pub fn counts_from(code: Option<i32>, at: u64) -> u64 {
    match code {
        Some(0 | EXIT_UPDATED | EXIT_NOT_INSTALLED) => at,
        _ => at.saturating_sub(INTERVAL_MS - RETRY_MS),
    }
}

/// Also when the clock went back.
pub fn is_check_due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|last| now < last || now - last >= INTERVAL_MS)
}

/// This program's file, to start it once more.
pub fn own_exe() -> std::io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(exe) = platform::packaged() {
        return Ok(exe);
    }
    std::env::current_exe().map(|exe| replaced(&exe).unwrap_or(exe))
}

/// Whether an installer has put another version in this one's place, which only Linux lets it while Lootnap runs.
pub fn is_replaced() -> bool {
    std::env::current_exe().is_ok_and(|exe| replaced(&exe).is_some_and(|exe| exe.exists()))
}

/// Where the program was. Linux adds the mark to the name of a file that is gone, also when a new one has its place.
fn replaced(exe: &Path) -> Option<PathBuf> {
    if cfg!(any(target_os = "linux", test)) { exe.to_str()?.strip_suffix(" (deleted)").map(PathBuf::from) } else { None }
}

/// Whether the program at `exe` runs on this computer, and is `version`.
fn starts_as(exe: &Path, version: &str) -> bool {
    version_of(exe, ANSWER_LIMIT).is_some_and(|own| own == version)
}

/// None: it does not start on this computer, or does not answer within `limit`.
fn version_of(exe: &Path, limit: Duration) -> Option<String> {
    let mut asked = Command::new(exe);
    let mut child = asked.arg("version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let status = wait(&mut child, limit).ok()?;
    let mut version = String::new();
    child.stdout.take()?.read_to_string(&mut version).ok()?;
    status.success().then(|| version.trim_ascii().into())
}

/// Kills `child` if it is still going after `limit`.
fn wait(child: &mut Child, limit: Duration) -> io::Result<ExitStatus> {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if started.elapsed() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("it took too long"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn run(context: tauri::Context, data_dir: &Path, mut log: Log) -> ! {
    // The one in place runs, so nothing else is needed. Not by the tray, which can start in the middle of an update.
    #[cfg(target_os = "macos")]
    platform::clean_up();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .expect("the app starts");
    let code = match update(app.handle(), data_dir) {
        Ok(None) => 0,
        Ok(Some(version)) => {
            log.record(&Event::Updated { version });
            EXIT_UPDATED
        }
        Err(Failed::Check(error)) => {
            eprintln!("lootnap: could not look for an update: {error}");
            1
        }
        Err(Failed::Download { version, error }) => {
            eprintln!("lootnap: could not download the update: {error}");
            log.record(&Event::UpdateFailed { version, reason: "the download did not finish" });
            1
        }
        Err(Failed::Install { version, reason }) => {
            log.record(&Event::UpdateFailed { version, reason });
            EXIT_NOT_INSTALLED
        }
    };
    std::process::exit(code)
}

enum Failed {
    Check(String),
    Download { version: String, error: String },
    Install { version: String, reason: &'static str },
}

/// The version installed, or none when this is the newest.
fn update(app: &tauri::AppHandle, data_dir: &Path) -> Result<Option<String>, Failed> {
    let started = Instant::now();
    let check = |error: Error| Failed::Check(error.to_string());
    let updater = app.updater_builder().timeout(NETWORK_LIMIT).build().map_err(check)?;
    let Some(mut update) = within(LIMIT, async move { updater.check().await }).map_err(check)? else {
        return Ok(None);
    };
    // The look-up's is not handed on to it.
    update.timeout = Some(NETWORK_LIMIT);
    let version = update.version.clone();
    #[cfg(target_os = "macos")]
    if !platform::is_replaceable() {
        return Err(Failed::Install { version, reason: "Lootnap may not replace itself where it is" });
    }
    let offered = update.clone();
    // This checks its signature.
    let download = async move { offered.download(|_, _| {}, || {}).await };
    let file = within(LIMIT.saturating_sub(started.elapsed()), download).map_err(|error| match error {
        Error::Reqwest(_) | Error::Network(_) => Failed::Download { version: version.clone(), error: error.to_string() },
        _ => {
            eprintln!("lootnap: the update is refused: {error}");
            Failed::Install { version: version.clone(), reason: "the new version is not signed as it should be" }
        }
    })?;
    match platform::install(&update, &file, data_dir) {
        Ok(()) => Ok(Some(version)),
        Err(reason) => Err(Failed::Install { version, reason }),
    }
}

fn within<T: Send + 'static>(
    limit: Duration,
    work: impl Future<Output = Result<T, Error>> + Send + 'static,
) -> Result<T, Error> {
    let (sender, receiver) = mpsc::channel();
    tauri::async_runtime::spawn(async move { sender.send(work.await) });
    receiver.recv_timeout(limit).unwrap_or_else(|_| Err(Error::Network("it took too long".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_tells_what_is_new_in_this_version() {
        let release = format!("const RELEASE = \"{}\";", env!("CARGO_PKG_VERSION"));
        assert!(include_str!("../page/whats-new.ts").contains(&release), "page/whats-new.ts still has another version's news (docs/releasing.md)");
    }

    #[test]
    fn looking_and_downloading_end_at_their_limit() {
        assert_eq!(within(Duration::from_secs(60), async { Ok(1) }).unwrap(), 1);
        let endless = within(Duration::from_millis(20), std::future::pending::<Result<(), Error>>());
        assert!(matches!(endless, Err(Error::Network(_))), "a download that did not finish");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_does_not_answer_is_ended() {
        let mut hanging = Command::new("sleep").arg("60").spawn().unwrap();
        let started = Instant::now();
        assert!(wait(&mut hanging, Duration::from_millis(50)).is_err());
        assert!(started.elapsed() < Duration::from_secs(30));
        assert!(hanging.try_wait().unwrap().is_some_and(|status| !status.success()));
        assert!(wait(&mut Command::new("true").spawn().unwrap(), Duration::from_secs(60)).unwrap().success());
    }

    #[cfg(unix)]
    #[test]
    fn only_a_program_that_says_the_version_starts_as_it() {
        assert!(starts_as(Path::new("/bin/echo"), "version"));
        assert!(!starts_as(Path::new("/bin/echo"), "9.0.0"));
        assert!(!starts_as(Path::new("/nonexistent"), "version"));
    }

    #[test]
    fn a_check_without_an_answer_is_due_again_in_an_hour() {
        const NOW: u64 = 1_800_000_000_000;
        for code in [Some(0), Some(EXIT_UPDATED), Some(EXIT_NOT_INSTALLED)] {
            assert_eq!(counts_from(code, NOW), NOW);
        }
        // No network, a claim run still going, stopped.
        for code in [Some(1), Some(crate::EXIT_BUSY), None] {
            let last = counts_from(code, NOW);
            assert!(!is_check_due(Some(last), NOW + RETRY_MS - 1), "{code:?}");
            assert!(is_check_due(Some(last), NOW + RETRY_MS), "{code:?}");
        }
    }

    #[test]
    fn a_replaced_program_is_known_by_its_name() {
        assert_eq!(replaced(Path::new("/usr/bin/lootnap (deleted)")), Some("/usr/bin/lootnap".into()));
        assert_eq!(replaced(Path::new("/usr/bin/lootnap")), None);
        assert!(!is_replaced());
        assert_eq!(own_exe().unwrap(), std::env::current_exe().unwrap());
    }

    #[test]
    fn a_check_is_due_once_a_day() {
        assert!(is_check_due(None, 0));
        assert!(!is_check_due(Some(5), 5 + INTERVAL_MS - 1));
        assert!(is_check_due(Some(5), 5 + INTERVAL_MS));
        assert!(is_check_due(Some(5), 4), "the clock went back");
    }
}
