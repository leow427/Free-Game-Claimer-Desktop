#!/bin/bash
# For xvfb-run: a window manager, without which no window is in front of another, and the command in its place.
openbox &
exec "$@"
