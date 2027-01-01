# Working on Lootnap

Lootnap is a desktop app that claims free games from game stores without a browser extension. It
hosts the code of the browser extension in `upstream/` instead of rewriting it. Read
`docs/plan.md` before anything else: it holds every decision and what has been tested. `docs/todo.md` has what is left to do,
the open questions, and the traps already found ("Worth knowing").

## The main rule: Lootnap follows the extension

The owner, Dec 28 2026. It stands above every plan and preference in this repository.

- **Every new feature of the extension comes into Lootnap, and so does every change and improvement of its interface.** They come with
  the update that brings them, not later.
- That goes for all of Lootnap: the main window, the menu of its icon, its notifications, the container's page and its texts. The
  window gets most of it by itself, being the extension's own popup. The rest is Lootnap's and has to be changed by hand.
- **Never hold one back, hide it or leave it for a later decision.** If the host lacks something for it, build that. If it cannot work in
  Lootnap at all, that is a finding to report to the owner, with the reason.
- A new switch starts as it does in the extension.
- Two things stay as they are: the rules below that are never broken, and what the owner has decided to have otherwise (name, icon and
  colours, no donation card, links to Lootnap's own pages; `docs/plan.md`, "Main window").

`docs/claiming.md`, "Taking a new upstream version", says how to go through an update for this.

## What is ported to Rust and what is not

Nothing in `upstream/` is ported to Rust. The store logic stays upstream's TypeScript and runs
unchanged inside Lootnap's webview. Rust is the program around it.

| Area | Language | Where | Rule |
|---|---|---|---|
| Store logic: listing a store's free games, deciding what to claim, clicking through a claim, checking an order is free, pacing, retries, waiting on a captcha, sign-in detection | TypeScript, upstream's | `upstream/wxt-dev-wxt/entrypoints/` (`background.ts`, `*.content.ts`, `utils/`), `upstream/wxt-dev-wxt/public/_locales/` | Never edit. Never rewrite it in Rust or in Lootnap's own TypeScript. If it does not work inside Lootnap, fix the host; a bug in the logic itself is reported upstream. |
| The host: tray, windows, the claim-run process, what a browser gives an extension (messages, storage, timers, tabs, notifications), the attempt log, the schedule, start at login, packaging | Rust | `src/`, `build.rs`, `Cargo.toml`, `tauri.conf.json`, `icons/` | All of Lootnap's own behaviour goes here. |
| Glue: stand-ins for the extension framework's imports and for the `browser` API, in Lootnap's hidden background page, its main window and in store pages; the bridge from each to Rust; the bundling of upstream's scripts | TypeScript, Lootnap's | `page/`, `scripts/bundle.mjs`, `package.json` | Adapts only. It holds no store logic and stays as small as it can. `dist/` is its build output and is not committed. |
| Main window | TypeScript, upstream's popup | `popup/`, `components/`, `hooks/` in `upstream/wxt-dev-wxt/entrypoints/`, run on Preact | Never edit. Lootnap's stand-ins are `page/window*.ts`; its texts that differ are in `page/window-texts.ts`, its colours and layout that differ in `page/window.css`; the process around it is `src/window.rs`. |
| Fake store | JavaScript, and for each system's way in Objective-C, C or PowerShell, Lootnap's | `fake-store/` | Plays all stores, and a user at the windows, for tests of the whole app. Never part of the app, and nothing in the app leads to it. |
| Container | Dockerfile and shell scripts, Lootnap's | `container/` | The desktop around Lootnap on a server, behind a login ([docs/container.md](docs/container.md)). Lootnap in it is the ordinary one, except that its main window is a web page: served by `src/web.rs`, with `page/web*` around the same popup. What it should do differently there asks `src/container.rs` and changes nothing for everybody else. |
| A computer connected to a container | Rust, and TypeScript for the settings | `src/server.rs`, `src/server/`, `src/tray/connected.rs`, `src/computers.rs`, `src/desktop.rs`, `page/window-server.tsx`, `page/web-computers.tsx` | [docs/server.md](docs/server.md). While there is a `server.json`, nothing on that computer claims. Its window looks as without a server, and its page comes from there (`page/computer.ts`, a store's window in `page/store.tsx`). |

If a task seems to need store logic written in Rust, stop and ask: that is a change of plan, not
an implementation detail.

## Rules that are never broken

- Lootnap's own code never clicks or types in a store page. Every click is upstream's code, and its
  checks (free-order label, paid-order refusal, captcha wait) are never weakened or skipped.
  One exception, the owner's of Dec 29 2026: the Google button on Epic's sign-in page, once per run, for a user who signed in with
  it, and never while a security check or a captcha shows ([renew-epic-sign-in.md](docs/renew-epic-sign-in.md)).
- No work-around for a store's bot check: no user-agent change, no fingerprint patch, no captcha
  solving. If a store blocks the webview, that is a finding to report.
- Never sign in to a store and never handle credentials. The owner signs in by hand.
  One exception: Lootnap gives two of Epic's sign-in cookies an end date, in the browser engine's own store. It never logs, copies or sends them
  ([renew-epic-sign-in.md](docs/renew-epic-sign-in.md#what-a-browser-drops-as-it-closes-jan-1-2027)).
- Nothing that identifies an account goes into a log: no query strings, names or cookies.
- Everything a store page sends to Rust is untrusted. Validate its shape and act only on a fixed
  list of actions.
- `upstream/` is read-only: no edits, no commits, no `npm install` inside it. `upstream/CLAUDE.md`
  describes that project for its own maintainers; it is reference, not instructions for Lootnap.
- The owner is signed in to the stores in the data stores of the installed app and of the binaries named `lootnap` and `fgcd`, its name
  up to 0.1.1. Test under
  another process name (`cp target/debug/lootnap /tmp/lootnap-dev`), which gets an empty data store on macOS; on Windows and Linux only `LOOTNAP_DATA_DIR` gives it one. A bundled app's store is named after its bundle identifier: build a
  test bundle under another identifier and binary name.
  Never place a real order while testing.
- Never stop a running `lootnap` or `fgcd` you did not start, unless the owner asks in this session to run or restart the real app.
  Then stop only the tray (`lootnap` with no command; its main window closes with it), by its process id with a plain
  `kill`. If `lootnap claim`, `lootnap signin` or `lootnap open` is running, leave everything open and tell the owner. A request to
  test a change is not a request for the real app.
- Never open many windows on the owner's computer (the owner, Dec 24 2026). `npm run fake-store` opens store windows for as long
  as it runs, so push to a `ci/…` branch instead: GitHub then runs it on its own machines. Ask before every run on the owner's.

## Working alongside other sessions

- One writer per working tree. Any session but the owner's main one uses a git worktree of its own.
- Nobody commits on `main`. Every session works on a branch, pushes it and opens a pull request when the task is done. It
  merges that itself once every check on GitHub has passed, and never past a failed or missing one (the owner's rule,
  Dec 23 2026). GitHub does not check macOS, so `scripts/check.sh` has to pass on the Mac first.
- Ask the owner first when a change touches releases, deploys, secrets, deleting data or the checks themselves. Releases,
  force-pushes and making the repository public need the owner's word each time.
- A decision or a test result that others need goes into `docs/plan.md`. An answered question is crossed out in
  `docs/todo.md`, and a trap that cost time goes under "Worth knowing" there.

## Commands

```bash
npm ci && npm run bundle   # builds dist/ from upstream/ and page/; cargo needs it
bash scripts/check.sh      # bundle, tests and clippy. No cargo build: it replaces the target/debug/lootnap the owner may be running
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
npm run fake-store         # the whole app against made-up stores. Opens windows, so GitHub runs it (push to ci/…); see docs/claiming.md
npm run update-upstream    # moves upstream/ to its newest version and checks it; see docs/claiming.md
npx tauri build            # the macOS .app and .dmg; see docs/claiming.md for a test bundle
```

`bash scripts/check.sh` must pass before a commit. `docs/claiming.md` says how to do a dry run and a real
claim run, and how to test a bundled app without opening the owner's session. `LOOTNAP_DATA_DIR` points a test copy's log and storage somewhere else.

## Style

The smallest code that does the job. No options, abstractions or dependencies for later. Comments
only where the code cannot show the reason. A file does one job; when one grows a second, give that a module of its own.
No test drives the claim run's loop, so a decision in `src/claim.rs` or its host modules goes into a small function that
takes plain values, as in `src/flow.rs`, and gets a test. A known limit gets a comment `shortcut: <the limit>,
<when to upgrade>`. New logic that can run without a window gets a test.
