//! A dialogue box: who speaks, their line spelled out letter by letter,
//! then the choices after it. It knows nothing of where the lines come
//! from (`ae_story`'s conversations, or your own).

use ae_core::{Cell, Rect, pt};

use crate::{Id, Nav, Typing, UiFrame};

/// A line being said: the speaker, the text spelling out, the choices.
#[derive(Clone, Debug, PartialEq)]
pub struct Speech {
    /// The speaker (empty: none shown).
    pub who: String,
    /// What is said.
    pub text: String,
    /// The answers to pick from (empty: none).
    pub choices: Vec<String>,
    /// Letters a second (0: all at once).
    pub speed: f32,
    /// The widest the box gets, and rows of air below it.
    pub max_width: i32,
    /// See `max_width`.
    pub margin: i32,
    /// At the top of the area instead of the foot.
    pub top: bool,
    /// The hint at the box's foot: when there are no choices, and when
    /// there are.
    pub hints: (String, String),
    /// Number the choices (1-9 pick them).
    pub numbers: bool,
    shown: f32,
    pick: usize,
    key: u64,
}

/// What the box did this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechDid {
    /// Nothing.
    Nothing,
    /// The line was read (on to the next).
    Next,
    /// A choice was taken (its place in the list).
    Chose(usize),
    /// Closed (back).
    Closed,
}

impl Default for Speech {
    fn default() -> Self {
        Self {
            who: String::new(),
            text: String::new(),
            choices: Vec::new(),
            speed: 55.0,
            max_width: 76,
            margin: 1,
            top: false,
            hints: ("enter: close".into(), "↑↓ / 1-9, enter".into()),
            numbers: true,
            shown: 0.0,
            pick: 0,
            key: u64::MAX,
        }
    }
}

impl Speech {
    /// An empty box with the default look.
    pub fn new() -> Self {
        Self::default()
    }

    /// Shows a line (spelled out again from the start when `key` differs
    /// from the last line's: a line number, a counter).
    pub fn say(&mut self, key: u64, who: &str, text: &str, choices: &[String]) {
        if key != self.key {
            self.key = key;
            self.shown = 0.0;
            self.pick = 0;
        }
        self.who = who.to_string();
        self.text = text.to_string();
        self.choices = choices.to_vec();
        // (Fewer choices than before: the highlight stays on one there.)
        self.pick = self.pick.min(self.choices.len().saturating_sub(1));
    }

    /// Spells on; returns the letters newly shown (to sound them).
    pub fn update(&mut self, dt: f32) -> String {
        let was = self.shown as usize;
        self.shown = if self.speed <= 0.0 { f32::MAX / 2.0 } else { self.shown + dt * self.speed };
        self.text.chars().skip(was).take((self.shown as usize).saturating_sub(was)).collect()
    }

    /// The whole line is out.
    pub fn spelled(&self) -> bool {
        self.shown as usize >= self.text.chars().count()
    }

    /// Shows the rest at once.
    pub fn finish(&mut self) {
        self.shown = f32::MAX / 2.0;
    }

    /// The highlighted choice.
    pub fn picked(&self) -> usize {
        self.pick
    }

    /// Highlights choice `i` (kept within the choices).
    pub fn set_pick(&mut self, i: usize) {
        self.pick = i.min(self.choices.len().saturating_sub(1));
    }
}

/// Words into rows no wider than `width` letters (new lines kept).
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for para in text.split('\n') {
        rows.push(String::new());
        for word in para.split(' ') {
            let row = rows.last_mut().unwrap();
            if !row.is_empty() && row.chars().count() + 1 + word.chars().count() > width {
                rows.push(word.to_string());
            } else {
                if !row.is_empty() {
                    row.push(' ');
                }
                row.push_str(word);
            }
        }
    }
    rows
}

impl UiFrame<'_> {
    /// The dialogue box in `area` (at its foot, or top): the first press
    /// shows the line whole, the next goes on (or takes the highlighted
    /// choice); up and down move through the choices, 1-9 take one, the
    /// mouse points and clicks, back closes. Colours from the theme: the
    /// speaker in `title`, the line in `fg`, the highlighted choice in
    /// `value`, the others and the hint `dim`.
    pub fn speech(&mut self, area: Rect, id: Id, s: &mut Speech) -> SpeechDid {
        let w = (area.w - 4).clamp(20, s.max_width.max(20));
        let inner_w = (w - 4).max(1) as usize;
        let full = if s.text.is_empty() { 0 } else { wrap(&s.text, inner_w).len() as i32 };
        let gap = if s.text.is_empty() || s.choices.is_empty() { 0 } else { 1 };
        let h = full + gap + s.choices.len() as i32 + 3;
        let x = area.x + (area.w - w) / 2;
        let y = if s.top { area.y + s.margin } else { area.y + area.h - h - s.margin };
        let r = Rect::new(x, y, w, h);
        let me = self.widget(id, r);
        let cy = y + 1 + full + gap;
        let n = s.choices.len();
        let mut did = SpeechDid::Nothing;
        if me.focused {
            if self.take(Nav::Back) {
                did = SpeechDid::Closed;
            } else if s.spelled() && n > 0 {
                if self.take(Nav::Up) {
                    s.pick = (s.pick + n - 1) % n;
                }
                if self.take(Nav::Down) {
                    s.pick = (s.pick + 1) % n;
                }
                if s.numbers {
                    let typed = std::mem::take(&mut self.input_mut().typed);
                    for t in &typed {
                        if let Typing::Char(c) = t
                            && let Some(d) = c.to_digit(10)
                            && (1..=n as u32).contains(&d)
                        {
                            did = SpeechDid::Chose(d as usize - 1);
                        }
                    }
                    self.input_mut().typed = typed;
                }
            }
            // (The mouse over a choice highlights it; a click takes it.)
            if let Some(m) = self.input().mouse
                && s.spelled()
                && (m.y - cy) >= 0
                && ((m.y - cy) as usize) < n
                && r.contains(m)
            {
                s.pick = (m.y - cy) as usize;
            }
            if did == SpeechDid::Nothing && (self.take(Nav::Activate) || me.clicked) {
                did = if !s.spelled() {
                    s.finish();
                    SpeechDid::Nothing
                } else if n > 0 {
                    SpeechDid::Chose(s.pick)
                } else {
                    SpeechDid::Next
                };
            }
            // (Left and right don't move the focus off a conversation.)
            self.take(Nav::Left);
            self.take(Nav::Right);
            self.take(Nav::Up);
            self.take(Nav::Down);
        }
        let t = self.theme().clone();
        let g = self.grid();
        g.fill(r, Cell::new(' ', t.fg, t.bg));
        g.frame(r, t.style, t.border, t.bg);
        if !s.who.is_empty() {
            g.print(pt(x + 2, y), &format!(" {} ", s.who), t.title, t.bg);
        }
        let text: String = s.text.chars().take(s.shown as usize).collect();
        for (i, row) in wrap(&text, inner_w).iter().enumerate() {
            g.print(pt(x + 2, y + 1 + i as i32), row, t.fg, t.bg);
        }
        if s.spelled() {
            for (i, c) in s.choices.iter().enumerate() {
                let on = i == s.pick;
                let (mark, fg) = if on { (t.marker, t.value) } else { (' ', t.dim) };
                let line = if s.numbers { format!("{mark} {}. {c}", i + 1) } else { format!("{mark} {c}") };
                g.print(pt(x + 2, cy + i as i32), &line, fg, t.bg);
            }
            let hint = if n == 0 { &s.hints.0 } else { &s.hints.1 };
            if !hint.is_empty() {
                let hint = format!(" {hint} ");
                g.print(pt(x + w - 2 - hint.chars().count() as i32, y + h - 1), &hint, t.dim, t.bg);
            }
        }
        did
    }
}
