//! Lootnap was called FGCD, "Free Game Claimer Desktop", up to 0.1.1. The first start after that update gives what FGCD left on
//! the computer its new name: settings, log and sign-ins, Start at login, and on a Mac the app's own file. src/bin/fgcd.rs
//! is what FGCD starts then, and scripts/windows-installer.nsh renames what only the installer knows of.
// shortcut: remove the three once nobody updates from 0.1.1 or older any more.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::autostart;
use crate::notify::IDENTIFIER as NEW;
use crate::sessions::SESSIONS_OF_KEY;
use crate::storage::Storage;

const OLD: &str = "io.github.leow427.fgcd";

/// Left in the data folder until the user has been told.
pub const NEWS: &str = "renamed.news";
pub const NEWS_TITLE: &str = "Free Game Claimer Desktop is now Lootnap";
pub const NEWS_BODY: &str = "It's the same app with a new name. Your settings and sign-ins are still there.";

/// What FGCD's updates on Windows can leave beside the program (src/update/windows.rs).
#[cfg(target_os = "windows")]
pub const LEFTOVERS: [&str; 2] = ["fgcd-old.exe", "fgcd-copy.exe"];

/// What src/update/linux.rs calls LOOTNAP_PACKAGED, if a package from before the rename has started this.
#[cfg(target_os = "linux")]
pub const PACKAGED: &str = "FGCD_PACKAGED";
/// That package's program. The new one has src/bin/fgcd.rs there.
#[cfg(target_os = "linux")]
const PACKAGED_PROGRAM: &str = "/usr/bin/fgcd";

/// A key in storage.json by its new name.
pub fn key(key: String) -> String {
    key.strip_prefix("fgcd:").map(|name| format!("lootnap:{name}")).unwrap_or(key)
}

/// The identifier this start's data is under: the old one only while FGCD's could not be moved, as when it still runs after
/// `patience`. `may_move`: not for a build, which would take the data from the FGCD the user has.
pub fn identifier(may_move: bool, patience: Duration) -> &'static str {
    let is_moved = Places::of_this_user().is_none_or(|places| !places.is_left() || may_move && places.move_within(patience));
    if is_moved { NEW } else { OLD }
}

/// Each with its old and its new place.
struct Places {
    /// The stores' sign-ins, where the system keeps them apart from the rest.
    sessions: Vec<[PathBuf; 2]>,
    /// What the engine can do without.
    caches: Vec<[PathBuf; 2]>,
    data: [PathBuf; 2],
}

impl Places {
    fn of_this_user() -> Option<Places> {
        let both = |folder: PathBuf| [OLD, NEW].map(|id| folder.join(id));
        #[cfg(target_os = "macos")]
        let (sessions, caches) = {
            let library = dirs::home_dir()?.join("Library");
            let cookies = [OLD, NEW].map(|id| library.join(format!("HTTPStorages/{id}.binarycookies")));
            let caches = vec![both(library.join("Caches")), both(library.join("HTTPStorages"))];
            (vec![both(library.join("WebKit")), cookies], caches)
        };
        #[cfg(target_os = "windows")]
        let (sessions, caches) = (vec![both(dirs::data_local_dir()?)], Vec::new());
        #[cfg(target_os = "linux")]
        let (sessions, caches) = (Vec::new(), Vec::new());
        Some(Places { sessions, caches, data: both(dirs::data_dir()?) })
    }

    /// storage.json moves last. Lootnap's own, if there is one, stays, and so does then all of FGCD's.
    fn is_left(&self) -> bool {
        let [old, new] = self.data.each_ref().map(|data| data.join("storage.json").exists());
        old && !new
    }

    /// Whether it is moved. False: FGCD runs, or something holds a file, as WebView2 does for a while after its window is gone.
    fn move_within(&self, patience: Duration) -> bool {
        let started = Instant::now();
        let old = &self.data[0];
        while self.is_left() {
            // Another start may be doing it, too.
            let locks = (crate::try_lock(old, "tray.lock"), crate::try_lock(old, "webview.lock"));
            if let (Some(_), Some(_)) = &locks
                && let Err(error) = self.move_all()
            {
                eprintln!("lootnap: cannot move FGCD's data yet: {error}");
                self.move_back();
            }
            drop(locks);
            if self.is_left() && started.elapsed() >= patience {
                return false;
            }
            if self.is_left() {
                std::thread::sleep(crate::LOCK_TICK);
            }
        }
        for lock in ["tray.lock", "webview.lock", "storage.lock"] {
            let _ = fs::remove_file(old.join(lock));
        }
        // Not if something is left in it.
        let _ = fs::remove_dir(old);
        true
    }

    /// Goes on where one that was cut off has ended.
    fn move_all(&self) -> io::Result<()> {
        for [old, new] in self.sessions.iter().chain(&self.caches) {
            rename(old, new)?;
        }
        let [old, new] = &self.data;
        fs::create_dir_all(new)?;
        for entry in fs::read_dir(old)? {
            let name = entry?.file_name();
            // The package's own program, which is FGCD's until the user installs a newer package, finds this Lootnap in
            // `versions` there (src/update/linux.rs).
            if name != "versions" && name != "storage.json" && !is_lock(&name) {
                rename(&old.join(&name), &new.join(&name))?;
            }
        }
        // Otherwise the sign-ins are new ones, and those recorded are not about them.
        let are_sessions_moved = self.sessions.iter().all(|[old, _]| !old.exists());
        // A damaged file moves as it is, and the tray tells the user.
        if let Ok(mut storage) = Storage::open(old.join("storage.json"))
            && are_sessions_moved
            && *storage.get(SESSIONS_OF_KEY) == OLD
        {
            storage.set(SESSIONS_OF_KEY, Value::from(NEW))?;
        }
        fs::write(new.join(NEWS), "")?;
        rename(&old.join("storage.json"), &new.join("storage.json"))
    }

    /// This start may go on under the old name then, and a web engine that finds no sign-ins there makes a new store, which would
    /// be in the way of theirs for good.
    fn move_back(&self) {
        let [old, new] = &self.data;
        let names = fs::read_dir(new).into_iter().flatten().flatten().map(|entry| entry.file_name());
        let files = names.filter(|name| name != NEWS && !is_lock(name)).map(|name| [old.join(&name), new.join(&name)]);
        for [old, new] in self.sessions.iter().chain(&self.caches).cloned().chain(files) {
            if let Err(error) = rename(&new, &old) {
                eprintln!("lootnap: cannot move {} back: {error}", new.display());
            }
        }
        if let Ok(mut storage) = Storage::open(old.join("storage.json"))
            && *storage.get(SESSIONS_OF_KEY) == NEW
        {
            let _ = storage.set(SESSIONS_OF_KEY, Value::from(OLD));
        }
    }
}

fn is_lock(name: &OsStr) -> bool {
    Path::new(name).extension().is_some_and(|kind| kind == "lock")
}

/// Never over something that is there.
fn rename(old: &Path, new: &Path) -> io::Result<()> {
    if old.exists() && !new.exists() { fs::rename(old, new) } else { Ok(()) }
}

/// FGCD's entry for Start at login becomes Lootnap's.
pub fn bring_over_start_at_login() {
    let brought = autostart::replace(OLD, NEW);
    #[cfg(target_os = "linux")]
    let brought = brought.and_then(|()| {
        let (own, old) = (crate::update::own_exe()?, Path::new(PACKAGED_PROGRAM));
        if own == old {
            return Ok(());
        }
        // The package is Lootnap's now, so nothing looks for a version there any more.
        if let Some(left) = dirs::data_dir().map(|data| data.join(OLD)) {
            let _ = fs::remove_dir_all(left.join("versions"));
            let _ = fs::remove_dir(left);
        }
        if autostart::starts(old, NEW) { autostart::set(true, NEW) } else { Ok(()) }
    });
    #[cfg(target_os = "macos")]
    let brought = brought.and_then(|()| {
        // A first start by hand leaves the app its old name, which is then in the new entry too. Quiet starts change the name.
        let before = std::env::current_exe().ok().and_then(|exe| place_before(&exe));
        if before.is_some_and(|exe| autostart::starts(&exe, NEW)) { autostart::set(true, NEW) } else { Ok(()) }
    });
    if let Err(error) = brought {
        eprintln!("lootnap: cannot bring over Start at login: {error}");
    }
}

/// An update keeps the name of the app's file, so FGCD's is still called "Free Game Claimer Desktop.app". Goes on from the new
/// place, or comes back. Only for a quiet start: macOS follows the place of an app that the user opened.
#[cfg(target_os = "macos")]
pub fn rename_app() {
    use std::os::unix::process::CommandExt;
    let Some((exe, [old, new])) = std::env::current_exe().ok().and_then(|exe| Some((exe.clone(), app_places(&exe)?))) else {
        return;
    };
    if new.exists() || fs::rename(&old, &new).is_err() {
        return;
    }
    let program = new.join(exe.strip_prefix(&old).expect("the program is in the app"));
    let error = std::process::Command::new(program).args(std::env::args_os().skip(1)).exec();
    eprintln!("lootnap: cannot go on as {}: {error}", new.display());
    let _ = fs::rename(&new, &old);
}

/// None if the app has another name.
#[cfg(target_os = "macos")]
fn app_places(exe: &Path) -> Option<[PathBuf; 2]> {
    let old = exe.ancestors().nth(3).filter(|app| app.ends_with("Free Game Claimer Desktop.app"))?;
    Some([old.into(), old.with_file_name("Lootnap.app")])
}

/// Where the program was before `rename_app`.
#[cfg(target_os = "macos")]
fn place_before(exe: &Path) -> Option<PathBuf> {
    let app = exe.ancestors().nth(3).filter(|app| app.ends_with("Lootnap.app"))?;
    Some(app.with_file_name("Free Game Claimer Desktop.app").join(exe.strip_prefix(app).ok()?))
}

/// FGCD or a claim of its runs, and holds what Lootnap needs. Elsewhere Lootnap goes on under the old name meanwhile. Not for
/// ever, since FGCD waits for the end of what it has started.
#[cfg(target_os = "macos")]
pub fn tell_to_quit() {
    const ALERT: &str = "display alert \"Free Game Claimer Desktop is now called Lootnap\" message \"The old one is still \
        running. Close its window and let it finish what it is claiming. Then choose Quit in the menu of its gift box, and open \
        Lootnap. Your settings and sign-ins come along.\" giving up after 3600";
    let _ = std::process::Command::new("/usr/bin/osascript").args(["-e", ALERT]).status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// FGCD's folders in one of their own, with a sign-in and settings.
    fn scratch(name: &str) -> (PathBuf, Places) {
        let folder = std::env::temp_dir().join(format!("lootnap-old-name-{name}-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let both = |part: &str| [OLD, NEW].map(|id| folder.join(part).join(id));
        let places = Places { sessions: vec![both("sessions")], caches: vec![both("caches")], data: both("data") };
        for [old, _] in [&places.sessions[0], &places.caches[0], &places.data] {
            fs::create_dir_all(old).unwrap();
        }
        fs::write(places.sessions[0][0].join("cookies"), "signed in").unwrap();
        fs::write(places.data[0].join("attempts.jsonl"), "{}").unwrap();
        let stored = json!({ "fgcd:format": 1, "fgcd:lastRun": 5, "fgcd:sessionsOf": OLD, "local:epicLoggedIn": true });
        fs::write(places.data[0].join("storage.json"), stored.to_string()).unwrap();
        (folder, places)
    }

    fn stored(places: &Places) -> Storage {
        Storage::open(places.data[1].join("storage.json")).unwrap()
    }

    #[test]
    fn everything_moves_and_the_sign_ins_still_count() {
        let (folder, places) = scratch("moves");
        assert!(places.is_left());
        assert!(places.move_within(Duration::ZERO));
        assert_eq!(fs::read_to_string(places.sessions[0][1].join("cookies")).unwrap(), "signed in");
        assert_eq!(fs::read_to_string(places.data[1].join("attempts.jsonl")).unwrap(), "{}");
        let storage = stored(&places);
        assert_eq!((storage.get("lootnap:lastRun"), storage.get("local:epicLoggedIn")), (&json!(5), &json!(true)));
        assert_eq!(storage.get(SESSIONS_OF_KEY), NEW);
        assert!(places.data[1].join(NEWS).exists());
        for [old, _] in [&places.sessions[0], &places.caches[0], &places.data] {
            assert!(!old.exists(), "{}", old.display());
        }
        assert!(places.move_within(Duration::ZERO), "the next start finds nothing to do");
        fs::remove_dir_all(folder).unwrap();
    }

    /// Once it is free. A program that another test starts at this moment has a copy of every open file until it runs, and so the lock as well.
    fn locked(data: &Path, name: &str) -> fs::File {
        for _ in 0..100 {
            if let Some(lock) = crate::try_lock(data, name) {
                return lock;
            }
            std::thread::sleep(crate::LOCK_TICK);
        }
        panic!("{name} never came free")
    }

    #[test]
    fn nothing_moves_while_fgcd_runs() {
        let (folder, places) = scratch("runs");
        for lock in ["tray.lock", "webview.lock"] {
            let running = locked(&places.data[0], lock);
            assert!(!places.move_within(Duration::ZERO), "{lock}");
            assert!(places.is_left() && places.sessions[0][0].exists() && !places.data[1].exists(), "{lock}");
            drop(running);
        }
        let running = locked(&places.data[0], "tray.lock");
        let ending = std::thread::spawn(move || {
            std::thread::sleep(crate::LOCK_TICK * 3);
            drop(running);
        });
        assert!(places.move_within(Duration::from_secs(60)), "it waits for one that ends");
        ending.join().unwrap();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_move_that_was_cut_off_goes_on() {
        let (folder, places) = scratch("cut-off");
        let [old, new] = &places.sessions[0];
        fs::rename(old, new).unwrap();
        fs::create_dir_all(&places.data[1]).unwrap();
        fs::rename(places.data[0].join("attempts.jsonl"), places.data[1].join("attempts.jsonl")).unwrap();
        assert!(places.move_within(Duration::ZERO));
        assert_eq!(fs::read_to_string(new.join("cookies")).unwrap(), "signed in");
        assert_eq!(stored(&places).get(SESSIONS_OF_KEY), NEW);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_move_that_fails_leaves_all_of_it_under_the_old_name() {
        let (folder, places) = scratch("fails");
        let [old, new] = &places.data;
        // By then everything but storage.json has moved.
        fs::create_dir_all(new.join(NEWS)).unwrap();
        assert!(!places.move_within(Duration::ZERO), "the note cannot be written over a folder");
        assert!(places.is_left());
        assert_eq!(fs::read_to_string(places.sessions[0][0].join("cookies")).unwrap(), "signed in");
        assert_eq!(fs::read_to_string(old.join("attempts.jsonl")).unwrap(), "{}");
        assert_eq!(Storage::open(old.join("storage.json")).unwrap().get(SESSIONS_OF_KEY), OLD);
        fs::remove_dir(new.join(NEWS)).unwrap();
        assert!(places.move_within(Duration::ZERO), "the next start moves it");
        assert_eq!(fs::read_to_string(places.sessions[0][1].join("cookies")).unwrap(), "signed in");
        assert_eq!(stored(&places).get(SESSIONS_OF_KEY), NEW);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_lootnap_has_itself_is_never_replaced() {
        let (folder, places) = scratch("own");
        fs::create_dir_all(&places.sessions[0][1]).unwrap();
        assert!(places.move_within(Duration::ZERO));
        assert!(places.sessions[0][0].join("cookies").exists());
        assert_eq!(stored(&places).get(SESSIONS_OF_KEY), OLD, "so sessions::check forgets what FGCD recorded");

        fs::create_dir_all(&places.data[0]).unwrap();
        fs::write(places.data[0].join("storage.json"), "{\"fgcd:lastRun\":9}").unwrap();
        assert!(!places.is_left(), "FGCD was used again");
        assert_eq!(stored(&places).get("lootnap:lastRun"), 5);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_versions_stay_where_fgcds_package_looks_for_them() {
        let (folder, places) = scratch("versions");
        fs::create_dir_all(places.data[0].join("versions/9.0.0")).unwrap();
        assert!(places.move_within(Duration::ZERO));
        assert!(places.data[0].join("versions/9.0.0").exists() && !places.data[1].join("versions").exists());
        assert_eq!(fs::read_dir(&places.data[0]).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_file_moves_as_it_is() {
        let (folder, places) = scratch("damaged");
        fs::write(places.data[0].join("storage.json"), "{").unwrap();
        assert!(places.move_within(Duration::ZERO));
        assert_eq!(fs::read_to_string(places.data[1].join("storage.json")).unwrap(), "{");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_lootnaps_own_keys_change() {
        let of = |name: &str| key(name.into());
        assert_eq!((of("fgcd:badge"), of("local:fgcd:x"), of("lootnap:badge")), ("lootnap:badge".into(), "local:fgcd:x".into(), "lootnap:badge".into()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_an_app_with_the_old_name_gets_the_new_one() {
        let places = |exe: &str| app_places(Path::new(exe));
        let old = "/Applications/Free Game Claimer Desktop.app";
        assert_eq!(places(&format!("{old}/Contents/MacOS/lootnap")), Some([old.into(), "/Applications/Lootnap.app".into()]));
        for exe in ["/Applications/Mine.app/Contents/MacOS/lootnap", "/work/target/debug/lootnap"] {
            assert_eq!(places(exe), None, "{exe}");
            assert_eq!(place_before(Path::new(exe)), None, "{exe}");
        }
        let before = place_before(Path::new("/Applications/Lootnap.app/Contents/MacOS/lootnap"));
        assert_eq!(before, Some(format!("{old}/Contents/MacOS/lootnap").into()));
    }
}
