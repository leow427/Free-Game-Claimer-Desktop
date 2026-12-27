#!/bin/bash
# Plays the fake store (docs/claiming.md) in the image, on its own desktop: container/play.sh <image of the target "play">
# [what run.mjs takes, such as --part 1/3]. Nothing shows on this computer, and the container has no network. Logs and pictures
# of failed cases, and pictures of what a user sees, end up in target/container-play.
set -euo pipefail
image=${1:?which image}
shift
name=lootnap-play-$$
to=$(cd "$(dirname "$0")/.." && pwd)/target/container-play
trap 'docker rm -f "$name" > /dev/null 2>&1' EXIT
docker run --name "$name" --network none --cap-add NET_ADMIN -e WEB_AUTHENTICATION_PASSWORD=nobody-looks-here -e "PLAY=$(printf '%s\n' "$@")" "$image" |
    tee /dev/stderr | grep "played, exit code 0$" > /dev/null && code=0 || code=1
mkdir -p "$to"
for made in fake-store-failed fake-store-pictures; do docker cp -q "$name:/lootnap/target/$made" "$to" 2> /dev/null || true; done
exit "$code"
