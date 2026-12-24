#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod attempts;
mod autostart;
mod claim;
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
       fgcd update                   put a newer FGCD in this one's place, if there is one; only for an installed FGCD
       fgcd version                  print the version of this program
       fgcd log                      print the claim attempts and their captcha rate";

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
            if first == Some(tray::UPDATED_FLAG) {
                wait_for_lock(&data_dir, "tray.lock");
            }
            let Some(_lock) = try_lock(&data_dir, "tray.lock") else {
                if first.is_none() {
                    tray::ask_to_open(&data_dir);
                }
                busy("FGCD is already running")
            };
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
        Some("window") if args.len() == 1 => window::run(context, open_storage(), log_path),
        // Any other build has nothing to replace, and would take the installed one's place.
        Some("update") if args.len() == 1 && update::is_installed() => {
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

/// For the end of the process that has it, up to 10 s.
fn wait_for_lock(data_dir: &Path, name: &str) {
    for _ in 0..100 {
        if File::open(data_dir.join(name)).is_ok_and(|file| file.try_lock().is_ok()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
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
