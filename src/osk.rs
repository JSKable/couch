//! On-screen keyboard, shared by the launcher (gpui) and the browser (HTML).

use crate::input::Nav;

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Char(char),
    Shift,
    Symbols,
    Space,
    Backspace,
    /// Inserts ".com".
    DotCom,
    Done,
}

impl Key {
    pub fn label(&self) -> String {
        match self {
            Key::Char(c) => c.to_string(),
            Key::Shift => "Shift".into(),
            Key::Symbols => "?123".into(),
            Key::Space => "Space".into(),
            Key::Backspace => "Delete".into(),
            Key::DotCom => ".com".into(),
            Key::Done => "Done".into(),
        }
    }
    /// Width in units of one letter key. Every row adds up to 10.
    pub fn width(&self) -> f32 {
        match self {
            Key::Char(_) => 1.,
            Key::Space => 2.5,
            _ => 1.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Text(String),
    Backspace,
    Done,
    Cancel,
    None,
}

#[derive(Clone, Debug, Default)]
pub struct Osk {
    pub row: usize,
    pub col: usize,
    pub shift: bool,
    pub symbols: bool,
}

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl@", "zxcvbnm.-_"];
const SYMBOLS: [&str; 4] = ["1234567890", "!@#$%^&*()", "+=/\\|~`<>?", "[]{}:;'\",€"];

impl Osk {
    pub fn new() -> Self {
        Osk { row: 1, ..Default::default() }
    }

    pub fn rows(&self) -> Vec<Vec<Key>> {
        let src = if self.symbols { SYMBOLS } else { LETTERS };
        let mut rows: Vec<Vec<Key>> = src
            .iter()
            .map(|r| r.chars().map(|c| Key::Char(if self.shift { c.to_ascii_uppercase() } else { c })).collect())
            .collect();
        rows.push(vec![Key::Shift, Key::Symbols, Key::Space, Key::DotCom, Key::Backspace, Key::Done]);
        rows
    }

    pub fn at_right_edge(&self) -> bool {
        self.col + 1 == self.rows()[self.row].len()
    }

    fn centre(row: &[Key], col: usize) -> f32 {
        row[..col].iter().map(Key::width).sum::<f32>() + row[col].width() / 2.
    }

    fn move_row(&mut self, to: usize) {
        let rows = self.rows();
        let x = Self::centre(&rows[self.row], self.col);
        let dist = |c: &usize| (Self::centre(&rows[to], *c) - x).abs();
        self.col = (0..rows[to].len()).min_by(|a, b| dist(a).total_cmp(&dist(b))).unwrap_or(0);
        self.row = to;
    }

    pub fn nav(&mut self, n: Nav) -> Out {
        let rows = self.rows();
        let len = rows[self.row].len();
        match n {
            Nav::Left => self.col = (self.col + len - 1) % len,
            Nav::Right => self.col = (self.col + 1) % len,
            Nav::Up => self.move_row((self.row + rows.len() - 1) % rows.len()),
            Nav::Down => self.move_row((self.row + 1) % rows.len()),
            Nav::Select => return self.press(rows[self.row][self.col].clone()),
            Nav::X => return Out::Backspace,
            Nav::Y => return self.press(Key::Space),
            Nav::Prev => self.shift = !self.shift,
            Nav::Next => self.symbols = !self.symbols,
            Nav::Menu => return Out::Done,
            Nav::Back => return Out::Cancel,
            Nav::View => {}
        }
        Out::None
    }

    pub fn press(&mut self, k: Key) -> Out {
        match k {
            Key::Char(c) => {
                self.shift = false;
                return Out::Text(c.to_string());
            }
            Key::Shift => self.shift = !self.shift,
            Key::Symbols => self.symbols = !self.symbols,
            Key::Space => return Out::Text(" ".into()),
            Key::DotCom => return Out::Text(".com".into()),
            Key::Backspace => return Out::Backspace,
            Key::Done => return Out::Done,
        }
        Out::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_line_up() {
        for symbols in [false, true] {
            for r in (Osk { symbols, ..Osk::new() }).rows() {
                assert_eq!(r.iter().map(Key::width).sum::<f32>(), 10.);
            }
        }
    }

    #[test]
    fn types_with_arrows_only() {
        let mut k = Osk::new();
        assert_eq!(k.nav(Nav::Select), Out::Text("q".into()));
        k.nav(Nav::Down);
        assert_eq!(k.nav(Nav::Select), Out::Text("a".into()));
        k.nav(Nav::Down);
        k.nav(Nav::Down);
        assert_eq!((k.row, k.col), (4, 0));
        k.nav(Nav::Select);
        k.nav(Nav::Up);
        assert_eq!(k.nav(Nav::Select), Out::Text("Z".into()));
        assert!(!k.shift, "shift applies to one letter");
        k.nav(Nav::Down);
        k.nav(Nav::Left);
        assert_eq!(k.nav(Nav::Select), Out::Done);
    }
}
