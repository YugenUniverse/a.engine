//! Fonts: where glyph shapes come from.

use std::fmt;
use std::path::{Path, PathBuf};

use ae_core::cp437;

use crate::mask::Mask;
use crate::procedural;

/// The bundled default font (Noto Sans Mono, SIL Open Font License 1.1).
pub const DEFAULT_TTF: &[u8] = include_bytes!("../../../assets/fonts/NotoSansMono-Regular.ttf");
/// Default pixel size for TTF fonts.
pub const DEFAULT_PX: f32 = 16.0;
/// The largest TTF pixel size (a cell must fit the glyph atlas).
pub const MAX_PX: f32 = 1024.0;

/// Fonts for glyphs the main font lacks (Noto Sans Symbols 2, Symbols and
/// Math, OFL 1.1), cut down to what ASCII art draws with: arrows, maths,
/// technical, geometric shapes, symbols (☺ ♥ ♪ ☼ ★ ⚔), dingbats, chess.
pub const FALLBACK_TTF: [&[u8]; 3] = [
    include_bytes!("../../../assets/fonts/NotoSansSymbols2-ascii.ttf"),
    include_bytes!("../../../assets/fonts/NotoSansSymbols-ascii.ttf"),
    include_bytes!("../../../assets/fonts/NotoSansMath-ascii.ttf"),
];

#[derive(Debug)]
/// A font that didn't load.
pub enum FontError {
    /// The file couldn't be read.
    Io(PathBuf, std::io::Error),
    /// Not a font file the rasterizer reads.
    Ttf(String),
    /// A glyph sheet that isn't a readable image of 16×16 glyphs.
    Image(String),
    /// A font spec (`AE_FONT`) that doesn't parse.
    Spec(String),
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FontError::Io(p, e) => write!(f, "cannot read font {}: {e}", p.display()),
            FontError::Ttf(e) => write!(f, "bad TTF font: {e}"),
            FontError::Image(e) => write!(f, "bad font sheet: {e}"),
            FontError::Spec(e) => write!(f, "bad font spec: {e}"),
        }
    }
}

impl std::error::Error for FontError {}

/// Where glyphs come from.
#[derive(Clone, Debug, PartialEq)]
pub enum FontSource {
    /// The bundled Noto Sans Mono at [`DEFAULT_PX`]: tall cells, readable text.
    Default,
    /// Built-in 8×8 bitmap font (public domain, from `font8x8`): square cells.
    Builtin8x8,
    /// Tiny bitmap fonts for dense grids (printable ASCII; box, block and
    /// braille glyphs drawn procedurally): 4×6 or 6×8 cells.
    Tiny(crate::tiny::Tiny),
    /// A TrueType/OpenType file rasterized at `px` pixels.
    Ttf {
        /// The file.
        path: PathBuf,
        /// The size it is drawn at, in pixels.
        px: f32,
    },
    /// TTF data compiled into the program.
    TtfBytes {
        /// The font file's bytes.
        bytes: &'static [u8],
        /// The size it is drawn at, in pixels.
        px: f32,
    },
    /// A 16×16 CP437 glyph sheet image (PNG), the classic roguelike format.
    Sheet {
        /// The image file.
        path: PathBuf,
    },
}

/// A font choice that can be loaded later; cheap to clone and store in configs.
#[derive(Clone, Debug, PartialEq)]
pub struct FontSpec {
    /// Where the glyphs come from.
    pub source: FontSource,
    /// Force a cell size; glyphs are centered in it. `None` = the font's own.
    pub cell: Option<(u32, u32)>,
    /// Draw box/block/braille glyphs procedurally (seamless). Default on.
    pub procedural: bool,
    /// Glyphs the font lacks come from the bundled fallbacks (Noto Sans
    /// Mono for fonts other than it, then [`FALLBACK_TTF`]), scaled to the
    /// cell. Default on.
    pub fallback: bool,
}

impl Default for FontSpec {
    fn default() -> Self {
        Self { source: FontSource::Default, cell: None, procedural: true, fallback: true }
    }
}

impl FontSpec {
    /// The built-in 8×8 font (classic square cells).
    pub fn builtin_8x8() -> Self {
        Self { source: FontSource::Builtin8x8, ..Default::default() }
    }
    /// 4×6 cells: the densest grid (480×180 cells on a 1080p screen at
    /// zoom 1, 240×90 at zoom 2).
    pub fn tiny_4x6() -> Self {
        Self { source: FontSource::Tiny(crate::tiny::Tiny::T4x6), ..Default::default() }
    }
    /// 6×8 cells: dense but easier to read (320×135 cells on 1080p).
    pub fn tiny_6x8() -> Self {
        Self { source: FontSource::Tiny(crate::tiny::Tiny::T6x8), ..Default::default() }
    }
    /// A TTF/OTF file at `px` pixels.
    pub fn ttf(path: impl Into<PathBuf>, px: f32) -> Self {
        Self { source: FontSource::Ttf { path: path.into(), px }, ..Default::default() }
    }
    /// TTF data compiled into the program, at `px` pixels.
    pub fn ttf_bytes(bytes: &'static [u8], px: f32) -> Self {
        Self { source: FontSource::TtfBytes { bytes, px }, ..Default::default() }
    }
    /// A 16×16 CP437 glyph sheet image.
    pub fn sheet(path: impl Into<PathBuf>) -> Self {
        Self { source: FontSource::Sheet { path: path.into() }, ..Default::default() }
    }
    /// The default font at another pixel size.
    pub fn default_px(px: f32) -> Self {
        Self::ttf_bytes(DEFAULT_TTF, px)
    }
    /// Force the cell size (e.g. square 16×16 cells from a TTF).
    pub fn cell(mut self, w: u32, h: u32) -> Self {
        self.cell = Some((w, h));
        self
    }
    /// Draw box, block and braille glyphs procedurally (on), or from the font (off).
    pub fn procedural(mut self, on: bool) -> Self {
        self.procedural = on;
        self
    }
    /// Glyphs it lacks from the bundled fallback fonts (on by default).
    pub fn fallback(mut self, on: bool) -> Self {
        self.fallback = on;
        self
    }

    /// Parse a spec string: `default`, `default:20`, `8x8`, `6x8`, `4x6`, `file.ttf`,
    /// `file.ttf:18`, `sheet.png`, each optionally followed by `@WxH`.
    pub fn parse(s: &str) -> Result<Self, FontError> {
        let bad = || FontError::Spec(s.to_string());
        let (src, cell) = match s.rsplit_once('@') {
            Some((a, c)) => {
                let (w, h) = c.split_once('x').ok_or_else(bad)?;
                (a, Some((w.parse().map_err(|_| bad())?, h.parse().map_err(|_| bad())?)))
            }
            None => (s, None),
        };
        let (name, px) = match src.rsplit_once(':') {
            Some((n, p)) if p.parse::<f32>().is_ok() => (n, Some(p.parse::<f32>().unwrap())),
            _ => (src, None),
        };
        let lower = name.to_lowercase();
        let mut spec = match lower.as_str() {
            "default" | "noto" => FontSpec::default_px(px.unwrap_or(DEFAULT_PX)),
            "8x8" | "builtin" | "builtin8x8" => FontSpec::builtin_8x8(),
            "6x8" | "tiny6x8" => FontSpec::tiny_6x8(),
            "4x6" | "tiny4x6" | "tiny" => FontSpec::tiny_4x6(),
            _ if lower.ends_with(".png") => FontSpec::sheet(name),
            _ if lower.ends_with(".ttf") || lower.ends_with(".otf") => FontSpec::ttf(name, px.unwrap_or(DEFAULT_PX)),
            _ => return Err(bad()),
        };
        spec.cell = cell;
        Ok(spec)
    }

    /// Loads the font: reads the file and sizes the cells.
    pub fn load(&self) -> Result<Font, FontError> {
        let px = match &self.source {
            FontSource::Ttf { px, .. } | FontSource::TtfBytes { px, .. } => Some(*px),
            _ => None,
        };
        if let Some(px) = px
            && !(px.is_finite() && px > 0.0 && px <= MAX_PX)
        {
            return Err(FontError::Spec(format!("font size {px} (it must be above 0 and at most {MAX_PX})")));
        }
        let kind = match &self.source {
            FontSource::Default => Kind::ttf(DEFAULT_TTF, DEFAULT_PX)?,
            FontSource::TtfBytes { bytes, px } => Kind::ttf(bytes, *px)?,
            FontSource::Ttf { path, px } => {
                let data = ae_core::files::read(path).map_err(|e| FontError::Io(path.clone(), e))?;
                Kind::ttf(&data, *px)?
            }
            FontSource::Builtin8x8 => Kind::Builtin8x8,
            FontSource::Tiny(t) => Kind::Tiny(*t),
            FontSource::Sheet { path } => Kind::sheet(path)?,
        };
        let natural = kind.natural_cell();
        let (cw, ch) = self.cell.unwrap_or(natural);
        // A cell must fit the glyph atlas (one texture, `MAX_ATLAS_SIDE` a side).
        let max = crate::atlas::MAX_ATLAS_SIDE;
        if cw > max || ch > max {
            return Err(FontError::Spec(format!("cell {cw}×{ch} is larger than the glyph atlas ({max}×{max})")));
        }
        let mut fallbacks = Vec::new();
        if self.fallback {
            let main_is_mono = matches!(self.source, FontSource::Default)
                || matches!(&self.source, FontSource::TtfBytes { bytes, .. } if std::ptr::eq(*bytes, DEFAULT_TTF));
            let datas = (!main_is_mono).then_some(DEFAULT_TTF).into_iter().chain(FALLBACK_TTF);
            for data in datas {
                if let Ok(f) = fontdue::Font::from_bytes(data, fontdue::FontSettings::default()) {
                    fallbacks.push(f);
                }
            }
        }
        let px = match &kind {
            Kind::Ttf { px, .. } => *px,
            _ => natural.1 as f32 * 0.9,
        };
        Ok(Font { kind, natural, cell: (cw.max(1), ch.max(1)), procedural: self.procedural, fallbacks, px })
    }
}

enum Kind {
    Ttf {
        font: Box<fontdue::Font>,
        px: f32,
        baseline: f32,
        advance: f32,
        cell: (u32, u32),
    },
    Builtin8x8,
    Tiny(crate::tiny::Tiny),
    /// 256 glyphs indexed by CP437 code.
    Sheet {
        glyphs: Vec<Mask>,
        cell: (u32, u32),
    },
}

impl Kind {
    fn ttf(data: &[u8], px: f32) -> Result<Kind, FontError> {
        let font = fontdue::Font::from_bytes(data, fontdue::FontSettings::default())
            .map_err(|e| FontError::Ttf(e.to_string()))?;
        let lm =
            font.horizontal_line_metrics(px).ok_or_else(|| FontError::Ttf("font has no horizontal metrics".into()))?;
        let advance = font.metrics('M', px).advance_width;
        let cell = (advance.round().max(1.0) as u32, (lm.ascent - lm.descent).ceil().max(1.0) as u32);
        Ok(Kind::Ttf { font: Box::new(font), px, baseline: lm.ascent.round(), advance, cell })
    }

    fn sheet(path: &Path) -> Result<Kind, FontError> {
        // Through `ae_core::files`, so a sheet loads in the browser too.
        let bytes = ae_core::files::read(path).map_err(|e| FontError::Io(path.to_path_buf(), e))?;
        let img = image::load_from_memory(&bytes).map_err(|e| FontError::Image(format!("{}: {e}", path.display())))?;
        let img = img.to_rgba8();
        let (w, h) = img.dimensions();
        if w % 16 != 0 || h % 16 != 0 || w == 0 || h == 0 {
            return Err(FontError::Image(format!("{w}×{h} is not a 16×16 glyph grid")));
        }
        let (cw, ch) = (w / 16, h / 16);
        let has_alpha = img.pixels().any(|p| p[3] < 255);
        let magenta = |p: &image::Rgba<u8>| p[0] > 250 && p[1] < 5 && p[2] > 250;
        let keyed = !has_alpha && magenta(img.get_pixel(0, 0));
        let glyphs = (0..256u32)
            .map(|code| {
                let (gx, gy) = ((code % 16) * cw, (code / 16) * ch);
                let mut m = Mask::new(cw, ch);
                for y in 0..ch {
                    for x in 0..cw {
                        let p = img.get_pixel(gx + x, gy + y);
                        let lum = ((p[0] as u32 * 54 + p[1] as u32 * 183 + p[2] as u32 * 19) / 256) as u8;
                        let v = if has_alpha {
                            p[3]
                        } else if keyed && magenta(p) {
                            0
                        } else {
                            lum
                        };
                        m.data[(y * cw + x) as usize] = v;
                    }
                }
                m
            })
            .collect();
        Ok(Kind::Sheet { glyphs, cell: (cw, ch) })
    }

    fn natural_cell(&self) -> (u32, u32) {
        match self {
            Kind::Ttf { cell, .. } | Kind::Sheet { cell, .. } => *cell,
            Kind::Builtin8x8 => (8, 8),
            Kind::Tiny(t) => t.cell(),
        }
    }

    /// The glyph at the font's natural cell size, or `None` if missing.
    fn glyph(&self, ch: char) -> Option<Mask> {
        match self {
            Kind::Ttf { font, px, baseline, advance, cell } => {
                if ch != ' ' && font.lookup_glyph_index(ch) == 0 {
                    return None;
                }
                let (metrics, bitmap) = font.rasterize(ch, *px);
                let mut m = Mask::new(cell.0, cell.1);
                let src = Mask { w: metrics.width as u32, h: metrics.height as u32, data: bitmap };
                // Center by advance so slightly narrow/wide glyphs stay in the cell.
                let ox = metrics.xmin + ((cell.0 as f32 - advance) / 2.0).round() as i32;
                let oy = *baseline as i32 - metrics.height as i32 - metrics.ymin;
                m.blit(&src, ox, oy);
                Some(m)
            }
            Kind::Builtin8x8 => {
                use font8x8::UnicodeFonts;
                let rows = font8x8::BASIC_FONTS
                    .get(ch)
                    .or_else(|| font8x8::LATIN_FONTS.get(ch))
                    .or_else(|| font8x8::GREEK_FONTS.get(ch))
                    .or_else(|| font8x8::BOX_FONTS.get(ch))
                    .or_else(|| font8x8::BLOCK_FONTS.get(ch))
                    .or_else(|| font8x8::MISC_FONTS.get(ch))
                    .or_else(|| font8x8::HIRAGANA_FONTS.get(ch))?;
                let mut m = Mask::new(8, 8);
                for (y, row) in rows.iter().enumerate() {
                    for x in 0..8 {
                        if row & (1 << x) != 0 {
                            m.data[y * 8 + x] = 255;
                        }
                    }
                }
                Some(m)
            }
            Kind::Tiny(t) => t.glyph(ch),
            Kind::Sheet { glyphs, .. } => cp437::from_char(ch).map(|c| glyphs[c as usize].clone()),
        }
    }
}

/// A loaded font: turns characters into cell-sized coverage masks.
pub struct Font {
    kind: Kind,
    natural: (u32, u32),
    cell: (u32, u32),
    procedural: bool,
    fallbacks: Vec<fontdue::Font>,
    /// The size fallback glyphs are drawn at (the main font's).
    px: f32,
}

impl Font {
    /// Cell size in pixels.
    pub fn cell_size(&self) -> (u32, u32) {
        self.cell
    }

    /// A cell-sized coverage mask for `ch`, or `None` if the font lacks it.
    pub fn rasterize(&self, ch: char) -> Option<Mask> {
        let (cw, chh) = self.cell;
        if ch == ' ' {
            return Some(Mask::new(cw, chh));
        }
        if self.procedural
            && let Some(m) = procedural::draw(ch, cw, chh)
        {
            return Some(m);
        }
        let g = self.kind.glyph(ch).or_else(|| {
            // Fall back to procedural even when off, rather than tofu.
            procedural::draw(ch, self.natural.0, self.natural.1)
        });
        let g = match g {
            Some(g) => g,
            None => return self.fallback_glyph(ch),
        };
        if (g.w, g.h) == self.cell {
            return Some(g);
        }
        let mut m = Mask::new(cw, chh);
        m.blit(&g, (cw as i32 - g.w as i32) / 2, (chh as i32 - g.h as i32) / 2);
        Some(m)
    }

    /// `ch` from the first fallback font that has it, fitted to the cell:
    /// on the main font's baseline when it fits, else scaled down and
    /// centred.
    fn fallback_glyph(&self, ch: char) -> Option<Mask> {
        let f = self.fallbacks.iter().find(|f| f.lookup_glyph_index(ch) != 0)?;
        let (cw, chh) = self.cell;
        let mut px = self.px * chh as f32 / self.natural.1.max(1) as f32;
        let (mut metrics, mut bitmap) = f.rasterize(ch, px);
        // (Symbol fonts draw big: shrink until it fits the cell.)
        let over = (metrics.width as f32 / cw as f32).max(metrics.height as f32 / chh as f32);
        if over > 1.0 {
            px /= over * 1.02;
            (metrics, bitmap) = f.rasterize(ch, px);
        }
        let src = Mask { w: metrics.width as u32, h: metrics.height as u32, data: bitmap };
        let lm = f.horizontal_line_metrics(px);
        let ox = (cw as i32 - src.w as i32) / 2;
        // On a baseline like the main font's (ascent ≈ 80% of the cell)
        // when that keeps it inside; else centred.
        let baseline = (chh as f32 * 0.78).round() as i32;
        let mut oy = baseline - src.h as i32 - metrics.ymin;
        if oy < 0 || oy + src.h as i32 > chh as i32 || lm.is_none() {
            oy = (chh as i32 - src.h as i32) / 2;
        }
        let mut m = Mask::new(cw, chh);
        m.blit(&src, ox, oy);
        Some(m)
    }

    /// The mask used for characters the font does not have: a hollow box.
    pub fn tofu(&self) -> Mask {
        let (w, h) = self.cell;
        let mut m = Mask::new(w, h);
        let (x0, y0, x1, y1) = (1, (h / 6) as i32, w as i32 - 1, h as i32 - (h / 6) as i32);
        m.fill(x0, y0, x1, y0 + 1);
        m.fill(x0, y1 - 1, x1, y1);
        m.fill(x0, y0, x0 + 1, y1);
        m.fill(x1 - 1, y0, x1, y1);
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_glyphs_come_from_the_fallbacks() {
        let f = FontSpec::default().load().unwrap();
        let (w, h) = f.cell_size();
        for ch in ['☺', '♥', '♪', '★', '⚔', '⇄', '⌂', '∟', '✕'] {
            let m = f.rasterize(ch).unwrap_or_else(|| panic!("{ch} is drawn"));
            assert_eq!((m.w, m.h), (w, h));
            assert!(!m.is_empty(), "{ch}");
        }
        assert!(FontSpec::default().fallback(false).load().unwrap().rasterize('☺').is_none());
        // A bitmap font gets them too, in its own cell.
        let f = FontSpec::builtin_8x8().load().unwrap();
        assert!(f.rasterize('♥').is_some_and(|m| m.w == 8 && !m.is_empty()));
    }

    #[test]
    fn default_font_loads() {
        let f = FontSpec::default().load().unwrap();
        let (w, h) = f.cell_size();
        assert!((8..=12).contains(&w) && (18..=26).contains(&h), "cell {w}×{h}");
        assert!(!f.rasterize('@').unwrap().is_empty());
        assert!(f.rasterize(' ').unwrap().is_empty());
        assert!(f.rasterize('\u{10FFFD}').is_none());
    }

    #[test]
    fn builtin_8x8() {
        let f = FontSpec::builtin_8x8().load().unwrap();
        assert_eq!(f.cell_size(), (8, 8));
        let a = f.rasterize('A').unwrap();
        assert!(!a.is_empty());
        // Procedural lines fill the cell edge to edge.
        let line = f.rasterize('─').unwrap();
        assert!(line.get(0, 3) > 0 && line.get(7, 3) > 0);
    }

    #[test]
    fn tiny_fonts() {
        for (spec, cell) in [(FontSpec::tiny_4x6(), (4, 6)), (FontSpec::tiny_6x8(), (6, 8))] {
            let f = spec.load().unwrap();
            assert_eq!(f.cell_size(), cell);
            assert!(!f.rasterize('A').unwrap().is_empty());
            // Ramp characters are all there.
            assert!(" .:;=+*#%@".chars().all(|c| f.rasterize(c).is_some()));
            // Box and braille glyphs come out procedurally at the tiny size.
            let line = f.rasterize('─').unwrap();
            assert!((0..cell.1).any(|y| line.get(0, y) > 0 && line.get(cell.0 - 1, y) > 0), "edge to edge");
            assert!(!f.rasterize('⣿').unwrap().is_empty());
            // Letters it lacks come from the fallbacks (unless they're off).
            assert!(f.rasterize('é').is_some());
            assert!(spec.clone().fallback(false).load().unwrap().rasterize('é').is_none());
        }
        assert_eq!(FontSpec::parse("4x6").unwrap(), FontSpec::tiny_4x6());
        assert_eq!(FontSpec::parse("6x8").unwrap(), FontSpec::tiny_6x8());
    }

    #[test]
    fn forced_cell_centers_glyph() {
        let f = FontSpec::builtin_8x8().cell(12, 12).load().unwrap();
        assert_eq!(f.cell_size(), (12, 12));
        let m = f.rasterize('#').unwrap();
        assert_eq!((m.w, m.h), (12, 12));
        assert!((0..12).all(|y| m.get(0, y) == 0 && m.get(11, y) == 0));
    }

    #[test]
    fn parse_specs() {
        assert_eq!(FontSpec::parse("8x8").unwrap(), FontSpec::builtin_8x8());
        assert_eq!(FontSpec::parse("default:20").unwrap(), FontSpec::default_px(20.0));
        let s = FontSpec::parse("fonts/x.ttf:14@10x20").unwrap();
        assert_eq!(s.source, FontSource::Ttf { path: "fonts/x.ttf".into(), px: 14.0 });
        assert_eq!(s.cell, Some((10, 20)));
        assert!(matches!(FontSpec::parse("tiles.png").unwrap().source, FontSource::Sheet { .. }));
        assert!(FontSpec::parse("what").is_err());
    }

    #[test]
    fn bad_sizes_are_refused_with_a_reason() {
        for spec in ["default:0", "default:-5", "default:nan", "default:inf", "default:5000"] {
            let e = FontSpec::parse(spec).unwrap().load().err().unwrap_or_else(|| panic!("{spec} loaded"));
            assert!(e.to_string().contains("font size"), "{spec}: {e}");
        }
        let e = FontSpec::builtin_8x8().cell(4000, 8).load().err().expect("too big a cell");
        assert!(e.to_string().contains("atlas"), "{e}");
        assert!(FontSpec::parse("default:20").unwrap().load().is_ok());
    }

    /// A 16×16 CP437 sheet: magenta-keyed (no alpha), or with alpha.
    fn sheet(dir: &Path, name: &str, alpha: bool) -> PathBuf {
        let (cw, ch) = (6u32, 8u32);
        let mut img = image::RgbaImage::new(16 * cw, 16 * ch);
        for p in img.pixels_mut() {
            *p = if alpha { image::Rgba([0, 0, 0, 0]) } else { image::Rgba([255, 0, 255, 255]) };
        }
        // 'A' (65): a white bar on its third row. '█' (219): all white.
        let fill = |img: &mut image::RgbaImage, code: u32, rows: std::ops::Range<u32>| {
            let (gx, gy) = ((code % 16) * cw, (code / 16) * ch);
            for y in rows {
                for x in 0..cw {
                    img.put_pixel(gx + x, gy + y, image::Rgba([255, 255, 255, 255]));
                }
            }
        };
        fill(&mut img, 65, 2..3);
        fill(&mut img, 219, 0..ch);
        let path = dir.join(name);
        img.save(&path).unwrap();
        path
    }

    #[test]
    fn cp437_sheets_load_keyed_or_with_alpha() {
        let dir = std::env::temp_dir().join(format!("ae_font_sheet_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for alpha in [false, true] {
            let path = sheet(&dir, &format!("s{alpha}.png"), alpha);
            let f = FontSpec::sheet(&path).procedural(false).fallback(false).load().unwrap();
            assert_eq!(f.cell_size(), (6, 8));
            let a = f.rasterize('A').unwrap();
            assert!((0..6).all(|x| a.get(x, 2) == 255), "alpha {alpha}: the bar");
            assert!((0..6).all(|x| a.get(x, 0) == 0 && a.get(x, 5) == 0), "alpha {alpha}: the key is empty");
            assert!(f.rasterize('█').unwrap().data.iter().all(|&v| v == 255));
            assert!(f.rasterize('\u{4e00}').is_none(), "not in CP437");
        }
        // Not a 16×16 grid of cells: refused, saying why.
        let odd = dir.join("odd.png");
        image::RgbaImage::new(100, 100).save(&odd).unwrap();
        let e = FontSpec::sheet(&odd).load().err().unwrap();
        assert!(e.to_string().contains("16×16"), "{e}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
