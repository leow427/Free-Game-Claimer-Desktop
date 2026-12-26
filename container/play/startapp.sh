#!/bin/sh
# In place of FGCD: the fake store's cases, played on this desktop by the image's own program. container/play.sh reads the end.
cd /fgcd || exit 1
# One word on each line, so that a case's name may have spaces.
IFS='
'
# shellcheck disable=SC2086
CI=1 node fake-store/run.mjs --app /usr/bin/fgcd $PLAY
echo "played, exit code $?"
