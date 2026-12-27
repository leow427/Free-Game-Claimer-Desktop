#!/bin/sh
# Whoever opens the page has the stores' sign-ins, so the container does not start without a login.

fail() {
    echo "ERROR: $1"
    exit 1
}

# A word the base does not know is neither yes nor no to it, and switches nothing on.
if ! is-bool-val-true "${WEB_AUTHENTICATION:-0}" || ! is-bool-val-true "${SECURE_CONNECTION:-0}"; then
    fail "Lootnap's page needs its login and HTTPS. Remove WEB_AUTHENTICATION and SECURE_CONNECTION from your settings."
fi
# XVNC_SERVER_CUSTOM_PARAMS, which is in none of the base's guides, goes to the VNC server as it is and can open the port again.
if [ "${VNC_LISTENING_PORT:-5900}" != -1 ] || [ -n "${XVNC_SERVER_CUSTOM_PARAMS:-}" ]; then
    fail "VNC would lead to Lootnap without its login. Remove VNC_LISTENING_PORT and XVNC_SERVER_CUSTOM_PARAMS from your settings."
fi
[ "${#WEB_AUTHENTICATION_PASSWORD}" -ge 8 ] ||
    fail "Set WEB_AUTHENTICATION_PASSWORD to a password of at least 8 characters. Lootnap's page asks for it."
# The base adds the login to this file and never takes one out, so an earlier name would still open the page.
rm -f /config/webauth-htpasswd
# The browser engine's files, the cookies too, are readable for everybody. On a computer the user's own folder keeps others out.
chmod 700 /config || echo "WARNING: other users of this server may be able to read the stores' sign-ins in Lootnap's data folder."
