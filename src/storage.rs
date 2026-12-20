//! The extension storage upstream's Epic content script reads and writes (WXT's `storage`, `local:` keys), kept in
//! one JSON file in the app's data directory. Pages reach it only through the keys listed here.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use serde_json::{Map, Value};

/// Written by `detectAndRecordLoginState` on every Epic page (utils/loginState.ts).
const EPIC_LOGGED_IN: &str = "local:epicLoggedIn";
/// `incrementCounter` (utils/helpers.ts), which the content script reaches only when `claimConfirmed` gets no
/// `true` back.
const COUNTER: &str = "local:counter";
/// Products a claim run saw claimed or already owned, as upstream's background keeps them (EPIC_CLAIMED_KEY).
/// Written by Rust only.
const EPIC_CLAIMED: &str = "local:epicClaimed";
/// What the content script's imports read: `epicGames` (isIosGiveawayPage), `counter`, and `checkoutCaptures`
/// (saveCheckoutCapture, capture mode only).
const PAGE_READABLE: [&str; 3] = ["local:epicGames", COUNTER, "local:checkoutCaptures"];

pub struct Storage {
    path: PathBuf,
    values: Map<String, Value>,
}

impl Storage {
    /// A missing file is empty storage; an unreadable one is an error, so it is never overwritten.
    pub fn open(path: PathBuf) -> io::Result<Storage> {
        let values = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Map::new(),
            Err(error) => return Err(error),
        };
        Ok(Storage { path, values })
    }

    /// WXT's `getItem`: null for a key that is unset, or that a page may not read.
    pub fn page_read(&self, key: &str) -> Value {
        if !PAGE_READABLE.contains(&key) {
            return Value::Null;
        }
        self.values.get(key).cloned().unwrap_or(Value::Null)
    }

    /// WXT's `setItem`. `Ok(false)`: refused, nothing written. A dry run's checkout captures are refused here
    /// like every other key not listed: they hold a checkout's markup.
    // shortcut: the page's own scripts share this JavaScript world and could send these writes too. They can only
    // set the sign-in flag or the counter, which no claim decision in fgcd reads.
    pub fn page_write(&mut self, key: &str, value: Value) -> io::Result<bool> {
        let is_valid = match key {
            EPIC_LOGGED_IN => value.is_boolean(),
            COUNTER => value.is_u64(),
            _ => false,
        };
        if !is_valid {
            return Ok(false);
        }
        self.values.insert(key.into(), value);
        self.save()?;
        Ok(true)
    }

    pub fn claimed_products(&self) -> Vec<String> {
        match self.values.get(EPIC_CLAIMED) {
            Some(Value::Array(keys)) => keys.iter().filter_map(|key| key.as_str().map(String::from)).collect(),
            _ => Vec::new(),
        }
    }

    pub fn set_claimed_products(&mut self, products: Vec<String>) -> io::Result<()> {
        if products == self.claimed_products() {
            return Ok(());
        }
        self.values.insert(EPIC_CLAIMED.into(), products.into());
        self.save()
    }

    /// Written whole to a user-only file beside it, then renamed over it, so a crash leaves the old or the new file.
    fn save(&self) -> io::Result<()> {
        let directory = self.path.parent().unwrap_or(std::path::Path::new("."));
        fs::create_dir_all(directory)?;
        let temporary = self.path.with_extension("json.tmp");
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(serde_json::to_string_pretty(&self.values)?.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch_path(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!("fgcd-storage-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        directory.join("storage.json")
    }

    #[test]
    fn writes_persist_to_a_user_only_file() {
        let path = scratch_path("persist");
        let mut storage = Storage::open(path.clone()).unwrap();
        assert_eq!(storage.page_read(COUNTER), Value::Null);
        assert!(storage.page_write(EPIC_LOGGED_IN, json!(false)).unwrap());
        assert!(storage.page_write(COUNTER, json!(2)).unwrap());
        storage.set_claimed_products(vec!["p/some-game".into()]).unwrap();

        let reopened = Storage::open(path.clone()).unwrap();
        assert_eq!(reopened.page_read(COUNTER), json!(2));
        assert_eq!(reopened.claimed_products(), vec!["p/some-game".to_string()]);
        assert_eq!(reopened.values.get(EPIC_LOGGED_IN), Some(&json!(false)));
        assert!(!path.with_extension("json.tmp").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn pages_read_and_write_only_listed_keys_and_shapes() {
        let path = scratch_path("keys");
        let mut storage = Storage::open(path.clone()).unwrap();
        assert!(!storage.page_write("local:checkoutCaptures", json!([{"html": "<html>"}])).unwrap());
        assert!(!storage.page_write(EPIC_CLAIMED, json!(["p/forged"])).unwrap());
        assert!(!storage.page_write(EPIC_LOGGED_IN, json!("yes")).unwrap());
        assert!(!storage.page_write(COUNTER, json!(-1)).unwrap());
        assert!(!path.exists(), "a refused write writes nothing");

        storage.set_claimed_products(vec!["p/some-game".into()]).unwrap();
        storage.page_write(EPIC_LOGGED_IN, json!(true)).unwrap();
        assert_eq!(storage.page_read(EPIC_CLAIMED), Value::Null);
        assert_eq!(storage.page_read(EPIC_LOGGED_IN), Value::Null);
        assert_eq!(storage.page_read("local:checkoutCaptures"), Value::Null);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_unreadable_file_is_an_error_and_left_alone() {
        let path = scratch_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "not json").unwrap();
        assert!(Storage::open(path.clone()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "not json");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
