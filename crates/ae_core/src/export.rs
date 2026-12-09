//! Grid → text formats for saving or printing.

use std::fmt::Write;

use crate::grid::Grid;

impl Grid {
    /// The grid as text with 24-bit ANSI colors (for `cat`, `.ans` files,
    /// terminals). Transparent backgrounds are left as the terminal's own.
    pub fn to_ansi(&self) -> String {
        let mut out = String::new();
        for y in 0..self.size().y {
            let mut last: Option<(crate::Rgba, crate::Rgba)> = None;
            for c in self.row(y) {
                let (fg, bg) = c.display_colors();
                let opaque_bg = c.bg.a > 0;
                if last != Some((fg, bg)) {
                    out.push_str("\x1b[0m");
                    let _ = write!(out, "\x1b[38;2;{};{};{}m", fg.r, fg.g, fg.b);
                    if opaque_bg {
                        let _ = write!(out, "\x1b[48;2;{};{};{}m", bg.r, bg.g, bg.b);
                    }
                    last = Some((fg, bg));
                }
                out.push(if c.glyph == '\0' { ' ' } else { c.glyph });
            }
            out.push_str("\x1b[0m\n");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::{Grid, Point, Rgba};

    #[test]
    fn ansi_has_colors_and_text() {
        let mut g = Grid::new(3, 1);
        g.put(Point::ZERO, 'a', Rgba::rgb(1, 2, 3), Rgba::rgb(4, 5, 6));
        let s = g.to_ansi();
        assert!(s.contains("38;2;1;2;3") && s.contains("48;2;4;5;6") && s.contains('a') && s.ends_with("\x1b[0m\n"));
    }
}
