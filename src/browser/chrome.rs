//! Linux: Google Chrome, driven over its debugging pipe. WebKitGTK cannot play protected
//! video, and Widevine may not be shipped with Couch, but an installed Chrome has it.
//!
//! Couch starts its own Chrome with a separate profile. Only this process holds the pipe,
//! and Chrome exits when the pipe closes. The bar and pointer are drawn over the page by
//! `chrome.js`, which runs where the page's own scripts cannot reach it.

use super::{FromBrowser, Opts, STEP, allowed, bar_state, dir, report, state::{self, Cmd, Mode, PageKey, State}};
use crate::{
    data::{self, Bookmark, Controls},
    input::{Nav, Pad, PadFrame, curve, key_to_nav},
    launch::{self, flatpak, on_path},
    osk::Out,
};
use anyhow::{Context, Result, bail};
use gtk::{gdk, prelude::*};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::{Read, Write, pipe},
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, Instant},
};

/// How to start a browser that has Widevine, and its name.
pub fn find() -> Option<(Vec<String>, &'static str)> {
    if let Some(p) = std::env::var_os("COUCH_CHROME") {
        return Some((vec![p.to_string_lossy().into()], "Google Chrome"));
    }
    let known = [
        ("google-chrome-stable", "Google Chrome"),
        ("google-chrome", "Google Chrome"),
        ("/opt/google/chrome/google-chrome", "Google Chrome"),
        ("microsoft-edge-stable", "Microsoft Edge"),
        ("microsoft-edge", "Microsoft Edge"),
    ];
    if let Some((bin, name)) = known.into_iter().find(|(b, _)| if b.starts_with('/') { Path::new(b).is_file() } else { on_path(b) }) {
        return Some((vec![bin.into()], name));
    }
    let paks = [("com.google.Chrome", "Google Chrome"), ("com.microsoft.Edge", "Microsoft Edge")];
    paks.into_iter().find(|(id, _)| flatpak(id)).map(|(id, name)| {
        let share = format!("--filesystem={}", data::dir().display());
        (vec!["flatpak".into(), "run".into(), share, id.into()], name)
    })
}

enum In {
    Cdp(Value),
    Pad(PadFrame),
    Gone,
}

/// What to do with the answer to a command.
enum Then {
    Nearest(Nav),
    Editable,
    History(i64),
    Moved,
    /// Makes a window fill the screen.
    Fill,
}

struct Page {
    session: String,
    target: String,
    /// The JavaScript world of `chrome.js` in the main frame.
    world: Option<i64>,
    title: String,
    url: String,
    loading: bool,
    full: bool,
    focused: bool,
    dialog: bool,
    size: (f64, f64),
}

struct Chrome {
    child: Child,
    pipe: std::io::PipeWriter,
    rx: Receiver<In>,
    next: u64,
    waiting: HashMap<u64, Then>,
}

impl Drop for Chrome {
    fn drop(&mut self) {
        self.send(None, "Browser.close", json!({}));
        // Gives Chrome time to save cookies.
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Chrome {
    fn start(o: &Opts, url: &str) -> Result<(Self, Sender<In>)> {
        let (cmd, name) = find().context("no Chrome")?;
        let profile = data::dir().join("chrome");
        seed_profile(&profile)?;
        gtk::init()?;
        let m = gdk::Display::default().and_then(|d| d.primary_monitor().or_else(|| d.monitor(0))).context("no screen")?;
        let (g, k) = (m.geometry(), m.scale_factor() as f64);
        let (w, h) = (g.width() as f64 * k, g.height() as f64 * k);
        // From the sofa, pages need to be larger than on a desk. TV pages already are.
        let scale = (h / 1080. * if o.tv { 1. } else { 1.25 }).clamp(0.5, 5.);

        let (from_chrome, to_us) = pipe()?;
        let (from_us, to_chrome) = pipe()?;
        let mut c = Command::new(&cmd[0]);
        launch::outside(&mut c)
            .args(&cmd[1..])
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(format!("--app={url}"))
            .arg(format!("--force-device-scale-factor={scale:.3}"))
            .args([
                "--remote-debugging-pipe", "--no-first-run", "--no-default-browser-check", "--hide-crash-restore-bubble",
                "--autoplay-policy=no-user-gesture-required", "--deny-permission-prompts", "--password-store=basic", "--class=couch-browser",
            ])
            .stdin(Stdio::null())
            // The launcher reads our output, so Chrome must not write to it.
            .stdout(Stdio::null())
            .stderr(if log::log_enabled!(log::Level::Debug) { Stdio::inherit() } else { Stdio::null() });
        if std::env::var_os("COUCH_WINDOWED").is_some() {
            c.arg(format!("--window-size={:.0},{:.0}", 1280. / scale, 720. / scale));
        } else {
            c.args(["--kiosk".into(), "--window-position=0,0".into(), format!("--window-size={:.0},{:.0}", (w / scale).ceil(), (h / scale).ceil())]);
        }
        if o.tv {
            c.arg("--user-agent=".to_string() + super::TV_AGENT);
        }
        let (r, w) = (from_us.as_raw_fd(), to_us.as_raw_fd());
        // SAFETY: only async-signal-safe calls run between fork and exec. Chrome reads
        // commands from 3 and answers on 4. Both are first copied above 10, because either
        // could already be 3 or 4.
        unsafe {
            c.pre_exec(move || {
                let (a, b) = (libc::fcntl(r, libc::F_DUPFD_CLOEXEC, 10), libc::fcntl(w, libc::F_DUPFD_CLOEXEC, 10));
                if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = c.spawn().with_context(|| format!("could not start {name}"))?;
        drop((from_us, to_us));
        let (tx, rx) = channel();
        let sender = tx.clone();
        std::thread::spawn(move || read(from_chrome, tx));
        let mut me = Chrome { child, pipe: to_chrome, rx, next: 0, waiting: HashMap::new() };
        me.send(None, "Browser.getVersion", json!({}));
        // The first start can be slow on an old disk.
        match me.rx.recv_timeout(Duration::from_secs(30)) {
            Ok(In::Cdp(v)) => log::debug!("{name}: {}", v["result"]["product"]),
            _ => bail!("{name} did not answer"),
        }
        Ok((me, sender))
    }

    fn send(&mut self, session: Option<&str>, method: &str, params: Value) -> u64 {
        self.next += 1;
        let mut m = json!({ "id": self.next, "method": method, "params": params });
        if let Some(s) = session {
            m["sessionId"] = s.into();
        }
        let mut b = m.to_string().into_bytes();
        b.push(0);
        // A failure shows up as `In::Gone`.
        let _ = self.pipe.write_all(&b);
        self.next
    }
}

/// Splits Chrome's output into messages, which end with a zero byte.
fn read(mut from: impl Read, tx: Sender<In>) {
    let (mut all, mut buf) = (Vec::new(), vec![0; 1 << 16]);
    while let Ok(n @ 1..) = from.read(&mut buf) {
        let mut seen = all.len();
        all.extend_from_slice(&buf[..n]);
        while let Some(end) = all[seen..].iter().position(|b| *b == 0).map(|p| p + seen) {
            if let Ok(v) = serde_json::from_slice(&all[..end])
                && tx.send(In::Cdp(v)).is_err()
            {
                return;
            }
            all.drain(..=end);
            seen = 0;
        }
    }
    let _ = tx.send(In::Gone);
}

/// Turns off things that cannot be answered with a remote, in a profile that is new.
fn seed_profile(dir: &Path) -> Result<()> {
    let file = dir.join("Default/Preferences");
    if !file.exists() {
        std::fs::create_dir_all(dir.join("Default"))?;
        std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        std::fs::write(&file, r#"{"credentials_enable_service":false,"profile":{"password_manager_enabled":false},"translate":{"enabled":false}}"#)?;
    }
    Ok(())
}

struct App {
    chrome: Chrome,
    st: State,
    pages: Vec<Page>,
    /// Every frame's JavaScript world, by session.
    worlds: HashSet<(String, i64)>,
    /// What was last passed to `couchKeep`.
    kept: (bool, bool, bool),
    note: Option<String>,
    /// The bar hides itself after this.
    bar_until: Instant,
    cursor_until: Instant,
    drawn: Option<String>,
    cursor_drawn: Option<(f64, f64, bool)>,
    cursor: Option<(f64, f64)>,
    moving: bool,
    move_again: bool,
    check_focus: Option<Instant>,
    scroll: (f64, f64),
    zoom: f64,
    pad_hints: bool,
    last_pad: Instant,
}

const BAR_TIME: Duration = Duration::from_secs(5);
const CURSOR_TIME: Duration = Duration::from_secs(4);

/// Runs until the browser is closed. An error means Chrome could not be used at all.
pub fn run(o: &Opts, url: &str) -> Result<()> {
    let (chrome, tx) = Chrome::start(o, url)?;
    std::thread::spawn(move || {
        let mut pad = Pad::new();
        let guide = data::load::<data::Prefs>("prefs.json").guide;
        loop {
            // Both uses of the stick are reported; the page's control mode decides.
            let mut f = pad.poll(false);
            f.guide &= guide;
            let moving = curve(f.left) != (0., 0.) || curve(f.right) != (0., 0.);
            if (moving || f.start_held || f.guide || !f.nav.is_empty()) && tx.send(In::Pad(f)).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    });
    let now = Instant::now();
    let mut app = App {
        chrome, st: State::new(o.app.is_some(), o.controls), pages: vec![], worlds: HashSet::new(), kept: (false, false, false), note: None,
        bar_until: now + Duration::from_secs(60), cursor_until: now + CURSOR_TIME, drawn: None, cursor_drawn: None, cursor: None,
        moving: false, move_again: false, check_focus: None, scroll: (0., 0.), zoom: 1., pad_hints: false, last_pad: now,
    };
    app.chrome.send(None, "Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": [{ "type": "page" }] }));
    app.chrome.send(None, "Browser.setDownloadBehavior", json!({ "behavior": "deny", "eventsEnabled": true }));
    loop {
        let close = match app.chrome.rx.recv_timeout(Duration::from_millis(200)) {
            Ok(In::Cdp(v)) => app.message(&v),
            Ok(In::Pad(f)) => app.pad(f),
            Ok(In::Gone) | Err(RecvTimeoutError::Disconnected) => true,
            Err(RecvTimeoutError::Timeout) => false,
        };
        if close {
            return Ok(());
        }
        app.draw();
    }
}

/// What `chrome.js` sends.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FromPage {
    Hello(bool),
    Size((f64, f64)),
    Focus(bool),
    Full(bool),
    Page((String, String)),
    Item(usize),
    Key((usize, usize)),
    Text(String),
    Back(()),
    #[serde(untagged)]
    Nav { nav: String, down: bool },
}

impl App {
    fn at(&mut self, session: &str) -> Option<&mut Page> {
        self.pages.iter_mut().find(|p| p.session == session)
    }

    /// Sends a command to the page in front.
    fn page(&mut self, method: &str, params: Value) -> u64 {
        let s = self.pages.last().map(|p| p.session.clone());
        self.chrome.send(s.as_deref(), method, params)
    }

    /// Runs script next to `chrome.js` in the page in front.
    fn eval(&mut self, js: &str, then: Option<Then>) {
        let Some(Some(world)) = self.pages.last().map(|p| p.world) else { return };
        let id = self.page("Runtime.evaluate", json!({ "expression": js, "contextId": world, "returnByValue": true, "userGesture": true }));
        if let Some(t) = then {
            self.chrome.waiting.insert(id, t);
        }
    }

    fn message(&mut self, v: &Value) -> bool {
        if let Some(id) = v["id"].as_u64() {
            if !v["error"].is_null() {
                log::debug!("Chrome refused a command: {}", v["error"]);
            }
            let r = &v["result"];
            match self.chrome.waiting.remove(&id) {
                Some(Then::Nearest(n)) => self.step(n, &r["result"]["value"]),
                Some(Then::Editable) if r["result"]["value"] == true => self.st.open_keyboard(),
                Some(Then::History(d)) => return self.history(r, d),
                Some(Then::Fill) if std::env::var_os("COUCH_WINDOWED").is_none() => {
                    self.chrome.send(None, "Browser.setWindowBounds", json!({ "windowId": r["windowId"], "bounds": { "windowState": "fullscreen" } }));
                }
                Some(Then::Moved) => {
                    self.moving = false;
                    if std::mem::take(&mut self.move_again) {
                        self.point();
                    }
                }
                _ => {}
            }
            return false;
        }
        let (p, session) = (&v["params"], v["sessionId"].as_str().unwrap_or(""));
        match v["method"].as_str().unwrap_or("") {
            "Target.attachedToTarget" => self.attached(p),
            "Target.detachedFromTarget" => {
                let s = p["sessionId"].as_str().unwrap_or("");
                self.worlds.retain(|w| w.0 != s);
                let had = self.pages.len();
                self.pages.retain(|p| p.session != s);
                if self.pages.len() < had {
                    self.changed();
                    // The page closed its own window.
                    return self.pages.is_empty();
                }
            }
            "Runtime.executionContextsCleared" => self.forget(session, None),
            "Runtime.executionContextDestroyed" => self.forget(session, p["executionContextId"].as_i64()),
            "Page.frameStartedLoading" | "Page.frameStoppedLoading" => {
                let on = v["method"] == "Page.frameStartedLoading";
                let main = self.at(session).filter(|x| p["frameId"] == x.target.as_str());
                if let Some(x) = main {
                    x.loading = on;
                    self.note = None;
                    self.show_bar();
                }
            }
            "Page.javascriptDialogOpening" => {
                if p["type"] == "beforeunload" {
                    self.chrome.send(Some(session), "Page.handleJavaScriptDialog", json!({ "accept": true }));
                } else if let Some(x) = self.at(session) {
                    x.dialog = true;
                }
            }
            "Page.javascriptDialogClosed" => {
                if let Some(x) = self.at(session) {
                    x.dialog = false;
                }
            }
            "Page.fileChooserOpened" => self.say("Choosing files is not possible in Couch"),
            "Browser.downloadWillBegin" => self.say("Couch does not download files"),
            "Inspector.targetCrashed" => {
                self.chrome.send(Some(session), "Page.reload", json!({}));
            }
            "Runtime.bindingCalled" if p["name"] == "couch" => {
                let world = p["executionContextId"].as_i64().unwrap_or(0);
                if let Ok(m) = serde_json::from_str(p["payload"].as_str().unwrap_or("")) {
                    return self.from_page(session, world, m);
                }
            }
            _ => {}
        }
        false
    }

    /// Pages take their JavaScript worlds with them when they go.
    fn forget(&mut self, session: &str, world: Option<i64>) {
        self.worlds.retain(|(s, w)| s != session || world.is_some_and(|x| x != *w));
        if let Some(p) = self.at(session)
            && (world.is_none() || p.world == world)
        {
            p.world = None;
        }
    }

    fn attached(&mut self, p: &Value) {
        let (info, Some(s)) = (&p["targetInfo"], p["sessionId"].as_str()) else { return };
        let page = info["type"] == "page";
        let script = format!("const CSS_TEXT={};{}\n{}", json!(concat!(include_str!("bar.css"), include_str!("chrome.css"))), include_str!("bar.js"), include_str!("chrome.js"));
        // A block, so running twice in one world does not redeclare anything.
        let script = format!("{{{script}}}");
        for (m, a) in [
            ("Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": [{ "type": "iframe" }] })),
            ("Page.enable", json!({})),
            // Needed to receive what `chrome.js` sends.
            ("Runtime.enable", json!({})),
            ("Page.setInterceptFileChooserDialog", json!({ "enabled": true })),
            ("Runtime.addBinding", json!({ "name": "couch", "executionContextName": "couch" })),
            ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": script, "worldName": "couch", "runImmediately": true })),
            ("Runtime.runIfWaitingForDebugger", json!({})),
        ] {
            self.chrome.send(Some(s), m, a);
        }
        if page {
            let t = |k: &str| info[k].as_str().unwrap_or("").to_string();
            log::debug!("page {}", t("url"));
            self.pages.push(Page {
                session: s.into(), target: t("targetId"), world: None, title: t("title"), url: t("url"), loading: true,
                full: false, focused: true, dialog: false, size: (0., 0.),
            });
            if self.pages.len() > 1 {
                // Pop-ups must cover the screen too, whatever size they ask for.
                let id = self.chrome.send(None, "Browser.getWindowForTarget", json!({ "targetId": info["targetId"] }));
                self.chrome.waiting.insert(id, Then::Fill);
            }
            self.changed();
        }
    }

    /// Another page is in front now.
    fn changed(&mut self) {
        self.drawn = None;
        self.cursor_drawn = None;
        self.st.mode = Mode::Page;
        self.moving = false;
        self.show_bar();
    }

    fn show_bar(&mut self) {
        // While a page loads there may be nothing else to see.
        let loading = self.pages.last().is_none_or(|p| p.loading);
        self.bar_until = Instant::now() + if loading { Duration::from_secs(60) } else { BAR_TIME };
    }

    fn say(&mut self, t: &str) {
        self.note = Some(t.into());
        self.show_bar();
    }

    fn from_page(&mut self, session: &str, world: i64, m: FromPage) -> bool {
        // Text may be a password, so it stays out of the log.
        if !matches!(m, FromPage::Text(_)) {
            log::debug!("{m:?}");
        }
        let front = self.pages.last().is_some_and(|p| p.session == session);
        let cmds = match m {
            FromPage::Hello(main) => {
                self.worlds.insert((session.into(), world));
                let (k, a, r) = self.kept;
                self.chrome.send(Some(session), "Runtime.evaluate", json!({ "expression": format!("couchKeep({k},{a},{r})"), "contextId": world }));
                if let Some(p) = self.at(session).filter(|_| main) {
                    p.world = Some(world);
                    p.full = false;
                    if front {
                        self.drawn = None;
                        self.cursor_drawn = None;
                    }
                }
                return false;
            }
            FromPage::Size(s) => {
                if let Some(p) = self.at(session) {
                    p.size = s;
                }
                if front {
                    let (x, y) = self.cursor.unwrap_or((s.0 / 2., s.1 / 2.));
                    self.cursor = Some((x.min(s.0 - 2.), y.min(s.1 - 2.)));
                    self.cursor_drawn = None;
                }
                return false;
            }
            FromPage::Focus(f) => {
                if let Some(p) = self.at(session) {
                    p.focused = f;
                }
                return false;
            }
            FromPage::Page((title, url)) => {
                if let Some(p) = self.at(session) {
                    (p.title, p.url) = (title, url);
                    // Trackers and adverts can keep "loading" for much longer than the page.
                    if std::mem::take(&mut p.loading) {
                        self.show_bar();
                    }
                }
                return false;
            }
            FromPage::Full(f) => {
                if let Some(p) = self.at(session) {
                    p.full = f;
                }
                self.bar_until = Instant::now();
                return false;
            }
            FromPage::Item(i) => self.st.bar_item(i),
            FromPage::Key((r, c)) => self.st.key_at(r, c),
            FromPage::Text(t) => self.st.typed(Out::Text(t)),
            FromPage::Back(()) => self.st.typed(Out::Backspace),
            FromPage::Nav { nav, down } => {
                self.pad_hints = false;
                match key_to_nav(&nav) {
                    Some(Nav::Select) => self.st.ok(down, Instant::now()),
                    Some(n) if down => self.st.nav(n),
                    _ => vec![],
                }
            }
        };
        self.run(cmds)
    }

    fn pad(&mut self, f: PadFrame) -> bool {
        let Some(p) = self.pages.last() else { return false };
        if !p.focused {
            if f.guide {
                let pid = self.chrome.child.id();
                self.page("Page.bringToFront", json!({}));
                std::thread::spawn(move || launch::raise(pid));
            }
            return false;
        }
        if p.dialog {
            // Chrome shows the page's message itself; it only needs an answer.
            if let Some(n) = f.nav.iter().find(|n| matches!(n, Nav::Select | Nav::Back)) {
                self.page("Page.handleJavaScriptDialog", json!({ "accept": *n == Nav::Select }));
            }
            return false;
        }
        self.pad_hints = true;
        let mut cmds = vec![];
        if f.start_held && self.st.controls == Controls::Pad && self.st.mode == Mode::Page {
            cmds.extend(self.st.nav(Nav::Menu));
        }
        self.sticks(&f);
        for n in f.nav {
            cmds.extend(self.st.pad(n));
        }
        self.run(cmds)
    }

    fn sticks(&mut self, f: &PadFrame) {
        let dt = self.last_pad.elapsed().as_secs_f64().min(0.03);
        self.last_pad = Instant::now();
        if self.st.mode != Mode::Page || self.st.controls != Controls::Pointer {
            return;
        }
        let u = self.size().1 / 1080.;
        let ((lx, ly), (rx, ry)) = (curve(f.left), curve(f.right));
        if (lx, ly) != (0., 0.) {
            let (v, (x, y)) = (1500. * u * dt, self.cursor.unwrap_or_default());
            self.move_to(x + lx as f64 * v, y - ly as f64 * v);
        }
        self.scroll.0 += rx as f64 * 2400. * u * dt;
        self.scroll.1 -= ry as f64 * 2400. * u * dt;
        if self.scroll.0.abs().max(self.scroll.1.abs()) >= 24. {
            let s = std::mem::take(&mut self.scroll);
            self.wheel(s);
        }
    }

    fn size(&self) -> (f64, f64) {
        self.pages.last().map(|p| p.size).filter(|s| s.1 > 0.).unwrap_or((1536., 864.))
    }

    fn wheel(&mut self, (dx, dy): (f64, f64)) {
        let (x, y) = self.cursor.unwrap_or_default();
        self.page("Input.dispatchMouseEvent", json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy }));
    }

    fn move_to(&mut self, x: f64, y: f64) {
        let (w, h) = self.size();
        self.cursor = Some((x.clamp(1., (w - 2.).max(1.)), y.clamp(1., (h - 2.).max(1.))));
        self.cursor_until = Instant::now() + CURSOR_TIME;
        self.point();
    }

    /// Tells the page where the pointer is, at most as fast as it answers.
    fn point(&mut self) {
        if self.moving {
            self.move_again = true;
            return;
        }
        let (x, y) = self.cursor.unwrap_or_default();
        let id = self.page("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y }));
        self.moving = true;
        self.chrome.waiting.insert(id, Then::Moved);
    }

    /// `found` is `[x, y]`, `"frame"` or null; see `state::NEAREST`.
    fn step(&mut self, n: Nav, found: &Value) {
        log::debug!("{n:?} from {:?}: {found}", self.cursor);
        if let (Some(x), Some(y)) = (found[0].as_f64(), found[1].as_f64()) {
            return self.move_to(x, y);
        }
        let ((dx, dy), (_, h), (cx, cy)) = (dir(n), self.size(), self.cursor.unwrap_or_default());
        let u = h / 1080.;
        let next = cy + dy * STEP * u;
        let free = found == "frame" && (0. ..h).contains(&next);
        self.cursor_until = Instant::now() + CURSOR_TIME;
        if dy != 0. && !free {
            self.wheel((0., dy * 260. * u));
        } else {
            self.move_to(cx + dx * STEP * u, next);
        }
    }

    /// Goes `d` steps through the history. Returns true when Back has nowhere left to go.
    fn history(&mut self, r: &Value, d: i64) -> bool {
        let to = r["currentIndex"].as_i64().unwrap_or(0) + d;
        let entry = usize::try_from(to).ok().map(|i| &r["entries"][i]);
        if let Some(e) = entry.filter(|e| e["id"].is_i64() && e["url"] != "about:blank") {
            let id = e["id"].clone();
            self.page("Page.navigateToHistoryEntry", json!({ "entryId": id }));
            return false;
        }
        if d > 0 {
            return false;
        }
        if self.pages.len() > 1 {
            self.page("Page.close", json!({}));
            return false;
        }
        true
    }

    fn key(&mut self, k: PageKey) {
        let (key, code, text) = match k {
            PageKey::Enter => ("Enter", 13, "\r"),
            PageKey::Backspace => ("Backspace", 8, ""),
            PageKey::Escape => ("Escape", 27, ""),
            PageKey::Up => ("ArrowUp", 38, ""),
            PageKey::Down => ("ArrowDown", 40, ""),
            PageKey::Left => ("ArrowLeft", 37, ""),
            PageKey::Right => ("ArrowRight", 39, ""),
        };
        // `location` marks the key as ours, so `chrome.js` lets it through.
        let mut m = json!({ "type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key, "code": key, "windowsVirtualKeyCode": code, "location": 1 });
        if !text.is_empty() {
            m["text"] = text.into();
        }
        self.page("Input.dispatchKeyEvent", m.clone());
        m["type"] = "keyUp".into();
        self.page("Input.dispatchKeyEvent", m);
    }

    fn run(&mut self, cmds: Vec<Cmd>) -> bool {
        for c in cmds {
            let full = self.pages.last().is_some_and(|p| p.full);
            match c {
                Cmd::Close => return true,
                Cmd::Back | Cmd::Press(PageKey::Escape) if full => self.eval("document.exitFullscreen()", None),
                Cmd::Back | Cmd::Forward => {
                    let id = self.page("Page.getNavigationHistory", json!({}));
                    self.chrome.waiting.insert(id, Then::History(if c == Cmd::Back { -1 } else { 1 }));
                }
                Cmd::Reload => drop(self.page("Page.reload", json!({}))),
                Cmd::Go(u) if allowed(&u) => drop(self.page("Page.navigate", json!({ "url": u }))),
                Cmd::Go(_) => {}
                Cmd::Zoom(f) => self.zoom = (self.zoom * f).clamp(0.4, 4.),
                Cmd::Bookmark => {
                    if let Some(p) = self.pages.last() {
                        let title = if p.title.is_empty() { p.url.clone() } else { p.title.clone() };
                        report(&FromBrowser::Bookmark(Bookmark { title, url: p.url.clone() }));
                    }
                    self.st.mode = Mode::Page;
                    self.say("Bookmarks updated");
                }
                Cmd::Click => {
                    self.cursor_until = Instant::now() + CURSOR_TIME;
                    let (x, y) = self.cursor.unwrap_or_default();
                    for t in ["mouseMoved", "mousePressed", "mouseReleased"] {
                        let button = if t == "mouseMoved" { "none" } else { "left" };
                        self.page("Input.dispatchMouseEvent", json!({ "type": t, "x": x, "y": y, "button": button, "clickCount": 1 }));
                    }
                    self.check_focus = Some(Instant::now() + Duration::from_millis(150));
                }
                Cmd::Type(t) => drop(self.page("Input.insertText", json!({ "text": t }))),
                Cmd::Press(k) => self.key(k),
                Cmd::Step(n) => {
                    let ((dx, dy), (x, y)) = (dir(n), self.cursor.unwrap_or_default());
                    self.eval(&format!("{}({x},{y},{dx},{dy})", state::NEAREST), Some(Then::Nearest(n)));
                }
            }
        }
        false
    }

    /// Brings what `chrome.js` shows up to date. Does nothing when nothing changed.
    fn draw(&mut self) {
        let now = Instant::now();
        if self.check_focus.is_some_and(|t| now >= t) {
            self.check_focus = None;
            self.eval(state::EDITABLE, Some(Then::Editable));
        }
        let keep = (self.st.mode != Mode::Page, self.st.mode == Mode::Address, self.st.controls != Controls::Pointer);
        if keep != self.kept {
            self.kept = keep;
            for (s, w) in self.worlds.clone() {
                self.chrome.send(Some(&s), "Runtime.evaluate", json!({ "expression": format!("couchKeep({},{},{})", keep.0, keep.1, keep.2), "contextId": w }));
            }
        }
        let Some(p) = self.pages.last() else { return };
        if p.world.is_none() {
            return;
        }
        let show = self.st.mode != Mode::Page || (!p.full && now < self.bar_until) || self.note.is_some();
        if now >= self.bar_until {
            self.note = None;
        }
        let mut s = bar_state(&self.st, &p.title, &p.url, p.loading, self.note.as_deref(), self.pad_hints);
        s["show"] = show.into();
        s["zoom"] = self.zoom.into();
        let s = s.to_string();
        if self.drawn.as_ref() != Some(&s) {
            self.eval(&format!("couchDraw({s})"), None);
            self.drawn = Some(s);
        }
        let visible = self.st.controls == Controls::Pointer && self.st.mode == Mode::Page && now < self.cursor_until;
        let (x, y) = self.cursor.unwrap_or_default();
        if self.cursor_drawn != Some((x, y, visible)) && self.cursor.is_some() {
            self.eval(&format!("couchCursor({x},{y},{visible})"), None);
            self.cursor_drawn = Some((x, y, visible));
        }
    }
}
