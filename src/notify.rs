//! Desktop notifications, and whether anyone is there to see one.

use crate::{container, news};
#[cfg(target_os = "macos")]
pub use macos::is_bundled;

/// Lootnap's icon in the words of each system, for what Lootnap tells the user.
pub const GIFT_BOX: &str = if cfg!(target_os = "macos") {
    "the gift box in the menu bar"
} else if cfg!(target_os = "windows") {
    // Windows 11 hides new icons there.
    "the gift box by the clock (maybe behind the ^ arrow)"
} else {
    "the gift box in the system tray"
};

/// What opens the icon's menu. On Windows a left click opens the window, as with other programs there.
const MENU_CLICK: &str = if cfg!(target_os = "windows") { "right-click" } else { "click" };

const ON_PAGE: &str = " on Lootnap's page.";

/// What a server says to whoever looks at its page, for a computer that is connected to it.
pub fn on_a_computer(body: &str) -> String {
    match body.split_once(ON_PAGE) {
        // src/claim/store_pages.rs: its window comes up by itself.
        Some((before, "")) if before.ends_with("Do it") => format!("{} Open Lootnap to do it.", before.trim_end_matches(" Do it")),
        Some((what, more)) => in_menu(what) + more,
        None => body.into(),
    }
}

/// `what` the user is to do in the menu, first: Windows and Ubuntu cut a notification after some words. The container's page has
/// the same choices (page/web-menu.tsx).
pub fn in_menu(what: &str) -> String {
    if container::is_inside() { format!("{what}{ON_PAGE}") } else { format!("{what} in Lootnap's menu: {MENU_CLICK} {GIFT_BOX}.") }
}

/// Where a click on a notification goes. On macOS it opens Lootnap by itself.
#[cfg(not(target_os = "macos"))]
static CLICKS: std::sync::OnceLock<std::sync::mpsc::Sender<String>> = std::sync::OnceLock::new();

/// Has a click on a notification of this process open the window: `clicks` gets "open".
#[cfg(not(target_os = "macos"))]
pub fn open_on_click(clicks: std::sync::mpsc::Sender<String>) {
    let _ = CLICKS.set(clicks);
}

#[cfg(not(target_os = "macos"))]
fn clicked() {
    if let Some(clicks) = CLICKS.get() {
        let _ = clicks.send("open".into());
    }
}

/// What Lootnap says unasked. Ubuntu cuts both to one line, so the title says what it is about and `body` starts with what to do.
#[derive(Debug, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

impl Notice {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Notice {
        Notice { title: title.into(), body: body.into() }
    }
}

/// Never fails a run: a notification that cannot be shown is printed instead.
pub fn show(title: &str, body: &str) {
    try_show(title, body);
}

/// For the answer to something the user did. If macOS has yet to ask them whether Lootnap may show it, it asks now, and the
/// answer comes once they said yes.
pub fn show_answer(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    if macos::is_bundled() && macos::is_unasked() {
        return macos::show_once_allowed(title, body);
    }
    show(title, body);
}

/// The same as `show`; gives whether the system took it.
pub fn try_show(title: &str, body: &str) -> bool {
    let sent = send(title, body);
    match &sent {
        Ok(()) => news::keep(title, body),
        Err(error) => eprintln!("lootnap: no notification shown ({error}): {title}: {body}"),
    }
    sent.is_ok()
}

/// Whether the user lets Lootnap show notifications. Without an answer from macOS in time, nothing says that they do not.
#[cfg(target_os = "macos")]
pub fn is_allowed() -> bool {
    !macos::is_bundled() || macos::is_authorized().unwrap_or(true)
}

#[cfg(not(target_os = "macos"))]
pub fn is_allowed() -> bool {
    !is_denied()
}

/// Whether the user said no. Before macOS has asked them, neither this nor `is_allowed` is so.
#[cfg(target_os = "macos")]
pub fn is_denied() -> bool {
    macos::is_bundled() && macos::status().is_ok_and(macos::is_no)
}

/// Windows has no answer for a program it has not met yet.
#[cfg(target_os = "windows")]
pub fn is_denied() -> bool {
    use windows::UI::Notifications::ToastNotificationManager;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&app_id().into());
    is_off(notifier.and_then(|notifier| notifier.Setting()).ok().map(|setting| setting.0))
}

/// `setting`: Windows's NotificationSetting. 1 to 3: off for this app, for this user or by an administrator. 4 is about a store app's manifest.
#[cfg(any(target_os = "windows", test))]
fn is_off(setting: Option<i32>) -> bool {
    matches!(setting, Some(1..=3))
}

/// GNOME's switch for Lootnap alone. "Do Not Disturb" (`show-banners`) is no such no: what comes meanwhile waits in GNOME's list.
#[cfg(target_os = "linux")]
pub fn is_denied() -> bool {
    use gtk::gio::{Settings, SettingsSchemaSource, prelude::SettingsExt};
    const OF_AN_APP: &str = "org.gnome.desktop.notifications.application";
    // The name of Lootnap's entry among the applications (`send`), which GNOME writes in small letters here.
    const LOOTNAP: &str = "/org/gnome/desktop/notifications/application/lootnap/";
    // Other desktops may have the schema and go by settings of their own. Without the look, a missing one ends the program.
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| desktop.contains("GNOME"))
        && SettingsSchemaSource::default()
            .and_then(|source| source.lookup(OF_AN_APP, true))
            .is_some_and(|schema| schema.has_key("enable"))
        && !Settings::with_path(OF_AN_APP, LOOTNAP).boolean("enable")
}

/// What container/rootfs/usr/local/bin/pass-on goes by.
#[cfg(unix)]
const ADDRESSES: [&str; 2] = ["LOOTNAP_NOTIFY_URLS", "FGCD_NOTIFY_URLS"];

/// Whether the container's notifications go to a service of the user's. Without one only connected computers show them (src/news.rs).
#[cfg(unix)]
pub fn is_passed_on() -> bool {
    has_address(|name| std::env::var(name).ok())
}

#[cfg(unix)]
fn has_address(set: impl Fn(&str) -> Option<String>) -> bool {
    ADDRESSES.iter().any(|name| set(name).is_some_and(|addresses| !addresses.trim().is_empty()))
}

#[cfg(target_os = "macos")]
fn send(title: &str, body: &str) -> Result<(), String> {
    if macos::is_bundled() { macos::send(title, body) } else { macos::send_as_script_editor(title, body) }
}

/// At the start of each process: macOS may ask the one whose window is in front whether to show a notification, also when
/// another process of Lootnap's sent it.
#[cfg(target_os = "macos")]
pub fn prepare() {
    if macos::is_bundled() {
        macos::center();
    }
}

/// macOS asks the user once, and later calls change nothing. For when the user is there and knows what Lootnap is:
/// an unanswered question counts as a no.
#[cfg(target_os = "macos")]
pub fn ask_permission() {
    if macos::is_bundled() {
        macos::ask_permission();
    }
}

#[cfg(target_os = "windows")]
fn send(title: &str, body: &str) -> Result<(), String> {
    use tauri_winrt_notification::Toast;
    let toast = Toast::new(app_id()).title(title).text2(body).on_activated(|_| {
        clicked();
        Ok(())
    });
    toast.show().map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
fn send(title: &str, body: &str) -> Result<(), String> {
    const APP: &str = "Lootnap";
    let mut notification = notify_rust::Notification::new();
    // An installed Lootnap's entry among the applications has its name and icon.
    notification.appname(APP).hint(notify_rust::Hint::DesktopEntry(APP.into()));
    // "default" is a click on the notification itself.
    let shown = notification.summary(title).body(body).action("default", "Open").show();
    let handle = shown.map_err(|error| error.to_string())?;
    // Until the notification is gone.
    std::thread::spawn(move || {
        handle.wait_for_action(|action| {
            if action == "default" {
                clicked();
            }
        });
    });
    Ok(())
}

/// `identifier` in tauri.conf.json, which the installer gives Lootnap's entry in the Start menu.
pub const IDENTIFIER: &str = "io.github.leow427.lootnap";

/// The entry itself, named after `productName`, among the user's programs.
#[cfg(any(target_os = "windows", test))]
const START_MENU_ENTRY: &str = r"Microsoft\Windows\Start Menu\Programs\Lootnap.lnk";

/// Windows shows nothing, and says nothing of it, for a program without an entry in the Start menu that gives a name of its
/// own. So without one, not installed or removed by the user, Lootnap uses PowerShell's.
#[cfg(target_os = "windows")]
fn app_id() -> &'static str {
    let has_entry = dirs::data_dir().is_some_and(|roaming| roaming.join(START_MENU_ENTRY).exists());
    if has_entry { IDENTIFIER } else { tauri_winrt_notification::Toast::POWERSHELL_APP_ID }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::io::Write;
    use std::ptr::NonNull;
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Mutex, Once};
    use std::time::Duration;

    use block2::{DynBlock, RcBlock};
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AnyThread, define_class, msg_send};
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
        UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationSettings, UNUserNotificationCenter,
        UNUserNotificationCenterDelegate,
    };

    use crate::attempts::now_ms;

    /// It takes milliseconds.
    const ANSWER_LIMIT: Duration = Duration::from_secs(2);

    /// Whether Lootnap may show notifications, while macOS asks the user, and what waits for the answer.
    #[derive(Default)]
    pub struct Question {
        is_open: bool,
        /// Title and body. Only the newest.
        pub waiting: Option<(String, String)>,
    }

    impl Question {
        /// Gives whether macOS is to ask now: not twice at a time.
        pub fn open(&mut self) -> bool {
            !std::mem::replace(&mut self.is_open, true)
        }

        /// Gives what may be shown now.
        pub fn answer(&mut self, is_yes: bool) -> Option<(String, String)> {
            self.is_open = false;
            self.waiting.take().filter(|_| is_yes)
        }
    }

    static QUESTION: Mutex<Question> = Mutex::new(Question { is_open: false, waiting: None });

    /// Outside an app bundle `currentNotificationCenter` throws.
    pub fn is_bundled() -> bool {
        is_app(&NSBundle::mainBundle().bundlePath().to_string())
    }

    /// By the path and not the bundle identifier: Tauri gives a development build one too. Such a build's bundle is the
    /// folder it is in.
    pub fn is_app(bundle_path: &str) -> bool {
        bundle_path.ends_with(".app")
    }

    define_class!(
        // SAFETY: NSObject has no rules for its subclasses, and this one has no Drop.
        #[unsafe(super(NSObject))]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            /// Without an answer macOS shows nothing while a window of Lootnap's is the active one.
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                answer: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                answer.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
            }
        }
    );

    /// With its delegate, from the first call on.
    pub fn center() -> Retained<UNUserNotificationCenter> {
        static HAS_DELEGATE: Once = Once::new();
        let center = UNUserNotificationCenter::currentNotificationCenter();
        HAS_DELEGATE.call_once(|| {
            // SAFETY: NSObject's init, with its signature.
            let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
            center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            // The center does not keep it alive.
            std::mem::forget(delegate);
        });
        center
    }

    pub fn is_unasked() -> bool {
        status() == Ok(UNAuthorizationStatus::NotDetermined)
    }

    /// Waits for nothing, since the user may take a while.
    pub fn show_once_allowed(title: &str, body: &str) {
        if let Ok(mut question) = QUESTION.lock() {
            question.waiting = Some((title.into(), body.into()));
        }
        ask_permission();
    }

    pub fn ask_permission() {
        if !QUESTION.lock().is_ok_and(|mut question| question.open()) {
            return;
        }
        let answered = RcBlock::new(|is_granted: Bool, error: *mut NSError| {
            let waiting = QUESTION.lock().ok().and_then(|mut question| question.answer(is_granted.as_bool()));
            if let Some((title, body)) = waiting {
                hand_over(&title, &body, None);
            }
            let problem = match result(error) {
                Err(error) => error,
                Ok(()) if !is_granted.as_bool() => "the user said no".into(),
                Ok(()) => return,
            };
            // Not `eprintln!`: a panic may not cross into macOS's code.
            let _ = writeln!(std::io::stderr(), "lootnap: no notifications will be shown: {problem}");
        });
        center().requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &answered);
    }

    pub fn is_authorized() -> Result<bool, String> {
        status().map(|status| status == UNAuthorizationStatus::Authorized)
    }

    pub fn is_no(status: UNAuthorizationStatus) -> bool {
        ![UNAuthorizationStatus::Authorized, UNAuthorizationStatus::NotDetermined].contains(&status)
    }

    pub fn status() -> Result<UNAuthorizationStatus, String> {
        let center = center();
        answer(|sender| {
            center.getNotificationSettingsWithCompletionHandler(&RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
                // SAFETY: macOS passes settings that live as long as the call.
                let _ = sender.send(unsafe { settings.as_ref() }.authorizationStatus());
            }));
        })
    }

    /// Returns once macOS has it, since the process may end right after.
    pub fn send(title: &str, body: &str) -> Result<(), String> {
        // Without permission macOS takes a notification, reports no error and shows nothing.
        if !is_authorized()? {
            return Err("Lootnap has no permission; System Settings, Notifications".into());
        }
        answer(|sender| {
            let handed_over = RcBlock::new(move |error: *mut NSError| {
                let _ = sender.send(result(error));
            });
            hand_over(title, body, Some(&handed_over));
        })?
    }

    fn hand_over(title: &str, body: &str, handed_over: Option<&DynBlock<dyn Fn(*mut NSError)>>) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        // A second one with the same name would replace the first.
        let name = NSString::from_str(&format!("{}-{}", std::process::id(), now_ms()));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&name, &content, None);
        center().addNotificationRequest_withCompletionHandler(&request, handed_over);
    }

    /// Waits for what macOS says, on a thread of its own, so this holds up nothing it needs.
    fn answer<T>(ask: impl FnOnce(Sender<T>)) -> Result<T, String> {
        let (sender, answer) = mpsc::channel();
        ask(sender);
        answer.recv_timeout(ANSWER_LIMIT).map_err(|_| "macOS did not answer in time".into())
    }

    fn result(error: *mut NSError) -> Result<(), String> {
        // SAFETY: macOS passes nil or an error that lives as long as the call.
        match unsafe { error.as_ref() } {
            None => Ok(()),
            Some(error) => Err(error.localizedDescription().to_string()),
        }
    }

    /// Development builds only: the notification is Script Editor's.
    pub fn send_as_script_editor(title: &str, body: &str) -> Result<(), String> {
        let script = "on run {theTitle, theBody}\ndisplay notification theBody with title theTitle\nend run";
        let status = std::process::Command::new("/usr/bin/osascript").args(["-e", script, "--", title, body]).status();
        match status {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(status.to_string()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// Someone used the keyboard or mouse in the last minute, so after a wake or an unlock it is soon true.
#[cfg(target_os = "macos")]
pub fn is_user_present() -> bool {
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    }
    const HID_SYSTEM_STATE: i32 = 1;
    const ANY_INPUT_EVENT: u32 = u32::MAX;
    // SAFETY: a plain query that takes two integers and returns a number.
    unsafe { CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, ANY_INPUT_EVENT) < 60.0 }
}

#[cfg(target_os = "windows")]
pub fn is_user_present() -> bool {
    #[repr(C)]
    struct LastInput {
        size: u32,
        time: u32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetLastInputInfo(last: *mut LastInput) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTickCount() -> u32;
    }
    let mut last = LastInput { size: size_of::<LastInput>() as u32, time: 0 };
    // SAFETY: the struct is Windows' LASTINPUTINFO with its size filled in, and outlives the call.
    unsafe { GetLastInputInfo(&mut last) == 0 || is_recent(last.time, GetTickCount()) }
}

/// Both in milliseconds since the computer started, which begin again at 0 after 49 days.
#[cfg(any(target_os = "windows", test))]
fn is_recent(input: u32, now: u32) -> bool {
    now.wrapping_sub(input) < 60_000
}

// shortcut: always taken as present, ask for the idle time once one way works on most desktops. X11's needs libXss and says nothing on
// Wayland, and GNOME's and KDE's are each only on their own.
#[cfg(target_os = "linux")]
pub fn is_user_present() -> bool {
    true
}

#[cfg(test)]
mod presence_test {
    use super::is_recent;

    #[test]
    fn who_used_the_computer_in_the_last_minute_is_there() {
        assert!(is_recent(1_000, 1_000) && is_recent(1_000, 60_999));
        assert!(!is_recent(1_000, 61_000));
        assert!(is_recent(u32::MAX - 10, 20), "the count began again meanwhile");
        assert!(!is_recent(u32::MAX - 60_000, 20));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::macos::{Question, is_app, is_bundled, is_no};
    use objc2_user_notifications::UNAuthorizationStatus;

    #[test]
    fn nobody_said_no_before_macos_asked() {
        assert!(!is_no(UNAuthorizationStatus::NotDetermined));
        assert!(!is_no(UNAuthorizationStatus::Authorized));
        assert!(is_no(UNAuthorizationStatus::Denied));
    }

    #[test]
    fn how_the_first_run_ended_waits_for_the_users_yes() {
        let ended = Some(("Lootnap".to_string(), "Check finished: claimed: A.".to_string()));
        let mut question = Question::default();
        question.waiting = ended.clone();
        assert!(question.open());
        assert!(!question.open(), "macOS asks already");
        assert_eq!(question.answer(true), ended);
        assert_eq!(question.answer(true), None, "shown once");
        question.waiting = ended;
        assert!(question.open());
        assert_eq!(question.answer(false), None);
        assert_eq!(question.answer(true), None, "a later yes shows nothing old");
    }

    #[test]
    fn only_an_app_has_notifications_of_its_own() {
        assert!(is_app("/Applications/Lootnap.app"));
        assert!(!is_app("/Users/someone/Lootnap/target/debug"));
        assert!(!is_bundled(), "a test runs outside a bundle, where asking for the notification center throws");
    }
}

#[cfg(test)]
mod tests_on_every_system {
    #[test]
    fn windows_says_off_and_nothing_else_does() {
        // Microsoft's NotificationSetting: for this app, for this user, by an administrator.
        assert!([1, 2, 3].map(Some).into_iter().all(super::is_off));
        // On, a store app's manifest, a value from later, and no answer.
        assert!(![Some(0), Some(4), Some(5), None].into_iter().any(super::is_off));
    }

    #[cfg(unix)]
    #[test]
    fn the_container_passes_notifications_on_once_it_has_an_address() {
        let with = |set: &'static [(&str, &str)]| super::has_address(|name| set.iter().find(|(known, _)| *known == name).map(|(_, value)| value.to_string()));
        assert!(!with(&[]) && !with(&[("LOOTNAP_NOTIFY_URLS", "")]) && !with(&[("LOOTNAP_NOTIFY_URLS", " ")]));
        assert!(with(&[("LOOTNAP_NOTIFY_URLS", "ntfy://a")]));
        assert!(with(&[("LOOTNAP_NOTIFY_URLS", ""), ("FGCD_NOTIFY_URLS", "ntfy://a")]), "from before the new name");
        let script = include_str!("../container/rootfs/usr/local/bin/pass-on");
        assert!(super::ADDRESSES.iter().all(|name| script.contains(name)));
    }

    #[test]
    fn notifications_use_the_name_the_installer_gives() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], super::IDENTIFIER);
        let name = config["productName"].as_str().unwrap();
        assert!(super::START_MENU_ENTRY.ends_with(&format!("\\{name}.lnk")));
    }
}
