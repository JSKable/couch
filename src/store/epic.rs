//! Epic Games. Epic has no public library API, so this signs in the way the
//! open-source launchers Legendary and Heroic do, as Epic's own launcher client.

use super::{Failure, HTTP, json, parallel, s, token_reply};
use crate::data::{Game, Store, Token};
use anyhow::{Result, anyhow};
use base64::Engine;
use serde_json::Value;
use std::{collections::HashMap, fs, path::PathBuf};

const CLIENT: &str = "34a02cf8f4414e29b15921876da36f9a";
const SECRET: &str = "daafbccc737745039dffe53d94fc76cf";
const ACCOUNT: &str = "https://account-public-service-prod03.ol.epicgames.com";
const LIBRARY: &str = "https://library-service.live.use1a.on.epicgames.com/library/api/public/items";
const CATALOG: &str = "https://catalog-public-service-prod06.ol.epicgames.com/catalog/api/shared/namespace";

pub fn login_url() -> String {
    let back = format!("https://www.epicgames.com/id/api/redirect?clientId={CLIENT}&responseType=code");
    format!("https://www.epicgames.com/id/login?redirectUrl={}", crate::data::enc(&back))
}

pub fn is_redirect(url: &url::Url) -> bool {
    url.scheme() == "https" && url.host_str() == Some("www.epicgames.com") && url.path() == "/id/api/redirect"
}

/// The redirect page is JSON holding the sign-in code.
pub fn code_from_page(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body.trim()).ok()?;
    v["authorizationCode"].as_str().map(String::from)
}

fn token(form: &[(&str, &str)]) -> Result<Token, Failure> {
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("{CLIENT}:{SECRET}"));
    let r = HTTP
        .post(format!("{ACCOUNT}/account/api/oauth/token"))
        .header("Authorization", format!("Basic {basic}"))
        .send_form(form.iter().copied())?;
    let v = token_reply(r, "sign-in")?;
    let access = s(&v["access_token"]);
    if access.is_empty() {
        return Err(anyhow!("sign-in: unexpected reply").into());
    }
    Ok(Token {
        access,
        refresh: s(&v["refresh_token"]),
        expires: crate::data::now() + v["expires_in"].as_u64().unwrap_or(0),
        user_id: s(&v["account_id"]),
        name: s(&v["displayName"]),
    })
}

pub fn login(code: &str) -> Result<Token, Failure> {
    token(&[("grant_type", "authorization_code"), ("code", code), ("token_type", "eg1")])
}

pub fn refresh(t: &Token) -> Result<Token, Failure> {
    token(&[("grant_type", "refresh_token"), ("refresh_token", &t.refresh), ("token_type", "eg1")])
}

pub fn owned(t: &Token) -> Result<Vec<Game>> {
    let bearer = format!("Bearer {}", t.access);
    let (mut records, mut cursor) = (vec![], String::new());
    loop {
        let mut q = HTTP.get(LIBRARY).header("Authorization", &bearer).query("includeMetadata", "true");
        if !cursor.is_empty() {
            q = q.query("cursor", &cursor);
        }
        let v = json(q.call()?, "library")?;
        records.extend(v["records"].as_array().cloned().unwrap_or_default());
        let next = s(&v["responseMetadata"]["nextCursor"]);
        if next.is_empty() || next == cursor {
            break;
        }
        cursor = next;
    }
    // Catalogue lookups go by namespace. "ue" holds Unreal Engine assets.
    let mut by_ns: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for r in &records {
        let (ns, id, app) = (s(&r["namespace"]), s(&r["catalogItemId"]), s(&r["appName"]));
        if ns != "ue" && !id.is_empty() && !app.is_empty() {
            by_ns.entry(ns).or_default().push((id, app));
        }
    }
    let jobs: Vec<_> = by_ns
        .into_iter()
        .flat_map(|(ns, v)| v.chunks(40).map(|c| (ns.clone(), c.to_vec())).collect::<Vec<_>>())
        .collect();
    let results = parallel(jobs, |(ns, items)| -> Result<Vec<Game>> {
        let mut q = HTTP.get(format!("{CATALOG}/{ns}/bulk/items")).header("Authorization", &bearer);
        for (id, _) in &items {
            q = q.query("id", id);
        }
        let v = json(q.query("country", "US").query("locale", "en").call()?, "catalogue")?;
        Ok(items.iter().filter_map(|(id, app)| game(&ns, id, app, &v[id])).collect())
    });
    // A partial library would look like games had vanished, so any failure fails the sync.
    Ok(results.into_iter().collect::<Result<Vec<_>>>()?.concat())
}

fn game(ns: &str, id: &str, app: &str, v: &Value) -> Option<Game> {
    let is_game = v["categories"].as_array()?.iter().any(|c| c["path"] == "games");
    if !is_game || v.get("mainGameItem").is_some_and(|m| !m.is_null()) {
        return None; // DLC, engine assets, soundtracks
    }
    let art = |types: &[&str]| {
        let imgs = v["keyImages"].as_array()?;
        types.iter().find_map(|t| imgs.iter().find(|i| i["type"] == **t)?["url"].as_str().map(String::from))
    };
    Some(Game {
        cover: art(&["DieselGameBoxTall", "OfferImageTall", "DieselGameBox"]),
        hero: art(&["DieselGameBox", "OfferImageWide", "DieselGameBoxTall"]),
        catalog: Some(format!("{ns}:{id}")),
        ..Game::new(Store::Epic, app, v["title"].as_str()?)
    })
}

/// Where Legendary and Heroic record installed games, with the program that uses it.
#[cfg(not(windows))]
fn legendary_files() -> Vec<PathBuf> {
    let c = dirs::config_dir().unwrap_or_default();
    let h = dirs::home_dir().unwrap_or_default();
    vec![
        c.join("heroic/legendaryConfig/legendary/installed.json"),
        h.join(".var/app/com.heroicgameslauncher.hgl/config/heroic/legendaryConfig/legendary/installed.json"),
        c.join("legendary/installed.json"),
    ]
}

/// Where Epic's own Linux launcher (a preview since October 2026) keeps its data, as a package or
/// as a Flatpak. It records installed games in the same `.item` files as on Windows.
#[cfg(not(windows))]
fn launcher_dirs() -> Vec<PathBuf> {
    let d = dirs::data_dir().unwrap_or_default();
    let h = dirs::home_dir().unwrap_or_default();
    vec![d.join("com.epicgames.eglv2"), h.join(".var/app/com.epicgames.eglv2/data/com.epicgames.eglv2")]
}

/// `.item` files under a folder, a few levels down. Proton, Wine prefixes and web caches are
/// skipped: they are large and hold no records.
#[cfg_attr(windows, allow(dead_code))]
fn item_files(dir: &std::path::Path, depth: u8, out: &mut Vec<PathBuf>) {
    const SKIP: [&str; 9] = ["compat", "pfx", "prefixes", "drive_c", "runtime", "EBWebView", "WebKitCache", "cache", "logs"];
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(t) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if t.is_dir() && depth > 0 && !SKIP.iter().any(|s| name.eq_ignore_ascii_case(s)) {
            item_files(&e.path(), depth - 1, out);
        } else if t.is_file() && name.ends_with(".item") && name.matches('.').count() == 1 {
            // Also skips the launcher's half-finished ".pending.item" and ".returned.item" files.
            out.push(e.path());
        }
    }
}

/// Games that Epic's own launcher installed on this computer.
pub fn launcher_installs() -> Vec<Game> {
    let mut files = vec![];
    #[cfg(windows)]
    {
        let root = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or(r"C:\ProgramData".into());
        item_files(&root.join(r"Epic\EpicGamesLauncher\Data\Manifests"), 0, &mut files);
    }
    #[cfg(not(windows))]
    for d in launcher_dirs() {
        item_files(&d, 4, &mut files);
    }
    files.iter().filter_map(|p| manifest(&fs::read_to_string(p).ok()?)).collect()
}

pub fn installed() -> Vec<Game> {
    #[cfg(windows)]
    return launcher_installs();
    #[cfg(not(windows))]
    {
        let mut out = launcher_installs();
        for g in legendary_files().iter().filter_map(|p| fs::read_to_string(p).ok()).flat_map(|t| legendary(&t)) {
            if !out.iter().any(|o| o.key == g.key) {
                out.push(g);
            }
        }
        out
    }
}

fn manifest(text: &str) -> Option<Game> {
    let v: Value = serde_json::from_str(text).ok()?;
    let is_game = v["AppCategories"].as_array()?.iter().any(|c| c == "games");
    let whole = v["bIsIncompleteInstall"] != true;
    (is_game && whole).then(|| Game {
        installed: true,
        catalog: Some(format!("{}:{}", s(&v["CatalogNamespace"]), s(&v["CatalogItemId"]))),
        ..Game::new(Store::Epic, s(&v["AppName"]), s(&v["DisplayName"]))
    })
}

#[cfg_attr(windows, allow(dead_code))]
fn legendary(text: &str) -> Vec<Game> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let all = v.as_object().cloned().unwrap_or_default();
    all.iter()
        .filter(|(_, g)| g["is_dlc"] != true)
        .map(|(k, g)| Game { installed: true, ..Game::new(Store::Epic, k, s(&g["title"])) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_is_only_trusted_on_epic() {
        let ok = |u: &str| is_redirect(&url::Url::parse(u).unwrap());
        assert!(ok("https://www.epicgames.com/id/api/redirect?clientId=1"));
        assert!(!ok("https://www.epicgames.com.evil.test/id/api/redirect"));
        assert!(!ok("http://www.epicgames.com/id/api/redirect"));
        assert_eq!(code_from_page(r#"{"authorizationCode":"abc"}"#).as_deref(), Some("abc"));
        assert_eq!(code_from_page(r#"{"authorizationCode":null}"#), None);
    }

    #[test]
    fn catalogue_keeps_games_only() {
        let v = |extra: &str| serde_json::from_str::<Value>(&format!(
            r#"{{"title":"G","categories":[{{"path":"games"}}],"keyImages":[{{"type":"DieselGameBoxTall","url":"u"}}]{extra}}}"#)).unwrap();
        let g = game("ns", "id", "App", &v("")).unwrap();
        assert_eq!((g.cover.as_deref(), g.catalog.as_deref()), (Some("u"), Some("ns:id")));
        assert!(game("ns", "id", "App", &v(r#","mainGameItem":{"id":"x"}"#)).is_none());
    }

    #[test]
    fn local_installs() {
        let m = r#"{"AppName":"Fort","DisplayName":"F","AppCategories":["games"],"CatalogNamespace":"fn","CatalogItemId":"9","bIsIncompleteInstall":false}"#;
        assert_eq!(manifest(m).unwrap().catalog.as_deref(), Some("fn:9"));
        assert!(manifest(&m.replace("false", "true")).is_none());
        let l = legendary(r#"{"A":{"title":"Game A","is_dlc":false},"B":{"title":"DLC","is_dlc":true}}"#);
        assert_eq!(l.len(), 1);
    }

    #[test]
    fn finds_launcher_records() {
        let root = std::env::temp_dir().join(format!("couch-items-{}", std::process::id()));
        let m = r#"{"AppName":"A","DisplayName":"A","AppCategories":["games"]}"#;
        for (f, text) in [("x/Manifests/1.item", m), ("x/Manifests/2.pending.item", m), ("compat/pfx/3.item", m), ("a/b/c/d/e/4.item", m), ("5.item", "not json")] {
            let p = root.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        let mut found = vec![];
        item_files(&root, 4, &mut found);
        let mut names: Vec<_> = found.iter().map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/")).collect();
        names.sort();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(names, ["5.item", "x/Manifests/1.item"]);
    }

    #[test]
    #[ignore = "network"]
    fn live_bad_sign_in_is_refused() {
        assert!(matches!(login("0123456789abcdef0123456789abcdef"), Err(Failure::SignedOut)));
        assert!(owned(&Token::default()).is_err());
    }
}
