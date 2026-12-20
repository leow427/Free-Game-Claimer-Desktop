//! What fgcd's page bundle (page/bridge.ts) hands to Rust, and upstream's values Rust needs. The bundle runs in the
//! page's own JavaScript world, where Epic's scripts run too, so every message is checked for its shape and only a
//! fixed list of actions is acted on.

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value;

/// Upstream's values, read from its modules by `npm run bundle` (scripts/bundle.mjs).
#[derive(Debug, Deserialize)]
pub struct Upstream {
    /// utils/claimPacing.ts: how long a claim tab is waited for, the pause between two Epic checkouts, and the
    /// spacing after a tab that started none.
    pub tab_max_wait_ms: u64,
    pub pause_min_ms: u64,
    pub pause_max_ms: u64,
    pub tab_spacing_ms: u64,
    /// utils/health.ts
    pub health_problems: Vec<String>,
    pub health_detail_keys: Vec<String>,
    /// utils/epicGames.ts
    pub epic_product_base: String,
    pub epic_free_games_url: String,
    /// enums/platforms.ts, Platforms.Epic
    pub epic_platform: String,
}

pub static UPSTREAM: LazyLock<Upstream> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../dist/epic-constants.json")).expect("npm run bundle wrote valid constants")
});

/// More than any honest drain carries (a listing is a few hundred bytes a game).
const MAX_DRAIN_BYTES: usize = 1 << 20;
const MAX_TITLE_CHARS: usize = 120;
/// Ids are JavaScript numbers counted up from 1.
const MAX_ID: u64 = (1 << 53) - 1;

/// One read of the page's outbox.
#[derive(Debug, PartialEq)]
pub struct Drained {
    /// Upstream's content script has registered its message listener.
    pub ready: bool,
    /// Upstream's `epicProductKey` of the page's address.
    pub product: Option<String>,
    pub messages: Vec<Value>,
}

/// `drain` returns a JSON string, which the webview hands over JSON-encoded once more. `None`: no handle on the
/// page (not an Epic store page, or not loaded yet), or not the shape `drain` returns.
pub fn parse_drained(raw: &str) -> Option<Drained> {
    if raw.len() > MAX_DRAIN_BYTES {
        return None;
    }
    #[derive(Deserialize)]
    struct Raw {
        ready: bool,
        product: Option<String>,
        messages: Vec<Value>,
    }
    let json: String = serde_json::from_str(raw).ok()?;
    let parsed: Raw = serde_json::from_str(&json).ok()?;
    Some(Drained { ready: parsed.ready, product: parsed.product, messages: parsed.messages })
}

/// The messages epic.content.ts and its imports send to the background (`browser.runtime.sendMessage`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// No problem means the claim worked. Its free-text note is never kept.
    ReportHealth { problem: Option<String>, detail_key: Option<String> },
    ClaimConfirmed,
    EpicClaimed,
    EpicCheckoutStarted,
    EpicClaimSignedOut,
    EpicClaimUnavailable,
    EpicClaimNoProductPage,
    EpicClaimPageError,
    EpicClaimNotFree,
    EpicClaimPriced,
    BringTabToFront,
    ShowStalledCheckout,
    CloseTab,
}

impl Action {
    pub fn name(&self) -> &'static str {
        match self {
            Action::ReportHealth { .. } => "reportHealth",
            Action::ClaimConfirmed => "claimConfirmed",
            Action::EpicClaimed => "epicClaimed",
            Action::EpicCheckoutStarted => "epicCheckoutStarted",
            Action::EpicClaimSignedOut => "epicClaimSignedOut",
            Action::EpicClaimUnavailable => "epicClaimUnavailable",
            Action::EpicClaimNoProductPage => "epicClaimNoProductPage",
            Action::EpicClaimPageError => "epicClaimPageError",
            Action::EpicClaimNotFree => "epicClaimNotFree",
            Action::EpicClaimPriced => "epicClaimPriced",
            Action::BringTabToFront => "bringTabToFront",
            Action::ShowStalledCheckout => "showStalledCheckout",
            Action::CloseTab => "closeTab",
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Incoming {
    Message { id: u64, action: Action },
    StorageGet { id: u64, key: String },
    StorageSet { id: u64, key: String, value: Value },
    /// Titles cleaned of control characters and shortened; links still to be checked.
    Listing { games: Vec<(String, String)> },
    ListingFailed,
}

/// Not acted on. A request with an id still gets an answer (null), so upstream's script does not wait for good.
#[derive(Debug, PartialEq)]
pub struct Rejected {
    pub id: Option<u64>,
    pub reason: &'static str,
}

pub fn parse_incoming(value: &Value) -> Result<Incoming, Rejected> {
    let id = value["id"].as_u64().filter(|id| (1..=MAX_ID).contains(id));
    let reject = |reason| Rejected { id, reason };
    match value["kind"].as_str() {
        Some("message") => {
            let id = id.ok_or(reject("message without an id"))?;
            let action = parse_action(&value["message"]).map_err(reject)?;
            Ok(Incoming::Message { id, action })
        }
        Some("storageGet") => {
            let id = id.ok_or(reject("storage read without an id"))?;
            let key = value["key"].as_str().ok_or(reject("storage read without a key"))?;
            Ok(Incoming::StorageGet { id, key: key.into() })
        }
        Some("storageSet") => {
            let id = id.ok_or(reject("storage write without an id"))?;
            let key = value["key"].as_str().ok_or(reject("storage write without a key"))?;
            let value = value.get("value").cloned().ok_or(reject("storage write without a value"))?;
            Ok(Incoming::StorageSet { id, key: key.into(), value })
        }
        Some("listing") => {
            let games = value["games"].as_array().ok_or(reject("listing without games"))?;
            let games = games
                .iter()
                .map(|game| match (game["title"].as_str(), game["link"].as_str()) {
                    (Some(title), Some(link)) => Ok((clean_title(title), link.to_string())),
                    _ => Err(reject("listed game without a title or link")),
                })
                .collect::<Result<_, _>>()?;
            Ok(Incoming::Listing { games })
        }
        Some("listingFailed") => Ok(Incoming::ListingFailed),
        _ => Err(reject("unknown kind")),
    }
}

fn parse_action(message: &Value) -> Result<Action, &'static str> {
    if message["target"] != "background" {
        return Err("message not for the background");
    }
    let is_epic = message["data"]["platform"] == UPSTREAM.epic_platform.as_str();
    let action = match message["action"].as_str() {
        Some("reportHealth") => {
            if !is_epic {
                return Err("reportHealth for another platform");
            }
            let problem = one_of(&message["data"]["problem"], &UPSTREAM.health_problems).ok_or("unknown health problem")?;
            let detail_key = one_of(&message["data"]["detailKey"], &UPSTREAM.health_detail_keys).ok_or("unknown health detail")?;
            Action::ReportHealth { problem, detail_key }
        }
        Some("claimConfirmed") if is_epic => Action::ClaimConfirmed,
        Some("claimConfirmed") => return Err("claimConfirmed for another platform"),
        Some("epicClaimed") => Action::EpicClaimed,
        Some("epicCheckoutStarted") => Action::EpicCheckoutStarted,
        Some("epicClaimSignedOut") => Action::EpicClaimSignedOut,
        Some("epicClaimUnavailable") => Action::EpicClaimUnavailable,
        Some("epicClaimNoProductPage") => Action::EpicClaimNoProductPage,
        Some("epicClaimPageError") => Action::EpicClaimPageError,
        Some("epicClaimNotFree") => Action::EpicClaimNotFree,
        Some("epicClaimPriced") => Action::EpicClaimPriced,
        Some("bringTabToFront") => Action::BringTabToFront,
        Some("showStalledCheckout") => Action::ShowStalledCheckout,
        Some("closeTab") => Action::CloseTab,
        _ => return Err("unknown action"),
    };
    Ok(action)
}

/// `Some(None)`: absent (JSON drops `undefined`). `None`: present but not one of `allowed`.
fn one_of(value: &Value, allowed: &[String]) -> Option<Option<String>> {
    match value {
        Value::Null => Some(None),
        Value::String(text) if allowed.contains(text) => Some(Some(text.clone())),
        _ => None,
    }
}

fn clean_title(title: &str) -> String {
    title.chars().filter(|c| !c.is_control()).take(MAX_TITLE_CHARS).collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message(id: u64, message: Value) -> Value {
        json!({ "kind": "message", "id": id, "message": message })
    }

    fn action(value: Value) -> Result<Incoming, Rejected> {
        parse_incoming(&message(7, value))
    }

    #[test]
    fn drained_output_is_read_from_its_doubly_encoded_string() {
        let inner = r#"{"ready":true,"product":"p/some-game","messages":[{"kind":"listingFailed"}]}"#;
        let drained = parse_drained(&serde_json::to_string(inner).unwrap()).unwrap();
        assert!(drained.ready);
        assert_eq!(drained.product.as_deref(), Some("p/some-game"));
        assert_eq!(drained.messages.len(), 1);
        assert_eq!(parse_drained("null"), None);
        assert_eq!(parse_drained(""), None);
        assert_eq!(parse_drained(&serde_json::to_string(r#"{"ready":"yes"}"#).unwrap()), None);
        let huge = serde_json::to_string(&"x".repeat(MAX_DRAIN_BYTES)).unwrap();
        assert_eq!(parse_drained(&huge), None);
    }

    #[test]
    fn upstreams_messages_are_recognised() {
        let health = json!({
            "target": "background",
            "action": "reportHealth",
            "data": { "platform": "Epic Games", "problem": "captcha", "detailKey": "healthEpicCaptcha", "note": "free text" },
        });
        assert_eq!(
            action(health),
            Ok(Incoming::Message {
                id: 7,
                action: Action::ReportHealth { problem: Some("captcha".into()), detail_key: Some("healthEpicCaptcha".into()) },
            })
        );
        let ok = json!({ "target": "background", "action": "reportHealth", "data": { "platform": "Epic Games" } });
        assert_eq!(
            action(ok),
            Ok(Incoming::Message { id: 7, action: Action::ReportHealth { problem: None, detail_key: None } })
        );
        let confirmed = json!({ "target": "background", "action": "claimConfirmed", "data": { "platform": "Epic Games" } });
        assert_eq!(action(confirmed), Ok(Incoming::Message { id: 7, action: Action::ClaimConfirmed }));
        for name in ["epicClaimSignedOut", "epicCheckoutStarted", "closeTab", "bringTabToFront", "showStalledCheckout"] {
            let Ok(Incoming::Message { action, .. }) = action(json!({ "target": "background", "action": name })) else {
                panic!("{name} is not recognised");
            };
            assert_eq!(action.name(), name);
        }
    }

    #[test]
    fn anything_else_is_rejected_but_still_answered_by_id() {
        let rejected = |value: Value| action(value).unwrap_err();
        assert_eq!(rejected(json!({ "target": "background", "action": "claim" })).reason, "unknown action");
        assert_eq!(rejected(json!({ "target": "content", "action": "closeTab" })).reason, "message not for the background");
        let other_platform = json!({ "target": "background", "action": "reportHealth", "data": { "platform": "Steam" } });
        assert_eq!(rejected(other_platform).reason, "reportHealth for another platform");
        let odd_problem =
            json!({ "target": "background", "action": "reportHealth", "data": { "platform": "Epic Games", "problem": "<b>" } });
        assert_eq!(rejected(odd_problem), Rejected { id: Some(7), reason: "unknown health problem" });
        let forged_claim = json!({ "target": "background", "action": "claimConfirmed", "data": {} });
        assert_eq!(rejected(forged_claim).reason, "claimConfirmed for another platform");

        assert_eq!(parse_incoming(&json!({ "kind": "eval", "id": 3 })), Err(Rejected { id: Some(3), reason: "unknown kind" }));
        let no_id = parse_incoming(&json!({ "kind": "message", "message": { "target": "background", "action": "closeTab" } }));
        assert_eq!(no_id, Err(Rejected { id: None, reason: "message without an id" }));
        let bad_id = parse_incoming(&json!({ "kind": "storageGet", "id": -1, "key": "local:counter" }));
        assert_eq!(bad_id.unwrap_err().id, None);
        assert!(parse_incoming(&json!("closeTab")).is_err());
    }

    #[test]
    fn storage_calls_and_listings_are_read() {
        assert_eq!(
            parse_incoming(&json!({ "kind": "storageSet", "id": 2, "key": "local:epicLoggedIn", "value": false })),
            Ok(Incoming::StorageSet { id: 2, key: "local:epicLoggedIn".into(), value: json!(false) })
        );
        assert_eq!(
            parse_incoming(&json!({ "kind": "storageSet", "id": 2, "key": "local:epicLoggedIn" })).unwrap_err().reason,
            "storage write without a value"
        );
        assert_eq!(
            parse_incoming(&json!({ "kind": "storageGet", "id": 4, "key": "local:epicGames" })),
            Ok(Incoming::StorageGet { id: 4, key: "local:epicGames".into() })
        );
        let listing = json!({ "kind": "listing", "games": [{ "title": " A\u{0007} Game\n", "link": "https://store.epicgames.com/en-US/p/a-game" }] });
        assert_eq!(
            parse_incoming(&listing),
            Ok(Incoming::Listing { games: vec![("A Game".into(), "https://store.epicgames.com/en-US/p/a-game".into())] })
        );
        assert!(parse_incoming(&json!({ "kind": "listing", "games": [{ "title": 1 }] })).is_err());
    }
}
