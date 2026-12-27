#!/bin/sh
# Whatever may go wrong, a test copy that misses the fake store finds none at all. run.mjs does not start without this.
cd /lootnap && node fake-store/run.mjs --hosts >> /etc/hosts || exit 1
# Lootnap starts no run while the computer is offline, which it sees by the missing way out. This one leads back into the container.
ip route add default dev lo
