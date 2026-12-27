//! What the attempt log has to get right whatever the code looks like (docs/state-machines.md, F35 to F37).

use std::fs;

use super::*;

fn page(change: impl FnOnce(&mut PageState)) -> PageState {
    let mut page = PageState {
        origin: "https://store.epicgames.com".into(),
        path: "/en-US/p/some-game".into(),
        signed_in: Some(true),
        security_check: false,
        captcha: false,
        checkout_path: None,
        order: None,
        done: None,
        owned: 0,
    };
    change(&mut page);
    page
}

fn in_checkout(page: &mut PageState) {
    page.checkout_path = Some("/purchase".into());
}

/// The checkouts and claims told from one reading a second.
fn count(readings: &[PageState]) -> (usize, usize) {
    let mut tracker = Tracker::default();
    let events: Vec<Event> =
        readings.iter().zip(0..).flat_map(|(page, second): (_, u64)| tracker.observe(page.clone(), second * 1000)).collect();
    let started = events.iter().filter(|event| matches!(event, Event::CheckoutStarted { .. })).count();
    let claimed = events.iter().filter(|event| matches!(event, Event::AttemptEnded { outcome: Outcome::Claimed, .. })).count();
    (started, claimed)
}

#[test]
fn a_confirmation_that_stays_on_screen_is_one_claim() {
    let confirmed = page(|page| {
        in_checkout(page);
        page.done = Some("confirmed".into());
    });
    let mut readings = vec![page(|_| {}), page(in_checkout)];
    readings.extend(std::iter::repeat_n(confirmed, 5));
    readings.push(page(|page| page.owned = 1));
    assert_eq!(count(&readings), (1, 1));
}

#[test]
fn a_torn_line_costs_no_other() {
    let directory = std::env::temp_dir().join(format!("lootnap-torn-test-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join("attempts.jsonl");
    fs::write(&path, "{\"event\":\"window_closed\"}\n{\"event\":\"window_cl").unwrap();
    Log::open(&path).unwrap().record(&Event::AppQuit);
    let text = fs::read_to_string(&path).unwrap();
    fs::remove_dir_all(&directory).unwrap();
    let whole = text.lines().filter(|line| serde_json::from_str::<Value>(line).is_ok()).count();
    assert_eq!(whole, 2, "{text}");
}

#[test]
fn an_end_without_its_start_hides_no_unfinished_checkout() {
    let started = |at| log_line(&Event::CheckoutStarted { mode: Mode::Auto, dry_run: false, store: EPIC.into(), path: "p/a".into() }, at);
    let ended = |checkout_at, at| {
        let event = Event::AttemptEnded {
            mode: Mode::Auto,
            dry_run: false,
            store: EPIC.into(),
            checkout_at: format_utc(checkout_at),
            captcha: false,
            captcha_passed: false,
            outcome: Outcome::Claimed,
            claimed_by: None,
            report: None,
        };
        log_line(&event, at)
    };
    // The first one's start was cut off when the log was shortened. The last one never ended.
    let log = [ended(1_000_000, 1_060_000), started(2_000_001), ended(2_000_000, 2_060_000), started(3_000_001)].join("\n");
    assert!(summarize(&log).to_string().contains("checkouts with no logged end: 1\n"), "{}", summarize(&log));
}
