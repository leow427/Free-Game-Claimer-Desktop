//! The tray app: Rust only, no webview. It starts `lootnap claim`, `lootnap signin` and `lootnap open` as processes of their own, one at a
//! time, by the user's click or the schedule, and shows what they left in storage. The main window (`lootnap window`) is
//! one more process, which asks for the same things over its standard output.

mod connected;
mod menu;
mod queue;

use std::collections::BTreeMap;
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
use crate::claim::codes::Redeemable;
use crate::claim::recheck::{self, Asking, Visits};
use crate::claim::{course, link, renewal, sign_ins};
use crate::epic_session;
use crate::flow::{self, Pending, Told};
use crate::notify::{GIFT_BOX, Notice, in_menu};
use crate::old_name;
use crate::schedule::{self, ALARMS_KEY};
use crate::storage::{INSTALLED_KEY, LAST_RUN_KEY, Storage, is_damaged, write_private};
use crate::upstream::{Store, epic_page};
use crate::window::{IS_CLAIMING_KEY, State, Word, finished_text};
use crate::{EXIT_BUSY, autostart, container, notify, sessions, update};
use connected::{Connected, Memory};
pub use menu::{View, signed_out};
use menu::Own;
use queue::{Answer, Asked, Queue};

/// Short, so a run missed asleep starts soon after waking; the wall clock is compared each time.
const TICK: Duration = Duration::from_secs(5);
/// While the main window shows whether a run is going.
const WINDOW_TICK: Duration = Duration::from_secs(1);
/// Between two looks at whether notifications are allowed, and after one that could not be shown.
const NOTICE_REST: Duration = Duration::from_secs(60);
const ACTIVE_KEY: &str = "local:active";
const TITLE: &str = "Lootnap";
const CLAIMING: &str = "Claiming";
const SIGN_IN: &str = "Sign-in window open";
const STORE: &str = "Store window open";
const UPDATING: &str = "Updating Lootnap";
/// Nobody asked for it, so nothing waits for it and nothing shows it but the stores' "Checking…".
const SIGN_INS: &str = "Checking the sign-ins";
/// From the main window, once a page of its own or of the container's is newly there (src/window.rs).
pub const OPENED: &str = "window-opened";
/// The same once the user is back at one that was open.
pub const CAME_BACK: &str = "looked-at";
/// For it to end by itself, before it is stopped: it may have Epic's sign-in to keep. As a rule it is gone at once.
const LOOK_ENDS_WITHIN: Duration = Duration::from_secs(epic_session::LIMIT.as_secs() + 1);
/// Of a Lootnap that was quit, which leaves it going, or started by hand.
const ELSEWHERE: &str = "Still busy with something from before";
const OFFLINE: &str = "This computer is offline. Try again when it has internet.";
/// The same in the container, whose page is read on other computers.
const SERVER_OFFLINE: &str = "The server Lootnap runs on is offline. Try again when it has internet.";
pub const MOVED: &str = "Lootnap was moved. Quit it and open it again.";
const NOT_STARTED: &str = "The new version of Lootnap does not start. Download it again from \
    github.com/leow427/Lootnap/releases.";
/// For a new version that cannot run to end again. One that can waits for this process to end.
const START_WATCH: Duration = Duration::from_secs(2);
#[cfg(target_os = "macos")]
const NOT_INSTALLED: &str = "A new version is out but could not be installed. Is Lootnap in your Applications folder? You can also \
    download it from github.com/leow427/Lootnap/releases.";
#[cfg(not(target_os = "macos"))]
const NOT_INSTALLED: &str = "A new version is out but could not be installed. You can download it from \
    github.com/leow427/Lootnap/releases.";
const NOT_INSTALLED_IN_CONTAINER: &str = "A new version is out but could not be installed in this container. Build its image anew: \
    \"On a server at home\" at github.com/leow427/Lootnap has the command.";
/// Left by a second start for the running Lootnap.
pub const OPEN_REQUEST: &str = "open.request";
/// Left for the open sign-in window, to come to the front.
pub const SIGN_IN_REQUEST: &str = "signin.request";
/// Between two looks for it: soon enough for a double-click to feel answered.
#[cfg(not(target_os = "macos"))]
const REQUEST_TICK: Duration = Duration::from_millis(500);
/// A click that only has the "!" beside the gift box shown again. Ubuntu's.
const MARK_AGAIN: &str = "mark-again";
/// Tells the start after an update, which is quiet as at login and waits for the old version to end.
pub const UPDATED_FLAG: &str = "--updated";

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    told: Told,
    /// Kept, so that a version that turns out not to be newer cannot restart Lootnap over and over.
    #[serde(default)]
    looked_for_update: Option<u64>,
    /// Lootnap has turned Start at login on, or the user chose. So it is in a file from before Lootnap did that.
    #[serde(default = "yes")]
    is_login_settled: bool,
    /// Where this program was at its last start, for `autostart::follow_move`.
    #[serde(default)]
    program: Option<PathBuf>,
    /// Of a connected computer.
    #[serde(default)]
    server: Memory,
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

/// The user opened Lootnap again while it runs: the running one is to show its window. macOS tells that one itself
/// (`RunEvent::Reopen`).
pub fn ask_to_open(data_dir: &Path) {
    if cfg!(not(target_os = "macos"))
        && let Err(error) = write_private(&data_dir.join(OPEN_REQUEST), "")
    {
        eprintln!("lootnap: cannot ask the running Lootnap to open its window: {error}");
    }
}

/// Whether there was the request of that name; it counts once.
pub fn take_request(data_dir: &Path, name: &str) -> bool {
    std::fs::remove_file(data_dir.join(name)).is_ok()
}

/// A click on "Sign in" or "Open store" just after its window was closed found the process still there. If that ended without
/// taking the request, the window opens anew.
fn open_again(ended: Asked, queue: &mut Queue, data_dir: &Path) {
    if [SIGN_IN, STORE].contains(&ended.what) && take_request(data_dir, SIGN_IN_REQUEST) {
        queue.add(ended);
    }
}

/// Whether this start opens the window: a quiet one only if the user opened Lootnap while an update was replacing the old one.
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
            // The container starts Lootnap again by itself, and this would be a second one (KEEP_APP_RUNNING in its Dockerfile).
            if is_restarting.load(Ordering::Relaxed) && !container::is_inside() {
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
    start_at_login: Option<bool>,
    child: Option<Running>,
    /// Another process has the stores' webview, which this tray did not start. Looked at in each tick without a child.
    is_held_elsewhere: bool,
    queue: Queue,
    /// Auto-claim was switched on in the main window: a quiet run, once nothing else runs.
    is_check_asked: bool,
    clicks: Sender<String>,
    window: Option<Window>,
    last_scheduled: Option<u64>,
    asking: Asking,
    /// `asking.tried` before the last look, which a click may end.
    tried_before: BTreeMap<String, u64>,
    visits: Visits,
    /// When the last run that is over had started, of those that ask the stores about the sign-ins.
    last_look: Option<u64>,
    /// A quiet run has run since the start.
    is_start_checked: bool,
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
    /// When the three above and `start_at_login` were last set anew.
    notices_looked_at: Option<Instant>,
    /// The wall clock and `schedule::awake_time` at the last tick.
    clocks: schedule::Clocks,
    /// None: no sleep since the start.
    woke_at: Option<Instant>,
    /// Since when a run is due and there is no network.
    offline_since: Option<Instant>,
    /// To a server, which does all the claiming (docs/server.md).
    connected: Option<Connected>,
    shown: Option<View>,
}

struct Running {
    process: Child,
    asked: Asked,
    /// By the user, who is told when it fails; a scheduled run stays quiet.
    is_clicked: bool,
    started: u64,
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
            is_held_elsewhere: false,
            queue: Queue::default(),
            is_check_asked: false,
            clicks,
            window: None,
            last_scheduled: None,
            asking: Asking::default(),
            tried_before: BTreeMap::new(),
            visits: Visits::default(),
            last_look: None,
            is_start_checked: false,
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
            clocks: schedule::Clocks::new(now_ms()),
            woke_at: None,
            offline_since: None,
            connected: None,
            shown: None,
        }
    }

    fn run(mut self, clicked: &Receiver<String>) {
        self.follow_move();
        self.start_at_login_by_default();
        loop {
            self.tick();
            match clicked.recv_timeout(if self.window.is_some() { WINDOW_TICK } else { TICK }) {
                Ok(id) => {
                    // The click may be about the very window that has just closed.
                    self.notice_the_end();
                    self.start_next();
                    self.click(&id)
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Start at login goes along with an app that was moved.
    fn follow_move(&mut self) {
        let id = &self.app.config().identifier;
        match autostart::follow_move(self.settings.program.as_deref(), id) {
            Ok(Some(program)) if self.settings.program.as_ref() != Some(&program) => {
                self.start_at_login = autostart::is_on(id);
                self.settings.program = Some(program);
                self.save_settings();
            }
            Ok(_) => {}
            Err(error) => eprintln!("lootnap: Start at login did not follow Lootnap to its new place: {error}"),
        }
    }

    /// Once, for a new user. Where it cannot be, as on the disk image Lootnap came on, the next start tries again.
    fn start_at_login_by_default(&mut self) {
        if self.settings.is_login_settled || !autostart::is_by_default() {
            return;
        }
        match self.set_start_at_login(true) {
            Ok(()) => self.save_settings(),
            Err(error) => eprintln!("lootnap: cannot turn on Start at login: {error}"),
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
        // The container's page has to be there whenever the user looks.
        if container::is_inside() && self.window.is_none() {
            self.open_window(Word::Show);
        }
        self.look_at_the_clocks(now);
        if self.notices_looked_at.is_none_or(|at| at.elapsed() >= NOTICE_REST) {
            self.are_notices_allowed = notify::is_allowed();
            self.are_notices_denied = notify::is_denied();
            self.did_notice_fail = false;
            self.start_at_login = autostart::is_on(&self.app.config().identifier);
            self.notices_looked_at = Some(Instant::now());
        }
        self.notice_the_end();
        // Before this tray starts anything, which the look could otherwise keep from the lock.
        self.is_held_elsewhere = self.child.is_none() && crate::is_held(&self.data_dir, "webview.lock");
        if self.follow_server(now) {
            // The server asks the stores.
            self.end_look();
            return;
        }
        self.start_next();
        self.update_window();
        // The file is read again at the next tick, since it may only be being replaced; no claim run is started without it.
        let mut storage = match Storage::open(self.data_dir.join("storage.json")) {
            Ok(storage) => storage,
            Err(error) => {
                eprintln!("lootnap: cannot read storage.json: {error}");
                self.failed_reads += 1;
                if self.failed_reads > 1 {
                    let is_damaged = is_damaged(&self.data_dir.join("storage.json"));
                    self.draw(menu::unreadable_view(self.is_claiming(), is_damaged));
                    if !self.is_unreadable_told && notify::is_user_present() {
                        self.is_unreadable_told = self.show_unasked(&unreadable_notice(is_damaged));
                    }
                    // It needs nothing from the file, and may bring the Lootnap that can read it.
                    self.update_lootnap(now);
                }
                return;
            }
        };
        self.failed_reads = 0;
        // The next time is news.
        self.is_unreadable_told = false;
        if self.running().is_none() && let Err(error) = course::tidy(&mut storage) {
            eprintln!("lootnap: could not put right what a run left that was cut off: {error}");
        }
        let alarms = schedule::alarms(storage.get(ALARMS_KEY));
        // utils/scheduling.ts, isActive.
        let is_active = *storage.get(ACTIVE_KEY) != false;
        let is_first = schedule::is_first_due(&storage, self.is_start_checked);
        let is_due = schedule::is_run_due(&alarms, is_first, self.last_scheduled, now);
        let is_online = schedule::is_online();
        // A run that claims looks too, and one of these comes after it.
        self.asking.may_start =
            is_online && !storage.get(INSTALLED_KEY).is_null() && self.running().is_none_or(|what| what == SIGN_INS || is_claim_run(what));
        let look_due = recheck::due(&storage, &self.asking(), self.visits(), now);
        let runs = sign_ins::Runs {
            is_running: self.running().is_some(),
            is_coming: is_active && is_due || self.asking.may_start && !look_due.is_empty(),
            last: self.last_look,
        };
        if let Err(error) = sign_ins::forget_outdated(&mut storage, runs, now) {
            eprintln!("lootnap: could not forget an old sign-in: {error}");
        }
        let may_run = is_active && self.running().is_none();
        self.offline_since = schedule::offline_since(may_run && is_due, is_online, self.offline_since);
        if may_run {
            let is_asked = std::mem::take(&mut self.is_check_asked);
            if is_asked || (is_due && self.may_start_due_run(is_online)) {
                self.start_scheduled(storage.get(INSTALLED_KEY).is_null());
            }
        }
        let is_run_first = is_active && is_due;
        if self.running().is_none() && !is_run_first && !look_due.is_empty() && self.asking.may_start && self.is_awake() {
            self.start_look(&look_due, now);
        }
        self.update_window();
        // Only now, after what the user asked for meanwhile: the new version would know nothing of it.
        self.update_lootnap(now);
        let pending = menu::of_a_store_that_is_on(self.pending(now), &storage);
        // A run going on may be about to settle it.
        if self.running().is_none() {
            let is_user_present = notify::is_user_present();
            // macOS asks anew whether an app with another identifier may show anything, and until then shows nothing of what follows.
            if is_user_present && take_request(&self.data_dir, old_name::NEWS) {
                notify::show_answer(old_name::NEWS_TITLE, old_name::NEWS_BODY);
            }
            self.tell(|told| flow::notice(pending.as_ref(), told, is_user_present, now));
            let needs_link = link::page(&storage).is_some();
            self.tell(|told| flow::is_link_notice_due(needs_link, told, is_user_present).then(link_notice));
            let signed_out = menu::signed_out(&storage);
            self.tell(|told| flow::signed_out_notice(&signed_out, renewal::wants_code(&storage), told, is_user_present));
            let codes = menu::games_with_codes(&storage);
            self.tell(|told| flow::code_notice(&codes, told, is_user_present));
        }
        let games = pending.iter().flat_map(|pending| &pending.games);
        let waiting: Vec<(&str, &str)> = games.map(|(key, game)| (key.as_str(), game.title.as_str())).collect();
        let own = Own {
            automatic: is_active,
            start_at_login: self.start_at_login,
            is_moved: self.is_moved,
            is_muted: self.are_notices_denied,
            is_online,
            checking: recheck::checking(&storage, &self.asking(), self.visits(), now),
            now,
        };
        self.draw(menu::view(&storage, self.running().filter(|what| *what != SIGN_INS), &waiting, &own));
    }

    /// If the child has ended, frees its place and tells the user what there is to tell.
    fn notice_the_end(&mut self) {
        if let Some(child) = &mut self.child
            && let Some(status) = child.process.try_wait().transpose()
        {
            let code = status.ok().and_then(|status| status.code());
            let is_clicked = child.is_clicked;
            if is_claim_run(child.asked.what) && has_died(code) {
                let started = child.started;
                let noted = Storage::open(self.data_dir.join("storage.json")).and_then(|mut storage| course::note_death(&mut storage, started));
                if let Err(error) = noted {
                    eprintln!("lootnap: could not note that a run was cut off: {error}");
                }
            }
            let is_done = is_clicked && is_claim_run(child.asked.what) && code == Some(0);
            self.is_start_checked |= is_check_done(&child.asked.args, code);
            if asks_the_stores(&child.asked.args) {
                self.last_look = Some(child.started);
            }
            if is_check_done(&child.asked.args, code) {
                let asked = Storage::open(self.data_dir.join("storage.json")).and_then(|mut storage| {
                    let now = now_ms();
                    let is_coming = schedule::alarms(storage.get(ALARMS_KEY)).iter().any(|alarm| alarm.is_due(now));
                    if has_asked_nobody(code, is_coming) { sign_ins::want_unasked(&mut storage, now) } else { Ok(()) }
                });
                if let Err(error) = asked {
                    eprintln!("lootnap: could not have the stores asked after a run that failed: {error}");
                }
            }
            if child.asked.what == UPDATING {
                self.settings.looked_for_update = Some(update::counts_from(code, now_ms()));
                self.save_settings();
                self.is_updated = code == Some(update::EXIT_UPDATED);
                if code == Some(update::EXIT_NOT_INSTALLED) {
                    let body = if container::is_inside() { NOT_INSTALLED_IN_CONTAINER } else { NOT_INSTALLED };
                    self.show_unasked(&Notice::new(TITLE, body));
                }
            } else if let Some(body) = failure_notice(child.asked.what, code).filter(|_| is_clicked) {
                if container::is_inside() {
                    self.answer(&body);
                } else {
                    notify::show_answer(TITLE, &body);
                }
            }
            if let Some(ended) = self.child.take() {
                open_again(ended.asked, &mut self.queue, &self.data_dir);
            }
            if is_done {
                // It may just have been closed, and would then tell nobody.
                self.update_window();
                match &mut self.window {
                    Some(window) => window.tell(&Word::Finished),
                    None => self.tell_last_run(),
                }
            }
            // Now they know what Lootnap is.
            #[cfg(target_os = "macos")]
            if is_clicked {
                notify::ask_permission();
            }
        }
    }

    /// What has the stores' webview. Only one process can.
    fn running(&self) -> Option<&'static str> {
        self.child.as_ref().map(|child| child.asked.what).or(self.is_held_elsewhere.then_some(ELSEWHERE))
    }

    /// What the user asked for while something ran.
    fn start_next(&mut self) {
        while self.running().is_none()
            && let Some(asked) = self.queue.next()
        {
            self.start(asked, true);
        }
    }

    fn look_at_the_clocks(&mut self, now: u64) {
        if self.clocks.have_slept(now) {
            self.woke_at = Some(Instant::now());
        }
    }

    /// The games that wait for the user, and the misses.
    fn pending(&self, now: u64) -> Pending {
        let mut pending = Pending::read(&self.data_dir);
        // Only in this copy: the next claim run records it.
        pending.expire(now);
        pending
    }

    fn may_start_due_run(&self, is_online: bool) -> bool {
        let held_for = self.offline_since.map_or(Duration::ZERO, |since| since.elapsed());
        schedule::may_start(false, self.woke_at.map(|at| at.elapsed()), is_online, held_for)
    }

    fn is_awake(&self) -> bool {
        schedule::may_start(false, self.woke_at.map(|at| at.elapsed()), true, Duration::ZERO)
    }

    /// Restarts Lootnap once a newer version is in place, or looks for one when that is due.
    fn update_lootnap(&mut self, now: u64) {
        // The container's page is always there, and loads itself anew after an update (page/web-live.ts).
        // shortcut: a bug report that is being written on it is lost then, wait until nobody looks if that bothers someone.
        let is_window_open = self.window.is_some() && !container::is_inside();
        if self.running().is_some() || is_window_open {
            return;
        }
        if self.is_updated || update::is_replaced() {
            // Moved while it waited for the window to close. Without this look nothing would run any more.
            if is_missing(update::own_exe()) {
                self.is_moved = true;
                return self.tell_moved(false);
            }
            self.is_updated = false;
            self.is_restarting.store(true, Ordering::Relaxed);
            self.app.exit(0);
        } else if update::is_installed()
            && update::is_check_due(self.settings.looked_for_update, now)
            && schedule::may_start(false, self.woke_at.map(|at| at.elapsed()), schedule::is_online(), Duration::ZERO)
        {
            // As after a look without an answer, until there is one: it may not start, or Quit may come first.
            self.settings.looked_for_update = Some(update::counts_from(None, now));
            self.save_settings();
            self.start(Asked::new(&["update", "--from", env!("CARGO_PKG_VERSION")], UPDATING), false);
        }
    }

    fn is_claiming(&self) -> bool {
        self.child.as_ref().is_some_and(|child| is_claim_run(child.asked.what))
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
            self.show_mark(&view);
            match menu::build_menu(&self.app, &view) {
                Ok(menu) => {
                    let _ = self.tray.set_menu(Some(menu));
                }
                Err(error) => eprintln!("lootnap: cannot build the menu: {error}"),
            }
            if container::is_inside()
                && let Some(window) = &mut self.window
            {
                window.tell(&Word::Menu(view.clone()));
            }
            self.shown = Some(view);
        }
    }

    /// Beside the gift box, as on the extension's icon. Windows has no place for a text, so the icon itself has a dot there when Lootnap
    /// needs the user.
    fn show_mark(&self, view: &View) {
        #[cfg(not(target_os = "windows"))]
        let _ = self.tray.set_title(Some(view.mark()).filter(|mark| !mark.is_empty()));
        #[cfg(target_os = "windows")]
        if let Some(icon) = self.app.default_window_icon() {
            let (width, height) = (icon.width(), icon.height());
            let shown = if view.needs_user { with_dot(icon.rgba(), width, height) } else { icon.rgba().to_vec() };
            let _ = self.tray.set_icon(Some(tauri::image::Image::new_owned(shown, width, height)));
        }
        let _ = self.tray.set_tooltip(Some(view.tooltip()));
    }

    fn click(&mut self, id: &str) {
        // The main window's word. The next tick, which comes at once, acts on it.
        match id {
            OPENED => return self.visits.opened = Some(now_ms()),
            CAME_BACK => return self.visits.back = Some(now_ms()),
            _ => {}
        }
        if self.click_connected(id) {
            return;
        }
        match id {
            #[cfg(target_os = "linux")]
            MARK_AGAIN => {
                // The panel is told only of a change.
                if let Some(view) = &self.shown {
                    self.show_mark(&View::default());
                    self.show_mark(view);
                }
                // Not the menu, which may be open.
                return;
            }
            "open" | menu::REPORT => self.open_window(word_for(id)),
            // The main window's answer to `Word::Show`, `Word::Report` and `Word::Store`.
            "shown" => {
                if let Some(window) = &mut self.window {
                    window.wanted = None;
                }
                return;
            }
            "claim" => self.ask(&["claim"], CLAIMING),
            // The main window's answer to `Word::Finished` while something covers it.
            "unseen" => self.tell_last_run(),
            // The main window's buttons and switches.
            "retry-epic" => self.ask(&["claim", "--epic"], CLAIMING),
            // Upstream then decides whether a check is due.
            "check" => {
                self.end_look();
                let storage = Storage::open(self.data_dir.join("storage.json"));
                let is_looking = storage.is_ok_and(|storage| *storage.get(IS_CLAIMING_KEY) == true);
                self.is_check_asked = !self.child.as_ref().is_some_and(|child| is_check(&child.asked.args, is_looking));
            }
            // Opens on the offer's page while the link is needed.
            "link-epic" => self.ask(&["open", "prime"], STORE),
            // The main window's link in upstream's warning.
            "link-store" => self.ask(&["open", "prime", "--warned"], STORE),
            "automatic" => {
                let is_active = self.shown.as_ref().is_some_and(|view| view.automatic);
                let stored = Storage::open(self.data_dir.join("storage.json"))
                    .and_then(|mut storage| storage.set(ACTIVE_KEY, (!is_active).into()));
                if let Err(error) = stored {
                    notify::show(TITLE, &format!("Claim automatically was not changed: {error}."));
                }
            }
            #[cfg(target_os = "macos")]
            "notifications" => open_in_browser(&format!(
                "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={}",
                self.app.config().identifier
            )),
            #[cfg(target_os = "windows")]
            "notifications" => open_in_browser("ms-settings:notifications"),
            #[cfg(target_os = "linux")]
            "notifications" => {
                if let Err(error) = start_alone(Command::new("gnome-control-center").arg("notifications")) {
                    self.answer(&format!("The system's settings could not be opened: {error}."));
                }
            }
            "start-anew" => {
                match sessions::start_over(&self.app.config().identifier, &self.data_dir) {
                    Ok(()) => self.open_window(Word::Show),
                    Err(error) => notify::show(TITLE, &format!("The settings file could not be put aside: {error}.")),
                }
            }
            // The menu's, and the main window's switch.
            "login" | "login-on" | "login-off" => {
                let on = if id == "login" { self.start_at_login == Some(false) } else { id == "login-on" };
                match self.set_start_at_login(on) {
                    Ok(()) => self.save_settings(),
                    Err(error) => self.answer(&format!("Start at login was not changed: {error}.")),
                }
            }
            id => {
                if let Some(store) = id.strip_prefix("signin-") {
                    self.ask(&["signin", store], SIGN_IN);
                } else if let Some(store) = id.strip_prefix("visit-") {
                    self.ask(&["open", store], STORE);
                } else if let Some((platform, link)) = id.strip_prefix("listed ").and_then(|game| game.rsplit_once(' ')) {
                    self.ask(&["claim", "--listed", platform, link], CLAIMING);
                } else if let Some(page) = id.strip_prefix("claim-") {
                    if self.show_open_claim(page) {
                        // Its window comes to the front.
                    } else if menu::is_waiting(&self.pending(now_ms()), page) {
                        self.ask(&["claim", page], CLAIMING);
                    } else {
                        self.answer("That game doesn't wait for you any more.");
                    }
                } else if let Some(page) = id.strip_prefix("code-") {
                    let storage = Storage::open(self.data_dir.join("storage.json")).ok().filter(|storage| menu::has_code(storage, page));
                    match storage.map(|storage| Redeemable::on(&storage, page)) {
                        Some(Some(code)) => self.ask(&["redeem", &code.name()], STORE),
                        // Upstream has no script that redeems it there.
                        Some(None) => open_in_browser(page),
                        None => self.answer("That code is not in the list any more."),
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

    /// Has the run that is going on show the page it has open for that game. False: it has none.
    fn show_open_claim(&self, page: &str) -> bool {
        let is_shown = |mut storage| course::ask_to_show(&mut storage, |game| epic_page(game) == page);
        self.is_claiming() && Storage::open(self.data_dir.join("storage.json")).and_then(is_shown).unwrap_or(false)
    }

    /// For a click that starts something: now, or once what runs is over.
    fn ask(&mut self, args: &[&str], what: &'static str) {
        self.end_look();
        let elsewhere = Asked::new(&[], ELSEWHERE);
        let running = match &self.child {
            Some(child) => Some(&child.asked),
            None => self.is_held_elsewhere.then_some(&elsewhere),
        };
        match self.queue.ask(Asked::new(args, what), running) {
            Answer::Start(asked) => self.start(asked, true),
            Answer::IsOpen => {
                self.answer("That window is already open.");
                // It comes over the main window, which has just come to the front with that.
                if let Err(error) = write_private(&self.data_dir.join(SIGN_IN_REQUEST), "") {
                    eprintln!("lootnap: cannot ask the store's window to come to the front: {error}");
                }
            }
            Answer::Say(text) => self.answer(&text),
        }
    }

    /// To a click in the main window or the menu. The window shows it if there is one: notifications may be off, or not
    /// allowed yet.
    fn answer(&mut self, text: &str) {
        // It may just have been closed.
        self.update_window();
        match &mut self.window {
            Some(window) => window.tell(&Word::Say(text.into())),
            None => notify::show_answer(TITLE, text),
        }
    }

    fn tell_last_run(&self) {
        let storage = Storage::open(self.data_dir.join("storage.json")).ok();
        if let Some(text) = storage.and_then(|storage| finished_text(storage.get(LAST_RUN_KEY))) {
            notify::show_answer(TITLE, &text);
        }
    }

    /// `is_first`: upstream claims nothing in its first run.
    fn start_scheduled(&mut self, is_first: bool) {
        self.last_scheduled = Some(now_ms());
        self.start(Asked::new(&["claim", "--scheduled"], if is_first { "Looking up the games" } else { CLAIMING }), false);
    }

    /// None as long as there is no window: the last word of one that has closed may come late.
    fn visits(&self) -> Visits {
        if self.window.is_some() { self.visits } else { Visits::default() }
    }

    fn asking(&self) -> Asking {
        let running = if self.running() == Some(SIGN_INS) { self.asking.running.clone() } else { Vec::new() };
        Asking { running, ..self.asking.clone() }
    }

    /// Only while nothing is `running`.
    fn start_look(&mut self, stores: &[&Store], now: u64) {
        self.tried_before = self.asking.tried.clone();
        self.asking.running = stores.iter().map(|store| store.id.clone()).collect();
        self.asking.tried.extend(self.asking.running.iter().map(|id| (id.clone(), now)));
        let args: Vec<&str> = ["claim", "--sign-ins"].into_iter().chain(stores.iter().map(|store| store.id.as_str())).collect();
        self.start(Asked::new(&args, SIGN_INS), false);
        // It goes on for as long as this end of the pipe is held (src/claim.rs).
        if let Some(stdin) = self.child.as_mut().and_then(|child| child.process.stdin.as_mut()) {
            let _ = writeln!(stdin, "go");
        }
    }

    /// For whatever is to have the stores' webview instead. What it has not asked is due again after that.
    fn end_look(&mut self) {
        if let Some(mut look) = self.child.take_if(|child| child.asked.what == SIGN_INS) {
            self.asking.tried = std::mem::take(&mut self.tried_before);
            end(&mut look.process, LOOK_ENDS_WITHIN);
        }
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
        // The window would end at once. The container's page tells the user itself.
        let settings = self.data_dir.join("storage.json");
        if !container::is_inside() && self.connected.is_none() && Storage::open(settings.clone()).is_err() {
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
                if word != Word::Show && word != Word::Store {
                    window.tell(&word);
                }
                self.window = Some(window);
                // It has yet to hear what the menu shows.
                self.shown = None;
            }
            // The next tick tries again: nobody clicked.
            Err(error) if container::is_inside() => eprintln!("lootnap: the page did not start: {error}"),
            Err(_) if self.is_moved => self.tell_moved(true),
            Err(error) => notify::show(TITLE, &format!("The window did not open: {error}.")),
        }
    }

    fn update_window(&mut self) {
        let state = self.state();
        let Some(window) = &mut self.window else {
            return;
        };
        if let Ok(Some(status)) = window.process.try_wait() {
            let wanted = window.wanted.take();
            self.window = None;
            self.visits = Visits::default();
            // The next tick starts it anew.
            if container::is_inside() {
                return eprintln!("lootnap: the page has ended: {status}");
            }
            if let Some(word) = wanted {
                return self.open_window(word);
            }
            if !status.success() {
                notify::show(TITLE, "The window closed because of an error.");
            }
            // For whoever only looked around; the notice below then comes at a later close.
            #[cfg(target_os = "macos")]
            notify::ask_permission();
            // It says that Lootnap goes on claiming.
            if self.connected.is_some() {
                return;
            }
            self.tell(|told| {
                flow::is_background_notice_due(status.success(), told, notify::is_user_present()).then(background_notice)
            });
            return;
        }
        if window.told.as_ref() != Some(&state) {
            window.tell(&Word::State(state.clone()));
            window.told = Some(state);
        }
    }

    fn state(&self) -> State {
        // A run that waits too: the window frees the button of each card that was clicked once this is no longer so. And the
        // first look-up, or upstream's popup would offer a claim that is then refused.
        let is_claiming = self.is_claiming() || self.queue.has_claim_run();
        let sign_in = self.child.as_ref().map(|child| &child.asked).filter(|asked| asked.what == SIGN_IN);
        let signing_in = sign_in.and_then(|asked| asked.args.last().cloned());
        let is_busy = is_claiming || self.running().is_some_and(|what| is_busy_with(what, container::is_inside()));
        State { is_busy, is_claiming, signing_in, starts_at_login: self.start_at_login, asking: self.asking() }
    }

    /// Only while nothing is `running`.
    fn start(&mut self, asked: Asked, is_clicked: bool) {
        // Each store would have to run out of time first.
        if is_clicked && asked.what == CLAIMING && !schedule::is_online() {
            return self.answer(if container::is_inside() { SERVER_OFFLINE } else { OFFLINE });
        }
        let spawned = update::own_exe().and_then(|exe| {
            let mut command = Command::new(exe);
            if asked.what == SIGN_INS {
                command.stdin(Stdio::piped());
            }
            // A claim run gets to finish its checkout when Lootnap quits.
            own_group(command.args(&asked.args)).spawn()
        });
        self.is_moved = spawned.as_ref().is_err_and(is_app_gone);
        match spawned {
            Ok(process) => {
                self.child = Some(Running { process, asked, is_clicked, started: now_ms() });
            }
            Err(error) => {
                eprintln!("lootnap: cannot start {:?}: {error}", asked.args);
                if self.is_moved {
                    self.tell_moved(is_clicked);
                } else if is_clicked {
                    notify::show(TITLE, &format!("Lootnap could not start it: {error}."));
                }
            }
        }
    }

    fn tell_moved(&mut self, is_clicked: bool) {
        if is_clicked {
            self.is_moved_told |= notify::try_show(TITLE, MOVED);
        } else if !self.is_moved_told {
            // What is not asked for fails like this again and again.
            self.is_moved_told = self.show_unasked(&Notice::new(TITLE, MOVED));
        }
    }

    fn save_settings(&self) {
        let text = serde_json::to_string_pretty(&self.settings).expect("the settings serialize");
        if let Err(error) = write_private(&self.data_dir.join("tray.json"), &text) {
            eprintln!("lootnap: could not save the settings: {error}");
        }
    }
}

/// The icon with a red dot in its lower right corner, white around it. `rgba`: four bytes for each pixel.
#[cfg(any(target_os = "windows", test))]
fn with_dot(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    const RED: [u8; 4] = [0xd9, 0x2d, 0x20, 0xff];
    const WHITE: [u8; 4] = [0xff; 4];
    let radius = f64::from(width.min(height)) * 0.27;
    let (x, y) = (f64::from(width) - radius, f64::from(height) - radius);
    let mut dotted = rgba.to_vec();
    for (at, pixel) in (0..).zip(dotted.as_chunks_mut::<4>().0) {
        let (column, row) = (f64::from(at % width) + 0.5, f64::from(at / width) + 0.5);
        let away = (column - x).hypot(row - y);
        if away <= radius {
            *pixel = if away <= radius * 0.78 { RED } else { WHITE };
        }
    }
    dotted
}

/// What a click that opens the main window has to tell it.
fn word_for(id: &str) -> Word {
    if id == menu::REPORT { Word::Report } else { Word::Show }
}

/// From the same place. It waits for this process to end.
fn start_new_version() {
    let spawned = update::own_exe().and_then(|exe| own_group(Command::new(exe).arg(UPDATED_FLAG)).spawn());
    let is_failed = match spawned {
        Ok(mut process) => ends_with_an_error(&mut process, START_WATCH),
        Err(error) => {
            eprintln!("lootnap: cannot start the new version: {error}");
            true
        }
    };
    if is_failed {
        notify::show(TITLE, NOT_STARTED);
    }
}

/// Whether it does so `within` that time.
fn ends_with_an_error(process: &mut Child, within: Duration) -> bool {
    let begin = Instant::now();
    loop {
        match process.try_wait() {
            Ok(Some(status)) => return !status.success(),
            Ok(None) if begin.elapsed() < within => std::thread::sleep(Duration::from_millis(100)),
            _ => return false,
        }
    }
}

/// launchd, which starts Lootnap at login, kills what is left of its process group when it quits.
fn own_group(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    command
}

/// Lets go of the process's input, which ends it, and waits until it is gone.
fn end(process: &mut Child, within: Duration) {
    process.stdin = None;
    let begin = Instant::now();
    while begin.elapsed() < within && matches!(process.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = process.kill();
    let _ = process.wait();
}

/// Whether a run started with this asks every store about its sign-in.
fn asks_the_stores(args: &[String]) -> bool {
    args.first().is_some_and(|command| command == "claim")
}

/// Whether a process that ended was a quiet run that got to run. `code`: its exit code.
fn is_check_done(args: &[String], code: Option<i32>) -> bool {
    args == ["claim", "--scheduled"] && code != Some(EXIT_BUSY)
}

/// Whether a claim run that ended with that exit code did so before its end: killed, crashed, or without a result. A run that did get there
/// says how it went, also one that failed.
fn has_died(code: Option<i32>) -> bool {
    !matches!(code, Some(0 | 1 | EXIT_BUSY))
}

/// Whether a run started with this looks at every store. `is_looking`: upstream is at it. Before that it may still find
/// claiming switched off, and look at nothing.
fn is_check(args: &[String], is_looking: bool) -> bool {
    let is_whole = matches!(args, [claim] if claim == "claim") || matches!(args, [claim, why] if claim == "claim" && why == "--scheduled");
    is_whole && is_looking
}

/// Whether the stores are to be asked by a run of their own after a scheduled one that ended with that exit code. `is_coming`: the same check is due
/// already, so it starts again within minutes (`schedule::is_run_due`).
fn has_asked_nobody(code: Option<i32>, is_coming: bool) -> bool {
    (code == Some(1) || has_died(code)) && !is_coming
}

/// Also the first look-up of the games.
fn is_claim_run(what: &str) -> bool {
    ![SIGN_IN, STORE, UPDATING, ELSEWHERE, SIGN_INS].contains(&what)
}

/// Whether the main window is to hear of what runs. The container's page would wait for a store's window, and an update has none. A
/// click meanwhile has its turn after it.
fn is_busy_with(what: &str, is_inside: bool) -> bool {
    what != SIGN_INS && !(is_inside && what == UPDATING)
}

/// Whether a process did not start because the app is no longer where it was started: moved, or on Linux replaced by an update.
fn is_app_gone(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::NotFound
}

/// Whether this program is no longer where a new version of it would be started from.
fn is_missing(exe: std::io::Result<PathBuf>) -> bool {
    !exe.is_ok_and(|exe| exe.exists())
}

fn unreadable_notice(is_damaged: bool) -> Notice {
    let body = if is_damaged {
        format!("{} Its settings file is damaged.", in_menu("Choose \"Start over with empty settings\""))
    } else {
        "It can't read its file storage.json. If a newer Lootnap was installed before, install that one again.".into()
    };
    Notice::new("Lootnap claims nothing now", body)
}

/// The same in the main window, for as long as it is so.
pub fn unreadable_text(is_damaged: bool) -> String {
    let Notice { title, body, .. } = unreadable_notice(is_damaged);
    format!("{title}. {body}")
}

fn link_notice() -> Notice {
    const CHOICE: &str = "Link your Epic account at Amazon";
    let body = format!("{} Until then Prime Gaming's Epic games can't be claimed.", in_menu(&format!("Choose \"{CHOICE}\"")));
    Notice::new(CHOICE, body)
}

fn background_notice() -> Notice {
    // Some Linux desktops show no icon.
    Notice::new("Lootnap keeps running", format!("Click {GIFT_BOX}, or start Lootnap again, to open it."))
}

/// What to tell the user about a process they started.
fn failure_notice(what: &str, code: Option<i32>) -> Option<String> {
    Some(match code {
        Some(0) => return None,
        Some(EXIT_BUSY) => "A claim run or a store window is already open.".into(),
        // It leaves its reason in storage when it can.
        Some(1) if what == CLAIMING => format!("The claim run did not finish. {}", in_menu("See \"Last check\"")),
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
        eprintln!("lootnap: cannot open the browser: {error}");
    }
}

/// `token`: lets the browser come to the front, for a click in a window of this process.
#[cfg(target_os = "linux")]
pub fn xdg_open(page: &str, token: Option<&str>) -> std::io::Result<()> {
    let mut command = Command::new("xdg-open");
    command.arg(page);
    if let Some(token) = token {
        // On Wayland and on X11.
        command.env("XDG_ACTIVATION_TOKEN", token).env("DESKTOP_STARTUP_ID", token);
    }
    start_alone(&mut command)
}

#[cfg(target_os = "linux")]
fn start_alone(command: &mut Command) -> std::io::Result<()> {
    // The browser must not write to the tray's pipe, which the main window has as its output.
    let mut process = command.stdin(Stdio::null()).stdout(Stdio::null()).spawn()?;
    // Where it starts the browser itself, it ends with the browser.
    std::thread::spawn(move || process.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dot_is_in_one_corner_of_the_icon() {
        let icon = vec![0; 32 * 32 * 4];
        let dotted = with_dot(&icon, 32, 32);
        let pixel = |x: usize, y: usize| &dotted[(y * 32 + x) * 4..][..4];
        assert_eq!(dotted.len(), icon.len());
        assert_eq!(pixel(23, 23), [0xd9, 0x2d, 0x20, 0xff]);
        assert_eq!(pixel(31, 23), [0xff; 4], "its edge");
        for (x, y) in [(0, 0), (31, 0), (0, 31), (10, 10), (31, 31)] {
            assert_eq!(pixel(x, y), [0; 4], "{x} {y}");
        }
    }

    #[test]
    fn a_click_that_a_closing_store_window_missed_opens_it_again() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-closing-test-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        let (epic, gog) = (Asked::new(&["signin", "epic"], SIGN_IN), Asked::new(&["open", "gog"], STORE));
        let mut queue = Queue::default();
        open_again(epic.clone(), &mut queue, &data_dir);
        assert_eq!(queue.next(), None, "nobody asked");
        std::fs::write(data_dir.join(SIGN_IN_REQUEST), "").unwrap();
        queue.ask(gog.clone(), Some(&epic));
        open_again(epic.clone(), &mut queue, &data_dir);
        assert_eq!((queue.next(), queue.next()), (Some(gog), Some(epic.clone())), "after what was asked for before");
        open_again(epic.clone(), &mut queue, &data_dir);
        assert_eq!(queue.next(), None, "once");
        std::fs::remove_dir_all(&data_dir).unwrap();
    }

    #[test]
    fn the_containers_page_waits_for_no_window_of_an_update() {
        assert!(!is_busy_with(UPDATING, true));
        assert!(is_busy_with(UPDATING, false) && is_busy_with(SIGN_IN, true) && is_busy_with(ELSEWHERE, true));
    }

    #[test]
    fn a_look_at_the_sign_ins_keeps_nobody_waiting() {
        assert!(!is_claim_run(SIGN_INS) && !is_busy_with(SIGN_INS, true) && !is_busy_with(SIGN_INS, false));
        assert!(asks_the_stores(&["claim".into(), "--sign-ins".into()]) && !asks_the_stores(&["signin".into(), "gog".into()]));
    }

    #[cfg(unix)]
    #[test]
    fn a_look_ends_when_its_input_does_and_is_stopped_if_it_does_not() {
        for (script, is_success) in [("read line; cat; exit 0", true), ("exec sleep 30", false)] {
            let mut process = Command::new("sh").args(["-c", script]).stdin(Stdio::piped()).spawn().unwrap();
            writeln!(process.stdin.as_mut().unwrap(), "go").unwrap();
            let begin = Instant::now();
            end(&mut process, Duration::from_millis(if is_success { 10_000 } else { 200 }));
            assert_eq!(process.wait().unwrap().success(), is_success, "{script}");
            assert!(begin.elapsed() < Duration::from_secs(9), "{script}");
        }
    }

    #[test]
    fn a_quiet_start_opens_the_window_only_when_asked() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-quiet-test-{}", std::process::id()));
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
        assert!(is_settled(Some("{\"looked_for_update\":5}")), "a user from before Lootnap turned it on");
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
        let data_dir = std::env::temp_dir().join(format!("lootnap-open-test-{}", std::process::id()));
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
    fn a_program_that_is_gone_is_not_started_anew() {
        assert!(!is_missing(std::env::current_exe()));
        assert!(is_missing(Ok("/nonexistent/F G.app/Contents/MacOS/lootnap".into())));
    }

    #[test]
    fn only_a_run_that_ran_is_this_starts_check() {
        let is_done = |args: &[&str], code| is_check_done(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>(), code);
        for code in [Some(0), Some(1), None] {
            assert!(is_done(&["claim", "--scheduled"], code), "{code:?}");
        }
        assert!(!is_done(&["claim", "--scheduled"], Some(EXIT_BUSY)), "it never had the webview");
        assert!(!is_done(&["update"], Some(0)));
    }

    #[test]
    fn after_a_scheduled_run_that_failed_the_stores_are_asked_by_themselves() {
        assert!(has_asked_nobody(Some(1), false), "its next try is an hour away or more");
        assert!(has_asked_nobody(None, false) && has_asked_nobody(Some(101), false), "it died, and only the start of Lootnap brings a check");
        assert!(!has_asked_nobody(None, true), "the check comes again within 15 minutes");
        assert!(!has_asked_nobody(Some(0), false));
    }

    #[test]
    fn a_run_that_was_killed_or_crashed_has_died() {
        assert!(has_died(None) && has_died(Some(6)) && has_died(Some(101)));
        assert!(!has_died(Some(0)) && !has_died(Some(1)) && !has_died(Some(EXIT_BUSY)));
    }

    #[test]
    fn a_look_for_an_update_that_was_cut_short_is_due_in_an_hour() {
        const NOW: u64 = 1_800_000_000_000;
        let saved = Some(update::counts_from(None, NOW));
        assert!(!update::is_check_due(saved, NOW + 59 * 60_000));
        assert!(update::is_check_due(saved, NOW + 60 * 60_000));
    }

    #[cfg(unix)]
    #[test]
    fn a_new_version_that_ends_at_once_has_failed() {
        let watch = |script: &str| {
            let mut process = Command::new("sh").args(["-c", script]).spawn().unwrap();
            let is_failed = ends_with_an_error(&mut process, Duration::from_millis(500));
            let _ = process.kill();
            process.wait().unwrap();
            is_failed
        };
        assert!(watch("exit 1"));
        assert!(!watch("exec sleep 5"), "it waits for the old one's lock");
        assert!(!watch("exit 0"), "the user quit it");
    }

    #[test]
    fn a_process_the_user_started_fails_out_loud() {
        assert_eq!(failure_notice(CLAIMING, Some(0)), None);
        assert!(failure_notice(CLAIMING, Some(EXIT_BUSY)).unwrap().contains("already open"));
        assert!(failure_notice(CLAIMING, Some(1)).unwrap().contains("Last check"));
        // 6: the run ended without a result.
        for code in [None, Some(6)] {
            let text = failure_notice(CLAIMING, code).unwrap();
            assert!(text.contains("unexpectedly") && !text.contains("Last check"), "{text}");
        }
        assert!(failure_notice(SIGN_IN, Some(1)).unwrap().contains("store window"));
    }
}
