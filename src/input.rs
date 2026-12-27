//! Turns controllers, TV remotes and keyboards into one small set of actions.

use gilrs::{Axis, Button, EventType, Gilrs};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    /// A, or OK on a remote.
    Select,
    /// B, or Back on a remote.
    Back,
    X,
    Y,
    /// LB / RB, or Page Up / Page Down (channel keys on many remotes).
    Prev,
    Next,
    /// Start, or the Menu key.
    Menu,
    /// View / Select.
    View,
}

/// Maps a gpui key name. Remotes (USB, Bluetooth, CEC) show up as keyboards.
pub fn key_to_nav(key: &str) -> Option<Nav> {
    Some(match key {
        "up" => Nav::Up,
        "down" => Nav::Down,
        "left" => Nav::Left,
        "right" => Nav::Right,
        "enter" | "select" => Nav::Select,
        "escape" | "back" => Nav::Back,
        "pageup" => Nav::Prev,
        "pagedown" => Nav::Next,
        "menu" | "f10" => Nav::Menu,
        _ => return None,
    })
}

pub fn button_to_nav(b: Button) -> Option<Nav> {
    Some(match b {
        Button::DPadUp => Nav::Up,
        Button::DPadDown => Nav::Down,
        Button::DPadLeft => Nav::Left,
        Button::DPadRight => Nav::Right,
        Button::South => Nav::Select,
        Button::East => Nav::Back,
        Button::West => Nav::X,
        Button::North => Nav::Y,
        Button::LeftTrigger => Nav::Prev,
        Button::RightTrigger => Nav::Next,
        Button::Start => Nav::Menu,
        Button::Select => Nav::View,
        _ => return None,
    })
}

const PRESS: f32 = 0.6;
const RELEASE: f32 = 0.4;

/// Direction a stick points in, with hysteresis so it does not flicker at the edge.
pub fn stick_dir(x: f32, y: f32, held: Option<Nav>) -> Option<Nav> {
    let limit = if held.is_some() { RELEASE } else { PRESS };
    if x.abs().max(y.abs()) < limit {
        return None;
    }
    Some(match (x.abs() > y.abs(), x > 0., y > 0.) {
        (true, true, _) => Nav::Right,
        (true, false, _) => Nav::Left,
        (false, _, true) => Nav::Up,
        (false, _, false) => Nav::Down,
    })
}

/// Repeats a held direction: a pause first, then a steady rate that speeds up for long lists.
#[derive(Default)]
pub struct Repeat {
    /// The direction, when it repeats next, and how often it has.
    held: Option<(Nav, Instant, u32)>,
}

impl Repeat {
    pub const DELAY: Duration = Duration::from_millis(380);
    pub const RATE: Duration = Duration::from_millis(105);
    pub const FAST: Duration = Duration::from_millis(55);
    /// Repeats before going faster, a bit over a second.
    pub const SLOW: u32 = 10;

    pub fn update(&mut self, dir: Option<Nav>, now: Instant) -> Option<Nav> {
        match (dir, self.held) {
            (None, _) => {
                self.held = None;
                None
            }
            (Some(d), Some((h, next, n))) if h == d => {
                if now < next {
                    return None;
                }
                self.held = Some((d, now + if n < Self::SLOW { Self::RATE } else { Self::FAST }, n + 1));
                Some(d)
            }
            (Some(d), _) => {
                self.held = Some((d, now + Self::DELAY, 0));
                Some(d)
            }
        }
    }
}

/// All connected controllers, merged into one.
pub struct Pad {
    gilrs: Option<Gilrs>,
    dpad: Vec<Nav>,
    stick: Option<Nav>,
    repeat: Repeat,
    /// When Start went down, until its long press has been reported.
    start: Option<Instant>,
    #[cfg(windows)]
    guide: Guide,
}

#[derive(Default, Debug)]
pub struct PadFrame {
    pub nav: Vec<Nav>,
    pub left: (f32, f32),
    pub right: (f32, f32),
    /// Start has just been held for a second.
    pub start_held: bool,
    /// A was let go.
    pub select_up: bool,
    /// The Xbox button was pressed.
    pub guide: bool,
}

/// The Xbox button on Windows. Only a call that Microsoft does not document reports it, and gilrs does not make that call.
#[cfg(windows)]
struct Guide {
    xinput: Option<rusty_xinput::XInputHandle>,
    down: [bool; 4],
    /// Asking about a controller that is not there is slow, so that happens rarely.
    next: [Instant; 4],
}

#[cfg(windows)]
impl Guide {
    fn new() -> Self {
        let xinput = rusty_xinput::XInputHandle::load_default().inspect_err(|e| log::warn!("no Xbox button: {e:?}")).ok();
        Guide { xinput, down: [false; 4], next: [Instant::now(); 4] }
    }

    /// Whether the button has just gone down on any controller.
    fn pressed(&mut self) -> bool {
        let (Some(x), now) = (&self.xinput, Instant::now()) else { return false };
        let mut new = false;
        for i in 0..4 {
            if now < self.next[i] {
                continue;
            }
            let down = match x.get_state_ex(i as u32) {
                Ok(s) => s.guide_button(),
                Err(_) => {
                    self.next[i] = now + Duration::from_secs(2);
                    false
                }
            };
            new |= down && !self.down[i];
            self.down[i] = down;
        }
        new
    }
}

const START_HOLD: Duration = Duration::from_millis(1000);

impl Pad {
    pub fn new() -> Self {
        let gilrs = Gilrs::new()
            .inspect_err(|e| log::warn!("controllers unavailable: {e}"))
            .ok();
        Pad { gilrs, dpad: vec![], stick: None, repeat: Repeat::default(), start: None, #[cfg(windows)] guide: Guide::new() }
    }

    pub fn connected(&self) -> Option<String> {
        let g = self.gilrs.as_ref()?;
        g.gamepads().next().map(|(_, p)| p.name().to_string())
    }

    /// `stick_navigates` is off where the left stick moves a pointer.
    pub fn poll(&mut self, stick_navigates: bool) -> PadFrame {
        let mut f = PadFrame::default();
        #[cfg(windows)]
        if self.guide.pressed() {
            f.guide = true;
        }
        let Some(g) = self.gilrs.as_mut() else { return f };
        while let Some(ev) = g.next_event() {
            match ev.event {
                EventType::ButtonPressed(Button::Start, _) => {
                    self.start = Some(Instant::now());
                    f.nav.push(Nav::Menu);
                }
                EventType::ButtonReleased(Button::Start, _) => self.start = None,
                EventType::ButtonPressed(Button::Mode, _) => f.guide = true,
                EventType::ButtonPressed(b, _) => match button_to_nav(b) {
                    Some(n @ (Nav::Up | Nav::Down | Nav::Left | Nav::Right)) => self.dpad.push(n),
                    Some(n) => f.nav.push(n),
                    None => {}
                },
                EventType::ButtonReleased(b, _) => {
                    f.select_up |= b == Button::South;
                    if let Some(n) = button_to_nav(b) {
                        self.dpad.retain(|d| *d != n);
                    }
                }
                EventType::Disconnected => {
                    self.dpad.clear();
                    self.start = None;
                }
                _ => {}
            }
        }
        if self.start.is_some_and(|t| t.elapsed() >= START_HOLD) {
            self.start = None;
            f.start_held = true;
        }
        for (_, p) in g.gamepads() {
            let take = |slot: &mut (f32, f32), x, y| {
                let v = (p.value(x), p.value(y));
                if v.0.hypot(v.1) > slot.0.hypot(slot.1) {
                    *slot = v;
                }
            };
            take(&mut f.left, Axis::LeftStickX, Axis::LeftStickY);
            take(&mut f.right, Axis::RightStickX, Axis::RightStickY);
        }
        self.stick = if stick_navigates { stick_dir(f.left.0, f.left.1, self.stick) } else { None };
        let dir = self.dpad.last().copied().or(self.stick);
        f.nav.extend(self.repeat.update(dir, Instant::now()));
        f
    }
}

/// Dead zone plus a curve, so small movements are precise and full tilt is fast.
pub fn curve(v: (f32, f32)) -> (f32, f32) {
    let m = v.0.hypot(v.1);
    if m < 0.15 {
        return (0., 0.);
    }
    let out = ((m - 0.15) / 0.85).min(1.).powi(2);
    (v.0 / m * out, v.1 / m * out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_is_on_a_controller() {
        use Nav::*;
        let all = [Up, Down, Left, Right, Select, Back, X, Y, Prev, Next, Menu, View];
        let got: Vec<_> = [
            Button::DPadUp, Button::DPadDown, Button::DPadLeft, Button::DPadRight, Button::South,
            Button::East, Button::West, Button::North, Button::LeftTrigger, Button::RightTrigger,
            Button::Start, Button::Select,
        ].into_iter().filter_map(button_to_nav).collect();
        assert_eq!(got, all);
    }

    #[test]
    fn stick_has_hysteresis() {
        assert_eq!(stick_dir(0.5, 0., None), None);
        assert_eq!(stick_dir(0.7, 0.1, None), Some(Nav::Right));
        assert_eq!(stick_dir(0.5, 0., Some(Nav::Right)), Some(Nav::Right));
        assert_eq!(stick_dir(0.1, -0.9, None), Some(Nav::Down));
    }

    #[test]
    fn repeat_waits_then_repeats() {
        let (mut r, t) = (Repeat::default(), Instant::now());
        assert_eq!(r.update(Some(Nav::Up), t), Some(Nav::Up));
        assert_eq!(r.update(Some(Nav::Up), t + Duration::from_millis(200)), None);
        assert_eq!(r.update(Some(Nav::Up), t + Duration::from_millis(400)), Some(Nav::Up));
        assert_eq!(r.update(Some(Nav::Left), t + Duration::from_millis(410)), Some(Nav::Left));
        assert_eq!(r.update(None, t + Duration::from_millis(420)), None);
    }

    #[test]
    fn curve_ignores_drift() {
        assert_eq!(curve((0.1, 0.05)), (0., 0.));
        assert!((curve((1., 0.)).0 - 1.).abs() < 1e-5);
    }
}
