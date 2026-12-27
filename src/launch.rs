//! Starting games, installs, and power actions.

use crate::data::{Exec, Game, Store};
use anyhow::{Context, Result, bail};
use std::process::{Command, Stdio};

pub fn spawn(program: &str, args: &[String], dir: Option<&str>) -> Result<()> {
    let mut c = Command::new(program);
    outside(&mut c).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(d) = dir.filter(|d| !d.is_empty()) {
        c.current_dir(d);
    }
    let mut child = c.spawn().with_context(|| format!("could not start {program}"))?;
    // Collect the exit status, so finished games do not linger as zombies.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Where an AppImage holding Couch is mounted while it runs, if it is one.
fn appdir() -> Option<std::path::PathBuf> {
    std::env::var_os("APPIMAGE")?;
    std::env::var_os("APPDIR").map(std::path::PathBuf::from).filter(|d| d.is_absolute() && d.as_os_str().len() > 1)
}

/// The file to run to start Couch again: inside an AppImage, the AppImage itself.
fn own_path() -> Result<std::path::PathBuf> {
    match std::env::var_os("APPIMAGE").filter(|_| appdir().is_some()) {
        Some(a) => Ok(a.into()),
        None => Ok(std::env::current_exe()?),
    }
}

/// Prepares a program that is not part of Couch. From an AppImage it must not see the libraries and
/// settings Couch brought along, or a game could load them in place of its own, and it starts in the
/// folder Couch was started from rather than inside the AppImage.
pub fn outside(c: &mut Command) -> &mut Command {
    #[cfg(not(windows))]
    if let Some(dir) = appdir() {
        outside_appimage(c, &dir);
    }
    c
}

#[cfg(not(windows))]
fn outside_appimage(c: &mut Command, dir: &std::path::Path) {
    for (k, v) in without_appimage(std::env::vars_os(), dir) {
        match v {
            Some(v) => c.env(k, v),
            None => c.env_remove(k),
        };
    }
    let start = std::env::var_os("OWD").map(std::path::PathBuf::from).filter(|d| d.is_dir());
    if let Some(d) = start.or_else(dirs::home_dir) {
        c.current_dir(d);
    }
}

/// The environment variables to change, and their new values or None to remove them.
#[cfg(not(windows))]
fn without_appimage(vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>, dir: &std::path::Path) -> Vec<(std::ffi::OsString, Option<std::ffi::OsString>)> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let d = dir.as_os_str().as_bytes();
    let inside = |part: &[u8]| part.starts_with(d) && matches!(part.get(d.len()), None | Some(b'/'));
    let vars: Vec<_> = vars.collect();
    // The AppImage swaps in its own GTK theme and keeps the user's here (packaging/appimage.sh).
    let user_theme = vars.iter().find(|(k, _)| k == "COUCH_USER_GTK_THEME").map(|(_, v)| v.clone());
    let mut out = vec![];
    for (k, v) in vars {
        let b = v.as_bytes();
        if k == "GTK_THEME" && let Some(t) = &user_theme {
            out.push((k, (!t.is_empty()).then(|| t.clone())));
        } else if matches!(k.to_str(), Some("APPDIR" | "APPIMAGE" | "ARGV0" | "OWD" | "COUCH_USER_GTK_THEME" | "GST_REGISTRY_REUSE_PLUGIN_SCANNER"))
            || (k == "GTK_THEME" && b.is_empty())
        {
            out.push((k, None));
        } else if b.split(|&c| c == b':').any(inside) {
            let kept: Vec<&[u8]> = b.split(|&c| c == b':').filter(|p| !p.is_empty() && !inside(p)).collect();
            out.push((k, (!kept.is_empty()).then(|| std::ffi::OsString::from_vec(kept.join(&b':')))));
        }
    }
    out
}

/// Keys go into URLs that other programs parse, so only plain ones are allowed.
fn safe(key: &str) -> Result<&str> {
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        bail!("this game has an unexpected id");
    }
    Ok(key)
}

pub fn game(g: &Game) -> Result<()> {
    if g.store == Store::Other {
        return g.exec.as_ref().map_or_else(|| bail!("This game has no program"), crate::own::start);
    }
    if let Some(Exec { program, args, dir }) = &g.exec {
        return spawn(program, args, Some(dir));
    }
    start(g, false)
}

pub fn install(g: &Game) -> Result<()> {
    start(g, true)
}

/// The address that asks the store's own client to run or install a game.
fn client_url(g: &Game, install: bool) -> Result<String> {
    if g.store == Store::Microsoft {
        return packaged(&g.key);
    }
    let key = safe(&g.key)?;
    Ok(match g.store {
        Store::Steam => format!("steam://{}/{key}", if install { "install" } else { "rungameid" }),
        Store::Epic => {
            let id = match g.catalog.as_deref().and_then(|c| c.split_once(':')) {
                Some((ns, item)) => format!("{}%3A{}%3A{key}", safe(ns)?, safe(item)?),
                None => key.to_string(),
            };
            format!("com.epicgames.launcher://apps/{id}?action={}&silent=true", if install { "install" } else { "launch" })
        }
        Store::Gog => format!("goggalaxy://openGameView/{key}"),
        Store::Microsoft | Store::Other => bail!("this game has no launcher"),
    })
}

/// The address Windows opens a packaged app by.
pub fn packaged(aumid: &str) -> Result<String> {
    if !crate::store::microsoft::valid(aumid) {
        bail!("this app has an unexpected id");
    }
    Ok(format!(r"shell:AppsFolder\{aumid}"))
}

/// Starts a Microsoft Store app.
pub fn app(aumid: &str) -> Result<()> {
    let _what = packaged(aumid)?;
    #[cfg(windows)]
    return open(&_what).context("Windows could not start this app. It may have been uninstalled.");
    #[cfg(not(windows))]
    bail!("This app only runs on Windows")
}

/// Opens a file or address with the program Windows has set for it. Never call this on the window's
/// thread: Windows handles that thread's messages meanwhile, which crashes Couch.
#[cfg(windows)]
pub fn open(what: &str) -> Result<()> {
    open_in(what, None)
}

#[cfg(windows)]
pub fn open_in(what: &str, dir: Option<&str>) -> Result<()> {
    use windows::{
        Win32::{
            System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize},
            UI::{
                Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
        core::{HSTRING, PCWSTR, w},
    };
    let (what, dir) = (HSTRING::from(what), dir.map(HSTRING::from));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // The thread may end right after this, so Windows must be done with it by then.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(what.as_ptr()),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the strings are valid and null-terminated for the length of the call, and COM is closed
    // only if it was opened here.
    let r = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let r = ShellExecuteExW(&mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        r
    };
    r.context("nothing could open it")
}

#[cfg(windows)]
fn start(g: &Game, install: bool) -> Result<()> {
    if open(&client_url(g, install)?).is_err() {
        bail!("{} does not seem to be installed on this PC", match g.store {
            Store::Steam => "Steam",
            Store::Epic => "The Epic Games Launcher",
            Store::Gog => "GOG Galaxy",
            Store::Microsoft | Store::Other => "This game",
        });
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

#[cfg(not(windows))]
pub fn flatpak(id: &str) -> bool {
    let user = dirs::data_dir().unwrap_or_default().join("flatpak/app").join(id);
    user.exists() || std::path::Path::new("/var/lib/flatpak/app").join(id).exists()
}

#[cfg(not(windows))]
fn start(g: &Game, install: bool) -> Result<()> {
    if matches!(g.store, Store::Microsoft | Store::Other) {
        bail!("This game only runs on Windows");
    }
    let run = |bin: &str, pak: &str, url: String| {
        if on_path(bin) {
            Some(spawn(bin, &[url], None))
        } else if flatpak(pak) {
            Some(spawn("flatpak", &["run".into(), pak.into(), url], None))
        } else {
            None
        }
    };
    let key = safe(&g.key)?;
    if g.store == Store::Steam {
        return run("steam", "com.valvesoftware.Steam", client_url(g, install)?)
            .unwrap_or_else(|| bail!("Steam is not installed on this computer"));
    }
    if g.store == Store::Epic {
        // Epic's own launcher runs the games it installed, and installs new ones when it is here.
        let mine = || crate::store::epic::launcher_installs().iter().any(|i| i.key == g.key);
        if let Some(cmd) = epic_launcher().filter(|_| install || !g.installed || mine()) {
            let (prog, rest) = cmd.split_first().expect("never empty");
            return spawn(prog, &[rest, &[client_url(g, install)?]].concat(), None);
        }
    }
    let runner = if g.store == Store::Epic { "legendary" } else { "gog" };
    // Heroic offers to install a game that is not there yet.
    if let Some(r) = run("heroic", "com.heroicgameslauncher.hgl", format!("heroic://launch/{runner}/{key}")) {
        return r;
    }
    if g.store == Store::Epic && !install && on_path("legendary") {
        return spawn("legendary", &["launch".into(), key.into()], None);
    }
    if g.store == Store::Epic {
        bail!("Epic games on Linux need the Epic Games Launcher or the Heroic Games Launcher, and neither is installed");
    }
    bail!("{} games on Linux need the Heroic Games Launcher, which is not installed", g.store.name())
}

/// How to reach Epic's own Linux launcher: its program, its Flatpak, or whatever opens its links.
#[cfg(not(windows))]
fn epic_launcher() -> Option<Vec<String>> {
    let v = |a: &[&str]| Some(a.iter().map(|s| s.to_string()).collect());
    if on_path("EpicGamesLauncher") {
        return v(&["EpicGamesLauncher"]);
    }
    if flatpak("com.epicgames.eglv2") {
        return v(&["flatpak", "run", "com.epicgames.eglv2"]);
    }
    // The AppImage version registers itself for these links when it is set up.
    let handler = outside(&mut Command::new("xdg-mime"))
        .args(["query", "default", "x-scheme-handler/com.epicgames.launcher"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match handler {
        Ok(o) if o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty() => v(&["xdg-open"]),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Sleep,
    Restart,
    ShutDown,
}

pub fn power(p: Power) -> Result<()> {
    let (prog, args): (&str, &[&str]) = if cfg!(windows) {
        match p {
            Power::Sleep => ("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
            Power::Restart => ("shutdown.exe", &["/r", "/t", "0"]),
            Power::ShutDown => ("shutdown.exe", &["/s", "/t", "0"]),
        }
    } else {
        match p {
            Power::Sleep => ("systemctl", &["suspend"]),
            Power::Restart => ("systemctl", &["reboot"]),
            Power::ShutDown => ("systemctl", &["poweroff"]),
        }
    };
    spawn(prog, &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), None)
}

#[cfg(windows)]
const GAME_BAR: &str = r"Software\Microsoft\GameBar";

/// Whether Windows opens Game Bar on the Xbox button, which it does unless told not to.
#[cfg(windows)]
pub fn game_bar() -> bool {
    windows_registry::CURRENT_USER.open(GAME_BAR).and_then(|k| k.get_u32("UseNexusForGameBarEnabled")).map_or(true, |v| v != 0)
}

/// The same switch as "Allow your controller to open Game Bar" in Windows' settings.
#[cfg(windows)]
pub fn set_game_bar(on: bool) -> Result<()> {
    Ok(windows_registry::CURRENT_USER.create(GAME_BAR)?.set_u32("UseNexusForGameBarEnabled", on as u32)?)
}

/// Brings a program's window to the front where KDE's window manager runs. On Wayland a program may not do that for its own
/// window, but KWin takes scripts that may.
#[cfg(target_os = "linux")]
pub fn raise(pid: u32) {
    if let Err(e) = kwin_raise(pid) {
        log::debug!("KWin did not help: {e:#}");
    }
}

#[cfg(target_os = "linux")]
fn kwin_raise(pid: u32) -> Result<()> {
    use gtk::{gio, glib::{Variant, VariantTy, variant::ToVariant}};
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let call = |path: &str, interface: &str, method: &str, args: Option<&Variant>, reply: Option<&VariantTy>| {
        bus.call_sync(Some("org.kde.KWin"), path, interface, method, args, reply, gio::DBusCallFlags::NO_AUTO_START, 3000, gio::Cancellable::NONE)
    };
    // Only this user can write here, so nobody else can change the script before KWin reads it.
    let file = dirs::runtime_dir().context("no runtime folder")?.join(format!("couch-raise-{pid}.js"));
    std::fs::write(&file, raise_script(pid))?;
    let name = format!("couch-raise-{pid}");
    let scripting = |method: &str, args: Variant, reply: &str| {
        call("/Scripting", "org.kde.kwin.Scripting", method, Some(&args), Some(VariantTy::new(reply).unwrap()))
    };
    let done = (|| {
        let id = scripting("loadScript", (file.to_string_lossy().as_ref(), name.as_str()).to_variant(), "(i)")?;
        let id: i32 = id.child_get(0);
        // KWin 6 and KWin 5 put the script in different places.
        call(&format!("/Scripting/Script{id}"), "org.kde.kwin.Script", "run", None, None)
            .or_else(|_| call(&format!("/{id}"), "org.kde.kwin.Script", "run", None, None))?;
        anyhow::Ok(())
    })();
    let _ = scripting("unloadScript", (name.as_str(),).to_variant(), "(b)");
    let _ = std::fs::remove_file(file);
    done
}

/// KWin 6 has `windowList` and `activeWindow`; KWin 5 calls them `clientList` and `activeClient`.
#[cfg(target_os = "linux")]
fn raise_script(pid: u32) -> String {
    format!(
        "var all = workspace.windowList ? workspace.windowList() : workspace.clientList();\n\
         for (var i = 0; i < all.length; i++) {{\n\
           var w = all[i];\n\
           if (w.pid !== {pid} || !w.normalWindow) continue;\n\
           w.minimized = false;\n\
           if (workspace.windowList) workspace.activeWindow = w; else workspace.activeClient = w;\n\
           break;\n\
         }}\n"
    )
}

#[cfg(windows)]
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(not(windows))]
fn autostart_file() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_default().join("autostart/couch.desktop")
}

pub fn autostart() -> bool {
    #[cfg(windows)]
    return windows_registry::CURRENT_USER.open(RUN).and_then(|k| k.get_string("Couch")).is_ok();
    #[cfg(not(windows))]
    autostart_file().exists()
}

pub fn set_autostart(on: bool) -> Result<()> {
    let exe = own_path()?;
    #[cfg(windows)]
    {
        let k = windows_registry::CURRENT_USER.create(RUN)?;
        if on {
            k.set_string("Couch", format!("\"{}\"", exe.display()))?;
        } else {
            k.remove_value("Couch")?;
        }
    }
    #[cfg(not(windows))]
    {
        let f = autostart_file();
        if on {
            std::fs::create_dir_all(f.parent().unwrap())?;
            std::fs::write(f, format!("[Desktop Entry]\nType=Application\nName=Couch\nExec={}\n", desktop_exec(&exe.to_string_lossy())))?;
        } else {
            std::fs::remove_file(f)?;
        }
    }
    Ok(())
}

/// A path quoted for the Exec line of a .desktop file.
#[cfg(not(windows))]
fn desktop_exec(path: &str) -> String {
    let mut q = String::from('"');
    for c in path.chars() {
        match c {
            // Desktop files unescape twice, so one backslash is written as four.
            '\\' => q.push_str("\\\\\\\\"),
            '"' | '`' | '$' => q.extend(['\\', '\\', c]),
            '%' => q.push_str("%%"),
            _ => q.push(c),
        }
    }
    q.push('"');
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn appimage_settings_stay_inside() {
        let os = |s: &str| std::ffi::OsString::from(s);
        let vars = [
            ("XDG_DATA_DIRS", "/tmp/.mount_x/usr/share:/usr/share:/opt/share"),
            ("GTK_PATH", "/tmp/.mount_x/usr/lib/gtk-3.0"),
            ("APPIMAGE", "/home/a/Couch.AppImage"),
            ("GTK_THEME", "Adwaita:light"),
            ("COUCH_USER_GTK_THEME", ""),
            ("HOME", "/home/a"),
            ("PATH", "/tmp/.mount_xyz/bin:/usr/bin"),
        ];
        let got = without_appimage(vars.iter().map(|(k, v)| (os(k), os(v))), std::path::Path::new("/tmp/.mount_x"));
        assert_eq!(got, vec![
            (os("XDG_DATA_DIRS"), Some(os("/usr/share:/opt/share"))),
            (os("GTK_PATH"), None),
            (os("APPIMAGE"), None),
            (os("GTK_THEME"), None),
            (os("COUCH_USER_GTK_THEME"), None),
        ]);
        let back = without_appimage([(os("COUCH_USER_GTK_THEME"), os("Breeze")), (os("GTK_THEME"), os("Adwaita"))].into_iter(), std::path::Path::new("/x"));
        assert_eq!(back[1], (os("GTK_THEME"), Some(os("Breeze"))));
    }

    #[cfg(not(windows))]
    #[test]
    fn desktop_quoting() {
        assert_eq!(desktop_exec("/home/a b/Couch $1 \"x\" 100% \\.AppImage"), "\"/home/a b/Couch \\\\$1 \\\\\"x\\\\\" 100%% \\\\\\\\.AppImage\"");
    }

    #[test]
    fn client_urls() {
        let s = Game::new(Store::Steam, "620", "P");
        assert_eq!(client_url(&s, false).unwrap(), "steam://rungameid/620");
        assert_eq!(client_url(&s, true).unwrap(), "steam://install/620");
        let e = Game { catalog: Some("ns:item".into()), ..Game::new(Store::Epic, "App", "E") };
        assert_eq!(client_url(&e, false).unwrap(), "com.epicgames.launcher://apps/ns%3Aitem%3AApp?action=launch&silent=true");
        assert!(client_url(&Game::new(Store::Steam, "1 -applaunch 2", "x"), false).is_err());
        let m = Game::new(Store::Microsoft, "Ms.Calc_8wek!App", "C");
        assert_eq!(client_url(&m, false).unwrap(), r"shell:AppsFolder\Ms.Calc_8wek!App");
        assert!(client_url(&Game::new(Store::Microsoft, r"..\..\x.exe", "x"), false).is_err());
    }
}
