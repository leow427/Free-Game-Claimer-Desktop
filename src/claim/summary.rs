//! What a claim run says at its end, on the command line and in the tray.

use serde_json::{Value, json};

use super::game::CLAIMED;

/// A claim tab that ended: its game's title and how.
pub type GameResult = (String, &'static str);

const WON: &str = "won on IndieGala's wheel";
/// The page may write a prize of any length.
const MAX_PRIZE_CHARS: usize = 60;

/// The prize this run won, by what is stored of the last one `before` the run and `now`.
pub fn won_prize(before: &Value, now: &Value) -> Option<String> {
    let label = now["label"].as_str().filter(|_| now != before)?;
    let label: String = label.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_PRIZE_CHARS).collect();
    (!label.is_empty()).then_some(label)
}

pub fn with_prize(results: &[GameResult], prize: Option<&str>) -> Vec<GameResult> {
    results.iter().cloned().chain(prize.map(|prize| (prize.into(), WON))).collect()
}

pub fn summary(results: &[GameResult], failure: Option<&str>) -> String {
    match failure {
        Some(failure) => format!("{}; {failure}", summarize(results)),
        None => summarize(results),
    }
}

/// "claimed: A, B; signed out: C", in the order the results first came up.
fn summarize(results: &[GameResult]) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (title, result) in results {
        match groups.iter_mut().find(|(known, _)| known == result) {
            Some((_, titles)) => titles.push(title),
            None => groups.push((result, vec![title])),
        }
    }
    if groups.is_empty() {
        return "nothing to claim".into();
    }
    groups.iter().map(|(result, titles)| format!("{result}: {}", titles.join(", "))).collect::<Vec<_>>().join("; ")
}

/// The run as the tray shows it, or none to leave it the one `before`: a scheduled run mostly finds nothing to claim,
/// which would soon hide what the last one claimed.
pub fn last_run(results: &[GameResult], failure: Option<&str>, is_scheduled: bool, before: &Value, now: u64) -> Option<Value> {
    let is_empty = results.is_empty() && failure.is_none();
    if is_empty && is_scheduled && before["claimed"] == true {
        return None;
    }
    let has_claimed = failure.is_none() && results.iter().any(|(_, result)| [CLAIMED, WON].contains(result));
    Some(json!({ "at": now, "summary": summary(results, failure), "claimed": has_claimed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_groups_games_by_result() {
        assert_eq!(summarize(&[]), "nothing to claim");
        let results = [("A".into(), "claimed"), ("B".into(), "signed out"), ("C".into(), "claimed")];
        assert_eq!(summarize(&results), "claimed: A, C; signed out: B");
    }

    #[test]
    fn a_prize_is_named_by_the_run_that_won_it() {
        let prize = |label: &str, at: &str| json!({ "label": label, "text": "Code: X-1", "wonAt": at });
        let yesterdays = prize("10 GalaSilver", "2026-12-22T00:00:00.000Z");
        let todays = prize("💿 10\n GalaSilver", "2026-12-23T00:00:00.000Z");
        assert_eq!(won_prize(&yesterdays, &yesterdays), None, "no spin in this run");
        assert_eq!(won_prize(&Value::Null, &Value::Null), None);
        assert_eq!(won_prize(&yesterdays, &json!({ "wonAt": "x" })), None, "no label");
        assert_eq!(won_prize(&yesterdays, &todays).as_deref(), Some("💿 10 GalaSilver"));
        assert_eq!(won_prize(&Value::Null, &prize(&"é".repeat(99), "x")).unwrap().chars().count(), MAX_PRIZE_CHARS);
        let results = with_prize(&[("A".into(), CLAIMED)], Some("10 GalaSilver"));
        assert_eq!(summarize(&results), "claimed: A; won on IndieGala's wheel: 10 GalaSilver");
        assert_eq!(last_run(&with_prize(&[], Some("x")), None, true, &Value::Null, 2).unwrap()["claimed"], true, "kept in the tray");
        assert_eq!(summarize(&with_prize(&[], None)), "nothing to claim");
    }

    #[test]
    fn a_quiet_run_that_found_nothing_does_not_hide_the_last_claim() {
        let claimed = json!({ "at": 1, "summary": "claimed: A", "claimed": true });
        let nothing = json!({ "at": 2, "summary": "nothing to claim", "claimed": false });
        assert_eq!(last_run(&[], None, true, &claimed, 2), None);
        assert_eq!(last_run(&[], None, true, &Value::Null, 2), Some(nothing.clone()), "the first run");
        assert_eq!(last_run(&[], None, false, &claimed, 2), Some(nothing), "the user asked for it");
        let failed = json!({ "at": 2, "summary": "nothing to claim; why", "claimed": false });
        assert_eq!(last_run(&[], Some("why"), true, &claimed, 2), Some(failed));
        let results = [("B".into(), CLAIMED)];
        let next = json!({ "at": 2, "summary": "claimed: B", "claimed": true });
        assert_eq!(last_run(&results, None, true, &claimed, 2), Some(next));
        let cut_short = json!({ "at": 2, "summary": "claimed: B; why", "claimed": false });
        assert_eq!(last_run(&results, Some("why"), true, &claimed, 2), Some(cut_short), "its failure may be hidden by the next");
    }
}
