//! Raster → glyphs: the "ASCII shader".
//!
//! Every grid cell covers a block of `sub.0 × sub.1` raster pixels (the
//! renderer was fitted with that sub-cell resolution). A [`Mode`] decides how
//! a block becomes a glyph with colors. Empty pixels (nothing drawn there)
//! leave the grid untouched unless the style asks for a solid background, so
//! 3D can be drawn over 2D maps and UI.

use std::sync::Arc;

use ae_core::{Grid, Point, Rect, Rgba};
use ae_font::Font;
use glam::Vec3;

use crate::render::Raster;

/// How a cell's pixels become a glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// A character by brightness from [`Style::ramp`] (" .:;=+*#%@").
    Ramp,
    /// Outline glyphs (`- | / \`) along depth, normal and brightness edges,
    /// with the ramp inside. The look of most "ASCII shader" videos.
    Edges,
    /// `▀` with two colors: double vertical resolution.
    HalfBlock,
    /// Quadrant blocks (`▘▝▖▗▚▞▙…`) with two colors: 2×2 per cell.
    Quadrant,
    /// Braille dots: 2×4 per cell, one color.
    Braille,
    /// The glyph whose shape matches the pixels best ([`Style::glyphs`]).
    Shapes,
}

impl Mode {
    pub const ALL: [Mode; 6] = [Mode::Ramp, Mode::Edges, Mode::HalfBlock, Mode::Quadrant, Mode::Braille, Mode::Shapes];

    /// A good sub-cell resolution (pixels per cell) for this mode.
    pub fn sub(self) -> (u32, u32) {
        match self {
            Mode::Ramp => (2, 2),
            Mode::Edges => (4, 4),
            Mode::HalfBlock => (1, 2),
            Mode::Quadrant => (2, 2),
            Mode::Braille => (2, 4),
            Mode::Shapes => (4, 6),
        }
    }

    /// Position in [`Mode::ALL`].
    pub fn index(self) -> usize {
        Mode::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Ramp => "ramp",
            Mode::Edges => "edges",
            Mode::HalfBlock => "half blocks",
            Mode::Quadrant => "quadrants",
            Mode::Braille => "braille",
            Mode::Shapes => "shapes",
        }
    }

    /// Parse a mode name (`ramp`, `edges`, `half`, `quad`, `braille`, `shapes`).
    pub fn parse(s: &str) -> Option<Mode> {
        Some(match s {
            "ramp" | "ascii" => Mode::Ramp,
            "edges" | "edge" => Mode::Edges,
            "half" | "halfblock" | "blocks" => Mode::HalfBlock,
            "quad" | "quadrant" | "quadrants" => Mode::Quadrant,
            "braille" => Mode::Braille,
            "shapes" | "shape" => Mode::Shapes,
            _ => return None,
        })
    }
}

/// Glyph color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorStyle {
    /// The scene's colors.
    Full,
    /// One color, brightness from the scene.
    Mono(Rgba),
    /// White/gray.
    Gray,
}

/// What goes behind glyphs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Background {
    /// Leave the grid's background as it is (3D over 2D).
    Keep,
    /// Fill the whole view with one color first.
    Solid(Rgba),
    /// Behind covered cells, the scene color darkened by this factor.
    Shade(f32),
}

/// Default brightness ramp, dark to bright.
pub const RAMP: &str = " .:;=+*#%@";
/// A longer ramp with finer steps.
pub const RAMP_LONG: &str = " .'`^\",:;Il!i><~+_-?][}{1)(|/tfjrxnuvczXYUJCLQ0OZmwqpdbkhao*#MW&8%B@$";

#[derive(Clone, Debug)]
pub struct Style {
    pub mode: Mode,
    /// Characters from dark to bright (Ramp, and inside Edges).
    pub ramp: Vec<char>,
    pub color: ColorStyle,
    pub background: Background,
    /// Ordered (Bayer) dithering: smoother gradients with few levels.
    pub dither: bool,
    /// Brightness multiplier, then gamma (< 1 brightens the darks).
    pub exposure: f32,
    pub gamma: f32,
    /// Edge sensitivity: lower finds more edges (Edges mode).
    pub edge_threshold: f32,
    /// Share of a cell's pixels that must be edges to draw an edge glyph.
    pub edge_fill: f32,
    /// Glyphs for horizontal, falling (`\`), vertical and rising (`/`) edges.
    pub edge_glyphs: [char; 4],
    /// Fixed edge color; `None` uses the bright surface color.
    pub edge_color: Option<Rgba>,
    /// Share of a cell that must be covered to draw it.
    pub min_coverage: f32,
    /// Shapes mode: cells whose brightness varies less than this are flat
    /// and use the ramp; only cells with structure are shape-matched.
    pub shape_contrast: f32,
    /// Brightness at which a braille dot turns on (with `dither`, the
    /// dither pattern is spread around it).
    pub dot_threshold: f32,
    /// Glyph shapes for [`Mode::Shapes`] (falls back to Ramp without).
    pub glyphs: Option<Arc<GlyphSet>>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            mode: Mode::Ramp,
            ramp: RAMP.chars().collect(),
            color: ColorStyle::Full,
            background: Background::Keep,
            dither: false,
            exposure: 1.0,
            gamma: 1.0,
            edge_threshold: 1.0,
            edge_fill: 0.2,
            edge_glyphs: ['-', '\\', '|', '/'],
            edge_color: None,
            min_coverage: 0.5,
            dot_threshold: 0.25,
            shape_contrast: 0.3,
            glyphs: None,
        }
    }
}

impl Style {
    pub fn new(mode: Mode) -> Self {
        Self { mode, ..Self::default() }
    }

    fn tone(&self, c: Vec3) -> f32 {
        let l = c.dot(Vec3::new(0.2126, 0.7152, 0.0722)) * self.exposure;
        l.clamp(0.0, 1.0).powf(self.gamma.max(0.01))
    }

    /// Glyph color: the hue at a brightness that keeps sparse glyphs visible.
    fn glyph_fg(&self, c: Vec3, l: f32) -> Rgba {
        let k = 0.45 + 0.55 * l.sqrt();
        match self.color {
            ColorStyle::Full => {
                let m = c.max_element();
                if m <= 1e-6 { to_rgba(Vec3::splat(k * 0.5)) } else { to_rgba(c / m * k) }
            }
            ColorStyle::Mono(col) => col.scale(k),
            ColorStyle::Gray => to_rgba(Vec3::splat(k)),
        }
    }

    /// Block color: the pixel color itself (with exposure and gamma).
    fn block_color(&self, c: Vec3) -> Rgba {
        match self.color {
            ColorStyle::Full => {
                let c = (c * self.exposure).clamp(Vec3::ZERO, Vec3::ONE);
                to_rgba(c.powf(self.gamma.max(0.01)))
            }
            ColorStyle::Mono(col) => col.scale(self.tone(c)),
            ColorStyle::Gray => to_rgba(Vec3::splat(self.tone(c))),
        }
    }

    fn cell_bg(&self, c: Vec3) -> Rgba {
        match self.background {
            Background::Shade(k) => self.block_color(c).scale(k),
            _ => Rgba::TRANSPARENT,
        }
    }
}

fn to_rgba(c: Vec3) -> Rgba {
    let c = (c.clamp(Vec3::ZERO, Vec3::ONE) * 255.0).round();
    Rgba::rgb(c.x as u8, c.y as u8, c.z as u8)
}

const BAYER4: [[f32; 4]; 4] = [
    [0.0 / 16.0, 8.0 / 16.0, 2.0 / 16.0, 10.0 / 16.0],
    [12.0 / 16.0, 4.0 / 16.0, 14.0 / 16.0, 6.0 / 16.0],
    [3.0 / 16.0, 11.0 / 16.0, 1.0 / 16.0, 9.0 / 16.0],
    [15.0 / 16.0, 7.0 / 16.0, 13.0 / 16.0, 5.0 / 16.0],
];

fn bayer(x: i32, y: i32) -> f32 {
    BAYER4[y.rem_euclid(4) as usize][x.rem_euclid(4) as usize] + 1.0 / 32.0
}

/// Sum over a pixel rectangle: (covered pixels, total, color sum, tone sum).
#[derive(Clone, Copy, Default)]
struct Acc {
    covered: u32,
    total: u32,
    color: Vec3,
}

impl Acc {
    fn coverage(&self) -> f32 {
        if self.total == 0 { 0.0 } else { self.covered as f32 / self.total as f32 }
    }
    fn mean(&self) -> Vec3 {
        if self.covered == 0 { Vec3::ZERO } else { self.color / self.covered as f32 }
    }
}

struct Sampler<'a> {
    r: &'a Raster,
    sx: usize,
    sy: usize,
}

impl Sampler<'_> {
    /// Pixels of cell (cx, cy) split into `nx × ny` parts; part (i, j).
    /// Parts never come out empty, even when a cell has fewer pixels.
    fn part(&self, cx: usize, cy: usize, nx: usize, ny: usize, i: usize, j: usize) -> Acc {
        let span = |n: usize, s: usize, k: usize| {
            let a = k * s / n;
            let b = ((k + 1) * s / n).max(a + 1).min(s);
            (a.min(s - 1), b)
        };
        let (x0, x1) = span(nx, self.sx, i);
        let (y0, y1) = span(ny, self.sy, j);
        let mut acc = Acc::default();
        for y in cy * self.sy + y0..cy * self.sy + y1 {
            for x in cx * self.sx + x0..cx * self.sx + x1 {
                let idx = self.r.index(x, y);
                acc.total += 1;
                if self.r.is_covered(idx) {
                    acc.covered += 1;
                    acc.color += self.r.color[idx];
                }
            }
        }
        acc
    }

    fn cell(&self, cx: usize, cy: usize) -> Acc {
        self.part(cx, cy, 1, 1, 0, 0)
    }
}

/// Convert `raster` into glyphs drawn into `view` on `grid`. The raster
/// should be `view.w × sub.0` by `view.h × sub.1` pixels (as
/// [`crate::Renderer3D::fit`] makes it); the sub-cell size is inferred.
pub fn draw(r: &Raster, grid: &mut Grid, view: Rect, style: &Style) {
    if view.w <= 0 || view.h <= 0 || r.width() == 0 || r.height() == 0 {
        return;
    }
    let sx = (r.width() / view.w as usize).max(1);
    let sy = (r.height() / view.h as usize).max(1);
    let cols = (r.width() / sx).min(view.w as usize);
    let rows = (r.height() / sy).min(view.h as usize);
    let s = Sampler { r, sx, sy };
    if let Background::Solid(bg) = style.background {
        grid.fill(view, ae_core::Cell::new(' ', Rgba::WHITE, bg));
    }
    let mode = match style.mode {
        Mode::Shapes if style.glyphs.is_none() => Mode::Ramp,
        m => m,
    };
    let edges = (mode == Mode::Edges).then(|| EdgeField::new(r, style.edge_threshold));
    for cy in 0..rows {
        for cx in 0..cols {
            let p = view.pos() + Point::new(cx as i32, cy as i32);
            match mode {
                Mode::Ramp => ramp_cell(&s, cx, cy, p, grid, style),
                Mode::Edges => {
                    if !edge_cell(&s, edges.as_ref().unwrap(), cx, cy, p, grid, style) {
                        ramp_cell(&s, cx, cy, p, grid, style);
                    }
                }
                Mode::HalfBlock => half_cell(&s, cx, cy, p, grid, style),
                Mode::Quadrant => quad_cell(&s, cx, cy, p, grid, style),
                Mode::Braille => braille_cell(&s, cx, cy, p, grid, style),
                Mode::Shapes => shape_cell(&s, style.glyphs.as_ref().unwrap(), cx, cy, p, grid, style),
            }
        }
    }
}

fn ramp_index(style: &Style, l: f32, p: Point) -> usize {
    let n = style.ramp.len();
    if n == 0 {
        return 0;
    }
    let d = if style.dither { bayer(p.x, p.y) - 0.5 } else { 0.0 };
    ((l * (n - 1) as f32 + d).round().max(0.0) as usize).min(n - 1)
}

fn ramp_cell(s: &Sampler, cx: usize, cy: usize, p: Point, g: &mut Grid, style: &Style) {
    let a = s.cell(cx, cy);
    if a.coverage() < style.min_coverage || style.ramp.is_empty() {
        return;
    }
    let c = a.mean();
    let l = style.tone(c);
    let ch = style.ramp[ramp_index(style, l, p)];
    g.put(p, ch, style.glyph_fg(c, l), style.cell_bg(c));
}

// ----- edges -------------------------------------------------------------------------

/// Per-pixel edge strength and orientation tensor.
///
/// - Depth: the Laplacian of *inverse* depth, relative to the local inverse
///   depth. 1/z is linear across any flat surface on screen, so slanted
///   floors and walls give nothing; only real jumps (silhouettes, objects in
///   front of others) stand out.
/// - Normals: Sobel on the normal (creases between faces).
/// - Brightness: Sobel on luminance (pictures, shadows, color borders).
///
/// Each term is divided by its threshold, so strength > 1 means "edge".
struct EdgeField {
    strength: Vec<f32>,
    jxx: Vec<f32>,
    jyy: Vec<f32>,
    jxy: Vec<f32>,
}

impl EdgeField {
    fn new(r: &Raster, threshold: f32) -> Self {
        let (w, h) = (r.width(), r.height());
        let n = w * h;
        let t = threshold.max(1e-3);
        let (tl, td, tn) = (0.2 * t, 0.25 * t, 0.45 * t);
        let lum: Vec<f32> = r.color.iter().map(|c| c.dot(Vec3::new(0.2126, 0.7152, 0.0722)) / tl).collect();
        let inv: Vec<f32> = r.depth.iter().map(|&d| if d.is_finite() { 1.0 / d.max(1e-6) } else { 0.0 }).collect();
        let nor: Vec<Vec3> = r.normal.iter().map(|v| *v / tn).collect();
        let pa = r.pixel_aspect.max(1e-3);
        let mut f = EdgeField { strength: vec![0.0; n], jxx: vec![0.0; n], jyy: vec![0.0; n], jxy: vec![0.0; n] };
        for y in 0..h {
            let (ym, yp) = (y.saturating_sub(1), (y + 1).min(h - 1));
            for x in 0..w {
                let (xm, xp) = (x.saturating_sub(1), (x + 1).min(w - 1));
                let k = [
                    ym * w + xm,
                    ym * w + x,
                    ym * w + xp,
                    y * w + xm,
                    y * w + xp,
                    yp * w + xm,
                    yp * w + x,
                    yp * w + xp,
                ];
                let i = y * w + x;
                let sobel_x =
                    |v: &[f32]| (v[k[2]] + 2.0 * v[k[4]] + v[k[7]] - v[k[0]] - 2.0 * v[k[3]] - v[k[5]]) * 0.25;
                let sobel_y =
                    |v: &[f32]| (v[k[5]] + 2.0 * v[k[6]] + v[k[7]] - v[k[0]] - 2.0 * v[k[1]] - v[k[2]]) * 0.25;
                let (lx, ly) = (sobel_x(&lum), sobel_y(&lum));
                let mut ns = 0.0;
                let mut ntxx = 0.0;
                let mut ntyy = 0.0;
                let mut ntxy = 0.0;
                for c in 0..3 {
                    let g = |j: usize| nor[k[j]][c];
                    let gx = (g(2) + 2.0 * g(4) + g(7) - g(0) - 2.0 * g(3) - g(5)) * 0.25;
                    let gy = (g(5) + 2.0 * g(6) + g(7) - g(0) - 2.0 * g(1) - g(2)) * 0.25;
                    ns += gx * gx + gy * gy;
                    let gxp = gx / pa;
                    ntxx += gxp * gxp;
                    ntyy += gy * gy;
                    ntxy += gxp * gy;
                }
                // Depth jump: Laplacian of 1/z relative to the nearest of the five.
                let (c, l, rr, u, d) = (inv[i], inv[k[3]], inv[k[4]], inv[k[1]], inv[k[6]]);
                let near = c.max(l).max(rr).max(u).max(d);
                let lap = if near > 0.0 { (4.0 * c - l - rr - u - d).abs() / (near * td) } else { 0.0 };
                let s2 = lx * lx + ly * ly + ns + lap * lap;
                f.strength[i] = s2.sqrt();
                // Orientation: brightness + normals, plus the depth slope where depth jumps.
                let lxp = lx / pa;
                let (mut xx, mut yy, mut xy) = (lxp * lxp + ntxx, ly * ly + ntyy, lxp * ly + ntxy);
                if lap > 1.0 && near > 0.0 {
                    let (dx, dy) = (sobel_x(&inv) / near / pa, sobel_y(&inv) / near);
                    let k = lap * lap / (dx * dx + dy * dy).max(1e-12);
                    xx += dx * dx * k;
                    yy += dy * dy * k;
                    xy += dx * dy * k;
                }
                f.jxx[i] = xx;
                f.jyy[i] = yy;
                f.jxy[i] = xy;
            }
        }
        f
    }
}

fn edge_cell(s: &Sampler, e: &EdgeField, cx: usize, cy: usize, p: Point, g: &mut Grid, style: &Style) -> bool {
    let (mut count, mut xx, mut yy, mut xy) = (0u32, 0.0f32, 0.0f32, 0.0f32);
    let (mut color, mut covered) = (Vec3::ZERO, 0u32);
    for y in cy * s.sy..(cy + 1) * s.sy {
        for x in cx * s.sx..(cx + 1) * s.sx {
            let i = s.r.index(x, y);
            if e.strength[i] > 1.0 {
                count += 1;
                xx += e.jxx[i];
                yy += e.jyy[i];
                xy += e.jxy[i];
            }
            if s.r.is_covered(i) {
                covered += 1;
                color += s.r.color[i];
            }
        }
    }
    let need = ((s.sx * s.sy) as f32 * style.edge_fill).ceil().max(1.0) as u32;
    if count < need {
        return false;
    }
    // Dominant gradient direction (sign-free), then the edge runs across it.
    let theta = 0.5 * (2.0 * xy).atan2(xx - yy);
    let deg = (theta.to_degrees() + 90.0).rem_euclid(180.0);
    let k = if !(22.5..157.5).contains(&deg) {
        0
    } else if deg < 67.5 {
        1
    } else if deg < 112.5 {
        2
    } else {
        3
    };
    let fg = style.edge_color.unwrap_or_else(|| {
        if covered == 0 { style.glyph_fg(Vec3::ONE, 1.0) } else { style.glyph_fg(color / covered as f32, 1.0) }
    });
    let bg = if covered * 2 >= (s.sx * s.sy) as u32 {
        style.cell_bg(color / covered.max(1) as f32)
    } else {
        Rgba::TRANSPARENT
    };
    g.put(p, style.edge_glyphs[k], fg, bg);
    true
}

// ----- blocks ------------------------------------------------------------------------

fn half_cell(s: &Sampler, cx: usize, cy: usize, p: Point, g: &mut Grid, style: &Style) {
    let top = s.part(cx, cy, 1, 2, 0, 0);
    let bot = s.part(cx, cy, 1, 2, 0, 1);
    let (t, b) = (top.coverage() >= style.min_coverage, bot.coverage() >= style.min_coverage);
    match (t, b) {
        (true, true) => g.put(p, '▀', style.block_color(top.mean()), style.block_color(bot.mean())),
        (true, false) => g.put(p, '▀', style.block_color(top.mean()), Rgba::TRANSPARENT),
        (false, true) => g.put(p, '▄', style.block_color(bot.mean()), Rgba::TRANSPARENT),
        (false, false) => {}
    }
}

/// Quadrant glyphs by bit pattern: 1 = top-left, 2 = top-right,
/// 4 = bottom-left, 8 = bottom-right.
pub const QUADRANTS: [char; 16] = [' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█'];

/// How much a split must lower the error to beat a simpler choice.
const QUAD_MARGIN: f32 = 1e-4;

fn quad_cell(s: &Sampler, cx: usize, cy: usize, p: Point, g: &mut Grid, style: &Style) {
    let q = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| s.part(cx, cy, 2, 2, i, j));
    let on: Vec<bool> = q.iter().map(|a| a.coverage() >= style.min_coverage).collect();
    let mask = on.iter().enumerate().fold(0usize, |m, (i, &b)| if b { m | 1 << i } else { m });
    if mask == 0 {
        return;
    }
    let col = q.map(|a| a.mean());
    if mask != 15 {
        // Partly covered: the covered part in its average color.
        let sum: Vec3 = (0..4).filter(|&i| on[i]).map(|i| col[i]).sum();
        let avg = sum / mask.count_ones() as f32;
        g.put(p, QUADRANTS[mask], style.block_color(avg), Rgba::TRANSPARENT);
        return;
    }
    // Fully covered: the two-color split with the least error. The solid
    // block goes first and a split must beat it clearly, so near-flat cells
    // don't flip between patterns from rounding (the GPU pass agrees, and
    // animation doesn't shimmer).
    let mut best = (f32::MAX, 15usize, Vec3::ZERO, Vec3::ZERO);
    for pat in std::iter::once(15).chain((1..15usize).step_by(2)) {
        let (mut a, mut na, mut b, mut nb) = (Vec3::ZERO, 0.0, Vec3::ZERO, 0.0);
        for (i, c) in col.iter().enumerate() {
            if pat >> i & 1 == 1 {
                a += *c;
                na += 1.0;
            } else {
                b += *c;
                nb += 1.0;
            }
        }
        let ma = a / na;
        let mb = if nb > 0.0 { b / nb } else { ma };
        let err: f32 =
            col.iter().enumerate().map(|(i, c)| (*c - if pat >> i & 1 == 1 { ma } else { mb }).length_squared()).sum();
        if err < best.0 - QUAD_MARGIN {
            best = (err, pat, ma, mb);
        }
    }
    let (_, pat, fg, bg) = best;
    g.put(p, QUADRANTS[pat], style.block_color(fg), style.block_color(bg));
}

fn braille_cell(s: &Sampler, cx: usize, cy: usize, p: Point, g: &mut Grid, style: &Style) {
    // Dot bits: column-major as Unicode defines them.
    const BITS: [[u32; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
    let (mut bits, mut color, mut n, mut lsum) = (0u32, Vec3::ZERO, 0.0, 0.0);
    for (j, row) in BITS.iter().enumerate() {
        for (i, bit) in row.iter().enumerate() {
            let a = s.part(cx, cy, 2, 4, i, j);
            if a.coverage() < style.min_coverage {
                continue;
            }
            let c = a.mean();
            let l = style.tone(c);
            let (dx, dy) = (p.x * 2 + i as i32, p.y * 4 + j as i32);
            let t = style.dot_threshold.clamp(0.0, 1.0);
            let t = if style.dither { (bayer(dx, dy) - 0.5) * 2.0 * t.min(1.0 - t) + t } else { t };
            if l >= t.max(0.01) {
                bits |= bit;
                color += c;
                lsum += l;
                n += 1.0;
            }
        }
    }
    if bits == 0 {
        return;
    }
    let c = color / n;
    let ch = char::from_u32(0x2800 + bits).unwrap_or(' ');
    g.put(p, ch, style.glyph_fg(c, lsum / n), style.cell_bg(c));
}

// ----- shapes ------------------------------------------------------------------------

/// Glyph coverage sampled on a small grid, for shape matching.
#[derive(Clone, Debug)]
pub struct GlyphSet {
    pub sx: usize,
    pub sy: usize,
    glyphs: Vec<(char, Vec<f32>, f32)>,
    max_mean: f32,
}

/// Printable ASCII.
pub const ASCII: &str =
    " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~";

impl GlyphSet {
    /// Sample `chars` from `font` at `sx × sy` (characters the font lacks
    /// are skipped). Space is always included.
    pub fn from_font(font: &Font, chars: &str, sx: usize, sy: usize) -> Self {
        let (sx, sy) = (sx.max(1), sy.max(1));
        let mut glyphs = vec![(' ', vec![0.0; sx * sy], 0.0)];
        for ch in chars.chars().filter(|&c| c != ' ') {
            let Some(m) = font.rasterize(ch) else { continue };
            if glyphs.iter().any(|(c, _, _)| *c == ch) {
                continue;
            }
            let mut v = vec![0.0; sx * sy];
            for j in 0..sy {
                for i in 0..sx {
                    let (x0, x1) =
                        (i * m.w as usize / sx, ((i + 1) * m.w as usize / sx).max(i * m.w as usize / sx + 1));
                    let (y0, y1) =
                        (j * m.h as usize / sy, ((j + 1) * m.h as usize / sy).max(j * m.h as usize / sy + 1));
                    let mut sum = 0.0;
                    for y in y0..y1 {
                        for x in x0..x1 {
                            sum += m.get(x as u32, y as u32) as f32 / 255.0;
                        }
                    }
                    v[j * sx + i] = sum / ((x1 - x0) * (y1 - y0)) as f32;
                }
            }
            let mean = v.iter().sum::<f32>() / v.len() as f32;
            glyphs.push((ch, v, mean));
        }
        let max_mean = glyphs.iter().map(|g| g.2).fold(0.0, f32::max).max(0.05);
        Self { sx, sy, glyphs, max_mean }
    }

    /// Printable ASCII from the bundled font.
    pub fn ascii(sx: usize, sy: usize) -> Self {
        let font = ae_font::FontSpec::default().load().expect("bundled font loads");
        Self::from_font(&font, ASCII, sx, sy)
    }

    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    /// Each glyph with its sampled coverage (`sx × sy`, row-major) and mean.
    pub fn entries(&self) -> impl Iterator<Item = (char, &[f32], f32)> {
        self.glyphs.iter().map(|(c, v, m)| (*c, v.as_slice(), *m))
    }

    /// Mean coverage of the densest glyph.
    pub fn max_mean(&self) -> f32 {
        self.max_mean
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// The glyph closest to `target` (brightness 0..1 per sample).
    ///
    /// Two parts: the *pattern* (each side minus its own mean, so a flat
    /// area prefers evenly spread glyphs and an edge prefers a matching
    /// stroke) and the *tone* (mean brightness vs glyph density, scaled so
    /// the densest glyph means full brightness).
    pub fn best(&self, target: &[f32]) -> char {
        let n = target.len().max(1) as f32;
        let t_mean = target.iter().sum::<f32>() / n;
        let tone_target = t_mean * self.max_mean;
        let mut best = (f32::MAX, ' ');
        for (ch, v, c_mean) in &self.glyphs {
            let tone = (tone_target - c_mean) * (tone_target - c_mean) * n * TONE_WEIGHT;
            if tone >= best.0 {
                continue;
            }
            let mut err = tone;
            for (t, c) in target.iter().zip(v) {
                let d = (t - t_mean) * self.max_mean - (c - c_mean);
                err += d * d;
                if err >= best.0 {
                    break;
                }
            }
            if err < best.0 {
                best = (err, *ch);
            }
        }
        best.1
    }
}

/// How much matching the brightness counts against matching the shape.
const TONE_WEIGHT: f32 = 6.0;

fn shape_cell(s: &Sampler, set: &GlyphSet, cx: usize, cy: usize, p: Point, g: &mut Grid, style: &Style) {
    let a = s.cell(cx, cy);
    if a.coverage() < style.min_coverage * 0.5 {
        return;
    }
    let mut target = vec![0.0; set.sx * set.sy];
    for j in 0..set.sy {
        for i in 0..set.sx {
            let part = s.part(cx, cy, set.sx, set.sy, i, j);
            target[j * set.sx + i] = if part.covered == 0 { 0.0 } else { style.tone(part.mean()) * part.coverage() };
        }
    }
    let (lo, hi) = target.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &t| (lo.min(t), hi.max(t)));
    if hi - lo < style.shape_contrast {
        ramp_cell(s, cx, cy, p, g, style); // flat: brightness says more than shape
        return;
    }
    let ch = set.best(&target);
    if ch == ' ' && style.background == Background::Keep {
        return;
    }
    let c = a.mean();
    g.put(p, ch, style.glyph_fg(c, style.tone(c)), style.cell_bg(c));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A raster where `f(x, y)` gives a pixel's gray level (None = empty).
    fn raster(w: usize, h: usize, f: impl Fn(usize, usize) -> Option<f32>) -> Raster {
        let mut r = Raster::new(w, h, 1.0);
        for y in 0..h {
            for x in 0..w {
                if let Some(v) = f(x, y) {
                    let i = r.index(x, y);
                    r.color[i] = Vec3::splat(v);
                    r.depth[i] = 1.0;
                }
            }
        }
        r
    }

    fn run(r: &Raster, cols: i32, rows: i32, style: &Style) -> Grid {
        let mut g = Grid::new(cols, rows);
        draw(r, &mut g, Rect::new(0, 0, cols, rows), style);
        g
    }

    #[test]
    fn ramp_follows_brightness() {
        let r = raster(20, 2, |x, _| Some(x as f32 / 19.0));
        let g = run(&r, 10, 1, &Style::new(Mode::Ramp));
        let row: String = g.to_text().lines().next().unwrap().to_string();
        assert!(row.starts_with(' ') && row.ends_with('@'), "{row:?}");
        let idx: Vec<usize> = row.chars().map(|c| RAMP.find(c).unwrap()).collect();
        assert!(idx.windows(2).all(|w| w[0] <= w[1]), "monotonic: {row:?}");
    }

    #[test]
    fn empty_pixels_keep_the_grid() {
        let r = raster(8, 8, |x, _| (x < 4).then_some(1.0));
        let mut g = Grid::new(4, 4);
        g.put(Point::new(3, 0), 'X', Rgba::RED, Rgba::BLUE);
        draw(&r, &mut g, Rect::new(0, 0, 4, 4), &Style::new(Mode::Ramp));
        assert_eq!(g.get(Point::new(3, 0)).unwrap().glyph, 'X');
        assert_eq!(g.get(Point::new(0, 0)).unwrap().glyph, '@');
    }

    #[test]
    fn edges_find_orientation() {
        let style = Style { ramp: vec![' '], ..Style::new(Mode::Edges) };
        // Vertical boundary → '|'
        let r = raster(32, 32, |x, _| Some(if x < 16 { 0.0 } else { 1.0 }));
        let t = run(&r, 8, 8, &style).to_text();
        assert!(t.lines().all(|l| !l.trim().is_empty() && l.trim().chars().all(|c| c == '|')), "{t}");
        // Horizontal → '-'
        let r = raster(32, 32, |_, y| Some(if y < 16 { 0.0 } else { 1.0 }));
        let t = run(&r, 8, 8, &style).to_text();
        assert!(t.lines().filter(|l| !l.trim().is_empty()).all(|l| l.trim().chars().all(|c| c == '-')), "{t}");
        // Rising diagonal (bottom-left to top-right) → '/'
        let r = raster(32, 32, |x, y| Some(if x + y < 32 { 0.0 } else { 1.0 }));
        let t = run(&r, 8, 8, &style).to_text();
        assert!(t.contains('/') && !t.contains('\\'), "{t}");
        let r = raster(32, 32, |x, y| Some(if x > y { 0.0 } else { 1.0 }));
        let t = run(&r, 8, 8, &style).to_text();
        assert!(t.contains('\\') && !t.contains('/'), "{t}");
    }

    #[test]
    fn silhouettes_are_edges_too() {
        // A lit square on nothing: its outline comes from coverage (depth).
        let r = raster(32, 32, |x, y| ((8..24).contains(&x) && (8..24).contains(&y)).then_some(0.6));
        let style = Style { ramp: vec![' ', 'o'], ..Style::new(Mode::Edges) };
        let t = run(&r, 8, 8, &style).to_text();
        assert!(t.contains('|') && t.contains('-'), "{t}");
    }

    #[test]
    fn slanted_floor_has_no_edges_but_objects_do() {
        use crate::{Camera3D, Material, Mesh, Renderer3D};
        use glam::{Mat4, Vec3 as V};
        let mut r3d = Renderer3D::for_view(Rect::new(0, 0, 40, 20), Mode::Edges.sub(), 0.5);
        r3d.camera = Camera3D::looking_at(V::new(0.0, 1.5, 6.0), V::new(0.0, 0.5, 0.0), 60.0);
        r3d.begin(V::ZERO);
        r3d.draw(&Mesh::plane(100.0, 4), Mat4::IDENTITY, &Material { specular: 0.0, ..Material::default() });
        let style = Style { ramp: vec!['.'], ..Style::new(Mode::Edges) };
        let mut g = Grid::new(40, 20);
        r3d.end();
        draw(r3d.raster(), &mut g, Rect::new(0, 0, 40, 20), &style);
        let t = g.to_text();
        let below_horizon: String = t.lines().skip(12).collect();
        assert!(below_horizon.chars().all(|c| c == '.'), "floor must be plain:\n{t}");
        r3d.draw(&Mesh::cube(1.0), Mat4::from_translation(V::new(0.0, 0.5, 0.0)), &Material::default());
        let mut g = Grid::new(40, 20);
        r3d.end();
        draw(r3d.raster(), &mut g, Rect::new(0, 0, 40, 20), &style);
        let t = g.to_text();
        assert!(t.contains('|') && t.contains('-'), "cube outlined:\n{t}");
    }

    #[test]
    fn half_and_quadrant_blocks() {
        let r = raster(2, 2, |_, y| Some(if y == 0 { 1.0 } else { 0.0 }));
        let g = run(&r, 1, 1, &Style::new(Mode::HalfBlock));
        let c = g.get(Point::ZERO).unwrap();
        assert_eq!((c.glyph, c.fg, c.bg), ('▀', Rgba::WHITE, Rgba::BLACK));
        let r = raster(2, 2, |x, y| Some(if x == 1 && y == 1 { 1.0 } else { 0.0 }));
        let c = *run(&r, 1, 1, &Style::new(Mode::Quadrant)).get(Point::ZERO).unwrap();
        let pattern = QUADRANTS.iter().position(|&q| q == c.glyph).unwrap();
        // Either "bottom-right in white" or its complement "the rest in black".
        assert!((pattern == 8 && c.fg == Rgba::WHITE) || (pattern == 7 && c.fg == Rgba::BLACK), "{c:?}");
        let r = raster(2, 2, |x, _| (x == 0).then_some(1.0));
        assert_eq!(run(&r, 1, 1, &Style::new(Mode::Quadrant)).get(Point::ZERO).unwrap().glyph, '▌');
    }

    #[test]
    fn braille_dots() {
        let r = raster(2, 4, |x, y| Some(if x == 0 && y < 2 { 1.0 } else { 0.0 }));
        assert_eq!(run(&r, 1, 1, &Style::new(Mode::Braille)).get(Point::ZERO).unwrap().glyph, '\u{2803}');
        let r = raster(2, 4, |_, _| Some(1.0));
        assert_eq!(run(&r, 1, 1, &Style::new(Mode::Braille)).get(Point::ZERO).unwrap().glyph, '⣿');
    }

    #[test]
    fn shapes_match_lines() {
        let set = Arc::new(GlyphSet::ascii(4, 6));
        assert!(set.len() > 90);
        let style = Style { glyphs: Some(set), ..Style::new(Mode::Shapes) };
        let r = raster(4, 6, |x, _| Some(if x == 1 || x == 2 { 1.0 } else { 0.0 }));
        let ch = run(&r, 1, 1, &style).get(Point::ZERO).unwrap().glyph;
        assert!("|!lI1[]".contains(ch), "vertical bar → {ch:?}");
        let r = raster(4, 6, |_, y| Some(if y == 5 { 1.0 } else { 0.0 }));
        let ch = run(&r, 1, 1, &style).get(Point::ZERO).unwrap().glyph;
        assert!("_.,".contains(ch), "bottom line → {ch:?}");
    }

    #[test]
    fn dithering_spreads_levels() {
        let r = raster(16, 16, |_, _| Some(0.5));
        let plain = run(&r, 8, 8, &Style { ramp: vec![' ', '#'], ..Style::new(Mode::Ramp) }).to_text();
        let dith = run(&r, 8, 8, &Style { ramp: vec![' ', '#'], dither: true, ..Style::new(Mode::Ramp) }).to_text();
        let count = |t: &str| t.chars().filter(|&c| c == '#').count();
        assert!(count(&plain) == 0 || count(&plain) == 64);
        let n = count(&dith);
        assert!((24..=40).contains(&n), "about half: {n}\n{dith}");
    }
}
