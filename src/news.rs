//! The last notifications of Lootnap in its container, for the computers that are connected to it (docs/server.md).

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::attempts::now_ms;
use crate::storage::write_private;

const MAX: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct News {
    /// By the server's clock.
    pub at: u64,
    pub title: String,
    pub body: String,
}

/// Where this process keeps what it shows. Only in the container.
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn keep_in(data_dir: &Path) {
    let _ = DATA_DIR.set(data_dir.into());
}

pub fn keep(title: &str, body: &str) {
    if let Some(data_dir) = DATA_DIR.get()
        && let Err(error) = add(data_dir, title, body)
    {
        eprintln!("lootnap: a connected computer will not hear of a notification: {error}");
    }
}

fn add(data_dir: &Path, title: &str, body: &str) -> io::Result<()> {
    // A claim run may have something to say at the same time as the tray.
    let lock = File::create(data_dir.join("news.lock"))?;
    lock.lock()?;
    let mut news = read(data_dir);
    // Never the time of the one before it, by which the computers know what is new.
    let at = news.last().map_or(0, |last| last.at + 1).max(now_ms());
    news.push(News { at, title: title.into(), body: body.into() });
    news.drain(..news.len().saturating_sub(MAX));
    write_private(&data_dir.join("news.json"), &serde_json::to_string(&news)?)
}

/// The oldest first.
pub fn kept() -> Vec<News> {
    DATA_DIR.get().map(|data_dir| read(data_dir)).unwrap_or_default()
}

fn read(data_dir: &Path) -> Vec<News> {
    let text = std::fs::read_to_string(data_dir.join("news.json")).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_are_kept_each_with_a_time_of_its_own() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-news-test-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        assert_eq!(read(&data_dir), []);
        for n in 0..MAX + 5 {
            add(&data_dir, "Lootnap", &n.to_string()).unwrap();
        }
        let news = read(&data_dir);
        assert_eq!((news.len(), news[0].body.as_str(), news[MAX - 1].body.as_str()), (MAX, "5", "54"));
        assert!(news.windows(2).all(|pair| pair[0].at < pair[1].at));
        std::fs::remove_dir_all(data_dir).unwrap();
    }
}
