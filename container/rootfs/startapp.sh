#!/bin/sh
# FGCD, until the container stops. A claim that is going on then gets a minute to finish: cut off, it would lose its game's
# place until the next run. webview.lock is held by whatever has a store page open.

stop() {
    kill "$fgcd" 2> /dev/null
    # Nobody is at a sign-in window any more.
    pkill -f '^/usr/bin/fgcd (signin|open) '
    flock --timeout 60 "$XDG_DATA_HOME/io.github.leow427.fgcd/webview.lock" true
    exit 0
}
trap stop TERM

/usr/bin/fgcd &
fgcd=$!
wait "$fgcd"
