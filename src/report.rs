//! The bug report made from the window's form (page/window-report.tsx), which shows and sends it as it is made here.

use serde::{Deserialize, Serialize};
use tauri::Url;

/// The form's inbox also gets the reports of the developer's other apps.
const SUBJECT: &str = "Lootnap bug report";
pub const MAX_LOG_BYTES: u64 = 32 * 1024;
/// GitHub refuses a new issue's address much longer than this: MAX_REPORT_URL_LENGTH in upstream's utils/problemReport.ts.
const MAX_ISSUE_URL: usize = 8000;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    happened: String,
    steps: String,
    contact: String,
    /// The store and problem of the warning it was opened from.
    about: Option<String>,
    /// None: switched off.
    diagnostics: Option<String>,
    pub includes_log: bool,
}

#[derive(Debug, Serialize)]
pub struct Report {
    fields: Fields,
    /// A new issue on GitHub with the same report, for when it cannot be sent.
    issue: String,
}

/// By the names Formspree has for them.
#[derive(Debug, Serialize)]
struct Fields {
    #[serde(rename = "_subject")]
    subject: &'static str,
    message: String,
    /// Where a reply goes.
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
}

/// `log`: none when it is switched off.
pub fn make(draft: &Draft, log: Option<&str>) -> Report {
    let contact = Some(draft.contact.trim()).filter(|contact| !contact.is_empty()).map(|contact| format!("Contact: {contact}"));
    let log = match log {
        None => "Lootnap's log: not included".into(),
        Some("") => "Lootnap's log: empty".into(),
        Some(log) => format!("Lootnap's log\n{log}"),
    };
    let message = words(draft).into_iter().chain(contact).chain([facts(draft), log]).collect::<Vec<_>>().join("\n\n");
    Report { fields: Fields { subject: SUBJECT, message, email: reply_to(&draft.contact) }, issue: issue(draft) }
}

fn words(draft: &Draft) -> Vec<String> {
    let steps = draft.steps.trim();
    let about = draft.about.iter().map(|about| format!("About: {about}"));
    let happened = format!("What happened\n{}", draft.happened.trim());
    about.chain([happened]).chain((!steps.is_empty()).then(|| format!("Steps to reproduce\n{steps}"))).collect()
}

fn facts(draft: &Draft) -> String {
    let (version, system, architecture) = (env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
    let diagnostics = draft.diagnostics.as_ref().map_or("Diagnostics: not included".into(), |text| format!("\nDiagnostics\n{text}"));
    format!("Lootnap: {version}\nSystem: {system}, {architecture}\n{diagnostics}")
}

/// Only what looks like an address: Formspree refuses the whole report over a wrong one.
fn reply_to(contact: &str) -> Option<String> {
    let contact = contact.trim();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c);
    let (name, host) = contact.split_once('@')?;
    let is_name = name.chars().all(is_plain) && name.split('.').all(|part| !part.is_empty());
    let is_host_part = |part: &str| {
        !part.is_empty() && !part.starts_with('-') && !part.ends_with('-') && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    let is_host = host.split('.').all(is_host_part) && host.rsplit_once('.').is_some_and(|(_, end)| end.len() > 1);
    (is_name && is_host).then(|| contact.into())
}

/// Anyone can read an issue, so the email address and the log stay out. What does not fit is cut from the end.
fn issue(draft: &Draft) -> String {
    // The fence keeps the diagnostics' line breaks. It needs no end.
    let mut body = format!("{}\n\n```\n{}", words(draft).join("\n\n"), facts(draft));
    loop {
        let mut url = Url::parse(&format!("{}/issues/new", crate::window::REPOSITORY)).expect("Lootnap's address is valid");
        url.query_pairs_mut().append_pair("title", draft.about.as_deref().unwrap_or_default()).append_pair("body", &body);
        if url.as_str().len() <= MAX_ISSUE_URL || body.is_empty() {
            return url.into();
        }
        body = body.chars().take(body.chars().count() * 9 / 10).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::collections::HashMap;

    fn draft() -> Draft {
        Draft { happened: " It broke.\n".into(), ..Draft::default() }
    }

    fn issue_fields(report: &Report) -> HashMap<String, String> {
        Url::parse(&report.issue).unwrap().query_pairs().into_owned().collect()
    }

    #[test]
    fn a_report_is_anonymous_unless_a_real_looking_address_is_given() {
        let sent = |contact: &str| json!(make(&Draft { contact: contact.into(), ..draft() }, None))["fields"].clone();
        let system = format!("System: {}, {}", std::env::consts::OS, std::env::consts::ARCH);
        let version = env!("CARGO_PKG_VERSION");
        let anonymous = json!({
            "_subject": "Lootnap bug report",
            "message": format!("What happened\nIt broke.\n\nLootnap: {version}\n{system}\nDiagnostics: not included\n\nLootnap's log: not included"),
        });
        assert_eq!(sent(""), anonymous, "nothing else goes along");
        assert_eq!(sent("  "), anonymous);
        let named = sent(" some.one+lootnap@mail.example.com ");
        assert_eq!(named["email"], "some.one+lootnap@mail.example.com");
        assert!(named["message"].as_str().unwrap().contains("\n\nContact: some.one+lootnap@mail.example.com\n\n"));
        for contact in ["me", "@example.com", "me@", "me@example", "me@example.", "me@.com", "a b@example.com", "a@b@example.com", "me@exa,mple.com", "me@example.com, you@example.com",
            "sam.@example.com", ".sam@example.com", "s..am@example.com", "sam@-example.com", "sam@example-.com", "sam@example.c"] {
            let fields = sent(contact);
            assert_eq!(fields.get("email"), None, "{contact}");
            assert!(fields["message"].as_str().unwrap().contains(&format!("Contact: {contact}")), "{contact}");
        }
    }

    #[test]
    fn diagnostics_and_the_log_go_along_only_when_switched_on() {
        let off = make(&draft(), None).fields.message;
        assert!(off.contains("Diagnostics: not included") && off.contains("Lootnap's log: not included"));
        let on = make(&Draft { diagnostics: Some("Epic Games: on".into()), ..draft() }, Some("{\"event\":\"app_quit\"}")).fields.message;
        assert!(on.contains("Diagnostics\nEpic Games: on") && on.ends_with("Lootnap's log\n{\"event\":\"app_quit\"}"));
        assert!(!on.contains("not included"));
        assert!(make(&draft(), Some("")).fields.message.ends_with("Lootnap's log: empty"));
    }

    #[test]
    fn a_report_names_the_warning_it_was_opened_from_and_the_steps() {
        let report = make(&Draft { about: Some("Steam: Needs captcha".into()), steps: "Click it.".into(), ..draft() }, None);
        assert!(report.fields.message.starts_with(
            "About: Steam: Needs captcha\n\nWhat happened\nIt broke.\n\nSteps to reproduce\nClick it.\n\nLootnap: "
        ));
        assert_eq!(issue_fields(&report)["title"], "Steam: Needs captcha");
    }

    #[test]
    fn the_public_issue_has_neither_the_address_nor_the_log() {
        let private = Draft { contact: "me@example.com".into(), diagnostics: Some("Epic Games: on".into()), ..draft() };
        let report = make(&private, Some("a line of the log"));
        assert!(report.issue.starts_with("https://github.com/leow427/Lootnap/issues/new?"));
        let body = &issue_fields(&report)["body"];
        assert!(body.contains("It broke.") && body.contains("Epic Games: on") && body.contains("Lootnap: "));
        assert!(!report.issue.contains("example.com") && !body.contains("Contact") && !body.contains("a line of the log"));
    }

    #[test]
    fn a_long_issue_is_cut_from_the_end() {
        // Nine characters of the address each.
        let report = make(&Draft { diagnostics: Some("界".repeat(5_000)), ..draft() }, None);
        assert!(report.issue.len() <= MAX_ISSUE_URL && report.issue.len() > MAX_ISSUE_URL / 2);
        assert!(issue_fields(&report)["body"].contains("It broke."));
        assert!(report.fields.message.contains(&"界".repeat(5_000)), "the sent report is whole");
    }

    #[test]
    fn the_forms_draft_is_understood() {
        let draft: Value = json!({ "happened": "A", "steps": "", "contact": "", "about": null, "diagnostics": null, "includesLog": true });
        assert!(serde_json::from_value::<Draft>(draft).unwrap().includes_log);
    }
}
