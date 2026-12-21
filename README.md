# Couch

A fullscreen game launcher for the TV, written in Rust with [gpui](https://gpui.rs). It puts your Steam, Epic Games and
GOG libraries in one place, includes a web browser, and works from the sofa with a controller or an ordinary TV remote.

Runs on Windows 10/11 and Linux (X11 and Wayland).

## Controls

| Action | Xbox controller | TV remote or keyboard |
| --- | --- | --- |
| Move | D-pad or left stick | Arrows |
| Select | A | OK / Enter |
| Back | B | Back / Esc |
| Play straight away | X | |
| Search | Y | `/`, or the Search filter in Library |
| Switch tab | LB / RB | Up to the tabs, then left/right (or Page Up/Down) |
| Power menu | Start | Menu / F10, or Back twice |

Everything can be reached with just arrows, OK and Back. The remote must reach the computer as a keyboard, as USB and
Bluetooth remotes do. HDMI-CEC needs an adapter or driver that does this.

In the browser:

| Action | Xbox controller | TV remote |
| --- | --- | --- |
| Move the pointer | Left stick | |
| Jump between links, or scroll | D-pad | Arrows |
| Scroll | Right stick | Arrows |
| Click | A | OK |
| Address / keyboard | X / Y | Hold OK, then choose |
| Menu bar (zoom, bookmark, close) | Start | Hold OK |
| Back; closes on the first page | B | Back |

The on-screen keyboard opens by itself when you click a text box.

## Accounts

Sign in under **Settings**.

- **Steam**: scan the QR code with the Steam app on your phone.
- **Epic Games** and **GOG**: sign in on the store's own page, in Couch's browser. Couch never sees your password.

Epic and GOG offer no public library access, so Couch signs in the way Heroic and Legendary do, using the stores' own
launcher client ids. The stores could change this at any time.

Sign-ins are kept on this computer only: encrypted for your Windows account on Windows, and in a file only your user can
read on Linux.

## Starting games

Couch hands games to the program that runs them:

| | Windows | Linux |
| --- | --- | --- |
| Steam | Steam | Steam (package or Flatpak) |
| Epic Games | Epic Games Launcher | [Heroic](https://heroicgameslauncher.com), or Legendary |
| GOG | Started directly; GOG Galaxy to install | GOG's Linux installers, or Heroic |

## Limits

- Netflix and other protected video will not play in the browser on Linux, because WebKitGTK has no Widevine.
- The Xbox (Guide) button belongs to the system and is not used.
- If the Linux browser stays blank (seen with some NVIDIA drivers), start Couch with `WEBKIT_DISABLE_DMABUF_RENDERER=1`.

## Building

`cargo build --release` on the system you are building for. `.github/workflows/build.yml` builds both.

- **Windows**: Rust (MSVC) and the Windows SDK, whose `fxc.exe` compiles gpui's shaders. Running needs WebView2, which is
  part of Windows 11 and current Windows 10.
- **Debian/Ubuntu**: `libwebkit2gtk-4.1-dev libudev-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev
  libfontconfig-dev`, then `packaging/linux.sh target/release/couch` makes a `.deb` and a `.tar.gz`.

`couch --demo` opens it with made-up games. `cargo test` runs the tests; `cargo test -- --ignored` also checks the live
store services without an account.

Data lives in `%LOCALAPPDATA%\couch` or `~/.local/share/couch`; set `COUCH_DATA` to move it.
