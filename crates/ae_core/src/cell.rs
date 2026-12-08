//! The cell: one glyph with a foreground and background color.

use crate::color::Rgba;

bitflags::bitflags! {
    /// Text attributes. Backends render what they support.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct CellFlags: u8 {
        const BOLD      = 1 << 0;
        const DIM       = 1 << 1;
        const ITALIC    = 1 << 2;
        const UNDERLINE = 1 << 3;
        const REVERSE   = 1 << 4;
        const BLINK     = 1 << 5;
    }
}

/// One character cell of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub glyph: char,
    pub fg: Rgba,
    pub bg: Rgba,
    pub flags: CellFlags,
}

impl Cell {
    /// A fully transparent cell: blitting it with `Blend::Over` changes nothing.
    pub const TRANSPARENT: Cell = Cell::new(' ', Rgba::TRANSPARENT, Rgba::TRANSPARENT);
    /// A blank opaque black cell: the default screen content.
    pub const BLANK: Cell = Cell::new(' ', Rgba::WHITE, Rgba::BLACK);

    pub const fn new(glyph: char, fg: Rgba, bg: Rgba) -> Self {
        Self { glyph, fg, bg, flags: CellFlags::empty() }
    }

    pub const fn with_flags(self, flags: CellFlags) -> Self {
        Self { flags, ..self }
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
