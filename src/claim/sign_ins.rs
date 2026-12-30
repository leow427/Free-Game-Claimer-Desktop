//! Whether "Signed in" is still true. A run looks at each sign-in that nothing in it has proved, once upstream is done
//! (docs/signed-in.md).

use std::collections::{BTreeSet, VecDeque};
use std::io::{self, Write};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::Url;

use super::options::Trigger;
use super::{Host, LAST_OPENED_KEY, fab, recheck, renewal};
use crate::attempts::{self, Event, PageState, now_ms};
use crate::pages::{self, Entry};
use crate::schedule;
use crate::storage::Storage;
use crate::upstream::{Store, UPSTREAM, epic_page, epic_product_key};

/// By store, when it last said that the user is signed in, in Unix milliseconds.
pub const SEEN_KEY: &str = "lootnap:signInsSeen";
const EPIC_SIGN_OUTS_KEY: &str = "local:epicSignOuts";
const SIGN_OUT_WINDOW_MS: u64 = 14 * 24 * HOUR_MS;
const MAX_SIGN_OUTS: usize = 10;
const HOUR_MS: u64 = 60 * 60 * 1000;
/// In a run that claims too. One that does nothing else asks for a fresher proof (src/claim/recheck.rs).
const LOOK_AFTER_MS: u64 = 30 * 60 * 1000;
/// For so long "signed in" is believed without a new proof.
const BELIEVED_MS: u64 = 24 * HOUR_MS;
/// An hour more for the tray, so that a daily run comes first.
const EXPIRES_AFTER_MS: u64 = BELIEVED_MS + HOUR_MS;
/// How long Fab's own page may take to bring a sign-in back once it is there and shows no check.
const FAB_SETTLES: Duration = Duration::from_secs(5);
/// A page that has not finished by then counts as loaded: a video in a hidden one can keep it from ever finishing.
pub const FAB_LOADS: Duration = Duration::from_secs(15);
/// When Steam last refused upstream, which then leaves it alone for so long: asking on may prolong a block (utils/steamGames.ts).
const STEAM_REFUSED_KEY: &str = "local:steamRefusedAt";
const STEAM_REST_MS: u64 = 23 * HOUR_MS;
const LOOK_TIMEOUT: Duration = Duration::from_secs(30);
/// For the page of a game that waits for the user, as long as upstream gives one that says it is loading, and a little for its script.
const PRODUCT_TIMEOUT: Duration = Duration::from_secs(60);
const PROBE_INTERVAL: Duration = Duration::from_secs(1);

/// The page a look opens. Upstream's script says there whether the user is signed in.
fn front_page(store: &Store) -> Option<&'static str> {
    match store.id.as_str() {
        "epic" => Some("https://store.epicgames.com/"),
        "steam" => Some("https://store.steampowered.com/"),
        "gog" => Some("https://www.gog.com/"),
        "indiegala" => Some("https://freebies.indiegala.com/"),
        _ => None,
    }
}

/// Whether the store is not to be asked for now.
pub fn is_left_alone(store: &Store, storage: &Storage, now: u64) -> bool {
    let refused_at = storage.get(STEAM_REFUSED_KEY).as_str().and_then(attempts::parse_utc);
    store.id == "steam" && refused_at.is_some_and(|at| at <= now && now - at < STEAM_REST_MS)
}

/// The same, or None while the store is not to be asked.
fn page_to_open(store: &Store, storage: &Storage, now: u64) -> Option<&'static str> {
    front_page(store).filter(|_| !is_left_alone(store, storage, now))
}

/// How the background asks a store that has no such page, in page/background.ts.
fn ask_in_background(store: &Store) -> Option<&'static str> {
    match store.id.as_str() {
        "fab" => Some("__lootnap.askFab()"),
        "prime" => Some("__lootnap.askPrime()"),
        _ => None,
    }
}

pub fn epic() -> &'static Store {
    UPSTREAM.stores.iter().find(|store| store.platform == attempts::EPIC).expect("Epic is a store")
}

pub fn login_key(store: &Store) -> String {
    format!("local:{}", store.login_key)
}

/// None if nobody signed in there as far as Lootnap knows, or before it kept the time.
pub fn seen_at(storage: &Storage, store: &Store) -> Option<u64> {
    storage.get(SEEN_KEY)[&store.id].as_u64()
}

/// A time ahead of now means the clock was set back.
fn is_old(seen: Option<u64>, limit: u64, now: u64) -> bool {
    seen.is_none_or(|at| at > now || now - at >= limit)
}

/// `is_proven`: this run heard from the store. One that nobody ever signed in to is left alone. `limit`: how old a proof may be.
fn needs_look(is_on: bool, recorded: &Value, seen: Option<u64>, is_proven: bool, limit: u64, now: u64) -> bool {
    let may_be_signed_in = *recorded == true || recorded.is_null() && seen.is_some();
    is_on && may_be_signed_in && !is_proven && is_old(seen, limit, now)
}

/// Whether Epic gets a look for another try to renew its sign-in, which a run that knows it as signed out would not take.
fn needs_retry(store: &Store, is_on: bool, recorded: &Value, is_proven: bool) -> bool {
    store.platform == attempts::EPIC && is_on && *recorded != true && !is_proven
}

/// What is recorded after a look, and the store's time in `SEEN_KEY`. `answer`: None if there was none, which proves nothing.
fn after_look(recorded: &Value, seen: Option<u64>, answer: Option<bool>, now: u64) -> (Value, Option<u64>) {
    match answer {
        Some(true) => (json!(true), Some(now)),
        // Asked only since its switch went on. The extension takes that for no sign-out either.
        Some(false) if recorded.is_null() && seen.is_none() => (Value::Null, None),
        Some(false) => (json!(false), None),
        None if *recorded == false || !is_old(seen, BELIEVED_MS, now) => (recorded.clone(), seen),
        // The next run is to look again, which it does only where there is a time.
        None => (Value::Null, seen.or(Some(0))),
    }
}

pub fn keep_time(storage: &mut Storage, store: &Store, at: Option<u64>) -> io::Result<()> {
    storage.update(SEEN_KEY, |storage| {
        let mut times = storage.get(SEEN_KEY).as_object().cloned().unwrap_or_default();
        match at {
            Some(at) => times.insert(store.id.clone(), json!(at)),
            None => times.remove(&store.id),
        };
        if times.is_empty() { Value::Null } else { json!(times) }
    })?;
    Ok(())
}

/// What a look goes by. Upstream forgets "signed out" for a page that is to find out, which may not have opened or said a word.
/// `was_signed_out`: Epic was so when the run began.
fn known(recorded: &Value, store: &Store, was_signed_out: bool) -> Value {
    let is_forgotten = was_signed_out && store.platform == attempts::EPIC && recorded.is_null();
    if is_forgotten { json!(false) } else { recorded.clone() }
}

/// Whether the run has found out that the user is signed out. `before`: as `known` has it.
fn is_news(before: &Value, recorded: &Value) -> bool {
    *recorded == false && *before != false
}

/// The store has just said whether the user is signed in.
pub fn note(storage: &mut Storage, store: &Store, is_signed_in: bool, now: u64) -> io::Result<()> {
    keep_time(storage, store, is_signed_in.then_some(now))?;
    if is_signed_in && store.platform == attempts::EPIC {
        renewal::forget_failures(storage)?;
    }
    recheck::note_asked(storage, store)
}

/// Whether `new`, before it is written, ends a sign-in that was known. Said again, it ends none.
pub fn is_sign_out(storage: &Storage, key: &str, new: &Value) -> bool {
    *new == false && *storage.get(key) == true || is_unheard_sign_out(storage, key, new)
}

/// As upstream's background counts one for its hint that Epic keeps signing the user out: `withSignOut` in utils/epicSignOuts.ts. For a
/// store's window, where that does not run. In a run it hears of each (`Host::announce`).
pub fn count_sign_out(storage: &mut Storage, now: u64) -> io::Result<()> {
    storage.update(EPIC_SIGN_OUTS_KEY, |storage| {
        let is_kept = |at: &&Value| at.as_str().and_then(attempts::parse_utc).is_some_and(|at| at <= now && now - at < SIGN_OUT_WINDOW_MS);
        let kept = storage.get(EPIC_SIGN_OUTS_KEY).as_array().into_iter().flatten().filter(is_kept).cloned();
        let all: Vec<Value> = kept.chain([json!(attempts::format_utc(now))]).collect();
        json!(all[all.len().saturating_sub(MAX_SIGN_OUTS)..])
    })?;
    Ok(())
}

/// What may bring a proof before "signed in" expires.
#[derive(Clone, Copy, Default)]
pub struct Runs {
    /// One is at it.
    pub is_running: bool,
    /// One starts within the hour (`schedule::may_start`).
    pub is_coming: bool,
    /// When the last one that is over had started.
    pub last: Option<u64>,
}

impl Runs {
    /// Whether a proof of `seen`, too old by now, is believed until the next run. One that has started since it was too old brought no
    /// other, and the next may end in the same way.
    fn hold(self, seen: u64) -> bool {
        self.is_running || self.is_coming && self.last.is_none_or(|start| start < seen + EXPIRES_AFTER_MS)
    }
}

/// Upstream counts a sign-out only where it was told of the sign-in, and never heard that the tray no longer knew. Before `new` is
/// written: "signed out" takes the store's time out, so upstream's own way from "signed out" to "not known" and back is none.
pub fn is_unheard_sign_out(storage: &Storage, key: &str, new: &Value) -> bool {
    let is_known = || UPSTREAM.stores.iter().any(|store| login_key(store) == key && seen_at(storage, store).is_some());
    *new == false && storage.get(key).is_null() && is_known()
}

/// For the tray, whatever the settings say of when a run comes: one may fail, or be weeks away.
pub fn forget_outdated(storage: &mut Storage, runs: Runs, now: u64) -> io::Result<()> {
    let is_signed_in = |store: &&Store| *storage.get(&login_key(store)) == true;
    let stores: Vec<&Store> = UPSTREAM.stores.iter().filter(is_signed_in).collect();
    for store in stores {
        match seen_at(storage, store).filter(|at| *at <= now) {
            // From before Lootnap kept the time, or the clock was set back. The next run looks.
            None if !runs.is_running => keep_time(storage, store, Some(now.saturating_sub(LOOK_AFTER_MS)))?,
            Some(at) if now - at >= EXPIRES_AFTER_MS && !runs.hold(at) => {
                storage.swap(&login_key(store), &json!(true), Value::Null)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// How old a store's proof has to be for a look in that run. None: only a store that is wanted gets one. `is_for_some`: the tray has
/// named those to ask. Or an hour is chosen, for which a run starts every hour, and this one was not at that hour, so it claims nothing.
fn look_after(trigger: Trigger, is_for_some: bool) -> Option<u64> {
    match trigger {
        Trigger::SignIns | Trigger::Scheduled if is_for_some => None,
        Trigger::SignIns => Some(recheck::FRESH_MS),
        _ => Some(LOOK_AFTER_MS),
    }
}

/// What a page in a look's window may say: whether its store shows the user as signed in.
pub fn reported_sign_in(store: &Store, host: &str, entry: &Entry) -> Option<bool> {
    // Fab's page has no script of upstream's.
    let is_report = front_page(store).is_some() && entry.kind == "storageSet" && entry.key == login_key(store) && pages::may_write(host, &entry.key, &entry.value);
    entry.value.as_bool().filter(|_| is_report)
}

/// After a scheduled run that asked no store, or not all: has those asked that it would have looked at.
pub fn want_unasked(storage: &mut Storage, now: u64) -> io::Result<()> {
    let is_unasked = |store: &&Store| {
        let is_on = store.is_switched_on(storage) && !is_left_alone(store, storage, now);
        needs_look(is_on, storage.get(&login_key(store)), seen_at(storage, store), false, LOOK_AFTER_MS, now)
    };
    let unasked: Vec<&Store> = UPSTREAM.stores.iter().filter(is_unasked).collect();
    unasked.into_iter().try_for_each(|store| recheck::want(storage, store, now))
}

/// Runs page/epic-owned.ts in a look at a game's page.
fn owned_script() -> Value {
    json!({ "id": "epicOwned", "matches": ["https://store.epicgames.com/*"], "allFrames": false })
}

/// What that script says of the game `key`: whether the user has it. `page`: where the webview says the window is. None: it is not that
/// script's word, or on another page.
fn reported_owned(key: &str, page: &Url, entry: &Entry) -> Option<bool> {
    let is_there = |address: &str| epic_product_key(address).as_deref() == Some(key);
    (entry.kind == "epicPage" && is_there(page.as_str()) && is_there(&entry.url)).then(|| entry.value == "owned")
}

#[derive(Debug, PartialEq)]
enum LookStep {
    Wait,
    End,
    /// The game's page did not say whether the user is signed in.
    OpenFrontPage,
}

/// `is_read`: a game's page has said what it shows. None at any other page.
fn look_step(answer: Option<bool>, is_read: Option<bool>, is_gone: bool, open_for: Duration) -> LookStep {
    match (answer, is_read) {
        (Some(true), Some(false)) if !is_gone && open_for < PRODUCT_TIMEOUT => LookStep::Wait,
        (Some(_), _) => LookStep::End,
        (None, _) if !is_gone && open_for < LOOK_TIMEOUT => LookStep::Wait,
        (None, Some(_)) => LookStep::OpenFrontPage,
        (None, None) => LookStep::End,
    }
}

#[derive(Debug, PartialEq)]
enum FabStep {
    Wait,
    OpenPage,
    AskAgain,
    SignedOut,
}

/// Upstream asks Fab from a bare page, where it takes no 401 for a sign-out: Fab's own page may bring the sign-in back. `is_refused`:
/// Fab has answered 401 to the last question. `clear_for`: how long its own page has been there without a check.
fn fab_step(is_refused: bool, is_page_open: bool, clear_for: Option<Duration>, is_asked_again: bool) -> FabStep {
    match (is_page_open, is_asked_again) {
        (false, _) if is_refused => FabStep::OpenPage,
        (true, false) if clear_for.is_some_and(|time| time >= FAB_SETTLES) => FabStep::AskAgain,
        (true, true) if is_refused => FabStep::SignedOut,
        _ => FabStep::Wait,
    }
}

#[derive(Default)]
pub struct SignIns {
    /// The stores this run heard from, by id.
    proven: BTreeSet<&'static str>,
    /// Those still to look at. None until upstream is done.
    due: Option<VecDeque<&'static Store>>,
    is_done: bool,
    open: Option<Look>,
    /// Those a look found signed out.
    pub signed_out: Vec<&'static str>,
}

struct Look {
    store: &'static Store,
    /// None: the background asks, always for Prime Gaming and until its own page is needed for Fab.
    window: Option<u64>,
    since: Instant,
    probed_at: Option<Instant>,
    answer: Option<bool>,
    /// The game whose page is open, by upstream's key, and whether it has been read.
    product: Option<(String, bool)>,
    /// Fab's alone, as `fab_step` has them.
    is_refused: bool,
    clear_since: Option<Instant>,
    is_asked_again: bool,
}

impl Look {
    fn new(store: &'static Store, window: Option<u64>) -> Look {
        let since = Instant::now();
        Look { store, window, since, probed_at: None, answer: None, product: None, is_refused: false, clear_since: None, is_asked_again: false }
    }

    /// What Fab said beside a page that shows a check, or that is gone, proves nothing: it is asked anew.
    fn settle(&mut self, is_clear: bool) {
        if is_clear {
            self.clear_since.get_or_insert_with(Instant::now);
        } else {
            (self.clear_since, self.is_asked_again) = (None, false);
        }
    }
}

impl SignIns {
    /// `is_over`: upstream has nothing left to do.
    pub fn has_turn(&self, is_over: bool) -> bool {
        self.is_looking() || is_over && !self.is_done
    }

    pub fn is_done(&self) -> bool {
        self.is_done
    }

    /// Upstream may have something to do again: it heard what the looks found.
    pub fn end(&mut self) {
        self.is_done = true;
    }

    pub fn is_looking(&self) -> bool {
        self.due.is_some() && !self.is_done
    }

    /// The store whose front page is open in that tab.
    pub fn store_in(&self, tab: u64) -> Option<&'static Store> {
        self.open.as_ref().filter(|look| look.window == Some(tab)).map(|look| look.store)
    }

    /// What a game's page shows, if that is what the entry says: the game's key, and whether the user has it.
    pub fn read_product(&mut self, page: &Url, entry: &Entry) -> Option<(String, bool)> {
        let (key, is_read) = self.open.as_mut()?.product.as_mut()?;
        let is_owned = reported_owned(key, page, entry)?;
        *is_read = true;
        Some((key.clone(), is_owned))
    }

    pub fn answer(&mut self, is_signed_in: bool) {
        if let Some(look) = &mut self.open {
            look.answer.get_or_insert(is_signed_in);
        }
    }

    pub fn note_prime_signed_out(&mut self) {
        if self.open.as_ref().is_some_and(|look| look.store.id == "prime") {
            self.answer(false);
        }
    }

    /// What the page in that tab looks like. `is_usable`: it has loaded, or never finishes.
    pub fn note_page(&mut self, tab: u64, page: &PageState, is_usable: bool) {
        let Some(look) = self.open.as_mut().filter(|look| look.window == Some(tab)) else {
            return;
        };
        if look.store.platform == fab::FAB {
            let is_fabs = page.origin.strip_prefix("https://") == Some(fab::HOST);
            look.settle(is_usable && is_fabs && !page.security_check && !page.captcha);
        } else if let Some(is_signed_in) = page.signed_in {
            self.answer(is_signed_in);
        }
    }

    /// Upstream records only a sign-in there, so its "signed out" is read from the answer itself.
    pub fn note_fetched(&mut self, host: &str, answer: &Value) {
        if let Some(look) = self.open.as_mut().filter(|look| look.store.platform == fab::FAB) {
            look.is_refused |= host == fab::HOST && answer["status"] == 401;
        }
    }
}

impl Host {
    /// Upstream's background or a store's page has written `key`.
    pub fn note_sign_in(&mut self, key: &str, is_signed_in: bool) {
        let Some(store) = UPSTREAM.stores.iter().find(|store| login_key(store) == key) else {
            return;
        };
        self.sign_ins.proven.insert(&store.id);
        if let Err(error) = note(&mut self.storage, store, is_signed_in, now_ms()) {
            let _ = writeln!(std::io::stderr(), "lootnap: could not save {SEEN_KEY}: {error}");
        }
    }

    /// Once upstream is done, in each turn of the run's loop. True: there is nothing left to look at.
    pub fn look_at_sign_ins(&mut self) -> bool {
        if self.sign_ins.due.is_none() {
            self.has_asked = Some(!self.asked_hosts.is_empty());
            let due = self.sign_ins_to_look_at();
            if !due.is_empty() {
                // As at the end of a run. A look's page is never open beside another.
                self.close_all_tabs();
            }
            self.sign_ins.due = Some(due);
        }
        if self.renewal.is_some() {
            return false;
        }
        if self.sign_ins.open.is_some() {
            self.follow_look();
            return false;
        }
        match self.sign_ins.due.as_mut().and_then(VecDeque::pop_front) {
            Some(store) => {
                self.start_look(store);
                false
            }
            None => true,
        }
    }

    fn sign_ins_to_look_at(&self) -> VecDeque<&'static Store> {
        if self.is_for_one_game {
            return VecDeque::new();
        }
        let now = now_ms();
        let is_counted = *self.storage.get(LAST_OPENED_KEY) != self.last_opened;
        let limit = look_after(self.trigger, !self.stores_to_ask.is_empty() || schedule::is_on_the_hour(&self.storage) && !is_counted);
        let is_due = |store: &&Store| {
            let (recorded, is_proven) = (self.storage.get(&login_key(store)), self.sign_ins.proven.contains(store.id.as_str()));
            let is_on = store.is_switched_on(&self.storage);
            let is_named = self.stores_to_ask.contains(&store.id) && *recorded != false;
            let is_wanted = is_on && !is_proven && (is_named || recheck::is_wanted(&self.storage, store));
            // Not in a run that asks no store.
            let may_try = limit.is_some() && !self.is_renewal_tried && renewal::is_tried_again(&self.storage, self.trigger);
            let is_retry = may_try && needs_retry(store, is_on, recorded, is_proven);
            is_wanted || is_retry || limit.is_some_and(|limit| needs_look(is_on, recorded, seen_at(&self.storage, store), is_proven, limit, now))
        };
        let mut due: Vec<&Store> = UPSTREAM.stores.iter().filter(is_due).collect();
        // Last: upstream asks these again for a while when they do not answer, which would open a page beside the next store's.
        due.sort_by_key(|store| ask_in_background(store).is_some());
        due.into()
    }

    /// Each stays for a while after its answer. A look's page is never open beside another.
    fn close_unused_request_tabs(&mut self) {
        let is_unused = |id: &u64| !self.open_calls.values().any(|call| call.tab == *id);
        let unused: Vec<u64> = self.tabs.iter().filter(|(id, tab)| tab.fetches_for.is_some() && is_unused(id)).map(|(id, _)| *id).collect();
        unused.into_iter().for_each(|id| self.close_tab(id));
    }

    fn start_look(&mut self, store: &'static Store) {
        self.close_unused_request_tabs();
        if store.platform == attempts::EPIC && self.look_at_a_waiting_game(store) {
            return;
        }
        let window = match page_to_open(store, &self.storage, now_ms()) {
            Some(page) => match self.open_look(page, &store.registrations()) {
                Some(id) => Some(id),
                None => return self.end_look(store, None),
            },
            None => match ask_in_background(store) {
                Some(ask) => {
                    self.eval_in_background(ask);
                    None
                }
                // Steam is left alone.
                None => return self.record_look(store, None),
            },
        };
        self.sign_ins.open = Some(Look::new(store, window));
    }

    /// The user may have claimed it in their own browser. Epic's page for it says too whether they are signed in, so no second one opens.
    fn look_at_a_waiting_game(&mut self, store: &'static Store) -> bool {
        let Some(key) = self.pending.next_look(now_ms()) else {
            return false;
        };
        self.save_pending();
        let scripts: Vec<Value> = store.registrations().into_iter().chain([owned_script()]).collect();
        let Some(id) = self.open_look(&epic_page(&key), &scripts) else {
            return false;
        };
        self.sign_ins.open = Some(Look { product: Some((key, false)), ..Look::new(store, Some(id)) });
        true
    }

    /// It waits for the user no more once they have it. Anything else its page shows changes nothing.
    pub fn note_product(&mut self, key: &str, is_owned: bool) {
        if is_owned {
            self.pending.settle(key);
            self.save_pending();
        }
    }

    fn open_look(&mut self, page: &str, scripts: &[Value]) -> Option<u64> {
        let id = self.open_window(page, "Lootnap", false, scripts, None, false).ok()?;
        self.tabs.get_mut(&id).expect("the tab is open").is_look = true;
        Some(id)
    }

    fn follow_fab(&mut self) {
        let Some(look) = &mut self.sign_ins.open else {
            return;
        };
        // It went on to another page. The next probe says what that is.
        if look.window.and_then(|id| self.tabs.get(&id)).is_some_and(|tab| !tab.page.is_usable_after(FAB_LOADS)) {
            look.settle(false);
        }
        let clear_for = look.clear_since.map(|at| at.elapsed());
        match fab_step(look.is_refused, look.window.is_some(), clear_for, look.is_asked_again) {
            FabStep::Wait => {}
            FabStep::OpenPage => {
                let store = look.store;
                match store.page_url.as_deref().and_then(|page| self.open_look(page, &[])) {
                    Some(id) => self.sign_ins.open = Some(Look::new(store, Some(id))),
                    None => {
                        self.sign_ins.open = None;
                        self.end_look(store, None);
                    }
                }
            }
            FabStep::AskAgain => {
                (look.is_refused, look.is_asked_again) = (false, true);
                self.eval_in_background("__lootnap.askFab()");
            }
            FabStep::SignedOut => look.answer = Some(false),
        }
    }

    fn follow_look(&mut self) {
        let Some(look) = &mut self.sign_ins.open else {
            return;
        };
        // Upstream records itself what its background hears, and nothing had proved it before the look.
        let is_recorded = self.sign_ins.proven.contains(look.store.id.as_str());
        let answer = look.answer.or(self.storage.get(&login_key(look.store)).as_bool().filter(|_| is_recorded));
        // Closed, or its page crashed.
        let is_gone = look.window.is_some_and(|id| !self.tabs.contains_key(&id));
        let step = look_step(answer, look.product.as_ref().map(|(_, is_read)| *is_read), is_gone, look.since.elapsed());
        if step != LookStep::Wait {
            let (store, window) = (look.store, look.window);
            self.sign_ins.open = None;
            if let Some(id) = window {
                self.close_tab(id);
            }
            if step == LookStep::OpenFrontPage
                && let Some(id) = front_page(store).and_then(|page| self.open_look(page, &store.registrations()))
            {
                self.sign_ins.open = Some(Look::new(store, Some(id)));
                return;
            }
            return self.end_look(store, answer);
        }
        // At Epic upstream's script gives up after 5 s, and the header may take longer. At Fab a check may show.
        let is_fab = look.store.platform == fab::FAB;
        if (is_fab || look.store.platform == attempts::EPIC) && look.probed_at.is_none_or(|at| at.elapsed() >= PROBE_INTERVAL) {
            look.probed_at = Some(Instant::now());
            if let Some(id) = look.window {
                self.probe(id);
            }
        }
        if is_fab {
            self.follow_fab();
        }
    }

    fn end_look(&mut self, store: &'static Store, answer: Option<bool>) {
        self.log.record(&Event::SignInChecked { store: store.platform.clone(), signed_in: answer });
        if answer == Some(false) && store.platform == attempts::EPIC && !self.is_renewal_tried {
            self.start_renewal(None);
        } else {
            self.record_look(store, answer);
        }
    }

    /// A renewal that a look started has failed.
    pub fn note_not_renewed(&mut self) {
        self.record_look(epic(), Some(false));
    }

    fn record_look(&mut self, store: &'static Store, answer: Option<bool>) {
        self.looked_at = Some(Instant::now());
        let key = login_key(store);
        let stored = self.storage.get(&key).clone();
        let before = known(&stored, store, self.was_signed_out);
        let (recorded, seen) = after_look(&before, seen_at(&self.storage, store), answer, now_ms());
        if is_news(&before, &recorded) {
            self.sign_ins.signed_out.push(&store.platform);
        }
        // Without an answer what upstream forgot is put back at the run's end (`is_still_signed_out`).
        let is_same = recorded == stored || answer.is_none() && recorded == before;
        let stored = if is_same { Ok(Value::Null) } else { self.store_for_page(&key, recorded) };
        let kept = |storage: &mut Storage| {
            keep_time(storage, store, seen)?;
            if answer.is_none() {
                recheck::note_unanswered(storage, store, now_ms())?;
            }
            recheck::note_asked(storage, store)
        };
        if let Err(error) = stored.and_then(|_| kept(&mut self.storage).map_err(|error| error.to_string())) {
            let _ = writeln!(std::io::stderr(), "lootnap: could not save {key}: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule;

    const NOW: u64 = 1_800_000_000_000;

    fn store(id: &str) -> &'static Store {
        UPSTREAM.stores.iter().find(|store| store.id == id).unwrap()
    }

    fn storage(values: &[(&str, Value)]) -> Storage {
        let mut storage = Storage::open("/nonexistent/lootnap/storage.json".into()).unwrap();
        storage.keep_nothing();
        for (key, value) in values {
            storage.set(key, value.clone()).unwrap();
        }
        storage
    }

    #[test]
    fn a_sign_in_without_a_recent_proof_needs_a_look() {
        let old = Some(NOW - LOOK_AFTER_MS);
        assert!(needs_look(true, &json!(true), old, false, LOOK_AFTER_MS, NOW));
        assert!(needs_look(true, &json!(true), None, false, LOOK_AFTER_MS, NOW), "from before Lootnap kept the time");
        assert!(needs_look(true, &Value::Null, old, false, LOOK_AFTER_MS, NOW), "an earlier look got no answer");
        assert!(needs_look(true, &json!(true), Some(NOW + HOUR_MS), false, LOOK_AFTER_MS, NOW), "the clock was set back");
        assert!(!needs_look(true, &json!(true), Some(NOW - LOOK_AFTER_MS + 1), false, LOOK_AFTER_MS, NOW));
        assert!(!needs_look(false, &json!(true), old, false, LOOK_AFTER_MS, NOW), "switched off");
        assert!(!needs_look(true, &json!(false), old, false, LOOK_AFTER_MS, NOW), "known already");
        assert!(!needs_look(true, &json!(true), old, true, LOOK_AFTER_MS, NOW), "this run heard from it");
        assert!(!needs_look(true, &Value::Null, None, false, LOOK_AFTER_MS, NOW), "nobody ever signed in there");
    }

    /// Nothing else asks them while nobody looks.
    #[test]
    fn each_run_that_claims_by_itself_asks_every_store() {
        let limit = look_after(Trigger::Scheduled, false).unwrap();
        for minutes in [31, 6 * 60] {
            assert!(needs_look(true, &json!(true), Some(NOW - minutes * 60_000), false, limit, NOW), "{minutes}");
        }
        assert_eq!(look_after(Trigger::Scheduled, true), None, "upstream said \"not yet\"");
        assert_eq!(look_after(Trigger::ClaimNow, true), Some(LOOK_AFTER_MS));
        assert_eq!(look_after(Trigger::SignIns, false), Some(recheck::FRESH_MS));
        assert_eq!(look_after(Trigger::SignIns, true), None, "only a store was switched on");
    }

    #[test]
    fn a_looks_answer_is_recorded_and_none_is_no_sign_out() {
        let young = Some(NOW - BELIEVED_MS + 1);
        let old = Some(NOW - BELIEVED_MS);
        for (recorded, seen) in [(json!(true), young), (json!(true), None), (Value::Null, old)] {
            assert_eq!(after_look(&recorded, seen, Some(true), NOW), (json!(true), Some(NOW)));
            assert_eq!(after_look(&recorded, seen, Some(false), NOW), (json!(false), None));
        }
        assert_eq!(after_look(&json!(true), young, None, NOW), (json!(true), young));
        assert_eq!(after_look(&Value::Null, young, None, NOW), (Value::Null, young));
        assert_eq!(after_look(&json!(true), old, None, NOW), (Value::Null, old));
    }

    #[test]
    fn a_sign_in_nobody_knows_any_more_is_looked_at_again() {
        let (recorded, seen) = after_look(&json!(true), None, None, NOW);
        assert_eq!(recorded, Value::Null);
        assert!(needs_look(true, &recorded, seen, false, LOOK_AFTER_MS, NOW));
    }

    #[test]
    fn signed_out_stays_known_and_is_told_once() {
        assert_eq!(after_look(&json!(false), None, None, NOW), (json!(false), None), "no answer proves nothing");
        let (epic, gog) = (store("epic"), store("gog"));
        assert_eq!(known(&Value::Null, epic, true), false, "upstream has forgotten it for a page that said nothing");
        assert_eq!(known(&json!(true), epic, true), true, "a page said so");
        assert_eq!((known(&Value::Null, epic, false), known(&Value::Null, gog, true)), (Value::Null, Value::Null));
        assert_eq!(after_look(&known(&Value::Null, epic, true), None, Some(false), NOW), (json!(false), None));
        assert!(is_news(&json!(true), &json!(false)) && is_news(&Value::Null, &json!(false)));
        assert!(!is_news(&json!(false), &json!(false)), "the user knows");
        assert!(!is_news(&json!(false), &json!(true)) && !is_news(&json!(true), &Value::Null));
    }

    #[test]
    fn a_scheduled_run_that_failed_has_the_stores_asked_that_it_would_have() {
        let mut storage = storage(&[
            ("local:gogCheck", json!(true)), ("local:indieGalaCheck", json!(true)), ("local:primeGamingCheck", json!(false)),
            ("local:epicLoggedIn", json!(true)), ("local:steamLoggedIn", json!(false)), ("local:gogLoggedIn", json!(true)), ("local:primeGamingLoggedIn", json!(true)),
            (SEEN_KEY, json!({ "epic": NOW - LOOK_AFTER_MS, "gog": NOW - LOOK_AFTER_MS + 1, "prime": 5 })),
        ]);
        let wanted = |storage: &Storage| UPSTREAM.stores.iter().filter(|store| recheck::is_wanted(storage, store)).map(|store| store.id.as_str()).collect::<Vec<_>>();
        want_unasked(&mut storage, NOW).unwrap();
        assert_eq!(wanted(&storage), ["epic"], "not Steam (signed out), GOG (just said so), IndieGala (never signed in) or Prime Gaming (off)");
        storage.set("local:steamLoggedIn", json!(true)).unwrap();
        storage.set(STEAM_REFUSED_KEY, json!(attempts::format_utc(NOW))).unwrap();
        want_unasked(&mut storage, NOW).unwrap();
        assert_eq!(wanted(&storage), ["epic"], "Steam is left alone for a day");
    }

    #[test]
    fn only_epic_is_looked_at_while_it_is_recorded_as_signed_out() {
        let (epic, no) = (store("epic"), json!(false));
        assert!(needs_retry(epic, true, &no, false) && needs_retry(epic, true, &Value::Null, false), "or upstream has forgotten it");
        assert!(!needs_retry(epic, false, &no, false), "switched off");
        assert!(!needs_retry(epic, true, &no, true), "this run heard from it");
        assert!(!needs_retry(epic, true, &json!(true), false) && !needs_retry(store("gog"), true, &no, false));
    }

    #[test]
    fn a_proof_that_epic_knows_the_user_takes_the_failures_back() {
        let left = |id: &str, is_signed_in: bool| {
            let mut storage = storage(&[(renewal::FAILED_KEY, json!(4))]);
            note(&mut storage, store(id), is_signed_in, NOW).unwrap();
            storage.get(renewal::FAILED_KEY).clone()
        };
        assert_eq!(left("epic", true), Value::Null);
        assert_eq!((left("epic", false), left("gog", true)), (json!(4), json!(4)));
    }

    #[test]
    fn a_stores_word_is_kept_with_its_time() {
        let mut storage = storage(&[]);
        note(&mut storage, store("gog"), false, NOW).unwrap();
        assert_eq!(storage.get(SEEN_KEY), &Value::Null);
        note(&mut storage, store("epic"), true, NOW).unwrap();
        note(&mut storage, store("gog"), true, NOW + 1).unwrap();
        note(&mut storage, store("epic"), true, NOW + 2).unwrap();
        assert_eq!(storage.get(SEEN_KEY), &json!({ "epic": NOW + 2, "gog": NOW + 1 }));
        note(&mut storage, store("epic"), false, NOW + 3).unwrap();
        assert_eq!(storage.get(SEEN_KEY), &json!({ "gog": NOW + 1 }));
    }

    #[test]
    fn only_the_page_of_the_game_that_waits_says_whether_the_user_has_it() {
        let said = |page: &str, from: &str, kind: &str, value: Value| {
            let entry = json!({ "page": "a", "id": 1, "url": from, "kind": kind, "value": value });
            reported_owned("p/a", &Url::parse(page).unwrap(), &serde_json::from_value(entry).unwrap())
        };
        const PAGE: &str = "https://store.epicgames.com/en-US/p/a";
        assert_eq!(said(PAGE, PAGE, "epicPage", json!("owned")), Some(true));
        assert_eq!(said("https://store.epicgames.com/de/p/a", "https://store.epicgames.com/de/p/a", "epicPage", json!("owned")), Some(true));
        for other in ["get", "gate", "unknown", "loading", "securityCheck", "priced", "signedOut", "OWNED"] {
            assert_eq!(said(PAGE, PAGE, "epicPage", json!(other)), Some(false), "{other}");
        }
        assert_eq!(said(PAGE, PAGE, "epicPage", json!({ "kind": "owned" })), Some(false));
        assert_eq!(said(PAGE, PAGE, "storageSet", json!("owned")), None);
        for other in ["https://store.epicgames.com/en-US/p/b", "https://store.epicgames.com/", "https://www.gog.com/en-US/p/a"] {
            assert_eq!(said(other, PAGE, "epicPage", json!("owned")), None, "{other}");
            assert_eq!(said(PAGE, other, "epicPage", json!("owned")), None, "{other}");
        }
    }

    #[test]
    fn a_look_at_a_game_that_waits_ends_with_both_answers_or_asks_the_front_page() {
        let (soon, later, long) = (Duration::from_secs(9), LOOK_TIMEOUT, PRODUCT_TIMEOUT);
        let step = |answer, is_read, open_for| look_step(answer, is_read, false, open_for);
        assert_eq!(step(Some(true), Some(false), later), LookStep::Wait, "the page may still be loading");
        assert_eq!(step(Some(true), Some(false), long), LookStep::End);
        assert_eq!(step(Some(true), Some(true), soon), LookStep::End);
        assert_eq!(step(Some(false), Some(false), soon), LookStep::End, "signed out, it says nothing of the game");
        assert_eq!(step(None, Some(true), soon), LookStep::Wait);
        assert_eq!(step(None, Some(true), later), LookStep::OpenFrontPage);
        assert_eq!(look_step(None, Some(false), true, soon), LookStep::OpenFrontPage);
        // Any other page, as before.
        assert_eq!((step(Some(true), None, soon), step(None, None, soon), step(None, None, later)), (LookStep::End, LookStep::Wait, LookStep::End));
        assert_eq!(look_step(None, None, true, soon), LookStep::End);
    }

    #[test]
    fn upstream_still_gives_a_games_page_as_long() {
        let source = include_str!("../../upstream/wxt-dev-wxt/entrypoints/epic.content.ts");
        assert!(source.contains("BUY_BUTTON_TIMEOUT_MS = 15_000;") && source.contains("LOADING_TIMEOUT_MS = 45_000;"));
        assert!(include_str!("../../page/epic-owned.ts").contains("{ pageMs: 15_000, loadingMs: 45_000 }"));
    }

    #[test]
    fn a_looks_page_may_only_write_its_own_stores_sign_in() {
        let report = |id: &str, host: &str, kind: &str, key: &str, value: Value| {
            let entry = json!({ "page": "a", "id": 1, "url": "", "kind": kind, "key": key, "value": value });
            reported_sign_in(store(id), host, &serde_json::from_value(entry).unwrap())
        };
        let gog = |kind: &str, key: &str, value: Value| report("gog", "www.gog.com", kind, key, value);
        assert_eq!(gog("storageSet", "local:gogLoggedIn", json!(true)), Some(true));
        assert_eq!(gog("storageSet", "local:gogLoggedIn", json!(false)), Some(false));
        assert_eq!(gog("storageSet", "local:gogLoggedIn", json!("true")), None);
        assert_eq!(gog("storageSet", "local:gogLoggedIn", Value::Null), None);
        assert_eq!(gog("message", "local:gogLoggedIn", json!(true)), None);
        assert_eq!(gog("storageGet", "local:gogLoggedIn", json!(true)), None);
        for (key, value) in [("local:gogGames", json!([])), ("local:counter", json!(1)), ("local:primeGamingLoggedIn", json!(true)), (SEEN_KEY, json!(true))] {
            assert_eq!(gog("storageSet", key, value), None, "{key}");
        }
        assert_eq!(report("gog", "store.epicgames.com", "storageSet", "local:gogLoggedIn", json!(true)), None);
        assert_eq!(report("gog", "store.epicgames.com", "storageSet", "local:epicLoggedIn", json!(true)), None, "not the store looked at");
        assert_eq!(report("fab", "www.fab.com", "storageSet", "local:fabLoggedIn", json!(true)), None, "no script of upstream's runs there");
    }

    #[test]
    fn signed_in_is_not_believed_for_good() {
        let after = |seen: Value, is_running: bool| {
            // GOG is switched off, and Epic on: that makes no difference.
            let logins = ["local:epicLoggedIn", "local:gogLoggedIn"].map(|key| (key, json!(true)));
            let mut storage = storage(&logins.into_iter().chain([(SEEN_KEY, seen)]).collect::<Vec<_>>());
            forget_outdated(&mut storage, Runs { is_running, ..Runs::default() }, NOW).unwrap();
            let logins = [storage.get("local:epicLoggedIn").clone(), storage.get("local:gogLoggedIn").clone()];
            (logins, storage.get(SEEN_KEY).clone())
        };
        let both = |at: u64| json!({ "epic": at, "gog": at });
        let (old, young) = (NOW - EXPIRES_AFTER_MS, NOW - EXPIRES_AFTER_MS + 1);
        assert_eq!(after(both(old), false), ([Value::Null, Value::Null], both(old)));
        assert_eq!(after(both(0), false), ([Value::Null, Value::Null], both(0)));
        assert_eq!(after(both(young), false), ([json!(true), json!(true)], both(young)), "a daily run comes first");
        assert_eq!(after(both(old), true), ([json!(true), json!(true)], both(old)), "it may just be finding out");
    }

    #[test]
    fn a_run_that_is_due_comes_before_signed_in_expires() {
        const MINUTE_MS: u64 = HOUR_MS / 60;
        let after = |is_active: bool, is_due: bool| {
            let mut storage = storage(&[("local:epicLoggedIn", json!(true)), (SEEN_KEY, json!({ "epic": NOW - EXPIRES_AFTER_MS }))]);
            forget_outdated(&mut storage, Runs { is_coming: is_active && is_due, ..Runs::default() }, NOW).unwrap();
            storage.get("local:epicLoggedIn").clone()
        };
        let alarm = json!([{ "name": "check", "scheduledTime": NOW - 2 * 24 * HOUR_MS, "periodInMinutes": 360 }]);
        let alarms = schedule::alarms(&alarm);
        let is_due = schedule::is_run_due(&alarms, false, None, NOW);
        assert_eq!(after(true, is_due), true, "just awake after a weekend");
        assert_eq!(after(false, is_due), Value::Null, "Auto-claim is off, so no run comes");
        // It could not start at all, so nothing moved its alarm.
        assert_eq!(after(true, schedule::is_run_due(&alarms, false, Some(NOW - MINUTE_MS), NOW)), Value::Null);
        // It ran for longer than the tray waits between two, and failed.
        let failed_at = NOW - MINUTE_MS;
        let left = schedule::after_failed_run(alarms.clone(), &alarms, false, failed_at);
        assert_eq!(after(true, schedule::is_run_due(&left, false, Some(NOW - HOUR_MS), NOW)), Value::Null);
    }

    #[test]
    fn runs_that_die_again_and_again_keep_no_old_sign_in() {
        const MINUTE_MS: u64 = HOUR_MS / 60;
        let alarms = schedule::alarms(&json!([{ "name": "check", "scheduledTime": NOW - HOUR_MS, "periodInMinutes": 360 }]));
        let mut storage = storage(&[("local:epicLoggedIn", json!(true)), (SEEN_KEY, json!({ "epic": NOW - EXPIRES_AFTER_MS }))]);
        // Each ends without its summary, so nothing moves the alarm, and lasts for longer than the tray waits between two.
        for n in 0..5 {
            let start = NOW + n * 20 * MINUTE_MS;
            let last = (n > 0).then(|| start - 20 * MINUTE_MS);
            forget_outdated(&mut storage, Runs { is_running: true, is_coming: false, last }, start + MINUTE_MS).unwrap();
            assert_eq!(*storage.get("local:epicLoggedIn") == true, n == 0, "only the first one may find out");
            let is_due = schedule::is_run_due(&alarms, false, Some(start), start + 20 * MINUTE_MS);
            assert!(is_due, "the next one starts at once");
            forget_outdated(&mut storage, Runs { is_running: false, is_coming: is_due, last: Some(start) }, start + 20 * MINUTE_MS).unwrap();
        }
        assert_eq!(storage.get("local:epicLoggedIn"), &Value::Null);
    }

    #[test]
    fn a_run_from_before_the_sign_in_was_too_old_takes_nothing_from_the_next() {
        let runs = |last: Option<u64>| Runs { is_running: false, is_coming: true, last };
        let seen = NOW - 60 * HOUR_MS;
        assert!(runs(None).hold(seen) && runs(Some(NOW - 50 * HOUR_MS)).hold(seen), "just awake after a weekend");
        assert!(!runs(Some(NOW - HOUR_MS)).hold(seen), "it had its chance");
        assert!(!Runs { is_coming: false, ..runs(None) }.hold(seen));
    }

    #[test]
    fn an_epic_sign_out_is_counted_once_and_as_upstream_does() {
        const EPIC: &str = "local:epicLoggedIn";
        let mut storage = storage(&[(EPIC, json!(true))]);
        assert!(is_sign_out(&storage, EPIC, &json!(false)) && !is_sign_out(&storage, EPIC, &json!(true)));
        storage.set(EPIC, Value::Null).unwrap();
        assert!(!is_sign_out(&storage, EPIC, &json!(false)), "nobody ever signed in");
        storage.set(SEEN_KEY, json!({ "epic": NOW })).unwrap();
        assert!(is_sign_out(&storage, EPIC, &json!(false)), "the window put it aside");
        storage.set(EPIC, json!(false)).unwrap();
        note(&mut storage, store("epic"), false, NOW).unwrap();
        assert!(!is_sign_out(&storage, EPIC, &json!(false)), "said again");
        storage.set(EPIC, Value::Null).unwrap();
        assert!(!is_sign_out(&storage, EPIC, &json!(false)), "upstream asks anew");

        let old = attempts::format_utc(NOW - SIGN_OUT_WINDOW_MS);
        let kept: Vec<String> = (1..=12).rev().map(|hours| attempts::format_utc(NOW - hours * HOUR_MS)).collect();
        storage.set(EPIC_SIGN_OUTS_KEY, json!([vec![old, "x".into()], kept.clone()].concat())).unwrap();
        count_sign_out(&mut storage, NOW).unwrap();
        let expected = [&kept[3..], &[attempts::format_utc(NOW)]].concat();
        assert_eq!(*storage.get(EPIC_SIGN_OUTS_KEY), json!(expected));

        let source = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/epicSignOuts.ts");
        assert!(source.contains("EPIC_SIGN_OUTS_KEY = \"epicSignOuts\"") && source.contains("WINDOW_MS = 14 * 24 * 60 * 60_000") && source.contains("MAX_KEPT = 10"));
        let background = include_str!("../../upstream/wxt-dev-wxt/entrypoints/background.ts");
        assert!(background.contains("if (epicLogin?.oldValue === true && epicLogin.newValue === false) await this.recordEpicSignOut();"));
    }

    #[test]
    fn a_store_just_switched_on_is_not_told_as_signed_out() {
        assert_eq!(after_look(&Value::Null, None, Some(false), NOW), (Value::Null, None), "nobody ever signed in there");
        assert_eq!(after_look(&json!(false), None, Some(false), NOW), (json!(false), None));
        assert_eq!(after_look(&json!(false), None, Some(true), NOW), (json!(true), Some(NOW)));
    }

    #[test]
    fn a_sign_out_counts_also_after_the_sign_in_had_expired() {
        let is_unheard = |login: Value, seen: Value, key: &str, new: Value| {
            is_unheard_sign_out(&storage(&[("local:epicLoggedIn", login), (SEEN_KEY, seen)]), key, &new)
        };
        let (epic, seen) = ("local:epicLoggedIn", json!({ "epic": 5 }));
        assert!(is_unheard(Value::Null, seen.clone(), epic, json!(false)));
        assert!(is_unheard(Value::Null, json!({ "epic": 0 }), epic, json!(false)));
        assert!(!is_unheard(Value::Null, Value::Null, epic, json!(false)), "upstream's own look at a sign-in that had ended");
        assert!(!is_unheard(Value::Null, json!({ "gog": 5 }), epic, json!(false)), "another store's");
        assert!(!is_unheard(json!(true), seen.clone(), epic, json!(false)), "upstream hears the true itself");
        assert!(!is_unheard(Value::Null, seen.clone(), epic, json!(true)));
        assert!(!is_unheard(Value::Null, seen, "local:counter", json!(false)));
    }

    #[test]
    fn fabs_page_settles_only_once_no_check_shows_and_never_answers() {
        let page = |origin: &str, security_check: bool, captcha: bool| PageState {
            origin: origin.into(),
            path: "(other)".into(),
            signed_in: Some(true),
            security_check,
            captcha,
            checkout_path: None,
            order: None,
            done: None,
            owned: 0,
        };
        let fab = |security_check: bool, captcha: bool| page("https://www.fab.com", security_check, captcha);
        let mut sign_ins = SignIns { open: Some(Look::new(store("fab"), Some(7))), ..SignIns::default() };
        let mut is_settling = |tab: u64, page: PageState, is_usable: bool| {
            sign_ins.note_page(tab, &page, is_usable);
            let look = sign_ins.open.as_mut().unwrap();
            assert_eq!(look.answer, None, "only Fab's answer to the background says it");
            let is_settling = look.clear_since.is_some();
            assert!(is_settling || !look.is_asked_again, "it is asked anew once the check is over");
            look.is_asked_again = is_settling;
            is_settling
        };
        assert!(!is_settling(7, fab(true, false), true));
        assert!(!is_settling(7, fab(false, false), false), "it is still loading");
        assert!(!is_settling(8, fab(false, false), true), "another tab's");
        assert!(!is_settling(7, page("https://www.epicgames.com", false, false), true), "not Fab's page");
        assert!(is_settling(7, fab(false, false), true));
        assert!(is_settling(7, fab(false, false), true));
        assert!(!is_settling(7, fab(false, true), true), "a captcha came");
        assert!(is_settling(7, fab(false, false), true));
        assert!(!is_settling(7, fab(true, false), true), "the check came back");

        let mut epic = SignIns { open: Some(Look::new(store("epic"), Some(7))), ..SignIns::default() };
        epic.note_page(8, &page("https://store.epicgames.com", false, false), true);
        assert_eq!(epic.open.as_ref().unwrap().answer, None);
        epic.note_page(7, &page("https://store.epicgames.com", false, false), false);
        assert_eq!(epic.open.unwrap().answer, Some(true), "Epic's header says it as soon as it is there");
    }

    #[test]
    fn a_sign_in_without_a_time_gets_one_that_the_next_run_looks_at() {
        for (seen, why) in [(json!({ "gog": NOW }), "from before Lootnap kept the time"), (json!({ "epic": NOW + 1, "gog": NOW }), "the clock was set back")] {
            let mut storage = storage(&[("local:epicLoggedIn", json!(true)), (SEEN_KEY, seen)]);
            forget_outdated(&mut storage, Runs::default(), NOW).unwrap();
            assert_eq!(storage.get("local:epicLoggedIn"), true, "{why}");
            assert_eq!(storage.get(SEEN_KEY), &json!({ "epic": NOW - LOOK_AFTER_MS, "gog": NOW }), "{why}");
            assert!(needs_look(true, &json!(true), seen_at(&storage, store("epic")), false, LOOK_AFTER_MS, NOW), "{why}");
            forget_outdated(&mut storage, Runs::default(), NOW + EXPIRES_AFTER_MS - LOOK_AFTER_MS).unwrap();
            assert_eq!(storage.get("local:epicLoggedIn"), &Value::Null, "no run came: {why}");
        }
    }

    #[test]
    fn only_a_recorded_sign_in_gets_a_time_or_expires() {
        for login in [json!(false), Value::Null] {
            for seen in [Value::Null, json!({ "epic": 0 })] {
                let mut storage = storage(&[("local:epicLoggedIn", login.clone()), (SEEN_KEY, seen.clone())]);
                forget_outdated(&mut storage, Runs::default(), NOW).unwrap();
                assert_eq!((storage.get("local:epicLoggedIn"), storage.get(SEEN_KEY)), (&login, &seen));
            }
        }
    }

    #[test]
    fn the_looks_come_once_and_upstream_then_goes_on() {
        let mut sign_ins = SignIns::default();
        assert!(!sign_ins.has_turn(false), "upstream is not done");
        assert!(sign_ins.has_turn(true) && !sign_ins.is_looking() && !sign_ins.is_done());
        sign_ins.due = Some(VecDeque::new());
        assert!(sign_ins.has_turn(false) && sign_ins.is_looking(), "whatever upstream does meanwhile");
        sign_ins.end();
        assert!(sign_ins.is_done() && !sign_ins.is_looking(), "tabs may open again");
        assert!(!sign_ins.has_turn(true));
    }

    #[test]
    fn fab_is_signed_out_only_when_it_says_so_beside_its_own_page() {
        let loaded = Some(FAB_SETTLES);
        assert_eq!(fab_step(false, false, None, false), FabStep::Wait);
        assert_eq!(fab_step(true, false, None, false), FabStep::OpenPage, "a bare page's 401 is no proof");
        assert_eq!(fab_step(true, true, None, false), FabStep::Wait, "it does not load");
        assert_eq!(fab_step(false, true, Some(FAB_SETTLES - Duration::from_millis(1)), false), FabStep::Wait);
        assert_eq!(fab_step(false, true, loaded, false), FabStep::AskAgain);
        assert_eq!(fab_step(false, true, loaded, true), FabStep::Wait);
        assert_eq!(fab_step(true, true, loaded, true), FabStep::SignedOut);
    }

    #[test]
    fn only_fabs_401_to_its_own_look_counts() {
        let look = |id: &str| Look::new(store(id), None);
        let is_refused = |id: &str, host: &str, status: u16| {
            let mut sign_ins = SignIns { open: Some(look(id)), ..SignIns::default() };
            sign_ins.note_fetched(host, &json!({ "status": status }));
            let look = sign_ins.open.unwrap();
            assert_eq!(look.answer, None, "not yet");
            look.is_refused
        };
        assert!(is_refused("fab", "www.fab.com", 401));
        assert!(!is_refused("fab", "www.fab.com", 403) && !is_refused("fab", "www.fab.com", 200));
        assert!(!is_refused("fab", "www.gog.com", 401) && !is_refused("gog", "www.fab.com", 401));
    }

    #[test]
    fn prime_gamings_word_counts_for_its_own_look_only() {
        for (id, answer) in [("prime", Some(false)), ("fab", None)] {
            let mut sign_ins = SignIns { open: Some(Look::new(store(id), None)), ..SignIns::default() };
            sign_ins.note_prime_signed_out();
            assert_eq!(sign_ins.open.unwrap().answer, answer, "{id}");
        }
        SignIns::default().note_prime_signed_out();
    }

    #[test]
    fn a_looks_page_has_a_script_that_says_whether_the_user_is_signed_in() {
        let with_page: Vec<&str> = UPSTREAM.stores.iter().filter(|store| front_page(store).is_some()).map(|store| store.id.as_str()).collect();
        assert_eq!(with_page, ["epic", "steam", "gog", "indiegala"]);
        for store in UPSTREAM.stores.iter().filter(|store| front_page(store).is_some()) {
            let host = crate::upstream::store_host(front_page(store).unwrap()).unwrap();
            assert!(pages::may_write(&host, &login_key(store), &json!(false)), "{host}");
        }
    }

    #[test]
    fn no_look_opens_steam_while_upstream_leaves_it_alone() {
        let page = |id: &str, refused_at: Value| page_to_open(store(id), &storage(&[(STEAM_REFUSED_KEY, refused_at)]), NOW);
        let ago = |ms: u64| json!(attempts::format_utc(NOW - ms));
        assert_eq!(page("steam", ago(0)), None, "refused in this very run");
        assert_eq!(page("steam", ago(STEAM_REST_MS - 1)), None);
        assert_eq!(page("gog", ago(0)), front_page(store("gog")), "Steam's alone");
        for no_rest in [ago(STEAM_REST_MS), json!(attempts::format_utc(NOW + 1)), json!("yesterday"), json!(NOW), Value::Null] {
            assert_eq!(page("steam", no_rest.clone()), front_page(store("steam")), "{no_rest}");
        }
    }

    #[test]
    fn upstream_still_leaves_steam_alone_as_lootnap_has_it() {
        let upstream = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/steamGames.ts");
        let key = STEAM_REFUSED_KEY.strip_prefix("local:").unwrap();
        assert!(upstream.contains(&format!("STEAM_REFUSED_AT_KEY = \"{key}\";")));
        assert_eq!(STEAM_REST_MS, 23 * 60 * 60_000);
        assert!(upstream.contains("STEAM_REFUSAL_PAUSE_MS = 23 * 60 * 60_000;"));
        assert!(upstream.contains("return age >= 0 && age < STEAM_REFUSAL_PAUSE_MS ?"));
    }

    #[test]
    fn every_store_can_be_asked() {
        for store in &UPSTREAM.stores {
            assert!(front_page(store).is_some() != ask_in_background(store).is_some(), "{}", store.id);
        }
    }

    #[test]
    fn prime_gaming_is_asked_as_upstreams_check_does() {
        let page = include_str!("../../page/background.ts");
        let known = page.split_once("{ __lootnap: {").unwrap().1.split_once('}').unwrap().0;
        assert!(known.split(',').any(|name| name.trim() == "askPrime"));
        // Git gives Windows other line ends.
        let upstream = include_str!("../../upstream/wxt-dev-wxt/entrypoints/background.ts").replace('\r', "");
        let check = upstream.split_once("async checkPrimeGaming(").unwrap().1.split_once("\n  },").unwrap().0;
        for step in [
            "const lunaOrigin = await this.lunaSiteOrigin();",
            "lookup = await this.loadPrimeLookup(lunaOrigin);",
            "const ungrantedSite = lookup && lunaOrigin === LUNA_ORIGIN ? await this.ungrantedLunaSite() : null;",
            "if (ungrantedSite && lookup?.status === \"signed-out\") {",
            "await recordLoginState(Platforms.PrimeGaming, false);",
            "await setStorageItem(PRIME_MEMBERSHIP_KEY, null);",
        ] {
            assert!(check.contains(step), "{step}");
        }
    }

    #[test]
    fn upstream_still_asks_fab_as_lootnap_has_it_do() {
        let page = include_str!("../../page/background.ts");
        let known = page.split_once("{ __lootnap: {").unwrap().1.split_once('}').unwrap().0;
        assert!(known.split(',').any(|name| name.trim() == "askFab"));
        assert!(page.contains("background.recheckFabSignIn(null)"));
        let upstream = include_str!("../../upstream/wxt-dev-wxt/entrypoints/background.ts");
        assert!(upstream.contains("async recheckFabSignIn(uid: string | null)"));
        assert!(upstream.contains("if (response.status === 200) await recordLoginState(Platforms.Fab, true);"));
        let urls = include_str!("../../upstream/wxt-dev-wxt/entrypoints/utils/fabGiveaway.ts");
        assert!(urls.contains("// Signed in it answers 200, signed out 401."));
    }
}
