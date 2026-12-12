//! Talking: a conversation as data (lines and the choices after them), a
//! running conversation (text spelled out, a choice picked), and its box at
//! the foot of the screen. Choices can carry a deed, the game's own type,
//! handed back when picked (a quest taken, a gift).
//!
//! (A first cut for Lanterns; M9's dialogue, with conditions, variables
//! and scripts in files, grows out of it.)

use aengine::prelude::*;

/// What a character says, and what can be said back.
pub struct Line<D> {
    pub who: &'static str,
    pub text: &'static str,
    /// None: the line ends the conversation (any key closes it).
    pub choices: Vec<Choice<D>>,
}

pub struct Choice<D> {
    pub text: &'static str,
    /// The line it leads to (an index into the talk), or the end.
    pub next: Option<usize>,
    pub deed: Option<D>,
}

/// A line with choices.
pub fn line<D>(who: &'static str, text: &'static str, choices: Vec<Choice<D>>) -> Line<D> {
    Line { who, text, choices }
}

/// A choice leading on to line `next`.
pub fn to<D>(text: &'static str, next: usize) -> Choice<D> {
    Choice { text, next: Some(next), deed: None }
}

/// A choice ending the talk.
pub fn bye<D>(text: &'static str) -> Choice<D> {
    Choice { text, next: None, deed: None }
}

impl<D> Choice<D> {
    /// Picking it does `deed`.
    pub fn doing(mut self, deed: D) -> Self {
        self.deed = Some(deed);
        self
    }
}

/// Letters spelled out a second.
const SPELL: f32 = 55.0;

/// A conversation going on.
pub struct Talk<D> {
    lines: Vec<Line<D>>,
    at: usize,
    /// Letters of the line shown so far.
    shown: f32,
    pick: usize,
    pub over: bool,
}

/// What a key did.
pub enum Said<D> {
    Nothing,
    /// A choice was picked that does this.
    Deed(D),
}

impl<D: Copy> Talk<D> {
    pub fn new(lines: Vec<Line<D>>) -> Self {
        Self { lines, at: 0, shown: 0.0, pick: 0, over: false }
    }

    pub fn line(&self) -> &Line<D> {
        &self.lines[self.at]
    }

    pub fn picked(&self) -> usize {
        self.pick
    }

    /// Whether the line is spelled out in full.
    pub fn spelled(&self) -> bool {
        self.shown as usize >= self.line().text.chars().count()
    }

    /// Spells on; returns who says the line and the letters newly shown
    /// (for the talk's sound).
    pub fn update(&mut self, dt: f32) -> (&'static str, String) {
        let was = self.shown as usize;
        self.shown += dt * SPELL;
        let line = self.line();
        let new = line.text.chars().skip(was).take((self.shown as usize).saturating_sub(was)).collect();
        (line.who, new)
    }

    /// Move the highlighted choice.
    pub fn step(&mut self, by: i32) {
        let n = self.line().choices.len();
        if n > 0 && self.spelled() {
            self.pick = (self.pick as i32 + by).rem_euclid(n as i32) as usize;
        }
    }

    /// Go on: spell the line out at once, or take the highlighted choice
    /// (or `choice` when given, by its number), or close.
    pub fn next(&mut self, choice: Option<usize>) -> Said<D> {
        if !self.spelled() {
            self.shown = f32::MAX / 2.0;
            return Said::Nothing;
        }
        let line = &self.lines[self.at];
        if line.choices.is_empty() {
            self.over = true;
            return Said::Nothing;
        }
        let i = choice.unwrap_or(self.pick);
        let Some(c) = line.choices.get(i) else { return Said::Nothing };
        let deed = c.deed;
        match c.next {
            Some(n) => {
                self.at = n;
                self.shown = 0.0;
                self.pick = 0;
            }
            None => self.over = true,
        }
        deed.map_or(Said::Nothing, Said::Deed)
    }

    /// The box at the foot of `area`: who speaks, the line wrapped and
    /// spelling out, then the choices.
    pub fn draw(&self, s: &mut Grid, area: Rect) {
        let line = self.line();
        let w = (area.w - 4).clamp(20, 76);
        let text: String = line.text.chars().take(self.shown as usize).collect();
        let rows = wrap(&text, (w - 4) as usize);
        let full = wrap(line.text, (w - 4) as usize).len() as i32;
        let h = full + line.choices.len() as i32 + 4;
        let x = area.x + (area.w - w) / 2;
        let y = area.y + area.h - h - 1;
        let bg = Rgba::new(8, 9, 16, 235);
        let frame = rgb(120, 100, 70);
        s.fill(Rect::new(x, y, w, h), Cell::new(' ', Rgba::WHITE, bg));
        s.frame(Rect::new(x, y, w, h), BoxStyle::Rounded, frame, bg);
        s.print(pt(x + 2, y), &format!(" {} ", line.who), rgb(245, 205, 130), bg);
        for (i, r) in rows.iter().enumerate() {
            s.print(pt(x + 2, y + 1 + i as i32), r, rgb(225, 222, 210), bg);
        }
        if !self.spelled() {
            return;
        }
        let cy = y + 2 + full;
        for (i, c) in line.choices.iter().enumerate() {
            let on = i == self.picked();
            let (mark, fg) = if on { ('›', rgb(255, 235, 170)) } else { (' ', rgb(150, 155, 170)) };
            s.print(pt(x + 2, cy + i as i32), &format!("{mark} {}. {}", i + 1, c.text), fg, bg);
        }
        let hint = if line.choices.is_empty() { " enter: close " } else { " ↑↓ / 1-3, enter " };
        s.print(pt(x + w - 2 - hint.chars().count() as i32, y + h - 1), hint, rgb(110, 105, 95), bg);
    }
}

/// Words into rows no wider than `width` letters.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    for word in text.split(' ') {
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
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_talk_runs_its_lines_and_hands_back_deeds() {
        let mut t = Talk::new(vec![
            line("A", "Hello there.", vec![to("Hi.", 1), bye("Bye.")]),
            line("A", "Will you help?", vec![bye("Yes.").doing(7), bye("No.")]),
        ]);
        assert!(!t.spelled());
        assert!(matches!(t.next(None), Said::Nothing), "the first key spells the line out");
        assert!(t.spelled());
        t.step(1);
        t.step(1);
        assert_eq!(t.picked(), 0, "choices wrap round");
        t.next(None);
        assert_eq!(t.line().text, "Will you help?");
        t.update(1.0);
        assert!(matches!(t.next(Some(0)), Said::Deed(7)));
        assert!(t.over);
        assert_eq!(wrap("one two three four", 9), ["one two", "three", "four"]);
    }
}
