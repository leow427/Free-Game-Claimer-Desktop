//! What the tray's menu shows, made from storage and what the tray itself knows, and the menu built from it.

use tauri::AppHandle;
use tauri::menu::{CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};

use crate::claim::link;
use crate::storage::{BADGE_KEY, LAST_RUN_KEY, Storage};
use crate::upstream::{Store, UPSTREAM, store_host};

const MAX_STATUS_CHARS: usize = 90;

/// What the menu shows; it is built again only when this changes.
#[derive(Debug, Default, PartialEq)]
pub struct View {
    pub status: Vec<String>,
    /// storage.json cannot be read: the menu is the status and Quit.
    pub is_unreadable: bool,
    pub needs_user: bool,
    pub is_busy: bool,
    /// By store, as upstream last recorded it.
    pub signed_in: Vec<Option<bool>>,
    /// Games that wait for the user: title and Epic's page.
    pub waiting: Vec<(String, String)>,
    /// Prime Gaming's offers wait for the user to link the Epic account at Amazon.
    pub needs_link: bool,
    /// Codes a run could not redeem by itself: title and page.
    pub codes: Vec<(String, String)>,
    pub automatic: bool,
    pub start_at_login: bool,
}

pub fn unreadable_view() -> View {
    let status = vec!["Cannot read storage.json, so nothing is claimed".into()];
    View { status, is_unreadable: true, needs_user: true, ..View::default() }
}

/// utils/platformToggles.ts, resolvePlatformToggles: unset, Epic and Steam are on and the others off.
fn is_switched_on(store: &Store, storage: &Storage) -> bool {
    let toggle = storage.get(&format!("local:{}", store.toggles[0]));
    if ["epic", "steam"].contains(&store.id.as_str()) { *toggle != false } else { *toggle == true }
}

/// The stores that are on and signed out, as upstream last recorded it.
pub fn signed_out(storage: &Storage) -> Vec<&'static str> {
    let is_signed_out = |store: &&Store| *storage.get(&format!("local:{}", store.login_key)) == false && is_switched_on(store, storage);
    UPSTREAM.stores.iter().filter(is_signed_out).map(|store| store.platform.as_str()).collect()
}

pub fn view(storage: &Storage, running: Option<&str>, waiting: &[(&str, &str)], automatic: bool, start_at_login: bool) -> View {
    let last_run = storage.get(LAST_RUN_KEY)["summary"].as_str();
    let mut status = vec![match (running, last_run) {
        (Some(what), _) => format!("{what}…"),
        (None, Some(summary)) => format!("Last run: {summary}"),
        (None, None) => "No run yet".into(),
    }];
    if !waiting.is_empty() {
        let titles: Vec<&str> = waiting.iter().map(|(_, title)| *title).collect();
        status.push(format!("Needs you: {}", titles.join(", ")));
    }
    let needs_link = link::page(storage).is_some();
    if needs_link {
        status.push("Prime Gaming needs your Epic account linked at Amazon".into());
    }
    let signed_in: Vec<Option<bool>> =
        UPSTREAM.stores.iter().map(|store| storage.get(&format!("local:{}", store.login_key)).as_bool()).collect();
    // utils/runResult.ts, storeNeedsYou: a store that is on is signed out, or its check or claim met a problem.
    let has_problem = *storage.get(BADGE_KEY) == "!";
    // Not from the badge alone, which the main window clears when it opens. During a run, whose badge is "…" until it
    // tells a problem, only then: before that it may still renew Epic's sign-in.
    let signed_out = if running.is_none() || has_problem { signed_out(storage) } else { Vec::new() };
    if !signed_out.is_empty() {
        status.push(format!("Signed out, choose Sign in: {}", signed_out.join(", ")));
    } else if has_problem && waiting.is_empty() {
        status.push("The last run met a problem with a store".into());
    }
    let codes: Vec<(String, String)> = storage
        .get("local:pendingRedemptions")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let code = entry["code"].as_str().filter(|code| !code.is_empty()).unwrap_or("open the page for the code");
            let page = entry["redeemUrl"].as_str().filter(|page| store_host(page).is_some()).unwrap_or_default();
            Some((shorten(&format!("{}: {code}", entry["title"].as_str()?)), page.to_string()))
        })
        .collect();
    View {
        status: status.iter().map(|line| shorten(line)).collect(),
        is_unreadable: false,
        needs_user: !waiting.is_empty() || needs_link || !signed_out.is_empty() || has_problem,
        is_busy: running.is_some(),
        signed_in,
        waiting: waiting
            .iter()
            .map(|(key, title)| (shorten(title), format!("https://store.epicgames.com/en-US/{key}")))
            .collect(),
        needs_link,
        codes,
        automatic,
        start_at_login,
    }
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= MAX_STATUS_CHARS {
        return text.into();
    }
    format!("{}…", text.chars().take(MAX_STATUS_CHARS).collect::<String>())
}

pub fn build_menu(app: &AppHandle, view: &View) -> tauri::Result<Menu<tauri::Wry>> {
    let mut menu = MenuBuilder::new(app);
    for line in &view.status {
        menu = menu.item(&MenuItemBuilder::new(line).enabled(false).build(app)?);
    }
    if view.is_unreadable {
        return menu.separator().text("quit", "Quit").build();
    }
    let mut sign_in = SubmenuBuilder::new(app, "Sign in");
    let mut visit = SubmenuBuilder::new(app, "Open store");
    for (store, signed_in) in UPSTREAM.stores.iter().zip(&view.signed_in) {
        let state = match signed_in {
            Some(true) => " (signed in)",
            Some(false) => " (signed out)",
            None => "",
        };
        let id = format!("signin-{}", store.id);
        sign_in = sign_in.item(&MenuItemBuilder::with_id(id, format!("{}{state}", store.platform)).enabled(!view.is_busy).build(app)?);
        let id = format!("visit-{}", store.id);
        visit = visit.item(&MenuItemBuilder::with_id(id, &store.platform).enabled(!view.is_busy).build(app)?);
    }
    menu = menu
        .separator()
        .text("open", "Open FGCD")
        .item(&MenuItemBuilder::with_id("claim", "Claim now").enabled(!view.is_busy).build(app)?);
    for (index, (title, _)) in view.waiting.iter().enumerate() {
        let item = MenuItemBuilder::with_id(format!("claim-{index}"), format!("Claim {title}"));
        menu = menu.item(&item.enabled(!view.is_busy).build(app)?);
    }
    if view.needs_link {
        menu = menu.item(&MenuItemBuilder::with_id("link-epic", "Link your Epic account at Amazon").enabled(!view.is_busy).build(app)?);
    }
    menu = menu.item(&sign_in.build()?).item(&visit.build()?);
    if !view.codes.is_empty() {
        let mut codes = SubmenuBuilder::new(app, "Codes to redeem yourself");
        for (index, (title, page)) in view.codes.iter().enumerate() {
            codes = codes.item(&MenuItemBuilder::with_id(format!("code-{index}"), title).enabled(!page.is_empty()).build(app)?);
        }
        menu = menu.item(&codes.build()?);
    }
    menu.separator()
        .item(&CheckMenuItemBuilder::with_id("automatic", "Claim automatically").checked(view.automatic).build(app)?)
        .item(&CheckMenuItemBuilder::with_id("login", "Start at login").checked(view.start_at_login).build(app)?)
        .separator()
        .text("quit", "Quit")
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::CLAIMING;
    use serde_json::{Value, json};

    fn storage(values: &[(&str, Value)]) -> Storage {
        let mut storage = Storage::open("/nonexistent/fgcd/storage.json".into()).unwrap();
        storage.keep_nothing();
        for (key, value) in values {
            storage.set(key, value.clone()).unwrap();
        }
        storage
    }

    #[test]
    fn the_menu_says_what_runs_what_waits_and_who_is_signed_in() {
        let storage = storage(&[
            (LAST_RUN_KEY, json!({ "at": 1, "summary": "claimed: A" })),
            ("local:epicLoggedIn", json!(true)),
            ("local:gogLoggedIn", json!(false)),
        ]);
        let idle = view(&storage, None, &[], true, false);
        assert_eq!(idle.status, ["Last run: claimed: A"]);
        assert_eq!(idle.signed_in, [Some(true), None, Some(false), None, None]);
        assert!(!idle.needs_user && !idle.is_busy);
        let busy = view(&storage, Some("Claiming"), &[("p/b", "B")], true, false);
        assert_eq!(busy.status, ["Claiming…", "Needs you: B"]);
        assert_eq!(busy.waiting, [("B".into(), "https://store.epicgames.com/en-US/p/b".into())]);
        assert_eq!(crate::upstream::epic_product_key(&busy.waiting[0].1).as_deref(), Some("p/b"));
        assert!(busy.needs_user && busy.is_busy);
        assert_eq!(shorten(&"é".repeat(200)).chars().count(), MAX_STATUS_CHARS + 1);
    }

    #[test]
    fn the_menu_says_why_a_store_needs_the_user() {
        let status = |values: &[(&str, Value)], waiting: &[(&str, &str)]| {
            let view = view(&storage(values), None, waiting, true, false);
            assert!(view.needs_user);
            view.status[1..].to_vec()
        };
        let badge = (BADGE_KEY, json!("!"));
        let signed_out = [
            ("local:epicLoggedIn", json!(false)),
            ("local:steamLoggedIn", json!(false)),
            ("local:steamCheck", json!(false)),
            ("local:gogLoggedIn", json!(false)),
            ("local:indieGalaLoggedIn", json!(false)),
            ("local:indieGalaCheck", json!(true)),
        ];
        assert_eq!(status(&signed_out, &[]), ["Signed out, choose Sign in: Epic Games, IndieGala"]);
        let only_badge = [badge];
        assert_eq!(status(&only_badge, &[]), ["The last run met a problem with a store"]);
        assert_eq!(status(&only_badge, &[("p/b", "B")]), ["Needs you: B"]);
    }

    #[test]
    fn the_menu_asks_for_the_epic_account_to_be_linked() {
        let page = "https://luna.amazon.com/claims/a-epic/dp/1";
        let mut storage = storage(&[
            (link::LINK_PAGE_KEY, json!(page)),
            ("local:primeGamingCheck", json!(true)),
            ("local:primeGamingClaimEpic", json!(true)),
            ("local:primeGamingGames", json!([{ "title": "A", "link": page }])),
        ]);
        let asked = view(&storage, None, &[], true, false);
        assert_eq!(asked.status, ["No run yet", "Prime Gaming needs your Epic account linked at Amazon"]);
        assert!(asked.needs_link && asked.needs_user);
        storage.set(link::LINK_PAGE_KEY, Value::Null).unwrap();
        let linked = view(&storage, None, &[], true, false);
        assert!(!linked.needs_link && !linked.needs_user);
    }

    #[test]
    fn signed_out_is_said_during_a_run_once_it_told_a_problem() {
        let mut storage = storage(&[("local:epicLoggedIn", json!(false))]);
        assert!(view(&storage, None, &[], true, false).needs_user);
        storage.set(BADGE_KEY, json!("…")).unwrap();
        let busy = view(&storage, Some(CLAIMING), &[], true, false);
        assert_eq!(busy.status, ["Claiming…"]);
        assert_eq!(busy.signed_in[0], Some(false));
        assert!(!busy.needs_user);
        storage.set(BADGE_KEY, json!("!")).unwrap();
        let told = view(&storage, Some(CLAIMING), &[], true, false);
        assert_eq!(told.status, ["Claiming…", "Signed out, choose Sign in: Epic Games"]);
        assert!(told.needs_user);
    }

    #[test]
    fn codes_open_only_a_stores_page() {
        let storage = storage(&[(
            "local:pendingRedemptions",
            json!([
                { "title": "A", "code": "X-1", "redeemUrl": "https://www.gog.com/redeem/X-1" },
                { "title": "B", "code": "", "redeemUrl": "file:///etc/passwd" },
                { "code": "no title" },
            ]),
        )]);
        let codes = view(&storage, None, &[], true, false).codes;
        assert_eq!(codes[0], ("A: X-1".into(), "https://www.gog.com/redeem/X-1".into()));
        assert_eq!(codes[1], ("B: open the page for the code".into(), String::new()));
        assert_eq!(codes.len(), 2);
    }
}
