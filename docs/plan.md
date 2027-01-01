# Plan for Lootnap

Written Dec 20 2026 from a read of upstream at `75e32ba` (v4.3.3). The design sections came before any
test; "First test" and "Where it stands" say what has been tried live since. What is left to do, the open questions and
the traps already found are in [todo.md](todo.md).

## The main rule: Lootnap follows the extension (Dec 28 2026)

The owner's decision, above all others here: **every new feature of the extension is adopted, and every change and improvement of its
interface is mimicked**, in the window, the menu, the notifications and the container's page. Nothing of it is held back or waits for a
decision of its own. What stays: the rules in [AGENTS.md](../AGENTS.md) that are never broken, and what the owner has decided to have
otherwise, such as the name, the look and no donation card ("Main window" below).

It came up with the extension's 4.4.0, which added a store, Fab. The first plan was to leave Fab out until the owner had decided on it.
That was wrong: the extension's author decides what the extension can do, and Lootnap can do the same.

## What upstream is

[spin311/epic-free-games-claim](https://github.com/spin311/epic-free-games-claim): a WebExtension
built with WXT, React 19 and TypeScript, GPL-3.0. It ships for Chrome (MV3) and Firefox (MV2,
including Firefox for Android). Stores: Epic, Steam, GOG, IndieGala and Prime Gaming, with Prime
codes redeemed on GOG, Microsoft and Legacy Games, and since 4.4.0 [Fab](#the-extensions-440-dec-28-2026).

About 13,300 lines of source without tests, all under `upstream/wxt-dev-wxt/entrypoints/`:

| Part | Lines | What it does |
|---|---|---|
| `background.ts` | 2,125 | Schedule, list each store's free games, open claim tabs, track results |
| `*.content.ts` (8 files) | 1,877 | Run inside store pages: read sign-in state, click through the claim |
| `utils/` | about 7,000 | Per-store parsing and rules, shared by the two above |
| `popup/`, `components/`, `hooks/` | 2,113 | The settings and games-list UI |

It is under active development: Epic checkout fixes went in on Dec 16, 17 and 18.

## What decides the design

1. **Claims happen in a real, signed-in store page.** Upstream lists games with plain requests
   (Epic's public `freeGamesPromotions` JSON, Steam's search HTML), but it claims by opening the
   store page in a tab and clicking the same buttons a user would. There are no passwords and no
   API tokens: the browser's own cookies are the sign-in.
2. **Epic answers headless Chromium with 403** (`canary/stores.canary.ts`; upstream's CI runs a
   headed browser under `xvfb`). Lootnap therefore needs a real browser engine with a window, even if
   the window is hidden. Claiming with HTTP requests alone is not an option for Epic.
3. **Hidden pages get throttled.** Firefox and Edge slow a background tab's checkout for minutes
   (upstream #386), and upstream works around it by selecting the tab. A hidden Lootnap window will
   meet the same thing. (Measured since: it is slowed, and the first hidden Epic claim worked all the same.)
4. **The store-page code barely touches the extension API.** Outside `background.ts`, nearly every
   extension call is `browser.runtime.sendMessage` (33 uses) or `runtime.onMessage`. The content
   scripts could run unchanged in any engine that provides those two functions.
5. **GPL-3.0 applies to Lootnap.** A port that reuses upstream's code must be GPL-3.0 with public
   source. Donations and paid distribution are allowed.

## Hurdles, in priority order

| # | Hurdle | What upstream gives us | What Lootnap has to add |
|---|---|---|---|
| 1 | Persistent authentication | Sign-in detection per store (`utils/loginState.ts`, `loginUrls.ts`) | A browser profile of its own that keeps cookies on disk across restarts; a sign-in window; a notice when a store signs out |
| 2 | CAPTCHA handling | Detects Epic's captcha, shows a banner in the page, reports a `captcha` state with "Try again" | Show the hidden window and send a desktop notification; count how often it happens |
| 3 | Reliable claiming | Zero-price check on Epic's order (`epicOrderTotal.ts`), confirmed-claim records (`confirmedClaims.ts`, `claimHistory.ts`), Steam ownership check (`steamOwnership.ts`), one checkout at a time | Keep these as they are; the same guarantees have to hold after the port |
| 4 | Account security | Never sees passwords | Profile directory readable only by the user, separate from the user's own browser; nothing leaves the machine |
| 5 | Upstream compatibility | — | Submodule pinned to a commit; reuse content scripts and `utils/` unchanged where possible; a check that fails when upstream changes a file Lootnap has ported by hand |
| 6 | Background execution | Schedule rules (`utils/scheduling.ts`, `enums/claimFrequency.ts`) | Start at login, run after wake from sleep, close the browser engine when a run ends |
| 7 | Cross-platform | — | launchd, Windows startup entry, systemd user unit or XDG autostart |
| 8 | Resource use | — | No browser engine in memory between runs |
| 9 | UI and distribution | The popup's React UI and 17 translations | Tray icon, settings window, installers, updates, attribution, donations |

## Decided (Dec 20 2026)

- **Name:** Lootnap. The binary is `lootnap`. Up to 0.1.1 it had another name, FGCD for short
  ([why it changed](#renamed-to-lootnap-dec-27-2026)).
- **Why it exists:** for people who use Safari, and for people who want claims to happen without a
  browser open. Upstream already covers Chrome, Firefox and the Chromium browsers.
- **Engine:** the system webview (WKWebView, WebView2, WebKitGTK) inside a Tauri app. The
  fallback, if Epic's bot checks reject it, is an installed browser with a profile of its own.
- **Split (changed Dec 20 2026):** Lootnap hosts upstream's extension code instead of rewriting it.
  That covers the scripts that run inside store pages and the orchestration in `background.ts`
  (listing each store's games, deciding what to claim, pacing, retries). Rust is the app, the
  service, the tray and the security boundary, and supplies what a browser gives an extension:
  windows, storage, timers and notifications. The reason: `background.ts` is over 2,000 lines and
  changes several times a week, and matching all five stores by hand would mean porting it again
  after every change. The main window is upstream's popup too (changed Dec 22 2026, see "Main window").
- **Claim runs are a process of their own** (`lootnap claim`) that exits when done, so upstream's
  code and the webview use memory only while a claim runs.
- **Stores:** all that upstream has (then Epic, Steam, GOG, IndieGala and Prime Gaming; since 4.4.0 Fab too). Epic first,
  then Steam. Each store needs its own sign-in and its own test in the webview. Prime Gaming
  relies on rewriting a request header, which a webview may not offer.
- **App identifier:** `io.github.leow427.lootnap`. It decides where sessions are stored, so a change
  has to move them. It was `io.github.leow427.fgcd` up to 0.1.1.
- **Source:** <https://github.com/leow427/Lootnap>, public since Dec 24 2026.
- **Platforms:** macOS first (the author's daily machine), then Windows and Linux.
- **Priority:** reliability over features. Captcha handling and the other hurdles above come
  before a second store or a nicer UI.

## What follows from those

- **It is a per-user app that starts at login, not a system service.** A webview needs the user's
  desktop session, so Lootnap cannot claim while nobody is logged in.
- **Sign-in happens once, in Lootnap's own window.** A webview cannot read Safari's cookies. The user
  types into the store's real page; Lootnap never sees the password.
- **A captcha is never solved by Lootnap.** It shows the window, sends a notification and waits, as
  upstream does (10 minutes), then tries again on the next run.
- **Light means no webview between runs.** The process that waits is Rust only; a webview exists
  while a claim runs or a window is open.

## Read in Tauri 2.13's source before the first test

- Background throttling can be switched off for a webview on macOS 14 and later. Tried since: it does not give a hidden
  page animations or quick timers, see "What a hidden window changes". Windows and Linux have no such switch.
- Rust can evaluate a script in a store page and read the result back, so a page's state can be
  read without giving the page any way to call into Lootnap.
- For a store page to send messages to Rust (what `runtime.sendMessage` needs), each allowed
  address has to be listed in a capability. Epic's own scripts on that page could then send the
  same messages, so Rust has to treat every one as untrusted. Lootnap does without: Rust polls the pages instead.

## Open at the start

1. **Can the webview claim at all?** Yes, on Epic and Steam. "Sign in with Google" opens since Dec 23 2026 (see below); passkeys
   are not tried.
2. **Does the captcha plan below work?** Still open. Quiet retries could themselves raise the captcha rate.
   The attempt log decides whether the plan stays.

Today's open questions are in [todo.md](todo.md#open-questions).

## Captcha

What upstream does (Epic only, `epic.content.ts`, `utils/claimPacing.ts`):

- It never solves one. Under a captcha it clicks nothing, puts a banner on the page, marks the
  tab's title, brings the tab forward and shows "Needs captcha" with "Try again" in the popup.
- It waits up to 10 minutes. Solved in that time, the claim carries on by itself. Otherwise the
  tab closes and the game is tried again a day later, or sooner when the giveaway is about to end.
- To meet fewer of them it opens one Epic checkout at a time with a random pause of 30 to 90
  seconds between. Its own note: several checkouts at once met a captcha on nearly every claim,
  and whether the pause helps "is an experiment".

What Lootnap will not do: solving services, automatic solvers, or disguising the webview as
something else. They defeat the check the store put there and put the user's account at risk.

Lootnap's plan, decided Dec 20 2026 as something to try. The numbers (two retries, 3 hours, 48 hours, once a day)
are guesses to tune from the attempt log; what it says so far is under "Decided Dec 22 2026".

Kept throughout:

- One profile for good, so the store sees the same returning device every time.
- Upstream's one-at-a-time pacing, and in scheduled runs 3 hours between Epic checkouts where the giveaway's end
  allows it.
- A log of every claim attempt and whether a captcha showed, so the rate is a number, not a guess.
- A captcha is solved in Lootnap's own window. It belongs to the checkout page in Lootnap's webview, so
  solving one in another browser does nothing.
- A scheduled run never raises a window by itself. While a captcha waits in its hidden page, "Try again" in the
  window and "Claim <game>" in the menu bring that page to the front (Dec 30 2026, "A captcha in a hidden window"). A run the user started brings its window to the front, and keeps it
  there, when a captcha or another check needs them (changed Dec 21 2026, see "First signed-in dry run").

The flow for one game:

1. Try quietly in a hidden window. No captcha: the game is claimed and the user hears nothing.
2. A captcha: leave the hidden page open for upstream's 10 minutes, since it may go away by itself (changed Dec 22
   2026). Epic's security check gets the same wait. If it does not, set the tray to "pending", with a menu item for
   that game. No notification.
3. Retry quietly the next day, or 3 hours later when the giveaway ends within a day of the last try; twice at most.
   Two captchas in a row make a third likely, and each failed try may raise the rate.
4. If those fail, or less than 48 hours of the giveaway remain: one notification, at most once a
   day, timed for when the user is at the computer (after unlock or wake). The tray state stays,
   since a notification can be missed or blocked.
5. The user clicks. A fresh attempt opens in a visible window, they solve the captcha and the
   claim finishes by itself. Fresh, because a challenge left waiting for hours may have expired.
6. If the giveaway ends first: tell the user once and log the miss.

What the measured rate changes:

- Captchas are rare: steps 3 to 6 almost never run.
- Captchas show on nearly every attempt: quiet retries are pointless. The flow becomes one
  notification a week and one click, or Lootnap moves to the fallback engine.

## First step

A throwaway test of hurdles 1 and 2 on Epic alone, on macOS: sign in by hand, quit, reboot, check
the session is still there, then claim one free game and record whether a captcha appears. If the
webview fails this, the fallback engine gets the same test before anything else is built.

## First test: results so far

The test app is on the `spike/webview-epic` branch; `docs/first-test.md` there has the steps.
Measured Dec 20 2026 on macOS 27 with Tauri 2.13.1. The owner signed in and claimed by hand; the
app only watched.

- **Sign-in works with email, password and a two-step code.** No captcha showed.
- **"Sign in with Google" did nothing.** It opens a popup, which the webview dropped. The test app
  now allows popups; tried again on Dec 22 2026, the popup opened and stayed grey. Google's policy is to refuse sign-in
  from embedded webviews. **On Dec 24 2026 Google's sign-in page opened properly** on Epic, on macOS, Windows and Ubuntu, since
  Lootnap opens popups in windows of its own (Dec 23). The testers stopped at its email field. The owner signed in to Epic with it
  to the end that day, on Windows, in Lootnap's window. The popup had gone behind Epic's window, which happened on Ubuntu too. Lootnap now ties the two on
  Windows and Linux: on Ubuntu the popup was seen to stay in front, also after the sign-in was asked for again.
- **The session lasts** through closing and reopening the window, and through killing the app and
  starting it again. A reboot is not tested yet.
- **A claim went through: 1 attempt, 0 captchas, 1 claimed** (Graveyard Keeper). Epic offered the
  free "Add to library" order and the game then read "In Library". One manual claim says the
  webview is accepted; it is no captcha rate, least of all for claims a script makes.

- **Epic serves the plain webview.** The free-games page loaded with its game cards, with no 403
  and no Cloudflare check, signed out and signed in. The webview's user agent was left as it is; it has no `Safari/` part.
- **Memory.** `lootnap` alone, before any window: 14 MB. With Epic's page open: about 527 MB across
  the app and WebKit's helper processes (347 MB of it the page itself). After the window closes
  the page's processes go, but WebKit's GPU and networking helpers stay until Quit (about 25 MB,
  plus `lootnap` at 29 MB in a debug build).
- **What that changes:** "no webview between runs" is not met by closing the window. A claim run
  may have to be a process of its own that exits when it is done.
- **Where sessions are stored.** An unbundled `cargo run` binary keeps them under the process
  name (`~/Library/WebKit/lootnap`, `~/Library/HTTPStorages/lootnap.binarycookies`). A bundled app
  uses the identifier instead, so a sign-in made with `cargo run` does not carry over to an
  installed build.
- **The reading script runs in the page's own JavaScript world**, so Epic's scripts could see it
  or change what it reads. Whether Tauri can run it in a separate world is not looked into.

## Where it stands

Dec 22 2026. The host is complete. Signed in, it has claimed six Epic games, the last one unattended in a hidden window (see
"The first unattended claim"), and a free add-on on Steam (see "The first signed-in Steam claim").

**How it works.** `lootnap claim` runs upstream's `background.ts` in a hidden page of Lootnap's own
(`page/background*.ts`, `page/host.ts`), served over the `lootnap:` scheme to that window only. `src/claim.rs`
and `src/claim/` answer its extension calls: storage with `onChanged`, alarms, messages, tabs and windows (each tab is a window),
`scripting`, notifications, badge, permissions, i18n, manifest, `onInstalled` and `onStartup`. Rust polls the
handle `page/handle.ts` installs in each store page; the address is read in the same evaluation, and
`src/pages.rs` holds the fixed list of what each store's page may send and which storage keys it may read or write.
Unsent messages survive a navigation in `sessionStorage`. The background's requests are made by a hidden page on
the same store host (`/robots.txt`), limited to upstream's hosts, so they carry that store's cookies and need no
CORS exception. Such a page is closed once it has had no request for 7 s, or 12 s after one that failed, which upstream repeats. The pages upstream opens come one at a time: the answer to
`tabs.create` waits until the page before is closed, has been open for 60 s or itself waits for the background without claiming anything,
since it may be the one that asked for the next. A webview has no `declarativeNetRequest`;
`browser.declarativeNetRequest` is a stand-in that does nothing, since the one rule upstream sets is for the Origin these requests already have.

A run ends when upstream reports idle (no run in progress, no open message or call for 6 s) and no store page is
open, 5 minutes after that idle point with store pages still open (15 if one is shown), or after 2 hours. `webview.lock` keeps every claim run and sign-in window to one process per data store;
the tray app holds `tray.lock`, opens no webview and starts both as processes of their own. Upstream's alarms are
saved in `storage.json`; the tray starts `claim --scheduled` when one is due, also after sleep or when the clock
went back, at least 15 minutes apart. The captcha plan above is in `src/flow.rs`. A bundled app keeps its WebKit
session under its bundle identifier (`io.github.leow427.lootnap`), not under `lootnap`: the owner signs in again in the
bundled app.

The webview reports nothing for a page that fails to load, so a request page not loaded after 10 s is closed and
upstream's own retry opens a fresh one. A page whose process crashes, or that takes no message for 65 s, is
closed. When the background's own page crashes (macOS) or says nothing for 5 minutes, the run fails. A claim page that crashes
(macOS) ends with "its page crashed", is logged as `page_crashed`, and the run goes on. The game is then tried again in the next
run, unless its attempt had begun (`checkout_started`), since the order may be out. Tried signed out on Dec 23 2026 with Epic and IndieGala.
`cargo build` refuses a `dist/` older than its sources, and the bundling
fails when upstream has a content script Lootnap does not list.

**Tried live, signed out, as `lootnap-dev` with `LOOTNAP_DATA_DIR` set**

- Claim now: the install event ran, Epic's and Steam's lists were read, Epic's claim page reported "signed out",
  upstream stopped the rest and the process exited.
- `claim --scheduled` with alarms due: the same, hidden. With none due: "nothing to claim".
- `--dry-run`: signed out on Epic's claim page; no `storage.json` was written.
- `claim <URL>`: the listed game went through upstream's own popup path and stopped at "signed out"; a
  game not in Epic's list was refused.
- The lock: with a sign-in window open, a claim run and a second sign-in both exited with code 3.
- The tray: it started a scheduled run by itself when the alarms were due, and none when they were not.
- `lootnap signin <store>` for all five; GOG recorded "signed out".
- Packaging: `npx tauri build` gives the .app (no Dock icon) and a .dmg. A test bundle under another identifier
  ran a claim and its tray.
- Signing (Dec 22 2026): the .app and .dmg signed with a Developer ID and the hardened runtime pass `codesign --verify`. A
  signed test bundle made a signed-out dry run up to Epic's claim page. Not notarized, so Gatekeeper still rejects them.
- Start at login: written and removed with `HOME` pointing at a scratch directory (an ignored test).

**Not verified**

- Signed in: a Steam key won on IndieGala's wheel, codes for Microsoft and Legacy Games, the Microsoft frame, and a full game on Steam.
- A claim while the display is locked or asleep, and a check that was missed while the Mac slept.
- The tray's menu items by hand, notifications and the "user is present" check.
- On Windows and Linux: what "The first claims on Windows and Linux" lists as not tried.
- Recovery from a page that crashes in a signed-in checkout, and that quitting a Lootnap started at login leaves
  its claim run alone.

## First signed-in dry run (Dec 21 2026)

Five Epic games, `lootnap claim --dry-run`, on a Mac busy with other work. Nothing was ordered.

- **Epic had signed Lootnap out about a day after the first sign-in**, with no reboot between. Why is not known; a
  second sign-in worked. Whether that one lasts decides if unattended claims can work.
- **Demonic Mahjong reached the free order** in about 6 s, with no captcha.
- **The other four met a captcha.** The owner never saw its window, which opened behind the other apps, and solved
  none. Each ended 127 to 129 s after its checkout started, which fits upstream's 120 s limit with no free order
  read. Why the captchas went away unsolved is not known.
- **The report hid that:** it said "stopped before ordering" for all five and counted four captchas as passed. A
  dry run now says which of the two it was, the log keeps the checkout's known steps, and a captcha counts as
  passed only when the free order or the claim followed.
- **Retest of one of the four (Pinlody: Midnight Gold), alone, with the window fix:** a captcha again, 4 s after
  "Get". Its window came to the front, the owner solved it, and the script reached the free order by itself 24 s
  after "Get". So a solved captcha does not stop a claim. A captcha on a lone checkout also says that spacing
  checkouts out may not be enough to avoid them.
- **First real claim by the script (`lootnap claim <address>`, the same game):** claimed 11 s after its checkout
  started, no captcha. Epic's page then read as owned in a dry run with an empty `LOOTNAP_DATA_DIR`.
- **First run of several real claims (`lootnap claim`, Dec 22 2026):** all four remaining games claimed, and all five
  then read as owned. Demonic Mahjong, the first, met no captcha and took 11 s. Courier of the Dead, Wondering
  Heart and Bunnyhop each met one 1 to 3 s after "Get". In both runs of several games only the first met none.
- **Those three captchas went away by themselves 122 to 123 s after "Get"**, and the claim then finished. The four unseen ones of
  the first dry run ended at about the same time. The owner was away and
  solved none; Epic sent its receipts. Upstream's "captcha passed" step only means it is gone. Why it goes is not
  known, nor whether it also does in a hidden page, which is what a scheduled run has.

## Decided Dec 22 2026 for scheduled runs

Unit tests cover these decisions. The first scheduled claim met no captcha and had no other checkout near it, so none of
them has been needed live yet.

- **A scheduled run waits a captcha out** instead of closing the page at once. It only waits: nothing is clicked while
  the captcha is up. Epic's security check ("Just a moment…") gets the same: upstream waits up to 10 minutes, then
  closes the page, and the game counts as needing the user. Epic's age or PIN gate closes at once,
  and since 0.4.2 (Dec 30 2026) the user is asked the first time already: no quiet try gets past it.
- **Scheduled runs keep Epic checkouts 3 hours apart**, across runs and whatever started the last one, also the user's own in a
  store window. A game is held
  for a later run while the last checkout is closer than that and two more checks fit before the giveaway ends, by the
  interval set in the window (`browser_start` counts as a day; hourly checks also ask for 12 hours, so that a night
  asleep fits). Otherwise it goes now: a last chance is worth a captcha. So does a game with no known end, which could
  otherwise be held for good behind one that fails every day.
  Upstream notes an attempt just before it opens the tab; for a game held back Lootnap removes that note, as upstream
  does for one it did not really try, or it would wait a day. "Claim now" still claims all.
  Known limit: a computer that stays off or asleep for longer than that can miss a game that was held.
- **A giveaway that ends within a day of the last try is tried again after 3 hours**, not 20, as upstream does. Epic's
  holiday giveaways last 24 hours: with checks every 6 hours the first one past 20 hours came after the end, so such a
  game had one quiet try in all. The cap of three stays.
- **Why 3 hours.** The log has 11 Epic checkouts made by the script on Dec 21 and 22 (one that was no real checkout
  left out). Of 9 that started 0.7 to 29 minutes after the end of the one before, 8 met a captcha; the ninth came 40 s
  after the owner had solved one for the same game. Of 2 that started 72 minutes and about a day after, none did. So
  checkouts close together look like the trigger, rather than the number of tries. **Not proven:** both of those 2
  were the same game, Demonic Mahjong, a 24-hour giveaway, and the others have dates that look like publishers' sales,
  so the kind of game may matter instead. `lootnap log` now counts captchas by the time since the checkout before
  started, with 3 hours as the line: 8 of 11 below it, the 72-minute one included, and 0 of 2 above. The second one above,
  Dungeon Clawler, was a 24-hour giveaway too, so it does not settle which of the two it is.
- **A captcha in a run the user started also gives a notification**, and each waiting game has its own menu item.

## Decided later (Dec 20 2026)

- **Lootnap checks every 6 hours.** It sets upstream's `claimFrequency` to every 6 hours when it is unset; upstream's
  default is daily, but its rule that a game is retried only 24 hours later can then skip a day. Confirmed by
  the owner.
- **`lootnap log` counts by store.** Automated claims and dry runs each print attempts, captchas (and how many
  passed) and claims per store. Only Epic's page reports a captcha today, so the other stores' captcha counts
  read 0 rather than measure anything; dry runs are Epic-only; the totals cover what is left
  of the log, from the day it prints, not one run.
  Manual claims stay one count; only Epic's are tracked.
- **Hurdle 5 has a test.** `cargo test` reads upstream's content scripts and `utils/` for the messages they send
  the background and fails when one is not on `src/pages.rs`'s lists, so an upstream update cannot drop a claim
  message unnoticed. It reads literal action names only; its `shortcut:` comments say what it can miss.

## The first release (decided Dec 23 2026)

The owner wants to be faster without racing. What takes long now is seeing Lootnap work by itself, so the owner uses the installed
app from now on, whose sign-ins are its own, and the rest is built meanwhile.

- **In it:** macOS, signed and notarized, for Apple silicon and Intel; updates that arrive by themselves; notifications of
  Lootnap's own; help with linking the Epic account at Amazon; a store page that crashes costs no game; texts for strangers.
- **Windows and Linux are in it too** (changed Dec 24 2026), as early test versions without a certificate. They update
  themselves like the Mac's. The free way to a certificate for Windows needs a release first
  ([releasing.md](releasing.md#a-certificate-for-windows-for-free)).
- **Later:** Prime Gaming's codes, linking
  accounts without the user, macOS 27's "Running in Background" mark, other languages. GOG is in it as "not tested yet" unless
  it gives a game away before.
- **Claim now with several Epic games stays as it is.** In the one real run of several all games were claimed, though most
  met a captcha.
- **The menu bar shows a mark,** the icon's gift box in one color (`icons/tray.svg`), with a "!" beside it when something waits
  for the user. Without the D-pad: this small, it reads as a first-aid cross.
- **The repository becomes public** once the version to release passes its tests. The owner is asked again before that.
- **It is finished** when the installed app has claimed by itself for a week, came through a restart of the Mac, and has
  updated itself once.

**Updates, tried Dec 23 2026** with two signed copies under a test identity, a throwaway key and a server on the same Mac. The
tray of the older copy found the newer one, put it in its place and started it; its signature was still valid.
An update was refused, and the app left as it was, when its file had one byte changed, when it was announced under a higher version than
it was signed for, and when Lootnap may not write to the folder it is in. Without an answer from the server, or when the download
breaks off, Lootnap tries again an hour later. A download that stood still was given up after 10 minutes. How it works and how a release is made: [releasing.md](releasing.md). An update from
GitHub, of a notarized app, came with [0.1.1](#011-is-out-dec-26-2026).

## 0.1.0 is out (Dec 24 2026)

- [The release](https://github.com/leow427/Lootnap/releases/tag/v0.1.0) is commit 3409714. Windows and Ubuntu came
  first, since the owner did not have the update key's password at hand; the Mac app, the signed update files and `latest.json`
  followed on Dec 25 2026. So the installers can go out before the rest: without `latest.json` an installed Lootnap finds no answer and
  asks again an hour later.
- **Checked before:** both installers were installed and started on GitHub's Windows Server 2025 and Ubuntu 24.04, where the tray
  and its window kept running. The Mac app is notarized, runs on Apple silicon and Intel by its architectures, and answered
  `lootnap version` from the .dmg. All four update signatures fit the key in `tauri.conf.json`.
- **Checked after:** the public files are the same bytes, and the website's buttons lead to them.
- **Not tried:** the .dmg's app in use, the installers on a real computer (the `.deb` ran in a virtual machine,
  see [the first claims](#the-first-claims-on-windows-and-linux-dec-24-2026)), an Intel Mac, and an update from GitHub.

## 0.1.1 is out (Dec 26 2026)

- [The release](https://github.com/leow427/Lootnap/releases/tag/v0.1.1) is commit 5151cc0. It has fixes only, those of
  [the states nobody meant](#the-states-nobody-meant-dec-26-2026).
- **The first real update, by itself, on all three systems.** On fresh machines of GitHub's (Windows Server, Ubuntu 24.04, macOS) the
  public 0.1.0 was installed and started as at login. Its tray found 0.1.1 on GitHub, put it in place within 2 s and started it 4 s
  later. The Mac app was still signed and notarized after it, and there was no newer version then.
- **On the owner's Mac too.** The look was due, but Lootnap's window was open. After the owner had closed it, 0.1.1 was in place and
  running 4 s later, with the settings as they were.
- **Checked:** the four update signatures, over the files and over the version, with a script of its own; the app in the .dmg and the
  one in the update are the same; the public files are the same bytes; the website's buttons lead to them.
- **Not tried:** a claim at a real store with 0.1.1, and its installers opened by hand. That the old version comes back if a new one
  does not start holds from the next update on, since the version that is there does the updating.

## 0.2.0 is out (Dec 27 2026)

- [The release](https://github.com/leow427/Lootnap/releases/tag/v0.2.0) is commit 1d6f9a4, the first one called Lootnap. It has
  [the new name](#renamed-to-lootnap-dec-27-2026), [the container](#a-container-for-servers-built-dec-26-2026) and
  [less memory](#less-memory-while-games-are-claimed-dec-27-2026).
- **0.1.1 became Lootnap by itself, on all three systems.** On fresh machines of GitHub's (Windows Server, Ubuntu 24.04, macOS) the
  public 0.1.1 was installed and started as at login. It found 0.2.0 at the repository's old address, had it in place within 3 s and
  ran as Lootnap at most 6 s later, with its settings and the recorded sign-in. On the Mac the app was then called `Lootnap.app`, still
  signed and notarized. No real sign-in was part of it: that cookies come along was seen with a made-up store before the release.
- **Checked before:** the very installers of the release were installed on such machines, where the tray and its window kept running; the
  four update signatures, over the files and over the version; the app in the .dmg and the one in the update are signed, notarized and
  for both processors. **After:** the public files are the same bytes, and the website's buttons lead to them.
- **For the next such trial:** a settings file made by hand needs `lootnap:sessionsOf`, or Lootnap rightly forgets every sign-in in it.
  And `lootnap window` ends at once without a tray at the other end: a second start of `lootnap` is what opens the window.
- **The owner's Mac did the same.** Its 0.1.1 started the update within 2 s after its window was closed, and Lootnap 0.2.0 ran a few seconds
  later as `/Applications/Lootnap.app`, with the settings, the log, Start at login and all five recorded sign-ins. The app, the data
  folder and the entry under the old name were gone. Whether the stores still know the account shows at the next claim.
- **On a Mac a second start from a terminal opens no window:** macOS tells the running app only of a start from Finder, the Dock or `open`.
- **Not tried:** a claim at a real store with 0.2.0, and its installers opened by hand.

## 0.3.0 is out (Dec 28 2026)

- [The release](https://github.com/leow427/Lootnap/releases/tag/v0.3.0) is commit e0f5aee. It has [the extension's 4.4.0 with
  Fab](#the-extensions-440-dec-28-2026) and the fixes since 0.2.0. STOVE and itch.io are not in it.
- **Built from the release's branch while its pull request was still being checked,** to save a wait. It was published only after every check had
  passed and main had exactly the same files.
- **Checked before:** the four update signatures, over the files and over the version, against the key in `tauri.conf.json`; the Mac app is
  signed, notarized and for both processors. **After:** the public files are the same bytes.
- **On the owner's Mac** the public disk image replaced a local build of 4.4.0 by hand. All settings and all five recorded sign-ins stayed.
- **`codesign --verify` inside Claude Code's sandbox calls a good app "modified".** Outside it the same app is valid.
- **The first check at real stores with 4.4.0 worked** (the same day, on the owner's Mac, Claim now): Steam, GOG, IndieGala and Prime Gaming each
  "OK" in 19 s and still signed in. All 16 games on their lists had been claimed before, so it ended "nothing to claim". Epic is off there.
- **Not tried:** a claim at a real store with 4.4.0, anything at Epic with it, Fab with a real account, the update from 0.2.0 to 0.3.0 with
  the public files, and the installers for Windows and Ubuntu opened by hand.

## 0.4.0 is out (Dec 30 2026)

- [The release](https://github.com/leow427/Lootnap/releases/tag/v0.4.0) is commit c09bb0b. It has [computers that show a server](server.md), [the renewal of Epic's
  sign-in through Google](renew-epic-sign-in.md), [updates in the container](container.md#7-lootnap-updates-itself) and [the extension's
  4.4.1](#the-extensions-441-dec-30-2026). It is the first with a package for ARM.
- **A container updated itself from it, the first time from a real release.** The one on the owner's server, built from `main` as 0.3.0, had 0.4.0 in place within 2 s
  of its start and ran as that 2 s later, with its settings, its claims and all five recorded sign-ins. Its daily look was brought forward by hand: with the container stopped,
  `looked_for_update` in `tray.json` was set back by 25 hours. The connected Mac's window found it again by itself.
- **`docker exec … lootnap version` goes on naming the image's version,** since `version` answers before the hand-over to the newer one. The log's last `app_started` says what runs.
- **Checked before:** the five update signatures, over the files and over the version, and that a changed file is refused; the app in the .dmg and the one in the update are
  the same, signed, notarized and for both processors; the owner's Mac ran the app from the .dmg; the program in the Ubuntu package started in a container.
  **After:** the public files have the same checksums, and the website's Docker page is new.
- **Not tried:** the update from the public 0.3.0 on a Mac, Windows or Ubuntu desktop, the installers for Windows and Ubuntu opened by hand, the renewal through Google at the
  real Epic, and Fab with a real account.

## 0.4.1 is out (Dec 30 2026)

- [The release](https://github.com/leow427/Lootnap/releases/tag/v0.4.1) is commit 211420f. It makes one thing right: [whether "Signed in" is true](signed-in.md).
- **The bug.** The owner's window said "Signed in" at Epic hours after Epic had ended the sign-in. What a store last said was kept without an end, and a check that found
  nothing to claim asked no store again. Epic, Steam, IndieGala and Fab were wrong until the next claim, GOG for up to a day. Prime Gaming was right.
- **Now** each check asks the stores it has no recent proof for, tells the user of a sign-out at once, and what nobody could confirm for a day is no longer called "Signed in".
- **Tested** with the fake stores on macOS, Windows and Linux, twelve cases. Those for the bug itself and for what the reviews found failed on the code before.
- **Checked before:** the same as for 0.4.0. **After:** the public files have the same checksums. The owner's Mac runs the app from the public .dmg, and their server updated
  itself within 3 s of its start, its daily look brought forward by hand as for 0.4.0.
- **Not tried:** a look at a real store that has ended a sign-in, whether the front pages of Steam and GOG renew one by themselves, Fab with a real account, and the installers
  for Windows and Ubuntu opened by hand.
- **Two traps for tests of the sign-ins.** A test copy that starts with recorded sign-ins needs its own name in `lootnap:sessionsOf`, or the tray forgets them at its start and the
  test fails, or passes, for the wrong reason. The name ends in `.test` on Linux and Windows. And the container that plays the fake stores has no `tauri.conf.json`, so nothing may read it on import.

## 0.4.3 is out (Dec 31 2026)

- [The release](https://github.com/leow427/Lootnap/releases/tag/v0.4.3) is commit f9ba823, with pull requests 52, 53, 54 and 55.
- **[A captcha during an automatic check](claiming.md) can be got at,** Epic sends no more one code after the other
  ([renew-epic-sign-in.md](renew-epic-sign-in.md)), and email and password are the recommended way in there.
- **It was held back for a white window on Windows.** One case of the fake store failed now and then with a page that never came, and it had looked like bad luck. Four copies
  started at once made it 31 of 1280. Two readings of it were wrong before the right one: Windows' menu mode, opened by an Alt that tao makes up ([todo.md](todo.md), "Worth
  knowing"). 0.4.2 has it too, and there and in 0.4.3 before the fix one tap of Alt froze a window in 20 of 20 tries. With the fix: none in 10, and none of 2400 started at once.
- **Checked before:** the same as for 0.4.0. **After:** the public files have the same checksums. The owner's server updated itself within 3 s of its start and kept the four sign-ins it
  had, its daily look brought forward by hand as before. Epic had signed it out the evening before.
- **Not tried:** "Try again" at a real captcha, Epic's page for the code after a real Google sign-in, Fab with a real account, and the installers for Windows and Ubuntu opened by hand.

## 0.4.2 is out (Dec 30 2026)

- [The release](https://github.com/leow427/Lootnap/releases/tag/v0.4.2) is commit 0fe2098. With it, [every store is asked when the user opens Lootnap](signed-in.md).
- **The bug was one 0.4.1 had left.** It corrected "Signed in" only at the next check, up to 6 hours later, or a day with a chosen hour. The owner opened the window of
  their Mac and read "Signed in" at an Epic that had ended the sign-in. It had been written down as a limit, and it was the complaint itself.
- **When stores are asked is the owner's decision:** at an opening each store with no answer in the last 2 minutes, at a return to an open window each with none in the last hour,
  in each automatic run all of them, and no timer. It is the same code for the window, the container's page and a connected computer.
- **What Lootnap says was gone through as well,** in the menu, the notifications, the page and the buttons ([state-machines.md](state-machines.md)).
- **Tested** with the fake stores: 335 cases on macOS, Windows and Linux, 106 in the container on both processors. The cases for the bugs failed on the code before.
- **Checked before:** the same as for 0.4.0. **After:** the public files have the same checksums. The owner's server updated itself within 3 s of its start and kept
  its sign-ins, its daily look brought forward by hand as before. The owner's Mac has the app from the public .dmg.
- **Seen in the real app:** at 15:37 UTC the owner's Mac, connected to that server, opened Lootnap. The server asked Epic, Steam, GOG, IndieGala and Prime Gaming at once and had all
  five answers 16 s later, each "signed in", and the window said so. A real store that had ended a sign-in was not among them.
- **Its first automatic run claimed two games** on the owner's server, 16:01 to 16:12 UTC: Epic's free game of the day (Another Crab's Treasure), with two captchas on the way that were
  passed, by whom the log does not say, and GOG's giveaway (Anna's Quest). GOG had answered the background's request with a 503, and upstream then read the giveaway in a page of GOG's.
  Lootnap still said "could not check GOG", since upstream leaves the failure on record. A store whose own page told its games is not named any more (after 0.4.2).
  IndieGala answered with a 502 for the whole time, so "could not check IndieGala" was right.
- **Not tried:** [a renewal through Google at the real Epic](renew-epic-sign-in.md#signed-in-with-google-dec-29-2026), Fab with a real account, and the installers for Windows and
  Ubuntu opened by hand.

## The website (Dec 24 2026, new design Dec 27 2026)

`site/` is for people who only want to install Lootnap: one page, and a second one for Docker. Plain HTML, CSS and a small script for each, with no build step. Any
static host can serve the folder as it is. Its font is in the folder, so a visitor's browser asks nobody but the host and GitHub.

The first page was for the owner's friends. The new one is for strangers, and has one job: say why somebody would install Lootnap and not the
extension. So the headline is claiming with the browser closed, and "Why not just the extension?" has the reasons, the biggest first. What
it says about the extension is from upstream's README and `background.ts`.

The owner's wishes for it (Dec 27 2026): very little text, nothing that scares people off, no artwork, a look that fits games, and the
app's colours without the grey. That stores may not like claims made by a program is in the README, not here. The page names the
extension's stars on GitHub, because they give a stranger a reason to trust the app.

What it says about Lootnap has to be true:

- All systems get the same six stores, so "Download the beta" says that the Mac is the most tested.
- The Docker card leads to `docker.html`, the steps to set it up, and says that it is new. That page says that no real game has been
  claimed with it yet. It repeats the README's Docker section and `container/compose.yaml` in fewer words, so a change to one of them,
  such as an image to pull, has to be made there too.
- **"About 8 times lighter than Chrome"** is the memory between checks. Measured on a Mac with macOS 27 on Dec 27 2026 with `footprint`, which
  counts as Activity Monitor does: 23 MB for the tray of the installed app, and 180 MB for all processes of Chrome 159 with a new
  profile and one empty tab, 44 s after its start. Chrome ran without a window. The page has to keep "between checks", because
  [a check needs far more](#less-memory-while-games-are-claimed-dec-27-2026) for a few minutes. Not measured: Windows and Linux.

Its look is the icon's yellow and cream on a black with a little yellow in it, with the icon's D-pad as the pattern. The font of the
headlines is Gabarito. The only picture is the app's window, and the note on it has the words of the app's own menu.

The download links come from GitHub's list of releases, pre-releases too, by the endings `.dmg`, `-setup.exe` and `_amd64.deb`.
They need no change for a release as long as `scripts/release-files.sh` keeps them. Without
such a file, or an answer from GitHub, a link leads to the newest release's page. "What's new" takes its version from there too.

`site/social.jpg` is the picture that a link to the page shows in a chat. It is a screenshot, so a new headline needs a new one.

The app's window in it, in `site/window.webp` and in `docs/images/free-games.png` (Dec 27 2026) is `dist/window.js` in a WebKit window that no
screen showed, with the free games of that day and made-up settings. So it has no account in it, and needed no window on the owner's screen.

It is at [lootnap.leowalsh.dev](https://lootnap.leowalsh.dev), on the owner's Cloudflare account. `cf deploy ./site` puts the folder there, by
hand after a change. In the first seconds after it a visitor can get the new page with an old script, so look at it a minute later.
`cloudflare.config.ts` names the address, and the old one, fgcd.leowalsh.dev, for links that are out there; `site/_headers` has the security headers. The page may connect
to GitHub's API only, so a new outside address has to go in there first.

## The reviews before the first release (Dec 23 2026)

Three reviews of all the code (safety, performance, a first-time user) and one click-through of the real window by somebody who
had never used Lootnap. Nobody found a way to a paid order, around a store's check, or to private data in the log. When idle,
Lootnap needs next to nothing. What they led to:

- **The user hears of a sign-out,** once until they have signed in again. Before, only the menu said that a store had signed them
  out. It does not remind them, since Epic and Steam are on by default and not everybody uses both; the menu's "!" stays.
- **A notice counts as told only once it was shown.** One that macOS did not take stays due.
- **The menu says when Lootnap cannot do its job:** notifications are off, the app was moved while it ran, `storage.json` cannot be
  read. It also says when the next check is and how long ago the last run was.
- **A due run waits** until the Mac has been awake for a minute and has a network. Offline, a run used to start about every 18
  minutes; one started in a short wake during the night was cut off by the next sleep. After an hour without a network it
  starts anyway, in case macOS is wrong. What the user starts never waits.
- **The window leads a new user to the sign-ins.** The click-through pressed "Claim now" on the welcome card before signing in
  anywhere: that found "no new games" above a list of five, and closed the card for good. The card now lists the steps and has only
  "Got it", an unused store's "Sign in" stands out, and the window and the menu use the same words.
- **A sign-in window says when it worked and closes itself** 5 s later, since WebKit writes a cookie up to 5 s late. "Open
  store" stays open, so a claim by hand is made there. Prime Gaming's script records a sign-in only when a run asks it to, so
  after the owner's sign-in on Dec 23 2026 the window stayed open and the store looked signed out. In the windows the user opens,
  Lootnap's page bundle now calls upstream's `detectAndRecordLoginState` for it.
- **Opening a sign-in window forgets that the store was signed in** (found by the owner in the installed app, Dec 23 2026: "Signed
  in" beside a login page). The store's page says it again within seconds if it is still so. A "signed out" is kept, since the
  menu's reminder rests on it.
- **At its start the tray forgets sign-ins recorded by another build** (`src/sessions.rs`). The installed app had taken over "signed
  in" for every store from the development build, whose real sign-ins it cannot see. A store that is signed in shows "Sign in" until
  its page or a claim run says so again.
- **A popup that stays empty says so in its title** and points to email and password. "Sign in with Google" did that then.
- **macOS asks about notifications later,** once the first thing the user started has ended or the window is closed.
- **IndieGala is left alone while it is off.** Upstream asked it in every run.
- **A store window ends itself** five minutes after its hour, even when its page hangs.
- **Start at login refuses an app opened from a disk image,** which would be gone at the next start.
- **Start at login is on for a new user** (the owner, Dec 24 2026), with a switch in the window too. Off, Lootnap claimed nothing after a
  restart, and the only word about it was the last line of the first steps. Lootnap turns it on once, at its first start from a place
  where it can stay, and `is_login_settled` in `tray.json` then keeps it as the user leaves it. Whoever had Lootnap before that keeps
  what they had. Development builds and copies with `LOOTNAP_DATA_DIR` never turn it on by themselves.
- **If the menu bar part fails inside, Lootnap ends** instead of leaving an icon that does nothing.

**Tried in a test copy** with empty data (Dec 23 2026): the first start, "Claim now" signed out, which now says "you're not signed
in" with a link, and a sign-in window that was told "signed in", said so in its title and closed after 5 s. Trying it showed that a
new user waited a minute for the renewal of a sign-in that never was; now there is none then, and that run took 15 s instead of
76. A tray whose app was moved away went on running and did not try again and again.

**Tried with unit tests only:** a real sleep, a missing network, the notifications, the menu's new lines, and a sign-in window that
closes after a real sign-in.

**Left as it is:** the window asks for changes four times a second while it is open, which costs little.

## Linking the Epic account at Amazon (Dec 23 2026)

Prime Gaming's offers for Epic need the user's Epic account linked at Amazon. Lootnap leads the user there, and the user agrees on
Epic's page; Lootnap still clicks nothing.

- **How it is seen:** a popup on Epic's site from a Prime Gaming claim means that the account is not linked. The claim ends with
  "needs your Epic account linked at Amazon" and logs `link_needed`.
- **How the user gets there:** the tray says so once and has the item "Link your Epic account at Amazon", which opens the offer's
  page. The page is kept in `lootnap:epicLinkPage` until an offer for Epic is claimed, in a run or by hand in that window. The tray
  stops asking once the offer is over or these offers are switched off.
- **When the offers are tried again:** they keep upstream's 24 hours between tries. Once an offer for Epic is claimed while
  the link was asked for, the tries of all of them are given back.
- **No black window any more:** on macOS the popups of a store window are Lootnap's own windows and close within about a second of
  their page, or its opener, asking for it.
- **Tried** with local pages only: five popups, four of which had to close and did. Not tried with Amazon's and Epic's pages, which needs
  an account that is not linked. The owner's log has the one real popup, from linking by hand on Dec 23 2026: it opened on
  `www.epicgames.com`, as Lootnap expects.

**The wheel:** the run that wins a prize on IndieGala's wheel names it in its summary. The attempt log only says that there was one,
since the text is the page's and may be a code.

## Open after the review of Dec 21 2026

1. **Fixed Dec 22 2026: Prime Gaming was reported as a problem on every run.** With the `declarativeNetRequest`
   stand-in, a signed-out lookup reads Prime's offers and records the store as OK. Not tried signed in.
2. **Changed Dec 22 2026: a quiet run gave up at once on Epic's security check** ("Just a moment…"), which can pass
   by itself. It now waits as for a captcha; one that does not pass still counts as a quiet try. No such check has
   been seen yet; the attempt log shows it as problem `action`, detail `healthEpicSecurityCheck`.

## Main window (Dec 22 2026)

The owner asked for a window that looks like the extension, as light and fast as possible.

- **It is upstream's popup, unchanged, on Preact instead of React** (`page/window*.ts`, `scripts/bundle.mjs`). This
  replaces the earlier plan of a settings window in plain TypeScript: a copy would have to follow upstream's popup
  by hand. Upstream's Android layout makes it fill the window. The script is 141 KB, 44 KB gzipped.
- **Lootnap's own look on top** (Dec 23 2026, the owner's choice from a mockup; the layout stays upstream's). `page/window.css`
  comes after upstream's stylesheet: the icon's yellow instead of green, warnings in orange since upstream's amber is too
  close to it, "In library" still green, "Signed in" yellow instead of grey (the owner, Dec 29 2026), the header and tabs stay while the page scrolls, and a wide window keeps a 560 px
  column. The bundle puts "Lootnap" into upstream's header and fails if that text is gone; upstream's
  icon addresses answer with Lootnap's icon (`dist/logo.svg`, cut from `icons/icon.svg`). Tried in WebKit at 360 and 1100 px.
  Not seen on Windows and Linux, where the title may need two lines beside Donate; the owner would then drop "Desktop".
- **No donation card** (Dec 23 2026, the owner's decision: donating should never feel forced). Upstream shows one from 20
  claimed games on; `noAsking` in `scripts/bundle.mjs` has it count as answered. The header's Donate button stays.
- **It is a process of its own** (`lootnap window`, `src/window.rs`), so the tray still has no webview and the window
  uses memory only while open. The two talk over stdin and stdout: clicks go to the tray, busy and claiming come back.
- **It opens when the user starts Lootnap and from the tray's "Open Lootnap".** Start at login passes `--login` and opens
  nothing. An entry written by an earlier build lacks the flag; switch Start at login off and on once.
- **"Claim automatically" in the window and in the menu are one setting**, upstream's `local:active`. Switching it on in the
  window starts a scheduled run, in which upstream decides whether one is due. While something else runs, that check waits. Switched
  on in the menu, the next check comes when it is due.
- **A schedule change runs upstream's own `initializeAlarms`** in the window (`schedule.js`, loaded only then), and
  "Notify about new games" its `handleNotifySwitch`. A chosen hour counts only under "Every day"; it stays stored
  under the others, where it once made Lootnap's checks early and upstream skip them.
- **`storage.json` has several writers now:** each write takes `storage.lock`, re-reads the file and changes one key,
  starting from what is in the file (`Storage::update`). A claim run passes the window's changes on to upstream's
  background.
- **`storage.json` says its own format** (Dec 23 2026): `lootnap:format`, now 1, written with every change. It is apart from
  `lootnap:upstreamVersion`, the extension's. A file without it is format 1. A file with another number is not read and never
  overwritten, so going back to an older Lootnap claims nothing instead of spoiling the file. A release that changes the format
  raises `FORMAT` in `src/storage.rs` and converts older files there.
- **Before the first run** the page is given the welcome card and "Every 6 hours" without storing them.
- **The time of the next check is upstream's own** since the extension's 4.4.0 ("Checked at 22:40, next at 04:40"), worked out by its code
  from the alarms Lootnap keeps. Lootnap adds a line only for what the extension cannot know: that a check waits for the internet. The
  icon's menu, which the extension does not have, keeps saying "in about 4 hours", beside how long ago the last check was.
  An unlock Epic has announced counts there too, also when it comes before a chosen hour (0.4.2).
- **The mark beside the icon is the extension's badge** (0.4.2): "!" when Lootnap needs the user, else the number claimed since the window was last open, or
  waiting while games are only listed, and "…" during a run. Not its "✓", which would be there most of the time and say nothing. Windows has no place for a text, so there the icon gets a red dot for
  the "!". The icon's tooltip says it in words everywhere.
- **"paused" and the welcome card's "Claim now"** are shown since 0.4.2. In a narrow window "paused" stands under the switch's name. That
  "Claim now" comes once the user is signed in to a store that is on, since before that it finds nothing and closes the card for good.
- **Settings that cannot be read any more while the window is open** are said in it, as when it opens (0.4.2).
- **"What's new" tells of Lootnap's own changes** (0.4.3, the owner's wish of Dec 30 2026: users should see in the app what got better). The extension's card came up only for its own
  news, so 0.4.0 to 0.4.2 were never in it. `page/whats-new.ts` stands in for upstream's `utils/whatsNew.ts`, in the window and in the background: a few lines on this version, once for
  everyone who updates and never for a new user. The extension's lines follow for who has not read them, and "Read more" opens the release's page. Each release writes its own
  ([releasing.md](releasing.md#making-a-release)).
- **A store's warning goes when it is dismissed or its switch goes off** (4.4.0). Upstream's background does that, and none runs beside the
  window, so `page/window-storage.ts` and `page/window-browser.ts` do it with upstream's rule.
- **While games are only listed, being signed out is no problem** (4.4.0, upstream's `isSignOutShown`), except for a day after a claim
  from a game's card. The menu, the notification and the container's page follow the same rule.
- **"Signed out" and the "!" in the tray come from the login keys of the stores that are on,** not from the badge, which
  upstream's popup clears when it opens. The badge still stands for other problems. Prime Gaming's state is unknown after its
  sign-in window closes, unless its page said "signed in".
- **A card's Claim is answered with an error once no claim run is going,** so that upstream's button is free again.
- **Links:** Log in opens Lootnap's sign-in window, also when clicked during a run: the tray opens each one asked for when
  the run has ended. Donate, Contact and the GitHub link go to Lootnap's developer and repository, not upstream's (the
  owner's decision). Upstream's buttons for a problem open Lootnap's own form, see "Bug reports". Other https links open in the default browser.
- **The extension's recheck of the sign-ins when its popup opens** (`recheckLogins`) was left out until Dec 30 2026. Now a run of its own does
  it, for every store and not only those that are not signed in. The owner decided the same day: once when the window is opened, again when the user comes
  back and the last answer is over an hour old, and in each automatic run. No timer ([signed-in.md](signed-in.md)).
- **Left out:** upstream's translations, since the rest of Lootnap is English only.

Measured on a release build: the window has its content 314 to 328 ms after launch (about 1 s the first time). The
window's process uses 38 MB, WebKit's helper processes not counted. The tray uses 23 MB, 24 MB before this change.

**Tried** with a copy of real data, under another process name and signed out: the three tabs, the switches, the
schedule, Log in, Claim now and a card's Claim up to the message each sends the tray, the CSV export, and a scheduled
run started by the real tray with the window open.

**Not verified**

- A signed-in claim started from the window, the tray's "Open Lootnap" clicked by hand, and links opening in the browser.
- The window in a bundled app (Dock icon, reopening from the Dock), and on Windows and Linux.
- Donate leads to GitHub Sponsors, which is not set up for the account yet. The icon (`icons/icon.svg`, Dec 22 2026) has not been seen in the Dock or Finder yet.

## The first claims on Windows and Linux (Dec 24 2026)

Lootnap 0.1.0 from its installers, on a Windows 11 PC and in the virtual machine with Ubuntu Desktop 24.04, both on Steam:

- **The sign-in worked with Steam's QR code.** The owner scanned it in Lootnap's window with the Steam app. Lootnap saw the sign-in and closed
  the window by itself. On Windows the first code stayed blurred with a spinner; opening the window again gave one that worked.
- **Upstream's script claimed a free add-on on each,** 2.3 s after its checkout started and with no captcha: The Holiday Express on
  Windows, Train Sim World 7: Metrolink Holiday Train Pack on Ubuntu. The runs were started by hand with `claim --listed` and an entry
  put into `local:steamGames`, as in "The first signed-in Steam claim".
- **Steam's side was checked.** Afterwards neither page had a free offer for this account, while signed out both still had one. Ubuntu
  got the same answer for the add-on claimed on Windows, so it does not come from Lootnap's own records.
- **A normal run after it (`lootnap claim`) ended well on both.** The sign-in still held, Steam listed no free game, and the stores where
  nobody is signed in were reported as signed out.

**Scheduled runs, later that day.** The installed Lootnap's own tray started them. For the first and the third, the time of the next check
was moved forward in `storage.json`.

- **Windows, Prime Gaming's code for GOG:** WarBreeds. GOG confirmed the code 6 s after the claim began. The owner had signed in to
  Amazon and GOG and switched these offers on. The GOG library was not looked at.
- **Windows, Epic:** Sea of Stars: Sunset Edition, at the PC's normal time (19:13). It was confirmed 10 s after the run began, with no
  captcha. The sign-in, made with Google, was about five hours old. Epic was switched off on the owner's Mac until then, so that the
  Mac did not take the game first.
- **Ubuntu:** the run started and ended well after 11 s, but nothing was left to claim. Nobody signed in to Epic there.

**0.1.0's `.deb`, installed over a running, older Lootnap on Ubuntu:** the tray started the new version within seconds, and Steam was still
signed in. It is the file of the release, byte for byte.

**Not tried:** a full game on Steam, IndieGala, a scheduled claim on Linux, and any claim with the screen locked. The owner had both
installations removed on Dec 25 2026, the virtual machine included, so another test there needs a new one and new sign-ins.

## The first GOG claim (Dec 25 2026)

A scheduled run of the installed 0.1.0 on the owner's Mac, at its normal time (19:21), claimed two games in hidden windows. Nobody
had moved its time or started it, and there was no captcha.

- **GOG:** Memoria, the first GOG giveaway Lootnap has found. GOG confirmed it 1 s after the claim began. The sign-in was two
  days old. The GOG library was not looked at.
- **Epic:** DEATHLOOP, a 24-hour giveaway. "Get" at 0 s, "Device not supported" at 0 s, "Add to library" at 7 s, done at 13 s.
  Upstream's script closes Epic's "Device not supported" notice and goes on. The sign-in from Dec 23 at 22:06 still held after 45 hours;
  the ones before it were lost within about a day.
- **IndieGala:** signed out, so its new freebie was left. The sign-in from Dec 23 worked on Dec 24 at 01:16 and was gone on Dec 25 at
  01:19. In between, two scheduled runs got a server error from its freebies page (502 and 500), which answered normally without a
  sign-in. Whether the two belong together is not known. A new sign-in to that account is refused since, and not only in Lootnap: see
  "IndieGala refuses the sign-in".

Whether the display was locked was not noted.

## A captcha in a hidden window (Dec 26 2026)

The captcha plan leaves a hidden page open for upstream's ten minutes, in the hope that the captcha goes away by itself. It did, the first
time it was seen: in a scheduled run at 07:22 on the owner's Mac, with Epic's "Together After Dark". The log and upstream's activity log
agree: the captcha showed 6 s after "Get" and had passed at 127 s, "Add to library" came at 132 s and the claim was confirmed. No window
was shown, so nobody can have solved it. The plan stays as it is.

From Dec 25 at 19:21 to Dec 26 at 19:25 the installed app claimed five games by itself, four of Epic's and one of GOG's. The sign-in to Epic was
69 hours old at the last of them. The captcha came 6 hours after the checkout before; another claim 6 hours after one, and
one 12 hours after, met none.

**The user could not get at it (Dec 30 2026, the owner).** For those ten minutes the window said "Needs captcha" and to press "Try again", which was
grey, since a run was going on. Then the captcha was gone, and the warning with it. In the extension that button is grey during a run too, but the tab with
the captcha is there to go on in. So "Try again" is never grey in Lootnap: it brings the page that waits to the front, or, with none, starts a run once the
one that goes on is over. "Claim <game>" in the menu does the same for a game that waits from an earlier run. Fab's warning has the button too when it is
about a captcha: upstream's text for it says to press "Try again", but upstream gives only Epic one. With no page of Fab's waiting it does what Claim now does.

**Those went away by themselves too.** The server's automatic check of 16:01 UTC that day met two captchas in Epic's checkout, from 386 to 507 s and from
520 to 633 s into the attempt, and the game was claimed at 16:12. The times are from the server's log. It does not say who solved them; the owner says that
nobody did. So all three seen so far in a hidden page were gone after about two minutes. That is no promise for the next one, so "Try again" is still needed.

## IndieGala refuses the sign-in (Dec 26 2026)

**Solved the same evening with a new account** ([below](#what-worked-a-new-account-with-a-password)). The old one was not let in again.

After the sign-in from Dec 23 was gone, IndieGala answered the owner's email and password in Lootnap's window on the Mac with "Invalid
username or password." The same account was in use in Safari and on a phone, so Lootnap looked like the cause. **It is not:** a new
sign-in is refused in ordinary browsers too. All tries were on Dec 26, on the same Mac, by the owner by hand:

| Where | Result |
|---|---|
| The installed app | refused |
| A debug copy under a name of its own, 0 cookies at its start, twice | refused both times, `invalid_username_password`, code `e250` |
| Chrome, email and password | refused |
| Chrome, "Sign in with Google" | back on the home page, not signed in |
| Safari, a new private window | refused |

- **Not the cause of the refusal:** cookies left in Lootnap's store, Lootnap's scripts and the webview. So Lootnap does not clear a store's
  cookies before a sign-in: the empty copy was refused as well.
- **IndieGala's IP check** is on for the account: for a visit from an address it does not expect, it opens no session and emails a code
  to enter on its sign-in page. The saved sign-in in Lootnap seems to set it off. Four such emails came 6 to 9 s after Lootnap had opened
  IndieGala: a scheduled run on Dec 24 at 01:15, and its sign-in window on Dec 25 at 10:16 and on Dec 26 at 11:38 and 12:30. The empty
  copy set off none. The owner entered the codes several times, on the usual connection and over a VPN: still not signed in.
- **Why the sign-in from Dec 23 was lost, most likely:** it was made from another address than the one Lootnap's runs come from, and
  the first run after it set off the check. The run still spun the wheel; by Dec 25 at 01:19 the sign-in was gone. The emails agree:
  those sent during that sign-in, from 22:36 to 22:40, name another address than the one sent for the run at 01:15.
- **Not known:** why IndieGala refuses the password, and why its code does not help. It may be the account, the IP check, or
  IndieGala's sign-in as a whole. A mistyped password is unlikely: Google's way in, which needs none of IndieGala, failed as well.
  New test accounts, under variants of the owner's address, got the same message on Dec 24. The new account under a different address
  works on the same Mac, in the same app. IndieGala had a data breach and made its members set new passwords in December 2026, and
  members on its forum report the same since: codes that do not help and a password that is refused. Whether that is the reason is not
  confirmed. The owner's question is with IndieGala's support since Dec 26.
- **Safari and the phone** may only have been signed in from before. When they last signed in anew is not known.
- **Not said by the page:** its sign-in script has messages of its own for a wrong captcha, a blocked account and an expired password.
  None of them was seen.

The debug copy read only the code and the message on the page, never a field, and is deleted.

### What worked: a new account with a password

The owner made an account under a different email address, with IndieGala's Google button.

- **Google's button did not sign in to Lootnap's window that evening:** it led back to the home page, signed out, twice (20:30). Chrome did
  the same with the old account. **It works since:** the owner signed in with it, and says so on Dec 30. The server's log has one sign-in
  window of IndieGala, on Dec 29 at 21:13 UTC, and the next scheduled run found all 8 freebies there in the account already, from 22:13 on. Why it failed on Dec 26 is
  not known. So the window and the README name Google first, and the password for when it leads back signed out.
- **An account made with Google has no password, and IndieGala's settings page cannot give it one.** It answers "Error [e510] - Current
  password is wrong" and has no field for a current password. Others with a Google account
  [met](https://forums.indiegala.com/threads/getting-e510-error-when-changing-account-details.25969/)
  [the same](https://forums.indiegala.com/threads/getting-there-was-an-error-when-trying-to-log-into-client-and-e510-error-when-trying-to-change-account-details.26131/).
- **Then the owner got in,** and Lootnap's window recorded the sign-in at 20:38. The advice was "Reset your password" on the login page,
  then the email and that password. Whether it was done exactly so was not noted.
- **Claim now at 20:40 claimed all 8 listed freebies in one run,** within a minute, in the installed 0.1.1. IndieGala answered each one
  as newly added; no captcha showed. The wheel offered no spin, and why is not known. The library was not looked at.
- **Lootnap's record of claimed freebies had to go first.** Upstream keeps it by the freebie's address (`local:indieGalaClaimed`), whichever
  account claimed it. The new account would have got only the one freebie the old account did not have.

**Not known yet:** whether this sign-in lasts. The last one was lost after its first scheduled run.

## Bug reports (Dec 24 2026)

The owner's decision: friends who test Lootnap report from the app, anonymously and without a GitHub account. Before, a report was
a public issue on GitHub.

- **One form** in the main window (`page/window-report.tsx`), opened from the header, the footer, a store's warning and the tray's
  "Report a bug…". It stands in for upstream's `utils/problemReport.ts`; the bundle fails if one of upstream's ways to it is lost.
- **Rust makes the text** (`src/report.rs`), the form shows that text and sends it. Diagnostics are upstream's and on by default.
  Lootnap's log, its newest 32 KB, is off by default.
- **The page sends it to Formspree,** the one outside address its policy lets it connect to. Formspree's free plan takes a small
  number of reports a month. Past that, sending fails, and the form offers an issue on GitHub, without the email address and the log.
- **While `storage.json` cannot be read** there is no main window, so the tray's menu has no "Report a bug…" either.
- **Below 390 px** the header hides the claimed count while a run shows its status: with the new button both no longer fit on a line.

Tried in headless WebKit and Chromium with made-up answers, from 343 to 700 px. The fake store plays the whole way on all three
systems, from the tray's menu to a made-up inbox. Formspree itself took one report of the largest size (37,000 characters) on
Dec 24 2026, sent with the app's address and headers but not by the app.
Windows opens an issue's address of 8000 characters whole (Edge, on GitHub's machine).

## The first signed-in Steam claim (Dec 22 2026)

- **The sign-in holds from one process to the next.** After the owner signed in, `local:steamLoggedIn` was removed and a normal
  run started: its background request found Steam signed in, with no Steam page opened. Whether that is still so after Steam's
  one-day web token has run out is not known; see "Steam, tested signed out" for what to do if not.
- **Upstream's script claimed a free add-on**, World of Warships Starter Pack: Ishizuchi, in 2.4 s with no captcha. The run was
  started by hand with `claim --listed`, since upstream lists games and not DLC; the entry was put into `local:steamGames` by
  hand. The owner then saw it in their Steam library.
- Not tried: a full game from Steam's own list, a scheduled run that claims on Steam, the age check.

## What a hidden window changes (measured Dec 22 2026)

macOS 27, Tauri 2.13.1, a local page with iframes, on a quiet Mac. A window that is never shown, which is what a scheduled
run has:

- reports `visibilityState` "hidden", gets no animation frames, ends no CSS transition or animation, and fires timers
  about once a second, in the page and in its iframes. `BackgroundThrottlingPolicy::Disabled` does not change that.
- may never finish loading when an MP4 `<video>` that preloads or autoplays is in the page before its load event. Two real
  Steam pages never finished hidden and took under 2 s in a visible window. Lootnap now goes on after 45 s (see "Steam").
- handles messages, clicks, layout and Rust's evaluations as a visible one does.

Windows that are covered, outside every screen, or transparent behind the others behave like the hidden one.

**It did not stall Epic's checkout** in the first hidden claim, which took 12 s, nor in the ones since. A captcha went away by itself there
too ([below](#a-captcha-in-a-hidden-window-dec-26-2026)). Upstream's "bring the stalled checkout forward" does nothing in a scheduled run.

**A way out if it ever does, not built, the owner's decision:** a transparent window behind everything with WebKit's occlusion check
switched off behaved like a visible one in every test, and shows nothing. It uses a private WebKit call
(`_setWindowOcclusionDetectionEnabled:`), and the page then reports "visible" while nobody sees it, which is close to the
rule against working around bot checks. Not tried with a locked or sleeping display. Only worth it if hidden claims stall.

**Reading the log of a scheduled run that claimed nothing** (`attempts.jsonl`; upstream's own steps are in `storage.json`
under `local:activityLog`):

| The log shows | It means |
|---|---|
| no `checkout_started`, the run ends "nothing to claim" a minute or more after it began | the page never counted as loaded (builds before the 45 s rule); rule out `held_for_next_run` and `left_for_user` first |
| a `report` with the problem `captcha` | a captcha; "captcha passed" later means only that it went away |
| `checkout_started`, no captcha, the end after about 120 s, `healthEpicCheckoutUnfinished`, "not brought forward" | most likely stalled because it is hidden; a captcha that was not noticed looks the same |
| the problem `action` with `healthEpicSecurityCheck` | Epic's "Just a moment…" check |
| `epicClaimSignedOut` | signed out |

"Not brought forward" alone proves nothing: every hidden checkout still open after 30 s gets it.

## The first IndieGala claims (Dec 22 2026)

Signed in by the owner, the development build claimed all 8 listed freebies with `lootnap claim --listed IndieGala <link>`, one
run each. IndieGala answered each one as newly added; no captcha showed. The owner's library was not looked at.
Claim now was not used, since it also spins the wheel, which signing in to IndieGala had turned on.

**The wheel** was spun later the same evening by a Claim now, in a hidden window, 20 s after the run began. It won GalaSilver.
A Steam key would go on to upstream's activation on Steam, which is not tried.

## The first Prime Gaming claims (Dec 23 2026)

Signed in by the owner, with Prime, on luna.amazon.com. Signing in turns on Prime Gaming and its Epic offers; Amazon Games offers
are on by default, and those with a code (GOG, Microsoft, Legacy Games) stay off. Prime's offers cannot be claimed one by one,
only by kind of store, so a Claim now takes all of them.

- **First run:** Arcadia Fallen, for Amazon Games, was claimed in 3 s. All seven Epic offers ended after 9 s with "its page ended
  without a report".
- **The cause:** the owner's Epic account was not linked at Amazon. "Get game" then opens Epic's page in a popup, which a hidden
  claim window drops. The owner linked it by hand in a window of Lootnap's and claimed one offer, CLeM, there. The popup stayed
  behind as a black window. What is wanted instead is in todo.md.
- **Second run:** the other six Epic offers were claimed, each in 3 to 4 s, in hidden windows. No captcha showed.
- **Checked:** a third run asked Amazon again, which listed all eight as claimed. The libraries at Epic and Amazon Games were
  not looked at.

**Open store** in the tray (`lootnap open <store>`) was built for this: the sign-in window without its change of settings. The
command is tried; the menu item is not clicked yet.

**Since then** a scheduled run claimed an offer with a code for GOG, on Windows
([the first claims there](#the-first-claims-on-windows-and-linux-dec-24-2026)). **Not tried:** a code for Microsoft or Legacy Games, a
scheduled claim for Amazon Games or Epic, a regional Luna site.

## The installed app's first claim (Dec 23 2026)

A signed build in /Applications, signed in by the owner to all five stores. `lootnap claim`, started by hand at 23:55, took 41 s.

- **Epic:** Fortune Seller was claimed in 15 s, with no captcha. Its order button said "Add to library", which upstream's built-in
  labels know. Its page at Epic was not looked at afterwards.
- **IndieGala and Prime Gaming** knew the owner: all eight freebies and six of Prime's seven offers were listed as claimed already.
  The seventh is WarBreeds, a GOG code, which is switched off.
- **Steam and GOG** were checked without a problem but had nothing free, so a claim there is still to be seen.

## Steam, tested signed out (Dec 22 2026)

**What works.** Steam's list loads in manual and scheduled runs. On a real 100%-off page (a DLC, World of Warships) the
hidden claim page opened, upstream's script answered, its function ran in the page through `scripting.executeScript`,
and the free-license request reached Steam, which asked for a sign-in.

**Pages that never finish loading, any store.** In a hidden window a Steam page with videos may never send WebKit's
load-finished event (5 of 8 game pages looked at have videos). Upstream gave such a claim up after 60 s without a word, and
the game waited a day. A page now also counts as loaded 45 s after it started, once upstream's script in it listens. Not
sooner: upstream gives Epic's page 15 s to show its button once it is told to claim, and with 20 s a slow Epic page, tried
with local stand-ins, lost a claim that works otherwise. Tried live: Train Simulator Classic reaches upstream's verdict.

**No silent loss.** A claim whose page never took upstream's message is named in the run's summary and logged as
`page_not_reached`, except for a game that links only to a store's front page. A claim that ends without a report while its
store is signed out says "signed out". In both cases Steam's games are tried again in the next run, not a day later. So is
an Epic game whose page never took the message (Dec 23 2026; covered by a test, not seen live yet). For one that found the
store signed out, upstream does it itself. A page that never loads is opened again in every run until the giveaway ends.

**Open: does Steam's sign-in outlast a day?** It holds from one run to the next. Public sources: Steam's web token lasts about a day, and Steam's own
pages renew it through login.steampowered.com from a longer-lived cookie. Lootnap asks for the list and the owned games from
`/robots.txt`, which may not renew it. If a signed-in run a day later finds Steam signed out, start that page at
`https://login.steampowered.com/jwt/refresh?redir=https%3A%2F%2Fstore.steampowered.com%2Frobots.txt`; tried signed out only,
where it ends on `/robots.txt`.

**Limits of upstream.** It lists games, not DLC. Its "claimed" for Steam means that Steam answered OK, not that the license
was seen. `local:epicCheck: false` does not stop the request for Epic's list. The age check is not tested. The sign-in and a
claim worked later the same day, see "The first signed-in Steam claim".

## The first unattended claim (Dec 22 2026)

At 19:12 a scheduled run, started by the menu app, claimed Dungeon Clawler, a 24-hour giveaway, in a hidden window: "Get" at
0 s, "Add to library" at 6 s, done at 12 s, no captcha. Visible windows took 11 s, so Epic's checkout does not stall because
it is hidden, at least here. The owner was at the Mac and the display was on; a locked or sleeping display is not tried.
It was one checkout, 18 hours after the last. To make the check due, `local:lastOpened` and the alarm were moved back by hand.

**From the sign-in before it:**

- "Sign in with Google" opened a small window that stayed grey (`popup` in the log, origin `www.epicgames.com`). The
  cause is not looked into; the owner said it can wait.
- The owner did not see the "Remember me" box in the first window, and ticked it when signing in again.
- **Epic can renew a sign-in by itself.** Told "signed out" at 17:02, Lootnap's sign-in window showed the store signed in 7 to
  9 s after Epic's sign-in page opened, twice (18:55 and 19:09). The owner confirmed that it was automatic: nothing was
  clicked. One window in between stayed on the sign-in page, so it does not always happen, and a hidden window is not tried.
  Since the same day a claim run opens that page once, hidden, when Epic says "signed out", before it asks the user; see
  "Renewing Epic's sign-in".
- The sign-in window had no Dock icon, so a covered or minimized one was lost. It has one now.

## Do sign-ins last? (measured Dec 22 2026)

**Cookies with an expiry date survive the way Lootnap ends** (macOS 27, Tauri 2.13.1, unbundled, a local server). 712 runs ended as a claim run
or a sign-in window does, by a direct exit or by SIGKILL, 0 to 10 s after a cookie was set. The next process, started at
once, always had the newest persistent cookie, on a busy Mac and on a quiet one. WebKit writes cookies 1 to 5 s late, but
its network helper saves them when the app goes away. So the end of a run stays as it is.

**Cookies without an expiry date never survive a run.** A store that uses one unless "Remember me" is ticked forgets the
user each time. Public projects report 8-hour cookies for Epic without it and 30-day ones with it (not verified), which
fits the sign-in that was lost after a day. The sign-in window and the welcome card ask to tick it. If Epic signs Lootnap
out again, open its sign-in window first: the account may still be remembered there.

**Epic signed Lootnap out again within 16 hours.** The last proof of a sign-in is the claim that ended on Dec 22 at 01:15; the
scheduled run at 17:02 was told "signed out". The run at 09:26 opened no Epic page, and `local:epicLoggedIn` still said
`true` until 17:02: it holds what the last Epic page showed, not whether the session is alive. "Remember me" was probably not
ticked: the owner first saw the box that evening, and ticked it when signing in at 19:11. The run at 17:02 also showed that Epic's product page loads and answers in a hidden window, 6 s after
the start, and that a signed-out game keeps its try.

## Renewing Epic's sign-in (built Dec 22 2026)

The first time in a run that an Epic claim page says "signed out", the host keeps that message back and opens Epic's sign-in
page in a hidden window, where nothing is clicked or typed. If Epic then shows the user as signed in, the claim page is loaded
again and the claim goes on. After 60 s without that, everything goes on as before: "signed out", and the tray asks. Once per
run, for every kind of run, Epic only. The claim's window is closed meanwhile (until Dec 27 2026 it was only hidden), and the
claim goes on in a new one.
The design is in [renew-epic-sign-in.md](renew-epic-sign-in.md).

**Tried with local stand-in pages, under another process name:** renewed; not renewed within 60 s; renewed while the product
page still said signed out (no second try); the claim window gone in the middle; and renewed in a scheduled run's mode, with no
window shown at any point. On macOS the claim window came back behind the active app, without taking the focus.

**On Epic's real pages** it ran for the first time on Dec 23 2026 at 19:13, in a scheduled run, and was not renewed within the
60 s. The log did not say why, so it now notes what the page shows. In a test copy without cookies, the hidden page loaded
within about a second, showed no check, and stayed on the sign-in form. An hour after the failed try the owner opened the sign-in
window themself, with the same cookies: it stayed on the form as well. So Epic had forgotten the sign-in, about a day after
"Remember me" was ticked.

**Not tried:** a claim that goes through a checkout after a renewal; Windows and Linux, where the window that comes back may take the focus.

**Known limits:** upstream's script reads the sign-in state for at most 5 s per page, so a store page that shows it later counts
as not renewed, and the user is asked.

### Who sees Epic's "Remember me" (Dec 31 2026)

The owner signed in on the server with email and password and saw no such box. Epic's sign-in page draws it only when the connection is in the EU, Iceland, Liechtenstein,
Norway, Switzerland or the United Kingdom (`eeaAndAssociatedCountriesCodes` in its script), and there it starts unticked. For everybody else there is no box, and the page sends
`rememberMe: true` by itself. Epic counts the owner's server as outside that list and their Mac as inside it, which is why the box was seen on the Mac only. So Lootnap says "if you
see it". This was read in the page's code.

**That sign-in did not last (Jan 1 2027).** It was made at 15:15 UTC with email, password and a code from Epic. Scheduled runs claimed with it at 16:01 and 22:03. In the run
of 04:03 Epic had ended it, and its sign-in page did not sign the user in within the 60 s that Lootnap waits there. What it showed is not known: the log writes `/id/login` for every
page below it but the code's, also for the one where Epic asks which account to go on with. So it held for between 6 hours 48 minutes and 12 hours 50 minutes,
which fits the 8 hours of a sign-in that is not remembered.

**The likely reason (found on Jan 1 2027, not confirmed yet at the real Epic): Lootnap dropped Epic's account cookie.** Epic's tokens last 8 hours. What brings new ones is another
cookie, `EPIC_SESSION_AP`, and some users get that one without an end date. A browser drops such a cookie as it closes, and each run of Lootnap's is a browser that closes at its end. So the
cookie was gone as the sign-in window closed, the 8 hours ran on without it, and the first run after them found Epic signed out. In a browser that stays open, the same sign-in would have gone on.

- **Measured (Jan 1 2027, from the owner's Mac, signed out, with no account):** Epic sends `EPIC_SESSION_AP` with every answer below `www.epicgames.com/id/`, and never with an end date. Its value
  mostly stays the same.
- **Measured on the server (names and end dates only):** after the sign-out, of Epic's own cookies only `EPIC_DEVICE` and `EPIC_LOGIN_ID` were left, both from Dec 26. `EPIC_SESSION_AP` is not in that file, though Epic's
  page was opened there many times. The file only takes cookies with an end date (libsoup's `soup-cookie-jar-text.c`), so it says nothing about those without one.
- **Measured by others:** without that cookie the store still showed the user as signed in, by its 8-hour tokens, but Epic's account service refused them, and no page brought it back
  ([feldorn #163](https://github.com/feldorn/free-games-claimer/issues/163)). That fits the two runs here that still claimed within the 8 hours. After a sign-in with "Remember me" ticked, both it and `EPIC_SSO_RM`, the "Remember me" itself, had no end date. Epic was signed
  out at each next start of that container's browser, until the browser was made to keep such cookies ([#183](https://github.com/feldorn/free-games-claimer/issues/183)).
  The extension's author [writes the same](https://github.com/spin311/epic-free-games-claim/blob/a20f58e01d645cdda9babecbbba8e9b0a0c28664/CLAUDE.md): "some sign-ins get it as a session cookie, gone when the browser closes".
- **Not known:** what Epic sent at the owner's own sign-in, and why some users get an end date and others none. The Mac's sign-in of Dec 23 lasted six days, with gaps of up to two days between claims and no renewal in
  its log, so that one most likely had cookies with an end date. Its cookies were not read.

**Ruled out, or unlikely:**

- **The engine on Linux losing cookies.** One with an end date survives there from run to run, as on macOS and Windows: [a run of the fake store](https://github.com/leow427/Lootnap/actions/runs/53135603102) on each system shows it, with a "Remember me" that has one. The 712 runs [above](#do-sign-ins-last-measured-dec-22-2026) were on macOS only.
- **The code.** The Mac's log has a sign-in with a password and a code on Dec 20 2026 at 17:36 UTC. On Dec 21 and twice on Dec 22 Epic's sign-in page then led on by itself within 7 to 10 s. So a code does not end it as such.
- **The server's connection.** It is an ordinary home line, not a data centre's. Nothing found says that Epic treats it otherwise, and nothing proves that it does not.

**What the next sign-in there can show.** A look at the cookies' file right after it tells `EPIC_SSO_RM` and `EPIC_SESSION_AP` with an end date. If one is missing, Epic either did not send it or sent it without an end
date: the file cannot tell these apart. Only a sign-in that outlasts a run more than 8 hours later, with a Lootnap that keeps both, proves the reason. Until then the app's own texts stay as they are.

**Epic may also have waited for a click.** For a user it remembers without a session, its page says "Welcome back" and waits until the account is clicked, without asking for a password
(read in its script, and seen by the extension's author). The log could not tell that page from the sign-in form. Lootnap clicks nothing there, but the extension does since 4.4.2, with its
new setting "Sign in automatically", off at first. It comes with that update.

### A sign-in with Google ends after 8 hours (Dec 29 2026)

The owner kept being signed out of Epic, on the server and before that on the Mac. **Each time it was a sign-in with Google.**

- **Measured on the server:** `EPIC_SSO`, `EPIC_BEARER_TOKEN` and the store's `EPIC_AUTH_…` end exactly 8 hours after it. Nothing longer-lived
  comes with them. Opening Epic's sign-in page while signed in, and a dry run, moved none of these ends.
- **With a password and "Remember me"** the one of Dec 23 2026 on the Mac still claimed a game on Dec 29, six days later. That it was a
  password follows from the log, which has no popup for it.
- **Epic's sign-in page** sends `rememberMe` with a password only. Who sees the box: [above](#who-sees-epics-remember-me-dec-31-2026).
- **Google's own sign-in** in the same data store ends in two years. So the popup of the third sign-in opened and closed within 1.6 s,
  with nothing asked. Epic's store then showed a security check, which went away.

**Decided by the owner:** Google stays a way to sign in, and it has to last. So the renewal now presses Epic's Google button for a user
who signed in with it ([renew-epic-sign-in.md](renew-epic-sign-in.md#signed-in-with-google-dec-29-2026)). It is tried against the fake store only so far.

**The first real try could not work (Dec 30 2026, 10:46 UTC, the owner's server).** The run opened Epic's sign-in page, pressed nothing and gave up after 60 s. Lootnap
did not know that this user signs in with Google: that sign-in was made at 18:31 the evening before, with a build from before the note on it existed, and the
newer one was installed at 21:20. Two separate looks gave the same answer, from the log (no `google_pressed`, an end after 60.2 s, while a press
starts the 60 s anew) and from copies of the settings, which had no note until the owner signed in with Google again at 11:43. **Not known:** whether the press
would have led back in, and what Epic's page showed, since the log said only `(other)`. No renewal through Google has been seen at the real Epic yet.

**The first real press led to a code (Dec 30 2026, 22:13 UTC, the owner's server, 0.4.2).** Epic had ended the sign-in. Lootnap pressed the button after 10 s, Google's popup
closed itself 1.4 s later at `www.epicgames.com`, and in the 60 s after that Epic did not sign the user in: `popup_closed`. In that minute the owner got a text
with a code, and confirmed that it was Epic's and comes each time they sign in there with Google. So the press works, and with two-factor sign-in it can only
end at that code, which is the user's to enter. Three more tries would have sent three more. Since 0.4.3 Lootnap stops at the first and advises the password
([renew-epic-sign-in.md](renew-epic-sign-in.md#epic-wants-a-code-dec-30-2026)). Advising to turn two-factor sign-in off is no way out: Epic's help says that it is needed for some
of its free games.

**Email and password are the recommended way for Epic, on every system (the owner, Dec 31 2026).** The owner asked whether the Mac had the problem too. It had: its log says "signed
out" of Epic on Dec 22 and again on Dec 23, and since the sign-in without Google on the evening of the 23rd it held until Epic was turned off there on the 29th. So the title of
Epic's and Fab's sign-in window, the README, the website and the "What's new" card name email and password. Google stays possible, and is renewed as before.

**A sign-in window could also make Lootnap forget a sign-in that was fine.** Opening one clears "signed in", and Epic's page stays on its
form for some who are signed in, so closing it left "not known". For Epic it is now put back.

## Upstream's newest version, checked every night (Dec 23 2026)

`.github/workflows/upstream.yml` runs `npm run update-upstream` every night on Linux and keeps nothing of it: the pin stays
where it is. When it fails GitHub emails the owner, which is GitHub's own notice for a failed run, and does so every night
until Lootnap's side is fixed. When the pin is already the newest version nothing is built. It does not see a change of
meaning, so the diff still has to be read; the run's log lists the commits and files.

## Windows and Linux (Dec 22 2026)

`.github/workflows/checks.yml` runs the four commands on both, for pull requests, code pushes to `main` and pushes to
`ci/**`; macOS is built locally. Both build and pass the tests. On Dec 23 and 24 2026 Lootnap was used by hand on Windows 11 and in a
virtual machine with Ubuntu Desktop 24.04 (GNOME on Wayland), signed out: [user-flow-audit.md](user-flow-audit.md) has what was
found. Lootnap has claimed on both since, see "The first claims on Windows and Linux". What is known to differ:

- The webview's data follows the bundle identifier there, not the program's name, so a renamed test copy would open the
  owner's sessions. With `LOOTNAP_DATA_DIR` set Lootnap changes its identifier, which gives it sessions of its own.
- The setting that keeps a hidden window from being slowed works on macOS only, so a hidden checkout may stall.
- On Linux the main window has a webview folder of its own, since two processes on one cookie file could lose a sign-in.
- The Windows tray cannot show the "!"; a waiting captcha shows only in the menu and the notification. Ubuntu shows it.
- On Windows a click on the gift box opens the window and a right click the menu. Elsewhere every click opens the menu.
- A click on a notification opens the window. macOS does that by itself for an app; elsewhere Lootnap does (`notify::open_on_click`). Not on
  Windows once the notification is in the notification centre: seen on a real PC, 4 of 4.
- GNOME brings a covered window to the front only when it is hidden and shown again, since a click in the icon's menu gives Lootnap no token.
- A `.deb` installed over a running Lootnap takes its file away. The tray sees that (`update::is_replaced`) and starts the new version.
- Starting Lootnap again opens the window of the one that runs. macOS does that by itself; elsewhere the second one leaves a file
  `open.request` for the first.
- Links from the window reach the browser on Linux with a token that lets it come to the front. GNOME shows nothing otherwise.
- Lootnap knows whether there is a network on macOS and Linux, not on Windows.
- A desktop without tray icons (GNOME without the AppIndicator extension) has no menu, so no Quit. The window, with the switch for
  Start at login, comes back by starting Lootnap again.
- `lootnap log` probably prints nothing in a Windows release build.
- An installed Lootnap updates itself on both since Dec 24 2026, see below.
- The installers are an NSIS setup for this user on Windows and a .deb on Linux ([releasing.md](releasing.md)). Only an installed
  Lootnap has its own name on Windows' notifications: the name comes from its entry in the Start menu.

## Updates on Windows and Linux (Dec 24 2026)

The owner wants Lootnap to update itself on all three systems. [releasing.md](releasing.md#how-an-installed-lootnap-updates-itself) says how it
works; why it is built like that:

- **The updater plugin looks, downloads and checks the signature on every system, but installs on macOS only.** On Windows its
  installation ends Lootnap before the installer has run, so nothing is left to notice a failure. On Linux it asks for an
  administrator's password, which Lootnap never handles and nobody may be there to give.
- **Windows:** the program is renamed while it runs, so its own installer can put the new one in place unseen. The old one comes
  back if that fails.
- **Linux:** the new version goes into the user's data folder and the package's program hands over to it, as Steam and
  Discord do. An `apt` repository would update Lootnap with the rest of the system, but needs a place to host it and a key of its own.
- **On Linux the update comes over rustls,** not OpenSSL, so that one package fits systems with different versions of it.

**Tried on GitHub's machines** (Windows Server, Ubuntu 22.04 and macOS), with `.github/workflows/updates.yml`: a version was installed as
a user would, and its tray found a newer one, put it in place and started it, also after another start. An update with one bit
changed, an old version announced as a new one, and a signed file that installs nothing were refused, and the old version stayed.
An update from a real release came with [0.1.1](#011-is-out-dec-26-2026). Not tried: one on a user's own Windows or Ubuntu computer.

## A fake store (built Dec 24 2026)

Lootnap's reliability could only be measured with real giveaways, a few a week. `npm run fake-store` now runs the whole app against
made-up games as often as wanted, on macOS, Windows and Linux. [claiming.md](claiming.md#runs-against-a-fake-store) has how to run it
and what it cannot show.

**Decided by the owner:**

- No switch for a test store in the app, since that would weaken a check for everyone. The fake store answers at the stores' real
  addresses, and its pages follow the real ones as closely as possible, without saved copies of them in the public repository.
- It runs on GitHub for every pull request, on all three systems and for all stores.
- What has to hold: a free game of each store is claimed and the store's own orders agree; nothing that costs money is ordered and
  nothing twice; with a captcha the user is told, its window is in front, and solving it finishes the claim; a sign-in copes with a
  wrong password and a captcha, closes by itself, and the claim then works.
- No windows on the owner's computer without asking first.

**How it gets in.** The ordinary build is tested, from outside: a library loaded into a renamed copy on macOS and Linux, and WebView2's
own environment variables on Windows, give its webviews a proxy on the same computer and accept the fake store's certificate.
A first try with a cargo feature in the app worked as well and was dropped for the reason above. On a person's computer the hosts file
and a certificate in the keychain are not used, though they are simpler: they hold for the whole computer, so the owner's browser and
the installed Lootnap, which is signed in, would have met the fake store too.

**Measured on GitHub's machines,** each case with a copy of its own and with upstream's real waits:

| | macOS | Linux | Windows |
|---|---|---|---|
| The ordinary cases, three rounds in a row | 144 of 144 | 147 of 147 | 147 of 147 |
| The captcha cases with the two that take over ten minutes, once | 6 of 6 | 6 of 6 | 6 of 6 |
| One IndieGala game, before the last fix below | | | 1,186 of 1,200 |
| The same with it | | | 500 of 500 |

macOS plays 48 cases and not 49: a second start goes through macOS there, which knows no test copy. In the 500 runs WebView2 left out a
page's start 13 times, and each was made up for.

**What it found in Lootnap,** all fixed:

- **A check could hang for two hours.** A setting that changed just as a check started, as when a user opens the window and soon
  presses "Claim now", was sent to a page whose script did not run yet. It was lost but counted, so the check waited for the page
  until its time limit, and the window said "Checking…". Seen in 4 of 80 tries on Linux; `src/claim/background.rs` now decides when a
  page can be told, with tests.
- **Starting Lootnap again could open no window.** When its window was just closing, the tray told that window to come to the front, and
  it went away with the message. Seen in 1 of 40 tries on Windows. The window now says that it is there, and one that ends without
  saying so is opened anew.
- **A game or a whole store could be given up although its page had loaded,** on Windows. WebView2 now and then says only that a page
  has loaded and not that it came, and Lootnap then took the tab for one without a page and refused each message to it: "not tried, its
  page did not load or answer", or a list never asked for. Seen in 14 of 1,200 runs with one IndieGala game, and very likely what lost
  Epic's list once before. A page that has loaded now counts as there; `src/claim/page.rs` decides it, with tests.

**What it showed besides:**

- After a kill the next run takes up where it was: a game not ordered yet is claimed, one ordered in the last second is found to be
  owned. None was ordered twice.
- A page that never finishes loading is claimed all the same, after 45 s; one that never answers costs a minute and the other games go on.
- When the stores are gone, each one still to be looked up costs a run about a minute, since upstream asks four times. The run ends by
  itself and names what it could not reach.
- A scheduled run claims one Epic game and holds the second, and a run some hours later claims that one.
- `lootnap claim` ends by itself on Windows. That it did not was seen twice over SSH, in a session without a desktop, and never on
  GitHub's desktop.

**Seen in the pictures** of a captcha, a sign-in and the main window on each system, looked at by an AI that did not know Lootnap: with a
captcha it is clear what to do and what follows, and nothing covers it. The main window says "Checking…" for up to a second after "Check
finished". On the bare Linux desktop of GitHub's machines (Openbox) a sign-in window opened behind the main window up to 0.4.2; on Ubuntu's it
came to the front.

## A container for servers (built Dec 26 2026)

Lootnap on a server, used through a web page behind a login. Why it is built as it is, and the questions for the owner, are in
[container.md](container.md). Not published: the compose file builds the image from the source.

**Lootnap's window is a real web page there** since Dec 26 2026, the owner's choice; the first version showed a picture of the whole desktop. The fake
store plays a person with nothing but a browser at it, wide and as on a phone (`fake-store/cases/page.mjs`).

- **Tested without a real store,** on a home server of the owner's (Intel, Ubuntu 26.04) and on GitHub's machines (Intel and ARM), by
  `container/test.sh`: no start without a password or HTTPS or with VNC, nothing without the login, one port only, messages passed on, a
  stop that waits for a claim, and the same data after it. The fake store on the image's own desktop: all cases on each of the three (51 on
  Dec 26 2026), and all 59 of Dec 27 2026 on GitHub's two.
- **What a page sees of its browser engine,** asked with a page of our own: WebGL 1 and 2 that draw, H.264, VP9 and AAC, emoji, English,
  the time zone from `TZ`, `navigator.webdriver` false. The user agent is WebKitGTK's own.
- **At the real stores, signed out:** the first look listed 7 free games. Steam's front page opened. Epic's sign-in page showed "Verify you are
  human", which nobody clicked.
- **Needs** about 300 MB with Lootnap's window open, 650 MB with Steam's page and 820 MB with Epic's. The image has 1.6 GB, unpacked.
  A build from nothing passed with 2 GB of memory and no swap.
- **Signed in to Epic** (Dec 27 2026, the owner by hand, with "Sign in with Google"). The first try came to nothing: Google's popup opened, and
  77 s later the owner closed the window with Epic still not signed in. The second went through 15 s after its popup opened. Why the
  first failed is not known: the log had a popup's opening, not how it ended. Since then it has a line for that too, `popup_closed`: the site
  the popup was on last, and whether the page, the user or the end of the store's window closed it. A site that is neither a store's nor a
  known sign-in service's is "(other)", since an employer's or a school's would say who the user is.
- **A dry run, signed in to Epic** (a minute later): all 7 free games were already in the account, each page answered, no captcha. So it never got to a
  checkout, and whether Epic asks for a captcha there is still open.
- **Not tried:** a checkout and a claim in it; a rented server; a server with a graphics card passed on; Podman and the NAS makers' own
  programs.

### Its updates (Dec 29 2026)

The owner asked for automatic updates in Docker. **Lootnap in the container now updates itself like the one on Ubuntu,** from the same signed releases.
Why it is not an image that is pulled, and what still needs a new image, is in [container.md](container.md#7-lootnap-updates-itself).

Switching the updater on was not enough. Each of these would have broken it:

- The tray looks for updates only while Lootnap's window is closed, and the container's page counts as one that never closes.
- After an update the tray starts the new version, and the container starts Lootnap again too: two of them.
- While Lootnap looks for an update it is busy, and the page takes that for a store's window that is about to open.
- As the container stops, it ends an open sign-in window by the program's path, which is another one after an update. It would have waited a
  minute for it.
- Releases had no package for ARM, so a container there would have looked every hour and found nothing. From the next release on they have.

**Tested on GitHub's machines, on Intel and ARM** (`scripts/try-update.mjs --container`, with a key and a server of its own):

- The container found the new version at its start and went on as it within seconds. One Lootnap and one page ran afterwards, and the container itself
  was not restarted.
- A signed file that is no package was refused, and Lootnap went on.
- A new container of the old image went on as the new version. One whose image is too old for that version kept its own, and refused the update.
- A stop does not wait for a sign-in window or the download of an update that was left open (`container/test.sh`).

**Not tried:** an update from a real release, and one while somebody has the page open in a browser. **A known limit:** a new version that ends right after
its start is started over and over, and nobody gets a message.

**Two things to know:** a container from before this has to be built anew once, and an update reaches containers with the first release after 0.3.0.

## The first claim in the container (Dec 29 2026)

(The second came 41 minutes later: [a Prime Gaming code for GOG](#the-extensions-441-dec-30-2026).)

**It works:** at 22:59:35 UTC a scheduled run in the container on the owner's server claimed Calico (Android) at Epic. It took 14 s, met no captcha and showed no
window. So it was also the first claim on Epic under Linux, and the first real one with the extension's 4.4.0.

- **The time of the check was moved forward by hand,** as for the first scheduled claims on the other systems. Lootnap did the rest: with the container stopped,
  `checkFreeGames` in `lootnap:alarms` and `local:lastOpened` in `storage.json` were set back, and it was started again.
- **The sign-in was one with Google,** from less than 8 hours before.
- **IndieGala's list was read in the same run** without a captcha. Its games were already owned.
- **The Mac that is connected to that server** showed one more claimed game.

## A computer connected to a server (built Dec 29 2026)

The owner asked for it: Lootnap on a Mac or a PC shows and controls the Lootnap on a server, and claims nothing itself. **Decided:** the server is the
container and nothing else, a computer finds it by its address, and a link that counts once lets it in. No server of ours in between, as RustDesk has
one. How it works, why, what was tested and the questions for the owner are in [server.md](server.md).

- `lootnap claim` itself refuses while a computer is connected, also when nobody knows any more to what. So nothing on it can claim beside the server.
- The window stays the one it was and looks as before (**decided** the same day, after the first version had opened a wide one). What it shows comes from the
  server. So what the extension gets reaches it with the server's Lootnap, and nothing has to be built twice.
- "Wide layout" in its settings shows the wide page after all, for whoever likes it more (the owner's wish, the same day).
- It counts and lists the games that computer had claimed itself with the server's, so the number at its top does not start again at 0 (the owner, the same
  day). Only the window adds them up; the server's own list, which it goes by when it claims, stays as it is.
- The libraries for the connection were all in Lootnap already, for its updates.

## Less memory while games are claimed (Dec 27 2026)

Lootnap needs the most memory for the few minutes in which a check has store pages open. The owner asked for less, without losing
reliability. Three changes, none of which alters what a store's page contains or does:

- **Epic's claim page is closed while the sign-in is renewed,** and a new one opens for the same claim. Until then both of Epic's pages
  were open at once. See [renew-epic-sign-in.md](renew-epic-sign-in.md).
- **The hidden page that makes a store's requests is closed once it is not needed,** 7 s after its last answer, or 12 s after a request
  that failed: upstream asks a store in trouble again after up to 10 s, and each try should not cost that store a page load.
- **Store pages open one at a time.** A page holds up the next for a minute at most, so one that hangs costs the others no more than that.

**Measured on a Mac** (Dec 27 2026, both versions one after the other, hidden and signed out, two runs each, the app and all of WebKit's
processes):

| | Before | After |
|---|---|---|
| Highest, with Epic's sign-in being renewed | 975 and 971 MB | 748 and 736 MB |
| In the middle of such a run (median) | 553 and 576 MB | 316 and 298 MB |
| Highest, with one Epic page and no renewal | 766 and 733 MB | 751 and 720 MB |
| In the middle of such a run (median) | 229 and 239 MB | 183 and 183 MB |

So one Epic page sets the floor: it takes some 350 MB itself and WebKit's graphics process another 220 MB while it draws. A page for
requests takes about 31 MB. Not measured: several stores with games at once, where the third change counts, and Windows and Linux.

**What it costs:** a check in which several stores have games takes longer. With a game or two in each of the five, the fake store's run
took 44 to 51 s before and takes 56 to 68 s now.

**What a review found, now fixed:** upstream notes the tries at all of a store's games before it opens the first page. With the pages one
after the other, a run that is cut off leaves more games noted that were never opened, and each would have rested for a day. Lootnap now
takes those notes back.

**Looked at and not done:** blocking Epic's images or WebGL, since the pages have to stay as a store sends them; WebView2's low-memory mode
on Epic's page and private interfaces of the browser engines, since either may change how a checkout runs.

## The states nobody meant (Dec 26 2026)

[state-machines.md](state-machines.md) lists the 81 lifecycles in Lootnap and the extension that no type names, with 127 places where
they reach a state nobody meant, and says what became of each. What was decided while they were fixed:

- **A run that failed counts as not done.** Its check comes again within the hour, not a whole interval later. The background page
  says every 20 s that it is there, and a run whose background has been silent for 5 minutes fails, so that a page that hangs no
  longer holds everything up for 2 hours. The computer's sleep does not count.
- **A claim run that ends without a result has an exit code of its own,** 6. The tray then no longer points to "Last run", which
  would be the run before.
- **What the user clicks while something runs waits its turn,** in one queue in the tray, and each click is answered. The tray also
  sees what a Lootnap before it left running, by asking whether `webview.lock` is held. A click that a closing store window no longer
  takes opens it anew.
- **A code goes on the list before anything can lose it.** Lootnap reads it from the address as Prime Gaming's page leaves for the store
  that redeems it, and hands it to upstream's own list; upstream takes it off once it is redeemed. A gift won on IndieGala's wheel
  goes there as its page opens.
- **A store window is read once more after the user closed it,** hidden and for 5 s at most, so that a sign-in made just before
  counts. On macOS, Cmd+Q in a claim run's or a store's window closes that window like Cmd+W, instead of ending the process.
- **Lists that two processes change** are changed by what was added and removed, never written back whole.
- **Upstream hears of an install or an update until it has dealt with it.** Its version is stored after that, not before.
- **The old version waits beside the new one until that has answered `lootnap version`,** on all three systems, and comes back if it
  does not. Only the look-up and the download have a limit for the whole of them; putting the new version in place is not ended
  halfway. One gap is left: after a power cut while Windows' installer writes, somebody has to start `lootnap-old.exe`, which repairs
  `lootnap.exe` and goes on as that. On macOS it is a power cut before a new version that does not start has been asked.

Tested without a window only, but for two things on GitHub's machines: a code whose page never comes, as a new case of the fake
store, and on Windows a damaged `lootnap.exe` that the old program puts right, as a part of `updates.yml`.

## The extension's 4.4.0 (Dec 28 2026)

The first version that changed store code since the plan was written: 147 files and 18,000 new lines, tests included. The pin went from 00fe1b4 to
0fd6574. Built in one night while the owner slept, by [the main rule](#the-main-rule-lootnap-follows-the-extension-dec-28-2026).

**What came with it,** and is in Lootnap now:

- **Fab, a sixth store,** with its switch and the choice of license under Epic Games. Off until the user switches it on, as in the extension.
- **Games can be hidden** from the lists. They are still claimed.
- **A store's warning can be dismissed,** and goes with the store's switch. "Prime Gaming needs your Epic account linked" is such a warning now.
- **The time of the next check** under the list, "Every day" in place of "Once a day", a hint when Epic signs the user out again and again, and
  the "What's new" card. The menu, the notifications and the container's page follow where they say the same ("Main window").
- **A run at the moment an announced Epic game becomes free,** set days ahead as an alarm of its own (`epicUnlock`). Lootnap took an alarm that
  far ahead for one from before the clock was set back, and would have run every 15 minutes.
- **Epic's claims are paced by upstream too:** 15 s between two checkouts and three orders in any five minutes. Its author found, in the reports of
  its users, that captchas follow the number of recent orders and not the time between two.
- **A game behind an age or PIN gate no longer holds up the others,** and a page that leaves Epic's checkout says so
  ([state-machines.md](state-machines.md#with-the-extensions-440-dec-28-2026)).

**Fab.** All its assets are claimed in one hidden tab. Fab itself adds one that is free; one on sale for nothing goes through Epic's checkout, on
the asset's own page.

- **Upstream accepts Fab's license agreement for the account,** once, right before the first asset is added. Lootnap leaves that as it is, and
  the README says so.
- **A dry run opens only Epic's product pages.** Fab's claims need no script that could stop before the order.
- **Fab and Epic go together.** Epic's switch turns Fab off as well. So while Epic is off, the menu and the container's page offer no sign-in to
  Fab and say why.
- **A captcha in Fab's checkout** in a scheduled run counts as a problem with the store. It gives no "Claim ..." item, since upstream has no way
  to claim one asset again but Claim now or the asset's card. "Try again" in the window's warning shows it while it waits (Dec 30 2026).
- Fab's own bot check gets no window: upstream waits for it, then says that it needs the user.

**The 3 hours between Epic checkouts stay** for scheduled runs, on top of upstream's pacing, and Fab's checkouts count like Epic's. Each asset waits
or goes by its own end, and one that needs no checkout never waits. Upstream's finding speaks against the 3 hours as the reason for fewer captchas.
Whether Lootnap still needs them is the owner's to decide, once its log has more checkouts.

For an asset that waits, Lootnap refuses to open its page and leaves upstream's next question, whether it is in the library, without an answer.
Upstream then goes on to the next asset. With an honest "no" it would count as a checkout that failed and show a warning; with the tab closed, as
it was at first, the assets after it would be lost for this run.

**Found by two reviews and fixed before anyone used it:** an asset that was already dealt with was held along with a later one; one that ends soon
freed all the others from the 3 hours; an Epic game that had been ordered still waited for the user over the captcha before it; and after signing in
from the menu, Fab stayed hidden in a list whose stores had been chosen before.

**Not verified**

- Anything at a real store: a dry run and a claim with 4.4.0, and all of Fab, whose real pages were not seen. The fake store plays both.
- The new parts of the window in Lootnap itself. They were looked at in a browser, at four widths.

## The extension's 4.4.1 (Dec 30 2026)

A small version, but three of its changes would each have broken Lootnap, and the tests saw only a part of one. The pin went from 0fd6574 to 84f1c1d.

- **A Prime Gaming code goes on the user's list before the page that redeems it is opened,** and the address holds a random number in place of the code. That page
  looks the code up in the list. This is what Lootnap had added for itself after [the states nobody meant](#the-states-nobody-meant-dec-26-2026), so that part of Lootnap is
  gone. Two things were needed for it:
  - *The store's page has to get the list.* It got nothing before, and every code would have stayed with the user. It now gets the codes for that store and no others,
    and only in a claim run: a store page's own scripts run beside upstream's here, which they do not in a browser.
  - *A code on the list is no longer the end of a claim.* Lootnap took it for that and would have closed the page that was about to redeem it.
- **The extension's build now says whether it is Safari's.** Lootnap's did not, and the first text of any page would have failed. A value like that which is missing now fails the
  bundling.
- **The class that gives the popup the layout of a whole page is called `phone`,** no longer `android`. The window would have had the size of a popup.
- **Steam is left alone for 23 hours after it refused a check,** but for Claim now, and is not asked at all while it is off.
- **Only links to a store's own site are taken from a store's page,** and what only the popup may ask for is refused to a page. Lootnap had both rules already.
- **For Safari only,** so not in Lootnap: a notice about access to sites, no notifications and no Donate button. No new setting and no "What's new" card.
- **Fab's sign-in shows before its first check:** Lootnap's sign-in window already did that.

**The first real claim with it worked** (Dec 29 2026, 23:41 UTC, in the container on the owner's server): a scheduled run claimed Construction Simulator 3 at Prime Gaming
and redeemed its code at GOG, the new way. 15 s from Amazon's page to GOG's yes, no captcha, no window, and no code was left on the list. The time of the check was moved
forward by hand, as [for the one at Epic](#the-first-claim-in-the-container-dec-29-2026). The same run read all five stores without an error.

**Not verified:** a claim at Epic with it, and a code for Microsoft or Legacy Games, which the fake store does not have either.

## Renamed to Lootnap (Dec 27 2026)

**Why:** on Dec 26 2026 the extension's author added to its README that the name "Free Game Claimer" and the icon are not part of
the GPL. Whoever publishes a changed version needs a name and an icon of their own, and has to say that it is not the original.
The app had an icon of its own, but not a name. The owner chose Lootnap: it loots while you nap.

**What changed:** everything that carried the name. The program, the app identifier, the repository, the website's address, the
container, the environment variables (`LOOTNAP_...`) and the keys in `storage.json`. These keep the old one on purpose:

- what lets 0.1.1 become Lootnap (below), the files of 0.1.0 and 0.1.1, and the first line of 0.2.0's release notes, which tells
  the users of those what happened to their app;
- the update key's file and the notary profile on the owner's Mac, and the website's worker on Cloudflare, which nobody else sees;
- every mention of the extension itself, which is called Free Game Claimer. Its notices on Epic's page begin with that name, and
  `page/i18n.ts` puts Lootnap's there.

**Nobody has to do anything.** An installed 0.1.1 finds the next release at the repository's old address, which GitHub forwards. So
no repository may ever get the old name again. It installs Lootnap as an update, and the first start then does the rest:

| | What the user finds after it |
|---|---|
| Settings, log, sign-ins | As before. They are moved, not copied, once the old program and its last claim have ended. If that fails, everything goes back to its old place. Lootnap then uses it there and tries again at its next start, but not on a Mac: WebKit would make a new, empty store under the new name there, so Lootnap says what is in the way and ends. 0.1.1 itself runs into that too, if somebody clicks on Claim now or a check comes due while its update is in place and its window still open. |
| Start at login | On if it was on, and off if the user had switched it off in the list of Windows or of a Linux desktop. macOS tells no app what is switched off in its Login Items, so there it is on again, and may say once more that the app runs in the background. |
| Notices | One that the app is now called Lootnap, once the user is at the computer. macOS allows notifications by identifier, so there Lootnap asks for them again at that moment. Otherwise it would stay silent about captchas until the next sign-in. |
| Mac | `Lootnap.app`, in the same place, from the first start at login or after an update on. A start by hand leaves the old name, since macOS follows the place of an app that the user opened. |
| Windows | Lootnap in the Start menu, on the desktop and in Settings > Apps. Its folder keeps the old name. |
| Ubuntu | Lootnap runs, but the list of apps shows the old name until the new `.deb` is installed by hand. That one removes the old package. |
| Container | The data moves by itself too. The name to sign in to the page with is now `lootnap`. `FGCD_NOTIFY_URLS` still works. |

**The one trap:** someone who installs Lootnap by hand beside the old app has both. While the old one runs, Lootnap leaves its data
alone: on a Mac it asks the user to quit the old one first, also while a claim of the old one still goes on; elsewhere the old one
opens its window.
