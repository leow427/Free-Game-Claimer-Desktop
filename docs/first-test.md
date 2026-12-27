# First test: can the macOS webview hold an Epic sign-in and claim a game?

**Done on Dec 20 2026: it can.** The results are in [plan.md](plan.md#first-test-results-so-far). This is kept as the test to
repeat if Lootnap ever needs its fallback engine; `cargo run` on `main` starts the real app, not this one.

The `spike/webview-epic` build is a tray item and one Epic window, nothing else. It clicks nothing:
you do every step by hand. While the window is open it reads the page once a second and logs what
it sees to `~/Library/Application Support/io.github.leow427.lootnap/attempts.jsonl` (the path is
printed at start). Every line also prints in the terminal.

Start it with `cargo run` from the repository. "Lootnap" appears as text in the menu bar; there is no
Dock icon. Closing the window keeps the app running; only the tray's Quit ends it.

## 1. Does Epic serve the page?

Tray → Open Epic Store. Look for the free-games page with its game cards.

- Fine: a `page` line with `"origin":"https://store.epicgames.com"` and soon `"signed_in":false`.
- Blocked: a blank page, an error, or Cloudflare's "Just a moment" (`"security_check":true`). Note
  what it showed and stop there; the test has its answer.

## 2. Does sign-in work?

Click Sign In in the window and sign in the way you normally do (email, Google, passkey). Note any
method that fails or any page that complains about the browser.

- Fine: back on the store, a `page` line with `"signed_in":true`.

## 3. Does the session last?

Close the window, Quit from the tray, run `cargo run` again and reopen the store. Then reboot and
do it once more.

- Fine: `"signed_in":true` each time without signing in again.

## 4. Does a claim go through, and did a captcha show?

Open this week's free game and click Get, then finish the checkout yourself. Solve a captcha if one
appears. Do this once per free game; each checkout is one attempt.

- `checkout_started` when the checkout opens, `captcha_shown` / `captcha_cleared` if one appears,
  then `attempt_ended` with `outcome` `claimed`, `abandoned` (checkout closed with no claim) or
  `unknown` (window closed or page left mid-checkout).
- Check the game is really in your library on Epic's site; the log can miss a claim (see below).

## The rate

`cargo run -- log` prints how many attempts there were, how many met a captcha and how many ended
claimed.

## What the log cannot see

- A captcha other than hCaptcha, or one inside a frame from another site than Epic's store.
- The order's total in the "Total" row: only whether the checkout offers "Add to library" (free)
  or a paid button.
- A claim whose signals all came and went between two reads a second apart, if you then leave the
  page within 15 seconds: that ends as `unknown`.
