//! Alt or F10 alone means "to this window's menu" on Windows. Lootnap's windows have none, and Windows still waits for the next key there.
//! The page's browser waits with it, so the page stands still, and one that is still loading stays white. No user has to press it: tao does
//! that itself where Windows refuses to bring a window to the front (`force_window_active`), which hits whatever window is in use then.

use std::ffi::c_void;

use tauri::{Builder, Wry};

type Procedure = unsafe extern "system" fn(*mut c_void, u32, usize, isize, usize, usize) -> isize;

#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(window: *mut c_void, procedure: Procedure, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(window: *mut c_void, procedure: Procedure, id: usize) -> i32;
    fn DefSubclassProc(window: *mut c_void, message: u32, first: usize, second: isize) -> isize;
}

const ID: usize = 0x4c4e;

/// For every window of that app, popups too. Alt with another key stays as it is, such as Alt+Space and Alt+F4.
pub fn ignored_by(builder: Builder<Wry>) -> Builder<Wry> {
    let plugin = tauri::plugin::Builder::<Wry>::new("alt-key").on_window_ready(|window| {
        if let Ok(handle) = window.hwnd() {
            // SAFETY: Tauri calls this on the main thread, whose window it is, and `procedure` takes itself away before the window is gone.
            unsafe { SetWindowSubclass(handle.0, procedure, ID, 0) };
        }
    });
    builder.plugin(plugin.build())
}

unsafe extern "system" fn procedure(window: *mut c_void, message: u32, first: usize, second: isize, _: usize, _: usize) -> isize {
    const WM_NCDESTROY: u32 = 0x82;
    if is_menu_key(message, first, second) {
        return 0;
    }
    // SAFETY: the arguments are those Windows called this with.
    unsafe {
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(window, procedure, ID);
        }
        DefSubclassProc(window, message, first, second)
    }
}

fn is_menu_key(message: u32, command: usize, key: isize) -> bool {
    const WM_SYSCOMMAND: u32 = 0x112;
    const SC_KEYMENU: usize = 0xF100;
    // Windows uses the last four bits itself.
    message == WM_SYSCOMMAND && command & 0xFFF0 == SC_KEYMENU && key == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_alt_alone_is_ignored() {
        assert!(is_menu_key(0x112, 0xF100, 0));
        assert!(is_menu_key(0x112, 0xF102, 0));
        assert!(!is_menu_key(0x112, 0xF100, ' ' as isize), "Alt+Space opens the window's own menu");
        assert!(!is_menu_key(0x112, 0xF060, 0), "closing");
        assert!(!is_menu_key(0x105, 0xF100, 0));
    }
}
