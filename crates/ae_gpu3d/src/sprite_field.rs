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
    /// Sprites in the field.
    pub fn len(&self) -> usize {
        self.len
    }

    /// No sprites.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Chunks the field is split into (for culling).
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
        let _s = ae_profile::span("sprite field");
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

/// A fixed number of sprites a frame, shared between fields (grass,
/// moss, flowers) by how much of the screen they cover, how near they
/// are and how much they matter. Each field keeps its own [`SpriteLod`]
/// shape (the share kept falls with the square of the distance, so the
/// sprites per screen pixel stay even); the budget scales every field's
/// share by one factor, found each frame so the total sent meets
/// [`SpriteBudget::total`]. A field's `weight` multiplies its share
/// (2 = twice the density of a weight-1 field at the same distance).
///
/// Which sprites stay is the field's stable rank, so a changing share
/// only adds or drops sprites at the edge of the kept set, and the kept
/// ones widen to cover; the factor eases toward its target over
/// [`SpriteBudget::settle`] seconds and holds still for small changes,
/// so density doesn't shimmer as the camera moves. While easing (down
/// four times faster than up), a frame may run a little over the total.
#[derive(Clone, Debug)]
pub struct SpriteBudget {
    /// Sprites to send a frame, all fields together.
    pub total: u32,
    /// Seconds for the share to settle after the view changes.
    pub settle: f32,
    /// Smallest and largest factor on the fields' own share (a floor
    /// keeps near grass from going bald in a heavy view).
    pub range: (f32, f32),
    /// log2 of the current factor (None before the first plan).
    log_scale: Option<f32>,
    planned: u32,
}

impl SpriteBudget {
    /// A budget of `total` sprites a frame.
    pub fn new(total: u32) -> Self {
        Self { total, settle: 0.3, range: (1.0 / 64.0, 64.0), log_scale: None, planned: 0 }
    }

    /// The current factor on every field's share.
    pub fn scale(&self) -> f32 {
        self.log_scale.map_or(1.0, f32::exp2)
    }

    /// Sprites the last plan sends (the draws that follow it).
    pub fn planned(&self) -> u32 {
        self.planned
    }
}

/// `lod` with its share scaled by `s` (keep ∝ full²).
fn scaled(lod: SpriteLod, s: f32) -> SpriteLod {
    SpriteLod { full: lod.full * s.max(0.0).sqrt(), ..lod }
}

impl Gpu3D {
    /// Plan this frame's share of `budget` between `fields` (field, its
    /// own level of detail, weight): returns the level of detail to draw
    /// each with (in [`SpriteStyle::lod`]). Uses the current camera: set
    /// it (and [`Gpu3D::fit_pixels`] or `fit_hybrid`) first. `dt` is the
    /// frame's seconds, for easing.
    pub fn plan_sprite_budget(
        &self,
        budget: &mut SpriteBudget,
        fields: &[(&SpriteField, SpriteLod, f32)],
        dt: f32,
    ) -> Vec<SpriteLod> {
        let _s = ae_profile::span("sprite budget");
        let view_proj = self.camera.view_proj(self.aspect());
        let eye = self.camera.position;
        // The chunks in view and their nearest distances, once.
        let seen: Vec<Vec<(Chunk, f32)>> = fields
            .iter()
            .map(|(f, _, _)| {
                f.chunks
                    .iter()
                    .filter(|c| in_view(&view_proj, c.lo, c.hi))
                    .map(|c| (*c, eye.clamp(c.lo, c.hi).distance(eye)))
                    .collect()
            })
            .collect();
        let count = |log_s: f32| -> u64 {
            let s = log_s.exp2();
            fields
                .iter()
                .zip(&seen)
                .map(|((f, lod, w), cs)| {
                    let lod = scaled(*lod, s * w.max(0.0));
                    cs.iter().map(|(c, d)| f.sent(c, Some(&lod), *d) as u64).sum::<u64>()
                })
                .sum()
        };
        // The largest factor whose total fits (the count grows with it).
        let (lo, hi) = (budget.range.0.max(1e-6).log2(), budget.range.1.max(budget.range.0).log2());
        let target = if count(hi) <= budget.total as u64 {
            hi
        } else if count(lo) > budget.total as u64 {
            lo
        } else {
            let (mut a, mut b) = (lo, hi);
            for _ in 0..18 {
                let m = 0.5 * (a + b);
                if count(m) <= budget.total as u64 { a = m } else { b = m }
            }
            a
        };
        let now = match budget.log_scale {
            None => target,
            // Hold still for small changes (a few percent of density).
            Some(cur) if (target - cur).abs() < 0.04 => cur,
            Some(cur) => {
                // Down four times faster than up: over budget is the
                // thing to avoid, and the first sprites dropped are the
                // farthest (least seen).
                let settle = if target < cur { budget.settle * 0.25 } else { budget.settle };
                let k = 1.0 - (-dt.max(0.0) / settle.max(1e-3)).exp();
                cur + (target - cur) * k
            }
        };
        budget.log_scale = Some(now);
        budget.planned = count(now).min(u32::MAX as u64) as u32;
        let s = now.exp2();
        fields.iter().map(|(_, lod, w)| scaled(*lod, s * w.max(0.0))).collect()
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

    /// A headless GPU, or None (skips) without one.
    fn gpu() -> Option<Gpu3D> {
        let ctx = ae_render::gpu::headless_context().ok()?;
        Gpu3D::with_context(&ctx).ok()
    }

    fn meadow(r: &mut Gpu3D, n: usize, seed: u32) -> SpriteField {
        let mut rng = seed.wrapping_mul(2654435761).max(1);
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng as f32 / u32::MAX as f32
        };
        let blades: Vec<GlyphSprite> = (0..n)
            .map(|_| GlyphSprite::new(Vec3::new(next() * 60.0 - 30.0, 0.0, next() * 60.0 - 30.0), 0.2, Vec3::ONE))
            .collect();
        r.upload_sprite_field(&blades, 3.0)
    }

    #[test]
    fn the_budget_holds_the_total_from_any_view() {
        let Some(mut r) = gpu() else { return };
        r.fit_pixels(ae_core::Rect::new(0, 0, 160, 50), (1280, 800));
        let field = meadow(&mut r, 200_000, 1);
        let set = r.add_glyph_set_ordered("\\|/", 0.0).unwrap();
        let lod = SpriteLod { full: 6.0, far: 40.0, widen: 2.0 };
        for (eye, look) in [
            (Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.0, 0.0, -10.0)),
            (Vec3::new(0.0, 25.0, 30.0), Vec3::ZERO),
            (Vec3::new(-28.0, 0.6, -28.0), Vec3::new(0.0, 0.0, 0.0)),
        ] {
            r.camera = ae_raster::Camera3D::looking_at(eye, look, 60.0);
            let mut budget = SpriteBudget::new(30_000);
            let lods = r.plan_sprite_budget(&mut budget, &[(&field, lod, 1.0)], 1.0 / 60.0);
            let p = budget.planned();
            assert!(p <= 30_000 && p > 29_000, "{p} sprites from {eye}");
            // What the draw sends is what was planned.
            r.stats.sprites = 0;
            r.draw_sprite_field(&field, &SpriteStyle { lod: Some(lods[0]), ..SpriteStyle::new(set) });
            assert_eq!(r.stats.sprites, p as usize);
        }
    }

    #[test]
    fn weight_shares_the_budget_and_the_share_eases_in() {
        let Some(mut r) = gpu() else { return };
        r.fit_pixels(ae_core::Rect::new(0, 0, 160, 50), (1280, 800));
        r.camera = ae_raster::Camera3D::looking_at(Vec3::new(0.0, 8.0, 20.0), Vec3::ZERO, 60.0);
        let (a, b) = (meadow(&mut r, 100_000, 2), meadow(&mut r, 100_000, 3));
        let lod = SpriteLod { full: 6.0, far: 40.0, widen: 2.0 };
        let mut budget = SpriteBudget::new(20_000);
        let lods = r.plan_sprite_budget(&mut budget, &[(&a, lod, 1.0), (&b, lod, 2.0)], 1.0 / 60.0);
        assert!(lods[1].full > lods[0].full * 1.3, "the weightier field keeps more: {lods:?}");
        // The view gets heavier at once; the share eases down to it.
        let before = budget.scale();
        budget.total = 5_000;
        r.plan_sprite_budget(&mut budget, &[(&a, lod, 1.0), (&b, lod, 2.0)], 1.0 / 60.0);
        let eased = budget.scale();
        assert!(eased < before && budget.planned() > 5_000, "eases, not jumps");
        for _ in 0..120 {
            r.plan_sprite_budget(&mut budget, &[(&a, lod, 1.0), (&b, lod, 2.0)], 1.0 / 60.0);
        }
        assert!(budget.planned() <= 5_300, "settled near the total: {}", budget.planned());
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
