//! macOS: the updater plugin exchanges the whole app in one step.

use std::path::{Path, PathBuf};

use tauri_plugin_updater::Update;

/// Not for a build that is in no app, which has nothing to replace.
pub fn is_installed() -> bool {
    installed_app().is_some()
}

/// Otherwise the plugin would ask for an administrator's password, which nobody may be there to give.
pub fn is_replaceable() -> bool {
    installed_app().is_some_and(|app| is_writable(&app) && app.parent().is_some_and(is_writable))
}

pub fn install(update: &Update, file: &[u8], _data_dir: &Path) -> Result<(), &'static str> {
    update.install(file).map_err(|error| {
        eprintln!("fgcd: cannot replace the app: {error}");
        "the new version could not be put in place"
    })
}

fn installed_app() -> Option<PathBuf> {
    app_of(&std::env::current_exe().ok()?)
}

fn app_of(exe: &Path) -> Option<PathBuf> {
    let app = exe.ancestors().nth(3)?;
    (exe.parent()?.ends_with("Contents/MacOS") && app.extension()? == "app").then(|| app.to_path_buf())
}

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
    fn only_a_program_in_an_app_can_be_replaced() {
        let app = |exe: &str| app_of(Path::new(exe));
        assert_eq!(app("/Applications/F G.app/Contents/MacOS/fgcd"), Some("/Applications/F G.app".into()));
        for exe in ["/work/target/debug/fgcd", "/work/Contents/MacOS/fgcd", "/a.app/Contents/Helpers/fgcd", "fgcd"] {
            assert_eq!(app(exe), None, "{exe}");
        }
    }

    #[test]
    fn a_folder_of_the_systems_is_not_writable() {
        assert!(is_writable(&std::env::temp_dir()));
        assert!(!is_writable(Path::new("/System")) && !is_writable(Path::new("/nonexistent")));
    }
}
