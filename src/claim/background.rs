//! What the run knows of upstream's background page: whether it is there, and whether it has nothing left to do.

use std::time::{Duration, Instant};

#[derive(Default)]
pub struct BackgroundState {
    pub is_started: bool,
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
}
