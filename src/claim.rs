//! `fgcd claim [--dry-run] [URL]`: one claim run in a process of its own, which exits when it is done, since
//! WebKit's helper processes only go away when the app quits.
//!
//! Every click in the store page is upstream's: its Epic content script, bundled by `npm run bundle`, runs in the
//! store window as an initialization script. This side does what upstream's background does for a claim tab: it
//! opens the product page, sends the script `claimGames`, answers its messages and waits for it to close the tab.

use std::collections::HashSet;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, Manager, RunEvent, Url, UserAttentionType, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::attempts::{self, Event, Log, Mode, Outcome};
use crate::bridge::{self, Action, Drained, Incoming, UPSTREAM};
use crate::storage::Storage;

const CLAIM_BUNDLE: &str = include_str!("../dist/epic.js");
/// Upstream's capture mode: walks the checkout and stops before the order's click.
const DRY_RUN_BUNDLE: &str = include_str!("../dist/epic-capture.js");
const CLAIM_WINDOW: &str = "claim";
const POLL_INTERVAL: Duration = Duration::from_millis(250);
/// background.ts: TAB_LOAD_TIMEOUT_MS for the page to load, then sendMessageWithRetry's 10 tries 300 ms apart.
const PAGE_ANSWER_TIMEOUT: Duration = Duration::from_millis(60_000 + 10 * 300);
/// How long one evaluation in the page may take. An evaluation made while a page loads is dropped by wry.
const EVAL_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_LOGGED_KEY_CHARS: usize = 64;

#[derive(Debug, PartialEq)]
pub struct ClaimOptions {
    pub dry_run: bool,
    /// The one product to claim ("p/<slug>"); none: every listed free game.
    pub product: Option<String>,
}

pub fn parse_args(args: &[String]) -> Result<ClaimOptions, String> {
    let mut options = ClaimOptions { dry_run: false, product: None };
    for arg in args {
        if arg == "--dry-run" && !options.dry_run {
            options.dry_run = true;
        } else if options.product.is_none() && !arg.starts_with('-') {
            let product = product_key(arg).ok_or_else(|| format!("not an Epic Games Store product page: {arg}"))?;
            options.product = Some(product);
        } else {
            return Err(format!("unexpected argument: {arg}"));
        }
    }
    Ok(options)
}

/// "p/<slug>" or "bundle/<slug>" for a `https://store.epicgames.com/[<locale>/](p|bundle)/<slug>` address; its
/// query is dropped. Upstream's `epicProductKey`, held to Epic's store host and to slugs of letters, digits and
/// hyphens.
pub fn product_key(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    let is_store = url.scheme() == "https"
        && url.host_str() == Some("store.epicgames.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    if !is_store {
        return None;
    }
    let segments: Vec<&str> = url.path_segments()?.collect();
    let rest = match segments.as_slice() {
        [locale, rest @ ..] if is_locale(locale) => rest,
        all => all,
    };
    match rest {
        [kind @ ("p" | "bundle"), slug] | [kind @ ("p" | "bundle"), slug, ""] if is_slug(slug) => Some(format!("{kind}/{slug}")),
        _ => None,
    }
}

/// utils/epicOrderTotal.ts, CHECKOUT_PATH's locale: "en", "en-US", "zh-Hans".
fn is_locale(segment: &str) -> bool {
    let (language, region) = segment.split_once('-').unwrap_or((segment, "ab"));
    language.len() == 2
        && language.bytes().all(|b| b.is_ascii_lowercase())
        && (2..=4).contains(&region.len())
        && region.bytes().all(|b| b.is_ascii_alphabetic())
}

fn is_slug(slug: &str) -> bool {
    !slug.is_empty() && slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// What background.ts opens: the listing's link under EPIC_PRODUCT_BASE, with `withEpicEnglishLocale`'s `lang`.
fn claim_url(product: &str) -> String {
    format!("{}/{product}?lang=en-US", UPSTREAM.epic_product_base)
}

#[derive(Debug, Clone, PartialEq)]
struct Game {
    title: String,
    product: String,
}

#[derive(Debug, PartialEq)]
struct Listing {
    to_claim: Vec<Game>,
    recorded_claimed: Vec<String>,
    not_product_pages: u32,
}

/// The listing's games as `claimEpicGames` takes them: one per product, none already recorded claimed. The
/// slug-less fallback (the free-games page) is no product page, so it is left out.
fn split_listing(games: Vec<(String, String)>, claimed: &[String]) -> Listing {
    let mut listing = Listing { to_claim: Vec::new(), recorded_claimed: Vec::new(), not_product_pages: 0 };
    let mut seen = HashSet::new();
    for (title, link) in games {
        let Some(product) = product_key(&link) else {
            listing.not_product_pages += 1;
            continue;
        };
        if !seen.insert(product.clone()) {
            continue;
        }
        if claimed.contains(&product) {
            listing.recorded_claimed.push(product);
        } else {
            let title = if title.is_empty() { product.clone() } else { title };
            listing.to_claim.push(Game { title, product });
        }
    }
    listing
}

#[derive(Debug, Clone, PartialEq)]
enum GameResult {
    Claimed,
    AlreadyOwned,
    /// A dry run reached Epic's free order and stopped before clicking it.
    StoppedBeforeOrder,
    NotClaimed(&'static str),
}

/// Why a claim tab ended, from upstream's last report before `closeTab`.
fn result_from_report(report: Option<&Action>, dry_run: bool) -> GameResult {
    let reason = match report {
        Some(Action::EpicClaimSignedOut) => "signed out of Epic",
        Some(Action::EpicClaimUnavailable) => "not available in this region or platform",
        Some(Action::EpicClaimNoProductPage) => "Epic showed no product page",
        Some(Action::EpicClaimPageError) => "Epic showed its content-unavailable page",
        Some(Action::EpicClaimNotFree) => "the checkout showed a price, so nothing was ordered",
        Some(Action::EpicClaimPriced) => "Epic sells it: no free Get",
        Some(Action::ReportHealth { problem: Some(problem), detail_key }) => match (problem.as_str(), detail_key.as_deref()) {
            ("captcha", _) => "the captcha was not solved",
            ("action", _) => "Epic's age gate or security check was not passed",
            ("unfinished", _) => "the checkout did not finish in time",
            ("changed", Some("healthEpicOrderUnchecked")) if dry_run => return GameResult::StoppedBeforeOrder,
            ("changed", Some("healthEpicOrderUnchecked")) => "stopped in the checkout: no free order to click",
            ("changed", Some("healthEpicGetButtonMissing")) => "no Get button on the page",
            _ => "upstream reported a problem",
        },
        _ => "upstream's script ended it without a report",
    };
    GameResult::NotClaimed(reason)
}

/// The run's last line: what was claimed, what was not and why.
fn summary_line(dry_run: bool, results: &[(Game, GameResult)]) -> String {
    let titles = |wanted: &GameResult| {
        results.iter().filter(|(_, result)| result == wanted).map(|(game, _)| game.title.clone()).collect::<Vec<_>>()
    };
    let not_claimed: Vec<String> = results
        .iter()
        .filter_map(|(game, result)| match result {
            GameResult::NotClaimed(reason) => Some(format!("{} ({reason})", game.title)),
            _ => None,
        })
        .collect();
    let mut parts = Vec::new();
    for (label, games) in [
        ("claimed", titles(&GameResult::Claimed)),
        ("already owned", titles(&GameResult::AlreadyOwned)),
        ("stopped before ordering", titles(&GameResult::StoppedBeforeOrder)),
        ("not claimed", not_claimed),
    ] {
        if !games.is_empty() {
            parts.push(format!("{label}: {}", games.join(", ")));
        }
    }
    if parts.is_empty() {
        parts.push("nothing to claim".into());
    }
    let prefix = if dry_run { "fgcd claim --dry-run (nothing ordered)" } else { "fgcd claim" };
    format!("{prefix}: {}", parts.join("; "))
}

pub fn run(context: tauri::Context, options: ClaimOptions, data_dir: &Path) -> ! {
    let log_path = data_dir.join("attempts.jsonl");
    let log = Log::open(&log_path).unwrap_or_else(|error| fail(&format!("cannot open {}: {error}", log_path.display())));
    let storage_path = data_dir.join("storage.json");
    let storage = Storage::open(storage_path.clone())
        .unwrap_or_else(|error| fail(&format!("cannot read {}: {error}", storage_path.display())));
    let start_url = match &options.product {
        Some(product) => claim_url(product),
        None => UPSTREAM.epic_free_games_url.clone(),
    };
    let start_url: Url = start_url.parse().expect("upstream's store addresses are valid");
    let handle_name = format!("_{}", random_hex());
    let secret = format!("{}{}", random_hex(), random_hex());
    let page_script = page_script(if options.dry_run { DRY_RUN_BUNDLE } else { CLAIM_BUNDLE }, &handle_name, &secret);
    let mut run = ClaimRun {
        log,
        storage,
        dry_run: options.dry_run,
        target: options.product.clone(),
        opened: options.product,
        handle_name,
        secret,
    };

    let builder = tauri::Builder::default();
    // Not raised over the app the user is in.
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(false);
    let app = builder
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            // The default, persistent data store: the one the tray app's store window signs in to.
            WebviewWindowBuilder::new(app, CLAIM_WINDOW, WebviewUrl::External(start_url))
                .title("Free Game Claimer Desktop: claiming on Epic Games Store")
                .inner_size(1200.0, 850.0)
                .focused(false)
                .background_throttling(BackgroundThrottlingPolicy::Disabled)
                .initialization_script(page_script)
                .build()?;
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run.run(&handle))).unwrap_or(1);
                handle.exit(code);
            });
            Ok(())
        })
        .build(context)
        .expect("the app starts");
    // Closing the window ends the run from the claim thread, which still logs and prints its summary.
    let code = app.run_return(|_, event| {
        if let RunEvent::ExitRequested { api, code: None, .. } = event {
            api.prevent_exit();
        }
    });
    std::process::exit(code)
}

fn fail(message: &str) -> ! {
    eprintln!("fgcd: {message}");
    std::process::exit(1)
}

/// The bundle wrapped with the handle's name and secret it expects (page/bridge.ts).
fn page_script(bundle: &str, handle_name: &str, secret: &str) -> String {
    let quoted = |text: &str| serde_json::to_string(text).expect("strings serialize");
    format!(
        "(() => {{\nconst __fgcdHandleName = {};\nconst __fgcdSecret = {};\n{bundle}\n}})();\n",
        quoted(handle_name),
        quoted(secret)
    )
}

/// 64 bits from the standard library's randomly keyed hasher; enough for a name and secret the page cannot guess.
fn random_u64() -> u64 {
    RandomState::new().build_hasher().finish()
}

fn random_hex() -> String {
    format!("{:016x}", random_u64())
}

/// A page-controlled storage key, logged only when it is short and plain.
fn loggable_key(key: &str) -> String {
    let is_plain = key.len() <= MAX_LOGGED_KEY_CHARS && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b':');
    if is_plain { key.into() } else { "(an unusual key)".into() }
}

#[derive(Default)]
struct GameState {
    page_seen: bool,
    is_claim_sent: bool,
    checkout: Option<AutoCheckout>,
    is_confirmed: bool,
    is_recorded_claimed: bool,
    is_signed_out: bool,
    is_closed: bool,
    /// The last report of something going wrong.
    problem: Option<Action>,
}

struct AutoCheckout {
    at: String,
    captcha: bool,
    captcha_passed: bool,
}

enum Ending {
    Closed,
    TimedOut,
    NoAnswer,
    WindowClosed,
}

struct GameEnd {
    result: GameResult,
    started_checkout: bool,
    stop: Option<&'static str>,
}

struct ClaimRun {
    log: Log,
    storage: Storage,
    dry_run: bool,
    target: Option<String>,
    /// The product whose page the window was last sent to; none: the free-games page.
    opened: Option<String>,
    handle_name: String,
    secret: String,
}

impl ClaimRun {
    fn run(&mut self, app: &AppHandle) -> i32 {
        self.log.record(&Event::ClaimRunStarted { dry_run: self.dry_run, product: self.target.clone() });
        let games = match &self.target {
            Some(product) => vec![Game { title: product.clone(), product: product.clone() }],
            None => match self.list(app) {
                Ok(games) => games,
                Err(reason) => return self.finish(format!("fgcd claim: no claim made: {reason}"), 1),
            },
        };

        let mut results: Vec<(Game, GameResult)> = Vec::new();
        let mut stop = None;
        let mut started_checkout = false;
        for (index, game) in games.into_iter().enumerate() {
            if let Some(reason) = stop {
                results.push((game, GameResult::NotClaimed(reason)));
                continue;
            }
            if index > 0 {
                std::thread::sleep(pause_before_next(started_checkout));
            }
            let end = self.claim_game(app, &game);
            started_checkout = end.started_checkout;
            stop = end.stop;
            results.push((game, end.result));
        }
        let failed = stop.is_some() || results.iter().any(|(_, result)| matches!(result, GameResult::NotClaimed(_)));
        self.finish(summary_line(self.dry_run, &results), i32::from(failed))
    }

    fn finish(&mut self, summary: String, code: i32) -> i32 {
        self.log.record(&Event::ClaimRunEnded { summary: summary.clone() });
        println!("{summary}");
        code
    }

    /// background.ts's getEpicGamesList, run in the store window (page/listing.ts).
    fn list(&mut self, app: &AppHandle) -> Result<Vec<Game>, &'static str> {
        let started = Instant::now();
        let mut is_requested = false;
        let mut is_page_seen = false;
        loop {
            if started.elapsed() >= PAGE_ANSWER_TIMEOUT {
                self.log.record(&Event::ListingFailed { reason: "no answer from the store page".into() });
                return Err("the store page never answered");
            }
            let window = app.get_webview_window(CLAIM_WINDOW).ok_or("the window was closed")?;
            if let Some(drained) = self.drain(&window) {
                if !is_page_seen {
                    is_page_seen = true;
                    self.log.record(&Event::PageScript { product: drained.product.clone() });
                }
                let mut answers = Vec::new();
                let mut listing = None;
                for raw in &drained.messages {
                    match self.triage(raw, &mut answers) {
                        Some(Incoming::Listing { games }) => listing = Some(Ok(games)),
                        Some(Incoming::ListingFailed) => listing = Some(Err("Epic's free-games API could not be read")),
                        // The free-games page's script claims nothing unless asked; whatever it sends is logged.
                        Some(Incoming::Message { id, action }) => {
                            self.record_report(None, &action);
                            answers.push((id, Value::Null));
                        }
                        _ => {}
                    }
                }
                let reply = self.deliver(&window, &answers, None, !is_requested);
                is_requested |= reply.is_some();
                match listing {
                    Some(Ok(games)) => return Ok(self.take_listing(games)),
                    Some(Err(reason)) => {
                        self.log.record(&Event::ListingFailed { reason: reason.into() });
                        return Err(reason);
                    }
                    None => {}
                }
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    fn take_listing(&mut self, games: Vec<(String, String)>) -> Vec<Game> {
        let listing = split_listing(games, &self.storage.claimed_products());
        // Pruned to what is still listed, as claimEpicGames does, so the record cannot grow for ever.
        if let Err(error) = self.storage.set_claimed_products(listing.recorded_claimed.clone()) {
            eprintln!("fgcd: could not save the claimed products: {error}");
        }
        self.log.record(&Event::Listed {
            to_claim: listing.to_claim.iter().map(|game| game.product.clone()).collect(),
            recorded_claimed: listing.recorded_claimed,
            not_product_pages: listing.not_product_pages,
        });
        listing.to_claim
    }

    /// One claim tab, as background.ts runs it: open the page, send `claimGames` once the script listens, answer
    /// what it sends until it asks to close the tab or upstream's maximum wait is over.
    fn claim_game(&mut self, app: &AppHandle, game: &Game) -> GameEnd {
        let started = Instant::now();
        let mut state = GameState::default();
        let ending = loop {
            if started.elapsed() >= Duration::from_millis(UPSTREAM.tab_max_wait_ms) {
                break Ending::TimedOut;
            }
            let Some(window) = app.get_webview_window(CLAIM_WINDOW) else {
                break Ending::WindowClosed;
            };
            if self.opened.as_deref() != Some(&game.product) {
                let url = claim_url(&game.product).parse().expect("product addresses are valid");
                if window.navigate(url).is_err() {
                    break Ending::WindowClosed;
                }
                self.opened = Some(game.product.clone());
            }
            if let Some(drained) = self.drain(&window) {
                let is_this_page = drained.product.as_deref() == Some(game.product.as_str());
                if is_this_page && !state.page_seen {
                    state.page_seen = true;
                    self.log.record(&Event::PageScript { product: Some(game.product.clone()) });
                }
                let mut answers = Vec::new();
                for raw in &drained.messages {
                    if let Some(Incoming::Message { id, action }) = self.triage(raw, &mut answers) {
                        let answer = self.act(&window, game, &mut state, action);
                        answers.push((id, answer));
                    }
                }
                let claim = (!state.is_claim_sent && drained.ready && is_this_page).then_some(game.product.as_str());
                let reply = self.deliver(&window, &answers, claim, false);
                if claim.is_some() && reply.as_deref() == Some("claim sent") {
                    state.is_claim_sent = true;
                    self.log.record(&Event::ClaimSent { product: game.product.clone() });
                }
                if state.is_closed {
                    break Ending::Closed;
                }
            }
            if !state.is_claim_sent && started.elapsed() >= PAGE_ANSWER_TIMEOUT {
                break Ending::NoAnswer;
            }
            std::thread::sleep(POLL_INTERVAL);
        };
        self.end_game(game, state, ending)
    }

    /// What upstream's background does with each message, cut down to logging, the claimed record and the window.
    fn act(&mut self, window: &WebviewWindow, game: &Game, state: &mut GameState, action: Action) -> Value {
        self.record_report(Some(&game.product), &action);
        let mut answer = Value::Null;
        match &action {
            Action::ReportHealth { problem: Some(problem), .. } => {
                if let Some(checkout) = &mut state.checkout {
                    if problem == "captcha" {
                        checkout.captcha = true;
                        checkout.captcha_passed = false;
                    } else if checkout.captcha {
                        checkout.captcha_passed = true;
                    }
                }
                state.problem = Some(action.clone());
            }
            Action::ReportHealth { problem: None, .. } => {}
            Action::ClaimConfirmed => {
                state.is_confirmed = true;
                if let Some(checkout) = &mut state.checkout {
                    checkout.captcha_passed |= checkout.captcha;
                }
                // The background counted it, so the script does not count it again.
                answer = json!(true);
            }
            // shortcut: the page's own scripts could send this too and keep a listed game from being opened again
            // until it leaves the listing. Upstream's background trusts it the same way.
            Action::EpicClaimed => {
                state.is_recorded_claimed = true;
                let mut claimed = self.storage.claimed_products();
                if !claimed.contains(&game.product) {
                    claimed.push(game.product.clone());
                    if let Err(error) = self.storage.set_claimed_products(claimed) {
                        eprintln!("fgcd: could not save the claimed products: {error}");
                    }
                }
            }
            Action::EpicCheckoutStarted => {
                if state.checkout.is_none() {
                    state.checkout = Some(AutoCheckout { at: attempts::format_utc(attempts::now_ms()), captcha: false, captcha_passed: false });
                    self.log.record(&Event::CheckoutStarted { mode: Mode::Auto, dry_run: self.dry_run, path: game.product.clone() });
                }
            }
            Action::EpicClaimSignedOut => {
                state.is_signed_out = true;
                state.problem = Some(action.clone());
            }
            Action::EpicClaimUnavailable
            | Action::EpicClaimNoProductPage
            | Action::EpicClaimPageError
            | Action::EpicClaimNotFree
            | Action::EpicClaimPriced => state.problem = Some(action.clone()),
            // Shown, not raised over what the user is doing; upstream flags the window the same way.
            Action::BringTabToFront | Action::ShowStalledCheckout => {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.request_user_attention(Some(UserAttentionType::Informational));
                self.log.record(&Event::WindowShown { action: action.name().into() });
                if action == Action::ShowStalledCheckout {
                    answer = json!("shown");
                }
            }
            Action::CloseTab => state.is_closed = true,
        }
        answer
    }

    fn end_game(&mut self, game: &Game, state: GameState, ending: Ending) -> GameEnd {
        let result = if state.is_confirmed {
            GameResult::Claimed
        } else if state.is_recorded_claimed {
            GameResult::AlreadyOwned
        } else {
            match ending {
                Ending::Closed => result_from_report(state.problem.as_ref(), self.dry_run),
                Ending::TimedOut => GameResult::NotClaimed("no end within upstream's maximum wait"),
                Ending::NoAnswer => GameResult::NotClaimed("the page script never answered"),
                Ending::WindowClosed => GameResult::NotClaimed("the window was closed"),
            }
        };
        let result_text = match &result {
            GameResult::Claimed => "claimed",
            GameResult::AlreadyOwned => "already owned",
            GameResult::StoppedBeforeOrder => "stopped before ordering",
            GameResult::NotClaimed(reason) => reason,
        };
        if let Some(checkout) = &state.checkout {
            let outcome = match (&result, &ending) {
                (GameResult::Claimed, _) => Outcome::Claimed,
                (_, Ending::Closed) => Outcome::NotClaimed,
                _ => Outcome::Unknown,
            };
            self.log.record(&Event::AttemptEnded {
                mode: Mode::Auto,
                dry_run: self.dry_run,
                checkout_at: checkout.at.clone(),
                captcha: checkout.captcha,
                captcha_passed: checkout.captcha_passed,
                outcome,
                claimed_by: state.is_confirmed.then(|| "claimConfirmed".into()),
                report: Some(result_text.into()),
            });
        }
        self.log.record(&Event::GameEnded { product: game.product.clone(), result: result_text.into() });
        let stop = if state.is_signed_out {
            Some("not opened: signed out of Epic")
        } else if matches!(ending, Ending::WindowClosed) {
            Some("not opened: the window was closed")
        } else {
            None
        };
        GameEnd { result, started_checkout: state.checkout.is_some(), stop }
    }

    fn record_report(&mut self, product: Option<&str>, action: &Action) {
        let (problem, detail_key) = match action {
            Action::ReportHealth { problem, detail_key } => (problem.clone(), detail_key.clone()),
            _ => (None, None),
        };
        self.log.record(&Event::Report { product: product.map(String::from), action: action.name().into(), problem, detail_key });
    }

    /// Answers storage calls and drops what is not valid; hands back the rest.
    fn triage(&mut self, raw: &Value, answers: &mut Vec<(u64, Value)>) -> Option<Incoming> {
        match bridge::parse_incoming(raw) {
            Err(rejected) => {
                self.log.record(&Event::Rejected { reason: rejected.reason.into() });
                if let Some(id) = rejected.id {
                    answers.push((id, Value::Null));
                }
                None
            }
            Ok(Incoming::StorageGet { id, key }) => {
                answers.push((id, self.storage.page_read(&key)));
                None
            }
            Ok(Incoming::StorageSet { id, key, value }) => {
                match self.storage.page_write(&key, value) {
                    Ok(true) => {}
                    Ok(false) => self.log.record(&Event::Rejected { reason: format!("storage write refused: {}", loggable_key(&key)) }),
                    Err(error) => eprintln!("fgcd: could not save the storage file: {error}"),
                }
                answers.push((id, Value::Null));
                None
            }
            Ok(other) => Some(other),
        }
    }

    /// `None`: no handle on the page yet, or not an Epic store page.
    fn drain(&self, window: &WebviewWindow) -> Option<Drained> {
        let script = format!("{}.drain({})", self.handle_expression(), quoted(&self.secret));
        bridge::parse_drained(&evaluate(window, script)?)
    }

    /// Sends answers, the claim message and the listing request in one evaluation; `None` when nothing was sent
    /// or the page did not take it. The claim goes only to the page of `claim`'s product.
    fn deliver(&self, window: &WebviewWindow, answers: &[(u64, Value)], claim: Option<&str>, list: bool) -> Option<String> {
        if answers.is_empty() && claim.is_none() && !list {
            return None;
        }
        let mut delivery = json!({ "answers": answers });
        if let Some(product) = claim {
            delivery["claim"] = json!(product);
        }
        if list {
            delivery["list"] = json!(true);
        }
        let script = format!("{}.deliver({}, {})", self.handle_expression(), quoted(&self.secret), quoted(&delivery.to_string()));
        serde_json::from_str::<Option<String>>(&evaluate(window, script)?).ok().flatten()
    }

    /// Null-safe, so a page without the handle answers null rather than throwing.
    fn handle_expression(&self) -> String {
        format!("(window[{}] ?? {{ drain: () => null, deliver: () => null }})", quoted(&self.handle_name))
    }
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("strings serialize")
}

/// Evaluated in the page; its result comes back JSON-encoded, or empty when the script threw.
fn evaluate(window: &WebviewWindow, script: String) -> Option<String> {
    let (sender, receiver) = mpsc::channel();
    window
        .eval_with_callback(script, move |raw| {
            let _ = sender.send(raw);
        })
        .ok()?;
    receiver.recv_timeout(EVAL_TIMEOUT).ok()
}

/// background.ts's readyForNextClaim: upstream's random pause after a tab that started a checkout, its tab spacing
/// otherwise.
fn pause_before_next(previous_started_checkout: bool) -> Duration {
    let upstream = &*UPSTREAM;
    let ms = if previous_started_checkout {
        upstream.pause_min_ms + random_u64() % (upstream.pause_max_ms - upstream.pause_min_ms + 1)
    } else {
        upstream.tab_spacing_ms
    };
    Duration::from_millis(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_pages_on_epics_store_are_accepted() {
        let key = |address: &str| product_key(address);
        assert_eq!(key("https://store.epicgames.com/en-US/p/some-game"), Some("p/some-game".into()));
        assert_eq!(key("https://store.epicgames.com/p/some-game/"), Some("p/some-game".into()));
        assert_eq!(key("https://store.epicgames.com/de/bundle/a-bundle?lang=de#top"), Some("bundle/a-bundle".into()));
        assert_eq!(key("https://store.epicgames.com/zh-Hans/p/game-2"), Some("p/game-2".into()));
    }

    #[test]
    fn anything_else_is_refused() {
        for address in [
            "http://store.epicgames.com/en-US/p/some-game",
            "https://www.epicgames.com/store/en-US/p/some-game",
            "https://store.epicgames.com.evil.example/en-US/p/some-game",
            "https://user@store.epicgames.com/en-US/p/some-game",
            "https://store.epicgames.com:8443/en-US/p/some-game",
            "https://store.epicgames.com/en-US/free-games",
            "https://store.epicgames.com/en-US/p/",
            "https://store.epicgames.com/en-US/p/some-game/home",
            "https://store.epicgames.com/en-US/p/some%20game",
            "https://store.epicgames.com/purchase/p/some-game",
            "store.epicgames.com/en-US/p/some-game",
            "",
        ] {
            assert_eq!(product_key(address), None, "{address}");
        }
    }

    #[test]
    fn claim_arguments_are_read() {
        let args = |list: &[&str]| parse_args(&list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
        assert_eq!(args(&[]), Ok(ClaimOptions { dry_run: false, product: None }));
        assert_eq!(
            args(&["https://store.epicgames.com/en-US/p/some-game", "--dry-run"]),
            Ok(ClaimOptions { dry_run: true, product: Some("p/some-game".into()) })
        );
        assert!(args(&["https://example.com/p/some-game"]).is_err());
        assert!(args(&["--dry-run", "--dry-run"]).is_err());
        assert!(args(&["--force"]).is_err());
        assert!(args(&["https://store.epicgames.com/en-US/p/a", "https://store.epicgames.com/en-US/p/b"]).is_err());
    }

    #[test]
    fn claim_url_is_upstreams_english_product_address() {
        assert_eq!(claim_url("p/some-game"), "https://store.epicgames.com/en-US/p/some-game?lang=en-US");
    }

    #[test]
    fn listing_drops_recorded_claims_repeats_and_non_product_links() {
        let game = |title: &str, link: &str| (title.to_string(), link.to_string());
        let listing = split_listing(
            vec![
                game("A", "https://store.epicgames.com/en-US/p/a"),
                game("A again", "https://store.epicgames.com/en-US/p/a"),
                game("B", "https://store.epicgames.com/en-US/p/b"),
                game("Hub", "https://store.epicgames.com/en-US/free-games"),
                game("", "https://store.epicgames.com/en-US/bundle/c"),
            ],
            &["p/b".to_string(), "p/gone".to_string()],
        );
        assert_eq!(
            listing,
            Listing {
                to_claim: vec![
                    Game { title: "A".into(), product: "p/a".into() },
                    Game { title: "bundle/c".into(), product: "bundle/c".into() },
                ],
                recorded_claimed: vec!["p/b".into()],
                not_product_pages: 1,
            }
        );
    }

    #[test]
    fn upstreams_last_report_says_why_nothing_was_claimed() {
        let health = |problem: &str, detail_key: &str| Action::ReportHealth {
            problem: Some(problem.into()),
            detail_key: Some(detail_key.into()),
        };
        assert_eq!(result_from_report(Some(&Action::EpicClaimSignedOut), false), GameResult::NotClaimed("signed out of Epic"));
        assert_eq!(
            result_from_report(Some(&health("captcha", "healthEpicCaptcha")), false),
            GameResult::NotClaimed("the captcha was not solved")
        );
        let unchecked = health("changed", "healthEpicOrderUnchecked");
        assert_eq!(result_from_report(Some(&unchecked), true), GameResult::StoppedBeforeOrder);
        assert!(matches!(result_from_report(Some(&unchecked), false), GameResult::NotClaimed(_)));
        assert!(matches!(result_from_report(None, false), GameResult::NotClaimed(_)));
    }

    #[test]
    fn summary_line_says_what_was_claimed_and_why_not() {
        let game = |title: &str| Game { title: title.into(), product: format!("p/{title}") };
        let results = vec![
            (game("A"), GameResult::Claimed),
            (game("B"), GameResult::AlreadyOwned),
            (game("C"), GameResult::NotClaimed("signed out of Epic")),
            (game("D"), GameResult::NotClaimed("not opened: signed out of Epic")),
        ];
        assert_eq!(
            summary_line(false, &results),
            "fgcd claim: claimed: A; already owned: B; not claimed: C (signed out of Epic), D (not opened: signed out of Epic)"
        );
        assert_eq!(
            summary_line(true, &[(game("A"), GameResult::StoppedBeforeOrder)]),
            "fgcd claim --dry-run (nothing ordered): stopped before ordering: A"
        );
        assert_eq!(summary_line(false, &[]), "fgcd claim: nothing to claim");
    }

    #[test]
    fn page_script_declares_the_handle_before_the_bundle() {
        let script = page_script("BUNDLE", "_abc", "s\"ecret");
        assert!(script.starts_with("(() => {\nconst __fgcdHandleName = \"_abc\";\nconst __fgcdSecret = \"s\\\"ecret\";\nBUNDLE\n"));
    }

    #[test]
    fn storage_keys_from_the_page_are_logged_only_when_plain() {
        assert_eq!(loggable_key("local:checkoutCaptures"), "local:checkoutCaptures");
        assert_eq!(loggable_key("local:x\nforged line"), "(an unusual key)");
    }
}
