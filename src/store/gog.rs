//! GOG, using the same sign-in client as GOG Galaxy (as Heroic, Lutris and others do).

use super::{Failure, HTTP, json, parallel, s, token_reply};
use crate::data::{Exec, Game, Store, Token};
use anyhow::{Result, anyhow};
use serde_json::Value;

const CLIENT: &str = "46899977096215655";
const SECRET: &str = "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
const REDIRECT: &str = "https://embed.gog.com/on_login_success?origin=client";

pub fn login_url() -> String {
    format!(
        "https://auth.gog.com/auth?client_id={CLIENT}&redirect_uri={}&response_type=code&layout=client2",
        crate::data::enc(REDIRECT)
    )
}

/// The sign-in code, if `url` is GOG's own "signed in" page.
pub fn code_from_url(url: &url::Url) -> Option<String> {
    let ours = url.scheme() == "https" && url.host_str() == Some("embed.gog.com") && url.path() == "/on_login_success";
    ours.then(|| url.query_pairs().find(|(k, _)| k == "code").map(|(_, v)| v.into_owned()))?
}

fn token(extra: &[(&str, &str)]) -> Result<Token, Failure> {
    let mut q = HTTP.get("https://auth.gog.com/token").query("client_id", CLIENT).query("client_secret", SECRET);
    for (k, v) in extra {
        q = q.query(*k, *v);
    }
    let r = q.call().map_err(|_| anyhow!("could not reach GOG"))?;
    let v = token_reply(r, "sign-in")?;
    let access = s(&v["access_token"]);
    if access.is_empty() {
        return Err(anyhow!("sign-in: unexpected reply").into());
    }
    Ok(Token {
        access,
        refresh: s(&v["refresh_token"]),
        expires: crate::data::now() + v["expires_in"].as_u64().unwrap_or(0),
        user_id: s(&v["user_id"]),
        name: String::new(),
    })
}

pub fn login(code: &str) -> Result<Token, Failure> {
    let mut t = token(&[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", REDIRECT)])?;
    let me = HTTP.get("https://embed.gog.com/userData.json").header("Authorization", format!("Bearer {}", t.access)).call();
    let me = me.map_err(Into::into).and_then(|r| json(r, "account")).unwrap_or_default();
    t.name = me["username"].as_str().unwrap_or("GOG user").into();
    Ok(t)
}

pub fn refresh(t: &Token) -> Result<Token, Failure> {
    let n = token(&[("grant_type", "refresh_token"), ("refresh_token", &t.refresh)])?;
    Ok(Token { name: t.name.clone(), ..n })
}

pub fn owned(t: &Token) -> Result<Vec<Game>> {
    let page = |n: u64| -> Result<Value> {
        let r = HTTP
            .get("https://embed.gog.com/account/getFilteredProducts")
            .query("mediaType", "1")
            .query("page", n.to_string())
            .header("Authorization", format!("Bearer {}", t.access))
            .call()?;
        json(r, "library")
    };
    let first = page(1)?;
    let pages = first["totalPages"].as_u64().unwrap_or(1).min(500);
    let mut all = vec![first];
    all.extend(parallel((2..=pages).collect(), page).into_iter().collect::<Result<Vec<_>>>()?);
    Ok(all.iter().flat_map(|v| v["products"].as_array().cloned().unwrap_or_default()).map(|p| product(&p)).collect())
}

fn product(p: &Value) -> Game {
    let key = s(&p["id"]);
    // Portrait covers need a lookup per game, which waits until the cover is first shown.
    let art = Some(format!("gogdb:{key}"));
    Game { cover: art.clone(), hero: art, ..Game::new(Store::Gog, key, s(&p["title"])) }
}

/// Turns a `gogdb:` marker into a real image address.
pub fn resolve_art(id: &str, hero: bool) -> Option<String> {
    let r = HTTP.get(format!("https://gamesdb.gog.com/platforms/gog/external_releases/{id}")).call().ok()?;
    let v = json(r, "artwork").ok()?;
    let kinds = if hero { ["background", "vertical_cover"] } else { ["vertical_cover", "background"] };
    kinds.iter().find_map(|k| {
        let f = v["game"][k]["url_format"].as_str()?;
        Some(f.replace("{formatter}", "").replace("{ext}", "jpg"))
    })
}

pub fn installed() -> Vec<Game> {
    #[cfg(windows)]
    {
        let Ok(root) = windows_registry::LOCAL_MACHINE.open(r"SOFTWARE\WOW6432Node\GOG.com\Games") else { return vec![] };
        let Ok(keys) = root.keys() else { return vec![] };
        keys.filter_map(|k| {
            let g = root.open(&k).ok()?;
            let get = |n: &str| g.get_string(n).unwrap_or_default();
            if !get("dependsOn").is_empty() {
                return None; // DLC
            }
            let exec = Exec {
                program: get("exe"),
                args: get("launchParam").split_whitespace().map(String::from).collect(),
                dir: get("workingDir"),
            };
            let art = Some(format!("gogdb:{k}"));
            Some(Game {
                installed: true, cover: art.clone(), hero: art,
                exec: (!exec.program.is_empty()).then_some(exec),
                ..Game::new(Store::Gog, k, get("gameName"))
            })
        })
        .collect()
    }
    #[cfg(not(windows))]
    {
        let h = dirs::home_dir().unwrap_or_default();
        let mut out: Vec<Game> = std::fs::read_dir(h.join("GOG Games"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| native(&e.path()))
            .collect();
        let c = dirs::config_dir().unwrap_or_default();
        for f in [c.join("heroic"), h.join(".var/app/com.heroicgameslauncher.hgl/config/heroic")] {
            let read = |p: &str| std::fs::read_to_string(f.join(p)).unwrap_or_default();
            for g in heroic(&read("gog_store/installed.json"), &read("store_cache/gog_library.json")) {
                if !out.iter().any(|o| o.key == g.key) {
                    out.push(g);
                }
            }
        }
        out
    }
}

/// A game from GOG's own Linux installer.
#[cfg(not(windows))]
fn native(dir: &std::path::Path) -> Option<Game> {
    let info = std::fs::read_to_string(dir.join("gameinfo")).ok()?;
    let mut lines = info.lines();
    let title = lines.next()?.trim();
    // The product id is the first all-digit line after the version.
    let id = lines.skip(1).map(str::trim).find(|l| l.len() > 5 && l.bytes().all(|b| b.is_ascii_digit()))?;
    let start = dir.join("start.sh");
    let art = Some(format!("gogdb:{id}"));
    start.exists().then(|| Game {
        installed: true, cover: art.clone(), hero: art,
        exec: Some(Exec { program: start.to_string_lossy().into(), args: vec![], dir: dir.to_string_lossy().into() }),
        ..Game::new(Store::Gog, id, title)
    })
}

#[cfg_attr(windows, allow(dead_code))]
fn heroic(installed: &str, library: &str) -> Vec<Game> {
    let v: Value = serde_json::from_str(installed).unwrap_or_default();
    let lib: Value = serde_json::from_str(library).unwrap_or_default();
    let title = |id: &str| {
        let g = lib["games"].as_array()?.iter().find(|g| g["app_name"] == id)?;
        g["title"].as_str().map(String::from)
    };
    let list = v["installed"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter(|g| g["is_dlc"] != true)
        .map(|g| {
            let id = s(&g["appName"]);
            let folder = s(&g["install_path"]).rsplit('/').next().unwrap_or_default().to_string();
            let art = Some(format!("gogdb:{id}"));
            Game { installed: true, cover: art.clone(), hero: art, ..Game::new(Store::Gog, &id, title(&id).unwrap_or(folder)) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_only_from_gog() {
        let c = |u: &str| code_from_url(&url::Url::parse(u).unwrap());
        assert_eq!(c("https://embed.gog.com/on_login_success?origin=client&code=a%2Bb").as_deref(), Some("a+b"));
        assert_eq!(c("https://evil.test/on_login_success?code=x"), None);
        assert_eq!(c("https://embed.gog.com/on_login_success?origin=client"), None);
    }

    #[test]
    fn heroic_installs() {
        let g = heroic(
            r#"{"installed":[{"appName":"12","install_path":"/g/The Witcher"},{"appName":"13","install_path":"/g/X","is_dlc":true}]}"#,
            r#"{"games":[{"app_name":"12","title":"The Witcher: Enhanced"}]}"#,
        );
        assert_eq!((g.len(), g[0].title.as_str()), (1, "The Witcher: Enhanced"));
    }

    #[test]
    #[ignore = "network"]
    fn live_art_and_refusal() {
        for hero in [false, true] {
            let u = resolve_art("1207658924", hero).unwrap();
            assert_eq!(HTTP.get(&u).call().unwrap().status().as_u16(), 200, "{u}");
        }
        assert!(matches!(login("nope"), Err(Failure::SignedOut)));
        assert!(owned(&Token::default()).is_err());
    }
}
