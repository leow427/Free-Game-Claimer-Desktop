//! Upstream's list of codes the user could lose. Prime Gaming's page puts a code there and hands on only an id in the address of the
//! page that redeems it. That page reads the code off the list, and takes it off once it is redeemed.

use serde_json::{Value, json};
use tauri::Url;

pub const CODES_KEY: &str = "local:pendingRedemptions";

/// The code of an entry whose address leads to the page that redeems it by itself.
pub fn handed_on(entry: &Value) -> Option<String> {
    let address = Url::parse(entry["redeemUrl"].as_str()?).ok()?;
    let has_id = address.query_pairs().any(|(key, _)| key == "extRedeem");
    has_id.then(|| entry["code"].as_str().filter(|code| !code.is_empty()).map(String::from))?
}

/// The entries for these stores. A page gets no others: they are keys to games.
pub fn of(platforms: &[&str], list: &Value) -> Value {
    let is_theirs = |entry: &&Value| entry["platform"].as_str().is_some_and(|platform| platforms.contains(&platform));
    list.as_array().map_or(Value::Null, |list| list.iter().filter(is_theirs).cloned().collect())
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

    /// U27.1
    #[test]
    fn a_code_on_its_way_to_be_redeemed_is_known_by_its_address() {
        let handed = |code: &str, address: &str| handed_on(&json!({ "code": code, "platform": "GOG", "redeemUrl": address }));
        assert_eq!(handed("AB-12", "https://www.gog.com/en/redeem?extRedeem=1"), Some("AB-12".into()));
        assert_eq!(handed("AB-12", "https://www.gog.com/en/redeem"), None, "left for the user");
        assert_eq!(handed("", "https://luna.amazon.com/claims/a-gog/dp/1?extRedeem=1"), None, "Amazon's page showed none");
        assert_eq!(handed("AB-12", ""), None);
        assert_eq!(handed_on(&Value::Null), None);
    }

    #[test]
    fn a_store_gets_only_its_own_codes() {
        let entry = |code: &str, platform: &str| json!({ "code": code, "platform": platform });
        let (gog, steam, windows) = (entry("a", "GOG"), entry("b", "Steam"), entry("c", "Windows"));
        let list = json!([gog, steam, windows]);
        assert_eq!(of(&["GOG"], &list), json!([gog]));
        assert_eq!(of(&["GOG", "Windows", "Legacy"], &list), json!([gog, windows]));
        assert_eq!(of(&["Legacy"], &list), json!([]));
        assert_eq!(of(&["GOG"], &Value::Null), Value::Null);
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
        for text in ["https://www.gog.com/en/redeem", "https://account.microsoft.com/billing/redeem", "https://promo.legacygames.com", "extRedeem"] {
            assert!(content.contains(&format!("\"{text}\"")), "{text}");
        }
        let background = include_str!("../../dist/background.js");
        assert!(background.contains("entry.code || entry.redeemUrl"), "the key of an entry");
    }
}
