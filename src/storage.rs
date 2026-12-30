//! The extension storage upstream reads and writes (WXT's `storage`, `local:` keys), kept in one JSON file in the
//! app's data directory. The claim run, the sign-in window, the main window and the tray all write it, one key at a
//! time: each write takes a lock and starts from what is in the file.

#[cfg(test)]
mod acceptance;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value};

use crate::old_name;

/// The version of the file's format, apart from upstream's version: raise it when Lootnap's own keys change their meaning or
/// shape, and convert older files in `parse`. A file without the number is format 1.
const FORMAT: u64 = 1;
/// Only in the file, never among the values.
const FORMAT_KEY: &str = "lootnap:format";

/// Lootnap's own keys that more than one of its processes uses; `schedule::ALARMS_KEY` is one more.
pub const LAST_RUN_KEY: &str = "lootnap:lastRun";
pub const BADGE_KEY: &str = "lootnap:badge";
/// The upstream version the stored values are from; none before the first run.
pub const INSTALLED_KEY: &str = "lootnap:upstreamVersion";

pub struct Storage {
    /// None: a dry run, which keeps nothing.
    path: Option<PathBuf>,
    values: Map<String, Value>,
    /// The file's time when it was last read or written here.
    modified: Option<SystemTime>,
    /// Other processes' changes that `refresh` has yet to give.
    unseen: Vec<Change>,
}

#[derive(Debug, PartialEq)]
pub struct Change {
    pub key: String,
    pub old: Value,
    pub new: Value,
}

impl Storage {
    /// A missing file is empty storage; an unreadable one, or one from a newer Lootnap, is an error, so it is never
    /// overwritten.
    pub fn open(path: PathBuf) -> io::Result<Storage> {
        let mut storage = Storage::unread(path);
        storage.read()?;
        storage.unseen.clear();
        Ok(storage)
    }

    /// The same for the container's page, which is there without the file too: empty until it can be read. Each use tries
    /// again, and until then a write fails.
    #[cfg(unix)]
    pub fn open_or_wait(path: PathBuf) -> Storage {
        Storage::open(path.clone()).unwrap_or_else(|_| Storage::unread(path))
    }

    fn unread(path: PathBuf) -> Storage {
        Storage { path: Some(path), values: Map::new(), modified: None, unseen: Vec::new() }
    }

    fn read(&mut self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        // Before the text, so a write between the two is read again later rather than missed.
        let modified = modified(path);
        let values: Map<String, Value> = match fs::read_to_string(path) {
            Ok(text) => parse(&text)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Map::new(),
            Err(error) => return Err(error),
        };
        let gone = self.values.keys().filter(|key| !values.contains_key(*key));
        for key in values.keys().chain(gone) {
            let (old, new) = (self.get(key), values.get(key).unwrap_or(&Value::Null));
            if old != new {
                self.unseen.push(Change { key: key.clone(), old: old.clone(), new: new.clone() });
            }
        }
        self.values = values;
        self.modified = modified;
        Ok(())
    }

    /// Reads the file again if another process wrote it, and gives what changed since the last call.
    pub fn refresh(&mut self) -> io::Result<Vec<Change>> {
        // Elsewhere two writes can share one time, since the clock files get there moves in steps of milliseconds.
        if cfg!(not(target_os = "macos")) || self.path.as_deref().is_some_and(|path| modified(path) != self.modified) {
            self.read()?;
        }
        Ok(std::mem::take(&mut self.unseen))
    }

    /// Why it cannot be read: see `is_damaged`.
    pub fn is_file_damaged(&self) -> bool {
        self.path.as_deref().is_some_and(is_damaged)
    }

    pub fn values(&self) -> &Map<String, Value> {
        &self.values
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
        self.update(key, |_| value)
    }

    /// The same for a value made from what is stored: `change` sees the file as it is, and no other process writes
    /// in between.
    pub fn update(&mut self, key: &str, change: impl FnOnce(&Storage) -> Value) -> io::Result<Option<Value>> {
        // Released when dropped.
        let _lock = self.path.as_deref().map(lock).transpose()?;
        self.read()?;
        let value = change(self);
        if *self.get(key) == value {
            return Ok(None);
        }
        let mut values = self.values.clone();
        let old = if value.is_null() { values.remove(key) } else { values.insert(key.into(), value) };
        self.save(values)?;
        Ok(Some(old.unwrap_or(Value::Null)))
    }

    /// The same for a value made from `old` outside the lock. False: something else is stored by now, and stays.
    pub fn swap(&mut self, key: &str, old: &Value, new: Value) -> io::Result<bool> {
        let mut is_current = false;
        self.update(key, |storage| {
            is_current = storage.get(key) == old;
            if is_current { new } else { storage.get(key).clone() }
        })?;
        Ok(is_current)
    }

    /// They are the storage's own only once they are in the file.
    fn save(&mut self, values: Map<String, Value>) -> io::Result<()> {
        if let Some(path) = &self.path {
            let mut file = values.clone();
            file.insert(FORMAT_KEY.into(), FORMAT.into());
            write_private(path, &serde_json::to_string_pretty(&file)?)?;
            self.modified = modified(path);
        }
        self.values = values;
        Ok(())
    }
}

fn parse(text: &str) -> io::Result<Map<String, Value>> {
    let invalid = |error: String| io::Error::new(io::ErrorKind::InvalidData, error);
    let values: Map<String, Value> = serde_json::from_str(text).map_err(|error| invalid(error.to_string()))?;
    let mut values: Map<String, Value> = values.into_iter().map(|(key, value)| (old_name::key(key), value)).collect();
    let format = values.remove(FORMAT_KEY).unwrap_or(FORMAT.into());
    if format != FORMAT {
        return Err(invalid(format!("its format is {format} and this Lootnap knows {FORMAT}; a newer Lootnap may have written it")));
    }
    Ok(values)
}

/// Whether the file is there and is no JSON any more. One from a newer Lootnap is not damaged.
pub fn is_damaged(path: &Path) -> bool {
    fs::read(path).is_ok_and(|text| serde_json::from_slice::<Map<String, Value>>(&text).is_err())
}

/// Puts a damaged file aside under another name, so that Lootnap starts anew.
pub fn set_aside(path: &Path) -> io::Result<()> {
    let _lock = lock(path)?;
    // Another process may have repaired it meanwhile.
    if is_damaged(path) { fs::rename(path, path.with_extension("damaged.json")) } else { Ok(()) }
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|data| data.modified()).ok()
}

/// Waits for the other processes' writes, which take milliseconds.
fn lock(path: &Path) -> io::Result<File> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let file = File::create(path.with_extension("lock"))?;
    file.lock()?;
    Ok(file)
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

    #[test]
    fn only_a_damaged_file_is_put_aside() {
        let directory = std::env::temp_dir().join(format!("lootnap-damaged-test-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("storage.json");
        assert!(!is_damaged(&path), "a missing file is empty storage");
        for good in ["{}", r#"{"lootnap:format": 99, "local:counter": 1}"#] {
            fs::write(&path, good).unwrap();
            assert!(!is_damaged(&path), "{good}");
            set_aside(&path).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), good, "left alone");
        }
        for bad in ["", r#"{"local:counter": "#, "[]"] {
            fs::write(&path, bad).unwrap();
            assert!(is_damaged(&path) && Storage::open(path.clone()).is_err(), "{bad}");
            set_aside(&path).unwrap();
            assert_eq!(fs::read_to_string(directory.join("storage.damaged.json")).unwrap(), bad, "kept");
            assert!(Storage::open(path.clone()).unwrap().values().is_empty());
        }
        fs::remove_dir_all(&directory).unwrap();
    }
    use serde_json::json;

    fn scratch_path(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!("lootnap-storage-test-{}-{name}", std::process::id()));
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
    fn two_processes_keep_each_others_values_and_see_the_changes() {
        let path = scratch_path("shared");
        let mut run = Storage::open(path.clone()).unwrap();
        let mut window = Storage::open(path.clone()).unwrap();
        run.set("local:counter", json!(1)).unwrap();
        window.set("local:active", json!(false)).unwrap();
        run.set("local:counter", json!(2)).unwrap();
        let change = |key: &str, old: Value, new: Value| Change { key: key.into(), old, new };
        assert_eq!(run.refresh().unwrap(), [change("local:active", Value::Null, json!(false))]);
        assert_eq!(run.refresh().unwrap(), []);
        let seen = window.refresh().unwrap();
        assert_eq!(seen, [change("local:counter", Value::Null, json!(1)), change("local:counter", json!(1), json!(2))]);
        window.set("local:active", Value::Null).unwrap();
        assert_eq!(run.refresh().unwrap(), [change("local:active", json!(false), Value::Null)]);
        let stored = Storage::open(path.clone()).unwrap();
        assert_eq!((stored.get("local:counter"), stored.get("local:active")), (&json!(2), &Value::Null));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_write_waits_for_another_processs_lock() {
        let path = scratch_path("lock");
        let held = lock(&path).unwrap();
        let mut storage = Storage::open(path.clone()).unwrap();
        let writer = std::thread::spawn(move || storage.set("local:counter", json!(1)).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!writer.is_finished() && !path.exists());
        drop(held);
        assert_eq!(writer.join().unwrap(), Some(Value::Null));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_update_starts_from_what_another_process_just_wrote() {
        let path = scratch_path("update");
        let mut run = Storage::open(path.clone()).unwrap();
        let mut window = Storage::open(path.clone()).unwrap();
        let add = |storage: &mut Storage, name: &str| {
            storage.update("lootnap:alarms", |stored| {
                let mut names = stored.get("lootnap:alarms").as_array().cloned().unwrap_or_default();
                names.push(json!(name));
                json!(names)
            })
        };
        add(&mut run, "a").unwrap();
        add(&mut window, "b").unwrap();
        add(&mut run, "c").unwrap();
        assert_eq!(run.get("lootnap:alarms"), &json!(["a", "b", "c"]));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_value_made_from_an_outdated_one_is_not_stored() {
        let path = scratch_path("swap");
        let mut run = Storage::open(path.clone()).unwrap();
        let mut window = Storage::open(path.clone()).unwrap();
        const CODES: &str = "local:pendingRedemptions";
        run.set(CODES, json!(["a"])).unwrap();
        // The window takes "a" out of the list it has read, and the run adds "b" to it.
        run.set(CODES, json!(["a", "b"])).unwrap();
        assert!(!window.swap(CODES, &json!(["a"]), json!([])).unwrap());
        assert_eq!(window.get(CODES), &json!(["a", "b"]), "to make the change from");
        assert!(window.swap(CODES, &json!(["a", "b"]), json!(["b"])).unwrap());
        run.refresh().unwrap();
        assert_eq!(run.get(CODES), &json!(["b"]));
        assert!(!run.swap("local:unset", &json!(1), json!(2)).unwrap());
        assert!(run.swap("local:unset", &Value::Null, json!(2)).unwrap());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_file_says_its_format_and_a_newer_one_is_left_alone() {
        let path = scratch_path("format");
        let on_disk = || serde_json::from_str::<Value>(&fs::read_to_string(&path).unwrap()).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, r#"{"local:counter": 1}"#).unwrap();
        let mut storage = Storage::open(path.clone()).unwrap();
        storage.set("local:counter", json!(2)).unwrap();
        assert_eq!(on_disk(), json!({ "lootnap:format": 1, "local:counter": 2 }), "a file without a number is format 1");
        assert_eq!(storage.refresh().unwrap(), []);
        let mut reopened = Storage::open(path.clone()).unwrap();
        assert_eq!(reopened.values().len(), 1, "the number is not a value");
        reopened.set("local:counter", json!(3)).unwrap();

        for newer in [json!({ "lootnap:format": 2 }), json!({ "lootnap:format": "x" })] {
            fs::write(&path, newer.to_string()).unwrap();
            assert!(Storage::open(path.clone()).is_err());
            assert!(storage.set("local:counter", json!(4)).is_err(), "nor by a process that was already running");
            assert_eq!(on_disk(), newer);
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
