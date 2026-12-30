//! The main window as a web page, for Lootnap's container (docs/container.md): the page and the calls of src/window.rs over HTTP, on a
//! socket that only the container's web server has a way to. That one asks for the login and speaks HTTPS. A connected computer
//! (docs/server.md) comes without the login: everything under /computer asks for its key here.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};

use crate::computers::Computers;
use crate::container;
use crate::notify;
use crate::server::{KEY_HEADER, REMOVED};
use crate::window::{self, Page, WindowEvent, file};

const PAGE: &str = "<!DOCTYPE html><html lang=\"en\"><meta charset=\"utf-8\"><title>Lootnap</title>\
    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\"><meta name=\"theme-color\" content=\"#121315\">\
    <link rel=\"icon\" href=\"/icon/48.png\"><link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png\"><link rel=\"manifest\" href=\"/site.webmanifest\">\
    <link rel=\"stylesheet\" href=\"/web.css\"><div id=\"root\"></div><script src=\"/start.js\"></script><script src=\"/web.js\"></script></html>";
const SCRIPT: &[u8] = include_bytes!("../dist/web.js");
const STYLE: &[u8] = include_bytes!("../dist/web.css");
/// Of a connected computer: what it needs beside the main window's own page, and a store's window.
const COMPUTER_SCRIPT: &[u8] = include_bytes!("../dist/computer.js");
const STORE_SCRIPT: &[u8] = include_bytes!("../dist/store.js");
/// As in src/window.rs. `data:` is the pointer the store window's view draws, and no other site may show this page inside its own.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: https:; \
    connect-src 'self' blob: https://formspree.io/f/mjyyanzn; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const IMAGE_TOO_OLD: &str = "your server's image is from before Lootnap could do this. \
    Build it anew: docker compose build --pull --no-cache && docker compose up -d";
const MAX_HEAD: u64 = 16 * 1024;
const MAX_BODY: u64 = 1024 * 1024;
/// How soon Lootnap notices that a page is gone. The web server in between closes a connection that is silent for a minute.
/// shortcut: what a page is told in its last second is lost, until somebody misses it.
const PULSE: Duration = Duration::from_secs(1);

struct Request {
    method: String,
    path: String,
    query: String,
    is_json: bool,
    /// Of a connected computer.
    key: String,
    body: Vec<u8>,
}

pub fn serve(listener: &UnixListener, events: &Sender<WindowEvent>, computers: Computers) {
    let computers = Arc::new(Mutex::new(computers));
    for stream in listener.incoming().flatten() {
        let (events, computers) = (events.clone(), computers.clone());
        // A page that went away in the middle has nothing to hear.
        std::thread::spawn(move || answer(&stream, &events, &computers));
    }
}

fn lock(computers: &Mutex<Computers>) -> MutexGuard<'_, Computers> {
    computers.lock().expect("no thread ends with the computers")
}

/// Tells a page from before an update that it is outdated.
pub fn build() -> String {
    let mut hasher = DefaultHasher::new();
    let window = ["/window.js", "/window.css"].map(window::window_file);
    (SCRIPT, STYLE, COMPUTER_SCRIPT, STORE_SCRIPT, window).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub fn answer(stream: &UnixStream, events: &Sender<WindowEvent>, computers: &Mutex<Computers>) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let Some(mut request) = read(stream) else {
        return write(stream, "400 Bad Request", "text/plain", b"");
    };
    // The id of the connected computer that asks. None: somebody who has signed in.
    let mut computer = None;
    if let Some(path) = request.path.strip_prefix("/computer") {
        if request.method == "POST" && path == "/pair" && request.is_json {
            let asked: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let text = |name: &str| asked[name].as_str().unwrap_or_default();
            let added = lock(computers).add(text("word"), text("name"));
            return write_result(stream, added.map(|key| json!({ "key": key })));
        }
        computer = lock(computers).find(&request.key);
        if computer.is_none() {
            return write(stream, "401 Unauthorized", "text/plain", REMOVED.as_bytes());
        }
        request.path = path.into();
    }
    match (request.method.as_str(), request.path.as_str()) {
        // Another site can have the user's browser send a form here, with the login's cookie, but not JSON.
        ("POST", "/call") if request.is_json => match serde_json::from_slice(&request.body) {
            Ok(call) => {
                // Two steps: the list must not stay locked while the call waits for its answer.
                let about_computers = about_computers(&call, computer.as_deref(), &mut lock(computers));
                let result = about_computers.unwrap_or_else(|| {
                    let (reply, replied) = mpsc::channel();
                    let _ = events.send(WindowEvent::Call(call, Box::new(move |result| drop(reply.send(result)))));
                    replied.recv().unwrap_or(Err("Lootnap is ending".into()))
                });
                write_result(stream, result)
            }
            Err(_) => write(stream, "400 Bad Request", "text/plain", b""),
        },
        // For the web server, before it lets a computer see the desktop.
        ("GET", "/check") if computer.is_some() => write(stream, "200 OK", "text/plain", b""),
        // `own`: the computer answers that one itself (src/server/tunnel.rs).
        ("GET", "/") if computer.is_some() => {
            write(stream, "200 OK", "text/html", window::page("window", &["start", "own", "window", "computer"]).as_bytes())
        }
        // The page of a browser, for a computer whose user likes that one more.
        ("GET", "/wide") if computer.is_some() => {
            write(stream, "200 OK", "text/html", window::page("web", &["start", "own", "web"]).as_bytes())
        }
        ("GET", "/store") if computer.is_some() => {
            write(stream, "200 OK", "text/html", window::page("web", &["start", "store"]).as_bytes())
        }
        ("GET", "/computer.js") if computer.is_some() => write(stream, "200 OK", "text/javascript", COMPUTER_SCRIPT),
        ("GET", "/store.js") if computer.is_some() => write(stream, "200 OK", "text/javascript", STORE_SCRIPT),
        ("GET", "/") => write(stream, "200 OK", "text/html", PAGE.as_bytes()),
        ("GET", "/web.js") => write(stream, "200 OK", "text/javascript", SCRIPT),
        ("GET", "/web.css") => write(stream, "200 OK", "text/css", STYLE),
        ("GET", "/start.js") => {
            let (reply, replied) = mpsc::channel();
            let _ = events.send(WindowEvent::Start(Box::new(move |script| drop(reply.send(script)))));
            let script = format!("{}var __lootnapIsComputer = {};\n", replied.recv().unwrap_or_default(), computer.is_some());
            let script = script + &server_values(computer.is_some());
            write(stream, "200 OK", "text/javascript", script.as_bytes())
        }
        ("GET", "/events") => {
            stream_events(stream, request.query, events, || computer.as_ref().is_none_or(|id| lock(computers).has(id)))
        }
        ("GET", path) => match computer.and_then(|_| window::window_file(path)).or_else(|| file(path)) {
            Some((content_type, body)) => write(stream, "200 OK", content_type, body),
            None => write(stream, "404 Not Found", "text/plain", b""),
        },
        _ => write(stream, "403 Forbidden", "text/plain", b""),
    }
}

/// Of the page of a server alone: whose clock its hours are of (page/server-time.ts), and whether its notifications go nowhere but to connected
/// computers (page/web-settings.tsx). One of those has them.
fn server_values(is_computer: bool) -> String {
    let zone = std::env::var("TZ").unwrap_or_default();
    format!("var __lootnapZone = {};\nvar __lootnapIsSilent = {};\n", json!(zone), !is_computer && !notify::is_passed_on())
}

/// None: the call is about something else. `computer`: the one that asks. Whoever takes it away must not be able to add another with it.
fn about_computers(call: &Value, computer: Option<&str>, computers: &mut Computers) -> Option<Result<Value, String>> {
    Some(match (call["op"].as_str()?, computer) {
        ("leave", Some(id)) => computers.remove(id).map(|()| Value::Null),
        ("computers" | "addComputer" | "removeComputer", Some(_)) => Err("only for somebody who has signed in to the server's page".into()),
        ("computers", None) => Ok(computers.list()),
        ("addComputer", None) if container::is_image_too_old_for_computers() => Err(IMAGE_TOO_OLD.into()),
        ("addComputer", None) => Ok(computers.invite()),
        ("removeComputer", None) => computers.remove(call["id"].as_str().unwrap_or_default()).map(|()| Value::Null),
        _ => return None,
    })
}

/// What Rust does to the page in Lootnap's own window, one line of JSON each: the name of a function in `__lootnap`, then what it gets.
/// `is_welcome`: whether the computer that listens has not been removed meanwhile.
fn stream_events(mut stream: &UnixStream, page: String, events: &Sender<WindowEvent>, is_welcome: impl Fn() -> bool) -> io::Result<()> {
    stream.write_all(head("200 OK", "text/event-stream").as_bytes())?;
    stream.write_all(b"X-Accel-Buffering: no\r\n\r\n")?;
    let (lines, received) = mpsc::channel();
    let tell = move |name: &str, args: &[Value]| {
        let line: Vec<Value> = std::iter::once(json!(name)).chain(args.iter().cloned()).collect();
        lines.send(json!(line).to_string()).is_ok()
    };
    tell("hello", &[json!(build())]);
    let _ = events.send(WindowEvent::Loaded(Page::new(page, tell)));
    while is_welcome() {
        match received.recv_timeout(PULSE) {
            Ok(line) => stream.write_all(format!("data: {line}\n\n").as_bytes())?,
            // Fails once the page is gone. The page in turn takes silence for the server's end (page/web-live.ts).
            Err(RecvTimeoutError::Timeout) => stream.write_all(b"data: [\"pulse\"]\n\n")?,
            // The same page has asked anew.
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
    Ok(())
}

fn head(status: &str, content_type: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Security-Policy: {POLICY}\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n"
    )
}

/// The answer to a call of page/host.ts, or of a connected computer.
fn write_result(stream: &UnixStream, result: Result<Value, String>) -> io::Result<()> {
    let body = result.map_or_else(|error| json!({ "error": error }), |value| json!({ "value": value }));
    write(stream, "200 OK", "application/json", body.to_string().as_bytes())
}

fn write(mut stream: &UnixStream, status: &str, content_type: &str, body: &[u8]) -> io::Result<()> {
    stream.write_all(format!("{}Content-Length: {}\r\n\r\n", head(status, content_type), body.len()).as_bytes())?;
    stream.write_all(body)
}

/// None for what is no request, or too long for one of the page's.
fn read(input: impl Read) -> Option<Request> {
    let mut input = BufReader::new(input);
    let mut head = input.by_ref().take(MAX_HEAD);
    let mut line = String::new();
    head.read_line(&mut line).ok()?;
    let mut words = line.split(' ');
    let (method, target) = (words.next()?.to_string(), words.next()?.to_string());
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let (mut length, mut is_json, mut key) = (0, false, String::new());
    loop {
        line.clear();
        head.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim_end().split_once(':') else {
            // Only an empty line ends it, not the end of what was sent.
            if line.trim_end_matches(['\r', '\n']).is_empty() && line.ends_with('\n') {
                break;
            }
            return None;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().ok().filter(|length| *length <= MAX_BODY)?,
            "content-type" => is_json = value.trim() == "application/json",
            KEY_HEADER => key = value.trim().into(),
            _ => {}
        }
    }
    let mut body = Vec::new();
    input.take(length).read_to_end(&mut body).ok()?;
    (body.len() as u64 == length).then(|| Request { method, path: path.into(), query: query.into(), is_json, key, body })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    /// What the page's side of the socket reads, up to the end of the answer or to `until`.
    fn ask(events: &Sender<WindowEvent>, request: &str, until: Option<&str>) -> String {
        ask_with(&Arc::new(Mutex::new(Computers::open("/nonexistent/lootnap".as_ref()))), events, request, until)
    }

    fn ask_with(computers: &Arc<Mutex<Computers>>, events: &Sender<WindowEvent>, request: &str, until: Option<&str>) -> String {
        let (mut browser, server) = UnixStream::pair().unwrap();
        // Before there is an answer: macOS takes no limit for a socket whose other side has closed.
        browser.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let (events, computers) = (events.clone(), computers.clone());
        std::thread::spawn(move || answer(&server, &events, &computers));
        browser.write_all(request.as_bytes()).unwrap();
        let (mut read, mut byte) = (Vec::new(), [0]);
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < end && browser.read(&mut byte).unwrap() == 1 {
            read.push(byte[0]);
            if until.is_some_and(|until| read.ends_with(until.as_bytes())) {
                break;
            }
        }
        String::from_utf8_lossy(&read).into_owned()
    }

    fn post(content_type: &str, body: &str) -> String {
        format!("POST /call HTTP/1.0\r\nHost: x\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}", body.len())
    }

    /// As a connected computer asks.
    fn post_as(key: &str, path: &str, body: &str) -> String {
        let head = format!("POST /computer/{path} HTTP/1.0\r\nX-Lootnap-Key: {key}\r\nContent-Type: application/json");
        format!("{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len())
    }

    fn value(answer: &str) -> Value {
        serde_json::from_str::<Value>(answer.split_once("\r\n\r\n").unwrap().1).unwrap()["value"].take()
    }

    /// Answers the first call with what was asked.
    fn echo(received: Receiver<WindowEvent>) {
        std::thread::spawn(move || {
            while let Ok(event) = received.recv() {
                if let WindowEvent::Call(call, reply) = event {
                    reply(Ok(call));
                }
            }
        });
    }

    #[test]
    fn the_page_calls_rust_with_json_and_no_other_site_can() {
        let (events, received) = mpsc::channel();
        echo(received);
        assert!(ask(&events, &post("application/json", r#"{"op":"a"}"#), None).ends_with("\r\n\r\n{\"value\":{\"op\":\"a\"}}"));
        // What a form on another site can send.
        for other in ["text/plain", "application/x-www-form-urlencoded", "multipart/form-data; boundary=application/json"] {
            assert!(ask(&events, &post(other, r#"{"op":"a"}"#), None).starts_with("HTTP/1.1 403 "), "{other}");
        }
        assert!(ask(&events, "GET /call HTTP/1.0\r\n\r\n", None).starts_with("HTTP/1.1 404 "));
        assert!(ask(&events, &post("application/json", "x"), None).starts_with("HTTP/1.1 400 "));
    }

    #[test]
    fn a_computer_gets_in_with_its_key_until_it_is_removed() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-web-test-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        let computers = Arc::new(Mutex::new(Computers::open(&data_dir)));
        let (events, received) = mpsc::channel();
        echo(received);
        let ask = |request: &str| ask_with(&computers, &events, request, None);
        let post = |body: &str| ask(&post("application/json", body));

        let word = value(&post(r#"{"op":"addComputer"}"#))["word"].as_str().unwrap().to_string();
        assert!(ask(&post_as("", "pair", r#"{"word":"x","name":"PC"}"#)).contains("\"error\":"));
        let paired = value(&ask(&post_as("", "pair", &format!(r#"{{"word":"{word}","name":"PC"}}"#))));
        let key = paired["key"].as_str().unwrap();

        assert_eq!(value(&ask(&post_as(key, "call", r#"{"op":"claim"}"#))), json!({ "op": "claim" }), "it goes where the page's go");
        assert!(ask(&format!("GET /computer/ HTTP/1.0\r\nx-lootnap-key: {key}\r\n\r\n")).ends_with("</html>"));
        assert!(ask(&format!("GET /computer/check HTTP/1.0\r\nX-Lootnap-Key: {key}\r\n\r\n")).starts_with("HTTP/1.1 200 "));
        for path in ["/", "/check", "/web.js", "/events", "/start.js", "s", ""] {
            for wrong in ["", &word, "x"] {
                let answer = ask(&format!("GET /computer{path} HTTP/1.0\r\nX-Lootnap-Key: {wrong}\r\n\r\n"));
                assert!(answer.starts_with("HTTP/1.1 401 ") && answer.ends_with(REMOVED), "{path}: {answer}");
            }
        }
        assert!(ask(&post_as("", "call", r#"{"op":"claim"}"#)).starts_with("HTTP/1.1 401 "));

        for op in ["computers", "addComputer", "removeComputer"] {
            assert!(ask(&post_as(key, "call", &format!(r#"{{"op":"{op}"}}"#))).contains("only for somebody who has signed in"), "{op}");
        }
        let listed = value(&post(r#"{"op":"computers"}"#));
        assert_eq!((&listed["computers"][0]["name"], &listed["isLinkOpen"]), (&json!("PC"), &json!(false)));
        let listens = format!("GET /computer/events?7f HTTP/1.0\r\nX-Lootnap-Key: {key}\r\n\r\n");
        std::thread::scope(|scope| {
            // It ends by itself, or `ask` would run out of time.
            let heard = scope.spawn(|| ask(&listens));
            std::thread::sleep(Duration::from_millis(200));
            post(&json!({ "op": "removeComputer", "id": listed["computers"][0]["id"] }).to_string());
            assert!(heard.join().unwrap().contains("hello"));
        });
        assert!(ask(&post_as(key, "call", r#"{"op":"claim"}"#)).starts_with("HTTP/1.1 401 "));
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn a_computer_can_leave_by_itself() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-web-leave-test-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        let mut computers = Computers::open(&data_dir);
        let word = computers.invite()["word"].as_str().unwrap().to_string();
        let key = computers.add(&word, "PC").unwrap();
        let computers = Arc::new(Mutex::new(computers));
        let (events, _received) = mpsc::channel();
        ask_with(&computers, &events, &post_as(&key, "call", r#"{"op":"leave"}"#), None);
        assert_eq!(lock(&computers).list()["computers"], json!([]));
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn what_is_no_request_of_the_pages_is_refused() {
        let is_read = |text: &str| read(text.as_bytes()).is_some();
        assert!(is_read("GET / HTTP/1.0\r\n\r\n"));
        for bad in ["", "GET", "GET / HTTP/1.0\r\n", "GET / HTTP/1.0\r\nHost: x\r\n", "GET / HTTP/1.0\r\nHost\r\n\r\n"] {
            assert!(!is_read(bad), "{bad:?}");
        }
        assert!(!is_read("POST /call HTTP/1.0\r\nContent-Length: 3\r\n\r\nab"), "it ended too soon");
        assert!(!is_read(&format!("POST /call HTTP/1.0\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1)));
        assert!(!is_read(&format!("GET / HTTP/1.0\r\nX: {}\r\n\r\n", "x".repeat(MAX_HEAD as usize))));
        let request = read("GET /events?7f HTTP/1.0\r\n\r\n".as_bytes()).unwrap();
        assert_eq!((request.path.as_str(), request.query.as_str()), ("/events", "7f"));
    }

    #[test]
    fn a_page_hears_what_rust_tells_it_until_it_is_gone() {
        let (events, received) = mpsc::channel();
        let told = std::thread::spawn(move || {
            let Ok(WindowEvent::Loaded(page)) = received.recv() else { panic!("no page came") };
            assert!(page.tell("notice", &[json!("a\nb")]));
            page
        });
        // With more than its last letter, which the number of the build may end with too.
        let heard = ask(&events, "GET /events?7f HTTP/1.0\r\n\r\n", Some("\\nb\"]\n\n"));
        assert!(heard.contains(&format!("data: [\"hello\",\"{}\"]\n\n", build())), "{heard}");
        assert!(heard.ends_with("data: [\"notice\",\"a\\nb\"]\n\n"), "{heard}");
        let page = told.join().unwrap();
        // The browser's end is closed. What comes now must not count as told, not even the first word.
        std::thread::sleep(PULSE + Duration::from_millis(500));
        assert!(!page.tell("notice", &[json!("c")]));
    }

    /// It takes a connection without a word for a dead one (page/web-live.ts), and a comment does not reach it.
    #[test]
    fn a_page_hears_that_the_server_is_there() {
        let (events, _received) = mpsc::channel();
        let heard = ask(&events, "GET /events?7f HTTP/1.0\r\n\r\n", Some("data: [\"pulse\"]\n\n"));
        assert!(heard.ends_with("data: [\"pulse\"]\n\n"), "{heard}");
    }

    #[test]
    fn a_servers_page_starts_with_its_clock_and_whom_it_can_tell_something() {
        // Nobody answers for the rest of the script.
        let (events, _) = mpsc::channel();
        let script = ask(&events, "GET /start.js HTTP/1.0\r\n\r\n", None);
        assert!(script.contains("var __lootnapZone = \"") && script.contains("var __lootnapIsSilent = true;\n"), "{script}");
    }

    /// Of the page's parts that need no window.
    #[test]
    fn the_pages_own_tests_pass() {
        let node = std::process::Command::new("node").args(["--test", "page/*.test.ts"]).current_dir(env!("CARGO_MANIFEST_DIR")).output();
        let node = node.expect("the bundle needs Node too");
        let said = String::from_utf8_lossy(&node.stdout);
        assert!(node.status.success(), "{said}");
    }

    #[test]
    fn the_page_is_shown_in_no_other_and_connects_nowhere_else() {
        let (events, _received) = mpsc::channel();
        let page = ask(&events, "GET / HTTP/1.0\r\n\r\n", None);
        assert!(page.starts_with("HTTP/1.1 200 ") && page.contains("frame-ancestors 'none'") && page.ends_with("</html>"));
        let connections = POLICY.split("; ").find_map(|rule| rule.trim().strip_prefix("connect-src ")).unwrap();
        assert_eq!(connections, "'self' blob: https://formspree.io/f/mjyyanzn");
        assert!(ask(&events, "GET /window.js HTTP/1.0\r\n\r\n", None).starts_with("HTTP/1.1 404 "), "the page of Lootnap's own window");
        assert!(ask(&events, "GET /icon/48.png HTTP/1.0\r\n\r\n", None).contains("image/svg+xml"));
    }
}
