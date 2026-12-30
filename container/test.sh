#!/bin/bash
# What has to hold for the image, seen from outside: container/test.sh <image>. It needs Linux with Docker and curl, opens no page of a store
# and removes its containers and folders again. The parts run at the same time, so it takes about a minute.
set -uo pipefail
image=${1:?which image}
password=correct-horse-battery
name=lootnap-test-$$
work=$(mktemp -d)
trap 'docker rm -f "$name-a" "$name-b" > /dev/null 2>&1; docker network rm "$name" > /dev/null; docker run --rm -v "$work:/work" --entrypoint rm "$image" -rf /work/a /work/b; rm -rf "$work"' EXIT

ok() { echo "ok      $1"; }
bad() { echo "FAILED  $1"; touch "$work/failed"; }
is() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: expected '$3', got '$2'"; fi; }
# until_true <seconds> <command...>
until_true() { local end=$((SECONDS + $1)); shift; until "$@" > /dev/null 2>&1; do [ $SECONDS -lt $end ] || return 1; sleep 0.5; done; }

# A network that ends at this computer: a test copy must not ask the real stores for anything.
docker network create --internal "$name" > /dev/null || exit 1
start() {
    local own=$1; shift
    docker run -d --name "$name-$own" --network "$name" -v "$work/$own:/config" -e "WEB_AUTHENTICATION_PASSWORD=$password" "$@" "$image" > /dev/null
}
inside() { docker exec "$name-$1" "${@:2}"; }
as_app() { docker exec -u 1000:1000 -e DISPLAY=:0 -e DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/dbus.base "$name-$1" "${@:2}"; }
status() { curl -sk -m 5 -o /dev/null -w '%{http_code}' "$@"; }
windows() { as_app "$1" xprop -root _NET_CLIENT_LIST | grep -o "0x[0-9a-f]*" | wc -l; }
# Lootnap itself, from behind the login. After a restart the socket's file is there before anybody listens.
has_page() { inside "$1" grep -q /tmp/run/user/app/lootnap.sock /proc/net/unix; }
logs_say() { docker logs "$name-$1" 2>&1 | grep -qF "$2"; }

refuses() {
    local why=$1 out; shift
    if ! out=$(timeout 40 docker run --rm --network none "$@" "$image" 2>&1) && grep -q "ERROR: " <<< "$out"; then
        ok "does not start $why"
    else
        bad "started $why"
    fi
}

# signed_in <name> <password>: what the page then answers.
signed_in() {
    curl -sk -m 5 -c "$work/cookies-$1-$2" -o /dev/null -X POST --data-urlencode "username=$1" --data-urlencode "password=$2" \
        -b "login_success_url=/;login_failure_url=/login/" "$page/login/login"
    status -b "$work/cookies-$1-$2" "$page/"
}
# As the browser of somebody who has signed in.
visit() { curl -sk -m 5 -b "$work/cookies-lootnap-$password" "$@"; }
page_shows() { visit "$page/" | grep -q "$1"; }

page_and_window() {
    # A login from before the name was changed.
    docker run --rm --entrypoint sh "$image" -c 'PATH=$PATH:/opt/base/bin htpasswd -nb earlier "$1"' sh "$password" > "$work/a/webauth-htpasswd"
    start a -e "LOOTNAP_NOTIFY_URLS=json://127.0.0.1:9999 mistyped://a-topic"
    local at page
    at=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$name-a")
    page=https://$at:5800
    until_true 40 curl -sk -m 5 "$page/" || { bad "the page answers"; docker logs "$name-a" | tail -30; return; }
    is "the page leads to the login" "$(status "$page/") $(curl -sk -m 5 -o /dev/null -w '%{redirect_url}' "$page/")" "302 $page/login/"
    is "the desktop's connection is closed without a login" "$(status -H 'Connection: Upgrade' -H 'Upgrade: websocket' "$page/websockify")" 302
    is "HTTP leads to HTTPS" "$(curl -s -m 5 -o /dev/null -w '%{redirect_url}' "http://$at:5800/")" "$page/"
    is "a wrong password opens nothing" "$(signed_in lootnap wrong-password)" 302
    if until_true 40 has_page a; then ok "Lootnap serves its page"; else bad "Lootnap serves its page"; docker logs "$name-a" | tail -30; fi
    is "the right one opens the page" "$(signed_in lootnap "$password")" 200
    if page_shows '<script src="/web.js">'; then ok "which is Lootnap's"; else bad "which is Lootnap's: $(visit "$page/" | head -c 300)"; fi
    is "an earlier name opens nothing" "$(signed_in earlier "$password")" 302
    # Local addresses of listening sockets that others can reach.
    is "nothing else listens" "$(inside a sh -c "cat /proc/net/tcp /proc/net/tcp6 | awk '\$4 == \"0A\" && \$2 !~ /^0100007F|^0B00007F/ { sub(/.*:/, \"\", \$2); print \$2 }' | sort -u | xargs")" 16A8

    local path json='Content-Type: application/json' ask='{"op":"mayNotify"}'
    for path in / /web.js /web.css /start.js /schedule.js /icon/48.png /events /call /core/rfb.js /index.html; do
        is "$path is behind the login" "$(status "$page$path")" 302
    done
    for path in /web.js /web.css /start.js /schedule.js /icon/48.png /core/rfb.js /core/input/keysymdef.js; do
        is "$path is there" "$(visit -o /dev/null -w '%{http_code}' "$page$path")" 200
    done
    for path in /apple-touch-icon.png /favicon.ico /site.webmanifest /service-worker.js; do
        is "$path is there for the login" "$(status "$page$path")" 200
    done
    is "Lootnap answers its page" "$(visit -H "$json" -d "$ask" "$page/call")" '{"value":true}'
    is "but no form of another page" "$(visit -o /dev/null -w '%{http_code}' -d "$ask" "$page/call")" 403
    is "its page knows whose clock the hours are of, and that notifications have a way out" \
        "$(visit "$page/start.js" | grep -c '^var __lootnapZone = "Etc/UTC";$\|^var __lootnapIsSilent = false;$')" 2
    # It stays open, so curl's time is up.
    if [[ $(visit -N -m 4 "$page/events?test") == *'data: ["hello",'* ]]; then ok "Lootnap tells its page what is new"; else bad "Lootnap tells its page what is new"; fi
    for path in /call /events?test /websockify /index.html; do
        is "$path is closed to another website" "$(visit -o /dev/null -w '%{http_code}' -H 'Sec-Fetch-Site: same-site' -H 'Sec-Fetch-Dest: empty' "$page$path")" 403
    done
    local socket=(--http1.1 -o /dev/null -w '%{http_code}' -H 'Connection: Upgrade' -H 'Upgrade: websocket' -H 'Sec-WebSocket-Version: 13'
        -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' -H 'Sec-WebSocket-Protocol: binary')
    # As Chrome asks for one.
    is "the page has its web socket" "$(visit "${socket[@]}" -m 2 -H "Origin: $page" "$page/websockify")" 101
    is "also behind a proxy without HTTPS" "$(visit "${socket[@]}" -m 2 -H "Origin: http://$at:5800" "$page/websockify")" 101
    is "a page at another port has none" "$(visit "${socket[@]}" -m 2 -H "Origin: https://$at:8080" "$page/websockify")" 403
    is "nor one without an address" "$(visit "${socket[@]}" -m 2 -H 'Origin: null' "$page/websockify")" 403
    connected_computer
    is "another website cannot frame the page" "$(visit -o /dev/null -w '%{http_code}' -H 'Sec-Fetch-Site: cross-site' -H 'Sec-Fetch-Dest: iframe' "$page/index.html")" 403
    is "a link to the page works" "$(visit -o /dev/null -w '%{http_code}' -H 'Sec-Fetch-Site: cross-site' -H 'Sec-Fetch-Dest: document' "$page/")" 200
    is "no window is open for nothing" "$(windows a)" 0
    inside a pkill -f '^/usr/bin/lootnap window'
    if until_true 5 page_shows "Lootnap is starting"; then ok "a page says that Lootnap is starting"; else bad "a page says that Lootnap is starting"; fi
    if until_true 20 page_shows '<script src="/web.js">'; then ok "the page comes back"; else bad "the page comes back"; fi
    is "Lootnap does not run as root" "$(inside a stat -c %u "/proc/$(inside a pgrep -xo lootnap)")" 1000
    is "Lootnap does not wait for a login to start" "$(inside a ls /config/xdg/config/autostart 2>&1 | grep -c desktop)" 0
    # Another build does not know this command (src/main.rs). There is no way out of this network, so it ends with an error.
    local looked
    looked=$(docker exec -u 1000:1000 -e DISPLAY=:0 -e XDG_DATA_HOME=/config/xdg/data "$name-a" lootnap update 2>&1)
    if [[ $looked == *"could not look for an update"* ]]; then ok "Lootnap looks for updates of itself"; else bad "Lootnap looks for updates of itself: $looked"; fi

    docker exec -i "$name-a" sh -c 'cat > /tmp/listen.py' <<'PY'
import http.server
class Take(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        open("/tmp/message", "wb").write(self.rfile.read(int(self.headers["Content-Length"])))
        self.send_response(200)
        self.end_headers()
http.server.HTTPServer(("127.0.0.1", 9999), Take).handle_request()
PY
    docker exec -d "$name-a" python3 /tmp/listen.py
    until_true 10 inside a sh -c 'grep -qi ":270F" /proc/net/tcp'
    as_app a dunstify "Epic wants a captcha" 'Choose it; $(id) & more'
    until_true 15 inside a test -s /tmp/message
    is "a notification goes to the user's service as it is" \
        "$(inside a python3 -c 'import json; m = json.load(open("/tmp/message")); print(m["title"], "|", m["message"])')" \
        'Epic wants a captcha | Choose it; $(id) & more'
    if until_true 15 logs_say a "did not take the message: Epic wants a captcha"; then ok "the log tells of a mistyped address"; else bad "the log tells of a mistyped address"; fi

    is "other users of the server cannot look into the sign-ins" \
        "$(docker exec -u 4242:4242 "$name-a" sh -c 'ls /config/xdg/data/io.github.leow427.lootnap > /dev/null 2>&1 && echo open || echo closed')" closed
}

# A computer that is connected (docs/server.md): Lootnap itself in the role of one, then its key alone. Part of `page_and_window`.
connected_computer() {
    as_computer() { docker exec -u 1000:1000 -e LOOTNAP_DATA_DIR=/tmp/computer "$name-a" env -u LOOTNAP_CONTAINER lootnap "$@" 2>&1; }
    value() { inside a python3 -c 'import json, sys; print(eval(sys.argv[2], {"it": json.loads(sys.argv[1])}))' "$1" "$2"; }
    of_computer() { curl -sk -m 5 -H "x-lootnap-key: $key" "$@"; }
    local link key id looks began
    for path in / /window.js /computer.js /start.js /store /store.js /events /call /check; do
        is "/computer$path is closed without a key" "$(status "$page/computer$path")" 401
        is "/computer$path is closed with a login alone" "$(visit -o /dev/null -w '%{http_code}' "$page/computer$path")" 401
    done
    for path in /computer/core/rfb.js /computer/vendor/pako/lib/zlib/inflate.js /computer/websockify; do
        is "$path is closed without a key" "$(status -H 'Connection: Upgrade' -H 'Upgrade: websocket' "$page$path")" 302
    done
    is "nobody asks for a key from outside" "$(status "$page/computer-check") $(visit -o /dev/null -w '%{http_code}' "$page/computer-check")" "404 404"
    is "a made-up word gets no key" "$(curl -sk -m 5 -H "$json" -d '{"word":"0","name":"x"}' "$page/computer/pair" | grep -c '"error"')" 1
    link=$(value "$(visit -H "$json" -d '{"op":"addComputer"}' "$page/call")" 'it["value"]["word"] + "." + (it["value"]["certificate"] or "")')
    link="$page/#connect=$link"
    is "a link of another server connects nothing" "$(as_computer connect "${link%?????}00000")" \
        "lootnap: Something else answers at the server's address, or the server has a new certificate."
    is "a link connects a computer" "$(as_computer connect "$link")" "Connected to $at:5800. It does the claiming from now on."
    is "which then claims nothing itself" "$(as_computer claim)" "lootnap: this computer is connected to a server, which does the claiming"
    key=$(value "$(inside a cat /tmp/computer/server.json)" 'it["key"]')
    is "the link counts once" "$(curl -sk -m 5 -H "$json" -d "{\"word\":\"$(sed 's/.*=\(.*\)\..*/\1/' <<< "$link")\",\"name\":\"x\"}" "$page/computer/pair" | grep -c "used before")" 1
    for path in / /window.js /window.css /computer.js /start.js /store /store.js /web.css /check /core/rfb.js /core/input/keysymdef.js /vendor/pako/lib/zlib/inflate.js; do
        is "/computer$path is there for a computer" "$(of_computer -o /dev/null -w '%{http_code}' "$page/computer$path")" 200
    done
    is "a computer hears how the server is doing" "$(value "$(of_computer -H "$json" -d '{"op":"status"}' "$page/computer/call")" '"menu" in it["value"]')" True
    is "a computer has the web socket" "$(of_computer "${socket[@]}" -m 2 "$page/computer/websockify")" 101
    is "a computer cannot add another" "$(of_computer -H "$json" -d '{"op":"addComputer"}' "$page/computer/call" | grep -c '"error"')" 1
    is "its key is no login" "$(of_computer -o /dev/null -w '%{http_code}' "$page/")" 302
    is "the key is kept nowhere on the server" "$(inside a grep -rlF "$key" /config | wc -l)$(docker logs "$name-a" 2>&1 | grep -cF "$key")" 00
    id=$(value "$(visit -H "$json" -d '{"op":"computers"}' "$page/call")" 'it["value"]["computers"][0]["id"]')
    # One that is looking at the desktop.
    of_computer "${socket[@]}" -m 30 "$page/computer/websockify" > "$work/looked" &
    looks=$!
    sleep 2
    if kill -0 "$looks" 2> /dev/null; then ok "a computer goes on seeing the desktop"; else bad "a computer goes on seeing the desktop"; fi
    began=$SECONDS
    visit -o /dev/null -H "$json" -d "{\"op\":\"removeComputer\",\"id\":\"$id\"}" "$page/call"
    wait "$looks"
    if [ "$(cat "$work/looked")" = 101 ] && [ $((SECONDS - began)) -lt 10 ]; then ok "until it is removed"; else bad "until it is removed: $(cat "$work/looked"), $((SECONDS - began)) s"; fi
    is "a computer that was removed is out" \
        "$(of_computer -o /dev/null -w '%{http_code}' "$page/computer/") $(of_computer "${socket[@]}" -m 2 "$page/computer/websockify")" "401 302"
}

stop_and_start() {
    local data=/config/xdg/data/io.github.leow427.lootnap began what
    start b
    until_true 60 has_page b || { bad "the page of the second copy"; return; }
    inside b sh -c "echo kept > $data/test-note"
    # As a claim that is going on.
    docker exec -d -u 1000:1000 "$name-b" flock "$data/webview.lock" sleep 8
    began=$SECONDS
    docker stop -t 75 "$name-b" > /dev/null
    if [ $((SECONDS - began)) -ge 6 ]; then ok "a stop waits for a claim"; else bad "a stop waits for a claim: $((SECONDS - began)) s"; fi
    is "it ends by itself" "$(docker inspect -f '{{.State.ExitCode}} {{.State.OOMKilled}}' "$name-b")" "0 false"
    docker start "$name-b" > /dev/null
    if until_true 60 has_page b; then ok "it starts again"; else bad "it starts again"; fi
    is "with the same data" "$(inside b cat "$data/test-note")" kept
    # As a sign-in window that somebody left open and a slow download of an update, of a Lootnap that has updated itself. Each keeps the lock.
    docker exec -d -u 1000:1000 "$name-b" flock "$data/webview.lock" bash -c 'own=/config/versions/9.0.0/usr/bin/lootnap
        (exec -a "$own signin epic" sleep 90) & (exec -a "$own update --from 9.0.0" sleep 90) & wait'
    for what in signin update; do
        until_true 5 inside b pgrep -f "^/config/versions/9.0.0/usr/bin/lootnap $what" || bad "the $what of the second copy"
    done
    began=$SECONDS
    docker stop -t 75 "$name-b" > /dev/null
    if [ $((SECONDS - began)) -lt 12 ]; then ok "one without a claim stops soon"; else bad "one without a claim stops soon: $((SECONDS - began)) s"; fi
}

mkdir "$work/a" "$work/b"
refuses "without a password" &
refuses "with a short password" -e WEB_AUTHENTICATION_PASSWORD=short &
refuses "with the login switched off" -e "WEB_AUTHENTICATION_PASSWORD=$password" -e WEB_AUTHENTICATION=0 &
refuses "without HTTPS" -e "WEB_AUTHENTICATION_PASSWORD=$password" -e SECURE_CONNECTION=0 &
refuses "with a word for the login that means nothing" -e "WEB_AUTHENTICATION_PASSWORD=$password" -e WEB_AUTHENTICATION=none &
refuses "with a word for HTTPS that means nothing" -e "WEB_AUTHENTICATION_PASSWORD=$password" -e SECURE_CONNECTION=none &
refuses "with VNC, which has no login" -e "WEB_AUTHENTICATION_PASSWORD=$password" -e VNC_LISTENING_PORT=5900 &
refuses "with VNC by the back door" -e "WEB_AUTHENTICATION_PASSWORD=$password" -e XVNC_SERVER_CUSTOM_PARAMS=-rfbport=5900 &
page_and_window &
stop_and_start &
wait
[ ! -e "$work/failed" ]
