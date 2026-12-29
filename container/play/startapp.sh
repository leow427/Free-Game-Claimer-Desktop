#!/bin/sh
# In place of Lootnap: the fake store's cases, played on this desktop by the image's own program. container/play.sh reads the end.
cd /lootnap || exit 1
# The screen of another computer (fake-store/app.mjs). This desktop is the server's, which shows its page every window on it.
Xvfb :9 -screen 0 1280x900x24 &
# One word on each line, so that a case's name may have spaces.
IFS='
'
# shellcheck disable=SC2086
CI=1 node fake-store/run.mjs --app /usr/bin/lootnap $PLAY
echo "played, exit code $?"
