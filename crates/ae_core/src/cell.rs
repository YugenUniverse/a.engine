//! The cell: one glyph with a foreground and background color.

use crate::color::Rgba;

bitflags::bitflags! {
    /// Text attributes. Backends render what they support.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct CellFlags: u8 {
        /// Heavier letters.
        const BOLD      = 1 << 0;
        /// Fainter letters.
        const DIM       = 1 << 1;
        /// Slanted letters.
        const ITALIC    = 1 << 2;
        /// A line under.
        const UNDERLINE = 1 << 3;
        /// Foreground and background swapped.
        const REVERSE   = 1 << 4;
        /// Blinking (terminals that do it).
        const BLINK     = 1 << 5;
    }
}

/// One character cell of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    /// The character drawn.
    pub glyph: char,
    /// The glyph's colour.
    pub fg: Rgba,
    /// The cell's background colour.
    pub bg: Rgba,
    /// Text attributes (bold, underline, ...).
    pub flags: CellFlags,
}

impl Cell {
    /// A fully transparent cell: blitting it with `Blend::Over` changes nothing.
    pub const TRANSPARENT: Cell = Cell::new(' ', Rgba::TRANSPARENT, Rgba::TRANSPARENT);
    /// A blank opaque black cell: the default screen content.
    pub const BLANK: Cell = Cell::new(' ', Rgba::WHITE, Rgba::BLACK);

    /// A cell with no flags.
    pub const fn new(glyph: char, fg: Rgba, bg: Rgba) -> Self {
        Self { glyph, fg, bg, flags: CellFlags::empty() }
    }

    /// The same cell with these flags.
    pub const fn with_flags(self, flags: CellFlags) -> Self {
        Self { flags, ..self }
    }

    /// The opaque `(fg, bg)` a renderer should show: background composited
    /// over black, foreground over that, then `DIM` and `REVERSE` applied.
    pub fn display_colors(&self) -> (Rgba, Rgba) {
        let bg = self.bg.over(Rgba::BLACK);
        let mut fg = self.fg.over(bg);
        if self.flags.contains(CellFlags::DIM) {
            fg = bg.lerp(fg, 0.55);
        }
        if self.flags.contains(CellFlags::REVERSE) { (bg, fg) } else { (fg, bg) }
    }

    /// True if blitting this cell with `Blend::Over` would change nothing.
    pub fn is_transparent(&self) -> bool {
        self.glyph == ' ' && self.bg.a == 0
    }
}

impl Default for Cell {
    fn default() -> Self {
        Cell::BLANK
    }
}
