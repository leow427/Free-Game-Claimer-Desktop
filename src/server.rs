//! The server this computer is connected to, Lootnap in its container (docs/server.md): how to reach it, and what became of a question.
//! While there is one, nothing is claimed here.

#[cfg(all(test, unix))]
mod acceptance;
mod certificate;
mod client;
mod tunnel;
mod watch;
pub mod window;

use std::fmt;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::Url;

use crate::news::News;
use crate::storage::write_private;
use crate::tray::View;
use crate::{container, secret};
pub use client::Client;
pub use watch::Watch;

/// Where a computer has its key in what it sends the server.
pub const KEY_HEADER: &str = "x-lootnap-key";
/// The server's answer to a key it does not know.
pub const REMOVED: &str = "Lootnap does not know this computer.";
const FILE: &str = "server.json";
const NO_LINK: &str = "That is no link to connect with. On your server's page, choose Add a computer and copy the link from there";
const NO_HTTPS: &str = "Lootnap connects over https only. Open your server's page at its https address and make a new link there";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Server {
    /// Without the brackets of an IPv6 address.
    host: String,
    port: u16,
    /// The SHA-256 of its certificate. None: only one that the system trusts will do.
    certificate: Option<String>,
    key: String,
    /// The window shows its page as a browser does, wide and with the stores beside it. The next connection starts without.
    #[serde(default)]
    is_wide: bool,
}

/// Of which nothing may be printed: the key.
impl fmt::Debug for Server {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Server({})", self.name())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Connection {
    To(Server),
    /// The user connected this computer, so it still claims nothing, but nobody can read to what.
    Damaged,
}

/// What it tells a connected computer.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub version: String,
    /// By its own clock, as the times of `news`.
    pub now: u64,
    pub menu: View,
    pub news: Vec<News>,
}

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// This computer has no network.
    Offline,
    Away(String),
    /// Whoever answered has neither the certificate from the link nor one that the system trusts.
    Stranger,
    /// The status of an answer that is none of Lootnap's.
    NotLootnap(u16),
    Removed,
    /// In the server's own words.
    Refused(String),
}

impl fmt::Display for Trouble {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trouble::Offline => write!(formatter, "This computer is offline"),
            Trouble::Away(why) => write!(formatter, "The server does not answer ({why})"),
            Trouble::Stranger => write!(formatter, "Something else answers at the server's address, or the server has a new certificate"),
            Trouble::NotLootnap(status) => {
                write!(formatter, "Something in front of the server does not let Lootnap through (HTTP {status})")
            }
            Trouble::Removed => write!(formatter, "This computer was removed on the server's page"),
            Trouble::Refused(why) => write!(formatter, "{why}"),
        }
    }
}

/// None: this Lootnap claims by itself, as the one in the container always does.
pub fn connection(data_dir: &Path) -> Option<Connection> {
    if container::is_inside() {
        return None;
    }
    match std::fs::read_to_string(data_dir.join(FILE)) {
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        text => Some(text.ok().and_then(|text| serde_json::from_str(&text).ok()).map_or(Connection::Damaged, Connection::To)),
    }
}

/// Uses the link up. Takes as long as the server does.
pub fn connect(link: &str, data_dir: &Path) -> Result<Server, String> {
    let (mut server, word) = invitation(link)?;
    let answer = Client::new(server.clone()).ask("pair", &json!({ "word": word, "name": computer_name() }));
    server.key = answer.map_err(|trouble| hint(&trouble))?["key"].as_str().filter(|key| secret::is_one(key)).ok_or(NO_LINK)?.into();
    server.store(data_dir)?;
    Ok(server)
}

/// The user's choice in the settings (page/window-server.tsx).
pub fn set_wide(is_wide: bool, data_dir: &Path) -> Result<(), String> {
    match connection(data_dir) {
        Some(Connection::To(server)) => Server { is_wide, ..server }.store(data_dir),
        _ => Err("this computer is connected to no server".into()),
    }
}

/// This computer claims again from now on. The server hears of it if it can.
pub fn disconnect(connection: &Connection, data_dir: &Path) -> io::Result<()> {
    std::fs::remove_file(data_dir.join(FILE))?;
    if let Connection::To(server) = connection {
        let client = Client::new(server.clone());
        std::thread::spawn(move || client.call(&json!({ "op": "leave" })));
    }
    Ok(())
}

/// With what may help somebody who has just pasted a link.
fn hint(trouble: &Trouble) -> String {
    match trouble {
        Trouble::Away(_) if cfg!(target_os = "macos") => {
            format!("{trouble}. If macOS asked whether Lootnap may find devices on your local network, it has to be allowed")
        }
        _ => trouble.to_string(),
    }
}

/// What a link says: the server, still without a key, and the word that gets one. As the server's page makes it (page/web-computers.tsx):
/// `https://192.168.1.5:5800/#connect=<word>.<certificate>`.
fn invitation(link: &str) -> Result<(Server, String), &'static str> {
    let url = Url::parse(link.trim()).map_err(|_| NO_LINK)?;
    let (word, certificate) = url.fragment().and_then(|fragment| fragment.strip_prefix("connect=")?.split_once('.')).ok_or(NO_LINK)?;
    if url.scheme() == "http" {
        return Err(NO_HTTPS);
    }
    let is_whole = secret::is_one(word) && (certificate.is_empty() || secret::is_one(certificate));
    let (Some(host), Some(port), true, "https") = (url.host_str(), url.port_or_known_default(), is_whole, url.scheme()) else {
        return Err(NO_LINK);
    };
    let certificate = Some(certificate.to_string()).filter(|certificate| !certificate.is_empty());
    let server = Server { host: host.trim_matches(['[', ']']).into(), port, certificate, key: String::new(), is_wide: false };
    Ok((server, word.into()))
}

impl Server {
    /// Its address as the user knows it, and as a browser would send it.
    pub fn name(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == 443 { host } else { format!("{host}:{}", self.port) }
    }

    fn store(&self, data_dir: &Path) -> Result<(), String> {
        write_private(&data_dir.join(FILE), &json!(self).to_string()).map_err(|error| format!("The connection was not stored: {error}"))
    }

    /// Tells two connections apart, and gives nothing away.
    pub fn id(&self) -> String {
        secret::hash(self.key.as_bytes())
    }
}

/// For the list on the server's page.
fn computer_name() -> String {
    let name = if cfg!(target_os = "macos") {
        let output = Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output();
        output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
    } else if cfg!(target_os = "windows") {
        std::env::var("COMPUTERNAME").unwrap_or_default()
    } else {
        std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default()
    };
    name.trim().into()
}

/// What an answer to a call says.
fn result_of(status: u16, body: &[u8]) -> Result<Value, Trouble> {
    match status {
        200 => {
            let mut answer: Value = serde_json::from_slice(body).map_err(|_| Trouble::NotLootnap(status))?;
            match answer["error"].as_str() {
                Some(error) => Err(Trouble::Refused(error.into())),
                None => answer.get_mut("value").map(Value::take).ok_or(Trouble::NotLootnap(status)),
            }
        }
        401 if body == REMOVED.as_bytes() => Err(Trouble::Removed),
        // The container's web server is there a moment before Lootnap is.
        502..=504 => Err(Trouble::Away("Lootnap is not running there".into())),
        _ => Err(Trouble::NotLootnap(status)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word() -> String {
        "a1".repeat(32)
    }

    #[test]
    fn a_link_says_where_the_server_is_and_how_to_know_it() {
        let (word, certificate) = (word(), "b2".repeat(32));
        let read = |address: &str| invitation(&format!(" {address}#connect={word}.{certificate}\n")).unwrap();
        let (server, said) = read("https://192.168.1.5:5800/");
        assert_eq!((server.name().as_str(), said), ("192.168.1.5:5800", word.clone()));
        assert_eq!(server.certificate.as_deref(), Some(certificate.as_str()));
        assert_eq!(read("https://lootnap.example/").0.name(), "lootnap.example");
        let (server, _) = read("https://[fd7a::1]:5800/");
        assert_eq!((server.host.as_str(), server.name().as_str()), ("fd7a::1", "[fd7a::1]:5800"));
        assert_eq!(invitation(&format!("https://a/#connect={word}.")).unwrap().0.certificate, None);
        assert_eq!(invitation(&format!("http://a/#connect={word}.")), Err(NO_HTTPS));
        for bad in ["", "https://a/", "https://a/#connect=", "https://a/#connect=x.", "a", &word] {
            assert_eq!(invitation(bad), Err(NO_LINK), "{bad}");
        }
        assert_eq!(invitation(&format!("https://a/#connect={word}.x")), Err(NO_LINK));
        assert_eq!(invitation(&format!("ftp://a/#connect={word}.")), Err(NO_LINK));
    }

    #[test]
    fn a_damaged_file_still_means_connected() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-server-test-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        assert_eq!(connection(&data_dir), None);
        let server = Server { host: "a".into(), port: 1, certificate: None, key: word(), is_wide: false };
        std::fs::write(data_dir.join(FILE), json!(server).to_string()).unwrap();
        assert_eq!(connection(&data_dir), Some(Connection::To(server.clone())));
        assert!(!format!("{server:?}").contains(&word()));
        for damaged in ["", "{", "{}"] {
            std::fs::write(data_dir.join(FILE), damaged).unwrap();
            assert_eq!(connection(&data_dir), Some(Connection::Damaged), "{damaged}");
        }
        disconnect(&Connection::Damaged, &data_dir).unwrap();
        assert_eq!(connection(&data_dir), None);
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn the_wide_window_is_a_choice_that_ends_with_the_connection() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-server-test-{}-wide", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        assert!(set_wide(true, &data_dir).is_err());
        assert_eq!(connection(&data_dir), None, "it connects nobody");
        // From before there was a choice.
        std::fs::write(data_dir.join(FILE), json!({ "host": "a", "port": 1, "certificate": null, "key": word() }).to_string()).unwrap();
        let Some(Connection::To(narrow)) = connection(&data_dir) else { panic!("connected") };
        assert!(!narrow.is_wide);
        set_wide(true, &data_dir).unwrap();
        let wide = Server { is_wide: true, ..narrow.clone() };
        assert_eq!((connection(&data_dir), wide.id()), (Some(Connection::To(wide.clone())), narrow.id()));
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn an_answer_is_lootnaps_or_says_what_is_in_the_way() {
        assert_eq!(result_of(200, br#"{"value":null}"#), Ok(Value::Null));
        assert_eq!(result_of(200, br#"{"error":"busy"}"#), Err(Trouble::Refused("busy".into())));
        assert_eq!(result_of(200, b"<html>"), Err(Trouble::NotLootnap(200)));
        assert_eq!(result_of(401, REMOVED.as_bytes()), Err(Trouble::Removed));
        assert_eq!(result_of(401, b"Who are you?"), Err(Trouble::NotLootnap(401)), "a reverse proxy's login");
        assert_eq!(result_of(302, b""), Err(Trouble::NotLootnap(302)));
        assert!(matches!(result_of(502, b""), Err(Trouble::Away(_))));
    }

    #[test]
    fn a_status_of_another_version_can_be_read() {
        let status: Status = serde_json::from_str(r#"{"menu":{"status":["a"],"something_new":1},"more":2}"#).unwrap();
        assert_eq!((status.menu.status, status.news.len()), (vec!["a".into()], 0));
    }
}
