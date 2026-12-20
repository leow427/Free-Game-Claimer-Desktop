# Plan

Written Dec 20 2026 from a read of upstream at `75e32ba` (v4.3.3). Nothing here has been tested
against a live store yet.

## What upstream is

[spin311/epic-free-games-claim](https://github.com/spin311/epic-free-games-claim): a WebExtension
built with WXT, React 19 and TypeScript, GPL-3.0. It ships for Chrome (MV3) and Firefox (MV2,
including Firefox for Android). Stores: Epic, Steam, GOG, IndieGala and Prime Gaming, with Prime
codes redeemed on GOG, Microsoft and Legacy Games.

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
   headed browser under `xvfb`). FGCD therefore needs a real browser engine with a window, even if
   the window is hidden. Claiming with HTTP requests alone is not an option for Epic.
3. **Hidden pages get throttled.** Firefox and Edge slow a background tab's checkout for minutes
   (upstream #386), and upstream works around it by selecting the tab. A hidden FGCD window will
   meet the same thing.
4. **The store-page code barely touches the extension API.** Outside `background.ts`, nearly every
   extension call is `browser.runtime.sendMessage` (33 uses) or `runtime.onMessage`. The content
   scripts could run unchanged in any engine that provides those two functions.
5. **GPL-3.0 applies to FGCD.** A port that reuses upstream's code must be GPL-3.0 with public
   source. Donations and paid distribution are allowed.

## Hurdles, in priority order

| # | Hurdle | What upstream gives us | What FGCD has to add |
|---|---|---|---|
| 1 | Persistent authentication | Sign-in detection per store (`utils/loginState.ts`, `loginUrls.ts`) | A browser profile of its own that keeps cookies on disk across restarts; a sign-in window; a notice when a store signs out |
| 2 | CAPTCHA handling | Detects Epic's captcha, shows a banner in the page, reports a `captcha` state with "Try again" | Show the hidden window and send a desktop notification; count how often it happens |
| 3 | Reliable claiming | Zero-price check on Epic's order (`epicOrderTotal.ts`), confirmed-claim records (`confirmedClaims.ts`, `claimHistory.ts`), Steam ownership check (`steamOwnership.ts`), one checkout at a time | Keep these as they are; the same guarantees have to hold after the port |
| 4 | Account security | Never sees passwords | Profile directory readable only by the user, separate from the user's own browser; nothing leaves the machine |
| 5 | Upstream compatibility | — | Submodule pinned to a commit; reuse content scripts and `utils/` unchanged where possible; a check that fails when upstream changes a file FGCD has ported by hand |
| 6 | Background execution | Schedule rules (`utils/scheduling.ts`, `enums/claimFrequency.ts`) | Start at login, run after wake from sleep, close the browser engine when a run ends |
| 7 | Cross-platform | — | launchd, Windows startup entry, systemd user unit or XDG autostart |
| 8 | Resource use | — | No browser engine in memory between runs |
| 9 | UI and distribution | The popup's React UI and 17 translations | Tray icon, settings window, installers, updates, attribution, donations |

## Open decisions

These block the first real code.

1. **Which browser engine does the claiming?**
   - *The system webview* (WKWebView, WebView2, WebKitGTK) inside a Tauri app. One small binary,
     its own cookie store, nothing to install. Unknown: whether Epic's bot checks accept an
     embedded webview. WebKitGTK on Linux is the one least like a mainstream browser.
   - *An installed browser* (Chrome, Edge, Brave, Firefox) started with a profile of its own and
     driven over its debugging protocol. Closest to what upstream is tested on. Needs one of
     those browsers installed, and the debugging connection is itself something bot checks look
     for.
   - *A bundled Chromium.* Works everywhere, adds well over 100 MB and its own security updates.
2. **How much is rewritten in Rust?** Every line ported by hand has to be ported again when
   upstream changes it. Proposed split: Rust for the service, schedule, storage, notifications and
   tray; upstream's TypeScript, unchanged, for everything that runs inside a store page.
3. **Which stores first?** Proposed: Epic and Steam, upstream's defaults.

## First step once those are decided

A throwaway test of hurdles 1 and 2 on Epic alone, in the chosen engine: sign in by hand, quit,
reboot, check the session is still there, then claim one free game and record whether a captcha
appears. If the engine fails this, nothing built on it matters.
