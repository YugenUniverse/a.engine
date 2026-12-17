//! CPU renderer: grid → RGBA image. Used for snapshots and PNG export, and as
//! the reference the GPU renderer must match.

use std::path::Path;

use ae_core::{CellFlags, Grid, Rgba};

use crate::atlas::Atlas;

/// An RGBA8 image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub w: u32,
    /// Height in pixels.
    pub h: u32,
    /// RGBA bytes, row-major.
    pub rgba: Vec<u8>,
}

impl Image {
    /// The pixel at (x, y).
    pub fn pixel(&self, x: u32, y: u32) -> Rgba {
        let i = ((y * self.w + x) * 4) as usize;
        Rgba::new(self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3])
    }

    /// Scale up by an integer factor (nearest neighbour).
    pub fn upscale(&self, k: u32) -> Image {
        let k = k.max(1);
        let (w, h) = (self.w * k, self.h * k);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let i = (((y / k) * self.w + x / k) * 4) as usize;
                rgba.extend_from_slice(&self.rgba[i..i + 4]);
            }
        }
        Image { w, h, rgba }
    }

    /// Writes it as a PNG.
    pub fn save_png(&self, path: impl AsRef<Path>) -> Result<(), String> {
        image::save_buffer(path.as_ref(), &self.rgba, self.w, self.h, image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())
    }
}

/// Rows of underline at the bottom of a cell.
pub fn underline_rows(cell_h: u32) -> u32 {
    (cell_h / 12).max(1)
}

/// Blend fg over bg by coverage `a` (0..=255).
pub fn mix(bg: Rgba, fg: Rgba, a: u8) -> Rgba {
    let f = |b: u8, f: u8| ((b as u32 * (255 - a as u32) + f as u32 * a as u32 + 127) / 255) as u8;
    Rgba::rgb(f(bg.r, fg.r), f(bg.g, fg.g), f(bg.b, fg.b))
}

/// Render `grid` at one pixel per font pixel.
pub fn render(grid: &Grid, atlas: &mut Atlas) -> Image {
    let (cw, ch) = atlas.cell_size();
    let (w, h) = (grid.width() as u32 * cw, grid.height() as u32 * ch);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let ul = underline_rows(ch);
    for gy in 0..grid.height() {
        for (gx, cell) in grid.row(gy).iter().enumerate() {
            let slot = atlas.slot(cell.glyph);
            let (fg, bg) = cell.display_colors();
            let bold = cell.flags.contains(CellFlags::BOLD);
            let underline = cell.flags.contains(CellFlags::UNDERLINE);
            for y in 0..ch {
                for x in 0..cw {
                    let mut a = atlas.coverage(slot, x, y);
                    if bold && x > 0 {
                        a = a.max(atlas.coverage(slot, x - 1, y));
                    }
                    if underline && y >= ch - ul {
                        a = 255;
                    }
                    let c = mix(bg, fg, a);
                    let (px, py) = (gx as u32 * cw + x, gy as u32 * ch + y);
                    let i = ((py * w + px) * 4) as usize;
                    rgba[i..i + 4].copy_from_slice(&[c.r, c.g, c.b, 255]);
                }
            }
        }
    }
    Image { w, h, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::FontSpec;
    use ae_core::pt;

    #[test]
    fn renders_colors_and_glyphs() {
        let mut atlas = Atlas::new(FontSpec::builtin_8x8().load().unwrap());
        let mut g = Grid::new(2, 1);
        g.put(pt(0, 0), '█', Rgba::RED, Rgba::BLUE);
        g.put(pt(1, 0), ' ', Rgba::RED, Rgba::BLUE);
        let img = render(&g, &mut atlas);
        assert_eq!((img.w, img.h), (16, 8));
        assert_eq!(img.pixel(3, 3), Rgba::RED);
        assert_eq!(img.pixel(11, 3), Rgba::BLUE);
        assert_eq!(img.upscale(2).pixel(6, 6), Rgba::RED);
    }

    #[test]
    fn bold_thickens_and_underline_fills_the_bottom() {
        let mut atlas = Atlas::new(FontSpec::builtin_8x8().load().unwrap());
        let mut g = Grid::new(3, 1);
        g.put(pt(0, 0), '|', Rgba::WHITE, Rgba::BLACK);
        g.set(pt(1, 0), g.get(pt(0, 0)).copied().unwrap().with_flags(CellFlags::BOLD));
        g.set(pt(2, 0), ae_core::Cell::new(' ', Rgba::WHITE, Rgba::BLACK).with_flags(CellFlags::UNDERLINE));
        let img = render(&g, &mut atlas);
        // (Row 1: the 8×8 font's bar has a gap on row 3.)
        let lit = |x0: u32| (0..8).filter(|x| img.pixel(x0 + x, 1) == Rgba::WHITE).count();
        assert!(lit(8) > lit(0), "bold is wider: {} vs {}", lit(8), lit(0));
        assert!((16..24).all(|x| img.pixel(x, 7) == Rgba::WHITE), "underline row");
        assert!((16..24).all(|x| img.pixel(x, 3) == Rgba::BLACK), "only the bottom");
    }
}
