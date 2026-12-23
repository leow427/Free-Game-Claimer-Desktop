# Releases and updates

macOS only so far. A release is made on the owner's Mac, because the two keys it needs are there and nowhere else. Every
release needs the owner's word (AGENTS.md).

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

## The two keys, set up once by the owner

Both are set up since Dec 23 2026. On a new Mac, do the first step again and copy `fgcd.key` and `fgcd.key.pub` from the backup to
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
   it everyone has to download FGCD again by hand. It never goes into git.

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
