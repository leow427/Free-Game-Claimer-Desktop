//! Windows: the new version's installer does it, unseen. It cannot write over a program that runs, and would end FGCD to do
//! so. But a running program can be renamed: the old one goes on under another name until the tray starts the new one.

use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use tauri_plugin_updater::Update;

/// scripts/windows-installer.nsh removes it with FGCD.
const OLD: &str = "fgcd-old.exe";

/// Not for a build, or a copy of the program, that no installer has put where it is. Tauri's own mark in the program is not
/// asked for: a program that is signed before it is packed has none (docs/releasing.md).
pub fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name("uninstall.exe").exists())
}

pub fn install(update: &Update, file: &[u8], data_dir: &Path) -> Result<(), &'static str> {
    let failed = |error: io::Error| {
        eprintln!("fgcd: cannot install the update: {error}");
        "the new version could not be put in place"
    };
    let exe = std::env::current_exe().map_err(failed)?;
    // Not in the folder for temporary files: a program takes libraries that lie beside it, and anything can lie there.
    let setup = data_dir.join("update-setup.exe");
    fs::write(&setup, file).map_err(failed)?;
    let installed = replace(&exe, || {
        run(&setup, &exe)?;
        if super::starts_as(&exe, &update.version) { Ok(()) } else { Err(io::Error::other("it does not start")) }
    });
    let _ = fs::remove_file(&setup);
    installed.map_err(failed)
}

/// The old program is back in its place when `install` fails.
fn replace(exe: &Path, install: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let old = exe.with_file_name(OLD);
    fs::rename(exe, &old)?;
    // The user may start FGCD meanwhile.
    let installed = fs::copy(&old, exe).and_then(|_| install());
    if installed.is_err() {
        fs::rename(&old, exe)?;
    }
    installed
}

fn run(setup: &Path, exe: &Path) -> io::Result<()> {
    let folder = exe.parent().expect("a program is in a folder").display();
    // NSIS takes the folder as the last argument only, and without quotes.
    let status = Command::new(setup).args(["/S", "/UPDATE"]).raw_arg(format!("/D={folder}")).status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other(format!("the installer ended with {status}"))) }
}

/// Removes the version before this one, whose last process may still be ending.
pub fn clean_up(_data_dir: &Path) {
    let old: PathBuf = match std::env::current_exe() {
        Ok(exe) => exe.with_file_name(OLD),
        Err(_) => return,
    };
    std::thread::spawn(move || {
        for _ in 0..20 {
            if !old.exists() || fs::remove_file(&old).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_program_stays_or_comes_back() {
        let folder = std::env::temp_dir().join(format!("fgcd-replace-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let exe = folder.join("fgcd.exe");
        // A real program, since it is one that runs that has to be moved.
        fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut running = Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let old = fs::read(&exe).unwrap();

        let broken = replace(&exe, || {
            assert_eq!(fs::read(&exe).unwrap(), old, "there is always one to start");
            fs::write(&exe, "half")?;
            Err(io::Error::other("the disk is full"))
        });
        assert!(broken.is_err());
        assert_eq!(fs::read(&exe).unwrap(), old);
        assert!(!exe.with_file_name(OLD).exists());

        replace(&exe, || fs::write(&exe, "new")).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read(exe.with_file_name(OLD)).unwrap(), old);

        running.kill().unwrap();
        running.wait().unwrap();
        let _ = fs::remove_dir_all(&folder);
    }
}
