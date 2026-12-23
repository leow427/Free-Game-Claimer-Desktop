//! Prime Gaming's Epic offers need the user's Epic account linked at Amazon. A claim run that finds it is not keeps the
//! offer's page, for the tray and the store window to lead the user there.

use tauri::Url;

use super::listed;
use crate::storage::Storage;
use crate::upstream::{https_host, store_host};

/// The page of an offer that was not claimed for it, without its query.
pub const LINK_PAGE_KEY: &str = "fgcd:epicLinkPage";

/// "Get game" opens a popup on Epic's site when the account is not linked, and none when it is.
pub fn is_epics(popup: &Url) -> bool {
    https_host(popup).is_some_and(|host| host == "epicgames.com" || host.ends_with(".epicgames.com"))
}

/// Where the user can link the account, while that is needed: not once the offer is over or claimed some other way, nor
/// with these offers switched off.
pub fn page(storage: &Storage) -> Option<Url> {
    let page = storage.get(LINK_PAGE_KEY).as_str().filter(|page| store_host(page).is_some())?;
    let page = Url::parse(page).ok()?;
    let is_on = ["local:primeGamingCheck", "local:primeGamingClaimEpic"].iter().all(|toggle| *storage.get(toggle) == true);
    let is_open = listed::find_game(storage, &page).is_some_and(|game| game["claimed"] != true);
    (is_on && is_open).then_some(page)
}

/// Whether the store window, now at `url`, shows that the offer of `page` was claimed: upstream's `isClaimSuccessUrl`.
pub fn is_claimed_at(page: &Url, url: &Url) -> bool {
    url.origin() == page.origin() && url.path().trim_end_matches('/') == format!("{}/details", page.path().trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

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
    fn the_link_is_asked_for_while_its_offer_can_be_claimed() {
        let needed = |changes: &[(&str, Value)]| {
            let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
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
        for other in ["https://evil.example/claims/a-epic/dp/1", "http://luna.amazon.com/claims/a-epic/dp/1", "file:///etc/passwd"] {
            let listed = json!([{ "title": "A", "link": other }]);
            assert_eq!(needed(&[(LINK_PAGE_KEY, json!(other)), ("local:primeGamingGames", listed)]), None, "{other}");
        }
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
