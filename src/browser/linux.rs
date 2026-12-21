//! Linux: WebKitGTK. Input is delivered to the page as real GTK events, which works
//! the same on X11 and Wayland and also reaches embedded frames.

use super::{Ev, KeyIn, state::PageKey};
use crate::input::{Nav, key_to_nav};
use anyhow::{Context, Result};
use gdk::ffi as g;
use gtk::{gdk, glib::translate::{FromGlibPtrFull, ToGlibPtr}, prelude::*};
use std::{cell::Cell, rc::Rc};
use tao::{event_loop::EventLoopProxy, platform::unix::WindowExtUnix, window::Window};
use webkit2gtk::WebViewExt;
use wry::{WebView, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

pub struct Sys {
    window: gtk::ApplicationWindow,
    bar_box: gtk::Box,
    page_box: gtk::Box,
    cursor: gtk::DrawingArea,
    bar_height: i32,
    keep: Rc<Cell<(bool, bool)>>,
}

pub fn build(window: &Window, page: WebViewBuilder, bar: WebViewBuilder, proxy: EventLoopProxy<Ev>) -> Result<(WebView, WebView, Sys)> {
    let vbox = window.default_vbox().context("no window layout")?;
    let overlay = gtk::Overlay::new();
    let page_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let bar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    overlay.add(&page_box);
    vbox.pack_start(&overlay, true, true, 0);
    vbox.pack_start(&bar_box, false, false, 0);

    let cursor = gtk::DrawingArea::new();
    cursor.set_size_request(48, 60);
    cursor.set_halign(gtk::Align::Start);
    cursor.set_valign(gtk::Align::Start);
    cursor.connect_draw(|w, c| {
        let s = w.allocated_width() as f64 / 24.;
        c.scale(s, s);
        for (i, (x, y)) in [(2., 2.), (2., 21.), (7., 16.5), (10.3, 24.), (13.8, 22.5), (10.6, 15.3), (17., 15.)].into_iter().enumerate() {
            if i == 0 { c.move_to(x, y) } else { c.line_to(x, y) }
        }
        c.close_path();
        c.set_source_rgb(1., 1., 1.);
        let _ = c.fill_preserve();
        c.set_source_rgb(0.04, 0.06, 0.1);
        c.set_line_width(1.6);
        let _ = c.stroke();
        gtk::glib::Propagation::Proceed
    });
    overlay.add_overlay(&cursor);
    overlay.set_overlay_pass_through(&cursor, true);

    let view = page.build_gtk(&page_box)?;
    let bar = bar.build_gtk(&bar_box)?;
    bar.webview().set_can_focus(false);
    vbox.show_all();
    for full in [true, false] {
        let proxy = proxy.clone();
        let tell = move |_: &webkit2gtk::WebView| {
            let _ = proxy.send_event(Ev::Full(full));
            false // lets WebKit carry on as usual
        };
        if full {
            view.webview().connect_enter_fullscreen(tell);
        } else {
            view.webview().connect_leave_fullscreen(tell);
        }
    }

    let keep = Rc::new(Cell::new((false, false)));
    let win = window.gtk_window().clone();
    let typing = Rc::new(Cell::new(false));
    for down in [true, false] {
        let (keep, typing, proxy) = (keep.clone(), typing.clone(), proxy.clone());
        // Runs before the page sees the key.
        let handler = move |_: &gtk::ApplicationWindow, e: &gdk::EventKey| {
            let swallow = on_key(e, down, keep.get(), &typing, &proxy);
            if swallow { gtk::glib::Propagation::Stop } else { gtk::glib::Propagation::Proceed }
        };
        if down {
            win.connect_key_press_event(handler);
        } else {
            win.connect_key_release_event(handler);
        }
    }
    Ok((view, bar, Sys { window: win, bar_box, page_box, cursor, bar_height: 0, keep }))
}

/// Returns whether to keep the key from the page.
fn on_key(e: &gdk::EventKey, down: bool, (keep, address): (bool, bool), typing: &Cell<bool>, proxy: &EventLoopProxy<Ev>) -> bool {
    let name = e.keyval().name().map(|n| n.to_lowercase()).unwrap_or_default();
    let name = match name.as_str() {
        "return" | "kp_enter" => "enter",
        "page_up" | "prior" => "pageup",
        "page_down" | "next" => "pagedown",
        "xf86back" => "back",
        "xf86select" => "select",
        n => n,
    };
    let send = |k| drop(proxy.send_event(Ev::Key(k)));
    let ctrl = e.state().intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::MOD1_MASK);
    if let Some(nav) = key_to_nav(name) {
        // While a real keyboard is typing in the page, only Escape and Menu belong to Couch.
        if !keep && typing.get() && !matches!(nav, Nav::Back | Nav::Menu) {
            return false;
        }
        if nav == Nav::Back && typing.get() && !keep {
            if !down {
                typing.set(false);
            }
            return true;
        }
        send(KeyIn::Nav { nav, down });
        return true;
    }
    let text = e.keyval().to_unicode().filter(|c| !c.is_control());
    if address {
        if down && !ctrl {
            match (name, text) {
                ("backspace", _) => send(KeyIn::Backspace),
                (_, Some(c)) => send(KeyIn::Text(c.into())),
                _ => {}
            }
        }
        return true;
    }
    if down && !ctrl && text.is_some() {
        typing.set(true);
    }
    false
}

impl Sys {
    pub fn in_front(&self) -> bool {
        self.window.is_active()
    }
    pub fn keep_keys(&self, keep: bool, address: bool) {
        self.keep.set((keep, address));
    }
    pub fn window_size(&self) -> (f64, f64) {
        let (w, h) = self.window.size();
        (w as f64, h as f64)
    }
    pub fn page_size(&self) -> (f64, f64) {
        let a = self.page_box.allocation();
        if a.height() > 1 {
            return (a.width() as f64, a.height() as f64);
        }
        let (w, h) = self.window_size();
        (w, h - self.bar_height as f64)
    }
    pub fn layout(&mut self, _: &WebView, _: &WebView, bar_height: f64) {
        let h = bar_height.round() as i32;
        if h != self.bar_height {
            self.bar_height = h;
            self.bar_box.set_size_request(-1, h);
            self.bar_box.set_visible(h > 0);
        }
        let s = (self.window_size().1 / 1080. * 34.).round() as i32;
        self.cursor.set_size_request(s, s * 26 / 24);
    }
    pub fn show_cursor(&self, show: bool) {
        self.cursor.set_visible(show);
    }
    pub fn move_cursor(&self, view: &WebView, (x, y): (f64, f64)) {
        self.cursor.set_margin_start(x as i32);
        self.cursor.set_margin_top(y as i32);
        self.pointer(view, (x, y), g::GDK_MOTION_NOTIFY, 0);
    }
    pub fn click(&self, view: &WebView, at: (f64, f64)) {
        view.webview().grab_focus();
        self.pointer(view, at, g::GDK_MOTION_NOTIFY, 0);
        self.pointer(view, at, g::GDK_BUTTON_PRESS, 0);
        self.pointer(view, at, g::GDK_BUTTON_RELEASE, g::GDK_BUTTON1_MASK);
    }

    fn pointer(&self, view: &WebView, (x, y): (f64, f64), kind: g::GdkEventType, state: g::GdkModifierType) {
        self.send(view, kind, |e, dev| {
            // SAFETY: `kind` decides which member of the event union is valid, and these match it.
            unsafe {
                if kind == g::GDK_MOTION_NOTIFY {
                    let m = &mut (*e).motion;
                    (m.x, m.y, m.x_root, m.y_root, m.state, m.device) = (x, y, x, y, state, dev);
                } else {
                    let b = &mut (*e).button;
                    (b.x, b.y, b.x_root, b.y_root, b.state, b.device, b.button) = (x, y, x, y, state, dev, 1);
                }
            }
        });
    }

    pub fn scroll(&self, view: &WebView, (x, y): (f64, f64), (dx, dy): (f64, f64)) {
        self.send(view, g::GDK_SCROLL, |e, dev| {
            // SAFETY: a GDK_SCROLL event holds the `scroll` member.
            unsafe {
                let s = &mut (*e).scroll;
                (s.x, s.y, s.x_root, s.y_root, s.device) = (x, y, x, y, dev);
                s.direction = g::GDK_SCROLL_SMOOTH;
                // WebKit moves about 40 pixels per unit.
                (s.delta_x, s.delta_y) = (dx / 40., dy / 40.);
            }
        });
    }

    pub fn text(&self, view: &WebView, t: &str) {
        for c in t.chars() {
            // SAFETY: a plain table lookup.
            self.keyval(view, unsafe { g::gdk_unicode_to_keyval(c as u32) });
        }
    }
    pub fn key(&self, view: &WebView, k: PageKey) {
        let v = match k {
            PageKey::Enter => g::GDK_KEY_Return,
            PageKey::Backspace => g::GDK_KEY_BackSpace,
            PageKey::Escape => g::GDK_KEY_Escape,
            PageKey::Up => g::GDK_KEY_Up,
            PageKey::Down => g::GDK_KEY_Down,
            PageKey::Left => g::GDK_KEY_Left,
            PageKey::Right => g::GDK_KEY_Right,
        };
        self.keyval(view, v as u32);
    }

    fn keyval(&self, view: &WebView, keyval: u32) {
        let code = gdk::Display::default()
            .and_then(|d| gdk::Keymap::for_display(&d))
            .and_then(|k| k.entries_for_keyval(keyval).first().map(|k| k.keycode()))
            .unwrap_or(0);
        for kind in [g::GDK_KEY_PRESS, g::GDK_KEY_RELEASE] {
            self.send(view, kind, |e, _| {
                // SAFETY: key events hold the `key` member.
                unsafe {
                    let k = &mut (*e).key;
                    (k.keyval, k.hardware_keycode) = (keyval, code as u16);
                }
            });
        }
    }

    fn send(&self, view: &WebView, kind: g::GdkEventType, fill: impl FnOnce(*mut g::GdkEvent, *mut g::GdkDevice)) {
        let w = view.webview();
        let (Some(win), Some(seat)) = (w.window(), gdk::Display::default().and_then(|d| d.default_seat())) else { return };
        let key = kind == g::GDK_KEY_PRESS || kind == g::GDK_KEY_RELEASE;
        let Some(dev) = (if key { seat.keyboard() } else { seat.pointer() }) else { return };
        // SAFETY: gdk_event_new returns a zeroed event of this kind. The event owns one
        // reference to its window and device, taken here and released when `ev` is dropped.
        let ev: gdk::Event = unsafe {
            let e = g::gdk_event_new(kind);
            let window: *mut g::GdkWindow = win.to_glib_full();
            (*e).any.window = window;
            (*e).any.send_event = 1;
            let device: *mut g::GdkDevice = dev.to_glib_none().0;
            g::gdk_event_set_device(e, device);
            fill(e, device);
            gdk::Event::from_glib_full(e)
        };
        w.event(&ev);
    }
}
