#!/bin/bash
# Makes the files of a release in target/release-files/: the signed and notarized .dmg, the same app as an update for
# installed copies, the installers for Windows and Linux from a run of the Installers workflow, and latest.json, which tells
# installed copies on all three systems about them. It publishes nothing; docs/releasing.md says what comes before and after.
# It asks for the update key's password.
#
#   bash scripts/release-files.sh <run id>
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

files=target/release-files
bash scripts/installer-files.sh "${1:-}"
# GitHub changes a file's name when it has spaces.
dmg=$files/Lootnap_$version.dmg
update=$files/Lootnap_$version.app.tar.gz
setup=$files/Lootnap_${version}_x64-setup.exe
deb=$files/Lootnap_${version}_amd64.deb
arm_deb=$files/Lootnap_${version}_arm64.deb

# Installed copies on Windows and Linux take the installers themselves as their update. First, as it also tries the password,
# which no command gets that runs code of a dependency's, such as its build script. --no: npx fetches nothing by itself.
read -rsp "Password of the update key: " password
echo
for installer in "$setup" "$deb" "$arm_deb"; do
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD=$password \
        npx --no tauri signer sign --private-key-path "$key" --app-version "$version" "$installer" >/dev/null
done

bash scripts/check.sh

npx --no tauri build --no-bundle --target universal-apple-darwin
# Tauri joins the two processors' versions of the main program only (src/bin/fgcd.rs).
lipo -create -output target/universal-apple-darwin/release/fgcd target/{aarch64,x86_64}-apple-darwin/release/fgcd
APPLE_SIGNING_IDENTITY="Developer ID Application" TAURI_SIGNING_PRIVATE_KEY=$key \
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD=$password npx --no tauri bundle \
    --target universal-apple-darwin --config '{"bundle":{"createUpdaterArtifacts":true}}'

built=target/universal-apple-darwin/release/bundle
cp "$built/dmg/Lootnap_${version}_universal.dmg" "$dmg"
cp "$built/macos/Lootnap.app.tar.gz" "$update"

# Apple's ticket covers the app inside too, which is also the one in the update. A refusal ends this at the stapler.
xcrun notarytool submit "$dmg" --keychain-profile fgcd-notary --wait
xcrun stapler staple "$dmg"
spctl --assess --type open --context context:primary-signature "$dmg"

node - "$version" "$built/macos/Lootnap.app.tar.gz.sig" "$setup.sig" "$deb.sig" "$arm_deb.sig" >"$files/latest.json" <<'EOF'
const [version, mac, windows, linux, linuxArm] = process.argv.slice(2);
const update = (file, signature) => ({
    signature: require("fs").readFileSync(signature, "utf8"),
    url: `https://github.com/leow427/Lootnap/releases/download/v${version}/${file}`,
});
const platforms = {
    "darwin-aarch64": update(`Lootnap_${version}.app.tar.gz`, mac),
    "darwin-x86_64": update(`Lootnap_${version}.app.tar.gz`, mac),
    "windows-x86_64": update(`Lootnap_${version}_x64-setup.exe`, windows),
    "linux-x86_64": update(`Lootnap_${version}_amd64.deb`, linux),
    "linux-aarch64": update(`Lootnap_${version}_arm64.deb`, linuxArm),
};
console.log(JSON.stringify({ version, platforms }, null, 2));
EOF
rm "$setup.sig" "$deb.sig" "$arm_deb.sig"

echo "Ready in $files, nothing is published:"
ls -lh "$dmg" "$update" "$setup" "$deb" "$arm_deb" "$files/latest.json"
