# Whether "Signed in" is true

Written Dec 30 2026. The window, the menu and the server's page show what a store last said, however long ago that was. Epic had ended a
sign-in hours before, Lootnap still said "Signed in", and the next free game would have been missed. 0.4.1 had each check ask where it did
not know, which left hours between two checks. Since 0.4.2 every store is asked when the user opens Lootnap, and again when they come back to it
after an hour. The
looks are in `src/claim/sign_ins.rs`, and when they come is in `src/claim/recheck.rs`.

## What it means now

- **Signed in:** the store said so when the user opened Lootnap or later. It stays for as long as they do not leave the window.
- **Checking…:** the store is being asked, because the user opened Lootnap or came back.
- **No answer lately:** it was to be asked then and gave no answer: no internet, Steam's rest (8), a page that did not load. Or an automatic run
  went without one while the window was open. The word's tooltip says when the store last said "signed in".
- **In the icon's menu,** which asks nobody: "(signed in)" for an hour after the store said so, if no later look went without an answer. Then the store has no
  word in brackets, which is usual while nobody has the window open. It can be clicked as before.
- **Switched off:** nobody asks that store, so on the server's page "Signed in, switched off" stays for the same hour.
- **Signed out:** the store said so. The menu has its "!", and the user gets a notification once.
- **Neither, with "Sign in":** nobody knows, for over a day or since ever. Lootnap still claims there, since only "signed out" stops upstream.

## When the stores are asked

A run of its own does it, `lootnap claim --sign-ins`, which the tray starts:

| | Which stores are asked |
|---|---|
| The window, or a page of the server's, is opened | Those whose last "signed in" is 2 minutes old or more, once |
| The user comes back to one that is open | Those whose last "signed in" is over an hour old at that moment |
| A store was just switched on, or its sign-in window closed without a word | That store, at once, if it is not known to be signed in |
| A scheduled run failed, or died with no check to come soon | Those it would have looked at, once |
| Never otherwise | An open window asks nobody by itself, however long it is open |

- **The owner's decisions of Dec 30 2026.** While nobody looks, the stores are asked each time Lootnap claims by itself, on the schedule the user has
  set: every 6 hours unless they chose otherwise. That run looks at every store without a proof of the last 30 minutes. With an hour chosen, a run starts
  every hour only for upstream to say "not yet", and that one asks no store. With Claim automatically off nobody asks. And there is no timer.
- **A scheduled run that fails** tries again an hour later at the soonest, so the tray has the stores asked at once (`sign_ins::want_unasked`). One that is killed or
  crashes comes again within 15 minutes and looks then, unless checks come only at Lootnap's start. A look that fails asks for no other.
- **What is due stays due until it was tried once:** offline, while another run goes on, or after a click that ended the run. A try without an answer is not repeated.
  Coming back again asks again, but not within 2 minutes of the last try.
- The run asks only the stores the tray names (`lootnap claim --sign-ins epic gog`). A proof from upstream or a store's page counts.
- It claims nothing, opens no page that upstream asks for, and leaves the alarms, the last run and the first run alone. It starts with upstream's
  `recheckLogins`, then come the looks below. No window, no text about a check, no greyed button.
- None starts without the internet, within a minute after waking, before the first real run, or while anything else has the stores' webview. A
  check that is due goes first.
- **Whatever the user clicks ends it at once.** The tray holds the other end of its standard input and lets go; what has not ended after 2 s is
  killed. The same happens when Lootnap quits or dies. A store that has not answered stays as it was and is due again. So is Epic if its renewal
  was cut short, or was over for less than 5 s: the cookies may not be written yet.

**Opened** is a new window, or a page that was newly loaded. **Coming back** is told apart from it (`Openings` in `src/window.rs`, `page/window-visits.ts`):

- Lootnap's own window has the focus again, on every system, or is shown from the menu. On macOS also when its page can be seen again after it was covered,
  minimized or on another desktop.
- A page of the server's, in a browser or in a connected computer's window, says so itself when it can be seen again or its window has the
  focus. A connected computer also passes on the system's focus, as for Lootnap's own window. Without a network right after a sleep, it says so once it is connected.
- The computer wakes with the window or page in front all along: no system calls that focus or visible, so both compare the clocks for it.
- A page that only connects anew, after a lost connection or an update of the server's process, is neither.
- The window of a store on a connected computer is no opening either. The server asks the stores, never the connected computer.

**What the window shows** is per store: "Checking…" from the first paint, until that store has answered or its look is over. Then "Signed in" or "No answer
lately". That is only what is shown (`is_without_answer`, `is_confirmed`): upstream and the claim runs go by what is recorded, as below. The menu says "(checking…)".
While a claim run goes on, a store that is due stays "Checking…", since its turn comes in that run or right after it.

## What a run learns by itself

| Store | By itself | A look is needed |
|---|---|---|
| Epic Games | Only from a claim's page. | When there was nothing to claim. |
| Steam | "Signed in" from its list. Upstream drops "signed out". | When the list did not say "signed in". |
| GOG | "Signed in" from its giveaway. "Signed out" from a page, once a day at most. | When it was neither. |
| IndieGala | As Steam. | As Steam. |
| Prime Gaming | Both, when it is checked. | When it was not checked, or its lookup did not work. |
| Fab | Only while it claims, or while it is recorded as signed out. | When there was nothing to claim. |

## The look

1. **Proof** is each "signed in" or "signed out" that upstream's background or a store's page writes, in a run or in a sign-in window,
   also when it changes nothing. `lootnap:signInsSeen` has the time of the last "signed in" of each store. "Signed out" takes it out.
2. **When:** once upstream is done and before the run's summary. Not in a run for one game, nor in one that failed.
3. **Which stores:** switched on, not recorded as signed out (but for Epic, see 6), not heard from in this run, and the last proof is missing or 30 minutes
   old. A run that only asks has them named by the tray. A store that nobody ever signed in to is left alone, unless it was just switched on.
4. **How:** the store's front page opens in a hidden window, one after the other and never beside another store's page. Upstream's script
   there says whether the user is signed in. At Epic, Lootnap also reads the header itself each second, since that script gives up after
   5 s. The window may write nothing but that one value, and its messages are refused. It closes at the first answer, or after 30 s.
   While an Epic game waits for the user, Epic's look opens that game's page instead, each game's once a day: upstream's own reading of it
   (`page/epic-owned.ts`) says whether the user has the game by now, claimed by hand or on another device, and the game then stops waiting.
   Nothing is clicked. If that page does not say whether the user is signed in, the front page is asked as well.
5. **Fab** has no such script. Lootnap has upstream's background ask Fab (`recheckFabSignIn`, called by `askFab` in
   `page/background.ts`). Upstream records a 200 as "signed in" and ignores a 401, since a bare page asked. So at a 401 Lootnap opens Fab's
   own page in a hidden window, which may write nothing, gives it 5 s, and asks again while it is open. Only a second 401 is "signed out".
   The 5 s start once the page is there and shows neither Cloudflare's check nor a captcha, which Lootnap looks at each second. One that
   comes later, or another page, starts them anew, and Fab is then asked anew too. A page that has not finished after 15 s counts as
   loaded, since a video can keep a hidden one from ever finishing. The 30 s count anew from the page's opening. Fab comes last, since
   upstream asks again for a while when there is no answer.

   **Prime Gaming** needs no page either: `askPrime` has upstream look at the account as its check does (`loadPrimeLookup`), and records
   whether it has Prime too. "Signed out" from luna.amazon.com proves nothing where Amazon sends the user to a site of their own country that
   Lootnap may not ask, which is upstream's rule. Upstream takes an answer without any offer for the account as a failure, so that is no answer.
6. **Signed out at Epic:** Lootnap first tries to renew the sign-in ([renew-epic-sign-in.md](renew-epic-sign-in.md)), once per run.
   Only if that fails is it recorded. One that failed through Google is tried again by the next three runs that claim, although Epic is
   recorded as signed out: in the page of a game that waits, which is then claimed, and else by a look. The user hears of the sign-out once.
7. **No answer** proves nothing: a page that does not load, crashes or is closed. What is recorded stays for 24 hours after the last
   proof. Then it is "not known", and the next run looks again. For that, a store without a time gets the time 0. "Signed out" stays.
8. **Steam's rest:** when Steam has refused upstream's request (`local:steamRefusedAt`), upstream leaves it alone for 23 hours, since asking
   on may prolong a block. No look opens Steam's page then either. That counts as no answer, without a line in the log.
9. **The log** gets `sign_in_checked` with the store and `signed_in`: true, false, or null for no answer. At Epic it is what the page
   said, before a renewal.
10. **After the looks** upstream goes on until it has nothing left to do: it hears what they found, and counts Epic's sign-outs for its
    hint that Epic keeps signing the user out. There are no second looks. Upstream counts only from "signed in" to "signed out". Where
    the sign-in had become "not known" in between, Lootnap tells it "signed in" as the old value, if the store still has a time in
    `lootnap:signInsSeen`. Upstream's own change from "signed out" to "not known" leaves none, so nothing counts twice.

The run's summary names a store that a look found signed out and that was not known to be: "nothing to claim; sign in to Epic Games". While games are only listed, no
store needs a sign-in, so there it is not said, as before.

## Where no run looks

A run may be weeks away, fail, or leave out a store that is switched off. So the tray goes by the time alone: "signed in" without a proof
for 25 hours becomes "not known", an hour more than in a run, so that a daily one comes first. Not while something runs, and not on a
computer that is connected to a server.

Nor while one is about to come. A computer that slept over a weekend would otherwise say "Sign in" at every store until that run has looked. It
starts a minute after waking, or after at most an hour awake without a network. This holds once only: if a run has started since the proof was
too old and is over, however it ended, the sign-in is no longer believed, even though the next run is due already.

A sign-in without a time is from before 0.4.1, and one with a time ahead of now had its clock set back. The tray gives both a time 30
minutes ago. So the next run looks, and without one they expire like the others.

## Limits

- A window the user never leaves shows the answer of its opening until the next automatic run. A sign-in that ends meanwhile, or while nobody looks,
  is noticed by that run, up to 6 hours later, or a day with "Every day", unless the user comes back first.
- A run gets longer by up to 30 s for each look without an answer, twice that for Fab, and by a renewal. Quitting Lootnap does not
  wait for it: a run that claims finishes by itself, and one that only asks ends.
- Looks have met the real stores in 0.4.1 only. Prime Gaming's has not met the real Amazon.
