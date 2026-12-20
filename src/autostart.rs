//! Start at login, for this user only: a LaunchAgent on macOS, a Run value on Windows, an autostart entry on Linux.
//! Nothing is started at once; the system reads it at the next login.

use std::io;
use std::path::Path;

/// `id`: the app's bundle identifier, so a test build never touches the installed app's entry.
pub fn is_on(id: &str) -> bool {
    platform::is_on(id)
}

pub fn set(on: bool, id: &str) -> io::Result<()> {
    if !on {
        return platform::remove(id);
    }
    let exe = std::env::current_exe()?;
    // macOS runs a quarantined app from a random path that is gone after a restart.
    if exe.components().any(|part| part.as_os_str() == "AppTranslocation") {
        return Err(io::Error::other("move the app to the Applications folder first"));
    }
    platform::add(&exe, id)
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    pub fn is_on(id: &str) -> bool {
        path(id).is_some_and(|path| path.exists())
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
    fn path(id: &str) -> Option<PathBuf> {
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
        format!("[Desktop Entry]\nType=Application\nName=Free Game Claimer Desktop\nExec=\"{quoted}\"\nTerminal=false\n")
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::process::Command;

    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    fn reg(args: &[&str]) -> io::Result<()> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let output = Command::new("reg").args(args).creation_flags(CREATE_NO_WINDOW).output()?;
        if output.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&output.stderr).into_owned())) }
    }

    pub fn is_on(id: &str) -> bool {
        reg(&["query", RUN_KEY, "/v", id]).is_ok()
    }

    pub fn add(exe: &Path, id: &str) -> io::Result<()> {
        reg(&["add", RUN_KEY, "/v", id, "/d", &format!("\"{}\"", exe.display()), "/f"])
    }

    pub fn remove(id: &str) -> io::Result<()> {
        if is_on(id) { reg(&["delete", RUN_KEY, "/v", id, "/f"]) } else { Ok(()) }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn the_launch_agent_is_a_valid_property_list() {
        let directory = std::env::temp_dir().join(format!("fgcd-autostart-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent.plist");
        std::fs::write(&path, platform::entry(Path::new("/Applications/A & B <c>.app/Contents/MacOS/fgcd"), "x.test")).unwrap();
        let read = std::process::Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments.0", "raw", "-o", "-"])
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&read.stdout).trim(), "/Applications/A & B <c>.app/Contents/MacOS/fgcd");
        std::fs::remove_dir_all(directory).unwrap();
    }

    /// Writes to `$HOME/Library/LaunchAgents`: run with HOME pointing at a scratch directory.
    #[test]
    #[ignore]
    fn on_then_off_leaves_nothing() {
        assert!(!is_on("x.test"));
        set(true, "x.test").unwrap();
        assert!(is_on("x.test"));
        set(false, "x.test").unwrap();
        assert!(!is_on("x.test"));
    }
}
