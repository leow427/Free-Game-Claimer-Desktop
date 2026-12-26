#!/bin/sh
# Whoever opens the page has the stores' sign-ins, so the container does not start without a login.

fail() {
    echo "ERROR: $1"
    exit 1
}

# A word the base does not know is neither yes nor no to it, and switches nothing on.
if ! is-bool-val-true "${WEB_AUTHENTICATION:-0}" || ! is-bool-val-true "${SECURE_CONNECTION:-0}"; then
    fail "FGCD's page needs its login and HTTPS. Remove WEB_AUTHENTICATION and SECURE_CONNECTION from your settings."
fi
[ "${VNC_LISTENING_PORT:-5900}" = -1 ] ||
    fail "VNC would lead to FGCD without its login. Remove VNC_LISTENING_PORT from your settings."
[ "${#WEB_AUTHENTICATION_PASSWORD}" -ge 8 ] ||
    fail "Set WEB_AUTHENTICATION_PASSWORD to a password of at least 8 characters. FGCD's page asks for it."
# The base adds the login to this file and never takes one out, so an earlier name would still open the page.
rm -f /config/webauth-htpasswd
