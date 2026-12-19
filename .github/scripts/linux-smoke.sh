#!/bin/sh
# Installs the Iruist package on this system (a container of some distribution) and checks
# that the app starts, answers phones and finds a libavcodec.
set -e
export DEBIAN_FRONTEND=noninteractive
. /etc/os-release
echo "== $PRETTY_NAME"
apt-get update -qq
# Without Recommends: v4l2loopback-dkms needs kernel headers, which containers lack.
apt-get install -y -qq --no-install-recommends ./dist/iruist_*_amd64.deb curl >/dev/null
iruist --headless > run.log 2>&1 &
sleep 5
curl -fsS http://127.0.0.1:47822/hello; echo
grep -o "H.264 decoding with libavcodec [0-9.]*" run.log
if grep -E "ERROR|panicked" run.log; then exit 1; fi
