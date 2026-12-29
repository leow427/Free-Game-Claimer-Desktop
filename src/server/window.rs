//! `lootnap window` on a computer that is connected to a server: the server's own page (docs/server.md), in a window as the main window.
//! The tray holds both ends of it as src/window.rs says.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::mpsc;

use serde_json::{Value, json};
use tauri::webview::NewWindowResponse;
use tauri::{Manager, RunEvent, Theme, Url, WebviewUrl, WebviewWindowBuilder};

use super::tunnel::Tunnel;
use super::{Client, Connection};
use crate::window::{BACKGROUND, WINDOW, WindowEvent, listen_to_tray, open_in_browser, save_csv};
use crate::{secret, store_window};

/// The page's cache, apart from that of the main window, which may be closing just now.
const PROFILE: [u8; 16] = *b"lootnap's server";

pub fn run(context: tauri::Context, connection: Connection) -> ! {
    let client = match connection {
        Connection::To(server) => Some(Client::new(server)),
        Connection::Damaged => None,
    };
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| webview.app_handle().exit(1));
    let app = builder
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Regular);
            let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            let word = secret::random();
            let address = Url::parse(&format!("http://{}:{port}/{word}", Ipv4Addr::LOCALHOST))?;
            let title = client.as_ref().map_or("Lootnap".into(), |client| format!("Lootnap on {}", client.server.name()));
            let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::External(address))
                .title(title)
                .inner_size(1100.0, 760.0)
                .min_inner_size(360.0, 320.0)
                .prevent_overflow()
                .center()
                .theme(Some(Theme::Dark))
                .background_color(BACKGROUND)
                .profile_identifier(PROFILE)
                .on_navigation(move |url| url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port() == Some(port))
                // The page has this computer open its links (page/window-links.ts).
                .on_new_window(|_, _| NewWindowResponse::Deny);
            #[cfg(target_os = "linux")]
            let window = window.data_directory(app.path().app_local_data_dir()?.join("server-window"));
            let window = window.build()?;
            let handle = app.handle().clone();
            let own = move |call: &Value| {
                let text = |name: &str| call[name].as_str().ok_or(format!("no {name}"));
                match text("op")? {
                    // The server may not have this computer start anything else.
                    "open" => match Url::parse(text("url")?) {
                        Ok(url) if url.scheme() == "https" => open_in_browser(&handle, url.as_str()),
                        _ => Err("not a web address".into()),
                    },
                    "saveCsv" => save_csv(text("text")?).map(Value::from),
                    op => Err(format!("unknown call {op}")),
                }
            };
            let tunnel = Arc::new(Tunnel { client, word, own: Box::new(own) });
            tauri::async_runtime::spawn(async move { tunnel.serve(tokio::net::TcpListener::from_std(listener).expect("it is not blocking")).await });
            let (events, received) = mpsc::channel();
            listen_to_tray(window.clone(), events);
            std::thread::spawn(move || {
                for event in received {
                    if let WindowEvent::Say(text) = event {
                        // Not on the page that says that there is no connection.
                        let _ = window.eval(format!("globalThis.__lootnap?.notice({})", json!(text)));
                    }
                }
            });
            Ok(())
        })
        .build(context)
        .expect("the app starts");
    let code = app.run_return(|app, event| {
        // As in src/window.rs.
        if let RunEvent::Ready = event
            && let Some(window) = app.get_webview_window(WINDOW)
        {
            store_window::show(&window);
        }
    });
    std::process::exit(code)
}
