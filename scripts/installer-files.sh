#!/bin/bash
# Puts the installers for Windows and Linux into target/release-files/, from a run of the Installers workflow. It publishes
# nothing; docs/releasing.md says what comes before and after.
#
#   bash scripts/installer-files.sh <run id>
set -euo pipefail
cd "$(dirname "$0")/.."

stop() {
    echo "installer-files.sh: $1" >&2
    exit 1
}

run=${1:-}
[ -n "$run" ] || stop "Which run? See: gh run list --workflow installers.yml --event workflow_dispatch"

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
# An earlier run's, whose signatures are not for the files of this one. If this one stops halfway, there is nothing to publish.
rm -f "$files/latest.json" "$files/Lootnap_$version"[._]*
# GitHub changes a file's name when it has spaces.
setup=$files/Lootnap_${version}_x64-setup.exe
deb=$files/Lootnap_${version}_amd64.deb
arm_deb=$files/Lootnap_${version}_arm64.deb
cp "$downloads/installer-Windows/Lootnap_${version}_x64-setup.exe" "$setup"
cp "$downloads/installer-Linux/Lootnap_${version}_amd64.deb" "$deb"
cp "$downloads/installer-Linux-arm64/Lootnap_${version}_arm64.deb" "$arm_deb"

echo "Ready in $files, nothing is published:"
ls -lh "$setup" "$deb" "$arm_deb"
