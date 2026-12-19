#!/bin/sh
# Packages needed to build and run Iruist on Debian, Ubuntu and their derivatives.
# Usage: sudo scripts/linux-deps.sh
set -e
apt-get update
apt-get install -y --no-install-recommends \
    build-essential pkg-config curl ca-certificates git \
    libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev libxdo-dev \
    adb pulseaudio-utils v4l2loopback-dkms
# H.264 decoding: any libavcodec the distribution ships (loaded at run time).
apt-get install -y --no-install-recommends libavcodec61 || apt-get install -y --no-install-recommends libavcodec60 \
    || apt-get install -y --no-install-recommends libavcodec59 || apt-get install -y --no-install-recommends libavcodec58
