//! Grid → text formats for saving or printing.

use std::fmt::Write;

use crate::grid::Grid;

impl Grid {
    /// The grid as text with 24-bit ANSI colors (for `cat`, `.ans` files,
    /// terminals). Transparent backgrounds are left as the terminal's own.
    pub fn to_ansi(&self) -> String {
        let mut out = String::new();
        for y in 0..self.size().y {
            // (A transparent background shows the terminal's own, so it's a
            // different state from opaque black even though both show black.)
            let mut last: Option<(crate::Rgba, crate::Rgba, bool)> = None;
            for c in self.row(y) {
                let (fg, bg) = c.display_colors();
                let opaque_bg = c.bg.a > 0;
                if last != Some((fg, bg, opaque_bg)) {
                    out.push_str("\x1b[0m");
                    let _ = write!(out, "\x1b[38;2;{};{};{}m", fg.r, fg.g, fg.b);
                    if opaque_bg {
                        let _ = write!(out, "\x1b[48;2;{};{};{}m", bg.r, bg.g, bg.b);
                    }
                    last = Some((fg, bg, opaque_bg));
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

    #[test]
    fn transparent_and_black_backgrounds_stay_apart() {
        // Opaque black, then transparent: the second cell must drop the
        // black (a reset), not inherit it.
        let mut g = Grid::new(2, 1);
        g.set(Point::ZERO, crate::Cell::new('a', Rgba::WHITE, Rgba::BLACK));
        g.set(Point::new(1, 0), crate::Cell::new('b', Rgba::WHITE, Rgba::TRANSPARENT));
        let s = g.to_ansi();
        let b = s.find('b').unwrap();
        assert!(s[..b].matches("\x1b[0m").count() == 2, "{s:?}");
        // And the other way: transparent, then black gets its background.
        g.set(Point::ZERO, crate::Cell::new('a', Rgba::WHITE, Rgba::TRANSPARENT));
        g.set(Point::new(1, 0), crate::Cell::new('b', Rgba::WHITE, Rgba::BLACK));
        let s = g.to_ansi();
        let b = s.find('b').unwrap();
        assert!(s[..b].contains("48;2;0;0;0"), "{s:?}");
    }
}
