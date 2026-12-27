//! Everything the launcher does in response to a button, with no drawing code.
//! This keeps the whole interface testable without a window.

use crate::{
    apps::Item,
    data::{AppEntry, AppKind, Bookmark, Download, Game, Prefs, Sort, Store},
    own,
    input::Nav,
    launch::Power,
    osk::{Osk, Out},
};
use std::{collections::HashMap, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Home,
    Library,
    Apps,
    Web,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 5] = [Tab::Home, Tab::Library, Tab::Apps, Tab::Web, Tab::Settings];
    pub fn name(self) -> &'static str {
        ["Home", "Library", "Apps", "Web", "Settings"][self as usize]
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
    pub fn name(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Installed => "Installed",
            // Short, so that the whole row fits.
            Filter::Store(Store::Epic) => "Epic",
            Filter::Store(Store::Microsoft) => "Microsoft",
            Filter::Store(s) => s.name(),
            Filter::Favourites => "Favourites",
            Filter::Hidden => "Hidden",
            Filter::Search => "Search",
        }
    }
}

/// One button in the row above the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Search,
    /// Takes effect as soon as the cursor is on it.
    Show(Filter),
    Sort,
    /// Adds a game that has no launcher.
    Add,
}

/// What an empty home screen offers.
pub const START: [Option<Store>; 4] = [Some(Store::Steam), Some(Store::Epic), Some(Store::Gog), None];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Account(Store),
    Refresh,
    /// Whether Netflix and the like can play.
    Video,
    Autostart,
    /// Whether the Xbox button brings Couch to the front.
    Guide,
    /// Whether Windows opens Game Bar on the Xbox button.
    #[cfg(windows)]
    GameBar,
    Power,
}

impl Setting {
    pub const ALL: &[Setting] = &[
        Setting::Account(Store::Steam),
        Setting::Account(Store::Epic),
        Setting::Account(Store::Gog),
        Setting::Refresh,
        Setting::Video,
        Setting::Autostart,
        Setting::Guide,
        #[cfg(windows)]
        Setting::GameBar,
        Setting::Power,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameAct {
    Play,
    Install,
    /// Pauses or resumes a download Couch started.
    Pause,
    Favourite,
    Hide,
    StorePage,
    Rename,
    Remove,
}

impl GameAct {
    pub fn icon(self, label: &str) -> &'static str {
        match self {
            GameAct::Play => "play",
            GameAct::Install => "download",
            GameAct::Pause => if label.starts_with("Pause") { "pause" } else { "download" },
            GameAct::Favourite => "star",
            GameAct::Hide => if label.starts_with("Hide") { "hide" } else { "show" },
            GameAct::StorePage => "bag",
            GameAct::Rename => "edit",
            GameAct::Remove => "bin",
        }
    }
}

pub const POWER_ITEMS: [(&str, &str); 5] =
    [("back", "Return to Couch"), ("moon", "Sleep"), ("restart", "Restart"), ("power", "Shut down"), ("exit", "Exit Couch")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppAct {
    Open,
    First,
    Controls,
    Tv,
    Rename,
    Remove,
}

impl AppAct {
    pub fn icon(self) -> &'static str {
        ["play", "front", "pad", "tv", "edit", "bin"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteAct {
    Open,
    First,
    Rename,
    Remove,
}

impl SiteAct {
    pub fn icon(self) -> &'static str {
        ["globe", "front", "edit", "bin"][self as usize]
    }
}

/// What the on-screen keyboard is asking for.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// An address or a search, for the browser.
    Browse,
    AppAddress,
    AppName { url: String },
    Rename(String),
    /// A program chosen to be added as a game.
    GameName(PathBuf),
    RenameGame(String),
    /// A bookmark, by its address.
    RenameSite(String),
}

/// What a file list is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Apk,
    Game,
    /// A Microsoft Store app; not files, but chosen the same way.
    StoreApp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Power(Power),
    SignOut(Store),
    RemoveApp(String),
    RemoveGame(String),
    RemoveSite(String),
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
    Entry { osk: Osk, text: String, what: Entry },
    App { id: String, sel: usize },
    /// A bookmark, by its address.
    Site { url: String, sel: usize },
    /// Choosing a file. No folder means the list of places to start from; no items, still reading.
    Files { pick: Pick, dir: Option<PathBuf>, items: Option<Vec<Item>>, sel: usize },
    Info { title: String, text: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Play(String),
    Install(String),
    /// The game, and whether to pause (or else resume) its download.
    Pause(String, bool),
    Browse(String),
    OpenApp(String),
    /// Looks for an app's icon.
    FetchIcon(String),
    /// Checks that Android apps can run, then shows the file list.
    PickApk,
    List(Pick, Option<PathBuf>),
    /// Looks for a cover for a game the user added or renamed.
    FindArt(String),
    ForgetArt(String),
    AddApk(PathBuf),
    /// Uninstalls it if it is an Android app.
    RemoveApp(AppEntry),
    AboutVideo,
    Say(&'static str),
    SignIn(Store),
    CancelSteam,
    SignOut(Store),
    Refresh,
    SavePrefs,
    ToggleAutostart,
    #[cfg(windows)]
    ToggleGameBar,
    Power(Power),
    Quit,
}

/// How many results the search screen lists beside the keyboard.
pub const FOUND: usize = 7;
pub const COLS: usize = 8;
pub const WEB_COLS: usize = 4;
pub const APP_COLS: usize = 6;
/// Tiles after the apps themselves.
pub const APP_ADD: &[&str] = if cfg!(windows) { &["Add web app", "Add Android app", "Add Store app"] } else { &["Add web app", "Add Android app"] };

pub struct Core {
    pub games: Vec<Game>,
    pub prefs: Prefs,
    pub signed_in: Vec<Store>,
    pub tab: Tab,
    pub on_tabs: bool,
    pub rows: Vec<(&'static str, Vec<usize>)>,
    pub row: usize,
    pub cols: Vec<usize>,
    pub filter: Filter,
    /// The button under the cursor in the row above the library.
    pub chip: Chip,
    pub on_filters: bool,
    pub list: Vec<usize>,
    pub sel: usize,
    pub query: String,
    pub web: usize,
    pub app: usize,
    pub start: usize,
    pub setting: usize,
    pub modal: Option<Modal>,
    /// Steam downloads Couch started, by game id.
    pub downloads: HashMap<String, Download>,
}

impl Core {
    pub fn new(games: Vec<Game>, prefs: Prefs, signed_in: Vec<Store>) -> Self {
        let mut c = Core {
            games, prefs, signed_in, tab: Tab::Home, on_tabs: false, rows: vec![], row: 0, cols: vec![], filter: Filter::All, chip: Chip::Show(Filter::All),
            on_filters: false, list: vec![], sel: 0, query: String::new(), web: 0, app: 0, start: 0, setting: 0, modal: None,
            downloads: HashMap::new(),
        };
        c.show_added();
        c
    }

    /// The buttons worth showing: some stores only once they have games, and hidden games only if there are any.
    pub fn chips(&self) -> Vec<Chip> {
        let mut v = vec![Chip::Search, Chip::Show(Filter::All), Chip::Show(Filter::Installed)];
        let has = |s: &Store| Store::ACCOUNTS.contains(s) || self.games.iter().any(|g| g.store == *s);
        v.extend(Store::ALL.into_iter().filter(has).map(|s| Chip::Show(Filter::Store(s))));
        v.push(Chip::Show(Filter::Favourites));
        if self.games.iter().any(|g| self.prefs.hidden.contains(&g.id())) {
            v.push(Chip::Show(Filter::Hidden));
        }
        v.extend([Chip::Sort, Chip::Add]);
        v
    }

    /// The button that belongs to the current filter.
    fn chip_of(f: Filter) -> Chip {
        if f == Filter::Search { Chip::Search } else { Chip::Show(f) }
    }

    /// Puts the games the user added in the library, replacing what was there.
    fn show_added(&mut self) {
        self.replace_store(Store::Other, self.prefs.games.clone());
    }

    /// Notes which added games are still on the disk. The list may have changed since `seen` was made.
    pub fn check_added(&mut self, seen: &[Game]) {
        for g in &mut self.prefs.games {
            if let Some(s) = seen.iter().find(|s| s.key == g.key && s.exec == g.exec) {
                g.installed = s.installed;
            }
        }
        self.show_added();
    }

    /// The cover and background found for an added game.
    pub fn set_art(&mut self, id: &str, (cover, hero): (Option<String>, Option<String>)) {
        if let Some(g) = self.prefs.games.iter_mut().find(|g| g.id() == id) {
            (g.cover, g.hero) = (cover, hero);
            self.show_added();
        }
    }

    pub fn find(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id() == id)
    }

    /// When a game was last played, by its store or by Couch; 0 if never.
    pub fn played(&self, g: &Game) -> u64 {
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

        let chips = self.chips();
        if !chips.contains(&Self::chip_of(self.filter)) {
            self.filter = Filter::All;
        }
        if !chips.contains(&self.chip) {
            self.chip = Self::chip_of(self.filter);
        }
        let q = words(&self.query);
        self.list = (0..self.games.len())
            .filter(|&i| {
                let (g, hidden) = (&self.games[i], self.is(&self.prefs.hidden, i));
                match self.filter {
                    Filter::Hidden => hidden,
                    _ if hidden => false,
                    Filter::All => true,
                    Filter::Installed => g.installed,
                    Filter::Store(s) => g.store == s,
                    Filter::Favourites => self.is(&self.prefs.favourites, i),
                    Filter::Search => {
                        let t = words(&g.title);
                        q.split(' ').all(|w| t.contains(w))
                    }
                }
            })
            .collect();
        // The games come in order of their names, which these sorts keep for equals.
        let mut list = std::mem::take(&mut self.list);
        let g = |i: usize| &self.games[i];
        match self.prefs.sort {
            // What starts with the words is most likely meant.
            _ if self.filter == Filter::Search => list.sort_by_key(|&i| !words(&g(i).title).starts_with(&q)),
            Sort::Name => {}
            Sort::Recent => list.sort_by_key(|&i| std::cmp::Reverse(self.played(g(i)))),
            Sort::Played => list.sort_by_key(|&i| std::cmp::Reverse(g(i).minutes)),
        }
        self.list = list;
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

    pub fn set_filter(&mut self, f: Filter) {
        self.filter = f;
        self.chip = Self::chip_of(f);
        if f != Filter::Search {
            self.query.clear();
        }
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
        let own = g.store == Store::Other;
        let mut v = vec![];
        match self.downloads.get(id) {
            _ if g.installed => v.push((GameAct::Play, "Play")),
            Some(d) => v.push((GameAct::Pause, if d.paused { "Resume download" } else { "Pause download" })),
            None if own => {} // its file is gone, and there is nowhere to install it from
            None => v.push((GameAct::Install, "Install")),
        }
        v.extend([
            (GameAct::Favourite, if self.prefs.favourites.contains(id) { "Remove from favourites" } else { "Add to favourites" }),
            (GameAct::Hide, if self.prefs.hidden.contains(id) { "Show in library" } else { "Hide from library" }),
        ]);
        if own {
            v.extend([(GameAct::Rename, "Rename"), (GameAct::Remove, "Remove from Couch")]);
        } else {
            v.push((GameAct::StorePage, "Open store page"));
        }
        v
    }

    /// Opens what can be done with the item under the cursor, if there is one.
    fn options(&mut self) -> bool {
        if self.on_tabs || self.modal.is_some() {
            return false;
        }
        self.modal = match self.tab {
            Tab::Home => self.focused().map(|g| Modal::Game { id: g.id(), sel: 0 }),
            Tab::Library if !self.on_filters => self.focused().map(|g| Modal::Game { id: g.id(), sel: 0 }),
            Tab::Apps => self.prefs.apps.get(self.app).map(|a| Modal::App { id: a.id.clone(), sel: 0 }),
            Tab::Web => self.web.checked_sub(1).and_then(|i| self.prefs.bookmarks.get(i)).map(|b| Modal::Site { url: b.url.clone(), sel: 0 }),
            _ => None,
        };
        self.modal.is_some()
    }

    /// Whether Up would leave the current list for the filters or tabs.
    pub fn at_top(&self) -> bool {
        self.modal.is_none() && (self.on_tabs || self.on_filters || match self.tab {
            Tab::Home => self.row == 0,
            Tab::Library => self.sel < COLS,
            Tab::Apps => self.app < APP_COLS,
            Tab::Web => self.web < WEB_COLS,
            Tab::Settings => self.setting == 0,
        })
    }

    /// Whether holding OK does something else here than pressing it.
    pub fn holds(&self) -> bool {
        self.modal.is_none() && !self.on_tabs && match self.tab {
            Tab::Apps => self.app < self.prefs.apps.len(),
            Tab::Web => (1..=self.prefs.bookmarks.len()).contains(&self.web),
            _ => false,
        }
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
                if !self.options() {
                    self.modal = Some(Modal::Power { sel: 0 });
                }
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
                Nav::Down | Nav::Select => {
                    self.on_tabs = false;
                    // Down goes to what is below, the filters; OK goes straight to the games.
                    self.on_filters = self.tab == Tab::Library && (n == Nav::Down || self.list.is_empty());
                }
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
            Tab::Apps => self.nav_apps(n),
            Tab::Web => self.nav_web(n),
            Tab::Settings => self.nav_settings(n),
        }
    }

    fn open_search(&mut self) {
        self.tab = Tab::Library;
        self.on_tabs = false;
        self.query.clear();
        self.set_filter(Filter::Search);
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
                Nav::Left => self.start = self.start.saturating_sub(1),
                Nav::Right => self.start = (self.start + 1).min(START.len() - 1),
                Nav::Select => {
                    return match START[self.start] {
                        Some(s) => self.account(s),
                        None => self.pick(Pick::Game),
                    };
                }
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
            let all = self.chips();
            let at = all.iter().position(|c| *c == self.chip).unwrap_or(0);
            match (n, self.chip) {
                (Nav::Left | Nav::Right, _) => {
                    let to = if n == Nav::Left { at.saturating_sub(1) } else { (at + 1).min(all.len() - 1) };
                    self.chip = all[to];
                    if let Chip::Show(f) = self.chip
                        && f != self.filter
                    {
                        self.set_filter(f);
                    }
                    self.on_filters = true;
                }
                (Nav::Up, _) => self.on_tabs = true,
                (Nav::Select, Chip::Search) => self.open_search(),
                (Nav::Select, Chip::Add) => return self.pick(Pick::Game),
                (Nav::Select, Chip::Sort) => {
                    self.prefs.sort = self.prefs.sort.next();
                    self.sel = 0;
                    self.list.clear();
                    self.rebuild();
                    self.on_filters = true;
                    return vec![Effect::SavePrefs];
                }
                (Nav::Down | Nav::Select, _) => self.on_filters = self.list.is_empty(),
                _ => {}
            }
            return vec![];
        }
        let last = self.list.len().saturating_sub(1);
        match n {
            Nav::Left => self.sel = self.sel.saturating_sub(1),
            Nav::Right => self.sel = (self.sel + 1).min(last),
            Nav::Up if self.sel < COLS => {
                self.on_filters = true;
                self.chip = Self::chip_of(self.filter);
            }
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
                self.ask(Entry::Browse, "");
            }
            Nav::Select => return vec![Effect::Browse(self.prefs.bookmarks[self.web - 1].url.clone())],
            Nav::X => drop(self.options()),
            _ => {}
        }
        vec![]
    }

    fn pick(&mut self, pick: Pick) -> Vec<Effect> {
        self.modal = Some(Modal::Files { pick, dir: None, items: None, sel: 0 });
        vec![Effect::List(pick, None)]
    }

    fn ask(&mut self, what: Entry, text: &str) {
        self.modal = Some(Modal::Entry { osk: Osk::new(), text: text.into(), what });
    }

    pub fn find_app(&self, id: &str) -> Option<&AppEntry> {
        self.prefs.apps.iter().find(|a| a.id == id)
    }

    fn nav_apps(&mut self, n: Nav) -> Vec<Effect> {
        let last = self.prefs.apps.len() + APP_ADD.len() - 1;
        self.app = self.app.min(last);
        let chosen = self.prefs.apps.get(self.app).map(|a| a.id.clone());
        match (n, chosen) {
            (Nav::Left, _) => self.app = self.app.saturating_sub(1),
            (Nav::Right, _) => self.app = (self.app + 1).min(last),
            (Nav::Up, _) if self.app < APP_COLS => self.on_tabs = true,
            (Nav::Up, _) => self.app -= APP_COLS,
            (Nav::Down, _) if self.app / APP_COLS < last / APP_COLS => self.app = (self.app + APP_COLS).min(last),
            (Nav::Select, None) => match self.app - self.prefs.apps.len() {
                0 => self.ask(Entry::AppAddress, ""),
                1 => return vec![Effect::PickApk],
                _ => return self.pick(Pick::StoreApp),
            },
            (Nav::Select, Some(id)) => return vec![Effect::OpenApp(id)],
            (Nav::X, Some(_)) => drop(self.options()),
            _ => {}
        }
        vec![]
    }

    pub fn app_actions(&self, id: &str) -> Vec<(AppAct, String)> {
        let Some(a) = self.find_app(id) else { return vec![] };
        let mut v = vec![(AppAct::Open, "Open".to_string())];
        if self.prefs.apps.first() != Some(a) {
            v.push((AppAct::First, "Move to the front".into()));
        }
        if let AppKind::Web { controls, tv, .. } = &a.kind {
            v.push((AppAct::Controls, format!("Controls: {}", controls.name())));
            v.push((AppAct::Tv, format!("Ask for the TV version: {}", if *tv { "On" } else { "Off" })));
        }
        v.extend([(AppAct::Rename, "Rename".into()), (AppAct::Remove, "Remove".into())]);
        v
    }

    fn app_act(&mut self, id: &str, act: AppAct, fx: &mut Vec<Effect>) -> bool {
        let Some(a) = self.prefs.apps.iter_mut().find(|a| a.id == id) else { return false };
        match (act, &mut a.kind) {
            (AppAct::Open, _) => fx.push(Effect::OpenApp(id.into())),
            (AppAct::First, _) => {
                if let Some(i) = self.prefs.apps.iter().position(|a| a.id == id) {
                    self.prefs.apps[..=i].rotate_right(1);
                    self.app = 0;
                    fx.push(Effect::SavePrefs);
                }
            }
            (AppAct::Controls, AppKind::Web { controls, .. }) => {
                *controls = controls.next();
                fx.push(Effect::SavePrefs);
                return true;
            }
            (AppAct::Tv, AppKind::Web { tv, .. }) => {
                *tv = !*tv;
                fx.push(Effect::SavePrefs);
                return true;
            }
            (AppAct::Rename, _) => {
                let name = a.name.clone();
                self.ask(Entry::Rename(id.into()), &name);
            }
            (AppAct::Remove, _) => self.modal = Some(Modal::Confirm { ask: Ask::RemoveApp(id.into()), yes: false }),
            _ => {}
        }
        false
    }

    pub fn site_actions(&self, url: &str) -> Vec<(SiteAct, &'static str)> {
        let Some(i) = self.prefs.bookmarks.iter().position(|b| b.url == url) else { return vec![] };
        let mut v = vec![(SiteAct::Open, "Open")];
        if i > 0 {
            v.push((SiteAct::First, "Move to the front"));
        }
        v.extend([(SiteAct::Rename, "Rename"), (SiteAct::Remove, "Remove")]);
        v
    }

    fn site_act(&mut self, url: &str, act: SiteAct, fx: &mut Vec<Effect>) {
        let Some(i) = self.prefs.bookmarks.iter().position(|b| b.url == url) else { return };
        match act {
            SiteAct::Open => fx.push(Effect::Browse(url.into())),
            SiteAct::First => {
                self.prefs.bookmarks[..=i].rotate_right(1);
                self.web = 1;
                fx.push(Effect::SavePrefs);
            }
            SiteAct::Rename => {
                let title = self.prefs.bookmarks[i].title.clone();
                self.ask(Entry::RenameSite(url.into()), &title);
            }
            SiteAct::Remove => self.modal = Some(Modal::Confirm { ask: Ask::RemoveSite(url.into()), yes: false }),
        }
    }

    /// Adds an app, or replaces one with the same id, and moves the cursor to it.
    pub fn add_app(&mut self, mut a: AppEntry) {
        let i = match self.prefs.apps.iter().position(|x| x.id == a.id) {
            Some(i) => {
                a.name = self.prefs.apps[i].name.clone(); // the user may have renamed it
                self.prefs.apps[i] = a;
                i
            }
            None => {
                self.prefs.apps.push(a);
                self.prefs.apps.len() - 1
            }
        };
        self.app = i;
    }

    /// The answer to `Effect::List`.
    pub fn listed(&mut self, what: Pick, from: Option<PathBuf>, found: Vec<Item>) {
        if let Some(Modal::Files { pick, dir, items, sel }) = &mut self.modal
            && (*pick, &*dir) == (what, &from)
            && items.is_none()
        {
            (*items, *sel) = (Some(found), 0);
        }
    }

    /// Signs in to a store, or asks whether to sign out.
    fn account(&mut self, s: Store) -> Vec<Effect> {
        if self.signed_in.contains(&s) {
            self.modal = Some(Modal::Confirm { ask: Ask::SignOut(s), yes: false });
            return vec![];
        }
        if s == Store::Steam {
            self.modal = Some(Modal::SteamQr { url: None });
        }
        vec![Effect::SignIn(s)]
    }

    fn nav_settings(&mut self, n: Nav) -> Vec<Effect> {
        match n {
            Nav::Up if self.setting == 0 => self.on_tabs = true,
            Nav::Up => self.setting -= 1,
            Nav::Down => self.setting = (self.setting + 1).min(Setting::ALL.len() - 1),
            Nav::Select => match Setting::ALL[self.setting] {
                Setting::Account(s) => return self.account(s),
                Setting::Refresh => return vec![Effect::Refresh],
                Setting::Video => return vec![Effect::AboutVideo],
                Setting::Autostart => return vec![Effect::ToggleAutostart],
                Setting::Guide => {
                    self.prefs.guide = !self.prefs.guide;
                    return vec![Effect::SavePrefs];
                }
                #[cfg(windows)]
                Setting::GameBar => return vec![Effect::ToggleGameBar],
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
                        GameAct::Pause => {
                            let paused = self.downloads.get(id.as_str()).is_some_and(|d| d.paused);
                            fx.push(Effect::Pause(id.clone(), !paused));
                            false
                        }
                        GameAct::StorePage => {
                            fx.push(Effect::Browse(self.find(id).map(Game::store_url).unwrap_or_default()));
                            true
                        }
                        GameAct::Rename => {
                            let title = self.find(id).map(|g| g.title.clone()).unwrap_or_default();
                            self.ask(Entry::RenameGame(id.clone()), &title);
                            false
                        }
                        GameAct::Remove => {
                            self.modal = Some(Modal::Confirm { ask: Ask::RemoveGame(id.clone()), yes: false });
                            false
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
                        match ask {
                            Ask::Power(p) => fx.push(Effect::Power(*p)),
                            Ask::SignOut(s) => fx.push(Effect::SignOut(*s)),
                            Ask::RemoveGame(id) => {
                                self.prefs.games.retain(|g| g.id() != *id);
                                self.prefs.favourites.remove(id);
                                self.prefs.hidden.remove(id);
                                self.prefs.played.remove(id);
                                self.show_added();
                                fx.extend([Effect::SavePrefs, Effect::ForgetArt(id.clone())]);
                            }
                            Ask::RemoveApp(id) => {
                                if let Some(i) = self.prefs.apps.iter().position(|a| a.id == *id) {
                                    let a = self.prefs.apps.remove(i);
                                    fx.extend([Effect::SavePrefs, Effect::RemoveApp(a)]);
                                }
                                self.app = self.app.min(self.prefs.apps.len() + APP_ADD.len() - 1);
                            }
                            Ask::RemoveSite(url) => {
                                self.prefs.bookmarks.retain(|b| b.url != *url);
                                self.web = self.web.min(self.prefs.bookmarks.len());
                                fx.push(Effect::SavePrefs);
                            }
                        }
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
            // The results are to the right of the keyboard.
            Modal::Search { osk } if n == Nav::Right && osk.at_right_edge() && !self.list.is_empty() && !self.query.trim().is_empty() => {
                self.typed_search(&Out::Done)
            }
            Modal::Search { osk } => {
                let out = osk.nav(n);
                self.typed_search(&out)
            }
            Modal::Entry { osk, text, what } => {
                let out = osk.nav(n);
                self.typed_entry(what, text, &out, &mut fx)
            }
            Modal::App { id, sel } => {
                let acts = self.app_actions(id);
                step(sel, acts.len());
                match (n, acts.get(*sel)) {
                    (Nav::Back, _) | (_, None) => false,
                    (Nav::Select, Some((act, _))) => self.app_act(id, *act, &mut fx),
                    _ => true,
                }
            }
            Modal::Site { url, sel } => {
                let acts = self.site_actions(url);
                step(sel, acts.len());
                match (n, acts.get(*sel)) {
                    (Nav::Back, _) | (_, None) => false,
                    (Nav::Select, Some((act, _))) => {
                        self.site_act(url, *act, &mut fx);
                        false
                    }
                    _ => true,
                }
            }
            Modal::Files { pick, dir, items, sel } => {
                let n_items = items.as_ref().map_or(0, Vec::len);
                step(sel, n_items);
                match n {
                    // Back goes up, until the places Couch started from.
                    Nav::Back | Nav::Left => match dir.take() {
                        Some(d) => {
                            let start = crate::apps::places(*pick).iter().any(|p| p.path == d);
                            *dir = if start { None } else { d.parent().map(Into::into) };
                            *items = None;
                            fx.push(Effect::List(*pick, dir.clone()));
                            true
                        }
                        None => n == Nav::Left,
                    },
                    Nav::Select => match items.as_ref().and_then(|i| i.get(*sel)).cloned() {
                        Some(i) if i.folder => {
                            (*dir, *items) = (Some(i.path), None);
                            fx.push(Effect::List(*pick, dir.clone()));
                            true
                        }
                        Some(i) => {
                            match pick {
                                Pick::Apk => fx.push(Effect::AddApk(i.path)),
                                Pick::Game => {
                                    let listed = dir.as_deref() == Some(own::PROGRAMS.as_ref());
                                    let name = if listed { i.name } else { own::name_for(&i.path) };
                                    self.ask(Entry::GameName(i.path), &name);
                                }
                                Pick::StoreApp => {
                                    let aumid = i.path.to_string_lossy().into_owned();
                                    self.add_app(AppEntry { id: aumid.clone(), name: i.name, kind: AppKind::Windows { aumid: aumid.clone() } });
                                    fx.extend([Effect::SavePrefs, Effect::FetchIcon(aumid)]);
                                }
                            }
                            false
                        }
                        None => true,
                    },
                    _ => true,
                }
            }
            Modal::Info { .. } => !matches!(n, Nav::Back | Nav::Select | Nav::Menu),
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
                if self.query.trim().is_empty() {
                    self.set_filter(Filter::All);
                }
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

    fn typed_entry(&mut self, what: &Entry, text: &mut String, out: &Out, fx: &mut Vec<Effect>) -> bool {
        match out {
            Out::Text(t) => text.push_str(t),
            Out::Backspace => drop(text.pop()),
            Out::Done => match what {
                Entry::Browse => {
                    fx.extend(to_url(text).map(Effect::Browse));
                    return false;
                }
                Entry::AppAddress => match to_address(text) {
                    Some(url) => {
                        let name = name_for(&url);
                        self.ask(Entry::AppName { url }, &name);
                        return false;
                    }
                    None if text.trim().is_empty() => return false,
                    None => fx.push(Effect::Say("That is not a web address. It should look like example.com")),
                },
                Entry::AppName { url } => {
                    let name = if text.trim().is_empty() { name_for(url) } else { text.trim().to_string() };
                    let used = |id: &str| self.prefs.apps.iter().any(|a| a.id == id);
                    let id = (1..).map(|n| format!("web-{n}")).find(|id| !used(id)).unwrap_or_default();
                    self.add_app(AppEntry { id: id.clone(), name, kind: AppKind::Web { url: url.clone(), controls: Default::default(), tv: false } });
                    fx.extend([Effect::SavePrefs, Effect::FetchIcon(id)]);
                    return false;
                }
                Entry::GameName(path) => {
                    let name = if text.trim().is_empty() { own::name_for(path) } else { text.trim().to_string() };
                    let id = self.add_game(path, name);
                    fx.extend([Effect::SavePrefs, Effect::FindArt(id)]);
                    return false;
                }
                Entry::RenameGame(id) => {
                    let name = text.trim();
                    if let Some(g) = self.prefs.games.iter_mut().find(|g| g.id() == *id)
                        && !name.is_empty()
                        && g.title != name
                    {
                        g.title = name.into();
                        self.show_added();
                        fx.extend([Effect::SavePrefs, Effect::FindArt(id.clone())]);
                    }
                    return false;
                }
                Entry::RenameSite(url) => {
                    let name = text.trim();
                    if let Some(b) = self.prefs.bookmarks.iter_mut().find(|b| b.url == *url)
                        && !name.is_empty()
                    {
                        b.title = name.into();
                        fx.push(Effect::SavePrefs);
                    }
                    return false;
                }
                Entry::Rename(id) => {
                    let name = text.trim();
                    if let Some(a) = self.prefs.apps.iter_mut().find(|a| a.id == *id)
                        && !name.is_empty()
                    {
                        a.name = name.into();
                        fx.push(Effect::SavePrefs);
                    }
                    return false;
                }
            },
            Out::Cancel => return false,
            Out::None => {}
        }
        true
    }

    /// Adds a program as a game, or renames it if it was added before, and moves the cursor to it.
    fn add_game(&mut self, path: &std::path::Path, title: String) -> String {
        let exec = Some(own::exec(path));
        let id = match self.prefs.games.iter_mut().find(|g| g.exec == exec) {
            Some(g) => {
                (g.title, g.installed) = (title, true);
                g.id()
            }
            None => {
                // Never a number used before, or a new game would get a removed one's cover.
                let mut key = crate::data::now();
                while self.prefs.games.iter().any(|g| g.key == key.to_string()) {
                    key += 1;
                }
                let g = Game { installed: true, exec, ..Game::new(Store::Other, key.to_string(), title) };
                self.prefs.games.push(g.clone());
                g.id()
            }
        };
        self.show_added();
        (self.tab, self.on_tabs) = (Tab::Library, false);
        self.set_filter(Filter::Store(Store::Other));
        self.sel = self.list.iter().position(|&i| self.games[i].id() == id).unwrap_or(0);
        self.on_filters = self.list.is_empty();
        id
    }

    /// Input from a physical keyboard, or a press on an on-screen key.
    pub fn typed(&mut self, out: Out) -> Vec<Effect> {
        let mut fx = vec![];
        let Some(mut m) = self.modal.take() else { return fx };
        let keep = match &mut m {
            Modal::Search { .. } => self.typed_search(&out),
            Modal::Entry { text, what, .. } => self.typed_entry(what, text, &out, &mut fx),
            _ => true,
        };
        if keep {
            self.modal = Some(m);
        }
        fx
    }

    pub fn typing(&self) -> bool {
        matches!(self.modal, Some(Modal::Search { .. } | Modal::Entry { .. }))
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
/// A title or search in its plainest form: "The Witcher® 3: Wild Hunt" is "the witcher 3 wild hunt".
fn words(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à'..='å' => 'a',
            'ç' => 'c',
            'è'..='ë' => 'e',
            'ì'..='ï' => 'i',
            'ñ' => 'n',
            'ò'..='ö' | 'ø' | 'ō' => 'o',
            'ù'..='ü' | 'ū' => 'u',
            '\'' | '’' | '®' | '™' | '©' => continue,
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        if c != ' ' || !(out.is_empty() || out.ends_with(' ')) {
            out.push(c);
        }
    }
    out.truncate(out.trim_end().len());
    out
}

pub fn to_url(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    to_address(t).or_else(|| Some(format!("https://duckduckgo.com/?q={}", crate::data::enc(t))))
}

/// A first guess at a web app's name: "https://music.example.co.uk/x" gives "Example".
fn name_for(url: &str) -> String {
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return host;
    }
    let mut parts: Vec<&str> = host.split('.').collect();
    if parts.len() > 1 {
        parts.pop();
    }
    if parts.len() > 1 && parts.last().is_some_and(|p| p.len() <= 3) {
        parts.pop();
    }
    let mut c = parts.last().unwrap_or(&"").chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Reads text as a web address, adding "https://" where it is missing.
fn to_address(text: &str) -> Option<String> {
    let t = text.trim();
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
    None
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
        ..Game::new(Store::ACCOUNTS[i % 3], format!("demo{i}"), *n)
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
    fn downloads_can_be_paused_and_resumed() {
        let mut c = core();
        let id = c.games.iter().find(|g| !g.installed).unwrap().id();
        assert_eq!(c.actions(&id)[0], (GameAct::Install, "Install"));
        c.downloads.insert(id.clone(), Download { queued: true, ..Default::default() });
        assert_eq!(c.actions(&id)[0], (GameAct::Pause, "Pause download"));
        c.modal = Some(Modal::Game { id: id.clone(), sel: 0 });
        assert_eq!(c.nav(Nav::Select), [Effect::Pause(id.clone(), true)]);
        c.downloads.get_mut(&id).unwrap().paused = true;
        assert_eq!(c.actions(&id)[0], (GameAct::Pause, "Resume download"));
        c.modal = Some(Modal::Game { id: id.clone(), sel: 0 });
        assert_eq!(c.nav(Nav::Select), [Effect::Pause(id, false)]);
    }

    #[test]
    fn remote_reaches_every_screen() {
        let mut c = core();
        press(&mut c, &[Up, Right]);
        assert_eq!((c.tab, c.on_tabs), (Tab::Library, true));
        press(&mut c, &[Down]);
        assert!(c.on_filters, "the filters are what is below the tabs");
        press(&mut c, &[Left]);
        assert_eq!((c.chip, c.filter, c.list.len()), (Chip::Search, Filter::All, 26), "passing a button changes nothing");
        press(&mut c, &[Select]);
        assert!(c.typing());
        press(&mut c, &[Back, Back, Right, Down, Right, Select]);
        assert!(matches!(c.modal, Some(Modal::Entry { what: Entry::AppAddress, .. })));
        press(&mut c, &[Back, Up, Right, Down, Select]);
        assert!(matches!(c.modal, Some(Modal::Entry { what: Entry::Browse, .. })), "{:?} {:?}", c.tab, c.modal);
        press(&mut c, &[Back, Up, Right, Down]);
        assert_eq!(c.tab, Tab::Settings);
        assert_eq!(press(&mut c, &[Down, Select]), [Effect::SignIn(Store::Epic)]);
        while Setting::ALL[c.setting] != Setting::Guide {
            press(&mut c, &[Down]);
        }
        assert!(c.prefs.guide, "on unless turned off");
        assert_eq!(press(&mut c, &[Select]), [Effect::SavePrefs]);
        assert!(!c.prefs.guide);
        press(&mut c, &[Back, Back]);
        assert!(matches!(c.modal, Some(Modal::Power { .. })));
    }

    #[test]
    fn shutdown_needs_a_deliberate_yes() {
        let mut c = core();
        assert_eq!(press(&mut c, &[Back, Back, Down, Down, Down, Select, Select]), []);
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
        c.set_filter(Filter::Hidden);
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
        assert_eq!(names, ["Lowtide", "Hollow Meridian"]);
        c.typed(Out::Done);
        assert!(!c.on_filters && c.modal.is_none());
        // Leaving without a word shows everything again.
        press(&mut c, &[Y, Back]);
        assert_eq!((c.filter, c.list.len()), (Filter::All, 26));
    }

    #[test]
    fn search_forgives() {
        let titles = ["The Witcher® 3: Wild Hunt", "Pokémon Quest", "Baldur's Gate 3", "Gate of Hunters"];
        let mut c = Core::new(titles.iter().enumerate().map(|(i, t)| Game::new(Store::Steam, i.to_string(), *t)).collect(), Prefs::default(), vec![]);
        let mut find = |q: &str| {
            c.nav(Y);
            c.typed(Out::Text(q.into()));
            c.modal = None;
            c.list.iter().map(|&i| c.games[i].title.as_str().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(find("witcher 3"), [titles[0]]);
        assert_eq!(find("hunt the"), [titles[0]]);
        assert_eq!(find("POKEMON "), [titles[1]]);
        assert_eq!(find("baldurs"), [titles[2]]);
        assert_eq!(find("gate"), [titles[3], titles[2]], "titles that start with it come first");
    }

    #[test]
    fn right_from_the_keyboard_goes_to_the_results() {
        let mut c = core();
        c.nav(Y);
        press(&mut c, &[Left]);
        press(&mut c, &[Right]);
        assert!(c.typing(), "nothing typed yet");
        c.typed(Out::Text("low".into()));
        press(&mut c, &[Left, Right]);
        assert!(!c.typing() && !c.on_filters);
        assert_eq!(c.focused().unwrap().title, "Lowtide");
    }

    #[test]
    fn sorts_the_library() {
        let mut c = core();
        c.set_tab(Tab::Library);
        c.chip = Chip::Sort;
        c.on_filters = true;
        assert_eq!(c.nav(Select), [Effect::SavePrefs]);
        let t: Vec<u64> = c.list.iter().map(|&i| c.played(&c.games[i])).collect();
        assert!(c.prefs.sort == Sort::Recent && c.on_filters && t.is_sorted_by(|a, b| a >= b));
        c.nav(Select);
        let t: Vec<u64> = c.list.iter().map(|&i| c.games[i].minutes).collect();
        assert!(c.prefs.sort == Sort::Played && t.is_sorted_by(|a, b| a >= b));
        c.nav(Select);
        assert_eq!((c.prefs.sort, c.list[0]), (Sort::Name, 0));
    }

    #[test]
    fn a_first_start_leads_somewhere() {
        let mut c = Core::new(vec![], Prefs::default(), vec![]);
        assert_eq!(press(&mut c, &[Right, Select]), [Effect::SignIn(Store::Epic)]);
        assert_eq!(press(&mut c, &[Right, Right, Right, Select]), [Effect::List(Pick::Game, None)]);
    }

    #[test]
    fn sites_can_be_moved_and_removed() {
        let mut c = core();
        c.set_tab(Tab::Web);
        assert!(!c.holds());
        press(&mut c, &[Right, Right]);
        assert!(c.holds());
        assert_eq!(press(&mut c, &[Menu, Down, Select]), [Effect::SavePrefs]);
        assert_eq!((c.prefs.bookmarks[0].title.as_str(), c.web), ("Twitch", 1));
        press(&mut c, &[Menu, Down, Select]);
        c.typed(Out::Text("!".into()));
        c.typed(Out::Done);
        assert_eq!(c.prefs.bookmarks[0].title, "Twitch!");
        assert_eq!(press(&mut c, &[Menu, Down, Down, Select, Right, Select]), [Effect::SavePrefs]);
        assert_eq!((c.prefs.bookmarks.len(), c.prefs.bookmarks[0].title.as_str()), (5, "YouTube"));
    }

    #[test]
    fn grid_edges() {
        let mut c = core();
        c.set_tab(Tab::Library);
        c.sel = 23; // end of the last full row; the final row has 2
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
    fn adds_changes_and_removes_a_web_app() {
        let mut c = core();
        c.set_tab(Tab::Apps);
        assert_eq!(c.nav(Select), [Effect::OpenApp("youtube-tv".into())], "one press opens an app");
        press(&mut c, &[Right, Select]);
        c.typed(Out::Text("not an address".into()));
        assert!(matches!(c.typed(Out::Done)[..], [Effect::Say(_)]) && c.modal.is_some());
        press(&mut c, &[Back, Select]);
        c.typed(Out::Text("www.plex.tv/web".into()));
        assert_eq!(c.typed(Out::Done), []);
        assert!(matches!(&c.modal, Some(Modal::Entry { text, .. }) if text == "Plex"));
        assert_eq!(c.typed(Out::Done), [Effect::SavePrefs, Effect::FetchIcon("web-1".into())]);
        assert_eq!(c.nav(Select), [Effect::OpenApp("web-1".into())]);
        assert!(c.holds());
        press(&mut c, &[Menu, Down, Down, Select, Down, Select]);
        let web = AppKind::Web { url: "https://www.plex.tv/web".into(), controls: crate::data::Controls::Keys, tv: true };
        assert_eq!(c.find_app("web-1").unwrap().kind, web);
        // Rename, then remove. Removing asks first and starts on "Cancel".
        press(&mut c, &[Down, Select]);
        c.typed(Out::Text("!".into()));
        c.typed(Out::Done);
        assert_eq!(c.find_app("web-1").unwrap().name, "Plex!");
        press(&mut c, &[Menu, Down, Down, Down, Down, Down, Select, Select]);
        assert!(c.find_app("web-1").is_some());
        let fx = press(&mut c, &[X, Down, Down, Down, Down, Down, Select, Right, Select]);
        assert!(matches!(&fx[..], [Effect::SavePrefs, Effect::RemoveApp(a)] if a.name == "Plex!"));
        assert!(c.find_app("web-1").is_none() && c.app < c.prefs.apps.len() + APP_ADD.len());
    }

    #[test]
    fn chooses_an_apk() {
        let mut c = core();
        c.set_tab(Tab::Apps);
        assert_eq!(press(&mut c, &[Right, Right, Select]), [Effect::PickApk]);
        c.modal = Some(Modal::Files { pick: Pick::Apk, dir: None, items: None, sel: 0 });
        assert_eq!(c.nav(Select), [], "nothing to choose while reading");
        let item = |n: &str, folder| Item { name: n.into(), path: PathBuf::from("/couch-test").join(n), folder };
        c.listed(Pick::Apk, None, vec![item("sub", true)]);
        let sub = Some(PathBuf::from("/couch-test/sub"));
        assert_eq!(c.nav(Select), [Effect::List(Pick::Apk, sub.clone())]);
        c.listed(Pick::Apk, None, vec![item("late.apk", false)]); // an answer for a folder already left
        assert!(matches!(&c.modal, Some(Modal::Files { items: None, .. })));
        c.listed(Pick::Apk, sub, vec![item("a.apk", false), item("b.apk", false)]);
        assert_eq!(press(&mut c, &[Down, Select]), [Effect::AddApk("/couch-test/b.apk".into())]);
        assert!(c.modal.is_none());
    }

    #[test]
    fn adds_renames_and_removes_an_own_game() {
        let mut c = core();
        c.set_tab(Tab::Library);
        assert!(!c.chips().contains(&Chip::Show(Filter::Store(Store::Other))));
        press(&mut c, &[Up]);
        press(&mut c, &[Right; 12]);
        assert_eq!((c.chip, c.filter), (Chip::Add, Filter::Favourites));
        assert_eq!(c.nav(Select), [Effect::List(Pick::Game, None)]);
        let file = |p: &str| vec![Item { name: "game.exe".into(), path: p.into(), folder: false }];
        c.listed(Pick::Apk, None, file("/wrong/list.apk"));
        c.listed(Pick::Game, None, file("/games/Tunic/game.exe"));
        c.nav(Select);
        assert!(matches!(&c.modal, Some(Modal::Entry { text, .. }) if text == "Tunic"));
        let fx = c.typed(Out::Done);
        let g = c.focused().unwrap().clone();
        assert_eq!(fx, [Effect::SavePrefs, Effect::FindArt(g.id())]);
        assert_eq!((g.title.as_str(), g.installed, g.exec.as_ref().unwrap().dir.as_str()), ("Tunic", true, "/games/Tunic"));
        assert_eq!(c.nav(X), [Effect::SavePrefs, Effect::Play(g.id())]);

        c.set_art(&g.id(), (Some("cover".into()), None));
        c.check_added(&[Game { installed: false, ..g.clone() }]);
        assert_eq!((c.focused().unwrap().installed, c.focused().unwrap().cover.as_deref()), (false, Some("cover")));
        assert_eq!(c.nav(X), []); // opens the menu, where nothing can start it
        assert!(!c.actions(&g.id()).iter().any(|a| matches!(a.0, GameAct::Play | GameAct::Install | GameAct::StorePage)));
        press(&mut c, &[Down, Down, Select]);
        c.typed(Out::Text("!".into()));
        assert_eq!(c.typed(Out::Done), [Effect::SavePrefs, Effect::FindArt(g.id())]);
        assert_eq!(c.focused().unwrap().title, "Tunic!");
        let fx = press(&mut c, &[Select, Down, Down, Down, Select, Right, Select]);
        assert_eq!(fx, [Effect::SavePrefs, Effect::ForgetArt(g.id())]);
        assert!(c.find(&g.id()).is_none() && c.filter == Filter::All, "the filter goes with the last game");
    }

    #[test]
    fn chooses_a_store_app() {
        let mut c = core();
        c.set_tab(Tab::Apps);
        assert_eq!(c.pick(Pick::StoreApp), [Effect::List(Pick::StoreApp, None)]);
        c.listed(Pick::StoreApp, None, vec![Item { name: "Netflix".into(), path: "Net.Flix_1!App".into(), folder: false }]);
        let id = "Net.Flix_1!App".to_string();
        assert_eq!(c.nav(Select), [Effect::SavePrefs, Effect::FetchIcon(id.clone())]);
        assert_eq!(c.nav(Select), [Effect::OpenApp(id)]);
    }

    #[test]
    fn app_names() {
        for (u, n) in [("https://www.youtube.com/tv", "Youtube"), ("https://play.bbc.co.uk", "Bbc"), ("http://10.0.0.2:8096/", "10.0.0.2"), ("http://localhost/", "Localhost")] {
            assert_eq!(name_for(u), n);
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
