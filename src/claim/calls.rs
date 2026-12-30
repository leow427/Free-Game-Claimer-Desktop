//! The background's calls to the browser (page/background-browser.ts, page/host.ts), each answered at once or by a page.

use std::time::Instant;

use serde_json::{Value, json};
use tauri::{UriSchemeResponder, UserAttentionType};

use super::codes::{self, CODES_KEY, REDEEMED_KEY};
use super::game::Claim;
use super::options::Trigger;
use super::tabs::{self, tab_id};
use super::{CALL_TIMEOUT, Host, HostEvent, NOBODY_LISTENS, course};
use crate::attempts::now_ms;
use crate::extension::{extension_key, is_permitted, respond, uses_indiegala};
use crate::notify;
use crate::schedule::{self, ALARMS_KEY, Alarm};
use crate::storage::{BADGE_KEY, INSTALLED_KEY, Storage};
use crate::upstream::{UPSTREAM, store_host};

/// Upstream's: the main window's welcome card is due, or was answered.
const WELCOME_KEY: &str = "local:welcomePending";

/// A call of the background's that a page has yet to answer.
pub struct OpenCall {
    pub tab: u64,
    responder: UriSchemeResponder,
    deadline: Instant,
    /// The store asked, for a request of the background's.
    host: Option<String>,
}

impl Host {
    pub fn handle_call(&mut self, call: &Value, responder: UriSchemeResponder) {
        self.background_state.hear();
        match call["op"].as_str() {
            Some("fetch") => self.start_fetch(call, responder),
            Some("execute") => self.start_execute(call, responder),
            Some("tabMessage") => self.start_message(call, responder),
            Some("tabCreate") => self.tabs_to_open.push_back((call["url"].as_str().unwrap_or_default().into(), responder)),
            _ => {
                let result = self.answer_call(call);
                respond(responder, result);
            }
        }
    }

    fn answer_call(&mut self, call: &Value) -> Result<Value, String> {
        let text = |name: &str| call[name].as_str().ok_or(format!("no {name}"));
        match text("op")? {
            "start" => Ok(self.start()),
            "alive" => Ok(Value::Null),
            // See `askPrime` in page/background.ts.
            "primeSignedOut" => {
                self.sign_ins.note_prime_signed_out();
                Ok(Value::Null)
            }
            "installed" => {
                self.note_version();
                Ok(Value::Null)
            }
            "redeemedCounted" => {
                self.update(REDEEMED_KEY, codes::without_counted);
                Ok(Value::Null)
            }
            "idle" => {
                self.background_state.note_idle(call["received"].as_u64());
                Ok(Value::Null)
            }
            "failed" => {
                self.failure = Some(format!("upstream's background failed: {}", text("reason")?));
                Ok(Value::Null)
            }
            "reply" => {
                self.reply_to_page(call);
                Ok(Value::Null)
            }
            // `lootnap claim <address>`: the run before it only lists.
            "storageGet" if call["key"] == "local:listOnly" && self.product.is_some() => Ok(json!(true)),
            "storageGet" => {
                let key = extension_key(text("key")?)?;
                let value = self.storage.get(key).clone();
                if key == CODES_KEY {
                    self.codes_read = value.clone();
                }
                Ok(value)
            }
            "storageSet" if is_answered_welcome(&self.storage, text("key")?, &call["value"]) => Ok(Value::Null),
            "storageSet" if call["key"] == CODES_KEY => {
                let read = std::mem::take(&mut self.codes_read);
                self.update_for_page(CODES_KEY, |storage| codes::merged(&read, &call["value"], storage.get(CODES_KEY)))
            }
            "storageSet" => self.store_for_page(extension_key(text("key")?)?, call["value"].clone()),
            "badge" => {
                self.store(BADGE_KEY, json!(text("text")?));
                Ok(Value::Null)
            }
            // Its games are not kept as told either, so the next run finds them new again.
            "notify" if self.trigger == Trigger::DryRun => Ok(Value::Null),
            "notify" => {
                // Refused, upstream tries again at its next check.
                let is_shown = notify::try_show(text("title")?, text("message")?);
                is_shown.then_some(Value::Null).ok_or("the system did not take the notification".into())
            }
            "hasPermission" => Ok(json!(is_permitted(call, uses_indiegala(&self.storage), || !notify::is_denied()))),
            "alarmCreate" => {
                let alarm: Alarm = serde_json::from_value(call["alarm"].clone()).map_err(|error| error.to_string())?;
                self.update_alarms(|storage| schedule::with_alarm(storage, alarm));
                Ok(Value::Null)
            }
            "alarmGet" => {
                let name = text("name")?;
                Ok(json!(schedule::alarm(&self.storage, name)))
            }
            "alarmClear" => {
                let name = text("name")?;
                self.update_alarms(|storage| schedule::without_alarm(storage, name));
                Ok(json!(true))
            }
            "registeredScripts" => Ok(json!(self.registered)),
            "registerScripts" => {
                for script in call["scripts"].as_array().into_iter().flatten() {
                    if !UPSTREAM.scripts.iter().any(|known| script["id"] == known.id.as_str()) {
                        return Err("unknown content script".into());
                    }
                    self.registered.push(script.clone());
                }
                Ok(Value::Null)
            }
            "unregisterScripts" => {
                let ids = call["ids"].as_array().cloned().unwrap_or_default();
                self.registered.retain(|script| !ids.contains(&script["id"]));
                Ok(Value::Null)
            }
            "tabGet" => self.describe_tab(call),
            "tabQuery" => Ok(self.query_tabs(call)),
            "tabUpdate" => {
                if let Some(address) = call["url"].as_str() {
                    self.send_tab(tab_id(call), address)?;
                }
                if call["active"] == true && self.trigger != Trigger::SignIns {
                    self.show_tab(tab_id(call));
                }
                self.describe_tab(call)
            }
            "tabRemove" => {
                self.describe_tab(call)?;
                self.close_tab(tab_id(call));
                Ok(Value::Null)
            }
            // Upstream asks whether the user is in the browser before it selects a tab in a quiet run. Lootnap shows
            // none there, so the answer is yes, which is also upstream's when it cannot tell.
            "lastFocusedWindow" => Ok(json!({ "focused": true })),
            "windowUpdate" => {
                let tab = self.tabs.get(&call["windowId"].as_u64().unwrap_or(0)).filter(|tab| tab.is_shown);
                if let Some(tab) = tab.filter(|_| call["drawAttention"] == true) {
                    let _ = tab.window.request_user_attention(Some(UserAttentionType::Informational));
                }
                Ok(Value::Null)
            }
            op => Err(format!("unknown call {op}")),
        }
    }

    fn start(&mut self) -> Value {
        self.background_state.is_started = true;
        // Each stays until upstream has counted it: a run may be cut off, one that only looks by any click.
        let redeemed = self.storage.get(REDEEMED_KEY).as_array().cloned().unwrap_or_default();
        // An install or an update is for a run that does all that upstream does then.
        if self.trigger == Trigger::SignIns {
            return json!({ "installed": null, "message": self.trigger.first_message(false), "redeemed": redeemed, "alarms": [], "startup": false });
        }
        // Upstream's default is once a day, on a new date. Its own rule that a game is tried again only a day later
        // (three hours when it ends soon) then often skips the next day's run, so Lootnap looks more often.
        self.store_if_unset("local:claimFrequency", json!(UPSTREAM.claim_frequency));
        let installed = installed_event(self.storage.get(INSTALLED_KEY).as_str(), &UPSTREAM.version);

        let is_scheduled = self.trigger == Trigger::Scheduled;
        if is_scheduled {
            let now = now_ms();
            self.fired = schedule::alarms(self.storage.get(ALARMS_KEY)).into_iter().filter(|alarm| alarm.is_due(now)).collect();
        }
        let message = self.message.take().or(self.trigger.first_message(self.product.is_some()));
        json!({ "installed": installed, "message": message, "redeemed": redeemed, "alarms": self.fired, "startup": is_scheduled })
    }

    /// Upstream has done what it does after an install or an update. A run that is cut off before that leaves it to the next.
    fn note_version(&mut self) {
        let installed = installed_event(self.storage.get(INSTALLED_KEY).as_str(), &UPSTREAM.version);
        for (key, value) in version_values(installed.as_ref(), &UPSTREAM.version) {
            if key == WELCOME_KEY {
                self.store_if_unset(key, value);
            } else {
                self.store(key, value);
            }
        }
    }

    /// Not over what the user picked in the main window a moment ago.
    fn store_if_unset(&mut self, key: &str, value: Value) {
        self.update(key, |storage| Some(storage.get(key).clone()).filter(|stored| !stored.is_null()).unwrap_or(value));
    }

    /// The background's `fetch`: a hidden page of that very host makes the request, so it carries the store's
    /// cookies, is no cross-site request and can reach no other site.
    fn start_fetch(&mut self, call: &Value, responder: UriSchemeResponder) {
        let Some(host) = call["url"].as_str().and_then(store_host) else {
            return respond(responder, Err("not a store's address".into()));
        };
        self.asked_hosts.entry(host.clone()).or_insert(false);
        let open = self.tabs.iter().find(|(_, tab)| tab.fetches_for.as_deref() == Some(&host)).map(|(id, _)| *id);
        // A page that is small on most sites, with no scripts of the store's. IndieGala answers it with a page of its
        // own, scripts included.
        let tab = match open {
            Some(id) => Ok(id),
            None => self.open_window(&format!("https://{host}/robots.txt"), "Lootnap", false, &[], Some(host.clone()), false),
        };
        match tab {
            Ok(id) => {
                let n = self.open_call(id, responder, Some(host));
                let item = json!({ "kind": "fetch", "n": n, "url": call["url"], "init": call["init"] });
                self.tabs.get_mut(&id).expect("the tab is open").mailbox.push(item);
            }
            Err(error) => respond(responder, Err(error)),
        }
    }

    fn start_message(&mut self, call: &Value, responder: UriSchemeResponder) {
        let id = tab_id(call);
        if let Err(error) = self.describe_tab(call) {
            return respond(responder, Err(error));
        }
        if matches!(call["message"]["action"].as_str(), Some("claimGames")) {
            self.update(course::RUN_KEY, course::claiming);
            let tab = self.tabs.get_mut(&id).expect("the tab is open");
            // Sent again when the page was not listening yet.
            tab.claim.get_or_insert_with(|| Claim::new(&self.storage, &tab.opened_url));
        }
        if !self.tabs[&id].page.is_here() {
            return respond(responder, Err(NOBODY_LISTENS.into()));
        }
        let n = self.open_call(id, responder, None);
        let item = json!({ "kind": "message", "n": n, "message": call["message"] });
        self.tabs.get_mut(&id).expect("the tab is open").mailbox.push(item);
    }

    fn start_execute(&mut self, call: &Value, responder: UriSchemeResponder) {
        let id = tab_id(call);
        if let Err(error) = self.describe_tab(call) {
            return respond(responder, Err(error));
        }
        if let Some(source) = call["source"].as_str() {
            // As a browser without host permission: never on a page that has left the stores.
            if store_host(self.tabs[&id].page.url.as_str()).is_none() {
                return respond(responder, Err("Cannot access contents of the page".into()));
            }
            if self.tabs[&id].is_fabs() {
                if self.fab.is_about_held(&call["args"]) {
                    return respond(responder, Err("held for the next run".into()));
                }
                self.fab.note_request(&self.storage, self.started_at, now_ms());
                if call["args"][0]["kind"] == "add" {
                    self.update(course::RUN_KEY, course::claiming);
                }
            }
            let n = self.open_call(id, responder, None);
            let events = self.events.clone();
            self.handle.execute(&self.tabs[&id].window, n, source, &call["args"], move |raw| {
                let _ = events.send(HostEvent::Executed(n, raw));
            });
            return;
        }
        for file in call["files"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let script = file.trim_start_matches('/').trim_start_matches("content-scripts/").trim_end_matches(".js");
            self.tabs.get_mut(&id).expect("the tab is open").mailbox.push(json!({ "kind": "run", "script": script }));
        }
        respond(responder, Ok(Value::Null));
    }

    pub fn handle_executed(&mut self, n: u64, raw: &str) {
        let outcome = serde_json::from_str::<(String, Option<String>)>(raw)
            .ok()
            .and_then(|(_, json)| serde_json::from_str::<Value>(&json?).ok());
        match outcome {
            // Its promise's result comes as an entry.
            Some(outcome) if outcome["pending"] == true => {}
            Some(outcome) if outcome["error"].is_string() => self.settle_call(n, Err(outcome["error"].to_string())),
            Some(outcome) => self.settle_call(n, Ok(outcome["value"].clone())),
            None => self.settle_call(n, Err("the page did not run it".into())),
        }
    }

    fn open_call(&mut self, tab: u64, responder: UriSchemeResponder, host: Option<String>) -> u64 {
        let n = self.next_number();
        self.open_calls.insert(n, OpenCall { tab, responder, deadline: Instant::now() + CALL_TIMEOUT, host });
        n
    }

    /// A page has taken the request, and gives it its own time from now on.
    pub fn restart_call(&mut self, n: u64) {
        if let Some(call) = self.open_calls.get_mut(&n) {
            call.deadline = Instant::now() + CALL_TIMEOUT;
        }
    }

    pub fn settle_call(&mut self, n: u64, result: Result<Value, String>) {
        if let Some(call) = self.open_calls.remove(&n) {
            if let Some(tab) = self.tabs.get_mut(&call.tab) {
                tab.kept_until = tabs::kept_until(tab.kept_until, &result, Instant::now());
            }
            if let Some(host) = call.host.filter(|_| result.is_ok()) {
                self.sign_ins.note_fetched(&host, result.as_ref().unwrap_or(&Value::Null));
                self.asked_hosts.insert(host, true);
            }
            respond(call.responder, result);
        }
    }

    pub fn expire_calls(&mut self) {
        let now = Instant::now();
        let late: Vec<u64> = self.open_calls.iter().filter(|(_, call)| now >= call.deadline).map(|(n, _)| *n).collect();
        for n in late {
            // Gone when closing the tab of the one before settled it.
            let Some(id) = self.open_calls.get(&n).map(|call| call.tab) else {
                continue;
            };
            self.settle_call(n, Err("the page did not answer".into()));
            let Some(tab) = self.tabs.get(&id) else {
                continue;
            };
            // A request tab's own time limit is shorter, so its answers no longer come through. A store page that has
            // not even taken a message by now hangs, and upstream would send it the same one up to 20 times.
            if tab.fetches_for.is_some() || tab.mailbox.holds(n) {
                self.close_tab(id);
            }
        }
    }
}

/// `runtime.onInstalled`, which upstream gets on its first run and once after each update.
fn installed_event(stored: Option<&str>, version: &str) -> Option<Value> {
    match stored {
        Some(stored) if stored == version => None,
        Some(stored) => Some(json!({ "reason": "update", "previousVersion": stored })),
        None => Some(json!({ "reason": "install" })),
    }
}

/// Whether the background says that the welcome is due after the user, in a window opened during the first run, answered it.
fn is_answered_welcome(storage: &Storage, key: &str, value: &Value) -> bool {
    key == WELCOME_KEY && *value == true && *storage.get(key) == false
}

/// Stored in this order. Until there is a version, the main window shows the welcome card by itself (`page_values` in
/// src/window.rs), so one opened in between shows it as well.
fn version_values(installed: Option<&Value>, version: &str) -> Vec<(&'static str, Value)> {
    let is_new = installed.is_some_and(|event| event["reason"] == "install");
    let welcome = is_new.then_some((WELCOME_KEY, json!(true)));
    welcome.into_iter().chain([(INSTALLED_KEY, json!(version))]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_opened_at_any_moment_of_the_first_start_shows_the_welcome() {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-version-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        for (key, value) in version_values(installed_event(None, "2.0").as_ref(), "2.0") {
            storage.set(key, value).unwrap();
            assert!(storage.get(INSTALLED_KEY).is_null() || *storage.get("local:welcomePending") == true, "after {key}");
        }
        assert_eq!(storage.get(INSTALLED_KEY), "2.0");
        for stored in ["1.9", "2.0"] {
            let values = version_values(installed_event(Some(stored), "2.0").as_ref(), "2.0");
            assert_eq!(values, [(INSTALLED_KEY, json!("2.0"))], "nobody new, so no welcome");
        }
    }

    /// U33.2
    #[test]
    fn a_welcome_the_user_answered_does_not_come_back() {
        let mut storage = Storage::open(std::env::temp_dir().join("lootnap-welcome-test-missing/storage.json")).unwrap();
        storage.keep_nothing();
        assert!(!is_answered_welcome(&storage, WELCOME_KEY, &json!(true)));
        storage.set(WELCOME_KEY, json!(false)).unwrap();
        assert!(is_answered_welcome(&storage, WELCOME_KEY, &json!(true)));
        assert!(!is_answered_welcome(&storage, "local:active", &json!(true)));
        let welcome = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/welcome.ts");
        assert!(welcome.contains(&format!("\"{}\"", WELCOME_KEY.strip_prefix("local:").unwrap())));
    }

    #[test]
    fn upstream_hears_of_an_install_and_of_each_update_once() {
        assert_eq!(installed_event(None, "2.0"), Some(json!({ "reason": "install" })));
        assert_eq!(installed_event(Some("1.9"), "2.0"), Some(json!({ "reason": "update", "previousVersion": "1.9" })));
        assert_eq!(installed_event(Some("2.0"), "2.0"), None);
    }
}
