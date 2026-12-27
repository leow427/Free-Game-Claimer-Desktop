//! What the user asked for while something runs. One process at a time has the stores' webview, so the rest waits here.

use std::collections::VecDeque;

use super::{CLAIMING, ELSEWHERE, SIGN_IN, STORE, UPDATING, is_claim_run};

/// A process to start.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub args: Vec<String>,
    pub what: &'static str,
}

impl Asked {
    pub fn new(args: &[&str], what: &'static str) -> Asked {
        Asked { args: args.iter().map(|arg| arg.to_string()).collect(), what }
    }
}

/// What to do about a click that starts something.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Start(Asked),
    /// That store's window is open: it comes to the front.
    IsOpen,
    Say(String),
}

#[derive(Default)]
pub struct Queue(VecDeque<Asked>);

impl Queue {
    /// `running`: what runs now. A scheduled run is not the one that "Claim now" asks for: only the user's shows a captcha.
    pub fn ask(&mut self, asked: Asked, running: Option<&Asked>) -> Answer {
        let Some(running) = running else {
            return Answer::Start(asked);
        };
        if asked == *running {
            return if is_claim_run(asked.what) { Answer::Say("That claim run is already going on.".into()) } else { Answer::IsOpen };
        }
        let text = waits(asked.what, running.what);
        self.add(asked);
        Answer::Say(text)
    }

    /// Once, however often it is asked for.
    pub fn add(&mut self, asked: Asked) {
        if !self.0.contains(&asked) {
            self.0.push_back(asked);
        }
    }

    pub fn next(&mut self) -> Option<Asked> {
        self.0.pop_front()
    }

    pub fn has_claim_run(&self) -> bool {
        self.0.iter().any(|asked| is_claim_run(asked.what))
    }
}

fn waits(asked: &str, running: &str) -> String {
    let start = match asked {
        SIGN_IN => "The sign-in window will open",
        STORE => "The store window will open",
        _ => "Your claim run will start",
    };
    let ending = match running {
        SIGN_IN | STORE if asked == CLAIMING => "the store's window is closed",
        SIGN_IN | STORE => "the open one is closed",
        UPDATING => "the update is over",
        ELSEWHERE => "what still runs from before is over",
        _ => "the current run is over",
    };
    format!("{start} when {ending}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: [&str; 4] = ["claim", "--listed", "GOG", "https://www.gog.com/en/game/a"];

    fn claim(args: &[&str]) -> Asked {
        Asked::new(args, CLAIMING)
    }

    fn sign_in(store: &str) -> Asked {
        Asked::new(&["signin", store], SIGN_IN)
    }

    #[test]
    fn a_click_with_nothing_running_starts_at_once() {
        let mut queue = Queue::default();
        assert_eq!(queue.ask(claim(&LISTED), None), Answer::Start(claim(&LISTED)));
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn every_click_while_something_runs_is_answered_and_done_once() {
        let mut queue = Queue::default();
        let first = claim(&["claim", "--listed", "GOG", "https://www.gog.com/en/game/b"]);
        let run = "Your claim run will start when the current run is over.";
        let clicks = [
            (claim(&LISTED), run),
            (claim(&["claim", "--epic"]), run),
            (claim(&["claim", "https://store.epicgames.com/en-US/p/a"]), run),
            (Asked::new(&["open", "gog"], STORE), "The store window will open when the current run is over."),
            (sign_in("gog"), "The sign-in window will open when the current run is over."),
        ];
        for _ in 0..2 {
            for (asked, text) in &clicks {
                assert_eq!(queue.ask(asked.clone(), Some(&first)), Answer::Say(text.to_string()));
            }
        }
        for (asked, _) in clicks {
            assert_eq!(queue.next(), Some(asked), "in the order of the clicks");
        }
        assert_eq!(queue.next(), None, "no doubles");
    }

    #[test]
    fn claim_now_waits_for_any_run_but_its_own() {
        let mut queue = Queue::default();
        let now = claim(&["claim"]);
        queue.ask(now.clone(), Some(&now));
        assert_eq!(queue.next(), None, "it is that run");
        queue.ask(now.clone(), Some(&claim(&LISTED)));
        assert_eq!(queue.next(), Some(now.clone()), "that one looks at no other store");
        for quiet in [CLAIMING, "Looking up the games"] {
            queue.ask(now.clone(), Some(&Asked::new(&["claim", "--scheduled"], quiet)));
            assert_eq!(queue.next(), Some(now.clone()), "a quiet run shows no captcha");
        }
        queue.ask(now.clone(), Some(&Asked::new(&["update"], UPDATING)));
        assert_eq!(queue.next(), Some(now));
    }

    #[test]
    fn only_the_open_window_comes_to_the_front() {
        let mut queue = Queue::default();
        let shop = Asked::new(&["open", "epic"], STORE);
        assert_eq!(queue.ask(sign_in("epic"), Some(&sign_in("epic"))), Answer::IsOpen);
        assert_eq!(queue.ask(shop.clone(), Some(&shop)), Answer::IsOpen);
        assert_eq!(queue.next(), None);
        let waits = Answer::Say("The sign-in window will open when the open one is closed.".into());
        assert_eq!(queue.ask(sign_in("gog"), Some(&sign_in("epic"))), waits);
        assert_eq!(queue.next(), Some(sign_in("gog")));
    }

    #[test]
    fn a_queued_card_still_counts_as_claiming() {
        let mut queue = Queue::default();
        queue.ask(sign_in("gog"), Some(&claim(&LISTED)));
        assert!(!queue.has_claim_run());
        queue.ask(claim(&LISTED), Some(&claim(&["claim", "--epic"])));
        assert!(queue.has_claim_run());
    }

    #[test]
    fn a_click_waits_for_what_an_earlier_lootnap_left_running() {
        let mut queue = Queue::default();
        let text = "Your claim run will start when what still runs from before is over.";
        assert_eq!(queue.ask(claim(&["claim"]), Some(&Asked::new(&[], ELSEWHERE))), Answer::Say(text.into()));
        assert_eq!(queue.next(), Some(claim(&["claim"])));
    }
}
