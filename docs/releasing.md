# Releases and updates

The macOS app is made on the owner's Mac, because the two keys it needs are there and nowhere else. The installers for Windows
and Linux are built by GitHub. Every release needs the owner's word (AGENTS.md).

## How an installed Lootnap updates itself

- The tray looks once a day, first soon after it starts, by running `lootnap update` as a process of its own. It does so only
  while no claim run and no window of Lootnap's is open, and no claim run starts meanwhile. Without an answer or a whole
  download, as right after waking, or when Lootnap was quit meanwhile, it tries again an hour later. The look-up and the download have
  25 minutes. What puts the new version in place is not ended halfway; each step of it that may wait for something has 5.
- `lootnap update` reads `latest.json` from the newest release on GitHub. A higher version is downloaded, its signature checked,
  and put in place. The tray then ends and starts the new version, without a window, and says so if that one ends at once. If Lootnap
  was quit and opened again during the update, the old tray does not hear that it is done. It names its own version with each look
  (`lootnap update --from <version>`), so the next one tells it, and it makes way then.
- How the new version takes its place is each system's own (`src/update/`):
  - **macOS:** the app is exchanged in one step. A copy of the old one waits beside it, as `.<name>.app.old`, and comes back if the
    new one does not start.
  - **Windows:** the new installer runs unseen, into the folder Lootnap is in. Since it would end a running Lootnap to write over it, the
    running program is first renamed to `lootnap-old.exe`, which the new version removes, and a copy takes its name. If the installer
    fails, or what it installed does not start, the old program gets its name back. An update that is cut off, as by a power cut,
    can leave no `lootnap.exe` that starts: starting `lootnap-old.exe` in Lootnap's folder then puts it right.
  - **Linux:** the package's files belong to root, and Lootnap never asks for a password. So the new `.deb` is unpacked into
    `versions/<version>` in Lootnap's data folder, and `/usr/bin/lootnap` hands over to the newest version there whenever it starts. A
    newer package installed by hand wins over it. `apt` goes on naming the version it installed itself.
  - **In the container for servers** it is the same as on Linux, except that the container starts Lootnap again. The image around it stays
    as it is, so a release that needs a newer one has to say so ([container.md](container.md#7-lootnap-updates-itself)).
  - The new version has to answer `lootnap version` within 30 s, or the old one stays. So every version has to know that command.
- Only a file signed with the update key gets installed. The signature also holds the version, so that nobody who can answer in
  GitHub's place can pass off an old release as a new one.
- Where Lootnap may not replace itself, such as on the disk image it came on, it says once a day that there is a new version. It
  never asks for an administrator's password. On Linux a new version that needs a library this computer does not have ends the
  same way, and has to be installed by hand.
- A development build is in no app or installer and does not look. `attempts.jsonl` has `updated` and `update_failed`.
- The stores' sign-ins, the settings and the log are not in the app, so an update leaves them alone.
- **From 0.1.1 and older,** from before the new name, an update also brings the new name. Those look for a
  program called `fgcd` in what they have installed, so every package holds a small one that starts `lootnap`
  (`src/bin/fgcd.rs`). At its first start Lootnap then moves the old data and Start at login to its own name (`src/old_name.rs`), and
  on Windows the installer renames the shortcuts. Without these an old copy takes no update, or its user is signed out. They can go once
  nobody has 0.1.1 any more ([plan.md](plan.md#renamed-to-lootnap-dec-27-2026)).
- `.github/workflows/updates.yml` has an installed Lootnap update itself on all three systems (`scripts/try-update.mjs`), for pull
  requests that change how it does so, and by hand. It uses a key and a server of its own, never the real ones. Three of its runs start
  from 0.1.1, built from its tag, and two update the container, on Intel and on ARM.

## The two keys, set up once by the owner

Both are set up since Dec 23 2026, and still have the app's name from then: nobody else sees them. On a new Mac, do the first step again and copy `fgcd.key` and `fgcd.key.pub` from the backup to
`~/.tauri/`. Never make a new update key: installed copies would refuse every later update.

1. **Apple's notary service.** It asks for the Apple ID, an app-specific password and the team ID, and keeps them in the
   keychain. Name the profile `fgcd-notary`.

   ```bash
   xcrun notarytool store-credentials
   ```

2. **The update key.** It asks for a new password. The public half goes into `tauri.conf.json` under
   `plugins.updater.pubkey`.

   ```bash
   npx tauri signer generate -w ~/.tauri/fgcd.key
   ```

   **Keep a copy of `fgcd.key` and its password somewhere safe.** Installed copies take updates signed with this key only: without
   it everyone has to download Lootnap again by hand. It never goes into git.

## Making a release

1. By a pull request: raise `version` in `Cargo.toml`, write `docs/release-notes/<version>.md`, which people read on the
   release's page, and put its number and a few lines for the window's "What's new" card in `page/whats-new.ts`. The tests fail
   while that has another version's.
2. On the newest `main`, have GitHub build the installers for Windows and Linux, and wait for the run:

   ```bash
   gh workflow run installers.yml
   ```

3. From the same commit, with everything committed, make the files of the release:

   ```bash
   bash scripts/release-files.sh <run id>
   ```

   It gets the installers from that run, and refuses one of another commit or one that a pull request started. It asks for the
   update key's password, runs the checks, builds for Apple silicon and Intel, signs, has Apple notarize the disk image, and
   puts the .dmg, the macOS update, the three installers and `latest.json` into `target/release-files/`. It publishes nothing.
4. Open the .dmg and try the app, and try both installers.
5. Publish the six files. Installed copies find the release within a day, so this is the step that cannot be taken back.
   A draft or a pre-release is not offered to them.

   ```bash
   gh release create v<version> target/release-files/Lootnap_<version>* target/release-files/latest.json \
       --target "$(git rev-parse HEAD)" --title "Lootnap <version>" --notes-file docs/release-notes/<version>.md
   ```

6. Read what `site/index.html` says under "Download the beta" about each system, and the steps in `site/docker.html`, and change it if this release needs
   something else or has been tested more. Then put it online: `cf deploy ./site`. The download links and the version come
   from GitHub by themselves.

Installed copies read the release without signing in to GitHub, so updates work only once the repository is public.

## The installers for Windows and Linux

`.github/workflows/installers.yml` builds them on their own systems, for pull requests that change how they are packed and by
hand. It publishes nothing. To get them:

```bash
gh workflow run installers.yml     # for the newest main; then wait for the run
gh run download <run id>           # installer-Windows, installer-Linux and installer-Linux-arm64, kept for 7 days
```

- **Windows:** a `-setup.exe` made with NSIS. It installs for this user only, without an administrator, into
  `%LOCALAPPDATA%\Lootnap`, and fetches WebView2 if it is missing, which it is not on Windows 11. Removing Lootnap in
  Windows' settings also removes Start at login (`scripts/windows-installer.nsh`). The settings and sign-ins stay unless the user ticks
  "Delete the application data".
- **Linux:** a `.deb`, built on Ubuntu 22.04, since a program built on a newer system does not start on an older one. It is meant
  for Ubuntu 22.04 and newer and Debian 12 and newer, but only Ubuntu 24.04 was tried. `sudo apt remove lootnap`
  removes it. The one for ARM (`_arm64.deb`) is there for the updates of containers on ARM servers, and the website does not offer it: nobody has
  tried it on a desktop. The App Center installs it but does not list it: a metainfo file in the package did not change that. The settings, the
  sign-ins, versions that came as an update and Start at login's file stay.
- **Neither is signed for its system.** (The update key's signature is only for installed copies.) Windows shows "Windows protected your PC" for a program it does not know, and the user has to choose More
  info > Run anyway. Where Smart App Control is on, Windows 11 blocks a program without a certificate and allows no exception.
  Ubuntu's App Center calls every `.deb` from outside "Potentially unsafe", warns once more and asks for an administrator's
  password. A signature would not change that on Linux, so there is none (the owner, Dec 24 2026).
- **Both update themselves,** see above. A newer installer can also go over the old one by hand. On Windows it first
  offers to remove the old version, which is chosen beforehand, and shows the same tick for the data. Settings, sign-ins and Start
  at login stay, unless the user ticks it. On Linux a running Lootnap sees that it was replaced and starts the new version by itself,
  as after an update on macOS.
- **Trying one without touching a real Lootnap:** never let the installer start the app at its end, since only a start with
  `LOOTNAP_DATA_DIR` set has settings and sign-ins of its own there ([claiming.md](claiming.md)).
- **A trial build for Windows without GitHub:** Ubuntu makes one with `gcc-mingw-w64-x86-64`, `nsis` and
  `rustup target add x86_64-pc-windows-gnu`: bundle on a computer with Node 22, then
  `npx tauri build --target x86_64-pc-windows-gnu --bundles nsis`. Only for a test: the one to give out is GitHub's.

### A certificate for Windows, for free

The first release for Windows goes out without one. After that it has to cost nothing and stay simple (the owner, Dec 24 2026).
What there is, read on Dec 24 2026 and not tried:

- **[SignPath Foundation](https://signpath.org/terms)** signs open source programs for free, in its own name. It takes only
  programs that are "already released in the form that should be signed" and wants "a certain verifiable reputation", so
  a new project may be refused. The steps:
  1. Publish a release with the Windows installer in it.
  2. Ask beforehand about the extension's code in `upstream/`: they want the team to maintain all the source code it signs.
  3. Turn on two-factor sign-in at GitHub, and add the "Code signing policy" they ask for to the README.
  4. [Apply](https://signpath.org/apply).
  5. Once accepted, have `installers.yml` send both files there. `lootnap.exe` has to be signed before it is packed, since
     SignPath's documentation names no way to sign inside an NSIS installer: `npx tauri build --no-bundle`, sign,
     `npx tauri bundle --no-binary-patching`, sign the installer. Without that flag Tauri changes `lootnap.exe` as it packs it and
     breaks its signature. The uninstaller stays unsigned. Each release is approved by hand on their site, twice.
- **The Microsoft Store** signs for free as well, but only MSIX packages. Tauri makes none, Start at login would have to be built
  anew for it, and Microsoft reviews every version.
- **If neither works out,** the cheapest certificate found is Certum's for open source programs, 49 € for the one without a card.

A certificate does not end the "Windows protected your PC" at once: Windows also wants to have seen a program often enough.
