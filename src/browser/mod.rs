//! The browser and store sign-in window. It runs as its own process, started by the
//! launcher, and reports back by printing JSON lines.
//!
//! The page being viewed has no way to call into Couch. Only the bar at the bottom,
//! which is Couch's own HTML, can.

mod state;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod sys;
#[cfg(windows)]
#[path = "windows.rs"]
mod sys;

use crate::{
    data::{self, Bookmark, Store},
    input::{Nav, Pad, PadFrame, curve},
    osk::{Key, Out},
    store::{epic, gog},
};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use state::{Cmd, Mode, State};
use std::{io::{BufRead, Write}, time::{Duration, Instant}};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, DeviceEventFilter, EventLoopBuilder, EventLoopProxy},
    window::{Fullscreen, WindowBuilder},
};
use wry::{NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder};

#[derive(Debug, Serialize, Deserialize)]
pub enum FromBrowser {
    Bookmark(Bookmark),
    Code { store: String, code: String },
    Error(String),
}

/// Launcher side: runs the browser and passes on what it reports.
pub fn run_child(args: &[String], mut on: impl FnMut(FromBrowser)) -> Result<()> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(std::env::current_exe()?).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let mut error = None;
    if let Some(out) = child.stdout.take() {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(FromBrowser::Error(e)) => error = Some(e),
                Ok(m) => on(m),
                Err(_) => {} // Libraries may print too.
            }
        }
    }
    let status = child.wait()?;
    match error {
        Some(e) => bail!(e),
        None if !status.success() => bail!("The browser closed unexpectedly"),
        None => Ok(()),
    }
}

fn report(m: &FromBrowser) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", serde_json::to_string(m).unwrap_or_default());
    let _ = out.flush();
}

/// A key from a remote or keyboard, before it reaches the page.
#[derive(Debug)]
pub enum KeyIn {
    Nav { nav: Nav, down: bool },
    Text(String),
    Backspace,
}

#[derive(Debug)]
pub enum Ev {
    Pad(PadFrame),
    Key(KeyIn),
    Title(String),
    Load { done: bool, url: String },
    Open(String),
    GogCode(String),
    EpicPage(String),
    Nearest(Nav, String),
    Editable(String),
    Bar(String),
    CheckFocus,
    Redraw,
}

/// How far the cursor moves when there is no link to jump to.
const STEP: f64 = 110.;

struct App {
    view: WebView,
    bar: WebView,
    sys: sys::Sys,
    proxy: EventLoopProxy<Ev>,
    st: State,
    sign_in: Option<Store>,
    title: String,
    url: String,
    loading: bool,
    note: Option<String>,
    pad_hints: bool,
    zoom: f64,
    cursor: (f64, f64),
    scroll: (f64, f64),
    last_pad: Instant,
    retried: bool,
}

pub fn run(url: Option<String>, sign_in: Option<Store>) {
    if let Err(e) = start(url, sign_in) {
        log::error!("{e:#}");
        report(&FromBrowser::Error(if cfg!(windows) {
            "The browser could not start. It needs Microsoft Edge WebView2, which Windows Update normally installs.".into()
        } else {
            "The browser could not start. Check that WebKitGTK 4.1 is installed.".into()
        }));
        std::process::exit(1);
    }
}

fn allowed(url: &str) -> bool {
    ["https:", "http:", "about:", "blob:", "data:"].iter().any(|s| url.starts_with(s))
}

fn start(url: Option<String>, sign_in: Option<Store>) -> Result<()> {
    let url = match sign_in {
        Some(Store::Epic) => epic::login_url(),
        Some(Store::Gog) => gog::login_url(),
        Some(Store::Steam) => bail!("Steam signs in with a QR code"),
        None => match url {
            Some(u) if u.starts_with("http://") || u.starts_with("https://") => u,
            _ => "https://duckduckgo.com".into(),
        },
    };
    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    // While a program listens for raw input, Windows does not call its keyboard hook,
    // which windows.rs relies on.
    event_loop.set_device_event_filter(DeviceEventFilter::Always);
    let proxy = event_loop.create_proxy();
    let mut wb = WindowBuilder::new().with_title("Couch Browser").with_decorations(false).with_background_color((11, 14, 20, 255));
    wb = if std::env::var_os("COUCH_WINDOWED").is_some() {
        wb.with_inner_size(tao::dpi::LogicalSize::new(1280., 720.))
    } else {
        // The size matters on minimal setups with no window manager to act on "fullscreen".
        if let Some(m) = event_loop.primary_monitor() {
            wb = wb.with_inner_size(m.size());
        }
        wb.with_fullscreen(Some(Fullscreen::Borderless(None)))
    };
    let window = wb.build(&event_loop)?;

    // Sign-ins start clean, so signing out and choosing another account works.
    let dir = match sign_in {
        Some(s) => {
            let d = data::dir().join(format!("web-signin-{}", s.id()));
            let _ = std::fs::remove_dir_all(&d);
            d
        }
        None => data::dir().join("web"),
    };
    let mut context = WebContext::new(Some(dir));
    let send = |f: fn(String) -> Ev| {
        let p = proxy.clone();
        move |s: String| drop(p.send_event(f(s)))
    };
    let (code, title, open) = (send(Ev::GogCode), send(Ev::Title), send(Ev::Open));
    let p = proxy.clone();
    let page = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(&url)
        .with_autoplay(true)
        .with_clipboard(true)
        .with_navigation_handler(move |u| {
            if sign_in == Some(Store::Gog)
                && let Some(c) = url::Url::parse(&u).ok().as_ref().and_then(gog::code_from_url)
            {
                code(c);
                return false;
            }
            allowed(&u)
        })
        // Pop-ups open in the same view: a second window would be stuck without a mouse.
        .with_new_window_req_handler(move |u, _| {
            open(u);
            NewWindowResponse::Deny
        })
        .with_document_title_changed_handler(title)
        .with_on_page_load_handler(move |e, url| {
            let _ = p.send_event(Ev::Load { done: matches!(e, PageLoadEvent::Finished), url });
        });
    let bar_msg = send(Ev::Bar);
    // Given its own folder: by default WebView2 would write next to the program.
    let mut bar_context = WebContext::new(Some(data::dir().join("web-bar")));
    let bar = WebViewBuilder::new_with_web_context(&mut bar_context)
        .with_html(include_str!("bar.html"))
        .with_focused(false)
        .with_background_color((11, 14, 20, 255))
        .with_ipc_handler(move |r| bar_msg(r.into_body()))
        .with_on_page_load_handler({
            let p = proxy.clone();
            move |_, _| drop(p.send_event(Ev::Redraw))
        });
    let (view, bar, sys) = sys::build(&window, page, bar, proxy.clone())?;

    let p = proxy.clone();
    std::thread::spawn(move || {
        let mut pad = Pad::new();
        loop {
            let f = pad.poll(false);
            let moving = curve(f.left) != (0., 0.) || curve(f.right) != (0., 0.);
            if (moving || !f.nav.is_empty()) && p.send_event(Ev::Pad(f)).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    });

    let mut app = App {
        view, bar, sys, proxy, st: State::new(), sign_in, title: String::new(), url, loading: true, note: None,
        pad_hints: false, zoom: 1., cursor: (0., 0.), scroll: (0., 0.), last_pad: Instant::now(), retried: false,
    };
    log::debug!("web views ready");
    app.layout();
    let (w, h) = app.sys.page_size();
    app.zoom = (h / 1080. * 1.25).clamp(0.5, 4.);
    let _ = app.view.zoom(app.zoom);
    app.move_to(w / 2., h / 2.);
    let _ = app.view.focus();

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        // These must live as long as the views.
        let _ = (&window, &context, &bar_context);
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested | WindowEvent::Destroyed, .. } => *flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::Resized(_), .. } => app.layout(),
            Event::UserEvent(e) => {
                if app.event(e) {
                    *flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    })
}

impl App {
    /// Returns true when the browser should close.
    fn event(&mut self, e: Ev) -> bool {
        // Typed text may be a password, so it stays out of the log.
        match &e {
            Ev::Pad(_) | Ev::Bar(_) | Ev::GogCode(_) | Ev::EpicPage(_) | Ev::Key(KeyIn::Text(_)) => {}
            e => log::debug!("{e:?}"),
        }
        match e {
            Ev::Pad(f) => {
                if !self.sys.in_front() {
                    return false;
                }
                self.pad_hints = true;
                self.sticks(&f);
                if f.nav.is_empty() {
                    return false;
                }
                for n in f.nav {
                    let c = self.st.nav(n);
                    if self.run(c) {
                        return true;
                    }
                }
            }
            Ev::Key(k) => {
                self.pad_hints = false;
                let cmds = match k {
                    KeyIn::Nav { nav: Nav::Select, down } => self.st.ok(down, Instant::now()),
                    KeyIn::Nav { nav, down: true } => self.st.nav(nav),
                    KeyIn::Nav { .. } => vec![],
                    KeyIn::Text(t) => self.st.typed(Out::Text(t)),
                    KeyIn::Backspace => self.st.typed(Out::Backspace),
                };
                if self.run(cmds) {
                    return true;
                }
            }
            Ev::Title(t) => self.title = t,
            Ev::Load { done, url } => {
                self.loading = !done;
                self.url = url;
                if done {
                    let _ = self.view.zoom(self.zoom);
                    let ours = url::Url::parse(&self.url).is_ok_and(|u| epic::is_redirect(&u));
                    if self.sign_in == Some(Store::Epic) && ours {
                        self.eval("document.body.innerText", Ev::EpicPage);
                    }
                }
            }
            Ev::Open(u) if allowed(&u) => drop(self.view.load_url(&u)),
            Ev::Open(_) => {}
            Ev::GogCode(code) => {
                report(&FromBrowser::Code { store: "gog".into(), code });
                return true;
            }
            Ev::EpicPage(json) => {
                let body: String = serde_json::from_str(&json).unwrap_or_default();
                if let Some(code) = epic::code_from_page(&body) {
                    report(&FromBrowser::Code { store: "epic".into(), code });
                    return true;
                }
                if self.retried {
                    self.note = Some("Epic did not complete the sign-in".into());
                } else {
                    self.retried = true;
                    let _ = self.view.load_url(&epic::login_url());
                }
            }
            Ev::Nearest(dir, r) => self.step(dir, &r),
            Ev::Editable(r) => {
                if r == "true" {
                    self.st.open_keyboard();
                }
            }
            Ev::Bar(m) => {
                #[derive(Deserialize)]
                #[serde(rename_all = "lowercase")]
                enum FromBar {
                    Item(usize),
                    Key((usize, usize)),
                }
                let cmds = match serde_json::from_str(&m) {
                    Ok(FromBar::Item(i)) => self.st.bar_item(i),
                    Ok(FromBar::Key((r, c))) => match self.st.osk.rows().get(r).and_then(|x| x.get(c)).cloned() {
                        Some(k) => {
                            (self.st.osk.row, self.st.osk.col) = (r, c);
                            let out = self.st.osk.press(k);
                            self.st.typed(out)
                        }
                        None => vec![],
                    },
                    Err(_) => vec![],
                };
                if self.run(cmds) {
                    return true;
                }
            }
            Ev::CheckFocus => self.eval(state::EDITABLE, Ev::Editable),
            Ev::Redraw => {}
        }
        self.layout();
        false
    }

    fn eval(&self, js: &str, f: impl Fn(String) -> Ev + Send + 'static) {
        let p = self.proxy.clone();
        let _ = self.view.evaluate_script_with_callback(js, move |r| drop(p.send_event(f(r))));
    }

    fn run(&mut self, cmds: Vec<Cmd>) -> bool {
        for c in cmds {
            match c {
                Cmd::Close => return true,
                Cmd::Back => {
                    if self.view.can_go_back().unwrap_or(false) {
                        let _ = self.view.go_back();
                    } else {
                        return true;
                    }
                }
                Cmd::Forward => drop(self.view.go_forward()),
                Cmd::Reload => drop(self.view.evaluate_script("location.reload()")),
                Cmd::Go(u) => drop(self.view.load_url(&u)),
                Cmd::Zoom(f) => {
                    self.zoom = (self.zoom * f).clamp(0.5, 5.);
                    let _ = self.view.zoom(self.zoom);
                }
                Cmd::Bookmark => {
                    let title = if self.title.is_empty() { self.url.clone() } else { self.title.clone() };
                    report(&FromBrowser::Bookmark(Bookmark { title, url: self.url.clone() }));
                    self.note = Some("Bookmarks updated".into());
                    self.st.mode = Mode::Page;
                    continue;
                }
                Cmd::Click => {
                    self.sys.click(&self.view, self.cursor);
                    // Gives the page a moment to move its focus.
                    let p = self.proxy.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(150));
                        p.send_event(Ev::CheckFocus)
                    });
                }
                Cmd::Type(t) => self.sys.text(&self.view, &t),
                Cmd::Backspace => self.sys.key(&self.view, false),
                Cmd::Enter => self.sys.key(&self.view, true),
                Cmd::Step(n) => {
                    let (dx, dy) = dir(n);
                    let (x, y) = (self.cursor.0 / self.zoom, self.cursor.1 / self.zoom);
                    self.eval(&format!("{}({x},{y},{dx},{dy})", state::NEAREST), move |r| Ev::Nearest(n, r));
                }
            }
            self.note = None;
        }
        false
    }

    /// `found` is `[x, y]`, `"frame"` or null; see `state::NEAREST`.
    fn step(&mut self, n: Nav, found: &str) {
        if let Ok((x, y)) = serde_json::from_str::<(f64, f64)>(found) {
            return self.move_to(x * self.zoom, y * self.zoom);
        }
        let ((dx, dy), (_, h)) = (dir(n), self.sys.page_size());
        let u = h / 1080.;
        let next = self.cursor.1 + dy * STEP * u;
        // Links inside an embedded frame cannot be seen from the page, so move freely there.
        let free = found.contains("frame") && (0. ..h).contains(&next);
        if dy != 0. && !free {
            self.sys.scroll(&self.view, self.cursor, (0., dy * 260. * u));
        } else {
            self.move_to(self.cursor.0 + dx * STEP * u, next);
        }
    }

    fn move_to(&mut self, x: f64, y: f64) {
        let (w, h) = self.sys.page_size();
        self.cursor = (x.clamp(1., (w - 2.).max(1.)), y.clamp(1., (h - 2.).max(1.)));
        self.sys.move_cursor(&self.view, self.cursor);
    }

    fn sticks(&mut self, f: &PadFrame) {
        let dt = self.last_pad.elapsed().as_secs_f64().min(0.03);
        self.last_pad = Instant::now();
        if self.st.mode != Mode::Page {
            return;
        }
        let u = self.sys.page_size().1 / 1080.;
        let (lx, ly) = curve(f.left);
        if (lx, ly) != (0., 0.) {
            let v = 1500. * u * dt;
            self.move_to(self.cursor.0 + lx as f64 * v, self.cursor.1 - ly as f64 * v);
        }
        let (rx, ry) = curve(f.right);
        self.scroll.0 += rx as f64 * 2400. * u * dt;
        self.scroll.1 -= ry as f64 * 2400. * u * dt;
        if self.scroll.0.abs().max(self.scroll.1.abs()) >= 12. {
            let s = std::mem::take(&mut self.scroll);
            self.sys.scroll(&self.view, self.cursor, s);
        }
    }

    /// Sizes the bar for what it shows, then redraws it.
    fn layout(&mut self) {
        let u = self.sys.window_size().1 / 1080.;
        let keys = matches!(self.st.mode, Mode::Keys | Mode::Address);
        self.sys.keep_keys(self.st.mode != Mode::Page, matches!(self.st.mode, Mode::Address));
        self.sys.layout(&self.view, &self.bar, u * if keys { 484. } else { 76. });
        let host = url::Url::parse(&self.url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
        let rows: Vec<Vec<_>> = self.st.osk.rows().iter().map(|r| r.iter().map(|k| serde_json::json!({
            "t": k.label(), "w": k.width(),
            "lit": (*k == Key::Shift && self.st.osk.shift) || (*k == Key::Symbols && self.st.osk.symbols),
        })).collect()).collect();
        let hints: &[(&str, &str)] = match (keys, self.pad_hints) {
            (true, true) => &[("A", "Type"), ("X", "Delete"), ("Start", "Done"), ("B", "Close")],
            (true, false) => &[("OK", "Type"), ("Back", "Close")],
            (false, true) => &[("A", "Click"), ("B", "Back"), ("X", "Address"), ("Y", "Keyboard"), ("Start", "Menu")],
            (false, false) => &[("OK", "Click"), ("Hold OK", "Menu"), ("Back", "Go back")],
        };
        let s = serde_json::json!({
            "unit": u, "mode": format!("{:?}", self.st.mode), "items": state::BAR, "bar": self.st.bar,
            "address": self.st.address, "title": self.title, "host": host, "loading": self.loading, "note": self.note,
            "rows": rows, "row": self.st.osk.row, "col": self.st.osk.col, "hints": hints,
        });
        let _ = self.bar.evaluate_script(&format!("window.render&&render({s})"));
    }
}

fn dir(n: Nav) -> (f64, f64) {
    match n {
        Nav::Up => (0., -1.),
        Nav::Down => (0., 1.),
        Nav::Left => (-1., 0.),
        _ => (1., 0.),
    }
}
