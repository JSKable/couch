//! Steam: QR sign-in, owned games through the Web API, installed games from disk.

use super::{Failure, HTTP, json, s};
use crate::data::{Download, Game, Store, Token};
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use serde_json::{Value, json as j};
use std::{collections::HashMap, fs, path::{Path, PathBuf}, time::Duration};

const API: &str = "https://api.steampowered.com";
const IMAGES: &str = "https://shared.steamstatic.com/store_item_assets/";
const DEVICE: &str = "Couch";
/// The desktop client. Its access tokens can be renewed and may list owned games.
const PLATFORM_STEAM_CLIENT: u64 = 1;

// ---- The few protobuf features these calls need ----

#[derive(Default)]
struct Pb(Vec<u8>);

impl Pb {
    fn varint(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.0.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.0.push(v as u8);
    }
    fn int(mut self, field: u64, v: u64) -> Self {
        self.varint(field << 3);
        self.varint(v);
        self
    }
    fn fixed64(mut self, field: u64, v: u64) -> Self {
        self.varint(field << 3 | 1);
        self.0.extend(v.to_le_bytes());
        self
    }
    fn bytes(mut self, field: u64, v: &[u8]) -> Self {
        self.varint(field << 3 | 2);
        self.varint(v.len() as u64);
        self.0.extend(v);
        self
    }
}

#[derive(Default, Debug)]
struct Fields {
    ints: HashMap<u64, u64>,
    bytes: HashMap<u64, Vec<u8>>,
}

impl Fields {
    fn parse(mut b: &[u8]) -> Option<Fields> {
        fn varint(b: &mut &[u8]) -> Option<u64> {
            let mut v = 0u64;
            for i in 0..10 {
                let (&x, rest) = b.split_first()?;
                *b = rest;
                v |= ((x & 0x7f) as u64) << (7 * i);
                if x < 0x80 {
                    return Some(v);
                }
            }
            None
        }
        fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
            let (a, rest) = b.split_at_checked(n)?;
            *b = rest;
            Some(a)
        }
        let mut f = Fields::default();
        while !b.is_empty() {
            let tag = varint(&mut b)?;
            let field = tag >> 3;
            match tag & 7 {
                0 => {
                    f.ints.insert(field, varint(&mut b)?);
                }
                1 => {
                    f.ints.insert(field, u64::from_le_bytes(take(&mut b, 8)?.try_into().ok()?));
                }
                2 => {
                    let n = varint(&mut b)? as usize;
                    f.bytes.insert(field, take(&mut b, n)?.to_vec());
                }
                5 => {
                    f.ints.insert(field, u32::from_le_bytes(take(&mut b, 4)?.try_into().ok()?) as u64);
                }
                _ => return None,
            }
        }
        Some(f)
    }
    fn text(&self, field: u64) -> Option<String> {
        String::from_utf8(self.bytes.get(&field)?.clone()).ok().filter(|s| !s.is_empty())
    }
}

/// Calls an authentication method. Returns Steam's result code and the reply.
fn auth(method: &str, req: Pb) -> Result<(u32, Fields)> {
    let body = base64::engine::general_purpose::STANDARD.encode(req.0);
    let mut r = HTTP
        .post(format!("{API}/IAuthenticationService/{method}/v1/"))
        .send_form([("input_protobuf_encoded", body.as_str())])?;
    if !r.status().is_success() {
        bail!("Steam answered {}", r.status().as_u16());
    }
    let code = r.headers().get("x-eresult").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
    let bytes = r.body_mut().read_to_vec()?;
    Ok((code, Fields::parse(&bytes).ok_or_else(|| anyhow!("Steam sent an unexpected reply"))?))
}

// ---- Sign-in ----

#[derive(Clone, Debug)]
pub struct QrLogin {
    client_id: u64,
    request_id: Vec<u8>,
    /// Shown as a QR code for the Steam mobile app.
    pub url: String,
    pub interval: Duration,
}

pub enum Poll {
    Waiting,
    /// The code was replaced; show the new one.
    NewCode,
    Done(Token),
    Expired,
}

pub fn begin_qr() -> Result<QrLogin> {
    let details = Pb::default().bytes(1, DEVICE.as_bytes()).int(2, PLATFORM_STEAM_CLIENT);
    let req = Pb::default().bytes(1, DEVICE.as_bytes()).int(2, PLATFORM_STEAM_CLIENT).bytes(3, &details.0);
    let (code, f) = auth("BeginAuthSessionViaQR", req)?;
    let missing = || anyhow!("Steam could not start the sign-in (code {code})");
    Ok(QrLogin {
        client_id: *f.ints.get(&1).ok_or_else(missing)?,
        url: f.text(2).ok_or_else(missing)?,
        request_id: f.bytes.get(&3).cloned().ok_or_else(missing)?,
        interval: Duration::from_secs_f32(
            f.ints.get(&4).map_or(5., |v| f32::from_bits(*v as u32)).clamp(1., 30.),
        ),
    })
}

pub fn poll_qr(q: &mut QrLogin) -> Result<Poll> {
    let (code, f) = auth("PollAuthSessionStatus", Pb::default().int(1, q.client_id).bytes(2, &q.request_id))?;
    match code {
        1 => {}
        9 | 27 => return Ok(Poll::Expired), // FileNotFound, Expired
        _ => bail!("Steam ended the sign-in (code {code})"),
    }
    if let (Some(refresh), Some(access)) = (f.text(3), f.text(4)) {
        let (user_id, expires) = claims(&access)?;
        let name = f.text(6).unwrap_or_else(|| "Steam user".into());
        return Ok(Poll::Done(Token { access, refresh, expires, user_id, name }));
    }
    if let Some(id) = f.ints.get(&1) {
        q.client_id = *id;
    }
    if let Some(url) = f.text(2) {
        q.url = url;
        return Ok(Poll::NewCode);
    }
    Ok(Poll::Waiting)
}

/// Steam id and expiry from an access token (a JWT).
fn claims(jwt: &str) -> Result<(String, u64)> {
    let bad = || anyhow!("Steam sent an unexpected token");
    let part = jwt.split('.').nth(1).ok_or_else(bad)?;
    let v: Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(part)?)?;
    Ok((v["sub"].as_str().ok_or_else(bad)?.into(), v["exp"].as_u64().ok_or_else(bad)?))
}

pub fn refresh(t: &Token) -> Result<Token, Failure> {
    let id: u64 = t.user_id.parse()?;
    let (code, f) =
        auth("GenerateAccessTokenForApp", Pb::default().bytes(1, t.refresh.as_bytes()).fixed64(2, id))?;
    match (code, f.text(1)) {
        (1, Some(access)) => {
            let expires = claims(&access)?.1;
            Ok(Token { access, expires, refresh: f.text(2).unwrap_or(t.refresh.clone()), ..t.clone() })
        }
        // InvalidPassword, AccessDenied, Expired, Revoked: the sign-in itself is no longer good.
        (5 | 15 | 26 | 27, _) => Err(Failure::SignedOut),
        _ => Err(anyhow!("could not renew the sign-in (code {code})").into()),
    }
}

// ---- Library ----

pub fn owned(t: &Token) -> Result<Vec<Game>> {
    let r = HTTP
        .get(format!("{API}/IPlayerService/GetOwnedGames/v1/"))
        .query("access_token", &t.access)
        .query("steamid", &t.user_id)
        .query("include_appinfo", "1")
        .query("include_played_free_games", "1")
        .call()
        .map_err(|_| anyhow!("could not reach Steam"))?;
    let v = json(r, "library")?;
    let list = v["response"]["games"].as_array().cloned().unwrap_or_default();
    Ok(list
        .iter()
        .map(|g| Game {
            minutes: g["playtime_forever"].as_u64().unwrap_or(0),
            last_played: g["rtime_last_played"].as_u64().unwrap_or(0),
            ..Game::new(Store::Steam, s(&g["appid"]), s(&g["name"]))
        })
        .collect())
}

/// Looks up cover and background addresses. Newer games keep them under hashed names.
// ---- Installing through the Steam client ----
//
// What the Steam mobile app's "remote downloads" use: Steam's servers pass the request to the Steam
// client signed in on this computer, which downloads in the background without showing a window.
// Valve does not document it; the messages are in SteamTracking/Protobufs
// (webui/service_clientcomm.proto). It may refuse Couch's kind of sign-in, so callers fall back to
// Steam's own install dialog.

const COMM: &str = "https://api.steampowered.com/IClientCommService";

/// Steam's answer to a request: its result code is in a header, and 1 means it was done.
fn comm_reply(r: ureq::http::Response<ureq::Body>, what: &str) -> Result<Value> {
    let code = r.headers().get("x-eresult").and_then(|v| v.to_str().ok()?.parse::<u32>().ok()).unwrap_or(1);
    if code != 1 {
        bail!("Steam refused to {what} (code {code})");
    }
    Ok(json(r, what)?["response"].clone())
}

fn comm_get(t: &Token, method: &str, query: &[(&str, String)]) -> Result<Value> {
    let mut req = HTTP.get(format!("{COMM}/{method}/v1/")).query("access_token", &t.access);
    for (k, v) in query {
        req = req.query(*k, v);
    }
    comm_reply(req.call().map_err(|_| anyhow!("could not reach Steam"))?, "read the downloads")
}

fn comm_post(t: &Token, method: &str, form: &[(&str, String)]) -> Result<()> {
    let r = HTTP
        .post(format!("{COMM}/{method}/v1/"))
        .query("access_token", &t.access)
        .send_form(form.iter().map(|(k, v)| (*k, v.as_str())))
        .map_err(|_| anyhow!("could not reach Steam"))?;
    comm_reply(r, "start the download").map(drop)
}

/// A number that Steam may send as text, as it does for 64-bit values.
fn num(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(0)
}

/// This computer's name, as the Steam client reports it.
fn computer_name() -> String {
    #[cfg(windows)]
    return std::env::var("COMPUTERNAME").unwrap_or_default();
    #[cfg(not(windows))]
    fs::read_to_string("/proc/sys/kernel/hostname").or_else(|_| fs::read_to_string("/etc/hostname")).unwrap_or_default().trim().to_string()
}

/// The Steam client signed in on this computer. Only one with this computer's name is used, so a
/// game is never sent to another PC on the same account.
pub fn this_pc(t: &Token) -> Result<u64> {
    pick_pc(&comm_get(t, "GetAllClientLogonInfo", &[])?, &computer_name())
        .ok_or_else(|| anyhow!("Steam is not running on this computer, or is signed in to another account"))
}

fn pick_pc(v: &Value, me: &str) -> Option<u64> {
    let sessions = v["sessions"].as_array()?;
    let mut mine = sessions.iter().filter(|c| !me.is_empty() && s(&c["machine_name"]).eq_ignore_ascii_case(me));
    let pc = mine.next()?;
    // Two computers with this name: no way to tell which one is this one.
    if mine.next().is_some() {
        return None;
    }
    Some(num(&pc["client_instanceid"])).filter(|id| *id != 0)
}

/// Where a download stands. Steam answers an install request even when it queued nothing, so a
/// download only counts once it shows up here.
pub fn download(t: &Token, pc: u64, appid: &str) -> Result<Download> {
    let v = comm_get(t, "GetClientAppList", &[
        ("fields", "all".into()),
        ("filters", "none".into()),
        ("client_instanceid", pc.to_string()),
        ("filter_appids[0]", appid.into()),
    ])?;
    Ok(parse_download(&v, appid))
}

fn parse_download(v: &Value, appid: &str) -> Download {
    let apps = v["apps"].as_array().cloned().unwrap_or_default();
    let Some(a) = apps.iter().find(|a| s(&a["appid"]) == appid) else { return Download::default() };
    let queue = a["queue_position"].as_i64().unwrap_or(-1);
    Download {
        done: num(&a["bytes_downloaded"]),
        total: num(&a["bytes_to_download"]),
        paused: a["download_paused"] == true,
        queued: queue >= 0 || a["changing"] == true || num(&a["bytes_to_download"]) > 0,
        installed: a["installed"] == true && a["changing"] != true,
        seconds_left: num(&a["estimated_seconds_remaining"]) as u32,
    }
}

/// Asks the Steam client on this computer to install a game, and returns that client.
pub fn install(t: &Token, appid: &str) -> Result<u64> {
    let pc = this_pc(t)?;
    comm_post(t, "InstallClientApp", &[("appid", appid.into()), ("client_instanceid", pc.to_string())])?;
    for _ in 0..4 {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let d = download(t, pc, appid)?;
        if d.queued || d.installed {
            return Ok(pc);
        }
    }
    bail!("Steam did not start the download")
}

pub fn set_paused(t: &Token, pc: u64, appid: &str, paused: bool) -> Result<()> {
    let action = if paused { "0" } else { "1" };
    comm_post(t, "SetClientAppUpdateState", &[("appid", appid.into()), ("action", action.into()), ("client_instanceid", pc.to_string())])
}

pub fn add_art(games: &mut [Game]) {
    let ids: Vec<u64> = games.iter().filter(|g| g.cover.is_none()).filter_map(|g| g.key.parse().ok()).collect();
    let found: HashMap<String, (Option<String>, Option<String>)> =
        super::parallel(ids.chunks(50).map(<[u64]>::to_vec).collect(), |c| art_batch(&c))
            .into_iter()
            .flatten()
            .collect();
    for g in games {
        if let Some((cover, hero)) = found.get(&g.key) {
            g.cover = cover.clone();
            g.hero = hero.clone();
        }
    }
}

/// Cover and background for a game from anywhere, if Steam sells one with exactly this name.
pub fn art_for(title: &str) -> Option<(Option<String>, Option<String>)> {
    let r = HTTP.get("https://store.steampowered.com/api/storesearch/").query("term", title).query("cc", "US").query("l", "english").call().ok()?;
    let id = same_name(&json(r, "Steam search").ok()?, title)?;
    art_batch(&[id]).remove(&id.to_string())
}

fn same_name(found: &Value, title: &str) -> Option<u64> {
    let plain = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let want = plain(title);
    found["items"].as_array()?.iter().find(|i| !want.is_empty() && plain(&s(&i["name"])) == want)?["id"].as_u64()
}

fn art_batch(ids: &[u64]) -> HashMap<String, (Option<String>, Option<String>)> {
    let q = j!({
        "ids": ids.iter().map(|i| j!({"appid": i})).collect::<Vec<_>>(),
        "context": {"language": "english", "country_code": "US"},
        "data_request": {"include_assets": true},
    });
    let r = HTTP.get(format!("{API}/IStoreBrowseService/GetItems/v1/")).query("input_json", q.to_string()).call();
    let v = r.map_err(Into::into).and_then(|r| json(r, "artwork")).unwrap_or_default();
    let items = v["response"]["store_items"].as_array().cloned().unwrap_or_default();
    items
        .iter()
        .map(|i| {
            let a = &i["assets"];
            let url = |names: &[&str]| {
                let file = names.iter().find_map(|n| a[n].as_str())?;
                Some(format!("{IMAGES}{}", a["asset_url_format"].as_str()?.replace("${FILENAME}", file)))
            };
            (s(&i["appid"]), (url(&["library_capsule", "hero_capsule", "header"]), url(&["library_hero", "main_capsule", "header"])))
        })
        .collect()
}

// ---- Installed games ----

fn roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let key = windows_registry::CURRENT_USER.open(r"Software\Valve\Steam");
        let path = key.and_then(|k| k.get_string("SteamPath")).unwrap_or(r"C:\Program Files (x86)\Steam".into());
        vec![path.into()]
    }
    #[cfg(not(windows))]
    {
        let h = dirs::home_dir().unwrap_or_default();
        [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam", "snap/steam/common/.local/share/Steam"]
            .iter()
            .map(|p| h.join(p))
            .collect()
    }
}

pub fn installed() -> Vec<Game> {
    let mut libs: Vec<PathBuf> = vec![];
    for r in roots() {
        let text = fs::read_to_string(r.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
        let listed = vdf(&text).into_iter().filter(|(k, _)| k == "path").map(|(_, v)| v.into());
        for p in std::iter::once(r).chain(listed) {
            if let Ok(p) = fs::canonicalize(p.join("steamapps"))
                && !libs.contains(&p)
            {
                libs.push(p);
            }
        }
    }
    let mut games: Vec<Game> = libs.iter().flat_map(|l| manifests(l)).collect();
    games.dedup_by_key(|g| g.key.clone());
    games
}

fn manifests(steamapps: &Path) -> Vec<Game> {
    let files = fs::read_dir(steamapps).into_iter().flatten().flatten().map(|e| e.path());
    files
        .filter(|p| p.extension().is_some_and(|e| e == "acf"))
        .filter_map(|p| manifest(&fs::read_to_string(p).ok()?))
        .collect()
}

fn manifest(text: &str) -> Option<Game> {
    let kv = vdf(text);
    let get = |k: &str| kv.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str());
    let (id, name) = (get("appid")?, get("name")?);
    // Bit 4 is "fully installed".
    let ready = get("StateFlags")?.parse::<u32>().ok()? & 4 != 0;
    let tool = ["Proton ", "Steam Linux Runtime", "Steamworks Common"].iter().any(|t| name.starts_with(t));
    (ready && !tool).then(|| Game {
        installed: true,
        last_played: get("LastPlayed").and_then(|v| v.parse().ok()).unwrap_or(0),
        ..Game::new(Store::Steam, id, name)
    })
}

/// Reads the `"key" "value"` pairs of a Valve text file, ignoring nesting.
fn vdf(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let mut out = vec![];
            let mut chars = l.trim().chars();
            while let Some(c) = chars.next() {
                if c != '"' {
                    continue;
                }
                let mut w = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => w.extend(chars.next()),
                        c => w.push(c),
                    }
                }
                out.push(w);
            }
            let mut it = out.into_iter();
            Some((it.next()?, it.next()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protobuf_round_trip() {
        let m = Pb::default().int(1, 300).bytes(2, b"hi").fixed64(3, 76561197960265728);
        let f = Fields::parse(&m.0).unwrap();
        assert_eq!((f.ints[&1], f.text(2).unwrap(), f.ints[&3]), (300, "hi".into(), 76561197960265728));
        assert!(Fields::parse(&[0x0a, 0x7f, 1]).is_none(), "truncated input is refused");
    }

    #[test]
    fn reads_token_claims() {
        let body = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"sub":"7656","exp":99}"#);
        assert_eq!(claims(&format!("h.{body}.s")).unwrap(), ("7656".into(), 99));
        assert!(claims("nonsense").is_err());
    }

    #[test]
    fn reads_manifests() {
        let m = |name: &str, flags: u32| {
            manifest(&format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"620\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"LastPlayed\"\t\t\"17\"\n}}"))
        };
        let g = m("Portal \\\"2\\\"", 4).unwrap();
        assert_eq!((g.title.as_str(), g.key.as_str(), g.last_played), ("Portal \"2\"", "620", 17));
        assert!(m("Portal 2", 2).is_none(), "still downloading");
        assert!(m("Proton 9.0", 4).is_none());
        assert_eq!(vdf(r#" "path"  "D:\\Games\\Steam" "#)[0].1, r"D:\Games\Steam");
    }

    /// Talks to Steam. Starts a sign-in that nobody approves.
    #[test]
    fn reads_steam_downloads() {
        let v = j!({"apps": [
            {"appid": 10, "installed": true},
            {"appid": 20, "bytes_downloaded": "500", "bytes_to_download": "2000", "queue_position": 0, "estimated_seconds_remaining": 600, "changing": true},
            {"appid": 30, "bytes_downloaded": "5", "bytes_to_download": "10", "download_paused": true, "changing": true},
        ]});
        assert_eq!(parse_download(&v, "10"), Download { installed: true, ..Default::default() });
        let d = parse_download(&v, "20");
        assert_eq!((d.done, d.total, d.queued, d.installed, d.text().as_str()), (500, 2000, true, false, "Downloading 25%  ·  10 min left"));
        assert_eq!(parse_download(&v, "30").text(), "Download paused at 50%");
        assert_eq!(parse_download(&v, "40"), Download::default(), "not in the list at all");
    }

    #[test]
    fn matches_exact_names_only() {
        let v = j!({"items": [{"name": "Super Meat Boy 3D", "id": 2}, {"name": "Super Meat Boy™", "id": 1}]});
        assert_eq!(same_name(&j!({"items": [{"name": "Hades II", "id": 9}]}), "Hades"), None);
        assert_eq!(same_name(&v, "super meat-boy"), Some(1));
        assert_eq!(same_name(&v, "Super Meat Boy 3d"), Some(2));
        assert_eq!(same_name(&v, "?!"), None);
    }

    #[test]
    #[ignore = "uses the network"]
    fn live_art_by_name() {
        assert!(matches!(art_for("super meat boy"), Some((Some(_), Some(_)))));
        assert!(art_for("No Such Game Zzyzx").is_none());
    }

    #[test]
    fn only_uses_this_computer() {
        let v = j!({"sessions": [
            {"client_instanceid": "111", "machine_name": "LIVING-ROOM"},
            {"client_instanceid": "222", "machine_name": "office"},
        ]});
        assert_eq!(pick_pc(&v, "living-room"), Some(111));
        assert_eq!(pick_pc(&v, "laptop"), None);
        assert_eq!(pick_pc(&v, ""), None);
        let twins = j!({"sessions": [{"client_instanceid": "1", "machine_name": "pc"}, {"client_instanceid": "2", "machine_name": "PC"}]});
        assert_eq!(pick_pc(&twins, "pc"), None);
    }

    #[test]
    #[ignore = "network"]
    fn live_qr_and_art() {
        let mut q = begin_qr().unwrap();
        assert!(q.url.starts_with("https://s.team/q/"), "{}", q.url);
        assert!(matches!(poll_qr(&mut q).unwrap(), Poll::Waiting | Poll::NewCode));
        let mut g = [Game::new(Store::Steam, "620", "Portal 2"), Game::new(Store::Steam, "2050650", "RE4")];
        add_art(&mut g);
        for g in g {
            for u in [g.cover.unwrap(), g.hero.unwrap()] {
                assert_eq!(HTTP.get(&u).call().unwrap().status().as_u16(), 200, "{u}");
            }
        }
        let bad = Token { access: "x".into(), refresh: "x".into(), user_id: "76561197960265728".into(), ..Default::default() };
        assert!(refresh(&bad).is_err() && owned(&bad).is_err());
    }
}
