#!/bin/sh
# Whoever opens the page has the stores' sign-ins, so the container does not start without a login.

fail() {
    echo "ERROR: $1"
    exit 1
}

if is-bool-val-false "${WEB_AUTHENTICATION:-0}" || is-bool-val-false "${SECURE_CONNECTION:-0}"; then
    fail "FGCD's page needs its login and HTTPS. Remove WEB_AUTHENTICATION and SECURE_CONNECTION from your settings."
fi
[ "${#WEB_AUTHENTICATION_PASSWORD}" -ge 8 ] ||
    fail "Set WEB_AUTHENTICATION_PASSWORD to a password of at least 8 characters. FGCD's page asks for it."
