//! The tray app: Rust only, no webview. It starts `fgcd claim` and `fgcd signin` as processes of their own, one at a
//! time, by the user's click or the schedule, and shows what they left in storage.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::menu::{CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, RunEvent};

use crate::attempts::{Event, Log, now_ms};
use crate::claim::{BADGE_KEY, LAST_RUN_KEY, read_pending};
use crate::flow::{self, Told};
use crate::schedule::{self, ALARMS_KEY};
use crate::storage::{Storage, write_private};
use crate::upstream::{UPSTREAM, store_host};
use crate::{autostart, notify};

/// Short, so a run missed asleep starts soon after waking; the wall clock is compared each time.
const TICK: Duration = Duration::from_secs(5);
const MAX_STATUS_CHARS: usize = 90;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Settings {
    automatic: bool,
    #[serde(default)]
    told: Told,
}

/// What the menu shows; it is built again only when this changes.
#[derive(Debug, Default, PartialEq)]
struct View {
    status: Vec<String>,
    needs_user: bool,
    is_busy: bool,
    /// By store, as upstream last recorded it.
    signed_in: Vec<Option<bool>>,
    /// Codes a run could not redeem by itself: title and page.
    codes: Vec<(String, String)>,
    automatic: bool,
    start_at_login: bool,
}

pub fn run(context: tauri::Context, data_dir: &Path, log_path: &Path, mut log: Log) {
    log.record(&Event::AppStarted { version: env!("CARGO_PKG_VERSION").into(), log: log_path.display().to_string() });
    let data_dir = data_dir.to_path_buf();
    let app = tauri::Builder::default()
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let (clicks, clicked) = mpsc::channel();
            let builder = TrayIconBuilder::new().title("FGCD").tooltip("Free Game Claimer Desktop").show_menu_on_left_click(true);
            // Only macOS shows a text in the menu bar.
            #[cfg(not(target_os = "macos"))]
            let builder = builder.icon(app.default_window_icon().expect("the bundle has an icon").clone());
            let tray = builder
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "quit" => app.exit(0),
                    id => {
                        let _ = clicks.send(id.to_string());
                    }
                })
                .build(app)?;
            let app = app.handle().clone();
            std::thread::spawn(move || Tray::new(app, tray, data_dir).run(&clicked));
            Ok(())
        })
        .build(context)
        .expect("the app starts");
    app.run(move |_, event| match event {
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        // A claim run still going ends by itself: stopping it could cut a checkout short.
        RunEvent::Exit => log.record(&Event::AppQuit),
        _ => {}
    });
}

struct Tray {
    app: AppHandle,
    tray: TrayIcon,
    data_dir: PathBuf,
    settings: Settings,
    child: Option<(Child, String)>,
    last_scheduled: Option<u64>,
    shown: Option<View>,
}

impl Tray {
    fn new(app: AppHandle, tray: TrayIcon, data_dir: PathBuf) -> Tray {
        let settings = std::fs::read_to_string(data_dir.join("tray.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Settings { automatic: true, told: Told::default() });
        Tray { app, tray, data_dir, settings, child: None, last_scheduled: None, shown: None }
    }

    fn run(mut self, clicked: &Receiver<String>) {
        loop {
            self.tick();
            match clicked.recv_timeout(TICK) {
                Ok(id) => self.click(&id),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn tick(&mut self) {
        if let Some((child, _)) = &mut self.child
            && !matches!(child.try_wait(), Ok(None))
        {
            self.child = None;
        }
        // Being replaced or broken, the file is read again at the next tick; a run is not started without it.
        let storage = match Storage::open(self.data_dir.join("storage.json")) {
            Ok(storage) => storage,
            Err(error) => {
                eprintln!("fgcd: cannot read storage.json: {error}");
                return;
            }
        };
        let now = now_ms();
        let alarms = schedule::alarms(storage.get(ALARMS_KEY));
        if self.settings.automatic && self.child.is_none() && schedule::is_run_due(&alarms, self.last_scheduled, now) {
            self.last_scheduled = Some(now);
            self.start(&["claim", "--scheduled"], "Claiming");
        }
        let pending = read_pending(&self.data_dir);
        // A run going on may be about to settle it.
        if self.child.is_none()
            && let Some(body) = flow::notice(&pending, &mut self.settings.told, notify::is_user_present(), now)
        {
            self.save_settings();
            notify::show("Free Game Claimer Desktop", &body);
        }
        let running = self.child.as_ref().map(|(_, what)| what.as_str());
        let waiting: Vec<&str> = pending.games.values().map(|game| game.title.as_str()).collect();
        let view = view(&storage, running, &waiting, self.settings.automatic, autostart::is_on(&self.app.config().identifier));
        if self.shown.as_ref() != Some(&view) {
            let title = if view.needs_user { "FGCD !" } else { "FGCD" };
            let _ = self.tray.set_title(Some(title));
            match build_menu(&self.app, &view) {
                Ok(menu) => {
                    let _ = self.tray.set_menu(Some(menu));
                }
                Err(error) => eprintln!("fgcd: cannot build the menu: {error}"),
            }
            self.shown = Some(view);
        }
    }

    fn click(&mut self, id: &str) {
        match id {
            "claim" => self.start(&["claim"], "Claiming"),
            "automatic" => {
                self.settings.automatic = !self.settings.automatic;
                self.save_settings();
            }
            "login" => {
                if let Err(error) = autostart::set(!autostart::is_on(&self.app.config().identifier), &self.app.config().identifier) {
                    notify::show("Free Game Claimer Desktop", &format!("Start at login was not changed: {error}."));
                }
            }
            id => {
                if let Some(store) = id.strip_prefix("signin-") {
                    self.start(&["signin", store], "Sign-in window open");
                } else if let Some(code) = id.strip_prefix("code-") {
                    let code = code.parse().ok().and_then(|index: usize| self.shown.as_ref()?.codes.get(index));
                    if let Some((_, page)) = code {
                        open_in_browser(page);
                    }
                }
            }
        }
        // The click has flipped a check mark by itself; draw it from what is so.
        self.shown = None;
    }

    fn start(&mut self, args: &[&str], what: &str) {
        if self.child.is_some() {
            return;
        }
        match std::env::current_exe().and_then(|exe| Command::new(exe).args(args).spawn()) {
            Ok(child) => self.child = Some((child, what.into())),
            Err(error) => eprintln!("fgcd: cannot start {args:?}: {error}"),
        }
    }

    fn save_settings(&self) {
        let text = serde_json::to_string_pretty(&self.settings).expect("the settings serialize");
        if let Err(error) = write_private(&self.data_dir.join("tray.json"), &text) {
            eprintln!("fgcd: could not save the settings: {error}");
        }
    }
}

fn view(storage: &Storage, running: Option<&str>, waiting: &[&str], automatic: bool, start_at_login: bool) -> View {
    let last_run = storage.get(LAST_RUN_KEY)["summary"].as_str();
    let mut status = vec![match (running, last_run) {
        (Some(what), _) => format!("{what}…"),
        (None, Some(summary)) => format!("Last run: {summary}"),
        (None, None) => "No run yet".into(),
    }];
    if !waiting.is_empty() {
        status.push(format!("Needs you, choose Claim now: {}", waiting.join(", ")));
    }
    let codes: Vec<(String, String)> = storage
        .get("local:pendingRedemptions")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let code = entry["code"].as_str().filter(|code| !code.is_empty()).unwrap_or("open the page for the code");
            let page = entry["redeemUrl"].as_str().filter(|page| store_host(page).is_some()).unwrap_or_default();
            Some((shorten(&format!("{}: {code}", entry["title"].as_str()?)), page.to_string()))
        })
        .collect();
    View {
        status: status.iter().map(|line| shorten(line)).collect(),
        needs_user: !waiting.is_empty() || *storage.get(BADGE_KEY) == "!",
        is_busy: running.is_some(),
        signed_in: UPSTREAM.stores.iter().map(|store| storage.get(&format!("local:{}", store.login_key)).as_bool()).collect(),
        codes,
        automatic,
        start_at_login,
    }
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= MAX_STATUS_CHARS {
        return text.into();
    }
    format!("{}…", text.chars().take(MAX_STATUS_CHARS).collect::<String>())
}

fn build_menu(app: &AppHandle, view: &View) -> tauri::Result<Menu<tauri::Wry>> {
    let mut menu = MenuBuilder::new(app);
    for line in &view.status {
        menu = menu.item(&MenuItemBuilder::new(line).enabled(false).build(app)?);
    }
    let mut sign_in = SubmenuBuilder::new(app, "Sign in");
    for (store, signed_in) in UPSTREAM.stores.iter().zip(&view.signed_in) {
        let state = match signed_in {
            Some(true) => " (signed in)",
            Some(false) => " (signed out)",
            None => "",
        };
        let id = format!("signin-{}", store.id);
        sign_in = sign_in.item(&MenuItemBuilder::with_id(id, format!("{}{state}", store.platform)).enabled(!view.is_busy).build(app)?);
    }
    menu = menu
        .separator()
        .item(&MenuItemBuilder::with_id("claim", "Claim now").enabled(!view.is_busy).build(app)?)
        .item(&sign_in.build()?);
    if !view.codes.is_empty() {
        let mut codes = SubmenuBuilder::new(app, "Codes to redeem yourself");
        for (index, (title, page)) in view.codes.iter().enumerate() {
            codes = codes.item(&MenuItemBuilder::with_id(format!("code-{index}"), title).enabled(!page.is_empty()).build(app)?);
        }
        menu = menu.item(&codes.build()?);
    }
    menu.separator()
        .item(&CheckMenuItemBuilder::with_id("automatic", "Claim automatically").checked(view.automatic).build(app)?)
        .item(&CheckMenuItemBuilder::with_id("login", "Start at login").checked(view.start_at_login).build(app)?)
        .separator()
        .text("quit", "Quit")
        .build()
}

/// `page` is a store's https address (`view`).
fn open_in_browser(page: &str) {
    #[cfg(target_os = "macos")]
    let command = Command::new("/usr/bin/open").arg(page).status();
    #[cfg(target_os = "windows")]
    let command = Command::new("rundll32").args(["url.dll,FileProtocolHandler", page]).status();
    #[cfg(target_os = "linux")]
    let command = Command::new("xdg-open").arg(page).status();
    if let Err(error) = command {
        eprintln!("fgcd: cannot open the browser: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn storage(values: &[(&str, Value)]) -> Storage {
        let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
        storage.keep_nothing();
        for (key, value) in values {
            storage.set(key, value.clone()).unwrap();
        }
        storage
    }

    #[test]
    fn the_menu_says_what_runs_what_waits_and_who_is_signed_in() {
        let storage = storage(&[
            (LAST_RUN_KEY, json!({ "at": 1, "summary": "claimed: A" })),
            ("local:epicLoggedIn", json!(true)),
            ("local:gogLoggedIn", json!(false)),
        ]);
        let idle = view(&storage, None, &[], true, false);
        assert_eq!(idle.status, ["Last run: claimed: A"]);
        assert_eq!(idle.signed_in, [Some(true), None, Some(false), None, None]);
        assert!(!idle.needs_user && !idle.is_busy);
        let busy = view(&storage, Some("Claiming"), &["B"], true, false);
        assert_eq!(busy.status, ["Claiming…", "Needs you, choose Claim now: B"]);
        assert!(busy.needs_user && busy.is_busy);
        assert_eq!(shorten(&"é".repeat(200)).chars().count(), MAX_STATUS_CHARS + 1);
    }

    #[test]
    fn codes_open_only_a_stores_page() {
        let storage = storage(&[(
            "local:pendingRedemptions",
            json!([
                { "title": "A", "code": "X-1", "redeemUrl": "https://www.gog.com/redeem/X-1" },
                { "title": "B", "code": "", "redeemUrl": "file:///etc/passwd" },
                { "code": "no title" },
            ]),
        )]);
        let codes = view(&storage, None, &[], true, false).codes;
        assert_eq!(codes[0], ("A: X-1".into(), "https://www.gog.com/redeem/X-1".into()));
        assert_eq!(codes[1], ("B: open the page for the code".into(), String::new()));
        assert_eq!(codes.len(), 2);
    }
}
