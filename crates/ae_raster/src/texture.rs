//! Textures: RGBA8 images that materials sample through mesh UVs.
//!
//! A renderer keeps its textures in a registry and hands out [`TextureId`]s,
//! so [`crate::Material`] stays a small `Copy` value. Ids are per renderer:
//! add the same textures in the same order to the CPU and GPU renderers and
//! one `Material` works with both.

use std::fmt;

use glam::{Vec2, Vec4};

/// A texture in a renderer's registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureId(pub u32);

crate::named_id!(TextureId, "texture");

/// An RGBA8 image. UVs repeat outside 0..1; v = 0 is the top row.
#[derive(Clone, PartialEq)]
pub struct Texture {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
    /// Mips keep the strongest alpha (see [`Texture::cutout`]).
    cutout: bool,
}

impl fmt::Debug for Texture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Texture({}×{})", self.w, self.h)
    }
}

impl Texture {
    /// From raw RGBA8 pixels, row-major (`w * h * 4` bytes; missing ones are white).
    pub fn new(w: usize, h: usize, mut rgba: Vec<u8>) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        rgba.resize(w * h * 4, 255);
        Self { w, h, rgba, cutout: false }
    }

    /// One color per pixel from a function (0..1 per channel).
    pub fn from_fn(w: usize, h: usize, f: impl Fn(usize, usize) -> Vec4) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let c = f(x, y).clamp(Vec4::ZERO, Vec4::ONE) * 255.0;
                rgba.extend([c.x, c.y, c.z, c.w].map(|v| v.round() as u8));
            }
        }
        Self { w, h, rgba, cutout: false }
    }

    /// A single color.
    pub fn solid(c: Vec4) -> Self {
        Self::from_fn(1, 1, |_, _| c)
    }

    /// An `n`×`n` checkerboard of two colors, one texel per square.
    pub fn checker(n: usize, a: Vec4, b: Vec4) -> Self {
        Self::from_fn(n, n, |x, y| if (x + y) % 2 == 0 { a } else { b })
    }

    /// Load a PNG, JPEG, GIF or BMP.
    pub fn load(path: &str) -> Result<Self, String> {
        let bytes = ae_core::files::read(path).map_err(|e| format!("{path}: {e}"))?;
        let img = image::load_from_memory(&bytes).map_err(|e| format!("{path}: {e}"))?.to_rgba8();
        let (w, h) = img.dimensions();
        Ok(Self::new(w as usize, h as usize, img.into_raw()))
    }

    /// Width in texels.
    pub fn width(&self) -> usize {
        self.w
    }

    /// Height in texels.
    pub fn height(&self) -> usize {
        self.h
    }

    /// The raw RGBA8 bytes.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The texel at (x, y), wrapping around.
    pub fn texel(&self, x: i64, y: i64) -> Vec4 {
        let x = x.rem_euclid(self.w as i64) as usize;
        let y = y.rem_euclid(self.h as i64) as usize;
        let i = (y * self.w + x) * 4;
        let p = &self.rgba[i..i + 4];
        Vec4::new(p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32) / 255.0
    }

    /// Bilinear sample with repeat (texel centers at (i + 0.5) / size, like a GPU).
    pub fn sample(&self, uv: Vec2) -> Vec4 {
        let x = uv.x * self.w as f32 - 0.5;
        let y = uv.y * self.h as f32 - 0.5;
        if !x.is_finite() || !y.is_finite() {
            return self.texel(0, 0);
        }
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let top = self.texel(x0, y0).lerp(self.texel(x0 + 1, y0), fx);
        let bottom = self.texel(x0, y0 + 1).lerp(self.texel(x0 + 1, y0 + 1), fx);
        top.lerp(bottom, fy)
    }

    /// The image halved (2×2 box filter), for mipmaps. `None` at 1×1.
    pub fn half(&self) -> Option<Texture> {
        if self.w == 1 && self.h == 1 {
            return None;
        }
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = ((x * 2).min(self.w - 1), (y * 2).min(self.h - 1));
                let (sx1, sy1) = ((sx + 1).min(self.w - 1), (sy + 1).min(self.h - 1));
                let at = |px: usize, py: usize, c: usize| self.rgba[(py * self.w + px) * 4 + c] as u32;
                let four = [(sx, sy), (sx1, sy), (sx, sy1), (sx1, sy1)];
                if self.cutout {
                    // The strongest alpha, colors weighted by alpha (clear
                    // texels don't tint the strokes).
                    let alpha: u32 = four.iter().map(|&(x, y)| at(x, y, 3)).sum();
                    for c in 0..3 {
                        let weighted = four.iter().map(|&(x, y)| at(x, y, c) * at(x, y, 3)).sum::<u32>() + alpha / 2;
                        let v = weighted
                            .checked_div(alpha)
                            .unwrap_or_else(|| (four.iter().map(|&(x, y)| at(x, y, c)).sum::<u32>() + 2) / 4);
                        rgba.push(v as u8);
                    }
                    rgba.push(four.iter().map(|&(x, y)| at(x, y, 3)).max().unwrap_or(0) as u8);
                } else {
                    for c in 0..4 {
                        rgba.push(((four.iter().map(|&(x, y)| at(x, y, c)).sum::<u32>() + 2) / 4) as u8);
                    }
                }
            }
        }
        Some(Texture { w, h, rgba, cutout: self.cutout })
    }

    /// For alpha-cutout art (glyphs, leaves, fences): smaller mips keep the
    /// strongest alpha of the texels they cover instead of the average, so
    /// thin strokes stay (bolder) with distance instead of fading under
    /// the cutoff and vanishing.
    pub fn cutout(mut self) -> Self {
        self.cutout = true;
        self
    }

    /// Full mip chain: this image, then halves down to 1×1.
    pub fn mips(&self) -> Vec<Texture> {
        let mut out = vec![self.clone()];
        while let Some(next) = out.last().unwrap().half() {
            out.push(next);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutout_mips_keep_thin_strokes() {
        // A one-texel line on clear: averaged away, kept by cutout mips.
        let line = |cutout: bool| {
            let t = Texture::from_fn(8, 8, |x, _| if x == 3 { Vec4::new(1.0, 0.0, 0.0, 1.0) } else { Vec4::ZERO });
            let t = if cutout { t.cutout() } else { t };
            t.mips()[2].clone()
        };
        let max_alpha = |t: &Texture| t.rgba().chunks(4).map(|p| p[3]).max().unwrap();
        assert!(max_alpha(&line(false)) < 128, "averaged: under a 0.5 cutoff");
        let kept = line(true);
        assert_eq!(max_alpha(&kept), 255);
        // Clear texels don't darken the stroke's color.
        assert!(kept.rgba().chunks(4).filter(|p| p[3] > 0).all(|p| p[0] == 255));
    }

    #[test]
    fn sampling_repeats_and_filters() {
        let t = Texture::checker(2, Vec4::ONE, Vec4::new(0.0, 0.0, 0.0, 1.0));
        // Texel centers give exact texels.
        assert_eq!(t.sample(Vec2::new(0.25, 0.25)), Vec4::ONE);
        assert_eq!(t.sample(Vec2::new(0.75, 0.25)).x, 0.0);
        // Repeats.
        assert_eq!(t.sample(Vec2::new(1.25, -0.75)), Vec4::ONE);
        // Halfway between texels blends.
        assert!((t.sample(Vec2::new(0.5, 0.25)).x - 0.5).abs() < 1e-6);
    }

    #[test]
    fn mip_chain_goes_to_one_pixel() {
        let t = Texture::checker(8, Vec4::ONE, Vec4::new(0.0, 0.0, 0.0, 1.0));
        let m = t.mips();
        assert_eq!(m.len(), 4);
        assert_eq!((m[3].width(), m[3].height()), (1, 1));
        assert!((m[1].texel(0, 0).x - 0.5).abs() < 0.01, "averages to gray");
        let odd = Texture::from_fn(5, 3, |_, _| Vec4::ONE).mips();
        assert_eq!(odd.iter().map(|t| (t.width(), t.height())).collect::<Vec<_>>(), [(5, 3), (2, 1), (1, 1)]);
    }
}
