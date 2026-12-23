#!/bin/bash
# Makes the files of a release in target/release-files/: the signed and notarized .dmg, the same app as an update for
# installed copies, and latest.json, which tells them about it. It publishes nothing; docs/releasing.md says what comes
# before and after. It asks for the update key's password.
set -euo pipefail
cd "$(dirname "$0")/.."

stop() {
    echo "release-files.sh: $1" >&2
    exit 1
}

key=$HOME/.tauri/fgcd.key
version=$(cargo pkgid --offline | sed 's/.*[#@]//')
[ -z "$(git status --porcelain)" ] || stop "Commit everything first, so that the release is what the tag says."
[ -f "$key" ] || stop "The update key is missing: $key"
[ -s "$key.pub" ] || stop "The public half of the update key is missing: $key.pub"
[ "$(node -p 'require("./tauri.conf.json").plugins.updater.pubkey')" = "$(cat "$key.pub")" ] || stop "$key is not the key whose public half is in tauri.conf.json, so no installed copy would take the update."
# Before the long part. Only the owner's keychain has it: xcrun notarytool store-credentials fgcd-notary
xcrun notarytool history --keychain-profile fgcd-notary >/dev/null || stop "Apple's notary service does not answer to the profile fgcd-notary."
bash scripts/check.sh

APPLE_SIGNING_IDENTITY="Developer ID Application" TAURI_SIGNING_PRIVATE_KEY=$key npx tauri build \
    --target universal-apple-darwin --config '{"bundle":{"createUpdaterArtifacts":true}}'

built=target/universal-apple-darwin/release/bundle
files=target/release-files
mkdir -p "$files"
# GitHub changes a file's name when it has spaces.
dmg=$files/FGCD_$version.dmg
update=$files/FGCD_$version.app.tar.gz
cp "$built/dmg/Free Game Claimer Desktop_${version}_universal.dmg" "$dmg"
cp "$built/macos/Free Game Claimer Desktop.app.tar.gz" "$update"

# Apple's ticket covers the app inside too, which is also the one in the update. A refusal ends this at the stapler.
xcrun notarytool submit "$dmg" --keychain-profile fgcd-notary --wait
xcrun stapler staple "$dmg"
spctl --assess --type open --context context:primary-signature "$dmg"

node - "$version" "$built/macos/Free Game Claimer Desktop.app.tar.gz.sig" >"$files/latest.json" <<'EOF'
const [version, signature] = process.argv.slice(2);
const update = {
    signature: require("fs").readFileSync(signature, "utf8"),
    url: `https://github.com/leow427/Free-Game-Claimer-Desktop/releases/download/v${version}/FGCD_${version}.app.tar.gz`,
};
console.log(JSON.stringify({ version, platforms: { "darwin-aarch64": update, "darwin-x86_64": update } }, null, 2));
EOF

echo "Ready in $files, nothing is published:"
ls -lh "$dmg" "$update" "$files/latest.json"
