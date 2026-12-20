# Claiming: a dry run and a real run

`fgcd claim` claims Epic's current free games by itself. The clicking is done by Free Game Claimer's own
Epic script (`upstream/wxt-dev-wxt/entrypoints/epic.content.ts`), run unchanged in FGCD's store window.
FGCD lists the games, opens each product page, tells the script to claim and logs what the script reports.
FGCD's own code never clicks anything in a store page.

Each run is one process. It opens a window, claims, prints one last line saying what was claimed and what
was not, and exits. The exit code is 0 when nothing failed, 1 otherwise.

## Before the first run

```bash
npm ci && npm run bundle   # builds dist/ from upstream's script; needed again after changing page/ or upstream
cargo build
```

Sign in to Epic once in the tray app's window (`cargo run`, then Tray → Open Epic Store). `fgcd claim`
uses the same session.

## A dry run

```bash
cargo run -- claim --dry-run
cargo run -- claim --dry-run https://store.epicgames.com/en-US/p/<slug>
```

The dry run uses upstream's capture mode: the script clicks "Get", goes through Epic's checkout and stops
before the free order's button ("Add to library"). Nothing is ordered. Capture mode also tries to save the
checkout's markup; FGCD refuses that write, so a dry run stores nothing about the account or the order.

A dry run still opens a real checkout on Epic, so a captcha can show. Its attempts are logged as automated
dry runs and counted apart from real claims.

Expected last line: `fgcd claim --dry-run (nothing ordered): stopped before ordering: <game>`. A game the
account already has reads `already owned`.

## A real run

```bash
cargo run -- claim                                                   # every current free game
cargo run -- claim https://store.epicgames.com/en-US/p/<slug>        # that game only
```

Tray → Claim now does the first, as a separate process.

With no address, FGCD reads Epic's free-games list in the store window, leaves out the games an earlier run
recorded as claimed, and claims the rest one at a time. Between two checkouts it waits upstream's random 30
to 90 seconds. Only `https://store.epicgames.com/` product pages (`/p/…` or `/bundle/…`) are accepted.

- **Captcha or Epic's checks:** the script clicks nothing, puts a banner on the page and waits up to 10
  minutes. FGCD shows the window but does not raise it over what you are doing. Solve the captcha in that
  window and the claim finishes by itself.
- **Signed out:** the script reports it and the run stops: `not claimed: <game> (signed out of Epic)`.
  Sign in from the tray app and run again.
- **Closing the window** ends the run.

## What is logged

Every line also prints in the terminal. In `attempts.jsonl`:

- `report`: each message the script sent, by action name, with the problem kind for `reportHealth`. The
  script's free-text notes are not kept.
- `checkout_started` / `attempt_ended` with `"mode":"auto"` (and `"dry_run":true` for dry runs): one
  attempt per checkout the script opened, whether a captcha showed and how it ended.
- `game_ended` and `claim_run_ended` with the run's summary.

`cargo run -- log` prints manual claims, automated claims and dry runs separately.

## Trying a build without touching your session

WebKit keeps an unbundled binary's session under its process name, so a copy under another name starts
signed out. `FGCD_DATA_DIR` keeps its log and storage apart too:

```bash
cp target/debug/fgcd /tmp/fgcd-dev
FGCD_DATA_DIR=/tmp/fgcd-dev-data /tmp/fgcd-dev claim --dry-run
```
