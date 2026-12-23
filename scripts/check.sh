#!/bin/bash
# What must pass before a commit: the bundle, the tests and clippy. It installs nothing.
# It never runs cargo build. That replaces target/debug/fgcd, which the owner may be running the app from, and the app's
# next claim run would then start the unfinished build with the real accounts.
set -euo pipefail
cd "$(dirname "$0")/.."

stop() {
    echo "check.sh: $1" >&2
    exit 1
}

[ -d node_modules ] || stop "node_modules is missing. Run: npm ci"
[ -f upstream/wxt-dev-wxt/package.json ] || stop "upstream/wxt-dev-wxt is missing. Run: git submodule update --init upstream"
[ ! -e tests ] || stop "cargo test builds target/debug/fgcd for tests in tests/. Put them in src/ instead."
# Only this platform's crates: the others' are not downloaded.
host=$(rustc -vV | sed -n 's/^host: //p')
cargo fetch --quiet --locked --offline --target "$host" || stop "A crate is missing or Cargo.lock is out of date. Run: cargo fetch"

before=$(bash .claude/hooks/fingerprint.sh .)
# Shows warnings, errors and failed tests only.
export CARGO_TERM_QUIET=true
npm run --silent bundle
cargo test --offline
cargo clippy --all-targets --offline -- -D warnings
[ "$(bash .claude/hooks/fingerprint.sh .)" = "$before" ] || stop "The code changed while the checks ran, so they do not count. Run them again."
# The Stop hook looks for the fingerprint.
echo "All checks passed for $before."
