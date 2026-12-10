//! Sprite fields: a million grass blades (or flowers, pebbles) drawn with
//! a density level of detail. The field is cut into square chunks; each
//! chunk's sprites are sorted by their stable random rank, so the first N
//! of a chunk are an even random thinning of it. Per frame, chunks out of
//! view are skipped and each drawn chunk sends only the sprites its
//! nearest point keeps (see [`SpriteLod`]); the GPU thins the rest blade by
//! blade with the same rank, so the density falls smoothly with no seams
//! between chunks.

use ae_raster::glam::{Mat4, Vec2, Vec3, Vec4};

use crate::sprites::{SpriteSource, sprite_rank};
use crate::{GlyphSprite, Gpu3D, SpriteBatch, SpriteLod, SpriteStyle};

/// A sprite field living on the GPU (see [`Gpu3D::upload_sprite_field`]).
#[derive(Clone, Debug)]
pub struct SpriteField {
    batch: SpriteBatch,
    chunks: Vec<Chunk>,
    /// Every sprite's rank, chunk by chunk (sorted within each chunk).
    ranks: Vec<f32>,
    len: usize,
}

#[derive(Clone, Copy, Debug)]
struct Chunk {
    lo: Vec3,
    hi: Vec3,
    first: u32,
    count: u32,
}

impl SpriteField {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// How many sprites of chunk `c` are sent at `lod` with its nearest
    /// point `d` away (all whose rank is below the share kept there).
    fn sent(&self, c: &Chunk, lod: Option<&SpriteLod>, d: f32) -> u32 {
        let Some(lod) = lod else { return c.count };
        let keep = lod.keep(d);
        if keep <= 0.0 {
            return 0;
        }
        let ranks = &self.ranks[c.first as usize..(c.first + c.count) as usize];
        // A hair over: float differences with the GPU must not drop a blade
        // the GPU would keep.
        ranks.partition_point(|&r| r < keep + 1e-4) as u32
    }
}

impl Gpu3D {
    /// Free a sprite field's GPU memory.
    pub fn free_sprite_field(&mut self, field: SpriteField) {
        self.free_sprites(field.batch);
    }

    /// Upload a field of sprites cut into `chunk`-sized squares (a few
    /// metres: a few hundred chunks in view is fine).
    pub fn upload_sprite_field(&mut self, sprites: &[GlyphSprite], chunk: f32) -> SpriteField {
        let chunk = chunk.max(1e-3);
        let key = |s: &GlyphSprite| {
            let c = (Vec2::new(s.pos.x, s.pos.z) / chunk).floor();
            (c.x as i64, c.y as i64)
        };
        let mut order: Vec<(i64, i64, f32, usize)> = sprites
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let (x, z) = key(s);
                (x, z, sprite_rank(s.pos), i)
            })
            .collect();
        order.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2)));
        let mut sorted = Vec::with_capacity(sprites.len());
        let mut ranks = Vec::with_capacity(sprites.len());
        let mut chunks: Vec<Chunk> = Vec::new();
        for (k, &(x, z, rank, i)) in order.iter().enumerate() {
            let s = &sprites[i];
            let new = k == 0 || (order[k - 1].0, order[k - 1].1) != (x, z);
            if new {
                chunks.push(Chunk { lo: Vec3::splat(f32::MAX), hi: Vec3::splat(f32::MIN), first: k as u32, count: 0 });
            }
            let c = chunks.last_mut().unwrap();
            // Room for the glyph's height and for the wind's bend.
            c.lo = c.lo.min(s.pos - Vec3::new(s.size, 0.0, s.size));
            c.hi = c.hi.max(s.pos + Vec3::splat(s.size * 1.2));
            c.count += 1;
            sorted.push(*s);
            ranks.push(rank);
        }
        SpriteField { batch: self.upload_sprites(&sorted), chunks, ranks, len: sprites.len() }
    }

    /// Draw a field in `style`, with its [`SpriteStyle::lod`] (or every
    /// sprite in view without one). Culls with the current camera: set it
    /// (and [`Gpu3D::fit_pixels`]) before drawing.
    pub fn draw_sprite_field(&mut self, field: &SpriteField, style: &SpriteStyle) {
        let view_proj = self.camera.view_proj(self.aspect());
        let eye = self.camera.position;
        let lod = style.lod.as_ref();
        for c in &field.chunks {
            if !in_view(&view_proj, c.lo, c.hi) {
                continue;
            }
            let d = eye.clamp(c.lo, c.hi).distance(eye);
            let n = field.sent(c, lod, d);
            if n > 0 && self.push_sprite_style(style, c.first, n) {
                self.stats.sprites += n as usize;
                self.push_sprite_draw(SpriteSource::Batch { batch: field.batch, first: c.first }, n);
            }
        }
    }
}

/// Whether a box may be in view: not wholly outside one clip plane.
/// `view_proj` may include the box's model matrix (an oriented box).
pub(crate) fn in_view(view_proj: &Mat4, lo: Vec3, hi: Vec3) -> bool {
    let corners: [Vec4; 8] = std::array::from_fn(|i| {
        let p = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        *view_proj * p.extend(1.0)
    });
    let outside = |f: &dyn Fn(&Vec4) -> bool| corners.iter().all(f);
    !(outside(&|c| c.x < -c.w)
        || outside(&|c| c.x > c.w)
        || outside(&|c| c.y < -c.w)
        || outside(&|c| c.y > c.w)
        || outside(&|c| c.z < 0.0)
        || outside(&|c| c.z > c.w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_behind_the_camera_are_culled() {
        let cam = ae_raster::Camera3D::looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -10.0), 60.0);
        let vp = cam.view_proj(16.0 / 9.0);
        assert!(in_view(&vp, Vec3::new(-1.0, 0.0, -6.0), Vec3::new(1.0, 0.5, -4.0)));
        assert!(!in_view(&vp, Vec3::new(-1.0, 0.0, 4.0), Vec3::new(1.0, 0.5, 6.0)));
        assert!(!in_view(&vp, Vec3::new(40.0, 0.0, -6.0), Vec3::new(42.0, 0.5, -4.0)));
        // Straddling the camera: kept.
        assert!(in_view(&vp, Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.5, 1.0)));
    }

    #[test]
    fn lod_keeps_all_near_and_thins_with_the_square_of_distance() {
        let lod = SpriteLod { full: 10.0, far: 200.0, widen: 2.0 };
        assert_eq!(lod.keep(5.0), 1.0);
        assert!((lod.keep(20.0) - 0.25).abs() < 1e-6);
        assert!((lod.keep(40.0) - 0.0625).abs() < 1e-6);
        assert_eq!(lod.keep(200.0), 0.0);
    }
}
