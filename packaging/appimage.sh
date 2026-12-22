#!/bin/bash
# Usage: packaging/appimage.sh <couch binary>. Writes Couch-<version>-x86_64.AppImage to dist/.
# The AppImage runs on systems at least as new as the one it is built on, so build it on an old one
# (.github/workflows/build.yml uses Ubuntu 22.04). Needs the WebKitGTK and GStreamer packages that
# Couch builds against, and downloads the AppImage tools at fixed versions.
set -euo pipefail
bin=$(realpath "$1"); cd "$(dirname "$0")/.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=x86_64; multi=$arch-linux-gnu
tools=$PWD/dist/appimage-tools; app=$PWD/dist/AppDir
command -v patchelf >/dev/null || { echo "Install patchelf first" >&2; exit 1; }
mkdir -p "$tools"; rm -rf "$app"

get() { # name url sha256
    if [ ! -f "$tools/$1" ]; then curl -sSfL --retry 3 -o "$tools/$1.part" "$2"; mv "$tools/$1.part" "$tools/$1"; fi
    echo "$3  $tools/$1" | sha256sum -c --quiet - || { rm -f "$tools/$1"; exit 1; }
    chmod +x "$tools/$1"
}
get linuxdeploy https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage \
    c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
get linuxdeploy-plugin-gtk.sh https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/7a3fbc31a9e5075073ff8790f26effbac5f84453/linuxdeploy-plugin-gtk.sh \
    b0f4cbc684a0103a9651f0955b635eaea0096b3a66c0f5a2c2aa337960375171
get linuxdeploy-plugin-gstreamer.sh https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gstreamer/432af639725bc8b99df12351e86bb2e8a6b3585f/linuxdeploy-plugin-gstreamer.sh \
    d1cf90701047aa9583c274bb66dd82db352255374fbfb8f3c4c89a05fe23bce0
export PATH=$tools:$PATH APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=1
# GnuTLS comes from the system, which knows where its certificates are; a bundled copy would look
# where Ubuntu keeps them. Its helper libraries must match it, so they come from the system too.
export LINUXDEPLOY_EXCLUDED_LIBRARIES="libgnutls.so*;libnettle.so*;libhogweed.so*;libp11-kit.so*;libtasn1.so*"
export DEPLOY_GTK_VERSION=3 LINUXDEPLOY_OUTPUT_VERSION=$v OUTPUT=couch-$v-$arch.AppImage

install -Dm755 "$bin" "$app/usr/bin/couch"
install -Dm644 packaging/couch.desktop "$app/usr/share/applications/couch.desktop"
install -Dm644 packaging/couch.svg "$app/usr/share/icons/hicolor/scalable/apps/couch.svg"

# WebKit runs its pages in helper programs, which it finds by a path written into the library.
web=/usr/lib/$multi/webkit2gtk-4.1
mkdir -p "$app$web"
cp -a "$web/." "$app$web/"
rm -f "$app$web/MiniBrowser"
extra=()
# Older WebKitGTK loads this at run time, so linuxdeploy cannot see that it is needed.
for l in /usr/lib/$multi/libWPEBackend-fdo-1.0.so.1; do [ -e "$l" ] && extra+=(--library "$l"); done
# GLib's TLS support (glib-networking) is a module loaded at run time; without it WebKit cannot open
# https pages. GIO_MODULE_DIR (zz-couch.sh below) points GLib at it.
tls=/usr/lib/$multi/gio/modules/libgiognutls.so
[ -f "$tls" ] || { echo "Install glib-networking first" >&2; exit 1; }
install -Dm644 "$tls" "$app/usr/lib/gio/modules/libgiognutls.so"
extra+=(--deploy-deps-only "$app/usr/lib/gio/modules")

linuxdeploy --appdir "$app" -e "$app/usr/bin/couch" -d "$app/usr/share/applications/couch.desktop" \
    -i "$app/usr/share/icons/hicolor/scalable/apps/couch.svg" \
    --deploy-deps-only "$app$web" "${extra[@]}" --plugin gtk --plugin gstreamer

# Modules in folders below usr/lib (GTK's image loaders and print backends, WebKit's injected
# bundle) only look next to themselves; let them find the libraries bundled in usr/lib too.
find "$app/usr/lib" -mindepth 2 -type f -name '*.so*' | while read -r f; do
    [ "$(patchelf --print-rpath "$f" 2>/dev/null)" = '$ORIGIN' ] || continue
    patchelf --set-rpath "\$ORIGIN/$(realpath --relative-to "$(dirname "$f")" "$app/usr/lib"):\$ORIGIN" "$f"
done
# JACK audio is rarely on the system, and GStreamer has other ways to play sound.
rm -f "$app/usr/lib/gstreamer-1.0/libgstjack.so"
for l in libgnutls.so libnettle.so libhogweed.so libp11-kit.so libtasn1.so; do rm -f "$app/usr/lib/$l".*; done

# Point WebKit at its helpers inside the AppImage: "/usr" becomes "././", the same length, and
# Couch starts in the AppImage's usr folder (the zz-couch.sh hook below).
lib=$(find "$app/usr/lib" -maxdepth 1 -name 'libwebkit2gtk-4.1.so.0*' -type f | head -1)
grep -qa "$web" "$lib" || { echo "WebKit's helper path is not where it should be in $lib" >&2; exit 1; }
sed -i "s|$web|././/lib/$multi/webkit2gtk-4.1|g" "$lib"
if grep -qa "$web" "$lib"; then echo "WebKit's helper path is still in $lib" >&2; exit 1; fi

# linuxdeploy's AppRun loads these hooks before it starts Couch.
hook=$app/apprun-hooks/linuxdeploy-plugin-gtk.sh
# The GTK plugin forces X11 even on Wayland, where Couch and WebKit both work as they are.
sed -i '/^export GDK_BACKEND=x11/d' "$hook"
# It also replaces the user's GTK theme; Couch gives it back to the programs it starts (src/launch.rs).
sed -i 's/^export GTK_THEME=/export COUCH_USER_GTK_THEME="${GTK_THEME-}"\nexport GTK_THEME=/' "$hook"
if ! grep -q '^export COUCH_USER_GTK_THEME=' "$hook" || grep -q GDK_BACKEND=x11 "$hook"; then
    echo "The GTK plugin's hook has changed; check $hook" >&2; exit 1
fi
cat > "$app/apprun-hooks/zz-couch.sh" <<'EOF'
# The bundled WebKit finds its helper programs from here (see packaging/appimage.sh). Couch starts
# other programs in the folder it was started from.
cd "${APPDIR:-$this_dir}/usr"
# GLib's TLS module, for https pages (also packaging/appimage.sh).
export GIO_MODULE_DIR="${APPDIR:-$this_dir}/usr/lib/gio/modules"
EOF

rm -f "dist/$OUTPUT"
(cd dist && linuxdeploy --appdir "$app" --output appimage)
rm -rf "$app"
ls -l "dist/$OUTPUT"
