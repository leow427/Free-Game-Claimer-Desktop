# Renewing Epic's sign-in without the user: design

Written Dec 22 2026. Epic's sign-in page has twice signed the owner back in with nobody clicking (plan.md, "The first
unattended claim"). When Epic says "signed out" during a claim run, FGCD opens that page once in a hidden window, touches
nothing, and carries on with the claim if Epic signs the user in. If not, everything goes on as before.

## Flow

It all happens in the claim run's host, `src/claim/renewal.rs`. Upstream sees one claim tab that took longer.

1. A claim tab's script finds the store signed out and sends `epicClaimSignedOut`, then waits for the answer before it asks
   to close its tab. The first time in a run, the host keeps that message back: no answer, not passed on, not followed.
2. The host opens Epic's sign-in address (`signin::sign_in_url`) in a hidden window, in every kind of run. Only Epic's content
   scripts run in it, popups are refused, and it is no tab to upstream. A claim window that is shown is hidden meanwhile: its
   signed-out page would invite the user to sign in there, and the renewal's end would cut that off.
3. **Renewed** means: that very window reports `local:epicLoggedIn` as `true`, which upstream's script does on the store page
   that Epic's sign-in page leads back to. `false` is ignored, since the page may still move on. The host then closes the
   window, loads the claim tab's `opened_url` in the claim tab again, and sends that page `claimGames` once it has
   loaded and its script listens, as upstream does with a new tab. A claim window that was hidden is shown again.
4. **Not renewed** means: 60 s have passed, or either window is gone. The host closes the hidden window and passes the kept
   message on, as it would have at once before. The claim window stays hidden, and upstream closes its tab at once. Upstream
   then records "signed out", forgets the attempt and stops, and the tray asks the user to sign in.
5. Not at all before a claim run has once started with Epic signed in (`fgcd:epicWasSignedIn`) or claimed a game there: a new
   user who starts a claim before signing in would wait a minute for nothing. Until Dec 24 2026 only their first claim was
   spared that.
6. Once per run. A second `epicClaimSignedOut`, also after a renewal that seemed to work, is passed on at once.

Scheduled runs open no Epic page while the store is recorded as signed out, so a renewal that failed is not repeated every
few hours: the user is asked, once, as now.

## Details that matter

- **The reload.** A reply that was asked of the old page must not count for the new one, and `claimGames` must not go to the old
  page: its script takes the message and ignores it. A page that does not take it within `CALL_TIMEOUT` is closed. The claim
  counts as not told (`is_told`) until the new page took it, so such a game reads "not tried, its page did not load or answer".
- **The hidden window's page** may only set `local:epicLoggedIn`. Its messages are refused.
- **The tray** shows "Signed out, choose Sign in" and its "!" for that while nothing runs, and during a run only once the badge
  is "!", which upstream sets when a claim tells a problem. Before that the run may be about to renew the sign-in.
- **The log** gets `renewal_started` and `renewal_ended` with whether it worked, and between them a `page` line each time the
  window's page changes (since Dec 23 2026): its site, whether it shows a security check or a captcha and whether Epic says
  signed in. No address: a sign-in address carries tokens.
  They answer question 1 in todo.md over time.

## Left out

Other stores, a second try, a setting, any click or key press in the sign-in page, and anything against a bot check: a sign-in page
that shows one is simply not renewed.
