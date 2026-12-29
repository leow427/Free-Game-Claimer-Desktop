//! The computers that Lootnap in its container lets in (docs/server.md): each has a key of its own, which it got for the word in a link
//! that the user made on the page. Only the keys' hashes are kept.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_rustls::rustls::pki_types::{CertificateDer, pem::PemObject};

use crate::attempts::now_ms;
use crate::desktop::Desktop;
use crate::secret;
use crate::storage::write_private;

/// Of the container's web server, made by the base image or put there by the user.
const CERTIFICATE: &str = "/config/certs/web-fullchain.pem";
const LINK_LIFETIME: Duration = Duration::from_secs(10 * 60);
const MAX_NAME_CHARS: usize = 60;
const USED_UP: &str = "This link was used before or is older than ten minutes. Make a new one on the server's page";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Computer {
    id: String,
    name: String,
    key_hash: String,
    added_at: u64,
}

pub struct Computers {
    path: PathBuf,
    known: Vec<Computer>,
    /// Of the newest link, until it is used: the hash of its word.
    link: Option<(String, Instant)>,
    /// What they see of it ends with them.
    pub desktop: Arc<Desktop>,
}

impl Computers {
    /// A file that cannot be read lets nobody in.
    pub fn open(data_dir: &Path) -> Computers {
        let path = data_dir.join("computers.json");
        let known = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                eprintln!("lootnap: computers.json is damaged, so every computer has to be connected anew: {error}");
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        Computers { path, known, link: None, desktop: Arc::default() }
    }

    /// The id of the computer with that key.
    pub fn find(&self, key: &str) -> Option<String> {
        let key_hash = secret::hash(key.as_bytes());
        self.known.iter().find(|computer| computer.key_hash == key_hash).map(|computer| computer.id.clone())
    }

    /// What the page makes a link from, which counts once. The one before it no longer counts.
    pub fn invite(&mut self) -> Value {
        let word = secret::random();
        self.link = Some((secret::hash(word.as_bytes()), Instant::now()));
        // Without it the computer has to trust the certificate by itself.
        let certificate = CertificateDer::from_pem_file(CERTIFICATE).ok().map(|certificate| secret::hash(&certificate));
        json!({ "word": word, "certificate": certificate })
    }

    /// Gives the key for the word in the newest link.
    pub fn add(&mut self, word: &str, name: &str) -> Result<String, String> {
        let is_right = |(hash, made_at): &(String, Instant)| *hash == secret::hash(word.as_bytes()) && made_at.elapsed() < LINK_LIFETIME;
        self.link.take_if(|link| is_right(link)).ok_or(USED_UP)?;
        let key = secret::random();
        let computer = Computer { id: secret::random(), name: shown_name(name), key_hash: secret::hash(key.as_bytes()), added_at: now_ms() };
        self.change(|known| known.push(computer))?;
        Ok(key)
    }

    pub fn has(&self, id: &str) -> bool {
        self.known.iter().any(|computer| computer.id == id)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.change(|known| known.retain(|computer| computer.id != id))?;
        self.desktop.end_all();
        Ok(())
    }

    /// For the page.
    pub fn list(&self) -> Value {
        let computer = |computer: &Computer| json!({ "id": computer.id, "name": computer.name, "addedAt": computer.added_at });
        let is_link_open = self.link.as_ref().is_some_and(|(_, made_at)| made_at.elapsed() < LINK_LIFETIME);
        json!({ "computers": self.known.iter().map(computer).collect::<Vec<_>>(), "isLinkOpen": is_link_open })
    }

    /// Not at all if it cannot be stored: a computer that was removed must not be back after the next start.
    fn change(&mut self, change: impl FnOnce(&mut Vec<Computer>)) -> Result<(), String> {
        let mut known = self.known.clone();
        change(&mut known);
        write_private(&self.path, &json!(known).to_string()).map_err(|error| format!("Lootnap could not store it: {error}"))?;
        self.known = known;
        Ok(())
    }
}

/// `name`: what a computer calls itself.
fn shown_name(name: &str) -> String {
    let name: String = name.chars().filter(|char| !char.is_control()).take(MAX_NAME_CHARS).collect();
    if name.trim().is_empty() { "A computer".into() } else { name.trim().into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_dir(name: &str) -> PathBuf {
        let data_dir = std::env::temp_dir().join(format!("lootnap-computers-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data_dir);
        std::fs::create_dir_all(&data_dir).unwrap();
        data_dir
    }

    fn word(computers: &mut Computers) -> String {
        computers.invite()["word"].as_str().unwrap().into()
    }

    #[test]
    fn a_link_lets_one_computer_in_and_only_its_hash_is_kept() {
        let data_dir = data_dir("add");
        let mut computers = Computers::open(&data_dir);
        assert!(computers.add("", "a").is_err() && computers.add(&secret::random(), "a").is_err(), "no link yet");
        let word = word(&mut computers);
        assert!(computers.add(&secret::random(), "a").is_err());
        let key = computers.add(&word, "Study\n PC").unwrap();
        assert!(computers.add(&word, "another").is_err(), "it counts once");
        let id = computers.find(&key).unwrap();
        for other in ["", &word, &id, &secret::hash(key.as_bytes())] {
            assert_eq!(computers.find(other), None, "{other}");
        }
        assert_eq!(computers.list()["computers"][0]["name"], "Study PC");
        let stored = std::fs::read_to_string(data_dir.join("computers.json")).unwrap();
        assert!(!stored.contains(&key) && !computers.list().to_string().contains(&secret::hash(key.as_bytes())));

        let mut later = Computers::open(&data_dir);
        assert_eq!(later.find(&key), Some(id.clone()), "after a new start");
        later.remove(&id).unwrap();
        assert_eq!(later.find(&key), None);
        assert_eq!(Computers::open(&data_dir).find(&key), None);
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn only_the_newest_link_counts_and_not_for_long() {
        let data_dir = data_dir("newest");
        let mut computers = Computers::open(&data_dir);
        let first = word(&mut computers);
        let second = word(&mut computers);
        assert!(computers.add(&first, "a").is_err());
        assert!(computers.add(&second, "a").is_ok(), "a wrong word does not use it up");
        let third = word(&mut computers);
        // A computer that has not run for that long yet has no such time.
        if let Some(earlier) = Instant::now().checked_sub(LINK_LIFETIME) {
            computers.link.as_mut().unwrap().1 = earlier;
            assert!(computers.add(&third, "a").is_err());
        }
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn what_cannot_be_stored_is_not_done() {
        let data_dir = data_dir("unstored");
        let mut computers = Computers::open(&data_dir);
        // In the way of the file.
        std::fs::create_dir_all(data_dir.join("computers.json").join("x")).unwrap();
        let word = word(&mut computers);
        assert!(computers.add(&word, "a").unwrap_err().starts_with("Lootnap could not store it"));
        assert_eq!(computers.list()["computers"], json!([]));
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[test]
    fn a_name_is_short_text() {
        assert_eq!(shown_name(" \t\n"), "A computer");
        assert_eq!(shown_name(&"é".repeat(200)).chars().count(), MAX_NAME_CHARS);
    }
}
