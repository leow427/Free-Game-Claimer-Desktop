//! The tray of a computer that is connected to a server (docs/server.md): it starts no claim, asks the server how it is doing, and says
//! what that one has to say.

use std::io::{self, ErrorKind};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::menu::{self, View, ago};
use super::queue::Queue;
use super::{ACTIVE_KEY, TITLE, Tray, open_in_browser};
use crate::news::News;
use crate::notify::{self, Notice};
use crate::server::{self, Client, Connection, Status, Trouble, Watch};
use crate::upstream::store_host;
use crate::window::Word;

/// Questions without an answer, one every half a minute (INTERVAL in src/server/watch.rs), until the menu says that the server is away.
const MISSES_SHOWN: u32 = 3;
/// So old, the last answer says nothing of now: this computer slept.
const STALE_MS: u64 = 2 * 60_000;
/// Until the user gets a notification: 12 hours of them.
const MISSES_TOLD: u32 = 12 * 60 * 2;
/// Between two times that a count of them is stored: a computer that is on for some hours a day has to get there too.
const MISSES_STORED: u32 = 20;
/// Older notifications of the server's say nothing that still holds.
const NEWS_MS: u64 = 24 * 60 * 60_000;
/// A store's window that waits for the user is closed by then: upstream gives a captcha 10 minutes.
const CALL_MS: u64 = 15 * 60_000;
const MAX_NEWS: usize = 3;
/// The end of what a claim run says when it brings a store's window forward (src/claim/store_pages.rs).
const CALL: &str = "Do it on Lootnap's page.";

/// What the tray keeps of its server over its own restarts.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    /// `Server::id`.
    of: String,
    heard_at: Option<u64>,
    /// Questions since then that got no answer.
    misses: u32,
    is_told: bool,
    /// The time of its newest notification that this computer knows of.
    seen: Option<u64>,
}

impl Memory {
    fn of(id: String) -> Memory {
        Memory { of: id, ..Memory::default() }
    }

    /// Gives what this computer has yet to show. What came before the two were connected is not news.
    fn hear(&mut self, status: &Status, now: u64) -> Vec<Notice> {
        *self = Memory { heard_at: Some(now), misses: 0, is_told: false, ..std::mem::take(self) };
        let newest = status.news.last().map_or(0, |news| news.at);
        let Some(seen) = self.seen.replace(newest) else {
            return Vec::new();
        };
        let is_new = |at: u64| at > seen && at + NEWS_MS > status.now;
        let still_holds = |news: &&News| is_new(news.at) && !is_over(news, status);
        let new: Vec<Notice> =
            status.news.iter().filter(still_holds).map(|news| Notice::new(&news.title, notify::on_a_computer(&news.body))).collect();
        new.into_iter().rev().take(MAX_NEWS).rev().collect()
    }

    fn miss(&mut self) {
        self.misses = self.misses.saturating_add(1);
    }

    /// A time ahead of now means that the clock was set back.
    fn is_stale(&self, now: u64) -> bool {
        self.heard_at.is_some_and(|at| now.saturating_sub(at) > STALE_MS)
    }

    fn is_lost(&self) -> bool {
        self.misses >= MISSES_SHOWN
    }

    /// `trouble`: why the server did not answer the last time. A removal is final, and the server's own word. Anything else may pass, or
    /// be some other network's: a laptop meets a stranger at the server's address there.
    fn notice(&self, trouble: Option<&Trouble>) -> Option<Notice> {
        let trouble = trouble.filter(|trouble| match trouble {
            Trouble::Removed => true,
            Trouble::Offline => false,
            _ => self.misses >= MISSES_TOLD,
        })?;
        (!self.is_told).then(|| lost_notice(trouble))
    }

    /// Whether what `before` it was has to be stored anew. Not each time that the server answers.
    fn is_worth_storing(&self, before: &Memory) -> bool {
        (&self.of, self.seen, self.is_told) != (&before.of, before.seen, before.is_told)
            || self.misses != before.misses && (self.misses < 2 || self.misses.is_multiple_of(MISSES_STORED))
    }
}

/// Whether what the server asked the user for is no longer needed. Its menu, which comes with the news, says what still is.
fn is_over(news: &News, status: &Status) -> bool {
    let menu = &status.menu;
    // The menu may be a moment behind the news.
    if news.at + CALL_MS > status.now {
        return false;
    }
    // Empty until its icon's part has looked at the stores.
    let has_looked = !menu.signed_in.is_empty();
    let is_signed_in = news.title.starts_with("Sign in to ") && !menu.signed_in.contains(&Some(false));
    let is_settled = [" needs you", " games need you"].iter().any(|end| news.title.ends_with(end)) && menu.waiting.is_empty();
    news.body.ends_with(CALL) || has_looked && (is_signed_in || is_settled)
}

/// While there is one, this computer claims nothing.
pub struct Connected {
    connection: Connection,
    /// None: nobody knows whom to ask.
    watch: Option<Watch>,
    /// The last it said, since this start.
    status: Option<Status>,
    /// Why it did not answer the last time.
    trouble: Option<Trouble>,
    /// See `Memory::is_stale`, at the last look.
    was_stale: bool,
}

impl Connected {
    fn new(connection: Connection) -> Connected {
        let watch = match &connection {
            Connection::To(server) => Some(Watch::start(server.clone())),
            Connection::Damaged => None,
        };
        Connected { connection, watch, status: None, trouble: None, was_stale: false }
    }

    fn view(&self, memory: &Memory, start_at_login: Option<bool>, is_muted: bool, now: u64) -> View {
        let name = match &self.connection {
            Connection::To(server) => server.name(),
            Connection::Damaged => "your server".into(),
        };
        let nothing_claimed = "This computer claims nothing meanwhile";
        let own = View { start_at_login, is_muted, server: Some(name.clone()), is_unreadable: true, ..View::default() };
        let mut view = match (&self.connection, &self.trouble, &self.status) {
            (Connection::Damaged, ..) => {
                let status = vec!["The connection to your server is damaged. Disconnect, then connect again".into(), nothing_claimed.into()];
                View { status, needs_user: true, ..own }
            }
            (_, Some(Trouble::Removed), _) => {
                View { status: vec![Trouble::Removed.to_string(), nothing_claimed.into()], needs_user: true, ..own }
            }
            (_, Some(Trouble::Offline), _) => View { status: vec![Trouble::Offline.to_string()], ..own },
            (_, Some(trouble), _) if memory.is_lost() => {
                let heard = memory.heard_at.map(|at| format!("Last heard from it {}", ago(now, at)));
                let first = [format!("No connection to {name}"), trouble.to_string()];
                View { status: first.into_iter().chain(heard).chain([nothing_claimed.into()]).collect(), needs_user: true, ..own }
            }
            (.., Some(Status { menu, .. })) if !memory.is_stale(now) => View {
                status: [format!("Connected to {name}")].into_iter().chain(menu.status.iter().map(|line| with_servers_clock(line))).collect(),
                start_at_login,
                is_muted,
                server: own.server,
                ..menu.clone()
            },
            _ => View { status: vec![format!("Connecting to {name}…")], ..own },
        };
        if is_muted {
            view.status.push("Notifications are off, so Lootnap can't tell you when it needs you".into());
        }
        view
    }
}

impl Tray {
    /// The tick of a connected computer. False: it is none.
    pub(super) fn follow_server(&mut self, now: u64) -> bool {
        self.look_at_the_connection();
        let Some(connected) = &mut self.connected else {
            return false;
        };
        let before = self.settings.server.clone();
        let mut notices = Vec::new();
        for answer in connected.watch.iter().flat_map(Watch::answers) {
            connected.trouble = match answer {
                Ok(status) => {
                    notices.extend(self.settings.server.hear(&status, now));
                    connected.status = Some(status);
                    None
                }
                // It says nothing about the server.
                Err(Trouble::Offline) => Some(Trouble::Offline),
                Err(trouble) => {
                    self.settings.server.miss();
                    Some(trouble)
                }
            };
        }
        let is_stale = self.settings.server.is_stale(now);
        if is_stale && !connected.was_stale {
            connected.watch.iter().for_each(Watch::ask_again);
        }
        connected.was_stale = is_stale;
        let view = connected.view(&self.settings.server, self.start_at_login, self.are_notices_denied, now);
        let lost = self.settings.server.notice(connected.trouble.as_ref());
        for notice in notices {
            self.show_unasked(&notice);
        }
        if let Some(lost) = lost
            && notify::is_user_present()
        {
            self.settings.server.is_told = self.show_unasked(&lost);
        }
        if self.settings.server.is_worth_storing(&before) {
            self.save_settings();
        }
        self.update_window();
        self.update_lootnap(now);
        self.draw(view);
        true
    }

    /// The main window connects this computer, or `lootnap connect`.
    fn look_at_the_connection(&mut self) {
        let connection = server::connection(&self.data_dir);
        if self.connected.as_ref().map(|connected| &connected.connection) == connection.as_ref() {
            return;
        }
        // What was asked of this computer before. A claim that is going on ends by itself.
        self.queue = Queue::default();
        self.is_check_asked = false;
        if let Some(Connection::To(server)) = &connection
            && self.settings.server.of != server.id()
        {
            self.settings.server = Memory::of(server.id());
            self.save_settings();
        }
        self.connected = connection.map(Connected::new);
        self.shown = None;
        if let Some(window) = &mut self.window {
            window.tell(&Word::Connection);
            // What it was told is forgotten with the page it had.
            window.told = None;
        }
    }

    /// A click in the menu that means something else here. False: it does not.
    pub(super) fn click_connected(&mut self, id: &str) -> bool {
        let Some(connected) = &self.connected else {
            return false;
        };
        let menu = connected.status.as_ref().map(|status| &status.menu);
        match (id, &connected.connection) {
            (_, Connection::To(server)) if let Some(calls) = calls_for(id, menu) => {
                let (client, clicks) = (Client::new(server.clone()), self.clicks.clone());
                std::thread::spawn(move || {
                    let said = match calls.iter().try_for_each(|call| client.call(call).map(drop)) {
                        Ok(()) => String::new(),
                        Err(Trouble::Refused(_)) => "Your server is busy. Try again in a few minutes.".into(),
                        Err(trouble) => format!("{trouble}."),
                    };
                    let _ = clicks.send(format!("{SERVER_SAID}{said}"));
                });
                if opens_a_store(id) {
                    // The store's window comes up beside it.
                    self.open_window(Word::Store);
                }
            }
            ("disconnect", connection) => match server::disconnect(connection, &self.data_dir) {
                Err(error) if error.kind() != ErrorKind::NotFound => self.answer(&disconnect_failed(&error)),
                _ => {}
            },
            // Its own; the rest is about claims.
            (id, _) => match id.strip_prefix(SERVER_SAID) {
                Some("") => connected.watch.iter().for_each(Watch::ask_again),
                Some(text) => self.answer(text),
                None => match id.strip_prefix("code-") {
                    Some(page) if store_host(page).is_some() => open_in_browser(page),
                    Some(_) => {}
                    None => return !OWN_CLICKS.contains(&id),
                },
            },
        }
        self.shown = None;
        true
    }
}

/// The hour in that line is one of the server's clock.
fn with_servers_clock(line: &str) -> String {
    if line.starts_with("Next check at ") { format!("{line} (server's time)") } else { line.into() }
}

/// Those that mean the same here as without a server.
const OWN_CLICKS: [&str; 8] = ["open", "shown", menu::REPORT, "login", "login-on", "login-off", "notifications", super::MARK_AGAIN];

/// What the server is asked to do for a click in the menu. `menu`: its own, as last heard of. None: that click is about something else.
fn calls_for(id: &str, menu: Option<&View>) -> Option<Vec<Value>> {
    Some(match id {
        "claim" => vec![json!({ "op": "claim" })],
        "automatic" => {
            let is_on = !menu?.automatic;
            // The second has a check that is due start at once, as the page's switch does.
            vec![json!({ "op": "storageSet", "key": ACTIVE_KEY, "value": is_on }), json!({ "op": "updateActive" })]
        }
        id if menu?.offers(id) => vec![json!({ "op": "click", "id": id })],
        _ => return None,
    })
}

fn opens_a_store(id: &str) -> bool {
    id == "link-epic" || ["signin-", "visit-", "claim-", "code-"].iter().any(|start| id.starts_with(start))
}

/// What became of a click, from the thread that asked the server. Empty: it does it.
const SERVER_SAID: &str = "server-said ";

fn disconnect_failed(error: &io::Error) -> String {
    format!("This computer is still connected to your server: {error}.")
}

fn lost_notice(trouble: &Trouble) -> Notice {
    let nothing_claimed = "This computer claims nothing by itself";
    let (title, body) = match trouble {
        Trouble::Removed => {
            ("no longer has a server", format!("{} {trouble}. {nothing_claimed} until then.", notify::in_menu("Disconnect")))
        }
        Trouble::Away(_) => ("doesn't reach your server", format!("{} {nothing_claimed}. Is the server on?", notify::in_menu("See since when"))),
        _ => ("doesn't reach your server", format!("{} {trouble}. {nothing_claimed}.", notify::in_menu("See since when"))),
    };
    Notice::new(format!("{TITLE} {title}"), body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{self, Pending, Told};

    const NOW: u64 = 1_800_000_000_000;

    fn news(at: u64) -> News {
        News { at, title: "Lootnap".into(), body: at.to_string() }
    }

    fn status(times: &[u64]) -> Status {
        let menu = View { status: vec!["Last run".into()], ..View::default() };
        Status { now: NOW, news: times.iter().map(|at| news(*at)).collect(), menu, ..Status::default() }
    }

    fn bodies(notices: &[Notice]) -> Vec<&str> {
        notices.iter().map(|notice| notice.body.as_str()).collect()
    }

    #[test]
    fn the_servers_notifications_are_shown_once_and_only_what_came_since() {
        let mut memory = Memory::of("a".into());
        assert!(memory.hear(&status(&[NOW - 9]), NOW).is_empty(), "from before they were connected");
        assert!(memory.hear(&status(&[NOW - 9]), NOW).is_empty());
        assert_eq!(bodies(&memory.hear(&status(&[NOW - 9, NOW - 8]), NOW)), [(NOW - 8).to_string()]);
        assert!(memory.hear(&status(&[NOW - 9, NOW - 8]), NOW).is_empty());
        let many = [NOW - 7, NOW - 6, NOW - 5, NOW - 4];
        assert_eq!(bodies(&memory.hear(&status(&many), NOW)), many[1..].iter().map(u64::to_string).collect::<Vec<_>>());

        let mut memory = Memory::of("a".into());
        assert!(memory.hear(&status(&[]), NOW).is_empty());
        assert_eq!(memory.hear(&status(&[NOW - 1]), NOW).len(), 1, "the server's very first");
        let mut old = Memory { seen: Some(1), ..Memory::default() };
        assert!(old.hear(&status(&[NOW - NEWS_MS - 1]), NOW).is_empty(), "nobody was there to see it");
    }

    #[test]
    fn a_call_for_help_is_shown_only_while_it_may_hold() {
        assert!(include_str!("../claim/store_pages.rs").contains(CALL));
        let call = &format!("A: the store shows a captcha. {CALL}");
        let heard = |age_ms: u64, title: &str, body: &str, menu: &View| {
            let news = vec![News { at: NOW - age_ms, title: title.into(), body: body.into() }];
            let mut memory = Memory { seen: Some(1), ..Memory::default() };
            memory.hear(&Status { news, menu: menu.clone(), ..status(&[]) }, NOW).len()
        };
        let menu = |is_epic_in: bool, waiting: &[&str]| View {
            signed_in: vec![Some(is_epic_in), None],
            waiting: waiting.iter().map(|title| (title.to_string(), String::new())).collect(),
            ..View::default()
        };
        let (idle, minute) = (menu(true, &[]), 60_000);
        assert_eq!(heard(14 * minute, "Lootnap needs you", call, &idle), 1);
        assert_eq!(heard(15 * minute, "Lootnap needs you", call, &idle), 0, "its window is closed");
        assert_eq!(heard(600 * minute, "Lootnap", "Claimed: A.", &idle), 1, "that stays true");

        let mut told = Told::default();
        let sign_in = flow::signed_out_notice(&["Epic Games"], false, &mut told, true).unwrap();
        assert_eq!(heard(600 * minute, &sign_in.title, &sign_in.body, &menu(false, &[])), 1, "still so");
        assert_eq!(heard(600 * minute, &sign_in.title, &sign_in.body, &idle), 0, "signed in since");
        assert_eq!(heard(600 * minute, &sign_in.title, &sign_in.body, &View::default()), 1, "the server has not looked yet");
        assert_eq!(heard(minute, &sign_in.title, &sign_in.body, &idle), 1, "the menu may be behind");

        for games in [&["A"][..], &["A", "B"]] {
            let mut pending = Pending::default();
            for game in games {
                for _ in 0..3 {
                    pending.needs_user(game, game, None, true, NOW);
                }
            }
            let waits = flow::notice(Some(&pending), &mut told.clone(), true, NOW).unwrap();
            assert_eq!(heard(600 * minute, &waits.title, &waits.body, &menu(true, games)), 1, "still so");
            assert_eq!(heard(600 * minute, &waits.title, &waits.body, &idle), 0, "claimed since");
        }
    }

    #[test]
    fn a_server_that_is_silent_is_told_of_in_time_and_once_until_it_is_back() {
        let mut memory = Memory::of("a".into());
        memory.hear(&status(&[]), NOW);
        (1..MISSES_SHOWN).for_each(|_| memory.miss());
        assert!(!memory.is_lost(), "one lost answer is nothing");
        memory.miss();
        assert!(memory.is_lost());
        let stored = (0..100).filter(|_| {
            let before = memory.clone();
            memory.miss();
            memory.is_worth_storing(&before)
        });
        assert_eq!(stored.count(), 5);
        let before = Memory { is_told: true, ..memory.clone() };
        let mut after = before.clone();
        after.hear(&status(&[]), NOW);
        assert!(!after.is_lost() && !after.is_told && after.is_worth_storing(&before));
        let mut later = after.clone();
        later.hear(&status(&[]), NOW + 30_000);
        assert!(!later.is_worth_storing(&after), "nothing new");
    }

    fn connected(status: Option<Status>, trouble: Option<Trouble>) -> Connected {
        let server = serde_json::from_value(json!({ "host": "nas", "port": 5800, "key": "" })).unwrap();
        Connected { connection: Connection::To(server), watch: None, status, trouble, was_stale: false }
    }

    #[test]
    fn the_menu_says_how_the_server_is_doing_or_that_it_is_away() {
        let lost = Memory { misses: MISSES_SHOWN, heard_at: Some(NOW - 2 * 60 * 60_000), ..Memory::default() };
        let view = |connected: Connected, memory: &Memory| connected.view(memory, Some(true), false, NOW);
        let well = view(connected(Some(status(&[])), None), &Memory::default());
        assert_eq!(well.status, ["Connected to nas:5800", "Last run"]);
        assert!(!well.is_unreadable && !well.needs_user);
        assert_eq!(view(connected(None, None), &Memory::default()).status, ["Connecting to nas:5800…"]);

        let away = || Some(Trouble::Away("x".into()));
        let once = view(connected(Some(status(&[])), away()), &Memory { misses: 1, heard_at: Some(NOW - 60_000), ..Memory::default() });
        assert_eq!(once.status, ["Connected to nas:5800", "Last run"], "one lost answer is nothing");
        let gone = view(connected(Some(status(&[])), away()), &lost);
        let expected = ["No connection to nas:5800", "The server does not answer (x)", "Last heard from it 2 hours ago", "This computer claims nothing meanwhile"];
        assert_eq!(gone.status, expected);
        assert!(gone.needs_user && gone.is_unreadable);

        let offline = view(connected(None, Some(Trouble::Offline)), &lost);
        assert!(!offline.needs_user && offline.status == ["This computer is offline"]);
        assert!(view(connected(None, Some(Trouble::Removed)), &Memory::default()).needs_user);
        let damaged = Connected { connection: Connection::Damaged, watch: None, status: None, trouble: None, was_stale: false };
        assert!(damaged.view(&Memory::default(), None, true, NOW).status.len() == 3);
    }

    #[test]
    fn after_a_sleep_the_menu_does_not_say_what_the_server_said_before_it() {
        let shown = |heard_at: u64, misses: u32, trouble: Option<Trouble>| {
            let memory = Memory { heard_at: Some(heard_at), misses, ..Memory::default() };
            connected(Some(status(&[])), trouble).view(&memory, Some(true), false, NOW).status
        };
        let away = || Some(Trouble::Away("x".into()));
        let hours = 8 * 60 * 60_000;
        assert_eq!(shown(NOW - hours, 0, None), ["Connecting to nas:5800…"]);
        assert_eq!(shown(NOW - hours, 1, away()), ["Connecting to nas:5800…"], "the network is not back yet");
        assert_eq!(shown(NOW - hours, MISSES_SHOWN, away())[0], "No connection to nas:5800");
        for heard_at in [NOW - STALE_MS, NOW + hours] {
            assert_eq!(shown(heard_at, 0, None), ["Connected to nas:5800", "Last run"], "{heard_at}");
        }
    }

    #[test]
    fn an_hour_the_server_names_is_one_of_its_own_clock() {
        let menu = View { status: ["Last run", "Next check at 18:00"].map(String::from).into(), ..View::default() };
        let shown = connected(Some(Status { menu, ..status(&[]) }), None).view(&Memory::default(), Some(true), false, NOW);
        assert_eq!(shown.status, ["Connected to nas:5800", "Last run", "Next check at 18:00 (server's time)"]);
        assert_eq!(with_servers_clock("Next check in about 2 hours"), "Next check in about 2 hours");
    }

    #[test]
    fn the_menu_is_the_servers_but_for_what_is_of_this_computer() {
        let server = View { automatic: true, is_claiming: true, start_at_login: Some(false), is_muted: true, status: vec!["Last run".into()], ..View::default() };
        let heard = Status { menu: server.clone(), ..status(&[]) };
        let shown = connected(Some(heard), None).view(&Memory::default(), Some(true), false, NOW);
        let own = View { start_at_login: Some(true), is_muted: false, server: Some("nas:5800".into()), status: shown.status.clone(), ..server };
        assert_eq!(shown, own);
    }

    #[test]
    fn a_servers_notification_says_where_to_do_it_on_this_computer() {
        let said = notify::on_a_computer("Choose \"Claim A\" on Lootnap's page. The store wants to see that you're human.");
        assert!(said.starts_with("Choose \"Claim A\" in Lootnap's menu: ") && said.ends_with(". The store wants to see that you're human."), "{said}");
        assert_eq!(notify::on_a_computer("A: the store shows a captcha. Do it on Lootnap's page."), "A: the store shows a captcha. Open Lootnap to do it.");
        assert_eq!(notify::on_a_computer("Claimed: A."), "Claimed: A.");
    }

    #[test]
    fn the_server_does_what_its_menu_offers_and_nothing_else() {
        let page = "https://store.epicgames.com/p/a";
        let code = "https://www.gog.com/en/redeem?extRedeem=1";
        let menu = View { automatic: true, waiting: vec![("A".into(), page.into())], redeemable: vec![code.into()], ..View::default() };
        let calls = |id: &str| calls_for(id, Some(&menu));
        let click = |id: &str| Some(vec![json!({ "op": "click", "id": id })]);
        for id in ["signin-epic", "visit-steam", &format!("claim-{page}"), &format!("code-{code}")] {
            assert_eq!(calls(id), click(id));
            assert!(opens_a_store(id));
        }
        assert_eq!(calls("claim"), Some(vec![json!({ "op": "claim" })]));
        assert!(!opens_a_store("claim") && !opens_a_store("automatic"));
        assert_eq!(calls("automatic").unwrap()[0], json!({ "op": "storageSet", "key": "local:active", "value": false }));
        for id in ["claim-https://store.epicgames.com/p/b", "link-epic", "start-anew", "retry-epic", "check", "code-x", "disconnect"].iter().chain(&OWN_CLICKS) {
            assert_eq!(calls(id), None, "{id}");
        }
        assert!(calls_for("signin-epic", None).is_none() && calls_for("automatic", None).is_none(), "nothing heard of it yet");
        assert!(calls_for("claim", None).is_some());
    }

    #[test]
    fn the_user_is_told_what_the_trouble_is_and_of_a_removal_at_once() {
        let said = |misses: u32, trouble: Trouble| Memory { misses, ..Memory::default() }.notice(Some(&trouble)).map(|notice| notice.body);
        let removed = said(1, Trouble::Removed).unwrap();
        assert!(removed.starts_with("Disconnect in Lootnap's menu") && removed.contains("was removed on the server's page"), "{removed}");
        for passing in [Trouble::Away("x".into()), Trouble::Stranger, Trouble::NotLootnap(302)] {
            assert_eq!(said(MISSES_TOLD - 1, passing.clone()), None, "{passing}");
            let body = said(MISSES_TOLD, passing.clone()).unwrap();
            assert!(body.starts_with("See since when in Lootnap's menu") && !body.contains(".."), "{body}");
            assert_eq!(body.contains("Is the server on?"), matches!(passing, Trouble::Away(_)), "one that answers is on");
        }
        assert_eq!(said(MISSES_TOLD, Trouble::Offline), None);
        assert!(Memory { misses: MISSES_TOLD, ..Memory::default() }.notice(None).is_none(), "nobody has asked since the start");
        assert!(Memory { is_told: true, ..Memory::default() }.notice(Some(&Trouble::Removed)).is_none(), "once");
    }
}
