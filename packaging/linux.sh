#!/bin/bash
# Usage: packaging/linux.sh <couch binary>. Writes a .deb and a .tar.gz to dist/.
set -euo pipefail
bin=$(realpath "$1"); cd "$(dirname "$0")/.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf dist/root "dist/couch-$v"; mkdir -p dist/root/DEBIAN "dist/couch-$v"
install -Dm755 "$bin" dist/root/usr/bin/couch
install -Dm644 packaging/couch.desktop dist/root/usr/share/applications/couch.desktop
install -Dm644 packaging/couch.svg dist/root/usr/share/icons/hicolor/scalable/apps/couch.svg
cat > dist/root/DEBIAN/control <<EOF
Package: couch
Version: $v
Architecture: amd64
Maintainer: Couch <couch@localhost>
Section: games
Priority: optional
Depends: libwebkit2gtk-4.1-0, libudev1, libxkbcommon0, libxkbcommon-x11-0, libfontconfig1, libvulkan1
Recommends: mesa-vulkan-drivers
Suggests: google-chrome-stable, waydroid
Description: Fullscreen game launcher for the TV
 Steam, Epic Games and GOG in one place, with a web browser.
 Works with a TV remote or a game controller.
EOF
dpkg-deb --root-owner-group --build dist/root "dist/couch_${v}_amd64.deb"
cp "$bin" packaging/couch.desktop packaging/couch.svg README.md "dist/couch-$v/"
tar -C dist -czf "dist/couch-$v-linux-x64.tar.gz" "couch-$v"
rm -rf dist/root "dist/couch-$v"
ls -l dist
