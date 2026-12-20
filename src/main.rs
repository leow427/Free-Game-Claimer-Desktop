mod attempts;

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use attempts::{Event, Tracker};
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
    log: File,
    tracker: Tracker,
    is_window_open: bool,
    user_agent: Option<String>,
}

impl Monitor {
    fn record(&mut self, event: &Event) {
        let line = attempts::log_line(event, now_ms());
        println!("{line}");
        if let Err(error) = writeln!(self.log, "{line}") {
            eprintln!("fgcd: could not write the attempt log: {error}");
        }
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

fn main() {
    let context = tauri::generate_context!();
    let log_path = dirs::data_dir()
        .expect("the user's data directory is known")
        .join(&context.config().identifier)
        .join("attempts.jsonl");

    match std::env::args().nth(1).as_deref() {
        None => run(context, &log_path),
        Some("log") => match fs::read_to_string(&log_path) {
            Ok(log) => println!("{}\nlog: {}", attempts::summarize(&log), log_path.display()),
            Err(error) => {
                eprintln!("fgcd: cannot read {}: {error}", log_path.display());
                std::process::exit(1);
            }
        },
        Some(_) => {
            eprintln!("usage: fgcd        run the tray app\n       fgcd log    print the claim attempts' captcha rate");
            std::process::exit(2);
        }
    }
}

fn run(context: tauri::Context, log_path: &Path) {
    let monitor = Arc::new(Mutex::new(Monitor {
        log: open_log(log_path).unwrap_or_else(|error| panic!("cannot open {}: {error}", log_path.display())),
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

            let menu = MenuBuilder::new(app).text("open", "Open Epic Store").separator().text("quit", "Quit").build()?;
            // shortcut: a text-only tray item, which only macOS shows; other platforms need an icon.
            TrayIconBuilder::new()
                .title("FGCD")
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => open_store(app),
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

fn open_log(path: &Path) -> std::io::Result<File> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    // Also tightens a log created by an earlier run.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}
