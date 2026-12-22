# To do

Most important first. Decisions and test results stay in [plan.md](plan.md); a finished item is deleted here.
**Owner** marks what only the owner can do, such as signing in to a store.

## 1. Prove that it claims by itself

Nothing below matters much until these hold.

- [ ] **An unattended claim with the display locked or asleep.** The first one, Dec 22 2026, worked in a hidden window with
  the display on, see plan.md.
- [ ] **Do captchas go away in a hidden window too?** In visible ones, three went away unsolved after about two minutes and
  the claim followed. If hidden ones stay, the captcha plan in plan.md has to change.
- [ ] **Does spacing Epic checkouts out keep captchas away?** Built Dec 22 2026, not yet seen live. `fgcd log` compares
  checkouts within 3 hours of another with the rest: 8 of 11 met a captcha against 0 of 1 so far. If spaced ones meet
  them too, find out whether it is the kind of game: a giveaway or a publisher's sale.
- [ ] **See the other new rules work once:** a 24-hour giveaway tried again the same day, and Epic's "Just a moment…"
  check waited out.
- [ ] **Decide about Claim now with several Epic games.** It still starts them a minute or so apart, so all but the first
  will probably meet a captcha (**owner**).
- [ ] **Does Steam's sign-in last?** A free add-on was claimed on Dec 22 2026, see plan.md. Check from Dec 23 2026, 19:20, that a
  run still finds Steam signed in; if not, the change is described in plan.md.
- [ ] **A scheduled Steam claim of a full game**, once Steam gives one away.
- [ ] **Does Epic's sign-in last?** It was lost twice, the second time within 16 hours. FGCD does not lose cookies
  as it ends (measured), so probably "Remember me" was not ticked. It was on Dec 22 2026, 19:11.
  Watch that sign-in for a week, and through a restart of the Mac.
- [ ] **Can FGCD renew Epic's sign-in by itself?** Epic's sign-in page seemed to do it without a password, see "The first
  unattended claim" in plan.md. That would come closest to signing in only once.

## 2. Make it the app the owner uses every day

- [ ] **Run the installed app instead of the development build.** It keeps its own sessions, so sign in again there
  (**owner**). Then check Start at login, the Dock icon and opening it again from the Dock.
- [ ] **Try the main window signed in:** a claim started from it, Open FGCD in the tray, links opening in the browser.
- [ ] **See the notifications by hand:** a captcha, a missed giveaway, and that none come while nobody is there.
- [ ] **The other stores, one at a time:** GOG, IndieGala and Prime Gaming with its codes. Each needs a
  sign-in (**owner**) and a real claim. None has been tried signed in.
- [ ] **Recovery:** a page that crashes. One that hangs or never loads is given up, named and logged (tried Dec 22 2026).

## 3. Before anyone else can use it

- [ ] **Sign and notarize the app** with an Apple Developer account (**owner**). Without it macOS warns people, and
  notifications appear under Script Editor's name.
- [ ] **See the new icon in the Dock and Finder**, and decide whether the menu bar shows a mark instead of "FGCD" (**owner**).
- [ ] **"Running in Background" in the Dock (macOS 27)**, the faint dot, once the main window is closed (**owner** wants it).
  Apple's support page (125671) shows it for an app that goes on after it was quit; which processes count is not documented
  there. Try it with the installed app, which has no Dock icon of its own now (`LSUIElement`). The Dock's "Stop Running in
  Background" would then have to end FGCD cleanly.
- [ ] **Try a first start as a new user:** is upstream's welcome card enough to pick stores and sign in?
- [ ] **Sign in with Google:** on Epic it opens a small window that stays grey (Dec 22 2026). Find out why, and tell the user
  what to do if it cannot work. Not urgent (**owner**).
- [ ] **A way to update** an installed FGCD, and a first release.
- [ ] **Make the repository public and set up GitHub Sponsors** (**owner**). Problem reports and Donate lead there.
- [ ] **Take upstream's updates regularly:** `npm run update-upstream` (`docs/claiming.md`), at the latest when a store
  stops claiming. It has not taken an update that changes store code yet; that one also needs a dry run.

## 4. Later

- [ ] Windows and Linux: try each on a real machine. Both build and pass the tests on GitHub; plan.md lists what is known
  to differ, a hidden checkout that may stall first of all.
- [ ] Languages other than English.
- [ ] The smaller limits marked `shortcut:` in the code.

## Not now

- Speed and memory: the tray uses 23 MB and loads a webview only when it needs one.
- Solving captchas or disguising the webview: never, see AGENTS.md.
