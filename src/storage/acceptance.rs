//! What storage has to get right whatever the code looks like (docs/state-machines.md, F33).

use std::fs;

use super::*;
use serde_json::json;

#[test]
fn a_value_that_was_not_saved_is_not_read_back() {
    let directory = std::env::temp_dir().join(format!("lootnap-unsaved-test-{}", std::process::id()));
    let path = directory.join("storage.json");
    let mut storage = Storage::open(path.clone()).unwrap();
    storage.set("local:counter", json!(1)).unwrap();
    // Nothing can be written there now.
    fs::create_dir(path.with_extension("json.tmp")).unwrap();
    assert!(storage.set("local:counter", json!(2)).is_err());
    assert_eq!(storage.get("local:counter"), 1);
    assert!(storage.set("local:counter", Value::Null).is_err());
    assert_eq!(storage.get("local:counter"), 1);
    fs::remove_dir_all(&directory).unwrap();
}
