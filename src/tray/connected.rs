//! The tray of a computer that is connected to a server (docs/server.md): it starts no claim, asks the server how it is doing, and says
//! what that one has to say.

use std::io::{self, ErrorKind};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::menu::{View, ago};
use super::queue::Queue;
use super::{TITLE, Tray};
use crate::notify::{self, Notice};
use crate::server::{self, Client, Connection, Status, Trouble, Watch};
use crate::window::Word;

/// Questions without an answer, one every half a minute (INTERVAL in src/server/watch.rs), until the menu says that the server is away.
const MISSES_SHOWN: u32 = 3;
/// Until the user gets a notification: 12 hours of them.
const MISSES_TOLD: u32 = 12 * 60 * 2;
/// Between two times that a count of them is stored: a computer that is on for some hours a day has to get there too.
const MISSES_STORED: u32 = 20;
/// Older notifications of the server's say nothing that still holds.
const NEWS_MS: u64 = 24 * 60 * 60_000;
const MAX_NEWS: usize = 3;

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
        let new: Vec<Notice> = status.news.iter().filter(|news| is_new(news.at)).map(|news| Notice::new(&news.title, &news.body)).collect();
        new[new.len().saturating_sub(MAX_NEWS)..].iter().map(|news| Notice::new(&news.title, &news.body)).collect()
    }

    fn miss(&mut self) {
        self.misses = self.misses.saturating_add(1);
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

/// While there is one, this computer claims nothing.
pub struct Connected {
    connection: Connection,
    /// None: nobody knows whom to ask.
    watch: Option<Watch>,
    /// The last it said, since this start.
    status: Option<Status>,
    /// Why it did not answer the last time.
    trouble: Option<Trouble>,
}

impl Connected {
    fn new(connection: Connection) -> Connected {
        let watch = match &connection {
            Connection::To(server) => Some(Watch::start(server.clone())),
            Connection::Damaged => None,
        };
        Connected { connection, watch, status: None, trouble: None }
    }

    fn view(&self, memory: &Memory, start_at_login: Option<bool>, is_muted: bool, now: u64) -> View {
        let name = match &self.connection {
            Connection::To(server) => server.name(),
            Connection::Damaged => "your server".into(),
        };
        let nothing_claimed = "This computer claims nothing meanwhile";
        let own = View { start_at_login, is_muted, server: Some(name.clone()), ..View::default() };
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
            (.., Some(Status { menu, .. })) => View {
                status: [format!("Connected to {name}")].into_iter().chain(menu.status.iter().cloned()).collect(),
                needs_user: menu.needs_user,
                is_busy: menu.is_busy,
                is_reachable: !menu.is_unreadable,
                ..own
            },
            (.., None) => View { status: vec![format!("Connecting to {name}…")], ..own },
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
        // It shows the other Lootnap.
        if self.close_window() {
            self.open_window(Word::Show);
        }
    }

    /// Whether there was one.
    fn close_window(&mut self) -> bool {
        self.window.take().is_some_and(|mut window| {
            // The end of its input closes it.
            drop(window.process.stdin.take());
            std::thread::spawn(move || window.process.wait());
            true
        })
    }

    /// A click in the menu that means something else here. False: it does not.
    pub(super) fn click_connected(&mut self, id: &str) -> bool {
        let Some(connected) = &self.connected else {
            return false;
        };
        match (id, &connected.connection) {
            ("claim", Connection::To(server)) => {
                let (client, clicks) = (Client::new(server.clone()), self.clicks.clone());
                std::thread::spawn(move || {
                    let said = match client.call(&json!({ "op": "claim" })) {
                        Ok(_) => String::new(),
                        Err(Trouble::Refused(_)) => "Your server is busy. Try again in a few minutes.".into(),
                        Err(trouble) => format!("{trouble}."),
                    };
                    let _ = clicks.send(format!("{SERVER_SAID}{said}"));
                });
            }
            ("disconnect", connection) => match server::disconnect(connection, &self.data_dir) {
                Err(error) if error.kind() != ErrorKind::NotFound => self.answer(&disconnect_failed(&error)),
                _ => {}
            },
            // Its own; the rest is about claims.
            (id, _) => match id.strip_prefix(SERVER_SAID) {
                Some("") => connected.watch.iter().for_each(Watch::ask_again),
                Some(text) => self.answer(text),
                None => return !["open", "shown", "login", "notifications", super::MARK_AGAIN].contains(&id),
            },
        }
        self.shown = None;
        true
    }
}

/// What became of "Claim now", from the thread that asked the server. Empty: it claims.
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
    use crate::news::News;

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
        Connected { connection: Connection::To(server), watch: None, status, trouble }
    }

    #[test]
    fn the_menu_says_how_the_server_is_doing_or_that_it_is_away() {
        let lost = Memory { misses: MISSES_SHOWN, heard_at: Some(NOW - 2 * 60 * 60_000), ..Memory::default() };
        let view = |connected: Connected, memory: &Memory| connected.view(memory, Some(true), false, NOW);
        let well = view(connected(Some(status(&[])), None), &Memory::default());
        assert_eq!(well.status, ["Connected to nas:5800", "Last run"]);
        assert!(well.is_reachable && !well.needs_user);
        assert_eq!(view(connected(None, None), &Memory::default()).status, ["Connecting to nas:5800…"]);

        let away = || Some(Trouble::Away("x".into()));
        let once = view(connected(Some(status(&[])), away()), &Memory { misses: 1, ..lost.clone() });
        assert_eq!(once.status, ["Connected to nas:5800", "Last run"], "one lost answer is nothing");
        let gone = view(connected(Some(status(&[])), away()), &lost);
        let expected = ["No connection to nas:5800", "The server does not answer (x)", "Last heard from it 2 hours ago", "This computer claims nothing meanwhile"];
        assert_eq!(gone.status, expected);
        assert!(gone.needs_user && !gone.is_reachable);

        let offline = view(connected(None, Some(Trouble::Offline)), &lost);
        assert!(!offline.needs_user && offline.status == ["This computer is offline"]);
        assert!(view(connected(None, Some(Trouble::Removed)), &Memory::default()).needs_user);
        let damaged = Connected { connection: Connection::Damaged, watch: None, status: None, trouble: None };
        assert!(damaged.view(&Memory::default(), None, true, NOW).status.len() == 3);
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
