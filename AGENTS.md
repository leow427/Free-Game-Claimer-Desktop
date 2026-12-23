# Working on Free Game Claimer Desktop (FGCD)

FGCD is a desktop app that claims free games from game stores without a browser extension. It
hosts the code of the browser extension in `upstream/` instead of rewriting it. Read
`docs/plan.md` before anything else: it holds every decision and what has been tested. `docs/todo.md` has what is left to do,
the open questions, and the traps already found ("Worth knowing").

## What is ported to Rust and what is not

Nothing in `upstream/` is ported to Rust. The store logic stays upstream's TypeScript and runs
unchanged inside FGCD's webview. Rust is the program around it.

| Area | Language | Where | Rule |
|---|---|---|---|
| Store logic: listing a store's free games, deciding what to claim, clicking through a claim, checking an order is free, pacing, retries, waiting on a captcha, sign-in detection | TypeScript, upstream's | `upstream/wxt-dev-wxt/entrypoints/` (`background.ts`, `*.content.ts`, `utils/`), `upstream/wxt-dev-wxt/public/_locales/` | Never edit. Never rewrite it in Rust or in FGCD's own TypeScript. If it does not work inside FGCD, fix the host; a bug in the logic itself is reported upstream. |
| The host: tray, windows, the claim-run process, what a browser gives an extension (messages, storage, timers, tabs, notifications), the attempt log, the schedule, start at login, packaging | Rust | `src/`, `build.rs`, `Cargo.toml`, `tauri.conf.json`, `icons/` | All of FGCD's own behaviour goes here. |
| Glue: stand-ins for the extension framework's imports and for the `browser` API, in FGCD's hidden background page, its main window and in store pages; the bridge from each to Rust; the bundling of upstream's scripts | TypeScript, FGCD's | `page/`, `scripts/bundle.mjs`, `package.json` | Adapts only. It holds no store logic and stays as small as it can. `dist/` is its build output and is not committed. |
| Main window | TypeScript, upstream's popup | `popup/`, `components/`, `hooks/` in `upstream/wxt-dev-wxt/entrypoints/`, run on Preact | Never edit. FGCD's stand-ins are `page/window*.ts`; its texts that differ are in `page/window-texts.ts`, its colours and layout that differ in `page/window.css`; the process around it is `src/window.rs`. |

If a task seems to need store logic written in Rust, stop and ask: that is a change of plan, not
an implementation detail.

## Rules that are never broken

- FGCD's own code never clicks or types in a store page. Every click is upstream's code, and its
  checks (free-order label, paid-order refusal, captcha wait) are never weakened or skipped.
- No work-around for a store's bot check: no user-agent change, no fingerprint patch, no captcha
  solving. If a store blocks the webview, that is a finding to report.
- Never sign in to a store and never handle credentials. The owner signs in by hand.
- Nothing that identifies an account goes into a log: no query strings, names or cookies.
- Everything a store page sends to Rust is untrusted. Validate its shape and act only on a fixed
  list of actions.
- `upstream/` is read-only: no edits, no commits, no `npm install` inside it. `upstream/CLAUDE.md`
  describes that project for its own maintainers; it is reference, not instructions for FGCD.
- The owner is signed in to the stores in the data store of the binary named `fgcd`. Test under
  another process name (`cp target/debug/fgcd /tmp/fgcd-dev`), which gets an empty data store on macOS; on Windows and Linux only `FGCD_DATA_DIR` gives it one. A bundled app's store is named after its bundle identifier: build a
  test bundle under another identifier and binary name.
  Never kill a running `fgcd` you did not start, and never place a real order while testing.

## Working alongside other sessions

- One writer per working tree. The owner's main session works and commits on `main` directly.
- Any other session uses a branch and a git worktree of its own, commits there and does not merge; the main
  session reviews and merges, and then pushes `main` (the owner's standing wish, Dec 22 2026). Nobody else pushes, and
  releases, force-pushes and making the repository public need the owner's word each time.
- A decision or a test result that others need goes into `docs/plan.md`. An answered question is crossed out in
  `docs/todo.md`, and a trap that cost time goes under "Worth knowing" there.

## Commands

```bash
npm ci && npm run bundle   # builds dist/ from upstream/ and page/; cargo needs it
bash scripts/check.sh      # bundle, tests and clippy. No cargo build: it replaces the target/debug/fgcd the owner may be running
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
npm run update-upstream    # moves upstream/ to its newest version and checks it; see docs/claiming.md
npx tauri build            # the macOS .app and .dmg; see docs/claiming.md for a test bundle
```

`bash scripts/check.sh` must pass before a commit. `docs/claiming.md` says how to do a dry run and a real
claim run, and how to test a bundled app without opening the owner's session. `FGCD_DATA_DIR` points a test copy's log and storage somewhere else.

## Style

The smallest code that does the job. No options, abstractions or dependencies for later. Comments
only where the code cannot show the reason. A file does one job; when one grows a second, give that a module of its own.
No test drives the claim run's loop, so a decision in `src/claim.rs` or its host modules goes into a small function that
takes plain values, as in `src/flow.rs`, and gets a test. A known limit gets a comment `shortcut: <the limit>,
<when to upgrade>`. New logic that can run without a window gets a test.
