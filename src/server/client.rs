//! One question to the server at a time, over HTTPS.

use std::io;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::Error;
use tokio_rustls::rustls::pki_types::ServerName;

use super::{KEY_HEADER, Server, Trouble, certificate, result_of};

/// To reach it, and then for the answer.
const LIMIT: Duration = Duration::from_secs(10);
/// Far more than a status or the page itself.
const MAX_ANSWER: u64 = 4 * 1024 * 1024;

pub struct Client {
    pub server: Server,
    tls: TlsConnector,
}

/// As it came, for whoever passes it on.
pub struct Answer {
    pub status: u16,
    pub whole: Vec<u8>,
    body_at: usize,
}

impl Client {
    pub fn new(server: Server) -> Client {
        Client { tls: certificate::connector(server.certificate.clone()), server }
    }

    /// A call as the page makes them (page/host.ts). Not from within the async runtime.
    pub fn call(&self, call: &Value) -> Result<Value, Trouble> {
        self.ask("call", call)
    }

    pub fn ask(&self, path: &str, body: &Value) -> Result<Value, Trouble> {
        let body = body.to_string();
        let head = format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body.len());
        let answer = tauri::async_runtime::block_on(self.request("POST", path, &head, &body))?;
        result_of(answer.status, answer.body())
    }

    /// `path`: under /computer/. `head`: whole lines.
    pub async fn request(&self, method: &str, path: &str, head: &str, body: &str) -> Result<Answer, Trouble> {
        let mut stream = self.connect().await?;
        // As HTTP/1.0 it comes in one piece, and the end of the connection is its end.
        let request = format!("{method} /computer/{path} HTTP/1.0\r\n{}Connection: close\r\n{head}\r\n{body}", self.own_lines());
        let exchange = async {
            stream.write_all(request.as_bytes()).await?;
            stream.flush().await?;
            let mut whole = Vec::new();
            match stream.take(MAX_ANSWER).read_to_end(&mut whole).await {
                // Some servers end a connection without the word for it. Whether something is missing shows in the answer.
                Err(error) if error.kind() != io::ErrorKind::UnexpectedEof => Err(error),
                _ => Ok(whole),
            }
        };
        let whole = timeout(LIMIT, exchange).await.map_err(|_| away("no answer in time"))?.map_err(away)?;
        Answer::read(whole).ok_or_else(|| away("its answer broke off"))
    }

    /// What the server needs to know of every request: whose it is.
    pub fn own_lines(&self) -> String {
        format!("Host: {}\r\n{KEY_HEADER}: {}\r\n", self.server.name(), self.server.key)
    }

    pub async fn connect(&self) -> Result<TlsStream<TcpStream>, Trouble> {
        let Server { host, port, .. } = &self.server;
        let name = ServerName::try_from(host.clone()).map_err(away)?;
        let reach = async {
            let stream = TcpStream::connect((host.as_str(), *port)).await?;
            stream.set_nodelay(true)?;
            self.tls.connect(name, stream).await
        };
        timeout(LIMIT, reach).await.map_err(|_| away("it cannot be reached"))?.map_err(|error| {
            let is_stranger = matches!(error.get_ref().and_then(|error| error.downcast_ref()), Some(Error::InvalidCertificate(_)));
            if is_stranger { Trouble::Stranger } else { away(error) }
        })
    }
}

fn away(why: impl ToString) -> Trouble {
    Trouble::Away(why.to_string())
}

impl Answer {
    pub fn body(&self) -> &[u8] {
        &self.whole[self.body_at..]
    }

    /// None: it is no answer, or not a whole one.
    fn read(whole: Vec<u8>) -> Option<Answer> {
        let body_at = whole.windows(4).position(|end| end == b"\r\n\r\n")? + 4;
        let head = std::str::from_utf8(&whole[..body_at]).ok()?;
        let status = head.strip_prefix("HTTP/1.")?.split(' ').nth(1)?.trim().parse().ok()?;
        let lengths = head.lines().filter_map(|line| line.split_once(':')).filter(|(name, _)| name.eq_ignore_ascii_case("content-length"));
        let is_whole = lengths.map(|(_, length)| length.trim().parse()).all(|length| length == Ok(whole.len() - body_at));
        is_whole.then_some(Answer { status, whole, body_at })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_broke_off_is_none() {
        let read = |text: &str| Answer::read(text.into()).map(|answer| (answer.status, answer.body().to_vec()));
        assert_eq!(read("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nab"), Some((200, b"ab".to_vec())));
        assert_eq!(read("HTTP/1.1 302 Moved\r\n\r\n"), Some((302, Vec::new())));
        for bad in ["", "HTTP/1.1 200 OK\r\n", "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nab", "SSH-2.0\r\n\r\n", "HTTP/1.1\r\n\r\n"] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }
}
