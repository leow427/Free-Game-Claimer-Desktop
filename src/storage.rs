//! The extension storage upstream reads and writes (WXT's `storage`, `local:` keys), kept in one JSON file in the
//! app's data directory. Only the process that holds the webview data store's lock writes it; the tray reads it.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub struct Storage {
    /// None: a dry run, which keeps nothing.
    path: Option<PathBuf>,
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
        Ok(Storage { path: Some(path), values })
    }

    pub fn keep_nothing(&mut self) {
        self.path = None;
    }

    /// WXT's `getItem`: null for a key that is unset.
    pub fn get(&self, key: &str) -> &Value {
        self.values.get(key).unwrap_or(&Value::Null)
    }

    /// WXT's `setItem`: null removes. Gives the value it replaced, or none when nothing changed.
    pub fn set(&mut self, key: &str, value: Value) -> io::Result<Option<Value>> {
        if *self.get(key) == value {
            return Ok(None);
        }
        let old = if value.is_null() { self.values.remove(key) } else { self.values.insert(key.into(), value) };
        self.save()?;
        Ok(Some(old.unwrap_or(Value::Null)))
    }

    fn save(&self) -> io::Result<()> {
        match &self.path {
            Some(path) => write_private(path, &serde_json::to_string_pretty(&self.values)?),
            None => Ok(()),
        }
    }
}

/// Written whole to a user-only file beside it, then renamed over it, so a crash leaves the old or the new file.
pub fn write_private(path: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let temporary = path.with_extension("json.tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(&temporary, path)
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
        assert_eq!(storage.get("local:counter"), &Value::Null);
        assert_eq!(storage.set("local:counter", json!(2)).unwrap(), Some(Value::Null));
        assert_eq!(storage.set("local:counter", json!(2)).unwrap(), None, "nothing changed");
        storage.set("local:gone", json!(1)).unwrap();
        assert_eq!(storage.set("local:gone", Value::Null).unwrap(), Some(json!(1)));

        let reopened = Storage::open(path.clone()).unwrap();
        assert_eq!(reopened.get("local:counter"), &json!(2));
        assert!(!reopened.values.contains_key("local:gone"));
        assert!(!path.with_extension("json.tmp").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_dry_run_keeps_nothing() {
        let path = scratch_path("dry");
        let mut storage = Storage::open(path.clone()).unwrap();
        storage.keep_nothing();
        storage.set("local:epicClaimAttempts", json!({})).unwrap();
        assert_eq!(storage.get("local:epicClaimAttempts"), &json!({}));
        assert!(!path.exists());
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
