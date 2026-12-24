//! The tray app: Rust only, no webview. It starts `fgcd claim`, `fgcd signin` and `fgcd open` as processes of their own, one at a
//! time, by the user's click or the schedule, and shows what they left in storage. The main window (`fgcd window`) is
//! one more process, which asks for the same things over its standard output.

mod menu;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, RunEvent};

use crate::attempts::{Event, Log, now_ms};
use crate::claim::link;
use crate::flow::{self, Pending, Told};
use crate::notify::{GIFT_BOX, Notice, in_menu};
use crate::schedule::{self, ALARMS_KEY};
use crate::storage::{INSTALLED_KEY, LAST_RUN_KEY, Storage, is_damaged, set_aside, write_private};
use crate::window::{IS_CLAIMING_KEY, State, Word, finished_text};
use crate::{EXIT_BUSY, autostart, notify, sessions, update};
pub use menu::signed_out;
use menu::{Own, View};

/// Short, so a run missed asleep starts soon after waking; the wall clock is compared each time.
const TICK: Duration = Duration::from_secs(5);
/// While the main window shows whether a run is going.
const WINDOW_TICK: Duration = Duration::from_secs(1);
/// Between two looks at whether notifications are allowed, and after one that could not be shown.
const NOTICE_REST: Duration = Duration::from_secs(60);
const ACTIVE_KEY: &str = "local:active";
const TITLE: &str = "Free Game Claimer Desktop";
const CLAIMING: &str = "Claiming";
const SIGN_IN: &str = "Sign-in window open";
const STORE: &str = "Store window open";
const UPDATING: &str = "Updating FGCD";
const OFFLINE: &str = "This computer is offline. Try again when it has internet.";
pub const MOVED: &str = "FGCD was moved. Quit it and open it again.";
#[cfg(target_os = "macos")]
const NOT_INSTALLED: &str = "A new version is out but could not be installed. Is FGCD in your Applications folder? You can also \
    download it from github.com/leow427/Free-Game-Claimer-Desktop/releases.";
#[cfg(not(target_os = "macos"))]
const NOT_INSTALLED: &str = "A new version is out but could not be installed. You can download it from \
    github.com/leow427/Free-Game-Claimer-Desktop/releases.";
/// Left by a second start for the running FGCD.
const OPEN_REQUEST: &str = "open.request";
/// Left for the open sign-in window, to come to the front.
pub const SIGN_IN_REQUEST: &str = "signin.request";
/// Between two looks for it: soon enough for a double-click to feel answered.
#[cfg(not(target_os = "macos"))]
const REQUEST_TICK: Duration = Duration::from_millis(500);
/// A click that only has the "!" beside the gift box shown again.
#[cfg(target_os = "linux")]
const MARK_AGAIN: &str = "mark-again";
/// Tells the start after an update, which is quiet as at login and waits for the old version to end.
pub const UPDATED_FLAG: &str = "--updated";

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    told: Told,
    /// Kept, so that a version that turns out not to be newer cannot restart FGCD over and over.
    #[serde(default)]
    looked_for_update: Option<u64>,
    /// FGCD has turned Start at login on, or the user chose. So it is in a file from before FGCD did that.
    #[serde(default = "yes")]
    is_login_settled: bool,
}

fn yes() -> bool {
    true
}

impl Settings {
    /// `text`: tray.json's, or none for a new user. A damaged one may have said that Start at login is off.
    fn parse(text: Option<&str>) -> Settings {
        let known = Settings { is_login_settled: true, ..Settings::default() };
        text.map_or_else(Settings::default, |text| serde_json::from_str(text).unwrap_or(known))
    }

    fn read(path: &Path) -> Settings {
        match std::fs::read_to_string(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::parse(None),
            text => Settings::parse(Some(&text.unwrap_or_default())),
        }
    }
}

/// The user opened FGCD again while it runs: the running one is to show its window. macOS tells that one itself
/// (`RunEvent::Reopen`).
pub fn ask_to_open(data_dir: &Path) {
    if cfg!(not(target_os = "macos"))
        && let Err(error) = write_private(&data_dir.join(OPEN_REQUEST), "")
    {
        eprintln!("fgcd: cannot ask the running FGCD to open its window: {error}");
    }
}

/// Whether there was the request of that name; it counts once.
pub fn take_request(data_dir: &Path, name: &str) -> bool {
    std::fs::remove_file(data_dir.join(name)).is_ok()
}

/// Whether this start opens the window: a quiet one only if the user opened FGCD while an update was replacing the old one.
fn is_window_wanted(is_quiet: bool, data_dir: &Path) -> bool {
    let is_asked = take_request(data_dir, OPEN_REQUEST);
    is_asked || !is_quiet
}

/// `is_quiet`: started at login or after an update, so no window opens.
pub fn run(context: tauri::Context, data_dir: &Path, mut log: Log, is_quiet: bool) {
    log.trim();
    log.record(&Event::AppStarted { version: env!("CARGO_PKG_VERSION").into() });
    sessions::check(&context.config().identifier, data_dir);
    #[cfg(not(target_os = "macos"))]
    update::clean_up(data_dir);
    let data_dir = data_dir.to_path_buf();
    let (clicks, clicked) = mpsc::channel();
    if is_window_wanted(is_quiet, &data_dir) {
        let _ = clicks.send("open".to_string());
    }
    #[cfg(not(target_os = "macos"))]
    {
        notify::open_on_click(clicks.clone());
        let (data_dir, clicks) = (data_dir.clone(), clicks.clone());
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(REQUEST_TICK);
                if take_request(&data_dir, OPEN_REQUEST) && clicks.send("open".into()).is_err() {
                    return;
                }
            }
        });
    }
    // Ubuntu's panel misses a "!" that comes before it has taken in the icon, as after a login.
    #[cfg(target_os = "linux")]
    {
        let clicks = clicks.clone();
        std::thread::spawn(move || {
            for seconds in [5, 25] {
                std::thread::sleep(Duration::from_secs(seconds));
                let _ = clicks.send(MARK_AGAIN.into());
            }
        });
    }
    // Set by the tray's thread. The new version starts only at the very end, since this one cannot end while its menu is
    // open, and Quit there still means quit.
    let is_restarting = Arc::new(AtomicBool::new(false));
    let (restart, quit) = (is_restarting.clone(), is_restarting.clone());
    #[cfg(target_os = "macos")]
    let reopened = clicks.clone();
    let app = tauri::Builder::default()
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let builder = TrayIconBuilder::new().tooltip(TITLE).show_menu_on_left_click(cfg!(not(target_os = "windows")));
            // One color, which macOS picks to suit the menu bar.
            #[cfg(target_os = "macos")]
            let builder = builder.icon_templated(tauri::include_image!("icons/tray.png"));
            #[cfg(not(target_os = "macos"))]
            let builder = builder.icon(app.default_window_icon().expect("the bundle has an icon").clone());
            let menu_clicks = clicks.clone();
            #[cfg(target_os = "windows")]
            let builder = {
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
                let clicks = clicks.clone();
                builder.on_tray_icon_event(move |_, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        let _ = clicks.send("open".into());
                    }
                })
            };
            let tray = builder
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "quit" => {
                        quit.store(false, Ordering::Relaxed);
                        app.exit(0)
                    }
                    id => {
                        let _ = menu_clicks.send(id.to_string());
                    }
                })
                .build(app)?;
            let app = app.handle().clone();
            std::thread::spawn(move || {
                let tray_app = app.clone();
                let run = move || Tray::new(tray_app, tray, data_dir, clicks, restart).run(&clicked);
                // An icon without its thread would do nothing.
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err() {
                    app.exit(1);
                }
            });
            Ok(())
        })
        .build(context)
        .expect("the app starts");
    app.run(move |_, event| match event {
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let _ = reopened.send("open".into());
        }
        // A claim run still going ends by itself: stopping it could cut a checkout short.
        RunEvent::Exit => {
            log.record(&Event::AppQuit);
            if is_restarting.load(Ordering::Relaxed) {
                start_new_version();
            }
        }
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
    /// A newer version is in place, to be started once nothing is open.
    is_updated: bool,
    /// Tells the end of this process to start the new version.
    is_restarting: Arc<AtomicBool>,
    /// Of storage.json, in a row.
    failed_reads: u32,
    is_unreadable_told: bool,
    /// The app is no longer where it was started.
    is_moved: bool,
    is_moved_told: bool,
    are_notices_allowed: bool,
    /// Not the opposite: macOS may not have asked the user yet.
    are_notices_denied: bool,
    did_notice_fail: bool,
    /// When the three above were last set anew.
    notices_looked_at: Option<Instant>,
    /// The wall clock and `Instant` at the last tick.
    last_tick: (u64, Instant),
    /// None: no sleep since the start.
    woke_at: Option<Instant>,
    /// Since when a run is due and there is no network.
    offline_since: Option<Instant>,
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
    /// The word that asked it to come to the front, until it says that it is there: it may be closing.
    wanted: Option<Word>,
}

impl Window {
    fn tell(&mut self, word: &Word) {
        if let Some(stdin) = &mut self.process.stdin {
            let _ = writeln!(stdin, "{}", serde_json::to_string(word).expect("the word serializes"));
        }
    }
}

impl Tray {
    fn new(app: AppHandle, tray: TrayIcon, data_dir: PathBuf, clicks: Sender<String>, is_restarting: Arc<AtomicBool>) -> Tray {
        let settings = Settings::read(&data_dir.join("tray.json"));
        let start_at_login = autostart::is_on(&app.config().identifier);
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
            is_updated: false,
            is_restarting,
            failed_reads: 0,
            is_unreadable_told: false,
            is_moved: false,
            is_moved_told: false,
            are_notices_allowed: true,
            are_notices_denied: false,
            did_notice_fail: false,
            notices_looked_at: None,
            last_tick: (now_ms(), Instant::now()),
            woke_at: None,
            offline_since: None,
            shown: None,
        }
    }

    fn run(mut self, clicked: &Receiver<String>) {
        self.start_at_login_by_default();
        loop {
            self.tick();
            match clicked.recv_timeout(if self.window.is_some() { WINDOW_TICK } else { TICK }) {
                Ok(id) => self.click(&id),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Once, for a new user. Where it cannot be, as on the disk image FGCD came on, the next start tries again.
    /// shortcut: an app moved after that is no longer started, keep the user's wish if people move theirs.
    fn start_at_login_by_default(&mut self) {
        if self.settings.is_login_settled || !autostart::is_by_default() {
            return;
        }
        match self.set_start_at_login(true) {
            Ok(()) => self.save_settings(),
            Err(error) => eprintln!("fgcd: cannot turn on Start at login: {error}"),
        }
    }

    fn set_start_at_login(&mut self, on: bool) -> std::io::Result<()> {
        let id = &self.app.config().identifier;
        let result = autostart::set(on, id);
        self.start_at_login = autostart::is_on(id);
        self.settings.is_login_settled |= result.is_ok();
        result
    }

    fn tick(&mut self) {
        let now = now_ms();
        self.look_at_the_clocks(now);
        if self.notices_looked_at.is_none_or(|at| at.elapsed() >= NOTICE_REST) {
            self.are_notices_allowed = notify::is_allowed();
            self.are_notices_denied = notify::is_denied();
            self.did_notice_fail = false;
            self.notices_looked_at = Some(Instant::now());
        }
        if let Some(child) = &mut self.child
            && let Some(status) = child.process.try_wait().transpose()
        {
            let code = status.ok().and_then(|status| status.code());
            let is_clicked = child.is_clicked;
            let is_done = is_clicked && is_claim_run(child.what) && code == Some(0);
            if child.what == UPDATING {
                self.settings.looked_for_update = self.settings.looked_for_update.map(|at| update::counts_from(code, at));
                self.save_settings();
                self.is_updated = code == Some(update::EXIT_UPDATED);
                if code == Some(update::EXIT_NOT_INSTALLED) {
                    self.show_unasked(&Notice::new(TITLE, NOT_INSTALLED));
                }
            } else if let Some(body) = failure_notice(child.what, code).filter(|_| is_clicked) {
                notify::show(TITLE, &body);
            }
            self.child = None;
            if is_done {
                // It may just have been closed, and would then tell nobody.
                self.update_window();
                match &mut self.window {
                    Some(window) => window.tell(&Word::Finished),
                    None => self.tell_last_run(),
                }
            }
            // Now they know what FGCD is.
            #[cfg(target_os = "macos")]
            if is_clicked {
                notify::ask_permission();
            }
        }
        self.update_window();
        if self.child.is_none() && !self.sign_ins.is_empty() {
            let store = self.sign_ins.remove(0);
            self.sign_in(&store);
            self.update_window();
        }
        // The file is read again at the next tick, since it may only be being replaced; no claim run is started without it.
        let storage = match Storage::open(self.data_dir.join("storage.json")) {
            Ok(storage) => storage,
            Err(error) => {
                eprintln!("fgcd: cannot read storage.json: {error}");
                self.failed_reads += 1;
                if self.failed_reads > 1 {
                    let is_damaged = is_damaged(&self.data_dir.join("storage.json"));
                    self.draw(menu::unreadable_view(self.is_claiming(), is_damaged));
                    if !self.is_unreadable_told && notify::is_user_present() {
                        self.is_unreadable_told = self.show_unasked(&unreadable_notice(is_damaged));
                    }
                    // It needs nothing from the file, and may bring the FGCD that can read it.
                    self.update_fgcd(now);
                }
                return;
            }
        };
        self.failed_reads = 0;
        let alarms = schedule::alarms(storage.get(ALARMS_KEY));
        // utils/scheduling.ts, isActive.
        let is_active = *storage.get(ACTIVE_KEY) != false;
        let is_due = schedule::is_run_due(&alarms, schedule::is_at_start_only(&storage), self.last_scheduled, now);
        if !is_due {
            self.offline_since = None;
        }
        if is_active && self.child.is_none() {
            let is_asked = std::mem::take(&mut self.is_check_asked);
            if is_asked || (is_due && self.may_start_due_run()) {
                self.start_scheduled(storage.get(INSTALLED_KEY).is_null());
                self.update_window();
            }
        }
        // Only now, after what the user asked for meanwhile: the new version would know nothing of it.
        self.update_fgcd(now);
        let mut pending = Pending::read(&self.data_dir);
        // Only in this copy: the next claim run records it.
        pending.expire(now);
        // A run going on may be about to settle it.
        if self.child.is_none() {
            let is_user_present = notify::is_user_present();
            self.tell(|told| flow::notice(&pending, told, is_user_present, now));
            let needs_link = link::page(&storage).is_some();
            self.tell(|told| flow::is_link_notice_due(needs_link, told, is_user_present).then(link_notice));
            let signed_out = menu::signed_out(&storage);
            self.tell(|told| flow::signed_out_notice(&signed_out, told, is_user_present));
            let codes = menu::games_with_codes(&storage);
            self.tell(|told| flow::code_notice(&codes, told, is_user_present));
        }
        let running = self.child.as_ref().map(|child| child.what);
        let waiting: Vec<(&str, &str)> =
            pending.games.iter().map(|(key, game)| (key.as_str(), game.title.as_str())).collect();
        let own = Own {
            automatic: is_active,
            start_at_login: self.start_at_login,
            is_moved: self.is_moved,
            is_muted: self.are_notices_denied,
            is_online: schedule::is_online(),
            now,
        };
        self.draw(menu::view(&storage, running, &waiting, &own));
    }

    fn look_at_the_clocks(&mut self, now: u64) {
        let (last_now, last_instant) = std::mem::replace(&mut self.last_tick, (now, Instant::now()));
        if schedule::has_slept(Duration::from_millis(now.saturating_sub(last_now)), last_instant.elapsed()) {
            self.woke_at = Some(Instant::now());
        }
    }

    fn may_start_due_run(&mut self) -> bool {
        let is_online = schedule::is_online();
        let held_for = if is_online {
            self.offline_since = None;
            Duration::ZERO
        } else {
            self.offline_since.get_or_insert_with(Instant::now).elapsed()
        };
        schedule::may_start(false, self.woke_at.map(|at| at.elapsed()), is_online, held_for)
    }

    /// Restarts FGCD once a newer version is in place, or looks for one when that is due.
    fn update_fgcd(&mut self, now: u64) {
        if self.child.is_some() || self.window.is_some() {
            return;
        }
        if self.is_updated || update::is_replaced() {
            self.is_updated = false;
            self.is_restarting.store(true, Ordering::Relaxed);
            self.app.exit(0);
        } else if update::is_installed()
            && update::is_check_due(self.settings.looked_for_update, now)
            && schedule::may_start(false, self.woke_at.map(|at| at.elapsed()), schedule::is_online(), Duration::ZERO)
        {
            self.settings.looked_for_update = Some(now);
            self.save_settings();
            self.start(&["update"], UPDATING, false);
        }
    }

    fn is_claiming(&self) -> bool {
        self.child.as_ref().is_some_and(|child| is_claim_run(child.what))
    }

    /// For what the user did not just ask for. Gives whether it was shown; after one that was not, none is tried for a while.
    fn show_unasked(&mut self, notice: &Notice) -> bool {
        if !self.are_notices_allowed || self.did_notice_fail {
            return false;
        }
        let is_shown = notify::try_show(&notice.title, &notice.body);
        self.did_notice_fail = !is_shown;
        is_shown
    }

    fn tell(&mut self, notice: impl FnOnce(&mut Told) -> Option<Notice>) {
        let mut told = self.settings.told.clone();
        if flow::tell(&mut told, notice, |notice| self.show_unasked(notice)) {
            self.settings.told = told;
            self.save_settings();
        }
    }

    fn draw(&mut self, view: View) {
        if self.shown.as_ref() != Some(&view) {
            self.show_mark(view.needs_user);
            match menu::build_menu(&self.app, &view) {
                Ok(menu) => {
                    let _ = self.tray.set_menu(Some(menu));
                }
                Err(error) => eprintln!("fgcd: cannot build the menu: {error}"),
            }
            self.shown = Some(view);
        }
    }

    /// Beside the gift box. Windows has no place for a text.
    fn show_mark(&self, needs_user: bool) {
        let _ = self.tray.set_title(needs_user.then_some("!"));
    }

    fn click(&mut self, id: &str) {
        match id {
            #[cfg(target_os = "linux")]
            MARK_AGAIN => {
                // The panel is told only of a change.
                self.show_mark(false);
                self.show_mark(self.shown.as_ref().is_some_and(|view| view.needs_user));
                // Not the menu, which may be open.
                return;
            }
            "open" | menu::REPORT => self.open_window(word_for(id)),
            // The main window's answer to `Word::Show` and `Word::Report`.
            "shown" => {
                if let Some(window) = &mut self.window {
                    window.wanted = None;
                }
                return;
            }
            "claim" => self.start(&["claim"], CLAIMING, true),
            // The main window's answer to `Word::Finished` while something covers it.
            "unseen" => self.tell_last_run(),
            // The main window's buttons and switches.
            "retry-epic" => self.start(&["claim", "--epic"], CLAIMING, true),
            // Upstream then decides whether a check is due.
            "check" => {
                let storage = Storage::open(self.data_dir.join("storage.json"));
                let is_looking = storage.is_ok_and(|storage| *storage.get(IS_CLAIMING_KEY) == true);
                self.is_check_asked = !self.child.as_ref().is_some_and(|child| is_check(&child.args, is_looking));
            }
            // Opens on the offer's page while the link is needed.
            "link-epic" => self.start(&["open", "prime"], STORE, true),
            "automatic" => {
                let is_active = self.shown.as_ref().is_some_and(|view| view.automatic);
                let stored = Storage::open(self.data_dir.join("storage.json"))
                    .and_then(|mut storage| storage.set(ACTIVE_KEY, (!is_active).into()));
                if let Err(error) = stored {
                    notify::show(TITLE, &format!("Claim automatically was not changed: {error}."));
                }
            }
            // Only macOS has such a switch FGCD knows of.
            "notifications" => open_in_browser(&format!(
                "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={}",
                self.app.config().identifier
            )),
            "start-anew" => {
                match set_aside(&self.data_dir.join("storage.json")) {
                    Ok(()) => self.open_window(Word::Show),
                    Err(error) => notify::show(TITLE, &format!("The settings file could not be put aside: {error}.")),
                }
            }
            // The menu's, and the main window's switch.
            "login" | "login-on" | "login-off" => {
                let on = if id == "login" { !self.start_at_login } else { id == "login-on" };
                match self.set_start_at_login(on) {
                    Ok(()) => self.save_settings(),
                    Err(error) => self.answer(&format!("Start at login was not changed: {error}.")),
                }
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
            Some(child) if child.args == args => {
                self.answer("That sign-in window is already open.");
                // It comes over the main window, which has just come to the front with that.
                if let Err(error) = write_private(&self.data_dir.join(SIGN_IN_REQUEST), "") {
                    eprintln!("fgcd: cannot ask the sign-in window to come to the front: {error}");
                }
            }
            Some(child) => {
                let ending = if [SIGN_IN, STORE].contains(&child.what) { "the open one is closed" } else { "the current run is over" };
                self.answer(&format!("The sign-in window will open when {ending}."));
                if !self.sign_ins.iter().any(|waiting| waiting == store) {
                    self.sign_ins.push(store.into());
                }
            }
        }
    }

    /// To a click in the main window or the menu. The window shows it if there is one: notifications may be off, or not
    /// allowed yet.
    fn answer(&mut self, text: &str) {
        match &mut self.window {
            Some(window) => window.tell(&Word::Say(text.into())),
            None => notify::show(TITLE, text),
        }
    }

    fn tell_last_run(&self) {
        let storage = Storage::open(self.data_dir.join("storage.json")).ok();
        if let Some(text) = storage.and_then(|storage| finished_text(storage.get(LAST_RUN_KEY))) {
            notify::show(TITLE, &text);
        }
    }

    /// `is_first`: upstream claims nothing in its first run.
    fn start_scheduled(&mut self, is_first: bool) {
        self.last_scheduled = Some(now_ms());
        self.start(&["claim", "--scheduled"], if is_first { "Looking up the games" } else { CLAIMING }, false);
    }

    /// `word`: `Show` or `Report`.
    fn open_window(&mut self, word: Word) {
        // It may just have been closed.
        self.update_window();
        if let Some(window) = &mut self.window {
            window.tell(&word);
            window.wanted = Some(word);
            return;
        }
        // The window would end at once.
        let settings = self.data_dir.join("storage.json");
        if Storage::open(settings.clone()).is_err() {
            let notice = unreadable_notice(is_damaged(&settings));
            self.is_unreadable_told |= notify::try_show(&notice.title, &notice.body);
            return;
        }
        let spawned = update::own_exe()
            .and_then(|exe| Command::new(exe).arg("window").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn());
        self.is_moved = spawned.as_ref().is_err_and(is_app_gone);
        match spawned {
            Ok(mut process) => {
                let output = process.stdout.take().expect("its output is piped");
                let clicks = self.clicks.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(output).lines().map_while(Result::ok) {
                        let _ = clicks.send(line);
                    }
                });
                let mut window = Window { process, told: None, wanted: None };
                // It shows itself once it can.
                if word != Word::Show {
                    window.tell(&word);
                }
                self.window = Some(window);
            }
            Err(_) if self.is_moved => self.is_moved_told |= notify::try_show(TITLE, MOVED),
            Err(error) => notify::show(TITLE, &format!("The window did not open: {error}.")),
        }
    }

    fn update_window(&mut self) {
        let Some(window) = &mut self.window else {
            return;
        };
        if let Ok(Some(status)) = window.process.try_wait() {
            let wanted = window.wanted.take();
            self.window = None;
            if let Some(word) = wanted {
                return self.open_window(word);
            }
            if !status.success() {
                notify::show(TITLE, "The window closed because of an error.");
            }
            // For whoever only looked around; the notice below then comes at a later close.
            #[cfg(target_os = "macos")]
            notify::ask_permission();
            self.tell(|told| {
                flow::is_background_notice_due(status.success(), told, notify::is_user_present()).then(background_notice)
            });
            return;
        }
        let what = self.child.as_ref().map(|child| child.what);
        // The first look-up too, or upstream's popup would offer a claim that is then refused.
        let signing_in = self.child.as_ref().filter(|child| child.what == SIGN_IN).and_then(|child| child.args.last().cloned());
        let state = State { is_busy: what.is_some(), is_claiming: what.is_some_and(is_claim_run), signing_in, starts_at_login: self.start_at_login };
        if window.told.as_ref() != Some(&state) {
            window.tell(&Word::State(state.clone()));
            window.told = Some(state);
        }
    }

    fn start(&mut self, args: &[&str], what: &'static str, is_clicked: bool) {
        if self.child.is_some() {
            return;
        }
        // Each store would have to run out of time first.
        if is_clicked && what == CLAIMING && !schedule::is_online() {
            return self.answer(OFFLINE);
        }
        let spawned = update::own_exe().and_then(|exe| {
            // A claim run gets to finish its checkout when FGCD quits.
            own_group(Command::new(exe).args(args)).spawn()
        });
        self.is_moved = spawned.as_ref().is_err_and(is_app_gone);
        match spawned {
            Ok(process) => {
                let args = args.iter().map(|arg| arg.to_string()).collect();
                self.child = Some(Running { process, args, what, is_clicked });
            }
            Err(error) => {
                eprintln!("fgcd: cannot start {args:?}: {error}");
                if self.is_moved {
                    // A scheduled start fails like this again and again.
                    if is_clicked {
                        self.is_moved_told |= notify::try_show(TITLE, MOVED);
                    } else if !self.is_moved_told {
                        self.is_moved_told = self.show_unasked(&Notice::new(TITLE, MOVED));
                    }
                } else if is_clicked {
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

/// What a click that opens the main window has to tell it.
fn word_for(id: &str) -> Word {
    if id == menu::REPORT { Word::Report } else { Word::Show }
}

/// From the same place. It waits for this process to end.
fn start_new_version() {
    let spawned = update::own_exe().and_then(|exe| own_group(Command::new(exe).arg(UPDATED_FLAG)).spawn());
    if let Err(error) = spawned {
        eprintln!("fgcd: cannot start the new version: {error}");
    }
}

/// launchd, which starts FGCD at login, kills what is left of its process group when it quits.
fn own_group(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    command
}

/// Also the first look-up of the games.
/// Whether a run started with this looks at every store. `is_looking`: upstream is at it. Before that it may still find
/// claiming switched off, and look at nothing.
fn is_check(args: &[String], is_looking: bool) -> bool {
    let is_whole = matches!(args, [claim] if claim == "claim") || matches!(args, [claim, why] if claim == "claim" && why == "--scheduled");
    is_whole && is_looking
}

fn is_claim_run(what: &str) -> bool {
    ![SIGN_IN, STORE, UPDATING].contains(&what)
}

/// Whether a process did not start because the app is no longer where it was started: moved, or on Linux replaced by an update.
fn is_app_gone(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::NotFound
}

fn unreadable_notice(is_damaged: bool) -> Notice {
    let body = if is_damaged {
        format!("{} Its settings file is damaged.", in_menu("Choose \"Start over with empty settings\""))
    } else {
        "It can't read its file storage.json. If a newer FGCD was installed before, install that one again.".into()
    };
    Notice::new("FGCD claims nothing now", body)
}

fn link_notice() -> Notice {
    const CHOICE: &str = "Link your Epic account at Amazon";
    let body = format!("{} Until then Prime Gaming's Epic games can't be claimed.", in_menu(&format!("Choose \"{CHOICE}\"")));
    Notice::new(CHOICE, body)
}

fn background_notice() -> Notice {
    // Some Linux desktops show no icon.
    Notice::new("FGCD keeps running", format!("Click {GIFT_BOX}, or start FGCD again, to open it."))
}

/// What to tell the user about a process they started.
fn failure_notice(what: &str, code: Option<i32>) -> Option<String> {
    Some(match code {
        Some(0) => return None,
        Some(EXIT_BUSY) => "A claim run or a store window is already open.".into(),
        // It leaves its reason in storage when it can.
        Some(1) if what == CLAIMING => format!("The claim run did not finish. {}", in_menu("See \"Last run\"")),
        _ if what == CLAIMING => "The claim run stopped unexpectedly.".into(),
        _ => "The store window closed because of an error.".into(),
    })
}

/// `page` is an https address, or a settings page of the system's, checked by the caller.
pub fn open_in_browser(page: &str) {
    #[cfg(target_os = "macos")]
    let command = Command::new("/usr/bin/open").arg(page).status();
    #[cfg(target_os = "windows")]
    let command = Command::new("rundll32").args(["url.dll,FileProtocolHandler", page]).status();
    #[cfg(target_os = "linux")]
    let command = xdg_open(page, None);
    if let Err(error) = command {
        eprintln!("fgcd: cannot open the browser: {error}");
    }
}

/// `token`: lets the browser come to the front, for a click in a window of this process.
#[cfg(target_os = "linux")]
pub fn xdg_open(page: &str, token: Option<&str>) -> std::io::Result<()> {
    let mut command = Command::new("xdg-open");
    // The browser must not write to the tray's pipe, which the main window has as its output.
    command.arg(page).stdin(Stdio::null()).stdout(Stdio::null());
    if let Some(token) = token {
        // On Wayland and on X11.
        command.env("XDG_ACTIVATION_TOKEN", token).env("DESKTOP_STARTUP_ID", token);
    }
    let mut process = command.spawn()?;
    // Where it starts the browser itself, it ends with the browser.
    std::thread::spawn(move || process.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_start_opens_the_window_only_when_asked() {
        let data_dir = std::env::temp_dir().join(format!("fgcd-quiet-test-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        assert!(!is_window_wanted(true, &data_dir), "at login");
        assert!(is_window_wanted(false, &data_dir));
        std::fs::write(data_dir.join(OPEN_REQUEST), "").unwrap();
        assert!(is_window_wanted(true, &data_dir), "opened during an update");
        assert!(!is_window_wanted(true, &data_dir), "only once");
        std::fs::write(data_dir.join(OPEN_REQUEST), "").unwrap();
        assert!(is_window_wanted(false, &data_dir));
        assert!(!data_dir.join(OPEN_REQUEST).exists(), "or the next quiet start would open one");
        std::fs::remove_dir_all(&data_dir).unwrap();
    }

    #[test]
    fn only_a_new_user_gets_start_at_login_by_itself() {
        let is_settled = |text| Settings::parse(text).is_login_settled;
        assert!(!is_settled(None), "a new user");
        assert!(is_settled(Some("{\"looked_for_update\":5}")), "a user from before FGCD turned it on");
        assert!(is_settled(Some("{")), "damaged: it may have been turned off");
        assert!(!is_settled(Some("{\"is_login_settled\":false}")), "it could not be turned on yet");
        let turned_off = Settings { is_login_settled: true, ..Settings::default() };
        assert!(is_settled(Some(&serde_json::to_string(&turned_off).unwrap())));
        assert!(!Settings::read(Path::new("/nonexistent/tray.json")).is_login_settled);
    }

    #[test]
    fn the_menus_report_item_opens_the_window_with_the_form() {
        assert_eq!(word_for(menu::REPORT), Word::Report);
        assert_eq!(word_for("open"), Word::Show);
    }

    #[test]
    fn a_check_is_not_asked_for_while_one_runs() {
        let run = |args: &[&str]| is_check(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>(), true);
        assert!(!is_check(&["claim".into()], false), "it may have found claiming switched off, and then looks at nothing");
        assert!(run(&["claim"]) && run(&["claim", "--scheduled"]));
        assert!(!run(&["claim", "--epic"]), "Epic alone");
        assert!(!run(&["claim", "https://store.epicgames.com/p/a"]), "one game");
        assert!(!run(&["signin", "gog"]));
    }

    #[test]
    fn a_second_start_opens_the_window_once() {
        let data_dir = std::env::temp_dir().join(format!("fgcd-open-test-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        assert!(!take_request(&data_dir, OPEN_REQUEST));
        std::fs::write(data_dir.join(OPEN_REQUEST), "").unwrap();
        assert!(take_request(&data_dir, OPEN_REQUEST));
        assert!(!take_request(&data_dir, OPEN_REQUEST), "only once");
        ask_to_open(&data_dir);
        assert_eq!(take_request(&data_dir, OPEN_REQUEST), cfg!(not(target_os = "macos")));
        std::fs::remove_dir_all(&data_dir).unwrap();
    }

    #[test]
    fn an_app_that_was_moved_is_not_found() {
        use std::io::ErrorKind;
        assert!(is_app_gone(&ErrorKind::NotFound.into()));
        assert!(!is_app_gone(&ErrorKind::PermissionDenied.into()));
    }

    #[test]
    fn a_process_the_user_started_fails_out_loud() {
        assert_eq!(failure_notice(CLAIMING, Some(0)), None);
        assert!(failure_notice(CLAIMING, Some(EXIT_BUSY)).unwrap().contains("already open"));
        assert!(failure_notice(CLAIMING, Some(1)).unwrap().contains("Last run"));
        assert!(failure_notice(CLAIMING, None).unwrap().contains("unexpectedly"));
        assert!(failure_notice(SIGN_IN, Some(1)).unwrap().contains("store window"));
    }
}
