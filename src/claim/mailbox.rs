//! What goes back and forth between the host and one store page. The host asks the page again and again
//! (page/handle.ts); each exchange hands it the items that wait for it and brings the entries it has for the host.
//! A page may be busy, so an item is offered until a page has answered, and an entry that comes twice counts once.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::POLL_INTERVAL;
use crate::pages::Entry;

/// How long one evaluation in a page may take before the page is asked again.
const EVAL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Mailbox {
    queue: Vec<Value>,
    /// An exchange is out since then, with the items in `sent`.
    asked_at: Option<Instant>,
    sent: Vec<Value>,
    /// The number of the last exchange, so a reply that comes after its timeout is not taken for the next one's.
    asked: u64,
    /// The last exchange ended then; the next waits `POLL_INTERVAL`.
    exchanged_at: Option<Instant>,
    /// The page and number of each entry to acknowledge in the next exchange.
    acks: Vec<(String, u64)>,
    seen: HashSet<(String, u64)>,
}

impl Mailbox {
    pub fn push(&mut self, item: Value) {
        self.queue.push(item);
    }

    /// Whether item `n` is still to be taken by a page.
    pub fn holds(&self, n: u64) -> bool {
        self.queue.iter().chain(&self.sent).any(|item| item["n"] == n)
    }

    /// Whether the page is to be asked now.
    pub fn is_due(&mut self, now: Instant) -> bool {
        if let Some(asked_at) = self.asked_at {
            if now - asked_at < EVAL_TIMEOUT {
                return false;
            }
            // The page is busy and may still take these. They keep their numbers, so it takes each only once.
            self.asked_at = None;
            self.exchanged_at = Some(now);
            self.sent.append(&mut self.queue);
            self.queue = std::mem::take(&mut self.sent);
        }
        self.exchanged_at.is_none_or(|at| now - at >= POLL_INTERVAL)
    }

    /// Starts an exchange: its number, the entries to acknowledge and the items, which stay in the queue when the page
    /// is not ready for them.
    pub fn ask(&mut self, is_ready: bool, now: Instant) -> (u64, &[(String, u64)], &[Value]) {
        if is_ready {
            self.sent = std::mem::take(&mut self.queue);
        }
        self.asked_at = Some(now);
        self.asked += 1;
        (self.asked, &self.acks, &self.sent)
    }

    /// The page answered exchange `number`: the items it was handed, or none when that exchange no longer counts.
    pub fn end(&mut self, number: u64, now: Instant) -> Option<Vec<Value>> {
        if self.asked_at.is_none() || self.asked != number {
            return None;
        }
        self.asked_at = None;
        self.exchanged_at = Some(now);
        Some(std::mem::take(&mut self.sent))
    }

    /// Those of the page's entries that are new.
    pub fn take_new(&mut self, entries: Vec<Entry>) -> Vec<Entry> {
        // What was acknowledged is gone from the page's outbox, so what it still holds is to be acknowledged.
        self.acks = entries.iter().map(|entry| (entry.page.clone(), entry.id)).collect();
        entries.into_iter().filter(|entry| self.seen.insert((entry.page.clone(), entry.id))).collect()
    }

    /// The page is about to be replaced: it is asked nothing more, and a reply it still owes is dropped.
    pub fn leave_page(&mut self) {
        self.asked_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn numbers(items: &[Value]) -> Vec<u64> {
        items.iter().map(|item| item["n"].as_u64().unwrap()).collect()
    }

    fn mailbox(items: &[u64]) -> Mailbox {
        let mut mailbox = Mailbox::default();
        items.iter().for_each(|n| mailbox.push(json!({ "n": n })));
        mailbox
    }

    #[test]
    fn a_page_is_asked_one_exchange_at_a_time() {
        let mut mailbox = mailbox(&[1]);
        let start = Instant::now();
        assert!(mailbox.is_due(start));
        let (number, _, items) = mailbox.ask(true, start);
        assert_eq!(numbers(items), [1]);
        assert!(!mailbox.is_due(start + POLL_INTERVAL), "the first one is out");
        let answered = start + POLL_INTERVAL * 2;
        assert_eq!(mailbox.end(number, answered).map(|items| numbers(&items)), Some(vec![1]));
        assert!(!mailbox.is_due(answered + POLL_INTERVAL / 2));
        assert!(mailbox.is_due(answered + POLL_INTERVAL));
        assert!(mailbox.ask(true, answered + POLL_INTERVAL).2.is_empty(), "taken once");
    }

    #[test]
    fn a_busy_page_is_offered_the_same_items_again() {
        let mut mailbox = mailbox(&[1, 2]);
        let start = Instant::now();
        let first = mailbox.ask(true, start).0;
        mailbox.push(json!({ "n": 3 }));
        let late = start + EVAL_TIMEOUT;
        assert!(!mailbox.is_due(late - POLL_INTERVAL));
        assert!(!mailbox.is_due(late), "it gets a moment first");
        assert!(mailbox.is_due(late + POLL_INTERVAL));
        let (second, _, items) = mailbox.ask(true, late + POLL_INTERVAL);
        assert_eq!(numbers(items), [1, 2, 3], "in their order");
        assert_eq!(mailbox.end(first, late + POLL_INTERVAL), None, "too late: the items are out again");
        assert!(mailbox.holds(1));
        assert!(mailbox.end(second, late + POLL_INTERVAL).is_some());
        assert!(!mailbox.holds(1));
    }

    #[test]
    fn items_wait_until_the_page_is_ready_for_them() {
        let mut mailbox = mailbox(&[1]);
        let start = Instant::now();
        let (number, _, items) = mailbox.ask(false, start);
        assert!(items.is_empty());
        assert_eq!(mailbox.end(number, start), Some(vec![]));
        assert!(mailbox.holds(1));
        assert_eq!(numbers(mailbox.ask(true, start).2), [1]);
    }

    #[test]
    fn a_page_that_is_left_owes_no_reply() {
        let mut mailbox = mailbox(&[1]);
        let start = Instant::now();
        let old = mailbox.ask(true, start).0;
        mailbox.leave_page();
        assert_eq!(mailbox.end(old, start), None);
        assert!(mailbox.is_due(start), "the next page is asked at once");
        mailbox.push(json!({ "n": 2 }));
        assert_eq!(numbers(mailbox.ask(true, start).2), [2], "what the old page was handed is not the new one's");
    }

    #[test]
    fn an_entry_counts_once_and_is_acknowledged_until_the_page_drops_it() {
        let entry = |page: &str, id: u64| serde_json::from_value(json!({ "page": page, "id": id, "url": "", "kind": "message" })).unwrap();
        let mut mailbox = Mailbox::default();
        let mut take = |entries: Vec<Entry>| {
            let new: Vec<u64> = mailbox.take_new(entries).iter().map(|entry| entry.id).collect();
            (new, mailbox.acks.clone())
        };
        assert_eq!(take(vec![entry("a", 1), entry("a", 2)]), (vec![1, 2], vec![("a".into(), 1), ("a".into(), 2)]));
        assert_eq!(take(vec![entry("a", 2), entry("b", 1)]), (vec![1], vec![("a".into(), 2), ("b".into(), 1)]), "each page counts from 1");
        assert_eq!(take(vec![]), (vec![], vec![]));
    }
}
