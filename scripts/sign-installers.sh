#!/bin/bash
# Signs the installers for Windows and Linux: fetches them from a run of the Installers workflow into target/release-files/,
# lists their checksums there and signs the list with the owner's release key. It publishes nothing; docs/releasing.md says
# what comes before and after. The key may ask for its password.
#
#   bash scripts/sign-installers.sh <run id>
set -euo pipefail
cd "$(dirname "$0")/.."

stop() {
    echo "sign-installers.sh: $1" >&2
    exit 1
}

run=${1:-}
public_key=docs/release-key.asc
[ -n "$run" ] || stop "Which run? See: gh run list --workflow installers.yml --event workflow_dispatch"
command -v gpg >/dev/null || stop "GnuPG is missing. Run: brew install gnupg"
[ -f "$public_key" ] || stop "$public_key is missing. docs/releasing.md says how the release key is made."
[ -z "$(git status --porcelain)" ] || stop "Commit everything first, so that people can get the key that signs."

# Pull requests start the workflow too, also strangers'. Only somebody who may write to the repository starts it by hand.
built=$(gh run view "$run" --json workflowName,event,conclusion,headSha --jq '[.workflowName, .event, .conclusion, .headSha] | join(" ")')
[ "$built" = "Installers workflow_dispatch success $(git rev-parse HEAD)" ] ||
    stop "Run $run is not a finished one that was started by hand for the commit checked out here. It is: $built"

version=$(cargo pkgid --offline | sed 's/.*[#@]//')
downloads=$(mktemp -d)
trap 'rm -rf "$downloads"' EXIT
gh run download "$run" --dir "$downloads"

files=target/release-files
mkdir -p "$files"
# GitHub changes a file's name when it has spaces, and the list has to name the files as they are downloaded.
setup=FGCD_${version}_x64-setup.exe
deb=FGCD_${version}_amd64.deb
cp "$downloads/installer-Windows/Free Game Claimer Desktop_${version}_x64-setup.exe" "$files/$setup"
cp "$downloads/installer-Linux/Free Game Claimer Desktop_${version}_amd64.deb" "$files/$deb"

cd "$files"
# An old one would not fit the new list, should the signing fail.
rm -f SHA256SUMS.asc
shasum -a 256 "$setup" "$deb" >SHA256SUMS
# By its fingerprint, so that no other key signs than the one people check with.
key=$(gpg --batch --show-keys --with-colons "$OLDPWD/$public_key" | awk -F: '$1 == "fpr" { print $10; exit }')
GPG_TTY=$(tty) || true
export GPG_TTY
gpg --local-user "$key" --armor --output SHA256SUMS.asc --detach-sign SHA256SUMS

echo "Ready in $files, nothing is published:"
ls -lh "$setup" "$deb" SHA256SUMS SHA256SUMS.asc
