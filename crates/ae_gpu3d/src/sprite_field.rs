//! Sprite fields: a million grass blades (or flowers, pebbles) drawn with
//! a density level of detail. The field is cut into square chunks; each
//! chunk's sprites are sorted by their stable random rank, so the first N
//! of a chunk are an even random thinning of it. Per frame, chunks out of
//! view are skipped and each drawn chunk sends only the sprites its
//! nearest point keeps (see [`SpriteLod`]); the GPU thins the rest blade by
//! blade with the same rank, so the density falls smoothly with no seams
//! between chunks.

use ae_raster::glam::{Mat4, Vec2, Vec3, Vec4};

use crate::particles::particles_kept;
use crate::sprites::{SpriteSource, sprite_rank};
use crate::{GlyphSprite, Gpu3D, Particles, SpriteBatch, SpriteLod, SpriteStyle};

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
        let mut sent = Vec::new();
        for c in &field.chunks {
            if !in_view(&view_proj, c.lo, c.hi) {
                continue;
            }
            let d = eye.clamp(c.lo, c.hi).distance(eye);
            let n = field.sent(c, lod, d);
            if n > 0 {
                sent.push((c.first, n));
            }
        }
        let (Some(&(from, _)), Some(&(last, n))) = (sent.first(), sent.last()) else { return };
        // One lighting dispatch for the span of chunks sent (a dispatch per
        // 2 m chunk cost 1.6 ms at 1080p, mostly in the dispatches): the
        // sprites between them not drawn are lit for nothing, the cheaper
        // part (the GPU drops the thinned ones before lighting).
        let span = last + n - from;
        if !self.push_sprite_style(style, from, span) {
            return;
        }
        let lit = self.push_sprite_light(SpriteSource::Batch { batch: field.batch, first: from }, span);
        for (first, n) in sent {
            self.stats.sprites += n as usize;
            self.push_sprite_draw_lit(SpriteSource::Batch { batch: field.batch, first }, n, lit + first - from);
        }
    }
}

/// A fixed number of sprites a frame, shared between fields (grass,
/// moss, flowers) and particle systems (see [`Budgeted`]) by how much of
/// the screen they cover, how near they are and how much they matter. Each field keeps its own [`SpriteLod`]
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

/// What a [`SpriteBudget`] shares out.
#[derive(Clone, Copy, Debug)]
pub enum Budgeted<'a> {
    /// A sprite field: each chunk in view keeps the sprites its distance
    /// keeps, by their stable rank.
    Field(&'a SpriteField),
    /// A particle system: the first of its particles, by the emitter's
    /// distance (see [`Gpu3D::draw_particles`]). Counted in view or not.
    Particles(Particles),
}

/// `lod` with its share scaled by `s` (keep ∝ full²). Cut below its own
/// share, the kept sprites may widen further (up to twice the field's own
/// cap), so a field the budget thins still covers its ground: fewer,
/// wider blades rather than gaps.
fn scaled(lod: SpriteLod, s: f32) -> SpriteLod {
    let k = s.max(0.0).sqrt();
    let more = (1.0 / k.max(1e-3)).clamp(1.0, 2.0);
    SpriteLod { full: lod.full * k, widen: lod.widen * more, ..lod }
}

impl Gpu3D {
    /// Plan this frame's share of `budget` between `parts` (a field or a
    /// particle system, its own level of detail, its weight): returns the
    /// level of detail to draw each with (in [`SpriteStyle::lod`]). Uses
    /// the current camera: set it (and [`Gpu3D::fit_pixels`] or
    /// `fit_hybrid`) first. `dt` is the frame's seconds, for easing.
    pub fn plan_sprite_budget(
        &self,
        budget: &mut SpriteBudget,
        parts: &[(Budgeted, SpriteLod, f32)],
        dt: f32,
    ) -> Vec<SpriteLod> {
        let _s = ae_profile::span("sprite budget");
        let view_proj = self.camera.view_proj(self.aspect());
        let eye = self.camera.position;
        // A field's chunks in view and their nearest distances, once; a
        // particle system's emitter distance and count.
        enum Seen<'a> {
            Field(&'a SpriteField, Vec<(Chunk, f32)>),
            Particles(f32, u32),
        }
        let seen: Vec<Seen> = parts
            .iter()
            .map(|(p, _, _)| match p {
                Budgeted::Field(f) => Seen::Field(
                    f,
                    f.chunks
                        .iter()
                        .filter(|c| in_view(&view_proj, c.lo, c.hi))
                        .map(|c| (*c, eye.clamp(c.lo, c.hi).distance(eye)))
                        .collect(),
                ),
                Budgeted::Particles(id) => match self.particle_source(*id) {
                    Some((at, n)) => Seen::Particles(at.distance(eye), n),
                    None => Seen::Particles(0.0, 0),
                },
            })
            .collect();
        let count = |log_s: f32| -> u64 {
            let s = log_s.exp2();
            parts
                .iter()
                .zip(&seen)
                .map(|((_, lod, w), seen)| {
                    let lod = scaled(*lod, s * w.max(0.0));
                    match seen {
                        Seen::Field(f, cs) => cs.iter().map(|(c, d)| f.sent(c, Some(&lod), *d) as u64).sum::<u64>(),
                        Seen::Particles(d, n) => particles_kept(*n, &lod, *d) as u64,
                    }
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
        parts.iter().map(|(_, lod, w)| scaled(*lod, s * w.max(0.0))).collect()
    }
}

/// The ground under a field, seen from above: each texel is `base` mixed
/// toward the average color of the sprites over it, by how dense they
/// are there (all the way at `full` sprites a square metre or more), then
/// softened over its neighbours. Covers `lo..hi` in world x and z the way
/// a plane's UVs do (u along x, v along z).
///
/// Put it on the ground as its material's texture (with the color white,
/// or a tint): near the camera it's the ground between the blades, and
/// far off, where a [`SpriteLod`] has thinned them out, the ground keeps
/// the field's color and its surface glyphs draw it, so the field doesn't
/// end where its sprites do. Bare patches (paths, clearings) stay `base`.
pub fn cover_texture(
    sprites: &[GlyphSprite],
    lo: Vec2,
    hi: Vec2,
    size: (usize, usize),
    base: Vec3,
    full: f32,
) -> ae_raster::Texture {
    let (w, h) = (size.0.max(1), size.1.max(1));
    let span = (hi - lo).max(Vec2::splat(1e-6));
    // Per texel: summed color, count.
    let mut sum = vec![(Vec3::ZERO, 0.0f32); w * h];
    for s in sprites {
        let uv = (Vec2::new(s.pos.x, s.pos.z) - lo) / span;
        if !(0.0..1.0).contains(&uv.x) || !(0.0..1.0).contains(&uv.y) {
            continue;
        }
        let (x, y) = ((uv.x * w as f32) as usize, (uv.y * h as f32) as usize);
        let t = &mut sum[y.min(h - 1) * w + x.min(w - 1)];
        t.0 += s.color;
        t.1 += 1.0;
    }
    // Softened over 3×3 texels: single blades don't speckle it.
    let at = |x: i64, y: i64| sum[(y.clamp(0, h as i64 - 1) as usize) * w + x.clamp(0, w as i64 - 1) as usize];
    let texel_area = (span.x / w as f32) * (span.y / h as f32);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let (mut c, mut n) = (Vec3::ZERO, 0.0);
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let t = at(x + dx, y + dy);
                c += t.0;
                n += t.1;
            }
            let avg = if n > 0.0 { c / n } else { base };
            let density = (n / 9.0 / (texel_area * full.max(1e-6))).min(1.0);
            let color = base.lerp(avg, density).clamp(Vec3::ZERO, Vec3::ONE) * 255.0;
            rgba.extend([color.x, color.y, color.z].map(|v| v.round() as u8));
            rgba.push(255);
        }
    }
    ae_raster::Texture::new(w, h, rgba)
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
            let lods = r.plan_sprite_budget(&mut budget, &[(Budgeted::Field(&field), lod, 1.0)], 1.0 / 60.0);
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
        let lods = r.plan_sprite_budget(
            &mut budget,
            &[(Budgeted::Field(&a), lod, 1.0), (Budgeted::Field(&b), lod, 2.0)],
            1.0 / 60.0,
        );
        assert!(lods[1].full > lods[0].full * 1.3, "the weightier field keeps more: {lods:?}");
        // The view gets heavier at once; the share eases down to it.
        let before = budget.scale();
        budget.total = 5_000;
        r.plan_sprite_budget(
            &mut budget,
            &[(Budgeted::Field(&a), lod, 1.0), (Budgeted::Field(&b), lod, 2.0)],
            1.0 / 60.0,
        );
        let eased = budget.scale();
        assert!(eased < before && budget.planned() > 5_000, "eases, not jumps");
        for _ in 0..120 {
            r.plan_sprite_budget(
                &mut budget,
                &[(Budgeted::Field(&a), lod, 1.0), (Budgeted::Field(&b), lod, 2.0)],
                1.0 / 60.0,
            );
        }
        assert!(budget.planned() <= 5_300, "settled near the total: {}", budget.planned());
    }

    #[test]
    fn particles_share_the_budget_and_draw_what_was_planned() {
        let Some(mut r) = gpu() else { return };
        r.fit_pixels(ae_core::Rect::new(0, 0, 160, 50), (1280, 800));
        r.camera = ae_raster::Camera3D::looking_at(Vec3::new(0.0, 6.0, 20.0), Vec3::ZERO, 60.0);
        let field = meadow(&mut r, 100_000, 4);
        let set = r.add_glyph_set_ordered("*.", 0.0).unwrap();
        let near = r.add_particles(&crate::ParticleEmitter {
            count: 2_000,
            ..crate::ParticleEmitter::embers(Vec3::new(0.0, 0.0, 15.0))
        });
        let far = r.add_particles(&crate::ParticleEmitter {
            count: 2_000,
            ..crate::ParticleEmitter::embers(Vec3::new(0.0, 0.0, -30.0))
        });
        let lod = SpriteLod { full: 6.0, far: 80.0, widen: 2.0 };
        let parts = [
            (Budgeted::Field(&field), lod, 1.0),
            (Budgeted::Particles(near), lod, 1.0),
            (Budgeted::Particles(far), lod, 1.0),
        ];
        let mut budget = SpriteBudget::new(12_000);
        let lods = r.plan_sprite_budget(&mut budget, &parts, 1.0 / 60.0);
        let planned = budget.planned();
        assert!(planned <= 12_000 && planned > 11_500, "{planned}");
        r.stats.sprites = 0;
        r.draw_sprite_field(&field, &SpriteStyle { lod: Some(lods[0]), ..SpriteStyle::new(set) });
        let blades = r.stats.sprites;
        r.draw_particles(near, &SpriteStyle { lod: Some(lods[1]), ..SpriteStyle::glow(set) });
        let near_sent = r.stats.sprites - blades;
        r.draw_particles(far, &SpriteStyle { lod: Some(lods[2]), ..SpriteStyle::glow(set) });
        let far_sent = r.stats.sprites - blades - near_sent;
        assert_eq!(r.stats.sprites, planned as usize, "the draws send the plan");
        assert!(near_sent > far_sent && far_sent > 0, "the nearer fire keeps more: {near_sent} {far_sent}");
        // Without a level of detail, all of them.
        r.stats.sprites = 0;
        r.draw_particles(far, &SpriteStyle::glow(set));
        assert_eq!(r.stats.sprites, 2_000);
    }

    #[test]
    fn orbiting_changes_the_kept_set_only_a_little_a_frame() {
        let Some(mut r) = gpu() else { return };
        r.fit_pixels(ae_core::Rect::new(0, 0, 160, 50), (1280, 800));
        let field = meadow(&mut r, 200_000, 5);
        let lod = SpriteLod { full: 6.0, far: 40.0, widen: 2.0 };
        let mut budget = SpriteBudget::new(30_000);
        let mut last: Option<(f32, u32)> = None;
        let (mut worst_scale, mut worst_count) = (0.0f32, 0.0f32);
        // Ten seconds at 60 fps: around the field, in and out, up and down.
        for f in 0..600 {
            let t = f as f32 / 60.0;
            let (a, reach) = (t * 0.6, 12.0 + 10.0 * (t * 0.4).sin());
            let eye = Vec3::new(a.cos() * reach, 2.0 + 6.0 * (t * 0.3).sin().abs(), a.sin() * reach);
            r.camera = ae_raster::Camera3D::looking_at(eye, Vec3::ZERO, 60.0);
            r.plan_sprite_budget(&mut budget, &[(Budgeted::Field(&field), lod, 1.0)], 1.0 / 60.0);
            let now = (budget.scale(), budget.planned());
            if let Some((s, n)) = last.filter(|_| f > 30) {
                worst_scale = worst_scale.max((now.0 / s).log2().abs());
                worst_count = worst_count.max((now.1 as f32 - n as f32).abs() / n.max(1) as f32);
            }
            last = Some(now);
        }
        // The share moves by under 2% a frame (a pop would be a jump); the
        // count, which also follows what comes into view, by under 5%.
        assert!(worst_scale < 0.03, "the share jumped: {worst_scale} (log2) in a frame");
        assert!(worst_count < 0.05, "the count jumped: {:.1}% in a frame", worst_count * 100.0);
    }

    #[test]
    fn the_cover_takes_the_fields_color_where_it_is_dense() {
        let base = Vec3::new(0.1, 0.1, 0.1);
        let green = Vec3::new(0.2, 0.6, 0.3);
        // Dense on the left half (x < 0, 100 a square metre), bare on the right.
        let mut blades = Vec::new();
        for i in 0..20_000 {
            let (a, b) = ((i as f32 * 0.618_034).fract(), (i as f32 * 0.754_878).fract());
            blades.push(GlyphSprite::new(Vec3::new(-10.0 + a * 10.0, 0.0, -10.0 + b * 20.0), 0.2, green));
        }
        let t = cover_texture(&blades, Vec2::splat(-10.0), Vec2::splat(10.0), (20, 20), base, 50.0);
        let px = |x: f32| t.sample(Vec2::new(x, 0.5)).truncate();
        assert!(px(0.2).distance(green) < 0.02, "dense: the field's color, {}", px(0.2));
        assert!(px(0.8).distance(base) < 0.02, "bare: the ground's, {}", px(0.8));
        // Thin (a tenth as dense as `full`): a tenth of the way.
        let thin: Vec<GlyphSprite> = blades.iter().step_by(20).copied().collect();
        let t = cover_texture(&thin, Vec2::splat(-10.0), Vec2::splat(10.0), (20, 20), base, 50.0);
        let c = t.sample(Vec2::new(0.25, 0.5)).truncate();
        assert!(c.distance(base.lerp(green, 0.1)) < 0.03, "{c}");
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
