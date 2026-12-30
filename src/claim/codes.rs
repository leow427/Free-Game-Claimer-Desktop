//! Upstream's list of codes the user could lose. Prime Gaming's page puts a code there and hands on only an id in the address of the
//! page that redeems it. That page reads the code off the list, and takes it off once it is redeemed.
//! `lootnap redeem NAME` opens that page again for the user, in a window of its own (src/signin.rs).

use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::{Value, json};
use tauri::Url;

use crate::pages::codes_for;
use crate::storage::Storage;
use crate::upstream::{Store, UPSTREAM, https_host, scripts_on};

pub const CODES_KEY: &str = "local:pendingRedemptions";
/// The codes redeemed in such a window, as its pages told: upstream's background, which counts them, hears of them in the next run.
pub const REDEEMED_KEY: &str = "lootnap:redeemed";

/// A code whose page redeems it by itself: upstream's script there knows it by the address (`readRedeemCode`).
#[derive(Debug, Clone, PartialEq)]
pub struct Redeemable {
    code: String,
    platform: String,
    pub page: Url,
}

impl Redeemable {
    fn read(entry: &Value) -> Option<Redeemable> {
        let text = |name: &str| entry[name].as_str().unwrap_or_default();
        let (code, platform, page) = (text("code"), text("platform"), Url::parse(text("redeemUrl")).ok()?);
        let is_its = page.query_pairs().any(|(key, value)| key == ID || key == OLD_CODE && value == code);
        let is_there = https_host(&page).is_some_and(|host| codes_for(host).contains(&platform));
        (!code.is_empty() && is_its && is_there).then(|| Redeemable { code: code.into(), platform: platform.into(), page })
    }

    pub fn on(storage: &Storage, page: &str) -> Option<Redeemable> {
        all(storage).find(|code| code.page.as_str() == page)
    }

    /// For the command line, which every user of the computer can read: links from before upstream's 4.4.1 have the code in them.
    pub fn name(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.page.as_str().hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }

    pub fn named(storage: &Storage, name: &str) -> Option<Redeemable> {
        all(storage).find(|code| code.name() == name)
    }

    /// Whose sign-in the window is about. Microsoft and Legacy Games are none of Lootnap's stores: the code is Prime Gaming's.
    pub fn store(&self) -> &'static Store {
        let own = UPSTREAM.stores.iter().find(|store| store.platform == self.platform);
        own.unwrap_or_else(crate::upstream::prime)
    }

    /// The script that redeems it, by its id. Microsoft's and Legacy Games' pages go on to another host of the same script.
    pub fn is_for_script(&self, id: &str) -> bool {
        https_host(&self.page).is_some_and(|host| scripts_on(host).any(|script| script.id == id && script.id != "primegaming"))
    }

    fn is_for_page_on(&self, host: &str) -> bool {
        scripts_on(host).any(|script| self.is_for_script(&script.id))
    }

    /// Whether the list still has it. It leaves the list once its store has taken it, or when the user takes it off.
    pub fn is_waiting(&self, storage: &Storage) -> bool {
        self.of(storage).as_array().is_some_and(|list| !list.is_empty())
    }

    /// The list as its page gets it, with this code alone.
    fn of(&self, storage: &Storage) -> Value {
        let list = storage.get(CODES_KEY).as_array().into_iter().flatten();
        list.filter(|entry| entry["code"] == *self.code && entry["platform"] == *self.platform).cloned().collect()
    }

    /// What a script on that host gets for the list. None: the list is not for it.
    pub fn read_by(&self, host: &str, storage: &Storage) -> Option<Value> {
        self.is_for_page_on(host).then(|| self.of(storage))
    }

    /// The list to store when a script on that host writes `wanted`: with no background to ask, it takes a redeemed code off itself, or
    /// puts one back. None: not a list of its store's codes.
    pub fn written_by(&self, host: &str, wanted: &Value, storage: &Storage) -> Option<Value> {
        let is_code = |entry: &Value| {
            let is_page = entry["redeemUrl"].as_str().and_then(|page| Url::parse(page).ok()).is_some_and(|page| https_host(&page) == https_host(&self.page));
            entry["platform"] == *self.platform && ["code", "title", "addedAt"].iter().all(|name| entry[name].is_string()) && is_page
        };
        let is_list = wanted.as_array().is_some_and(|list| list.len() <= 2 && list.iter().all(is_code));
        (is_list && self.is_for_page_on(host)).then(|| merged(&self.of(storage), wanted, storage.get(CODES_KEY)))
    }
}

/// Upstream's `REDEEM_ID_PARAM` and `LEGACY_CODE_PARAM` (utils/redeemHandoff.ts).
const ID: &str = "extRedeem";
const OLD_CODE: &str = "extCode";

fn all(storage: &Storage) -> impl Iterator<Item = Redeemable> {
    storage.get(CODES_KEY).as_array().into_iter().flatten().filter_map(Redeemable::read)
}

/// The pages of the codes that Lootnap's own window redeems.
pub fn pages(storage: &Storage) -> Vec<String> {
    all(storage).map(|code| code.page.into()).collect()
}

/// `message`: a page's checked `claimConfirmed`. `page`: its address, without what follows the path.
pub fn with_redeemed(storage: &Storage, message: &Value, page: &str) -> Value {
    // More than anyone redeems between two runs.
    const MAX: usize = 50;
    let page = Url::parse(page).ok().map(|mut page| {
        page.set_query(None);
        page.set_fragment(None);
        page
    });
    let mut told = storage.get(REDEEMED_KEY).as_array().cloned().unwrap_or_default();
    told.push(json!({ "message": message, "sender": { "url": page } }));
    json!(told[told.len().saturating_sub(MAX)..])
}

/// `REDEEMED_KEY` once upstream has counted the first of them.
pub fn without_counted(storage: &Storage) -> Value {
    let left: Vec<Value> = storage.get(REDEEMED_KEY).as_array().into_iter().flatten().skip(1).cloned().collect();
    if left.is_empty() { Value::Null } else { json!(left) }
}

/// The code of an entry whose address leads to the page that redeems it by itself.
pub fn handed_on(entry: &Value) -> Option<String> {
    let address = Url::parse(entry["redeemUrl"].as_str()?).ok()?;
    let has_id = address.query_pairs().any(|(key, _)| key == ID);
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

    fn storage(list: Value) -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        storage.set(CODES_KEY, list).unwrap();
        storage
    }

    fn entry(code: &str, platform: &str, page: &str) -> Value {
        json!({ "code": code, "platform": platform, "title": "A", "addedAt": "2026-12-30T10:00:00.000Z", "redeemUrl": page })
    }

    const GOG: &str = "https://www.gog.com/en/redeem?extRedeem=1";
    const MICROSOFT: &str = "https://account.microsoft.com/billing/redeem?extRedeem=2";

    #[test]
    fn only_a_code_whose_page_redeems_it_gets_lootnaps_own_window() {
        let is_redeemed = |code: &str, platform: &str, page: &str| !pages(&storage(json!([entry(code, platform, page)]))).is_empty();
        assert!(is_redeemed("a", "GOG", GOG) && is_redeemed("a", "Windows", MICROSOFT));
        assert!(is_redeemed("a", "Legacy", "https://promo.legacygames.com/a-luna/?extRedeem=3"));
        assert!(is_redeemed("a", "GOG", "https://www.gog.com/en/redeem?extCode=a"), "from before upstream's 4.4.1");
        for (code, platform, page) in [
            ("a", "GOG", "https://www.gog.com/en/redeem?extCode=b"),
            ("a", "GOG", "https://www.gog.com/en/redeem"),
            ("a", "Windows", GOG),
            ("", "GOG", GOG),
            ("a", "GOG", "https://www.gog.com.evil.example/en/redeem?extRedeem=1"),
            ("a", "GOG", "http://www.gog.com/en/redeem?extRedeem=1"),
            ("a", "Steam", "https://store.steampowered.com/account/registerkey?key=a"),
            ("a", "IndieGala", "https://www.indiegala.com/gift?extRedeem=1"),
        ] {
            assert!(!is_redeemed(code, platform, page), "{code} {platform} {page}");
        }
    }

    #[test]
    fn the_command_line_names_a_code_without_telling_it() {
        let storage = storage(json!([entry("AB-12", "GOG", "https://www.gog.com/en/redeem?extCode=AB-12"), entry("b", "Windows", MICROSOFT)]));
        let code = Redeemable::on(&storage, MICROSOFT).unwrap();
        assert_eq!(Redeemable::named(&storage, &code.name()), Some(code));
        let old = Redeemable::on(&storage, "https://www.gog.com/en/redeem?extCode=AB-12").unwrap();
        assert!(!old.name().contains("AB") && old.name().len() == 16);
        assert_eq!(Redeemable::named(&storage, "0"), None);
        assert_eq!(Redeemable::on(&storage, GOG), None, "no longer in the list");
    }

    #[test]
    fn a_page_that_redeems_a_code_sees_and_changes_nothing_else_in_the_list() {
        let (gog, other, windows) = (entry("a", "GOG", GOG), entry("b", "GOG", "https://www.gog.com/en/redeem?extRedeem=9"), entry("c", "Windows", MICROSOFT));
        let mut storage = storage(json!([gog, other, windows]));
        let code = Redeemable::on(&storage, GOG).unwrap();
        assert_eq!(code.read_by("www.gog.com", &storage), Some(json!([gog])));
        assert_eq!(code.read_by("www.microsoft.com", &storage), None);
        assert_eq!(code.written_by("www.microsoft.com", &json!([]), &storage), None);
        assert_eq!(code.written_by("www.gog.com", &json!([windows]), &storage), None);
        assert_eq!(code.written_by("www.gog.com", &json!("a"), &storage), None);
        let again = entry("a", "GOG", GOG);
        assert_eq!(code.written_by("www.gog.com", &json!([again]), &storage), Some(json!([gog, other, windows])));
        let left = code.written_by("www.gog.com", &json!([]), &storage).unwrap();
        assert_eq!(left, json!([other, windows]), "redeemed");
        assert!(code.is_waiting(&storage));
        storage.set(CODES_KEY, left).unwrap();
        assert!(!code.is_waiting(&storage));
        let code = Redeemable::on(&storage, MICROSOFT).unwrap();
        assert_eq!(code.read_by("www.microsoft.com", &storage), Some(json!([windows])), "its form is in a frame of another host");
        assert!(code.is_for_script("microsoft") && !code.is_for_script("gog") && !code.is_for_script("primegaming"));
    }

    #[test]
    fn a_redeemed_code_is_kept_for_upstreams_count_without_its_address() {
        let mut storage = storage(json!([]));
        let message = json!({ "target": "background", "action": "claimConfirmed", "data": { "platform": "Prime Gaming", "title": "A", "store": "GOG" } });
        let kept = with_redeemed(&storage, &message, "https://www.gog.com/en/redeem?extCode=AB-12");
        assert_eq!(kept, json!([{ "message": message, "sender": { "url": "https://www.gog.com/en/redeem" } }]));
        storage.set(REDEEMED_KEY, kept).unwrap();
        let both = with_redeemed(&storage, &message, GOG);
        assert_eq!(both.as_array().unwrap().len(), 2);
        storage.set(REDEEMED_KEY, both).unwrap();
        for left in [json!([{ "message": message, "sender": { "url": "https://www.gog.com/en/redeem" } }]), Value::Null, Value::Null] {
            let counted = without_counted(&storage);
            storage.set(REDEEMED_KEY, counted).unwrap();
            assert_eq!(*storage.get(REDEEMED_KEY), left, "one at a time, the oldest first");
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
        for text in [OLD_CODE, "https://www.gog.com/en/redeem", "https://account.microsoft.com/billing/redeem", "https://promo.legacygames.com", "extRedeem"] {
            assert!(content.contains(&format!("\"{text}\"")), "{text}");
        }
        let background = include_str!("../../dist/background.js");
        assert!(background.contains("entry.code || entry.redeemUrl"), "the key of an entry");
    }
}
