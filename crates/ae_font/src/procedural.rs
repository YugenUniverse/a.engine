//! Glyphs drawn from geometry instead of taken from a font: box drawing
//! (U+2500–257F), block elements (U+2580–259F) and braille (U+2800–28FF).
//!
//! They fill the cell edge to edge, so lines and blocks join seamlessly at
//! any cell size; most fonts leave gaps or misalign them.

use crate::mask::Mask;

/// Draw `ch` into a `w × h` cell, or `None` if it is not a procedural glyph.
pub fn draw(ch: char, w: u32, h: u32) -> Option<Mask> {
    let c = ch as u32;
    let mut m = Mask::new(w, h);
    match c {
        0x2500..=0x257F => boxdraw(&mut m, c)?,
        0x2580..=0x259F => block(&mut m, c),
        0x2800..=0x28FF => braille(&mut m, c - 0x2800),
        _ => return None,
    }
    Some(m)
}

/// True if `draw` handles this character.
pub fn is_procedural(ch: char) -> bool {
    matches!(ch as u32, 0x2500..=0x259F | 0x2800..=0x28FF)
}

// ----- box drawing -------------------------------------------------------------

/// Arm weights per direction: 0 none, 1 light, 2 heavy, 3 double.
/// Order: up, down, left, right. Indexed by codepoint − 0x2500.
/// Dashes, arcs and diagonals are handled separately (entries are zero).
#[rustfmt::skip]
const ARMS: [[u8; 4]; 128] = [
    [0,0,1,1],[0,0,2,2],[1,1,0,0],[2,2,0,0], [0;4],[0;4],[0;4],[0;4],     // ─ ━ │ ┃ dashes
    [0;4],[0;4],[0;4],[0;4],                                               // dashes
    [0,1,0,1],[0,1,0,2],[0,2,0,1],[0,2,0,2],                               // ┌ ┍ ┎ ┏
    [0,1,1,0],[0,1,2,0],[0,2,1,0],[0,2,2,0],                               // ┐ ┑ ┒ ┓
    [1,0,0,1],[1,0,0,2],[2,0,0,1],[2,0,0,2],                               // └ ┕ ┖ ┗
    [1,0,1,0],[1,0,2,0],[2,0,1,0],[2,0,2,0],                               // ┘ ┙ ┚ ┛
    [1,1,0,1],[1,1,0,2],[2,1,0,1],[1,2,0,1],[2,2,0,1],[2,1,0,2],[1,2,0,2],[2,2,0,2], // ├ ┝ ┞ ┟ ┠ ┡ ┢ ┣
    [1,1,1,0],[1,1,2,0],[2,1,1,0],[1,2,1,0],[2,2,1,0],[2,1,2,0],[1,2,2,0],[2,2,2,0], // ┤ ┥ ┦ ┧ ┨ ┩ ┪ ┫
    [0,1,1,1],[0,1,2,1],[0,1,1,2],[0,1,2,2],[0,2,1,1],[0,2,2,1],[0,2,1,2],[0,2,2,2], // ┬ ┭ ┮ ┯ ┰ ┱ ┲ ┳
    [1,0,1,1],[1,0,2,1],[1,0,1,2],[1,0,2,2],[2,0,1,1],[2,0,2,1],[2,0,1,2],[2,0,2,2], // ┴ ┵ ┶ ┷ ┸ ┹ ┺ ┻
    [1,1,1,1],[1,1,2,1],[1,1,1,2],[1,1,2,2],[2,1,1,1],[1,2,1,1],[2,2,1,1],[2,1,2,1], // ┼ ┽ ┾ ┿ ╀ ╁ ╂ ╃
    [2,1,1,2],[1,2,2,1],[1,2,1,2],[2,1,2,2],[1,2,2,2],[2,2,2,1],[2,2,1,2],[2,2,2,2], // ╄ ╅ ╆ ╇ ╈ ╉ ╊ ╋
    [0;4],[0;4],[0;4],[0;4],                                               // ╌ ╍ ╎ ╏ dashes
    [0,0,3,3],[3,3,0,0],                                                   // ═ ║
    [0,1,0,3],[0,3,0,1],[0,3,0,3],                                         // ╒ ╓ ╔
    [0,1,3,0],[0,3,1,0],[0,3,3,0],                                         // ╕ ╖ ╗
    [1,0,0,3],[3,0,0,1],[3,0,0,3],                                         // ╘ ╙ ╚
    [1,0,3,0],[3,0,1,0],[3,0,3,0],                                         // ╛ ╜ ╝
    [1,1,0,3],[3,3,0,1],[3,3,0,3],                                         // ╞ ╟ ╠
    [1,1,3,0],[3,3,1,0],[3,3,3,0],                                         // ╡ ╢ ╣
    [0,1,3,3],[0,3,1,1],[0,3,3,3],                                         // ╤ ╥ ╦
    [1,0,3,3],[3,0,1,1],[3,0,3,3],                                         // ╧ ╨ ╩
    [1,1,3,3],[3,3,1,1],[3,3,3,3],                                         // ╪ ╫ ╬
    [0;4],[0;4],[0;4],[0;4],                                               // ╭ ╮ ╯ ╰ arcs
    [0;4],[0;4],[0;4],                                                     // ╱ ╲ ╳
    [0,0,1,0],[1,0,0,0],[0,0,0,1],[0,1,0,0],                               // ╴ ╵ ╶ ╷
    [0,0,2,0],[2,0,0,0],[0,0,0,2],[0,2,0,0],                               // ╸ ╹ ╺ ╻
    [0,0,1,2],[1,2,0,0],[0,0,2,1],[2,1,0,0],                               // ╼ ╽ ╾ ╿
];

/// Line thicknesses for a cell: (light, heavy).
fn thickness(w: u32) -> (i32, i32) {
    let t1 = ((w as i32 + 2) / 8).max(1);
    (t1, t1 * 2)
}

/// Draws along a "main" axis with a perpendicular "cross" axis, so the same
/// code handles horizontal arms and (transposed) vertical arms.
struct Axis<'a> {
    m: &'a mut Mask,
    transpose: bool,
}

impl Axis<'_> {
    fn fill(&mut self, a0: i32, a1: i32, b0: i32, b1: i32) {
        if self.transpose {
            self.m.fill(b0, a0, b1, a1);
        } else {
            self.m.fill(a0, b0, a1, b1);
        }
    }
}

/// Draw the two arms along one axis.
/// `near`/`far`: arms at the start/end of the main axis.
/// `lo`/`hi`: perpendicular arms on the low/high side of the cross axis.
#[allow(clippy::too_many_arguments)]
fn arms(ax: &mut Axis, main: i32, cross: i32, t1: i32, t2: i32, near: u8, far: u8, lo: u8, hi: u8) {
    let pc = |len: i32, t: i32| (len - t) / 2;
    let th = |w: u8| if w == 2 { t2 } else { t1 };
    // Where the perpendicular double lines sit along the main axis.
    let (m_lo, m_hi) = (pc(main, t1) - t1, pc(main, t1) + t1);
    // Where our own double lines sit across.
    let (c_lo, c_hi) = (pc(cross, t1) - t1, pc(cross, t1) + t1);
    let perp_t = [lo, hi].iter().filter(|&&w| w == 1 || w == 2).map(|&w| th(w)).max().unwrap_or(0);

    // (end of the near arm, start of the far arm) when meeting a single/heavy line.
    let meet_single = |t: i32| {
        let p = pc(main, t);
        (p + t, p)
    };

    for (arm, other, is_near) in [(near, far, true), (far, near, false)] {
        let draw = |ax: &mut Axis, (end_near, start_far): (i32, i32), b0: i32, b1: i32| {
            if is_near {
                ax.fill(0, end_near, b0, b1);
            } else {
                ax.fill(start_far, main, b0, b1);
            }
        };
        match arm {
            1 | 2 => {
                let t = th(arm);
                let b0 = pc(cross, t);
                let ext = if lo == 3 || hi == 3 {
                    if lo == 3 && hi == 3 && other == 0 {
                        (m_lo + t1, m_hi) // T into a double line: stop at the nearer line
                    } else {
                        (m_hi + t1, m_lo) // corner or crossing: reach the far line
                    }
                } else {
                    meet_single(t.max(perp_t))
                };
                draw(ax, ext, b0, b0 + t);
            }
            3 => {
                for (pos, s, o) in [(c_lo, lo, hi), (c_hi, hi, lo)] {
                    let ext = match (s, o) {
                        (3, _) => (m_lo + t1, m_hi),            // inner corner
                        (1 | 2, _) => meet_single(th(s)),
                        (0, 3) => (m_hi + t1, m_lo),            // outer corner
                        (0, 1 | 2) => meet_single(th(o)),
                        _ => (m_hi + t1, m_lo),
                    };
                    draw(ax, ext, pos, pos + t1);
                }
            }
            _ => {}
        }
    }
}

fn dashes(m: &mut Mask, vertical: bool, heavy: bool, count: i32) {
    let (w, h) = (m.w as i32, m.h as i32);
    let (t1, t2) = thickness(m.w);
    let t = if heavy { t2 } else { t1 };
    let (main, cross) = if vertical { (h, w) } else { (w, h) };
    let b0 = (cross - t) / 2;
    let seg = main as f32 / count as f32;
    let gap = (seg / 3.0).max(1.0);
    let mut ax = Axis { m, transpose: vertical };
    for i in 0..count {
        let a0 = (i as f32 * seg + gap / 2.0).round() as i32;
        let a1 = ((i + 1) as f32 * seg - gap / 2.0).round() as i32;
        ax.fill(a0, a1, b0, b0 + t);
    }
}

fn arc(m: &mut Mask, sx: f32, sy: f32) {
    let (w, h) = (m.w as i32, m.h as i32);
    let (t1, _) = thickness(m.w);
    let (px, py) = ((w - t1) / 2, (h - t1) / 2);
    let (cx, cy) = (px as f32 + t1 as f32 / 2.0, py as f32 + t1 as f32 / 2.0);
    let rx = if sx > 0.0 { w as f32 - cx } else { cx };
    let ry = if sy > 0.0 { h as f32 - cy } else { cy };
    let r = rx.min(ry);
    let (ccx, ccy) = (cx + r * sx, cy + r * sy);
    let half = t1 as f32 / 2.0;
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            if (fx - ccx) * sx > 0.0 || (fy - ccy) * sy > 0.0 {
                continue;
            }
            let d = ((fx - ccx).powi(2) + (fy - ccy).powi(2)).sqrt();
            let a = (half + 0.5 - (d - r).abs()).clamp(0.0, 1.0);
            m.plot(x, y, (a * 255.0) as u8);
        }
    }
    // Straight parts from the arc ends to the cell edges.
    let ey = ccy.round() as i32;
    if sy > 0.0 { m.fill(px, ey, px + t1, h) } else { m.fill(px, 0, px + t1, ey) }
    let ex = ccx.round() as i32;
    if sx > 0.0 { m.fill(ex, py, w, py + t1) } else { m.fill(0, py, ex, py + t1) }
}

fn diagonal(m: &mut Mask, rising: bool) {
    let (w, h) = (m.w as f32, m.h as f32);
    let (t1, _) = thickness(m.w);
    // Line through (0, h)–(w, 0) when rising, else (0, 0)–(w, h).
    let (x0, y0, x1, y1) = if rising { (0.0, h, w, 0.0) } else { (0.0, 0.0, w, h) };
    let (dx, dy) = (x1 - x0, y1 - y0);
    let len = (dx * dx + dy * dy).sqrt();
    for y in 0..m.h as i32 {
        for x in 0..m.w as i32 {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((fx - x0) * dy - (fy - y0) * dx).abs() / len;
            let a = (t1 as f32 / 2.0 + 0.5 - d).clamp(0.0, 1.0);
            m.plot(x, y, (a * 255.0) as u8);
        }
    }
}

fn boxdraw(m: &mut Mask, c: u32) -> Option<()> {
    let i = (c - 0x2500) as usize;
    match c {
        0x2504..=0x250B => {
            let k = c - 0x2504; // ┄ ┅ ┆ ┇ (3 dashes) then ┈ ┉ ┊ ┋ (4)
            dashes(m, k % 4 >= 2, k % 2 == 1, if k < 4 { 3 } else { 4 });
        }
        0x254C..=0x254F => {
            let k = c - 0x254C; // ╌ ╍ ╎ ╏
            dashes(m, k >= 2, k % 2 == 1, 2);
        }
        0x256D => arc(m, 1.0, 1.0),   // ╭
        0x256E => arc(m, -1.0, 1.0),  // ╮
        0x256F => arc(m, -1.0, -1.0), // ╯
        0x2570 => arc(m, 1.0, -1.0),  // ╰
        0x2571 => diagonal(m, true),
        0x2572 => diagonal(m, false),
        0x2573 => {
            diagonal(m, true);
            diagonal(m, false);
        }
        _ => {
            let [u, d, l, r] = ARMS[i];
            if u | d | l | r == 0 {
                return None;
            }
            let (w, h) = (m.w as i32, m.h as i32);
            let (t1, t2) = thickness(m.w);
            arms(&mut Axis { m, transpose: false }, w, h, t1, t2, l, r, u, d);
            arms(&mut Axis { m, transpose: true }, h, w, t1, t2, u, d, l, r);
        }
    }
    Some(())
}

// ----- block elements ----------------------------------------------------------

fn block(m: &mut Mask, c: u32) {
    let (w, h) = (m.w as i32, m.h as i32);
    let eighth = |len: i32, k: i32| ((len * k) as f32 / 8.0).round() as i32;
    let (hx, hy) = (w / 2, h / 2);
    let quads = |m: &mut Mask, bits: u8| {
        if bits & 1 != 0 { m.fill(0, 0, hx, hy) }
        if bits & 2 != 0 { m.fill(hx, 0, w, hy) }
        if bits & 4 != 0 { m.fill(0, hy, hx, h) }
        if bits & 8 != 0 { m.fill(hx, hy, w, h) }
    };
    match c {
        0x2580 => m.fill(0, 0, w, hy),                                  // ▀
        0x2581..=0x2588 => m.fill(0, h - eighth(h, (c - 0x2580) as i32), w, h), // ▁..█
        0x2589..=0x258F => m.fill(0, 0, eighth(w, (0x2590 - c) as i32), h),     // ▉..▏
        0x2590 => m.fill(hx, 0, w, h),                                  // ▐
        0x2591..=0x2593 => {
            for y in 0..h {
                for x in 0..w {
                    let on = match c {
                        0x2591 => x % 2 == 0 && y % 2 == 0,              // ░ 25%
                        0x2592 => (x + y) % 2 == 0,                       // ▒ 50%
                        _ => !(x % 2 == 1 && y % 2 == 1),                 // ▓ 75%
                    };
                    if on {
                        m.plot(x, y, 255);
                    }
                }
            }
        }
        0x2594 => m.fill(0, 0, w, eighth(h, 1)),                         // ▔
        0x2595 => m.fill(w - eighth(w, 1), 0, w, h),                     // ▕
        _ => {
            // Quadrants ▖▗▘▙▚▛▜▝▞▟ (bits: UL=1, UR=2, LL=4, LR=8).
            const Q: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            quads(m, Q[(c - 0x2596) as usize]);
        }
    }
}

// ----- braille -------------------------------------------------------------------

fn braille(m: &mut Mask, bits: u32) {
    let (w, h) = (m.w as f32, m.h as f32);
    // Bit → (column, row) in the 2×4 dot grid.
    const DOTS: [(u32, u32); 8] = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
    let s = ((w / 2.0).min(h / 4.0) * 0.55).round().max(1.0) as i32;
    for (bit, &(col, row)) in DOTS.iter().enumerate() {
        if bits & (1 << bit) == 0 {
            continue;
        }
        let cx = (w * (0.25 + 0.5 * col as f32)).round() as i32;
        let cy = (h * (0.125 + 0.25 * row as f32)).round() as i32;
        m.fill(cx - s / 2, cy - s / 2, cx - s / 2 + s, cy - s / 2 + s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn txt(ch: char, w: u32, h: u32) -> String {
        draw(ch, w, h).unwrap().to_text()
    }

    #[test]
    fn light_lines_and_corners() {
        assert_eq!(txt('─', 4, 4), "....\n####\n....\n....\n");
        assert_eq!(txt('│', 4, 4), ".#..\n.#..\n.#..\n.#..\n");
        assert_eq!(txt('┌', 4, 4), "....\n.###\n.#..\n.#..\n");
        assert_eq!(txt('┼', 4, 4), ".#..\n####\n.#..\n.#..\n");
    }

    #[test]
    fn double_corner_nests() {
        // Outer line meets outer, inner meets inner.
        assert_eq!(
            txt('╔', 8, 8),
            "........\n........\n..######\n..#.....\n..#.####\n..#.#...\n..#.#...\n..#.#...\n"
        );
    }

    #[test]
    fn double_cross_has_four_corners() {
        // Four separate corners: nothing runs through the middle row or column.
        let t = txt('╬', 8, 8);
        let rows: Vec<&str> = t.lines().collect();
        assert_eq!(rows[0], "..#.#...");
        assert_eq!(rows[2], "###.####");
        assert_eq!(rows[3], "........");
        assert_eq!(rows[4], "###.####");
    }

    #[test]
    fn mixed_single_double() {
        // ╪: the single vertical passes through both double lines.
        let t = txt('╪', 8, 8);
        for row in t.lines() {
            assert_eq!(&row[3..4], "#", "{t}");
        }
    }

    #[test]
    fn blocks() {
        assert_eq!(txt('▀', 2, 4), "##\n##\n..\n..\n");
        assert_eq!(txt('▐', 4, 2), "..##\n..##\n");
        assert_eq!(txt('▚', 2, 2), "#.\n.#\n");
        assert_eq!(txt('█', 2, 2), "##\n##\n");
        assert_eq!(txt('▁', 2, 8), "..\n..\n..\n..\n..\n..\n..\n##\n");
    }

    #[test]
    fn braille_dots() {
        let full = draw('⣿', 8, 16).unwrap();
        let none = draw('⠀', 8, 16).unwrap();
        assert!(none.is_empty());
        assert!(!full.is_empty());
        let one = draw('⠁', 8, 16).unwrap(); // dot 1: top-left
        assert!(one.get(2, 2) > 0 && one.get(6, 14) == 0);
    }

    #[test]
    fn every_box_glyph_draws() {
        for c in 0x2500..=0x259F {
            let ch = char::from_u32(c).unwrap();
            let m = draw(ch, 10, 20).unwrap_or_else(|| panic!("U+{c:04X} not drawn"));
            assert!(!m.is_empty(), "U+{c:04X} is empty");
        }
    }
}
