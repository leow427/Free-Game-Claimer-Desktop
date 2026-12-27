//! What upstream's code gets from a browser alike in both of Lootnap's own pages, the background's and the main window's.

use serde_json::{Value, json};
use tauri::UriSchemeResponder;
use tauri::http::{Response, header};

use crate::storage::Storage;
use crate::upstream::store_host;

/// Its switch, off until the user turns it on.
pub fn uses_indiegala(storage: &Storage) -> bool {
    *storage.get("local:indieGalaCheck") == true
}

/// The answer to a call of page/host.ts.
pub fn respond(responder: UriSchemeResponder, result: Result<Value, String>) {
    let body = match result {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": error }),
    };
    let response = Response::builder().header(header::CONTENT_TYPE, "application/json").body(body.to_string().into_bytes());
    responder.respond(response.expect("the response is valid"));
}

/// Upstream's values only; Lootnap's own are not the page's to change.
pub fn extension_key(key: &str) -> Result<&str, String> {
    if key.starts_with("local:") { Ok(key) } else { Err(format!("not a storage key: {key}")) }
}

/// What a browser's user would grant: every host on upstream's list, and notifications. Upstream asks IndieGala for its
/// games whenever it may, also while the store is off, so it may only while `uses_indiegala`. `may_notify`: the user has not
/// turned Lootnap's notifications off in the system's settings.
pub fn is_permitted(call: &Value, uses_indiegala: bool, may_notify: impl Fn() -> bool) -> bool {
    let all = |name: &str, is_granted: &dyn Fn(&str) -> bool| {
        call[name].as_array().is_some_and(|asked| asked.iter().all(|item| item.as_str().is_some_and(is_granted)))
    };
    let is_host = |origin: &str| {
        store_host(&origin.replace('*', "")).is_some_and(|host| uses_indiegala || !host.ends_with("indiegala.com"))
    };
    all("origins", &is_host) && all("permissions", &|name| name == "notifications" && may_notify())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_the_store_hosts_and_notifications() {
        let is_permitted = |call: Value| is_permitted(&call, true, || true);
        assert!(is_permitted(json!({ "origins": ["https://www.gog.com/*"], "permissions": [] })));
        assert!(is_permitted(json!({ "origins": [], "permissions": ["notifications"] })));
        assert!(!is_permitted(json!({ "origins": ["https://www.gog.com/*", "https://evil.example/*"], "permissions": [] })));
        assert!(!is_permitted(json!({ "origins": [], "permissions": ["tabs"] })));
    }

    #[test]
    fn notifications_the_user_turned_off_are_no_longer_granted() {
        assert!(!is_permitted(&json!({ "origins": [], "permissions": ["notifications"] }), true, || false));
        assert!(is_permitted(&json!({ "origins": ["https://www.gog.com/*"], "permissions": [] }), true, || false));
    }

    #[test]
    fn indiegala_is_left_alone_while_it_is_off() {
        for host in ["freebies.indiegala.com", "www.indiegala.com"] {
            let asked = json!({ "origins": [format!("https://{host}/*")], "permissions": [] });
            assert!(is_permitted(&asked, true, || true) && !is_permitted(&asked, false, || true), "{host}");
        }
        assert!(is_permitted(&json!({ "origins": ["https://www.gog.com/*"], "permissions": [] }), false, || true));
    }

    #[test]
    fn a_page_reaches_only_upstreams_values() {
        assert_eq!(extension_key("local:active"), Ok("local:active"));
        assert!(extension_key("lootnap:alarms").is_err());
    }
}
