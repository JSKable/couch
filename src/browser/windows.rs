//! Windows: WebView2. The real mouse pointer and keyboard are driven with SendInput,
//! so pages and embedded frames see ordinary input.

use super::{Ev, KeyIn, state::PageKey};
use crate::input::Nav;
use anyhow::Result;
use std::{cell::RefCell, mem::size_of};
use tao::{dpi::{LogicalPosition, LogicalSize}, event_loop::EventLoopProxy, platform::windows::WindowExtWindows, window::Window};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use webview2_com::ContainsFullScreenElementChangedEventHandler;
use wry::{Rect, WebView, WebViewBuilder, WebViewExtWindows};

pub struct Sys {
    hwnd: HWND,
    scale: f64,
    bar_height: f64,
    size: (f64, f64),
    hook: HHOOK,
}

/// Marks the key presses that Couch sends.
const OURS: usize = 0x436f_7563;

struct Hook {
    hwnd: HWND,
    proxy: EventLoopProxy<Ev>,
    keep: bool,
    address: bool,
    typing: bool,
}

thread_local! {
    // The hook runs on the thread that installed it, inside its message loop.
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

pub fn build(window: &Window, page: WebViewBuilder, bar: WebViewBuilder, proxy: EventLoopProxy<Ev>) -> Result<(WebView, WebView, Sys)> {
    let view = page.build_as_child(window)?;
    let bar = bar.build_as_child(window)?;
    let hwnd = HWND(window.hwnd() as _);
    let tell = proxy.clone();
    let changed = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |v, _| {
        if let Some(v) = v {
            let mut full = Default::default();
            // SAFETY: `full` is valid for writing.
            unsafe { v.ContainsFullScreenElement(&mut full)? };
            let _ = tell.send_event(Ev::Full(full.as_bool()));
        }
        Ok(())
    }));
    // SAFETY: the token is only needed to stop listening, which never happens.
    unsafe { view.webview().add_ContainsFullScreenElementChanged(&changed, &mut 0)? };
    HOOK.set(Some(Hook { hwnd, proxy, keep: false, address: false, typing: false }));
    // SAFETY: `hook` matches the signature Windows expects and lives as long as the program.
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(GetModuleHandleW(None)?.into()), 0)? };
    Ok((view, bar, Sys { hwnd, scale: window.scale_factor(), bar_height: 0., size: (0., 0.), hook }))
}

impl Drop for Sys {
    fn drop(&mut self) {
        // SAFETY: the handle came from SetWindowsHookExW and is released once.
        let _ = unsafe { UnhookWindowsHookEx(self.hook) };
    }
}

unsafe extern "system" fn hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `l` points to a KBDLLHOOKSTRUCT for the length of the call.
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        // Keys Couch itself sends to the page must pass. Other software keys count as
        // normal input, because phone remote apps send those.
        let ours = k.dwExtraInfo == OURS;
        let swallow = !ours
            && HOOK.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.as_mut().map(|h| h.key(k, down)))).unwrap_or(false);
        if swallow {
            return LRESULT(1);
        }
    }
    // SAFETY: passes the arguments on unchanged, as hooks must.
    unsafe { CallNextHookEx(None, code, w, l) }
}

impl Hook {
    /// Returns whether to keep the key from the page.
    fn key(&mut self, k: &KBDLLHOOKSTRUCT, down: bool) -> bool {
        // SAFETY: neither call has preconditions.
        let (front, held) = unsafe { (GetForegroundWindow(), |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0) };
        if front != self.hwnd || held(VK_CONTROL) || held(VK_MENU) || held(VK_LWIN) || held(VK_RWIN) {
            return false;
        }
        let vk = VIRTUAL_KEY(k.vkCode as u16);
        let nav = match vk {
            VK_UP => Some(Nav::Up),
            VK_DOWN => Some(Nav::Down),
            VK_LEFT => Some(Nav::Left),
            VK_RIGHT => Some(Nav::Right),
            VK_RETURN | VK_SELECT => Some(Nav::Select),
            VK_ESCAPE | VK_BROWSER_BACK => Some(Nav::Back),
            VK_PRIOR => Some(Nav::Prev),
            VK_NEXT => Some(Nav::Next),
            VK_APPS | VK_F10 => Some(Nav::Menu),
            _ => None,
        };
        if let Some(nav) = nav {
            if !self.keep && self.typing {
                if nav == Nav::Back {
                    self.typing = down;
                    return true;
                }
                if nav != Nav::Menu {
                    return false;
                }
            }
            let _ = self.proxy.send_event(Ev::Key(KeyIn::Nav { nav, down }));
            return true;
        }
        let text = char_of(vk, k.scanCode, held(VK_SHIFT));
        if self.address {
            if down {
                let send = |k| drop(self.proxy.send_event(Ev::Key(k)));
                match text {
                    _ if vk == VK_BACK => send(KeyIn::Backspace),
                    Some(t) => send(KeyIn::Text(t)),
                    None => return false,
                }
            }
            return true;
        }
        if down && text.is_some() {
            self.typing = true;
        }
        false
    }
}

fn char_of(vk: VIRTUAL_KEY, scan: u32, shift: bool) -> Option<String> {
    let mut keys = [0u8; 256];
    if shift {
        keys[VK_SHIFT.0 as usize] = 0x80;
    }
    let mut buf = [0u16; 8];
    // SAFETY: both buffers are valid. Flag 4 leaves the keyboard's dead-key state alone.
    let n = unsafe { ToUnicode(vk.0 as u32, scan, Some(&keys), &mut buf, 4) };
    let s = String::from_utf16(buf.get(..usize::try_from(n).ok()?)?).ok()?;
    (!s.is_empty() && !s.chars().any(char::is_control)).then_some(s)
}

fn send(inputs: &[INPUT]) {
    // SAFETY: the slice is valid and the size is that of its elements.
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, mouseData: data as u32, ..Default::default() } } }
}

fn key(vk: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: unit, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } } }
}

impl Sys {
    pub fn in_front(&self) -> bool {
        // SAFETY: no preconditions.
        unsafe { GetForegroundWindow() == self.hwnd }
    }
    pub fn keep_keys(&self, keep: bool, address: bool) {
        HOOK.with_borrow_mut(|h| {
            if let Some(h) = h {
                h.keep = keep;
                h.address = address;
            }
        });
    }
    pub fn window_size(&self) -> (f64, f64) {
        let mut r = RECT::default();
        // SAFETY: `r` is valid for writing.
        let _ = unsafe { GetClientRect(self.hwnd, &mut r) };
        (r.right as f64 / self.scale, r.bottom as f64 / self.scale)
    }
    pub fn page_size(&self) -> (f64, f64) {
        let (w, h) = self.window_size();
        (w, h - self.bar_height)
    }
    pub fn layout(&mut self, view: &WebView, bar: &WebView, bar_height: f64) {
        let (w, h) = self.window_size();
        if (w, h) == self.size && bar_height == self.bar_height {
            return;
        }
        (self.size, self.bar_height) = ((w, h), bar_height);
        let rect = |y: f64, h: f64| Rect { position: LogicalPosition::new(0., y).into(), size: LogicalSize::new(w, h).into() };
        let _ = view.set_bounds(rect(0., h - bar_height));
        let _ = bar.set_bounds(rect(h - bar_height, bar_height));
    }
    /// The system pointer is used, and pages hide it over video themselves.
    pub fn show_cursor(&self, _: bool) {}
    pub fn move_cursor(&self, _: &WebView, (x, y): (f64, f64)) {
        let mut p = POINT { x: (x * self.scale) as i32, y: (y * self.scale) as i32 };
        // SAFETY: `p` is valid for reading and writing.
        unsafe {
            if ClientToScreen(self.hwnd, &mut p).as_bool() {
                let _ = SetCursorPos(p.x, p.y);
            }
        }
    }
    pub fn click(&self, view: &WebView, at: (f64, f64)) {
        self.move_cursor(view, at);
        send(&[mouse(MOUSEEVENTF_LEFTDOWN, 0), mouse(MOUSEEVENTF_LEFTUP, 0)]);
    }
    pub fn scroll(&self, view: &WebView, at: (f64, f64), (dx, dy): (f64, f64)) {
        self.move_cursor(view, at);
        // One wheel notch is 120 units and about 100 pixels.
        if dy != 0. {
            send(&[mouse(MOUSEEVENTF_WHEEL, (-dy * 1.2) as i32)]);
        }
        if dx != 0. {
            send(&[mouse(MOUSEEVENTF_HWHEEL, (dx * 1.2) as i32)]);
        }
    }
    pub fn text(&self, view: &WebView, t: &str) {
        let _ = view.focus();
        for u in t.encode_utf16() {
            send(&[key(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE), key(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]);
        }
    }
    pub fn key(&self, view: &WebView, k: PageKey) {
        let _ = view.focus();
        let (vk, flags) = match k {
            PageKey::Enter => (VK_RETURN, KEYBD_EVENT_FLAGS(0)),
            PageKey::Backspace => (VK_BACK, KEYBD_EVENT_FLAGS(0)),
            PageKey::Escape => (VK_ESCAPE, KEYBD_EVENT_FLAGS(0)),
            PageKey::Up => (VK_UP, KEYEVENTF_EXTENDEDKEY),
            PageKey::Down => (VK_DOWN, KEYEVENTF_EXTENDEDKEY),
            PageKey::Left => (VK_LEFT, KEYEVENTF_EXTENDEDKEY),
            PageKey::Right => (VK_RIGHT, KEYEVENTF_EXTENDEDKEY),
        };
        send(&[key(vk, 0, flags), key(vk, 0, flags | KEYEVENTF_KEYUP)]);
    }
}
