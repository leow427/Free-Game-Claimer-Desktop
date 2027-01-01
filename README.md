# Lootnap

Lootnap claims free games for you from Epic Games, Steam, GOG, IndieGala and Prime Gaming, and free assets from Fab. It sits
in the menu bar of your Mac, or beside the clock on Windows and Linux, and works in the background. It needs no browser
extension and no open browser, so it's also for people who use Safari. It can also run on
[a server at home](#on-a-server-at-home-with-docker), which you then see and control from your computer.

<img src="docs/images/free-games.png" width="300" alt="Lootnap's window with this week's free games">

**Status: early.** Lootnap has claimed games on Epic, GOG, IndieGala and Prime Gaming and a free add-on on Steam.
[docs/todo.md](docs/todo.md) says what is missing.

## Install

Get the file for your computer from the [newest release](https://github.com/leow427/Lootnap/releases/latest).
It's free, and Lootnap updates itself from then on. Its window then tells you what's new.

**Do you have version 0.1.1 or older?** The app had another name then. You don't have to do anything: it becomes
Lootnap with its next update and keeps your settings and sign-ins. macOS then asks once more about notifications. On Ubuntu the
list of apps shows the old name until you install the new `.deb` yourself.

**Mac** (macOS 14 or newer, Apple silicon or Intel): open the `.dmg` and drag Lootnap into your Applications folder.

The versions for **Windows and Linux are early test versions**. So far Lootnap has claimed a free add-on on Steam on each of them. On
Windows it has also claimed a game on Epic and a Prime Gaming game for GOG, both by itself, and in Docker, which is Linux too, it has done
the same. Everything else hasn't been tested there with a real claim. If you try one,
[let me know how it went](https://github.com/leow427/Lootnap/issues)!

**Windows 11:** open the file that ends in `-setup.exe`. Windows will say "Windows protected your PC", because Lootnap has no
certificate yet. Choose **More info**, then **Run anyway**. Your browser may ask if you want to keep the file too. If there is no
Run anyway, Smart App Control is probably on. It blocks every app without a certificate, so Lootnap won't run on that PC for now.

**Ubuntu 24.04:** open the `.deb` with the App Center. It says "Potentially unsafe", as it does for every app from outside its store,
and asks for your password. Or run this in the folder you downloaded it to:

```bash
sudo apt install ./Lootnap_*_amd64.deb
```

Only get Lootnap from this page. If you'd rather not trust a download, you can [build it yourself](#build).

On Linux the gift box needs a desktop that shows such icons, as Ubuntu's does. GNOME on Fedora or Debian needs the extension
AppIndicator for it. Without the gift box, start Lootnap again to get its window back. Quit is only in the gift box's menu.

### On a server at home, with Docker

Lootnap also runs in a container on a home server or NAS, with an Intel, AMD or 64-bit ARM processor and about 1 GB of free memory. You use
it through a page in your browser. **This is new:** it has claimed its first real games by itself, on Epic, on GOG and at Prime Gaming.

1. Save [compose.yaml](container/compose.yaml) in an empty folder on the server. Open it and set a password and your time zone.
2. Run `docker compose up -d` in that folder. The first time it builds Lootnap, which takes a while and needs 2 GB of free memory and
   about 10 GB of disk.
3. Open `https://<your server's address>:5800`. Your browser warns you, because the certificate is the container's own. Go on, and
   sign in with the name `lootnap` and your password. If there is no page, `docker compose logs` says why.
4. Choose Sign in next to each store you use. The store's window slides into the page and goes away once you're signed in. Then you can close
   the page. It fits a phone's screen too, but hasn't been tried on a real phone yet.

A server's screen is never looked at, so let Lootnap write to you: `LOOTNAP_NOTIFY_URLS` in `compose.yaml` takes addresses for ntfy, Discord,
Telegram, email and [many more](https://github.com/caronc/apprise/wiki). When a captcha waits, open
the page and choose Try again: the store's window slides in.

**To meet few captchas:**

- Run it at home, on the connection you use the stores with, and not through a VPN. On a rented server it may work, at your own risk.
- Use Lootnap in one place only. If it also runs on your computer, [connect it to the server](#see-your-server-from-your-computer), or turn off
  the same stores there.
- Leave the claiming to Lootnap. It keeps Epic's claims hours apart; Claim now takes all games at once, and Epic then asks for captchas.
- Set your own time zone, and tick "Remember me" when you sign in, if you see it.

**Keep the page inside your home network.** Whoever gets in is signed in to your stores. The same goes for the folder `data`, so
leave it out of backups that others can read.

**Lootnap updates itself there too,** once a day if there is a new version, and your sign-ins stay. What it can't update is the image around it,
with the browser engine that opens the stores. So build that anew every month or two, and when Lootnap says that it couldn't install a new
version or its page only ever says that it is starting: `docker compose build --pull --no-cache && docker compose up -d`. If you set yours
up before Dec 30 2026, do it once now: that one doesn't update itself yet.

#### See your server from your computer

Lootnap on your Mac or PC can show your server and control it. It then **claims nothing itself**, not even while the server is off.

Both need Lootnap 0.4.0 or newer. If you set up the server before Dec 30 2026, build it anew first, as above.

1. On the server's page, choose Settings and **Add a computer**, and copy the link. It works once and for ten minutes.
2. In Lootnap on your computer, choose Settings and **Use a Lootnap server**, and paste it.

Lootnap looks as before, but its window and the gift box's menu now show and control your server. **Wide layout** at the end of Settings shows
it as a browser does. If the server doesn't answer, the menu says so, and after half a day you get a notification. Away from home it works as
far as the server's address does, with Tailscale for example.

To go back, choose **Disconnect** beside your server at the end of Settings, or in the menu while the server doesn't answer. Is a computer lost
or sold? Choose Remove next to it on the server's page. **This is new** and has only been used with one Mac and one server so far.

## Use

1. **Open Lootnap.** Its window shows your settings, this week's free games and what was claimed. Lootnap itself is the gift box in
   the menu bar, or beside the clock. Click it for the menu. On Windows it may be behind the ^ arrow: a click opens the window
   and a right click the menu.
2. **Pick your stores.** Epic and Steam are already on. Tick the box of any other store you use.
3. **Sign in to each store once.** Choose Sign in next to the store and use the window that opens. If you see "Remember me"
   ("Keep me signed in" at Amazon), tick it, or the store may forget you within hours. The window closes by itself once you are signed in.
4. **Allow notifications.** Only macOS asks for this, after your first sign-in or claim. Choose Allow, or Lootnap can't tell you when a game
   needs you. Its menu says so if they are off.

That's it! You can close the window. Lootnap waits about 30 minutes before its first claim, so you have time to sign in. After
that it looks for free games every 6 hours, unless you change that in the window.

Lootnap also starts when you log in, so it keeps going after a restart. macOS may tell you that it can run in the background. If you
don't want that, turn off Start at login in the window or in the gift box's menu.

Your computer has to be awake and you have to be logged in to it. A check missed while it sleeps runs soon after it wakes.

**Sign in with your email and password,** at Steam with your account name. That lasts longest. "Sign in with Google" opens as well; if it doesn't let you in,
use your password. No password yet? "Forgot password" on the store's page is a way to get one. Apple, Facebook, console accounts and passkeys are not tested.

**At Epic, don't use Google.** Your email and password are the way we recommend, because Epic forgets a sign-in with Google after 8 hours. In Europe, also tick "Remember me"
below the password: on a Mac there, such a sign-in lasted six days and more. Elsewhere Epic has no such box. The one sign-in we have seen without it, on a server, was gone
within 13 hours, and we don't know why yet. Lootnap tells you when you have to sign in again.

If you do use Google, Lootnap tries to sign in through it again by itself when Epic has ended the sign-in, and tells you if it can't. So far that has only worked with a made-up store. It can't work if Epic sends you a code when you sign in, because only you can enter that. Since
0.4.3 Lootnap stops trying when it sees that, so you don't get one code after the other. Leave Epic's two-step sign-in on, though: Epic asks for it before it gives away some of its games.

**If a store signs you out,** Lootnap notices. It asks every store you use whether you're still signed in when you open its window, and each time it claims by
itself, which is every 6 hours unless you change that. Come back to a window you left open, and it asks each store again whose last answer is over an hour
old. While a store is asked, its line says Checking…, not an old Signed in, and No answer lately if the store doesn't answer. If you're signed out, Lootnap
tells you and shows Sign in next to that store.

**The menu** also has Claim now, the result of the last run, Claim automatically, which you can turn off for a while, and Open
store, which lets you look around in a store with Lootnap's sign-in. If you quit while Lootnap claims, it finishes that run first.

### What to know about a store

- **Epic Games:** Lootnap usually claims one game at a check, because Epic asks for more captchas when claims come close
  together. Claim now takes them all.
- **Fab** is Epic's store for things to build games with, such as 3D models and sounds. Lootnap claims the ones that are free for a limited
  time. It's off at first: turn it on under Epic Games in the window, where you also choose the license. Fab wants its license agreement
  accepted once, and **Lootnap accepts it for you** if you haven't yet. Fab uses your Epic account, but you sign in to it separately.
  It's new in Lootnap and hasn't been tried with a real account yet.
- **Prime Gaming** needs Amazon Prime. No Epic account? Untick Epic under Prime Gaming in the window.
- **IndieGala:** sign in with Google, or with your email and password. Google has worked for us, but once its button only brought us back to
  the home page, signed out. If that happens to you, use your password. IndieGala may email you a code when your internet address changes,
  as when a VPN goes on or off. If it refuses you in an ordinary browser too, Lootnap is not the cause. Signing in also turns on its daily Wheel of Fortune. You can untick it in the window.

### When a game needs you

- **A captcha:** Lootnap never solves one for you. Epic's often goes away by itself after a few minutes, so Lootnap waits for that and tries again
  later. Want to solve it right away? Choose Try again in the window, and the store's page comes to the front. If the game still needs you later, it gets
  its own item in the menu. Choose it, solve the captcha, and Lootnap does the rest.
- **A store signed you out:** Lootnap tells you, and the menu shows which store. Choose Sign in there again.
- **Prime Gaming games for Epic:** Amazon has to know your Epic account first. If it doesn't, Lootnap's menu has "Link your Epic
  account at Amazon". Click "Get game" on the page that opens and agree on Epic's page. You only do this once.

Lootnap tells you about games that wait for you at most once a day, and only while you are at the computer.

### When something is wrong

Choose **Report a bug** at the top of the window, or in the gift box's menu. You need no account.

## Good to know

- **It uses your own accounts, at your own risk.** Some stores may not like claims made by a program. Lootnap goes slowly and
  doesn't disguise itself, but read a store's rules if you aren't sure.
- **It never buys anything.** It only places orders that cost nothing. If a checkout shows a price, it stops.
- **It never sees your passwords.** You type them into the store's own page.
- **Lootnap sends nothing to anyone else by itself.** It talks to the stores you use and to GitHub, where it looks for a new version
  once a day, and to your own Lootnap server if you connected one. There are no statistics and no account with Lootnap.
- **A bug report goes only when you send one.** It reaches Lootnap's developer through [Formspree](https://formspree.io), a form
  service that, like any website, sees your IP address. The form shows the whole text first, and it's anonymous unless you add
  your email.

### What Lootnap keeps on your computer

On a Mac:

| Folder in your Library | What is in it |
|---|---|
| `Application Support/io.github.leow427.lootnap` | your settings, the claimed games and a log of the claims |
| `WebKit/io.github.leow427.lootnap`, `Caches/io.github.leow427.lootnap` and what starts with that name in `HTTPStorages` | your sign-ins to the stores, and copies of their pages |
| `LaunchAgents/io.github.leow427.lootnap.plist` | Start at login, while it is on |

On Windows your settings are in `%APPDATA%\io.github.leow427.lootnap` and your sign-ins in `%LOCALAPPDATA%\io.github.leow427.lootnap`.
On Linux both are in `~/.local/share/io.github.leow427.lootnap`, with the newer versions Lootnap has updated itself to, and Start at login
is a file with that name in `~/.config/autostart`.

### Remove it

1. Turn off Start at login in Lootnap's window or menu, then choose Quit in the menu.
2. On a Mac, move the app to the Trash. On Windows, remove it in Settings > Apps.
   On Ubuntu, run `sudo apt remove lootnap`. If there is no such package, install the newest `.deb` first: it
   replaces the one with the old name.
3. To delete your settings and sign-ins too, delete the files and folders above. On a Mac, open Finder, choose Go > Go to
   Folder and enter `~/Library` to find them.

The games stay in your store accounts.

## Based on Free Game Claimer

Lootnap is a port of [Free Game Claimer](https://github.com/spin311/epic-free-games-claim) by spin311, a browser extension for
Chrome and Firefox. The store logic is theirs and runs unchanged: Lootnap plays the browser around it. Lootnap is not the original and not made by
its author, so please report problems with it [here](https://github.com/leow427/Lootnap/issues) and not to them. If it is useful to you,
[sponsor the original author](https://github.com/sponsors/spin311)!

Lootnap follows the extension: what is new there, a store, a setting or a better window, comes to Lootnap too.

The extension's source is in `upstream/` as a git submodule, pinned to the version Lootnap was last checked against.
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

[GPL-3.0](LICENSE), the same as the extension it is derived from. Lootnap also contains other people's open source code, mostly
under the MIT and Apache 2.0 licenses. `Cargo.lock` and `package-lock.json` list all of it.
