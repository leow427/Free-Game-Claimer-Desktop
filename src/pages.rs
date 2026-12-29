//! What a store page may ask for. page/handle.ts runs in the page's own JavaScript world, where the store's scripts
//! run too, so each entry is checked against the address the webview gave and a fixed list for that store.

use serde::Deserialize;
use serde_json::{Value, json};
use tauri::Url;

use crate::upstream::{UPSTREAM, https_host, scripts_on, store_host};

/// A games list is a few hundred bytes a game; a store's search page fetched for the background is a few MB.
pub const MAX_STORE_BYTES: usize = 1 << 20;
pub const MAX_FETCH_BYTES: usize = 32 << 20;
const MAX_GAMES: usize = 500;

/// What `exchange` returned, with the address the webview read in the same evaluation.
#[derive(Debug)]
pub struct Exchange {
    pub url: Url,
    /// None: no handle on that page.
    pub reply: Option<Reply>,
}

#[derive(Debug, Deserialize)]
pub struct Reply {
    pub entries: Vec<Entry>,
    /// Messages from the background that a listener took.
    pub delivered: Vec<u64>,
    /// A script of upstream's runs in the page and takes messages.
    pub listening: bool,
}

#[derive(Debug, Deserialize)]
pub struct Entry {
    pub page: String,
    pub id: u64,
    pub url: String,
    pub kind: String,
    #[serde(default)]
    pub n: u64,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub message: Value,
    #[serde(default)]
    pub value: Value,
    pub error: Option<String>,
}

pub fn parse_exchange(raw: &str, max_bytes: usize) -> Option<Exchange> {
    if raw.len() > max_bytes {
        return None;
    }
    let (url, reply): (String, Option<String>) = serde_json::from_str(raw).ok()?;
    let reply = match reply {
        Some(json) => Some(serde_json::from_str(&json).ok()?),
        None => None,
    };
    Some(Exchange { url: Url::parse(&url).ok()?, reply })
}

/// The host an entry counts as coming from. Its own address may differ from the page's only within the same site
/// (the page moved on, or the entry is a left-over of the page before it) or for a frame upstream's script runs in.
pub fn entry_host(page: &Url, entry_url: &str) -> Option<String> {
    let host = https_host(page)?;
    let entry_url = Url::parse(entry_url).ok()?;
    let entry_host = https_host(&entry_url)?;
    let is_frame_pair = || {
        scripts_on(host).any(|script| script.all_frames && script.runs_on(entry_host))
    };
    (entry_host == host || is_frame_pair()).then(|| entry_host.to_string())
}

fn platforms_on(host: &str) -> Vec<&'static str> {
    let mut platforms: Vec<&str> = scripts_on(host).map(|script| script.platform.as_str()).collect();
    // gog.content.ts also redeems Prime Gaming's codes.
    if host == "www.gog.com" {
        platforms.push("Prime Gaming");
    }
    platforms
}

/// The messages each store's content script sends its background. Left out on purpose: `claim`, `retryEpicClaim`,
/// `claimListedGame`, `updateFrequency`, `updateActive`, `recheckLogins` and `dismissHealthWarning`, which only upstream's
/// popup sends.
fn actions_on(host: &str) -> &'static [&'static str] {
    match host {
        "store.epicgames.com" | "www.epicgames.com" => &[
            "bringTabToFront",
            "showStalledCheckout",
            "epicClaimed",
            "epicCheckoutStarted",
            "epicClaimSignedOut",
            "epicClaimUnavailable",
            "epicClaimNoProductPage",
            "epicClaimPageError",
            "epicClaimNotFree",
            "epicClaimPriced",
            "epicClaimPageLeft",
            "epicOrderPlaced",
            "epicGateWaiting",
            "epicGateLeft",
            "epicCheckoutTurn",
        ],
        // Its background asks the rest of it by itself, and records what it claimed.
        "www.fab.com" => &["fabCheckoutTask", "fabCheckoutStarted", "fabCheckoutCaptcha", "fabCheckoutEnd", "epicOrderPlaced", "showStalledCheckout"],
        "store.steampowered.com" => &[
            "claimFreeGames",
            "steamClaimNoFreeOffer",
            "steamPassAgeCheck",
            "steamAddFreeLicense",
            "steamRegisterKey",
            "steamKeyResult",
        ],
        "www.gog.com" => &["claimFreeGames", "pendingRedemption"],
        "freebies.indiegala.com" => &["claimFreeGames", "indieGalaClaimResult"],
        "www.indiegala.com" => &["wheelSignedOut", "wheelSpun", "giftKeysRead"],
        "account.microsoft.com" | "www.microsoft.com" | "legacygames.com" | "promo.legacygames.com" => &["pendingRedemption"],
        // Prime Gaming's claims pages, on gaming.amazon.com and each country's Luna site.
        _ if platforms_on(host).contains(&"Prime Gaming") => &["claimFreeGames", "pendingRedemption", "primeClaimNotTried"],
        _ => &[],
    }
}

/// The message as the background may get it, or why not.
pub fn check_message(host: &str, message: &Value) -> Result<Value, &'static str> {
    let platforms = platforms_on(host);
    if platforms.is_empty() {
        return Err("message from a page no script runs on");
    }
    let action = message["action"].as_str().ok_or("message without an action")?;
    let data = &message["data"];
    if message["target"] != "background" || !(data.is_object() || data.is_null()) {
        return Err("message of an unknown shape");
    }
    let is_own_platform = || data["platform"].as_str().is_some_and(|platform| platforms.contains(&platform));
    match action {
        _ if host == "www.fab.com" && !actions_on(host).contains(&action) => return Err("message not on this store's list"),
        "closeTab" => {}
        "reportHealth" if !data["offerUrl"].is_null() && !is_prime_offer(&data["offerUrl"]) => return Err("report without its offer"),
        "reportHealth" | "claimConfirmed" if is_own_platform() => {}
        "reportHealth" | "claimConfirmed" => return Err("report for another store"),
        "claimFreeGames" if !are_games_of(&data["freeGames"], &platforms) => return Err("games of an unknown shape"),
        "epicGateWaiting" if !is_gate(data) => return Err("gate of an unknown shape"),
        "fabCheckoutEnd" if !is_checkout_end(data) => return Err("checkout's end of an unknown shape"),
        "epicClaimPageLeft" if !data["note"].is_string() => return Err("note of an unknown shape"),
        "primeClaimNotTried" if !is_prime_offer(&data["offerUrl"]) => return Err("report without its offer"),
        _ if actions_on(host).contains(&action) => {}
        _ => return Err("message not on this store's list"),
    }
    let mut checked = json!({ "target": "background", "action": action });
    if !data.is_null() {
        checked["data"] = data.clone();
    }
    Ok(checked)
}

/// A store page's games: each of that store, with a link to a store's site, which the background may open.
fn are_games_of(games: &Value, platforms: &[&str]) -> bool {
    games.as_array().is_some_and(|games| {
        games.len() <= MAX_GAMES
            && games.iter().all(|game| {
                game["title"].is_string()
                    && game["platform"].as_str().is_some_and(|platform| platforms.contains(&platform))
                    && game["link"].as_str().is_some_and(|link| store_host(link).is_some())
            })
    })
}

/// Epic's gate as the page tells of it. `since` is left out once the user has set its warning aside.
fn is_gate(data: &Value) -> bool {
    let is_time = data["since"].is_null() || data["since"].is_number();
    data["hasBeenVisible"].is_boolean() && data["wasShown"].is_boolean() && is_time && data["note"].is_string()
}

/// utils/fabCheckout.ts, FabCheckoutEnd.
fn is_checkout_end(data: &Value) -> bool {
    const KINDS: [&str; 6] = ["ordered", "notFree", "changed", "unfinished", "captcha", "captured"];
    data["kind"].as_str().is_some_and(|kind| KINDS.contains(&kind)) && data["note"].is_string()
}

/// The background puts its report under the offer's address.
fn is_prime_offer(url: &Value) -> bool {
    let url = url.as_str().and_then(|url| Url::parse(url).ok());
    url.as_ref().and_then(https_host).is_some_and(is_prime_page)
}

pub fn may_read(host: &str, key: &str) -> bool {
    let platforms = platforms_on(host);
    let Some(key) = key.strip_prefix("local:").filter(|_| !platforms.is_empty()) else {
        return false;
    };
    match key {
        "counter" => true,
        "epicGames" => platforms.contains(&"Epic Games"),
        // It keeps the mark of a giveaway that is already claimed.
        "gogGames" => host == "www.gog.com",
        "primeGamingGames" | "primeGamingClaimEpic" | "primeGamingClaimGog" | "primeGamingClaimWindows"
        | "primeGamingClaimAmazonGames" | "primeGamingClaimLegacy" => is_prime_page(host),
        "pendingMicrosoftRedeemCode" => host.ends_with(".microsoft.com"),
        "primeGamingLegacyEmail" | "pendingLegacyRedeemSubmissions" => is_legacy_page(host),
        _ => false,
    }
}

pub fn may_write(host: &str, key: &str, value: &Value) -> bool {
    let platforms = platforms_on(host);
    let Some(key) = key.strip_prefix("local:").filter(|_| !platforms.is_empty()) else {
        return false;
    };
    let is_login_key = |key: &str| {
        UPSTREAM.stores.iter().any(|store| store.login_key == key && platforms.contains(&store.platform.as_str()))
    };
    match key {
        // The script counts a claim itself only when the background did not answer.
        "counter" => value.is_u64(),
        "gogGames" => host == "www.gog.com" && are_games_of(value, &platforms),
        "indieGalaWheelLastPrize" => host == "www.indiegala.com" && value.is_object(),
        "primeGamingHasPrime" => is_prime_page(host) && value.is_boolean(),
        "primeGamingGames" => is_prime_page(host) && are_games_of(value, &platforms),
        "pendingMicrosoftRedeemCode" => host.ends_with(".microsoft.com") && (value.is_null() || value.is_object()),
        "pendingLegacyRedeemSubmissions" => is_legacy_page(host) && value.is_array(),
        key => is_login_key(key) && value.is_boolean(),
    }
}

/// Whose codes a claim run's page gets off upstream's list, as that names them: a store its own, Prime Gaming those it hands on.
pub fn codes_for(host: &str) -> &'static [&'static str] {
    match host {
        "www.gog.com" => &["GOG"],
        "account.microsoft.com" => &["Windows"],
        "promo.legacygames.com" => &["Legacy"],
        _ if is_prime_page(host) => &["GOG", "Windows", "Legacy"],
        _ => &[],
    }
}

fn is_prime_page(host: &str) -> bool {
    scripts_on(host).any(|script| script.id == "primegaming")
}

fn is_legacy_page(host: &str) -> bool {
    scripts_on(host).any(|script| script.id == "legacygames")
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPIC: &str = "store.epicgames.com";

    fn message(action: &str, data: Value) -> Value {
        json!({ "target": "background", "action": action, "data": data })
    }

    #[test]
    fn a_page_cannot_start_runs_or_change_settings() {
        let mut hosts = UPSTREAM.hosts.clone();
        hosts.push("evil.example".into());
        for host in &hosts {
            for action in ["claim", "retryEpicClaim", "claimListedGame", "updateFrequency", "updateActive", "recheckLogins", "dismissHealthWarning"] {
                assert!(check_message(host, &message(action, json!({}))).is_err(), "{action} on {host}");
            }
            for key in ["local:epicClaimed", "local:epicCheck", "local:active", "local:listOnly", "local:lastOpened", "lootnap:alarms"] {
                assert!(!may_write(host, key, &json!(true)), "{key} on {host}");
                assert!(!may_read(host, key), "{key} on {host}");
            }
        }
        assert!(check_message("evil.example", &message("closeTab", Value::Null)).is_err());
    }

    #[test]
    fn a_page_speaks_only_for_its_own_store() {
        assert!(check_message(EPIC, &message("epicClaimed", Value::Null)).is_ok());
        assert!(check_message("www.gog.com", &message("epicClaimed", Value::Null)).is_err());
        assert!(check_message(EPIC, &message("claimConfirmed", json!({ "platform": "Epic Games" }))).is_ok());
        assert!(check_message(EPIC, &message("claimConfirmed", json!({ "platform": "Steam" }))).is_err());
        assert!(check_message("www.gog.com", &message("claimConfirmed", json!({ "platform": "Prime Gaming", "store": "GOG" }))).is_ok());
        assert!(may_write(EPIC, "local:epicLoggedIn", &json!(false)));
        assert!(!may_write(EPIC, "local:epicLoggedIn", &json!("yes")));
        assert!(!may_write(EPIC, "local:steamLoggedIn", &json!(true)));
    }

    #[test]
    fn only_a_page_that_redeems_codes_or_hands_them_on_gets_any() {
        const CODES: &str = "local:pendingRedemptions";
        assert_eq!((codes_for("www.gog.com"), codes_for("account.microsoft.com")), (&["GOG"][..], &["Windows"][..]));
        assert_eq!(codes_for("promo.legacygames.com"), ["Legacy"]);
        assert_eq!(codes_for("luna.amazon.com"), ["GOG", "Windows", "Legacy"]);
        for host in [EPIC, "store.steampowered.com", "www.indiegala.com", "www.fab.com", "www.gog.com.evil.example"] {
            assert!(codes_for(host).is_empty(), "{host}");
        }
        for host in &UPSTREAM.hosts {
            assert!(!may_write(host, CODES, &json!([])), "{host} asks the background to change the list");
            assert!(!may_read(host, CODES), "{host} would get all of it");
        }
    }

    #[test]
    fn listed_games_must_be_the_stores_own_and_link_to_a_store() {
        let game = |platform: &str, link: &str| json!({ "freeGames": [{ "title": "A", "platform": platform, "link": link }] });
        let check = |data| check_message("store.steampowered.com", &message("claimFreeGames", data));
        assert!(check(game("Steam", "https://store.steampowered.com/app/1/A/")).is_ok());
        assert!(check(game("Steam", "https://evil.example/app/1")).is_err());
        assert!(check(game("Steam", "javascript:alert(1)")).is_err());
        assert!(check(game("Epic Games", "https://store.epicgames.com/en-US/p/a")).is_err());
        assert!(check(json!({ "freeGames": "all" })).is_err());
    }

    #[test]
    fn unknown_fields_do_not_reach_the_background() {
        let mut forged = message("closeTab", Value::Null);
        forged["sender"] = json!({ "tab": { "id": 1 } });
        assert_eq!(check_message(EPIC, &forged).unwrap(), json!({ "target": "background", "action": "closeTab" }));
    }

    #[test]
    fn a_gate_and_an_offer_are_told_in_upstreams_shape() {
        let is_taken = |host: &str, action: &str, data: Value| check_message(host, &message(action, data)).is_ok();
        let gate = |data: Value| is_taken(EPIC, "epicGateWaiting", data);
        assert!(gate(json!({ "hasBeenVisible": true, "wasShown": false, "since": 1.8e12, "note": "a gate" })));
        assert!(gate(json!({ "hasBeenVisible": true, "wasShown": false, "note": "a gate" })), "the user set the warning aside");
        assert!(!gate(json!({ "hasBeenVisible": 1, "wasShown": false, "note": "" })));
        assert!(!gate(json!({ "hasBeenVisible": true, "wasShown": false, "since": "now", "note": "" })));
        assert!(!gate(Value::Null));
        assert!(is_taken(EPIC, "epicClaimPageLeft", json!({ "note": "Get 0s" })));
        assert!(!is_taken(EPIC, "epicClaimPageLeft", json!({ "note": {} })));
        let luna = "luna.amazon.com";
        for (action, more) in [("primeClaimNotTried", json!({})), ("reportHealth", json!({ "platform": "Prime Gaming" }))] {
            let of = |offer: Value| {
                let mut data = more.clone();
                data["offerUrl"] = offer;
                is_taken(luna, action, data)
            };
            assert!(of(json!("https://luna.amazon.com/claims/a-epic/dp/1?ref=x")), "{action}");
            assert!(of(json!("https://luna.amazon.de/claims/a-epic/dp/1")), "{action}: Amazon moves the tab between its sites");
            for other in [json!("https://evil.example/claims/a-epic/dp/1"), json!("https://www.gog.com/"), json!({})] {
                assert!(!of(other.clone()), "{action}: {other}");
            }
        }
        assert!(is_taken(luna, "reportHealth", json!({ "platform": "Prime Gaming" })), "the list's page names no offer");
        assert!(!is_taken(luna, "primeClaimNotTried", json!({})));
        assert!(!is_taken(EPIC, "primeClaimNotTried", json!({ "offerUrl": "https://luna.amazon.com/claims/a-epic/dp/1" })));
    }

    #[test]
    fn gogs_page_reads_the_giveaway_it_replaces() {
        assert!(may_read("www.gog.com", "local:gogGames"));
        assert!(!may_read(EPIC, "local:gogGames") && !may_read("luna.amazon.com", "local:gogGames"));
    }

    #[test]
    fn an_entrys_address_is_held_to_the_pages() {
        let page = Url::parse("https://store.epicgames.com/en-US/p/a").unwrap();
        assert_eq!(entry_host(&page, "https://store.epicgames.com/en-US/p/b").as_deref(), Some(EPIC));
        assert_eq!(entry_host(&page, "https://store.steampowered.com/app/1"), None);
        let redeem = Url::parse("https://account.microsoft.com/billing/redeem").unwrap();
        let form = "https://www.microsoft.com/store/purchase/buynowui/redeem";
        assert_eq!(entry_host(&redeem, form).as_deref(), Some("www.microsoft.com"));
        assert_eq!(entry_host(&redeem, "https://www.gog.com/redeem"), None);
        assert_eq!(entry_host(&Url::parse("http://store.epicgames.com/").unwrap(), "http://store.epicgames.com/"), None);
    }

    /// The actions a file sends with a literal name, and how many sends name none.
    /// Any other `runtime.sendMessage` shape (a variable argument, a type argument) counts as unnamed.
    /// shortcut: names come only from `runtime.sendMessage({ ... action: "x" ... })`, indiegalaWheel's `sendToBackground("x", ...)`
    /// and primegaming's `tellBackground("x", ...)`; a send through another wrapper shows up only as the wrapper's own unnamed send.
    fn sent_actions(source: &str) -> (Vec<String>, usize) {
        let quoted = |text: &str| {
            let text = text.trim_start();
            let quote = text.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            text[1..].split(quote).next().map(str::to_string)
        };
        let (mut actions, mut unnamed) = (Vec::new(), 0);
        for (at, _) in source.match_indices("runtime.sendMessage") {
            let call = source[at + "runtime.sendMessage".len()..].trim_start();
            let Some(call) = call.strip_prefix('(').map(str::trim_start).filter(|c| c.starts_with('{')) else {
                unnamed += 1;
                continue;
            };
            let call = &call[..call.find("})").unwrap_or(call.len())];
            match call.find("action:").and_then(|at| quoted(&call[at + "action:".len()..])) {
                Some(action) => actions.push(action),
                None => unnamed += 1,
            }
        }
        for wrapper in ["sendToBackground(", "tellBackground(", " send("] {
            for (at, _) in source.match_indices(wrapper) {
                match quoted(&source[at + wrapper.len()..]) {
                    Some(action) => actions.push(action),
                    None if source[..at].ends_with("function") || source[..at].ends_with("function ") => {}
                    None => unnamed += 1,
                }
            }
        }
        (actions, unnamed)
    }

    /// The storage keys a script reads or writes by a literal name or by a constant of upstream's, which the bundle has.
    /// shortcut: a key utils/ uses for a script, one that is computed or in a list, and a read of a key the script may only
    /// write are not found; read those in an update's diff.
    fn stored_keys(source: &str, bundle: &str) -> Vec<String> {
        let quoted = |text: &str| text.split(['"', '\'']).nth(1).map(str::to_string);
        let calls = source.split("etStorageItem").skip(1).filter(|rest| rest.starts_with(['(', '<']));
        calls
            .filter_map(|rest| {
                let argument = rest.split_once('(')?.1.split([',', ')']).next()?;
                match argument.starts_with(['"', '\'']) {
                    true => quoted(argument),
                    false => quoted(bundle.split_once(&format!("var {argument} = "))?.1),
                }
            })
            .collect()
    }

    /// Plan hurdle 5: an upstream update that sends a message the lists above do not know fails here, not in a claim.
    #[test]
    fn every_message_upstreams_pages_send_is_on_a_list() {
        const GENERIC: [&str; 3] = ["closeTab", "reportHealth", "claimConfirmed"];
        let entrypoints = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("upstream/wxt-dev-wxt/entrypoints");
        let read = |path: std::path::PathBuf| std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut unnamed = Vec::new();
        for script in &UPSTREAM.scripts {
            // One the background adds by hand has no `content` in its name.
            let [content, added] = [".content.ts", ".ts"].map(|end| entrypoints.join(format!("{}{end}", script.id)));
            let source = read(if content.exists() { content } else { added });
            let (actions, n) = sent_actions(&source);
            let keys = stored_keys(&source, include_str!("../dist/content.js"));
            if n > 0 {
                unnamed.push(script.id.clone());
            }
            // These names come only from the helper's callers; one that is not found means the helper was renamed.
            for (id, action) in [("indiegalaWheel", "wheelSpun"), ("primegaming", "primeClaimNotTried"), ("fabCheckoutTab", "fabCheckoutEnd")] {
                assert!(script.id != id || actions.iter().any(|sent| sent == action), "{id}'s way to send {action} was not found");
            }
            for host in script.matches.iter().filter_map(|pattern| pattern.split('/').nth(2)) {
                // Refused, it would read as unset.
                for key in keys.iter().map(|key| format!("local:{key}")) {
                    let may_write = [json!(true), json!(1), json!([]), json!({})].iter().any(|value| may_write(host, &key, value));
                    assert!(may_read(host, &key) || may_write, "{} uses {key} on {host}", script.id);
                }
                for action in &actions {
                    assert!(GENERIC.contains(&action.as_str()) || actions_on(host).contains(&action.as_str()), "{} sends {action} on {host}", script.id);
                }
            }
        }
        // shortcut: utils/ is shared by all scripts, so its actions are held to every store's list together, not to the
        // stores whose script imports it; subfolders of utils/ and other imported folders (hooks/) are not read, so
        // check an upstream update's new folders by hand.
        for file in std::fs::read_dir(entrypoints.join("utils")).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|ext| ext != "ts") || path.to_string_lossy().ends_with(".test.ts") {
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let (actions, n) = sent_actions(&read(path));
            if n > 0 {
                unnamed.push(name.clone());
            }
            for action in &actions {
                let known = GENERIC.contains(&action.as_str()) || UPSTREAM.hosts.iter().any(|host| actions_on(host).contains(&action.as_str()));
                assert!(known, "utils/{name} sends {action}");
            }
        }
        // These two name their action in their helper's callers; any other unnamed send needs reading by hand.
        assert_eq!(unnamed, ["indiegalaWheel", "primegaming", "fabCheckoutTab"], "a send whose action is not a literal");
    }

    #[test]
    fn sent_actions_reads_both_call_shapes() {
        let source = r#"await browser.runtime.sendMessage({
                target: 'background',
                action: 'claimFreeGames',
                data: { games: f() },
            });
            browser.runtime.sendMessage({ target: "background", action, data });
            async function sendToBackground(action: string) {}
            await sendToBackground("wheelSpun", null);
            async function tellBackground(action: string) {}
            await tellBackground("primeClaimNotTried", {});
            browser.runtime.sendMessage(request);
            browser.runtime.sendMessage<Reply>({ action: "typed" });"#;
        assert_eq!(sent_actions(source), (vec!["claimFreeGames".into(), "wheelSpun".into(), "primeClaimNotTried".into()], 3));
    }

    #[test]
    fn an_exchange_is_parsed_or_dropped() {
        let reply = r#"{"entries":[{"page":"a","id":1,"url":"https://store.epicgames.com/","kind":"message","message":{}}],"delivered":[4],"listening":true}"#;
        let raw = serde_json::to_string(&("https://store.epicgames.com/", Some(reply))).unwrap();
        let reply = parse_exchange(&raw, MAX_STORE_BYTES).unwrap().reply.unwrap();
        assert_eq!((reply.entries[0].id, reply.delivered), (1, vec![4]));
        assert!(parse_exchange(r#"["https://store.epicgames.com/",null]"#, 100).unwrap().reply.is_none());
        assert!(parse_exchange(&raw, 10).is_none(), "too long");
        assert!(parse_exchange(r#"["https://store.epicgames.com/","{\"entries\":1}"]"#, 100).is_none());
        assert!(parse_exchange("", 100).is_none());
    }

    #[test]
    fn a_page_of_fabs_says_only_what_its_checkout_says() {
        const FAB: &str = "www.fab.com";
        let is_taken = |host: &str, action: &str, data: Value| {
            check_message(host, &json!({ "target": "background", "action": action, "data": data })).is_ok()
        };
        for action in ["fabCheckoutTask", "fabCheckoutStarted", "fabCheckoutCaptcha", "epicOrderPlaced", "showStalledCheckout"] {
            assert!(is_taken(FAB, action, Value::Null), "{action}");
        }
        assert!(is_taken(FAB, "fabCheckoutEnd", json!({ "kind": "ordered", "note": "one licence; Buy 0s; 9s in all" })));
        for data in [Value::Null, json!({ "kind": "paid", "note": "" }), json!({ "kind": "ordered" }), json!({ "kind": "ordered", "note": 1 })] {
            assert!(!is_taken(FAB, "fabCheckoutEnd", data.clone()), "{data}");
        }
        // Upstream's background records Fab's claims itself, so none of these comes from its page.
        for action in ["claimConfirmed", "reportHealth", "closeTab", "epicClaimed", "epicClaimSignedOut", "claim"] {
            assert!(!is_taken(FAB, action, json!({ "platform": "Fab", "title": "A" })), "{action}");
        }
        for host in ["store.epicgames.com", "www.gog.com", "fab.com"] {
            assert!(!is_taken(host, "fabCheckoutTask", Value::Null), "{host}");
        }
        assert!(may_write(FAB, "local:fabLoggedIn", &json!(true)) && !may_write(FAB, "local:epicLoggedIn", &json!(true)));
        assert!(!may_write(FAB, "local:fabClaimed", &json!([])) && !may_read(FAB, "local:fabGames"));
    }
}
