//! What the run knows of the page in a tab, from what the webview says of it.

use std::time::{Duration, Instant};

use tauri::Url;

/// A video in a hidden page can keep it from ever finishing, and upstream gives a page up after 60 s. Not much sooner:
/// upstream's script gives Epic's page only 15 s to show its button once it is told to claim.
const LOAD_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(PartialEq)]
enum Presence {
    Awaited,
    Here,
    /// About to be replaced by the next page.
    Left,
}

pub struct Page {
    pub url: Url,
    presence: Presence,
    pub is_loaded: bool,
    /// Upstream's script takes messages in it.
    pub is_listening: bool,
    loading_since: Instant,
}

impl Page {
    pub fn awaited(url: Url) -> Page {
        Page { url, presence: Presence::Awaited, is_loaded: false, is_listening: false, loading_since: Instant::now() }
    }

    pub fn start(&mut self, url: Url) {
        *self = Page { presence: Presence::Here, ..Page::awaited(url) };
    }

    /// WebView2 now and then leaves out that a page has started. One that was left may also finish only now.
    /// shortcut: a start left out after `leave` is not made up for and the tab is given up, tell the two pages apart if
    /// that is ever seen.
    pub fn finish(&mut self, url: Url) {
        self.url = url;
        self.is_loaded = true;
        if self.presence == Presence::Awaited {
            self.presence = Presence::Here;
        }
    }

    pub fn leave(&mut self) {
        self.presence = Presence::Left;
    }

    /// A page can be asked; wry drops an evaluation made before one has come.
    pub fn is_here(&self) -> bool {
        self.presence == Presence::Here
    }

    pub fn is_complete(&self) -> bool {
        is_complete(self.is_loaded, self.is_listening, self.loading_since.elapsed())
    }

    pub fn is_loading_for(&self, time: Duration) -> bool {
        !self.is_loaded && self.loading_since.elapsed() >= time
    }
}

/// Upstream's scripts need only the parsed document, so a page that never finishes counts as loaded after a while.
fn is_complete(is_loaded: bool, is_listening: bool, loading_for: Duration) -> bool {
    is_loaded || is_listening && loading_for >= LOAD_TIMEOUT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(path: &str) -> Url {
        format!("https://freebies.indiegala.com/{path}").parse().unwrap()
    }

    #[test]
    fn a_page_that_has_loaded_is_here_also_when_its_start_was_never_told() {
        let mut page = Page::awaited(url("asked"));
        assert!(!page.is_here());
        page.finish(url("landed"));
        assert!(page.is_here() && page.is_complete());
        assert_eq!(page.url, url("landed"));
    }

    #[test]
    fn a_page_that_was_left_does_not_count_as_the_next_one() {
        let mut page = Page::awaited(url("a"));
        page.start(url("a"));
        page.leave();
        page.finish(url("a"));
        assert!(!page.is_here(), "the old one finished late");
        page.start(url("a"));
        assert!(page.is_here() && !page.is_complete());
    }

    #[test]
    fn a_page_that_never_finishes_counts_as_loaded_once_its_script_listens() {
        let [early, late] = [LOAD_TIMEOUT / 2, LOAD_TIMEOUT];
        assert!(is_complete(true, false, Duration::ZERO), "a page that finishes does not wait");
        assert!(is_complete(false, true, late));
        assert!(!is_complete(false, true, early));
        assert!(!is_complete(false, false, late * 10), "still being read, or no page upstream has a script for");
    }
}
