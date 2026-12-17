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
    /// Every mode, in the order the examples' keys 1–6 pick them.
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

    /// Its name, as `parse` reads it ("edges").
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
/// The letters of [`Style::letters`]: mostly lowercase and dense symbols,
/// a few strokes for edges and the sparse end.
pub const LETTERS: &str = ".,:;-~=+*|/\\_()<>!?ivxcrszunoeaqpdbkhwmgyQOUDGHKMNRWXZ0368$%&#@";
/// A longer ramp with finer steps.
pub const RAMP_LONG: &str = " .'`^\",:;Il!i><~+_-?][}{1)(|/tfjrxnuvczXYUJCLQ0OZmwqpdbkhao*#MW&8%B@$";

#[derive(Clone, Debug)]
/// How a picture becomes cells: the mode, the glyphs, colour, exposure and the rest. Start from `Style::letters()` (the 3D look) or `Style::new(mode)`.
pub struct Style {
    /// How glyphs are picked.
    pub mode: Mode,
    /// Characters from dark to bright (Ramp, and inside Edges).
    pub ramp: Vec<char>,
    /// How cells are coloured.
    pub color: ColorStyle,
    /// What goes behind the glyphs.
    pub background: Background,
    /// Ordered (Bayer) dithering: smoother gradients with few levels.
    pub dither: bool,
    /// Ramp levels a cell's level is moved by, up or down at random (fixed
    /// per screen cell): flat surfaces turn into a mix of neighbouring
    /// letters (`wmdbpq`) instead of rows of one (`=====`). 0 = off.
    pub scatter: f32,
    /// Glyph color saturation: 1 the scene's hue, 0 gray (muted, pale
    /// letters read as one material).
    pub saturation: f32,
    /// How much the glyph color keeps the scene's brightness: 0 every
    /// glyph at a readable brightness (the hue only), 1 as lit, so shading
    /// (a lit top, dark flanks, black openings) carries an object's form.
    pub shade: f32,
    /// Silhouettes, in metres of depth (0 = off): in each cell only the
    /// nearest surface counts (pixels further behind it than this are
    /// empty), and a cell next to a surface nearer by more than this is
    /// left dark. Something standing in front of a wall then keeps its
    /// outline instead of melting into the wall's letters.
    pub separation: f32,
    /// Brightness of the outline cells `separation` makes (0 = empty, 1 =
    /// no outline): dimmed, they keep sparse letters, so a thing in front
    /// of another of the same kind (a windmill's sails before its tower)
    /// gets a shadowed edge instead of a black gap.
    pub outline: f32,
    /// Soft highlights (0 = off): brightness rolls off as `(1 - e^(-s·l)) / s`
    /// instead of clipping at full, so brightly lit surfaces (by a fire)
    /// keep a gradient of letters instead of all turning to the densest.
    /// About linear in the darks; 1 keeps detail up to ~3× full light.
    pub shoulder: f32,
    /// Brightness multiplier, then gamma (< 1 brightens the darks). With
    /// `auto_exposure`, a compensation on top of the automatic one (1 =
    /// as metered).
    pub exposure: f32,
    /// Exposure set from the frame's own light (`None`: `exposure` alone):
    /// a scene reads the same from a bright fire to a dark field, and a
    /// new scene needs no tuning. See [`AutoExposure`].
    pub auto_exposure: Option<AutoExposure>,
    /// Below 1 brightens the shadows.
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
    /// Characters (`Material::figure`, GPU only): how pale their letters
    /// are (0 = the lit color, as any surface; 1 = near white, the color a
    /// faint tint), and the least brightness they keep (0..1 of the ramp),
    /// so one standing in shadow still shows as letters.
    pub figure_pale: f32,
    /// See `figure_pale`.
    pub figure_floor: f32,
    /// Brightness at which a braille dot turns on (with `dither`, the
    /// dither pattern is spread around it).
    pub dot_threshold: f32,
    /// Glyph shapes for [`Mode::Shapes`] (falls back to Ramp without).
    pub glyphs: Option<Arc<GlyphSet>>,
    /// Halo around bright things (lanterns, fire, magic).
    pub glow: Option<Glow>,
    /// Hysteresis between frames, so glyphs don't shimmer while things
    /// move slowly (needs a [`History`]: [`draw_stable`], or the GPU's
    /// `render_ascii`). `None`: every frame picks afresh.
    pub stability: Option<Stability>,
}

/// Hysteresis for the screen grid: a cell keeps last frame's choice (ramp
/// level, edge and its direction, shape glyph, block pattern, braille dots)
/// until the new one wins by a margin, so values hovering at a threshold
/// don't flicker. Cells whose content really changes (their depth jumps:
/// a silhouette passes, something new comes into view) choose afresh at
/// once, so motion doesn't smear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stability {
    /// How far past a threshold a new choice must go, 0..0.9: in ramp
    /// levels for the ramp (0.35 = a level and a third), and the same share
    /// for edges, shapes, blocks and dots.
    pub margin: f32,
    /// Relative change of a cell's mean inverse depth that counts as new
    /// content (0.05 = 5%).
    pub release: f32,
}

impl Default for Stability {
    fn default() -> Self {
        Self { margin: 0.35, release: 0.05 }
    }
}

/// What each cell chose last frame, for [`Style::stability`]. Reset by
/// itself when the grid size, mode, ramp or glyph set changes.
#[derive(Clone, Debug, Default)]
pub struct History {
    key: (usize, usize, usize, usize, usize),
    /// Per cell: the choice (kind << 24 | value, 0 = none) and the cell's
    /// mean inverse depth.
    cells: Vec<(u32, f32)>,
}

impl History {
    /// Nothing remembered yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget everything (after a camera cut).
    pub fn clear(&mut self) {
        self.cells.clear();
    }
}

// Kinds of choice a cell remembers (top byte of the hold).
const HOLD_RAMP: u32 = 1;
const HOLD_EDGE: u32 = 2;
const HOLD_QUAD: u32 = 3;
const HOLD_BRAILLE: u32 = 4;
const HOLD_SHAPE: u32 = 5;

fn hold(kind: u32, value: u32) -> u32 {
    kind << 24 | (value & 0xFF_FFFF)
}

/// Last frame's value if it was a choice of this kind.
fn held(prev: Option<u32>, kind: u32) -> Option<u32> {
    prev.filter(|h| h >> 24 == kind).map(|h| h & 0xFF_FFFF)
}

/// Glow: light from bright pixels spreads over nearby cells, brightening
/// their glyphs and tinting their backgrounds (empty cells too), so a
/// lantern lights up the dark around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// Only the part of a color above this glows (per channel).
    pub threshold: f32,
    /// Halo radius in cell heights (round on screen: wider in columns).
    pub radius: f32,
    /// How much glow is added to the glyph colors.
    pub strength: f32,
    /// How much glow tints cell backgrounds.
    pub background: f32,
}

impl Default for Glow {
    fn default() -> Self {
        Self { threshold: 0.7, radius: 2.5, strength: 1.0, background: 0.35 }
    }
}

/// Exposure from the frame's light, as an eye or a camera adapts: the
/// log-average brightness of what is drawn (empty pixels, the sky, left
/// out) is brought to `key`, within `min..max` times. On the GPU it eases
/// there over time (`speed`, per second: a dark field after the fire takes
/// a moment to see into); on the CPU, which keeps nothing between frames,
/// each frame is metered on its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoExposure {
    /// The log-average brightness a frame is brought to.
    pub key: f32,
    /// Least and most the exposure is multiplied by.
    pub min: f32,
    /// See `min`.
    pub max: f32,
    /// How fast it adapts (1/s; ~1.5: most of the way in a second or two).
    pub speed: f32,
}

impl Default for AutoExposure {
    fn default() -> Self {
        Self { key: 0.6, min: 0.25, max: 40.0, speed: 1.5 }
    }
}

impl AutoExposure {
    /// The exposure for a frame of log-average brightness `average`.
    pub fn exposure(&self, average: f32) -> f32 {
        (self.key / average.max(1e-4)).clamp(self.min, self.max)
    }
}

/// Log-average brightness of the drawn pixels of `r` (`None`: nothing
/// drawn), sampled on a grid of at most 64 × 64 (as the GPU meters).
pub fn meter(r: &Raster) -> Option<f32> {
    let (w, h) = (r.width(), r.height());
    let (mut sum, mut n) = (0.0f32, 0usize);
    for j in 0..64.min(h) {
        for i in 0..64.min(w) {
            let (x, y) = (i * w / 64.min(w), j * h / 64.min(h));
            let k = r.index(x, y);
            if r.depth[k].is_finite() {
                sum += r.color[k].dot(LUMA).max(1e-4).ln();
                n += 1;
            }
        }
    }
    (n > 0).then(|| (sum / n as f32).exp())
}

/// Largest blur half-width in cells.
pub const MAX_GLOW_CELLS: usize = 32;

/// Gaussian weights for a blur of `radius` cells: half-width n and 2n+1
/// weights summing to 1 (shared with the GPU pass).
pub fn glow_kernel(radius: f32) -> Vec<f32> {
    let n = (radius.max(0.0).ceil() as usize).min(MAX_GLOW_CELLS);
    let sigma = (radius / 2.0).max(0.5);
    let w: Vec<f32> = (0..=2 * n).map(|i| (-((i as f32 - n as f32).powi(2)) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = w.iter().sum();
    w.into_iter().map(|v| v / sum).collect()
}

/// The glow added to each cell (`cols × rows`, row-major). `sx × sy` are
/// pixels per cell.
pub fn glow_field(r: &Raster, cols: usize, rows: usize, sx: usize, sy: usize, glow: &Glow) -> Vec<Vec3> {
    let mut e = vec![Vec3::ZERO; cols * rows];
    let t = Vec3::splat(glow.threshold);
    let w = r.width();
    let n = (sx * sy) as f32;
    // Row by row over the raster; each pixel adds to its cell.
    by_rows(&mut e, cols, sx * sy, |cy, cells| {
        for y in cy * sy..(cy + 1) * sy {
            let (colors, depths) = (&r.color[y * w..y * w + cols * sx], &r.depth[y * w..y * w + cols * sx]);
            for (x, (c, d)) in colors.iter().zip(depths).enumerate() {
                if d.is_finite() && c.max_element() > glow.threshold {
                    cells[x / sx] += (*c - t).max(Vec3::ZERO);
                }
            }
        }
        for v in cells {
            *v /= n;
        }
    });
    let cell_aspect = r.pixel_aspect * sx as f32 / sy as f32;
    let (kx, ky) = (glow_kernel(glow.radius / cell_aspect.max(1e-3)), glow_kernel(glow.radius));
    let blur = |src: &[Vec3], k: &[f32], horizontal: bool| -> Vec<Vec3> {
        let n = (k.len() / 2) as i64;
        let mut out = vec![Vec3::ZERO; src.len()];
        by_rows(&mut out, cols, k.len(), |cy, row| {
            let cy = cy as i64;
            for (cx, o) in row.iter_mut().enumerate() {
                let cx = cx as i64;
                let mut acc = Vec3::ZERO;
                for (t, w) in k.iter().enumerate() {
                    let d = t as i64 - n;
                    let (x, y) = if horizontal { (cx + d, cy) } else { (cx, cy + d) };
                    if x >= 0 && y >= 0 && x < cols as i64 && y < rows as i64 {
                        acc += src[(y * cols as i64 + x) as usize] * *w;
                    }
                }
                *o = acc;
            }
        });
        out
    };
    let g = blur(&blur(&e, &kx, true), &ky, false);
    g.into_iter().map(|v| v * glow.strength).collect()
}

/// Fill `out` (rows of `cols`) row by row with `f(row, cells)`, in bands
/// on threads when there is enough work (`cost` per cell, roughly pixels
/// read). Each row is computed as it would be alone: the same result.
fn by_rows<T: Send>(out: &mut [T], cols: usize, cost: usize, f: impl Fn(usize, &mut [T]) + Sync + Send) {
    let cols = cols.max(1);
    let rows = out.len() / cols;
    let bands = if out.len() * cost.max(1) < 64 * 1024 {
        1
    } else {
        crate::render::band_count(cols * 16, rows * 16).min(rows).max(1)
    };
    let per = rows.div_ceil(bands).max(1);
    let parts: Vec<(usize, &mut [T])> = out.chunks_mut(per * cols).enumerate().map(|(k, c)| (k * per, c)).collect();
    crate::render::for_each_band(parts, |(cy0, chunk)| {
        for (k, row) in chunk.chunks_mut(cols).enumerate() {
            f(cy0 + k, row);
        }
    });
}

/// The background tint a cell gets from its glow (added to whatever is there).
pub fn glow_tint(g: Vec3, glow: &Glow) -> Rgba {
    to_rgba(g * glow.background)
}

/// Brightness with a soft shoulder (see `Style::shoulder`): `s` = 0 is
/// `l` itself.
fn soft(l: f32, s: f32) -> f32 {
    if s <= 1e-4 { l } else { (1.0 - (-s * l.max(0.0)).exp()) / s.min(1.0) }
}

/// Add a glow tint to the background of the cell at `p` (a see-through
/// cell takes the glow's hue, as opaque as the glow is bright).
pub fn add_glow_bg(grid: &mut Grid, p: Point, tint: Rgba) {
    if tint.r == 0 && tint.g == 0 && tint.b == 0 {
        return;
    }
    if let Some(c) = grid.get_mut(p) {
        if c.bg.a == 0 {
            // A see-through cell (a layer shows under it): the glow's hue,
            // as opaque as it is bright, so faint glow doesn't black out
            // what's behind.
            let m = tint.r.max(tint.g).max(tint.b);
            let k = |v: u8| (v as u32 * 255 / m as u32) as u8;
            c.bg = Rgba { r: k(tint.r), g: k(tint.g), b: k(tint.b), a: m };
            return;
        }
        let base = c.bg;
        c.bg = Rgba::rgb(base.r.saturating_add(tint.r), base.g.saturating_add(tint.g), base.b.saturating_add(tint.b));
    }
}

impl Default for Style {
    fn default() -> Self {
        Self {
            mode: Mode::Ramp,
            ramp: RAMP.chars().collect(),
            color: ColorStyle::Full,
            background: Background::Keep,
            dither: false,
            scatter: 0.0,
            saturation: 1.0,
            shade: 0.0,
            separation: 0.0,
            outline: 0.0,
            shoulder: 0.0,
            exposure: 1.0,
            auto_exposure: None,
            gamma: 1.0,
            edge_threshold: 1.0,
            edge_fill: 0.2,
            edge_glyphs: ['-', '\\', '|', '/'],
            edge_color: None,
            min_coverage: 0.5,
            dot_threshold: 0.25,
            shape_contrast: 0.3,
            figure_pale: 0.0,
            figure_floor: 0.0,
            glyphs: None,
            glow: None,
            stability: Some(Stability::default()),
        }
    }
}

impl Style {
    /// The defaults for `mode`.
    pub fn new(mode: Mode) -> Self {
        Self { mode, ..Self::default() }
    }

    /// Solids as letters: one glyph per cell from the printable ASCII set,
    /// matched by shape and light (`|` on vertical edges, dense letters
    /// where it's lit, thinning to dots and nothing in shadow), in the
    /// surface's color, nothing behind (the cells stay as they were, so a
    /// layer under the grid shows between them), a glow around bright
    /// things. The look of `Gpu3D::render_hybrid`'s solids (ae_gpu3d).
    pub fn letters() -> Self {
        let (sx, sy) = Mode::Shapes.sub();
        let font = ae_font::FontSpec::default().load().expect("bundled font loads");
        let set = GlyphSet::from_font(&font, LETTERS, sx as usize, sy as usize);
        Self {
            mode: Mode::Shapes,
            // The ramp: the same letters from sparse to dense.
            ramp: set.ramp(),
            glyphs: Some(Arc::new(set)),
            background: Background::Keep,
            glow: Some(Glow::default()),
            // Form comes from shading, carried by the letters' density
            // (sparse to dense); their color only partly follows the light
            // (`shade`), so a dim surface still shows its hue: thin strokes
            // on black read grayer than the same color filled in, and color
            // is much of what tells stone from wood, ground or cloth.
            gamma: 0.8,
            shade: 0.4,
            separation: 0.3,
            outline: 0.3,
            shoulder: 1.0,
            // Thin parts (spars, poles, edges a sliver into a cell) get a
            // thin letter: a solid's pixels hide what is behind them, so
            // a cell left empty there shows as a black ghost of the part.
            min_coverage: 0.2,
            // Flat parts: the ramp scattered, so a wall reads `wmdbpq$#@`
            // and not one glyph per row; shapes only where a cell really
            // has structure (an edge, a crack). Colors a little richer than
            // the scene's (the same thinning to gray as above).
            scatter: 1.5,
            shape_contrast: 0.45,
            saturation: 1.5,
            // Characters: pale letters on a dark body (the reference look),
            // never gone in the dark.
            // (Pale, but their clothes keep their color: a red coat and a
            // slate robe tell two characters apart.)
            figure_pale: 0.35,
            figure_floor: 0.3,
            ..Self::default()
        }
    }

    fn tone(&self, c: Vec3) -> f32 {
        let l = soft(c.dot(LUMA) * self.exposure, self.shoulder);
        l.clamp(0.0, 1.0).powf(self.gamma.max(0.01))
    }

    /// Glyph color: the hue at a brightness that keeps sparse glyphs visible.
    fn glyph_fg(&self, c: Vec3, l: f32) -> Rgba {
        let k = 0.45 + 0.55 * l.sqrt();
        match self.color {
            ColorStyle::Full => {
                // (Saturation above 1 pushes a channel past 0: clamped.)
                let c = Vec3::splat(c.dot(LUMA)).lerp(c, self.saturation).max(Vec3::ZERO);
                let m = c.max_element();
                let even = if m <= 1e-6 { Vec3::splat(k * 0.5) } else { c / m * k };
                // As lit: exposure and gamma on the color itself.
                let lit = (c * self.exposure).clamp(Vec3::ZERO, Vec3::ONE).powf(self.gamma.max(0.01));
                to_rgba(even.lerp(lit, self.shade))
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

const LUMA: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);

/// A fixed random value in 0..1 per screen cell (the GPU pass has the same).
pub fn cell_hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(73_856_093) ^ (y as u32).wrapping_mul(19_349_663);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h >> 8) as f32 / 16_777_216.0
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
    cols: usize,
    /// Glow per cell, added to every covered pixel's color (empty = none).
    glow: Vec<Vec3>,
    /// Per cell, the depth past which pixels count as empty (empty = all
    /// count): [`Style::separation`].
    near: Vec<f32>,
    /// Per cell, the brightness of its content (outline cells dimmed by
    /// [`Style::outline`]; empty = all 1).
    dim: Vec<f32>,
}

impl Sampler<'_> {
    /// The glow of cell (cx, cy); it is the same for all its pixels, so
    /// sums add it once per covered pixel at the end.
    fn glow(&self, cx: usize, cy: usize) -> Vec3 {
        if self.glow.is_empty() { Vec3::ZERO } else { self.glow[cy * self.cols + cx] }
    }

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
                if self.r.is_covered(idx) && self.near.get(cy * self.cols + cx).is_none_or(|&n| self.r.depth[idx] <= n)
                {
                    acc.covered += 1;
                    acc.color += self.r.color[idx] * self.dim.get(cy * self.cols + cx).copied().unwrap_or(1.0);
                }
            }
        }
        acc.color += self.glow(cx, cy) * acc.covered as f32;
        acc
    }

    fn cell(&self, cx: usize, cy: usize) -> Acc {
        self.part(cx, cy, 1, 1, 0, 0)
    }

    /// Mean inverse depth of the cell's covered pixels (0 = none).
    fn inv_depth(&self, cx: usize, cy: usize) -> f32 {
        let (mut sum, mut n) = (0.0, 0u32);
        for y in cy * self.sy..(cy + 1) * self.sy {
            for x in cx * self.sx..(cx + 1) * self.sx {
                let i = self.r.index(x, y);
                if self.r.is_covered(i) {
                    sum += 1.0 / self.r.depth[i].max(1e-6);
                    n += 1;
                }
            }
        }
        if n == 0 { 0.0 } else { sum / n as f32 }
    }
}

/// Convert `raster` into glyphs drawn into `view` on `grid`. The raster
/// should be `view.w × sub.0` by `view.h × sub.1` pixels (as
/// [`crate::Renderer3D::fit`] makes it); the sub-cell size is inferred.
/// Every call picks afresh: for animation use [`draw_stable`].
pub fn draw(r: &Raster, grid: &mut Grid, view: Rect, style: &Style) {
    draw_with(r, grid, view, style, None);
}

/// [`draw`] for animation: with [`Style::stability`], cells remember their
/// choice in `history` and keep it until a new one wins by the margin, so
/// glyphs don't shimmer. Keep one `history` per view.
pub fn draw_stable(r: &Raster, grid: &mut Grid, view: Rect, style: &Style, history: &mut History) {
    draw_with(r, grid, view, style, Some(history));
}

fn draw_with(r: &Raster, grid: &mut Grid, view: Rect, style: &Style, history: Option<&mut History>) {
    draw_in_bands(r, grid, view, style, history, None);
}

/// [`draw_with`] in `bands` bands of rows (`None`: as many as suit the
/// size and the threads).
fn draw_in_bands(
    r: &Raster,
    grid: &mut Grid,
    view: Rect,
    style: &Style,
    mut history: Option<&mut History>,
    bands: Option<usize>,
) {
    let _s = ae_profile::span("ascii convert");
    if view.w <= 0 || view.h <= 0 || r.width() == 0 || r.height() == 0 {
        return;
    }
    let metered;
    let style = match (style.auto_exposure, meter(r)) {
        (Some(a), Some(avg)) => {
            metered = Style { exposure: style.exposure * a.exposure(avg), ..style.clone() };
            &metered
        }
        _ => style,
    };
    let sx = (r.width() / view.w as usize).max(1);
    let sy = (r.height() / view.h as usize).max(1);
    let cols = (r.width() / sx).min(view.w as usize);
    let rows = (r.height() / sy).min(view.h as usize);
    let glow = style.glow.map(|g| glow_field(r, cols, rows, sx, sy, &g)).unwrap_or_default();
    // Silhouettes: each cell's nearest depth, and the cells left dark
    // beside something much nearer.
    let (near, dark) = if style.separation > 0.0 {
        let min_depth = |cx: usize, cy: usize| {
            let mut m = f32::INFINITY;
            for y in cy * sy..(cy + 1) * sy {
                for x in cx * sx..(cx + 1) * sx {
                    m = m.min(r.depth[r.index(x, y)]);
                }
            }
            m
        };
        let mut mins = vec![0.0f32; cols * rows];
        by_rows(&mut mins, cols, sx * sy, |cy, row| {
            for (cx, m) in row.iter_mut().enumerate() {
                *m = min_depth(cx, cy);
            }
        });
        let near = mins.iter().map(|m| m + style.separation).collect();
        let dark = (0..rows * cols)
            .map(|i| {
                let (cx, cy) = (i % cols, i / cols);
                let me = mins[i];
                let n = [(cx.wrapping_sub(1), cy), (cx + 1, cy), (cx, cy.wrapping_sub(1)), (cx, cy + 1)];
                n.iter().any(|&(x, y)| x < cols && y < rows && mins[y * cols + x] < me - style.separation)
            })
            .collect();
        (near, dark)
    } else {
        (Vec::new(), Vec::new())
    };
    let dim = dark.iter().map(|&d| if d { style.outline } else { 1.0 }).collect();
    let s = Sampler { r, sx, sy, cols, glow, near, dim };
    if let Background::Solid(bg) = style.background {
        grid.fill(view, ae_core::Cell::new(' ', Rgba::WHITE, bg));
    }
    let mode = match style.mode {
        Mode::Shapes if style.glyphs.is_none() => Mode::Ramp,
        m => m,
    };
    // Memory from last frame, if it was made under the same conditions.
    let key = (cols, rows, mode.index(), style.ramp.len(), style.glyphs.as_ref().map_or(0, |g| g.len()));
    let stability = style.stability.filter(|_| history.is_some());
    if let Some(h) = history.as_deref_mut()
        && (h.key != key || h.cells.len() != cols * rows || stability.is_none())
    {
        h.key = key;
        h.cells = vec![(0, 0.0); cols * rows];
    }
    let m = stability.map_or(0.0, |st| st.margin.clamp(0.0, 0.9));
    let edges = (mode == Mode::Edges).then(|| EdgeField::new(r, style.edge_threshold));
    // Cells `cy0..cy1` into `out`, where cell (cx, cy) is at `at + (cx, cy - cy0)`,
    // with their slots of the history.
    let convert = |out: &mut Grid, at: Point, (cy0, cy1): (usize, usize), mut hist: Option<&mut [(u32, f32)]>| {
        for cy in cy0..cy1 {
            for cx in 0..cols {
                let p = at + Point::new(cx as i32, (cy - cy0) as i32);
                let i = cy * cols + cx;
                let slot = (cy - cy0) * cols + cx;
                let inv = if hist.is_some() { s.inv_depth(cx, cy) } else { 0.0 };
                // Last frame's choice, unless the content changed under it.
                let prev = match (stability, hist.as_deref()) {
                    (Some(st), Some(h)) => {
                        let (prev, prev_inv) = h[slot];
                        (prev != 0 && (inv - prev_inv).abs() <= st.release * inv.max(prev_inv)).then_some(prev)
                    }
                    _ => None,
                };
                let now = match mode {
                    _ if dark.get(i) == Some(&true) && style.outline <= 0.0 => 0,
                    Mode::Ramp => ramp_cell(&s, cx, cy, p, out, style, prev, m),
                    Mode::Edges => match edge_cell(&s, edges.as_ref().unwrap(), cx, cy, p, out, style, prev, m) {
                        Some(h) => h,
                        None => ramp_cell(&s, cx, cy, p, out, style, prev, m),
                    },
                    Mode::HalfBlock => {
                        half_cell(&s, cx, cy, p, out, style);
                        0
                    }
                    Mode::Quadrant => quad_cell(&s, cx, cy, p, out, style, prev, m),
                    Mode::Braille => braille_cell(&s, cx, cy, p, out, style, prev, m),
                    Mode::Shapes => shape_cell(&s, style.glyphs.as_ref().unwrap(), cx, cy, p, out, style, prev, m),
                };
                if let Some(h) = hist.as_deref_mut() {
                    h[slot] = (now, inv);
                }
                if let Some(g) = &style.glow {
                    add_glow_bg(out, p, glow_tint(s.glow[cy * cols + cx], g));
                }
            }
        }
    };
    let hist = history.map(|h| &mut h.cells[..]);
    let bands = bands.unwrap_or_else(|| crate::render::band_count(cols * sx, rows * sy)).min(rows);
    if bands <= 1 {
        convert(grid, view.pos(), (0, rows), hist);
        return;
    }
    // Several threads: each converts a band of rows into its own copy of
    // that part of the grid (cells read what is there: `Background::Keep`),
    // copied back after. The same cells as one pass.
    let per = rows.div_ceil(bands);
    // (First row, the band's grid, its history.)
    type Part<'h> = (usize, Grid, Option<&'h mut [(u32, f32)]>);
    let mut parts: Vec<Part> = Vec::new();
    let mut hist = hist;
    for cy0 in (0..rows).step_by(per) {
        let n = per.min(rows - cy0);
        let mut g = Grid::new(cols as i32, n as i32);
        for y in 0..n {
            for x in 0..cols {
                if let Some(c) = grid.get(view.pos() + Point::new(x as i32, (cy0 + y) as i32)) {
                    g.set(Point::new(x as i32, y as i32), *c);
                }
            }
        }
        let h = hist.take().map(|h| {
            let (mine, rest) = h.split_at_mut(n * cols);
            hist = Some(rest);
            mine
        });
        parts.push((cy0, g, h));
    }
    crate::render::for_each_band(parts.iter_mut().collect(), |(cy0, g, h)| {
        let n = g.height() as usize;
        convert(g, Point::new(0, 0), (*cy0, *cy0 + n), h.as_deref_mut());
    });
    for (cy0, g, _) in &parts {
        for y in 0..g.height() {
            for x in 0..g.width() {
                let p = view.pos() + Point::new(x, *cy0 as i32 + y);
                if grid.in_bounds(p) {
                    grid.set(p, *g.get(Point::new(x, y)).unwrap());
                }
            }
        }
    }
}

/// Ramp: the level by brightness (plus dither), kept while it stays within
/// half a level plus the margin of last frame's.
#[allow(clippy::too_many_arguments)]
fn ramp_cell(
    s: &Sampler,
    cx: usize,
    cy: usize,
    p: Point,
    g: &mut Grid,
    style: &Style,
    prev: Option<u32>,
    m: f32,
) -> u32 {
    let a = s.cell(cx, cy);
    if a.coverage() < style.min_coverage || style.ramp.is_empty() {
        return 0;
    }
    let c = a.mean();
    let l = style.tone(c);
    let n = style.ramp.len();
    let d = if style.dither { bayer(p.x, p.y) - 0.5 } else { 0.0 };
    let mut v = l * (n - 1) as f32 + d;
    // Scatter lit cells only: shadow stays empty.
    if v >= 0.5 {
        v = (v + (cell_hash(p.x, p.y) - 0.5) * style.scatter).max(1.0);
    }
    let mut k = (v.round().max(0.0) as usize).min(n - 1);
    if let Some(pk) = held(prev, HOLD_RAMP).map(|v| v as usize)
        && pk < n
        && (v - pk as f32).abs() <= 0.5 + m
    {
        k = pk;
    }
    g.put(p, style.ramp[k], style.glyph_fg(c, l), style.cell_bg(c));
    hold(HOLD_RAMP, k as u32)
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

/// An edge glyph, or `None` for too few edge pixels. Last frame's edge
/// stays with fewer pixels (by the margin) and keeps its direction while
/// the angle stays within the margin of its sector.
#[allow(clippy::too_many_arguments)]
fn edge_cell(
    s: &Sampler,
    e: &EdgeField,
    cx: usize,
    cy: usize,
    p: Point,
    g: &mut Grid,
    style: &Style,
    prev: Option<u32>,
    m: f32,
) -> Option<u32> {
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
    color += s.glow(cx, cy) * covered as f32;
    let full = ((s.sx * s.sy) as f32 * style.edge_fill).ceil().max(1.0) as u32;
    let was = held(prev, HOLD_EDGE);
    let need = if was.is_some() { (full as f32 * (1.0 - m)).ceil().max(1.0) as u32 } else { full };
    if count < need {
        return None;
    }
    // Dominant gradient direction (sign-free), then the edge runs across it.
    let theta = 0.5 * (2.0 * xy).atan2(xx - yy);
    let deg = (theta.to_degrees() + 90.0).rem_euclid(180.0);
    let mut k = if !(22.5..157.5).contains(&deg) {
        0
    } else if deg < 67.5 {
        1
    } else if deg < 112.5 {
        2
    } else {
        3
    };
    if let Some(pk) = was.filter(|&pk| pk < 4) {
        let off = (deg - pk as f32 * 45.0).abs();
        if off.min(180.0 - off) <= 22.5 + m * 45.0 {
            k = pk as usize;
        }
    }
    let fg = style.edge_color.unwrap_or_else(|| {
        if covered == 0 { style.glyph_fg(Vec3::ONE, 1.0) } else { style.glyph_fg(color / covered as f32, 1.0) }
    });
    let bg = if covered * 2 >= (s.sx * s.sy) as u32 {
        style.cell_bg(color / covered.max(1) as f32)
    } else {
        Rgba::TRANSPARENT
    };
    g.put(p, style.edge_glyphs[k], fg, bg);
    Some(hold(HOLD_EDGE, k as u32))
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

/// Quadrants: last frame's split stays while its error is within the
/// margin of the best.
#[allow(clippy::too_many_arguments)]
fn quad_cell(
    s: &Sampler,
    cx: usize,
    cy: usize,
    p: Point,
    g: &mut Grid,
    style: &Style,
    prev: Option<u32>,
    m: f32,
) -> u32 {
    let q = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| s.part(cx, cy, 2, 2, i, j));
    let on: Vec<bool> = q.iter().map(|a| a.coverage() >= style.min_coverage).collect();
    let mask = on.iter().enumerate().fold(0usize, |m, (i, &b)| if b { m | 1 << i } else { m });
    if mask == 0 {
        return 0;
    }
    let col = q.map(|a| a.mean());
    if mask != 15 {
        // Partly covered: the covered part in its average color.
        let sum: Vec3 = (0..4).filter(|&i| on[i]).map(|i| col[i]).sum();
        let avg = sum / mask.count_ones() as f32;
        g.put(p, QUADRANTS[mask], style.block_color(avg), Rgba::TRANSPARENT);
        return hold(HOLD_QUAD, mask as u32);
    }
    // Fully covered: the two-color split with the least error. The solid
    // block goes first and a split must beat it clearly, so near-flat cells
    // don't flip between patterns from rounding (the GPU pass agrees, and
    // animation doesn't shimmer).
    let mut best = (f32::MAX, 15usize, Vec3::ZERO, Vec3::ZERO);
    let was = held(prev, HOLD_QUAD).map(|v| v as usize);
    let mut kept = None;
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
        if was == Some(pat) {
            kept = Some((err, pat, ma, mb));
        }
        if err < best.0 - QUAD_MARGIN {
            best = (err, pat, ma, mb);
        }
    }
    if let Some(k) = kept.filter(|k| k.0 <= best.0 * (1.0 + m) + QUAD_MARGIN) {
        best = k;
    }
    let (_, pat, fg, bg) = best;
    g.put(p, QUADRANTS[pat], style.block_color(fg), style.block_color(bg));
    hold(HOLD_QUAD, pat as u32)
}

/// Braille: a dot that was on stays on until its brightness falls the
/// margin (× 0.1) below the threshold; one that was off needs as much above.
#[allow(clippy::too_many_arguments)]
fn braille_cell(
    s: &Sampler,
    cx: usize,
    cy: usize,
    p: Point,
    g: &mut Grid,
    style: &Style,
    prev: Option<u32>,
    m: f32,
) -> u32 {
    let was = held(prev, HOLD_BRAILLE);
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
            let t = match was {
                Some(b) if b & bit != 0 => t.max(0.01) - m * 0.1,
                Some(_) => t.max(0.01) + m * 0.1,
                None => t.max(0.01),
            };
            if l >= t {
                bits |= bit;
                color += c;
                lsum += l;
                n += 1.0;
            }
        }
    }
    if bits == 0 {
        return hold(HOLD_BRAILLE, 0);
    }
    let c = color / n;
    let ch = char::from_u32(0x2800 + bits).unwrap_or(' ');
    g.put(p, ch, style.glyph_fg(c, lsum / n), style.cell_bg(c));
    hold(HOLD_BRAILLE, bits)
}

// ----- shapes ------------------------------------------------------------------------

/// Glyph coverage sampled on a small grid, for shape matching.
#[derive(Clone, Debug)]
pub struct GlyphSet {
    /// Samples across a glyph.
    pub sx: usize,
    /// Samples down a glyph.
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

    /// Glyphs in the set.
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    /// The glyphs from the sparsest (space) to the densest, by mean ink:
    /// a ramp for [`Style::ramp`].
    pub fn ramp(&self) -> Vec<char> {
        let mut g: Vec<(char, f32)> = self.glyphs.iter().map(|(c, _, m)| (*c, *m)).collect();
        g.sort_by(|a, b| a.1.total_cmp(&b.1));
        g.into_iter().map(|(c, _)| c).collect()
    }

    /// Each glyph with its sampled coverage (`sx × sy`, row-major) and mean.
    pub fn entries(&self) -> impl Iterator<Item = (char, &[f32], f32)> {
        self.glyphs.iter().map(|(c, v, m)| (*c, v.as_slice(), *m))
    }

    /// Mean coverage of the densest glyph.
    pub fn max_mean(&self) -> f32 {
        self.max_mean
    }

    /// No glyphs.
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
        self.glyphs[self.best_index(target).0].0
    }

    /// The best glyph's index and its error.
    fn best_index(&self, target: &[f32]) -> (usize, f32) {
        let n = target.len().max(1) as f32;
        let t_mean = target.iter().sum::<f32>() / n;
        let tone_target = t_mean * self.max_mean;
        let mut best = (0, f32::MAX);
        for (gi, (_, v, c_mean)) in self.glyphs.iter().enumerate() {
            let tone = (tone_target - c_mean) * (tone_target - c_mean) * n * TONE_WEIGHT;
            if tone >= best.1 {
                continue;
            }
            let mut err = tone;
            for (t, c) in target.iter().zip(v) {
                let d = (t - t_mean) * self.max_mean - (c - c_mean);
                err += d * d;
                if err >= best.1 {
                    break;
                }
            }
            if err < best.1 {
                best = (gi, err);
            }
        }
        best
    }

    /// Glyph `gi`'s full error against `target` (as in [`Self::best`]).
    fn error(&self, gi: usize, target: &[f32]) -> f32 {
        let n = target.len().max(1) as f32;
        let t_mean = target.iter().sum::<f32>() / n;
        let (_, v, c_mean) = &self.glyphs[gi];
        let tone_target = t_mean * self.max_mean;
        let mut err = (tone_target - c_mean) * (tone_target - c_mean) * n * TONE_WEIGHT;
        for (t, c) in target.iter().zip(v) {
            let d = (t - t_mean) * self.max_mean - (c - c_mean);
            err += d * d;
        }
        err
    }
}

/// How much matching the brightness counts against matching the shape.
const TONE_WEIGHT: f32 = 6.0;

/// Shapes: last frame's glyph stays while its error is within the margin
/// of the best.
#[allow(clippy::too_many_arguments)]
fn shape_cell(
    s: &Sampler,
    set: &GlyphSet,
    cx: usize,
    cy: usize,
    p: Point,
    g: &mut Grid,
    style: &Style,
    prev: Option<u32>,
    m: f32,
) -> u32 {
    let a = s.cell(cx, cy);
    if a.coverage() < style.min_coverage * 0.5 {
        return 0;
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
        // Flat: brightness says more than shape.
        return ramp_cell(s, cx, cy, p, g, style, prev, m);
    }
    let (mut gi, best) = set.best_index(&target);
    if let Some(pg) = held(prev, HOLD_SHAPE).map(|v| v as usize).filter(|&pg| pg < set.len() && pg != gi)
        && set.error(pg, &target) <= best * (1.0 + m) + 1e-6
    {
        gi = pg;
    }
    let ch = set.glyphs[gi].0;
    if !(ch == ' ' && style.background == Background::Keep) {
        let c = a.mean();
        g.put(p, ch, style.glyph_fg(c, style.tone(c)), style.cell_bg(c));
    }
    hold(HOLD_SHAPE, gi as u32)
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

    #[test]
    fn glow_lights_up_empty_cells_around_a_bright_thing() {
        use crate::{Camera3D, Material, Mesh, Renderer3D};
        use glam::{Mat4, Vec3 as V};
        let view = Rect::new(0, 0, 60, 30);
        let mut r3d = Renderer3D::for_view(view, Mode::Ramp.sub(), 0.5);
        r3d.camera = Camera3D::looking_at(V::new(0.0, 0.0, 6.0), V::ZERO, 60.0);
        r3d.begin(V::ZERO);
        let lantern = Material { unlit: true, ..Material::color(V::new(1.0, 0.8, 0.4)) };
        r3d.draw(&Mesh::sphere(0.4, 16, 12), Mat4::IDENTITY, &lantern);
        r3d.end();
        let style = Style { glow: Some(Glow { radius: 3.0, ..Glow::default() }), ..Style::new(Mode::Ramp) };
        let mut g = Grid::new(60, 30);
        draw(r3d.raster(), &mut g, view, &style);
        let mut plain = Grid::new(60, 30);
        draw(r3d.raster(), &mut plain, view, &Style::new(Mode::Ramp));
        let lit = |x: i32, y: i32| {
            let p = Point::new(x, y);
            g.get(p).zip(plain.get(p)).is_some_and(|(a, b)| a.bg != b.bg)
        };
        // The sphere covers about 4 rows around (30, 15).
        let (cx, cy) = (30, 15);
        let reach = |dx: i32, dy: i32| (1..30).take_while(|&k| lit(cx + dx * k, cy + dy * k)).count();
        let (right, down) = (reach(1, 0), reach(0, 1));
        assert!(down >= 3, "glow spreads below: {down}");
        assert!(right as f32 > down as f32 * 1.5, "round on screen: {right} columns vs {down} rows");
        assert!(!lit(1, 1), "far corners stay dark");
        // Warm light tints warm.
        let c = g.get(Point::new(cx, cy + 3)).unwrap().bg;
        assert!(c.r >= c.b, "{c:?}");
    }

    /// A flat gray raster at depth `d` (one cell per 4×4 pixels).
    fn flat(cols: usize, rows: usize, v: f32, d: f32) -> Raster {
        let mut r = raster(cols * 4, rows * 4, |_, _| Some(v));
        r.depth.iter_mut().for_each(|x| *x = d);
        r
    }

    fn glyph(g: &Grid) -> char {
        g.get(Point::new(0, 0)).unwrap().glyph
    }

    /// Brightness hovering at a ramp threshold flickers without memory and
    /// holds still with it; a real change still comes through.
    #[test]
    fn stability_holds_glyphs_at_thresholds() {
        let style = Style::new(Mode::Ramp);
        let n = style.ramp.len() as f32 - 1.0;
        // Right at the step between levels 4 and 5, wobbling a little.
        let at = |k: f32| (k + 0.5) / n;
        let wobble = [at(4.0) - 0.01, at(4.0) + 0.01];
        let (mut flips_plain, mut flips_stable) = (0, 0);
        let mut h = History::new();
        let (mut last_p, mut last_s) = (None, None);
        for f in 0..20 {
            let r = flat(1, 1, wobble[f % 2], 2.0);
            let (mut a, mut b) = (Grid::new(1, 1), Grid::new(1, 1));
            draw(&r, &mut a, Rect::new(0, 0, 1, 1), &style);
            draw_stable(&r, &mut b, Rect::new(0, 0, 1, 1), &style, &mut h);
            flips_plain += (last_p.is_some_and(|c| c != glyph(&a))) as u32;
            flips_stable += (last_s.is_some_and(|c| c != glyph(&b))) as u32;
            last_p = Some(glyph(&a));
            last_s = Some(glyph(&b));
        }
        assert_eq!(flips_plain, 19, "without memory it flickers every frame");
        assert_eq!(flips_stable, 0, "with memory it holds");
        // Two levels brighter: it moves.
        let mut b = Grid::new(1, 1);
        draw_stable(&flat(1, 1, 6.0 / n, 2.0), &mut b, Rect::new(0, 0, 1, 1), &style, &mut h);
        assert_eq!(glyph(&b), style.ramp[6], "a real change comes through");
    }

    /// When the content under a cell changes (its depth jumps), it picks
    /// afresh at once instead of holding the old glyph.
    #[test]
    fn stability_releases_on_new_content() {
        let style = Style::new(Mode::Ramp);
        let n = style.ramp.len() as f32 - 1.0;
        let mut h = History::new();
        let mut g = Grid::new(1, 1);
        draw_stable(&flat(1, 1, 4.4 / n, 2.0), &mut g, Rect::new(0, 0, 1, 1), &style, &mut h);
        assert_eq!(glyph(&g), style.ramp[4]);
        // Same depth, a bit brighter (0.8 levels: within half a level plus
        // the margin): held.
        draw_stable(&flat(1, 1, 4.8 / n, 2.0), &mut g, Rect::new(0, 0, 1, 1), &style, &mut h);
        assert_eq!(glyph(&g), style.ramp[4]);
        // Something nearer passes in front with that same brightness: new.
        draw_stable(&flat(1, 1, 4.8 / n, 1.0), &mut g, Rect::new(0, 0, 1, 1), &style, &mut h);
        assert_eq!(glyph(&g), style.ramp[5]);
    }

    /// Bands of rows (threads) give the same cells as one pass: every
    /// mode, glow and separation, a grid with something on it, a view
    /// hanging over the grid's edge, and history kept over frames.
    #[test]
    fn bands_convert_the_same_cells_as_one_pass() {
        let frame = |t: f32| {
            raster(96, 120, move |x, y| {
                let (fx, fy) = (x as f32 / 95.0, y as f32 / 119.0);
                (fx * fx + fy * fy < 1.4).then_some(((fx * 9.0 + t).sin() * (fy * 6.0).cos()).abs())
            })
        };
        let mut frames = [frame(0.0), frame(0.4)];
        for (k, f) in frames.iter_mut().enumerate() {
            // Depth steps, for separation.
            for (i, d) in f.depth.iter_mut().enumerate() {
                if d.is_finite() && (i % 96) > 40 + k * 3 {
                    *d = 3.0;
                }
            }
        }
        let set = std::sync::Arc::new(GlyphSet::ascii(4, 6));
        for mode in Mode::ALL {
            let style = Style {
                glyphs: Some(set.clone()),
                stability: Some(Stability::default()),
                glow: Some(Glow { threshold: 0.5, ..Glow::default() }),
                separation: 0.5,
                outline: 0.3,
                ..Style::new(mode)
            };
            let view = Rect::new(3, 2, 24, 20);
            let mut out = [Grid::new(22, 19), Grid::new(22, 19)];
            for g in &mut out {
                g.put(Point::new(20, 3), 'X', Rgba::RED, Rgba::BLUE);
            }
            let mut hist = [History::new(), History::new()];
            for f in &frames {
                for (k, bands) in [1, 4].into_iter().enumerate() {
                    draw_in_bands(f, &mut out[k], view, &style, Some(&mut hist[k]), Some(bands));
                }
                assert!(out[0].cells() == out[1].cells(), "{mode:?}");
            }
        }
    }

    /// With no memory yet (first frame) or stability off, every mode gives
    /// exactly what `draw` gives.
    #[test]
    fn stable_drawing_starts_like_draw() {
        let r = raster(48, 48, |x, y| {
            let (fx, fy) = (x as f32 / 47.0, y as f32 / 47.0);
            (fx * fx + fy * fy < 1.2).then_some(((fx * 7.0).sin() * (fy * 5.0).cos()).abs())
        });
        let set = std::sync::Arc::new(GlyphSet::ascii(4, 6));
        for mode in Mode::ALL {
            for stability in [Some(Stability::default()), None] {
                let style = Style { glyphs: Some(set.clone()), stability, dither: true, ..Style::new(mode) };
                let view = Rect::new(0, 0, 12, 8);
                let (mut a, mut b) = (Grid::new(12, 8), Grid::new(12, 8));
                draw(&r, &mut a, view, &style);
                let mut h = History::new();
                draw_stable(&r, &mut b, view, &style, &mut h);
                assert_eq!(a.to_text(), b.to_text(), "{mode:?}");
                // The same frame again changes nothing either.
                draw_stable(&r, &mut b, view, &style, &mut h);
                assert_eq!(a.to_text(), b.to_text(), "{mode:?} again");
            }
        }
    }
}
