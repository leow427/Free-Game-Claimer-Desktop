//! Whether a sign-in to Epic went through Google, by what its popups said and how long the user was at Epic's sign-in page. A wrong "no" ends
//! Lootnap's own way back in for good and in silence, so whatever is not sure says nothing.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::attempts::PageState;
use crate::claim::renewal::{self, CODE, EPIC_STORE, STUCK};

/// Epic's sign-in page leads on by itself for a user it still knows. It took up to 9 s.
const LEADS_ON_WITHIN: Duration = Duration::from_secs(20);
/// Between the end of Google's popup and Epic's "signed in" there were 14 s once. Longer than this, Epic did not take that account.
const LET_IN_WITHIN: Duration = Duration::from_secs(40);
/// Nobody has a code and types it in less.
const NO_CODE_WITHIN: Duration = Duration::from_secs(10);
/// Nobody knows what was there in between: the page hung, or the computer slept.
const LONGEST_STEP: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Way {
    Google,
    /// Epic wanted a code after it, and would each time.
    GoogleAndCode,
    /// It took so long that Epic most likely wanted a code again, at a page that Lootnap does not know.
    GoogleAndMore,
    Other,
}

impl Way {
    /// For `renewal::WITH_GOOGLE_KEY`.
    pub fn stored(self) -> Value {
        match self {
            Way::Google => json!(true),
            Way::GoogleAndCode => json!(CODE),
            Way::GoogleAndMore => json!(STUCK),
            Way::Other => json!(false),
        }
    }
}

/// How long something was so, as far as anybody looked.
#[derive(Default)]
struct Clock {
    spent: Duration,
    seen_at: Option<Instant>,
}

impl Clock {
    fn note(&mut self, is_so: bool, now: Instant) {
        let step = self.seen_at.map(|at| now.duration_since(at)).filter(|step| is_so && *step <= LONGEST_STEP);
        self.spent += step.unwrap_or_default();
        self.seen_at = is_so.then_some(now);
    }
}

/// The time at Epic's sign-in page, and whether Epic wanted a code, since the window opened or a popup last closed itself.
#[derive(Default)]
pub struct WayIn {
    at_form: Clock,
    /// Anywhere but at the store that the sign-in leads to, whatever the page is.
    on_the_way: Clock,
    was_code_wanted: bool,
}

impl WayIn {
    /// What the window shows, read each second. `may_sign_in`: the user came for that, or the store has said that they are signed out.
    pub fn note_page(&mut self, page: &PageState, may_sign_in: bool, now: Instant) {
        let is_there = page.origin == "https://www.epicgames.com" && ["/id/login", "/id/login/switch-account"].contains(&page.path.as_str()) && !page.security_check && !page.captcha;
        self.at_form.note(is_there && may_sign_in, now);
        self.on_the_way.note(![EPIC_STORE, "https://www.fab.com"].contains(&page.origin.as_str()), now);
        self.was_code_wanted |= renewal::is_code_page(page);
    }

    /// `popups`: whether the last one that let the user in was Google's. None: nobody can tell, or Epic knew the user all along.
    /// `was_stuck`: the last renewal through Google ended at a page of Epic's that Lootnap does not know (`renewal::STUCK`).
    // shortcut: a password filled in faster than that counts as none, ask the page whether it was used if that ever matters.
    pub fn way(&self, popups: Option<bool>, was_stuck: bool) -> Option<Way> {
        let limit = if popups == Some(true) { LET_IN_WITHIN } else { LEADS_ON_WITHIN };
        match popups {
            _ if self.at_form.spent > limit => Some(Way::Other),
            Some(true) if self.was_code_wanted => Some(Way::GoogleAndCode),
            Some(true) if was_stuck && self.on_the_way.spent > NO_CODE_WITHIN => Some(Way::GoogleAndMore),
            Some(true) => Some(Way::Google),
            Some(false) => Some(Way::Other),
            None => self.was_code_wanted.then_some(Way::Other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORM: (&str, &str) = ("https://www.epicgames.com", "/id/login");
    const CODE_PAGE: (&str, &str) = ("https://www.epicgames.com", "/id/login/mfa");
    const FABS: (&str, &str) = ("https://www.fab.com", "(other)");

    fn page((origin, path): (&str, &str), is_check: bool, is_captcha: bool) -> PageState {
        serde_json::from_value(json!({ "origin": origin, "path": path, "signed_in": null, "security_check": is_check, "captcha": is_captcha, "owned": 0 })).unwrap()
    }

    /// After so many seconds at each of these pages, one after the other.
    fn after(may_sign_in: bool, pages: &[(PageState, u64)]) -> WayIn {
        let (mut way_in, mut now) = (WayIn::default(), Instant::now());
        for (page, seconds) in pages {
            for _ in 0..=*seconds {
                way_in.note_page(page, may_sign_in, now);
                now += Duration::from_secs(1);
            }
        }
        way_in
    }

    #[test]
    fn google_is_the_way_back_only_for_who_took_it() {
        let at_form = |seconds| after(true, &[(page(FORM, false, false), seconds)]);
        assert_eq!(at_form(9).way(Some(true), false), Some(Way::Google), "Google asks nothing of a user it knows");
        assert_eq!(at_form(30).way(None, false), Some(Way::Other), "a password or the like");
        assert_eq!(at_form(9).way(None, false), None, "Epic still knew the user, so the way in is the one from before");
        assert_eq!(after(false, &[(page(FORM, false, false), 60)]).way(None, false), None, "only looked around");
        assert_eq!(at_form(9).way(Some(false), false), Some(Way::Other), "another service let the user in");
        let at_accounts = page(("https://www.epicgames.com", "/id/login/switch-account"), false, false);
        assert_eq!(after(true, &[(at_accounts, 30)]).way(None, false), Some(Way::Other), "a remembered account was chosen there");
    }

    #[test]
    fn google_with_a_code_is_no_way_back() {
        let coded = after(true, &[(page(FORM, false, false), 3), (page(CODE_PAGE, false, false), 90)]);
        assert_eq!(coded.way(Some(true), false), Some(Way::GoogleAndCode), "Epic sent a code, and would the next time");
        assert_eq!(coded.way(Some(false), false), Some(Way::Other), "another service, and a code");
        assert_eq!(coded.way(None, false), Some(Way::Other), "a password that was filled in fast, and a code");
        assert_eq!(after(false, &[(page(CODE_PAGE, false, false), 1)]).way(Some(true), false), Some(Way::GoogleAndCode), "in a window to look around in");
        let given_up = after(true, &[(page(CODE_PAGE, false, false), 9), (page(FORM, false, false), 60)]);
        assert_eq!(given_up.way(Some(true), false), Some(Way::Other), "the user went back and on with a password");
        let elsewhere = after(true, &[(page(("https://store.epicgames.com", "/id/login/mfa"), false, false), 9)]);
        assert_eq!(elsewhere.way(Some(true), false), Some(Way::Google), "it is no page of the sign-in");
        assert_eq!([Way::Google, Way::GoogleAndCode, Way::GoogleAndMore, Way::Other].map(Way::stored), [json!(true), json!("code"), json!("stuck"), json!(false)]);
    }

    #[test]
    fn google_stays_no_way_back_after_a_page_that_nobody_knows() {
        const UNKNOWN: (&str, &str) = ("https://www.epicgames.com", "(other)");
        const STORE: (&str, &str) = ("https://store.epicgames.com", "(other)");
        // Since Google's popup closed itself.
        let after_google = |step: (&str, &str), seconds| after(true, &[(page(step, false, false), seconds), (page(STORE, false, false), 30)]);
        for step in [FORM, UNKNOWN] {
            for seconds in [12, 35] {
                assert_eq!(after_google(step, seconds).way(Some(true), true), Some(Way::GoogleAndMore), "a code was typed there: {step:?} {seconds}");
                assert_eq!(after_google(step, seconds).way(Some(true), false), Some(Way::Google), "Epic never kept this user before");
            }
            assert_eq!(after_google(step, 5).way(Some(true), true), Some(Way::Google), "too fast for a code, so Epic wants none any more");
        }
        let looked_around = after(false, &[(page(UNKNOWN, false, false), 12)]);
        assert_eq!(looked_around.way(Some(true), true), Some(Way::GoogleAndMore));
        assert_eq!(after_google(CODE_PAGE, 12).way(Some(true), true), Some(Way::GoogleAndCode));
        assert_eq!(after(true, &[(page(FORM, false, false), 30)]).way(None, true), Some(Way::Other), "a password");
    }

    #[test]
    fn only_the_time_at_epics_sign_in_page_counts() {
        let slow = after(true, &[(page(FABS, false, false), 40), (page(FORM, false, false), 5), (page(FABS, false, false), 15)]);
        assert_eq!(slow.way(None, false), None, "Fab took a minute, and Epic knew the user");
        let checked = after(true, &[(page(FORM, true, false), 40), (page(FORM, false, true), 40), (page(FORM, false, false), 5)]);
        assert_eq!(checked.way(None, false), None, "a check and a captcha were in the way");
        let twice = after(true, &[(page(FORM, false, false), 15), (page(FABS, false, false), 1), (page(FORM, false, false), 15)]);
        assert_eq!(twice.way(None, false), Some(Way::Other), "it adds up");
        let mut asleep = WayIn::default();
        let now = Instant::now();
        asleep.note_page(&page(FORM, false, false), true, now);
        asleep.note_page(&page(FORM, false, false), true, now + Duration::from_secs(3600));
        assert_eq!(asleep.way(None, false), None, "nobody looked for an hour");
    }

    #[test]
    fn a_google_account_that_epic_did_not_take_is_not_the_way_in() {
        // Since its popup closed itself.
        let at_form = |seconds| after(true, &[(page(FORM, false, false), seconds)]);
        assert_eq!(at_form(14).way(Some(true), false), Some(Way::Google), "as at the first real sign-in");
        assert_eq!(at_form(35).way(Some(true), false), Some(Way::Google), "in doubt");
        assert_eq!(at_form(60).way(Some(true), false), Some(Way::Other), "the user went on with a password");
    }
}
