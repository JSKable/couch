//! Games and apps from the Microsoft Store (and the Xbox app, which uses the same packages).
//! Windows says what is installed; Microsoft's public catalogue says which of it is a game, and has
//! the artwork. No sign-in is needed, so games that are owned but not installed are not known.

use super::{HTTP, json, s};
use crate::data::{self, Game, Store};
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// Something in the Start menu that came from a package.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub name: String,
    /// What Windows starts it by: "Package.Family_name!App".
    pub aumid: String,
    /// The package itself says it is a game.
    game: bool,
}

impl Entry {
    fn family(&self) -> &str {
        self.aumid.split('!').next().unwrap_or_default()
    }
}

/// What the catalogue says about a package. Kept on disk, as it hardly ever changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Listing {
    game: bool,
    product: String,
    cover: Option<String>,
    hero: Option<String>,
}

const CACHE: &str = "microsoft.json";

pub fn installed() -> Vec<Game> {
    let entries = entries();
    let known = catalogue(&entries);
    games(entries, &known)
}

/// Everything from packages that is not a game, for choosing one to add as an app.
pub fn apps() -> Vec<Entry> {
    let entries = entries();
    let known = catalogue(&entries);
    let mut v: Vec<Entry> = entries.into_iter().filter(|e| !is_game(e, &known)).collect();
    v.sort_by_cached_key(|e| e.name.to_lowercase());
    v
}

fn is_game(e: &Entry, known: &HashMap<String, Listing>) -> bool {
    e.game || known.get(e.family()).is_some_and(|l| l.game)
}

fn games(entries: Vec<Entry>, known: &HashMap<String, Listing>) -> Vec<Game> {
    let mut seen = std::collections::HashSet::new();
    entries
        .into_iter()
        // A game's other entries are its settings and tools.
        .filter(|e| is_game(e, known) && seen.insert(e.family().to_string()))
        .map(|e| {
            let l = known.get(e.family()).cloned().unwrap_or_default();
            Game {
                installed: true,
                cover: l.cover,
                hero: l.hero,
                catalog: Some(l.product).filter(|p| !p.is_empty()),
                ..Game::new(Store::Microsoft, e.aumid, e.name)
            }
        })
        .collect()
}

/// Looks up packages that Couch has not seen before.
fn catalogue(entries: &[Entry]) -> HashMap<String, Listing> {
    let mut known: HashMap<String, Listing> = data::load(CACHE);
    let mut new: Vec<String> = entries.iter().map(|e| e.family().to_string()).filter(|f| !known.contains_key(f)).collect();
    new.sort();
    new.dedup();
    if new.is_empty() {
        return known;
    }
    let found = super::parallel(new, |f| {
        let l = lookup(&f).inspect_err(|e| log::warn!("{f}: {e}")).ok();
        (f, l)
    });
    // After a network failure there is no answer to keep, so it is asked again next time.
    known.extend(found.into_iter().filter_map(|(f, l)| Some((f, l?))));
    data::save(CACHE, &known);
    known
}

fn lookup(family: &str) -> Result<Listing> {
    let r = HTTP
        .get("https://displaycatalog.mp.microsoft.com/v7.0/products/lookup")
        .query("alternateId", "PackageFamilyName")
        .query("value", family)
        .query("market", "US")
        .query("languages", "en-US")
        .query("fieldsTemplate", "Details")
        .call()
        .map_err(|_| anyhow!("could not reach the Microsoft Store"))?;
    Ok(listing(&json(r, "Microsoft Store")?))
}

/// A package that is not in the Store gives an empty listing.
fn listing(v: &Value) -> Listing {
    let p = &v["Products"][0];
    let images = p["LocalizedProperties"][0]["Images"].as_array().cloned().unwrap_or_default();
    let art = |names: &[&str], width: u32| {
        let i = names.iter().find_map(|n| images.iter().find(|i| i["ImagePurpose"] == *n))?;
        let u = s(&i["Uri"]);
        let u = if u.starts_with("//") { format!("https:{u}") } else { u };
        u.starts_with("https://").then(|| format!("{u}?w={width}"))
    };
    Listing {
        game: p["ProductKind"] == "Game",
        product: s(&p["ProductId"]),
        cover: art(&["Poster", "BrandedKeyArt", "BoxArt"], 440),
        hero: art(&["SuperHeroArt", "TitledHeroArt"], 1920),
    }
}

/// Whether text is a name Windows starts a packaged app by, and nothing else.
pub fn valid(aumid: &str) -> bool {
    let plain = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    aumid.split_once('!').is_some_and(|(f, a)| plain(f) && plain(a))
}

#[cfg(not(windows))]
fn entries() -> Vec<Entry> {
    vec![]
}

#[cfg(not(windows))]
pub fn icon(_aumid: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
pub use win::icon;
#[cfg(windows)]
use win::entries;

#[cfg(windows)]
mod win {
    use super::Entry;
    use std::path::Path;
    use windows::{
        ApplicationModel::{Core::AppListEntry, Package, PackageSignatureKind},
        Foundation::Size,
        Management::Deployment::PackageManager,
        Storage::Streams::DataReader,
        core::{HSTRING, Result},
    };

    /// The current user's packages, without the parts of Windows itself.
    fn packages() -> Vec<Package> {
        let all = PackageManager::new().and_then(|m| m.FindPackagesByUserSecurityId(&HSTRING::new()));
        let all = match all {
            Ok(a) => a,
            Err(e) => {
                log::error!("could not list the installed packages: {e}");
                return vec![];
            }
        };
        let wanted = |p: &Package| -> Result<bool> {
            Ok(!p.IsFramework()? && !p.IsResourcePackage()? && p.SignatureKind()? != PackageSignatureKind::System)
        };
        all.into_iter().filter(|p| wanted(p).unwrap_or(false)).collect()
    }

    fn starts(p: &Package) -> Vec<AppListEntry> {
        p.GetAppListEntries().map(|l| l.into_iter().collect()).unwrap_or_default()
    }

    pub fn entries() -> Vec<Entry> {
        let mut out = vec![];
        for p in packages() {
            let list = starts(&p);
            if list.is_empty() {
                continue;
            }
            let game = p.InstalledPath().is_ok_and(|d| says_game(Path::new(&d.to_string())));
            for e in list {
                let read = || -> Result<Entry> {
                    Ok(Entry { name: e.DisplayInfo()?.DisplayName()?.to_string(), aumid: e.AppUserModelId()?.to_string(), game })
                };
                out.extend(read().ok().filter(|e| super::valid(&e.aumid) && !e.name.trim().is_empty()));
            }
        }
        out
    }

    /// Xbox games come with this file; older Store games with Xbox Live answer to an address of this kind.
    fn says_game(dir: &Path) -> bool {
        dir.join("MicrosoftGame.config").exists()
            || std::fs::read(dir.join("AppxManifest.xml")).is_ok_and(|m| String::from_utf8_lossy(&m).contains("ms-xbl-"))
    }

    /// The picture Windows shows for an app.
    pub fn icon(aumid: &str) -> Option<Vec<u8>> {
        let family = aumid.split('!').next()?;
        let mine = |p: &Package| p.Id().and_then(|i| i.FamilyName()).is_ok_and(|f| f.to_string() == family);
        let e = packages().iter().filter(|p| mine(p)).flat_map(starts).find(|e| e.AppUserModelId().is_ok_and(|a| a.to_string() == aumid))?;
        let read = || -> Result<Vec<u8>> {
            let from = e.DisplayInfo()?.GetLogo(Size { Width: 256., Height: 256. })?.OpenReadAsync()?.join()?;
            let len = from.Size()?.min(8 << 20) as u32;
            let r = DataReader::CreateDataReader(&from)?;
            let mut b = vec![0; r.LoadAsync(len)?.join()? as usize];
            r.ReadBytes(&mut b)?;
            Ok(b)
        };
        read().inspect_err(|e| log::warn!("{aumid}: no icon: {e}")).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json as j;

    fn entry(name: &str, aumid: &str, game: bool) -> Entry {
        Entry { name: name.into(), aumid: aumid.into(), game }
    }

    #[test]
    fn tells_games_from_apps() {
        let forza = listing(&j!({"Products": [{"ProductId": "9NNX", "ProductKind": "Game", "LocalizedProperties": [{"Images": [
            {"ImagePurpose": "BoxArt", "Uri": "//img/box"}, {"ImagePurpose": "Poster", "Uri": "//img/poster"},
            {"ImagePurpose": "SuperHeroArt", "Uri": "https://img/hero"}]}]}]}));
        assert_eq!(forza, Listing {
            game: true, product: "9NNX".into(), cover: Some("https://img/poster?w=440".into()), hero: Some("https://img/hero?w=1920".into()),
        });
        let unknown = listing(&j!({"BigIds": [], "TotalResultCount": 0}));
        assert_eq!(unknown, Listing::default());
        let known = HashMap::from([("Ms.Forza_1".to_string(), forza), ("Me.Homebrew_1".into(), unknown)]);
        let g = games(vec![
            entry("Forza", "Ms.Forza_1!Game", false), entry("Forza settings", "Ms.Forza_1!Tool", false),
            entry("Homebrew", "Me.Homebrew_1!App", true), entry("Calculator", "Ms.Calc_1!App", false),
        ], &known);
        let got: Vec<_> = g.iter().map(|g| (g.id(), g.installed, g.store_url())).collect();
        assert_eq!(got, [
            ("microsoft:Ms.Forza_1!Game".into(), true, "https://apps.microsoft.com/detail/9NNX".into()),
            ("microsoft:Me.Homebrew_1!App".into(), true, "https://apps.microsoft.com/search?query=Homebrew".into()),
        ]);
    }

    #[test]
    fn only_app_names_are_started() {
        assert!(valid("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"));
        for bad in ["", "App", "a!", "!b", "a!b!c", "a b!c", r"..\x!y", "a!b\\c", "a!b?c"] {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    #[ignore = "uses the network"]
    fn live_catalogue() {
        let f = lookup("Microsoft.624F8B84B80_8wekyb3d8bbwe").unwrap();
        assert!(f.game && f.product == "9NNX1VVR3KNQ", "{f:?}");
        for u in [f.cover.unwrap(), f.hero.unwrap()] {
            let b = HTTP.get(&u).call().unwrap().body_mut().with_config().limit(32 << 20).read_to_vec().unwrap();
            let i = image::load_from_memory(&b).unwrap();
            println!("{u}: {}x{}, {} bytes", i.width(), i.height(), b.len());
        }
        assert!(!lookup("Microsoft.WindowsCalculator_8wekyb3d8bbwe").unwrap().game);
        assert_eq!(lookup("Nope.Nope_8wekyb3d8bbwe").unwrap(), Listing::default());
    }

    /// On Windows, prints what Couch sees.
    #[test]
    #[ignore = "depends on this computer"]
    fn live_packages() {
        for e in entries() {
            println!("{e:?} icon: {:?}", icon(&e.aumid).map(|b| b.len()));
        }
        println!("games: {:?}", installed().iter().map(Game::id).collect::<Vec<_>>());
    }
}
