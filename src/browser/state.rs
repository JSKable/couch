//! What each button does in the browser, with no windowing code.

use crate::{core::to_url, input::Nav, osk::{Osk, Out}};
use std::time::{Duration, Instant};

pub const BAR: [&str; 9] =
    ["Back", "Forward", "Reload", "Address", "Keyboard", "Bookmark", "Zoom out", "Zoom in", "Close browser"];

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Jump to the nearest link in a direction, or scroll.
    Step(Nav),
    Click,
    Type(String),
    Backspace,
    Enter,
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
    pub mode: Mode,
    pub bar: usize,
    pub osk: Osk,
    pub address: String,
    /// A physical keyboard is typing into the page, so arrows and Enter belong to the page.
    pub typing: bool,
    ok_down: Option<(Instant, bool)>,
}

pub const HOLD: Duration = Duration::from_millis(600);

impl State {
    pub fn new() -> Self {
        State { mode: Mode::Page, bar: 0, osk: Osk::new(), address: String::new(), typing: false, ok_down: None }
    }

    fn open(&mut self, m: Mode) {
        self.mode = m;
        self.typing = false;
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
            Mode::Page => match n {
                Nav::Up | Nav::Down | Nav::Left | Nav::Right => return vec![Cmd::Step(n)],
                Nav::Select => return vec![Cmd::Click],
                Nav::Back => return vec![Cmd::Back],
                Nav::Prev => return vec![Cmd::Back],
                Nav::Next => return vec![Cmd::Forward],
                Nav::X => self.open(Mode::Address),
                Nav::Y => self.open(Mode::Keys),
                Nav::Menu | Nav::View => self.open(Mode::Bar),
            },
            Mode::Bar => match n {
                Nav::Left => self.bar = (self.bar + BAR.len() - 1) % BAR.len(),
                Nav::Right => self.bar = (self.bar + 1) % BAR.len(),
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
        self.bar = i;
        match i {
            0 => vec![Cmd::Back],
            1 => vec![Cmd::Forward],
            2 => vec![Cmd::Reload],
            3 => {
                self.open(Mode::Address);
                vec![]
            }
            4 => {
                self.open(Mode::Keys);
                vec![]
            }
            5 => vec![Cmd::Bookmark],
            6 => vec![Cmd::Zoom(1. / 1.15)],
            7 => vec![Cmd::Zoom(1.15)],
            _ => vec![Cmd::Close],
        }
    }

    pub fn typed(&mut self, out: Out) -> Vec<Cmd> {
        let address = self.mode == Mode::Address;
        match out {
            Out::Text(t) if address => self.address.push_str(&t),
            Out::Text(t) => return vec![Cmd::Type(t)],
            Out::Backspace if address => drop(self.address.pop()),
            Out::Backspace => return vec![Cmd::Backspace],
            Out::Cancel => self.mode = Mode::Page,
            Out::Done => {
                self.mode = Mode::Page;
                return if address { to_url(&self.address).map(Cmd::Go).into_iter().collect() } else { vec![Cmd::Enter] };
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

    #[test]
    fn address_entry() {
        let mut s = State::new();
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
        let mut s = State::new();
        s.nav(Nav::Y);
        assert_eq!(s.nav(Nav::Select), [Cmd::Type("q".into())]);
        assert_eq!(s.nav(Nav::X), [Cmd::Backspace]);
        assert_eq!(s.nav(Nav::Menu), [Cmd::Enter]);
        s.nav(Nav::Y);
        assert_eq!(s.nav(Nav::Back), []);
        assert_eq!(s.mode, Mode::Page);
    }

    #[test]
    fn short_and_long_ok() {
        let (mut s, t) = (State::new(), Instant::now());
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
        let mut s = State::new();
        s.nav(Nav::Menu);
        s.nav(Nav::Left);
        assert_eq!(s.nav(Nav::Select), [Cmd::Close]);
    }
}
