#!/bin/bash
# Prints a hash of the code scripts/check.sh checks, in the working tree $1. It goes by content, so a commit does not
# change it. Used by checks.sh here and by scripts/check.sh.
set -euo pipefail
cd "$1"

{
    # Without core.fsmonitor=false git may run a program that the repository's own config names.
    git -c core.fsmonitor=false ls-files -coz --exclude-standard --deduplicate -- \
        src page scripts icons build.rs Cargo.toml Cargo.lock package.json package-lock.json tauri.conf.json Info.plist |
        while IFS= read -r -d '' file; do
            # Git still lists a deleted file until that is staged.
            [ ! -f "$file" ] || printf '%s\0' "$file"
        done | xargs -0 shasum -a 256
    # In an empty upstream/ git would answer for FGCD's own repository.
    if [ -e upstream/.git ]; then git -C upstream rev-parse HEAD; fi
} | LC_ALL=C sort | shasum -a 256 | cut -d ' ' -f 1
