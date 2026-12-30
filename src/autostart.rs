//! Start at login, for this user only: a LaunchAgent on macOS, a Run value on Windows, an autostart entry on Linux.
//! Nothing is started at once; the system reads it at the next login.

use std::io;
use std::path::{Path, PathBuf};

use crate::container;
use crate::update::{is_installed, own_exe};

/// Tells a start at login, which stays quiet, from the user's own, which opens the main window.
pub const LOGIN_FLAG: &str = "--login";

/// `id`: the app's bundle identifier, so a test build never touches the installed app's entry. An entry that starts
/// something else, such as this app before it was moved, is not on, nor one that is off in the system's own list. None in the
/// container, where nobody logs in: the server starts it.
pub fn is_on(id: &str) -> Option<bool> {
    (!container::is_inside()).then(|| own_exe().is_ok_and(|exe| starts(&exe, id)))
}

/// Whether this Lootnap may turn itself on: the user's own, not a development build or a test copy, which nobody wants to meet
/// again after a restart.
pub fn is_by_default() -> bool {
    is_users_own() && !container::is_inside()
}

pub fn is_users_own() -> bool {
    let is_release = if cfg!(target_os = "macos") { is_installed() } else { !cfg!(debug_assertions) };
    is_release && std::env::var_os("LOOTNAP_DATA_DIR").is_none()
}

/// This program's entry takes the place of the one under the identifier `old`, if there is one. If the user has switched that
/// off in the system's own list, which knows it by its old name only, there is none from now on.
pub fn replace(old: &str, id: &str) -> io::Result<()> {
    if platform::is_there(old) && !platform::is_switched_off(old) {
        write(id)?;
    }
    platform::remove(old)
}

/// Whether the system starts the program at `exe` by that entry.
pub fn starts(exe: &Path, id: &str) -> bool {
    platform::is_on(exe, id) && !platform::is_switched_off(id)
}

/// At the start: an app that was moved takes its entry along. `before`: the path that this gave the last time. Gives the one to keep
/// from now on, or None to keep what there is.
pub fn follow_move(before: Option<&Path>, id: &str) -> io::Result<Option<PathBuf>> {
    let exe = own_exe()?;
    // The settings hold only text.
    if !is_by_default() || is_temporary(&exe) || exe.to_str().is_none() {
        return Ok(None);
    }
    follow(before, exe, id)
}

fn follow(before: Option<&Path>, exe: PathBuf, id: &str) -> io::Result<Option<PathBuf>> {
    if let Some(before) = before.filter(|before| *before != exe && platform::is_on(before, id)) {
        // A second copy, or the user wants none. Asked again at the next start, since either may change.
        if before.exists() || platform::is_switched_off(id) {
            return Ok(None);
        }
        platform::add(&exe, id)?;
    }
    Ok(Some(exe))
}

pub fn set(on: bool, id: &str) -> io::Result<()> {
    if !on {
        return platform::remove(id);
    }
    write(id)?;
    // Only the user can change that on macOS.
    if platform::is_switched_off(id) {
        return Err(io::Error::other("turn it on in System Settings, General, Login Items"));
    }
    Ok(())
}

fn write(id: &str) -> io::Result<()> {
    let exe = own_exe()?;
    if is_temporary(&exe) {
        return Err(io::Error::other("move the app to the Applications folder first"));
    }
    platform::add(&exe, id)
}

/// macOS runs a quarantined app from a random path that is gone after a restart, and a disk image is not opened again.
fn is_temporary(exe: &Path) -> bool {
    exe.starts_with("/Volumes") || exe.components().any(|part| part.as_os_str() == "AppTranslocation")
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;
    use std::fs;

    pub fn is_on(exe: &Path, id: &str) -> bool {
        path(id).and_then(|path| fs::read_to_string(path).ok()).is_some_and(|text| text == entry(exe, id))
    }

    pub fn is_there(id: &str) -> bool {
        path(id).is_some_and(|path| path.exists())
    }

    /// In System Settings, Login Items. The entry stays as it is then.
    #[cfg(target_os = "macos")]
    pub fn is_switched_off(id: &str) -> bool {
        use objc2::rc::{Retained, autoreleasepool};
        use objc2::runtime::{AnyClass, NSObject};
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;

        #[link(name = "ServiceManagement", kind = "framework")]
        unsafe extern "C" {}
        let (Some(path), Some(service)) = (path(id), AnyClass::get(c"SMAppService")) else {
            return false;
        };
        autoreleasepool(|_| {
            let path = NSString::from_str(&path.to_string_lossy());
            // SAFETY: both are class methods with these signatures, in NSURL.h and SMAppService.h; the status is an NSInteger.
            let status: isize = unsafe {
                let url: Retained<NSObject> = msg_send![class!(NSURL), fileURLWithPath: &*path];
                msg_send![service, statusForLegacyURL: &*url]
            };
            says_status_off(status)
        })
    }

    /// SMAppServiceStatusRequiresApproval: the user took back their consent. The others are no such word: macOS also says "not found"
    /// when it could not look.
    #[cfg(target_os = "macos")]
    pub fn says_status_off(status: isize) -> bool {
        status == 2
    }

    /// GNOME's and the other desktops' lists of what starts at login write it into the entry.
    #[cfg(not(target_os = "macos"))]
    pub fn is_switched_off(id: &str) -> bool {
        path(id).and_then(|path| fs::read_to_string(path).ok()).is_some_and(|text| says_off(&text))
    }

    #[cfg(any(not(target_os = "macos"), test))]
    pub fn says_off(entry: &str) -> bool {
        entry.lines().any(|line| ["Hidden=true", "X-GNOME-Autostart-enabled=false"].contains(&line.replace(' ', "").as_str()))
    }

    pub fn add(exe: &Path, id: &str) -> io::Result<()> {
        let path = path(id).ok_or(io::Error::other("no home directory"))?;
        fs::create_dir_all(path.parent().expect("the entry is in a directory"))?;
        fs::write(path, entry(exe, id))
    }

    pub fn remove(id: &str) -> io::Result<()> {
        match path(id).map(fs::remove_file) {
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    #[cfg(target_os = "macos")]
    pub fn path(id: &str) -> Option<PathBuf> {
        Some(dirs::home_dir()?.join(format!("Library/LaunchAgents/{id}.plist")))
    }

    #[cfg(target_os = "macos")]
    pub fn entry(exe: &Path, id: &str) -> String {
        let exe = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{id}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
        <string>{LOGIN_FLAG}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>LimitLoadToSessionType</key>
    <string>Aqua</string>
</dict>
</plist>
"#
        )
    }

    #[cfg(not(target_os = "macos"))]
    fn path(id: &str) -> Option<PathBuf> {
        Some(dirs::config_dir()?.join(format!("autostart/{id}.desktop")))
    }

    #[cfg(not(target_os = "macos"))]
    pub fn entry(exe: &Path, _id: &str) -> String {
        // The desktop entry format's quoting: escaped for the string, then for the quoted argument.
        let mut quoted = String::new();
        for character in exe.to_string_lossy().chars() {
            match character {
                '"' | '`' | '$' => quoted.extend(['\\', '\\', character]),
                '\\' => quoted.push_str(r"\\\\"),
                '%' => quoted.push_str("%%"),
                _ => quoted.push(character),
            }
        }
        format!("[Desktop Entry]\nType=Application\nName=Lootnap\nExec=\"{quoted}\" {LOGIN_FLAG}\nTerminal=false\n")
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::process::Command;

    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    /// What the user has switched off in Windows' own list, by the names in `RUN_KEY`.
    pub const APPROVED_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    pub fn reg(args: &[&str]) -> io::Result<String> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let output = Command::new("reg").args(args).creation_flags(CREATE_NO_WINDOW).output()?;
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        if output.status.success() { Ok(text(&output.stdout)) } else { Err(io::Error::other(text(&output.stderr))) }
    }

    fn entry(exe: &Path) -> String {
        format!("\"{}\" {LOGIN_FLAG}", exe.display())
    }

    /// Searched for by its data: reg.exe prints a path in the console's code page, so it cannot be compared here.
    pub fn is_on(exe: &Path, id: &str) -> bool {
        reg(&["query", RUN_KEY, "/f", &entry(exe), "/d", "/e"]).is_ok_and(|found| found.contains(id))
    }

    pub fn is_there(id: &str) -> bool {
        reg(&["query", RUN_KEY, "/v", id]).is_ok()
    }

    /// An odd first byte is off, as in `x.test    REG_BINARY    0300000058C1...`. Without a value it is on.
    pub fn is_switched_off(id: &str) -> bool {
        let printed = reg(&["query", APPROVED_KEY, "/v", id]).unwrap_or_default();
        let first = printed.split_whitespace().last().and_then(|bytes| u8::from_str_radix(bytes.get(..2)?, 16).ok());
        first.is_some_and(|first| first % 2 == 1)
    }

    pub fn add(exe: &Path, id: &str) -> io::Result<()> {
        reg(&["add", RUN_KEY, "/v", id, "/d", &entry(exe), "/f"])?;
        if is_switched_off(id) {
            reg(&["delete", APPROVED_KEY, "/v", id, "/f"])?;
        }
        Ok(())
    }

    pub fn remove(id: &str) -> io::Result<()> {
        if !is_there(id) {
            return Ok(());
        }
        reg(&["delete", RUN_KEY, "/v", id, "/f"]).map(|_| ())
    }
}

#[cfg(all(test, target_os = "windows"))]
mod windows_tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    /// The tests here change the same two lists, and reg.exe can pass over an entry while another one is being taken out.
    fn alone() -> MutexGuard<'static, ()> {
        static LISTS: Mutex<()> = Mutex::new(());
        LISTS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// In the registry of whoever runs the tests, under names of its own.
    #[test]
    fn what_was_switched_off_in_windows_list_stays_off() {
        let _alone = alone();
        let (old, new) = ("lootnap.test.old", "lootnap.test.new");
        let is_brought_over = |approved: Option<&str>| {
            set(true, old).unwrap();
            if let Some(bytes) = approved {
                platform::reg(&["add", platform::APPROVED_KEY, "/v", old, "/t", "REG_BINARY", "/d", bytes, "/f"]).unwrap();
            }
            replace(old, new).unwrap();
            assert!(!platform::is_there(old));
            let is_there = platform::is_there(new);
            set(false, new).unwrap();
            is_there
        };
        assert!(is_brought_over(None));
        assert!(is_brought_over(Some("020000000000000000000000")));
        assert!(!is_brought_over(Some("0300000058C1A2B3C4D5DA01")));
        platform::reg(&["delete", platform::APPROVED_KEY, "/v", old, "/f"]).unwrap();
    }

    #[test]
    fn what_windows_list_has_off_is_not_on_until_it_is_switched_on_again() {
        let _alone = alone();
        let id = "lootnap.test.off";
        set(true, id).unwrap();
        assert_eq!(is_on(id), Some(true));
        platform::reg(&["add", platform::APPROVED_KEY, "/v", id, "/t", "REG_BINARY", "/d", "0300000058C1A2B3C4D5DA01", "/f"]).unwrap();
        assert_eq!(is_on(id), Some(false));
        set(true, id).unwrap();
        assert_eq!(is_on(id), Some(true));
        set(false, id).unwrap();
    }
}

#[cfg(all(test, not(target_os = "windows")))]
mod desktop_tests {
    use super::*;

    #[test]
    fn an_entry_that_a_desktops_list_switched_off_is_known() {
        let entry = platform::entry(Path::new("/usr/bin/lootnap"), "x.test");
        assert!(!platform::says_off(&entry));
        assert!(!platform::says_off(&format!("{entry}X-GNOME-Autostart-enabled=true\nHidden=false\n")));
        for line in ["Hidden=true", "X-GNOME-Autostart-enabled=false", "Hidden = true"] {
            assert!(platform::says_off(&format!("{entry}{line}\n")), "{line}");
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn the_launch_agent_is_a_valid_property_list() {
        let directory = std::env::temp_dir().join(format!("lootnap-autostart-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent.plist");
        std::fs::write(&path, platform::entry(Path::new("/Applications/A & B <c>.app/Contents/MacOS/lootnap"), "x.test")).unwrap();
        let read = std::process::Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments.0", "raw", "-o", "-"])
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&read.stdout).trim(), "/Applications/A & B <c>.app/Contents/MacOS/lootnap");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_app_that_will_be_gone_does_not_start_at_login() {
        assert!(is_temporary(Path::new("/private/var/folders/x/AppTranslocation/1/d/F G.app/Contents/MacOS/lootnap")));
        assert!(is_temporary(Path::new("/Volumes/Lootnap/F G.app/Contents/MacOS/lootnap")));
        assert!(!is_temporary(Path::new("/Applications/F G.app/Contents/MacOS/lootnap")));
    }

    /// SMAppService.h: 0 is not registered, 1 enabled, 2 requires approval, 3 not found.
    #[test]
    fn only_the_users_own_no_in_system_settings_is_off() {
        assert!(platform::says_status_off(2));
        for status in [0, 1, 3] {
            assert!(!platform::says_status_off(status), "{status}");
        }
    }

    #[test]
    fn on_then_off_in_a_scratch_home() {
        in_a_scratch_home("on_then_off_leaves_nothing");
    }

    #[test]
    fn a_moved_app_in_a_scratch_home() {
        in_a_scratch_home("a_moved_app_takes_its_entry_along");
    }

    /// Runs that test below with HOME pointing at a scratch directory.
    fn in_a_scratch_home(test: &str) {
        let home = std::env::temp_dir().join(format!("lootnap-autostart-home-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", &format!("autostart::tests::{test}")])
            .env("HOME", &home)
            .output()
            .unwrap();
        let printed = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && printed.contains("1 passed"), "{printed}");
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Writes to `$HOME/Library/LaunchAgents`, like the one below: only for `in_a_scratch_home`.
    #[test]
    #[ignore]
    fn a_moved_app_takes_its_entry_along() {
        let (id, old, new) = ("x.test", Path::new("/nonexistent/lootnap"), Path::new("/Applications/Lootnap.app/Contents/MacOS/lootnap"));
        let kept = Some(new.to_path_buf());
        let follow = |before, new: &Path, id| super::follow(before, new.to_path_buf(), id);
        assert_eq!(follow(None, new, id).unwrap(), kept, "the first time");
        assert_eq!(follow(Some(old), new, id).unwrap(), kept);
        assert!(!platform::is_there(id), "it was off, and stays so");

        platform::add(old, id).unwrap();
        assert_eq!(follow(Some(old), new, id).unwrap(), kept);
        assert!(platform::is_on(new, id));

        let still_there = std::env::current_exe().unwrap();
        platform::add(&still_there, id).unwrap();
        assert_eq!(follow(Some(&still_there), new, id).unwrap(), None, "a second copy; the first may go later");
        assert!(platform::is_on(&still_there, id));

        platform::add(Path::new("/elsewhere/lootnap"), id).unwrap();
        assert_eq!(follow(Some(old), new, id).unwrap(), kept);
        assert!(platform::is_on(Path::new("/elsewhere/lootnap"), id), "somebody else's");
    }

    #[test]
    #[ignore]
    fn on_then_off_leaves_nothing() {
        assert_eq!(is_on("x.test"), Some(false));
        set(true, "x.test").unwrap();
        assert_eq!(is_on("x.test"), Some(true));
        // What the app wrote before it was moved.
        let path = platform::path("x.test").unwrap();
        std::fs::write(&path, platform::entry(Path::new("/elsewhere/lootnap"), "x.test")).unwrap();
        assert_eq!(is_on("x.test"), Some(false));
        set(false, "x.test").unwrap();
        assert!(!path.exists());
    }
}
