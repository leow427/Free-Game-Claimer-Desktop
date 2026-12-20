# FGCD

A background service with a tray icon that claims free games from Epic Games, Steam and other
stores, on macOS, Windows and Linux. No browser extension, and it works whichever browser you use.

**Status: nothing works yet.** The repository holds the project skeleton and the plan in
[docs/plan.md](docs/plan.md).

## Based on Free Game Claimer

FGCD is a port of [Free Game Claimer](https://github.com/spin311/epic-free-games-claim) by
spin311, a browser extension for Chrome and Firefox. The store logic is theirs. If FGCD is useful
to you, [sponsor the original author](https://github.com/sponsors/spin311).

The extension's source is in `upstream/` as a git submodule, pinned to the version FGCD was last
checked against.

## Build

```bash
git clone --recurse-submodules <this repo>
cargo run
```

## License

[GPL-3.0](LICENSE), the same as the extension it is derived from.
