//! Games without a launcher: finding a program to add, naming it, and starting it.

use crate::{apps::Item, data::Exec};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

/// Stands for the list of installed programs where a folder is expected.
pub const PROGRAMS: &str = "couch:programs";

fn ext(p: &Path) -> String {
    p.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// Whether a file could be a game, for the file list.
pub fn startable(p: &Path) -> bool {
    let e = ext(p);
    if cfg!(windows) {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let tool = ["unins", "unitycrashhandler", "vcredist", "vc_redist", "dxsetup", "crashreport"].iter().any(|t| name.starts_with(t));
        return matches!(e.as_str(), "exe" | "lnk" | "bat" | "cmd") && !tool;
    }
    match e.as_str() {
        "appimage" | "sh" | "exe" | "x86_64" | "x86" => true,
        "desktop" => std::fs::read_to_string(p).is_ok_and(|t| desktop(&t).is_some()),
        // Many Linux games have no extension at all.
        "" => program_file(p),
        _ => false,
    }
}

/// A compiled Linux program, whether or not it is marked as one.
fn program_file(p: &Path) -> bool {
    use std::io::Read;
    let mut b = [0; 4];
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && b == *b"\x7fELF"
}

/// A first guess at a game's name from its file.
pub fn name_for(p: &Path) -> String {
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut name = stem.as_str();
    let low = name.to_ascii_lowercase();
    for end in ["-win64-shipping", "-win32-shipping", "-linux-shipping", ".x86_64", "_x64", "_x86"] {
        if low.ends_with(end) {
            name = &name[..name.len() - end.len()];
        }
    }
    if ext(p) == "appimage" {
        // "Game-v1.2-x86_64" is the game, its version and the processor type.
        let cut = name.match_indices(['-', '_']).map(|m| m.0).find(|&i| {
            let rest = name[i + 1..].trim_start_matches(['v', 'V']);
            rest.starts_with(|c: char| c.is_ascii_digit()) || rest.starts_with("x86")
        });
        name = &name[..cut.unwrap_or(name.len())];
    }
    let plain = ["game", "launcher", "launch", "start", "run", "play", "start_game", "startgame", "rungame", "apprun", "main", ""];
    let name = if plain.contains(&name.to_ascii_lowercase().as_str()) {
        p.parent().and_then(Path::file_name).map(|f| f.to_string_lossy().into_owned()).unwrap_or(stem)
    } else {
        name.to_string()
    };
    name.replace('_', " ").trim().to_string()
}

pub fn exec(p: &Path) -> Exec {
    Exec {
        program: p.to_string_lossy().into_owned(),
        args: vec![],
        dir: p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

/// What a Linux program entry (.desktop file) says.
#[derive(Debug, PartialEq)]
#[cfg_attr(windows, allow(dead_code))]
struct Desktop {
    name: String,
    exec: Vec<String>,
    dir: String,
    game: bool,
}

/// Reads a program entry. None if it is hidden, needs a terminal, or belongs to a launcher.
#[cfg_attr(windows, allow(dead_code))]
fn desktop(text: &str) -> Option<Desktop> {
    let main = text.lines().map(str::trim).skip_while(|l| *l != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('['));
    let map: std::collections::HashMap<&str, &str> = main.filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())).collect();
    let get = |k: &str| map.get(k).copied().unwrap_or_default();
    let on = |k: &str| get(k) == "true";
    if get("Type") != "Application" || on("NoDisplay") || on("Hidden") || on("Terminal") {
        return None;
    }
    let line = get("Exec").replace("\\\\", "\\");
    if ["steam://", "heroic://", "lutris:"].iter().any(|l| line.contains(l)) {
        return None;
    }
    let exec = words(&line);
    Some(Desktop {
        name: Some(get("Name")).filter(|n| !n.is_empty())?.to_string(),
        exec: Some(exec).filter(|e| !e.is_empty())?,
        dir: get("Path").to_string(),
        game: get("Categories").split(';').any(|c| c == "Game"),
    })
}

/// Splits an Exec line into words, without the places for files to open.
#[cfg_attr(windows, allow(dead_code))]
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut started, mut quoted) = (vec![], String::new(), false, false);
    let mut it = line.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => (quoted, started) = (!quoted, true),
            '\\' if quoted => word.extend(it.next()),
            '%' => match it.next() {
                Some('%') => (word.push('%'), started = true).1,
                _ => {}
            },
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut word));
                }
                started = false;
            }
            c => (word.push(c), started = true).1,
        }
    }
    if started {
        out.push(word);
    }
    out
}

/// The programs in the Start menu or application list, games first where that is known.
pub fn programs() -> Vec<Item> {
    #[cfg(windows)]
    let mut v = {
        let mut v = vec![];
        let all = std::env::var_os("ProgramData").map(PathBuf::from);
        for d in [all, dirs::data_dir()].into_iter().flatten() {
            shortcuts(&d.join(r"Microsoft\Windows\Start Menu\Programs"), 3, &mut v);
        }
        v
    };
    #[cfg(not(windows))]
    let mut v = {
        let data = dirs::data_dir().unwrap_or_default();
        let dirs = [
            data.join("applications"), data.join("flatpak/exports/share/applications"), "/usr/local/share/applications".into(),
            "/usr/share/applications".into(), "/var/lib/flatpak/exports/share/applications".into(), "/var/lib/snapd/desktop/applications".into(),
        ];
        entries_in(&dirs)
    };
    v.sort_by_cached_key(|(game, i)| (!game, i.name.to_lowercase()));
    v.dedup_by(|a, b| a.1.name == b.1.name);
    v.into_iter().map(|p| p.1).collect()
}

#[cfg(windows)]
fn shortcuts(dir: &Path, depth: usize, out: &mut Vec<(bool, Item)>) {
    for p in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
        let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if p.is_dir() {
            if depth > 0 {
                shortcuts(&p, depth - 1, out);
            }
        } else if ext(&p) == "lnk" && !name.to_lowercase().contains("uninstall") {
            out.push((false, Item { name, path: p, folder: false }));
        }
    }
}

/// Program entries in these folders. An earlier folder's file replaces a later one of the same name.
#[cfg_attr(windows, allow(dead_code))]
fn entries_in(dirs: &[PathBuf]) -> Vec<(bool, Item)> {
    let (mut seen, mut out) = (std::collections::HashSet::new(), vec![]);
    for path in dirs.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.path()) {
        if ext(&path) != "desktop" || path.file_name() == Some("couch.desktop".as_ref()) || !seen.insert(path.file_name().map(ToOwned::to_owned)) {
            continue;
        }
        if let Some(d) = std::fs::read_to_string(&path).ok().and_then(|t| desktop(&t)) {
            out.push((d.game, Item { name: d.name, path, folder: false }));
        }
    }
    out
}

/// Starts a game the user added.
#[cfg(windows)]
pub fn start(e: &Exec) -> Result<()> {
    // Through the shell, which also handles shortcuts, scripts and programs that ask for administrator rights.
    let shortcut = ext(Path::new(&e.program)) == "lnk";
    if crate::launch::open_in(&e.program, (!shortcut).then_some(e.dir.as_str())).is_err() {
        bail!("Windows could not start {}", e.program);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn start(e: &Exec) -> Result<()> {
    let c = command(e, crate::launch::on_path)?;
    let (program, args) = c.args.split_first().expect("never empty");
    crate::launch::spawn(program, args, Some(&c.dir))
}

#[derive(Debug, PartialEq)]
#[cfg_attr(windows, allow(dead_code))]
struct Start {
    args: Vec<String>,
    dir: String,
}

#[cfg_attr(windows, allow(dead_code))]
fn command(e: &Exec, have: impl Fn(&str) -> bool) -> Result<Start> {
    let (p, file) = (Path::new(&e.program), e.program.clone());
    let args = match ext(p).as_str() {
        "desktop" => {
            // Read each time, as an update to the program may change it.
            let Some(d) = std::fs::read_to_string(p).ok().and_then(|t| desktop(&t)) else {
                bail!("{file} no longer says how to start this game");
            };
            return Ok(Start { args: d.exec, dir: d.dir });
        }
        "exe" => match ["umu-run", "wine"].into_iter().find(|w| have(w)) {
            Some(w) => vec![w.into(), file],
            None => bail!("This is a Windows game. To play it on Linux, install Wine or umu-launcher."),
        },
        // Scripts from a download are often not marked as programs.
        "sh" if !marked(p) => vec![if have("bash") { "bash" } else { "sh" }.into(), file],
        _ => {
            #[cfg(unix)]
            allow(p);
            vec![file]
        }
    };
    Ok(Start { args, dir: e.dir.clone() })
}

/// Whether Linux may run the file as a program.
fn marked(p: &Path) -> bool {
    #[cfg(unix)]
    return std::fs::metadata(p).is_ok_and(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0);
    #[cfg(not(unix))]
    p.exists()
}

/// Marks a downloaded program as one, which Linux needs before it runs it.
#[cfg(unix)]
fn allow(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(m) = std::fs::metadata(p) else { return };
    let mode = m.permissions().mode();
    if !marked(p) && program_file(p) {
        let _ = std::fs::set_permissions(p, PermissionsExt::from_mode(mode | 0o100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_files() {
        for (p, n) in [
            ("/g/Celeste/Celeste.exe", "Celeste"), ("/g/Hollow Knight/hollow_knight.x86_64", "hollow knight"), ("/g/Tunic/game.exe", "Tunic"),
            ("/g/My Game/start.sh", "My Game"), ("/g/Stray/Hk_project/Stray-Win64-Shipping.exe", "Stray"), ("/d/SuperTux-v0.6.3-x86_64.AppImage", "SuperTux"),
            ("/d/Red-Eclipse_2.0.AppImage", "Red-Eclipse"), ("/d/Xonotic-x86_64.AppImage", "Xonotic"), ("/usr/games/sol", "sol"),
        ] {
            assert_eq!(name_for(Path::new(p)), n, "{p}");
        }
    }

    #[test]
    fn reads_program_entries() {
        let t = "# x\n[Desktop Entry]\nType=Application\nName=Tux Kart\nName[de]=Nein\nExec=\"/opt/tux kart/run\" --a=\"b \\\\\"c\" 100%% %U\nPath=/opt\nCategories=Game;Racing;\n[Desktop Action x]\nExec=no\n";
        assert_eq!(desktop(t), Some(Desktop {
            name: "Tux Kart".into(), exec: vec!["/opt/tux kart/run".into(), "--a=b \"c".into(), "100%".into()], dir: "/opt".into(), game: true,
        }));
        for bad in ["NoDisplay=true", "Terminal=true", "Exec=steam steam://rungameid/1", "Exec=", "Type=Link"] {
            assert_eq!(desktop(&format!("[Desktop Entry]\nType=Application\nName=A\nExec=a\n{bad}\n")), None, "{bad}");
        }
        assert_eq!(words("flatpak run --file-forwarding org.x.Y @@u %U @@"), ["flatpak", "run", "--file-forwarding", "org.x.Y", "@@u", "@@"]);
    }

    #[cfg(unix)]
    #[test]
    fn starts_each_kind() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("couch-own-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let file = |n: &str, b: &[u8]| {
            let p = d.join(n);
            std::fs::write(&p, b).unwrap();
            std::fs::set_permissions(&p, PermissionsExt::from_mode(0o644)).unwrap();
            p
        };
        let run = |p: &Path, have: &[&str]| command(&exec(p), |w| have.contains(&w)).map(|s| (s.args, s.dir));
        let (here, text) = (d.to_string_lossy().into_owned(), |p: &Path| p.to_string_lossy().into_owned());

        let app = file("G.AppImage", b"\x7fELF....");
        assert_eq!(run(&app, &[]).unwrap(), (vec![text(&app)], here.clone()));
        assert_eq!(std::fs::metadata(&app).unwrap().permissions().mode() & 0o777, 0o744);
        let win = file("g.EXE", b"MZ");
        assert_eq!(run(&win, &["wine", "umu-run"]).unwrap().0, ["umu-run".to_string(), text(&win)]);
        assert_eq!(run(&win, &["wine"]).unwrap().0[0], "wine");
        assert!(run(&win, &[]).unwrap_err().to_string().contains("Wine"));
        let sh = file("g.sh", b"true");
        assert_eq!(run(&sh, &[]).unwrap().0, ["sh".to_string(), text(&sh)]);
        assert_eq!(run(&sh, &["bash"]).unwrap().0[0], "bash");
        std::fs::set_permissions(&sh, PermissionsExt::from_mode(0o755)).unwrap();
        assert_eq!(run(&sh, &["bash"]).unwrap().0, [text(&sh)], "its own first line says what runs it");
        let entry = file("g.desktop", b"[Desktop Entry]\nType=Application\nName=G\nExec=g %f\nCategories=Game;\n");
        assert_eq!(run(&entry, &[]).unwrap(), (vec!["g".into()], String::new()));

        let (bare, notes) = (file("bare", b"\x7fELF"), file("notes", b"text"));
        if !cfg!(windows) {
            assert!([&app, &win, &sh, &entry, &bare].into_iter().all(|p| startable(p)) && !startable(&notes));
        }
        let listed = entries_in(&[d.clone(), d.clone()]);
        std::fs::remove_dir_all(&d).unwrap();
        assert!(matches!(&listed[..], [(true, i)] if i.name == "G"));
    }
}
