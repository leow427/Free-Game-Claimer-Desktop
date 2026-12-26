#!/bin/bash
# What has to hold for the image, seen from outside: container/test.sh <image>. It needs Linux with Docker and curl, opens no page of a store
# and removes its containers and folders again. The parts run at the same time, so it takes about a minute.
set -uo pipefail
image=${1:?which image}
password=correct-horse-battery
name=fgcd-test-$$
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
titles() { as_app "$1" sh -c 'for id in $(xprop -root _NET_CLIENT_LIST | grep -o "0x[0-9a-f]*"); do xprop -id "$id" WM_NAME; done'; }
has_window() { titles "$1" | grep -q '"Free Game Claimer Desktop"'; }

refuses() {
    local why=$1 out; shift
    if ! out=$(timeout 40 docker run --rm --network none "$@" "$image" 2>&1) && grep -q "ERROR: " <<< "$out"; then
        ok "does not start $why"
    else
        bad "started $why"
    fi
}

page_and_window() {
    start a -e FGCD_NOTIFY_URLS=json://127.0.0.1:9999
    local at page
    at=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$name-a")
    page=https://$at:5800
    until_true 40 curl -sk -m 5 "$page/" || { bad "the page answers"; docker logs "$name-a" | tail -30; return; }
    is "the page leads to the login" "$(status "$page/") $(curl -sk -m 5 -o /dev/null -w '%{redirect_url}' "$page/")" "302 $page/login/"
    is "the desktop's connection is closed without a login" "$(status -H 'Connection: Upgrade' -H 'Upgrade: websocket' "$page/websockify")" 302
    is "no page without HTTPS" "$(status "http://$at:5800/")" 400
    local login=(-X POST --data-urlencode username=fgcd -b "login_success_url=/;login_failure_url=/login/" "$page/login/login")
    curl -sk -m 5 -c "$work/wrong" -o /dev/null --data-urlencode password=wrong-password "${login[@]}"
    is "a wrong password opens nothing" "$(status -b "$work/wrong" "$page/")" 302
    curl -sk -m 5 -c "$work/right" -o /dev/null --data-urlencode "password=$password" "${login[@]}"
    is "the right one opens the page" "$(status -b "$work/right" "$page/")" 200
    # Local addresses of listening sockets that others can reach.
    is "nothing else listens" "$(inside a sh -c "cat /proc/net/tcp /proc/net/tcp6 | awk '\$4 == \"0A\" && \$2 !~ /^0100007F|^0B00007F/ { sub(/.*:/, \"\", \$2); print \$2 }' | sort -u | xargs")" 16A8

    if until_true 40 has_window a; then ok "FGCD's window is on the desktop"; else bad "FGCD's window is on the desktop: $(titles a)"; fi
    is "FGCD does not run as root" "$(inside a stat -c %u "/proc/$(inside a pgrep -xo fgcd)")" 1000
    is "FGCD does not update itself" "$(as_app a fgcd update 2>&1 | head -1)" "fgcd: unexpected arguments"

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
    as_app a dbus-send --session --dest=org.freedesktop.Notifications /org/freedesktop/Notifications \
        org.freedesktop.Notifications.Notify string:FGCD uint32:0 string: string:"Epic wants a captcha" string:"Choose it; \$(id) & more" \
        array:string: dict:string:variant: int32:-1
    until_true 15 inside a test -s /tmp/message
    is "a notification goes to the user's service as it is" \
        "$(inside a python3 -c 'import json; m = json.load(open("/tmp/message")); print(m["title"], "|", m["message"])')" \
        'Epic wants a captcha | Choose it; $(id) & more'
}

stop_and_start() {
    local data=/config/xdg/data/io.github.leow427.fgcd began
    start b
    until_true 60 has_window b || { bad "the window of the second copy"; return; }
    inside b sh -c "echo kept > $data/test-note"
    # As a claim that is going on.
    docker exec -d -u 1000:1000 "$name-b" flock "$data/webview.lock" sleep 8
    began=$SECONDS
    docker stop -t 75 "$name-b" > /dev/null
    if [ $((SECONDS - began)) -ge 6 ]; then ok "a stop waits for a claim"; else bad "a stop waits for a claim: $((SECONDS - began)) s"; fi
    is "it ends by itself" "$(docker inspect -f '{{.State.ExitCode}} {{.State.OOMKilled}}' "$name-b")" "0 false"
    docker start "$name-b" > /dev/null
    if until_true 60 has_window b; then ok "it starts again"; else bad "it starts again"; fi
    is "with the same data" "$(inside b cat "$data/test-note")" kept
    began=$SECONDS
    docker stop -t 75 "$name-b" > /dev/null
    if [ $((SECONDS - began)) -lt 12 ]; then ok "an idle one stops soon"; else bad "an idle one stops soon: $((SECONDS - began)) s"; fi
}

mkdir "$work/a" "$work/b"
refuses "without a password" &
refuses "with a short password" -e WEB_AUTHENTICATION_PASSWORD=short &
refuses "with the login switched off" -e "WEB_AUTHENTICATION_PASSWORD=$password" -e WEB_AUTHENTICATION=0 &
refuses "without HTTPS" -e "WEB_AUTHENTICATION_PASSWORD=$password" -e SECURE_CONNECTION=0 &
page_and_window &
stop_and_start &
wait
[ ! -e "$work/failed" ]
