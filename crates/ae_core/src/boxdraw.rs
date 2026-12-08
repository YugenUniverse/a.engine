//! Box-drawing glyphs that join automatically (`┌─┬─┐`, `╠═╬═╣`, ...).
//!
//! Each box glyph is described by a 4-bit connection mask. Drawing a line
//! over an existing box glyph ORs the masks, so crossings and T-junctions
//! come out right without any special casing.

/// Connects upward.
pub const UP: u8 = 1;
/// Connects downward.
pub const DOWN: u8 = 2;
/// Connects to the left.
pub const LEFT: u8 = 4;
/// Connects to the right.
pub const RIGHT: u8 = 8;

/// Line style for frames and lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BoxStyle {
    #[default]
    Light,
    Rounded,
    Heavy,
    Double,
    /// `+-|`, for fonts without box glyphs.
    Ascii,
}

// Indexed by mask: UP=1, DOWN=2, LEFT=4, RIGHT=8.
const LIGHT: [char; 16] = [
    ' ', '╵', '╷', '│', '╴', '┘', '┐', '┤', '╶', '└', '┌', '├', '─', '┴', '┬', '┼',
];
const ROUNDED: [char; 16] = [
    ' ', '╵', '╷', '│', '╴', '╯', '╮', '┤', '╶', '╰', '╭', '├', '─', '┴', '┬', '┼',
];
const HEAVY: [char; 16] = [
    ' ', '╹', '╻', '┃', '╸', '┛', '┓', '┫', '╺', '┗', '┏', '┣', '━', '┻', '┳', '╋',
];
const DOUBLE: [char; 16] = [
    ' ', '║', '║', '║', '═', '╝', '╗', '╣', '═', '╚', '╔', '╠', '═', '╩', '╦', '╬',
];
const ASCII: [char; 16] = [
    ' ', '|', '|', '|', '-', '+', '+', '+', '-', '+', '+', '+', '-', '+', '+', '+',
];

impl BoxStyle {
    fn table(self) -> &'static [char; 16] {
        match self {
            BoxStyle::Light => &LIGHT,
            BoxStyle::Rounded => &ROUNDED,
            BoxStyle::Heavy => &HEAVY,
            BoxStyle::Double => &DOUBLE,
            BoxStyle::Ascii => &ASCII,
        }
    }

    /// The glyph for a connection mask in this style.
    pub fn glyph(self, mask: u8) -> char {
        self.table()[(mask & 15) as usize]
    }
}

/// The connection mask of a box glyph, or `None` if `ch` is not one.
///
/// ASCII `+-|` only count when `ascii` is true, so plain text such as
/// "-" in a sentence is not treated as a line.
pub fn decode(ch: char, ascii: bool) -> Option<u8> {
    let tables: &[&[char; 16]] =
        if ascii { &[&ASCII] } else { &[&LIGHT, &ROUNDED, &HEAVY, &DOUBLE] };
    // A glyph can appear for several masks (`║` is a stub and a full line):
    // pick the mask with the most connections.
    tables
        .iter()
        .flat_map(|t| (1u8..16).filter(move |&m| t[m as usize] == ch))
        .max_by_key(|m| m.count_ones())
}

/// The glyph that results from adding `mask` connections to `existing`.
pub fn join(existing: char, mask: u8, style: BoxStyle) -> char {
    let old = decode(existing, style == BoxStyle::Ascii).unwrap_or(0);
    style.glyph(old | mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_prefers_full_lines() {
        assert_eq!(decode('║', false), Some(UP | DOWN));
        assert_eq!(decode('─', false), Some(LEFT | RIGHT));
        assert_eq!(decode('╭', false), Some(DOWN | RIGHT));
        assert_eq!(decode('a', false), None);
        assert_eq!(decode('-', false), None);
        assert_eq!(decode('-', true), Some(LEFT | RIGHT));
    }

    #[test]
    fn joins() {
        assert_eq!(join('│', LEFT | RIGHT, BoxStyle::Light), '┼');
        assert_eq!(join('│', RIGHT, BoxStyle::Light), '├');
        assert_eq!(join('═', UP | DOWN, BoxStyle::Double), '╬');
        assert_eq!(join(' ', DOWN | RIGHT, BoxStyle::Rounded), '╭');
        assert_eq!(join('x', LEFT | RIGHT, BoxStyle::Heavy), '━');
    }
}
