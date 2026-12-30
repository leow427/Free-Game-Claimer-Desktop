#!/bin/sh
# In place of Lootnap: the fake store's cases, played on this desktop by the image's own program. container/play.sh reads the end.
cd /lootnap || exit 1
# The screen of another computer (fake-store/app.mjs). This desktop is the server's, which shows its page every window on it.
Xvfb :9 -screen 0 1280x900x24 &
# Its window manager, without which no window can be put away there. Ubuntu's own: the base's lets every window fill the screen.
(until DISPLAY=:9 xprop -root > /dev/null 2>&1; do sleep 0.1; done; DISPLAY=:9 /usr/bin/openbox) &
# One word on each line, so that a case's name may have spaces.
IFS='
'
# shellcheck disable=SC2086
CI=1 node fake-store/run.mjs --app /usr/bin/lootnap $PLAY
echo "played, exit code $?"
