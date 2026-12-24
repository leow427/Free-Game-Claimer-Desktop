# Releases and updates

The macOS app is made on the owner's Mac, because the two keys it needs are there and nowhere else. The installers for Windows
and Linux are built by GitHub and signed on the same Mac, with a third key. Every release needs the owner's word (AGENTS.md).

## How an installed FGCD updates itself

- The tray looks once a day, first soon after it starts, by running `fgcd update` as a process of its own. It does so only
  while no claim run and no window of FGCD's is open, and no claim run starts meanwhile. Without an answer or a whole
  download, as right after waking, it tries again an hour later. After 25 minutes an update is given up in any case.
- `fgcd update` reads `latest.json` from the newest release on GitHub. A higher version is downloaded, its signature checked,
  and the app exchanged in one step. The tray then ends and starts the new version, without a window. If FGCD was quit and
  opened again during the update, the old tray goes on until its next start, but its claim runs are the new version's.
- Only a file signed with the update key gets installed. The signature also holds the version, so that nobody who can answer in
  GitHub's place can pass off an old release as a new one.
- Where FGCD may not replace itself, such as on the disk image it came on, it says once a day that there is a new version. It
  never asks for an administrator's password.
- A development build is in no app and does not look. `attempts.jsonl` has `updated` and `update_failed`.
- The stores' sign-ins, the settings and the log are not in the app, so an update leaves them alone.

## The keys, set up once by the owner

The first two are set up since Dec 23 2026, the release key is not made yet. On a new Mac, do the first step again and copy
`fgcd.key` and `fgcd.key.pub` from the backup to `~/.tauri/`. Never make a new update key: installed copies would refuse every
later update.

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
   it everyone has to download FGCD again by hand. It never goes into git.

3. **The release key,** a GPG key that signs the installers for Windows and Linux. It has no email address, since everybody can
   read its name. The first command installs GnuPG, the second makes the key and asks for a new password.

   ```bash
   brew install gnupg
   ```

   ```bash
   gpg --quick-gen-key "Free Game Claimer Desktop releases" ed25519 sign never
   ```

   Its public half goes into the repository, by a pull request:

   ```bash
   gpg --armor --export "Free Game Claimer Desktop releases" > docs/release-key.asc
   ```

   The secret half goes to the backup of the update key, never into git. Move this file there and leave no copy:

   ```bash
   gpg --armor --output ~/fgcd-release-key-secret.asc --export-secret-keys "Free Game Claimer Desktop releases"
   ```

   A lost release key can be replaced, unlike the update key: no installed copy depends on it, but people have to import the new one.

## Making a release

1. Raise `version` in `Cargo.toml` by a pull request.
2. On `main`, with everything committed:

   ```bash
   bash scripts/release-files.sh
   ```

   It runs the checks, builds for Apple silicon and Intel, signs, has Apple notarize the disk image, and puts the .dmg, the
   update and `latest.json` into `target/release-files/`. It publishes nothing.
3. Open the .dmg and try the app.
4. Publish the three files as the release `v<version>`. Installed copies find it within a day, so this is the step that cannot be
   taken back. A draft or a pre-release is not offered to them.

Installed copies read the release without signing in to GitHub, so updates work only once the repository is public.

## The installers for Windows and Linux

`.github/workflows/installers.yml` builds both on their own systems, for pull requests that change how they are packed and by
hand. It publishes nothing. To get them:

```bash
gh workflow run installers.yml     # for the newest main; then wait for the run
gh run download <run id>           # installer-Windows and installer-Linux, kept for 7 days
```

- **Windows:** a `-setup.exe` made with NSIS. It installs for this user only, without an administrator, into
  `%LOCALAPPDATA%\Free Game Claimer Desktop`, and fetches WebView2 if it is missing, which it is not on Windows 11. Removing FGCD in
  Windows' settings also removes Start at login (`scripts/windows-installer.nsh`). The settings and sign-ins stay unless the user ticks
  "Delete the application data".
- **Linux:** a `.deb`, built on Ubuntu 22.04, since a program built on a newer system does not start on an older one. It is meant
  for Ubuntu 22.04 and newer and Debian 12 and newer, but only Ubuntu 24.04 was tried. `sudo apt remove free-game-claimer-desktop`
  removes it. The App Center installs it but does not list it: a metainfo file in the package did not change that. The settings, the
  sign-ins and Start at login's file stay.
- **Windows and Ubuntu warn about both,** also when their checksums are signed (below), which neither system looks at. Windows shows
  "Windows protected your PC" for a program it does not know, and the user has to choose More info > Run anyway. Where Smart App
  Control is on, Windows 11 blocks a program without a certificate and offers no way around it. Ubuntu's App Center calls every
  `.deb` from outside "Potentially unsafe", warns once more and asks for an administrator's password.
- **Neither updates itself.** `fgcd update` is for the macOS app only. A newer installer goes over the old one. On Windows it first
  offers to remove the old version, which is chosen beforehand, and shows the same tick for the data. Settings, sign-ins and Start
  at login stay, unless the user ticks it. On Linux a running FGCD sees that it was replaced and starts the new version by itself,
  as after an update on macOS.
- **Trying one without touching a real FGCD:** never let the installer start the app at its end, since only a start with
  `FGCD_DATA_DIR` set has settings and sign-ins of its own there ([claiming.md](claiming.md)).
- **A trial build for Windows without GitHub:** Ubuntu makes one with `gcc-mingw-w64-x86-64`, `nsis` and
  `rustup target add x86_64-pc-windows-gnu`: bundle on a computer with Node 22, then
  `npx tauri build --target x86_64-pc-windows-gnu --bundles nsis`. Only for a test: the one to give out is GitHub's.

### Signing them

Linux has no certificates for programs. What people expect there is a list of checksums, signed with a key they can get. It covers
the Windows installer too.

1. On the commit of the release, start a build by hand and wait for it. The script takes no other: a pull request starts the
   workflow as well, also a stranger's.

   ```bash
   gh workflow run installers.yml
   ```

2. Sign what it built:

   ```bash
   bash scripts/sign-installers.sh <run id>
   ```

   It puts both installers, `SHA256SUMS` and `SHA256SUMS.asc` into `target/release-files/` and publishes nothing.
3. Publish the four files with the others of the release, and this in its notes:

   ```bash
   curl -LO https://raw.githubusercontent.com/leow427/Free-Game-Claimer-Desktop/main/docs/release-key.asc
   gpg --import release-key.asc
   gpg --verify SHA256SUMS.asc SHA256SUMS
   sha256sum --check --ignore-missing SHA256SUMS
   ```

   "Good signature" and "OK" mean that the file is the one the owner signed. gpg also warns that the key is not certified, which
   is so for every key one has not certified oneself.

The key and the files come from the same place, so whoever took over the GitHub account could exchange both. The key's fingerprint
on a site of the owner's own would show that.

### A certificate for Windows, for free

It has to cost nothing and stay simple (the owner, Dec 24 2026). That rules out Azure Artifact Signing and every certificate one
buys. What is left, read on Dec 24 2026 and not tried:

- **[SignPath Foundation](https://signpath.org/terms)** signs open source programs for free, in its own name. It takes only
  programs that are "already released in the form that should be signed" and wants "a certain verifiable reputation", so **the first
  release for Windows goes out without a certificate** and a new project may be refused. The steps:
  1. Publish a release with the Windows installer in it.
  2. Ask beforehand about the extension's code in `upstream/`: they want the team to maintain all the source code it signs.
  3. Turn on two-factor sign-in at GitHub, and add the "Code signing policy" they ask for to the README.
  4. [Apply](https://signpath.org/apply).
  5. Once accepted, have `installers.yml` send both files there. `fgcd.exe` has to be signed before it is packed, since
     SignPath's documentation names no way to sign inside an NSIS installer: `npx tauri build --no-bundle`, sign,
     `npx tauri bundle --no-binary-patching`, sign the installer. Without that flag Tauri changes `fgcd.exe` as it packs it and
     breaks its signature. The uninstaller stays unsigned. Each release is approved by hand on their site, twice.
- **The Microsoft Store** signs for free as well, but only MSIX packages. Tauri makes none, Start at login would have to be built
  anew for it, and Microsoft reviews every version. Only if SignPath says no.

A certificate does not end the "Windows protected your PC" at once: Windows also wants to have seen a program often enough.
