#!/bin/sh
# FGCD saves the list of claimed games in Downloads, and looks up in this file where that is.
mkdir -p "$HOME/Downloads" "$XDG_CONFIG_HOME"
echo 'XDG_DOWNLOAD_DIR="$HOME/Downloads"' > "$XDG_CONFIG_HOME/user-dirs.dirs"
# services.d/app/kill ends it.
exec /usr/bin/fgcd
