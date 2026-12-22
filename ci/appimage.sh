#!/bin/bash
# Runs the AppImage on a bare system without GTK or WebKit, with only the base libraries every
# desktop has and AppImages leave out (linuxdeploy's exclude list) (inside a container, as root): checks what it
# needs from the system, that the launcher and the fallback browser open, that WebKit runs from
# inside the AppImage, and that programs Couch starts do not inherit the AppImage's settings.
# Usage: ci/appimage.sh <name>, with the repository at /w. Screenshots go to /w/shots/<name>.
set -u
name=$1; out=/w/shots/$name; mkdir -p "$out"; fail=0
note() { echo "$*" | tee -a "$out/result.txt"; }
bad() { note "FAIL: $*"; fail=1; }

if command -v apt-get >/dev/null; then
    apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
        xvfb xauth xdotool imagemagick libvulkan1 mesa-vulkan-drivers fonts-dejavu-core libfontconfig1 libegl1 libgl1 file procps \
        libharfbuzz0b libfribidi0 libfreetype6 libx11-6 libx11-xcb1 libxcb1 libwayland-client0 libexpat1 libgbm1 libdrm2 \
        libgmp10 libgpg-error0 libcom-err2 zlib1g libgles2 vulkan-tools ca-certificates >/dev/null
else
    dnf install -y -q xorg-x11-server-Xvfb xdotool ImageMagick vulkan-loader mesa-vulkan-drivers dejavu-sans-fonts fontconfig \
        mesa-libEGL mesa-libGL file which procps-ng \
        harfbuzz fribidi freetype libX11 libX11-xcb libxcb libwayland-client expat mesa-libgbm libdrm gmp libgpg-error \
        libcom_err zlib-ng-compat libglvnd-gles vulkan-tools ca-certificates gnutls >/dev/null
fi
img=$(ls /w/dist/couch-*-x86_64.AppImage); note "image: $img"
ldconfig -p | grep -qE 'libwebkit2gtk|libgtk-3' && bad "this system has GTK or WebKitGTK, so the test proves nothing"

# What the bundled programs still expect from the system.
cd /tmp && "$img" --appimage-extract >/dev/null
find squashfs-root -type f | while read -r f; do file -b "$f" | grep -q '^ELF' && ldd "$f" 2>/dev/null | grep 'not found'; done | sort -u > "$out/missing.txt"
[ -s "$out/missing.txt" ] && note "libraries not found: $(tr -s ' \t\n' ' ' < "$out/missing.txt")"

export APPIMAGE_EXTRACT_AND_RUN=1 DISPLAY=:9 COUCH_DATA=/tmp/couch RUST_LOG=couch=debug,gpui=info,blade_graphics=info NO_AT_BRIDGE=1 XDG_RUNTIME_DIR=/tmp/run
mkdir -p -m 700 /tmp/run
# Debian 12's software Vulkan (Mesa 22.3 llvmpipe) passes gpui's checks but never shows a picture;
# through OpenGL the same build draws. Machines with a graphics card use its own driver instead.
if [ "$name" = debian-12 ]; then export VK_ICD_FILENAMES=/nonexistent.json; note "(software Vulkan hidden: Mesa 22.3 llvmpipe does not draw)"; fi
Xvfb :9 -screen 0 1920x1080x24 >/dev/null 2>&1 &
sleep 2
# Stops Couch, found by where its program runs from rather than by name.
stop() { for p in $(pgrep -x couch; pgrep -x AppRun.wrapped); do case $(readlink "/proc/$p/exe") in */appimage_extracted_*) kill "$p" ;; esac; done; sleep 1; }
shot() { import -window root "$out/$1.png"; }
drawn() { [ "$(import -window root -resize 64x36! -format %k info:)" -gt 20 ]; }
wait_for() { for _ in $(seq "$2"); do eval "$1" && return 0; sleep 1; done; return 1; }

"$img" --demo > "$out/launcher.log" 2>&1 & P=$!
if wait_for "xdotool search --onlyvisible --name '^Couch\$' >/dev/null" 60 && wait_for drawn 30; then
    sleep 2; shot 1-home; xdotool key Up Right; sleep 1; shot 2-library; note "launcher opens"
else
    shot 1-home; bad "the launcher did not open"
    { echo "windows:"; xdotool search --name . getwindowname %@ 2>&1; echo "processes:"; ps -eo pid,stat,args | grep -v ' \[' | tail -20
      echo "vulkan:"; vulkaninfo --summary 2>&1 | tail -25; } > "$out/diagnosis.txt"
fi
kill $P 2>/dev/null; stop

# Epic's Linux launcher is replaced by a script that records the link it is given. Couch should find
# the game it "installed" from its record, and start it through the launcher.
mkdir -p /tmp/fake /root/.local/share/com.epicgames.eglv2/Manifests
echo '{"AppName":"Quail","DisplayName":"Quiet Quail","AppCategories":["games"],"CatalogNamespace":"qqns","CatalogItemId":"qqitem"}' \
    > /root/.local/share/com.epicgames.eglv2/Manifests/A1.item
printf '#!/bin/sh\n{ echo "$*"; pwd; env; } > /tmp/epic-saw\n' > /tmp/fake/EpicGamesLauncher; chmod +x /tmp/fake/EpicGamesLauncher
cd /root && PATH=/tmp/fake:$PATH COUCH_DATA=/tmp/couch-epic "$img" > "$out/epic.log" 2>&1 &
if wait_for "xdotool search --onlyvisible --name '^Couch\$' >/dev/null" 60 && wait_for drawn 30; then
    sleep 2; shot 4-epic; xdotool key Return; sleep 1; xdotool key Return
    if wait_for "[ -f /tmp/epic-saw ]" 15; then
        link=$(head -1 /tmp/epic-saw); cp /tmp/epic-saw "$out/epic-env.txt"
        [ "$link" = 'com.epicgames.launcher://apps/qqns%3Aqqitem%3AQuail?action=launch&silent=true' ] && note "Epic's launcher is asked to start the game" || bad "Epic's launcher got: $link"
        grep -qE 'appimage_extracted_|/tmp/\.mount_|^(APPDIR|APPIMAGE)=' /tmp/epic-saw && bad "Epic's launcher sees the AppImage's settings"
    else
        shot 5-epic; bad "Epic's launcher was not started"
    fi
else
    bad "the launcher did not open with an Epic game"
fi
stop

# Chrome is replaced by a script that records what it was given, so Couch then falls back to WebKit.
cat > /tmp/fake-chrome <<'EOF'
#!/bin/sh
{ pwd; env; } > /tmp/chrome-saw
exit 1
EOF
chmod +x /tmp/fake-chrome
cd /root && COUCH_CHROME=/tmp/fake-chrome "$img" --browser https://example.com/ > "$out/browser.log" 2>&1 & P=$!
if wait_for "pgrep -f WebKitWebProcess >/dev/null" 60 && wait_for drawn 30; then
    sleep 3; shot 3-browser
    exe=$(readlink "/proc/$(pgrep -f WebKitWebProcess | head -1)/exe")
    case $exe in
        */squashfs-root/*|/tmp/.mount_*|*/appimage_extracted_*) note "WebKit runs from the AppImage: $exe" ;;
        *) bad "WebKit runs from outside the AppImage: $exe" ;;
    esac
    # https needs GLib's TLS module from the AppImage and GnuTLS from the system.
    net=$(pgrep -f WebKitNetworkProcess | head -1)
    maps=$(grep -oE '/[^ ]*(libgiognutls|libgnutls)[^ ]*' "/proc/$net/maps" 2>/dev/null | sort -u)
    echo "$maps" > "$out/tls.txt"
    if echo "$maps" | grep -q 'appimage_extracted_.*/gio/modules/libgiognutls.so' && echo "$maps" | grep -qE '^/usr/lib[^ ]*/libgnutls\.so'; then
        note "https: TLS module from the AppImage, GnuTLS from the system"
    else
        bad "https support is not loaded as expected: $(echo $maps)"
    fi
else
    shot 3-browser; bad "the fallback browser did not show the page"
fi
kill $P 2>/dev/null; stop
if [ -f /tmp/chrome-saw ]; then
    cp /tmp/chrome-saw "$out/chrome-env.txt"
    [ "$(head -1 /tmp/chrome-saw)" = /root ] && note "Chrome starts in the folder Couch was started from" || bad "Chrome started in $(head -1 /tmp/chrome-saw)"
    leaks=$(tail -n +2 /tmp/chrome-saw | grep -E 'appimage_extracted_|/tmp/\.mount_|squashfs-root|^(APPDIR|APPIMAGE|OWD|ARGV0)=')
    [ -z "$leaks" ] && note "Chrome sees none of the AppImage's settings" || bad "Chrome sees: $leaks"
else
    bad "Couch did not try to start Chrome"
fi
exit $fail
