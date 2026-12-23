//! What upstream's lists of free games in storage say about an address, and its record of when it last tried each.

use serde_json::Value;
use tauri::Url;

use crate::attempts;
use crate::storage::Storage;
use crate::upstream::epic_product_key;

/// The listed game a claim tab was opened for, by its address without the query. None for a page several games share,
/// as Prime Gaming's do.
pub fn find_game<'a>(storage: &'a Storage, url: &Url) -> Option<&'a Value> {
    let same_page = |link: &str| {
        let key = epic_product_key(link);
        if key.is_some() {
            return key == epic_product_key(url.as_str());
        }
        Url::parse(link).is_ok_and(|link| link.host() == url.host() && link.path() == url.path())
    };
    let mut games = ["local:epicGames", "local:steamGames", "local:gogGames", "local:indieGalaGames", "local:primeGamingGames"]
        .into_iter()
        .filter_map(|key| storage.get(key).as_array())
        .flatten()
        .filter(|game| game["link"].as_str().is_some_and(same_page));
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

/// Epic's link of a product in its list of free games.
pub fn epic_link(storage: &Storage, product: &str) -> Option<String> {
    let mut links = storage.get("local:epicGames").as_array()?.iter().filter_map(|game| game["link"].as_str());
    links.find(|link| epic_product_key(link).as_deref() == Some(product)).map(String::from)
}

/// As upstream's `forgetEpicClaimAttempt`, which it uses itself for a game that was not really tried.
pub fn without_attempts(attempts: &Value, is_untried: impl Fn(&str) -> bool) -> Value {
    let mut attempts = attempts.clone();
    if let Some(attempts) = attempts.as_object_mut() {
        attempts.retain(|link, _| !is_untried(link));
    }
    attempts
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
        let mut storage = Storage::open(std::env::temp_dir().join("fgcd-claim-test-missing/storage.json")).unwrap();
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
    fn a_listed_games_own_page_is_opened_to_claim() {
        let mut storage = Storage::open(std::env::temp_dir().join("fgcd-claim-page-test-missing/storage.json")).unwrap();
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
    fn a_product_is_claimed_by_its_link_in_epics_list() {
        let mut storage = Storage::open(std::env::temp_dir().join("fgcd-listed-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        assert_eq!(epic_link(&storage, "p/a"), None, "no list yet");
        let link = "https://store.epicgames.com/en-US/p/a";
        let other = "https://store.epicgames.com/en-US/p/b";
        storage.set("local:epicGames", json!([{ "title": "B", "link": other }, { "title": "A", "link": link }])).unwrap();
        assert_eq!(epic_link(&storage, "p/a").as_deref(), Some(link));
        assert_eq!(epic_link(&storage, "p/c"), None);
    }
}
