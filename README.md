# Couch

A fullscreen game launcher for the TV, written in Rust with [gpui](https://gpui.rs). It puts your Steam, Epic Games,
GOG and Microsoft Store games in one place, along with games that have no launcher, adds your own web and Android apps, includes a web browser, and works from the sofa with a controller or an ordinary TV remote.

Runs on Windows 10/11 and Linux (X11 and Wayland).

![Home screen with the games played last](docs/home.png)

| Library | Apps |
| --- | --- |
| ![Library with games from Steam, Epic Games and GOG](docs/library.png) | ![Apps tab with web apps and a tile to add Android apps](docs/apps.png) |
| **Game menu** | **Browser** |
| ![Menu of a game: play, favourite, hide, store page](docs/game.png) | ![Web page with Couch's menu bar](docs/browser.png) |

The games shown are made up (`couch --demo`). The web page is [Blender Studio](https://studio.blender.org/films/).

## Controls

| Action | Xbox controller | TV remote or keyboard |
| --- | --- | --- |
| Move | D-pad or left stick | Arrows |
| Select | A | OK / Enter |
| Options of an app or site | X, or hold A | Hold OK, or Menu |
| Back | B | Back / Esc |
| Play a game straight away | X | |
| Search | Y | `/`, or Search in Library |
| Switch tab | LB / RB | Up to the tabs, then left/right (or Page Up/Down) |
| Power menu | Back twice, or Start on the tabs | Back twice, or Menu / F10 on the tabs |
| Back to Couch from a game | Xbox button | |

Everything can be reached with just arrows, OK and Back. The remote must reach the computer as a keyboard, as USB and
Bluetooth remotes do. HDMI-CEC needs an adapter or driver that does this.

The Xbox button brings Couch to the front while a game or another program is in front. The game keeps running. An Android app
on Linux is closed. You can turn this off in Settings. Other programs use the same button:

- **Xbox Game Bar** (Windows) opens on it too. Turn that off under Settings in Couch, or in Windows' own Game Bar settings.
- **Steam** may take it: turn off "Guide button focuses Steam" in Steam, under Settings > Controller.
- **Linux**: this works on KDE and on X11. On other Wayland desktops, such as GNOME, a program may not bring itself to the
  front, so there the desktop may only point Couch out.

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

## Apps

OK opens an app. Hold OK for its options: move it to the front, rename it or remove it. The sites in the Web tab work the
same way.

**Add web app** turns any website into a tile that opens without browser clutter. Its options also have:

- **Controls: Pointer** for ordinary sites, **TV keys** for sites made for remotes (arrows, OK and Back go to the site), or
  **Game controller** for sites that read the controller themselves, such as cloud gaming. To leave, hold OK, or hold Start on
  the controller, and choose Close.
- **Ask for the TV version**: some sites have one, such as `youtube.com/tv`, which is there from the start.

**Add Store app** (Windows) lists the Microsoft Store apps on the PC, such as Netflix or Spotify, and makes a tile for the one
you choose.

**Add Android app** installs an APK file from Downloads, your home folder or a USB drive. A PC needs another program to run
Android apps, which Couch controls for you:

| | Program | Notes |
| --- | --- | --- |
| Linux | [Waydroid](https://waydro.id) | Set it up once first. It needs a Wayland session. |
| Windows | [BlueStacks 5](https://www.bluestacks.com) | Open it once first. BlueStacks shows its own window while it installs. |

To return from an Android app, hold Start on the controller. APKs that come in several parts (XAPK, APKM, APKS) are not
supported.

## Netflix and other protected video

These sites need Widevine, which only some browsers may include, so Couch cannot come with it.

- **Windows**: works as it is, through WebView2.
- **Linux**: install Google Chrome (package or Flatpak) or Microsoft Edge. Couch then runs that as its browser, in its own
  profile and with the same controls. Without either, Couch uses WebKitGTK and protected video does not play.

Settings shows which one is in use. Services decide themselves what quality computers get, and it is often lower than on a TV.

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
| Epic Games | Epic Games Launcher | Epic Games Launcher (Linux preview), [Heroic](https://heroicgameslauncher.com), or Legendary |
| GOG | Started directly; GOG Galaxy to install | GOG's Linux installers, or Heroic |
| Microsoft Store and Xbox app | Windows itself | |
| Games without a launcher | Started directly | Started directly; Windows games through [umu-launcher](https://github.com/Open-Wine-Components/umu-launcher) or Wine |

**Microsoft Store games** need no sign-in: Couch finds the ones installed on the PC. To tell games from apps and get their
artwork, it looks up the names of the installed Store packages in Microsoft's public catalogue. Games that you own or could
play with Game Pass but have not installed do not show up; install them in the Xbox app or the Store first.

**Games without a launcher**: in Library, go right to **Add game**. Choose from the programs installed on the computer, or
browse to the game's file: a program, shortcut or batch file on Windows; a program, script, AppImage, `.desktop` file or
Windows `.exe` on Linux. If Steam sells a game with exactly that name, Couch uses its cover. Rename or remove the game in its
menu; removing it never deletes the game.

On Linux, Couch uses Epic's own launcher for the games it installed, and for new installs when it is there; otherwise
Heroic. Epic's Linux launcher is still a preview, and Couch has not yet been tried with it and a real account.

**Installing Steam games** happens inside Couch: when you are signed in to Steam and Steam is running on the same
computer, Couch asks Steam to download the game in the background and shows the progress on its tile, with Pause and
Resume in the game's menu. Steam's window stays out of the way. This uses the service behind the Steam mobile app's
remote downloads, which Valve does not document. If Steam refuses, or two computers on the account share this one's
name, Couch opens Steam's own install window instead.

## Installing on Linux

- **AppImage** (`couch-<version>-x86_64.AppImage`): works on most distributions from Ubuntu 22.04, Debian 12 and Fedora
  on. Make it executable and run it. It brings its own WebKitGTK, so it needs nothing else installed.
- **Debian/Ubuntu**: the `.deb`, which uses the system's WebKitGTK.
- **Other**: the `.tar.gz`, which needs WebKitGTK 4.1 from the distribution.

## Limits

- The browser does not download files or open file choosers.
- Not yet tried on real machines: Waydroid, BlueStacks, Microsoft Edge on Linux, and the Flatpak version of Chrome.
- The Xbox (Guide) button belongs to the system and is not used.
- If the Linux browser without Chrome stays blank (seen with some NVIDIA drivers), start Couch with `WEBKIT_DISABLE_DMABUF_RENDERER=1`.

## Building

`cargo build --release` on the system you are building for. `.github/workflows/build.yml` builds both.

- **Windows**: Rust (MSVC) and the Windows SDK, whose `fxc.exe` compiles gpui's shaders. Running needs WebView2, which is
  part of Windows 11 and current Windows 10.
- **Debian/Ubuntu**: `libwebkit2gtk-4.1-dev libudev-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev
  libfontconfig-dev`, then `packaging/linux.sh target/release/couch` makes a `.deb` and a `.tar.gz`. `packaging/appimage.sh
  target/release/couch` makes the AppImage; build it on the oldest system it should run on (CI uses Ubuntu 22.04).

`couch --demo` opens it with made-up games. `cargo test` runs the tests; `cargo test -- --ignored` also checks the live
store services without an account.

On Linux, `COUCH_CHROME` can point to a Chrome in an unusual place.

Data lives in `%LOCALAPPDATA%\couch` or `~/.local/share/couch`; set `COUCH_DATA` to move it.
