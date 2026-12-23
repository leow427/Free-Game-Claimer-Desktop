//! Whose sign-ins the recorded "signed in" are about. Every build of FGCD shares storage.json, but on macOS WebKit keeps
//! the sign-ins themselves under the program's own name, so one build's "signed in" can be wrong for another.

use std::io;
use std::path::Path;

use serde_json::Value;

use crate::storage::Storage;
use crate::upstream::UPSTREAM;

const SESSIONS_OF_KEY: &str = "fgcd:sessionsOf";

/// Before anything else reads the storage. Never stops the start.
pub fn check(identifier: &str, data_dir: &Path) {
    let checked = name(identifier).and_then(|name| {
        let mut storage = Storage::open(data_dir.join("storage.json"))?;
        forget_sign_ins_of_another(&mut storage, &name)
    });
    if let Err(error) = checked {
        eprintln!("fgcd: could not check whose sign-ins storage.json records: {error}");
    }
}

/// The name this program's sign-ins are kept under.
fn name(identifier: &str) -> io::Result<String> {
    #[cfg(target_os = "macos")]
    if !crate::notify::is_bundled() {
        return Ok(std::env::current_exe()?.file_name().unwrap_or_default().to_string_lossy().into_owned());
    }
    Ok(identifier.into())
}

/// "Signed out" is kept: it only asks for a sign-in, while a wrong "signed in" hides that one is needed. No name is another
/// one too, since older versions recorded none.
fn forget_sign_ins_of_another(storage: &mut Storage, name: &str) -> io::Result<()> {
    if *storage.get(SESSIONS_OF_KEY) == name {
        return Ok(());
    }
    for store in &UPSTREAM.stores {
        let login_key = format!("local:{}", store.login_key);
        if *storage.get(&login_key) == true {
            storage.set(&login_key, Value::Null)?;
        }
    }
    // Last, so that an interrupted start does it again.
    storage.set(SESSIONS_OF_KEY, name.into())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Every store signed in but Steam, which is signed out.
    fn recorded_by(name: Value) -> Storage {
        let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
        storage.keep_nothing();
        for store in &UPSTREAM.stores {
            storage.set(&format!("local:{}", store.login_key), json!(store.id != "steam")).unwrap();
        }
        storage.set("local:active", json!(true)).unwrap();
        storage.set(SESSIONS_OF_KEY, name).unwrap();
        storage
    }

    fn assert_forgotten(mut storage: Storage) {
        forget_sign_ins_of_another(&mut storage, "io.example.app").unwrap();
        for store in &UPSTREAM.stores {
            let expected = if store.id == "steam" { json!(false) } else { Value::Null };
            assert_eq!(storage.get(&format!("local:{}", store.login_key)), &expected, "{}", store.id);
        }
        assert_eq!(storage.get("local:active"), true);
        assert_eq!(storage.get(SESSIONS_OF_KEY), "io.example.app");
    }

    #[test]
    fn another_programs_signed_in_is_forgotten() {
        assert_forgotten(recorded_by(json!("fgcd")));
    }

    #[test]
    fn signed_in_is_forgotten_when_nothing_says_whose_it_is() {
        assert_forgotten(recorded_by(Value::Null));
    }

    #[test]
    fn this_programs_own_signed_in_stays() {
        let mut storage = recorded_by(json!("io.example.app"));
        let before = storage.values().clone();
        forget_sign_ins_of_another(&mut storage, "io.example.app").unwrap();
        assert_eq!(storage.values(), &before);
    }
}
