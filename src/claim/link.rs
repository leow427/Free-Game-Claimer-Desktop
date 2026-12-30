//! Prime Gaming's Epic offers need the user's Epic account linked at Amazon. A claim run that finds it is not keeps the
//! offer's page, for the tray and the store window to lead the user there.

use serde_json::{Value, json};
use tauri::Url;

use super::listed;
use crate::attempts::parse_utc;
use crate::storage::Storage;
use crate::upstream::{https_host, prime, store_host};

/// The page of an offer that was not claimed for it, without its query.
pub const LINK_PAGE_KEY: &str = "lootnap:epicLinkPage";

/// When upstream last tried each of Prime Gaming's offers, by its link.
pub const ATTEMPTS_KEY: &str = "local:primeGamingClaimAttempts";

/// Upstream's words for the missing link.
pub const LINK_DETAIL_KEY: &str = "healthPrimeLinkAccount";

/// What `LINK_PAGE_KEY` is to hold after a run that began at `since` and in which upstream itself found the link missing: a
/// scheduled one reads it from Amazon's list and opens no such offer, so no page says so.
pub fn warned_of(storage: &Storage, since: u64) -> Option<Value> {
    let store = prime();
    let error = &storage.get(&format!("local:{}", store.claim_health_key))["lastError"];
    let is_new = error["detailKey"] == LINK_DETAIL_KEY && error["at"].as_str().and_then(parse_utc).is_some_and(|at| at >= since);
    if !is_new || !storage.get(LINK_PAGE_KEY).is_null() {
        return None;
    }
    let path = format!("/claims/{}", error["game"].as_str()?);
    let offers = storage.get("local:primeGamingGames").as_array()?.iter().filter_map(|game| game["link"].as_str());
    let mut offers = offers.filter(|link| is_for_epic(link) && store_host(link).is_some()).filter_map(|link| Url::parse(link).ok());
    let mut page = offers.find(|page| page.path().trim_end_matches('/') == path)?;
    page.set_query(None);
    Some(json!(page.as_str()))
}

/// "Get game" opens a popup on Epic's site when the account is not linked, and none when it is.
pub fn is_epics(popup: &Url) -> bool {
    https_host(popup).is_some_and(|host| host == "epicgames.com" || host.ends_with(".epicgames.com"))
}

/// Whether an offer, by its address, goes to the user's Epic account: upstream's `detectExternalPlatform`.
pub fn is_for_epic(offer: &str) -> bool {
    offer.contains("-epic/dp/")
}

/// What is left of `ATTEMPTS_KEY` once an offer for Epic was claimed while the link was still asked for: the account is
/// linked now, so the other offers for Epic need not wait out the day upstream gives each. None when nobody asked.
pub fn attempts_once_linked(storage: &Storage) -> Option<Value> {
    let is_asked_for = !storage.get(LINK_PAGE_KEY).is_null();
    is_asked_for.then(|| listed::without_attempts(storage.get(ATTEMPTS_KEY), is_for_epic))
}

/// Where the user can link the account, while that is needed: the offer that asked for it or, once that is over or claimed
/// some other way, another one for Epic. Nowhere with these offers switched off.
pub fn page(storage: &Storage) -> Option<Url> {
    let asked_at = storage.get(LINK_PAGE_KEY).as_str()?;
    if !["local:primeGamingCheck", "local:primeGamingClaimEpic"].iter().all(|toggle| *storage.get(toggle) == true) {
        return None;
    }
    let offers = storage.get("local:primeGamingGames").as_array().into_iter().flatten().filter_map(|game| game["link"].as_str());
    let pages = std::iter::once(asked_at).chain(offers.filter(|offer| is_for_epic(offer)));
    pages
        .filter(|page| store_host(page).is_some())
        .filter_map(|page| Url::parse(page).ok())
        .find(|page| listed::find_game(storage, page).is_some_and(|game| game["claimed"] != true))
}

/// Where the main window's warning about a missing link leads: upstream's `primeOfferUrl` in its HealthStatus. An account at any store
/// may be the missing one.
pub fn warned_page(storage: &Storage) -> Option<Url> {
    let health = storage.get(&format!("local:{}", prime().claim_health_key));
    let offer = health["lastError"]["game"].as_str().filter(|_| health["lastError"]["detailKey"] == LINK_DETAIL_KEY)?;
    let page = format!("https://luna.amazon.com/claims/{offer}");
    store_host(&page)?;
    Url::parse(&page).ok()
}

/// Whether the store window, now at `url`, shows that the offer of `page` was claimed: upstream's `isClaimSuccessUrl`.
pub fn is_claimed_at(page: &Url, url: &Url) -> bool {
    url.origin() == page.origin() && url.path().trim_end_matches('/') == format!("{}/details", page.path().trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::UPSTREAM;

    const PAGE: &str = "https://luna.amazon.com/claims/a-epic/dp/1";

    fn url(address: &str) -> Url {
        Url::parse(address).unwrap()
    }

    #[test]
    fn only_epics_own_site_asks_for_the_link() {
        for address in ["https://www.epicgames.com/id/authorize?client_id=1", "https://epicgames.com/"] {
            assert!(is_epics(&url(address)), "{address}");
        }
        for address in ["about:blank", "http://www.epicgames.com/", "https://epicgames.com.evil.example/", "https://notepicgames.com/", "https://www.amazon.com/"] {
            assert!(!is_epics(&url(address)), "{address}");
        }
    }

    #[test]
    fn the_windows_warning_leads_to_the_offer_whose_account_is_missing() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        assert_eq!(warned_page(&storage), None);
        let mut warned = |detail: &str| {
            let error = json!({ "problem": "action", "detail": "GOG", "detailKey": detail, "at": "2026-12-30T10:00:00.000Z", "game": "a-gog/dp/1" });
            storage.set("local:primeGamingClaimHealth", json!({ "lastOkAt": null, "lastError": error })).unwrap();
            warned_page(&storage).map(String::from)
        };
        assert_eq!(warned(LINK_DETAIL_KEY).as_deref(), Some("https://luna.amazon.com/claims/a-gog/dp/1"));
        assert_eq!(warned("healthFabTerms"), None);
        let source = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/primeGamingApi.ts");
        assert!(source.contains("return offerKey ? `${LUNA_CLAIM_BASE}/${offerKey}`") && source.contains("LUNA_CLAIM_BASE = \"https://luna.amazon.com/claims\""));
    }

    #[test]
    fn the_link_is_asked_for_while_its_offer_can_be_claimed() {
        let needed = |changes: &[(&str, Value)]| {
            let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
            storage.keep_nothing();
            let needed = [
                (LINK_PAGE_KEY, json!(PAGE)),
                ("local:primeGamingCheck", json!(true)),
                ("local:primeGamingClaimEpic", json!(true)),
                ("local:primeGamingGames", json!([{ "title": "A", "link": PAGE, "claimed": false }])),
            ];
            for (key, value) in needed.iter().chain(changes) {
                storage.set(key, value.clone()).unwrap();
            }
            page(&storage).map(String::from)
        };
        assert_eq!(needed(&[]).as_deref(), Some(PAGE));
        assert_eq!(needed(&[(LINK_PAGE_KEY, Value::Null)]), None);
        assert_eq!(needed(&[("local:primeGamingClaimEpic", json!(false))]), None);
        assert_eq!(needed(&[("local:primeGamingCheck", json!(false))]), None);
        assert_eq!(needed(&[("local:primeGamingGames", json!([]))]), None, "the offer is over");
        assert_eq!(needed(&[("local:primeGamingGames", json!([{ "title": "A", "link": PAGE, "claimed": true }]))]), None);
        // F14.1
        let another = "https://luna.amazon.com/claims/b-epic/dp/2";
        let listed = |claimed: bool| json!([{ "title": "C", "link": "https://luna.amazon.com/claims/c-aga/dp/3" }, { "title": "B", "link": another, "claimed": claimed }]);
        assert_eq!(needed(&[("local:primeGamingGames", listed(false))]).as_deref(), Some(another), "the account is still not linked");
        assert_eq!(needed(&[("local:primeGamingGames", listed(true))]), None);
        for other in ["https://evil.example/claims/a-epic/dp/1", "http://luna.amazon.com/claims/a-epic/dp/1", "file:///etc/passwd"] {
            let listed = json!([{ "title": "A", "link": other }]);
            assert_eq!(needed(&[(LINK_PAGE_KEY, json!(other)), ("local:primeGamingGames", listed)]), None, "{other}");
        }
    }

    #[test]
    fn a_scheduled_run_that_opens_no_unlinked_offer_still_asks_for_the_link() {
        let since = parse_utc("2026-12-27T10:00:00.000Z").unwrap();
        let warned = |changes: &[(&str, Value)]| {
            let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
            storage.keep_nothing();
            let error = json!({ "problem": "action", "detailKey": LINK_DETAIL_KEY, "at": "2026-12-27T10:00:05.000Z", "game": "a-epic/dp/1" });
            let stored = [
                ("local:primeGamingClaimHealth", json!({ "lastOkAt": null, "lastError": error })),
                ("local:primeGamingGames", json!([{ "title": "A", "link": format!("{PAGE}?ref=x") }])),
            ];
            for (key, value) in stored.iter().chain(changes) {
                storage.set(key, value.clone()).unwrap();
            }
            warned_of(&storage, since)
        };
        assert_eq!(warned(&[]), Some(json!(PAGE)));
        assert_eq!(warned(&[(LINK_PAGE_KEY, json!(PAGE))]), None, "asked for already");
        assert_eq!(warned(&[("local:primeGamingGames", json!([]))]), None);
        let earlier = json!({ "lastError": { "detailKey": LINK_DETAIL_KEY, "at": "2026-12-26T10:00:00.000Z", "game": "a-epic/dp/1" } });
        assert_eq!(warned(&[("local:primeGamingClaimHealth", earlier)]), None, "an earlier run's, and the account may be linked by now");
        let other = json!({ "lastError": { "detailKey": "healthEpicGate", "at": "2026-12-27T10:00:05.000Z", "game": "a-epic/dp/1" } });
        assert_eq!(warned(&[("local:primeGamingClaimHealth", other)]), None);
        assert!(UPSTREAM.health_detail_keys.iter().any(|key| key == LINK_DETAIL_KEY));
        let keys = UPSTREAM.stores.iter().filter(|store| store.id == "prime").map(|store| store.claim_health_key.as_str());
        assert_eq!(keys.collect::<Vec<_>>(), ["primeGamingClaimHealth"]);
    }

    #[test]
    fn offers_for_epic_are_tried_again_once_the_account_is_linked() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        let [epic, amazon] = ["https://luna.amazon.com/claims/b-epic/dp/2", "https://luna.amazon.com/claims/c-aga/dp/3"];
        let at = "2026-12-23T00:00:00.000Z";
        storage.set(ATTEMPTS_KEY, json!({ PAGE: at, epic: at, amazon: at })).unwrap();
        assert_eq!(attempts_once_linked(&storage), None, "an ordinary claim, linked all along");
        storage.set(LINK_PAGE_KEY, json!(PAGE)).unwrap();
        assert_eq!(attempts_once_linked(&storage), Some(json!({ amazon: at })));
    }

    #[test]
    fn a_claim_by_hand_is_seen_by_the_page_it_ends_on() {
        assert!(is_claimed_at(&url(PAGE), &url(&format!("{PAGE}/details?x=1"))));
        for other in [PAGE, "https://luna.amazon.com/claims/b-epic/dp/2/details", "https://evil.example/claims/a-epic/dp/1/details"] {
            assert!(!is_claimed_at(&url(PAGE), &url(other)), "{other}");
        }
    }

    #[test]
    fn upstream_still_names_epics_offers_and_the_claimed_page_so() {
        let source = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/primeGamingGiveaway.ts");
        for code in [r#"["Epic", "-epic"]"#, "`${startPath}/details`"] {
            assert!(source.contains(code), "{code}");
        }
    }
}
