//! What the tray's menu shows, made from storage and what the tray itself knows, and the menu built from it.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::AppHandle;
use tauri::menu::{CheckMenuItemBuilder, Menu, MenuBuilder, MenuItemBuilder, SubmenuBuilder};

use crate::attempts::{self, now_ms};
use crate::claim::summary::last_claim;
use crate::claim::{codes, course, link, recheck};
use crate::flow::Pending;
use crate::schedule;
use crate::storage::{BADGE_KEY, LAST_RUN_KEY, Storage};
use crate::tray::{CLAIMING, MOVED, is_claim_run};
use crate::upstream::{Store, UPSTREAM, epic_page, store_host};

/// Its item's id, for `Tray::click`.
pub const REPORT: &str = "report";
const MAX_STATUS_CHARS: usize = 90;

/// What the tray itself knows.
pub struct Own {
    pub automatic: bool,
    /// None where there is no such thing (src/autostart.rs).
    pub start_at_login: Option<bool>,
    /// The app is no longer where it was started, so none of its processes can be.
    pub is_moved: bool,
    /// Notifications are off.
    pub is_muted: bool,
    pub is_online: bool,
    /// The stores that are being asked whether the user is still signed in (src/claim/recheck.rs).
    pub checking: Vec<&'static str>,
    pub now: u64,
}

/// What the menu shows; it is built again only when this changes.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
// A connected computer reads what its server's Lootnap wrote, which may be of another version.
#[serde(default)]
pub struct View {
    pub status: Vec<String>,
    /// How the last check went and when the next one comes, which `status` has too while nothing runs. For the container's page.
    pub last_check: String,
    pub next_check: String,
    /// storage.json cannot be read, or the server not be asked: the menu is the status and Quit.
    pub is_unreadable: bool,
    /// It cannot be read because it is damaged, so the user may start anew without it.
    pub is_damaged: bool,
    /// The user does not let Lootnap show notifications.
    pub is_muted: bool,
    pub needs_user: bool,
    /// What the extension's icon has on it while nothing needs the user, and that in words: see `badge`.
    pub badge: String,
    pub badge_means: String,
    pub is_busy: bool,
    pub is_claiming: bool,
    /// The run that is going on does claim something, and does not only look.
    pub has_claim: bool,
    /// By store, as upstream last recorded it.
    pub signed_in: Vec<Option<bool>>,
    /// The stores for which that is being asked anew, by name.
    pub checking: Vec<String>,
    /// Those recorded as signed in that have not said so for an hour, or gave no answer since. The menu says nothing of them.
    pub unconfirmed: Vec<String>,
    /// Games that wait for the user: title and Epic's page.
    pub waiting: Vec<(String, String)>,
    /// The page of the game that the run going on has open for the user, if it has one.
    pub open_claim: Option<String>,
    /// Prime Gaming's offers wait for the user to link the Epic account at Amazon.
    pub needs_link: bool,
    /// See `codes_of`.
    pub codes: Vec<(String, String)>,
    /// The pages of those that Lootnap's own window redeems.
    pub redeemable: Vec<String>,
    pub automatic: bool,
    pub start_at_login: Option<bool>,
    /// Fab's switch sits under Epic's: signing in to Fab would switch nothing on.
    pub is_epic_off: bool,
    /// The server that this computer is connected to: the menu is about that one (src/tray/connected.rs).
    pub server: Option<String>,
}

impl View {
    /// What stands beside the icon. Empty: nothing.
    #[cfg_attr(all(target_os = "windows", not(test)), expect(dead_code, reason = "Windows has no place for a text beside an icon"))]
    pub fn mark(&self) -> &str {
        if self.needs_user { "!" } else { &self.badge }
    }

    /// What the icon says when the mouse is on it.
    pub fn tooltip(&self) -> String {
        match self.badge_means.as_str() {
            _ if self.needs_user => "Lootnap: needs you".into(),
            "" => "Lootnap".into(),
            means => format!("Lootnap: {means}"),
        }
    }

    /// Whether the game on that page can be claimed now: with nothing in the way, or by going on where the run that is in the way waits.
    fn can_claim(&self, page: &str) -> bool {
        !self.is_busy || self.open_claim.as_deref() == Some(page)
    }

    /// Whether that click, which came from the container's page, is one on an item the menu has.
    pub fn offers(&self, id: &str) -> bool {
        match id.split_once('-') {
            Some(("signin", store)) => UPSTREAM.stores.iter().any(|known| known.id == store && !self.needs_epic(known)),
            Some(("visit", store)) => UPSTREAM.stores.iter().any(|known| known.id == store),
            Some(("claim", page)) => self.waiting.iter().any(|(_, known)| known == page),
            // Any other code's page is for the browser of whoever clicks.
            Some(("code", page)) => self.redeemable.iter().any(|known| known == page),
            _ => id == "link-epic" && self.needs_link || id == "start-anew" && self.is_damaged,
        }
    }

    /// Whether Epic has to be switched on before that store can be.
    pub fn needs_epic(&self, store: &Store) -> bool {
        store.id == "fab" && self.is_epic_off
    }
}

/// Upstream's `runResultBadge` as it stands in storage, and what it means. Its "✓" says nothing that has to be seen beside the icon.
fn badge(storage: &Storage, is_claiming: bool, has_claim: bool) -> (String, String) {
    // utils/helpers.ts, readCounter: old versions kept a list of ones.
    let count = |key: &str| {
        let stored = storage.get(key);
        stored.as_u64().unwrap_or_else(|| stored.as_array().into_iter().flatten().filter_map(Value::as_u64).sum())
    };
    let badge = storage.get(BADGE_KEY).as_str().unwrap_or_default();
    let means = match badge {
        "…" if is_claiming => if has_claim { "claiming" } else { "checking the stores" }.to_string(),
        number if number.parse::<u32>().is_err() => return Default::default(),
        number if count("local:counter") > count("local:badgeSeenCounter") => format!("{number} claimed"),
        "1" => "1 game to claim".into(),
        number => format!("{number} games to claim"),
    };
    (badge.into(), means)
}

pub fn unreadable_view(is_claiming: bool, is_damaged: bool) -> View {
    let why = if is_damaged { "Lootnap's settings file is damaged" } else { "Cannot read storage.json" };
    let status = vec![format!("{why}, so nothing is claimed")];
    View { status, is_unreadable: true, is_damaged, needs_user: true, is_claiming, ..View::default() }
}

/// The stores that are on and signed out, as upstream last recorded it. While games are only listed, no store needs a sign-in, but
/// for a day after a game was claimed from its card: upstream's `isSignOutShown` (utils/listOnly.ts).
pub fn signed_out(storage: &Storage) -> Vec<&'static str> {
    signed_out_at(storage, now_ms())
}

fn signed_out_at(storage: &Storage, now: u64) -> Vec<&'static str> {
    const CARD_CLAIM_MS: u64 = 24 * 60 * 60_000;
    let is_list_only = *storage.get("local:listOnly") == true;
    let claimed_at = |store: &Store| storage.get("local:cardClaimAt")[&store.platform].as_str().and_then(attempts::parse_utc);
    let is_shown = |store: &Store| !is_list_only || claimed_at(store).is_some_and(|at| at <= now && now - at <= CARD_CLAIM_MS);
    let is_signed_out =
        |store: &&Store| *storage.get(&format!("local:{}", store.login_key)) == false && store.is_switched_on(storage) && is_shown(store);
    UPSTREAM.stores.iter().filter(is_signed_out).map(|store| store.platform.as_str()).collect()
}

/// The games that wait for the user, and the misses. None while Epic is switched off: no claim opens then.
pub fn of_a_store_that_is_on(pending: Pending, storage: &Storage) -> Option<Pending> {
    let is_on = UPSTREAM.stores.iter().any(|store| store.id == "epic" && store.is_switched_on(storage));
    is_on.then_some(pending)
}

/// Whether a game on that page still waits for the user: the list may have changed since the menu with its item was drawn.
pub fn is_waiting(pending: &Pending, page: &str) -> bool {
    pending.games.keys().any(|key| epic_page(key) == page)
}

/// The same for a code to redeem there.
pub fn has_code(storage: &Storage, page: &str) -> bool {
    !page.is_empty() && codes_of(storage).iter().any(|(_, known)| known == page)
}

/// Codes a run could not redeem by itself: title and page, which is empty if it is not a store's.
fn codes_of(storage: &Storage) -> Vec<(String, String)> {
    let entries = storage.get("local:pendingRedemptions").as_array().into_iter().flatten();
    entries
        .filter_map(|entry| {
            let code = entry["code"].as_str().filter(|code| !code.is_empty()).unwrap_or("open the page for the code");
            let page = entry["redeemUrl"].as_str().filter(|page| store_host(page).is_some()).unwrap_or_default();
            Some((shorten(&format!("{}: {code}", entry["title"].as_str()?)), page.to_string()))
        })
        .collect()
}

pub fn view(storage: &Storage, running: Option<&str>, waiting: &[(&str, &str)], own: &Own) -> View {
    let last_check = last_check_line(storage, own.now);
    let next_check = if own.is_moved {
        MOVED.into()
    } else if own.automatic {
        schedule::next_check_line(storage, own.is_online, own.now)
    } else {
        "Claim automatically is off, so Lootnap checks nothing by itself".into()
    };
    let has_claim = running == Some(CLAIMING) && course::is_claiming(storage);
    let mut status = vec![match running {
        Some(CLAIMING) if !has_claim => "Checking the stores…".into(),
        Some(what) => format!("{what}…"),
        None => last_check.clone(),
    }];
    if own.is_moved || running.is_none() {
        status.push(next_check.clone());
    }
    if own.is_muted {
        status.push("Notifications are off, so Lootnap can't tell you when it needs you".into());
    }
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
    let waiting_codes = codes_of(storage);
    if !waiting_codes.is_empty() {
        status.push("A code waits for you, see Codes to redeem yourself".into());
    }
    let (badge, badge_means) = badge(storage, running.is_some_and(is_claim_run), has_claim);
    View {
        status,
        badge,
        badge_means,
        last_check,
        next_check,
        has_claim,
        is_unreadable: false,
        is_damaged: false,
        is_muted: own.is_muted,
        needs_user: own.is_moved || !waiting.is_empty() || needs_link || !waiting_codes.is_empty() || !signed_out.is_empty() || has_problem,
        is_busy: running.is_some(),
        is_claiming: running.is_some_and(is_claim_run),
        signed_in,
        checking: own.checking.iter().map(|store| store.to_string()).collect(),
        unconfirmed: {
            let is_unconfirmed = |store: &&Store| *storage.get(&format!("local:{}", store.login_key)) == true && !recheck::is_confirmed(storage, store, own.now);
            UPSTREAM.stores.iter().filter(is_unconfirmed).map(|store| store.platform.clone()).collect()
        },
        waiting: waiting.iter().map(|(key, title)| (shorten(title), epic_page(key))).collect(),
        open_claim: running.filter(|what| is_claim_run(what)).and(course::waiting_game(storage)).map(epic_page),
        needs_link,
        codes: waiting_codes,
        redeemable: codes::pages(storage),
        automatic: own.automatic,
        start_at_login: own.start_at_login,
        is_epic_off: *storage.get("local:epicCheck") == false,
        server: None,
    }
}

/// The last claim is named too, or it would read as if nothing had been claimed for as long as the checks find nothing.
fn last_check_line(storage: &Storage, now: u64) -> String {
    let run = storage.get(LAST_RUN_KEY);
    // The newest is what there is to say. A run is stored after its check; one that is not has only that, or was cut off.
    let ended = run["summary"].as_str().map(|summary| (run["at"].as_u64().unwrap_or(now), summary));
    let checked = course::checked_at(storage).map(|at| (at, "nothing new"));
    let cut_off = course::cut_off_at(storage).map(|at| (at, "stopped unexpectedly"));
    let Some((at, how)) = [ended, checked, cut_off].into_iter().flatten().max_by_key(|(at, _)| *at) else {
        return "No run yet".into();
    };
    let line = format!("Last check, {}: {how}", ago(now, at));
    let claim = last_claim(run);
    match (claim["at"].as_u64(), claim["what"].as_str()) {
        (Some(claimed_at), Some(what)) if ended != Some((claimed_at, how)) => format!("{line}. Last claim, {}: {what}", ago(now, claimed_at)),
        _ => line,
    }
}

/// The games with a code that only the user can redeem.
pub fn games_with_codes(storage: &Storage) -> Vec<&str> {
    storage.get("local:pendingRedemptions").as_array().into_iter().flatten().filter_map(|entry| entry["title"].as_str()).collect()
}

/// In whole hours or days, so that the menu is rarely built again.
pub fn ago(now: u64, at: u64) -> String {
    // A time ahead of now means the clock was set back.
    let hours = now.saturating_sub(at) / (60 * 60 * 1000);
    let (count, unit) = if hours < 24 { (hours, "hour") } else { (hours / 24, "day") };
    match count {
        0 => "less than an hour ago".into(),
        1 => format!("1 {unit} ago"),
        _ => format!("{count} {unit}s ago"),
    }
}

fn quit_label(view: &View) -> &'static str {
    // A server's has nothing to do with this computer.
    if view.is_claiming && view.server.is_none() { "Quit (this run still finishes)" } else { "Quit" }
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= MAX_STATUS_CHARS {
        return text.into();
    }
    format!("{}…", text.chars().take(MAX_STATUS_CHARS).collect::<String>())
}

/// Its text under "Sign in", and whether it can be chosen.
fn sign_in_item(store: &Store, signed_in: Option<bool>, view: &View) -> (String, bool) {
    if view.needs_epic(store) {
        return (format!("{} (switch on Epic Games first)", store.platform), false);
    }
    let state = match signed_in {
        _ if view.checking.contains(&store.platform) => " (checking…)",
        Some(true) if view.unconfirmed.contains(&store.platform) => "",
        Some(true) => " (signed in)",
        Some(false) => " (signed out)",
        None => "",
    };
    (format!("{}{state}", store.platform), !view.is_busy)
}

type Builder<'a> = MenuBuilder<'a, tauri::Wry, AppHandle>;

pub fn build_menu(app: &AppHandle, view: &View) -> tauri::Result<Menu<tauri::Wry>> {
    let mut menu = MenuBuilder::new(app);
    for line in &view.status {
        menu = menu.item(&MenuItemBuilder::new(shorten(line)).enabled(false).build(app)?);
    }
    if view.is_muted {
        menu = menu.text("notifications", "Turn on notifications…");
    }
    if view.is_unreadable {
        if view.is_damaged {
            menu = menu.separator().text("start-anew", "Start over with empty settings");
        }
        if view.server.is_some() {
            menu = with_own_items(app, menu.separator().text("open", "Open Lootnap").separator(), view)?;
        }
        return menu.separator().text("quit", quit_label(view)).build();
    }
    let mut sign_in = SubmenuBuilder::new(app, "Sign in");
    let mut visit = SubmenuBuilder::new(app, "Open store");
    for (store, signed_in) in UPSTREAM.stores.iter().zip(&view.signed_in) {
        let (text, is_enabled) = sign_in_item(store, *signed_in, view);
        sign_in = sign_in.item(&MenuItemBuilder::with_id(format!("signin-{}", store.id), text).enabled(is_enabled).build(app)?);
        let id = format!("visit-{}", store.id);
        visit = visit.item(&MenuItemBuilder::with_id(id, &store.platform).enabled(!view.is_busy).build(app)?);
    }
    menu = menu
        .separator()
        .text("open", "Open Lootnap")
        .item(&MenuItemBuilder::with_id("claim", "Claim now").enabled(!view.is_busy).build(app)?);
    for (title, page) in &view.waiting {
        let item = MenuItemBuilder::with_id(format!("claim-{page}"), format!("Claim {title}"));
        menu = menu.item(&item.enabled(view.can_claim(page)).build(app)?);
    }
    if view.needs_link {
        menu = menu.item(&MenuItemBuilder::with_id("link-epic", "Link your Epic account at Amazon").enabled(!view.is_busy).build(app)?);
    }
    menu = menu.item(&sign_in.build()?).item(&visit.build()?);
    if !view.codes.is_empty() {
        let mut codes = SubmenuBuilder::new(app, "Codes to redeem yourself");
        for (title, page) in &view.codes {
            codes = codes.item(&MenuItemBuilder::with_id(format!("code-{page}"), title).enabled(!page.is_empty()).build(app)?);
        }
        menu = menu.item(&codes.build()?);
    }
    menu = menu.separator().item(&CheckMenuItemBuilder::with_id("automatic", "Claim automatically").checked(view.automatic).build(app)?);
    with_own_items(app, menu, view)?.separator().text(REPORT, "Report a bug…").text("quit", quit_label(view)).build()
}

/// Of this computer, also while it is connected to a server.
fn with_own_items<'a>(app: &'a AppHandle, mut menu: Builder<'a>, view: &View) -> tauri::Result<Builder<'a>> {
    if let Some(is_on) = view.start_at_login {
        menu = menu.item(&CheckMenuItemBuilder::with_id("login", "Start at login").checked(is_on).build(app)?);
    }
    if let Some(server) = &view.server {
        // One step more than the others: this computer then claims again.
        let disconnect = SubmenuBuilder::new(app, format!("Disconnect from {server}")).text("disconnect", "Disconnect, and claim on this computer again");
        menu = menu.item(&disconnect.build()?);
    }
    Ok(menu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::sign_ins::SEEN_KEY;
    use serde_json::{Value, json};

    const HOUR_MS: u64 = 60 * 60 * 1000;
    const NOW: u64 = 1_800_000_000_000;
    const OWN: Own = Own { automatic: true, start_at_login: Some(false), is_moved: false, is_muted: false, is_online: true, checking: Vec::new(), now: NOW };
    const NEXT: &str = "Next check within the hour";

    fn storage(values: &[(&str, Value)]) -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        for (key, value) in values {
            storage.set(key, value.clone()).unwrap();
        }
        storage
    }

    #[test]
    fn the_menu_says_what_runs_what_waits_and_who_is_signed_in() {
        let storage = storage(&[
            (LAST_RUN_KEY, json!({ "at": NOW - 2 * HOUR_MS, "summary": "claimed: A" })),
            ("local:epicLoggedIn", json!(true)),
            ("local:gogLoggedIn", json!(false)),
            (course::RUN_KEY, json!({ "startedAt": NOW, "isClaiming": true })),
        ]);
        let idle = view(&storage, None, &[], &OWN);
        assert_eq!(idle.status, ["Last check, 2 hours ago: claimed: A", NEXT]);
        assert_eq!(idle.signed_in, [Some(true), None, None, Some(false), None, None]);
        assert!(!idle.needs_user && !idle.is_busy);
        let busy = view(&storage, Some("Claiming"), &[("p/b", "B")], &OWN);
        assert_eq!(busy.status, ["Claiming…", "Needs you: B"]);
        assert_eq!(busy.waiting, [("B".into(), "https://store.epicgames.com/en-US/p/b".into())]);
        assert_eq!(crate::upstream::epic_product_key(&busy.waiting[0].1).as_deref(), Some("p/b"));
        assert!(busy.needs_user && busy.is_busy);
        assert_eq!(shorten(&"é".repeat(200)).chars().count(), MAX_STATUS_CHARS + 1);
    }

    #[test]
    fn the_last_check_and_the_last_claim_are_one_line() {
        let line = |values: &[(&str, Value)]| {
            let view = view(&storage(values), None, &[], &OWN);
            assert_eq!(view.status[..2], [view.last_check.clone(), view.next_check.clone()]);
            view.last_check
        };
        let checked = |at: u64| ("local:lastCheckAt", json!(attempts::format_utc(at)));
        const DAY_MS: u64 = 24 * HOUR_MS;
        // Of 0.4.1, which kept it while later runs claimed nothing.
        let old = (LAST_RUN_KEY, json!({ "at": NOW - 5 * DAY_MS, "summary": "claimed: A", "claimed": true }));
        assert_eq!(line(&[old.clone(), checked(NOW - HOUR_MS)]), "Last check, 1 hour ago: nothing new. Last claim, 5 days ago: A");
        assert_eq!(line(&[old.clone(), checked(NOW - 6 * DAY_MS)]), "Last check, 5 days ago: claimed: A", "it is that check");
        let claim = json!({ "at": NOW - DAY_MS, "what": "A" });
        let away = (LAST_RUN_KEY, json!({ "at": NOW - HOUR_MS, "summary": "could not reach Steam", "lastClaim": claim }));
        assert_eq!(line(std::slice::from_ref(&away)), "Last check, 1 hour ago: could not reach Steam. Last claim, 1 day ago: A");
        assert_eq!(line(&[checked(NOW)]), "Last check, less than an hour ago: nothing new");
        let cut_off = (course::RUN_KEY, json!({ "cutOffAt": NOW }));
        assert_eq!(line(&[away.clone(), cut_off]), "Last check, less than an hour ago: stopped unexpectedly. Last claim, 1 day ago: A");
        let made_up_for = (course::RUN_KEY, json!({ "cutOffAt": NOW - 2 * HOUR_MS }));
        assert_eq!(line(&[away, made_up_for]), "Last check, 1 hour ago: could not reach Steam. Last claim, 1 day ago: A");
    }

    #[test]
    fn a_run_says_claiming_only_once_it_claims() {
        let mut storage = storage(&[(course::RUN_KEY, json!({ "startedAt": NOW }))]);
        let run = |storage: &Storage, what| {
            let view = view(storage, Some(what), &[], &OWN);
            (view.status[0].clone(), view.has_claim)
        };
        assert_eq!(run(&storage, CLAIMING), ("Checking the stores…".into(), false));
        assert_eq!(run(&storage, "Looking up the games"), ("Looking up the games…".into(), false));
        storage.set(course::RUN_KEY, json!({ "startedAt": NOW, "isClaiming": true })).unwrap();
        assert_eq!(run(&storage, CLAIMING), ("Claiming…".into(), true));
        assert_eq!(run(&storage, crate::tray::SIGN_IN), ("Sign-in window open…".into(), false));
    }

    #[test]
    fn a_click_from_the_containers_page_is_one_on_an_item_of_the_menu() {
        let page = "https://store.epicgames.com/en-US/p/b";
        let view = View { waiting: vec![("B".into(), page.into())], needs_link: true, ..View::default() };
        let waiting = format!("claim-{page}");
        for id in ["signin-epic", "visit-prime", "link-epic", &waiting] {
            assert!(view.offers(id), "{id}");
        }
        for id in ["signin-", "signin-epic\nquit", "visit-other", "claim-https://store.epicgames.com/en-US/p/c", "start-anew", "quit", "claim", ""] {
            assert!(!view.offers(id), "{id}");
        }
        assert!(!View::default().offers("link-epic"));
        assert!(view.offers("signin-fab"));
        let view = View { is_epic_off: true, ..View::default() };
        assert!(!view.offers("signin-fab") && view.offers("visit-fab") && view.offers("signin-epic"));
        assert!(unreadable_view(false, true).offers("start-anew"));
    }

    #[test]
    fn fab_asks_for_epic_first_while_that_is_off() {
        let menu = |epic: Value| {
            let view = view(&storage(&[("local:epicCheck", epic), ("local:fabLoggedIn", json!(true)), (SEEN_KEY, json!({ "fab": NOW }))]), None, &[], &OWN);
            let items = UPSTREAM.stores.iter().zip(&view.signed_in).map(|(store, signed_in)| sign_in_item(store, *signed_in, &view));
            items.filter(|(text, is_enabled)| text.starts_with("Fab") || !is_enabled).collect::<Vec<_>>()
        };
        assert_eq!(menu(Value::Null), [("Fab (signed in)".to_string(), true)]);
        assert_eq!(menu(json!(false)), [("Fab (switch on Epic Games first)".to_string(), false)]);
    }

    #[test]
    fn the_last_run_says_when() {
        assert_eq!(ago(NOW, NOW + HOUR_MS), "less than an hour ago", "the clock was set back");
        assert_eq!(ago(NOW, NOW - HOUR_MS + 1), "less than an hour ago");
        assert_eq!(ago(NOW, NOW - HOUR_MS), "1 hour ago");
        assert_eq!(ago(NOW, NOW - 24 * HOUR_MS + 1), "23 hours ago");
        assert_eq!(ago(NOW, NOW - 24 * HOUR_MS), "1 day ago");
        assert_eq!(ago(NOW, NOW - 80 * HOUR_MS), "3 days ago");
    }

    #[test]
    fn the_menu_says_when_lootnap_cannot_do_its_job() {
        let storage = storage(&[]);
        let of = |own: Own| view(&storage, None, &[], &own);
        let off = of(Own { automatic: false, ..OWN });
        assert_eq!(off.status, ["No run yet", "Claim automatically is off, so Lootnap checks nothing by itself"]);
        let muted = of(Own { is_muted: true, ..OWN });
        assert_eq!(muted.status, ["No run yet", NEXT, "Notifications are off, so Lootnap can't tell you when it needs you"]);
        assert!(!muted.needs_user);
        let moved = of(Own { is_moved: true, ..OWN });
        assert_eq!(moved.status, ["No run yet", "Lootnap was moved. Quit it and open it again."]);
        assert!(moved.needs_user);
    }

    #[test]
    fn a_store_that_is_being_asked_or_gave_no_answer_is_not_called_signed_in() {
        let seen = json!({ "epic": NOW - 3 * HOUR_MS, "gog": NOW - HOUR_MS / 2, "steam": NOW - 3 * HOUR_MS });
        let storage = storage(&[("local:epicLoggedIn", json!(true)), ("local:gogLoggedIn", json!(true)), ("local:steamLoggedIn", json!(true)), (SEEN_KEY, seen)]);
        let view = view(&storage, None, &[], &Own { checking: vec!["Epic Games"], ..OWN });
        let item = |id: &str| {
            let at = UPSTREAM.stores.iter().position(|store| store.id == id).unwrap();
            sign_in_item(&UPSTREAM.stores[at], view.signed_in[at], &view)
        };
        assert_eq!(item("epic"), ("Epic Games (checking…)".into(), true), "it can be clicked");
        assert_eq!(item("gog"), ("GOG (signed in)".into(), true));
        assert_eq!(item("steam"), ("Steam".into(), true));
        assert!(!view.is_busy && !view.needs_user);
    }

    #[test]
    fn quit_says_that_a_claim_run_goes_on() {
        let running = |running| view(&storage(&[]), running, &[], &OWN);
        assert_eq!(quit_label(&running(Some(CLAIMING))), "Quit (this run still finishes)");
        assert_eq!(quit_label(&running(Some(crate::tray::SIGN_IN))), "Quit");
        assert_eq!(quit_label(&running(None)), "Quit");
        assert_eq!(quit_label(&View { server: Some("nas".into()), ..running(Some(CLAIMING)) }), "Quit", "it goes on without this computer");
    }

    #[test]
    fn the_menu_says_why_a_store_needs_the_user() {
        let status = |values: &[(&str, Value)], waiting: &[(&str, &str)]| {
            let view = view(&storage(values), None, waiting, &OWN);
            assert!(view.needs_user);
            assert_eq!(view.status[1], NEXT);
            view.status[2..].to_vec()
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
        let asked = view(&storage, None, &[], &OWN);
        assert_eq!(asked.status, ["No run yet", NEXT, "Prime Gaming needs your Epic account linked at Amazon"]);
        assert!(asked.needs_link && asked.needs_user);
        storage.set(link::LINK_PAGE_KEY, Value::Null).unwrap();
        let linked = view(&storage, None, &[], &OWN);
        assert!(!linked.needs_link && !linked.needs_user);
    }

    #[test]
    fn while_games_are_only_listed_a_store_needs_a_sign_in_only_for_a_claim_from_its_card() {
        const DAY_MS: u64 = 24 * 60 * 60_000;
        let at = attempts::parse_utc("2026-12-28T10:00:00.000Z").unwrap();
        let mut storage = storage(&[("local:epicLoggedIn", json!(false)), ("local:steamLoggedIn", json!(false)), ("local:listOnly", json!(true))]);
        assert_eq!(signed_out_at(&storage, at), [""; 0]);
        storage.set("local:cardClaimAt", json!({ "Steam": "2026-12-28T09:00:00.000Z", "Epic Games": "yesterday" })).unwrap();
        assert_eq!(signed_out_at(&storage, at), ["Steam"]);
        assert_eq!(signed_out_at(&storage, at + DAY_MS), [""; 0], "that was a day ago");
        storage.set("local:listOnly", json!(false)).unwrap();
        assert_eq!(signed_out_at(&storage, at), ["Epic Games", "Steam"]);
    }

    #[test]
    fn signed_out_is_said_during_a_run_once_it_told_a_problem() {
        let mut storage = storage(&[("local:epicLoggedIn", json!(false))]);
        assert!(view(&storage, None, &[], &OWN).needs_user);
        storage.set(BADGE_KEY, json!("…")).unwrap();
        let busy = view(&storage, Some(CLAIMING), &[], &OWN);
        assert_eq!(busy.status, ["Checking the stores…"]);
        assert_eq!(busy.signed_in[0], Some(false));
        assert!(!busy.needs_user);
        storage.set(BADGE_KEY, json!("!")).unwrap();
        let told = view(&storage, Some(CLAIMING), &[], &OWN);
        assert_eq!(told.status, ["Checking the stores…", "Signed out, choose Sign in: Epic Games"]);
        assert!(told.needs_user);
    }

    #[test]
    fn an_older_menus_item_means_the_same_game() {
        let mut pending = Pending::default();
        for key in ["p/a", "p/b", "p/c"] {
            pending.needs_user(key, "A game", None, true, NOW);
        }
        let page = "https://store.epicgames.com/en-US/p/b";
        pending.settle("p/a");
        assert!(is_waiting(&pending, page), "though it is another place in the list now");
        pending.settle("p/b");
        assert!(!is_waiting(&pending, page));
        assert!(!is_waiting(&pending, "https://www.example.com/") && !is_waiting(&pending, ""));
    }

    #[test]
    fn a_game_that_waits_can_be_claimed_while_the_run_has_its_page_open() {
        let storage = storage(&[(course::RUN_KEY, json!({ "startedAt": NOW, "waits": "p/b" }))]);
        let (page, other) = (epic_page("p/b"), epic_page("p/a"));
        let waiting = view(&storage, Some(CLAIMING), &[("p/a", "A"), ("p/b", "B")], &OWN);
        assert!(waiting.is_busy && waiting.can_claim(&page) && !waiting.can_claim(&other));
        let killed = view(&storage, None, &[("p/b", "B")], &OWN);
        assert_eq!(killed.open_claim, None, "the run is gone, and has yet to be tidied up after");
        assert!(killed.can_claim(&page));
        assert!(!view(&storage, Some(crate::tray::SIGN_IN), &[("p/b", "B")], &OWN).can_claim(&page));
    }

    #[test]
    fn a_game_that_waits_is_left_out_while_epic_is_switched_off() {
        let mut pending = Pending::default();
        pending.needs_user("p/b", "B", None, true, NOW);
        pending.missed.insert("p/a".into(), ("A".into(), NOW));
        let left = |values: &[(&str, Value)]| {
            let again = serde_json::from_value(json!(pending)).unwrap();
            of_a_store_that_is_on(again, &storage(values))
        };
        assert_eq!(left(&[]).as_ref(), Some(&pending), "Epic is on by default");
        assert_eq!(left(&[("local:epicCheck", json!(true))]).as_ref(), Some(&pending));
        assert_eq!(left(&[("local:epicCheck", json!(false))]), None);
    }

    #[test]
    fn the_menu_is_busy_with_what_an_earlier_lootnap_left_running() {
        let view = view(&storage(&[("local:epicLoggedIn", json!(false))]), Some(crate::tray::ELSEWHERE), &[], &OWN);
        assert_eq!(view.status, ["Still busy with something from before…"]);
        assert!(view.is_busy && !view.needs_user, "it may be renewing the sign-in");
        assert!(!view.is_claiming, "nobody knows whether it claims");
    }

    #[test]
    fn the_icon_has_beside_it_what_the_extensions_icon_has() {
        let shown = |values: &[(&str, Value)], running: Option<&str>| {
            let view = view(&storage(values), running, &[], &OWN);
            (view.mark().to_string(), view.tooltip())
        };
        let badge = |text: &str| (BADGE_KEY, json!(text));
        let is = |mark: &str, tooltip: &str| (mark.to_string(), tooltip.to_string());
        assert_eq!(shown(&[], None), is("", "Lootnap"));
        assert_eq!(shown(&[badge("✓")], None), is("", "Lootnap"));
        assert_eq!(shown(&[badge("")], None), is("", "Lootnap"), "the window was opened");
        assert_eq!(shown(&[badge("!")], None), is("!", "Lootnap: needs you"));
        let claimed = [badge("2"), ("local:counter", json!(7)), ("local:badgeSeenCounter", json!(5))];
        assert_eq!(shown(&claimed, None), is("2", "Lootnap: 2 claimed"));
        let old = [badge("2"), ("local:counter", json!([1, 1]))];
        assert_eq!(shown(&old, None), is("2", "Lootnap: 2 claimed"));
        let listed = [badge("3"), ("local:counter", json!(5)), ("local:badgeSeenCounter", json!(5))];
        assert_eq!(shown(&listed, None), is("3", "Lootnap: 3 games to claim"));
        assert_eq!(shown(&[badge("1")], None), is("1", "Lootnap: 1 game to claim"));
        assert_eq!(shown(&[badge("…")], Some(CLAIMING)), is("…", "Lootnap: checking the stores"));
        assert_eq!(shown(&[badge("…")], None), is("", "Lootnap"), "left by a run that was cut off");
        let waits = view(&storage(&claimed), None, &[("p/a", "A")], &OWN);
        assert_eq!((waits.mark(), waits.tooltip().as_str()), ("!", "Lootnap: needs you"), "that comes first");
        let source = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/runResult.ts");
        assert!(source.contains("text: \"✓\"") && source.contains("BADGE_SEEN_COUNTER_KEY = \"badgeSeenCounter\""));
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
        assert_eq!(games_with_codes(&storage), ["A", "B"]);
        assert!(has_code(&storage, "https://www.gog.com/redeem/X-1"));
        for page in ["https://www.gog.com/redeem/X-2", "file:///etc/passwd", ""] {
            assert!(!has_code(&storage, page), "{page}");
        }
        let view = view(&storage, None, &[], &OWN);
        assert_eq!(view.status[2], "A code waits for you, see Codes to redeem yourself");
        assert!(view.needs_user, "it expires");
        let codes = view.codes;
        assert_eq!(codes[0], ("A: X-1".into(), "https://www.gog.com/redeem/X-1".into()));
        assert_eq!(codes[1], ("B: open the page for the code".into(), String::new()));
        assert_eq!(codes.len(), 2);
    }
}
