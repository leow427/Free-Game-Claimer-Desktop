# Renewing Epic's sign-in without the user: design

Written Dec 22 2026. Epic's sign-in page has twice signed the owner back in with nobody clicking (plan.md, "The first
unattended claim"). When Epic says "signed out" during a claim run, Lootnap opens that page once in a hidden window and carries on
with the claim if Epic signs the user in. If not, everything goes on as before. It touches nothing there, except for a user who
signed in with Google ([below](#signed-in-with-google-dec-29-2026)).

## Flow

It all happens in the claim run's host, `src/claim/renewal.rs`. Upstream sees one claim tab that took longer, or nothing if a look at the
sign-in started it (6).

1. A claim tab's script finds the store signed out and sends `epicClaimSignedOut`, then waits for the answer before it asks
   to close its tab. The first time in a run, the host keeps that message back: no answer, not passed on, not followed.
2. The host opens Epic's sign-in address (`signin::sign_in_url`) in a hidden window, in every kind of run. Only Epic's content
   scripts run in it, popups are refused but for Google's, and it is no tab to upstream. Once it is open, the host closes the claim
   tab's window, shown or not: Epic's two pages at once were Lootnap's memory peak, and the claim page only waits for its answer.
   To upstream the tab stays open. If the sign-in window does not open, the claim page stays and the message is passed on at once.
3. **Renewed** means: that very window reports `local:epicLoggedIn` as `true`, which upstream's script does on the store page
   that Epic's sign-in page leads back to. That script gives up after 5 s, and the page's header took 7 s on the owner's server, so Lootnap also
   reads the header itself each second, and only on `https://store.epicgames.com`. `false` is ignored, since the page may still move on. The host then closes the
   window, opens a new one for the claim tab with its `opened_url`, and sends that page `claimGames` once it has
   loaded and its script listens, as upstream does with a new tab. It is shown if the one before it was.
4. **Not renewed** means: 60 s have passed, the sign-in window is gone, or the claim tab was closed. The host closes the
   sign-in window and passes the kept message on, as it would have at once before. Upstream records "signed out" and forgets
   the attempt. Its answer closes the claim tab: the page would have asked for that next, but is gone. Upstream then stops, and
   the tray asks the user to sign in.
   A run that ends meanwhile, or is stopped, has not failed to renew it: no failure is counted, and the next run
   tries the renewal, and the game, again.
5. Not at all before a claim run has once started with Epic signed in (`lootnap:epicWasSignedIn`) or claimed a game there, and before
   `lootnap:signInsSeen` has an entry for Epic: a new user who starts a claim before signing in would wait a minute for nothing.
   Until Dec 24 2026 only their first claim was spared that.
6. Since Dec 30 2026 it also starts without a claim: when a run that had nothing to claim at Epic looks whether the user is still signed
   in, and is not ([signed-in.md](signed-in.md)). There is no claim tab and no kept message then. Renewed, Epic stays recorded as signed
   in. Not renewed, it is recorded as signed out.
7. If Epic asks for a code, it ends at once, as in 4 ([below](#epic-wants-a-code-dec-30-2026)).
8. Once per run. A second `epicClaimSignedOut`, also after a renewal that seemed to work, is passed on at once.

**One failure is not the end** (Dec 30 2026). The network may have been gone in that minute. `lootnap:epicRenewalsFailed` counts the renewals
through Google that did not bring Epic back. While it is 1 to 3, each run that claims tries again, although Epic is recorded as signed out. If a game
waits, upstream opens its page: it does so by itself every 12 hours, and Lootnap clears its time of the last such check
(`local:epicSignInRecheckAt`) as the run begins. That page leads to the renewal as in 1, and the game is claimed in the same run. If none waits,
Lootnap looks at Epic once upstream is done, as in 6. It is one try per run either way. After the fourth failure Lootnap leaves Epic alone until the user signs in. Any
proof that Epic knows the user takes the count back, and so does a sign-in in a window of theirs. The user is asked once, after the first failure,
and the sign-out counts once. Runs that only ask the stores do not try again, nor does an hourly one that comes too early for upstream.
Upstream forgets "signed out" right before it opens that page. If the page says nothing, or the run is cut off or killed, it is put back.

The count goes up as a renewal starts, and back when it works. So a process that is killed in it leaves its try counted, and the next run that claims
tries again; one that crashes Lootnap each time ends after four. A renewal that the host itself ends, after a click of the user's or as the run fails, uses no
try up unless Google's button was pressed by then, since Epic may have sent a code. It leaves the count at 1 at least, or Epic would stay "signed out" with nobody trying. That goes for other ways in than Google too: they
get that one try, and a real failure sets their count to 0.

Two failures leave no other try, since Epic may have sent the user a code and would send the next: `code_wanted` and `popup_closed` set the count to 4,
so Epic is left alone until the user signs in.

Without Google as the way in nothing is tried again: scheduled runs open no Epic page while the store is recorded as signed out, but for upstream's
own check with a claim tab, every 12 hours at most.

## Details that matter

- **The closed window.** It goes a moment after the host closed it. What it still says of its page counts for nothing, and its
  end or a crash that crosses with it neither ends the renewal nor closes the tab. So each window has a label of its own, and
  a tab is found by the label of the window it has now. Only the answer to the kept message closes the tab, not one to an
  earlier message of the page.
- **The new page.** A reply that was asked of the old page must not count for the new one. A page that does not take
  `claimGames` within `CALL_TIMEOUT` is closed. The claim counts as not told (`is_told`) until the new page took it, so such a
  game reads "not tried, its page did not load or answer".
- **The hidden window's page** may only set `local:epicLoggedIn`. Its messages are refused.
- **The tray** shows "Signed out, choose Sign in" and its "!" for that while nothing runs, and during a run only once the badge
  is "!", which upstream sets when a claim tells a problem. Before that the run may be about to renew the sign-in.
- **The log** gets `renewal_started` and `renewal_ended` with whether it worked, and between them a `page` line each time the
  window's page changes (since Dec 23 2026): its site, whether it shows a security check or a captcha and whether Epic says
  signed in. No address: a sign-in address carries tokens. Epic's sign-in page has the path `/id/login`, whatever comes after that, its page for a code `/id/login/mfa`, the one where it
  asks which account to go on with `/id/login/switch-account`, and any other page that is no game's is `(other)`.
  They answer question 1 in todo.md over time.
- **Why it failed** is in `renewal_ended` as `reason`, since Dec 30 2026. The first that fits, from the top:

  | `reason` | |
  |---|---|
  | `cut_off` | The run ended or was stopped |
  | `code_wanted` | Epic asked for a code |
  | `window_gone` | The window or its claim tab went away, or it did not open |
  | `check_shown` | The page last showed a security check or a captcha |
  | `not_with_google` | Google is not the known way in, or Epic wants a code with it, so nothing was pressed |
  | `popup_left_open` | Google's popup was still open: Google or Epic asked for something |
  | `popup_closed` | It closed, and Epic kept the user at its sign-in page. No other try follows |
  | `store_silent` | It closed and Epic led on to its store, which did not say in time who is there |
  | `no_popup` | The button was pressed, and no popup came |
  | `no_button` | The page never had the button |

## What a browser drops as it closes (Jan 1 2027)

Epic's tokens last 8 hours, and new ones come only with its account cookie `EPIC_SESSION_AP`. Some users get that one, and the "Remember me" beside it (`EPIC_SSO_RM`), without an end date
([plan.md](plan.md#who-sees-epics-remember-me-dec-31-2026)). A browser keeps such a cookie until it closes. Each run of Lootnap's is a browser of its own that closes at its end, so
`src/epic_session.rs` gives these two an end date, 30 days later. To Epic, Lootnap is then a browser that stays open.

- **Only these two,** only Epic's, and only without an end date. They stay in the browser engine's own store, beside the cookies it keeps anyway. No log has them, and nothing sends them anywhere.
- **When:** after each page that has loaded, in a popup too, and as the process ends. Epic sends them anew with every answer of its account pages, again without an end date, so once after the sign-in would
  not do. After any site's page, because Epic's may lead on to Fab's or Amazon's at once. What stays open: a power cut between Epic's answer and the next page.
- **Whoever leaves "Remember me" unticked** stays signed in as well, as in a browser that is never closed. Signing out on Epic's page works as before.
- **A sign-in from before this** is not helped: its cookie is gone. The user signs in once more.
- **Not confirmed yet** at the real Epic. The fake store plays it on all three systems: without this the user is asked again once 8 hours are over, with it they are not.

## Signed in with Google (Dec 29 2026)

**Lootnap recommends email and password for Epic** (the owner, Dec 31 2026), with "Remember me" ticked [where Epic shows
it](plan.md#who-sees-epics-remember-me-dec-31-2026), in the title of its window, the README and on the website. It is not the whole answer: the first such sign-in
on the owner's server was gone within 13 hours. Google stays a way in, and what follows is for whoever takes it.

Epic ends such a sign-in after 8 hours, and its page has no "Remember me" for it, so nothing above can renew it. That was measured while Lootnap still dropped
the cookies above, so it may have had the same reason. Not known yet. Google's own
sign-in in the same webview lasts for years, though, and the Google button then leads through without a question.

- **Who:** the sign-in window notes in `lootnap:epicSignedInWithGoogle` when Epic's popup to Google closed itself and the user was signed
  in. Another service's popup that closed itself takes the note back. Popups that are not of Epic's sign-in page (`/id/login/<service>/…`) say
  nothing. For anybody else the button is never pressed: Google may know them under another Epic account.
- **How long the user was at Epic's sign-in page** says the rest (`src/signin/way_in.rs`, since Dec 30 2026 for Fab's window too). Over 20 s there without a popup: they signed in
  another way, and the note goes. Less: Epic still knew them, and the note stays. The time adds up, but not while the page shows a check or a captcha or a
  popup is open, nor while the window is at Fab or a slow store page. It starts anew when a popup has closed itself: over 40 s after Google's, Epic did not
  take that account, and the user went on without it. At the first real sign-in it was 14 s. A wrong "yes" costs four silent tries, a wrong "no" ends the renewal
  for good, so whatever is in doubt changes nothing.
- **Changing the account** in a window that was opened to look around counts as well: that time counts once the page has said "signed out".
- **When:** 10 s after the page opened, since a sign-in that Epic remembers leads on by itself within 9 s. Once per run, and only
  while the page shows neither a security check nor a captcha.
- **How:** `PRESS_GOOGLE` clicks `#login-with-google`, on `https://www.epicgames.com/id/login` only. The popup it opens is the one a
  renewal's page may open, `/id/login/google/…`, and stays hidden. From the click on Google has 60 s. All that is left closes with the renewal.
- **If Google or Epic asks for anything,** it is not renewed, and the user is asked to sign in as before. If it is a code of Epic's, the button is
  not pressed again ([below](#epic-wants-a-code-dec-30-2026)).
- **The log** says in `renewal_started` whether Google is the known way in (`with_google`). Then come `google_pressed` and the popup's
  `popup_closed`: the site it was on last and who closed it, "window" if it was still open at the end.

The note has two more values. `"code"`: Google is the way in, but Epic then asked for a code. `"stuck"`: Epic kept the user at its sign-in page after
Google, most likely for a code too, but at a page that Lootnap does not know. Only `true` has the button pressed.

A sign-in from before this has no note, so its user signs in with Google once more.

**Fab's sign-in window counts too** (Dec 30 2026), under the same conditions: Fab leads to Epic's own sign-in page, with the same button and
the same account. If Epic is not recorded as signed in by then, it is asked at once.

## Epic wants a code (Dec 30 2026)

With two-factor sign-in turned on, Epic sends a code after Google too, by text or mail. So the button had one sent to the owner, the
three tries after it would have sent more, and all of that again 8 hours after the next sign-in. What Lootnap does about it:

- **How it is known:** the page is at `/id/login/mfa` on `https://www.epicgames.com`, or is under `/id/login` and has the field
  `input[name="code-input-0"]`. `src/probe.js` gives both the path `/id/login/mfa`. Three other public projects use these two for it. **The path is the real
  one:** the log of the owner's Mac has it from the first sign-in there, on Dec 20 2026 at 17:36 UTC, after a new password was set. **Not confirmed:** that Epic asks at
  the same page after Google. The log's `page` lines will tell.
- **In a renewal** it ends the renewal at once, and the note becomes `"code"`. Somebody who signs in another way keeps their note. No other try
  follows until the user signs in. If they do so with Google and a code, a later renewal only opens Epic's page, which may still know them, and presses nothing.
- **If the page is another one,** Google's popup closes and Epic keeps the user at its sign-in page: `popup_closed`. The note becomes `"stuck"`, which
  counts as a code too. If the user then takes Google again, only the time can tell whether Epic wanted a code: at over 10 s between Google's popup and the
  store the note stays `"stuck"`, and at less it becomes `true` again. So such a page costs the user one code that they did not ask for, not one after each sign-in.
- **In a sign-in window** a code after Google's popup makes the note `"code"`, Google without one `true`, and a code without Google's popup `false`. So
  once the user has turned the codes off and signed in with Google, the renewal works again. The time at the page for the code does not count as time at the sign-in page.
- **What the user is told,** while the note is `"code"` or `"stuck"`: the notification that asks to sign in to Epic and the title of its window say to use email and
  password with "Remember me" instead of Google. Whoever was told of the sign-out before is told once more when the code is new.
- **Not told apart:** a sign-in page that was too slow to lead on within 60 s. So the texts say that Epic "may" want a code. Once Epic has led on to its
  store, it wants none, and the next runs try again as before: `store_silent`.
- **The code itself** is the user's. Lootnap does not read, type or send it.

## Left out

Other stores and ways in, a second try in the same run, a setting, any other click and any key press in the sign-in page, and anything against a bot
check: a sign-in page that shows one is simply not renewed.
