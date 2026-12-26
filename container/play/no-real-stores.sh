#!/bin/sh
# Whatever may go wrong, a test copy that misses the fake store finds none at all. run.mjs does not start without this.
cd /fgcd && node fake-store/run.mjs --hosts >> /etc/hosts
