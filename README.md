# Free Game Claimer Desktop

Free Game Claimer Desktop (FGCD) is a background app with a tray icon that claims free games from
Epic Games and Steam, on macOS, Windows and Linux. It needs no browser extension and no browser
left open, so it works for Safari users too.

**Status: early.** `fgcd claim` runs the extension's own Epic script to claim the current free games (so far tested signed out only); no
schedule, no Steam yet. The plan is in [docs/plan.md](docs/plan.md).

## Based on Free Game Claimer

FGCD is a port of [Free Game Claimer](https://github.com/spin311/epic-free-games-claim) by
spin311, a browser extension for Chrome and Firefox. The store logic is theirs. If FGCD is useful
to you, [sponsor the original author](https://github.com/sponsors/spin311).

The extension's source is in `upstream/` as a git submodule, pinned to the version FGCD was last
checked against.

## Build

Needs Rust and Node.js. The extension's Epic script is bundled by npm; `cargo build` fails until the bundle
is there.

```bash
git clone --recurse-submodules <this repo>
npm ci && npm run bundle          # builds dist/ from upstream/; again after changing page/ or upstream
cargo run                         # the tray app
cargo run -- claim [--dry-run]    # claim the current free Epic games, then exit
cargo run -- log                  # claim attempts and captchas so far
```

[docs/claiming.md](docs/claiming.md) says how to do a dry run and a real run;
[docs/first-test.md](docs/first-test.md) covers the manual test that came first.

## License

[GPL-3.0](LICENSE), the same as the extension it is derived from.
