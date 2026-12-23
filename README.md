# Free Game Claimer Desktop

Free Game Claimer Desktop (FGCD) is a background app with a tray icon that claims free games from
Epic Games, Steam, GOG, IndieGala and Prime Gaming. It needs no browser extension and no browser
left open, so it works for Safari users too. macOS first; it also builds and passes its tests on Windows and Linux,
but nobody has run it there yet.

**Status: early.** On macOS, FGCD has claimed six Epic games, one of them in an automatic run in the background, a free
add-on on Steam, eight IndieGala freebies and seven Prime Gaming offers. GOG has been tried signed out only. There is no
release to download yet.
[docs/todo.md](docs/todo.md) says what is missing, [docs/plan.md](docs/plan.md) what is tested.

## Based on Free Game Claimer

FGCD is a port of [Free Game Claimer](https://github.com/spin311/epic-free-games-claim) by
spin311, a browser extension for Chrome and Firefox. The store logic is theirs and runs unchanged:
FGCD plays the browser around it. If FGCD is useful to you,
[sponsor the original author](https://github.com/sponsors/spin311).

The extension's source is in `upstream/` as a git submodule, pinned to the version FGCD was last
checked against. [docs/claiming.md](docs/claiming.md#taking-a-new-upstream-version) says how to take a new one.

## Use

Opening FGCD shows its window, which is the extension's popup: settings, this week's free games and what was
claimed. Closing it leaves FGCD running in the tray; Open FGCD in the tray menu brings it back. Started at
login, FGCD opens no window.

The tray menu also has a sign-in window for each store, Open store (the same window to look around in, which
changes no settings), Claim now, the last run's result and what waits for you, Claim automatically (every 6 hours unless you change it in the window) and Start at login.
Sign in to each store you want in FGCD's own window and tick "Remember me" where the store has it, or it soon forgets
you. How long a sign-in lasts is up to the store. FGCD never sees the password.

A captcha is never solved for you. Epic's can go away by itself after about two minutes, so an
automatic run waits for that, and it keeps Epic checkouts 3 hours apart unless a giveaway ends soon. A game that
still needs you gets its own item in the menu, which shows the store's page so you can solve the captcha there.
FGCD tells you at most once a day, and only while you are at the computer.

## Build

Needs Rust and Node.js 22. The extension's scripts are bundled by npm; `cargo build` fails until
the bundle is there.

```bash
git clone --recurse-submodules <this repo>
npm ci && npm run bundle          # builds dist/ from upstream/ and page/; again after changing either
cargo run                         # the tray app and its window
cargo run -- claim [--dry-run] [URL]
cargo run -- signin epic          # or steam, gog, indiegala, prime
cargo run -- log                  # claim attempts and their captcha rate
npx tauri build                   # macOS: the .app and a .dmg in target/release/bundle/
```

[docs/claiming.md](docs/claiming.md) says how runs work and how to try a build without touching
your session.

## License

[GPL-3.0](LICENSE), the same as the extension it is derived from.
