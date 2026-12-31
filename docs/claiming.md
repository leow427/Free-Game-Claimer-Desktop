# Claim runs

A claim run is the extension's own work: upstream's `background.ts` lists each store's free games,
decides what to claim, opens the store pages and paces the claims; upstream's content scripts do
every click in those pages. Lootnap runs both unchanged and plays the browser: a hidden page holds
`background.ts`, each tab is a window, and Rust answers the extension calls. Lootnap's own code never
clicks anything in a store page.

Each run is one process (`lootnap claim`). It ends by itself once upstream has nothing left to do and
no store page is open, or 5 minutes after upstream goes idle with store pages still open (15 when
one is shown); it then closes them, prints one line saying what happened and exits. A run whose background page says nothing for
5 minutes fails, and one that does not end is stopped after 2 hours. Exit codes: 0 when the host worked (a game left unclaimed is
still 0), 1 when the host failed, 2 for a usage error, 3 when another run or a store window has the data
store, 6 when the run ended without saving how it went. Only one process uses the store's sessions at a time; the tray app opens
no webview, and what you click while something runs starts once that is over.

The main window is a process of its own too (`lootnap window`, started by the tray). It never opens a store page:
its buttons ask the tray to start a claim run or a sign-in window. It and a claim run can both be open, so every
write to `storage.json` takes `storage.lock` and re-reads the file first.

## Before the first run

```bash
npm ci && npm run bundle
cargo build
```

Sign in once to each store you want, from the tray (Sign in → store) or `lootnap signin <store>`
(`epic`, `fab`, `steam`, `gog`, `indiegala`, `prime`). Opening a store's sign-in turns that store on in
upstream's settings. Tick "Remember me" if you see it, since a store may otherwise forget you within hours. Once the store shows your
account, wait a few seconds and close the window; the claim runs use the same session. "Sign in with Google"
works as well: Epic forgets it after 8 hours, and the claim run then signs in through Google again
([renew-epic-sign-in.md](renew-epic-sign-in.md#signed-in-with-google-dec-29-2026)).

To look at something in a store with that session, such as which accounts are linked, use Open store in the tray or
`lootnap open <store>`. Unlike a sign-in it changes no settings. For Prime Gaming it opens on the offer to link the Epic account at,
while that is needed. Claim runs wait until its window is closed.

## The kinds of run

```bash
lootnap claim                                    # Claim now: every store that is on
lootnap claim --scheduled                        # what the tray starts every 6 hours
lootnap claim https://store.epicgames.com/en-US/p/<slug>   # that Epic game only
lootnap claim --epic                             # the window's "Try again": Epic only
lootnap claim --listed <platform> <link>         # a card's "Claim" in the window: that listed game only
lootnap claim --dry-run                          # Epic only, stops before each order
lootnap redeem <name>                            # "Try again" at a code: its store's page in a window; the menu knows the name
```

- **Claim now** and **an Epic address** show every Epic claim page from the start, since a
  hidden checkout is slowed and may need you (a captcha, Epic's checks), without raising it over
  what you are doing. When it does need you, its window comes to the front of every app and stays there until that
  game is done, and a notification says so. The script waits up to 10 minutes; solve it in that window and the claim
  finishes by itself. An address is accepted only for a game in Epic's current free list.
- **Scheduled** runs show nothing. They run only when upstream's alarms are due (every 6 hours
  unless changed in the window, and after sleep or a clock change), at least 15 minutes apart. With an interval chosen, a
  check that failed comes again within the hour. A game that needs you is left
  for you, at once if it is behind an age or PIN gate; otherwise Lootnap tries it quietly at most 3 times, 20 hours apart
  (3 when the giveaway ends within a day of the last try), and tells you once a day while you are at the computer, sooner when the giveaway ends within 48 hours. A
  captcha or Epic's security check gets upstream's 10 minutes to go away by itself first. For 3 hours after an Epic
  checkout, whichever run made it, the other Epic games wait for a later run, except those with no known end and those
  that end before two more checks (within 12 hours at the default 6, or at hourly checks). Fab's checkout is Epic's, so an asset
  of Fab's that needs one waits in the same way.
- **Dry run** uses upstream's capture mode: the script clicks "Get", goes through Epic's real
  checkout and stops before the order button. Nothing is ordered, nothing from the run is
  saved and no new games are announced, but a captcha can still show. A game that worked reads "reached the free order, not ordered".

When Epic says "signed out", any of these runs first opens Epic's sign-in page once in a hidden window, for up to 60 s and
without touching it, since Epic sometimes signs the user in again by itself. The claim's own window is closed meanwhile. If
it works the claim goes on in a new one; if not, the run ends "signed out" and the tray asks you to sign in.

## Making a check due now

A scheduled run looks for games only when the interval has passed since the last one, and one that ended "signed out" counts.
Claim now does not wait, but it shows its windows. To see a scheduled run at once, on a development copy:

1. Quit Lootnap, so that nothing else writes the file, and keep a copy of `storage.json` from the data directory.
2. In `storage.json`, set `local:lastOpened` to a time longer ago than the interval, and `scheduledTime` of `checkFreeGames` in
   `lootnap:alarms` to a time that has passed (milliseconds).
3. Start Lootnap. The tray starts the run within seconds.

## What is logged

`attempts.jsonl` in the data directory (`lootnap log` summarises it): when a run starts and ends
and why, each message a store page sent by action name, refused messages, shown windows, games
left for you, claim pages that did not load or answer, tries to renew Epic's sign-in and whether they worked or why not ([the words](renew-epic-sign-in.md#details-that-matter)), and missed giveaways. Addresses are logged without their query string; nothing
that identifies an account is kept. When Lootnap starts and the file is over 5 MB, it keeps the newest 2.5 MB; `lootnap log` says from
which day its totals count. Upstream's own activity log is in `storage.json` under
`local:activityLog`.

## Taking a new upstream version

Stores change often and upstream follows within days, so an old pin stops claiming. With everything committed:

```bash
npm ci
npm run update-upstream               # to upstream's main; or: -- <tag, commit or branch>
```

It lists the new commits and the changed files by store, moves `upstream/` there and runs the bundle, the tests
and clippy. Then, by hand:

1. Read the diff of the groups it names. The checks find a renamed message, setting, field or browser call that the
   background or a store page shares with Lootnap, and a new one it would refuse. They do not check the main window's,
   so open it if the popup changed. Nor do they find a change of meaning: when the background notes an
   attempt and opens or closes a tab, how long it waits for a captcha, or when it tries a game again.
2. Bring everything new into Lootnap, with this update: every feature and every change of the interface
   ([the main rule](../AGENTS.md#the-main-rule-lootnap-follows-the-extension)). Go through these:
   - the "What's new" card (`utils/whatsNew.ts`), whose lines follow Lootnap's own (`page/whats-new.ts`), new texts in `_locales/en/messages.json`, new settings and new stores;
   - what `scripts/bundle.mjs` and `page/window*` replace or hide in the popup: does it still have a reason?
   - what the popup now shows, warns of or keeps quiet about in another way: the icon's menu, the notifications (`src/tray/`, `src/flow.rs`)
     and the container's page (`page/web-menu.tsx`) say the same things and have to follow by hand;
   - Lootnap's own wording in `page/window-texts.ts`, wherever a new text speaks of a browser, a tab or the extension.
3. If a store's code or the background changed, run `cargo build`, since the checks leave the program as it was, and do a
   dry run with a test copy (below). The copy starts signed out, and a checkout needs a sign-in by hand in it.
4. Commit the pin, with what Lootnap's side needed for it: `git add upstream && git commit`.

When a step fails the new version stays checked out, so that Lootnap's side can be fixed against it. This goes back to
the old one, from Lootnap's folder: `git submodule update upstream && npm run bundle && cargo build`. Never edit `upstream/` or run `npm install` in it.

GitHub runs the same command every night (`.github/workflows/upstream.yml`) and emails when it fails. It moves no pin: a new
version is still taken by hand as above. `gh workflow run upstream.yml` starts it now.

## Building a signed app

```bash
APPLE_SIGNING_IDENTITY="Developer ID Application" npx tauri build
```

This signs the .app and the .dmg with the Developer ID certificate in the keychain. It is not in `tauri.conf.json`, so that
a build without the certificate still works and no name gets into the repository. Without notarization macOS still
warns about a downloaded copy. [releasing.md](releasing.md) says how the notarized files of a release are made.

A bundled app shows notifications of its own. macOS asks for permission once the first thing the user started, such as a
sign-in, has ended or the window is closed: by then they know what Lootnap is. If the question is refused or left unanswered, none
are shown until Lootnap is switched on in System Settings, Notifications, and the menu says so. An unbundled build's notifications appear as Script Editor's.

## Runs against a fake store

GitHub runs it on macOS, Windows and Linux for every pull request, and every night with the extension's newest version and the long
cases (`.github/workflows/fake-store.yml`). A branch named `ci/…` starts it without a pull request.

```bash
git push origin HEAD:refs/heads/ci/my-try                             # on GitHub's machines
npm run fake-store -- --on-this-screen                                # here, every case once
npm run fake-store -- --on-this-screen 20                             # 20 rounds
npm run fake-store -- --on-this-screen 3 --long                       # with the captchas that stay, over ten minutes more each time
npm run fake-store -- --on-this-screen 5 "a captcha"                  # only the cases whose name starts like that
```

**On your own screen** store windows open, come to the front and close by themselves for as long as it runs. Hence the long word, and
**never start it on somebody's computer without asking them first.** A click in one of the windows can spoil its case.

It builds the ordinary app into `target/fake-store/` and runs copies of it, with upstream's scripts unchanged, against a small server
on the same computer (`fake-store/`). That plays Epic, Fab, Steam, GOG, IndieGala and Prime Gaming with made-up games and one made-up
account. For each case it says whether Lootnap did what it should and, if not, why; at the end how many passed. A failed one leaves the
app's output, every request, the windows with their text and, on GitHub, a picture of the screen in `target/fake-store-failed/`. GitHub keeps
that with the run, and also pictures of a captcha, a sign-in and the main window as the user saw them. They show the whole screen, so
windows of the cases that ran at the same time too.

**The test user** (`user.mjs`) does in a case what a person would: it reads the windows, types into a sign-in, clicks a captcha, chooses
from the menu and gets the notifications, which then do not come up on the screen. It can only click what is visible and uncovered. So
a case fails when a captcha's window stays behind, the notification is missing, or a sign-in does not close by itself.

**A case passes only when the store's own list of orders agrees with what Lootnap says.** Whatever the case, no run may order something
that costs money, click anything in the checkout but its free order, order a game twice, write the account's name to its output or
storage, or ask a host the fake store does not play.

**Nothing in the app leads to the fake store,** and a test keeps it so. The pages have the stores' real `https://` addresses, and
Lootnap's checks of them are the usual ones. What sends them to the fake server, and makes them trust its certificate, comes from
outside and holds for the test's own processes only (`fake-store/way-in/`):

- macOS and Linux: a small library that is loaded into a renamed copy of the app. macOS lets no such library into a signed release.
- Windows: WebView2's own environment variables. It ignores them with an administrator's rights, so there the runner refuses to
  start with those, and GitHub's machines run it through `as-user.ps1`.

No certificate is installed and no setting changed, so your browser and an installed Lootnap go on seeing the real stores. A host the
fake server does not play is refused. On GitHub's machines the real stores are blocked as well, and the runner does not start
otherwise: a copy that misses the fake store finds none. Each case has its own copy of the app, data folder and server, all deleted
afterwards, also when you stop it with Ctrl+C.

**The pages** are written after the real ones as they were on Dec 24 2026, with the same elements, labels, addresses, redirects and
order of steps, and about the same delays. Fab's are the exception: its real pages were not seen, so these are written after what
upstream's scripts and tests expect. Epic's checkout is the page upstream captured during a real claim, read from `upstream/` as it
runs. When a store changes its pages, its file in `fake-store/` has to follow, or the cases go on testing the old ones.

**What it cannot show:**

- Whether the real stores have changed. Upstream's own check of the real pages and real claims show that.
- Their bot checks: whether a captcha comes up, how often, and whether it goes away. The fake captcha does what its case says.
- How long a sign-in lasts, and when Epic renews one by itself. The fake store is signed in or not as its case says.
- What a signed-in page looks like beyond what upstream's scripts read: the pages were studied signed out.
- Where the desktop puts a notification or the menu's icon: the test user gets the notification and the menu themselves, and on
  Windows stands in for the taskbar.

## The container

`container/` holds the image for servers; [container.md](container.md) says why it is built as it is. GitHub builds and tests it for every
pull request, on Intel and on ARM (`.github/workflows/container.yml`). On a computer with Docker, from the repository's folder with
its submodule:

```bash
docker build -f container/Dockerfile -t lootnap .
container/test.sh lootnap                                                # the login, HTTPS, Lootnap's page, messages, stop and start again
docker build -f container/Dockerfile --target play -t lootnap-play .
container/play.sh lootnap-play                                           # the fake store on the image's own desktop, nothing on your screen
container/play.sh lootnap-play 1 "a captcha"                             # what comes after the image goes to the fake store
```

Neither test has a network, so no real store sees them. The second image is the first with the fake store and its tools added, and is
for tests only. In it a browser that shows nothing uses Lootnap's page as a person would (`fake-store/cases/page.mjs`): it signs in, and clicks and types
in the store's window through the page. Pictures of what it saw are in `target/container-play/fake-store-pictures`.

## Trying a build without touching your session

An unbundled binary's WebKit session is kept under its process name, so a copy under another
name starts signed out. That is so on macOS only: on Windows and Linux it is `LOOTNAP_DATA_DIR` that gives it sessions
of its own, so never run a test copy there without it. On all three it keeps the log and storage apart too:

```bash
cp target/debug/lootnap /tmp/lootnap-dev
LOOTNAP_DATA_DIR=/tmp/lootnap-dev-data /tmp/lootnap-dev claim --dry-run
```

A bundled app's session is kept under its bundle identifier, so a test bundle needs both
another identifier and another binary name:

```bash
npx tauri build --bundles app --config '{"identifier":"io.github.leow427.lootnap-dev","productName":"Lootnap Dev","mainBinaryName":"lootnap-test"}'
```

Start at login is kept under the identifier as well, so a test bundle leaves the installed app's entry alone. But like any
installed Lootnap it turns its own on at its first start. Turn it off again before you delete the bundle, or start it with
`LOOTNAP_DATA_DIR` set, with which Lootnap never does that by itself.
