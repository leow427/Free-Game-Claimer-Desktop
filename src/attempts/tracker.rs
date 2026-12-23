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
    attempt: Option<Attempt>,
}

impl Tracker {
    pub fn observe(&mut self, page: PageState, now_ms: u64) -> Vec<Event> {
        let mut events = Vec::new();
        if self.last.as_ref() != Some(&page) {
            events.push(Event::Page(page.clone()));
        }
        let owned_before = self.last.as_ref().map_or(page.owned, |last| last.owned);

        if self.attempt.is_none()
            && let Some(path) = &page.checkout_path
        {
            self.attempt = Some(Attempt {
                checkout_at: format_utc(now_ms),
                page_path: page.path.clone(),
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

            let claimed_by = page
                .done
                .clone()
                .or_else(|| (page.owned > attempt.owned_at_start).then(|| "In Library".to_string()));
            if let Some(claimed_by) = claimed_by {
                if attempt.captcha_up {
                    attempt.captcha_passed = true;
                }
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
        self.last = None;
        if self.attempt.is_some() {
            vec![self.end(Outcome::Unknown, None)]
        } else {
            Vec::new()
        }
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
