//! `fgcd update`: looks for a newer FGCD and puts it in this one's place, in a process of its own like all that is not
//! the tray. The tray starts it once a day, and then starts itself again. Only what is signed with the key whose public
//! half is in tauri.conf.json gets installed. macOS only: the others have no installer yet.

use std::path::{Path, PathBuf};

/// A newer version is in place.
pub const EXIT_UPDATED: i32 = 4;
/// There is a newer version, but it could not be installed.
pub const EXIT_NOT_INSTALLED: i32 = 5;

const INTERVAL_MS: u64 = 24 * 60 * 60 * 1000;

/// Also when the clock went back.
pub fn is_check_due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|last| now < last || now - last >= INTERVAL_MS)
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
        Err(Failed::Install { version, error }) => {
            log.record(&Event::UpdateFailed { version, error });
            EXIT_NOT_INSTALLED
        }
    };
    std::process::exit(code)
}

#[cfg(target_os = "macos")]
enum Failed {
    Check(String),
    Install { version: String, error: String },
}

/// The version installed, or none when this is the newest.
#[cfg(target_os = "macos")]
async fn update(app: &tauri::AppHandle) -> Result<Option<String>, Failed> {
    use tauri_plugin_updater::UpdaterExt;
    // For the look-up and the download each. The tray starts no claim run meanwhile.
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10 * 60);
    let check = |error: tauri_plugin_updater::Error| Failed::Check(error.to_string());
    let updater = app.updater_builder().timeout(TIMEOUT).build().map_err(check)?;
    let Some(update) = updater.check().await.map_err(check)? else {
        return Ok(None);
    };
    let version = update.version.clone();
    // The updater would ask for an administrator's password, which nobody may be there to give.
    let is_replaceable = installed_app().is_some_and(|app| is_writable(&app) && app.parent().is_some_and(is_writable));
    let installed = if is_replaceable {
        update.download_and_install(|_, _| {}, || {}).await.map_err(|error| error.to_string())
    } else {
        Err("FGCD may not replace itself where it is".into())
    };
    match installed {
        Ok(()) => Ok(Some(version)),
        Err(error) => Err(Failed::Install { version, error }),
    }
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
