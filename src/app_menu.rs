//! macOS: the menu of a process with store windows, for its shortcuts. Tauri's own has a Quit that ends the process at once, in
//! the middle of a claim or before a sign-in is read. This one closes the window in front, as Cmd+W does.

use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{Builder, Manager, Wry};

const QUIT: &str = "quit";

pub fn with_menu(builder: Builder<Wry>) -> Builder<Wry> {
    builder
        .menu(|app| {
            let quit = MenuItemBuilder::with_id(QUIT, "Quit").accelerator("Cmd+Q").build(app)?;
            let own = SubmenuBuilder::new(app, "Lootnap").hide().hide_others().separator().item(&quit).build()?;
            let edit = SubmenuBuilder::new(app, "Edit").undo().redo().separator().cut().copy().paste().select_all().build()?;
            let window = SubmenuBuilder::new(app, "Window").minimize().close_window().build()?;
            MenuBuilder::new(app).items(&[&own, &edit, &window]).build()
        })
        .on_menu_event(|app, event| {
            if event.id() == QUIT {
                for window in app.webview_windows().into_values().filter(|window| window.is_focused().unwrap_or(false)) {
                    let _ = window.close();
                }
            }
        })
}
