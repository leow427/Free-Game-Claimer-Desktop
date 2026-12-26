#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod app_menu;
mod attempts;
mod autostart;
mod claim;
mod container;
mod extension;
mod flow;
mod notify;
mod pages;
mod report;
mod schedule;
mod sessions;
mod signin;
mod storage;
mod store_window;
mod tray;
mod update;
mod upstream;
#[cfg(unix)]
mod web;
mod window;

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

use attempts::Log;
use storage::Storage;
use upstream::UPSTREAM;

const USAGE: &str = "usage: fgcd [--login]                 run the tray app and open the main window; --login: the tray only
       fgcd claim [--dry-run] [URL]  claim the free games of every store that is on, or the one Epic product page at
                                     URL, and exit; --dry-run is Epic only and stops before each order
       fgcd claim --scheduled        the same without showing a window, if upstream's schedule says it is time
       fgcd signin STORE             open a store's sign-in page: epic, steam, gog, indiegala or prime
       fgcd open STORE               open a store to look around with FGCD's sign-in; changes no settings
       fgcd update [--from VERSION]  put a newer FGCD in this one's place, if there is one; only for an installed FGCD.
                                     --from: the version that is running, which may be another than this one
       fgcd version                  print the version of this program
       fgcd log                      print the claim attempts and their captcha rate";

/// Between two looks at a lock.
const LOCK_TICK: std::time::Duration = std::time::Duration::from_millis(100);

const EXIT_USAGE: i32 = 2;
/// Another claim run or store window has the webview's data store.
const EXIT_BUSY: i32 = 3;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The version before this one asks for it before it makes way (src/update.rs), so every version has to answer.
    if args == ["version"] {
        return println!("{}", env!("CARGO_PKG_VERSION"));
    }
    let mut context = tauri::generate_context!();
    // FGCD_DATA_DIR keeps a test build's log and storage apart from the owner's.
    let test_dir = std::env::var_os("FGCD_DATA_DIR").map(PathBuf::from);
    // The store sessions follow the program's name on macOS, but this identifier elsewhere.
    if cfg!(not(target_os = "macos")) && test_dir.is_some() {
        context.config_mut().identifier.push_str(".test");
    }
    let data_dir = test_dir.unwrap_or_else(|| {
        dirs::data_dir().expect("the user's data directory is known").join(&context.config().identifier)
    });
    #[cfg(target_os = "linux")]
    update::hand_over(&data_dir);
    let log_path = data_dir.join("attempts.jsonl");
    let open_log = || Log::open(&log_path).unwrap_or_else(|error| fail(&format!("cannot open {}: {error}", log_path.display())));
    let open_storage = || {
        let path = data_dir.join("storage.json");
        Storage::open(path.clone()).unwrap_or_else(|error| fail(&format!("cannot read {}: {error}", path.display())))
    };

    #[cfg(target_os = "macos")]
    notify::prepare();
    match args.first().map(String::as_str) {
        first if first.is_none_or(|first| [autostart::LOGIN_FLAG, tray::UPDATED_FLAG].contains(&first)) && args.len() < 2 => {
            #[cfg(target_os = "windows")]
            update::hand_over();
            if first == Some(tray::UPDATED_FLAG) {
                wait_for_lock(&data_dir, "tray.lock");
            }
            let lock = try_lock(&data_dir, "tray.lock").or_else(|| {
                first.is_none().then(|| tray::ask_to_open(&data_dir))?;
                lock_of_an_ending_tray(&data_dir)
            });
            let Some(_lock) = lock else { busy("FGCD is already running") };
            tray::run(context, &data_dir, open_log(), first.is_some());
        }
        Some("claim") => match claim::parse_args(&args[1..]) {
            Ok(options) => {
                let _lock = lock_webview(&data_dir);
                claim::run(context, options, &data_dir, open_log(), open_storage())
            }
            Err(error) => usage(&error),
        },
        Some(command @ ("signin" | "open")) if args.len() == 2 => match UPSTREAM.stores.iter().find(|store| store.id == args[1]) {
            Some(store) => {
                let _lock = lock_webview(&data_dir);
                signin::run(context, store, command == "signin", &data_dir, open_log(), open_storage())
            }
            None => usage(&format!("unknown store: {}", args[1])),
        },
        // The tray's, which it talks to over its standard input and output.
        #[cfg(unix)]
        Some("window") if args.len() == 1 && container::is_inside() => window::serve(Storage::open_or_wait(data_dir.join("storage.json")), log_path),
        Some("window") if args.len() == 1 => window::run(context, open_storage(), log_path),
        // Any other build has nothing to replace, and would take the installed one's place.
        Some("update") if (args.len() == 1 || is_from(&args[1..])) && update::is_installed() => {
            if is_put_in_place(&args[1..]) {
                std::process::exit(update::EXIT_UPDATED);
            }
            // Not under a claim run that an earlier tray left going.
            let _lock = lock_webview(&data_dir);
            update::run(context, &data_dir, open_log())
        }
        Some("log") if args.len() == 1 => match fs::read(&log_path) {
            // A line torn in the middle of a character costs that line only.
            Ok(log) => println!("{}\nlog: {}", attempts::summarize(&String::from_utf8_lossy(&log)), log_path.display()),
            Err(error) => fail(&format!("cannot read {}: {error}", log_path.display())),
        },
        _ => usage("unexpected arguments"),
    }
}

/// Only one process uses the stores' webview data store at a time. The main window has one of its own.
fn lock_webview(data_dir: &Path) -> File {
    lock(data_dir, "webview.lock", "a claim run or a store window is open")
}

/// `args`: those of `fgcd update`.
fn is_from(args: &[String]) -> bool {
    matches!(args, [from, _] if from == "--from")
}

/// Whether the tray that started this is of another version than this program, which was put in its place while that tray did
/// not hear of it, as after Quit and a new start during the update.
fn is_put_in_place(args: &[String]) -> bool {
    is_from(args) && args[1] != env!("CARGO_PKG_VERSION")
}

/// For the end of the process that has it, up to 10 s.
fn wait_for_lock(data_dir: &Path, name: &str) {
    for _ in 0..100 {
        if !is_held(data_dir, name) {
            return;
        }
        std::thread::sleep(LOCK_TICK);
    }
}

/// Whether another process has the lock. For a moment nobody else can take it.
fn is_held(data_dir: &Path, name: &str) -> bool {
    File::open(data_dir.join(name)).is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

/// For a second start that has just asked the running FGCD to open its window: that one may be ending and not hear it. None if
/// it took the request, or still runs after 3 s.
fn lock_of_an_ending_tray(data_dir: &Path) -> Option<File> {
    for _ in 0..30 {
        let lock = try_lock(data_dir, "tray.lock");
        if lock.is_some() || !data_dir.join(tray::OPEN_REQUEST).exists() {
            return lock;
        }
        std::thread::sleep(LOCK_TICK);
    }
    None
}

fn lock(data_dir: &Path, name: &str, holder: &str) -> File {
    try_lock(data_dir, name).unwrap_or_else(|| busy(holder))
}

fn busy(holder: &str) -> ! {
    eprintln!("fgcd: {holder}");
    std::process::exit(EXIT_BUSY)
}

/// Held until the process ends, however it ends. None: another process has it.
fn try_lock(data_dir: &Path, name: &str) -> Option<File> {
    let path = data_dir.join(name);
    let file = fs::create_dir_all(data_dir).and_then(|()| File::create(&path));
    let file = file.unwrap_or_else(|error| fail(&format!("cannot open {}: {error}", path.display())));
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(TryLockError::WouldBlock) => None,
        Err(TryLockError::Error(error)) => fail(&format!("cannot lock {}: {error}", path.display())),
    }
}

fn usage(error: &str) -> ! {
    eprintln!("fgcd: {error}\n{USAGE}");
    std::process::exit(EXIT_USAGE)
}

fn fail(message: &str) -> ! {
    eprintln!("fgcd: {message}");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_dir(name: &str) -> PathBuf {
        let data_dir = std::env::temp_dir().join(format!("fgcd-{name}-test-{}", std::process::id()));
        fs::create_dir_all(&data_dir).unwrap();
        data_dir
    }

    #[test]
    fn a_lock_is_held_as_long_as_its_process_has_it() {
        let data_dir = data_dir("held");
        assert!(!is_held(&data_dir, "webview.lock"));
        assert!(!data_dir.join("webview.lock").exists(), "a look does not create it");
        let lock = try_lock(&data_dir, "webview.lock").unwrap();
        assert!(is_held(&data_dir, "webview.lock"));
        drop(lock);
        assert!(!is_held(&data_dir, "webview.lock"));
        assert!(try_lock(&data_dir, "webview.lock").is_some(), "a look does not keep it");
        fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn a_start_while_the_old_fgcd_ends_takes_its_place() {
        let data_dir = data_dir("ending");
        fs::write(data_dir.join(tray::OPEN_REQUEST), "").unwrap();
        let old = try_lock(&data_dir, "tray.lock").unwrap();
        let ending = std::thread::spawn(move || {
            std::thread::sleep(LOCK_TICK * 3);
            drop(old);
        });
        assert!(lock_of_an_ending_tray(&data_dir).is_some());
        ending.join().unwrap();
        fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn a_start_that_the_running_fgcd_heard_ends() {
        let data_dir = data_dir("heard");
        let _running = try_lock(&data_dir, "tray.lock").unwrap();
        let begin = std::time::Instant::now();
        assert!(lock_of_an_ending_tray(&data_dir).is_none());
        assert!(begin.elapsed() < std::time::Duration::from_secs(2), "it does not wait for nothing");
        fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn an_older_tray_hears_that_a_new_version_is_in_place() {
        let of = |args: &[&str]| is_put_in_place(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
        assert!(of(&["--from", "0.0.1"]));
        assert!(!of(&["--from", env!("CARGO_PKG_VERSION")]));
        assert!(!of(&[]), "started by hand, or by a tray from before");
        assert!(!of(&["0.0.1"]) && !of(&["--from"]));
    }
}
