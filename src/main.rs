mod attempts;
mod bridge;
mod claim;
mod storage;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use attempts::{Event, Log, Tracker, now_ms};
use tauri::menu::MenuBuilder;
use tauri::tray::TrayIconBuilder;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const STORE_URL: &str = "https://store.epicgames.com/en-US/free-games";
const STORE_WINDOW: &str = "store";
const PROBE: &str = include_str!("probe.js");
const POLL_INTERVAL: Duration = Duration::from_secs(1);

struct Monitor {
    log: Log,
    tracker: Tracker,
    is_window_open: bool,
    user_agent: Option<String>,
}

impl Monitor {
    fn record(&mut self, event: &Event) {
        self.log.record(event);
    }

    fn record_all(&mut self, events: Vec<Event>) {
        events.iter().for_each(|event| self.record(event));
    }

    fn observe(&mut self, raw: &str) {
        // A result arriving after the window closed belongs to no window.
        if !self.is_window_open {
            return;
        }
        let Some(probe) = attempts::parse_probe(raw) else {
            return;
        };
        if self.user_agent.as_ref() != Some(&probe.user_agent) {
            self.record(&Event::UserAgent { value: probe.user_agent.clone() });
            self.user_agent = Some(probe.user_agent);
        }
        let events = self.tracker.observe(probe.page, now_ms());
        self.record_all(events);
    }

    fn close_window(&mut self) {
        self.is_window_open = false;
        let events = self.tracker.close();
        self.record_all(events);
        self.record(&Event::WindowClosed);
    }
}

const USAGE: &str = "usage: fgcd                           run the tray app
       fgcd claim [--dry-run] [URL]  claim the current free Epic games, or the product page at URL, and exit;
                                     --dry-run stops before each order
       fgcd log                      print the claim attempts' captcha rate";

fn main() {
    let context = tauri::generate_context!();
    // FGCD_DATA_DIR keeps a test build's log and storage apart from the owner's.
    let data_dir = std::env::var_os("FGCD_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| {
        dirs::data_dir().expect("the user's data directory is known").join(&context.config().identifier)
    });
    let log_path = data_dir.join("attempts.jsonl");

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => run(context, &log_path),
        Some("claim") => match claim::parse_args(&args[1..]) {
            Ok(options) => claim::run(context, options, &data_dir),
            Err(error) => {
                eprintln!("fgcd: {error}\n{USAGE}");
                std::process::exit(2);
            }
        },
        Some("log") if args.len() == 1 => match fs::read_to_string(&log_path) {
            Ok(log) => println!("{}\nlog: {}", attempts::summarize(&log), log_path.display()),
            Err(error) => {
                eprintln!("fgcd: cannot read {}: {error}", log_path.display());
                std::process::exit(1);
            }
        },
        Some(_) => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

fn run(context: tauri::Context, log_path: &Path) {
    let monitor = Arc::new(Mutex::new(Monitor {
        log: Log::open(log_path).unwrap_or_else(|error| panic!("cannot open {}: {error}", log_path.display())),
        tracker: Tracker::default(),
        is_window_open: false,
        user_agent: None,
    }));
    monitor.lock().unwrap().record(&Event::AppStarted {
        version: env!("CARGO_PKG_VERSION").into(),
        log: log_path.display().to_string(),
    });

    let app = tauri::Builder::default()
        .manage(monitor.clone())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let menu = MenuBuilder::new(app)
                .text("open", "Open Epic Store")
                .text("claim", "Claim now")
                .separator()
                .text("quit", "Quit")
                .build()?;
            let claim_running = Arc::new(AtomicBool::new(false));
            // shortcut: a text-only tray item, which only macOS shows; other platforms need an icon.
            TrayIconBuilder::new()
                .title("FGCD")
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "open" => open_store(app),
                    "claim" => start_claim_run(&claim_running),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            let handle = app.handle().clone();
            std::thread::spawn(move || poll_store_window(&handle));
            Ok(())
        })
        .build(context)
        .expect("the app starts");

    app.run(move |app, event| match event {
        RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } if label == STORE_WINDOW => {
            app.state::<Arc<Mutex<Monitor>>>().lock().unwrap().close_window();
        }
        // Closing the last window must not quit: only the tray's Quit does, with an exit code.
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        RunEvent::Exit => {
            let mut monitor = monitor.lock().unwrap();
            let events = monitor.tracker.close();
            monitor.record_all(events);
            monitor.record(&Event::AppQuit);
        }
        _ => {}
    });
}

fn open_store(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(STORE_WINDOW) {
        let _ = window.set_focus();
        return;
    }
    let url = STORE_URL.parse().expect("the store URL is valid");
    // The default, persistent data store: whether it keeps Epic's session is what this app tests.
    let popup_monitor = app.state::<Arc<Mutex<Monitor>>>().inner().clone();
    let built = WebviewWindowBuilder::new(app, STORE_WINDOW, WebviewUrl::External(url))
        .title("Free Game Claimer Desktop: Epic Games Store")
        .inner_size(1200.0, 850.0)
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        // "Sign in with Google" and Epic's other sign-in buttons open a popup, which a webview drops unless
        // allowed. Only the origin is logged: a sign-in address carries tokens.
        .on_new_window(move |url, _| {
            let origin = url.origin().ascii_serialization();
            popup_monitor.lock().unwrap().record(&Event::Popup { origin });
            NewWindowResponse::Allow
        })
        .build();
    match built {
        Ok(window) => {
            let _ = window.set_focus();
            let monitor = app.state::<Arc<Mutex<Monitor>>>();
            let mut monitor = monitor.lock().unwrap();
            monitor.is_window_open = true;
            monitor.record(&Event::WindowOpened { url: STORE_URL.into() });
        }
        Err(error) => eprintln!("fgcd: cannot open the store window: {error}"),
    }
}

// The page's state is read by evaluating a script from Rust, so the page gets no way to call into the app.
fn poll_store_window(app: &AppHandle) {
    loop {
        std::thread::sleep(POLL_INTERVAL);
        let Some(window) = app.get_webview_window(STORE_WINDOW) else {
            continue;
        };
        let monitor = app.state::<Arc<Mutex<Monitor>>>().inner().clone();
        let _ = window.eval_with_callback(PROBE, move |raw| monitor.lock().unwrap().observe(&raw));
    }
}

/// `fgcd claim` as a child process, so its webview and WebKit's helpers go when it exits. One at a time.
fn start_claim_run(is_running: &Arc<AtomicBool>) {
    if is_running.swap(true, Ordering::SeqCst) {
        eprintln!("fgcd: a claim run is already going");
        return;
    }
    let child = std::env::current_exe().and_then(|exe| Command::new(exe).arg("claim").spawn());
    match child {
        Ok(mut child) => {
            let is_running = is_running.clone();
            std::thread::spawn(move || {
                let _ = child.wait();
                is_running.store(false, Ordering::SeqCst);
            });
        }
        Err(error) => {
            eprintln!("fgcd: cannot start a claim run: {error}");
            is_running.store(false, Ordering::SeqCst);
        }
    }
}
