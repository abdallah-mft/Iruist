#!/bin/sh
# Builds dist/iruist_<version>_amd64.deb. Run on the oldest system to support (the CI uses
# Ubuntu 22.04, so the package runs on Ubuntu 22.04+, Debian 12+ and their derivatives).
# Needs: scripts/linux-deps.sh, plus dpkg-dev. Put Iruist.apk in dist/ first to ship it,
# so phones plugged in by USB get the app installed.
set -e
cd "$(dirname "$0")/.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
TARGET=${CARGO_TARGET_DIR:-target}
cargo build --release -p iruist-desktop

ROOT=$(realpath -m "$TARGET")/deb/iruist_${VERSION}_amd64
rm -rf "$ROOT"
mkdir -p "$ROOT/DEBIAN" "$ROOT/usr/lib/iruist" "$ROOT/usr/bin" "$ROOT/usr/share/applications" \
    "$ROOT/usr/share/icons/hicolor/256x256/apps" "$ROOT/usr/share/doc/iruist"
install -m 755 "$TARGET/release/iruist" "$ROOT/usr/lib/iruist/iruist"
install -m 755 packaging/linux/iruist-camera-setup "$ROOT/usr/lib/iruist/"
ln -s ../lib/iruist/iruist "$ROOT/usr/bin/iruist"
install -m 644 packaging/linux/iruist.desktop "$ROOT/usr/share/applications/"
install -m 644 crates/desktop/web/logo.png "$ROOT/usr/share/icons/hicolor/256x256/apps/iruist.png"
install -m 644 LICENSE "$ROOT/usr/share/doc/iruist/copyright"
if [ -f dist/Iruist.apk ]; then
    install -m 644 dist/Iruist.apk "$ROOT/usr/lib/iruist/"
else
    echo "note: dist/Iruist.apk not found, the package will not install the phone app over USB" >&2
fi
strip "$ROOT/usr/lib/iruist/iruist"

# Shared libraries the binary links, as package names with versions (dpkg-shlibdeps).
WORK=$(mktemp -d)
mkdir -p "$WORK/debian"
printf 'Source: iruist\n\nPackage: iruist\nArchitecture: amd64\n' > "$WORK/debian/control"
SHLIBS=$(cd "$WORK" && dpkg-shlibdeps -O "$ROOT/usr/lib/iruist/iruist" | sed 's/^shlibs:Depends=//')
rm -rf "$WORK"
[ -n "$SHLIBS" ] || { echo "dpkg-shlibdeps found no libraries" >&2; exit 1; }
SIZE=$(du -sk "$ROOT/usr" | cut -f1)
sed -e "s/@VERSION@/$VERSION/" -e "s/@SIZE@/$SIZE/" -e "s/@SHLIBDEPS@/$SHLIBS/" packaging/linux/control > "$ROOT/DEBIAN/control"
install -m 755 packaging/linux/postinst packaging/linux/postrm "$ROOT/DEBIAN/"

mkdir -p dist
dpkg-deb --build --root-owner-group -Zxz "$ROOT" "dist/iruist_${VERSION}_amd64.deb"
echo "built dist/iruist_${VERSION}_amd64.deb"
