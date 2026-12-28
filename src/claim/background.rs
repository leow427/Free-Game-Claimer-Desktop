//! What the run knows of upstream's background page: whether it is there, and whether it has nothing left to do.

use std::time::{Duration, Instant};

/// The page says that it is there every 20 s (page/background.ts). Much longer than that, since Chromium, and so WebView2,
/// lets the timers of a page that has been hidden for a while run only once a minute.
const SILENT_LIMIT: Duration = Duration::from_secs(5 * 60);
/// A turn of the run's loop takes a moment. One that took longer had the computer's sleep in it, and the page slept too.
const LONGEST_TURN: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct BackgroundState {
    pub is_started: bool,
    silent_for: Duration,
    /// Messages and storage changes.
    sent: u64,
    idle_since: Option<Instant>,
}

impl BackgroundState {
    /// Counts one more thing the page is told. False before its script runs: it would be lost, and the count never match
    /// again. The page reads what is stored only after that, so it misses nothing.
    pub fn tell(&mut self) -> bool {
        if !self.is_started {
            return false;
        }
        self.idle_since = None;
        self.sent += 1;
        true
    }

    /// The page called.
    pub fn hear(&mut self) {
        self.silent_for = Duration::ZERO;
    }

    /// One more turn of the run's loop is over. Whether the page has said nothing for so long that it hangs or is gone.
    pub fn is_silent_after(&mut self, turn: Duration) -> bool {
        if self.is_started {
            self.silent_for += turn.min(LONGEST_TURN);
        }
        self.silent_for >= SILENT_LIMIT
    }

    /// The page has nothing to do and got `received` things. Fewer than it was sent: it will say so again.
    pub fn note_idle(&mut self, received: Option<u64>) {
        if received == Some(self.sent) {
            self.idle_since = Some(Instant::now());
        }
    }

    pub fn idle_for(&self) -> Option<Duration> {
        self.idle_since.map(|since| since.elapsed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name the page does not have would only be an error in a page nobody sees.
    #[test]
    fn the_page_has_all_that_rust_calls() {
        let page = include_str!("../../page/background.ts");
        let known = page.split_once("{ __lootnap: {").unwrap().1.split_once('}').unwrap().0;
        let known: Vec<&str> = known.split(',').map(str::trim).collect();
        for source in [include_str!("../claim.rs"), include_str!("store_pages.rs"), include_str!("tabs.rs")] {
            for call in source.split("(&format!(\"__lootnap.").skip(1) {
                let name = call.split('(').next().unwrap();
                assert!(known.contains(&name), "{name}");
            }
        }
    }

    #[test]
    fn a_setting_changed_before_the_page_is_there_does_not_keep_the_run_from_ending() {
        let mut state = BackgroundState::default();
        assert!(!state.tell(), "nothing in the page takes it yet");
        state.is_started = true;
        state.note_idle(Some(0));
        assert!(state.idle_for().is_some());
    }

    #[test]
    fn the_page_is_idle_only_once_it_got_everything() {
        let mut state = BackgroundState { is_started: true, ..BackgroundState::default() };
        assert!(state.tell());
        state.note_idle(Some(0));
        assert_eq!(state.idle_for(), None, "it said so before it got the last one");
        state.note_idle(Some(1));
        assert!(state.idle_for().is_some());
        state.tell();
        assert_eq!(state.idle_for(), None);
    }

    /// F1.1
    #[test]
    fn a_page_that_hangs_is_noticed_and_one_the_computer_slept_through_is_not() {
        let turn = Duration::from_millis(250);
        let mut state = BackgroundState { is_started: true, ..BackgroundState::default() };
        let turns = |state: &mut BackgroundState, time: Duration| {
            (0..time.as_millis() / turn.as_millis()).any(|_| state.is_silent_after(turn))
        };
        assert!(!turns(&mut state, SILENT_LIMIT - turn));
        state.hear();
        assert!(!turns(&mut state, SILENT_LIMIT - turn), "it said something");
        assert!(turns(&mut state, turn * 2));
        state.hear();
        assert!(!state.is_silent_after(Duration::from_secs(8 * 60 * 60)), "a night asleep");
        let mut unstarted = BackgroundState::default();
        assert!(!turns(&mut unstarted, SILENT_LIMIT * 2), "START_TIMEOUT is for that");
    }
}
