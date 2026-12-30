# The implicit state machines: audit of Dec 26 2026

An implicit state machine is a lifecycle where what may happen next depends on what happened before, and no single type names all
of its states and moves. The state is spread over flags, `Option`s, times, files and which `await` is pending. This file lists the
ones in Lootnap and in the extension it hosts, and where they reach a state nobody meant.

The code is `main` at 8e5cd21 (0.1.0) with `upstream/` at 00fe1b4, before anything was fixed, and every line number is of that
version. `UP/` stands for `upstream/wxt-dev-wxt/entrypoints/`. [What became of the findings](#what-became-of-them) says what is
different since.

There are 81: 45 are Lootnap's, three of them for development and releases only, and 36 are upstream's. They hold 127 findings, 10 of
which are suspicions. Most are rare or small; the table below has the ones that are worth a fix.

## How far to trust it

- Ten agents each took one part of the code. The findings were then checked a second time against the cited lines, by somebody who
  had not found them: what did not hold was corrected or thrown out, and what several had found was merged.
- **Everything here was read, nothing was run.** "Proven" means that each step is in the code. It does not mean that it was seen
  happening, or that it happens often. Many need two events within a second.
- A number with a `?` is a suspicion: the entry says what is missing.
- Not looked at: the fake store, the workflows, and what the stores' live pages, the installers and the systems really do.

## What became of them

Worked through on Dec 26 2026. Each finding has one of these words behind its number:

- *Fixed* (69). Lootnap's own, and the code no longer does what the entry says. F1.6 is the one suspicion among them.
- *Guarded* (8). The flaw is in upstream's code and still there; Lootnap now keeps the harm away from outside.
- *Left* (16), for the reasons below.
- *Upstream's* (34). Only its developer can change them. None has been reported yet: that needs the owner's word.

The fixes have tests where a test can run without a window. **They were not tried in a running app with a real store.** The macOS
menu (F1.6), the first question for notifications (F23.1) and closing a sign-in window early (F28.1) are what to look at by hand.

| Left | Why |
|---|---|
| F2.1, F2.2 | No harm found. The comment that was wrong is corrected |
| F3.1?, F4.1?, F41.2?, F41.3? | Never seen, and nothing here shows that they happen |
| F6.1 | No store is known to do it. A `shortcut:` in `page/handle.ts` says when to act |
| F19.3? | The webview library reports a crashed page on macOS only |
| F24.2 | A few words on a card that is shown once |
| F24.3? | Not tried on a computer |
| F28.2 | The user sees the window and can close it |
| F30.4 | Only a store's page can tell |
| F30.5 | Development builds only |
| F30.6 | The window has no cookies of the store's to ask with, and a check would claim at every store |
| F32.1? | A second report does no harm |
| F39.3 | Harmless until the format of `storage.json` changes. Whoever changes it has to end the old tray first |

## Since then (0.4.2, Dec 30 2026)

- **F1.3 is fixed:** the tray clears what a run that was cut off left behind (`src/claim/course.rs`), and says that it was cut off.
- **F11.1 is whole:** while a game waits, the look at Epic's sign-in opens its page and sees whether the user has it by now
  ([signed-in.md](signed-in.md)).
- **An age or PIN gate asks the user the first time,** without the three quiet tries (F11).
- **F27 keeps two things:** the last check, and the last one that claimed.
- **A code that waits is redeemed in Lootnap's own window** by "Try again" (`lootnap redeem`), where upstream's page tries it. What it found is noted in
  `lootnap:redeemed`, and upstream's background hears of it in the next run.

## With the extension's 4.4.0 (Dec 28 2026)

Its 42 findings were read again in `upstream/` at 0fd6574. Nothing was run for this either, and the entries below keep the text and the
line numbers of the old version.

| | |
|---|---|
| **Gone** (7) | U1.2, U1.4, U5.3, U7.1, U8.1, U8.2, U18.1 |
| **Smaller** | U3.1: only Steam and IndieGala still note every game before the first tab opens. U27.2: the next scheduled run says that a Prime Gaming try had no result. U14.2 and U19.1: a page that leaves the checkout now says so (`epicClaimPageLeft`) and its tab is closed, which Lootnap's guard counts on |
| **As they were** | The other 31 |

Lootnap's guards for U23.1, U27.1 and U30.1 to U30.3 still hold. The one for U14.1 has a gap, the new wait for a turn before "Get": a
page that is replaced in it is not told again.

New in 4.4.0:

- **A sign-out that "Get" finds is heard by nobody.** Epic's page leads to its sign-in page, and the report comes from a page that is gone.
- **Several games behind an age or PIN gate** each keep a window of their own in a run the user started, since no claim waits for those
  tabs any more.
- **A scheduled run opens no Prime Gaming offer whose account is not linked.** It reads that from Amazon's list and warns. *Guarded:*
  Lootnap takes the offer's page from the warning, so the menu still leads there.
- **"Signed out" is cleared before the tab that would prove it exists.** If the tab cannot be opened, the store counts as unknown.
- **A run that is cut off forgets a try that had just ended,** since its result is noted at the end of the store's list.

## With the extension's 4.4.1 (Dec 30 2026)

- **U27.1 is gone:** the code is on the list before Amazon's page leaves, so Lootnap's guard for it is gone too.
- **F9.1 has another shape:** an entry on the list may now be a code on its way. It is the end of a claim only when the page that redeems it, or Amazon's page
  once more, says so a second time.
- **New: a code that is being redeemed counts as one that waits,** for the seconds until its store took it. The menu shows it for that long; the notification waits for the
  end of the run.

## What to look at first

Ordered by what it cost the user. All are fixed or guarded, but for U24.1 in number 2.

| | What goes wrong | Where |
|---|---|---|
| **Something is lost for good** | | |
| 1 | A Prime Gaming code that was revealed is only in the page's address until the store's redeem page has tried it. If that page does not load, nothing in Lootnap knows that there was a code, and Amazon counts the offer as claimed | [U27.1](#u27) |
| 2 | A Steam key won on IndieGala's wheel is marked as handled before it is read. A crash, or a prize that shows after more than 8 s, and no later run opens it | [U23.1](#u23), [U24.1](#u24) |
| 3 | Removing a code in the main window can erase one that a claim run saves at that moment | [F31.1](#f31) |
| 4 | Microsoft codes: hidden when the user is not signed in there, and Lootnap has no sign-in for Microsoft. Off by default | [U30.1](#u30) |
| 5 | Windows: an update that is cut off while it copies leaves no whole `lootnap.exe`, and nothing puts the old one back | [F41.1](#f41) |
| **It stops claiming, and says little** | | |
| 6 | A sign-in window closed within a second of signing in leaves "signed out" behind. For Epic, scheduled runs then skip the store until the user acts | [F28.1](#f28) |
| 7 | A background page that hangs, or crashes on Windows or Linux, holds the run and every sign-in for up to 2 hours | [F1.1](#f1) |
| 8 | A scheduled run that fails after its start uses up its alarm: the next try is a whole interval away, 6 hours by default | [F1.2](#f1) |
| 9 | Nobody checks that a new version comes up. On macOS it is not even asked for its version before the old one is gone | [F39.2](#f39), [F40.1](#f40) |
| 10 | A captcha solved in the last seconds before Epic's 2-minute deadline loses the claim, and the game does not count as needing the user | [U19.1](#u19) |
| 11 | An Epic page that reloads just after it was told to claim ends without a word, and the game waits a day | [U14.1](#u14) |
| **It says something wrong** | | |
| 12 | A game the user claims by hand after three quiet tries still "needs you" every day, and ends as "Lootnap didn't claim these" | [F11.1](#f11) |
| 13 | A Prime Gaming code that waits for the user is reported as "its page ended without a report" | [F9.1](#f9) |
| 14 | Quit and reopen during a run: the new tray does not know of the run, and refuses a sign-in instead of queuing it | [F18.2](#f18) |
| 15 | A click can be dropped without an answer when a scheduled run starts in the same second | [F20.1](#f20) |

**The same few shapes come back.** They are worth more than the single cases:

- **The note comes after the step that needs it, or before the step it vouches for.** U27.1 saves the code too late. U23.1, F16.1,
  F17.1, U3.1 and U13.1 write "done" too early.
- **An end that nobody hears.** Exit codes reach only the parent process (F18.2, F39.1). Several of upstream's scripts close their
  tab without a report, and Lootnap can only say "its page ended without a report" (F9.1, U14.1, U22.1, U25.1, U27.2).
- **Read, change, write in two steps** on a list that two processes or two tabs share (F31.1, U8.1, U27.3, U30.3, U31.1).
- **"Not started by me" taken for "nothing runs".** The tray knows only its own child. After Quit and reopen it is wrong about a
  run, a sign-in or an update that goes on (F17.1, F18.2, F22.2, F39.1). Asking at its start whether `webview.lock` is held would
  settle most.
- **A flag that can be set and never cleared** (F10.1, F34.1, F22.1, F1.3).

**Where a type would pay.** Four places in Lootnap, in this order: the end of one game's claim together with what becomes of its note
and its `pending.json` entry, read together with upstream's own record and the store's switch (F9 to F12); the tray's process slot
(F18); the run's phase with the reason for its end (F1); "signed in, out or unknown" with its moves in one module (F28, F30). Most
others need one line moved, not a type.

## Lootnap's own machines

### The claim run (`lootnap claim`)

#### F1
**The run, from start to exit.** Implicit: `webview.lock`, `is_started`, `product`, `tabs`, `failure`, `fired`
(`src/claim.rs:177-204`).

refused (exit 3) · opening → working ⇄ idle → finishing → ended (0, or 1 with a `failure`) · ended without `finish` (panic,
watchdog, kill)

- **F1.1** *Fixed.* The crash event is wired for macOS only (`src/claim.rs:104-111`, a known `shortcut:`), and nothing notices a
  page that hangs. If the background page dies while it is busy, it never says "idle", `is_over` stays false
  (`src/claim.rs:288-291`) and only the 2-hour limit ends the run (`src/claim.rs:457-459`). Until then no run starts and
  sign-ins wait.
- **F1.2** *Fixed.* `finish` moves the alarms on without looking at `failure` (`src/claim.rs:316-321`, `src/schedule.rs:85-98`).
  So a run that failed counts as the check that was due.
- **F1.3** *Fixed in 0.4.2.* A run that is cut off leaves `isClaiming`, `claimProgress` and the badge "…" behind
  (`UP/background.ts:510-528`); the next run repairs them (`UP/background.ts:320-331`). Until then the "…" hides a store's
  problem in the menu (`src/tray/menu.rs:95-103`), and as the next run starts, the window shows the old count, "Claiming 3 of 5"
  (`src/window.rs:361`).
- **F1.4** *Fixed.* `lootnap claim <address>`, which is also the menu's "Claim X", claims nothing while Epic is switched off, and
  ends with 0 and no reason (`UP/background.ts:1505`, `UP/background.ts:1541-1545`, `src/claim.rs:301-309`).
- **F1.5** *Fixed.* A dry run can show the real "new games" notice (`src/claim/calls.rs:65-68`).
- **F1.6?** *Fixed.* macOS: Cmd+Q in a claim window that is shown may end the run at once, with 0 and without `finish`. The tray
  would then tell the result of the run before. Tauri does add its default menu here, and its Quit does not pass
  `ExitRequested`. Not known: whether the shortcut works in an app without a Dock icon (`src/claim.rs:115`).

#### F2
**The idle handshake with the background page.** Implicit, in two processes' memory: `is_started`, `sent`, `idle_since`
(`src/claim/background.rs:6-35`) and `received`, `busyAt`, `isIdleReported` (`page/background.ts:14-56`).

not there → starting → busy → quiet (under 6 s) → idle, agreed · a report that crossed a message is ignored

- **F2.1** *Left.* The page never says "busy again". During a game picked in the window it reports idle in the middle of the
  claim, and only the open tab keeps the run going (`UP/background.ts:1069-1074`). No harm found.
- **F2.2** *Left.* Work the page does outside a run can be cut off, and a store request that upstream gave up keeps the page
  busy for up to 65 s (`page/host.ts:37-38`).

#### F3
**A tab and the page in it.** Half-explicit: `Presence` (`src/claim/page.rs:11-17`) names awaited, here and left; loaded,
listening and "counts as loaded after 45 s" are beside it.

awaited → here (loading, listening, loaded in any order) → left → awaited · closed

- **F3.1?** *Left.* Windows: if WebView2 leaves out the start of the page after `leave`, the tab is never asked again and is
  closed after 65 s. A known `shortcut:` (`src/claim/page.rs:38-39`), never seen.

#### F4
**The exchange with one store page.** Implicit: `queue`, `asked_at`, `sent`, `acks`, `seen` (`src/claim/mailbox.rs:17-29`),
`taken` (`page/handle.ts:43`).

due → asked → resting (250 ms) → due · asked, not ready

- **F4.1?** *Left.* A page whose reply is over 1 MiB goes mute: nothing is acknowledged, so its next reply is as large
  (`src/pages.rs:50-52`). No page is known that sends so much.

#### F5
**A call of the background's that a page answers.** Implicit: an entry in `open_calls` (`src/claim/calls.rs:20-26`), and whether
the mailbox still holds it.

queued → taken → settled · expired after 65 s

- **F5.1** *Fixed.* The two limits do not start together: Rust's 65 s count from the call (`src/claim/calls.rs:229`), the page's
  60 s from when it takes it (`page/handle.ts:112`). A request that waited for its page can so be given up first, and the page
  it shares with other requests is closed.
- **F5.2** *Fixed.* The result of a function that gives a promise is lost when its page leaves: only "message" and "storageSet"
  go on to the next page (`page/handle.ts:79`).

#### F6
**An entry a store page sends.** Implicit: `outbox` and `waiting` in the page, `sessionStorage` between two pages, `seen` and
`open_messages` in Rust, `kept` in a renewal.

sent → seen → with the background → answered → settled · set aside as the page leaves → sent by the next page

- **F6.1** *Left.* What a page says last is lost when the tab goes on to another host of the same store, since `sessionStorage`
  belongs to one origin (`page/handle.ts:75-94`).

#### F7
**The page that makes a store's requests, and whether the store was reached.** Implicit: `fetches_for` (`src/claim/tabs.rs:35`),
`asked_hosts` (`src/claim.rs:189`).

none → loading → ready · stuck after 10 s · elsewhere. The store: not asked → asked → reached. No hazard found.

#### F8
**A content script's registration.** Implicit: `registered` (`src/claim.rs:195`), the list given to a window as it opens,
`listeners` in the page.

not registered → registered → given to a tab → running → listening. No hazard found.

### One game, from "listed" to "in the library"

#### F9
**One game's claim.** Implicit, ten fields read in a fixed order (`src/claim/game.rs:22-42`, `src/claim/game.rs:186-204`).

opened → told → attempt running → (a check, F10) → has the game · problem reported · link needed · crashed → ended

- **F9.1** *Fixed.* There is no state for "claimed at Amazon, its code waits for the user". The message `pendingRedemption`
  reaches Rust and has no arm (`src/claim/game.rs:124-155`). The tab stays open for 5 more minutes, which holds up everything
  else, and the result is "its page ended without a report". The menu does list the code.

#### F10
**A check in a claim's way: captcha, security check, gate.** Implicit: `needs_user`, `captcha`, `captcha_passed`, `is_shown` and
which kind of run it is.

none → up, waited out quietly | up, shown to the user → passed · ended unsolved

- **F10.1** *Fixed.* "The check is gone and the claim goes on" is no state. `epicCheckoutStarted` does not clear `needs_user`
  (`src/claim/game.rs:126-130`), and a captcha that went away is not reported. If the page then crashes or its window is closed,
  the game counts as needing the user and one of its three quiet tries is used up. The window also stays on top of the others
  until its tab closes.

#### F11
**A game that waits for the user.** Half-explicit: `QuietTry` (`src/flow.rs:65-71`) names what a run does, not where the game
stands. Saved in `pending.json`.

unknown → waiting (resting ⇄ due, three quiet tries; none at an age or PIN gate) → spent → missed, kept 14 days · settled · held, while Epic's last checkout
is under 3 hours old

- **F11.1** *Fixed.* Only a claim run settles a game (`src/claim/store_pages.rs:246-251`, `src/claim/store_pages.rs:299-308`).
  After three quiet tries no scheduled run opens it any more. If the user claims it in "Open store" or on another device, the
  notice comes back daily and ends as a miss.
- **F11.2** *Fixed.* A retry that ends in another way, such as "Epic sells it", changes nothing: `end_claim` knows "has the
  game" and "needs the user" only (`src/claim/store_pages.rs:299-308`).
- **F11.3** *Fixed.* The 3-hour retry of a giveaway about to end can be lost. Upstream counts from before the tab opens, Lootnap
  from the claim's end, which can be 12 minutes later (`src/flow.rs:116-124`).
- **F11.4** *Fixed.* A checkout by hand does not count for the 3 hours between checkouts: `lootnap:lastEpicCheckout` has one
  writer, the claim run (`src/claim/store_pages.rs:233-235`). `lootnap log` does count it.
- **F11.5** *Fixed.* A dry run logs a miss that it does not keep (`src/claim.rs:255-257`). Trivial.
- **F11.6** *Fixed.* Needs a kill at the wrong moment: upstream notes a game as claimed at once, Lootnap settles its entry only
  when the tab closes (`src/claim/store_pages.rs:299-308`). If the run dies in between, upstream never opens the game again, not
  even for "Claim X" (`UP/background.ts:1456-1457`, `UP/background.ts:1556-1559`), so the entry stays until it ends as a miss.
- **F11.7** *Fixed.* Switching Epic off does not end the wait. Neither the menu nor the notices look at the switch
  (`src/tray.rs:428-444`), and "Claim X" then does nothing (F1.4).

#### F12
**The note of a try, kept or taken back.** Implicit: a time per game in `epicClaimAttempts`, `steamClaimAttempts` and three more,
written by upstream before it opens the page and by Lootnap after.

none → resting (24 h, or 3 h for Epic near the end) → due

- **F12.1** *Fixed.* macOS: a page that crashes while a check is up gives the note back and at the same time tells F11 to rest
  for 20 hours. The game is tried later than if the note had stayed (`src/claim/game.rs:224-226`,
  `src/claim/store_pages.rs:302-305`).
- **F12.2** *Fixed.* Only Steam's and Epic's notes are given back for a page that was never reached. For GOG, IndieGala and
  Prime Gaming that costs the day (`src/claim/store_pages.rs:281-285`).

#### F13
**The renewal of Epic's sign-in inside a run.** Implicit: `is_renewal_tried`, `renewal`, `reload`, `lootnap:epicWasSignedIn`
(`src/claim/renewal.rs:17-33`).

ruled out | available → running (60 s) → reloading → over. No hazard proven; [the design](renew-epic-sign-in.md) names most moves.

Since Dec 30 2026 it also has a state that lasts from run to run, `lootnap:epicRenewalsFailed`: none → failed 1 to 3 times (each run that claims
tries again, and claims the game that waits) → 4 (left alone) → none, once Epic knows the user. The count goes up as a renewal starts, so that a
killed process leaves it. A run that ends in the middle of one uses no try up unless Google's button was pressed by then, but the next run tries again. Once Epic asks for a code, or
Google's popup has closed and Epic keeps the user at its sign-in page, it goes to 4 at once.

`lootnap:epicSignedInWithGoogle` lasts too: not known, `false`, `true`, `"code"` or `"stuck"`. A renewal moves it from `true` to `"code"` in the first of those two cases and to
`"stuck"` in the second, and only the sign-in window moves it on from there. The Google button is pressed at `true` alone.

#### F14
**The Epic account's link at Amazon.** Implicit: `needs_link`, then `lootnap:epicLinkPage` (`src/claim/link.rs:12-46`).

not known to be missing → asked for ⇄ dormant → being linked → linked

- **F14.1** *Fixed.* The key holds one offer. When that offer ends, or "Claim now" has emptied the list, the request goes away
  although the account is still not linked, and later comes back as news (`src/claim/link.rs:36-42`).
- **F14.2** *Fixed.* Upstream's script does not see the popup that Lootnap refuses, so the window said "Claim unfinished" and offered to report
  it. Its report now goes on in upstream's own words for a missing link (`Claim::with_missing_link`), and "Open" leads to the link.

### When things run

#### F15
**An alarm of upstream's, as Lootnap keeps it.** Implicit: `lootnap:alarms` against the clock (`src/schedule.rs:26-42`), and the run's
memory of what `fired`.

not set → waiting → due → fired → set anew or dropped. Its hazard is F1.2.

#### F16
**The first run and the version event.** Implicit: `lootnap:upstreamVersion`, `firstClaimAt`, `lastOpened`, `welcomePending`.

new → half an hour's wait → over · older version stored → told of the update → current

- **F16.1** *Fixed.* The version is stored before upstream has heard of it (`src/claim/calls.rs:134-137`,
  `page/background.ts:59-61`). A run that dies in between leaves no half-hour wait after an install, and upstream's update steps
  never run.

#### F17
**When the next quiet run starts.** Implicit: the alarms, `last_scheduled`, `woke_at`, `offline_since`, `is_check_asked`
(`src/tray.rs:229-254`).

not due → due → held (just woken, offline, another process, under 15 minutes since the last) → started

- **F17.1** *Fixed.* With "when Lootnap starts" the one check of this start is used up before it is known whether the process runs
  (`src/tray.rs:657-660`, `src/schedule.rs:105`). A start that fails, or finds the lock taken, is not repeated.
- **F17.2** *Fixed.* An `offline_since` from days ago is not cleared while "Claim automatically" is off, so the hour's wait for
  a network is skipped later (`src/tray.rs:416-421`).
- **F17.3** *Fixed.* macOS and Linux, a new user without a network: changing how often Lootnap checks, before the first run, sets
  an alarm. The first look-up then no longer counts as due and waits a whole interval (`src/window.rs:393-396`,
  `src/schedule.rs:104-105`).

### The tray

#### F18
**The one process slot: claim run, sign-in, store window, updater.** Half-explicit: `Running.what` is a text
(`src/tray.rs:225-264`). "Ended but not noticed" and "held by a process this tray did not start" have no name.

idle → running (with sign-ins or a check waiting) → ended, not noticed (up to 1 s) → idle

- **F18.1** *Fixed.* "Sign in" for the store whose window closed less than a second ago is answered "already open", and nothing
  opens (`src/tray.rs:619-629`).
- **F18.2** *Fixed.* Quit leaves a claim run going, on purpose. A tray started meanwhile has `child: None` and does not look at
  `webview.lock`: a sign-in then ends with 3 instead of waiting its turn, and a due check is started for nothing.
- **F18.3** *Fixed.* Exit code 1 stands for "failed, the reason is saved" and for "panicked, or stopped by the last limit",
  which saves nothing (`src/claim.rs:123-132`). For both the tray says 'See "Last run"' (`src/tray.rs:838`), which may be the
  run before.

#### F19
**The main window's process.** Implicit, in both processes: `window`, `told`, `wanted` in the tray (`src/tray.rs:231-271`),
`is_loaded`, `unsaid`, `claims` in the window (`src/window.rs:246-262`).

none → starting → open → asked to the front → closing → ended, not noticed

- **F19.1** *Fixed.* How a run that the user started ended is told nowhere if it ends while the window is in front but its page
  has not loaded (`src/window.rs:189-194`, `src/window.rs:348`).
- **F19.2** *Fixed.* An answer to a menu click goes into a closed pipe when the window was closed within the last second
  (`src/tray.rs:642-647`).
- **F19.3?** *Left.* Windows and Linux: nothing notices that the window's page died.

#### F20
**A click until it is answered.** Implicit: `isStarted` in the page, `claims` in the window, `State` from the tray.

free → asked → running → free · refused with a text

- **F20.1** *Fixed.* `start` returns without a word when something runs already (`src/tray.rs:733-736`). A "Claim now" that
  crosses the start of a scheduled run is dropped; the user sees "Claiming…", but that run stays hidden and leaves captchas for
  later.
- **F20.2** *Fixed.* The same for the second of two cards clicked in quick succession, although upstream promises that both are
  claimed (`UP/background.ts:1516`).

#### F21
**One running Lootnap, and "open the window".** Implicit: `tray.lock`, `open.request`, the start's arguments.

none running → running (with a request on disk) → ending, still with the lock

- **F21.1** *Fixed.* Windows and Linux: started again while the old one is just ending, the new one sees the lock and ends, and
  then the old one ends too. Nothing runs (`src/main.rs:74-79`). `open.request` stays and opens a window at the next quiet
  start.

#### F22
**What the user was told.** Implicit: `Told` (`src/flow.rs:157-172`), saved in `tray.json`. Three shapes: once a day, once while
it lasts, once ever.

nothing to say → due (held while away, or while a run goes on) → told

- **F22.1** *Fixed.* `told.missed` changes only when a notice is shown (`src/flow.rs:211`), so a second miss of the same game
  may not be told. Rare.
- **F22.2** *Fixed.* A tray that was started while an older run goes on asks the user to sign in to Epic, although that run may
  just be renewing the sign-in (`src/tray.rs:431-441`, `src/claim/store_pages.rs:157-162`).
- **F22.3** *Fixed.* Windows and Linux: a click on a notification that the run shows does nothing, since only the tray listens
  for clicks (`src/tray.rs:129`).

#### F23
**Whether Lootnap can show a notification.** Implicit: `are_notices_allowed`, `are_notices_denied`, `did_notice_fail`,
`notices_looked_at` (`src/tray.rs:243-248`).

not asked → allowed ⇄ denied · failing, rests

- **F23.1** *Fixed.* macOS, a new user: how the first thing they started ended is shown before macOS has been asked, so nobody
  sees it.
- **F23.2** *Fixed.* The window's page is always told "granted" (`page/window-browser.ts:58`): its switch for new games shows on
  although the user told macOS no.
- **F23.3** *Fixed.* A "new games" notice that the system refused counts as given, since `notify` never fails
  (`src/claim/calls.rs:65-68`). Upstream would try again.

#### F24
**Start at login.** Implicit, in four places: the system's entry, `is_login_settled`, the tray's copy, the window's switch.

not settled → on ⇄ off · refused · out of step

- **F24.1** *Fixed.* The tray reads the system once, at its start. A change made outside Lootnap is not seen until its next start,
  and the tray's word overrules the window's right first value (`src/tray.rs:285`, `src/window.rs:115`).
- **F24.2** *Left.* The first-steps card goes on describing the old position. Small.
- **F24.3?** *Left.* macOS and Windows can switch a login entry off without removing it. Lootnap looks only whether the entry is
  there (`src/autostart.rs:14-16`), so it would go on showing "on". Not tried.

#### F25
**The app was moved while it runs.** Implicit: `is_moved`, `is_moved_told` (`src/tray.rs:241-242`).

in its place → moved, untold → told

- **F25.1** *Fixed.* An update that waits for the window to close restarts Lootnap from the old path. If the app was moved
  meanwhile, no Lootnap is left and nobody is told. Rare.

#### F26
**The menu as drawn, against what is so.** Implicit: `shown` (`src/tray.rs:255`).

must be drawn → true → out of date (up to a second)

- **F26.1** *Fixed.* "Claim X" and the codes are places in a list, looked up when the click is handled (`src/tray.rs:598-605`).
  If the list changed in that second, another game is claimed. Rare.

#### F27
**The last run the menu shows.** Implicit: `lootnap:lastRun`. none → a check, with the last claim beside it. The next check takes its place and
keeps that claim. No hazard found.

### The store windows and the main window's page

#### F28
**A sign-in or store window.** Half-explicit: `Showing` (`src/signin.rs:37-44`) names the title, not whether the window counts
down or was closed.

opening → asks to sign in → signed in (closes after 5 s) · looking around · asks for the Epic link → linked · an hour is over

- **F28.1** *Fixed.* The record is read once a second, and nothing is read once the window is closed. Closed before that, the
  store stays "signed out" (`src/signin.rs:188-200`, `src/signin.rs:272`). Steam, GOG and IndieGala correct it in the next run.
  Epic does not: a scheduled run skips a store that is recorded as signed out (`UP/background.ts:1465-1468`). A window closed
  this early may really have lost its cookies, which are written up to 5 s late.
- **F28.2** *Left.* A page that does not load has no way out: the window stays for up to an hour, and no claim run starts
  (`src/signin.rs:271`).

#### F29
**A sign-in popup.** Implicit: a window's label, its title and the page's `window.closed`. empty → loaded → finished → gone. No
hazard proven. Its end is in the log, with the last site and who closed it (`src/signin/popups.rs`), since Dec 30 2026 also for a renewal's.
What it says of the way in goes by its label, since two can be open at once.

#### F30
**The "signed in" record of each store.** Half-explicit: upstream's `LoginState` is true, false or null
(`UP/utils/loginState.ts:5-7`). How old it is, who said it, and "no Prime" are left out. Written by store pages, the background,
the sign-in window and the tray.

unknown → signed in → signed out · forgotten when a sign-in window opens or another build's data is found

- **F30.1** *Fixed.* Signing in through "Open store" leaves the "!" and "The last run met a problem with a store"
  (`src/signin.rs:275-277`).
- **F30.2** *Fixed.* "Start over" removes `lootnap:sessionsOf`, so the next start of the tray forgets every sign-in made since
  (`src/sessions.rs:36-48`).
- **F30.3** *Fixed.* "No Prime membership" stays after signing in with an account that has it, until the next run. Display only
  (`src/signin.rs:177-184`).
- **F30.4** *Left.* "Signed in" can outlive the session. Known, in [todo.md](todo.md#worth-knowing).
- **F30.5** *Left.* macOS, development builds only: a run that outlives its tray writes its sign-ins into another build's
  record.
- **F30.6** *Left.* Prime Gaming switched on in the window stays "unknown" until the next run. In a browser upstream's
  background looks at once (`UP/background.ts:286-288`); Lootnap's stand-in does that only for the switch for new games
  (`page/window-storage.ts:29-33`).

#### F31
**The main window's copy of a stored value.** Implicit: the page's map, the window's `Storage`, the file
(`page/window-storage.ts:10-34`, `src/window.rs:354-387`).

same → shown, not saved yet → same · changed elsewhere, not told yet (250 ms) · refused

- **F31.1** *Fixed.* The window removes a code with a read and then a write of the whole list (`page/window-browser.ts:37-42`).
  A code that a claim run saves in between is gone. The other way round, a removed code can come back.
- **F31.2** *Fixed.* After such an overlap the page is told the older value as news and shows it until something changes
  (`src/window.rs:357-366`). The same for every setting that a run or the tray changes in the same quarter of a second.
- **F31.3** *Fixed.* A value that could not be saved looks saved, since the page shows it first
  (`page/window-storage.ts:26-28`).
- **F31.4** *Fixed.* In the very first run a schedule picked in that quarter of a second is overwritten by the default
  (`src/claim/calls.rs:131-133`).
- **F31.5** *Fixed.* "Notify about new games" switched on in the second after a run misses the first new games. Small.

#### F32
**The bug report's form.** Half-explicit: `Status` (`page/window-report.tsx:16-23`), beside whether it is open and whether a draft
is kept.

closed (empty | draft kept) → open → sending → sent · failed

- **F32.1?** *Left.* A report can go out twice when the inbox answers after the 20 s are over.

### Files

#### F33
**A process's copy of `storage.json`.** Implicit: `values`, `modified`, `unseen` (`src/storage.rs:24-32`).

in step → behind → in step · others' changes held back · ahead of the file

- **F33.1** *Fixed.* A save that fails leaves the new value in memory (`src/storage.rs:103-114`): the caller hears "not saved",
  but goes on reading the new value.

#### F34
**The health of `storage.json`.** Implicit: the file, and `failed_reads` and `is_unreadable_told` in the tray
(`src/tray.rs:237-239`).

good → missed once → unreadable or damaged → told → put aside

- **F34.1** *Fixed.* `is_unreadable_told` is never set back. A second damage in the life of one tray is told by the menu alone.

#### F35
**The attempt log as a file.** Implicit: its length, its last byte, its lock (`src/attempts.rs:118-215`).

whole → too long → being shortened → whole · torn tail

- **F35.1** *Fixed.* `append` does not check for a newline at the end, so a torn line takes the next good one with it
  (`src/attempts.rs:158-164`).

#### F36
**An attempt as `lootnap log` pieces it together.** Implicit: `checkout_started` and `attempt_ended`, matched by count. started →
ended · never ended

- **F36.1** *Fixed.* An end whose start was cut off by shortening hides a real unfinished checkout
  (`src/attempts/summary.rs:93-95`).

#### F37
**A checkout made by hand.** Half-explicit: `Tracker` (`src/attempts/tracker.rs:57-76`) draws it from one reading a second. For
the log only.

no checkout → in checkout (captcha up or not) → checkout gone, 15 s of grace → claimed · abandoned · unknown

- **F37.1** *Fixed.* While the confirmation stays on screen, one claim is counted again every second
  (`src/attempts/tracker.rs:87-100`, `src/attempts/tracker.rs:115-123`). The one real claim by hand was counted once, so Epic
  may take the frame away in time.
- **F37.2** *Fixed.* A second checkout within the 15 s is taken for the first (`src/attempts/tracker.rs:87`).
- **F37.3** *Fixed.* The page of a game the user owns, opened within the 15 s, counts as this claim
  (`src/attempts/tracker.rs:118`).
- **F37.4** *Fixed.* A claim is logged as "captcha not passed" when captcha and checkout go in the same reading
  (`src/attempts/tracker.rs:108-123`).

### Updates

#### F38
**One look for an update.** Half-explicit: `Failed` (`src/update.rs:109-113`) and the exit codes name ends, the stages have no
name.

waiting for the day → asking → downloading → putting it in place → none newer · no answer · busy · updated · could not be
installed

- **F38.1** *Fixed.* The 25-minute limit ends the process in the middle of "putting it in place"
  (`src/update.rs:77-81`): no line in the log, and on Windows no restore of the old program. The new program is asked for its
  version without a limit (`src/update.rs:71-74`).
- **F38.2** *Fixed.* The time of the look is saved before the start (`src/tray.rs:487-489`). A start that fails, or Quit during
  the look, costs a day instead of an hour.

#### F39
**The new version takes over from the running tray.** Implicit: `is_updated`, `is_restarting`, `--updated`, `tray.lock`
(`src/tray.rs:234-236`, `src/main.rs:71-79`).

same version → new one in place, known | not known → leaving → handed off → new one runs

- **F39.1** *Fixed.* Only the exit code of the tray's own child tells it. After Quit and reopen during an update (known, in
  [releasing.md](releasing.md)), or `lootnap update` by hand, the old tray goes on until its next start: from then on the look runs
  the new program, which finds nothing newer.
- **F39.2** *Fixed.* The old tray starts the new one as its last act (`src/tray.rs:209-214`). If that one ends at once, nobody
  sees it. `lootnap version` answers before anything is loaded (`src/main.rs:44-47`), so passing it proves little.
- **F39.3** *Left.* While the main window stays open the old tray waits, and starts runs of the new version
  (`src/tray.rs:475-478`). Harmless until the format of `storage.json` changes: the old tray could then not read it
  (`src/storage.rs:131-133`).

#### F40
**The app's place on macOS.** Implicit, on disk, done by the updater plugin. old app → new one unpacked beside it → swapped → old
one deleted

- **F40.1** *Fixed.* The new app is not asked anything before the old one is deleted (`src/update/macos.rs:17-22`).
  That the check is for Windows and Linux only is documented.

#### F41
**The program's place on Windows.** Implicit: which of `lootnap.exe` and `lootnap-old.exe` exist (`src/update/windows.rs:39-48`).

at rest → made way → copying → stand-in → installing → new, not asked yet → new

- **F41.1** *Fixed.* The program is renamed first and copied back after. Cut off in between, by a power cut or a
  shutdown, there is no whole `lootnap.exe`, and only a running Lootnap could put it right. Copying to `lootnap-old.exe` first would
  leave a whole one at every step, if Windows lets the running file be replaced that way.
- **F41.2?** *Left.* After "it does not start" the old program comes back, but Windows goes on listing the new version. From the
  installer's template, which was not checked a second time.
- **F41.3?** *Left.* A Lootnap that the user starts during the installation runs from the copy that the installer writes over
  (`src/update/windows.rs:42-43`). Not known: whether the installer ends it first.

#### F42
**The versions folder on Linux.** Implicit: folder names, `LOOTNAP_PACKAGED` (`src/update/linux.rs:20-51`).

package only → unpacking → newer one in place → handed over · the newest does not start. The order of the steps makes every crash
safe.

### Development and releases

#### F43
**Moving upstream's pin** (`npm run update-upstream`). at the pin → moved → bundled → checked → committed. No hazard found.

#### F44
**The freshness of `dist/`.** Implicit: the time of `dist/upstream.json` against every source's (`build.rs:38-44`). missing →
being written → fresh → older than a source

- **F44.1** *Fixed.* A source saved while the bundle is being made counts as bundled. `scripts/check.sh` notices, `npm run
  bundle && cargo build` does not.

#### F45
**The files of a release** (`target/release-files/`). installers → signed → Mac files → notarized → complete → published

- **F45.1** *Fixed.* The folder is never emptied (`scripts/installer-files.sh:28`). A second run for the same
  version that stops halfway leaves new installers beside the first run's signatures, and the command that publishes takes them
  by name.

## Upstream's machines, as they run in Lootnap

Nothing in `upstream/` is Lootnap's to change. Lootnap can guard against some of these from outside; the rest can be reported.

### The background

#### U1
**A check run.** Implicit: `isRunInProgress`, `isChecking`, and `isClaiming` and `claimProgress` in storage
(`UP/background.ts:221-252`).

idle → gate → starting → checking, store by store → finishing · left over

- **U1.1** *Upstream's.* The lock is taken before the `try` that lets it go (`UP/background.ts:502-514`). If one of the writes
  between them fails, as on a full disk, the lock stays, and in Lootnap the run lasts to its 2-hour limit.
- **U1.2** *Upstream's.* "Claim now" empties every list first (`UP/background.ts:1090`). A store whose look-up then fails shows
  no games until a later run.
- **U1.3** *Upstream's.* A failed extra source of Epic's counts Epic as not reached, although its games were claimed
  (`UP/background.ts:1411`, `UP/background.ts:665`). If no other store was reached, a hidden run repeats about every 15 minutes.
- **U1.4** *Upstream's.* In a browser only: a scheduled check can start during "Claim now". In Lootnap a run is a process of its
  own.

#### U2
**When a check is due.** Implicit: `lastOpened`, `firstClaimAt`, `active`, `retryAfterOffline`. off · first-claim wait → due → not
due → due · retry waiting

- **U2.1** *Upstream's.* After the clock is set back, upstream finds nothing due until it has caught up
  (`UP/utils/scheduling.ts:19-24`). Lootnap guards its own times against this, so it starts runs that do nothing.

#### U3
**A store's claim queue, and Epic's one at a time.** Half-explicit: `ClaimStop`, `TabWaitOutcome` (`UP/utils/claimPacing.ts:22`).

ask whether to stop → pause (3 s, or 30 to 90 s after a checkout) → ask again → open → wait for Epic's tab, at most 15 minutes

- **U3.1** *Upstream's.* Steam, IndieGala and Prime Gaming note every game as tried before the first tab opens
  (`UP/background.ts:1659-1663`). Games that a run did not get to wait a day.

#### U4
**One claim tab.** Implicit: the tab, how often the message was tried, three sets of tab ids. loading → offered the message → told
→ reported → closed · left open on purpose. See U14 and F3 to F6.

#### U5
**A game's record across runs, and its card.** Implicit, one variant per store: the store's list with its marks, the note of a try
(F12), `epicClaimed`, `epicUnavailable`, `indieGalaClaimed`.

not listed → upcoming → untried → tried, waiting → due again → claimed · skipped · given up

- **U5.1** *Upstream's.* When Steam refuses the background's request, the list comes from Steam's own page, and that way knows
  no notes (`UP/background.ts:1097-1118`): a claim that keeps failing is opened in every run.
- **U5.2** *Upstream's.* Only Epic has the 3-hour retry near a giveaway's end. A game of another store that failed once is gone
  if it ends within a day.
- **U5.3** *Upstream's.* When IndieGala lists nothing, the old list stays (`UP/background.ts:1742`).
- **U5.4** *Upstream's.* A window left open keeps the card and the "Claim" button of an Epic game that has ended: the date is
  looked at only while the page renders (`UP/hooks/useCurrentGames.ts:19`), and the background does not look at it at all
  (`UP/background.ts:1534-1548`).

#### U6
**Confirming a claim.** Implicit: one message, then `claimHistory`, `counter` and `epicClaimed`. not confirmed → in the history →
counted → settled. No hazard proven.

#### U7
**The badge.** Implicit: its text is the state. seen → "…" → "!" · a number · "✓"

- **U7.1** *Upstream's.* The "!" for a code that waits is replaced at the run's end (`UP/background.ts:690-706`). Harmless in
  Lootnap, which lists the codes itself.

#### U8
**A store's health.** Half-explicit: `HealthProblem`, `HealthStage` (`UP/utils/health.ts:10-19`). Whether a problem stands comes
from three times.

unknown → OK → failing, not shown yet → shown → OK

- **U8.1** *Upstream's.* Two Steam tabs that report at the same moment can lose one report: read and write are not queued
  (`UP/utils/health.ts:157-183`). Narrow.
- **U8.2** *Upstream's.* A Steam claim warning stays after the giveaway has ended. Only Epic has a way out of that
  (`UP/background.ts:1494-1499`), so the menu's "The last run met a problem with a store" can last for weeks.
- **U8.3** *Upstream's.* After the clock is set back, new problems count as solved (`UP/utils/health.ts:115`).

#### U9
**A captcha seen from the background, and "Try again".** Implicit: the warning, whether the tab is open, the note. none → waiting
→ given up → tried again → passed. The hazard found on Dec 30 2026: while it waited, "Try again" was grey (`waits` in `src/claim/course.rs` ends that).

#### U10
**A code or key that is revealed and not redeemed.** Implicit: an entry in `pendingRedemptions`; before there is one, only a
page's address or script. revealed → travelling → kept, with a reason → redeemed · dismissed. Its hazards are F31.1, U23.1, U24.1,
U27.1, U29.1, U30 and U31.1.

#### U11
**New-game notices.** Implicit: `notifyNewGames`, and `notifiedGames` as null or a list. off → on, no record → on, with a record.
Its hazards are F1.5, F23.2, F23.3 and F31.5.

#### U12
**Prime Gaming's own Luna site.** Implicit: `primeGamingRegionalHost`, `primeGamingRegionCheckedAt`, `primeGamingLastCheck`.
unknown → known → asked directly · answered · failed → claims page

- **U12.1** *Fixed.* Upstream knows a regional account by a redirect whose type is "opaqueredirect"
  (`UP/utils/primeGamingApi.ts:281`). Lootnap's answer never has that type (`page/host.ts:39`). The first run of such an account
  shows Prime Gaming as not reached; the claims page then finds the site.

#### U13
**Pages opened once a day.** Implicit: `gogLastTabCheck`, `indieGalaWheelLastCheck`, `primeGamingLastCheck`. due → opening → done
for today

- **U13.1** *Upstream's.* "Done" is noted when the page takes the message, not when it did the work. A crash after that costs
  the day, and for Prime Gaming up to 6 days.

### Epic's page

#### U14
**The claim in one page.** Implicit: `isClaimStarted`, `checkoutTrace`, `isClaimOver` (`UP/epic.content.ts:99-134`). idle → before
"Get" → in the checkout → over

- **U14.1** *Guarded.* The order to claim is delivered once. Until "Get" or a security check, nothing in the page remembers it,
  and a page that is replaced in that time says nothing (`UP/epic.content.ts:106-131`, `UP/background.ts:1054-1056`). The run
  waits 15 minutes, and the game a day.
- **U14.2** *Guarded.* A page that leaves in the middle of a checkout reports "unfinished", but nobody closes its tab: the run
  stands still for the rest of the 15 minutes.
- **U14.3** *Upstream's.* The waits can add up to 22 minutes: 10 for a security check, 2 for the checkout, 10 for a captcha.
  Upstream goes on after 15 (`UP/utils/claimPacing.ts:4-7`), and a second checkout opens beside the first.

#### U15
**Reading the product page.** Half-explicit: `EpicPageState` (`UP/utils/epicPageState.ts:13-25`). settling → settled → confirming
→ decided · with the user

- **U15.1** *Upstream's.* Once a check was up, a page that then sells the game keeps the user waiting for the rest of the 10
  minutes (`UP/epic.content.ts:302-312`). It ends right, only late.

#### U16
**The security check across its reloads.** Implicit: a mark in `sessionStorage` (`UP/utils/claimResume.ts:5-13`). no check → first
showing → again after its own reload → resumed · given up

- **U16.1** *Upstream's.* The script's own "⚠ Needs you:" before the title hides a check that only its title gives away
  (`UP/utils/captchaNotice.ts:53-54`). It can end as "no Get button on the page".

#### U17
**One reload for a missing button.** Implicit: a second mark. not reloaded → asked → reloaded · missed

- **U17.1** *Upstream's.* "Already reloaded" is forgotten when a security check follows. Minor.

#### U18
**The checkout.** Half-explicit: `OrderStep`, `OrderReading`, `EpicPurchaseEnd` (`UP/utils/epicClaimEnd.ts:10-14`). waiting → free
order seen → ordered → consented → done · not free · refused · out of time

- **U18.1** *Upstream's.* The last wait is not followed by a last look (`UP/epic.content.ts:536-597`). It matters when the
  computer sleeps during a checkout. The next try finds the game in the library.
- **U18.2?** *Upstream's.* A dry run clicks "Get" as well (`UP/epic.content.ts:223`), and upstream says that "Get" can complete
  at once, without a checkout (`UP/utils/epicPurchaseDone.ts:4-5`). Lootnap promises that nothing is ordered. In the dry run on
  record nothing was. Not known: when Epic skips the checkout.
- **U18.3?** *Upstream's.* The words of a confirmation are looked for in the whole page, so a game's own text could count as
  "done" (`UP/utils/epicPurchaseDone.ts:26`).

#### U19
**A captcha in the checkout.** Implicit: `isCaptchaPending`, the deadline, and which of two calls runs. none → waiting for the
user → just gone → 3 s of settling · unsolved

- **U19.1** *Guarded.* Passing a captcha adds no time. Solved in the last 4 s or so, the claim ends as "refused" or "unfinished"
  while the checkout could go on (`UP/epic.content.ts:558-600`, `UP/utils/epicClaimEnd.ts:33-39`). Lootnap then clears
  `needs_user`, so the game is not left for the user. The three captchas on record went away 122 and 123 s after "Get"; the
  deadline is at 120.

#### U20
**Bringing a stalled checkout forward.** Implicit: `isStalledCheckoutShown`. watching → asked → brought forward · left where it
was. No hazard proven.

#### U21
**The sign-in as Epic's page shows it.** Half-explicit: true, false or no signal, read in two places. No hazard proven.

### The other stores' pages

#### U22
**A Steam claim tab.** Half-explicit. waiting → age check → resumed after its reload → looking for the offer → adding → reported ·
ended silently

- **U22.1** *Upstream's.* A free offer that the script cannot use ends without a word (`UP/steam.content.ts:152-165`).

#### U23
**A gift won on the wheel.** Half-explicit: `SteamKeyOutcome`. unseen → handed out → on its way to Steam → done · unreadable ·
refused

- **U23.1** *Guarded.* The gift is noted as known before anything of it is kept (`UP/utils/steamKeyFlow.ts:37-42`). If its tab
  dies before it reports, no later run opens it (`UP/utils/steamKeyFlow.ts:164-171`).

#### U24
**IndieGala's wheel.** Implicit: `indieGalaWheelLastCheck`, `indieGalaWheelLastPrize`. due → opened → spinning → prize shown →
done for today · signed out

- **U24.1** *Upstream's.* A prize that does not show within 8 s costs the day. If it was a gift, the next day's spin notes it as
  "not won by it" (`UP/indiegalaWheel.content.ts:54-59`, `UP/utils/steamKeyFlow.ts:139-145`).
- **U24.2** *Upstream's.* A page that shows neither sign-in nor button after 10 s, such as an error page, is recorded as "signed
  out" (`UP/indiegalaWheel.content.ts:44`). It can overwrite a right "signed in" and stop the freebies of that run.

#### U25
**GOG's giveaway.** Half-explicit: `ClaimOutcome` (`UP/utils/gogGiveaway.ts:44`). none → claimable → tried today → claimed

- **U25.1** *Upstream's.* "Failed" and "already claimed" are told to nobody (`UP/gog.content.ts:149-159`).

#### U26
**An IndieGala freebie.** Half-explicit: `ClaimReport`. pending → tried → done · blocked

- **U26.1** *Upstream's.* "Unauthorized" means two things: upstream keeps "signed in", Lootnap reports "not signed in" for the same
  answer (`UP/utils/indieGalaGiveaway.ts:123`).

#### U27
**A Prime Gaming offer.** Half-explicit: `ExternalClaimOutcome` names the claim; everything after it is implicit. offered → asked
→ claimed at Amazon → code revealed → code in the address → redeemed | kept · link required

- **U27.1** *Guarded.* The page leaves with the code in the address and saves nothing first
  (`UP/primegaming.content.ts:233-246`). Amazon counts the offer as claimed, so no run opens it again. [todo.md](todo.md) has
  the rule: "A revealed code must not be lost". Lootnap is told the new address (`src/claim/store_pages.rs:66`) and could keep the
  code until it is redeemed or saved. For Legacy Games upstream saves it first.
- **U27.2** *Upstream's.* Every end without a claim is silent (`UP/primegaming.content.ts:173-216`).
- **U27.3** *Upstream's.* Two offers' tabs can lose each other's "claimed" mark in the list. Cosmetic.

#### U28
**The redeem form's buttons.** Half-explicit: `RedeemOutcome`. nothing clicked → clicked → next step → gone → redeemed · not
redeemed. No hazard of its own.

#### U29
**A GOG code.** Implicit. arrived → form ready → submitting → confirming → redeemed · kept for the user

- **U29.1** *Upstream's.* With two GOG offers in one run, the game of one counts as the success of the other: the code that
  failed is taken off the list and reported as claimed (`UP/utils/gogGiveaway.ts:239-248`, `UP/gog.content.ts:65-92`).

#### U30
**A Microsoft code.** Implicit: one place in storage for all tabs, `pendingMicrosoftRedeemCode`. empty → stashed → taken →
redeemed · kept for the user · stale

- **U30.1** *Guarded.* A stashed code that no form reads is not on the list of codes, so neither window nor tray shows it
  (`UP/microsoft.content.ts:52-55`). Lootnap has no sign-in for Microsoft, which makes this the likely case.
- **U30.2** *Guarded.* The place is emptied before the code is saved (`UP/microsoft.content.ts:87-119`). A crash in between
  loses it.
- **U30.3** *Guarded.* Two offers at once mix up or erase a code.

#### U31
**A Legacy Games code.** Half-explicit: `LegacyRedeemResult`. arrived → submitted → redeemed · rejected · unconfirmed

- **U31.1** *Upstream's.* Two offers at once can end each other's entry (`UP/legacygames.content.ts:66-67`,
  `UP/legacygames.content.ts:100-101`). The code itself stays on the list.

### The popup, Lootnap's main window

A browser's popup lives for seconds. Lootnap's window can stay open for days, so whatever upstream decides "once, as the popup opens"
goes stale.

#### U32
**A card's "Claim" button.** Implicit: `isStarted` (`UP/components/GameCard.tsx:38`). ready → started → gone · ready again. Its
hazard in Lootnap is F20.2.

- **U32.1** *Upstream's.* In a browser only: a pick that is refused stays "started".

#### U33
**The one card at the top.** Half-explicit: `PromptChoice` (`UP/utils/sponsorPrompt.ts:12`). not decided → welcome · What's new →
none

- **U33.1** *Fixed.* A new user whose first run is held back, offline or just after waking, and who answers the welcome and
  opens the window again, gets "What's new" (`src/window.rs:215-218`, `UP/utils/whatsNew.ts:12-14`).
- **U33.2** *Fixed.* The first run then stores the welcome as due again, although it was answered
  (`src/claim/calls.rs:134-137`).

#### U34
**Asking for a store's site access.** Half-explicit: `AccessRequestOutcome`. In Lootnap the answer is always yes, so only off and on
are left. No hazard found.

#### U35
**Which games are "New".** Implicit: `seenBefore`, read once (`UP/hooks/useNewGames.ts:15-32`). not read → no record yet ·
compared

- **U35.1** *Upstream's.* The line gives the last check's time with the count since the window was opened.
- **U35.2** *Upstream's.* While the very first window stays open, no game is ever new.

#### U36
**Opening a problem report.** Implicit. Lootnap puts its own form in its place (F32).

## What is saved, and who writes it

The claim run, the store windows and the updater exclude each other through `webview.lock`, and a second tray is kept out by
`tray.lock`. The main window takes no lock. So `storage.json` can have three writers at once: the tray, the main window, and a run
or a store window. Each write is safe by itself (`src/storage.rs:103-124`); a read followed by a write is not (F31.1).

**Lootnap's own keys in `storage.json`**

| Key | Written by | No value means | Machine |
|---|---|---|---|
| `lootnap:alarms` | run, main window | upstream has never run: look at once | F15, F17 |
| `lootnap:lastRun` | run | "No run yet" | F27 |
| `lootnap:run` | run, tray (which only clears it) | no run goes on | F1 |
| `lootnap:signInsUnanswered` | run | every look got an answer | F30 |
| `lootnap:redeemed` | store window, run (which clears it) | upstream has heard of every code redeemed by "Try again" | F27 |
| `lootnap:badge` | run, main window, store window | no mark | U7 |
| `lootnap:upstreamVersion` | run | a new user | F16 |
| `lootnap:sessionsOf` | tray | the sign-ins may be another program's | F30 |
| `lootnap:epicWasSignedIn` | run | nothing to renew | F13 |
| `lootnap:epicSignedInWithGoogle` | sign-in window, run (only `"code"` and `"stuck"`) | Google is not known to be the way in | F13 |
| `lootnap:epicRenewalsFailed` | run, sign-in window and tray (which only clear it) | none failed since Epic last knew the user | F13 |
| `lootnap:epicLinkPage` | run, sign-in window | no link needed, or not known | F14 |
| `lootnap:lastEpicCheckout` | run | no game is held | F11 |
| `lootnap:format` | everyone who saves | an older file, accepted | F34 |

**Upstream's keys that more than one process writes.** Upstream's background and the store pages count as the run here.

| Key | Written by | Machine |
|---|---|---|
| `<store>LoggedIn` | run, store window, tray (which only forgets) | F30 |
| `pendingRedemptions` | run, main window | U10, F31.1 |
| `primeGamingClaimAttempts` | run, sign-in window | F12, F14 |
| `active` | main window, tray | F17 |
| `claimFrequency` | main window, run (the default) | F16, F31.4 |
| `<store>Check` | main window, sign-in window | F11.7, F30.6 |
| `welcomePending` | run, main window | F16, U33 |
| `notifyNewGames`, `notifiedGames` | main window, run | U11 |

`epicClaimAttempts` and `steamClaimAttempts` have one process and two writers in it, upstream's code and Lootnap's (F12).

**Files beside it**

| File | Written by | Machine |
|---|---|---|
| `pending.json` | run (also when a waiting game's page was last looked at: `looked_at`) | F11 |
| `tray.json` | tray | F22, F24, F38 |
| `attempts.jsonl` | run, store window, tray, updater | F35 |
| `open.request` | a second start of Lootnap | F21 |
| `signin.request` | tray | F18 |
| `storage.damaged.json` | tray, once the user starts over; a second one replaces the first | F34 |
| the program itself, and what lies beside it | updater | F40, F41, F42 |

**Between two processes** there are also the exit codes (0, 1 failed, 2 wrong use, 3 busy, 4 updated, 5 not installed, and by now
6, a claim run that ended without a result) and the lines that the tray and the main window write to each other. Both reach only a
parent and its child, and are gone with either.

## Where docs and comments differed from the code

Lootnap's own are corrected, or true by now. The last two are upstream's.

| Where | It says | The code |
|---|---|---|
| `docs/plan.md:228-229` | A background page that crashes or hangs fails the run | A crash does, on macOS only; a hang never does (F1.1) |
| `docs/plan.md:230-231` | An Epic game whose page crashed is tried again in the next run | Not if a check was up (F12.1) |
| `docs/plan.md:296` | Checkouts 3 hours apart "whatever started the last one" | Not after one by hand (F11.4) |
| `docs/plan.md:482-483` | Switching on "Claim automatically" starts a run, in the window and in the menu | In the window only |
| `docs/plan.md:754-756` | A claim page that does not load again after a renewal costs a day | Its note is given back (`src/claim/renewal.rs:73-113`, `src/claim/game.rs:224-246`) |
| `docs/releasing.md:9-10` | Without an answer it looks again an hour later | A day later after Quit, or when the updater did not start (F38.2) |
| `docs/releasing.md:28` | `attempts.jsonl` has `update_failed` | Not when the 25 minutes ran out (F38.1) |
| `docs/todo.md:170-174` | Notes are taken back for Steam and Epic | True. It does not say that the other three are left out (F12.2) |
| `src/main.rs:105` | A torn line costs that line only | And the next one (F35.1) |
| `src/claim.rs:58` | The page's own answer comes first | Not for a request that waited (F5.1) |
| `src/window.rs:355` | Changes from before the page loaded wait in `storage` | They are gone by then (F19.1) |
| `src/tray.rs:795` | "Also the first look-up of the games" | Belongs to `is_claim_run`, 8 lines further down |
| `page/window-browser.ts:21-22` | No background runs while the window is open | A claim run may, as line 38 says |
| `page/background.ts:8` | 6 s outlast upstream's looks at a tab | Most looks go unseen (F2.1) |
| `page/handle.ts:75-76` | The next page of the same site sends what is left | Of the same origin only (F6.1) |
| `page/window-browser.ts:38` | A code that was just added is not lost | It can be (F31.1) |
| `page/window-browser.ts:43-44` | The sign-in window and every run record the same | Not the Prime membership (F30.3) |
| `UP/utils/steamKeyFlow.ts:35-36` | A pending entry keeps the gift | There is none yet (U23.1) |
| `UP/background.ts:1657-1658` | Every attempt counts, so nothing is reopened every run | Not on Steam's fallback (U5.1) |

## Looked at and left out

Plain switches, pure functions, caches and one-shot steps are not listed: among others the allow-lists in `src/pages.rs`,
`src/report.rs`, `src/probe.js`, `Trigger`, the notice line in the window, the CSV export, upstream's per-page once flags, its
activity log and its storage queue.
