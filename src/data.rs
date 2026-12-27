//! Games, preferences and sign-in tokens, and where they live on disk.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::{HashMap, HashSet}, fs, io::Write, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Store {
    Steam,
    Epic,
    Gog,
    Microsoft,
    /// Games the user added, which have no launcher.
    Other,
}

impl Store {
    pub const ALL: [Store; 5] = [Store::Steam, Store::Epic, Store::Gog, Store::Microsoft, Store::Other];
    /// The ones Couch can sign in to.
    pub const ACCOUNTS: [Store; 3] = [Store::Steam, Store::Epic, Store::Gog];
    pub fn name(self) -> &'static str {
        match self {
            Store::Steam => "Steam",
            Store::Epic => "Epic Games",
            Store::Gog => "GOG",
            Store::Microsoft => "Microsoft Store",
            Store::Other => "No launcher",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Store::Steam => "steam",
            Store::Epic => "epic",
            Store::Gog => "gog",
            Store::Microsoft => "microsoft",
            Store::Other => "other",
        }
    }
    pub fn parse(s: &str) -> Option<Store> {
        Self::ACCOUNTS.into_iter().find(|x| x.id() == s)
    }
}

/// A program to start directly, for games that do not need their store's client.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Exec {
    pub program: String,
    pub args: Vec<String>,
    pub dir: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    pub store: Store,
    /// Steam app id, Epic app name, GOG product id, the name Windows starts a Store app by, or a number for added games.
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub installed: bool,
    /// Unix seconds; 0 if never.
    #[serde(default)]
    pub last_played: u64,
    #[serde(default)]
    pub minutes: u64,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub hero: Option<String>,
    /// Epic: `namespace:catalogItemId`. Microsoft Store: the product id.
    #[serde(default)]
    pub catalog: Option<String>,
    #[serde(default)]
    pub exec: Option<Exec>,
}

impl Game {
    pub fn new(store: Store, key: impl Into<String>, title: impl Into<String>) -> Self {
        Game {
            store, key: key.into(), title: title.into(), installed: false, last_played: 0, minutes: 0,
            cover: None, hero: None, catalog: None, exec: None,
        }
    }
    pub fn id(&self) -> String {
        format!("{}:{}", self.store.id(), self.key)
    }
    pub fn store_url(&self) -> String {
        match self.store {
            Store::Steam => format!("https://store.steampowered.com/app/{}", self.key),
            Store::Epic => format!("https://store.epicgames.com/browse?q={}", enc(&self.title)),
            Store::Gog => format!("https://www.gog.com/games?query={}", enc(&self.title)),
            Store::Microsoft => match &self.catalog {
                Some(id) => format!("https://apps.microsoft.com/detail/{}", enc(id)),
                None => format!("https://apps.microsoft.com/search?query={}", enc(&self.title)),
            },
            Store::Other => String::new(),
        }
    }
}

pub fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Merges what an account owns with what is installed. Local facts win on install state.
pub fn merge(owned: Vec<Game>, installed: Vec<Game>) -> Vec<Game> {
    let mut map: HashMap<String, Game> = owned.into_iter().map(|g| (g.id(), Game { installed: false, ..g })).collect();
    for i in installed {
        match map.get_mut(&i.id()) {
            Some(g) => {
                g.installed = true;
                g.exec = i.exec;
                g.last_played = g.last_played.max(i.last_played);
            }
            None => {
                map.insert(i.id(), Game { installed: true, ..i });
            }
        }
    }
    let mut v: Vec<_> = map.into_values().collect();
    v.sort_by_cached_key(|g| (g.title.to_lowercase(), g.id()));
    v
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

/// What the remote and controller do inside a web page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Controls {
    /// A pointer that jumps between links.
    #[default]
    Pointer,
    /// Arrow keys, Enter and Escape, for sites made for TVs.
    Keys,
    /// The page reads the controller itself, as cloud gaming sites do.
    Pad,
}

impl Controls {
    pub const ALL: [Controls; 3] = [Controls::Pointer, Controls::Keys, Controls::Pad];
    pub fn id(self) -> &'static str {
        ["pointer", "keys", "pad"][self as usize]
    }
    pub fn name(self) -> &'static str {
        ["Pointer", "TV keys", "Game controller"][self as usize]
    }
    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % 3]
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppKind {
    /// `tv` asks the site for its TV version.
    Web { url: String, controls: Controls, tv: bool },
    Android { package: String },
    /// A Microsoft Store app, by the name Windows starts it by.
    Windows { aumid: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub kind: AppKind,
}

/// The order of the games in the library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Name,
    Recent,
    Played,
}

impl Sort {
    pub fn name(self) -> &'static str {
        ["A to Z", "Last played", "Most played"][self as usize]
    }
    pub fn next(self) -> Self {
        [Sort::Recent, Sort::Played, Sort::Name][self as usize]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub favourites: HashSet<String>,
    pub hidden: HashSet<String>,
    pub bookmarks: Vec<Bookmark>,
    pub apps: Vec<AppEntry>,
    /// Games without a launcher.
    pub games: Vec<Game>,
    /// When Couch last started a game, by game id.
    pub played: HashMap<String, u64>,
    pub sort: Sort,
    /// The Xbox button brings Couch to the front.
    pub guide: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        let b = |t: &str, u: &str| Bookmark { title: t.into(), url: u.into() };
        Prefs {
            favourites: Default::default(),
            hidden: Default::default(),
            played: Default::default(),
            games: Default::default(),
            sort: Default::default(),
            guide: true,
            apps: vec![AppEntry {
                id: "youtube-tv".into(),
                name: "YouTube".into(),
                kind: AppKind::Web { url: "https://www.youtube.com/tv".into(), controls: Controls::Keys, tv: true },
            }],
            bookmarks: vec![
                b("YouTube", "https://www.youtube.com"),
                b("Twitch", "https://www.twitch.tv"),
                b("Netflix", "https://www.netflix.com"),
                b("Steam Store", "https://store.steampowered.com"),
                b("Epic Store", "https://store.epicgames.com"),
                b("GOG", "https://www.gog.com"),
            ],
        }
    }
}

/// A game the Steam client on this computer is downloading for Couch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Download {
    pub done: u64,
    pub total: u64,
    pub paused: bool,
    /// In Steam's download list, waiting or running.
    pub queued: bool,
    pub installed: bool,
    pub seconds_left: u32,
}

impl Download {
    /// Like "Downloading 42% · 3 min left".
    pub fn text(&self) -> String {
        let pct = if self.total > 0 { (self.done * 100 / self.total).min(99) } else { 0 };
        if self.installed {
            "Installed".into()
        } else if self.paused {
            format!("Download paused at {pct}%")
        } else if self.total == 0 || (self.done == 0 && self.seconds_left == 0) {
            "Waiting to download".into()
        } else {
            let left = match self.seconds_left {
                0 => String::new(),
                s if s < 90 => "  ·  under 2 min left".into(),
                s if s < 5400 => format!("  ·  {} min left", s.div_ceil(60)),
                s => format!("  ·  {} h {} min left", s / 3600, s % 3600 / 60),
            };
            format!("Downloading {pct}%{left}")
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Token {
    pub access: String,
    pub refresh: String,
    /// Unix seconds.
    pub expires: u64,
    pub user_id: String,
    pub name: String,
}

pub type Tokens = HashMap<Store, Token>;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn dir() -> PathBuf {
    let d = std::env::var_os("COUCH_DATA").map(PathBuf::from).unwrap_or_else(|| {
        dirs::data_local_dir().unwrap_or_else(|| ".".into()).join("couch")
    });
    let _ = fs::create_dir_all(&d);
    d
}

/// Writes through a temporary file, so a power cut cannot leave half a file.
/// Files are readable by the current user only.
pub fn write(name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let (path, tmp) = (dir().join(name), dir().join(format!("{name}.tmp")));
    let _ = fs::remove_file(&tmp);
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(tmp, path)
}

pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    let Ok(bytes) = fs::read(dir().join(name)) else { return T::default() };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        log::error!("{name} is damaged ({e}); keeping a copy as {name}.bad");
        let _ = fs::copy(dir().join(name), dir().join(format!("{name}.bad")));
        T::default()
    })
}

pub fn save<T: Serialize>(name: &str, v: &T) {
    if let Err(e) = serde_json::to_vec_pretty(v).map_err(Into::into).and_then(|b| write(name, &b)) {
        log::error!("could not save {name}: {e}");
    }
}

pub fn load_tokens() -> Tokens {
    fs::read(dir().join("tokens.bin"))
        .ok()
        .and_then(|b| protect(&b, false))
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_tokens(t: &Tokens) {
    let ok = serde_json::to_vec(t).ok().and_then(|b| protect(&b, true)).map(|b| write("tokens.bin", &b));
    if !matches!(ok, Some(Ok(()))) {
        log::error!("could not save sign-in tokens");
    }
}

/// Linux relies on the 0600 file mode; Windows encrypts for the current user with DPAPI.
#[cfg(not(windows))]
fn protect(b: &[u8], _encrypt: bool) -> Option<Vec<u8>> {
    Some(b.to_vec())
}

#[cfg(windows)]
fn protect(b: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use windows::Win32::{Foundation::{HLOCAL, LocalFree}, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` outlives the call; Windows allocates `out`, which is copied and then freed.
    unsafe {
        if encrypt {
            CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_keeps_owned_details_and_local_install_state() {
        let mut owned = Game::new(Store::Steam, "1", "Zed");
        owned.minutes = 50;
        owned.installed = true; // stale cache
        let uninstalled = Game { installed: true, ..Game::new(Store::Steam, "2", "alpha") };
        let local = Game { last_played: 9, ..Game::new(Store::Steam, "1", "Zed (local)") };
        let only_local = Game::new(Store::Gog, "1", "Mid");
        let m = merge(vec![owned, uninstalled], vec![local, only_local]);
        let t: Vec<_> = m.iter().map(|g| (g.title.as_str(), g.installed, g.minutes, g.last_played)).collect();
        assert_eq!(t, [("alpha", false, 0, 0), ("Mid", true, 0, 0), ("Zed", true, 50, 9)]);
    }
}
