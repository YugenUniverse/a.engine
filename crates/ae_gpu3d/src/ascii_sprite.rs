//! ASCII art in the world: [`Grid`]s (glyphs with foreground and
//! background colors, the same as 2D art and the editor's frames) drawn
//! with a font into textures and stood in the scene on a quad: a sign on a
//! post, a creature that always turns to the camera, an animated banner.
//! Cells with a transparent background are cut out around their glyphs,
//! so art stands free of its rectangle. (A new `Grid` is opaque black:
//! fill it with `Cell::TRANSPARENT` first for art that stands free.)
//!
//! ```ignore
//! let font = FontSpec::default_px(24.0).load()?;
//! let cat = gpu.upload_ascii_weighted(&[sitting, flick], &font, 1.5);
//! // each frame:
//! let at = cat.billboard(&gpu.camera, pos, 0.4, Facing::Upright);
//! gpu.draw_ascii(&cat, cat.frame_at(t, 4.0), at, &Material::default());
//! ```

use std::collections::HashMap;

use ae_core::{CellFlags, Grid, Point};
use ae_font::{Font, Mask};
use ae_raster::glam::{Mat4, Vec2, Vec3};
use ae_raster::{Camera3D, Material, Mesh, Texture, TextureId, Vertex};

use crate::{Facing, Gpu3D, MeshId};

/// ASCII art on the GPU (see [`Gpu3D::upload_ascii`]): one texture per
/// frame.
#[derive(Clone, Debug, PartialEq)]
pub struct AsciiSprite {
    /// One texture per frame of the art.
    pub frames: Vec<TextureId>,
    /// Grid size in cells.
    pub cols: u32,
    /// See `cols`.
    pub rows: u32,
    /// Width / height of the art (cells times the font's cell shape).
    pub aspect: f32,
    quad: MeshId,
}

impl AsciiSprite {
    /// The frame to show at time `t` (seconds), playing at `fps` and looping.
    pub fn frame_at(&self, t: f32, fps: f32) -> usize {
        let n = self.frames.len().max(1);
        ((t * fps).max(0.0) as usize) % n
    }

    /// Its size in the world when `height` tall.
    pub fn size(&self, height: f32) -> Vec2 {
        Vec2::new(height * self.aspect, height)
    }

    /// A transform standing the art at `at` (its bottom center), `height`
    /// tall, turned to the camera: `Upright` stays vertical (signs, figures),
    /// `Camera` faces it fully (floating marks). The art faces the camera's
    /// screen, not its position, so a row of them lines up.
    pub fn billboard(&self, camera: &Camera3D, at: Vec3, height: f32, facing: Facing) -> Mat4 {
        let f = camera.forward();
        let (right, up, normal) = match facing {
            Facing::Upright => {
                let n = Vec3::new(-f.x, 0.0, -f.z).try_normalize().unwrap_or(Vec3::Z);
                (Vec3::Y.cross(n), Vec3::Y, n)
            }
            Facing::Camera => (camera.right(), camera.up(), -f),
        };
        let s = self.size(height);
        Mat4::from_cols((right * s.x).extend(0.0), (up * s.y).extend(0.0), normal.extend(0.0), at.extend(1.0))
    }

    /// A transform placing the art flat on a surface: `at` its bottom
    /// center, facing `normal`, `height` tall, its rows along `right`
    /// (made level if it isn't).
    pub fn placed(&self, at: Vec3, normal: Vec3, right: Vec3, height: f32) -> Mat4 {
        let n = normal.normalize();
        let up = n.cross(right).normalize();
        let right = up.cross(n);
        let s = self.size(height);
        Mat4::from_cols((right * s.x).extend(0.0), (up * s.y).extend(0.0), n.extend(0.0), at.extend(1.0))
    }
}

/// Draw `grid` with `font` into a texture (straight alpha). Cell
/// backgrounds fill their cells; glyphs blend their foreground over by
/// coverage; transparent pixels take the ink's color so edges don't
/// darken when the texture is filtered. `REVERSE` swaps the colors.
/// `weight` thickens every stroke by that many font pixels on each side
/// (0 = the font as is; fractions blend in), for bolder art.
pub fn bake_ascii(grid: &Grid, font: &Font, weight: f32) -> Texture {
    let (cw, ch) = font.cell_size();
    let (cols, rows) = (grid.width().max(0) as u32, grid.height().max(0) as u32);
    let (w, h) = ((cols * cw).max(1), (rows * ch).max(1));
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let mut glyphs: HashMap<char, Option<Mask>> = HashMap::new();
    for row in 0..rows {
        for col in 0..cols {
            let Some(cell) = grid.get(Point::new(col as i32, row as i32)) else { continue };
            let (mut fg, mut bg) = (cell.fg, cell.bg);
            if cell.flags.contains(CellFlags::REVERSE) {
                (fg, bg) = (bg, fg);
            }
            let mask =
                glyphs.entry(cell.glyph).or_insert_with(|| font.rasterize(cell.glyph).map(|m| thicken(&m, weight)));
            for y in 0..ch {
                for x in 0..cw {
                    let ink = mask.as_ref().map_or(0, |m| m.get(x, y)) as f32 / 255.0 * fg.a as f32 / 255.0;
                    let ba = bg.a as f32 / 255.0;
                    let a = ink + ba * (1.0 - ink);
                    let mix = |f: u8, b: u8| {
                        if a <= 0.0 { f as f32 } else { (f as f32 * ink + b as f32 * ba * (1.0 - ink)) / a }
                    };
                    let i = (((row * ch + y) * w + col * cw + x) * 4) as usize;
                    rgba[i] = mix(fg.r, bg.r).round() as u8;
                    rgba[i + 1] = mix(fg.g, bg.g).round() as u8;
                    rgba[i + 2] = mix(fg.b, bg.b).round() as u8;
                    rgba[i + 3] = (a * 255.0).round() as u8;
                }
            }
        }
    }
    // Strokes stay with distance (mips keep the strongest alpha).
    Texture::new(w as usize, h as usize, rgba).cutout()
}

/// `mask` with its strokes grown by `weight` pixels: each pixel takes the
/// strongest coverage within that distance (the next pixel out takes the
/// fraction: 0.5 half covers it).
fn thicken(mask: &Mask, weight: f32) -> Mask {
    if weight <= 0.0 {
        return mask.clone();
    }
    let reach = weight.ceil() as i32 + 1;
    let mut out = Mask::new(mask.w, mask.h);
    for y in 0..mask.h as i32 {
        for x in 0..mask.w as i32 {
            let mut best = 0.0f32;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (sx, sy) = (x + dx, y + dy);
                    if sx < 0 || sy < 0 {
                        continue;
                    }
                    let v = mask.get(sx as u32, sy as u32) as f32;
                    if v <= best {
                        continue;
                    }
                    let d = ((dx * dx + dy * dy) as f32).sqrt();
                    best = best.max(v * (weight + 1.0 - d).clamp(0.0, 1.0));
                }
            }
            out.data[(y as u32 * mask.w + x as u32) as usize] = best.round() as u8;
        }
    }
    out
}

/// A unit quad standing on its bottom edge: x −0.5..0.5, y 0..1, facing +z.
fn quad() -> Mesh {
    let v = |x: f32, y: f32| Vertex::new(Vec3::new(x, y, 0.0), Vec3::Z).with_uv(Vec2::new(x + 0.5, 1.0 - y));
    Mesh { vertices: vec![v(-0.5, 0.0), v(0.5, 0.0), v(0.5, 1.0), v(-0.5, 1.0)], indices: vec![0, 1, 2, 0, 2, 3] }
}

impl Gpu3D {
    /// Put ASCII art on the GPU: each grid (all the same size) a frame,
    /// drawn with `font`. Bigger font pixels stay sharper up close.
    pub fn upload_ascii(&mut self, frames: &[Grid], font: &Font) -> AsciiSprite {
        self.upload_ascii_weighted(frames, font, 0.0)
    }

    /// [`Gpu3D::upload_ascii`] with a stroke weight: font pixels added on
    /// each side of every stroke (0 = the font as is; about 1–2 at 32 px
    /// for bold art that reads from afar).
    pub fn upload_ascii_weighted(&mut self, frames: &[Grid], font: &Font, weight: f32) -> AsciiSprite {
        let (cw, ch) = font.cell_size();
        let (cols, rows) = frames.first().map_or((1, 1), |g| (g.width().max(1) as u32, g.height().max(1) as u32));
        let frames = frames.iter().map(|g| self.add_texture(&bake_ascii(g, font, weight))).collect();
        let quad = self.upload(&quad());
        AsciiSprite { frames, cols, rows, aspect: (cols * cw) as f32 / (rows * ch) as f32, quad }
    }

    /// Free the art's GPU memory (its frames and quad).
    pub fn free_ascii(&mut self, art: AsciiSprite) {
        for t in art.frames {
            self.free_texture(t);
        }
        self.free_mesh(art.quad);
    }

    /// Draw frame `frame` of the art with this transform (from
    /// [`AsciiSprite::billboard`], [`AsciiSprite::placed`], or your own
    /// mapping the unit quad x −0.5..0.5, y 0..1). `material` lights it
    /// (its texture is the frame; `unlit` for glowing art); it's two-sided
    /// and cut out where the art is transparent. In a letters frame
    /// (`render_hybrid`) it is painted, never converted: its own glyphs
    /// show at any distance.
    pub fn draw_ascii(&mut self, art: &AsciiSprite, frame: usize, transform: Mat4, material: &Material) {
        let Some(&tex) = art.frames.get(frame % art.frames.len().max(1)) else { return };
        let m = Material {
            texture: Some(tex),
            double_sided: true,
            // It is letters already: in a letters frame it is drawn as it
            // is (behind the converted solids, hiding what is behind it),
            // not turned into letters again (close up a cat became rows
            // of `RRRR` and `@@@`), at its own light (not dimmed like
            // ground under grass).
            painted: true,
            painted_full: true,
            alpha_cutoff: if material.alpha_cutoff > 0.0 { material.alpha_cutoff } else { 0.5 },
            ..*material
        };
        self.draw(art.quad, transform, &m);
    }
}
