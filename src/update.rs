//! `fgcd update`: looks for a newer FGCD and puts it in this one's place, in a process of its own like all that is not
//! the tray. The tray starts it once a day, and then starts itself again. Only what is signed with the key whose public
//! half is in tauri.conf.json gets installed. How it takes the old one's place is each system's own, in `platform`.

#[cfg_attr(target_os = "macos", path = "update/macos.rs")]
#[cfg_attr(target_os = "windows", path = "update/windows.rs")]
#[cfg_attr(target_os = "linux", path = "update/linux.rs")]
mod platform;

use std::path::{Path, PathBuf};
use std::time::Duration;

use tauri_plugin_updater::{Error, UpdaterExt};

use crate::attempts::{Event, Log};
#[cfg(not(target_os = "macos"))]
pub use platform::clean_up;
#[cfg(target_os = "linux")]
pub use platform::hand_over;
pub use platform::is_installed;

/// A newer version is in place.
pub const EXIT_UPDATED: i32 = 4;
/// There is a newer version, but it could not be installed.
pub const EXIT_NOT_INSTALLED: i32 = 5;

/// For the look-up and the download each.
const NETWORK_LIMIT: Duration = Duration::from_secs(10 * 60);
/// For all of it: no claim run starts meanwhile, also when FGCD is quit and opened again. Longer than the two above.
const LIMIT: Duration = Duration::from_secs(25 * 60);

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

/// Whether an installer has put another version in this one's place, which only Linux lets it while FGCD runs.
pub fn is_replaced() -> bool {
    std::env::current_exe().is_ok_and(|exe| replaced(&exe).is_some_and(|exe| exe.exists()))
}

/// Where the program was. Linux adds the mark to the name of a file that is gone, also when a new one has its place.
fn replaced(exe: &Path) -> Option<PathBuf> {
    if cfg!(any(target_os = "linux", test)) { exe.to_str()?.strip_suffix(" (deleted)").map(PathBuf::from) } else { None }
}

/// Whether the program at `exe` runs on this computer, and is `version`.
#[cfg(not(target_os = "macos"))]
fn starts_as(exe: &Path, version: &str) -> bool {
    let output = std::process::Command::new(exe).arg("version").output();
    output.is_ok_and(|output| output.status.success() && output.stdout.trim_ascii() == version.as_bytes())
}

pub fn run(context: tauri::Context, data_dir: &Path, mut log: Log) -> ! {
    std::thread::spawn(|| {
        std::thread::sleep(LIMIT);
        // Only putting it in place can take that long, as when macOS refuses it and the updater wants a password after all.
        std::process::exit(EXIT_NOT_INSTALLED)
    });
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .expect("the app starts");
    let code = match tauri::async_runtime::block_on(update(app.handle(), data_dir)) {
        Ok(None) => 0,
        Ok(Some(version)) => {
            log.record(&Event::Updated { version });
            EXIT_UPDATED
        }
        Err(Failed::Check(error)) => {
            eprintln!("fgcd: could not look for an update: {error}");
            1
        }
        Err(Failed::Download { version, error }) => {
            eprintln!("fgcd: could not download the update: {error}");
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
async fn update(app: &tauri::AppHandle, data_dir: &Path) -> Result<Option<String>, Failed> {
    let check = |error: Error| Failed::Check(error.to_string());
    let updater = app.updater_builder().timeout(NETWORK_LIMIT).build().map_err(check)?;
    let Some(mut update) = updater.check().await.map_err(check)? else {
        return Ok(None);
    };
    // The look-up's is not handed on to it.
    update.timeout = Some(NETWORK_LIMIT);
    let version = update.version.clone();
    #[cfg(target_os = "macos")]
    if !platform::is_replaceable() {
        return Err(Failed::Install { version, reason: "FGCD may not replace itself where it is" });
    }
    // This checks its signature.
    let file = update.download(|_, _| {}, || {}).await.map_err(|error| match error {
        Error::Reqwest(_) | Error::Network(_) => Failed::Download { version: version.clone(), error: error.to_string() },
        _ => {
            eprintln!("fgcd: the update is refused: {error}");
            Failed::Install { version: version.clone(), reason: "the new version is not signed as it should be" }
        }
    })?;
    match platform::install(&update, &file, data_dir) {
        Ok(()) => Ok(Some(version)),
        Err(reason) => Err(Failed::Install { version, reason }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(replaced(Path::new("/usr/bin/fgcd (deleted)")), Some("/usr/bin/fgcd".into()));
        assert_eq!(replaced(Path::new("/usr/bin/fgcd")), None);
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
