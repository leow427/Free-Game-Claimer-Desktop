# Whether "Signed in" is true

Written Dec 30 2026. The window, the menu and the server's page show what a store last said, however long ago that was. A check that
found nothing to claim did not ask again: Epic had ended a sign-in hours before, Lootnap still said "Signed in", and the next free
game would have been missed. Now each run finds out where it does not know, in `src/claim/sign_ins.rs`.

## What it means now

- **Signed in:** the store said so within the last hours, or within about a day if it could not be asked since.
- **Signed out:** the store said so. The menu has its "!", and the user gets a notification once.
- **Neither, with "Sign in":** nobody knows. Lootnap still claims there, since only "signed out" stops upstream.

## What a run learns by itself

| Store | By itself | A look is needed |
|---|---|---|
| Epic Games | Only from a claim's page. | When there was nothing to claim. |
| Steam | "Signed in" from its list. Upstream drops "signed out". | When the list did not say "signed in". |
| GOG | "Signed in" from its giveaway. "Signed out" from a page, once a day at most. | When it was neither. |
| IndieGala | As Steam. | As Steam. |
| Prime Gaming | Both. | Never. If its lookup did not work, that counts as no answer. |
| Fab | Only while it claims, or while it is recorded as signed out. | When there was nothing to claim. |

## The look

1. **Proof** is each "signed in" or "signed out" that upstream's background or a store's page writes, in a run or in a sign-in window,
   also when it changes nothing. `lootnap:signInsSeen` has the time of the last "signed in" of each store. "Signed out" takes it out.
2. **When:** once upstream is done and before the run's summary. Not in a run for one game, nor in one that failed.
3. **Which stores:** switched on, not recorded as signed out, not heard from in this run, and the last proof is missing or 5 hours old. A
   store that nobody ever signed in to is left alone.
4. **How:** the store's front page opens in a hidden window, one after the other and never beside another store's page. Upstream's script
   there says whether the user is signed in. At Epic, Lootnap also reads the header itself each second, since that script gives up after
   5 s. The window may write nothing but that one value, and its messages are refused. It closes at the first answer, or after 30 s.
5. **Fab** has no such script. Lootnap has upstream's background ask Fab (`recheckFabSignIn`, called by `askFab` in
   `page/background.ts`). Upstream records a 200 as "signed in" and ignores a 401, since a bare page asked. So at a 401 Lootnap opens Fab's
   own page in a hidden window, which may write nothing, gives it 5 s, and asks again while it is open. Only a second 401 is "signed out".
   The 5 s start once the page is there and shows neither Cloudflare's check nor a captcha, which Lootnap looks at each second. One that
   comes later, or another page, starts them anew, and Fab is then asked anew too. A page that has not finished after 15 s counts as
   loaded, since a video can keep a hidden one from ever finishing. The 30 s count anew from the page's opening. Fab comes last, since
   upstream asks again for a while when there is no answer.
6. **Signed out at Epic:** Lootnap first tries to renew the sign-in ([renew-epic-sign-in.md](renew-epic-sign-in.md)), once per run.
   Only if that fails is it recorded.
7. **No answer** proves nothing: a page that does not load, crashes or is closed. What is recorded stays for 24 hours after the last
   proof. Then it is "not known", and the next run looks again. For that, a store without a time gets the time 0.
8. **Steam's rest:** when Steam has refused upstream's request (`local:steamRefusedAt`), upstream leaves it alone for 23 hours, since asking
   on may prolong a block. No look opens Steam's page then either. That counts as no answer, without a line in the log.
9. **The log** gets `sign_in_checked` with the store and `signed_in`: true, false, or null for no answer. At Epic it is what the page
   said, before a renewal.
10. **After the looks** upstream goes on until it has nothing left to do: it hears what they found, and counts Epic's sign-outs for its
    hint that Epic keeps signing the user out. There are no second looks. Upstream counts only from "signed in" to "signed out". Where
    the sign-in had become "not known" in between, Lootnap tells it "signed in" as the old value, if the store still has a time in
    `lootnap:signInsSeen`. Upstream's own change from "signed out" to "not known" leaves none, so nothing counts twice.

The run's summary names a store that a look found signed out: "nothing to claim; sign in to Epic Games". While games are only listed, no
store needs a sign-in, so there it is not said, as before.

## Where no run looks

A run may be weeks away, fail, or leave out a store that is switched off. So the tray goes by the time alone: "signed in" without a proof
for 25 hours becomes "not known", an hour more than in a run, so that a daily one comes first. Not while something runs, and not on a
computer that is connected to a server.

Nor while a run is due and Auto-claim is on. A computer that slept over a weekend would otherwise say "Sign in" at every store until
that run has looked. It starts a minute after waking, or after at most an hour awake without a network. This believes nothing for good:
for 15 minutes after a run's start none is due (`is_run_due`), and one that failed is due again only an hour later (`after_failed_run`).
Between the two, what is too old expires. With Auto-claim off, or once the check at Lootnap's start is done, no run is due.

A sign-in without a time is from before the update, and one with a time ahead of now had its clock set back. The tray gives both a time 5
hours ago. So the next run looks, and without one they expire like the others.

## Limits

- Between two checks "Signed in" can be wrong for some hours.
- With the check once an hour, a store is asked every 5 hours, not each time.
- The first check after the update looks at each store once, since there are no times yet.
- A run gets longer by up to 30 s for each look without an answer, twice that for Fab, and by a renewal. Quitting Lootnap does not
  wait for it: as before, the run finishes by itself.
- No look has met the real stores yet.
