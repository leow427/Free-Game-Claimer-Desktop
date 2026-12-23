//! What upstream's code gets from a browser alike in both of FGCD's own pages, the background's and the main window's.

use serde_json::{Value, json};
use tauri::UriSchemeResponder;
use tauri::http::{Response, header};

use crate::upstream::store_host;

/// The answer to a call of page/host.ts.
pub fn respond(responder: UriSchemeResponder, result: Result<Value, String>) {
    let body = match result {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": error }),
    };
    let response = Response::builder().header(header::CONTENT_TYPE, "application/json").body(body.to_string().into_bytes());
    responder.respond(response.expect("the response is valid"));
}

/// Upstream's values only; FGCD's own are not the page's to change.
pub fn extension_key(key: &str) -> Result<&str, String> {
    if key.starts_with("local:") { Ok(key) } else { Err(format!("not a storage key: {key}")) }
}

/// What a browser's user would grant: every host on upstream's list, and notifications.
pub fn is_permitted(call: &Value) -> bool {
    let all = |name: &str, is_granted: fn(&str) -> bool| {
        call[name].as_array().is_some_and(|asked| asked.iter().all(|item| item.as_str().is_some_and(is_granted)))
    };
    all("origins", |origin| store_host(&origin.replace('*', "")).is_some()) && all("permissions", |name| name == "notifications")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_the_store_hosts_and_notifications() {
        assert!(is_permitted(&json!({ "origins": ["https://www.gog.com/*"], "permissions": [] })));
        assert!(is_permitted(&json!({ "origins": [], "permissions": ["notifications"] })));
        assert!(!is_permitted(&json!({ "origins": ["https://www.gog.com/*", "https://evil.example/*"], "permissions": [] })));
        assert!(!is_permitted(&json!({ "origins": [], "permissions": ["tabs"] })));
    }

    #[test]
    fn a_page_reaches_only_upstreams_values() {
        assert_eq!(extension_key("local:active"), Ok("local:active"));
        assert!(extension_key("fgcd:alarms").is_err());
    }
}
