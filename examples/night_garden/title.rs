//! The title: one lantern swinging in the dark over the word LANTERNS,
//! its light sweeping across the letters, embers rising from it. Drawn in
//! the grid alone (no 3D frame), as a function of time: nothing to keep.

use aengine::prelude::*;

/// The wordmark's letters, drawn by hand (`X`: filled), 9 rows tall.
const GLYPHS: [(char, [&str; 9]); 7] = [
    (
        'L',
        [
            "XXX       ",
            "XXX       ",
            "XXX       ",
            "XXX       ",
            "XXX       ",
            "XXX       ",
            "XXX       ",
            "XXXXXXXXXX",
            "XXXXXXXXXX",
        ],
    ),
    (
        'A',
        [
            "    XXXX    ",
            "   XXXXXX   ",
            "  XXX  XXX  ",
            "  XXX  XXX  ",
            " XXX    XXX ",
            " XXXXXXXXXX ",
            "XXX      XXX",
            "XXX      XXX",
            "XXX      XXX",
        ],
    ),
    (
        'N',
        [
            "XXX      XXX",
            "XXXX     XXX",
            "XXXXX    XXX",
            "XXX XX   XXX",
            "XXX  XX  XXX",
            "XXX   XX XXX",
            "XXX    XXXXX",
            "XXX     XXXX",
            "XXX      XXX",
        ],
    ),
    (
        'T',
        [
            "XXXXXXXXXXXX",
            "XXXXXXXXXXXX",
            "    XXXX    ",
            "    XXXX    ",
            "    XXXX    ",
            "    XXXX    ",
            "    XXXX    ",
            "    XXXX    ",
            "    XXXX    ",
        ],
    ),
    (
        'E',
        [
            "XXXXXXXXXX",
            "XXXXXXXXXX",
            "XXX       ",
            "XXX       ",
            "XXXXXXXX  ",
            "XXX       ",
            "XXX       ",
            "XXXXXXXXXX",
            "XXXXXXXXXX",
        ],
    ),
    (
        'R',
        [
            "XXXXXXXXX  ",
            "XXXXXXXXXX ",
            "XXX     XXX",
            "XXX     XXX",
            "XXXXXXXXXX ",
            "XXXXXXXX   ",
            "XXX   XXX  ",
            "XXX    XXX ",
            "XXX     XXX",
        ],
    ),
    (
        'S',
        [
            " XXXXXXXXX ",
            "XXXXXXXXXXX",
            "XXX        ",
            "XXXX       ",
            " XXXXXXXXX ",
            "       XXXX",
            "        XXX",
            "XXXXXXXXXXX",
            " XXXXXXXXX ",
        ],
    ),
];

const WORD: &str = "LANTERNS";
const GAP: i32 = 2;
/// Rows of the wordmark.
pub const LOGO_ROWS: i32 = 9;

/// Letters for the wordmark's cells, sparse to dense: a cell's light picks
/// along it (with a little jitter), so the lit side reads solid.
const RAMP: &[char] = &[
    '.', ':', ';', 'i', 'r', 'c', 'v', 'x', 'z', 'n', 'u', 'o', 'a', 'e', 's', 'k', 'h', 'b', 'd', 'p', 'q', 'A', 'U',
    'X', 'Z', 'O', 'Q', 'D', 'G', 'H', 'K', 'B', 'M', 'W', '%', '&', '8', '#', '@',
];

fn glyph(c: char) -> &'static [&'static str; 9] {
    &GLYPHS.iter().find(|(g, _)| *g == c).expect("a letter of the word").1
}

/// The wordmark's width in cells.
pub fn logo_width() -> i32 {
    WORD.chars().map(|c| glyph(c)[0].len() as i32).sum::<i32>() + GAP * (WORD.len() as i32 - 1)
}

/// The wordmark's cells, relative to its top left.
fn logo_cells() -> impl Iterator<Item = (i32, i32)> {
    let mut x0 = 0;
    WORD.chars().flat_map(move |c| {
        let g = glyph(c);
        let at = x0;
        x0 += g[0].len() as i32 + GAP;
        g.iter().enumerate().flat_map(move |(y, row)| {
            row.chars().enumerate().filter(|(_, ch)| *ch == 'X').map(move |(x, _)| (at + x as i32, y as i32))
        })
    })
}

/// A steady pseudo-random number in 0..1 for `i`.
fn hash(i: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B1) ^ 0x85EB_CA77;
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}

/// The flame's flicker, near 1.
fn flicker(t: f32) -> f32 {
    0.86 + 0.08 * (t * 13.0).sin() * (t * 3.7).sin() + 0.06 * (t * 29.0 + (t * 2.3).sin()).sin()
}

fn mix(a: (f32, f32, f32), b: (f32, f32, f32), k: f32) -> Rgba {
    let k = k.clamp(0.0, 1.0);
    let c = |a: f32, b: f32| (a + (b - a) * k).round().clamp(0.0, 255.0) as u8;
    rgb(c(a.0, b.0), c(a.1, b.1), c(a.2, b.2))
}

/// Where things are on a `w` × `h` grid at time `t`.
pub struct Layout {
    /// The wordmark's top left.
    pub logo: Point,
    /// The lantern's body (its flame), in cells (fractional).
    pub lantern: (f32, f32),
    /// Where its chain hangs from.
    pivot: (f32, f32),
}

impl Layout {
    pub fn new(w: i32, h: i32, t: f32) -> Self {
        let top = (h / 2 - LOGO_ROWS + 1).max(12);
        let logo = pt((w - logo_width()) / 2, top);
        // The chain hangs from above the screen; the lantern swings just
        // over the word (cells are twice as tall as wide: x swings twice
        // as far).
        let pivot = (w as f32 / 2.0, -8.0);
        let len = top as f32 + 6.5;
        let a = 0.42 * (t * 0.62).sin() + 0.03 * (t * 1.7).sin();
        let lantern = (pivot.0 + 2.0 * len * a.sin(), pivot.1 + len * a.cos() - 3.0);
        Layout { logo, lantern, pivot }
    }

    /// The first row under the wordmark.
    pub fn below(&self) -> i32 {
        self.logo.y + LOGO_ROWS
    }
}

/// How lit a cell is by the lantern at `l` (0..~1.3).
fn light(l: (f32, f32), x: f32, y: f32, t: f32) -> f32 {
    let (dx, dy) = ((x - l.0) * 0.5, y - l.1);
    let d2 = dx * dx + dy * dy;
    1.3 * flicker(t) / (1.0 + d2 / 150.0)
}

/// Put `ch` in `fg` at `p`, over the background already there (the glow).
fn put(s: &mut Grid, p: Point, ch: char, fg: Rgba) {
    if let Some(bg) = s.get(p).map(|c| c.bg) {
        s.set(p, Cell::new(ch, fg, bg));
    }
}

/// The lantern drawn at 2 fine cells per window cell: `G` glass (lit
/// from within), `F` the flame, `:` the glass's frame.
const LANTERN_FINE: [&str; 14] = [
    "     _/\\_     ",
    "     |  |     ",
    "   __|__|__   ",
    "  /========\\  ",
    " /__________\\ ",
    " |:GGGGGGGG:| ",
    " |:GGGGGGGG:| ",
    " |:GGG^^GGG:| ",
    " |:GG(FF)GG:| ",
    " |:GGG\\/GGG:| ",
    " |:GGGGGGGG:| ",
    " |__________| ",
    "  \\________/  ",
    "     \\__/     ",
];
/// The lantern at 3 fine cells per window cell.
const LANTERN_FINER: [&str; 18] = [
    "         .-.         ",
    "         | |         ",
    "      ___|_|___      ",
    "     /=========\\     ",
    "    /===========\\    ",
    "   /_____________\\   ",
    "   |:GGGGGGGGGGG:|   ",
    "   |:GGGGGGGGGGG:|   ",
    "   |:GGGGG^GGGGG:|   ",
    "   |:GGGG/G\\GGGG:|   ",
    "   |:GGG(GFG)GGG:|   ",
    "   |:GGGG\\_/GGGG:|   ",
    "   |:GGGGGGGGGGG:|   ",
    "   |:GGGGGGGGGGG:|   ",
    "   |_____________|   ",
    "    \\===========/    ",
    "     \\_________/     ",
    "        \\___/        ",
];
/// The same at one cell per window cell.
const LANTERN: [&str; 7] = ["  _|_  ", " /___\\ ", " |G.G| ", " |(F)| ", " |G'G| ", " |___| ", "  \\_/  "];

/// Draw the title's scene into `s` (all of it: the background too) for
/// a window grid of `window` cells, at `k` cells of `s` per window cell
/// each way (1: in the window's grid; 2: a finer layer under it, see
/// `GridLayer`). Positions are worked out in window cells, so the menu
/// (in the window's grid) lines up at any `k`.
pub fn draw(s: &mut Grid, t: f32, k: i32, window: (i32, i32)) {
    let kf = k as f32;
    let (w, h) = (s.width(), s.height());
    s.fill(s.rect(), Cell::new(' ', Rgba::WHITE, rgb(3, 4, 8)));
    let lay = Layout::new(window.0, window.1, t);
    let l = lay.lantern;
    // A cell of `s` in window cells (its middle).
    let at = |x: i32, y: i32| ((x as f32 + 0.5) / kf, (y as f32 + 0.5) / kf);
    let lit = |x: i32, y: i32| {
        let (wx, wy) = at(x, y);
        light(l, wx, wy, t)
    };
    // A point in window cells to a cell of `s`.
    let cell = |x: f32, y: f32| pt((x * kf).floor() as i32, (y * kf).floor() as i32);

    // Far fireflies, blinking in the dark below.
    for i in 0..(26 * k as u32) {
        let x = hash(i * 7 + 1) * window.0 as f32;
        let y = window.1 as f32 * (0.62 + 0.34 * hash(i * 7 + 2));
        let on = ((t * (0.4 + 0.5 * hash(i * 7 + 3)) + hash(i * 7 + 4) * 6.0).sin() * 0.5 + 0.5).powf(6.0);
        if on > 0.05 {
            let drift = (t * 0.3 + hash(i) * 9.0).sin() * 2.0;
            let c = mix((3.0, 4.0, 8.0), (120.0, 220.0, 110.0), on);
            put(s, cell(x + drift, y), if on > 0.5 { '•' } else { '·' }, c);
        }
    }

    // Dark blades along the foot, swaying: one per column of `s`.
    for x in 0..w {
        if hash(x as u32 * 3 + 11) < (0.62 - 0.2 * (kf - 1.0)).max(0.4) {
            continue;
        }
        let tall = 1 + (hash(x as u32 * 5 + 2) * 2.2 * kf) as i32;
        for j in 0..tall {
            let sway = (t * 0.9 + x as f32 * 0.11 / kf).sin();
            let ch = if j + 1 < tall {
                if k > 1 && j > 0 && sway.abs() > 0.5 { if sway > 0.0 { '/' } else { '\\' } } else { '|' }
            } else if sway > 0.35 {
                '/'
            } else if sway < -0.35 {
                '\\'
            } else {
                '\''
            };
            let c = mix((10.0, 22.0, 24.0), (26.0, 52.0, 44.0), hash(x as u32 * 7 + j as u32));
            put(s, pt(x, h - 1 - j), ch, c);
        }
    }

    // The wordmark, lit by the lantern: warm where it's near, a cold dim
    // shape where it isn't. Each of its cells is k × k cells of `s`.
    for (cx, cy) in logo_cells() {
        for (i, j) in (0..k).flat_map(|i| (0..k).map(move |j| (i, j))) {
            let (x, y) = ((lay.logo.x + cx) * k + i, (lay.logo.y + cy) * k + j);
            let b = lit(x, y);
            let jitter = (hash((x * 131 + y * 17) as u32) - 0.5) * 0.2;
            let v = (b * 0.85 + 0.12 + jitter).clamp(0.0, 1.0);
            let ch = RAMP[((v * (RAMP.len() - 1) as f32).round() as usize).min(RAMP.len() - 1)];
            // The shape is the background (solid, so the word reads), the
            // letters its texture, lighter than it.
            let (cold_bg, warm_bg, hot_bg) = ((16.0, 19.0, 32.0), (150.0, 74.0, 22.0), (235.0, 160.0, 70.0));
            let (cold_fg, warm_fg, hot_fg) = ((44.0, 52.0, 82.0), (255.0, 186.0, 96.0), (255.0, 240.0, 200.0));
            let k2 = (b - 0.15) / 0.75;
            let (fg, bg) = if b < 0.9 {
                (mix(cold_fg, warm_fg, k2), mix(cold_bg, warm_bg, k2))
            } else {
                let k3 = (b - 0.9) / 0.4;
                (mix(warm_fg, hot_fg, k3), mix(warm_bg, hot_bg, k3))
            };
            s.set(pt(x, y), Cell::new(ch, fg, bg));
        }
    }

    // The glow around the lantern, on the dark between the letters.
    for y in 0..h {
        for x in 0..w {
            let Some(c) = s.get(pt(x, y)).copied() else { continue };
            if c.glyph != ' ' {
                continue;
            }
            let g = ((lit(x, y) - 0.3) / 1.0).max(0.0);
            s.set(pt(x, y), Cell::new(' ', Rgba::WHITE, mix((3.0, 4.0, 8.0), (60.0, 28.0, 8.0), g * g * 1.6)));
        }
    }

    // Embers rising from the flame, drifting and dying out.
    for i in 0..(34 * k as u32) {
        let life = 2.5 + 2.5 * hash(i * 13 + 1);
        let age = ((t + hash(i * 13 + 2) * life) / life).fract();
        let side = (hash(i * 13 + 3) - 0.5) * 10.0;
        let x = l.0 + side * age + (t * 2.0 + i as f32).sin() * 1.5 * age;
        let y = l.1 - 1.0 - age * (10.0 + 8.0 * hash(i * 13 + 4));
        let heat = 1.0 - age;
        let ch = match age {
            a if a < 0.15 => '*',
            a if a < 0.35 => '+',
            a if a < 0.6 => '·',
            _ => '.',
        };
        let c = if heat > 0.5 {
            mix((255.0, 120.0, 30.0), (255.0, 220.0, 140.0), (heat - 0.5) * 2.0)
        } else {
            mix((40.0, 10.0, 4.0), (255.0, 120.0, 30.0), heat * 2.0)
        };
        let p = cell(x, y);
        if s.get(p).is_some_and(|c| c.glyph == ' ') {
            put(s, p, ch, c);
        }
    }

    // The chain, from above the screen down to the lantern's ring: links
    // turning as it goes.
    let ring = (l.0, l.1 - 4.0);
    let steps = ((ring.1 - lay.pivot.1).max(1.0) * kf) as i32;
    let links = if k > 1 { ['0', '|', 'o', '|'] } else { ['o', '|', 'o', '|'] };
    for n in 0..steps {
        let f = n as f32 / steps as f32;
        let (x, y) = (lay.pivot.0 + (ring.0 - lay.pivot.0) * f, lay.pivot.1 + (ring.1 - lay.pivot.1) * f);
        let b = light(l, x, y, t);
        put(s, cell(x, y), links[n as usize % 4], mix((40.0, 40.0, 50.0), (160.0, 116.0, 72.0), b));
    }

    // The lantern: a ring, a cap, glass glowing round the flame, a base.
    let flames = ['^', '*', '^', '¤', '*', '"'];
    let flame = flames[((t * 9.0) as usize + (t * 2.7) as usize) % flames.len()];
    let frame = rgb(156, 102, 54);
    let art: &[&str] = match k {
        1 => &LANTERN,
        2 => &LANTERN_FINE,
        _ => &LANTERN_FINER,
    };
    // Its flame row and column sit on the lantern's point.
    let (fr, fc) = art
        .iter()
        .enumerate()
        .find_map(|(r, row)| row.find('F').map(|c| (r as i32, c as i32)))
        .expect("a flame in the art");
    let origin = cell(l.0, l.1);
    let glow = flicker(t);
    for (r, row) in art.iter().enumerate() {
        // The glass: between the frame's `:`s (the small art has none:
        // there `G`, the flame and its marks are the glass).
        let glass = row.find(':').zip(row.rfind(':'));
        for (c, ch) in row.chars().enumerate() {
            if ch == ' ' {
                continue;
            }
            let inside = match glass {
                Some((a, b)) => a < c && c < b,
                None => matches!(ch, 'G' | 'F' | '.' | '\'' | '(' | ')') && r > 1,
            };
            let p = pt(origin.x + c as i32 - fc, origin.y + r as i32 - fr);
            let d = (((c as i32 - fc) as f32 * 0.5).powi(2) + ((r as i32 - fr) as f32).powi(2)).sqrt() / kf;
            let inner = mix((70.0, 30.0, 6.0), (240.0, 160.0, 64.0), glow - 0.1 - 0.35 * d);
            let (ch, fg, bg) = match ch {
                ':' => ('|', rgb(110, 72, 40), inner),
                'G' if inside => (' ', Rgba::WHITE, inner),
                'F' => (flame, rgb(255, 252, 230), inner),
                _ if inside => (ch, rgb(255, 226, 150), inner),
                '=' => ('=', rgb(120, 80, 44), s.get(p).map_or(Rgba::TRANSPARENT, |c| c.bg)),
                _ => (ch, frame, s.get(p).map_or(Rgba::TRANSPARENT, |c| c.bg)),
            };
            s.set(p, Cell::new(ch, fg, bg));
        }
    }
}

/// A line of text centred on row `y`, on the scene (the ending card).
pub fn line(s: &mut Grid, y: i32, text: &str, fg: Rgba) {
    let len = text.chars().count() as i32;
    s.print(pt((s.width() - len) / 2, y), text, fg, Rgba::TRANSPARENT);
}

/// The menu under the wordmark: no box, the words centered, the one in
/// focus warm between two marks. `focused` says which is.
pub fn menu_row(s: &mut Grid, y: i32, text: &str, focused: bool, t: f32) {
    let w = s.width();
    let len = text.chars().count() as i32;
    let x = (w - len) / 2;
    s.fill(Rect::new(x - 4, y, len + 8, 1), Cell::new(' ', Rgba::WHITE, Rgba::TRANSPARENT));
    if focused {
        let glow = 0.85 + 0.15 * flicker(t * 0.7);
        let fg = mix((0.0, 0.0, 0.0), (255.0, 205.0, 130.0), glow);
        s.print(pt(x, y), text, fg, Rgba::TRANSPARENT);
        s.print(pt(x - 3, y), "•", rgb(230, 140, 60), Rgba::TRANSPARENT);
        s.print(pt(x + len + 2, y), "•", rgb(230, 140, 60), Rgba::TRANSPARENT);
    } else {
        s.print(pt(x, y), text, rgb(104, 112, 136), Rgba::TRANSPARENT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wordmark_fits_the_window_and_every_letter_is_drawn() {
        for (c, g) in GLYPHS {
            assert!(g.iter().all(|r| r.len() == g[0].len()), "{c}: rows of one width");
        }
        assert!(logo_width() <= 150, "{}", logo_width());
        let lay = Layout::new(160, 50, 1.3);
        for k in [1, 2, 3] {
            let mut s = Grid::new(160 * k, 50 * k);
            draw(&mut s, 1.3, k, (160, 50));
            let lit = logo_cells()
                .filter(|&(x, y)| s.get(pt((lay.logo.x + x) * k, (lay.logo.y + y) * k)).is_some_and(|c| c.glyph != ' '))
                .count();
            assert_eq!(lit, logo_cells().count(), "every cell of the word has a letter (k {k})");
        }
        // The lantern swings: it isn't where it was a second later.
        assert_ne!(Layout::new(160, 50, 1.3).lantern, Layout::new(160, 50, 2.3).lantern);
    }
}
