//! Small UI building blocks: word wrap with color markup, bars, a message log.

use std::collections::VecDeque;

use crate::color::Rgba;
use crate::geom::{Point, Rect, pt};
use crate::grid::Grid;
use crate::markup;

/// One wrapped line: characters with their colors.
pub type Line = Vec<(char, Rgba, Rgba)>;

/// Word-wrap marked-up text to `width` columns. Colors carry across lines;
/// `\n` forces a break; words longer than a line are split.
pub fn wrap(text: &str, width: usize, fg: Rgba, bg: Rgba) -> Vec<Line> {
    let width = width.max(1);
    let chars: Vec<(char, Rgba, Rgba)> = markup::parse(text, fg, bg)
        .into_iter()
        .flat_map(|s| s.text.chars().map(move |c| (c, s.fg, s.bg)).collect::<Vec<_>>())
        .collect();

    let mut lines: Vec<Line> = Vec::new();
    for para in chars.split(|c| c.0 == '\n') {
        let mut line: Line = Vec::new();
        for word in para.split(|c| c.0 == ' ').filter(|w| !w.is_empty()) {
            let need = if line.is_empty() { word.len() } else { line.len() + 1 + word.len() };
            if need > width && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push((' ', line.last().unwrap().1, line.last().unwrap().2));
            }
            for &c in word {
                if line.len() == width {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(c);
            }
        }
        lines.push(line);
    }
    lines
}

/// Number of visible characters in marked-up text.
pub fn visible_len(text: &str) -> usize {
    markup::parse(text, Rgba::WHITE, Rgba::BLACK).iter().map(|s| s.text.chars().count()).sum()
}

impl Grid {
    /// Print wrapped, marked-up text inside `r`. Returns the lines used
    /// (lines past the bottom of `r` are not drawn but are counted).
    pub fn print_wrapped(&mut self, r: Rect, text: &str, fg: Rgba, bg: Rgba) -> i32 {
        let lines = wrap(text, r.w.max(1) as usize, fg, bg);
        for (i, line) in lines.iter().enumerate().take(r.h.max(0) as usize) {
            for (x, &(c, f, b)) in line.iter().enumerate() {
                self.put(pt(r.x + x as i32, r.y + i as i32), c, f, b);
            }
        }
        lines.len() as i32
    }

    /// A horizontal bar filled to `frac` (0..=1), with 1/8-cell precision.
    pub fn bar(&mut self, p: Point, width: i32, frac: f32, fg: Rgba, bg: Rgba) {
        const PARTIAL: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];
        let eighths = (frac.clamp(0.0, 1.0) * width as f32 * 8.0).round() as i32;
        for x in 0..width {
            let fill = (eighths - x * 8).clamp(0, 8);
            let ch = if fill == 8 { '█' } else { PARTIAL[fill as usize] };
            self.put(pt(p.x + x, p.y), ch, fg, bg);
        }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    text: String,
    count: u32,
}

/// A scrolling message log. Repeated messages collapse into "text ×3".
#[derive(Clone, Debug)]
pub struct MessageLog {
    entries: VecDeque<Entry>,
    cap: usize,
}

impl Default for MessageLog {
    fn default() -> Self {
        Self::new(200)
    }
}

impl MessageLog {
    /// A log keeping the last `cap` messages (at least 1).
    pub fn new(cap: usize) -> Self {
        Self { entries: VecDeque::new(), cap: cap.max(1) }
    }

    /// Add a message (color markup allowed).
    pub fn push(&mut self, text: impl Into<String>) {
        let text = text.into();
        if let Some(last) = self.entries.back_mut()
            && last.text == text
        {
            last.count += 1;
            return;
        }
        self.entries.push_back(Entry { text, count: 1 });
        if self.entries.len() > self.cap {
            self.entries.pop_front();
        }
    }

    /// Forgets every message.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Messages kept.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No messages.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Draw the newest messages at the bottom of `r`, older ones fading.
    pub fn draw(&self, g: &mut Grid, r: Rect, fg: Rgba) {
        let mut y = r.bottom();
        for (age, e) in self.entries.iter().rev().enumerate() {
            if y < r.y {
                break;
            }
            let text = if e.count > 1 { format!("{} [#888]×{}[/]", e.text, e.count) } else { e.text.clone() };
            let fade = (1.0 - age as f32 * 0.18).max(0.35);
            let lines = wrap(&text, r.w.max(1) as usize, fg, Rgba::TRANSPARENT);
            for line in lines.iter().rev() {
                if y < r.y {
                    break;
                }
                for (x, &(c, f, b)) in line.iter().enumerate() {
                    g.put(pt(r.x + x as i32, y), c, f.scale(fade), b);
                }
                y -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.iter().map(|c| c.0).collect()).collect()
    }

    #[test]
    fn wraps_words_and_keeps_colors() {
        let w = wrap("the [#f00]red dragon[/] breathes fire", 10, Rgba::WHITE, Rgba::BLACK);
        assert_eq!(text(&w), vec!["the red", "dragon", "breathes", "fire"]);
        assert_eq!(w[1][0].1, Rgba::rgb(255, 0, 0), "color carries to the next line");
        assert_eq!(w[2][0].1, Rgba::WHITE);
    }

    #[test]
    fn long_words_split_and_newlines_break() {
        let w = wrap("abcdefghij\nxy", 4, Rgba::WHITE, Rgba::BLACK);
        assert_eq!(text(&w), vec!["abcd", "efgh", "ij", "xy"]);
        assert_eq!(visible_len("[#fff]ab[/]c"), 3);
    }

    #[test]
    fn bar_partials() {
        let mut g = Grid::new(4, 1);
        g.bar(pt(0, 0), 4, 0.5, Rgba::RED, Rgba::BLACK);
        assert_eq!(g.to_text(), "██\n");
        g.bar(pt(0, 0), 4, 0.3, Rgba::RED, Rgba::BLACK);
        assert_eq!(g.to_text(), "█▎\n");
    }

    #[test]
    fn log_collapses_repeats() {
        let mut log = MessageLog::new(10);
        log.push("hit");
        log.push("hit");
        log.push("miss");
        assert_eq!(log.len(), 2);
        let mut g = Grid::new(12, 2);
        let r = g.rect();
        log.draw(&mut g, r, Rgba::WHITE);
        assert_eq!(g.to_text(), "hit ×2\nmiss\n");
    }
}
