//! Web apps and Android apps: icons, finding and reading APK files, and the program
//! that runs Android apps (Waydroid on Linux, BlueStacks on Windows).

use crate::{core::Pick, data::{self, AppEntry, AppKind}, own, store::HTTP};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::{process::Command, time::{Duration, Instant}};

// ---- Icons ----

pub fn icon_file(id: &str) -> PathBuf {
    let name: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' }).collect();
    data::dir().join("icons").join(format!("{name}.png"))
}

/// Keeps a picture as the app's icon, no larger than needed.
pub fn save_icon(id: &str, img: image::DynamicImage) -> Option<()> {
    let img = if img.width().max(img.height()) > 256 { img.resize(256, 256, image::imageops::FilterType::CatmullRom) } else { img };
    let path = icon_file(id);
    std::fs::create_dir_all(path.parent()?).ok()?;
    img.to_rgba8().save_with_format(path, image::ImageFormat::Png).ok()
}

/// Icon addresses in a page, best first.
fn icons_in(html: &str, base: &url::Url) -> Vec<url::Url> {
    let mut found = vec![];
    // Works on lower-case ASCII only, so byte positions match the original text.
    let lower = html.to_ascii_lowercase();
    for (at, _) in lower.match_indices("<link") {
        let Some(len) = lower[at..].find('>') else { break };
        let tag = &html[at + 5..at + len];
        let attr = |name: &str| -> Option<String> {
            let low = tag.to_ascii_lowercase();
            let (i, _) = low.match_indices(name).find(|(i, _)| {
                low[..*i].ends_with(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'') && low[i + name.len()..].trim_start().starts_with('=')
            })?;
            let v = tag[i + name.len()..].trim_start().strip_prefix('=')?.trim_start();
            let v = match v.chars().next()? {
                q @ ('"' | '\'') => v[1..].split(q).next()?,
                _ => v.split_ascii_whitespace().next()?,
            };
            Some(v.replace("&amp;", "&"))
        };
        let rel = attr("rel").unwrap_or_default().to_ascii_lowercase();
        let touch = rel.contains("apple-touch-icon");
        if !touch && !rel.split_ascii_whitespace().any(|r| r == "icon") {
            continue;
        }
        let Some(u) = attr("href").and_then(|h| base.join(&h).ok()) else { continue };
        if u.path().ends_with(".svg") {
            continue;
        }
        let size = attr("sizes").and_then(|s| s.split(['x', 'X']).next()?.parse().ok()).unwrap_or(if touch { 180 } else { 32 });
        // Touch icons have no see-through edges, so they look right on a tile.
        found.push((if touch { size + 60 } else { size }, u));
    }
    found.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
    found.into_iter().map(|f| f.1).collect()
}

fn get(url: &url::Url, limit: u64) -> Option<(Vec<u8>, url::Url)> {
    use ureq::ResponseExt;
    let agent = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
    let mut r = HTTP.get(url.as_str()).header("user-agent", agent).call().ok().filter(|r| r.status().is_success())?;
    let at = url::Url::parse(&r.get_uri().to_string()).ok()?;
    Some((r.body_mut().with_config().limit(limit).read_to_vec().ok()?, at))
}

/// Finds a web app's icon. Without one, Couch draws the first letter instead.
pub fn fetch_web_icon(id: &str, page: &str) -> bool {
    const SHARP: u32 = 96;
    let Ok(page) = url::Url::parse(page) else { return false };
    let mut best: Option<image::DynamicImage> = None;
    let mut seen = vec![];
    // The front page often has a better icon than the page itself.
    for page in [Some(page.clone()), page.join("/").ok()].into_iter().flatten() {
        let (html, base) = get(&page, 4 << 20).unwrap_or((vec![], page));
        let mut icons = icons_in(&String::from_utf8_lossy(&html), &base);
        icons.truncate(4);
        icons.extend(["/apple-touch-icon.png", "/favicon.ico"].iter().filter_map(|p| base.join(p).ok()));
        for u in icons {
            if seen.contains(&u) {
                continue;
            }
            let img = get(&u, 8 << 20).and_then(|(b, _)| image::load_from_memory(&b).ok());
            seen.push(u);
            if let Some(i) = img
                && best.as_ref().is_none_or(|b| b.width() < i.width())
            {
                best = Some(i);
            }
            if best.as_ref().is_some_and(|b| b.width() >= SHARP) {
                return best.and_then(|b| save_icon(id, b)).is_some();
            }
        }
    }
    best.and_then(|b| save_icon(id, b)).is_some()
}

// ---- Choosing a file ----

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub path: PathBuf,
    pub folder: bool,
}

/// Where to start looking: Downloads, the home folder and any drives. For games, also the programs
/// that are already installed.
pub fn places(pick: Pick) -> Vec<Item> {
    let mut v = vec![];
    if pick == Pick::Game {
        v.push(Item { name: "Installed programs".into(), path: own::PROGRAMS.into(), folder: true });
    }
    let mut add = |name: String, path: PathBuf| {
        if path.is_dir() && !v.iter().any(|i: &Item| i.path == path) {
            v.push(Item { name, path, folder: true });
        }
    };
    if let Some(d) = dirs::download_dir().or_else(|| dirs::home_dir().map(|h| h.join("Downloads"))) {
        add("Downloads".into(), d);
    }
    if pick == Pick::Game && let Some(d) = dirs::desktop_dir() {
        add("Desktop".into(), d);
    }
    if let Some(d) = dirs::home_dir() {
        add("Home folder".into(), d);
    }
    if cfg!(windows) {
        for l in 'A'..='Z' {
            add(format!("Drive {l}:"), format!("{l}:\\").into());
        }
    } else {
        // Desktops put USB drives in one of these, by user name.
        for base in ["/run/media", "/media", "/mnt"] {
            for d in folders(Path::new(base)) {
                let own = dirs::home_dir().is_some_and(|h| h.file_name() == d.file_name());
                for d in if own { folders(&d) } else { vec![d] } {
                    add(format!("Drive: {}", d.file_name().unwrap_or_default().to_string_lossy()), d);
                }
            }
        }
    }
    v
}

fn folders(p: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// What a file list shows: the places to start from, or the folders and fitting files in a folder.
pub fn list(pick: Pick, dir: Option<&Path>) -> Vec<Item> {
    let dir = match dir {
        _ if pick == Pick::StoreApp => {
            let apps = crate::store::microsoft::apps();
            return apps.into_iter().map(|a| Item { name: a.name, path: a.aumid.into(), folder: false }).collect();
        }
        None => return places(pick),
        Some(d) if d == Path::new(own::PROGRAMS) => return own::programs(),
        Some(d) => d,
    };
    let mut v: Vec<Item> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let (name, path) = (e.file_name().to_string_lossy().into_owned(), e.path());
            let folder = path.is_dir();
            let fits = || match pick {
                Pick::Game => own::startable(&path),
                _ => path.extension().is_some_and(|x| x.eq_ignore_ascii_case("apk")),
            };
            (!name.starts_with('.') && !name.starts_with('$') && (folder || fits())).then_some(Item { name, path, folder })
        })
        .collect();
    // Files first: they are what the user came for.
    v.sort_by_cached_key(|i| (i.folder, i.name.to_lowercase()));
    v
}

/// Reads the name, package and icon out of an APK.
pub fn read_apk(path: &Path) -> Result<AppEntry> {
    let apk = apk_info::Apk::new(path).map_err(|e| anyhow::anyhow!("{e}")).inspect_err(|e| log::warn!("{}: {e}", path.display())).context("This file is damaged, or is not an APK.")?;
    let package = apk.get_package_name().context("This APK has no package name.")?;
    // Passed to other programs, so only what Android itself allows.
    if package.is_empty() || package.starts_with('.') || !package.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_') {
        bail!("This APK has an unexpected package name");
    }
    let label = apk.get_application_label().filter(|l| !l.trim().is_empty() && !l.starts_with('@'));
    let name = label.unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
    let picture = |p: &str| [".png", ".webp", ".jpg"].iter().any(|e| p.ends_with(e));
    // Newer apps describe their icon in XML; the ready-made pictures have the same name.
    let icon = apk.get_application_icon().unwrap_or_default();
    let stem = |p: &str| Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut files: Vec<String> = apk.namelist().filter(|f| picture(f)).filter(|f| {
        let s = stem(f);
        *f == icon || (!icon.is_empty() && s == stem(&icon)) || s == "ic_launcher" || s == "ic_launcher_round"
    }).map(String::from).collect();
    files.sort_by_key(|f| std::cmp::Reverse((*f == icon, stem(f) == stem(&icon), apk.read(f).map_or(0, |r| r.0.len()))));
    let _ = files.iter().any(|f| apk.read(f).ok().and_then(|(b, _)| image::load_from_memory(&b).ok()).and_then(|i| save_icon(&package, i)).is_some());
    Ok(AppEntry { id: package.clone(), name: name.trim().to_string(), kind: AppKind::Android { package } })
}

// ---- Running Android apps ----

/// What is missing before Android apps can run, if anything.
pub fn android_missing() -> Option<&'static str> {
    #[cfg(windows)]
    if bluestacks().is_none() {
        return Some("Windows cannot run Android apps by itself. Couch uses BlueStacks 5 for this. Install it from bluestacks.com, open it once, then try again.");
    }
    #[cfg(not(windows))]
    {
        if !crate::launch::on_path("waydroid") {
            return Some("Linux cannot run Android apps by itself. Couch uses Waydroid for this. Install it from waydro.id, set it up once, then try again.");
        }
        let set = |v: &str| std::env::var_os(v).unwrap_or_default();
        if set("WAYLAND_DISPLAY").is_empty() && set("XDG_SESSION_TYPE") != "wayland" {
            return Some("Waydroid only works in a Wayland session. Sign out, choose a Wayland session on the sign-in screen, then try again.");
        }
    }
    None
}

/// Runs a program and returns what it printed, or an error if it fails or takes too long.
#[cfg(not(windows))]
fn output(args: &[&str], limit: Duration) -> Result<String> {
    use std::{io::Read, process::Stdio};
    let mut c = crate::launch::outside(&mut Command::new("waydroid")).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("could not run Waydroid")?;
    let read = |mut from: Box<dyn Read + Send>| std::thread::spawn(move || {
        let mut s = vec![];
        let _ = from.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let out = c.stdout.take().map(|o| read(Box::new(o)));
    let err = c.stderr.take().map(|o| read(Box::new(o)));
    let end = Instant::now() + limit;
    let status = loop {
        if let Some(s) = c.try_wait()? {
            break s;
        }
        if Instant::now() > end {
            let _ = c.kill();
            let _ = c.wait();
            bail!("Waydroid did not answer");
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    let text = |t: Option<std::thread::JoinHandle<String>>| t.and_then(|t| t.join().ok()).unwrap_or_default();
    let (out, err) = (text(out), text(err));
    if !status.success() {
        let last = err.lines().chain(out.lines()).filter(|l| !l.trim().is_empty()).last().unwrap_or("no reason given").to_string();
        bail!("Waydroid: {}", last.trim());
    }
    Ok(out)
}

#[cfg(not(windows))]
mod android {
    use super::*;

    fn packages() -> Result<Vec<String>> {
        let l = output(&["app", "list"], Duration::from_secs(20))?;
        Ok(l.lines().filter_map(|l| l.trim().strip_prefix("packageName:")).map(|p| p.trim().to_string()).collect())
    }

    /// Starts Android if needed and waits until it answers.
    fn ready() -> Result<()> {
        let running = output(&["status"], Duration::from_secs(20))?.lines().any(|l| l.starts_with("Session:") && l.contains("RUNNING"));
        if !running {
            crate::launch::spawn("waydroid", &["session".into(), "start".into()], None)?;
        }
        let end = Instant::now() + Duration::from_secs(120);
        while packages().map_or(true, |p| p.is_empty()) {
            if Instant::now() > end {
                bail!("Android did not start. Run “waydroid session start” in a terminal to see why.");
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    }

    pub fn install(apk: &Path, package: &str) -> Result<()> {
        ready()?;
        output(&["app", "install", &apk.to_string_lossy()], Duration::from_secs(300))?;
        // Waydroid reports success even when Android turns the app down.
        let end = Instant::now() + Duration::from_secs(20);
        while !packages()?.iter().any(|p| p == package) {
            if Instant::now() > end {
                bail!("Android did not accept this app. It may need a different processor type or Android version.");
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        Ok(())
    }

    pub fn launch(package: &str) -> Result<()> {
        ready()?;
        output(&["app", "launch", package], Duration::from_secs(60)).map(drop)
    }

    pub fn remove(package: &str) -> Result<()> {
        ready()?;
        output(&["app", "remove", package], Duration::from_secs(60)).map(drop)
    }

    /// Closes Android, which brings Couch back to the front.
    pub fn stop() {
        let _ = output(&["session", "stop"], Duration::from_secs(20));
    }
}

/// The BlueStacks player and the name of its first Android instance.
#[cfg(windows)]
fn bluestacks() -> Option<(PathBuf, String)> {
    let k = windows_registry::LOCAL_MACHINE.open(r"SOFTWARE\BlueStacks_nxt").ok()?;
    let player = PathBuf::from(k.get_string("InstallDir").ok()?).join("HD-Player.exe");
    let data = ["UserDefinedDir", "DataDir"].iter().filter_map(|n| k.get_string(n).ok()).map(PathBuf::from);
    let conf = data.flat_map(|d| [d.join("bluestacks.conf"), d.join("..").join("bluestacks.conf")]).find_map(|f| std::fs::read_to_string(f).ok())?;
    Some((player.is_file().then_some(player)?, instance(&conf)?))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn instance(conf: &str) -> Option<String> {
    conf.lines().find_map(|l| l.trim().strip_prefix("bst.instance.")?.split_once('.').map(|p| p.0.to_string()))
        .filter(|i| i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
}

#[cfg(windows)]
mod android {
    use super::*;

    pub fn install(apk: &Path, _package: &str) -> Result<()> {
        // BlueStacks registers itself for APK files; there is no documented command for this.
        crate::launch::open(&apk.to_string_lossy())
            .context("Windows has no program set for APK files. Open BlueStacks and use its “Install APK” button, then add the app here again.")
    }

    pub fn launch(package: &str) -> Result<()> {
        let (player, name) = bluestacks().context("BlueStacks is not installed")?;
        // The same command as in the desktop shortcuts that BlueStacks makes.
        let args = ["--instance", &name, "--cmd", "launchApp", "--package", package].map(String::from);
        crate::launch::spawn(&player.to_string_lossy(), &args, None)
    }

    pub fn remove(_package: &str) -> Result<()> {
        Ok(())
    }

    pub fn stop() {}
}

pub use android::{install, launch, remove, stop};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_best_icon() {
        let base = url::Url::parse("https://a.tv/x/").unwrap();
        let html = r#"<LINK rel="shortcut icon" href=/fav.ico><link href='b.png?a=1&amp;b=2' rel="icon" sizes="192x192">
            <link rel=stylesheet href=s.css><link rel="mask-icon" href="m.svg"><link rel="apple-touch-icon" data-href="no" href="//c.tv/t.png"><link rel="icon" href="v.svg" sizes="any"><link"#;
        let got: Vec<String> = icons_in(html, &base).into_iter().map(Into::into).collect();
        assert_eq!(got, ["https://c.tv/t.png", "https://a.tv/x/b.png?a=1&b=2", "https://a.tv/fav.ico"]);
    }

    #[test]
    fn bluestacks_instance() {
        assert_eq!(instance("bst.feature=\"1\"\nbst.instance.Pie64.adb_port=\"5555\"\nbst.instance.Rvc64.x=\"1\"").as_deref(), Some("Pie64"));
        assert_eq!(instance(""), None);
    }

    #[test]
    fn lists_folders_and_apks() {
        let d = std::env::temp_dir().join(format!("couch-list-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Sub")).unwrap();
        for f in ["b.APK", "a.apk", "notes.txt", ".hidden.apk"] {
            std::fs::write(d.join(f), "").unwrap();
        }
        let names: Vec<_> = list(Pick::Apk, Some(&d)).into_iter().map(|i| i.name).collect();
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(names, ["a.apk", "b.APK", "Sub"]);
        assert!(list(Pick::Apk, Some(Path::new("/no/such/folder"))).is_empty());
    }

    /// `COUCH_TEST_APK=file.apk cargo test -- --ignored apk`
    #[test]
    #[ignore = "needs an APK file"]
    fn reads_an_apk() {
        let Some(f) = std::env::var_os("COUCH_TEST_APK") else { return };
        let a = read_apk(Path::new(&f)).unwrap();
        println!("{a:?} icon: {}", icon_file(&a.id).is_file());
        assert!(matches!(a.kind, AppKind::Android { .. }));
    }

    #[test]
    #[ignore = "uses the network"]
    fn live_web_icon() {
        assert!(fetch_web_icon("test-icon", "https://www.youtube.com/tv"));
        std::fs::remove_file(icon_file("test-icon")).unwrap();
    }
}
