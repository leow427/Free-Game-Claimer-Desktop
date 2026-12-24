//! `fgcd update`: looks for a newer FGCD and puts it in this one's place, in a process of its own like all that is not
//! the tray. The tray starts it once a day, and then starts itself again. Only what is signed with the key whose public
//! half is in tauri.conf.json gets installed. macOS only: the others have no installer yet.

use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::time::Duration;

/// A newer version is in place.
pub const EXIT_UPDATED: i32 = 4;
/// There is a newer version, but it could not be installed.
pub const EXIT_NOT_INSTALLED: i32 = 5;

/// For the look-up and the download each.
#[cfg(target_os = "macos")]
const NETWORK_LIMIT: Duration = Duration::from_secs(10 * 60);
/// For all of it: no claim run starts meanwhile, also when FGCD is quit and opened again. Longer than the two above.
#[cfg(target_os = "macos")]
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

/// The app this program is in, or none for a build that is not in one, which has nothing to replace.
pub fn installed_app() -> Option<PathBuf> {
    if cfg!(target_os = "macos") { app_of(&std::env::current_exe().ok()?) } else { None }
}

fn app_of(exe: &Path) -> Option<PathBuf> {
    let app = exe.ancestors().nth(3)?;
    (exe.parent()?.ends_with("Contents/MacOS") && app.extension()? == "app").then(|| app.to_path_buf())
}

#[cfg(target_os = "macos")]
pub fn run(context: tauri::Context, mut log: crate::attempts::Log) -> ! {
    use crate::attempts::Event;
    std::thread::spawn(|| {
        std::thread::sleep(LIMIT);
        // Only putting it in place can take that long, when macOS refuses it and the updater wants a password after all.
        std::process::exit(EXIT_NOT_INSTALLED)
    });
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .expect("the app starts");
    let code = match tauri::async_runtime::block_on(update(app.handle())) {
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

#[cfg(target_os = "macos")]
enum Failed {
    Check(String),
    Download { version: String, error: String },
    Install { version: String, reason: &'static str },
}

/// The version installed, or none when this is the newest.
#[cfg(target_os = "macos")]
async fn update(app: &tauri::AppHandle) -> Result<Option<String>, Failed> {
    use tauri_plugin_updater::{Error, UpdaterExt};
    let check = |error: Error| Failed::Check(error.to_string());
    let updater = app.updater_builder().timeout(NETWORK_LIMIT).build().map_err(check)?;
    let Some(mut update) = updater.check().await.map_err(check)? else {
        return Ok(None);
    };
    // The look-up's is not handed on to it.
    update.timeout = Some(NETWORK_LIMIT);
    let version = update.version.clone();
    let failed = |reason: &'static str, error: Error| match error {
        Error::Reqwest(_) | Error::Network(_) => Failed::Download { version: version.clone(), error: error.to_string() },
        _ => {
            eprintln!("fgcd: {reason}: {error}");
            Failed::Install { version: version.clone(), reason }
        }
    };
    // The updater would ask for an administrator's password, which nobody may be there to give.
    let is_replaceable = installed_app().is_some_and(|app| is_writable(&app) && app.parent().is_some_and(is_writable));
    if !is_replaceable {
        return Err(Failed::Install { version, reason: "FGCD may not replace itself where it is" });
    }
    // Its signature is checked here, and once more before it is installed.
    let file = update.download(|_, _| {}, || {}).await.map_err(|error| failed("the new version is not signed as it should be", error))?;
    update.install(file).map_err(|error| failed("the new version could not be put in place", error))?;
    Ok(Some(version))
}

#[cfg(target_os = "macos")]
fn is_writable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
    }
    const W_OK: i32 = 2;
    // SAFETY: a plain query with a string that ends in NUL and outlives the call.
    std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| unsafe { access(path.as_ptr(), W_OK) } == 0)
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

    #[test]
    fn only_a_program_in_an_app_can_be_replaced() {
        let app = |exe: &str| app_of(Path::new(exe));
        assert_eq!(app("/Applications/F G.app/Contents/MacOS/fgcd"), Some("/Applications/F G.app".into()));
        for exe in ["/work/target/debug/fgcd", "/work/Contents/MacOS/fgcd", "/a.app/Contents/Helpers/fgcd", "fgcd"] {
            assert_eq!(app(exe), None, "{exe}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_of_the_systems_is_not_writable() {
        assert!(is_writable(&std::env::temp_dir()));
        assert!(!is_writable(Path::new("/System")) && !is_writable(Path::new("/nonexistent")));
    }
}
