//! Windows: the new version's installer does it, unseen. It cannot write over a program that runs, and would end Lootnap to do
//! so. But a running program can be renamed: the old one goes on under another name until the tray starts the new one.
//!
//! What is left when it is cut off, step by step:
//! 1. copying `lootnap.exe`, which runs, to `lootnap-copy.exe`: `lootnap.exe`, and part of the copy
//! 2. renaming `lootnap.exe` to `lootnap-old.exe`: one of the two, and the copy
//! 3. renaming the copy to `lootnap.exe`: `lootnap-old.exe`, and the copy under one of its names
//! 4. the installer writing `lootnap.exe`, and the new one being asked: `lootnap-old.exe`, and perhaps only part of `lootnap.exe`
//! 5. or renaming `lootnap-old.exe` back: `lootnap-old.exe`, or the old program as `lootnap.exe`
//!
//! So only between 2 and 3, two renames in a row unless a virus scanner holds the copy, and in 4 may there be no `lootnap.exe`
//! that starts. `lootnap-old.exe` is whole then, and puts it right when it is started.

use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use tauri_plugin_updater::Update;

const PROGRAM: &str = "lootnap.exe";
/// scripts/windows-installer.nsh removes it with Lootnap.
const OLD: &str = "lootnap-old.exe";
/// The old program's stand-in, until it has the program's name.
const COPY: &str = "lootnap-copy.exe";

/// Not for a build, or a copy of the program, that no installer has put where it is. Tauri's own mark in the program is not
/// asked for: a program that is signed before it is packed has none (docs/releasing.md).
pub fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name("uninstall.exe").exists())
}

pub fn install(update: &Update, file: &[u8], data_dir: &Path) -> Result<(), &'static str> {
    let failed = |error: io::Error| {
        eprintln!("lootnap: cannot install the update: {error}");
        "the new version could not be put in place"
    };
    let exe = super::own_exe().map_err(failed)?;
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
    let (old, copy) = (exe.with_file_name(OLD), exe.with_file_name(COPY));
    if let Err(error) = copy_whole(exe, &copy).and_then(|()| fs::rename(exe, &old)) {
        let _ = fs::remove_file(&copy);
        return Err(error);
    }
    // The user may start Lootnap meanwhile.
    let installed = patiently(|| fs::rename(&copy, exe)).and_then(|()| install());
    if installed.is_err() {
        patiently(|| fs::rename(&old, exe))?;
    }
    installed
}

fn copy_whole(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to)?;
    // Or a power cut could leave an empty program under the name it gets next.
    patiently(|| fs::OpenOptions::new().write(true).open(to)?.sync_all())
}

/// For 10 s: Windows does not let go of a program while its last process ends or a virus scanner looks at it.
fn patiently(attempt: impl Fn() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..20 {
        if attempt().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    attempt()
}

fn run(setup: &Path, exe: &Path) -> io::Result<()> {
    let folder = exe.parent().expect("a program is in a folder").display();
    // NSIS takes the folder as the last argument only, and without quotes.
    let mut setup = Command::new(setup).args(["/S", "/UPDATE"]).raw_arg(format!("/D={folder}")).spawn()?;
    let status = super::wait(&mut setup, super::STEP_LIMIT)?;
    if status.success() { Ok(()) } else { Err(io::Error::other(format!("the installer ended with {status}"))) }
}

/// Goes on as `lootnap.exe` if the user started the old program, as after an update that was cut off, and first puts that right. The
/// old name is only for as long as an update lasts: the next one could not take it from a program that runs. Comes back if this
/// is not the old program, or if that failed.
pub fn hand_over() {
    let Some(old) = std::env::current_exe().ok().filter(|exe| exe.ends_with(OLD)) else {
        return;
    };
    let program = old.with_file_name(PROGRAM);
    let is_whole = super::version_of(&program, super::ANSWER_LIMIT).is_some();
    let righted = if is_whole { Ok(()) } else { put_back(&old) };
    match righted.and_then(|()| Command::new(program).args(std::env::args_os().skip(1)).spawn()) {
        Ok(_) => std::process::exit(0),
        Err(error) => eprintln!("lootnap: cannot go on as {PROGRAM}: {error}"),
    }
}

/// Removes the version before this one, whose last process may still be ending.
pub fn clean_up(_data_dir: &Path) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    std::thread::spawn(move || {
        for name in [OLD, COPY].into_iter().chain(crate::old_name::LEFTOVERS) {
            let left = exe.with_file_name(name);
            let _ = patiently(|| if left.exists() { fs::remove_file(&left) } else { Ok(()) });
        }
    });
}

/// `old` runs, so it keeps its name; `lootnap.exe` removes it.
fn put_back(old: &Path) -> io::Result<()> {
    let copy = old.with_file_name(COPY);
    copy_whole(old, &copy)?;
    patiently(|| fs::rename(&copy, old.with_file_name(PROGRAM)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_program_stays_or_comes_back() {
        let folder = std::env::temp_dir().join(format!("lootnap-replace-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let exe = folder.join(PROGRAM);
        // A real program, since it is one that runs that has to be moved.
        fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut running = Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let old = fs::read(&exe).unwrap();

        let broken = replace(&exe, || {
            assert_eq!(fs::read(&exe).unwrap(), old, "there is always one to start");
            assert_eq!(fs::read(exe.with_file_name(OLD)).unwrap(), old, "and one that the installer does not write over");
            fs::write(&exe, "half")?;
            Err(io::Error::other("the disk is full"))
        });
        assert!(broken.is_err());
        assert_eq!(fs::read(&exe).unwrap(), old);
        assert!(!exe.with_file_name(OLD).exists() && !exe.with_file_name(COPY).exists());

        replace(&exe, || fs::write(&exe, "new")).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read(exe.with_file_name(OLD)).unwrap(), old);
        assert!(!exe.with_file_name(COPY).exists());

        running.kill().unwrap();
        running.wait().unwrap();
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_program_that_cannot_be_copied_stays() {
        let folder = std::env::temp_dir().join(format!("lootnap-no-copy-test-{}", std::process::id()));
        let exe = folder.join(PROGRAM);
        // In the copy's place, where no file can be written then.
        fs::create_dir_all(folder.join(COPY)).unwrap();
        fs::write(&exe, "old").unwrap();
        replace(&exe, || panic!("it has not made way")).unwrap_err();
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        assert!(!exe.with_file_name(OLD).exists());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_old_program_puts_right_an_update_that_was_cut_off() {
        let folder = std::env::temp_dir().join(format!("lootnap-put-back-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (exe, old) = (folder.join(PROGRAM), folder.join(OLD));
        fs::write(&old, "old").unwrap();
        put_back(&old).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"old", "it was gone");
        fs::write(&exe, "half").unwrap();
        put_back(&old).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"old", "the installer had not finished");
        assert!(old.exists() && !folder.join(COPY).exists());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_program_that_a_virus_scanner_looks_at_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let folder = std::env::temp_dir().join(format!("lootnap-scanner-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (exe, old) = (folder.join(PROGRAM), folder.join(OLD));
        fs::write(&old, "old").unwrap();
        fs::write(&exe, "half").unwrap();
        let looked_at = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&exe).unwrap();
        fs::rename(&old, &exe).expect_err("nobody may take its place");
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            drop(looked_at);
        });
        put_back(&old).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        fs::remove_dir_all(&folder).unwrap();
    }
}
