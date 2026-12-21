//! Upstream's values, read from its modules by `npm run bundle` (scripts/bundle.mjs), and what addresses they allow.

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Value, json};
use tauri::Url;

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
    pub login_key: String,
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
    /// Runs only once upstream's background has registered it.
    pub is_runtime: bool,
}

pub static UPSTREAM: LazyLock<Upstream> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../dist/upstream.json")).expect("npm run bundle wrote valid values")
});

impl Script {
    pub fn runs_on(&self, host: &str) -> bool {
        self.matches.iter().any(|pattern| pattern.split('/').nth(2) == Some(host))
    }

    /// What page/handle.ts takes as a Registration.
    pub fn registration(&self) -> Value {
        json!({ "id": self.id, "matches": self.matches, "allFrames": self.all_frames })
    }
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
        for address in ["https://svitspindler.com/", "http://www.gog.com/", "https://www.gog.com.evil.example/", "fgcd://localhost/"] {
            assert_eq!(store_host(address), None, "{address}");
        }
    }

    #[test]
    fn every_store_has_a_script_and_a_sign_in_page() {
        let ids: Vec<&str> = UPSTREAM.stores.iter().map(|store| store.id.as_str()).collect();
        assert_eq!(ids, ["epic", "steam", "gog", "indiegala", "prime"]);
        for store in &UPSTREAM.stores {
            assert!(UPSTREAM.scripts.iter().any(|script| script.platform == store.platform));
            assert!(https_host(&Url::parse(&store.login_url).unwrap()).is_some());
        }
        assert!(scripts_on("www.microsoft.com").all(|script| script.id == "microsoft" && script.all_frames));
        let prime = UPSTREAM.stores.last().unwrap();
        assert!(prime.toggles_with_gog.len() > prime.toggles.len());
    }
}
