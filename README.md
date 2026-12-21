# Free Game Claimer Desktop

Free Game Claimer Desktop (FGCD) is a background app with a tray icon that claims free games from
Epic Games, Steam, GOG, IndieGala and Prime Gaming. It needs no browser extension and no browser
left open, so it works for Safari users too. macOS first; the Windows and Linux code paths exist
but have not been built or tried.

**Status: early.** Every store's run has been tried signed out only; no game has been claimed
by FGCD yet. [docs/plan.md](docs/plan.md) has what is tested and what is not.

## Based on Free Game Claimer

FGCD is a port of [Free Game Claimer](https://github.com/spin311/epic-free-games-claim) by
spin311, a browser extension for Chrome and Firefox. The store logic is theirs and runs unchanged:
FGCD plays the browser around it. If FGCD is useful to you,
[sponsor the original author](https://github.com/sponsors/spin311).

The extension's source is in `upstream/` as a git submodule, pinned to the version FGCD was last
checked against.

## Use

The tray menu has a sign-in window for each store, Claim now, the last run's result and what
waits for you, Claim automatically (every 6 hours, upstream's schedule) and Start at login.
Sign in to each store you want once, in FGCD's own window; FGCD never sees the password.

A captcha is never solved for you. A scheduled run leaves the game for later; FGCD tells you,
at most once a day and only while you are at the computer, and Claim now shows the store's
page so you can solve it there.

## Build

Needs Rust and Node.js 22. The extension's scripts are bundled by npm; `cargo build` fails until
the bundle is there.

```bash
git clone --recurse-submodules <this repo>
npm ci && npm run bundle          # builds dist/ from upstream/ and page/; again after changing either
cargo run                         # the tray app
cargo run -- claim [--dry-run] [URL]
cargo run -- signin epic          # or steam, gog, indiegala, prime
cargo run -- log                  # claim attempts and their captcha rate
npx tauri build                   # macOS: the .app and a .dmg in target/release/bundle/
```

[docs/claiming.md](docs/claiming.md) says how runs work and how to try a build without touching
your session.

## License

[GPL-3.0](LICENSE), the same as the extension it is derived from.
