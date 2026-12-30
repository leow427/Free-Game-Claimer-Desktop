//! Whose sign-ins the recorded "signed in" are about. Every build of Lootnap shares storage.json, but on macOS WebKit keeps
//! the sign-ins themselves under the program's own name, so one build's "signed in" can be wrong for another.

use std::io;
use std::path::Path;

use serde_json::Value;

use crate::claim::renewal::forget_failures;
use crate::claim::sign_ins::SEEN_KEY;
use crate::storage::{Storage, set_aside};
use crate::upstream::UPSTREAM;

pub const SESSIONS_OF_KEY: &str = "lootnap:sessionsOf";

/// Before anything else reads the storage. Never stops the start.
pub fn check(identifier: &str, data_dir: &Path) {
    let checked = name(identifier).and_then(|name| {
        let mut storage = Storage::open(data_dir.join("storage.json"))?;
        forget_sign_ins_of_another(&mut storage, &name)
    });
    if let Err(error) = checked {
        eprintln!("lootnap: could not check whose sign-ins storage.json records: {error}");
    }
}

/// Puts a damaged storage.json aside. The empty one names this program, whose sign-ins it will record, or the next start
/// would forget them.
pub fn start_over(identifier: &str, data_dir: &Path) -> io::Result<()> {
    set_aside(&data_dir.join("storage.json"))?;
    check(identifier, data_dir);
    Ok(())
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
    storage.set(SEEN_KEY, Value::Null)?;
    // The note that Google is the way in stays: without it nothing would renew the first program's sign-in when that is back.
    forget_failures(storage)?;
    // Last, so that an interrupted start does it again.
    storage.set(SESSIONS_OF_KEY, name.into())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::renewal::FAILED_KEY;
    use serde_json::json;

    /// Every store signed in but Steam, which is signed out.
    fn recorded_by(name: Value) -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        for store in &UPSTREAM.stores {
            storage.set(&format!("local:{}", store.login_key), json!(store.id != "steam")).unwrap();
        }
        storage.set("local:active", json!(true)).unwrap();
        storage.set(SEEN_KEY, json!({ "epic": 1 })).unwrap();
        storage.set(FAILED_KEY, json!(2)).unwrap();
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
        assert_eq!(storage.get(SEEN_KEY), &Value::Null, "or a run would look, and say \"signed out\"");
        assert_eq!(storage.get(FAILED_KEY), &Value::Null, "or a run would look at Epic again and again");
        assert_eq!(storage.get(SESSIONS_OF_KEY), "io.example.app");
    }

    #[test]
    fn another_programs_signed_in_is_forgotten() {
        assert_forgotten(recorded_by(json!("lootnap")));
    }

    #[test]
    fn signed_in_is_forgotten_when_nothing_says_whose_it_is() {
        assert_forgotten(recorded_by(Value::Null));
    }

    #[test]
    fn a_sign_in_made_after_starting_over_is_kept() {
        let data_dir = std::env::temp_dir().join(format!("lootnap-start-over-test-{}", std::process::id()));
        std::fs::create_dir_all(&data_dir).unwrap();
        let path = data_dir.join("storage.json");
        std::fs::write(&path, "{").unwrap();
        start_over("io.example.app", &data_dir).unwrap();
        Storage::open(path.clone()).unwrap().set("local:epicLoggedIn", json!(true)).unwrap();
        // The next start.
        check("io.example.app", &data_dir);
        assert_eq!(Storage::open(path).unwrap().get("local:epicLoggedIn"), true);
        std::fs::remove_dir_all(&data_dir).unwrap();
    }

    #[test]
    fn this_programs_own_signed_in_stays() {
        let mut storage = recorded_by(json!("io.example.app"));
        let before = storage.values().clone();
        forget_sign_ins_of_another(&mut storage, "io.example.app").unwrap();
        assert_eq!(storage.values(), &before);
    }
}
