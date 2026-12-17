//! The grid: a rectangle of cells plus all the ways to draw into it.

use crate::boxdraw::{self, BoxStyle, DOWN, LEFT, RIGHT, UP};
use crate::cell::Cell;
use crate::color::Rgba;
use crate::geom::{self, Point, Rect, pt};
use crate::markup;

/// How a source cell is combined with the cell below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    /// Overwrite the destination cell.
    Replace,
    /// Composite: the background alpha-blends, and a non-space glyph
    /// replaces the one below. A fully transparent cell changes nothing.
    #[default]
    Over,
}

/// A width × height array of cells, stored row by row.
///
/// Every drawing call clips to the grid, so drawing off the edge is safe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    w: i32,
    h: i32,
    cells: Vec<Cell>,
}

impl Grid {
    /// A grid of blank opaque cells.
    pub fn new(w: i32, h: i32) -> Self {
        Self::filled(w, h, Cell::BLANK)
    }

    /// A grid of fully transparent cells, for layers and sprites.
    pub fn transparent(w: i32, h: i32) -> Self {
        Self::filled(w, h, Cell::TRANSPARENT)
    }

    /// `w × h` copies of `cell`.
    pub fn filled(w: i32, h: i32, cell: Cell) -> Self {
        let (w, h) = (w.max(0), h.max(0));
        Self { w, h, cells: vec![cell; (w * h) as usize] }
    }

    /// Width in cells.
    pub fn width(&self) -> i32 {
        self.w
    }
    /// Height in cells.
    pub fn height(&self) -> i32 {
        self.h
    }
    /// Width and height.
    pub fn size(&self) -> Point {
        pt(self.w, self.h)
    }
    /// Its area, at the origin.
    pub fn rect(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }
    /// Every cell, row-major.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }
    /// Every cell, row-major, to change.
    pub fn cells_mut(&mut self) -> &mut [Cell] {
        &mut self.cells
    }
    /// One row of cells. Panics if `y` is outside the grid.
    pub fn row(&self, y: i32) -> &[Cell] {
        assert!(y >= 0 && y < self.h, "row {y} outside a grid {} high", self.h);
        let start = (y * self.w) as usize;
        &self.cells[start..start + self.w as usize]
    }

    /// Whether `p` is inside.
    pub fn in_bounds(&self, p: Point) -> bool {
        p.x >= 0 && p.y >= 0 && p.x < self.w && p.y < self.h
    }

    fn idx(&self, p: Point) -> Option<usize> {
        self.in_bounds(p).then(|| (p.y * self.w + p.x) as usize)
    }

    /// The cell at `p` (`None` outside).
    pub fn get(&self, p: Point) -> Option<&Cell> {
        self.idx(p).map(|i| &self.cells[i])
    }

    /// The cell at `p`, to change (`None` outside).
    pub fn get_mut(&mut self, p: Point) -> Option<&mut Cell> {
        self.idx(p).map(move |i| &mut self.cells[i])
    }

    /// Change the size, keeping what fits; new cells are `fill`.
    pub fn resize(&mut self, w: i32, h: i32, fill: Cell) {
        let mut next = Grid::filled(w, h, fill);
        next.blit(self, Point::ZERO, Blend::Replace);
        *self = next;
    }

    // ----- raw writes -------------------------------------------------------

    /// Overwrite one cell (no compositing).
    pub fn set(&mut self, p: Point, cell: Cell) {
        if let Some(c) = self.get_mut(p) {
            *c = cell;
        }
    }

    /// Overwrite every cell.
    pub fn clear(&mut self, cell: Cell) {
        self.cells.fill(cell);
    }

    /// Overwrite every cell in `r`.
    pub fn fill(&mut self, r: Rect, cell: Cell) {
        for p in r.intersect(&self.rect()).points() {
            self.set(p, cell);
        }
    }

    // ----- compositing writes ----------------------------------------------
    // These blend `bg` over the existing background, so `Rgba::TRANSPARENT`
    // keeps whatever was there and a half-alpha color tints it.

    /// Draw a glyph: sets glyph and fg, blends bg over the existing background.
    pub fn put(&mut self, p: Point, glyph: char, fg: Rgba, bg: Rgba) {
        if let Some(c) = self.get_mut(p) {
            c.glyph = glyph;
            c.fg = fg;
            c.bg = bg.over(c.bg);
        }
    }

    /// Blend a color over the background of every cell in `r`, keeping glyphs.
    pub fn tint_bg(&mut self, r: Rect, bg: Rgba) {
        for p in r.intersect(&self.rect()).points() {
            if let Some(c) = self.get_mut(p) {
                c.bg = bg.over(c.bg);
            }
        }
    }

    /// Fill `r` with a glyph (e.g. `'░'` or `'·'`).
    pub fn fill_glyph(&mut self, r: Rect, glyph: char, fg: Rgba, bg: Rgba) {
        for p in r.intersect(&self.rect()).points() {
            self.put(p, glyph, fg, bg);
        }
    }

    /// Print plain text. `'\n'` starts a new line under `p`.
    /// Returns the position after the last character.
    pub fn print(&mut self, p: Point, text: &str, fg: Rgba, bg: Rgba) -> Point {
        let mut cur = p;
        for ch in text.chars() {
            if ch == '\n' {
                cur = pt(p.x, cur.y + 1);
                continue;
            }
            self.put(cur, ch, fg, bg);
            cur.x += 1;
        }
        cur
    }

    /// Print text with inline color markup (see [`crate::markup`]).
    /// Returns the position after the last character.
    pub fn print_markup(&mut self, p: Point, text: &str, fg: Rgba, bg: Rgba) -> Point {
        let mut cur = p;
        for span in markup::parse(text, fg, bg) {
            for line_part in span.text.split_inclusive('\n') {
                let (body, newline) = match line_part.strip_suffix('\n') {
                    Some(b) => (b, true),
                    None => (line_part, false),
                };
                cur = self.print(cur, body, span.fg, span.bg);
                if newline {
                    cur = pt(p.x, cur.y + 1);
                }
            }
        }
        cur
    }

    /// Print text centered horizontally in `r`, on its first row. Text
    /// wider than `r` runs past its sides (it is clipped by the grid only).
    pub fn print_centered(&mut self, r: Rect, text: &str, fg: Rgba, bg: Rgba) {
        let len = text.chars().count() as i32;
        self.print(pt(r.x + (r.w - len) / 2, r.y), text, fg, bg);
    }

    /// A straight or diagonal line of one glyph.
    pub fn line(&mut self, a: Point, b: Point, glyph: char, fg: Rgba, bg: Rgba) {
        for p in geom::line(a, b) {
            self.put(p, glyph, fg, bg);
        }
    }

    // ----- box drawing -----------------------------------------------------

    /// Add box connections to one cell, joining with any box glyph already there.
    pub fn box_join(&mut self, p: Point, mask: u8, style: BoxStyle, fg: Rgba, bg: Rgba) {
        if let Some(existing) = self.get(p).map(|c| c.glyph) {
            self.put(p, boxdraw::join(existing, mask, style), fg, bg);
        }
    }

    /// A rectangular frame. Overlapping frames and lines join (`┬ ┼ ╣`).
    pub fn frame(&mut self, r: Rect, style: BoxStyle, fg: Rgba, bg: Rgba) {
        if r.is_empty() {
            return;
        }
        let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
        let mut edge = |p: Point| {
            let mut mask = 0;
            if p.x == l || p.x == rt {
                if p.y > t {
                    mask |= UP;
                }
                if p.y < b {
                    mask |= DOWN;
                }
            }
            if p.y == t || p.y == b {
                if p.x > l {
                    mask |= LEFT;
                }
                if p.x < rt {
                    mask |= RIGHT;
                }
            }
            self.box_join(p, mask, style, fg, bg);
        };
        for x in l..=rt {
            edge(pt(x, t));
            if b != t {
                edge(pt(x, b));
            }
        }
        for y in t + 1..b {
            edge(pt(l, y));
            if rt != l {
                edge(pt(rt, y));
            }
        }
    }

    /// A frame with a title in its top edge: `┌─ Title ─────┐`.
    pub fn frame_titled(&mut self, r: Rect, title: &str, style: BoxStyle, fg: Rgba, bg: Rgba) {
        self.frame(r, style, fg, bg);
        if r.w > 4 && !title.is_empty() {
            let max = (r.w - 4) as usize;
            let t: String = title.chars().take(max).collect();
            self.print(pt(r.x + 2, r.y), &format!(" {t} "), fg, bg);
        }
    }

    /// A horizontal box line from `x0` to `x1` at `y` that joins at its ends,
    /// so a divider drawn across a frame becomes `├────┤`.
    pub fn hline(&mut self, x0: i32, x1: i32, y: i32, style: BoxStyle, fg: Rgba, bg: Rgba) {
        let (a, b) = (x0.min(x1), x0.max(x1));
        for x in a..=b {
            let mask = if x > a { LEFT } else { 0 } | if x < b { RIGHT } else { 0 };
            self.box_join(pt(x, y), mask, style, fg, bg);
        }
    }

    /// A vertical box line from `y0` to `y1` at `x` that joins at its ends.
    pub fn vline(&mut self, x: i32, y0: i32, y1: i32, style: BoxStyle, fg: Rgba, bg: Rgba) {
        let (a, b) = (y0.min(y1), y0.max(y1));
        for y in a..=b {
            let mask = if y > a { UP } else { 0 } | if y < b { DOWN } else { 0 };
            self.box_join(pt(x, y), mask, style, fg, bg);
        }
    }

    // ----- grids onto grids -------------------------------------------------

    /// Draw `src` with its top-left corner at `at`.
    pub fn blit(&mut self, src: &Grid, at: Point, blend: Blend) {
        let dst_area = Rect::new(at.x, at.y, src.w, src.h).intersect(&self.rect());
        for p in dst_area.points() {
            let s = src.cells[((p.y - at.y) * src.w + (p.x - at.x)) as usize];
            let i = (p.y * self.w + p.x) as usize;
            let d = &mut self.cells[i];
            match blend {
                Blend::Replace => *d = s,
                Blend::Over => {
                    if s.is_transparent() {
                        continue;
                    }
                    d.bg = s.bg.over(d.bg);
                    if s.glyph != ' ' {
                        d.glyph = s.glyph;
                        d.fg = s.fg;
                        d.flags = s.flags;
                    }
                }
            }
        }
    }

    /// The glyphs as plain text, one line per row, trailing spaces trimmed.
    /// Handy for tests, golden snapshots and headless runs.
    pub fn to_text(&self) -> String {
        let mut out = String::with_capacity(((self.w + 1) * self.h) as usize);
        for y in 0..self.h {
            let line: String = self.row(y).iter().map(|c| c.glyph).collect();
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: Rgba = Rgba::WHITE;
    const T: Rgba = Rgba::TRANSPARENT;

    #[test]
    fn set_get_and_clipping() {
        let mut g = Grid::new(4, 3);
        g.put(pt(1, 1), '@', W, T);
        g.put(pt(-1, 0), 'x', W, T);
        g.put(pt(4, 0), 'x', W, T);
        g.print(pt(2, 2), "hello", W, T);
        assert_eq!(g.get(pt(1, 1)).unwrap().glyph, '@');
        assert!(g.get(pt(9, 9)).is_none());
        assert_eq!(g.to_text(), "\n @\n  he\n");
    }

    #[test]
    fn frame_and_divider_join() {
        let mut g = Grid::new(6, 4);
        g.frame(g.rect(), BoxStyle::Light, W, T);
        g.hline(0, 5, 2, BoxStyle::Light, W, T);
        g.vline(3, 0, 3, BoxStyle::Light, W, T);
        assert_eq!(g.to_text(), "┌──┬─┐\n│  │ │\n├──┼─┤\n└──┴─┘\n");
    }

    #[test]
    fn overlapping_frames_join() {
        let mut g = Grid::new(7, 5);
        g.frame(Rect::new(0, 0, 4, 3), BoxStyle::Double, W, T);
        g.frame(Rect::new(2, 1, 5, 4), BoxStyle::Double, W, T);
        assert_eq!(g.to_text(), "╔══╗\n║ ╔╬══╗\n╚═╬╝  ║\n  ║   ║\n  ╚═══╝\n");
    }

    #[test]
    fn degenerate_frames() {
        let mut g = Grid::new(4, 3);
        g.frame(Rect::new(0, 0, 4, 1), BoxStyle::Light, W, T);
        g.frame(Rect::new(0, 1, 1, 2), BoxStyle::Light, W, T);
        assert_eq!(g.to_text(), "╶──╴\n╷\n╵\n");
    }

    #[test]
    fn titled_frame() {
        let mut g = Grid::new(10, 3);
        g.frame_titled(g.rect(), "Inv", BoxStyle::Light, W, T);
        assert_eq!(g.row(0).iter().map(|c| c.glyph).collect::<String>(), "┌─ Inv ──┐");
    }

    #[test]
    fn blit_over_keeps_transparent_cells() {
        let mut dst = Grid::new(3, 1);
        dst.print(pt(0, 0), "abc", W, T);
        let mut spr = Grid::transparent(3, 1);
        spr.put(pt(1, 0), '@', Rgba::YELLOW, T);
        spr.put(pt(2, 0), ' ', W, Rgba::RED.with_alpha(255));
        dst.blit(&spr, Point::ZERO, Blend::Over);
        assert_eq!(dst.to_text(), "a@c\n");
        assert_eq!(dst.get(pt(2, 0)).unwrap().bg, Rgba::RED);
        assert_eq!(dst.get(pt(0, 0)).unwrap().bg, Rgba::BLACK);
    }

    #[test]
    fn blit_clips_negative_offset() {
        let mut dst = Grid::new(3, 2);
        let src = Grid::filled(3, 3, Cell::new('#', W, Rgba::BLACK));
        dst.blit(&src, pt(-2, -2), Blend::Replace);
        assert_eq!(dst.to_text(), "#\n\n");
    }

    #[test]
    fn markup_print() {
        let mut g = Grid::new(10, 2);
        let end = g.print_markup(pt(0, 0), "a[#f00]b[/]c\nd", W, T);
        assert_eq!(g.to_text(), "abc\nd\n");
        assert_eq!(g.get(pt(1, 0)).unwrap().fg, Rgba::rgb(255, 0, 0));
        assert_eq!(end, pt(1, 1));
    }

    #[test]
    fn resize_keeps_content() {
        let mut g = Grid::new(3, 1);
        g.print(pt(0, 0), "abc", W, T);
        g.resize(2, 2, Cell::BLANK);
        assert_eq!(g.to_text(), "ab\n\n");
    }
}
