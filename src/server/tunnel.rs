//! What the window of a connected computer talks to: a port of this computer's own, from which everything goes on to the server, with the
//! key and over a connection that knows the server's certificate. A webview can do neither.
//!
//! Every program here and every website in a browser can reach that port as well. So it does nothing without the cookie that the window
//! gets for the random word in the address it starts with.

use std::io;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

use super::{Client, KEY_HEADER, result_of};

const MAX_HEAD: usize = 32 * 1024;
/// The list of claimed games, which the page has this computer save.
const MAX_OWN: usize = 16 * 1024 * 1024;
/// The server's Lootnap says something every second (PULSE in src/web.rs), and answers sooner. Without this the page would take a
/// server for alive that went away without a word, as one does when a laptop has slept.
const SILENCE: Duration = Duration::from_secs(20);
const COOKIE: &str = "lootnap";

/// What the page asks of this computer and not of the server.
type Own = Box<dyn Fn(&Value) -> Result<Value, String> + Send + Sync>;

pub struct Tunnel {
    /// None: the connection's file is damaged.
    pub client: Option<Client>,
    pub word: String,
    pub own: Own,
}

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    /// As much as has come with the head.
    body: Vec<u8>,
}

impl Tunnel {
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        loop {
            match listener.accept().await {
                Ok((page, _)) => {
                    let tunnel = self.clone();
                    // The page went away, or the server did.
                    tauri::async_runtime::spawn(async move { drop(tunnel.answer(page).await) });
                }
                // Out of files, say. It is there again soon.
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }

    async fn answer(self: Arc<Self>, mut page: TcpStream) -> io::Result<()> {
        let Some(request) = timeout(SILENCE, Request::read(&mut page)).await?? else {
            return say(&mut page, "400 Bad Request", "text/plain", "", b"").await;
        };
        // Of the two pages: `/word` leads to the main window's, `/word/store` to that of a store's window.
        let path = request.target.strip_prefix(&format!("/{}", self.word));
        if let Some(path) = path.filter(|path| ["", "/store"].contains(path)) {
            let path = if path.is_empty() { "/" } else { path };
            // Not `Strict`: the window may come from this computer's own page (src/window.rs), and macOS then goes on to `path` without it.
            let head = format!("Location: {path}\r\nSet-Cookie: {COOKIE}={}; HttpOnly; SameSite=Lax; Path=/\r\n", self.word);
            return say(&mut page, "302 Found", "text/plain", &head, b"").await;
        }
        if !request.has_cookie(&self.word) {
            return say(&mut page, "403 Forbidden", "text/plain", "", b"").await;
        }
        match request.target.as_str() {
            path @ ("/" | "/store") => match self.whole_page(path).await {
                Ok(answer) => page.write_all(&answer).await,
                Err(why) => say(&mut page, "200 OK", "text/html", OWN_POLICY, own_page(&why).as_bytes()).await,
            },
            "/own.js" => {
                let script = self.ask_own(json!({ "op": "start" })).await?.unwrap_or_default();
                say(&mut page, "200 OK", "text/javascript", "", script.as_str().unwrap_or_default().as_bytes()).await
            }
            "/own" => {
                let Some(call) = request.own_call(&mut page).await? else {
                    return say(&mut page, "400 Bad Request", "text/plain", "", b"").await;
                };
                let result = self.ask_own(call).await?;
                let body = result.map_or_else(|error| json!({ "error": error }), |value| json!({ "value": value }));
                say(&mut page, "200 OK", "application/json", "", body.to_string().as_bytes()).await
            }
            _ => match &self.client {
                Some(client) => pass_on(client, &request, &mut page).await,
                None => say(&mut page, "502 Bad Gateway", "text/plain", "", b"").await,
            },
        }
    }

    async fn ask_own(self: Arc<Self>, call: Value) -> io::Result<Result<Value, String>> {
        tauri::async_runtime::spawn_blocking(move || (self.own)(&call)).await.map_err(io::Error::other)
    }

    /// As the server sent it, or why there is none.
    async fn whole_page(&self, path: &str) -> Result<Vec<u8>, String> {
        let client = self.client.as_ref().ok_or("The connection to your server is damaged")?;
        let path = if path == "/" && client.server.is_wide { "/wide" } else { path };
        let answer = client.request("GET", path.trim_start_matches('/'), "", "").await.map_err(|trouble| trouble.to_string())?;
        if answer.status == 200 {
            return Ok(answer.whole);
        }
        Err(result_of(answer.status, answer.body()).expect_err("only 200 is an answer").to_string())
    }
}

async fn pass_on(client: &Client, request: &Request, page: &mut TcpStream) -> io::Result<()> {
    let Ok(server) = client.connect().await else {
        return say(page, "502 Bad Gateway", "text/plain", "", b"").await;
    };
    let (mut from_server, mut to_server) = tokio::io::split(server);
    to_server.write_all(request.for_server(&client.own_lines()).as_bytes()).await?;
    to_server.write_all(&request.body).await?;
    to_server.flush().await?;
    let (mut from_page, mut to_page) = page.split();
    let up = pin!(async { tokio::io::copy(&mut from_page, &mut to_server).await.map(drop) });
    let is_socket = request.is_socket();
    let down = pin!(async {
        let mut bytes = vec![0; 16 * 1024];
        loop {
            // The picture of a window in which nothing moves is silent.
            let limit = if is_socket { Duration::MAX } else { SILENCE };
            match timeout(limit, from_server.read(&mut bytes)).await?? {
                0 => return Ok(()),
                length => to_page.write_all(&bytes[..length]).await?,
            }
        }
    });
    first_of(up, down).await
}

/// The end of either is the end of both: the server has to hear that nobody looks at the page any more.
pub async fn first_of<T>(mut one: std::pin::Pin<&mut impl Future<Output = T>>, mut other: std::pin::Pin<&mut impl Future<Output = T>>) -> T {
    std::future::poll_fn(|context| match one.as_mut().poll(context) {
        Poll::Pending => other.as_mut().poll(context),
        ended => ended,
    })
    .await
}

impl Request {
    /// None for what is no request.
    async fn read(page: &mut TcpStream) -> io::Result<Option<Request>> {
        let mut read = Vec::new();
        let end = loop {
            if let Some(end) = read.windows(4).position(|end| end == b"\r\n\r\n") {
                break end;
            }
            if read.len() > MAX_HEAD || page.read_buf(&mut read).await? == 0 {
                return Ok(None);
            }
        };
        let body = read.split_off(end + 4);
        Ok(String::from_utf8(read).ok().and_then(|head| Request::parse(&head, body)))
    }

    fn parse(head: &str, body: Vec<u8>) -> Option<Request> {
        let mut lines = head.trim_end().split("\r\n");
        let mut words = lines.next()?.split(' ');
        let (method, target) = (words.next()?.to_string(), words.next()?.to_string());
        let headers = lines.map(|line| line.split_once(':').map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_string())));
        let headers = headers.collect::<Option<Vec<_>>>()?;
        target.starts_with('/').then_some(Request { method, target, headers, body })
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    fn has_cookie(&self, word: &str) -> bool {
        let cookies = self.header("cookie").unwrap_or_default().split(';');
        cookies.filter_map(|cookie| cookie.trim().split_once('=')).any(|(name, value)| name == COOKIE && value == word)
    }

    fn is_socket(&self) -> bool {
        self.header("upgrade").is_some_and(|to| to.eq_ignore_ascii_case("websocket"))
    }

    /// Its head as the server is to get it. `own_lines`: whose request it is.
    fn for_server(&self, own_lines: &str) -> String {
        // Without `close` the page would send its next request over the same connection, past this. The server knows neither this
        // computer's address nor its cookie, and takes the address for that of another website.
        const NOT_PASSED_ON: [&str; 7] = ["host", "cookie", "origin", "referer", "connection", "keep-alive", KEY_HEADER];
        let headers = self.headers.iter().filter(|(name, _)| !NOT_PASSED_ON.contains(&name.as_str()));
        let headers: String = headers.map(|(name, value)| format!("{name}: {value}\r\n")).collect();
        let connection = if self.is_socket() { "Upgrade" } else { "close" };
        format!("{} /computer{} HTTP/1.1\r\n{own_lines}Connection: {connection}\r\n{headers}\r\n", self.method, self.target)
    }

    /// None if it is no call, as what a form can send.
    async fn own_call(&self, page: &mut TcpStream) -> io::Result<Option<Value>> {
        let length = self.header("content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
        if self.method != "POST" || self.header("content-type") != Some("application/json") || length > MAX_OWN {
            return Ok(None);
        }
        let mut body = self.body.clone();
        body.truncate(length);
        let rest = (length - body.len()) as u64;
        timeout(SILENCE, page.take(rest).read_to_end(&mut body)).await??;
        Ok(serde_json::from_slice(&body).ok())
    }
}

/// `head`: more of it, whole lines.
async fn say(page: &mut TcpStream, status: &str, content_type: &str, head: &str, body: &[u8]) -> io::Result<()> {
    let length = body.len();
    let first = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {length}\r\nCache-Control: no-store\r\nConnection: close\r\n{head}\r\n");
    page.write_all(first.as_bytes()).await?;
    page.write_all(body).await
}

const OWN_POLICY: &str = "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n";

/// In place of the server's. It looks for that again by itself.
fn own_page(why: &str) -> String {
    let why = why.replace('&', "&amp;").replace('<', "&lt;");
    format!(
        "<!DOCTYPE html><html lang=\"en\"><meta charset=\"utf-8\"><title>Lootnap</title><meta http-equiv=\"refresh\" content=\"5\">\
         <style>body{{margin:0;min-height:100vh;display:grid;place-content:center;justify-items:center;gap:8px;padding:24px;box-sizing:border-box;\
         background:#1f2023;color:#fff;font:15px/1.45 system-ui,sans-serif;text-align:center}}h1{{margin:0;font-size:22px}}\
         p{{margin:0;max-width:52ch;color:#a9abb3}}</style><h1>No connection to your server</h1><p role=\"status\">{why}.</p>\
         <p>This computer claims nothing meanwhile. To have it claim by itself again, choose Disconnect in the menu of Lootnap's icon.</p></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD: &str = "aaaa";

    fn parse(head: &str) -> Request {
        Request::parse(&format!("{}\r\n\r\n", head.replace('\n', "\r\n")), Vec::new()).unwrap()
    }

    #[test]
    fn only_the_window_has_the_cookie() {
        let has_cookie = |cookies: &str| parse(&format!("GET / HTTP/1.1\nCookie: {cookies}")).has_cookie(WORD);
        assert!(has_cookie("lootnap=aaaa") && has_cookie("a=b; lootnap=aaaa"));
        for wrong in ["", "lootnap=", "lootnap=aaa", "lootnap=aaaaa", "other=aaaa", "xlootnap=aaaa"] {
            assert!(!has_cookie(wrong), "{wrong}");
        }
        assert!(!parse("GET / HTTP/1.1").has_cookie(WORD));
    }

    #[test]
    fn the_server_gets_the_key_and_nothing_of_this_computers_address() {
        let request = parse("POST /call HTTP/1.1\nHost: 127.0.0.1:1\nOrigin: http://127.0.0.1:1\nReferer: http://127.0.0.1:1/\nCookie: lootnap=aaaa\nConnection: keep-alive\nX-Lootnap-Key: mine\nContent-Length: 2");
        let head = request.for_server("Host: a:5800\r\nx-lootnap-key: key\r\n");
        assert_eq!(head, "POST /computer/call HTTP/1.1\r\nHost: a:5800\r\nx-lootnap-key: key\r\nConnection: close\r\ncontent-length: 2\r\n\r\n");
        let socket = parse("GET /websockify HTTP/1.1\nConnection: keep-alive, Upgrade\nUpgrade: WebSocket\nSec-WebSocket-Key: x");
        assert!(socket.is_socket());
        assert!(socket.for_server("").contains("Connection: Upgrade\r\nupgrade: WebSocket\r\nsec-websocket-key: x\r\n"));
    }

    #[test]
    fn what_is_no_request_is_refused() {
        for bad in ["", "GET", "GET http://a/ HTTP/1.1", "GET / HTTP/1.1\r\nHost"] {
            assert!(Request::parse(bad, Vec::new()).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_page_for_no_server_shows_text_as_text() {
        assert!(own_page("<b>&").contains("&lt;b>&amp;."));
    }
}
