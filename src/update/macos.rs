//! macOS: the updater plugin exchanges the whole app in one step, and deletes the old one. So a copy of that waits beside it
//! until the new one has said its version.
//!
//! What is left when it is cut off, step by step:
//! 1. copying the old app: the old app, and part of a copy
//! 2. exchanging the apps: the old or the new app, and the copy
//! 3. asking the new app: the new app, and the copy
//! 4. removing the copy: the new app, and part of the copy
//! 5. or putting the copy back: the new or the old app, and the other one as the copy
//!
//! Only on a disk that cannot exchange two folders (not APFS) is the app's place empty for a moment, in 2 and 5; the copy is
//! whole then. The next `lootnap update` removes a copy that was left.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;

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
    let failed = |error: io::Error| {
        eprintln!("lootnap: cannot replace the app: {error}");
        "the new version could not be put in place"
    };
    let exe = std::env::current_exe().map_err(failed)?;
    let app = app_of(&exe).ok_or(io::Error::other("it is no app")).map_err(failed)?;
    replace(&app, || exchange(update, file), || super::starts_as(&exe, &update.version)).map_err(failed)
}

/// On a thread of its own: if macOS refuses it after all, the plugin waits for an administrator's password for as long as nobody
/// gives it. It has then moved nothing.
fn exchange(update: &Update, file: &[u8]) -> io::Result<()> {
    let (update, file) = (update.clone(), file.to_vec());
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || sender.send(update.install(file).map_err(io::Error::other)));
    receiver.recv_timeout(super::STEP_LIMIT).unwrap_or_else(|_| Err(io::Error::other("it took too long")))
}

/// The old app is back in its place when `exchange` fails or the new one does not start, if it could be copied.
fn replace(app: &Path, exchange: impl FnOnce() -> io::Result<()>, starts: impl FnOnce() -> bool) -> io::Result<()> {
    let copy = copy_of(app);
    let is_copied = copy_app(app, &copy)
        .inspect_err(|error| {
            eprintln!("lootnap: cannot keep a copy of the app: {error}");
            let _ = fs::remove_dir_all(&copy);
        })
        .is_ok();
    let folder = |app: &Path| fs::metadata(app).ok().map(|data| data.ino());
    let old = folder(app);
    let installed = exchange().and_then(|()| if starts() { Ok(()) } else { Err(io::Error::other("it does not start")) });
    if installed.is_ok() {
        // Or a power cut could leave neither whole.
        let _ = Command::new("/bin/sync").status();
    } else if is_copied && folder(app) != old {
        // If this fails, the copy stays.
        put_back(&copy, app)?;
    }
    let _ = fs::remove_dir_all(&copy);
    installed
}

/// Beside the app, where one step can put it back: the data folder may be on another disk. Its name keeps it from being taken
/// for an app.
fn copy_of(app: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(app.file_name().expect("an app has a name"));
    name.push(".old");
    app.with_file_name(name)
}

/// Costs no space on APFS, and keeps the signature.
fn copy_app(app: &Path, copy: &Path) -> io::Result<()> {
    // Into a folder that is there, `cp` would copy the app as a part of it.
    if copy.exists() {
        fs::remove_dir_all(copy)?;
    }
    let status = super::wait(&mut Command::new("/bin/cp").arg("-Rc").args([app, copy]).spawn()?, super::STEP_LIMIT)?;
    if status.success() { Ok(()) } else { Err(io::Error::other(format!("cp ended with {status}"))) }
}

fn put_back(copy: &Path, app: &Path) -> io::Result<()> {
    swap(copy, app).or_else(|_| {
        // There is none, or the disk cannot do it. One that is there does not start.
        let _ = fs::remove_dir_all(app);
        fs::rename(copy, app)
    })
}

fn swap(one: &Path, other: &Path) -> io::Result<()> {
    unsafe extern "C" {
        fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: u32) -> i32;
    }
    const RENAME_SWAP: u32 = 2;
    let (one, other) = (CString::new(one.as_os_str().as_bytes())?, CString::new(other.as_os_str().as_bytes())?);
    // SAFETY: both strings end in NUL and outlive the call, which only reads them.
    if unsafe { renamex_np(one.as_ptr(), other.as_ptr(), RENAME_SWAP) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Removes the copy that an update left when it was cut off.
pub fn clean_up() {
    if let Some(app) = installed_app() {
        let _ = fs::remove_dir_all(copy_of(&app));
    }
}

fn installed_app() -> Option<PathBuf> {
    app_of(&std::env::current_exe().ok()?)
}

fn app_of(exe: &Path) -> Option<PathBuf> {
    let app = exe.ancestors().nth(3)?;
    (exe.parent()?.ends_with("Contents/MacOS") && app.extension()? == "app").then(|| app.to_path_buf())
}

fn is_writable(path: &Path) -> bool {
    unsafe extern "C" {
        fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
    }
    const W_OK: i32 = 2;
    // SAFETY: a plain query with a string that ends in NUL and outlives the call.
    CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| unsafe { access(path.as_ptr(), W_OK) } == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_program_in_an_app_can_be_replaced() {
        let app = |exe: &str| app_of(Path::new(exe));
        assert_eq!(app("/Applications/F G.app/Contents/MacOS/lootnap"), Some("/Applications/F G.app".into()));
        for exe in ["/work/target/debug/lootnap", "/work/Contents/MacOS/lootnap", "/a.app/Contents/Helpers/lootnap", "lootnap"] {
            assert_eq!(app(exe), None, "{exe}");
        }
    }

    /// A folder with an app that holds `old`.
    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let folder = std::env::temp_dir().join(format!("lootnap-{name}-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let app = folder.join("F G.app");
        put(&app, "old");
        (folder, app)
    }

    fn put(app: &Path, version: &str) {
        fs::create_dir_all(app.join("Contents")).unwrap();
        fs::write(app.join("Contents/version"), version).unwrap();
    }

    fn version(app: &Path) -> String {
        fs::read_to_string(app.join("Contents/version")).unwrap_or_default()
    }

    /// As the plugin does it: another folder, and the old one is gone.
    fn exchange_for(app: &Path, version: &str) {
        fs::remove_dir_all(app).unwrap();
        put(app, version);
    }

    fn count(folder: &Path) -> usize {
        fs::read_dir(folder).unwrap().count()
    }

    #[test]
    fn the_old_app_waits_until_the_new_one_has_answered() {
        let (folder, app) = scratch("answered");
        // Left by an update that was cut off.
        put(&copy_of(&app), "older");
        let exchange = || {
            assert_eq!(version(&copy_of(&app)), "old");
            exchange_for(&app, "new");
            Ok(())
        };
        let starts = || {
            assert_eq!((version(&app), version(&copy_of(&app))), ("new".into(), "old".into()), "it is asked in its place");
            true
        };
        replace(&app, exchange, starts).unwrap();
        assert_eq!((version(&app), count(&folder)), ("new".into(), 1), "no copy is left");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_old_app_comes_back_if_the_new_one_does_not_start() {
        let (folder, app) = scratch("comes-back");
        let exchange = || {
            exchange_for(&app, "new");
            Ok(())
        };
        replace(&app, exchange, || false).unwrap_err();
        assert_eq!((version(&app), count(&folder)), ("old".into(), 1));
        let vanish = || {
            fs::remove_dir_all(&app)?;
            Err(io::Error::other("cut off between two renames"))
        };
        replace(&app, vanish, || panic!("there is none to ask")).unwrap_err();
        assert_eq!((version(&app), count(&folder)), ("old".into(), 1));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_app_that_was_not_exchanged_is_left_alone() {
        let (folder, app) = scratch("left-alone");
        let before = fs::metadata(&app).unwrap().ino();
        replace(&app, || Err(io::Error::other("macOS refuses it")), || panic!("there is no new one")).unwrap_err();
        assert_eq!((fs::metadata(&app).unwrap().ino(), version(&app), count(&folder)), (before, "old".into(), 1));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_app_that_cannot_be_copied_is_updated_all_the_same() {
        use std::os::unix::fs::PermissionsExt;
        let (folder, app) = scratch("no-copy");
        let secret = app.join("Contents/version");
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
        let exchange = || {
            assert!(!copy_of(&app).exists(), "half a copy is none");
            exchange_for(&app, "new");
            Ok(())
        };
        replace(&app, exchange, || true).unwrap();
        assert_eq!((version(&app), count(&folder)), ("new".into(), 1));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_copy_takes_the_place_of_an_app_in_one_step() {
        let (folder, app) = scratch("swap");
        put(&copy_of(&app), "kept");
        swap(&copy_of(&app), &app).unwrap();
        assert_eq!((version(&app), version(&copy_of(&app))), ("kept".into(), "old".into()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_folder_of_the_systems_is_not_writable() {
        assert!(is_writable(&std::env::temp_dir()));
        assert!(!is_writable(Path::new("/System")) && !is_writable(Path::new("/nonexistent")));
    }
}
