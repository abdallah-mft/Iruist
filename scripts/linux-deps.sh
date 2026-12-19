#!/bin/sh
# Everything needed to build, package and run Iruist from a checkout on Debian, Ubuntu and
# their derivatives (Mint, Pop!_OS, Zorin, elementary, Kali...). Usage: sudo scripts/linux-deps.sh
# Rust itself comes from https://rustup.rs.
set -e
apt-get update
apt-get install -y --no-install-recommends \
    build-essential pkg-config curl ca-certificates git dpkg-dev \
    libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev \
    ffmpeg gstreamer1.0-libav gstreamer1.0-plugins-bad \
    pulseaudio-utils adb v4l2loopback-dkms
