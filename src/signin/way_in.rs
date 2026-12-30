//! Whether a sign-in to Epic went through Google, by what its popups said and how long the user was at Epic's sign-in page. A wrong "no" ends
//! Lootnap's own way back in for good and in silence, so whatever is not sure says nothing.

use std::time::{Duration, Instant};

use crate::attempts::PageState;

/// Epic's sign-in page leads on by itself for a user it still knows. It took up to 9 s.
const LEADS_ON_WITHIN: Duration = Duration::from_secs(20);
/// Between the end of Google's popup and Epic's "signed in" there were 14 s once. Longer than this, Epic did not take that account.
const LET_IN_WITHIN: Duration = Duration::from_secs(40);
/// Nobody knows what was there in between: the page hung, or the computer slept.
const LONGEST_STEP: Duration = Duration::from_secs(5);

/// The time at Epic's sign-in page, since the window opened or a popup last closed itself.
#[derive(Default)]
pub struct WayIn {
    spent: Duration,
    seen_at: Option<Instant>,
}

impl WayIn {
    /// What the window shows, read each second. `may_sign_in`: the user came for that, or the store has said that they are signed out.
    pub fn note_page(&mut self, page: &PageState, may_sign_in: bool, now: Instant) {
        let is_there = page.origin == "https://www.epicgames.com" && page.path == "/id/login" && !page.security_check && !page.captcha;
        let is_counted = is_there && may_sign_in;
        let step = self.seen_at.map(|at| now.duration_since(at)).filter(|step| is_counted && *step <= LONGEST_STEP);
        self.spent += step.unwrap_or_default();
        self.seen_at = is_counted.then_some(now);
    }

    /// `popups`: whether the last one that let the user in was Google's. None: nobody can tell, or Epic knew the user all along.
    // shortcut: a password filled in faster than that counts as none, ask the page whether it was used if that ever matters.
    pub fn is_through_google(&self, popups: Option<bool>) -> Option<bool> {
        let limit = if popups == Some(true) { LET_IN_WITHIN } else { LEADS_ON_WITHIN };
        if self.spent > limit { Some(false) } else { popups }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FORM: (&str, &str) = ("https://www.epicgames.com", "/id/login");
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
        assert_eq!(at_form(9).is_through_google(Some(true)), Some(true), "Google asks nothing of a user it knows");
        assert_eq!(at_form(30).is_through_google(None), Some(false), "a password or the like");
        assert_eq!(at_form(9).is_through_google(None), None, "Epic still knew the user, so the way in is the one from before");
        assert_eq!(after(false, &[(page(FORM, false, false), 60)]).is_through_google(None), None, "only looked around");
        assert_eq!(at_form(9).is_through_google(Some(false)), Some(false), "another service let the user in");
    }

    #[test]
    fn only_the_time_at_epics_sign_in_page_counts() {
        let slow = after(true, &[(page(FABS, false, false), 40), (page(FORM, false, false), 5), (page(FABS, false, false), 15)]);
        assert_eq!(slow.is_through_google(None), None, "Fab took a minute, and Epic knew the user");
        let checked = after(true, &[(page(FORM, true, false), 40), (page(FORM, false, true), 40), (page(FORM, false, false), 5)]);
        assert_eq!(checked.is_through_google(None), None, "a check and a captcha were in the way");
        let twice = after(true, &[(page(FORM, false, false), 15), (page(FABS, false, false), 1), (page(FORM, false, false), 15)]);
        assert_eq!(twice.is_through_google(None), Some(false), "it adds up");
        let mut asleep = WayIn::default();
        let now = Instant::now();
        asleep.note_page(&page(FORM, false, false), true, now);
        asleep.note_page(&page(FORM, false, false), true, now + Duration::from_secs(3600));
        assert_eq!(asleep.is_through_google(None), None, "nobody looked for an hour");
    }

    #[test]
    fn a_google_account_that_epic_did_not_take_is_not_the_way_in() {
        // Since its popup closed itself.
        let at_form = |seconds| after(true, &[(page(FORM, false, false), seconds)]);
        assert_eq!(at_form(14).is_through_google(Some(true)), Some(true), "as at the first real sign-in");
        assert_eq!(at_form(35).is_through_google(Some(true)), Some(true), "in doubt");
        assert_eq!(at_form(60).is_through_google(Some(true)), Some(false), "the user went on with a password");
    }
}
