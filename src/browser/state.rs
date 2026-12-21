//! What each button does in the browser, with no windowing code.

use crate::{core::to_url, data::Controls, input::Nav, osk::{Osk, Out}};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Back,
    Forward,
    Reload,
    Address,
    Keyboard,
    Bookmark,
    ZoomOut,
    ZoomIn,
    Controls,
    Close,
}

/// A key pressed in the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKey {
    Enter,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Jump to the nearest link in a direction, or scroll.
    Step(Nav),
    Click,
    Type(String),
    Press(PageKey),
    Go(String),
    Back,
    Forward,
    Reload,
    Bookmark,
    Zoom(f64),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Page,
    Bar,
    /// Keyboard typing into the page.
    Keys,
    /// Keyboard typing into the address field.
    Address,
}

pub struct State {
    /// A web app rather than the general browser: no address and no bookmarks.
    pub app: bool,
    pub controls: Controls,
    pub mode: Mode,
    pub bar: usize,
    pub osk: Osk,
    pub address: String,
    ok_down: Option<(Instant, bool)>,
}

pub const HOLD: Duration = Duration::from_millis(600);

impl State {
    pub fn new(app: bool, controls: Controls) -> Self {
        State { app, controls, mode: Mode::Page, bar: 0, osk: Osk::new(), address: String::new(), ok_down: None }
    }

    pub fn items(&self) -> Vec<Item> {
        use Item::*;
        let all = [Back, Forward, Reload, Address, Keyboard, Bookmark, ZoomOut, ZoomIn, Controls, Close];
        all.into_iter().filter(|i| !(self.app && matches!(i, Address | Bookmark))).collect()
    }

    pub fn labels(&self) -> Vec<String> {
        let name = |i: Item| match i {
            Item::ZoomOut => "Zoom out".into(),
            Item::ZoomIn => "Zoom in".into(),
            Item::Controls => format!("Controls: {}", self.controls.name()),
            i => format!("{i:?}"),
        };
        self.items().into_iter().map(name).collect()
    }

    /// Input from a controller, which some pages read by themselves.
    pub fn pad(&mut self, n: Nav) -> Vec<Cmd> {
        if self.controls == Controls::Pad && self.mode == Mode::Page { vec![] } else { self.nav(n) }
    }

    fn open(&mut self, m: Mode) {
        self.mode = m;
        self.osk = Osk::new();
        self.address.clear();
    }

    pub fn open_keyboard(&mut self) {
        if self.mode == Mode::Page {
            self.open(Mode::Keys);
        }
    }

    pub fn nav(&mut self, n: Nav) -> Vec<Cmd> {
        match self.mode {
            // A remote still sends keys while the page reads the controller.
            Mode::Page if self.controls != Controls::Pointer => match n {
                Nav::Up => return vec![Cmd::Press(PageKey::Up)],
                Nav::Down => return vec![Cmd::Press(PageKey::Down)],
                Nav::Left => return vec![Cmd::Press(PageKey::Left)],
                Nav::Right => return vec![Cmd::Press(PageKey::Right)],
                Nav::Select => return vec![Cmd::Press(PageKey::Enter)],
                Nav::Back => return vec![Cmd::Press(PageKey::Escape)],
                Nav::Y => self.open(Mode::Keys),
                Nav::Menu | Nav::View => self.open(Mode::Bar),
                Nav::X | Nav::Prev | Nav::Next => {}
            },
            Mode::Page => match n {
                Nav::Up | Nav::Down | Nav::Left | Nav::Right => return vec![Cmd::Step(n)],
                Nav::Select => return vec![Cmd::Click],
                Nav::Back => return vec![Cmd::Back],
                Nav::Prev => return vec![Cmd::Back],
                Nav::Next => return vec![Cmd::Forward],
                Nav::X if self.app => {}
                Nav::X => self.open(Mode::Address),
                Nav::Y => self.open(Mode::Keys),
                Nav::Menu | Nav::View => self.open(Mode::Bar),
            },
            Mode::Bar => match n {
                Nav::Left => self.bar = (self.bar + self.items().len() - 1) % self.items().len(),
                Nav::Right => self.bar = (self.bar + 1) % self.items().len(),
                Nav::Select => return self.bar_item(self.bar),
                Nav::Up | Nav::Back | Nav::Menu | Nav::View => self.mode = Mode::Page,
                _ => {}
            },
            Mode::Keys | Mode::Address => {
                let out = self.osk.nav(n);
                return self.typed(out);
            }
        }
        vec![]
    }

    pub fn bar_item(&mut self, i: usize) -> Vec<Cmd> {
        let Some(item) = self.items().get(i).copied() else { return vec![] };
        self.bar = i;
        match item {
            Item::Back => vec![Cmd::Back],
            Item::Forward => vec![Cmd::Forward],
            Item::Reload => vec![Cmd::Reload],
            Item::Address => {
                self.open(Mode::Address);
                vec![]
            }
            Item::Keyboard => {
                self.open(Mode::Keys);
                vec![]
            }
            Item::Bookmark => vec![Cmd::Bookmark],
            Item::ZoomOut => vec![Cmd::Zoom(1. / 1.15)],
            Item::ZoomIn => vec![Cmd::Zoom(1.15)],
            Item::Controls => {
                self.controls = self.controls.next();
                vec![]
            }
            Item::Close => vec![Cmd::Close],
        }
    }

    /// A real mouse pressed a key of the on-screen keyboard.
    pub fn key_at(&mut self, row: usize, col: usize) -> Vec<Cmd> {
        let Some(k) = self.osk.rows().get(row).and_then(|r| r.get(col)).cloned() else { return vec![] };
        (self.osk.row, self.osk.col) = (row, col);
        let out = self.osk.press(k);
        self.typed(out)
    }

    pub fn typed(&mut self, out: Out) -> Vec<Cmd> {
        let address = self.mode == Mode::Address;
        match out {
            Out::Text(t) if address => self.address.push_str(&t),
            Out::Text(t) => return vec![Cmd::Type(t)],
            Out::Backspace if address => drop(self.address.pop()),
            Out::Backspace => return vec![Cmd::Press(PageKey::Backspace)],
            Out::Cancel => self.mode = Mode::Page,
            Out::Done => {
                self.mode = Mode::Page;
                return if address { to_url(&self.address).map(Cmd::Go).into_iter().collect() } else { vec![Cmd::Press(PageKey::Enter)] };
            }
            Out::None => {}
        }
        vec![]
    }

    /// OK on a remote: a short press clicks, a long press opens the menu bar, because
    /// many remotes have no menu key.
    pub fn ok(&mut self, down: bool, now: Instant) -> Vec<Cmd> {
        match (down, self.ok_down) {
            (true, None) => {
                self.ok_down = Some((now, self.mode == Mode::Page));
                if self.mode != Mode::Page {
                    return self.nav(Nav::Select);
                }
            }
            (true, Some((since, true))) if now - since >= HOLD => {
                self.ok_down = Some((since, false));
                return self.nav(Nav::Menu);
            }
            (false, Some((since, pending))) => {
                self.ok_down = None;
                if pending {
                    return self.nav(if now - since >= HOLD { Nav::Menu } else { Nav::Select });
                }
            }
            _ => {}
        }
        vec![]
    }
}

/// Finds the best link in a direction. Returns `[x, y]`, `"frame"` when
/// inside an embedded frame, or null when there is nothing that way.
pub const NEAREST: &str = r#"(function(x,y,dx,dy){
  const here=document.elementFromPoint(x,y);
  if(here&&here.tagName==='IFRAME')return 'frame';
  const W=innerWidth,H=innerHeight;let best=null,score=1e9;
  // Once the page cannot scroll further that way, even links far to the side will do.
  const S=document.scrollingElement||document.documentElement;
  const end=dx||(dy<0?S.scrollTop<=0:S.scrollTop+H>=S.scrollHeight-2);
  const q='a[href],button,input:not([type=hidden]),select,textarea,summary,video,iframe,[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],[role=option],[tabindex]:not([tabindex="-1"]),[contenteditable=true]';
  for(const e of document.querySelectorAll(q)){
    const r=e.getBoundingClientRect();
    if(r.width<4||r.height<4)continue;
    const l=Math.max(r.left,0),t=Math.max(r.top,0),R=Math.min(r.right,W),b=Math.min(r.bottom,H);
    if(R-l<4||b-t<4)continue;
    const cx=(l+R)/2,cy=(t+b)/2,p=(cx-x)*dx+(cy-y)*dy;
    if(p<8||e===here||(here&&e.contains(here)))continue;
    // Sideways gap to the element's nearest edge, so wide items are not passed over.
    const o=dx?Math.max(t-y,y-b,0):Math.max(l-x,x-R,0);
    if(!end&&o>p*2.5+40)continue;
    const s=p+o*2.2+Math.abs((cx-x)*dy+(cy-y)*dx)*.1;
    if(s>=score)continue;
    const top=document.elementFromPoint(cx,cy);
    if(!top||!(e.contains(top)||top.contains(e)))continue;
    best=[cx,cy];score=s;
  }
  return best;
})"#;

/// Whether the focused element takes text, so the keyboard can open by itself.
pub const EDITABLE: &str = r#"(function(){
  const e=document.activeElement;if(!e)return false;
  if(e.isContentEditable||e.tagName==='TEXTAREA')return !e.readOnly;
  return e.tagName==='INPUT'&&!e.readOnly&&!e.disabled&&
    !['button','submit','checkbox','radio','range','file','image','reset','color','hidden'].includes(e.type);
})()"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn web() -> State {
        State::new(false, Controls::Pointer)
    }

    #[test]
    fn address_entry() {
        let mut s = web();
        s.nav(Nav::X);
        assert_eq!(s.mode, Mode::Address);
        for c in "gog.com".chars() {
            assert_eq!(s.typed(Out::Text(c.into())), []);
        }
        assert_eq!(s.nav(Nav::Menu), [Cmd::Go("https://gog.com/".into())]);
        assert_eq!(s.mode, Mode::Page);
    }

    #[test]
    fn keyboard_types_into_page() {
        let mut s = web();
        s.nav(Nav::Y);
        assert_eq!(s.nav(Nav::Select), [Cmd::Type("q".into())]);
        assert_eq!(s.nav(Nav::X), [Cmd::Press(PageKey::Backspace)]);
        assert_eq!(s.nav(Nav::Menu), [Cmd::Press(PageKey::Enter)]);
        s.nav(Nav::Y);
        assert_eq!(s.nav(Nav::Back), []);
        assert_eq!(s.mode, Mode::Page);
    }

    #[test]
    fn short_and_long_ok() {
        let (mut s, t) = (web(), Instant::now());
        assert_eq!(s.ok(true, t), []);
        assert_eq!(s.ok(false, t + Duration::from_millis(90)), [Cmd::Click]);
        // Held on a remote that repeats: opens once, and letting go does nothing more.
        s.ok(true, t);
        s.ok(true, t + Duration::from_millis(300));
        s.ok(true, t + Duration::from_millis(700));
        assert_eq!(s.mode, Mode::Bar);
        s.ok(true, t + Duration::from_millis(800));
        assert_eq!((s.ok(false, t + Duration::from_millis(900)), s.mode), (vec![], Mode::Bar));
        // The next press picks the highlighted item.
        assert_eq!(s.ok(true, t + Duration::from_secs(2)), [Cmd::Back]);
        s.ok(false, t + Duration::from_secs(2));
        // Held on a remote that does not repeat.
        s.mode = Mode::Page;
        s.ok(true, t);
        s.ok(false, t + Duration::from_secs(1));
        assert_eq!(s.mode, Mode::Bar);
    }

    #[test]
    fn bar_reaches_close() {
        let mut s = web();
        s.nav(Nav::Menu);
        s.nav(Nav::Left);
        assert_eq!(s.nav(Nav::Select), [Cmd::Close]);
    }

    #[test]
    fn apps_send_keys_and_can_always_be_left() {
        let mut s = State::new(true, Controls::Keys);
        assert_eq!(s.nav(Nav::Up), [Cmd::Press(PageKey::Up)]);
        assert_eq!(s.nav(Nav::Back), [Cmd::Press(PageKey::Escape)]);
        assert!(!s.items().contains(&Item::Address));
        for c in Controls::ALL {
            let (mut s, t) = (State::new(true, c), Instant::now());
            s.ok(true, t);
            s.ok(false, t + HOLD);
            s.nav(Nav::Left);
            assert_eq!(s.pad(Nav::Select), [Cmd::Close], "{c:?}");
        }
    }

    #[test]
    fn games_get_the_controller_to_themselves() {
        let mut s = State::new(true, Controls::Pad);
        assert_eq!((s.pad(Nav::Select), s.pad(Nav::Menu), s.mode), (vec![], vec![], Mode::Page));
    }
}
