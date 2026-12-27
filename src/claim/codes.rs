//! Codes the user could lose. Prime Gaming's page hands a code on in the address of the page that redeems it, and upstream keeps
//! it only once that page has tried. So Lootnap puts it on upstream's list of codes as the page leaves (page/kept-codes.ts);
//! upstream takes it off again once it is redeemed.

use serde_json::{Value, json};
use tauri::Url;

use crate::upstream::https_host;

pub const CODES_KEY: &str = "local:pendingRedemptions";

/// The code in the address of a page that redeems it, as upstream's list has it, but for the time.
pub fn handed_on(address: &Url) -> Option<Value> {
    let platform = match (https_host(address)?, address.path()) {
        ("www.gog.com", "/en/redeem") => "GOG",
        ("account.microsoft.com", "/billing/redeem") => "Windows",
        ("promo.legacygames.com", _) => "Legacy",
        _ => return None,
    };
    let value = |name: &str| address.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    let code = value("extCode").filter(|code| (1..=100).contains(&code.len()))?;
    let title = value("extTitle").filter(|title| title.len() <= 200).unwrap_or("Prime Gaming offer".into());
    Some(json!({ "code": code, "platform": platform, "title": title, "redeemUrl": address.as_str() }))
}

/// The list to store when the background, which made `wanted` out of `read`, may have missed what is `stored` since: the user
/// takes codes off it in the main window.
pub fn merged(read: &Value, wanted: &Value, stored: &Value) -> Value {
    let entries = |list: &Value| list.as_array().cloned().unwrap_or_default();
    // Upstream's `pendingRedemptionKey`.
    let key = |entry: &Value| entry["code"].as_str().filter(|code| !code.is_empty()).or(entry["redeemUrl"].as_str()).map(String::from);
    let (read, wanted) = (entries(read), entries(wanted));
    let added: Vec<Value> = wanted.iter().filter(|entry| !read.contains(entry)).cloned().collect();
    let is_replaced = |entry: &Value| added.iter().any(|new| key(new) == key(entry));
    let is_dropped = |entry: &Value| read.contains(entry) && !wanted.contains(entry);
    let mut list = entries(stored);
    list.retain(|entry| !is_replaced(entry) && !is_dropped(entry));
    list.extend(added);
    json!(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handed(address: &str) -> Option<Value> {
        handed_on(&Url::parse(address).unwrap())
    }

    /// U27.1
    #[test]
    fn a_code_on_its_way_to_be_redeemed_is_kept() {
        let gog = "https://www.gog.com/en/redeem?extCode=AB-12&extTitle=Some+Game+%26+More";
        assert_eq!(handed(gog).unwrap(), json!({ "code": "AB-12", "platform": "GOG", "title": "Some Game & More", "redeemUrl": gog }));
        assert_eq!(handed("https://account.microsoft.com/billing/redeem?extCode=X").unwrap()["platform"], "Windows");
        let legacy = handed("https://promo.legacygames.com/some-game-luna/?extCode=X").unwrap();
        assert_eq!((&legacy["platform"], &legacy["title"]), (&json!("Legacy"), &json!("Prime Gaming offer")));
        for address in [
            "https://www.gog.com/en/redeem",
            "https://www.gog.com/en/redeem?extCode=",
            "https://www.gog.com/en/game/a?extCode=X",
            "https://www.gog.com.evil.example/en/redeem?extCode=X",
            "http://www.gog.com/en/redeem?extCode=X",
            &format!("https://www.gog.com/en/redeem?extCode={}", "X".repeat(101)),
        ] {
            assert_eq!(handed(address), None, "{address}");
        }
    }

    /// F31.1
    #[test]
    fn a_code_the_user_removed_during_a_run_stays_removed() {
        let entry = |code: &str| json!({ "code": code, "redeemUrl": "https://www.gog.com/en/redeem" });
        let (a, b, c) = (entry("a"), entry("b"), entry("c"));
        assert_eq!(merged(&json!([a, b]), &json!([a, b, c]), &json!([b])), json!([b, c]), "added meanwhile");
        assert_eq!(merged(&json!([a, b]), &json!([b]), &json!([a, b])), json!([b]), "redeemed");
        assert_eq!(merged(&Value::Null, &json!([a]), &json!([b])), json!([b, a]), "the first ones");
        let mut failed = a.clone();
        failed["title"] = json!("A");
        assert_eq!(merged(&json!([a, b]), &json!([b, failed]), &json!([a, b])), json!([b, failed]), "the same code, once");
        assert_eq!(merged(&json!([a]), &json!([a, b]), &Value::Null), json!([b]));
    }

    #[test]
    fn upstream_still_hands_codes_on_like_this() {
        let content = include_str!("../../dist/content.js");
        for text in ["https://www.gog.com/en/redeem", "https://account.microsoft.com/billing/redeem", "https://promo.legacygames.com", "extCode", "extTitle"] {
            assert!(content.contains(&format!("\"{text}\"")), "{text}");
        }
        let background = include_str!("../../dist/background.js");
        assert!(background.contains("entry.code || entry.redeemUrl"), "the key of an entry");
        assert!(background.contains("keepCode"));
    }
}
