//! The launcher window: draws `Core` and carries out its effects.

use crate::{
    apps,
    art,
    browser::{FromBrowser, Opts},
    core::*,
    data::{self, AppEntry, AppKind, Game, Store, Tokens},
    input::{Nav, Pad, key_to_nav},
    launch, osk::{Key, Osk, Out},
    store::{self, steam},
};
use futures::{StreamExt, channel::{mpsc, oneshot}};
use gpui::{prelude::*, *};
use std::{collections::HashMap, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};

const BG: u32 = 0x0b0e14;
const PANEL: u32 = 0x171c26;
const RAISED: u32 = 0x232a37;
const TEXT: u32 = 0xf2f5f9;
const DIM: u32 = 0xa3adbd;
const ACCENT: u32 = 0x5ab0ff;
const WARN: u32 = 0xff8a7a;

pub enum Msg {
    Nav(Nav),
    PadName(Option<String>),
    Synced(store::Sync),
    Steam(Result<steam::Poll, String>, Option<String>),
    SignedIn(Store, Result<data::Token, String>),
    Browser(FromBrowser),
    BrowserClosed(Option<String>),
    /// Start has been held for a second.
    StartHeld,
    Icon(String),
    Listed(Pick, Option<std::path::PathBuf>, Vec<apps::Item>),
    /// The cover and background found for an added game, and the title they are for.
    Art(String, String, (Option<String>, Option<String>)),
    ApkAdded(Result<AppEntry, String>),
    AndroidOpened(Result<(), String>),
    AppRemoved(Result<(), String>),
    /// Steam started downloading a game (with the Steam client's id), or could not.
    Installing(String, Result<u64, String>),
    /// Where a Steam download stands now.
    Download(String, u64, Result<data::Download, String>, bool),
    /// A game, app or store client did not start, and why.
    NotStarted(String),
    /// A renewed sign-in from work done outside a sync.
    Renewed(Store, data::Token),
}

enum Art {
    Loading,
    Ready(Arc<RenderImage>),
    Missing,
}

struct Slot {
    art: Art,
    used: u64,
}

pub struct Ui {
    core: Core,
    tokens: Tokens,
    demo: bool,
    focus: FocusHandle,
    font: SharedString,
    tx: mpsc::UnboundedSender<Msg>,
    pad: Option<String>,
    /// For each Steam download Couch started: the Steam client doing it, and how many checks failed in a row.
    pcs: HashMap<String, (u64, u32)>,
    /// Whether the last press came from a controller, which decides the button hints.
    pad_hints: bool,
    browser_open: bool,
    steam_cancel: Option<Arc<AtomicBool>>,
    syncing: usize,
    /// A slow job, shown at the top.
    working: Option<String>,
    /// An Android app was opened and may still be in front.
    android_open: bool,
    autostart: bool,
    toast: Option<(String, bool, Instant)>,
    /// Input is ignored until then, while a game is starting.
    busy_until: Option<Instant>,
    art: HashMap<String, Slot>,
    loading: usize,
    frame: u64,
    anim: HashMap<&'static str, f32>,
    last_frame: Instant,
    hero: Option<(String, Instant)>,
    hero_shown: Option<Arc<RenderImage>>,
    hero_old: Option<Arc<RenderImage>>,
}

/// The first good interface font this computer has.
fn pick_font(cx: &App) -> SharedString {
    let have = cx.text_system().all_font_names();
    let want = ["Segoe UI", "Inter", "Noto Sans", "Cantarell", "Ubuntu", "Roboto", "Open Sans", "DejaVu Sans", "Liberation Sans"];
    let found = want.into_iter().find(|w| have.iter().any(|h| h == w)).map(String::from);
    found.or(have.into_iter().next()).unwrap_or_default().into()
}

/// Runs blocking work on its own thread, so it cannot hold up gpui's workers.
fn blocking<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> oneshot::Receiver<R> {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || tx.send(f()));
    rx
}

pub fn run(demo: bool, windowed: bool) {
    gpui_platform::application().run(move |cx: &mut App| {
        let size = size(px(1280.), px(720.));
        let bounds = cx.primary_display().map_or(Bounds::centered(None, size, cx), |d| d.bounds());
        let options = WindowOptions {
            window_bounds: Some(if windowed {
                WindowBounds::Windowed(Bounds::centered(None, size, cx))
            } else {
                WindowBounds::Fullscreen(bounds)
            }),
            titlebar: Some(TitlebarOptions { title: Some("Couch".into()), ..Default::default() }),
            app_id: Some("couch".into()),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let open = cx.open_window(options, move |window, cx| cx.new(|cx| Ui::new(demo, window, cx)));
        cx.spawn(async move |cx| {
            if let Err(e) = open.await {
                eprintln!("Couch could not open a window: {e:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}

impl Ui {
    fn new(demo: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = mpsc::unbounded();
        let (games, prefs, tokens) = if demo {
            (demo_games(), Default::default(), Default::default())
        } else {
            (data::load("library.json"), data::load("prefs.json"), data::load_tokens())
        };
        let mut signed_in: Vec<Store> = tokens.keys().copied().collect();
        signed_in.sort_by_key(|s| *s as u8);

        let pad_tx = tx.clone();
        std::thread::spawn(move || {
            let mut pad = Pad::new();
            let mut name = None;
            loop {
                let f = pad.poll(true);
                if f.start_held {
                    let _ = pad_tx.unbounded_send(Msg::StartHeld);
                }
                for n in f.nav {
                    if pad_tx.unbounded_send(Msg::Nav(n)).is_err() {
                        return;
                    }
                }
                let now = pad.connected();
                if now != name {
                    name = now.clone();
                    let _ = pad_tx.unbounded_send(Msg::PadName(now));
                }
                std::thread::sleep(Duration::from_millis(8));
            }
        });

        cx.spawn_in(window, async move |this, cx| {
            while let Some(m) = rx.next().await {
                if this.update_in(cx, |ui, w, cx| ui.message(m, w, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Keeps the clock right.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(10)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();

        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut ui = Ui {
            core: Core::new(games, prefs, signed_in), tokens, demo, focus, font: pick_font(cx), tx, pad: None, pcs: HashMap::new(), pad_hints: false,
            browser_open: false, steam_cancel: None, syncing: 0, working: None, android_open: false, autostart: launch::autostart(), toast: None,
            busy_until: None, art: HashMap::new(), loading: 0, frame: 0, anim: HashMap::new(),
            last_frame: Instant::now(), hero: None, hero_shown: None, hero_old: None,
        };
        ui.sync(&Store::ALL);
        for a in ui.core.prefs.apps.clone() {
            if !matches!(a.kind, AppKind::Android { .. }) && !apps::icon_file(&a.id).is_file() {
                ui.effect(Effect::FetchIcon(a.id), window, cx);
            }
        }
        ui
    }

    // ---- Work ----

    fn sync(&mut self, stores: &[Store]) {
        if self.demo {
            return;
        }
        for &s in stores {
            self.syncing += 1;
            let cached = self.core.games.iter().filter(|g| g.store == s).cloned().collect();
            let (tx, tokens) = (self.tx.clone(), self.tokens.clone());
            std::thread::spawn(move || tx.unbounded_send(Msg::Synced(store::sync(s, &tokens, cached))));
        }
    }

    fn toast(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        let secs = if error { 7 } else { 4 };
        self.toast = Some((text.into(), error, Instant::now() + Duration::from_secs(secs)));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(secs * 1000 + 50)).await;
            let _ = this.update(cx, |ui, cx| {
                ui.toast.take_if(|t| t.2 <= Instant::now());
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// A Steam sign-in that is good for a while yet, renewing it if needed. Called off the UI thread.
    fn steam_token(tx: &mpsc::UnboundedSender<Msg>, t: &data::Token) -> Result<data::Token, String> {
        match store::fresh(Store::Steam, t) {
            Ok(n) => {
                if n.access != t.access {
                    let _ = tx.unbounded_send(Msg::Renewed(Store::Steam, n.clone()));
                }
                Ok(n)
            }
            Err(store::Failure::SignedOut) => Err("Steam no longer accepts the sign-in. Sign in again in Settings.".into()),
            Err(store::Failure::Other(e)) => Err(e.to_string()),
        }
    }

    /// Checks on a Steam download after a while.
    fn poll_download(&mut self, id: String, after: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |ui, _| {
                let (Some(&(pc, _)), Some(t), Some(g)) = (ui.pcs.get(&id), ui.tokens.get(&Store::Steam).cloned(), ui.core.find(&id)) else { return };
                let (tx, key) = (ui.tx.clone(), g.key.clone());
                std::thread::spawn(move || {
                    let r = Self::steam_token(&tx, &t).and_then(|t| steam::download(&t, pc, &key).map_err(|e| e.to_string()));
                    tx.unbounded_send(Msg::Download(id, pc, r, true))
                });
            });
        })
        .detach();
    }

    fn finish_download(&mut self, id: &str) {
        self.pcs.remove(id);
        self.core.downloads.remove(id);
    }

    fn set_token(&mut self, s: Store, t: Option<data::Token>) {
        match t {
            Some(t) => drop(self.tokens.insert(s, t)),
            None => drop(self.tokens.remove(&s)),
        }
        self.core.signed_in = Store::ACCOUNTS.into_iter().filter(|s| self.tokens.contains_key(s)).collect();
        data::save_tokens(&self.tokens);
    }

    fn message(&mut self, m: Msg, window: &mut Window, cx: &mut Context<Self>) {
        match m {
            Msg::Nav(n) => {
                // The controller reports to every program, so ignore it while a game or the browser is in front.
                if window.is_window_active() && !self.browser_open {
                    self.android_open = false;
                    self.pad_hints = true;
                    self.press(n, window, cx);
                }
            }
            Msg::PadName(p) => {
                if let Some(n) = &p {
                    self.pad_hints = true;
                    self.toast(format!("{n} connected"), false, cx);
                } else if self.pad.is_some() {
                    self.pad_hints = false;
                    self.toast("Controller disconnected", false, cx);
                }
                self.pad = p;
            }
            Msg::Synced(s) => {
                self.syncing = self.syncing.saturating_sub(1);
                if let Some(t) = s.token {
                    // Ignore a renewed token if the user signed out in the meantime.
                    if t.is_none() || self.tokens.contains_key(&s.store) {
                        self.set_token(s.store, t);
                    }
                }
                if s.store == Store::Other {
                    self.core.check_added(&s.games);
                } else {
                    self.core.replace_store(s.store, s.games);
                }
                data::save("library.json", &self.core.games);
                if let Some(e) = s.error {
                    self.toast(e, true, cx);
                }
            }
            Msg::Steam(result, url) => {
                let showing = matches!(self.core.modal, Some(Modal::SteamQr { .. }));
                match result {
                    Ok(steam::Poll::Done(t)) if self.steam_cancel.is_some() => {
                        self.signed_in(Store::Steam, t, cx);
                        self.steam_cancel = None;
                        if showing {
                            self.core.modal = None;
                        }
                    }
                    Err(e) if showing => {
                        self.core.modal = None;
                        self.steam_cancel = None;
                        self.toast(e, true, cx);
                    }
                    _ => {
                        if let (Some(Modal::SteamQr { url: u }), Some(new)) = (&mut self.core.modal, url) {
                            *u = Some(new);
                        }
                    }
                }
            }
            Msg::SignedIn(s, Ok(t)) => self.signed_in(s, t, cx),
            Msg::SignedIn(_, Err(e)) => self.toast(e, true, cx),
            Msg::Browser(FromBrowser::Bookmark(b)) => {
                self.core.toggle_bookmark(b);
                self.effect(Effect::SavePrefs, window, cx);
            }
            Msg::Browser(FromBrowser::Code { store, code }) => {
                let Some(s) = Store::parse(&store) else { return };
                let tx = self.tx.clone();
                self.toast(format!("Finishing {} sign-in…", s.name()), false, cx);
                std::thread::spawn(move || {
                    let r = store::finish_login(s, &code).map_err(|e| e.to_string());
                    tx.unbounded_send(Msg::SignedIn(s, r))
                });
            }
            // `run_child` turns this into the error in `BrowserClosed`.
            Msg::Browser(FromBrowser::Error(_)) => {}
            Msg::StartHeld => {
                if self.android_open && !window.is_window_active() {
                    self.android_open = false;
                    std::thread::spawn(apps::stop);
                    window.activate_window();
                }
            }
            Msg::Icon(id) => {
                // Dropped, so that the next frame loads the new one.
                self.art.remove(&format!("a:{id}"));
            }
            Msg::Listed(pick, dir, items) => self.core.listed(pick, dir, items),
            Msg::Art(id, title, art) => {
                // Renamed again since: another search is on its way.
                if self.core.find(&id).is_some_and(|g| g.title == title) {
                    self.forget_art(&id);
                    self.core.set_art(&id, art);
                    data::save("prefs.json", &self.core.prefs);
                }
            }
            Msg::ApkAdded(r) => {
                self.working = None;
                match r {
                    Ok(a) => {
                        self.art.remove(&format!("a:{}", a.id));
                        self.toast(if cfg!(windows) { format!("BlueStacks is installing {}", a.name) } else { format!("{} is installed", a.name) }, false, cx);
                        self.core.add_app(a);
                        self.effect(Effect::SavePrefs, window, cx);
                    }
                    Err(e) => self.core.modal = Some(Modal::Info { title: "The app was not added".into(), text: e }),
                }
            }
            Msg::AndroidOpened(r) => {
                self.working = None;
                match r {
                    Ok(()) => self.android_open = true,
                    Err(e) => self.toast(e, true, cx),
                }
            }
            Msg::NotStarted(e) => {
                self.busy_until = None;
                self.toast(e, true, cx);
            }
            Msg::Renewed(s, t) => {
                if self.tokens.contains_key(&s) {
                    self.set_token(s, Some(t));
                }
            }
            Msg::Installing(id, r) => {
                let Some(g) = self.core.find(&id).cloned() else { return };
                match r {
                    Ok(pc) => {
                        self.pcs.insert(id.clone(), (pc, 0));
                        self.core.downloads.entry(id.clone()).or_insert(data::Download { queued: true, ..Default::default() });
                        self.toast(format!("Steam is downloading {}", g.title), false, cx);
                        self.poll_download(id, Duration::from_secs(2), cx);
                    }
                    Err(e) => {
                        log::warn!("Steam would not download {} in the background: {e}", g.key);
                        self.start(format!("Opening Steam to install {}…", g.title), false, move || launch::install(&g), cx);
                    }
                }
            }
            Msg::Download(id, pc, r, chain) => {
                if self.pcs.get(&id).is_none_or(|p| p.0 != pc) {
                    return;
                }
                let title = self.core.find(&id).map(|g| g.title.clone()).unwrap_or_default();
                let next = match r {
                    Ok(d) if d.installed => {
                        self.finish_download(&id);
                        if let Some(g) = self.core.games.iter_mut().find(|g| g.id() == id) {
                            g.installed = true;
                        }
                        self.core.rebuild();
                        data::save("library.json", &self.core.games);
                        self.toast(format!("{title} is installed"), false, cx);
                        None
                    }
                    Ok(d) if !d.queued => {
                        // Taken out of Steam's download list, by Steam or by someone at Steam's window.
                        self.finish_download(&id);
                        self.toast(format!("Steam is no longer downloading {title}"), false, cx);
                        None
                    }
                    Ok(d) => {
                        self.core.downloads.insert(id.clone(), d);
                        self.pcs.insert(id.clone(), (pc, 0));
                        Some(if d.paused { 10 } else { 3 })
                    }
                    Err(e) => {
                        let fails = self.pcs.get(&id).map_or(0, |p| p.1) + 1;
                        self.pcs.insert(id.clone(), (pc, fails));
                        if fails >= 5 {
                            self.finish_download(&id);
                            self.toast(format!("Lost track of the download of {title}: {e}. Steam keeps downloading it."), true, cx);
                            None
                        } else {
                            if !chain {
                                self.toast(e, true, cx);
                            }
                            Some(15)
                        }
                    }
                };
                if let Some(secs) = next.filter(|_| chain) {
                    self.poll_download(id, Duration::from_secs(secs), cx);
                }
            }
            Msg::AppRemoved(r) => {
                self.working = None;
                if let Err(e) = r {
                    self.toast(format!("Removed from Couch, but Android kept it: {e}"), true, cx);
                }
            }
            Msg::BrowserClosed(error) => {
                self.browser_open = false;
                window.activate_window();
                if let Some(e) = error {
                    self.toast(e, true, cx);
                }
            }
        }
        cx.notify();
    }

    fn signed_in(&mut self, s: Store, t: data::Token, cx: &mut Context<Self>) {
        self.toast(format!("Signed in to {} as {}", s.name(), t.name), false, cx);
        self.set_token(s, Some(t));
        self.sync(&[s]);
    }

    fn press(&mut self, n: Nav, window: &mut Window, cx: &mut Context<Self>) {
        if self.browser_open || self.busy_until.is_some_and(|t| t > Instant::now()) {
            return;
        }
        for e in self.core.nav(n) {
            self.effect(e, window, cx);
        }
        cx.notify();
    }

    fn typed(&mut self, out: Out, window: &mut Window, cx: &mut Context<Self>) {
        for e in self.core.typed(out) {
            self.effect(e, window, cx);
        }
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        self.pad_hints = false;
        if self.core.typing() && !k.modifiers.control && !k.modifiers.alt {
            if k.key == "backspace" {
                return self.typed(Out::Backspace, window, cx);
            }
            if let Some(c) = k.key_char.as_ref().filter(|c| !c.chars().any(char::is_control)) {
                return self.typed(Out::Text(c.clone()), window, cx);
            }
        }
        let nav = key_to_nav(&k.key).or(match k.key.as_str() {
            "backspace" => Some(Nav::Back),
            "/" => Some(Nav::Y),
            _ => None,
        });
        // Holding OK or Back must not trigger twice.
        let direction = matches!(nav, Some(Nav::Up | Nav::Down | Nav::Left | Nav::Right));
        if let Some(n) = nav.filter(|_| direction || !ev.is_held) {
            self.press(n, window, cx);
        }
    }

    fn effect(&mut self, e: Effect, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            Effect::Play(id) | Effect::Install(id) if self.demo => {
                let t = self.core.find(&id).map(|g| g.title.clone()).unwrap_or_default();
                self.toast(format!("Demo: would start {t}"), false, cx);
            }
            Effect::Play(id) => {
                let Some(g) = self.core.find(&id).cloned() else { return };
                self.start(format!("Starting {}…", g.title), true, move || launch::game(&g), cx);
            }
            Effect::Install(id) if self.core.find(&id).is_some_and(|g| g.store == Store::Steam) && self.tokens.contains_key(&Store::Steam) => {
                let Some(g) = self.core.find(&id).cloned() else { return };
                self.toast(format!("Asking Steam to download {}…", g.title), false, cx);
                let (tx, t) = (self.tx.clone(), self.tokens[&Store::Steam].clone());
                std::thread::spawn(move || {
                    let r = Self::steam_token(&tx, &t).and_then(|t| steam::install(&t, &g.key).map_err(|e| e.to_string()));
                    tx.unbounded_send(Msg::Installing(id, r))
                });
            }
            Effect::Pause(id, pause) => {
                let (Some(g), Some(t)) = (self.core.find(&id).cloned(), self.tokens.get(&Store::Steam).cloned()) else { return };
                let Some(pc) = self.pcs.get(&id).map(|p| p.0) else { return };
                if let Some(d) = self.core.downloads.get_mut(&id) {
                    d.paused = pause;
                }
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let r = Self::steam_token(&tx, &t)
                        .and_then(|t| steam::set_paused(&t, pc, &g.key, pause).and_then(|()| steam::download(&t, pc, &g.key)).map_err(|e| e.to_string()));
                    tx.unbounded_send(Msg::Download(id, pc, r, false))
                });
            }
            Effect::Install(id) => {
                let Some(g) = self.core.find(&id).cloned() else { return };
                self.start(format!("Opening {} to install {}…", g.store.name(), g.title), false, move || launch::install(&g), cx);
            }
            Effect::Browse(url) => self.browser(Opts { url: Some(url), ..Opts::default() }),
            Effect::OpenApp(id) => self.open_app(&id, cx),
            Effect::FetchIcon(id) => {
                let Some(kind) = self.core.find_app(&id).map(|a| a.kind.clone()) else { return };
                if !self.demo {
                    let tx = self.tx.clone();
                    std::thread::spawn(move || {
                        let found = match &kind {
                            AppKind::Web { url, .. } => apps::fetch_web_icon(&id, url),
                            AppKind::Windows { aumid } => store::microsoft::icon(aumid)
                                .and_then(|b| image::load_from_memory(&b).ok()).and_then(|i| apps::save_icon(&id, i)).is_some(),
                            AppKind::Android { .. } => false,
                        };
                        found && tx.unbounded_send(Msg::Icon(id)).is_ok()
                    });
                }
            }
            Effect::PickApk => {
                if let Some(text) = apps::android_missing() {
                    self.core.modal = Some(Modal::Info { title: "Android apps".into(), text: text.into() });
                } else if self.working.is_some() {
                    self.toast("Wait for the current app to finish", true, cx);
                } else {
                    self.core.modal = Some(Modal::Files { pick: Pick::Apk, dir: None, items: None, sel: 0 });
                    self.effect(Effect::List(Pick::Apk, None), window, cx);
                }
            }
            Effect::List(pick, dir) => {
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let items = apps::list(pick, dir.as_deref());
                    tx.unbounded_send(Msg::Listed(pick, dir, items))
                });
            }
            Effect::FindArt(id) => {
                let Some(title) = self.core.find(&id).map(|g| g.title.clone()).filter(|_| !self.demo) else { return };
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let art = steam::art_for(&title).unwrap_or_default();
                    tx.unbounded_send(Msg::Art(id, title, art))
                });
            }
            Effect::ForgetArt(id) => self.forget_art(&id),
            Effect::AddApk(path) => {
                let tx = self.tx.clone();
                self.working = Some("Installing the app…".into());
                std::thread::spawn(move || {
                    let add = || {
                        let a = apps::read_apk(&path)?;
                        apps::install(&path, &a.id)?;
                        anyhow::Ok(a)
                    };
                    tx.unbounded_send(Msg::ApkAdded(add().map_err(|e| e.to_string())))
                });
            }
            Effect::RemoveApp(a) => {
                let _ = std::fs::remove_file(apps::icon_file(&a.id));
                self.art.remove(&format!("a:{}", a.id));
                if let AppKind::Android { package } = a.kind {
                    if cfg!(windows) {
                        self.toast("Removed from Couch. To uninstall it, use BlueStacks.", false, cx);
                    }
                    let tx = self.tx.clone();
                    self.working = Some(format!("Removing {}…", a.name));
                    std::thread::spawn(move || tx.unbounded_send(Msg::AppRemoved(apps::remove(&package).map_err(|e| e.to_string()))));
                }
            }
            Effect::AboutVideo => {
                let text = match crate::browser::protected_video() {
                    Some(b) => format!("Netflix and other sites with protected video play in Couch’s browser, using {b} on this computer. Some sites limit the picture quality on computers."),
                    None => "Netflix and similar sites need Widevine, which only some browsers may include. Install Google Chrome, and Couch will use it for its own browser automatically.".into(),
                };
                self.core.modal = Some(Modal::Info { title: "Protected video".into(), text });
            }
            Effect::Say(t) => self.toast(t, true, cx),
            Effect::SignIn(Store::Steam) => self.steam_sign_in(),
            Effect::SignIn(s) => self.browser(Opts { sign_in: Some(s), ..Opts::default() }),
            Effect::CancelSteam => {
                if let Some(c) = self.steam_cancel.take() {
                    c.store(true, Ordering::Relaxed);
                }
            }
            Effect::SignOut(s) => {
                self.set_token(s, None);
                if s == Store::Steam {
                    // Steam keeps downloading; Couch just stops following.
                    self.pcs.clear();
                    self.core.downloads.clear();
                }
                self.toast(format!("Signed out of {}", s.name()), false, cx);
                self.sync(&[s]);
            }
            Effect::Refresh => {
                if self.syncing == 0 {
                    self.sync(&Store::ALL);
                }
            }
            Effect::SavePrefs => {
                if !self.demo {
                    data::save("prefs.json", &self.core.prefs);
                }
            }
            Effect::ToggleAutostart => match launch::set_autostart(!self.autostart) {
                Ok(()) => self.autostart = !self.autostart,
                Err(e) => self.toast(format!("Could not change this: {e}"), true, cx),
            },
            Effect::Power(p) => {
                if let Err(e) = launch::power(p) {
                    self.toast(e.to_string(), true, cx);
                }
            }
            Effect::Quit => window.remove_window(),
        }
    }

    fn steam_sign_in(&mut self) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.steam_cancel = Some(cancel.clone());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let send = |r: anyhow::Result<steam::Poll>, u| tx.unbounded_send(Msg::Steam(r.map_err(|e| e.to_string()), u));
            let mut q = match steam::begin_qr() {
                Ok(q) => q,
                Err(e) => return drop(send(Err(e), None)),
            };
            let _ = send(Ok(steam::Poll::Waiting), Some(q.url.clone()));
            let mut failures = 0;
            loop {
                std::thread::sleep(q.interval);
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                match steam::poll_qr(&mut q) {
                    Ok(steam::Poll::Waiting) => failures = 0,
                    Ok(steam::Poll::NewCode) => drop(send(Ok(steam::Poll::NewCode), Some(q.url.clone()))),
                    Ok(steam::Poll::Expired) => match steam::begin_qr() {
                        Ok(n) => {
                            q = n;
                            let _ = send(Ok(steam::Poll::NewCode), Some(q.url.clone()));
                        }
                        Err(e) => return drop(send(Err(e), None)),
                    },
                    Ok(done) => return drop(send(Ok(done), None)),
                    // One dropped request should not end the sign-in.
                    Err(_) if failures < 3 => failures += 1,
                    Err(e) => return drop(send(Err(e), None)),
                }
            }
        });
    }

    /// Starts something on its own thread. Windows handles window messages while it opens a program,
    /// which must not happen in the middle of Couch's own work, and it can wait for a permission prompt.
    fn start(&mut self, text: String, busy: bool, run: impl FnOnce() -> anyhow::Result<()> + Send + 'static, cx: &mut Context<Self>) {
        if busy {
            self.busy_until = Some(Instant::now() + Duration::from_secs(3));
        }
        self.toast(text, false, cx);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Err(e) = run() {
                let _ = tx.unbounded_send(Msg::NotStarted(e.to_string()));
            }
        });
    }

    fn open_app(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(a) = self.core.find_app(id).cloned() else { return };
        match a.kind {
            AppKind::Web { url, controls, tv } => self.browser(Opts { url: Some(url), app: Some(a.name), controls, tv, sign_in: None }),
            AppKind::Windows { aumid } => self.start(format!("Starting {}…", a.name), true, move || launch::app(&aumid), cx),
            AppKind::Android { package } => {
                if self.working.is_some() {
                    return;
                }
                if let Some(t) = apps::android_missing() {
                    self.core.modal = Some(Modal::Info { title: "Android apps".into(), text: t.into() });
                    return;
                }
                self.working = Some(format!("Starting {}…", a.name));
                self.toast(if self.pad.is_some() { "Hold Start on the controller to come back to Couch" } else { "Starting Android" }, false, cx);
                let tx = self.tx.clone();
                std::thread::spawn(move || tx.unbounded_send(Msg::AndroidOpened(apps::launch(&package).map_err(|e| e.to_string()))));
            }
        }
    }

    /// Runs the browser as a second process and listens to what it prints.
    fn browser(&mut self, o: Opts) {
        let args = o.to_args();
        self.browser_open = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let error = crate::browser::run_child(&args, |m| drop(tx.unbounded_send(Msg::Browser(m)))).err();
            tx.unbounded_send(Msg::BrowserClosed(error.map(|e| e.to_string())))
        });
    }

    // ---- Artwork ----

    fn art(&mut self, g: &Game, hero: bool, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let key = format!("{}{}", if hero { "h:" } else { "c:" }, g.id());
        if let Some(s) = self.art.get_mut(&key) {
            s.used = self.frame;
            return match &s.art {
                Art::Ready(i) => Some(i.clone()),
                _ => None,
            };
        }
        let url = if hero { g.hero.clone().or(g.cover.clone()) } else { g.cover.clone() }?;
        let id = g.id();
        self.load_art(key, move || art::load(&id, &url, hero), cx);
        None
    }

    fn forget_art(&mut self, id: &str) {
        art::forget(id);
        self.art.remove(&format!("c:{id}"));
        self.art.remove(&format!("h:{id}"));
    }

    fn icon(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let key = format!("a:{id}");
        if let Some(s) = self.art.get_mut(&key) {
            s.used = self.frame;
            return if let Art::Ready(i) = &s.art { Some(i.clone()) } else { None };
        }
        let id = id.to_string();
        self.load_art(key, move || art::icon(&id), cx);
        None
    }

    /// Loads an image in the background, for a later frame.
    fn load_art(&mut self, key: String, load: impl FnOnce() -> Option<Arc<RenderImage>> + Send + 'static, cx: &mut Context<Self>) {
        // Drawing again when one finishes picks up the rest.
        if self.loading >= 6 {
            return;
        }
        self.loading += 1;
        self.art.insert(key.clone(), Slot { art: Art::Loading, used: self.frame });
        let rx = blocking(load);
        cx.spawn(async move |this, cx| {
            let img = rx.await.ok().flatten();
            let _ = this.update(cx, |ui, cx| {
                ui.loading -= 1;
                let used = ui.frame;
                ui.art.insert(key, Slot { art: img.map_or(Art::Missing, Art::Ready), used });
                cx.notify();
            });
        })
        .detach();
    }

    /// Frees images that have not been on screen for longest, in memory and on the GPU.
    fn trim_art(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (prefix, max) in [("c:", 120), ("h:", 4), ("a:", 80)] {
            let mut v: Vec<(u64, String)> = self
                .art
                .iter()
                .filter(|(k, s)| k.starts_with(prefix) && matches!(s.art, Art::Ready(_)))
                .map(|(k, s)| (s.used, k.clone()))
                .collect();
            if v.len() <= max {
                continue;
            }
            v.sort();
            for (_, k) in v.drain(..v.len() - max) {
                if let Some(Slot { art: Art::Ready(i), .. }) = self.art.get(&k) {
                    let shown = |h: &Option<Arc<RenderImage>>| h.as_ref().is_some_and(|h| h.id == i.id);
                    if shown(&self.hero_shown) || shown(&self.hero_old) {
                        continue;
                    }
                    cx.drop_image(i.clone(), Some(window));
                    self.art.remove(&k);
                }
            }
        }
    }

    /// Moves a named value smoothly towards `to`.
    fn ease(&mut self, key: &'static str, to: f32, dt: f32, window: &Window, cx: &App) -> f32 {
        let v = self.anim.entry(key).or_insert(to);
        if cx.reduce_motion() || (*v - to).abs() < 0.002 * to.abs().max(1.) {
            *v = to;
        } else {
            *v += (to - *v) * (1. - (-dt * 14.).exp());
            window.request_animation_frame();
        }
        *v
    }
}

// ---- Drawing ----

fn title_colour(title: &str) -> Hsla {
    let h = title.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    hsla((h % 360) as f32 / 360., 0.42, 0.34, 1.)
}

/// Sizes are written for a 1080-line screen and scaled to fit, so 4K and 720p look the same.
#[derive(Clone, Copy)]
struct S(f32);
impl S {
    fn p(self, v: f32) -> Pixels {
        px(v * self.0)
    }
}

fn played_text(g: &Game) -> String {
    match g.minutes {
        0 => String::new(),
        m if m < 60 => format!("{m} min played"),
        m => format!("{} h played", m / 60),
    }
}

impl Ui {
    fn click(
        cx: &mut Context<Self>,
        set: impl Fn(&mut Core) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |ui, _, window, cx| {
            ui.pad_hints = false;
            set(&mut ui.core);
            ui.press(Nav::Select, window, cx);
        })
    }

    fn tile(&mut self, s: S, i: usize, (w, h): (f32, f32), focused: bool, cx: &mut Context<Self>) -> Div {
        let g = self.core.games[i].clone();
        let img = self.art(&g, false, cx);
        let c = title_colour(&g.title);
        let plain = img.is_none();
        div()
            .relative()
            .w(s.p(w))
            .h(s.p(h))
            .rounded(s.p(14.))
            .bg(linear_gradient(160., linear_color_stop(c, 0.), linear_color_stop(c.blend(black().opacity(0.6)), 1.)))
            .when(focused, |d| {
                d.shadow(vec![
                    BoxShadow { color: rgb(TEXT).into(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: s.p(5.), inset: false },
                    BoxShadow { color: Hsla::from(rgb(ACCENT)).opacity(0.45), offset: point(px(0.), px(0.)), blur_radius: s.p(18.), spread_radius: s.p(6.), inset: false },
                ])
            })
            .when_some(img, |d, i| {
                d.child(img_el(i).size_full().object_fit(ObjectFit::Cover).rounded(s.p(14.)))
            })
            .when(plain, |d| {
                d.child(
                    div().absolute().inset_0().p(s.p(18.)).flex().flex_col().justify_end().gap(s.p(6.))
                        .child(div().text_size(s.p(27.)).line_height(s.p(33.)).font_weight(FontWeight::BOLD).child(g.title.clone()))
                        .child(div().text_size(s.p(20.)).text_color(white().opacity(0.8)).child(g.store.name())),
                )
            })
            .when(!g.installed, |d| {
                d.child(div().absolute().inset_0().rounded(s.p(14.)).bg(rgb(BG)).opacity(if focused { 0.05 } else { 0.4 }))
            })
            .when_some(self.core.downloads.get(&g.id()).filter(|_| !g.installed).copied(), |d, dl| {
                let part = if dl.total > 0 { (dl.done as f32 / dl.total as f32).clamp(0., 1.) } else { 0. };
                d.child(
                    div().absolute().left(s.p(14.)).right(s.p(14.)).bottom(s.p(14.)).h(s.p(8.)).rounded(s.p(4.)).bg(black().opacity(0.6))
                        .child(div().h_full().w(relative(part)).rounded(s.p(4.)).bg(rgb(if dl.paused { DIM } else { ACCENT }))),
                )
            })
    }

    fn home(&mut self, s: S, vw: f32, dt: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        const ROW: f32 = 420.;
        const TOP: f32 = 540.;
        if self.core.rows.is_empty() {
            let text = if self.syncing > 0 { "Looking for your games…" } else { "No games yet" };
            return div().size_full().flex().flex_col().items_center().justify_center().gap(s.p(24.))
                .child(div().text_size(s.p(54.)).font_weight(FontWeight::BOLD).child(text))
                .child(div().text_size(s.p(28.)).text_color(rgb(DIM)).child("Sign in to Steam, Epic Games or GOG to see your library."))
                .child(
                    button(s, "Go to settings", !self.core.on_tabs)
                        .id("go").on_click(Self::click(cx, |c| c.on_tabs = false)),
                );
        }
        let mut out = div().size_full().relative();
        if let Some(g) = self.core.focused().cloned() {
            let sub: Vec<String> = [
                g.store.name().to_string(),
                match self.core.downloads.get(&g.id()) {
                    _ if g.installed => "Installed".into(),
                    Some(d) => d.text(),
                    None => "Not installed".into(),
                },
                played_text(&g),
            ].into_iter().filter(|t| !t.is_empty()).collect();
            out = out.child(
                div().absolute().left(s.p(90.)).top(s.p(250.)).w(s.p(1100.)).flex().flex_col().gap(s.p(14.))
                    .child(div().text_size(s.p(68.)).line_height(s.p(76.)).font_weight(FontWeight::BOLD).line_clamp(2).child(g.title.clone()))
                    .child(div().text_size(s.p(27.)).text_color(rgb(TEXT)).child(sub.join("  ·  "))),
            );
        }
        let scroll = self.ease("rows", self.core.row as f32, dt, window, cx);
        let mut rows = div().absolute().left_0().right_0().top(s.p(TOP)).bottom_0().overflow_hidden();
        for r in 0..self.core.rows.len() {
            let y = (r as f32 - scroll) * ROW;
            if !(-ROW..ROW * 1.5).contains(&y) {
                continue;
            }
            let (name, list) = self.core.rows[r].clone();
            let current = r == self.core.row;
            let col = self.core.cols[r];
            let (w, h, gap) = (200., 300., 26.);
            let fit = ((vw - 180.) / (w + gap)).floor().max(1.);
            // Scrolls only once the cursor passes the middle, and never past the end.
            let target = (col as f32 - (fit / 2.).floor()).clamp(0., (list.len() as f32 - fit).max(0.));
            let x = if current { self.ease(name, target, dt, window, cx) } else { *self.anim.get(name).unwrap_or(&target) };
            let mut strip = div().absolute().left_0().right_0().top(s.p(y)).h(s.p(ROW))
                .opacity(if y < -1. { (1. + y / ROW).max(0.) } else { 1. })
                .child(
                    div().absolute().left(s.p(90.)).top(s.p(4.)).text_size(s.p(28.)).font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if current { TEXT } else { DIM })).child(name),
                );
            for (k, &i) in list.iter().enumerate() {
                let left = 90. + (k as f32 - x) * (w + gap);
                if left < -w || left > vw {
                    continue;
                }
                let focused = current && k == col && !self.core.on_tabs;
                let grow = if focused { 10. } else { 0. };
                let tile = self.tile(s, i, (w + grow * 2., h + grow * 3.), focused, cx);
                strip = strip.child(
                    div().absolute().left(s.p(left - grow)).top(s.p(70. - grow * 1.5)).child(tile)
                        .id((name, k)).on_click(Self::click(cx, move |c| {
                            c.on_tabs = false;
                            c.row = r;
                            c.cols[r] = k;
                        })),
                );
            }
            rows = rows.child(strip);
        }
        out.child(rows)
    }

    fn library(&mut self, s: S, (vw, vh): (f32, f32), dt: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        const TOP: f32 = 250.;
        let gap = 28.;
        let w = (vw - 180. - gap * (COLS - 1) as f32) / COLS as f32;
        let (h, step) = (w * 1.5, w * 1.5 + 78.);
        let mut chips = div().absolute().left(s.p(90.)).top(s.p(150.)).flex().items_center().gap(s.p(12.));
        for (i, f) in self.core.filters().into_iter().enumerate() {
            let on = self.core.on_filters && !self.core.on_tabs && f == self.core.filter;
            let label = match f {
                Filter::Search if !self.core.query.is_empty() => format!("Search: {}", self.core.query),
                f => f.name().into(),
            };
            chips = chips.child(
                chip(s, label, on, f == self.core.filter).id(("chip", i)).on_click(cx.listener(move |ui, _, window, cx| {
                    ui.core.on_tabs = false;
                    ui.core.set_filter(f);
                    ui.core.on_filters = true;
                    if matches!(f, Filter::Search | Filter::Add) {
                        ui.press(Nav::Select, window, cx);
                    }
                    cx.notify();
                })),
            );
        }
        let n = self.core.list.len();
        chips = chips.child(div().ml(s.p(16.)).text_size(s.p(24.)).text_color(rgb(DIM)).child(format!("{n} game{}", if n == 1 { "" } else { "s" })));

        let view = vh - TOP - 80.;
        let rows = n.div_ceil(COLS) as f32;
        let row = (self.core.sel / COLS) as f32;
        let max = (rows * step + 30. - view).max(0.);
        let scroll = self.ease("grid", (row * step - (view - step) / 2.).clamp(0., max), dt, window, cx);
        let mut grid = div().absolute().left_0().right_0().top(s.p(TOP)).bottom_0().overflow_hidden();
        if n == 0 {
            let text = match self.core.filter {
                Filter::Favourites => "No favourites yet. Open a game and choose “Add to favourites”.",
                Filter::Hidden => "No hidden games.",
                Filter::Search => "Nothing matches that search.",
                Filter::Add => "Add a game that has no launcher: press OK to choose its program.",
                _ => "No games here yet. Sign in under Settings to fill your library.",
            };
            grid = grid.child(div().absolute().left(s.p(90.)).top(s.p(60.)).text_size(s.p(30.)).text_color(rgb(DIM)).child(text));
        }
        let first = ((scroll / step).floor().max(0.) as usize) * COLS;
        let last = (((scroll + view + 80.) / step).ceil() as usize * COLS).min(n);
        for k in first..last {
            let (cx_, ry) = ((k % COLS) as f32, (k / COLS) as f32);
            let focused = k == self.core.sel && !self.core.on_tabs && !self.core.on_filters;
            let grow = if focused { 8. } else { 0. };
            let i = self.core.list[k];
            let title = self.core.games[i].title.clone();
            let tile = self.tile(s, i, (w + grow * 2., h + grow * 2.), focused, cx);
            grid = grid.child(
                div().absolute().left(s.p(90. + cx_ * (w + gap) - grow)).top(s.p(24. + ry * step - scroll - grow))
                    .w(s.p(w + grow * 2.)).flex().flex_col().gap(s.p(14.)).child(tile)
                    .child(div().text_size(s.p(23.)).truncate().text_color(rgb(if focused { TEXT } else { DIM })).child(title))
                    .id(("game", k)).on_click(Self::click(cx, move |c| {
                        c.on_tabs = false;
                        c.on_filters = false;
                        c.sel = k;
                    })),
            );
        }
        div().size_full().relative().child(chips).child(grid)
    }

    fn web(&mut self, s: S, (vw, vh): (f32, f32), dt: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        const TOP: f32 = 250.;
        let gap = 32.;
        let w = (vw - 180. - gap * (WEB_COLS - 1) as f32) / WEB_COLS as f32;
        let (h, view) = (210., vh - TOP - 80.);
        let rows = (self.core.prefs.bookmarks.len() / WEB_COLS + 1) as f32;
        let row = (self.core.web / WEB_COLS) as f32;
        let max = (rows * (h + gap) + 30. - view).max(0.);
        let scroll = self.ease("web", ((row - 1.) * (h + gap)).clamp(0., max), dt, window, cx);
        let mut grid = div().absolute().left_0().right_0().top(s.p(TOP)).bottom_0().overflow_hidden();
        let mut items = vec![("Enter an address or search".to_string(), String::new())];
        items.extend(self.core.prefs.bookmarks.iter().map(|b| {
            let host = url::Url::parse(&b.url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()));
            (b.title.clone(), host.unwrap_or_default())
        }));
        for (k, (title, host)) in items.into_iter().enumerate() {
            let focused = k == self.core.web && !self.core.on_tabs;
            let (x, y) = ((k % WEB_COLS) as f32, (k / WEB_COLS) as f32);
            grid = grid.child(
                card(s, focused).absolute().left(s.p(90. + x * (w + gap))).top(s.p(16. + y * (h + gap) - scroll))
                    .w(s.p(w)).h(s.p(h)).p(s.p(28.)).flex().flex_col().justify_end().gap(s.p(6.))
                    .when(k == 0, |d| d.border_2().border_color(rgb(ACCENT)))
                    .child(div().text_size(s.p(32.)).line_height(s.p(38.)).font_weight(FontWeight::BOLD).line_clamp(2).child(title))
                    .child(div().text_size(s.p(22.)).text_color(rgb(DIM)).truncate().child(host))
                    .id(("web", k)).on_click(Self::click(cx, move |c| {
                        c.on_tabs = false;
                        c.web = k;
                    })),
            );
        }
        div().size_full().relative()
            .child(div().absolute().left(s.p(90.)).top(s.p(160.)).text_size(s.p(40.)).font_weight(FontWeight::BOLD).child("Web"))
            .child(grid)
    }

    fn apps(&mut self, s: S, (vw, vh): (f32, f32), dt: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        const TOP: f32 = 250.;
        let gap = 32.;
        let w = (vw - 180. - gap * (APP_COLS - 1) as f32) / APP_COLS as f32;
        let (h, view) = (w * 0.98, vh - TOP - 80.);
        let list = self.core.prefs.apps.clone();
        let rows = (list.len() + APP_ADD.len()).div_ceil(APP_COLS) as f32;
        let row = (self.core.app / APP_COLS) as f32;
        let max = (rows * (h + gap) + 30. - view).max(0.);
        let scroll = self.ease("apps", ((row - 1.) * (h + gap)).clamp(0., max), dt, window, cx);
        let mut grid = div().absolute().left_0().right_0().top(s.p(TOP)).bottom_0().overflow_hidden();
        for k in 0..list.len() + APP_ADD.len() {
            let (x, y) = ((k % APP_COLS) as f32, (k / APP_COLS) as f32);
            let focused = k == self.core.app && !self.core.on_tabs;
            let (name, picture, sub) = match k.checked_sub(APP_ADD.len()).map(|i| &list[i]) {
                None => {
                    let plus = div().size(s.p(110.)).rounded(s.p(26.)).bg(rgb(RAISED)).flex().items_center().justify_center()
                        .text_size(s.p(76.)).text_color(rgb(ACCENT)).child("+");
                    (APP_ADD[k].to_string(), plus, ["Any website", "From an APK file", "Microsoft Store"][k].to_string())
                }
                Some(a) => {
                    let sub = match &a.kind {
                        AppKind::Android { .. } => "Android".into(),
                        AppKind::Windows { .. } => "Microsoft Store".into(),
                        AppKind::Web { url, .. } => url::Url::parse(url).ok()
                            .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default(),
                    };
                    let letter = a.name.chars().next().unwrap_or('?').to_uppercase().to_string();
                    let picture = div().size(s.p(110.)).rounded(s.p(26.)).overflow_hidden().map(|d| match self.icon(&a.id, cx) {
                        Some(i) => d.child(img_el(i).size_full().object_fit(ObjectFit::Contain).rounded(s.p(26.))),
                        None => d.bg(title_colour(&a.name)).flex().items_center().justify_center()
                            .text_size(s.p(62.)).font_weight(FontWeight::BOLD).child(letter),
                    });
                    (a.name.clone(), picture, sub)
                }
            };
            grid = grid.child(
                card(s, focused).absolute().left(s.p(90. + x * (w + gap))).top(s.p(16. + y * (h + gap) - scroll))
                    .w(s.p(w)).h(s.p(h)).p(s.p(14.)).flex().flex_col().items_center().justify_center().gap(s.p(6.))
                    .child(picture)
                    .child(div().mt(s.p(12.)).max_w_full().text_size(s.p(25.)).font_weight(FontWeight::BOLD).truncate().child(name))
                    .child(div().max_w_full().text_size(s.p(21.)).text_color(rgb(DIM)).truncate().child(sub))
                    .id(("app", k)).on_click(Self::click(cx, move |c| {
                        c.on_tabs = false;
                        c.app = k;
                    })),
            );
        }
        div().size_full().relative()
            .child(div().absolute().left(s.p(90.)).top(s.p(160.)).text_size(s.p(40.)).font_weight(FontWeight::BOLD).child("Apps"))
            .child(grid)
    }

    fn files(&self, s: S, pick: Pick, dir: Option<std::path::PathBuf>, items: Option<Vec<apps::Item>>, sel: usize, cx: &mut Context<Self>) -> Div {
        const SHOWN: usize = 7;
        let (title, start, none, button) = match pick {
            Pick::Apk => ("Add Android app", "Where is the APK file?", "There are no folders or APK files here. Press Back to go up.", "Install"),
            Pick::Game => ("Add game", "Where is the game?", "There are no folders or programs here. Press Back to go up.", "Add"),
            Pick::StoreApp => ("Add Store app", "Apps from the Microsoft Store on this PC", "No apps from the Microsoft Store were found.", "Add"),
        };
        let place = dir.map_or(start.to_string(), |d| {
            if d == std::path::Path::new(crate::own::PROGRAMS) {
                return "Installed programs".into();
            }
            // Paths in the home folder read better from there.
            let near = dirs::home_dir().and_then(|h| d.strip_prefix(&h).map(|p| std::path::Path::new("~").join(p)).ok());
            near.unwrap_or(d).display().to_string()
        });
        let n = items.as_ref().map_or(0, Vec::len);
        let note = match &items {
            None => "Reading…",
            Some(i) if i.is_empty() => none,
            _ => "",
        };
        let first = sel.saturating_sub(SHOWN / 2).min(n.saturating_sub(SHOWN));
        let mut list = div().h(s.p(SHOWN as f32 * 82. - 10.)).flex().flex_col().gap(s.p(10.))
            .when(!note.is_empty(), |d| d.child(div().text_size(s.p(26.)).text_color(rgb(DIM)).child(note)));
        for (i, item) in items.into_iter().flatten().enumerate().skip(first).take(SHOWN) {
            let label = if item.folder { format!("{} ›", item.name) } else { item.name };
            list = list.child(
                div().h(s.p(72.)).px(s.p(28.)).rounded(s.p(14.)).flex().items_center().justify_between().gap(s.p(20.)).text_size(s.p(27.)).bg(rgb(RAISED))
                    .when(i == sel, |d| d.bg(rgb(TEXT)).text_color(rgb(BG)).font_weight(FontWeight::BOLD))
                    .child(div().min_w_0().truncate().child(label))
                    .when(!item.folder, |d| d.child(div().text_size(s.p(22.)).child(button)))
                    .id(("file", i)).on_click(Self::click(cx, move |c| {
                        if let Some(Modal::Files { sel, .. }) = &mut c.modal {
                            *sel = i;
                        }
                    })),
            );
        }
        panel(s).w(s.p(1100.)).gap(s.p(12.))
            .child(div().text_size(s.p(40.)).font_weight(FontWeight::BOLD).child(title))
            .child(div().mb(s.p(14.)).text_size(s.p(24.)).text_color(rgb(DIM)).truncate().child(place))
            .child(list)
            .child(div().h(s.p(30.)).text_size(s.p(22.)).text_color(rgb(DIM)).child(if n > SHOWN { format!("{} of {n}", sel + 1) } else { String::new() }))
    }

    fn settings(&mut self, s: S, cx: &mut Context<Self>) -> Div {
        let mut list = div().absolute().left(s.p(90.)).top(s.p(170.)).w(s.p(1100.)).flex().flex_col().gap(s.p(14.));
        for (i, item) in Setting::ALL.iter().enumerate() {
            let (title, value) = match item {
                Setting::Account(st) => (
                    st.name().to_string(),
                    self.tokens.get(st).map_or("Sign in".into(), |t| format!("Signed in as {}", t.name)),
                ),
                Setting::Refresh => (
                    "Refresh library".into(),
                    if self.syncing > 0 { "Refreshing…".into() } else { format!("{} games", self.core.games.len()) },
                ),
                Setting::Video => (
                    "Protected video (Netflix and others)".into(),
                    crate::browser::protected_video().map_or("Needs Google Chrome".into(), |b| format!("Ready, using {b}")),
                ),
                Setting::Autostart => ("Open Couch when I sign in to this computer".into(), if self.autostart { "On" } else { "Off" }.into()),
                Setting::Power => ("Power".into(), "Sleep, restart, shut down or exit".into()),
            };
            let focused = i == self.core.setting && !self.core.on_tabs;
            list = list.child(
                card(s, focused).h(s.p(100.)).px(s.p(32.)).flex().items_center().justify_between()
                    .child(div().text_size(s.p(30.)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_size(s.p(25.)).text_color(rgb(DIM)).child(value))
                    .id(("set", i)).on_click(Self::click(cx, move |c| {
                        c.on_tabs = false;
                        c.setting = i;
                    })),
            );
        }
        let pad = self.pad.clone().unwrap_or("No controller connected".into());
        div().size_full().relative().child(list).child(
            div().absolute().left(s.p(1270.)).top(s.p(180.)).w(s.p(560.)).flex().flex_col().gap(s.p(14.)).text_size(s.p(25.)).text_color(rgb(DIM))
                .child(div().text_color(rgb(TEXT)).font_weight(FontWeight::SEMIBOLD).child("Controller"))
                .child(pad)
                .child(div().mt(s.p(24.)).text_color(rgb(TEXT)).font_weight(FontWeight::SEMIBOLD).child("Version"))
                .child(env!("CARGO_PKG_VERSION")),
        )
    }

    fn top_bar(&self, s: S, cx: &mut Context<Self>) -> Div {
        let mut tabs = div().flex().items_center().gap(s.p(10.));
        for t in Tab::ALL {
            let on = t == self.core.tab;
            tabs = tabs.child(
                div().px(s.p(26.)).py(s.p(10.)).rounded_full().text_size(s.p(30.))
                    .font_weight(if on { FontWeight::BOLD } else { FontWeight::MEDIUM })
                    .text_color(rgb(if on { TEXT } else { DIM }))
                    .when(on, |d| d.bg(white().opacity(0.12)))
                    .when(on && self.core.on_tabs, |d| d.bg(rgb(TEXT)).text_color(rgb(BG)))
                    .child(t.name()).id(t.name()).on_click(cx.listener(move |ui, _, _, cx| {
                        ui.core.set_tab(t);
                        ui.core.on_tabs = false;
                        cx.notify();
                    })),
            );
        }
        let clock = chrono::Local::now().format("%H:%M").to_string();
        div().absolute().left(s.p(64.)).right(s.p(90.)).top(s.p(44.)).flex().items_center().justify_between().child(tabs).child(
            div().flex().items_center().gap(s.p(28.)).text_size(s.p(28.))
                .when_some(self.working.clone().or((self.syncing > 0).then(|| "Updating library…".into())), |d, t| {
                    d.child(div().text_size(s.p(23.)).text_color(rgb(DIM)).child(t))
                })
                .child(div().font_weight(FontWeight::SEMIBOLD).child(clock)),
        )
    }

    fn hints(&self, s: S) -> Div {
        let c = &self.core;
        let (typing, qr) = (c.typing(), matches!(c.modal, Some(Modal::SteamQr { .. })));
        let mut h: Vec<(&str, &str, &str)> = vec![];
        if !qr {
            h.push(("A", "OK", "Select"));
        }
        h.push(("B", "Back", if qr { "Cancel" } else if typing { "Close" } else { "Go back" }));
        if typing {
            h.extend([("X", "", "Delete"), ("Y", "", "Space"), ("LB", "", "Shift"), ("RB", "", "Symbols"), ("Start", "Menu", "Done")]);
        } else if c.modal.is_none() {
            if matches!(c.tab, Tab::Home | Tab::Library) && !c.on_tabs && !c.on_filters {
                h.push(("X", "", "Play now"));
            }
            if c.tab == Tab::Apps && !c.on_tabs && c.app >= APP_ADD.len() {
                h.push(("X", "", "Open now"));
            }
            h.extend([("Y", "", "Search"), ("LB RB", "", "Switch tab"), ("Start", "Menu", "Power")]);
        }
        let mut row = div().absolute().right(s.p(90.)).bottom(s.p(22.)).flex().items_center().gap(s.p(30.)).text_size(s.p(22.)).text_color(rgb(DIM));
        for (pad, key, what) in h {
            let glyph = if self.pad_hints { pad } else { key };
            if glyph.is_empty() {
                continue;
            }
            let colour = match glyph {
                "A" => 0x7bd66f,
                "B" => 0xff7b6e,
                "X" => 0x6db4ff,
                "Y" => 0xffd35c,
                _ => TEXT,
            };
            row = row.child(
                div().flex().items_center().gap(s.p(10.))
                    .child(
                        div().min_w(s.p(36.)).h(s.p(36.)).px(s.p(if glyph.len() > 1 { 12. } else { 0. })).rounded_full().bg(rgb(RAISED))
                            .flex().items_center().justify_center().font_weight(FontWeight::BOLD).text_color(rgb(colour)).child(glyph),
                    )
                    .child(what),
            );
        }
        row
    }

    fn osk(&self, s: S, osk: &Osk, cx: &mut Context<Self>) -> Div {
        let mut kb = div().flex().flex_col().gap(s.p(10.));
        for (r, row) in osk.rows().into_iter().enumerate() {
            let mut line = div().flex().gap(s.p(10.));
            for (k, key) in row.into_iter().enumerate() {
                let on = (r, k) == (osk.row, osk.col);
                let lit = (key == Key::Shift && osk.shift) || (key == Key::Symbols && osk.symbols);
                let w = key.width() * 92. + (key.width() - 1.) * 10.;
                line = line.child(
                    div().w(s.p(w)).h(s.p(74.)).rounded(s.p(10.)).flex().items_center().justify_center()
                        .text_size(s.p(if matches!(key, Key::Char(_)) { 32. } else { 24. }))
                        .bg(rgb(if lit { 0x35506e } else { RAISED }))
                        .when(on, |d| d.bg(rgb(TEXT)).text_color(rgb(BG)).font_weight(FontWeight::BOLD))
                        .child(key.label())
                        .id(("key", r * 16 + k)).on_click(Self::click(cx, move |c| {
                            if let Some(Modal::Search { osk } | Modal::Entry { osk, .. }) = &mut c.modal {
                                (osk.row, osk.col) = (r, k);
                            }
                        })),
                );
            }
            kb = kb.child(line);
        }
        kb
    }

    fn menu(&self, s: S, title: String, sub: String, items: Vec<String>, sel: usize, cx: &mut Context<Self>) -> Div {
        let mut d = panel(s).w(s.p(720.)).gap(s.p(12.))
            .child(div().text_size(s.p(40.)).line_height(s.p(48.)).font_weight(FontWeight::BOLD).child(title))
            .child(div().mb(s.p(14.)).text_size(s.p(24.)).text_color(rgb(DIM)).child(sub));
        for (i, t) in items.into_iter().enumerate() {
            d = d.child(button(s, &t, i == sel).id(("menu", i)).on_click(Self::click(cx, move |c| {
                if let Some(Modal::Game { sel, .. } | Modal::Power { sel } | Modal::App { sel, .. }) = &mut c.modal {
                    *sel = i;
                }
            })));
        }
        d
    }

    fn modal(&mut self, s: S, cx: &mut Context<Self>) -> Option<Div> {
        let m = self.core.modal.clone()?;
        let typing = self.core.typing();
        let body = match m {
            Modal::Game { id, sel } => {
                let g = self.core.find(&id)?.clone();
                let progress = self.core.downloads.get(&id).filter(|_| !g.installed).map(|d| d.text()).unwrap_or_default();
                let file = g.exec.as_ref().filter(|_| g.store == Store::Other).map(|e| {
                    if g.installed { e.program.clone() } else { format!("Not found: {}", e.program) }
                });
                let sub = [file.unwrap_or(g.store.name().to_string()), progress, played_text(&g)].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("  ·  ");
                let items = self.core.actions(&id).into_iter().map(|a| a.1.to_string()).collect();
                self.menu(s, g.title, sub, items, sel, cx)
            }
            Modal::App { id, sel } => {
                let a = self.core.find_app(&id)?.clone();
                let sub = match &a.kind {
                    AppKind::Web { url, .. } => url.clone(),
                    AppKind::Android { package } => package.clone(),
                    AppKind::Windows { .. } => "Microsoft Store".into(),
                };
                let items = self.core.app_actions(&id).into_iter().map(|a| a.1).collect();
                self.menu(s, a.name, sub, items, sel, cx)
            }
            Modal::Files { pick, dir, items, sel } => self.files(s, pick, dir, items, sel, cx),
            Modal::Info { title, text } => panel(s).w(s.p(860.)).gap(s.p(20.))
                .child(div().text_size(s.p(38.)).font_weight(FontWeight::BOLD).child(title))
                .child(div().text_size(s.p(27.)).line_height(s.p(40.)).text_color(rgb(DIM)).child(text))
                .child(div().mt(s.p(10.)).flex().child(button(s, "OK", true).id("ok").on_click(Self::click(cx, |_| {})))),
            Modal::Power { sel } => self.menu(s, "Power".into(), String::new(), POWER_ITEMS.map(String::from).to_vec(), sel, cx),
            Modal::Confirm { ask, yes } => {
                let (q, detail, go) = match ask {
                    Ask::Power(launch::Power::Restart) => ("Restart this computer?".into(), "Anything unsaved in other programs may be lost.", "Restart"),
                    Ask::Power(_) => ("Shut down this computer?".into(), "Anything unsaved in other programs may be lost.", "Shut down"),
                    Ask::SignOut(st) => (format!("Sign out of {}?", st.name()), "Installed games stay in your library.", "Sign out"),
                    Ask::RemoveGame(id) => (format!("Remove {}?", self.core.find(&id)?.title), "The game itself stays on this computer.", "Remove"),
                    Ask::RemoveApp(id) => {
                        let a = self.core.find_app(&id)?;
                        let detail = match a.kind {
                            AppKind::Android { .. } if !cfg!(windows) => "This also uninstalls it from Android, with its data.",
                            _ => "You can add it again at any time.",
                        };
                        (format!("Remove {}?", a.name), detail, "Remove")
                    }
                };
                let mut row = div().mt(s.p(20.)).flex().gap(s.p(16.));
                for (i, t) in ["Cancel", go].into_iter().enumerate() {
                    row = row.child(div().flex_1().child(button(s, t, (i == 1) == yes).id(("yn", i)).on_click(Self::click(cx, move |c| {
                        if let Some(Modal::Confirm { yes, .. }) = &mut c.modal {
                            *yes = i == 1;
                        }
                    }))));
                }
                panel(s).w(s.p(760.)).gap(s.p(12.))
                    .child(div().text_size(s.p(38.)).font_weight(FontWeight::BOLD).child(q))
                    .child(div().text_size(s.p(25.)).text_color(rgb(DIM)).child(detail)).child(row)
            }
            Modal::SteamQr { url } => panel(s).w(s.p(720.)).items_center().gap(s.p(20.))
                .child(div().text_size(s.p(40.)).font_weight(FontWeight::BOLD).child("Sign in to Steam"))
                .child(div().text_size(s.p(25.)).text_center().text_color(rgb(DIM)).child("In the Steam app on your phone, open Steam Guard and scan this code."))
                .child(div().size(s.p(460.)).rounded(s.p(20.)).bg(white()).p(s.p(30.)).flex().items_center().justify_center()
                    .map(|d| match url {
                        Some(u) => d.child(qr(&u)),
                        None => d.text_color(rgb(BG)).text_size(s.p(26.)).child("Getting a code…"),
                    })),
            Modal::Search { ref osk } | Modal::Entry { ref osk, .. } => {
                let (hint, text) = match &m {
                    Modal::Entry { text, what, .. } => (match what {
                        Entry::Browse => "Address or search words",
                        Entry::AppAddress => "The website’s address, such as plex.tv",
                        _ => "Name",
                    }, text.clone()),
                    _ => ("Search your games", self.core.query.clone()),
                };
                let empty = text.is_empty();
                panel(s).gap(s.p(24.))
                    .child(
                        div().h(s.p(80.)).px(s.p(24.)).rounded(s.p(12.)).bg(rgb(BG)).border_2().border_color(rgb(ACCENT)).flex().items_center()
                            .overflow_hidden().text_size(s.p(34.))
                            .child(if empty { div().text_color(rgb(DIM)).child(hint) } else { div().child(text) })
                            .when(!empty, |d| d.child(div().ml(s.p(4.)).w(s.p(3.)).h(s.p(42.)).bg(rgb(ACCENT)))),
                    )
                    .child(self.osk(s, osk, cx))
            }
        };
        Some(
            div().absolute().inset_0().occlude().flex().items_center().flex_col()
                .map(|d| if typing { d.justify_end().pb(s.p(84.)).bg(black().opacity(0.25)) } else { d.justify_center().bg(black().opacity(0.66)) })
                .child(body),
        )
    }

    fn background(&mut self, s: S, dt: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let game = if self.core.tab == Tab::Home { self.core.focused().cloned() } else { None };
        let id = game.as_ref().map(Game::id);
        if self.hero.as_ref().map(|h| &h.0) != id.as_ref() {
            self.hero = id.map(|i| (i, Instant::now()));
        }
        // Waits until the cursor rests, so moving along a row does not load every background.
        let mut want = None;
        if let (Some(g), Some((_, since))) = (&game, &self.hero) {
            if since.elapsed() > Duration::from_millis(250) {
                want = Some(self.art(g, true, cx));
            } else {
                window.request_animation_frame();
            }
        }
        if let Some(new) = want
            && new.as_ref().map(|i| i.id) != self.hero_shown.as_ref().map(|i| i.id)
        {
            self.hero_old = self.hero_shown.take();
            self.hero_shown = new;
            self.anim.insert("hero", 0.);
        }
        let fade = self.ease("hero", 1., dt, window, cx);
        if fade >= 1. {
            self.hero_old = None;
        }
        let layer = |i: Arc<RenderImage>, o: f32| {
            div().absolute().top_0().right_0().w(relative(1.)).h(s.p(820.)).opacity(o).child(img_el(i).size_full().object_fit(ObjectFit::Cover))
        };
        let tint = game.as_ref().map_or(rgb(0x1a2333).into(), |g| title_colour(&g.title).blend(black().opacity(0.35)));
        let base: Hsla = rgb(BG).into();
        let show = game.is_some();
        div().absolute().inset_0().bg(linear_gradient(180., linear_color_stop(tint, 0.), linear_color_stop(base, 0.75)))
            .when(show, |d| {
                d.children(self.hero_old.clone().map(|i| layer(i, 1.))).children(self.hero_shown.clone().map(|i| layer(i, fade)))
            })
            // Darkens the left and bottom so text stays readable over any picture.
            .child(div().absolute().inset_0().bg(linear_gradient(90., linear_color_stop(base.opacity(0.82), 0.), linear_color_stop(base.opacity(0.), 0.7))))
            .child(div().absolute().left_0().right_0().top(s.p(320.)).h(s.p(502.)).bg(linear_gradient(180., linear_color_stop(base.opacity(0.), 0.), linear_color_stop(base, 1.))))
            .child(div().absolute().left_0().right_0().top(s.p(820.)).bottom_0().bg(base))
            .child(div().absolute().left_0().right_0().top_0().h(s.p(200.)).bg(linear_gradient(180., linear_color_stop(base.opacity(0.7), 0.), linear_color_stop(base.opacity(0.), 1.))))
    }
}

/// `gpui::img`, under a name that does not clash with local variables.
fn img_el(i: Arc<RenderImage>) -> Img {
    img(ImageSource::Render(i))
}

fn card(s: S, focused: bool) -> Div {
    div().rounded(s.p(16.)).bg(rgb(PANEL)).when(focused, |d| {
        d.bg(rgb(RAISED)).shadow(vec![BoxShadow {
            color: rgb(TEXT).into(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: s.p(4.), inset: false,
        }])
    })
}

fn panel(s: S) -> Div {
    div().rounded(s.p(26.)).bg(rgb(PANEL)).p(s.p(40.)).flex().flex_col()
}

fn button(s: S, label: &str, on: bool) -> Div {
    div().h(s.p(72.)).px(s.p(28.)).rounded(s.p(14.)).flex().items_center().text_size(s.p(28.)).bg(rgb(RAISED))
        .when(on, |d| d.bg(rgb(TEXT)).text_color(rgb(BG)).font_weight(FontWeight::BOLD))
        .child(label.to_string())
}

fn chip(s: S, label: String, on: bool, active: bool) -> Div {
    div().px(s.p(24.)).py(s.p(10.)).rounded_full().text_size(s.p(25.)).bg(rgb(PANEL)).text_color(rgb(DIM))
        .when(active, |d| d.bg(rgb(0x2b4a68)).text_color(rgb(TEXT)))
        .when(on, |d| d.bg(rgb(TEXT)).text_color(rgb(BG)).font_weight(FontWeight::BOLD))
        .child(label)
}

fn qr(url: &str) -> impl IntoElement + use<> {
    let code = qrcode::QrCode::new(url).ok();
    canvas(|_, _, _| {}, move |b, _, window, _| {
        let Some(code) = code else { return };
        let n = code.width();
        // Whole device pixels keep the edges sharp and leave no gaps.
        let scale = window.scale_factor();
        let m = (f32::from(b.size.width) * scale / n as f32).floor() / scale;
        let pad = (f32::from(b.size.width) - m * n as f32) / 2.;
        for (i, c) in code.to_colors().into_iter().enumerate() {
            if c == qrcode::Color::Dark {
                let at = b.origin + point(px(pad + (i % n) as f32 * m), px(pad + (i / n) as f32 * m));
                window.paint_quad(fill(Bounds::new(at, size(px(m), px(m))), black()));
            }
        }
    })
    .size_full()
}

impl Render for Ui {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frame += 1;
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.05);
        self.last_frame = Instant::now();
        let v = window.viewport_size();
        // Fits 16:9 designs onto narrower screens by width.
        let u = (f32::from(v.height) / 1080.).min(f32::from(v.width) / 1920.).max(0.2);
        let (s, vw, vh) = (S(u), f32::from(v.width) / u, f32::from(v.height) / u);
        let bg = self.background(s, dt, window, cx);
        let page = match self.core.tab {
            Tab::Home => self.home(s, vw, dt, window, cx),
            Tab::Library => self.library(s, (vw, vh), dt, window, cx),
            Tab::Apps => self.apps(s, (vw, vh), dt, window, cx),
            Tab::Web => self.web(s, (vw, vh), dt, window, cx),
            Tab::Settings => self.settings(s, cx),
        };
        let modal = self.modal(s, cx);
        let toast = self.toast.as_ref().map(|(t, error, _)| {
            div().absolute().left_0().right_0().top(s.p(130.)).flex().justify_center().child(
                div().max_w(s.p(1300.)).px(s.p(32.)).py(s.p(18.)).rounded(s.p(18.)).bg(rgb(RAISED)).shadow_lg().text_size(s.p(27.))
                    .when(*error, |d| d.text_color(rgb(WARN))).child(t.clone()),
            )
        });
        self.trim_art(window, cx);
        div().size_full().relative().overflow_hidden().bg(rgb(BG)).text_color(rgb(TEXT)).line_height(relative(1.25))
            .font_family(self.font.clone())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|ui, ev, window, cx| ui.key(ev, window, cx)))
            .child(bg).child(page)
            .child(div().absolute().left_0().right_0().bottom_0().h(s.p(80.)).bg(rgb(BG)).opacity(0.92))
            .child(self.top_bar(s, cx))
            .children(modal)
            .child(self.hints(s))
            .children(toast)
    }
}
