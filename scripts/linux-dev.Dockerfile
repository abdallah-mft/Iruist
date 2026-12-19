# Linux build and test environment for working on Iruist from Windows or macOS.
#
#   docker build -t iruist-lx -f scripts/linux-dev.Dockerfile scripts
#   docker run --rm -v "$PWD:/src" -v iruist-cargo:/root/.cargo/registry \
#     -v iruist-target:/target -e CARGO_TARGET_DIR=/target -w /src iruist-lx \
#     cargo test --release --workspace
#
# Docker cannot load kernel modules, so the virtual camera (v4l2loopback) is only
# tested by CI or on a real Linux machine. The window runs under xvfb-run.
FROM ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive
COPY linux-deps.sh /tmp/linux-deps.sh
# Build dependencies (as on a developer's machine), then test tools: a virtual X
# screen, a sound server for the microphone, and ffmpeg to read the camera.
RUN apt-get update && sh /tmp/linux-deps.sh \
    && apt-get install -y --no-install-recommends pulseaudio xvfb xauth x11-utils xz-utils \
       v4l-utils fakeroot gstreamer1.0-plugins-good gstreamer1.0-gl \
    && rm -rf /var/lib/apt/lists/*
# The fake phone in .github/scripts needs a newer Node.js than Ubuntu 22.04 has.
RUN curl -fsSL https://nodejs.org/dist/v22.12.0/node-v22.12.0-linux-x64.tar.xz | tar -xJ -C /opt \
    && ln -sf /opt/node-v22.12.0-linux-x64/bin/node /usr/local/bin/node
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
ENV PATH=/root/.cargo/bin:$PATH
