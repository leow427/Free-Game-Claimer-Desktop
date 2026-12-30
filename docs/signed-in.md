# Whether "Signed in" is true

Written Dec 30 2026. The window, the menu and the server's page show what a store last said, however long ago that was. A check that
found nothing to claim did not ask again: Epic had ended a sign-in hours before, Lootnap still said "Signed in", and the next free
game would have been missed. Now each run finds out where it does not know, in `src/claim/sign_ins.rs`.

## What it means now

- **Signed in:** the store said so within the last hours, or within a day if it could not be asked since.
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
5. **Fab** has no such script. Lootnap has upstream's background ask Fab once (`recheckFabSignIn`, called by `askFab` in
   `page/background.ts`). Upstream records a 200 as "signed in". It ignores a 401, which Lootnap reads as "signed out". Fab comes last,
   since upstream asks again for a while when there is no answer.
6. **Signed out at Epic:** Lootnap first tries to renew the sign-in ([renew-epic-sign-in.md](renew-epic-sign-in.md)), once per run.
   Only if that fails is it recorded.
7. **No answer** proves nothing: a page that does not load, crashes or is closed. What is recorded stays for 24 hours after the last
   proof. Then it is "not known", and the next run looks again. For that, a store without a time gets the time 0.
8. **Steam's rest:** when Steam has refused upstream's request (`local:steamRefusedAt`), upstream leaves it alone for 23 hours, since asking
   on may prolong a block. No look opens Steam's page then either. That counts as no answer, without a line in the log.
9. **The log** gets `sign_in_checked` with the store and `signed_in`: true, false, or null for no answer. At Epic it is what the page
   said, before a renewal.

The run's summary names a store that a look found signed out: "nothing to claim; sign in to Epic Games". While games are only listed, no
store needs a sign-in, so there it is not said, as before.

## Where no run looks

No run comes by itself while "Claim automatically" is off, and none looks at a store that is switched off. There the tray does it: "signed
in" without a proof for 24 hours becomes "not known". The menu lists such a store under "Sign in" too. Not while something runs, and not
on a computer that is connected to a server. Once a run comes again and the store is on, it looks.

## Limits

- Between two checks "Signed in" can be wrong for some hours.
- With the check once an hour, a store is asked every 5 hours, not each time.
- The first check after the update looks at each store once, since there are no times yet.
- A run gets longer by up to 30 s for each look without an answer, and by a renewal. Quitting Lootnap does not wait for it: as before,
  the run finishes by itself.
- No look has met the real stores yet.
