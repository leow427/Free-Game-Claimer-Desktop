//! What upstream's lists of free games in storage say about an address, and its record of when it last tried each.

use serde_json::Value;
use tauri::Url;

use crate::attempts;
use crate::pages::Entry;
use crate::storage::Storage;
use crate::upstream::{UPSTREAM, epic_product_key};

/// Each store's list, by `Store::id`.
const LISTS: [(&str, &str); 6] = [
    ("epic", "local:epicGames"),
    ("fab", "local:fabGames"),
    ("steam", "local:steamGames"),
    ("gog", "local:gogGames"),
    ("indiegala", "local:indieGalaGames"),
    ("prime", "local:primeGamingGames"),
];

/// The store whose free games its page tells in this entry: with upstream's message for them, or by writing the list itself, as GOG's does also
/// when there is no giveaway.
pub fn listed_in(entry: &Entry) -> Option<&'static str> {
    let is_listed = |id: &str, platform: &str| match entry.kind.as_str() {
        "message" => entry.message["action"] == "claimFreeGames" && entry.message["data"]["freeGames"][0]["platform"] == platform,
        "storageSet" => LISTS.contains(&(id, entry.key.as_str())),
        _ => false,
    };
    UPSTREAM.stores.iter().find(|store| is_listed(&store.id, &store.platform)).map(|store| store.platform.as_str())
}

fn games(storage: &Storage) -> impl Iterator<Item = &Value> {
    LISTS.iter().filter_map(|(_, list)| storage.get(list).as_array()).flatten()
}

fn is_same_page(link: &str, url: &Url) -> bool {
    let key = epic_product_key(link);
    if key.is_some() {
        return key == epic_product_key(url.as_str());
    }
    Url::parse(link).is_ok_and(|link| link.host() == url.host() && link.path() == url.path())
}

/// The listed game a claim tab was opened for, by its address without the query. None for a page several games share,
/// as Prime Gaming's do.
pub fn find_game<'a>(storage: &'a Storage, url: &Url) -> Option<&'a Value> {
    let mut games = games(storage).filter(|game| game["link"].as_str().is_some_and(|link| is_same_page(link, url)));
    let game = games.next()?;
    games.all(|other| other["title"] == game["title"]).then_some(game)
}

/// Whether upstream opens this address to claim: it does not say so with the tab. A listed game's own page is opened for
/// nothing else, but a store's front page, which a game without a page of its own links to, also for the list.
pub fn is_claim_page(storage: &Storage, url: &Url) -> bool {
    let is_front_page = url.path() == "/" || url.path().ends_with("/home");
    epic_product_key(url.as_str()).is_some() || !is_front_page && find_game(storage, url).is_some()
}

pub fn end_of(game: &Value) -> Option<u64> {
    game["endDate"].as_str().and_then(attempts::parse_utc).filter(|at| *at > 0)
}

/// Whether upstream has an Epic product on record as claimed or not available here.
pub fn is_noted(storage: &Storage, product: &str) -> bool {
    ["local:epicClaimed", "local:epicUnavailable"]
        .iter()
        .any(|noted| storage.get(noted).as_array().is_some_and(|products| products.iter().any(|noted| noted == product)))
}

/// The store of each listed game that could still be claimed. As upstream's `useCurrentGames`, less those the window marks as claimed,
/// not available here or not free yet. Upstream lists Epic's and Steam's games also when the user has switched them off.
pub fn unclaimed(storage: &Storage, now: u64) -> Vec<&'static str> {
    let is_noted = |game: &Value| {
        let key = game["link"].as_str().and_then(epic_product_key);
        key.is_some_and(|key| is_noted(storage, &key))
    };
    // GOG's list never says that the account has the game.
    let history = storage.get("local:claimHistory").as_array();
    let was_claimed = |game: &Value| {
        history.is_some_and(|claims| claims.iter().any(|claim| ["title", "platform"].iter().all(|key| claim[key] == game[key])))
    };
    let is_open = |game: &&Value| {
        let is_marked = ["claimed", "unavailable", "future"].iter().any(|mark| game[mark] == true);
        !is_marked && !is_noted(game) && !was_claimed(game) && end_of(game).is_none_or(|end| end > now)
    };
    let of_store = |(id, list): &(&str, &str)| {
        let store = UPSTREAM.stores.iter().find(|store| store.id == *id && store.is_switched_on(storage));
        let count = storage.get(list).as_array().map_or(0, |games| games.iter().filter(is_open).count());
        store.map_or(Vec::new(), |store| vec![store.platform.as_str(); count])
    };
    LISTS.iter().flat_map(of_store).collect()
}

/// Epic's link of a product in its list of free games.
fn epic_link(storage: &Storage, product: &str) -> Option<String> {
    let mut links = storage.get("local:epicGames").as_array()?.iter().filter_map(|game| game["link"].as_str());
    links.find(|link| epic_product_key(link).as_deref() == Some(product)).map(String::from)
}

/// The same, or why upstream would not claim it.
pub fn epic_link_to_claim(storage: &Storage, product: &str) -> Result<String, String> {
    if !UPSTREAM.stores.iter().any(|store| store.platform == attempts::EPIC && store.is_switched_on(storage)) {
        return Err(format!("{} is switched off in Lootnap", attempts::EPIC));
    }
    epic_link(storage, product).ok_or_else(|| format!("{product} is not in Epic's list of free games"))
}

/// As upstream's `forgetEpicClaimAttempt`, which it uses itself for a game that was not really tried.
pub fn without_attempts(attempts: &Value, is_untried: impl Fn(&str) -> bool) -> Value {
    let mut attempts = attempts.clone();
    if let Some(attempts) = attempts.as_object_mut() {
        attempts.retain(|link, _| !is_untried(link));
    }
    attempts
}

/// What is left once a run is cut off: without the games noted since `since`, in this run, whose page it never opened.
pub fn without_unopened(attempts: &Value, since: u64, opened: &[Url]) -> Value {
    let is_from_this_run = |link: &str| attempts[link].as_str().and_then(attempts::parse_utc).is_some_and(|at| at >= since);
    without_attempts(attempts, |link| is_from_this_run(link) && !opened.iter().any(|url| is_same_page(link, url)))
}

/// `key`: Epic's product. Its page is opened by another link than the one noted: upstream adds `?lang=en-US`.
pub fn without_epic_attempt(attempts: &Value, key: &str) -> Value {
    without_attempts(attempts, |link| epic_product_key(link).as_deref() == Some(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_claim_is_named_after_the_one_game_on_its_page() {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-claim-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        let game = |title: &str, link: &str| json!({ "title": title, "link": link });
        storage.set("local:epicGames", json!([game("A", "https://store.epicgames.com/p/a")])).unwrap();
        let home = "https://gaming.amazon.com/home";
        let prime = json!([game("B", home), game("C", home), game("D", "https://luna.amazon.com/claims/d/dp/1?x=1")]);
        storage.set("local:primeGamingGames", prime).unwrap();
        let title = |address: &str| {
            find_game(&storage, &Url::parse(address).unwrap()).map(|game| game["title"].as_str().unwrap().to_string())
        };
        assert_eq!(title("https://store.epicgames.com/en-US/p/a").as_deref(), Some("A"));
        assert_eq!(title("https://luna.amazon.com/claims/d/dp/1").as_deref(), Some("D"));
        assert_eq!(title(home), None);
        assert_eq!(title("https://store.steampowered.com/app/1"), None);
    }

    #[test]
    fn a_page_tells_a_stores_games_by_message_or_as_a_list() {
        let entry = |kind: &str, key: &str, message: Value| -> Entry {
            serde_json::from_value(json!({ "page": "p", "id": 1, "url": "https://a.example/", "kind": kind, "key": key, "message": message })).unwrap()
        };
        let told = |action: &str| json!({ "action": action, "data": { "freeGames": [{ "platform": "IndieGala" }] } });
        assert_eq!(listed_in(&entry("message", "", told("claimFreeGames"))), Some("IndieGala"));
        assert_eq!(listed_in(&entry("message", "", told("closeTab"))), None);
        assert_eq!(listed_in(&entry("storageSet", "local:gogGames", Value::Null)), Some("GOG"));
        assert_eq!(listed_in(&entry("storageGet", "local:gogGames", Value::Null)), None);
        assert_eq!(listed_in(&entry("storageSet", "local:gogLoggedIn", Value::Null)), None, "who is signed in says nothing of the games");
    }

    #[test]
    fn a_run_that_is_cut_off_has_not_tried_the_games_it_never_opened() {
        let link = |slug: &str| format!("https://freebies.indiegala.com/{slug}");
        let (yesterday, now) = ("2026-12-26T10:00:00.000Z", "2026-12-27T10:00:05.000Z");
        let attempts = json!({ link("before"): yesterday, link("opened"): now, link("waiting"): now, link("not-asked-for"): now });
        let since = attempts::parse_utc("2026-12-27T10:00:00.000Z").unwrap();
        let opened = [Url::parse(&link("opened")).unwrap()];
        assert_eq!(without_unopened(&attempts, since, &opened), json!({ link("before"): yesterday, link("opened"): now }));
        assert_eq!(without_unopened(&Value::Null, since, &opened), Value::Null, "nothing was ever noted");
    }

    #[test]
    fn a_listed_games_own_page_is_opened_to_claim() {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-claim-page-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        let game = |link: &str| json!([{ "title": "A", "link": link }]);
        storage.set("local:steamGames", game("https://store.steampowered.com/app/1/A/?snr=1")).unwrap();
        storage.set("local:gogGames", game("https://www.gog.com/")).unwrap();
        storage.set("local:primeGamingGames", game("https://luna.amazon.com/claims/home")).unwrap();
        let is_claim = |address: &str| is_claim_page(&storage, &Url::parse(address).unwrap());
        assert!(is_claim("https://store.steampowered.com/app/1/A/?snr=1"));
        assert!(is_claim("https://store.epicgames.com/en-US/p/a?lang=en-US"));
        for other in [
            "https://store.steampowered.com/search/?maxprice=free",
            "https://store.steampowered.com/account/registerkey?key=A",
            "https://www.gog.com/",
            "https://luna.amazon.com/claims/home",
        ] {
            assert!(!is_claim(other), "{other}");
        }
    }

    #[test]
    fn a_game_held_for_the_next_run_was_not_tried() {
        let attempts = json!({
            "https://store.epicgames.com/en-US/p/a": "2026-12-22T00:00:00.000Z",
            "https://store.epicgames.com/en-US/p/b": "2026-12-22T00:01:00.000Z",
        });
        let left = json!({ "https://store.epicgames.com/en-US/p/a": "2026-12-22T00:00:00.000Z" });
        assert_eq!(without_epic_attempt(&attempts, "p/b"), left);
        assert_eq!(without_attempts(&attempts, |_| true), json!({}));
        assert_eq!(without_epic_attempt(&Value::Null, "p/b"), Value::Null);
    }

    #[test]
    fn only_games_that_can_still_be_claimed_count_as_found() {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-unclaimed-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        let now = attempts::parse_utc("2026-12-24T00:00:00.000Z").unwrap();
        assert_eq!(unclaimed(&storage, now).len(), 0, "no list yet");
        let epic = |slug: &str, end: &str| json!({ "title": slug, "link": format!("https://store.epicgames.com/en-US/p/{slug}"), "endDate": end });
        let later = "2026-12-31T16:00:00.000Z";
        let mut soon = epic("soon", later);
        soon["future"] = json!(true);
        let games = json!([epic("a", later), epic("b", later), epic("c", later), epic("over", "2026-12-23T16:00:00.000Z"), soon]);
        storage.set("local:epicGames", games).unwrap();
        storage.set("local:epicClaimed", json!(["p/b"])).unwrap();
        storage.set("local:epicUnavailable", json!(["p/c"])).unwrap();
        assert_eq!(unclaimed(&storage, now).len(), 1);
        let steam = json!([{ "title": "S", "link": "https://store.steampowered.com/app/1" }, { "title": "T", "claimed": true }]);
        storage.set("local:steamGames", steam).unwrap();
        assert_eq!(unclaimed(&storage, now).len(), 2, "one with no end, and not the one the account has");
        let gog = json!([{ "title": "G", "platform": "GOG", "link": "https://www.gog.com/en/game/g" }]);
        storage.set("local:gogGames", gog).unwrap();
        storage.set("local:gogCheck", json!(true)).unwrap();
        storage.set("local:claimHistory", json!([{ "title": "G", "platform": "Steam" }])).unwrap();
        assert_eq!(unclaimed(&storage, now).len(), 3);
        storage.set("local:claimHistory", json!([{ "title": "G", "platform": "GOG" }])).unwrap();
        assert_eq!(unclaimed(&storage, now).len(), 2, "claimed before, which its list does not say");
    }

    #[test]
    fn games_of_a_store_that_is_switched_off_do_not_count_as_found() {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-switched-off-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        // Upstream lists Epic's and Steam's games also when the user has switched them off.
        storage.set("local:epicGames", json!([{ "title": "E", "link": "https://store.epicgames.com/en-US/p/e" }])).unwrap();
        storage.set("local:steamGames", json!([{ "title": "S", "link": "https://store.steampowered.com/app/1" }])).unwrap();
        assert_eq!(unclaimed(&storage, 0).len(), 2);
        storage.set("local:epicCheck", json!(false)).unwrap();
        assert_eq!(unclaimed(&storage, 0), ["Steam"]);
        storage.set("local:steamCheck", json!(false)).unwrap();
        assert_eq!(unclaimed(&storage, 0).len(), 0);
    }

    #[test]
    fn a_product_is_claimed_by_its_link_in_epics_list() {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-listed-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        assert_eq!(epic_link(&storage, "p/a"), None, "no list yet");
        let link = "https://store.epicgames.com/en-US/p/a";
        let other = "https://store.epicgames.com/en-US/p/b";
        storage.set("local:epicGames", json!([{ "title": "B", "link": other }, { "title": "A", "link": link }])).unwrap();
        assert_eq!(epic_link(&storage, "p/a").as_deref(), Some(link));
        assert_eq!(epic_link(&storage, "p/c"), None);
    }

    /// F1.4
    #[test]
    fn a_product_that_cannot_be_claimed_says_why() {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-product-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        assert_eq!(epic_link_to_claim(&storage, "p/a"), Err("p/a is not in Epic's list of free games".into()));
        let link = "https://store.epicgames.com/p/a";
        storage.set("local:epicGames", json!([{ "title": "A", "link": link }])).unwrap();
        assert_eq!(epic_link_to_claim(&storage, "p/a"), Ok(link.into()));
        storage.set("local:epicCheck", json!(false)).unwrap();
        assert_eq!(epic_link_to_claim(&storage, "p/a"), Err("Epic Games is switched off in Lootnap".into()));
    }

    #[test]
    fn upstream_is_done_with_a_game_it_claimed_or_cannot_get() {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-noted-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        storage.set("local:epicClaimed", json!(["p/a"])).unwrap();
        storage.set("local:epicUnavailable", json!(["p/b"])).unwrap();
        assert!(is_noted(&storage, "p/a") && is_noted(&storage, "p/b") && !is_noted(&storage, "p/c"));
    }
}
