//! Desktop notifications, and whether anyone is there to see one.

/// Never fails a run: a notification that cannot be shown is printed instead.
pub fn show(title: &str, body: &str) {
    if let Err(error) = send(title, body) {
        eprintln!("fgcd: no notification shown ({error}): {title}: {body}");
    }
}

// shortcut: macOS shows it as Script Editor's, since only a signed app has notifications of its own; use
// UNUserNotificationCenter once FGCD is signed.
#[cfg(target_os = "macos")]
fn send(title: &str, body: &str) -> Result<(), String> {
    let script = "on run {theTitle, theBody}\ndisplay notification theBody with title theTitle\nend run";
    let status = std::process::Command::new("/usr/bin/osascript").args(["-e", script, "--", title, body]).status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(status.to_string()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(not(target_os = "macos"))]
fn send(title: &str, body: &str) -> Result<(), String> {
    notify_rust::Notification::new().summary(title).body(body).show().map(|_| ()).map_err(|error| error.to_string())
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

// shortcut: always taken as present, ask the desktop for its idle time once FGCD is tried there.
#[cfg(not(target_os = "macos"))]
pub fn is_user_present() -> bool {
    true
}
