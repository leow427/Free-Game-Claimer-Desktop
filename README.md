# Free Game Claimer Desktop

Free Game Claimer Desktop (FGCD) claims free games for you from Epic Games, Steam, GOG, IndieGala and Prime Gaming. It sits
in the menu bar of your Mac and works in the background. It needs no browser extension and no open browser, so it's also for
people who use Safari.

<img src="docs/images/free-games.png" width="300" alt="FGCD's window with this week's free games">

**Status: early.** FGCD has claimed games on Epic, IndieGala and Prime Gaming and a free add-on on Steam. GOG is built in but
hasn't been tested with a real giveaway yet. [docs/todo.md](docs/todo.md) says what is missing.

## Install

There is no download yet, the first release is being prepared. Until then you can [build it yourself](#build).

FGCD needs macOS 14 or newer and runs on Apple silicon and Intel. It also builds on Windows and Linux, but nobody has run it
there yet.

## Use

1. **Open FGCD.** Its window shows your settings, this week's free games and what was claimed. FGCD itself is the gift box in
   the menu bar.
2. **Pick your stores.** Epic and Steam are already on. Tick the box of any other store you use.
3. **Sign in to each store once.** Choose Sign in next to the store and use the window that opens. Tick "Remember me", or the
   store may forget you within hours. The window closes by itself once you are signed in. Only Prime Gaming's you close yourself.
4. **Allow notifications.** macOS asks after your first sign-in or claim. Choose Allow, or FGCD can't tell you when a game
   needs you. Its menu says so if they are off.
5. **Turn on Start at login** in the gift box's menu, so that FGCD keeps going after a restart.

That's it! You can close the window. FGCD waits about 30 minutes before its first claim, so you have time to sign in. After
that it looks for free games every 6 hours, unless you change that in the window.

Your Mac has to be awake and you have to be logged in to it. A check missed while it sleeps runs soon after it wakes.

**Sign in with your email and password.** "Sign in with Google" doesn't work in FGCD yet. Apple, Facebook, console accounts
and passkeys are not tested either. No password yet? "Forgot password" on the store's page is a way to get one.

**The menu** also has Claim now, the result of the last run, Claim automatically, which you can turn off for a while, and Open
store, which lets you look around in a store with FGCD's sign-in. If you quit while FGCD claims, it finishes that run first.

### What to know about a store

- **Epic Games:** FGCD usually claims one game at a check, because Epic asks for more captchas when claims come close
  together. Claim now takes them all.
- **Prime Gaming** needs Amazon Prime. No Epic account? Untick Epic under Prime Gaming in the window.
- **IndieGala:** signing in also turns on its daily Wheel of Fortune. You can untick it in the window.

### When a game needs you

- **A captcha:** FGCD never solves one for you. Epic's often goes away by itself, so FGCD waits for that and tries again
  later. If the game still needs you, it gets its own item in the menu. Choose it, solve the captcha, and FGCD does the rest.
- **A store signed you out:** FGCD tells you, and the menu shows which store. Choose Sign in there again.
- **Prime Gaming games for Epic:** Amazon has to know your Epic account first. If it doesn't, FGCD's menu has "Link your Epic
  account at Amazon". Click "Get game" on the page that opens and agree on Epic's page. You only do this once.

FGCD tells you about games that wait for you at most once a day, and only while you are at the computer.

## Good to know

- **It uses your own accounts, at your own risk.** Some stores may not like claims made by a program. FGCD goes slowly and
  doesn't disguise itself, but read a store's rules if you aren't sure.
- **It never buys anything.** It only places orders that cost nothing. If a checkout shows a price, it stops.
- **It never sees your passwords.** You type them into the store's own page.
- **Nothing is sent to anyone else.** FGCD talks to the stores you use and, once there are releases, to GitHub to look for a new
  version. There are no statistics and no account with FGCD.

### What FGCD keeps on your Mac

| Folder in your Library | What is in it |
|---|---|
| `Application Support/io.github.leow427.fgcd` | your settings, the claimed games and a log of the claims |
| `WebKit/io.github.leow427.fgcd`, `Caches/io.github.leow427.fgcd` and what starts with that name in `HTTPStorages` | your sign-ins to the stores, and copies of their pages |
| `LaunchAgents/io.github.leow427.fgcd.plist` | only with Start at login |

### Remove it

1. Turn off Start at login in FGCD's menu, then choose Quit.
2. Move the app to the Trash.
3. To delete your settings and sign-ins too, open Finder, choose Go > Go to Folder, enter `~/Library` and delete the files
   and folders above.

The games stay in your store accounts.

## Based on Free Game Claimer

FGCD is a port of [Free Game Claimer](https://github.com/spin311/epic-free-games-claim) by spin311, a browser extension for
Chrome and Firefox. The store logic is theirs and runs unchanged: FGCD plays the browser around it. If FGCD is useful to you,
[sponsor the original author](https://github.com/sponsors/spin311)!

The extension's source is in `upstream/` as a git submodule, pinned to the version FGCD was last checked against.
[docs/claiming.md](docs/claiming.md#taking-a-new-upstream-version) says how to take a new one.

## Build

Needs Rust and Node.js 22. The extension's scripts are bundled by npm, and `cargo build` fails until the bundle is there.

```bash
git clone --recurse-submodules <this repo>
npm ci && npm run bundle          # builds dist/ from upstream/ and page/; again after changing either
cargo run                         # the tray app and its window
cargo run -- claim [--dry-run] [URL]
cargo run -- signin epic          # or steam, gog, indiegala, prime
cargo run -- log                  # claim attempts and their captcha rate
npx tauri build                   # macOS: the .app and a .dmg in target/release/bundle/
```

[docs/claiming.md](docs/claiming.md) says how runs work and how to try a build without touching your session.
[docs/plan.md](docs/plan.md) has the decisions and what is tested.

## License

[GPL-3.0](LICENSE), the same as the extension it is derived from. FGCD also contains other people's open source code, mostly
under the MIT and Apache 2.0 licenses. `Cargo.lock` and `package-lock.json` list all of it.
