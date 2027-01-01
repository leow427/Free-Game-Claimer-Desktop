//! A checkout the owner makes by hand in the sign-in window: the page's state as the probe (probe.js) reads it, and the
//! attempts told from a sequence of those states.

use serde::{Deserialize, Serialize};
use tauri::Url;

use super::{EPIC, Event, Mode, Outcome, format_utc};

/// How long a closed checkout gets to show a claim ("In Library" can follow the frame closing).
const CHECKOUT_GONE_GRACE_MS: u64 = 15_000;

/// Several times what the probe sends.
const MAX_PROBE_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageState {
    pub origin: String,
    pub path: String,
    /// `None`: Epic's header has not said yet, or this is no store page.
    pub signed_in: Option<bool>,
    pub security_check: bool,
    pub captcha: bool,
    pub checkout_path: Option<String>,
    /// "free" or "paid", as the checkout's order button says.
    pub order: Option<String>,
    /// "confirmed" or "launcher prompt".
    pub done: Option<String>,
    /// Buy buttons reading "In Library".
    pub owned: u32,
}

#[derive(Debug, Deserialize)]
pub struct Probe {
    #[serde(flatten)]
    pub page: PageState,
    pub user_agent: String,
}

/// The probe returns a JSON string, which the webview hands over JSON-encoded once more. It runs in the page's own
/// world, so the page can change what it returns: only what probe.js can send is taken.
pub fn parse_probe(raw: &str) -> Option<Probe> {
    if raw.len() > MAX_PROBE_BYTES {
        return None;
    }
    let json: String = serde_json::from_str(raw).ok()?;
    let probe: Probe = serde_json::from_str(&json).ok()?;
    let page = &probe.page;
    let is_path = |path: &str| path.starts_with('/') && !path.contains(['?', '#', '@']);
    let is_known = is_page_origin(&page.origin)
        && (page.path == "(other)" || is_path(&page.path))
        && page.checkout_path.as_deref().is_none_or(is_path)
        && matches!(page.order.as_deref(), None | Some("free" | "paid"))
        && matches!(page.done.as_deref(), None | Some("confirmed" | "launcher prompt"));
    is_known.then_some(probe)
}

/// `location.origin`, which is "null" on about:blank.
fn is_page_origin(origin: &str) -> bool {
    let is_bare = |url: Url| ["http", "https"].contains(&url.scheme()) && url.origin().ascii_serialization() == origin;
    origin == "null" || Url::parse(origin).is_ok_and(is_bare)
}

struct Attempt {
    checkout_at: String,
    /// The `place` its checkout was opened from.
    page_path: String,
    owned_at_start: u32,
    captcha: bool,
    captcha_up: bool,
    captcha_passed: bool,
    checkout_gone_at: Option<u64>,
}

#[derive(Default)]
pub struct Tracker {
    last: Option<PageState>,
    /// The path of the page, or of the one before it when the page is itself the checkout. It alone tells which game a
    /// checkout is for: the checkout's own path names none, and changes on its way through a language and its steps.
    place: String,
    attempt: Option<Attempt>,
    /// The `place` of a claimed checkout that is still on screen.
    claimed_at: Option<String>,
}

impl Tracker {
    pub fn observe(&mut self, page: PageState, now_ms: u64) -> Vec<Event> {
        let mut events = Vec::new();
        if self.last.as_ref() != Some(&page) {
            events.push(Event::Page(page.clone()));
        }
        let owned_before = self.last.as_ref().map_or(page.owned, |last| last.owned);
        if page.checkout_path.as_ref() != Some(&page.path) {
            self.place = page.path.clone();
        }
        if page.checkout_path.is_none() {
            self.claimed_at = None;
        }

        // The first one was closed, and its page left.
        if page.checkout_path.is_some() && self.attempt.as_ref().is_some_and(|attempt| attempt.page_path != self.place) {
            events.push(self.end(Outcome::Unknown, None));
        }
        if self.attempt.is_none()
            && self.claimed_at.as_ref() != Some(&self.place)
            && let Some(path) = &page.checkout_path
        {
            self.attempt = Some(Attempt {
                checkout_at: format_utc(now_ms),
                page_path: self.place.clone(),
                owned_at_start: owned_before,
                captcha: false,
                captcha_up: false,
                captcha_passed: false,
                checkout_gone_at: None,
            });
            events.push(Event::CheckoutStarted { mode: Mode::Manual, dry_run: false, store: EPIC.into(), path: path.clone() });
        }

        if let Some(attempt) = &mut self.attempt {
            if page.captcha && !attempt.captcha_up {
                attempt.captcha = true;
                attempt.captcha_up = true;
                attempt.captcha_passed = false;
                events.push(Event::CaptchaShown);
            } else if !page.captcha && attempt.captcha_up {
                attempt.captcha_up = false;
                // Gone with the checkout still there means solved; gone with it means the checkout was closed.
                attempt.captcha_passed = page.checkout_path.is_some() || page.done.is_some();
                events.push(Event::CaptchaCleared);
            }

            let is_owned = self.place == attempt.page_path && page.owned > attempt.owned_at_start;
            let claimed_by = page.done.clone().or_else(|| is_owned.then(|| "In Library".to_string()));
            if let Some(claimed_by) = claimed_by {
                // Also when it went with the checkout, which looked like a checkout that was closed.
                attempt.captcha_passed = attempt.captcha;
                self.claimed_at = page.checkout_path.is_some().then(|| self.place.clone());
                events.push(self.end(Outcome::Claimed, Some(claimed_by)));
            } else if page.checkout_path.is_some() {
                attempt.checkout_gone_at = None;
            } else {
                let gone_at = *attempt.checkout_gone_at.get_or_insert(now_ms);
                if now_ms.saturating_sub(gone_at) >= CHECKOUT_GONE_GRACE_MS {
                    let outcome = if page.path == attempt.page_path {
                        Outcome::Abandoned
                    } else {
                        Outcome::Unknown
                    };
                    events.push(self.end(outcome, None));
                }
            }
        }

        self.last = Some(page);
        events
    }

    /// The window closed or the app quit: an open attempt ends unknown.
    pub fn close(&mut self) -> Vec<Event> {
        let ended = self.attempt.is_some().then(|| self.end(Outcome::Unknown, None));
        *self = Tracker::default();
        ended.into_iter().collect()
    }

    fn end(&mut self, outcome: Outcome, claimed_by: Option<String>) -> Event {
        let attempt = self.attempt.take().expect("an attempt is open");
        Event::AttemptEnded {
            mode: Mode::Manual,
            dry_run: false,
            store: EPIC.into(),
            checkout_at: attempt.checkout_at,
            captcha: attempt.captcha,
            captcha_passed: attempt.captcha_passed,
            outcome,
            claimed_by,
            report: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn product_page() -> PageState {
        PageState {
            origin: "https://store.epicgames.com".into(),
            path: "/en-US/p/some-game".into(),
            signed_in: Some(true),
            security_check: false,
            captcha: false,
            checkout_path: None,
            order: None,
            done: None,
            owned: 0,
        }
    }

    fn in_checkout(page: &PageState) -> PageState {
        PageState {
            checkout_path: Some("/purchase".into()),
            order: Some("free".into()),
            ..page.clone()
        }
    }

    fn ended(events: &[Event]) -> Option<&Event> {
        events.iter().find(|event| matches!(event, Event::AttemptEnded { .. }))
    }

    #[test]
    fn page_state_is_logged_only_when_it_changes() {
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(product_page(), 0), vec![Event::Page(product_page())]);
        assert!(tracker.observe(product_page(), 1000).is_empty());
    }

    #[test]
    fn claim_without_captcha_ends_claimed_by_in_library() {
        let mut tracker = Tracker::default();
        let page = product_page();
        tracker.observe(page.clone(), 0);
        let started = tracker.observe(in_checkout(&page), 1000);
        assert!(started.contains(&Event::CheckoutStarted { mode: Mode::Manual, dry_run: false, store: EPIC.into(), path: "/purchase".into() }));
        let events = tracker.observe(PageState { owned: 1, ..page }, 2000);
        assert_eq!(
            ended(&events),
            Some(&Event::AttemptEnded {
                mode: Mode::Manual,
                dry_run: false,
                store: EPIC.into(),
                checkout_at: format_utc(1000),
                captcha: false,
                captcha_passed: false,
                outcome: Outcome::Claimed,
                claimed_by: Some("In Library".into()),
                report: None,
            })
        );
    }

    #[test]
    fn captcha_solved_then_confirmed_counts_as_passed() {
        let mut tracker = Tracker::default();
        let page = product_page();
        let checkout = in_checkout(&page);
        tracker.observe(page.clone(), 0);
        tracker.observe(checkout.clone(), 1000);
        let shown = tracker.observe(PageState { captcha: true, ..checkout.clone() }, 2000);
        assert!(shown.contains(&Event::CaptchaShown));
        let cleared = tracker.observe(checkout.clone(), 3000);
        assert!(cleared.contains(&Event::CaptchaCleared));
        let events = tracker.observe(PageState { done: Some("confirmed".into()), ..checkout }, 4000);
        assert!(matches!(
            ended(&events),
            Some(Event::AttemptEnded { captcha: true, captcha_passed: true, outcome: Outcome::Claimed, .. })
        ));
    }

    #[test]
    fn checkout_closed_under_captcha_is_abandoned_after_the_grace() {
        let mut tracker = Tracker::default();
        let page = product_page();
        tracker.observe(page.clone(), 0);
        tracker.observe(PageState { captcha: true, ..in_checkout(&page) }, 1000);
        assert!(ended(&tracker.observe(page.clone(), 2000)).is_none());
        let events = tracker.observe(page, 2000 + CHECKOUT_GONE_GRACE_MS);
        assert!(matches!(
            ended(&events),
            Some(Event::AttemptEnded { captcha: true, captcha_passed: false, outcome: Outcome::Abandoned, .. })
        ));
    }

    #[test]
    fn checkout_closed_then_page_left_is_unknown() {
        let mut tracker = Tracker::default();
        let page = product_page();
        tracker.observe(page.clone(), 0);
        tracker.observe(in_checkout(&page), 1000);
        let elsewhere = PageState { path: "/en-US/free-games".into(), ..page };
        tracker.observe(elsewhere.clone(), 2000);
        let events = tracker.observe(elsewhere, 2000 + CHECKOUT_GONE_GRACE_MS);
        assert!(matches!(ended(&events), Some(Event::AttemptEnded { outcome: Outcome::Unknown, .. })));
    }

    /// What the readings, one a second, were taken for.
    fn told(readings: &[PageState]) -> Vec<Event> {
        let mut tracker = Tracker::default();
        let events = readings.iter().zip(0..).flat_map(|(page, second): (_, u64)| tracker.observe(page.clone(), second * 1000));
        events.filter(|event| matches!(event, Event::CheckoutStarted { .. } | Event::AttemptEnded { .. })).collect()
    }

    #[test]
    fn a_claimed_checkout_counts_once_until_it_is_gone_or_another_is_there() {
        let page = product_page();
        let confirmed = PageState { done: Some("confirmed".into()), ..in_checkout(&page) };
        let owned = PageState { owned: 1, ..in_checkout(&page) };
        assert_eq!(told(&[page.clone(), in_checkout(&page), owned.clone(), owned]).len(), 2, "claimed by \"In Library\"");
        assert_eq!(told(&[confirmed.clone(), confirmed.clone(), page, confirmed.clone()]).len(), 4, "it was gone");
        let next = PageState { path: "/en-US/p/next-game".into(), done: None, ..confirmed.clone() };
        assert_eq!(told(&[confirmed.clone(), confirmed, next]).len(), 3, "another one");
    }

    #[test]
    fn a_checkout_on_another_page_within_the_grace_is_one_of_its_own() {
        let page = product_page();
        let next = PageState { path: "/en-US/p/next-game".into(), ..page.clone() };
        let claimed = PageState { owned: 1, ..next.clone() };
        let events = told(&[page.clone(), in_checkout(&page), page.clone(), next.clone(), in_checkout(&next), claimed]);
        let [Event::CheckoutStarted { .. }, first, Event::CheckoutStarted { .. }, second] = events.as_slice() else {
            panic!("{events:?}");
        };
        let is_end = |event: &Event, how, at| {
            matches!(event, Event::AttemptEnded { outcome, checkout_at, .. } if *outcome == how && *checkout_at == format_utc(at))
        };
        assert!(is_end(first, Outcome::Unknown, 1000));
        assert!(is_end(second, Outcome::Claimed, 4000));
    }

    #[test]
    fn a_checkout_that_comes_back_on_its_page_is_still_the_first() {
        let page = product_page();
        let other_path = PageState { checkout_path: Some("/en-US/purchase".into()), ..in_checkout(&page) };
        let events = told(&[page.clone(), in_checkout(&page), page.clone(), other_path, PageState { owned: 1, ..page }]);
        assert!(matches!(events.as_slice(), [_, Event::AttemptEnded { outcome: Outcome::Claimed, .. }]));
    }

    #[test]
    fn the_page_of_another_game_the_user_owns_is_no_claim() {
        let page = product_page();
        let owned = PageState { path: "/en-US/p/owned-game".into(), owned: 1, ..page.clone() };
        let mut readings = vec![page.clone(), in_checkout(&page), page];
        readings.extend(std::iter::repeat_n(owned, 20));
        assert!(matches!(told(&readings).as_slice(), [_, Event::AttemptEnded { outcome: Outcome::Unknown, .. }]));
    }

    #[test]
    fn a_checkout_on_a_page_of_its_own_belongs_to_the_page_before() {
        let page = product_page();
        let checkout = PageState { path: "/purchase".into(), ..in_checkout(&page) };
        let events = told(&[page.clone(), checkout, PageState { owned: 1, ..page }]);
        assert!(matches!(events.as_slice(), [_, Event::AttemptEnded { outcome: Outcome::Claimed, .. }]));
    }

    #[test]
    fn a_captcha_that_goes_with_the_checkout_was_passed_if_the_claim_shows() {
        let page = product_page();
        let captcha = PageState { captcha: true, ..in_checkout(&page) };
        let events = told(&[page.clone(), captcha, page.clone(), PageState { owned: 1, ..page }]);
        assert!(matches!(
            ended(&events),
            Some(Event::AttemptEnded { captcha: true, captcha_passed: true, outcome: Outcome::Claimed, .. })
        ));
    }

    #[test]
    fn closing_the_window_mid_checkout_ends_unknown() {
        let mut tracker = Tracker::default();
        let page = product_page();
        tracker.observe(page.clone(), 0);
        tracker.observe(in_checkout(&page), 1000);
        assert!(matches!(
            tracker.close().as_slice(),
            [Event::AttemptEnded { outcome: Outcome::Unknown, .. }]
        ));
        assert!(tracker.close().is_empty());
    }

    #[test]
    fn probe_result_is_parsed_from_its_doubly_encoded_string() {
        let inner = r#"{"origin":"https://store.epicgames.com","path":"/en-US/free-games","signed_in":null,"security_check":false,"captcha":false,"checkout_path":null,"order":null,"done":null,"owned":0,"user_agent":"UA"}"#;
        let probe = parse_probe(&serde_json::to_string(inner).unwrap()).unwrap();
        assert_eq!(probe.page.path, "/en-US/free-games");
        assert_eq!(probe.page.signed_in, None);
        assert_eq!(probe.user_agent, "UA");
        assert!(parse_probe("").is_none());
        assert!(parse_probe("null").is_none());
    }

    /// What the probe says of a page's path, in a made-up page without anything in it.
    fn probed_path(address: &str) -> String {
        probed_path_with(address, "")
    }

    /// The same with one thing in the page, which answers to `selector`.
    fn probed_path_with(address: &str, selector: &str) -> String {
        let page = format!(
            "globalThis.location = new URL({address:?}); globalThis.document = {{ title: '', querySelector: (asked) => asked === {selector:?} ? {{}} : null, querySelectorAll: () => [] }};"
        );
        let script = format!("{page}\nconst read = (\n{}\n);\nprocess.stdout.write(JSON.stringify(read));", super::super::PROBE);
        let node = std::process::Command::new("node").args(["-e", &script]).output().expect("the bundle needs Node too");
        let said = String::from_utf8_lossy(&node.stdout);
        parse_probe(&said).unwrap_or_else(|| panic!("{said}{}", String::from_utf8_lossy(&node.stderr))).page.path
    }

    #[test]
    fn epics_sign_in_page_goes_by_its_name_and_nothing_after_it() {
        for address in ["/id/login", "/id/login?redirectUrl=x", "/id/login/", "/id/login/epic?state=x", "/id/login/google/some-name"] {
            assert_eq!(probed_path(&format!("https://www.epicgames.com{address}")), "/id/login", "{address}");
        }
        for other in ["https://www.epicgames.com/id/loginx", "https://www.epicgames.com/id/register", "https://store.epicgames.com/id/login", "https://store.epicgames.com/u/some-name"] {
            assert_eq!(probed_path(other), "(other)", "{other}");
        }
        assert_eq!(probed_path("https://store.epicgames.com/en-US/p/some-game"), "/en-US/p/some-game");
        assert_eq!(crate::upstream::epic_product_key("https://www.epicgames.com/id/login"), None, "no game's page");
    }

    #[test]
    fn the_page_where_epic_asks_which_account_to_go_on_with_is_told_apart() {
        for address in ["/id/login/switch-account", "/id/login/switch-account/", "/id/login/switch-account?redirectUrl=x"] {
            assert_eq!(probed_path(&format!("https://www.epicgames.com{address}")), "/id/login/switch-account", "{address}");
        }
        assert_eq!(probed_path("https://www.epicgames.com/id/login/switch-accounts"), "/id/login");
        assert_eq!(probed_path("https://store.epicgames.com/id/login/switch-account"), "(other)");
    }

    #[test]
    fn epics_page_for_a_code_is_told_apart_by_its_path_or_its_field() {
        const FIELD: &str = "input[name=\"code-input-0\"]";
        for address in ["/id/login/mfa", "/id/login/mfa/", "/id/login/mfa?redirectUrl=x", "/id/login/mfa/some-name"] {
            assert_eq!(probed_path(&format!("https://www.epicgames.com{address}")), "/id/login/mfa", "{address}");
        }
        for address in ["/id/login", "/id/login/some-name?state=x"] {
            assert_eq!(probed_path_with(&format!("https://www.epicgames.com{address}"), FIELD), "/id/login/mfa", "{address}");
        }
        assert_eq!(probed_path("https://www.epicgames.com/id/login/mfax"), "/id/login");
        for other in ["https://www.epicgames.com/id/register", "https://store.epicgames.com/id/login/mfa"] {
            assert_eq!(probed_path_with(other, FIELD), "(other)", "{other}");
        }
    }

    #[test]
    fn only_what_the_probe_can_send_is_taken() {
        let parse = |field: &str, value: Value| {
            let mut probe = serde_json::to_value(product_page()).unwrap();
            probe["user_agent"] = "UA".into();
            probe[field] = value;
            parse_probe(&serde_json::to_string(&probe.to_string()).unwrap())
        };
        for (field, value) in [
            ("origin", "null"),
            ("origin", "http://localhost:8080"),
            ("path", "(other)"),
            ("path", "/"),
            ("checkout_path", "/en-US/purchase"),
            ("order", "free"),
            ("order", "paid"),
            ("done", "confirmed"),
            ("done", "launcher prompt"),
        ] {
            assert!(parse(field, value.into()).is_some(), "{field}: {value}");
        }
        for (field, value) in [
            ("origin", ""),
            ("origin", "https://store.epicgames.com/"),
            ("origin", "https://store.epicgames.com/u/some-name"),
            ("origin", "https://name@store.epicgames.com"),
            ("origin", "file:///etc"),
            ("path", ""),
            ("path", "some-name"),
            ("path", "/en-US/p/some-game?token=1"),
            ("path", "/en-US/p/some-game#token"),
            ("path", "/p/name@mail.example"),
            ("checkout_path", "/purchase?token=1"),
            ("order", "some-name"),
            ("done", ""),
            ("user_agent", &"x".repeat(MAX_PROBE_BYTES)),
        ] {
            assert!(parse(field, value.into()).is_none(), "{field}: {value}");
        }
    }
}
