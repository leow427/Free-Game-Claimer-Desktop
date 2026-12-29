//! A computer and its server, the whole way but for the windows and the container's web server: a link, a certificate that no system
//! trusts, the page's own process behind it and the tunnel in front of it.

use std::path::PathBuf;
use std::pin::pin;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};

use super::tunnel::{Tunnel, first_of};
use super::*;
use crate::computers::Computers;
use crate::window::{WindowEvent, served};

fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let content = parts.concat();
    let length = match content.len() as u16 {
        short @ ..128 => vec![short as u8],
        longer @ ..256 => vec![0x81, longer as u8],
        long => [&[0x82], long.to_be_bytes().as_slice()].concat(),
    };
    [&[tag], length.as_slice(), &content].concat()
}

/// As the container makes itself one: of nobody anybody knows.
fn certificate() -> (CertificateDer<'static>, PrivatePkcs8KeyDer<'static>) {
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let pair = Ed25519KeyPair::from_pkcs8(key.as_ref()).unwrap();
    let algorithm = der(0x30, &[&[6, 3, 0x2b, 0x65, 0x70]]);
    let nobody = der(0x30, &[]);
    let years = der(0x30, &[&der(0x17, &[b"260101000000Z"]), &der(0x17, &[b"460101000000Z"])]);
    let public = der(0x30, &[&algorithm, &der(3, &[&[0], pair.public_key().as_ref()])]);
    let signed = der(0x30, &[&[0xa0, 3, 2, 1, 2], &[2, 1, 1], &algorithm, &nobody, &years, &nobody, &public]);
    let signature = der(3, &[&[0], pair.sign(&signed).as_ref()]);
    (der(0x30, &[&signed, &algorithm, &signature]).into(), key.as_ref().to_vec().into())
}

struct Home {
    dir: PathBuf,
    port: u16,
    certificate: String,
    /// All that came through to behind the certificate.
    came: Arc<Mutex<Vec<u8>>>,
    page: Sender<WindowEvent>,
    computers: Arc<Mutex<Computers>>,
}

/// A connection to the page's own process, as the container's web server opens them.
fn socket(page: &Sender<WindowEvent>, computers: &Arc<Mutex<Computers>>) -> std::os::unix::net::UnixStream {
    let (ours, its) = std::os::unix::net::UnixStream::pair().unwrap();
    let (page, computers) = (page.clone(), computers.clone());
    std::thread::spawn(move || crate::web::answer(&its, &page, &computers));
    ours
}

impl Home {
    fn new(name: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("lootnap-home-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let page = served(crate::storage::Storage::open(dir.join("storage.json")).unwrap());
        let computers = Arc::new(Mutex::new(Computers::open(&dir)));

        let (certificate, key) = certificate();
        let known = secret::hash(&certificate);
        let config = ServerConfig::builder_with_provider(Arc::new(certificate::crypto())).with_safe_default_protocol_versions().unwrap();
        let config = config.with_no_client_auth().with_single_cert(vec![certificate], key.into()).unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = tauri::async_runtime::block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let port = listener.local_addr().unwrap().port();
        let came = Arc::new(Mutex::new(Vec::new()));
        let (heard, to, known_there) = (came.clone(), page.clone(), computers.clone());
        tauri::async_runtime::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (acceptor, heard, to, known_there) = (acceptor.clone(), heard.clone(), to.clone(), known_there.clone());
                tauri::async_runtime::spawn(async move {
                    let (mut from_user, mut to_user) = tokio::io::split(acceptor.accept(stream).await?);
                    let socket = socket(&to, &known_there);
                    socket.set_nonblocking(true)?;
                    let (mut from_page, mut to_page) = UnixStream::from_std(socket)?.into_split();
                    let up = pin!(async {
                        let mut bytes = [0; 4096];
                        while let length @ 1.. = from_user.read(&mut bytes).await? {
                            heard.lock().unwrap().extend(&bytes[..length]);
                            to_page.write_all(&bytes[..length]).await?;
                        }
                        Ok(())
                    });
                    let down = pin!(async {
                        tokio::io::copy(&mut from_page, &mut to_user).await?;
                        to_user.shutdown().await
                    });
                    // As nginx does it: whoever leaves ends it for both.
                    first_of(up, down).await
                });
            }
        });
        Home { dir, port, certificate: known, came, page, computers }
    }

    /// What the page does for somebody who has signed in to it.
    fn on_page(&self, call: Value) -> Value {
        let mut socket = socket(&self.page, &self.computers);
        let body = call.to_string();
        let head = format!("POST /call HTTP/1.0\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len());
        std::io::Write::write_all(&mut socket, (head + &body).as_bytes()).unwrap();
        let answer = std::io::read_to_string(socket).unwrap();
        serde_json::from_str::<Value>(answer.split_once("\r\n\r\n").unwrap().1).unwrap()["value"].take()
    }

    fn link(&self, certificate: &str) -> String {
        let word = self.on_page(json!({ "op": "addComputer" }))["word"].as_str().unwrap().to_string();
        format!("https://127.0.0.1:{}/#connect={word}.{certificate}", self.port)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What the window's webview gets for a request, up to its end or to `until`.
fn browse(port: u16, request: &str, until: &str) -> String {
    let request = request.replace('\n', "\r\n");
    tauri::async_runtime::block_on(async {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        let read = async {
            while until.is_empty() || !String::from_utf8_lossy(&answer).contains(until) {
                if stream.read_buf(&mut answer).await.unwrap() == 0 {
                    break;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), read).await.expect("an answer in time");
        String::from_utf8_lossy(&answer).into_owned()
    })
}

#[test]
fn a_link_connects_a_computer_once_and_the_server_then_answers_it() {
    let home = Home::new("link");
    let link = home.link(&home.certificate);
    let server = connect(&link, &home.dir).unwrap();
    assert_eq!(connection(&home.dir), Some(Connection::To(server.clone())));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(home.dir.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(connect(&link, &home.dir).unwrap_err().contains("used before"));

    let menu = View { status: vec!["Last run, 1 hour ago: claimed: A".into()], ..View::default() };
    home.page.send(WindowEvent::Menu(menu.clone())).unwrap();
    let client = Client::new(server.clone());
    let status: Status = serde_json::from_value(client.call(&json!({ "op": "status" })).unwrap()).unwrap();
    assert_eq!((status.menu, status.version.as_str()), (menu, env!("CARGO_PKG_VERSION")));
    assert_eq!(client.call(&json!({ "op": "claim" })), Ok(Value::Null));
    home.page.send(WindowEvent::Tray(crate::window::State { is_busy: true, is_claiming: true, ..Default::default() })).unwrap();
    assert_eq!(client.call(&json!({ "op": "claim" })), Err(Trouble::Refused("busy".into())));

    let listed = home.on_page(json!({ "op": "computers" }));
    let id = &listed["computers"][0]["id"];
    home.on_page(json!({ "op": "removeComputer", "id": id }));
    assert_eq!(client.call(&json!({ "op": "status" })), Err(Trouble::Removed));
    assert_eq!(connection(&home.dir), Some(Connection::To(server)), "it still claims nothing by itself");
}

#[test]
fn whoever_has_another_certificate_gets_nothing() {
    let home = Home::new("stranger");
    for other in ["", &"0".repeat(64)] {
        let link = home.link(other);
        assert_eq!(connect(&link, &home.dir).unwrap_err(), Trouble::Stranger.to_string());
    }
    assert_eq!(connection(&home.dir), None);
    assert!(home.came.lock().unwrap().is_empty(), "not even the word");
}

#[test]
fn a_server_that_is_off_is_away() {
    let home = Home::new("off");
    let server = Server { port: 1, ..connect(&home.link(&home.certificate), &home.dir).unwrap() };
    assert!(matches!(Client::new(server).call(&json!({ "op": "status" })), Err(Trouble::Away(_))));
}

#[test]
fn the_window_and_nobody_else_sees_the_servers_page() {
    let home = Home::new("window");
    let server = connect(&home.link(&home.certificate), &home.dir).unwrap();
    let listener = tauri::async_runtime::block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    let own = |call: &Value| Ok(if call["op"] == "start" { json!("var own;") } else { json!([call]) });
    let tunnel = Tunnel { client: Some(Client::new(server.clone())), word: "word".into(), own: Box::new(own) };
    tauri::async_runtime::spawn(async move { Arc::new(tunnel).serve(listener).await });

    let json = "Content-Type: application/json";
    for request in ["GET / HTTP/1.1\n\n", "GET /events HTTP/1.1\nCookie: lootnap=other\n\n", "GET /words HTTP/1.1\n\n", "GET /word/call HTTP/1.1\n\n", "GET /own.js HTTP/1.1\n\n"] {
        assert!(browse(port, request, "").starts_with("HTTP/1.1 403 "), "{request}");
    }
    let own = |length: usize, body: &str| format!("POST /own HTTP/1.1\nCookie: lootnap=word\n{json}\nContent-Length: {length}\n\n{body}");
    assert!(browse(port, &own(2, "{}").replace("word\n", "x\n"), "").starts_with("HTTP/1.1 403 "));

    let first = browse(port, "GET /word HTTP/1.1\nHost: x\n\n", "");
    assert!(first.starts_with("HTTP/1.1 302 ") && first.contains("Location: /\r\nSet-Cookie: lootnap=word; HttpOnly; SameSite=Lax"), "{first}");
    let store = browse(port, "GET /word/store HTTP/1.1\nHost: x\n\n", "");
    assert!(store.starts_with("HTTP/1.1 302 ") && store.contains("Location: /store\r\n"), "{store}");
    let get = |path: &str, until: &str| browse(port, &format!("GET {path} HTTP/1.1\nHost: 127.0.0.1\nCookie: lootnap=word\n\n"), until);
    // The ordinary window's page with its own look, not the one for a browser. What is of this computer comes after what is of the server.
    let scripts = ["start", "own", "window", "computer"].map(|name| format!("<script src=\"/{name}.js\"></script>")).concat();
    assert!(get("/", "").ends_with(&format!("<link rel=\"stylesheet\" href=\"/window.css\"><div id=\"root\"></div>{scripts}</html>")));
    for (path, bundle) in [("/window.js", "window.js"), ("/window.css", "window.css"), ("/computer.js", "computer.js"), ("/store.js", "store.js")] {
        let bundled = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist").join(bundle)).unwrap();
        assert!(get(path, "").ends_with(&bundled), "{path}");
    }
    assert!(get("/store", "").contains("/store.js"));
    assert!(get("/start.js", "").contains("var __lootnapIsComputer = true;"));
    assert!(get("/own.js", "").ends_with("\r\n\r\nvar own;"));
    assert!(get("/events?a", "\n\n").contains("\"hello\"") || get("/events?a", "hello").contains("\"hello\""));
    let call = r#"{"op":"mayNotify"}"#;
    let called = format!("POST /call HTTP/1.1\nCookie: lootnap=word\n{json}\nContent-Length: {}\n\n{call}", call.len());
    assert!(browse(port, &called, "").ends_with(r#"{"value":true}"#));
    assert!(browse(port, &own(9, r#"{"op":"a"}"#), "").starts_with("HTTP/1.1 400 "), "cut off");
    assert!(browse(port, &own(10, r#"{"op":"a"}"#), "").ends_with(r#"{"value":[{"op":"a"}]}"#));
    let came = String::from_utf8_lossy(&home.came.lock().unwrap()).into_owned();
    assert!(!came.contains("lootnap=word") && !came.contains("/own"), "the server hears nothing of either");

    Client::new(server).call(&json!({ "op": "leave" })).unwrap();
    for path in ["/", "/store"] {
        let after = get(path, "");
        assert!(after.contains("This computer was removed on the server's page.") && after.contains("http-equiv=\"refresh\""), "{after}");
    }
    assert!(get("/window.js", "").starts_with("HTTP/1.1 401 "));
}

#[test]
fn a_computer_can_have_the_page_of_a_browser() {
    let home = Home::new("wide");
    connect(&home.link(&home.certificate), &home.dir).unwrap();
    set_wide(true, &home.dir).unwrap();
    let Some(Connection::To(server)) = connection(&home.dir) else { panic!("connected") };
    let listener = tauri::async_runtime::block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    let tunnel = Tunnel { client: Some(Client::new(server)), word: "word".into(), own: Box::new(|_| Ok(Value::Null)) };
    tauri::async_runtime::spawn(async move { Arc::new(tunnel).serve(listener).await });
    let get = |path: &str| browse(port, &format!("GET {path} HTTP/1.1\nHost: 127.0.0.1\nCookie: lootnap=word\n\n"), "");
    // What is of this computer comes after what is of the server here too.
    let scripts = ["start", "own", "web"].map(|name| format!("<script src=\"/{name}.js\"></script>")).concat();
    assert!(get("/").ends_with(&format!("<link rel=\"stylesheet\" href=\"/web.css\"><div id=\"root\"></div>{scripts}</html>")));
    for bundle in ["web.js", "web.css"] {
        let bundled = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist").join(bundle)).unwrap();
        assert!(get(&format!("/{bundle}")).ends_with(&bundled), "{bundle}");
    }
    assert!(get("/store").contains("/store.js"), "a store's window is the same");
}

#[test]
fn the_server_hears_that_the_window_was_closed() {
    let home = Home::new("closed");
    let server = connect(&home.link(&home.certificate), &home.dir).unwrap();
    let listener = tauri::async_runtime::block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    let tunnel = Tunnel { client: Some(Client::new(server)), word: "word".into(), own: Box::new(|_| Ok(Value::Null)) };
    tauri::async_runtime::spawn(async move { Arc::new(tunnel).serve(listener).await });
    // Each connection to the page's process has one.
    let connections = || Arc::strong_count(&home.computers);
    let none = connections();
    // It leaves once the stream has begun.
    browse(port, "GET /events?a HTTP/1.1\nCookie: lootnap=word\n\n", "hello");
    let is_over = || connections() == none;
    assert!(!is_over(), "the server looks once a second");
    assert!((0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        is_over()
    }));
}
