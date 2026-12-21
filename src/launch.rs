//! Starting games, installs, and power actions.

use crate::data::{Exec, Game, Store};
use anyhow::{Context, Result, bail};
use std::process::{Command, Stdio};

pub fn spawn(program: &str, args: &[String], dir: Option<&str>) -> Result<()> {
    let mut c = Command::new(program);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(d) = dir.filter(|d| !d.is_empty()) {
        c.current_dir(d);
    }
    let mut child = c.spawn().with_context(|| format!("could not start {program}"))?;
    // Collect the exit status, so finished games do not linger as zombies.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Keys go into URLs that other programs parse, so only plain ones are allowed.
fn safe(key: &str) -> Result<&str> {
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        bail!("this game has an unexpected id");
    }
    Ok(key)
}

pub fn game(g: &Game) -> Result<()> {
    if let Some(Exec { program, args, dir }) = &g.exec {
        return spawn(program, args, Some(dir));
    }
    start(g, false)
}

pub fn install(g: &Game) -> Result<()> {
    start(g, true)
}

/// The address that asks the store's own client to run or install a game.
#[cfg_attr(not(windows), allow(dead_code))]
fn client_url(g: &Game, install: bool) -> Result<String> {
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
    })
}

/// Opens a file or address with the program Windows has set for it.
#[cfg(windows)]
pub fn open(what: &str) -> Result<()> {
    use windows::{Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL}, core::{HSTRING, w}};
    let what = HSTRING::from(what);
    // SAFETY: both strings are valid and null-terminated for the length of the call.
    let r = unsafe { ShellExecuteW(None, w!("open"), &what, None, None, SW_SHOWNORMAL) };
    if r.0 as usize <= 32 {
        bail!("nothing could open it");
    }
    Ok(())
}

#[cfg(windows)]
fn start(g: &Game, install: bool) -> Result<()> {
    if open(&client_url(g, install)?).is_err() {
        bail!("{} does not seem to be installed on this PC", match g.store {
            Store::Steam => "Steam",
            Store::Epic => "The Epic Games Launcher",
            Store::Gog => "GOG Galaxy",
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
    let runner = if g.store == Store::Epic { "legendary" } else { "gog" };
    // Heroic offers to install a game that is not there yet.
    if let Some(r) = run("heroic", "com.heroicgameslauncher.hgl", format!("heroic://launch/{runner}/{key}")) {
        return r;
    }
    if g.store == Store::Epic && !install && on_path("legendary") {
        return spawn("legendary", &["launch".into(), key.into()], None);
    }
    bail!("{} games on Linux need the Heroic Games Launcher, which is not installed", g.store.name())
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
    let exe = std::env::current_exe()?;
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
            let exe = exe.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
            std::fs::write(f, format!("[Desktop Entry]\nType=Application\nName=Couch\nExec=\"{exe}\"\n"))?;
        } else {
            std::fs::remove_file(f)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_urls() {
        let s = Game::new(Store::Steam, "620", "P");
        assert_eq!(client_url(&s, false).unwrap(), "steam://rungameid/620");
        assert_eq!(client_url(&s, true).unwrap(), "steam://install/620");
        let e = Game { catalog: Some("ns:item".into()), ..Game::new(Store::Epic, "App", "E") };
        assert_eq!(client_url(&e, false).unwrap(), "com.epicgames.launcher://apps/ns%3Aitem%3AApp?action=launch&silent=true");
        assert!(client_url(&Game::new(Store::Steam, "1 -applaunch 2", "x"), false).is_err());
    }
}
