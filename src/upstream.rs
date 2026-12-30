//! Upstream's values, read from its modules by `npm run bundle` (scripts/bundle.mjs), and what addresses they allow.

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Value, json};
use tauri::Url;

use crate::storage::Storage;

#[derive(Debug, Deserialize)]
pub struct Upstream {
    pub version: String,
    pub claim_frequency: String,
    pub health_problems: Vec<String>,
    pub health_detail_keys: Vec<String>,
    pub stores: Vec<Store>,
    pub scripts: Vec<Script>,
    /// Hosts the extension has access to.
    pub hosts: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Store {
    pub id: String,
    /// enums/platforms.ts, the name upstream's messages and records use.
    pub platform: String,
    pub login_url: String,
    /// Where "Open store" leads, if not to the sign-in page.
    pub page_url: Option<String>,
    pub login_key: String,
    /// Upstream's record of how its lookups of the store's games went.
    pub check_health_key: String,
    /// The same of its claims.
    pub claim_health_key: String,
    pub toggles: Vec<String>,
    pub toggles_with_gog: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Script {
    pub id: String,
    pub platform: String,
    pub matches: Vec<String>,
    pub all_frames: bool,
    /// Runs only once upstream's background has registered it or added it to a page.
    pub is_runtime: bool,
}

/// Upstream's step for a dry run that found the free order and left it.
pub const DRY_RUN_STOP: &str = "captured, not ordered";

pub static UPSTREAM: LazyLock<Upstream> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../dist/upstream.json")).expect("npm run bundle wrote valid values")
});

impl Store {
    /// All its scripts, as page/handle.ts takes them.
    pub fn registrations(&self) -> Vec<Value> {
        UPSTREAM.scripts.iter().filter(|script| script.platform == self.platform).map(Script::registration).collect()
    }

    /// utils/platformToggles.ts, resolvePlatformToggles: unset, Epic and Steam are on and the others off.
    pub fn is_switched_on(&self, storage: &Storage) -> bool {
        let toggle = storage.get(&format!("local:{}", self.toggles[0]));
        match self.id.as_str() {
            "epic" | "steam" => *toggle != false,
            // Its switch sits under Epic's.
            "fab" => *toggle == true && *storage.get("local:epicCheck") != false,
            _ => *toggle == true,
        }
    }
}

impl Script {
    pub fn runs_on(&self, host: &str) -> bool {
        self.matches.iter().any(|pattern| pattern.split('/').nth(2) == Some(host))
    }

    /// What page/handle.ts takes as a Registration.
    pub fn registration(&self) -> Value {
        json!({ "id": self.id, "matches": self.matches, "allFrames": self.all_frames })
    }
}

pub fn prime() -> &'static Store {
    UPSTREAM.stores.iter().find(|store| store.id == "prime").expect("Prime Gaming is a store")
}

/// The host of a plain https address on the default port; none for anything else.
pub fn https_host(url: &Url) -> Option<&str> {
    let is_plain = url.scheme() == "https" && url.port().is_none() && url.username().is_empty() && url.password().is_none();
    url.host_str().filter(|_| is_plain)
}

pub fn store_host(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    https_host(&url).filter(|host| UPSTREAM.hosts.iter().any(|known| known == host)).map(String::from)
}

pub fn scripts_on(host: &str) -> impl Iterator<Item = &'static Script> {
    UPSTREAM.scripts.iter().filter(move |script| script.runs_on(host))
}

/// "p/<slug>" or "bundle/<slug>" for a `https://store.epicgames.com/[<locale>/](p|bundle)/<slug>` address; its
/// query is dropped. Upstream's `epicProductKey`, held to Epic's store host and to slugs of letters, digits and
/// hyphens.
pub fn epic_product_key(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    if https_host(&url) != Some("store.epicgames.com") {
        return None;
    }
    let segments: Vec<&str> = url.path_segments()?.collect();
    let rest = match segments.as_slice() {
        [locale, rest @ ..] if is_locale(locale) => rest,
        all => all,
    };
    match rest {
        [kind @ ("p" | "bundle"), slug] | [kind @ ("p" | "bundle"), slug, ""] if is_slug(slug) => Some(format!("{kind}/{slug}")),
        _ => None,
    }
}

/// The page of the game with that key.
pub fn epic_page(key: &str) -> String {
    format!("https://store.epicgames.com/en-US/{key}")
}

/// utils/epicOrderTotal.ts, CHECKOUT_PATH's locale: "en", "en-US", "zh-Hans".
fn is_locale(segment: &str) -> bool {
    let (language, region) = segment.split_once('-').unwrap_or((segment, "ab"));
    language.len() == 2
        && language.bytes().all(|b| b.is_ascii_lowercase())
        && (2..=4).contains(&region.len())
        && region.bytes().all(|b| b.is_ascii_alphabetic())
}

fn is_slug(slug: &str) -> bool {
    !slug.is_empty() && slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    const BACKGROUND_BUNDLE: &str = include_str!("../dist/background.js");

    fn fab() -> &'static Store {
        UPSTREAM.stores.iter().find(|store| store.platform == "Fab").expect("Fab is one of Lootnap's stores")
    }

    #[test]
    fn fab_is_a_store_of_lootnaps() {
        assert_eq!(store_host("https://www.fab.com/limited-time-free").as_deref(), Some("www.fab.com"));
        assert_eq!((fab().login_url.as_str(), fab().login_key.as_str()), ("https://www.fab.com/login", "fabLoggedIn"));
        for other in ["http://www.fab.com/", "https://www.fab.com.example.com/", "https://evil-fab.com/"] {
            assert_eq!(store_host(other), None, "{other}");
        }
    }

    #[test]
    fn only_its_own_switch_turns_fab_on_and_epics_turns_it_off_too() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        assert!(!fab().is_switched_on(&storage), "off until the user wants it");
        storage.set("local:epicCheck", true.into()).unwrap();
        assert!(!fab().is_switched_on(&storage));
        storage.set("local:fabCheck", true.into()).unwrap();
        assert!(fab().is_switched_on(&storage));
        storage.set("local:epicCheck", false.into()).unwrap();
        assert!(!fab().is_switched_on(&storage), "it is a part of Epic, which is off");
    }

    #[test]
    fn no_other_stores_sign_in_turns_fab_on() {
        for store in UPSTREAM.stores.iter().filter(|store| store.platform != "Fab") {
            assert!(store.toggles.iter().chain(&store.toggles_with_gog).all(|toggle| toggle != "fabCheck"), "{}", store.id);
        }
    }

    /// Fab's script adds to the library and accepts Fab's terms. It belongs into the tab upstream's background opened for it.
    #[test]
    fn a_page_of_fabs_that_the_user_looks_at_gets_no_script_by_itself() {
        assert_eq!(scripts_on("www.fab.com").filter(|script| !script.is_runtime).count(), 0);
    }

    #[test]
    fn product_pages_on_epics_store_are_accepted() {
        for address in [
            "https://store.epicgames.com/en-US/p/some-game",
            "https://store.epicgames.com/p/some-game?lang=en-US",
            "https://store.epicgames.com/zh-Hans/p/some-game/",
        ] {
            assert_eq!(epic_product_key(address).as_deref(), Some("p/some-game"), "{address}");
        }
        assert_eq!(epic_product_key("https://store.epicgames.com/en-US/bundle/b-1").as_deref(), Some("bundle/b-1"));
    }

    #[test]
    fn anything_else_is_no_product_page() {
        for address in [
            "http://store.epicgames.com/en-US/p/some-game",
            "https://store.epicgames.com.evil.example/en-US/p/some-game",
            "https://user@store.epicgames.com/en-US/p/some-game",
            "https://store.epicgames.com:8443/en-US/p/some-game",
            "https://store.epicgames.com/en-US/free-games",
            "https://store.epicgames.com/en-US/p/some%22game",
            "https://store.epicgames.com/en-US/p/",
            "not a url",
        ] {
            assert_eq!(epic_product_key(address), None, "{address}");
        }
    }

    #[test]
    fn store_hosts_are_upstreams_own_list() {
        assert_eq!(store_host("https://luna.amazon.de/claims/home").as_deref(), Some("luna.amazon.de"));
        for address in ["https://svitspindler.com/", "http://www.gog.com/", "https://www.gog.com.evil.example/", "lootnap://localhost/"] {
            assert_eq!(store_host(address), None, "{address}");
        }
    }

    #[test]
    fn every_store_has_a_script_and_a_sign_in_page() {
        let ids: Vec<&str> = UPSTREAM.stores.iter().map(|store| store.id.as_str()).collect();
        assert_eq!(ids, ["epic", "fab", "steam", "gog", "indiegala", "prime"]);
        for store in &UPSTREAM.stores {
            assert!(UPSTREAM.scripts.iter().any(|script| script.platform == store.platform));
            assert!(https_host(&Url::parse(&store.login_url).unwrap()).is_some());
        }
        assert!(scripts_on("www.microsoft.com").all(|script| script.id == "microsoft" && script.all_frames));
        let prime = UPSTREAM.stores.last().unwrap();
        assert!(prime.toggles_with_gog.len() > prime.toggles.len());
    }

    #[test]
    fn fab_is_a_store_under_epic_that_only_its_own_switch_turns_on() {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        let fab = UPSTREAM.stores.iter().find(|store| store.id == "fab").unwrap();
        assert!(!fab.is_switched_on(&storage), "until the user turns it on");
        storage.set("local:fabCheck", json!(true)).unwrap();
        assert!(fab.is_switched_on(&storage));
        storage.set("local:epicCheck", json!(false)).unwrap();
        assert!(!fab.is_switched_on(&storage));
        for store in UPSTREAM.stores.iter().filter(|store| store.id != "fab") {
            assert!(store.toggles.iter().chain(&store.toggles_with_gog).all(|toggle| toggle != "fabCheck"), "{}", store.id);
        }
        assert_eq!((fab.platform.as_str(), fab.login_key.as_str(), fab.login_url.as_str()), ("Fab", "fabLoggedIn", "https://www.fab.com/login"));
        assert_eq!(fab.page_url.as_deref(), Some("https://www.fab.com/limited-time-free"));
        // Upstream's background adds it by hand, so no page runs it by itself.
        assert!(scripts_on("www.fab.com").all(|script| script.id == "fabCheckoutTab" && script.is_runtime));
    }

    fn files_in(directory: &Path) -> Vec<PathBuf> {
        let paths = std::fs::read_dir(directory).unwrap().map(|entry| entry.unwrap().path());
        paths.flat_map(|path| if path.is_dir() { files_in(&path) } else { vec![path] }).collect()
    }

    /// Names the bundle does not check: upstream's code runs on without them, and only claims stop or go unseen.
    #[test]
    fn upstream_still_uses_the_names_lootnap_relies_on() {
        let mut keys: Vec<String> = Vec::new();
        for file in files_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
            let source = std::fs::read_to_string(file).unwrap();
            let code = source.split("\nmod tests").next().unwrap();
            keys.extend(code.split("\"local:").skip(1).filter_map(|rest| rest.split('"').next()).map(String::from));
        }
        keys.retain(|key| !key.is_empty() && !key.contains('{'));
        assert!(keys.iter().any(|key| key == "epicClaimAttempts"), "the search for keys works");
        keys.extend(UPSTREAM.stores.iter().map(|store| store.toggles[0].clone()));
        for key in keys {
            // The wheel's page writes its prize, and the background never reads it.
            let bundle = if key == "indieGalaWheelLastPrize" { include_str!("../dist/content.js") } else { BACKGROUND_BUNDLE };
            assert!(bundle.contains(&format!("\"{key}\"")), "storage key {key}");
        }
        for code in [
            // The messages Lootnap sends upstream's background, and the one it takes a claim's start from.
            r#"request.action === "claim")"#,
            r#"request.action === "retryEpicClaim")"#,
            r#"request.action === "claimListedGame")"#,
            r#""claimGames")"#,
            // The fields read from the pages' messages and from the listed games.
            "request.data?.freeGames",
            "request.data?.problem",
            "request.data?.platform",
            "request.data?.note",
            "request.data?.detailKey",
            // page/background.ts ends the run, between two claims too, when this is not true.
            "isRunInProgress: false",
        ] {
            assert!(BACKGROUND_BUNDLE.contains(code), "not in dist/background.js: {code}; did upstream rename it, or only write it differently?");
        }
        let game = include_str!("../upstream/wxt-dev-wxt/entrypoints/types/freeGame.ts");
        for field in ["title: ", "platform: ", "link: ", "endDate?: "] {
            assert!(game.contains(&format!("\n    {field}")), "FreeGame has no {field}");
        }
        for problem in ["captcha", "action"] {
            assert!(UPSTREAM.health_problems.iter().any(|known| known == problem), "{problem}");
        }
        // Without upstream's capture mode a dry run would place the order.
        let order_step = |bundle: &'static str| bundle.split_once("clickOnce(order.button").unwrap().0.rsplit("if (").nth(1).unwrap();
        let [capture, normal] = [include_str!("../dist/content-capture.js"), include_str!("../dist/content.js")].map(order_step);
        let is_stop = capture.starts_with("true)") && capture.contains(DRY_RUN_STOP) && capture.contains("return");
        assert!(is_stop && normal.starts_with("false)"), "claim --dry-run may place a real order: read orderStep in epic.content.ts:\n{capture}");
    }
}
