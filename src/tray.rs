//! The tray app: Rust only, no webview. It starts `fgcd claim`, `fgcd signin` and `fgcd open` as processes of their own, one at a
//! time, by the user's click or the schedule, and shows what they left in storage. The main window (`fgcd window`) is
//! one more process, which asks for the same things over its standard output.

use std::path::{Path, PathBuf};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::menu::{CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, RunEvent};

use crate::attempts::{Event, Log, now_ms};
use crate::claim::{BADGE_KEY, INSTALLED_KEY, LAST_RUN_KEY, read_pending};
use crate::flow::{self, Told};
use crate::schedule::{self, ALARMS_KEY};
use crate::storage::{Storage, write_private};
use crate::upstream::{Store, UPSTREAM, store_host};
use crate::window::{self, State};
use crate::{EXIT_BUSY, autostart, notify};

/// Short, so a run missed asleep starts soon after waking; the wall clock is compared each time.
const TICK: Duration = Duration::from_secs(5);
/// While the main window shows whether a run is going.
const WINDOW_TICK: Duration = Duration::from_secs(1);
const ACTIVE_KEY: &str = "local:active";
const MAX_STATUS_CHARS: usize = 90;
const TITLE: &str = "Free Game Claimer Desktop";
const CLAIMING: &str = "Claiming";
const SIGN_IN: &str = "Sign-in window open";
const STORE: &str = "Store window open";

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    told: Told,
}

/// What the menu shows; it is built again only when this changes.
#[derive(Debug, Default, PartialEq)]
struct View {
    status: Vec<String>,
    /// storage.json cannot be read: the menu is the status and Quit.
    is_unreadable: bool,
    needs_user: bool,
    is_busy: bool,
    /// By store, as upstream last recorded it.
    signed_in: Vec<Option<bool>>,
    /// Games that wait for the user: title and Epic's page.
    waiting: Vec<(String, String)>,
    /// Codes a run could not redeem by itself: title and page.
    codes: Vec<(String, String)>,
    automatic: bool,
    start_at_login: bool,
}

/// `is_quiet`: started at login, so no window opens.
pub fn run(context: tauri::Context, data_dir: &Path, mut log: Log, is_quiet: bool) {
    log.record(&Event::AppStarted { version: env!("CARGO_PKG_VERSION").into() });
    let data_dir = data_dir.to_path_buf();
    let (clicks, clicked) = mpsc::channel();
    if !is_quiet {
        let _ = clicks.send("open".to_string());
    }
    #[cfg(target_os = "macos")]
    let reopened = clicks.clone();
    let app = tauri::Builder::default()
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let builder = TrayIconBuilder::new().title("FGCD").tooltip(TITLE).show_menu_on_left_click(true);
            // Only macOS shows a text in the menu bar.
            #[cfg(not(target_os = "macos"))]
            let builder = builder.icon(app.default_window_icon().expect("the bundle has an icon").clone());
            let menu_clicks = clicks.clone();
            let tray = builder
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "quit" => app.exit(0),
                    id => {
                        let _ = menu_clicks.send(id.to_string());
                    }
                })
                .build(app)?;
            let app = app.handle().clone();
            std::thread::spawn(move || Tray::new(app, tray, data_dir, clicks).run(&clicked));
            Ok(())
        })
        .build(context)
        .expect("the app starts");
    app.run(move |_, event| match event {
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        // shortcut: only macOS says so when a running app is opened again; elsewhere the second one just exits.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let _ = reopened.send("open".into());
        }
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
    start_at_login: bool,
    child: Option<Running>,
    /// Stores whose sign-in the main window asked for while a process ran.
    sign_ins: Vec<String>,
    /// Auto-claim was switched on in the main window: a quiet run, once nothing else runs.
    is_check_asked: bool,
    clicks: Sender<String>,
    window: Option<Window>,
    last_scheduled: Option<u64>,
    did_last_read_fail: bool,
    shown: Option<View>,
}

struct Running {
    process: Child,
    args: Vec<String>,
    what: &'static str,
    /// By the user, who is told when it fails; a scheduled run stays quiet.
    is_clicked: bool,
}

/// The main window's process. It closes when this end of its pipe does, so when the tray app quits.
struct Window {
    process: Child,
    told: Option<State>,
}

impl Window {
    fn tell(&mut self, line: &str) {
        if let Some(stdin) = &mut self.process.stdin {
            let _ = writeln!(stdin, "{line}");
        }
    }
}

impl Tray {
    fn new(app: AppHandle, tray: TrayIcon, data_dir: PathBuf, clicks: Sender<String>) -> Tray {
        let settings = std::fs::read_to_string(data_dir.join("tray.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let start_at_login = autostart::is_on(&app.config().identifier);
        // As if a read had failed: the first one that does is shown at once, or there would be no menu.
        let did_last_read_fail = true;
        Tray {
            app,
            tray,
            data_dir,
            settings,
            start_at_login,
            child: None,
            sign_ins: Vec::new(),
            is_check_asked: false,
            clicks,
            window: None,
            last_scheduled: None,
            did_last_read_fail,
            shown: None,
        }
    }

    fn run(mut self, clicked: &Receiver<String>) {
        loop {
            self.tick();
            match clicked.recv_timeout(if self.window.is_some() { WINDOW_TICK } else { TICK }) {
                Ok(id) => self.click(&id),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn tick(&mut self) {
        if let Some(child) = &mut self.child
            && let Some(status) = child.process.try_wait().transpose()
        {
            let notice = status.ok().and_then(|status| failure_notice(child.what, status.code()));
            if let Some(body) = notice.filter(|_| child.is_clicked) {
                notify::show(TITLE, body);
            }
            self.child = None;
        }
        self.update_window();
        if self.child.is_none() && !self.sign_ins.is_empty() {
            let store = self.sign_ins.remove(0);
            self.sign_in(&store);
            self.update_window();
        }
        // The file is read again at the next tick, since it may only be being replaced; no run is started without it.
        let storage = match Storage::open(self.data_dir.join("storage.json")) {
            Ok(storage) => storage,
            Err(error) => {
                eprintln!("fgcd: cannot read storage.json: {error}");
                if std::mem::replace(&mut self.did_last_read_fail, true) {
                    self.draw(unreadable_view());
                }
                return;
            }
        };
        self.did_last_read_fail = false;
        let now = now_ms();
        let alarms = schedule::alarms(storage.get(ALARMS_KEY));
        // utils/scheduling.ts, isActive.
        let is_active = *storage.get(ACTIVE_KEY) != false;
        let at_start_only = *storage.get("local:claimFrequency") == "browser_start";
        let is_due = schedule::is_run_due(&alarms, at_start_only, self.last_scheduled, now);
        if is_active && self.child.is_none() && (std::mem::take(&mut self.is_check_asked) || is_due) {
            self.start_scheduled(storage.get(INSTALLED_KEY).is_null());
            self.update_window();
        }
        let mut pending = read_pending(&self.data_dir);
        // Only in this copy: the next claim run records it.
        pending.expire(now);
        // A run going on may be about to settle it.
        if self.child.is_none()
            && let Some(body) = flow::notice(&pending, &mut self.settings.told, notify::is_user_present(), now)
        {
            self.save_settings();
            notify::show(TITLE, &body);
        }
        let running = self.child.as_ref().map(|child| child.what);
        let waiting: Vec<(&str, &str)> =
            pending.games.iter().map(|(key, game)| (key.as_str(), game.title.as_str())).collect();
        self.draw(view(&storage, running, &waiting, is_active, self.start_at_login));
    }

    fn draw(&mut self, view: View) {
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
            "open" => self.open_window(),
            "claim" => self.start(&["claim"], CLAIMING, true),
            // The main window's buttons and switches.
            "retry-epic" => self.start(&["claim", "--epic"], CLAIMING, true),
            // Upstream then decides whether a check is due.
            "check" => self.is_check_asked = true,
            "automatic" => {
                let is_active = self.shown.as_ref().is_some_and(|view| view.automatic);
                let stored = Storage::open(self.data_dir.join("storage.json"))
                    .and_then(|mut storage| storage.set(ACTIVE_KEY, (!is_active).into()));
                if let Err(error) = stored {
                    notify::show(TITLE, &format!("Claim automatically was not changed: {error}."));
                }
            }
            "login" => {
                let id = &self.app.config().identifier;
                if let Err(error) = autostart::set(!self.start_at_login, id) {
                    notify::show(TITLE, &format!("Start at login was not changed: {error}."));
                }
                self.start_at_login = autostart::is_on(id);
            }
            id => {
                if let Some(store) = id.strip_prefix("signin-") {
                    self.sign_in(store);
                } else if let Some(store) = id.strip_prefix("visit-") {
                    self.start(&["open", store], STORE, true);
                } else if let Some((platform, link)) = id.strip_prefix("listed ").and_then(|game| game.rsplit_once(' ')) {
                    self.start(&["claim", "--listed", platform, link], CLAIMING, true);
                } else if let Some(index) = id.strip_prefix("claim-") {
                    let game = index.parse().ok().and_then(|index: usize| self.shown.as_ref()?.waiting.get(index).cloned());
                    if let Some((_, page)) = game {
                        self.start(&["claim", &page], CLAIMING, true);
                    }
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
        // The window hears after each of its clicks what became of it.
        if let Some(window) = &mut self.window {
            window.told = None;
        }
    }

    fn sign_in(&mut self, store: &str) {
        let args = ["signin", store];
        match &self.child {
            None => self.start(&args, SIGN_IN, true),
            Some(child) if child.args == args => notify::show(TITLE, "That sign-in window is already open."),
            Some(child) => {
                let ending = if [SIGN_IN, STORE].contains(&child.what) { "the open one is closed" } else { "the current run is over" };
                notify::show(TITLE, &format!("The sign-in window will open when {ending}."));
                if !self.sign_ins.iter().any(|waiting| waiting == store) {
                    self.sign_ins.push(store.into());
                }
            }
        }
    }

    /// `is_first`: upstream claims nothing in its first run.
    fn start_scheduled(&mut self, is_first: bool) {
        self.last_scheduled = Some(now_ms());
        self.start(&["claim", "--scheduled"], if is_first { "Looking up the games" } else { CLAIMING }, false);
    }

    fn open_window(&mut self) {
        // It may just have been closed.
        self.update_window();
        if let Some(window) = &mut self.window {
            return window.tell(window::SHOW);
        }
        let spawned = std::env::current_exe()
            .and_then(|exe| Command::new(exe).arg("window").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn());
        match spawned {
            Ok(mut process) => {
                let output = process.stdout.take().expect("its output is piped");
                let clicks = self.clicks.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(output).lines().map_while(Result::ok) {
                        let _ = clicks.send(line);
                    }
                });
                self.window = Some(Window { process, told: None });
            }
            Err(error) => notify::show(TITLE, &format!("The window did not open: {error}.")),
        }
    }

    fn update_window(&mut self) {
        let Some(window) = &mut self.window else {
            return;
        };
        if let Ok(Some(status)) = window.process.try_wait() {
            if !status.success() {
                notify::show(TITLE, "The window closed because of an error.");
            }
            self.window = None;
            return;
        }
        let what = self.child.as_ref().map(|child| child.what);
        // The first look-up too, or upstream's popup would offer a claim that is then refused.
        let state = State { is_busy: what.is_some(), is_claiming: what.is_some_and(|what| ![SIGN_IN, STORE].contains(&what)) };
        if window.told != Some(state) {
            window.tell(&serde_json::to_string(&state).expect("the state serializes"));
            window.told = Some(state);
        }
    }

    fn start(&mut self, args: &[&str], what: &'static str, is_clicked: bool) {
        if self.child.is_some() {
            return;
        }
        let spawned = std::env::current_exe().and_then(|exe| {
            let mut command = Command::new(exe);
            // launchd, which starts FGCD at login, kills what is left of its process group when it quits. In a group
            // of its own a claim run gets to finish its checkout.
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
            command.args(args).spawn()
        });
        match spawned {
            Ok(process) => {
                let args = args.iter().map(|arg| arg.to_string()).collect();
                self.child = Some(Running { process, args, what, is_clicked });
            }
            Err(error) => {
                eprintln!("fgcd: cannot start {args:?}: {error}");
                if is_clicked {
                    notify::show(TITLE, &format!("FGCD could not start it: {error}."));
                }
            }
        }
    }

    fn save_settings(&self) {
        let text = serde_json::to_string_pretty(&self.settings).expect("the settings serialize");
        if let Err(error) = write_private(&self.data_dir.join("tray.json"), &text) {
            eprintln!("fgcd: could not save the settings: {error}");
        }
    }
}

/// What to tell the user about a process they started.
fn failure_notice(what: &str, code: Option<i32>) -> Option<&'static str> {
    Some(match code {
        Some(0) => return None,
        Some(EXIT_BUSY) => "A claim run or a store window is already open.",
        // It leaves its reason in storage when it can.
        Some(1) if what == CLAIMING => "The claim run did not finish. See \"Last run\" in FGCD's menu.",
        _ if what == CLAIMING => "The claim run stopped unexpectedly.",
        _ => "The store window closed because of an error.",
    })
}

fn unreadable_view() -> View {
    let status = vec!["Cannot read storage.json, so nothing is claimed".into()];
    View { status, is_unreadable: true, needs_user: true, ..View::default() }
}

/// utils/platformToggles.ts, resolvePlatformToggles: unset, Epic and Steam are on and the others off.
fn is_switched_on(store: &Store, storage: &Storage) -> bool {
    let toggle = storage.get(&format!("local:{}", store.toggles[0]));
    if ["epic", "steam"].contains(&store.id.as_str()) { *toggle != false } else { *toggle == true }
}

fn view(storage: &Storage, running: Option<&str>, waiting: &[(&str, &str)], automatic: bool, start_at_login: bool) -> View {
    let last_run = storage.get(LAST_RUN_KEY)["summary"].as_str();
    let mut status = vec![match (running, last_run) {
        (Some(what), _) => format!("{what}…"),
        (None, Some(summary)) => format!("Last run: {summary}"),
        (None, None) => "No run yet".into(),
    }];
    if !waiting.is_empty() {
        let titles: Vec<&str> = waiting.iter().map(|(_, title)| *title).collect();
        status.push(format!("Needs you: {}", titles.join(", ")));
    }
    let signed_in: Vec<Option<bool>> =
        UPSTREAM.stores.iter().map(|store| storage.get(&format!("local:{}", store.login_key)).as_bool()).collect();
    // utils/runResult.ts, storeNeedsYou: a store that is on is signed out, or its check or claim met a problem.
    let has_problem = *storage.get(BADGE_KEY) == "!";
    // Not from the badge alone, which the main window clears when it opens. During a run, whose badge is "…" until it
    // tells a problem, only then: before that it may still renew Epic's sign-in.
    let signed_out: Vec<&str> = UPSTREAM
        .stores
        .iter()
        .zip(&signed_in)
        .filter(|(store, signed_in)| (running.is_none() || has_problem) && **signed_in == Some(false) && is_switched_on(store, storage))
        .map(|(store, _)| store.platform.as_str())
        .collect();
    if !signed_out.is_empty() {
        status.push(format!("Signed out, choose Sign in: {}", signed_out.join(", ")));
    } else if has_problem && waiting.is_empty() {
        status.push("The last run met a problem with a store".into());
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
        is_unreadable: false,
        needs_user: !waiting.is_empty() || !signed_out.is_empty() || has_problem,
        is_busy: running.is_some(),
        signed_in,
        waiting: waiting
            .iter()
            .map(|(key, title)| (shorten(title), format!("https://store.epicgames.com/en-US/{key}")))
            .collect(),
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
    if view.is_unreadable {
        return menu.separator().text("quit", "Quit").build();
    }
    let mut sign_in = SubmenuBuilder::new(app, "Sign in");
    let mut visit = SubmenuBuilder::new(app, "Open store");
    for (store, signed_in) in UPSTREAM.stores.iter().zip(&view.signed_in) {
        let state = match signed_in {
            Some(true) => " (signed in)",
            Some(false) => " (signed out)",
            None => "",
        };
        let id = format!("signin-{}", store.id);
        sign_in = sign_in.item(&MenuItemBuilder::with_id(id, format!("{}{state}", store.platform)).enabled(!view.is_busy).build(app)?);
        let id = format!("visit-{}", store.id);
        visit = visit.item(&MenuItemBuilder::with_id(id, &store.platform).enabled(!view.is_busy).build(app)?);
    }
    menu = menu
        .separator()
        .text("open", "Open FGCD")
        .item(&MenuItemBuilder::with_id("claim", "Claim now").enabled(!view.is_busy).build(app)?);
    for (index, (title, _)) in view.waiting.iter().enumerate() {
        let item = MenuItemBuilder::with_id(format!("claim-{index}"), format!("Claim {title}"));
        menu = menu.item(&item.enabled(!view.is_busy).build(app)?);
    }
    menu = menu.item(&sign_in.build()?).item(&visit.build()?);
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

/// `page` is an https address, checked by the caller.
pub fn open_in_browser(page: &str) {
    #[cfg(target_os = "macos")]
    let command = Command::new("/usr/bin/open").arg(page).status();
    #[cfg(target_os = "windows")]
    let command = Command::new("rundll32").args(["url.dll,FileProtocolHandler", page]).status();
    #[cfg(target_os = "linux")]
    // Not waited for: where it starts the browser itself, it ends with the browser. That one must not write to the
    // tray's pipe, which the main window has as its output.
    let command = Command::new("xdg-open").arg(page).stdin(Stdio::null()).stdout(Stdio::null()).spawn();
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
        let busy = view(&storage, Some("Claiming"), &[("p/b", "B")], true, false);
        assert_eq!(busy.status, ["Claiming…", "Needs you: B"]);
        assert_eq!(busy.waiting, [("B".into(), "https://store.epicgames.com/en-US/p/b".into())]);
        assert_eq!(crate::upstream::epic_product_key(&busy.waiting[0].1).as_deref(), Some("p/b"));
        assert!(busy.needs_user && busy.is_busy);
        assert_eq!(shorten(&"é".repeat(200)).chars().count(), MAX_STATUS_CHARS + 1);
    }

    #[test]
    fn the_menu_says_why_a_store_needs_the_user() {
        let status = |values: &[(&str, Value)], waiting: &[(&str, &str)]| {
            let view = view(&storage(values), None, waiting, true, false);
            assert!(view.needs_user);
            view.status[1..].to_vec()
        };
        let badge = (BADGE_KEY, json!("!"));
        let signed_out = [
            ("local:epicLoggedIn", json!(false)),
            ("local:steamLoggedIn", json!(false)),
            ("local:steamCheck", json!(false)),
            ("local:gogLoggedIn", json!(false)),
            ("local:indieGalaLoggedIn", json!(false)),
            ("local:indieGalaCheck", json!(true)),
        ];
        assert_eq!(status(&signed_out, &[]), ["Signed out, choose Sign in: Epic Games, IndieGala"]);
        let only_badge = [badge];
        assert_eq!(status(&only_badge, &[]), ["The last run met a problem with a store"]);
        assert_eq!(status(&only_badge, &[("p/b", "B")]), ["Needs you: B"]);
    }

    #[test]
    fn signed_out_is_said_during_a_run_once_it_told_a_problem() {
        let mut storage = storage(&[("local:epicLoggedIn", json!(false))]);
        assert!(view(&storage, None, &[], true, false).needs_user);
        storage.set(BADGE_KEY, json!("…")).unwrap();
        let busy = view(&storage, Some(CLAIMING), &[], true, false);
        assert_eq!(busy.status, ["Claiming…"]);
        assert_eq!(busy.signed_in[0], Some(false));
        assert!(!busy.needs_user);
        storage.set(BADGE_KEY, json!("!")).unwrap();
        let told = view(&storage, Some(CLAIMING), &[], true, false);
        assert_eq!(told.status, ["Claiming…", "Signed out, choose Sign in: Epic Games"]);
        assert!(told.needs_user);
    }

    #[test]
    fn a_process_the_user_started_fails_out_loud() {
        assert_eq!(failure_notice(CLAIMING, Some(0)), None);
        assert!(failure_notice(CLAIMING, Some(EXIT_BUSY)).unwrap().contains("already open"));
        assert!(failure_notice(CLAIMING, Some(1)).unwrap().contains("Last run"));
        assert!(failure_notice(CLAIMING, None).unwrap().contains("unexpectedly"));
        assert!(failure_notice(SIGN_IN, Some(1)).unwrap().contains("store window"));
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
