//! Everything the launcher does in response to a button, with no drawing code.
//! This keeps the whole interface testable without a window.

use crate::{
    data::{Bookmark, Game, Prefs, Store},
    input::Nav,
    launch::Power,
    osk::{Osk, Out},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Home,
    Library,
    Web,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Home, Tab::Library, Tab::Web, Tab::Settings];
    pub fn name(self) -> &'static str {
        ["Home", "Library", "Web", "Settings"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Installed,
    Store(Store),
    Favourites,
    Hidden,
    Search,
}

impl Filter {
    pub const ALL: [Filter; 8] = [
        Filter::All,
        Filter::Installed,
        Filter::Store(Store::Steam),
        Filter::Store(Store::Epic),
        Filter::Store(Store::Gog),
        Filter::Favourites,
        Filter::Hidden,
        Filter::Search,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Installed => "Installed",
            Filter::Store(s) => s.name(),
            Filter::Favourites => "Favourites",
            Filter::Hidden => "Hidden",
            Filter::Search => "Search",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Account(Store),
    Refresh,
    Autostart,
    Power,
}

impl Setting {
    pub const ALL: [Setting; 6] = [
        Setting::Account(Store::Steam),
        Setting::Account(Store::Epic),
        Setting::Account(Store::Gog),
        Setting::Refresh,
        Setting::Autostart,
        Setting::Power,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameAct {
    Play,
    Install,
    Favourite,
    Hide,
    StorePage,
}

pub const POWER_ITEMS: [&str; 5] = ["Return to Couch", "Sleep", "Restart", "Shut down", "Exit Couch"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Power(Power),
    SignOut(Store),
}

#[derive(Clone, Debug)]
pub enum Modal {
    Game { id: String, sel: usize },
    Power { sel: usize },
    /// Starts on "Cancel", so a stray press does nothing.
    Confirm { ask: Ask, yes: bool },
    /// The sign-in address, once Steam has sent it.
    SteamQr { url: Option<String> },
    Search { osk: Osk },
    Address { osk: Osk, text: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Play(String),
    Install(String),
    Browse(String),
    SignIn(Store),
    CancelSteam,
    SignOut(Store),
    Refresh,
    SavePrefs,
    ToggleAutostart,
    Power(Power),
    Quit,
}

pub const COLS: usize = 7;
pub const WEB_COLS: usize = 4;

pub struct Core {
    pub games: Vec<Game>,
    pub prefs: Prefs,
    pub signed_in: Vec<Store>,
    pub tab: Tab,
    pub on_tabs: bool,
    pub rows: Vec<(&'static str, Vec<usize>)>,
    pub row: usize,
    pub cols: Vec<usize>,
    pub filter: usize,
    pub on_filters: bool,
    pub list: Vec<usize>,
    pub sel: usize,
    pub query: String,
    pub web: usize,
    pub setting: usize,
    pub modal: Option<Modal>,
}

impl Core {
    pub fn new(games: Vec<Game>, prefs: Prefs, signed_in: Vec<Store>) -> Self {
        let mut c = Core {
            games, prefs, signed_in, tab: Tab::Home, on_tabs: false, rows: vec![], row: 0, cols: vec![], filter: 0,
            on_filters: false, list: vec![], sel: 0, query: String::new(), web: 0, setting: 0, modal: None,
        };
        c.rebuild();
        c
    }

    pub fn find(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id() == id)
    }

    fn played(&self, g: &Game) -> u64 {
        g.last_played.max(self.prefs.played.get(&g.id()).copied().unwrap_or(0))
    }

    fn is(&self, set: &std::collections::HashSet<String>, i: usize) -> bool {
        set.contains(&self.games[i].id())
    }

    /// The game under the cursor on the current screen.
    pub fn focused(&self) -> Option<&Game> {
        let i = match self.tab {
            Tab::Home => *self.rows.get(self.row)?.1.get(*self.cols.get(self.row)?)?,
            Tab::Library => *self.list.get(self.sel)?,
            _ => return None,
        };
        self.games.get(i)
    }

    /// Recomputes rows and lists, keeping the cursor on the same game where possible.
    pub fn rebuild(&mut self) {
        let keep = self.focused().map(Game::id);
        let visible: Vec<usize> = (0..self.games.len()).filter(|&i| !self.is(&self.prefs.hidden, i)).collect();
        let pick = |f: &dyn Fn(usize) -> bool| visible.iter().copied().filter(|&i| f(i)).collect::<Vec<_>>();
        let mut recent = pick(&|i| self.played(&self.games[i]) > 0);
        recent.sort_by_key(|&i| std::cmp::Reverse((self.games[i].installed, self.played(&self.games[i]))));
        recent.truncate(12);
        let mut waiting = pick(&|i| !self.games[i].installed && self.played(&self.games[i]) == 0);
        waiting.truncate(20);
        let rows = [
            ("Continue playing", recent),
            ("Favourites", pick(&|i| self.is(&self.prefs.favourites, i))),
            ("Installed", pick(&|i| self.games[i].installed)),
            ("Not played yet", waiting),
        ];
        let rows: Vec<_> = rows.into_iter().filter(|(_, v)| !v.is_empty()).collect();

        let q = self.query.trim().to_lowercase();
        self.list = (0..self.games.len())
            .filter(|&i| {
                let (g, hidden) = (&self.games[i], self.is(&self.prefs.hidden, i));
                match Filter::ALL[self.filter] {
                    Filter::Hidden => hidden,
                    _ if hidden => false,
                    Filter::All => true,
                    Filter::Installed => g.installed,
                    Filter::Store(s) => g.store == s,
                    Filter::Favourites => self.is(&self.prefs.favourites, i),
                    Filter::Search => g.title.to_lowercase().contains(&q),
                }
            })
            .collect();
        self.rows = rows;
        self.cols.resize(self.rows.len(), 0);
        for (c, (_, r)) in self.cols.iter_mut().zip(&self.rows) {
            *c = (*c).min(r.len() - 1);
        }
        self.row = self.row.min(self.rows.len().saturating_sub(1));
        self.sel = self.sel.min(self.list.len().saturating_sub(1));
        if let Some(id) = keep {
            let at = |v: &[usize]| v.iter().position(|&i| self.games[i].id() == id);
            match self.tab {
                Tab::Home => {
                    if let Some(p) = self.rows.get(self.row).and_then(|r| at(&r.1)) {
                        self.cols[self.row] = p;
                    }
                }
                Tab::Library => self.sel = at(&self.list).unwrap_or(self.sel),
                _ => {}
            }
        }
        if self.list.is_empty() {
            self.on_filters = true;
        }
    }

    pub fn set_filter(&mut self, i: usize) {
        self.filter = i;
        self.sel = 0;
        self.list.clear(); // the old position has no meaning in the new list
        self.rebuild();
    }

    pub fn set_tab(&mut self, t: Tab) {
        self.tab = t;
        self.on_filters = t == Tab::Library && self.list.is_empty();
    }

    pub fn actions(&self, id: &str) -> Vec<(GameAct, &'static str)> {
        let Some(g) = self.find(id) else { return vec![] };
        vec![
            if g.installed { (GameAct::Play, "Play") } else { (GameAct::Install, "Install") },
            (GameAct::Favourite, if self.prefs.favourites.contains(id) { "Remove from favourites" } else { "Add to favourites" }),
            (GameAct::Hide, if self.prefs.hidden.contains(id) { "Show in library" } else { "Hide from library" }),
            (GameAct::StorePage, "Open store page"),
        ]
    }

    pub fn nav(&mut self, n: Nav) -> Vec<Effect> {
        if self.modal.is_some() {
            return self.nav_modal(n);
        }
        match n {
            Nav::Prev | Nav::Next => {
                let d = if n == Nav::Next { 1 } else { Tab::ALL.len() - 1 };
                self.set_tab(Tab::ALL[(self.tab as usize + d) % Tab::ALL.len()]);
                return vec![];
            }
            Nav::Menu => {
                self.modal = Some(Modal::Power { sel: 0 });
                return vec![];
            }
            Nav::Y => {
                self.open_search();
                return vec![];
            }
            _ => {}
        }
        if self.on_tabs {
            let t = self.tab as usize;
            match n {
                Nav::Left if t > 0 => self.set_tab(Tab::ALL[t - 1]),
                Nav::Right if t + 1 < Tab::ALL.len() => self.set_tab(Tab::ALL[t + 1]),
                Nav::Down | Nav::Select => self.on_tabs = false,
                Nav::Back => self.modal = Some(Modal::Power { sel: 0 }),
                _ => {}
            }
            return vec![];
        }
        if n == Nav::Back {
            self.on_tabs = true;
            return vec![];
        }
        match self.tab {
            Tab::Home => self.nav_home(n),
            Tab::Library => self.nav_library(n),
            Tab::Web => self.nav_web(n),
            Tab::Settings => self.nav_settings(n),
        }
    }

    fn open_search(&mut self) {
        self.tab = Tab::Library;
        self.on_tabs = false;
        self.query.clear();
        self.set_filter(Filter::ALL.len() - 1);
        self.modal = Some(Modal::Search { osk: Osk::new() });
    }

    fn open_game(&mut self, quick: bool) -> Vec<Effect> {
        let Some(g) = self.focused() else { return vec![] };
        let id = g.id();
        if quick && g.installed {
            return self.play(id);
        }
        self.modal = Some(Modal::Game { id, sel: 0 });
        vec![]
    }

    fn play(&mut self, id: String) -> Vec<Effect> {
        self.prefs.played.insert(id.clone(), crate::data::now());
        self.rebuild();
        vec![Effect::SavePrefs, Effect::Play(id)]
    }

    fn nav_home(&mut self, n: Nav) -> Vec<Effect> {
        if self.rows.is_empty() {
            match n {
                Nav::Select => self.set_tab(Tab::Settings),
                Nav::Up => self.on_tabs = true,
                _ => {}
            }
            return vec![];
        }
        let len = self.rows[self.row].1.len();
        let col = &mut self.cols[self.row];
        match n {
            Nav::Left => *col = col.saturating_sub(1),
            Nav::Right => *col = (*col + 1).min(len - 1),
            Nav::Up if self.row == 0 => self.on_tabs = true,
            Nav::Up => self.row -= 1,
            Nav::Down => self.row = (self.row + 1).min(self.rows.len() - 1),
            Nav::Select => return self.open_game(false),
            Nav::X => return self.open_game(true),
            _ => {}
        }
        vec![]
    }

    fn nav_library(&mut self, n: Nav) -> Vec<Effect> {
        if self.on_filters {
            match n {
                Nav::Left if self.filter > 0 => self.set_filter(self.filter - 1),
                Nav::Right if self.filter + 1 < Filter::ALL.len() => self.set_filter(self.filter + 1),
                Nav::Up => self.on_tabs = true,
                Nav::Select if Filter::ALL[self.filter] == Filter::Search => self.open_search(),
                Nav::Down | Nav::Select => self.on_filters = self.list.is_empty(),
                _ => {}
            }
            if matches!(n, Nav::Left | Nav::Right) {
                self.on_filters = true;
            }
            return vec![];
        }
        let last = self.list.len().saturating_sub(1);
        match n {
            Nav::Left => self.sel = self.sel.saturating_sub(1),
            Nav::Right => self.sel = (self.sel + 1).min(last),
            Nav::Up if self.sel < COLS => self.on_filters = true,
            Nav::Up => self.sel -= COLS,
            // From the last full row, drop onto the end of a shorter final row.
            Nav::Down if self.sel / COLS < last / COLS => self.sel = (self.sel + COLS).min(last),
            Nav::Select => return self.open_game(false),
            Nav::X => return self.open_game(true),
            _ => {}
        }
        vec![]
    }

    fn nav_web(&mut self, n: Nav) -> Vec<Effect> {
        let last = self.prefs.bookmarks.len(); // tile 0 is "Enter an address"
        self.web = self.web.min(last);
        match n {
            Nav::Left => self.web = self.web.saturating_sub(1),
            Nav::Right => self.web = (self.web + 1).min(last),
            Nav::Up if self.web < WEB_COLS => self.on_tabs = true,
            Nav::Up => self.web -= WEB_COLS,
            Nav::Down if self.web / WEB_COLS < last / WEB_COLS => self.web = (self.web + WEB_COLS).min(last),
            Nav::Select if self.web == 0 => {
                self.modal = Some(Modal::Address { osk: Osk::new(), text: String::new() });
            }
            Nav::Select => return vec![Effect::Browse(self.prefs.bookmarks[self.web - 1].url.clone())],
            _ => {}
        }
        vec![]
    }

    fn nav_settings(&mut self, n: Nav) -> Vec<Effect> {
        match n {
            Nav::Up if self.setting == 0 => self.on_tabs = true,
            Nav::Up => self.setting -= 1,
            Nav::Down => self.setting = (self.setting + 1).min(Setting::ALL.len() - 1),
            Nav::Select => match Setting::ALL[self.setting] {
                Setting::Account(s) if self.signed_in.contains(&s) => {
                    self.modal = Some(Modal::Confirm { ask: Ask::SignOut(s), yes: false });
                }
                Setting::Account(s) => {
                    if s == Store::Steam {
                        self.modal = Some(Modal::SteamQr { url: None });
                    }
                    return vec![Effect::SignIn(s)];
                }
                Setting::Refresh => return vec![Effect::Refresh],
                Setting::Autostart => return vec![Effect::ToggleAutostart],
                Setting::Power => self.modal = Some(Modal::Power { sel: 0 }),
            },
            _ => {}
        }
        vec![]
    }

    fn nav_modal(&mut self, n: Nav) -> Vec<Effect> {
        let step = |sel: &mut usize, len: usize| match n {
            Nav::Up => *sel = sel.saturating_sub(1),
            Nav::Down => *sel = (*sel + 1).min(len.saturating_sub(1)),
            _ => {}
        };
        let Some(mut modal) = self.modal.take() else { return vec![] };
        let mut fx = vec![];
        let keep = match &mut modal {
            Modal::Game { id, sel } => {
                let acts = self.actions(id);
                step(sel, acts.len());
                match (n, acts.get(*sel)) {
                    (Nav::Back, _) | (_, None) => false,
                    (Nav::Select, Some((act, _))) => match act {
                        GameAct::Play => {
                            fx = self.play(id.clone());
                            false
                        }
                        GameAct::Install => {
                            fx.push(Effect::Install(id.clone()));
                            false
                        }
                        GameAct::StorePage => {
                            fx.push(Effect::Browse(self.find(id).map(Game::store_url).unwrap_or_default()));
                            true
                        }
                        GameAct::Favourite | GameAct::Hide => {
                            let hide = *act == GameAct::Hide;
                            let set = if hide { &mut self.prefs.hidden } else { &mut self.prefs.favourites };
                            if !set.remove(id) {
                                set.insert(id.clone());
                            }
                            self.rebuild();
                            fx.push(Effect::SavePrefs);
                            !hide
                        }
                    },
                    _ => true,
                }
            }
            Modal::Power { sel } => {
                step(sel, POWER_ITEMS.len());
                match n {
                    Nav::Back | Nav::Menu => false,
                    Nav::Select => {
                        let ask = |p| Some(Modal::Confirm { ask: Ask::Power(p), yes: false });
                        match *sel {
                            1 => fx.push(Effect::Power(Power::Sleep)),
                            2 => self.modal = ask(Power::Restart),
                            3 => self.modal = ask(Power::ShutDown),
                            4 => fx.push(Effect::Quit),
                            _ => {}
                        }
                        false
                    }
                    _ => true,
                }
            }
            Modal::Confirm { ask, yes } => match n {
                Nav::Left | Nav::Right => {
                    *yes = !*yes;
                    true
                }
                Nav::Select => {
                    if *yes {
                        fx.push(match *ask {
                            Ask::Power(p) => Effect::Power(p),
                            Ask::SignOut(s) => Effect::SignOut(s),
                        });
                    }
                    false
                }
                n => n != Nav::Back,
            },
            Modal::SteamQr { .. } => {
                if n == Nav::Back {
                    fx.push(Effect::CancelSteam);
                }
                n != Nav::Back
            }
            Modal::Search { osk } => {
                let out = osk.nav(n);
                self.typed_search(&out)
            }
            Modal::Address { osk, text } => {
                let out = osk.nav(n);
                Self::typed_address(text, &out, &mut fx)
            }
        };
        if keep {
            self.modal = Some(modal);
        }
        fx
    }

    /// Text from the on-screen or a real keyboard. Returns whether to stay open.
    fn typed_search(&mut self, out: &Out) -> bool {
        match out {
            Out::Text(t) => self.query.push_str(t),
            Out::Backspace => drop(self.query.pop()),
            Out::Done | Out::Cancel => {
                self.on_filters = self.list.is_empty();
                return false;
            }
            Out::None => return true,
        }
        self.sel = 0;
        self.list.clear();
        self.rebuild();
        true
    }

    fn typed_address(text: &mut String, out: &Out, fx: &mut Vec<Effect>) -> bool {
        match out {
            Out::Text(t) => text.push_str(t),
            Out::Backspace => drop(text.pop()),
            Out::Done => {
                if let Some(u) = to_url(text) {
                    fx.push(Effect::Browse(u));
                }
                return false;
            }
            Out::Cancel => return false,
            Out::None => {}
        }
        true
    }

    /// Input from a physical keyboard, or a press on an on-screen key.
    pub fn typed(&mut self, out: Out) -> Vec<Effect> {
        let mut fx = vec![];
        let Some(mut m) = self.modal.take() else { return fx };
        let keep = match &mut m {
            Modal::Search { .. } => self.typed_search(&out),
            Modal::Address { text, .. } => Self::typed_address(text, &out, &mut fx),
            _ => true,
        };
        if keep {
            self.modal = Some(m);
        }
        fx
    }

    pub fn typing(&self) -> bool {
        matches!(self.modal, Some(Modal::Search { .. } | Modal::Address { .. }))
    }

    /// Adds the bookmark, or removes it if it is already there.
    pub fn toggle_bookmark(&mut self, b: Bookmark) {
        let n = self.prefs.bookmarks.len();
        self.prefs.bookmarks.retain(|x| x.url != b.url);
        if self.prefs.bookmarks.len() == n {
            self.prefs.bookmarks.push(b);
        }
        self.web = self.web.min(self.prefs.bookmarks.len());
    }

    pub fn replace_store(&mut self, store: Store, games: Vec<Game>) {
        let id = self.focused().map(Game::id);
        self.games.retain(|g| g.store != store);
        self.games.extend(games);
        self.games.sort_by_cached_key(|g| (g.title.to_lowercase(), g.id()));
        // Indexes changed, so rebuild from scratch and find the same game again.
        let (row_name, tab) = (self.rows.get(self.row).map(|r| r.0), self.tab);
        self.rows.clear();
        self.list.clear();
        self.rebuild();
        if let Some(r) = self.rows.iter().position(|r| Some(r.0) == row_name) {
            self.row = r;
        }
        let Some(id) = id else { return };
        let at = |v: &[usize]| v.iter().position(|&i| self.games[i].id() == id);
        let (col, sel) = (self.rows.get(self.row).and_then(|r| at(&r.1)), at(&self.list));
        match tab {
            Tab::Home => {
                if let Some(c) = col {
                    self.cols[self.row] = c;
                }
            }
            Tab::Library => self.sel = sel.unwrap_or(self.sel),
            _ => {}
        }
    }
}

/// An address as typed becomes a URL; anything else becomes a web search.
pub fn to_url(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(u) = url::Url::parse(t)
        && matches!(u.scheme(), "http" | "https")
    {
        return Some(u.into());
    }
    let host = t.split(['/', ':', '?']).next().unwrap_or("");
    let dotted = host.contains('.') && !host.starts_with('.') && !host.ends_with('.');
    if !t.contains(char::is_whitespace) && (dotted || host == "localhost") {
        let local = host == "localhost" || host.parse::<std::net::Ipv4Addr>().is_ok();
        let scheme = if local { "http" } else { "https" };
        if let Ok(u) = url::Url::parse(&format!("{scheme}://{t}")) {
            return Some(u.into());
        }
    }
    Some(format!("https://duckduckgo.com/?q={}", crate::data::enc(t)))
}

pub fn demo_games() -> Vec<Game> {
    let names = [
        "Astral Drift", "Bramble & Bone", "Cinder Station", "Deep Lantern", "Echoes of Verdigris", "Foxglove Run",
        "Gravel Kings", "Hollow Meridian", "Iron Orchard", "Juniper Protocol", "Kitewing", "Lowtide", "Moth & Marrow",
        "Night Freight", "Outer Hebrides Racing", "Paper Colossus", "Quiet Engines", "Rustwater", "Saltmarch",
        "The Tin Astronomer", "Umbral Tactics", "Velvet Circuit", "Wayfarer's Toll", "Xenolith", "Yonder", "Zero Harbour",
    ];
    let mk = |(i, n): (usize, &&str)| Game {
        installed: i % 3 == 0,
        last_played: if i % 4 == 0 { 1_790_000_000 - i as u64 * 90_000 } else { 0 },
        minutes: if i % 4 == 0 { 95 * (i as u64 + 1) } else { 0 },
        ..Game::new(Store::ALL[i % 3], format!("demo{i}"), *n)
    };
    names.iter().enumerate().map(mk).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Nav::*;

    fn core() -> Core {
        Core::new(demo_games(), Prefs::default(), vec![])
    }
    fn press(c: &mut Core, keys: &[Nav]) -> Vec<Effect> {
        keys.iter().flat_map(|k| c.nav(*k)).collect()
    }

    #[test]
    fn plays_with_arrows_and_ok_only() {
        let mut c = core();
        let id = c.focused().unwrap().id();
        assert!(c.focused().unwrap().installed, "installed games come first");
        assert_eq!(press(&mut c, &[Select, Select]), [Effect::SavePrefs, Effect::Play(id.clone())]);
        assert!(c.modal.is_none());
        assert_eq!(c.focused().unwrap().id(), id);
    }

    /// A basic remote has arrows, OK and Back. Everything must be reachable with those.
    #[test]
    fn remote_reaches_every_screen() {
        let mut c = core();
        press(&mut c, &[Up, Right]);
        assert_eq!((c.tab, c.on_tabs), (Tab::Library, true));
        press(&mut c, &[Down, Up, Right, Right, Right, Right, Right, Right, Right]);
        assert_eq!(Filter::ALL[c.filter], Filter::Search);
        press(&mut c, &[Select]);
        assert!(c.typing());
        press(&mut c, &[Back, Back, Right, Down, Select]);
        assert!(matches!(c.modal, Some(Modal::Address { .. })), "{:?} {:?}", c.tab, c.modal);
        press(&mut c, &[Back, Up, Right, Down]);
        assert_eq!(c.tab, Tab::Settings);
        assert_eq!(press(&mut c, &[Down, Select]), [Effect::SignIn(Store::Epic)]);
        press(&mut c, &[Back, Back]);
        assert!(matches!(c.modal, Some(Modal::Power { .. })));
    }

    #[test]
    fn shutdown_needs_a_deliberate_yes() {
        let mut c = core();
        assert_eq!(press(&mut c, &[Menu, Down, Down, Down, Select, Select]), []);
        assert!(c.modal.is_none());
        let fx = press(&mut c, &[Menu, Down, Down, Down, Select, Right, Select]);
        assert_eq!(fx, [Effect::Power(Power::ShutDown)]);
    }

    #[test]
    fn hiding_and_favourites() {
        let mut c = core();
        c.nav(Next);
        c.on_filters = false;
        let id = c.focused().unwrap().id();
        press(&mut c, &[Select, Down, Select]);
        assert!(c.prefs.favourites.contains(&id) && c.modal.is_some());
        press(&mut c, &[Down, Select]);
        assert!(c.modal.is_none() && !c.list.iter().any(|&i| c.games[i].id() == id));
        c.set_filter(Filter::ALL.iter().position(|f| *f == Filter::Hidden).unwrap());
        assert_eq!(c.list.len(), 1);
    }

    #[test]
    fn search_narrows_as_you_type() {
        let mut c = core();
        c.nav(Y);
        for t in ["l", "o", "w"] {
            c.typed(Out::Text(t.into()));
        }
        let names: Vec<_> = c.list.iter().map(|&i| c.games[i].title.as_str()).collect();
        assert_eq!(names, ["Hollow Meridian", "Lowtide"]);
        c.typed(Out::Done);
        assert!(!c.on_filters && c.modal.is_none());
    }

    #[test]
    fn grid_edges() {
        let mut c = core();
        c.set_tab(Tab::Library);
        c.sel = 20; // end of the last full row; the final row has 5
        c.nav(Down);
        assert_eq!(c.sel, 25);
        c.nav(Down);
        assert_eq!(c.sel, 25);
        c.nav(Right);
        assert_eq!(c.sel, 25);
    }

    #[test]
    fn library_refresh_keeps_your_place() {
        let mut c = core();
        c.set_tab(Tab::Library);
        c.sel = 13;
        let id = c.focused().unwrap().id();
        let store = c.focused().unwrap().store;
        let mut games: Vec<_> = c.games.iter().filter(|g| g.store == store).cloned().collect();
        games.push(Game::new(store, "new", "AAA First"));
        c.replace_store(store, games);
        assert_eq!((c.focused().unwrap().id(), c.sel), (id, 14));
    }

    /// Presses many buttons in a fixed pseudo-random order, looking for panics.
    #[test]
    fn survives_button_mashing() {
        for games in [vec![], demo_games(), demo_games()[..1].to_vec()] {
            let mut c = Core::new(games, Prefs::default(), vec![Store::Gog]);
            let all = [Up, Down, Left, Right, Select, Back, X, Y, Prev, Next, Menu, View];
            let mut r = 7u64;
            for i in 0..60_000u64 {
                r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                c.nav(all[(r >> 33) as usize % all.len()]);
                if i % 997 == 0 {
                    c.replace_store(Store::Epic, if i % 2 == 0 { vec![] } else { vec![Game::new(Store::Epic, "e", "E")] });
                }
                c.focused();
            }
        }
    }

    #[test]
    fn addresses() {
        let u = |s: &str| to_url(s).unwrap();
        assert_eq!(u("youtube.com"), "https://youtube.com/");
        assert_eq!(u("192.168.1.5:8096/web"), "http://192.168.1.5:8096/web");
        assert_eq!(u("http://a.b/c"), "http://a.b/c");
        assert_eq!(u("best co-op games"), "https://duckduckgo.com/?q=best+co-op+games");
        assert!(u("javascript:alert(1)").starts_with("https://duckduckgo.com/"));
        assert!(u("file:///etc/passwd").starts_with("https://duckduckgo.com/"));
        assert_eq!(to_url("  "), None);
    }
}
