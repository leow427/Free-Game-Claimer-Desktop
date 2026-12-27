//! What the log says of a sign-in's popup once it is gone, that of "Sign in with Google" for one: the site it was on last
//! and who closed it.

use std::collections::HashMap;

use tauri::Url;

use crate::attempts::Event;
use crate::upstream::{Store, UPSTREAM, https_host, store_host};

/// What the stores' sign-in pages offer besides a password. Any other site stays without its name in the log: an employer's
/// or a school's own sign-in page would say who the user is.
const SIGN_IN_SERVICES: [&str; 6] = [
    "accounts.google.com",
    "appleid.apple.com",
    "www.facebook.com",
    "login.live.com",
    "my.account.sony.com",
    "accounts.nintendo.com",
];

pub enum Step {
    Opened,
    /// A page is in it.
    At(Url),
    /// The user clicked its close button.
    CloseAsked,
    Gone,
}

#[derive(Default)]
struct Popup {
    site: Option<String>,
    is_closed_by_user: bool,
}

impl Popup {
    fn closed(self, is_over: bool) -> Event {
        let by = match self.is_closed_by_user {
            true => "user",
            false if is_over => "window",
            false => "page",
        };
        Event::PopupClosed { site: self.site, by }
    }
}

/// By the label of its window.
#[derive(Default)]
pub struct Popups(HashMap<String, Popup>);

impl Popups {
    /// Gives the log's line once the popup is gone. `is_over`: the window that opened it is closing.
    pub fn note(&mut self, label: String, step: Step, is_over: bool) -> Option<Event> {
        if let Step::Gone = step {
            return self.0.remove(&label).map(|popup| popup.closed(is_over));
        }
        let popup = self.0.entry(label).or_default();
        match step {
            Step::At(url) => popup.site = name(&url).or(popup.site.take()),
            Step::CloseAsked => popup.is_closed_by_user = true,
            Step::Opened | Step::Gone => {}
        }
        None
    }

    /// The lines of those still open when the window that opened them ends.
    pub fn rest(&mut self) -> Vec<Event> {
        self.0.drain().map(|(_, popup)| popup.closed(true)).collect()
    }
}

/// None for the empty page a popup starts with.
fn name(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    // Epic's sign-in page is on none of the hosts upstream's scripts run on.
    let has_sign_in = |store: &Store| Url::parse(&store.login_url).is_ok_and(|page| page.host_str() == Some(host));
    let is_known = SIGN_IN_SERVICES.contains(&host) || store_host(url.as_str()).is_some() || UPSTREAM.stores.iter().any(has_sign_in);
    Some(if is_known && https_host(url).is_some() { host } else { "(other)" }.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOGLE: &str = "https://accounts.google.com/v3/signin/identifier?login_hint=someone";
    const EPIC: &str = "https://www.epicgames.com/id/callback?code=secret";

    fn at(address: &str) -> Step {
        Step::At(Url::parse(address).unwrap())
    }

    fn closed(site: Option<&str>, by: &'static str) -> Option<Event> {
        Some(Event::PopupClosed { site: site.map(String::from), by })
    }

    /// The line for a popup that went through `steps`.
    fn line(steps: impl IntoIterator<Item = Step>, is_over: bool) -> Option<Event> {
        let mut popups = Popups::default();
        for step in [Step::Opened].into_iter().chain(steps) {
            assert_eq!(popups.note("popup-0".into(), step, false), None, "it is still open");
        }
        popups.note("popup-0".into(), Step::Gone, is_over)
    }

    #[test]
    fn the_log_says_where_a_popup_ended_and_who_closed_it() {
        assert_eq!(line([at(GOOGLE), at(EPIC)], false), closed(Some("www.epicgames.com"), "page"));
        assert_eq!(line([at(GOOGLE), Step::CloseAsked], false), closed(Some("accounts.google.com"), "user"));
        assert_eq!(line([at(GOOGLE)], true), closed(Some("accounts.google.com"), "window"), "the store's window took it along");
        assert_eq!(line([at(GOOGLE), Step::CloseAsked], true), closed(Some("accounts.google.com"), "user"), "before that");
        assert_eq!(line([at("about:blank"), Step::CloseAsked], false), closed(None, "user"), "it stayed empty");
    }

    #[test]
    fn a_site_that_could_say_who_the_user_is_goes_without_its_name() {
        for address in ["https://login.some-school.example/", "http://accounts.google.com/", "https://someone@accounts.google.com/"] {
            assert_eq!(line([at(GOOGLE), at(address)], false), closed(Some("(other)"), "page"), "{address}");
        }
    }

    #[test]
    fn popups_still_open_at_the_end_get_their_line_too() {
        let mut popups = Popups::default();
        popups.note("popup-0".into(), Step::Opened, false);
        popups.note("popup-1".into(), Step::Opened, false);
        popups.note("popup-1".into(), at(GOOGLE), false);
        assert_eq!(popups.note("popup-0".into(), Step::Gone, false), closed(None, "page"));
        assert_eq!(popups.rest(), Vec::from_iter(closed(Some("accounts.google.com"), "window")));
        assert_eq!(popups.rest(), [], "each once");
    }
}
