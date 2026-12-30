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
   that Epic's sign-in page leads back to. `false` is ignored, since the page may still move on. The host then closes the
   window, opens a new one for the claim tab with its `opened_url`, and sends that page `claimGames` once it has
   loaded and its script listens, as upstream does with a new tab. It is shown if the one before it was.
4. **Not renewed** means: 60 s have passed, the sign-in window is gone, or the claim tab was closed. The host closes the
   sign-in window and passes the kept message on, as it would have at once before. Upstream records "signed out" and forgets
   the attempt. Its answer closes the claim tab: the page would have asked for that next, but is gone. Upstream then stops, and
   the tray asks the user to sign in.
5. Not at all before a claim run has once started with Epic signed in (`lootnap:epicWasSignedIn`) or claimed a game there, and before
   `lootnap:signInsSeen` has an entry for Epic: a new user who starts a claim before signing in would wait a minute for nothing.
   Until Dec 24 2026 only their first claim was spared that.
6. Since Dec 30 2026 it also starts without a claim: when a run that had nothing to claim at Epic looks whether the user is still signed
   in, and is not ([signed-in.md](signed-in.md)). There is no claim tab and no kept message then. Renewed, Epic stays recorded as signed
   in. Not renewed, it is recorded as signed out.
7. Once per run. A second `epicClaimSignedOut`, also after a renewal that seemed to work, is passed on at once.

Scheduled runs open no Epic page while the store is recorded as signed out, so a renewal that failed is not repeated every
few hours: the user is asked, once, as now.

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
  signed in. No address: a sign-in address carries tokens.
  They answer question 1 in todo.md over time.

## Signed in with Google (Dec 29 2026)

Epic ends such a sign-in after 8 hours, and its page has no "Remember me" for it, so nothing above can renew it. Google's own
sign-in in the same webview lasts for years, though, and the Google button then leads through without a question.

- **Who:** the sign-in window notes in `lootnap:epicSignedInWithGoogle` when Epic's popup to Google closed itself and the user was signed
  in. Signing in without it takes the note back, unless Epic led on within 20 s: then it still knew the user. For anybody else the
  button is never pressed: Google may know them under another Epic account.
- **When:** 10 s after the page opened, since a sign-in that Epic remembers leads on by itself within 9 s. Once per run, and only
  while the page shows neither a security check nor a captcha.
- **How:** `PRESS_GOOGLE` clicks `#login-with-google`, on `https://www.epicgames.com/id/login` only. The popup it opens is the one a
  renewal's page may open, `/id/login/google/…`, and stays hidden. From the click on Google has 60 s. All that is left closes with the renewal.
- **If Google or Epic asks for anything,** it is not renewed, and the user is asked to sign in as before.
- **The log** gets `google_pressed` between `renewal_started` and `renewal_ended`.

A sign-in from before this has no note, so its user signs in with Google once more.

**Fab's sign-in window counts too** (Dec 30 2026), under the same conditions: Fab leads to Epic's own sign-in page, with the same button and
the same account. If Epic is not recorded as signed in by then, it is asked at once.

## Left out

Other stores and ways in, a second try, a setting, any other click and any key press in the sign-in page, and anything against a bot
check: a sign-in page that shows one is simply not renewed.
