# To do

The way to a finished Lootnap, most important first. Then the [open questions](#open-questions) and
[what is worth knowing](#worth-knowing), the traps already found. Details of decisions and tests are in [plan.md](plan.md).

A finished item is deleted. An answered question is crossed out and keeps its answer.
**Owner** marks what only the owner can do, such as signing in to a store.

## Where it stands (Dec 30 2026)

| Store | Real claims by Lootnap | Next |
|---|---|---|
| Epic | 14: six in runs started by hand, eight in scheduled runs, on macOS, Windows and, in the container, Linux | see how long the sign-in lasts |
| Steam | 3 free add-ons, one each on macOS, Windows and Linux, in runs started by hand | a full game, in a scheduled run |
| IndieGala | 16 freebies in runs started by hand, eight of them in one run; two spins of the wheel, one of them in a scheduled run | see that the new sign-in lasts; a freebie in a scheduled run |
| Prime Gaming | 8: one for Amazon Games and six for Epic, in runs started by hand; a code for GOG in a scheduled run, on Windows | Amazon Games or Epic in a scheduled run |
| GOG | 2: giveaways in scheduled runs, on macOS and, in the container, Linux | see the game in the GOG library (**owner**) |
| Fab | none yet: new with the extension's 4.4.0, off until it is switched on | a first asset, signed in (**owner**) |

**Lootnap is finished when** a stranger can download it, open it without a warning, sign in to their stores and then hear from
it only when a captcha or a store needs them; and when updates reach them. What the first release has and leaves out is in
[plan.md](plan.md#the-first-release-decided-dec-23-2026).

## 1. Prove that it keeps claiming by itself

- [ ] **Sign-ins that last.** In the installed app the owner signed in to Epic at 22:06 and to Steam at 22:36 on Dec 23 2026.
  Check both daily for a week and after a restart of the Mac. For Steam a fix is described in plan.md, in case it has forgotten
  the user. Epic's still held on Dec 26 at 19:25, after 69 hours. IndieGala's, from Dec 23, was gone on Dec 25 at 01:19, most likely
  through its IP check. Its new one, on a new account, is from Dec 26 at 20:38: check it after the first scheduled runs
  ([plan.md](plan.md#what-worked-a-new-account-with-a-password)).
- [ ] **See Epic's sign-in renewed without the user.** The first real try, on Dec 23 2026 at 19:13, failed after its 60 s
  ([design](renew-epic-sign-in.md)). The log now has `page` lines between `renewal_started` and `renewal_ended` that say what
  Epic's page showed. Read them the next time Epic says "signed out". It comes closest to the owner's goal of signing in only
  once. Questions 1 and 2 below are what is not known yet.
- [ ] **See a sign-in with Google renewed at the real Epic** ([what it does](renew-epic-sign-in.md#signed-in-with-google-dec-29-2026)). It needs an account of
  which Epic wants no code. The owner's gets one by text each time, so [the try of Dec 30 2026](plan.md#a-sign-in-with-google-ends-after-8-hours-dec-29-2026) failed.
- [ ] **See Epic's page for a code in the log** ([why](renew-epic-sign-in.md#epic-wants-a-code-dec-30-2026)). Its path was in the log of the owner's
  Mac on Dec 20 2026, after a password. Whether it is the same after Google is open: the next such sign-in should leave a `page` line with `/id/login/mfa`.
- [ ] **See whether the front pages of Steam and GOG renew a sign-in by themselves** ([signed-in.md](signed-in.md)). That a look finds an ended sign-in was seen at
  the real Epic on Dec 30 2026 at 10:46 UTC, on the owner's server: `signed_in`: false after 8 s.
- [ ] **A claim with the display locked or asleep.** The unattended one had the display on.
- [ ] **See the pacing rules work live:** Epic checkouts 3 hours apart, a 24-hour giveaway tried again the same day, Epic's
  "Just a moment…" check waited out.
- [ ] **A scheduled Steam claim of a full game,** once Steam gives one away.

## 2. The other stores

One claim at a time, in this order; the sign-ins (**owner**) can all be made at once. A sign-in turns its store on, so
Claim now and scheduled runs include it from then on.

- [ ] **Fab** (**owner** signs in): switch it on under Epic Games, or sign in to it from the menu, and see a first asset arrive in the library.
  With that asset upstream accepts Fab's license agreement for the account. Not seen yet: whether Fab's own bot check lets a hidden
  window through, and what its pages look like signed in ([plan.md](plan.md#the-extensions-440-dec-28-2026)).
- [ ] **IndieGala's freebies in a scheduled run.** Eight were claimed on Dec 22 2026 in runs started by hand, one game each, and eight
  on Dec 26 in one Claim now.
- [ ] **Prime Gaming's games for Amazon Games and Epic in a scheduled run.** They work in runs started by hand (Dec 23 2026).
- [ ] **Prime Gaming's codes for Microsoft and Legacy Games;** these offers are off until switched on in the window. One for GOG was
  redeemed on Dec 24 2026 ([plan.md](plan.md#the-first-claims-on-windows-and-linux-dec-24-2026)). A revealed code must not be lost, so
  one at a time.

## 3. Make it the app the owner uses every day

- [ ] **Run the installed app instead of the development build.** Installed on Dec 23 2026, signed in to all five stores, and
  its first run claimed a game. Still to check: Start at login, the Dock icon, opening it again from the Dock, and Quit during a
  claim run.
- [ ] **See Lootnap's own notifications by hand,** in the installed app: a captcha, a missed giveaway, one while a window of Lootnap's is in
  front, a click on one, and that none come while nobody is there. They are built, but macOS shows none before the user
  agreed to them, so none has been seen yet. It asks once the first thing the user started has ended, or the window is closed.
- [ ] **See the menu's new lines for real:** the next check, the app moved while it runs, and notifications switched off.
- [ ] **Try the main window signed in:** a claim started from it, links opening in the browser.
- [ ] **"Running in Background" in the Dock (macOS 27),** the faint dot, once the main window is closed (**owner** wants it).
  Apple's support page 125671 shows it for an app that goes on after it was quit, without saying which processes count. Lootnap
  has no Dock icon of its own now (`LSUIElement`), so that may have to change. The Dock's "Stop Running in Background" would
  have to end Lootnap cleanly.

## 4. Before anyone else can use it

- [ ] **Two checks for `scripts/release-files.sh`,** if the **owner** agrees: that it builds what is on GitHub's `main`, and that the
  version was not released before.
- [ ] **Open the app from 0.1.0's .dmg,** on an Intel Mac too, if there is one. So far only `lootnap version` ran from it.
- [ ] **Try 0.1.0's installers on a real Windows PC and Ubuntu.** They were installed and started on GitHub's machines
  ([plan.md](plan.md#010-is-out-dec-24-2026)), and the `.deb` over an older Lootnap in a virtual machine.
- [ ] **Try linking with an Epic account that is not linked at Amazon** (**owner** wants it easy). Lootnap now says that it is needed
  and leads there, and the popup closes itself ([plan.md](plan.md#linking-the-epic-account-at-amazon-dec-23-2026)); none of it
  has met the real pages. `link_needed` in the log shows that Lootnap saw it.
- [ ] **Take upstream's updates regularly:** `npm run update-upstream` ([claiming.md](claiming.md)), at the latest when a store
  stops claiming or the nightly check on GitHub fails. Everything new in them comes along ([the main
  rule](../AGENTS.md#the-main-rule-lootnap-follows-the-extension)).
- [ ] **A Prime Gaming code for Microsoft or Legacy Games** with the extension's 4.4.1. One for GOG went well ([plan.md](plan.md#the-extensions-441-dec-30-2026)).
- [ ] **Check macOS on GitHub too.** The checks run on Windows and Linux only.
- [ ] **Set up GitHub Sponsors** (**owner**). Donate leads there. The repository is public since Dec 24 2026. The `feat/*` and
  `spike/*` branches are merged and can go.
- [ ] **Apply at SignPath** (**owner**), now that 0.1.0 is out ([releasing.md](releasing.md#a-certificate-for-windows-for-free)).

## 5. Later

- [ ] **Linux beyond Steam's add-on** ([plan.md](plan.md#the-first-claims-on-windows-and-linux-dec-24-2026)): a claim on Epic (**owner**
  signs in), and one in a scheduled run. Windows has both. It needs a new test machine first: the owner had the old ones cleared.
- [ ] **The container at the real stores** ([container.md](container.md)): scheduled runs claimed a game at Epic and one at Prime Gaming with a code
  for GOG (Dec 29 2026). Open: a claim at Steam, GOG or IndieGala, and a captcha. It is a Linux test machine too, so it can answer the items around this one.
- [ ] **The container's page on a real phone** (**owner**): the keyboard, scrolling with two fingers and the edges of the screen in a store's window.
  The fake store plays a phone's size and its taps, not its keyboard.
- [ ] **A computer connected to a real server** ([server.md](server.md)): the owner's Mac is, since Dec 29 2026. Open: a claim and a captcha solved from it.
  Then Windows, and a tailnet's address.
- [ ] **Publish the container's image** (**owner** decides), built anew every week for the browser engine's fixes. Until then the compose
  file builds it on the user's server. Lootnap itself is updated without it.
- [ ] **Epic's "Verify you are human" on Linux** (**owner**, by hand): its sign-in page showed it once in Lootnap's window and the form the other time. If
  it cannot be passed there, Epic does not work on Linux.
- [ ] **Look at the macOS side of the audit's fixes:** notifications and the menu were not seen there.
- [ ] **Sign in with Google, to the end** (**owner**, by hand), on macOS. Done for Epic on Windows on Dec 24 2026 and in the container on Dec 27 2026, there
  only at the second try ([plan.md](plan.md#a-container-for-servers-built-dec-26-2026)). Its page opens on all three systems. Once it is sure to work, the sign-in windows' titles can stop asking for email and password.
- [ ] **Report upstream's findings to its developer** (**owner** decides): 42 places in the extension reach a state nobody meant, listed
  in [state-machines.md](state-machines.md#upstreams-machines-as-they-run-in-lootnap). Lootnap guards against 8 of them from outside.
- [ ] **Look at three of the state machines' fixes by hand,** on macOS: Cmd+Q in a claim run's window, the first question for
  notifications with a new user, and a sign-in window closed within a second of signing in.
- [ ] Languages other than English.
- [ ] The smaller limits marked `shortcut:` in the code.

**Not now:** speed and memory (the tray uses 23 MB and loads a webview only when it needs one).
**Never:** solving captchas or disguising the webview, see AGENTS.md.

## Open questions

1. **When does Epic's sign-in page renew a sign-in by itself, and does it in a hidden window?** Seen twice in a visible one,
   the first time about two hours after Epic had said "signed out". One window in between stayed on the sign-in page. Claim
   runs try it once in a hidden window. The first of those, on Dec 23 2026, was not signed in within 60 s. An hour later a
   visible window with the same cookies stayed on the form too, for 75 s: Epic had really forgotten the owner, so the hidden
   window was not the reason. Whether a hidden one renews a sign-in that Epic does remember is still open.
2. **How long does Epic's sign-in last with "Remember me" ticked?** At least 69 hours: the one from Dec 23 2026 at 22:06 still claimed on
   Dec 26 at 19:25, and on Dec 29 at 17:03. Without a password there is no box to tick: one with Google ends after 8 hours. The one before it was gone within a day: made on Dec 22 at 19:11, through another service's popup, so not with a password, signed out in the run of Dec 23 at 19:13. Other
   projects report 30 days, and 8 hours without it. **Without the box, outside Europe, it was gone within 13 hours** (Dec 31 2026), most likely because Lootnap dropped a cookie of Epic's that
   has no end date: see [plan.md](plan.md#who-sees-epics-remember-me-dec-31-2026). Not confirmed yet. If that is it, a sign-in with Google may last longer than 8 hours too.
3. **Does Steam's sign-in outlast a day?** Part of it is said to expire after about one.
4. ~~Does a captcha go away by itself in a hidden window?~~ Yes, the one time it was seen, after about two minutes as in visible ones
   ([plan.md](plan.md#a-captcha-in-a-hidden-window-dec-26-2026)).
5. **Do checkouts far apart avoid captchas?** They meet fewer, not none: 8 of 11 within 3 hours of another met one, and 1 of 6 later ones on
   the owner's Mac, 6 hours after the last. At least two of the later ones were 24-hour giveaways, so it may be the kind of game
   instead. `lootnap log` keeps count.
6. **Does a claim work with the display locked or asleep?**
7. **Does a check missed while the Mac slept run soon after it wakes?** Built so, a minute after it woke and once there is a
   network. Not seen with a real sleep.
8. **What makes macOS 27 mark an app as "Running in Background"?**
9. **Do Apple, passkeys and the other sign-ins work?** Google's page stays grey no longer (Dec 24 2026).

Answered:

- ~~Does the installed app claim as well as the development build?~~ Yes, on Epic: its first run on Dec 23 2026 claimed a game.
- ~~Can Epic's sign-in come back without the user?~~ Yes, in a visible window: twice on Dec 22 2026 the store showed the owner
  as signed in 7 to 9 s after Epic's sign-in page opened, and the owner had clicked nothing. For the rest see question 1.
- ~~Does Epic serve an embedded webview?~~ Yes, as it is, with no change to the user agent.
- ~~Can upstream's scripts claim in it?~~ Yes, on Epic and Steam.
- ~~Does Epic's checkout stall in a hidden window?~~ Not in the one seen: 12 s, against 11 s in a visible one. The transparent
  window in plan.md is not needed.
- ~~Does the way Lootnap ends lose cookies?~~ No, in 712 measured runs.
- ~~Does Steam's sign-in hold from one Lootnap process to the next?~~ Yes, minutes later. For a day see question 3.
- ~~Does Epic's sign-in page have a "Remember me" box?~~ In Europe only, unticked at first. Elsewhere there is none. Its page then asks to be remembered by itself, but the one such sign-in did not last
  ([plan.md](plan.md#who-sees-epics-remember-me-dec-31-2026)).
- ~~Is an Apple Developer account needed first?~~ A Developer ID certificate is already on the owner's Mac.

## Worth knowing

- In the log, `attempt_ended` says `claimed` for a game the account had already, too. Whether it was new says the run's last line ("claimed: …" or "already owned: …"), and the
  number of claimed games counts only new ones.
- A case that waits for one of Lootnap's time limits needs about 10 s more than the limit. Lootnap's clock starts at its first look at the page, up to 2 s late, and a busy machine
  is slower still: two cases with 0 and 2 s to spare failed now and then.
- The extension asks a signed-out Epic by itself every 12 hours (`epicSignInRecheckAt`). A case about nobody trying again passes for that reason alone, unless it sets that time.

Solved, but each cost time and could again.

**Notifications**

- macOS reports no error for a notification that it does not show for lack of permission, so Lootnap asks for the permission's state
  before it sends one. A question the user leaves unanswered counts as a no, and macOS does not ask again.

**Sign-ins**

- `local:epicLoggedIn: true` says what the last Epic page showed, not that the session is alive; the other stores' keys are the same. Upstream's look-ups for Steam, GOG
  and IndieGala only ever record "signed in". So Lootnap asks for itself, also when the window opens, and the time of the last proof is in
  `lootnap:signInsSeen` ([signed-in.md](signed-in.md)).
- Steam's and IndieGala's sign-in pages do not say that a visitor is signed out, so upstream's scripts record nothing there. Lootnap forgets an old "signed in" when a
  sign-in window opens.
- 0.1.1 and older, from before the new name, look for a program named `fgcd` in what they have updated themselves to. Whoever removes
  `src/bin/fgcd.rs` strands everyone who still has one of them.
- Sessions belong to a name: the process name for `cargo` builds on macOS, the bundle identifier for an installed app and on
  Windows and Linux. Another name means signed out. A test copy without `LOOTNAP_DATA_DIR` on Windows or Linux opens the real ones.
  `storage.json` is shared by all of them, so the tray forgets every "signed in" at its start when `lootnap:sessionsOf` is not its own
  name. `lootnap claim` or `lootnap signin` run by hand from another build can still leave a wrong one: give it a `LOOTNAP_DATA_DIR`.
- A store that refuses a sign-in in Lootnap may refuse it everywhere. Try it first in a new private window of an ordinary browser, with
  the same details pasted: a browser that is still signed in proves nothing about a new sign-in.
- IndieGala can hold back a sign-in when the internet address changes, as when a VPN goes on or off, and emails a code. An email
  "Someone is trying to access your Indiegala Profile" can come from Lootnap's own run: compare its time with `attempts.jsonl`.
- After a change of account at IndieGala, Lootnap skips every freebie the old account claimed: `local:indieGalaClaimed` in `storage.json`
  names no account. Quit Lootnap and remove that key before the new account's first claim.
- Never ask a popup's webview for something that waits for its answer, such as its cookies. On Windows a page that closes its popup takes the webview along, the answer never comes and the whole app hangs (Jan 1 2027,
  seen in every case of the fake store with Google's popup). Ask the window that opened it: all share one store.
- A cookie without an expiry date is gone when Lootnap's process ends, and on Linux the file `cookies` never had it. "Remember me" gives a cookie one at some stores. At Epic not for everybody.
- WebKit writes a new cookie 1 to 5 s late. Give a sign-in a few seconds before closing its window.

**Windows on macOS**

- A window of a process without a Dock icon is lost once it is covered or minimized. The sign-in window has an icon for that
  reason. A window can be put in front as it opens; later macOS may refuse to.
- A window that is never shown gets no animation frames and slow timers, and `BackgroundThrottlingPolicy::Disabled` does not
  change that. A page with an MP4 in it may never finish loading there, so Lootnap goes on after 45 s. 20 s was too early: a slow
  Epic page then lost a claim that works.
- A webview drops popups unless they are allowed, and gives no sign when a page fails to load. wry never
  closes one that it opened itself on macOS. WebKit then says `true` for `window.closed` in it, which Lootnap asks for each second.

**Upstream**

- It notes a try before it opens the page, then waits a day. Lootnap takes that note back for a game of any store whose page
  was not reached or crashed before the attempt began, for a Steam game that found the store signed out, and for an Epic game held for a later run. Upstream does
  so itself for an Epic game that found the store signed out. Match an Epic note by product: upstream opens the page with
  `?lang=en-US` added to the link it noted.
- A run that ended "signed out" still counts as the last check. After signing in, the next one comes only after the interval;
  [claiming.md](claiming.md#making-a-check-due-now) says how to have it now.
- Its listener for an install lists all games before it is done, which takes minutes. Whatever waits for that listener comes late.
- One page's script may put another page's code on the list of codes: Microsoft's first saves an earlier code that nobody read.
- "Captcha passed" only means that it is gone. "Claimed" for Steam only means that Steam answered OK.
- `local:epicCheck: false` does not stop the request for Epic's list.
- It lists games on Steam, never add-ons.
- Its Prime Gaming script expects Amazon to leave the offer's page when an account is not linked. Amazon opens a popup instead,
  so the script waits 8 s and closes the page without a word. Lootnap gives back the tries of these offers only once the account is
  seen to be linked.

**Working on the code**

- `dist/` is built into the program: after a change in `page/` or `upstream/`, bundle and then build.
- Quit Lootnap before editing `storage.json` by hand; the tray, the window and a claim run all write to it.
- Stay out of `upstream/` in the shell: git and worktree commands run there act on the submodule, not on Lootnap.
- The rule in `.claude/settings.json` that protects `**/upstream/**` holds for `src/upstream/` as well, and for moving the submodule. The
  4.4.0 was therefore fitted in a clone of the repository outside the project's folder and fetched from there as a finished commit.
- The number of a build is made of hex digits, so a test that waits for `b"]` can meet that at the number's end: one in `src/web.rs` failed
  for 1 build in 16.
- WebKit's private `_killWebContentProcessAndResetState`, called on one's own webview in a throwaway build, crashes the page
  without stopping a process from outside.
- GitHub's Linux check can hang in `apt-get` for as long as it may run, instead of half a minute. Stop the run and start the
  failed job again; the next machine usually works.
- macOS loads a library from outside (`DYLD_INSERT_LIBRARIES`) into a `cargo` build, not into a signed release. A program that ignores
  it says nothing, so `fake-store/run.mjs` looks for the library's own line before the first case.
- Since the extension's 4.4.0 all stores are asked at the same time, so a run's summary names the games of two stores in either order. A
  case that expects one of them mostly passes: "a page that never answers" did before the merge and failed on `main`, with the same code.
- On GitHub's Windows everything has an administrator's rights, the desktop too, and its taskbar then takes no icon from a program
  without them. `fake-store/as-user.ps1` closes the desktop, and the test user stands in for the taskbar.
- Windows has no command line yet for a process that just started, and soon gives an ended one's id to another.
- To ask whether a lock is held is to take it for a moment, and a process that starts in that moment is refused.
- What a script is told before its page has run any (`eval` right after a window is made) is lost without an error, on Linux most often.
- A second start of an app on a Mac goes through macOS, which knows the app by its bundle. A copy of the bare program has none.
- WebView2 now and then never says that a page has started (`ContentLoading`), only that it has loaded, so nothing may rest on the
  first alone (`src/claim/page.rs`).
- An SSH login of a Windows administrator has full rights, and WebView2 does not run with them: it starts its browser process again
  through the desktop's `explorer.exe`, under whichever account is logged in there and without the environment's arguments, and the
  app gives up after two minutes. What helped: `runas /trustlevel:0x20000` and a copy of `node.exe` marked with
  `icacls <copy> /setintegritylevel Medium`. Everything started this way ends with the SSH connection.
- Tests that search source text must not count on `\n`: Windows checks files out with `\r\n`.
- On a Linux test machine, start Lootnap as the desktop does (`systemd-run --user --scope`), not as a systemd service. When Lootnap restarts
  itself after an update, systemd ends the new one together with the service of the old one.
- Lootnap in a container can be newer than its image. What it needs of the image's own files has a number, in `src/container.rs` and in the
  `Dockerfile`: whoever changes such a file so that Lootnap depends on it raises both, or running containers break at their next update.
  For a thing Lootnap can do without, only that thing asks for the newer image: a higher number keeps every older container from all further updates.
- noVNC compares the exact size of its place with the desktop's, but asks for whole pixels. With a part of a pixel left over, as in the page's panel up to 0.4.2 (658.72 px on
  a phone), the two never match, and it asks again after every answer. `page/web.css` rounds the place down. The case "sign in to a store on a phone" counts the requests.
- noVNC's folder `core` loads files from `vendor` beside it. Without them the whole library fails to load, and the page tries again every second without a word.
- The web server's `auth_request` looks at a web socket only as it opens. What is open stays open, whatever is taken away from the user meanwhile.
- The page shows every window on the container's desktop whose title does not start with "Lootnap: ". So whatever else a test opens needs a display of its own.
- The page of a connected computer is at `http://127.0.0.1`, with the server's own content security policy. What works in a browser at the container, such as a
  download from a `blob:` address, can be closed there or do nothing: a webview has no downloads and no tabs.
- A `docker stop` in the first seconds of a start is not heard: the base's start scripts take no signal, so Docker kills the container after its
  grace period. Lootnap does not run by then, so nothing is lost.
- Chrome sends no `Sec-Fetch-Site` when a page opens a web socket, only `Origin`. Cookies do not tell ports apart, so without a look at that one
  every page on the same server could have opened the container's desktop.
- An nginx `location` with an `error_page` of its own takes over none of the server's. The container's page answered 401 in place of leading to
  the login, because it had one for "Lootnap is starting".
- On Linux a window that is hidden right after `unminimize` comes back minimized: that call only asks the desktop, and GTK remembers how the window was
  when it was hidden. `raise` in `src/store_window.rs` therefore hides first. It was the other way round up to 0.4.2, so a window that the user had put
  away often stayed away (7 of 9 tries in the container's test, Dec 30 2026). A Mac and Windows hide nothing there.
- On Linux a window that is made visible, hidden and shown again at once now and then never appears, while GTK holds that it is there: 7 of 480 in
  a trial on Dec 30 2026, and once the captcha's window on a connected computer. Of 480 made hidden and then shown none was missing. So a new
  window is made with `visible(false)`, and `show` in `src/store_window.rs` brings it up. The fake store's test user asks the display, not GTK.
- On Linux `set_focus` is lost, without an error, while a window is not there yet and, if it was made with `focused(false)`, until it is drawn
  for the first time. Openbox then puts it behind the one in use as soon as it is no longer kept above, so a store's window and a sign-in opened behind
  the main one up to 0.4.2. `raise` in `src/store_window.rs` asks until the window has the focus: the sign-in's was in front in 12 of 12 tries, asked for
  once in 6 of 12 (Dec 30 2026). KDE and Xfce were not tried. The main thread has to draw the window, so it must not be the one that waits.
- The fake store plays up to 8 copies at once on GitHub, on one screen. A case that waits for a window *in front* of every other has to be `isAlone`: another copy's main window
  came over the sign-in in 10 tries of a trial and in one check (Dec 31 2026). In the log of such a failure no window has "in front" beside it.
- On Windows, Alt alone puts a window into menu mode, also one that has no menu. Its thread then waits for the next key, and WebView2's browser process, which passed the
  key on, waits for that thread: the page stands still, and one that is still loading stays white. tao makes up such an Alt in `set_focus` whenever Windows refuses
  the front, and it hits whatever window is in use. Of 1280 tries with four copies started at once 31 stayed white, with 0.4.2 1 of 640 (Dec 31 2026). In all 32
  `GetGUIThreadInfo` said menu mode, and `WM_CANCELMODE` brought the page. A focus asked for on the main thread, or only once the page had begun, did not help. Since
  `src/alt_key.rs` takes that one message away, none of 2400 did. The stacks alone look like two programs that wait for each other.
- Windows ignores made-up keys and mouse moves, without an error, while a window with more rights is in front. The test user then did not count as
  somebody at the computer, and "Lootnap keeps running" was missing in some runs on GitHub: their Windows Terminal has an administrator's rights. The older
  console alone did not help, since the system's `cmd` in it has them too: `fake-store/as-user.ps1` therefore runs a copy without them. With both
  every move counted in a trial (all three parts, Dec 30 2026), with only one of them none did while that window was in front.
