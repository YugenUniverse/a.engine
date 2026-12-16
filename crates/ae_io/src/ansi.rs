//! ANSI art, both kinds:
//!
//! - **Classic** (`.ans` from the BBS days, PabloDraw, Moebius): CP437
//!   bytes, 16 colours (bold makes the foreground bright), lines wrapping
//!   at 80 columns (or the width the SAUCE record at the end gives).
//! - **Modern** (`cat` in a terminal): UTF-8, 256 and 24-bit colours, bold,
//!   italic, underline as attributes.
//!
//! [`read`] takes either (UTF-8 if the bytes are, else CP437). [`write()`]
//! writes the modern kind (nothing lost but alpha); [`write_classic`] the
//! classic (CP437, the nearest of the 16 colours, a SAUCE record).

use ae_core::{Cell, CellFlags, Grid, Rgba, cp437, pt};

/// Most columns and rows [`read`] keeps: cursor moves past them (a
/// corrupt file, `ESC[999999999C`) drop what is drawn there.
pub const MAX_SIDE: usize = 4096;

/// The 16 colours of the VGA text mode (and classic ANSI art).
pub const VGA: [Rgba; 16] = [
    Rgba::rgb(0, 0, 0),
    Rgba::rgb(170, 0, 0),
    Rgba::rgb(0, 170, 0),
    Rgba::rgb(170, 85, 0),
    Rgba::rgb(0, 0, 170),
    Rgba::rgb(170, 0, 170),
    Rgba::rgb(0, 170, 170),
    Rgba::rgb(170, 170, 170),
    Rgba::rgb(85, 85, 85),
    Rgba::rgb(255, 85, 85),
    Rgba::rgb(85, 255, 85),
    Rgba::rgb(255, 255, 85),
    Rgba::rgb(85, 85, 255),
    Rgba::rgb(255, 85, 255),
    Rgba::rgb(85, 255, 255),
    Rgba::rgb(255, 255, 255),
];

/// Colour `i` of the 256 (16 as VGA, a 6×6×6 cube, 24 greys).
pub fn xterm(i: u8) -> Rgba {
    match i {
        0..=15 => VGA[i as usize],
        16..=231 => {
            let i = i - 16;
            let l = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Rgba::rgb(l(i / 36), l(i / 6 % 6), l(i % 6))
        }
        _ => {
            let v = 8 + (i - 232) * 10;
            Rgba::rgb(v, v, v)
        }
    }
}

/// The SAUCE record's width and height, if the bytes end with one.
pub fn sauce(bytes: &[u8]) -> Option<(u16, u16)> {
    let rec = bytes.get(bytes.len().checked_sub(128)?..)?;
    if &rec[..7] != b"SAUCE00" {
        return None;
    }
    let w = u16::from_le_bytes([rec[96], rec[97]]);
    let h = u16::from_le_bytes([rec[98], rec[99]]);
    Some((w, h))
}

#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Default,
    Index(u8),
    Rgb(Rgba),
}

struct Pen {
    fg: Ink,
    bg: Ink,
    bold: bool,
    flags: CellFlags,
    reverse: bool,
}

impl Pen {
    fn new() -> Self {
        Self { fg: Ink::Default, bg: Ink::Default, bold: false, flags: CellFlags::empty(), reverse: false }
    }

    /// The colours a glyph is drawn in (classic: bold brightens).
    fn colors(&self, classic: bool) -> (Rgba, Rgba) {
        let fg = match self.fg {
            Ink::Default => VGA[if classic && self.bold { 15 } else { 7 }],
            Ink::Index(i) if classic && self.bold && i < 8 => VGA[i as usize + 8],
            Ink::Index(i) => xterm(i),
            Ink::Rgb(c) => c,
        };
        let bg = match self.bg {
            Ink::Default => Rgba::TRANSPARENT,
            Ink::Index(i) => xterm(i),
            Ink::Rgb(c) => c,
        };
        if self.reverse { (if bg.a == 0 { Rgba::BLACK } else { bg }, fg) } else { (fg, bg) }
    }

    fn sgr(&mut self, ps: &[u32]) {
        let mut i = 0;
        if ps.is_empty() {
            *self = Pen::new();
        }
        while i < ps.len() {
            match ps[i] {
                0 => *self = Pen::new(),
                1 => self.bold = true,
                2 => self.flags |= CellFlags::DIM,
                3 => self.flags |= CellFlags::ITALIC,
                4 => self.flags |= CellFlags::UNDERLINE,
                5 | 6 => self.flags |= CellFlags::BLINK,
                7 => self.reverse = true,
                21 | 22 => {
                    self.bold = false;
                    self.flags -= CellFlags::DIM;
                }
                23 => self.flags -= CellFlags::ITALIC,
                24 => self.flags -= CellFlags::UNDERLINE,
                25 => self.flags -= CellFlags::BLINK,
                27 => self.reverse = false,
                n @ 30..=37 => self.fg = Ink::Index((n - 30) as u8),
                n @ 90..=97 => self.fg = Ink::Index((n - 90 + 8) as u8),
                39 => self.fg = Ink::Default,
                n @ 40..=47 => self.bg = Ink::Index((n - 40) as u8),
                n @ 100..=107 => self.bg = Ink::Index((n - 100 + 8) as u8),
                49 => self.bg = Ink::Default,
                n @ (38 | 48) => {
                    let ink = match ps.get(i + 1) {
                        Some(5) => {
                            i += 2;
                            ps.get(i).map(|&c| Ink::Index(c.min(255) as u8))
                        }
                        Some(2) => {
                            i += 4;
                            let c = |k: usize| ps.get(k).map_or(0, |&v| v.min(255) as u8);
                            Some(Ink::Rgb(Rgba::rgb(c(i - 2), c(i - 1), c(i))))
                        }
                        _ => None,
                    };
                    if let Some(ink) = ink {
                        if n == 38 {
                            self.fg = ink;
                        } else {
                            self.bg = ink;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

/// A grid from ANSI art (either kind). `width`: where lines wrap (None:
/// the SAUCE record's, else 80 for classic art and no wrapping for UTF-8).
pub fn read(bytes: &[u8], width: Option<usize>) -> Grid {
    let sauce_w = sauce(bytes).map(|(w, _)| w as usize).filter(|&w| w > 0);
    // (The art ends at the first ^Z: the SAUCE record and comments follow.)
    let body = match bytes.iter().position(|&b| b == 0x1a) {
        Some(i) => &bytes[..i],
        None => bytes,
    };
    let utf8 = std::str::from_utf8(body).ok().filter(|s| !s.is_ascii() || sauce_w.is_none());
    let classic = utf8.is_none();
    let chars: Vec<char> = match utf8 {
        Some(s) => s.chars().collect(),
        None => body.iter().map(|&b| cp437::to_char(b)).collect(),
    };
    // (to_char turns control bytes into pictures: the escapes and line
    // ends are read from the bytes' own values below.)
    let code = |i: usize| if classic { body[i] as u32 } else { chars[i] as u32 };
    let wrap = width.or(sauce_w).or(if classic { Some(80) } else { None });
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let (mut x, mut y) = (0usize, 0usize);
    let mut saved = (0, 0);
    let mut pen = Pen::new();
    let mut i = 0;
    let put = |rows: &mut Vec<Vec<Cell>>, x: usize, y: usize, c: Cell| {
        if x >= MAX_SIDE || y >= MAX_SIDE {
            return;
        }
        if rows.len() <= y {
            rows.resize(y + 1, Vec::new());
        }
        let r = &mut rows[y];
        if r.len() <= x {
            r.resize(x + 1, Cell::TRANSPARENT);
        }
        r[x] = c;
    };
    while i < chars.len() {
        let c = code(i);
        i += 1;
        match c {
            0x1b if i < chars.len() && code(i) == '[' as u32 => {
                i += 1;
                let start = i;
                while i < chars.len() && !(0x40..=0x7e).contains(&code(i)) {
                    i += 1;
                }
                if i >= chars.len() {
                    break;
                }
                let fin = code(i) as u8 as char;
                let params: String = (start..i).map(|k| char::from_u32(code(k)).unwrap_or(' ')).collect();
                i += 1;
                if params.starts_with('?') {
                    continue;
                }
                let ps: Vec<u32> = params.split(';').filter_map(|p| p.parse().ok()).collect();
                let n = ps.first().copied().unwrap_or(1).max(1) as usize;
                match fin {
                    'm' => pen.sgr(&ps),
                    'C' => x += n,
                    'D' => x = x.saturating_sub(n),
                    'A' => y = y.saturating_sub(n),
                    'B' => y += n,
                    'H' | 'f' => {
                        y = ps.first().copied().unwrap_or(1).max(1) as usize - 1;
                        x = ps.get(1).copied().unwrap_or(1).max(1) as usize - 1;
                    }
                    's' => saved = (x, y),
                    'u' => (x, y) = saved,
                    'J' if ps.first() == Some(&2) => {
                        rows.clear();
                        (x, y) = (0, 0);
                    }
                    'K' => {
                        if let Some(r) = rows.get_mut(y) {
                            r.truncate(x);
                        }
                    }
                    _ => {}
                }
            }
            0x1b => {}
            0x0d => x = 0,
            0x0a => {
                y += 1;
                // (Unix line ends: a lone LF goes back to the start too.)
                x = 0;
            }
            0x09 => x = (x / 8 + 1) * 8,
            _ => {
                if let Some(w) = wrap
                    && x >= w
                {
                    x = 0;
                    y += 1;
                }
                let glyph = if classic { cp437::to_char(c as u8) } else { char::from_u32(c).unwrap_or('?') };
                let (fg, bg) = pen.colors(classic);
                let mut flags = pen.flags;
                if !classic && pen.bold {
                    flags |= CellFlags::BOLD;
                }
                let cell = if glyph == ' ' && bg.a == 0 { Cell::TRANSPARENT } else { Cell { glyph, fg, bg, flags } };
                put(&mut rows, x, y, cell);
                x += 1;
            }
        }
    }
    // (A last empty line from a final line end isn't art.)
    while rows.last().is_some_and(|r| r.iter().all(|c| *c == Cell::TRANSPARENT)) && rows.len() > 1 {
        rows.pop();
    }
    let w = wrap.unwrap_or(0).max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
    let w = if classic { w } else { rows.iter().map(Vec::len).max().unwrap_or(0).max(1) };
    let mut g = Grid::transparent(w as i32, rows.len().max(1) as i32);
    for (y, r) in rows.iter().enumerate() {
        for (x, c) in r.iter().enumerate() {
            g.set(pt(x as i32, y as i32), *c);
        }
    }
    g
}

/// The grid as modern ANSI (UTF-8, 24-bit colours and attributes; a
/// transparent background is the terminal's own).
pub fn write(g: &Grid) -> String {
    let mut out = String::new();
    for y in 0..g.height() {
        let row = g.row(y);
        let end = row.iter().rposition(|c| *c != Cell::TRANSPARENT).map_or(0, |i| i + 1);
        let mut last: Option<(Rgba, Rgba, CellFlags)> = None;
        for c in &row[..end] {
            let key = (c.fg, c.bg, c.flags);
            if last != Some(key) {
                out.push_str("\x1b[0");
                for (f, n) in [
                    (CellFlags::BOLD, 1),
                    (CellFlags::DIM, 2),
                    (CellFlags::ITALIC, 3),
                    (CellFlags::UNDERLINE, 4),
                    (CellFlags::BLINK, 5),
                    (CellFlags::REVERSE, 7),
                ] {
                    if c.flags.contains(f) {
                        out.push_str(&format!(";{n}"));
                    }
                }
                if c.fg.a > 0 {
                    out.push_str(&format!(";38;2;{};{};{}", c.fg.r, c.fg.g, c.fg.b));
                }
                if c.bg.a > 0 {
                    out.push_str(&format!(";48;2;{};{};{}", c.bg.r, c.bg.g, c.bg.b));
                }
                out.push('m');
                last = Some(key);
            }
            out.push(if c.glyph == '\0' { ' ' } else { c.glyph });
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

/// The nearest of the first `n` VGA colours.
fn nearest(c: Rgba, n: usize) -> u8 {
    let d = |k: &Rgba| {
        let (dr, dg, db) = (c.r as i32 - k.r as i32, c.g as i32 - k.g as i32, c.b as i32 - k.b as i32);
        // (Weighted for the eye: green counts most.)
        3 * dr * dr + 4 * dg * dg + 2 * db * db
    };
    (0..n).min_by_key(|&i| d(&VGA[i])).unwrap_or(0) as u8
}

/// The grid as classic ANSI art: CP437 bytes (`?` for glyphs it lacks),
/// the nearest of the 16 colours (the 8 dark ones for backgrounds), CR LF
/// line ends, and a SAUCE record with the size and `title`.
pub fn write_classic(g: &Grid, title: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..g.height() {
        let mut last: Option<(u8, u8)> = None;
        out.extend_from_slice(b"\x1b[0m");
        for c in g.row(y) {
            let fg = if c.fg.a == 0 { 7 } else { nearest(c.fg, 16) };
            let bg = if c.bg.a == 0 { 0 } else { nearest(c.bg, 8) };
            if last != Some((fg, bg)) {
                let bold = if fg >= 8 { ";1" } else { "" };
                out.extend_from_slice(format!("\x1b[0{bold};{};{}m", 30 + fg % 8, 40 + bg).as_bytes());
                last = Some((fg, bg));
            }
            let glyph = if c.glyph == '\0' { ' ' } else { c.glyph };
            let b = cp437::from_char(glyph).unwrap_or(b'?');
            // (Control bytes would be read as such: the picture for 0x1b
            // is a left arrow, written as `?` would lose it, so `<`.)
            out.push(match b {
                0x1b => b'<',
                0x0a | 0x0d | 0x1a | 0x09 => b'?',
                b => b,
            });
        }
        out.extend_from_slice(b"\x1b[0m\r\n");
    }
    out.push(0x1a);
    let mut rec = [0u8; 128];
    rec[..7].copy_from_slice(b"SAUCE00");
    let field = |rec: &mut [u8; 128], at: usize, len: usize, s: &str| {
        let b: Vec<u8> = s.chars().map(|c| cp437::from_char(c).unwrap_or(b'?')).take(len).collect();
        rec[at..at + len].fill(b' ');
        rec[at..at + b.len()].copy_from_slice(&b);
    };
    field(&mut rec, 7, 35, title);
    field(&mut rec, 42, 20, "");
    field(&mut rec, 62, 20, "");
    field(&mut rec, 82, 8, "        ");
    rec[90..94].copy_from_slice(&((out.len() - 1) as u32).to_le_bytes());
    rec[94] = 1; // character
    rec[95] = 1; // ANSi
    rec[96..98].copy_from_slice(&(g.width() as u16).to_le_bytes());
    rec[98..100].copy_from_slice(&(g.height() as u16).to_le_bytes());
    out.extend_from_slice(&rec);
    out
}
