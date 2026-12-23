# To do

The way to a finished FGCD, most important first. Then the [open questions](#open-questions) and
[what is worth knowing](#worth-knowing), the traps already found. Details of decisions and tests are in [plan.md](plan.md).

A finished item is deleted. An answered question is crossed out and keeps its answer.
**Owner** marks what only the owner can do, such as signing in to a store.

## Where it stands (Dec 23 2026)

| Store | Real claims by FGCD | Next |
|---|---|---|
| Epic | 6: five in runs started by hand, one unattended in a hidden window | see that the sign-in lasts |
| Steam | 1 free add-on, in a run started by hand | a full game, in a scheduled run |
| IndieGala | 8 freebies and a spin of the wheel, in runs started by hand | a scheduled run |
| Prime Gaming | 7: one for Amazon Games, six for Epic, in runs started by hand | a scheduled run; an offer with a code |
| GOG | none, tried signed out only | sign in, then a first claim |

**FGCD is finished when** a stranger can download it, open it without a warning, sign in to their stores and then hear from
it only when a captcha or a store needs them; and when updates reach them. What the first release has and leaves out is in
[plan.md](plan.md#the-first-release-decided-dec-23-2026).

## 1. Prove that it keeps claiming by itself

- [ ] **Sign-ins that last.** Check Steam from Dec 23 2026, 19:20, and Epic daily for a week and after a restart of the
  Mac. For Steam a fix is described in plan.md, in case it has forgotten the user.
- [ ] **See Epic's sign-in renewed without the user.** Built Dec 22 2026 ([design](renew-epic-sign-in.md)) and tried with
  stand-in pages only. The next time Epic says "signed out", look for `renewal_ended` in the log: `renewed` says whether it
  worked. It comes closest to the owner's goal of signing in only once. Question 1 below is what is not known yet.
- [ ] **A claim with the display locked or asleep.** The unattended one had the display on.
- [ ] **A captcha in a hidden window:** see whether it goes away there too. If not, the captcha plan in plan.md has to change.
- [ ] **See the pacing rules work live:** Epic checkouts 3 hours apart, a 24-hour giveaway tried again the same day, Epic's
  "Just a moment…" check waited out.
- [ ] **A scheduled Steam claim of a full game,** once Steam gives one away.
- [ ] **Decide about Claim now with several Epic games** (**owner**). It starts them a minute or so apart, so all but the
  first will probably meet a captcha.

## 2. The other stores

One claim at a time, in this order; the sign-ins (**owner**) can all be made at once. A sign-in turns its store on, so
Claim now and scheduled runs include it from then on.

- [ ] **IndieGala's freebies in a scheduled run.** Eight were claimed on Dec 22 2026 in runs started by hand, one game each; a
  run that claims several itself is not seen yet.
- [ ] **Say what the wheel won.** It works, but a run that only spun it ends with "nothing to claim". The prize is in
  `storage.json` under `local:indieGalaWheelLastPrize`.
- [ ] **GOG.** Sign in now, but a claim has to wait: on Dec 22 2026 its homepage had no giveaway. Until then a run can only
  show that the sign-in is seen.
- [ ] **Prime Gaming in a scheduled run.** Claims for Amazon Games and Epic work in runs started by hand (Dec 23 2026).
- [ ] **Prime Gaming's codes,** redeemed at GOG, Microsoft and Legacy Games; these offers are off until switched on in the
  window. On Dec 23 2026 there was one, WarBreeds for GOG, until Jan 8 2027. A revealed code must not be lost, so one at a time.

## 3. Make it the app the owner uses every day

- [ ] **Run the installed app instead of the development build.** It keeps its own sessions, so sign in again there
  (**owner**). Build it signed ([claiming.md](claiming.md#building-a-signed-app)). Then check Start at login, the Dock icon, opening it again from the Dock, and Quit during a claim run.
- [ ] **See FGCD's own notifications by hand,** in the installed app: a captcha, a missed giveaway, one while a window of FGCD's is in
  front, a click on one, and that none come while nobody is there. They are built, but macOS shows none before the user
  agreed to them, so none has been seen yet.
- [ ] **Try the main window signed in:** a claim started from it, links opening in the browser.
- [ ] **"Running in Background" in the Dock (macOS 27),** the faint dot, once the main window is closed (**owner** wants it).
  Apple's support page 125671 shows it for an app that goes on after it was quit, without saying which processes count. FGCD
  has no Dock icon of its own now (`LSUIElement`), so that may have to change. The Dock's "Stop Running in Background" would
  have to end FGCD cleanly.
- [ ] **A page that crashes** in the middle of a claim. One that hangs or never loads is given up, named and logged.

## 4. Before anyone else can use it

- [ ] **Notarize the app,** so that macOS opens it without a warning. Needs the owner's Apple account (**owner**).
- [ ] **Build for Intel Macs too.** The build is for Apple silicon only.
- [ ] **A first start as a new user:** is upstream's welcome card enough to pick stores and sign in?
- [ ] **Linking accounts must be easy** (**owner**, Dec 23 2026). Prime Gaming's Epic offers need the Epic account linked at
  Amazon, and nothing in FGCD says so: seven claims only ended with "its page ended without a report". Wanted:
  - No black window after linking: it closes by itself. Epic's popup probably asks to be closed when it is done, and wry
    0.58.2 has no handler for that on macOS (`webViewDidClose`).
  - Ideally the accounts are linked automatically. As far as known that means agreeing on Amazon's and Epic's pages for the
    user, and FGCD never clicks in a store page (AGENTS.md). Look for a way that does not need it.
  - Otherwise FGCD leads the user through it: it says which account is not linked and why that matters, opens the right page,
    says what to click, and sees when it is done.
- [ ] **Sign in with Google** opens a small window that stays grey on Epic. Make it work, or tell the user to sign in with
  email and password. Not urgent (**owner**), but many people sign in that way.
- [ ] **Updates** for an installed FGCD. Without them an old copy stops claiming once a store changes.
- [ ] **Take upstream's updates regularly:** `npm run update-upstream` ([claiming.md](claiming.md)), at the latest when a store
  stops claiming or the nightly check on GitHub fails. It has not taken an update that changes store code yet; that one also
  needs a dry run.
- [ ] **Check macOS on GitHub too.** The checks run on Windows and Linux only.
- [ ] **Texts for strangers:** pictures in the README, what FGCD stores and where, how to remove it, that a store may not
  like automatic claims, and the licenses of what is built in.
- [ ] **Make the repository public and set up GitHub Sponsors** (**owner**). Problem reports and Donate lead there. A search of
  the whole history for home paths and private email addresses found none (Dec 22 2026); look again just before. The
  `feat/*` and `spike/*` branches are merged and can go.
- [ ] **A first release.**

## 5. Later

- [ ] **Windows and Linux:** try each on a real machine. Both build and pass the tests; plan.md lists what is known to differ.
- [ ] Languages other than English.
- [ ] The smaller limits marked `shortcut:` in the code.

**Not now:** speed and memory (the tray uses 23 MB and loads a webview only when it needs one).
**Never:** solving captchas or disguising the webview, see AGENTS.md.

## Open questions

1. **When does Epic's sign-in page renew a sign-in by itself, and does it in a hidden window?** Seen twice in a visible one,
   the first time about two hours after Epic had said "signed out". One window in between stayed on the sign-in page. Claim
   runs now try it once in a hidden window and log `renewal_started` and `renewal_ended`, which will answer it.
2. **How long does Epic's sign-in last with "Remember me" ticked?** Ticked on Dec 22 2026, 19:11. Other projects report 30
   days, and 8 hours without it.
3. **Does Steam's sign-in outlast a day?** Part of it is said to expire after about one.
4. **Does a captcha go away by itself in a hidden window?** In visible ones three did, after about two minutes.
5. **Do checkouts far apart avoid captchas?** So far 8 of 11 within 3 hours of another met one, 0 of 2 later ones. Both later
   ones were 24-hour giveaways, so it may be the kind of game instead. `fgcd log` keeps count.
6. **Does a claim work with the display locked or asleep?**
7. **Does a check missed while the Mac slept run soon after it wakes?** Built so, not seen with a real sleep.
8. **What makes macOS 27 mark an app as "Running in Background"?**
9. **Why does Google's sign-in window stay grey?** Google may refuse embedded webviews on purpose. Do Apple, passkeys and the
   other sign-ins work?
10. **Does the installed app claim as well as the development build?** Its sessions are kept elsewhere.

Answered:

- ~~Can Epic's sign-in come back without the user?~~ Yes, in a visible window: twice on Dec 22 2026 the store showed the owner
  as signed in 7 to 9 s after Epic's sign-in page opened, and the owner had clicked nothing. For the rest see question 1.
- ~~Does Epic serve an embedded webview?~~ Yes, as it is, with no change to the user agent.
- ~~Can upstream's scripts claim in it?~~ Yes, on Epic and Steam.
- ~~Does Epic's checkout stall in a hidden window?~~ Not in the one seen: 12 s, against 11 s in a visible one. The transparent
  window in plan.md is not needed.
- ~~Does the way FGCD ends lose cookies?~~ No, in 712 measured runs.
- ~~Does Steam's sign-in hold from one FGCD process to the next?~~ Yes, minutes later. For a day see question 3.
- ~~Does Epic's sign-in page have a "Remember me" box?~~ Yes. It is easy to miss.
- ~~Is an Apple Developer account needed first?~~ A Developer ID certificate is already on the owner's Mac.

## Worth knowing

Solved, but each cost time and could again.

**Notifications**

- macOS reports no error for a notification that it does not show for lack of permission, so FGCD asks for the permission's state
  before it sends one. A question the user leaves unanswered counts as a no, and macOS does not ask again.

**Sign-ins**

- `local:epicLoggedIn: true` says what the last Epic page showed, not that the session is alive. Only a store page proves it; a
  run with nothing to claim opens none.
- Sessions belong to a name: the process name for `cargo` builds on macOS, the bundle identifier for an installed app and on
  Windows and Linux. Another name means signed out. A test copy without `FGCD_DATA_DIR` on Windows or Linux opens the real ones.
- A cookie without an expiry date is gone when FGCD's process ends. That is what "Remember me" changes.
- WebKit writes a new cookie 1 to 5 s late. Give a sign-in a few seconds before closing its window.

**Windows on macOS**

- A window of a process without a Dock icon is lost once it is covered or minimized. The sign-in window has an icon for that
  reason. A window can be put in front as it opens; later macOS may refuse to.
- A window that is never shown gets no animation frames and slow timers, and `BackgroundThrottlingPolicy::Disabled` does not
  change that. A page with an MP4 in it may never finish loading there, so FGCD goes on after 45 s. 20 s was too early: a slow
  Epic page then lost a claim that works.
- A webview drops popups unless they are allowed, and gives no sign when a page fails to load. One that is allowed stays open,
  empty, after its page asked to be closed.

**Upstream**

- It notes a try before it opens the page, then waits a day. FGCD takes that note back for a Steam or Epic game whose page
  was not reached, for a Steam game that found the store signed out, and for an Epic game held for a later run. Upstream does
  so itself for an Epic game that found the store signed out. Match an Epic note by product: upstream opens the page with
  `?lang=en-US` added to the link it noted.
- A run that ended "signed out" still counts as the last check. After signing in, the next one comes only after the interval;
  [claiming.md](claiming.md#making-a-check-due-now) says how to have it now.
- "Captcha passed" only means that it is gone. "Claimed" for Steam only means that Steam answered OK.
- `local:epicCheck: false` does not stop the request for Epic's list.
- It lists games on Steam, never add-ons.
- Its Prime Gaming script expects Amazon to leave the offer's page when an account is not linked. Amazon opens a popup instead,
  so the script waits 8 s and closes the page without a word.

**Working on the code**

- `dist/` is built into the program: after a change in `page/` or `upstream/`, bundle and then build.
- Quit FGCD before editing `storage.json` by hand; the tray, the window and a claim run all write to it.
- Stay out of `upstream/` in the shell: git and worktree commands run there act on the submodule, not on FGCD.
- Tests that search source text must not count on `\n`: Windows checks files out with `\r\n`.
