//! Glyph sprites: single glyphs standing in the world as instanced quads,
//! for grass blades, flowers, fireflies, embers, sparks, floating marks.
//!
//! Static sets (a grass field) are uploaded once with
//! [`crate::Gpu3D::upload_sprites`]; moving ones (particles) are passed
//! each frame to [`crate::Gpu3D::draw_sprites`]. Either way a
//! [`SpriteStyle`] says which glyph set, how they face, how the wind
//! moves them and how they are lit.

use ae_raster::GlyphSetId;
use ae_raster::glam::{Vec2, Vec3};
use bytemuck::{Pod, Zeroable};

/// One glyph in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphSprite {
    /// Base point (the bottom center of the glyph).
    pub pos: Vec3,
    /// Height in world units; the width follows the set's glyph shape.
    pub size: f32,
    /// Color (lit like a surface unless the style is unlit).
    pub color: Vec3,
    /// Per-sprite randomness in 0..1 (desyncs the wind flutter).
    pub phase: f32,
    /// Which glyph of the set (wraps), or which variant row when the
    /// style picks glyphs by lean.
    pub glyph: u32,
}

impl GlyphSprite {
    /// A sprite at `pos`, `size` tall, of `color`, the set's first glyph.
    pub fn new(pos: Vec3, size: f32, color: Vec3) -> Self {
        Self { pos, size, color, phase: 0.0, glyph: 0 }
    }
}

/// How sprites turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Facing {
    /// Stand up (world +Y) and turn around it to face the camera: grass,
    /// flowers, signs. Lit as if facing up.
    #[default]
    Upright,
    /// Face the camera fully: particles, fireflies, sparks.
    Camera,
}

/// How a batch of sprites looks and moves.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SpriteStyle {
    /// The glyphs drawn.
    pub set: GlyphSetId,
    /// How they turn to the camera.
    pub facing: Facing,
    /// Pick the glyph by how the sprite leans on screen. The set (added
    /// with `add_glyph_set_ordered`) is read as rows of `lean_steps`
    /// glyphs from leaning left to leaning right, e.g. `\|/` or `\|/(!)`
    /// (two variant rows; `GlyphSprite::glyph` picks the row). 0 or 1 = off.
    pub lean_steps: u32,
    /// How much on-screen slant moves the pick one glyph over (higher =
    /// a gentle breeze already turns `|` into `/`).
    pub lean_sensitivity: f32,
    /// Brightness at the root relative to the tip (1 = flat): darker
    /// roots make each stroke read as a blade.
    pub gradient: f32,
    /// How strongly the wind bends the top (0 = rigid).
    pub wind: f32,
    /// Thin sprites out with distance from the camera: all drawn nearer
    /// than `fade.0`, none beyond `fade.1`, a stable random share between
    /// (no flicker as the camera moves). Distant blades cost the most and
    /// show the least; let the ground carry the far field. `None` = all.
    pub fade: Option<(f32, f32)>,
    /// Read the ground field (see [`crate::GroundField`]): bend from its
    /// simulation (gusts, ripples, trampling) and point light from its
    /// light map. Off the field (or with none), the plain wind and lights.
    pub field: bool,
    /// Coverage below which glyph pixels are cut out (0.5 is crisp).
    pub cutoff: f32,
    /// Multiplies every sprite's color.
    pub tint: Vec3,
    /// Light added regardless of lights (glowing sprites).
    pub emissive: Vec3,
    /// Ignore lights: color + emissive as is (fireflies, embers).
    pub unlit: bool,
    /// Style id written for the screen-grid ASCII pass (like a material's).
    pub style_id: f32,
    /// Fades into the fog with distance (off for stars and other sky).
    pub fog: bool,
    /// Density level of detail for large fields (replaces `fade`): see
    /// [`SpriteLod`] and [`crate::Gpu3D::draw_sprite_field`].
    pub lod: Option<SpriteLod>,
}

/// Fewer, wider sprites with distance, for fields of a million blades.
/// All are drawn nearer than `full`; beyond it the share kept falls with
/// the square of the distance, so the number per screen pixel stays the
/// same and the far field looks as full for a fraction of the cost; none
/// beyond `far`. Which sprites stay is stable (no flicker as the camera
/// moves), and the kept ones widen (up to `widen` times) to cover for
/// the dropped.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SpriteLod {
    /// Every sprite is drawn up to this distance.
    pub full: f32,
    /// None are drawn beyond this distance.
    pub far: f32,
    /// How much the kept ones widen at most.
    pub widen: f32,
}

impl Default for SpriteLod {
    fn default() -> Self {
        Self { full: 8.0, far: 90.0, widen: 2.5 }
    }
}

impl SpriteLod {
    /// The share of sprites kept at distance `d` (same as the GPU).
    pub fn keep(&self, d: f32) -> f32 {
        let share = (self.full * self.full / (d * d).max(1e-6)).min(1.0);
        share * ((self.far - d) / (self.far * 0.15)).clamp(0.0, 1.0)
    }
}

/// A sprite's stable random number in 0..1 (same as the GPU): distance
/// thinning keeps it while it is below the share kept.
pub fn sprite_rank(pos: Vec3) -> f32 {
    let mut h = pos.x.to_bits().wrapping_mul(0x9E3779B1) ^ pos.z.to_bits().wrapping_mul(0x85EBCA77);
    h = (h ^ (h >> 16)).wrapping_mul(0x7FEB352D);
    h = (h ^ (h >> 15)).wrapping_mul(0x846CA68B);
    h ^= h >> 16;
    (h >> 8) as f32 / 16_777_216.0
}

/// For files that leave fields out (the set must be named).
impl Default for SpriteStyle {
    fn default() -> Self {
        Self::new(GlyphSetId(0))
    }
}

impl SpriteStyle {
    /// Upright sprites of `set`, the rest default.
    pub fn new(set: GlyphSetId) -> Self {
        Self {
            set,
            facing: Facing::Upright,
            lean_steps: 0,
            lean_sensitivity: 3.0,
            gradient: 1.0,
            wind: 0.0,
            fade: None,
            field: false,
            cutoff: 0.5,
            tint: Vec3::ONE,
            emissive: Vec3::ZERO,
            unlit: false,
            style_id: 0.0,
            fog: true,
            lod: None,
        }
    }

    /// Grass: upright, bent by the wind, glyph picked by lean, dark roots.
    pub fn grass(set: GlyphSetId, lean_steps: u32) -> Self {
        Self { lean_steps, wind: 1.0, gradient: 0.35, field: true, ..Self::new(set) }
    }

    /// Glowing particles facing the camera.
    pub fn glow(set: GlyphSetId) -> Self {
        Self { facing: Facing::Camera, unlit: true, ..Self::new(set) }
    }
}

/// The wind that bends sprites (see [`crate::Gpu3D::winds`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    /// Direction over the ground (world x, z); normalized when used.
    pub dir: Vec2,
    /// Lean per unit of height at full gust (0.5 ≈ 27°).
    pub strength: f32,
    /// Gust size: higher = smaller patches of moving grass.
    pub gust_scale: f32,
    /// How fast gusts and wave crests travel (world units per second).
    pub speed: f32,
    /// Per-blade wobble on top of the gusts.
    pub flutter: f32,
    /// How much the wind rolls in waves: 0 = patchy gusts only, 1 = long
    /// crests sweeping across the field like swells on water (bent by the
    /// gust noise, so they never look ruled).
    pub waves: f32,
    /// Distance between wave crests (world units).
    pub wavelength: f32,
}

impl Default for Wind {
    fn default() -> Self {
        Self {
            dir: Vec2::new(1.0, 0.3),
            strength: 0.35,
            gust_scale: 0.35,
            speed: 3.0,
            flutter: 0.15,
            waves: 0.7,
            wavelength: 6.0,
        }
    }
}

impl Wind {
    /// No wind.
    pub const CALM: Wind =
        Wind { dir: Vec2::X, strength: 0.0, gust_scale: 0.35, speed: 0.0, flutter: 0.0, waves: 0.0, wavelength: 6.0 };

    /// How hard the wind blows at `p` at time `t`, 0..1 (same formula as
    /// the GPU): drifting gust patches mixed with rolling crests.
    pub fn gust(&self, p: Vec3, t: f32) -> f32 {
        let dir = self.dir.normalize_or(Vec2::X);
        let xz = Vec2::new(p.x, p.z);
        // Everything rides along with the wind.
        let moving = xz - dir * t * self.speed;
        let noise = value_noise(moving * self.gust_scale);
        if self.waves <= 0.0 {
            return noise;
        }
        // Crests across the wind, bent by a slow noise so they meander.
        let warp = value_noise(moving * 0.13 + Vec2::splat(17.0)) * 3.0;
        let phase = moving.dot(dir) / self.wavelength.max(1e-3) * std::f32::consts::TAU + warp;
        let crest = 0.5 + 0.5 * phase.sin();
        let rolling = crest * crest * (0.6 + 0.4 * noise);
        noise + (rolling - noise) * self.waves.clamp(0.0, 1.0)
    }

    /// The horizontal push at `p` at time `t`, per unit of height, for
    /// sprites with `phase` (same formula as the GPU): use it to move
    /// other things (leaves, particles, cloth) with the same wind. Several
    /// winds add up: see [`crate::Gpu3D::wind_at`].
    pub fn at(&self, p: Vec3, t: f32, phase: f32) -> Vec3 {
        let dir = self.dir.normalize_or(Vec2::X);
        let flutter = (t * 2.7 + phase * std::f32::consts::TAU).sin() * self.flutter;
        let push = self.strength * (0.25 + 0.75 * self.gust(p, t) + flutter);
        Vec3::new(dir.x, 0.0, dir.y) * push
    }
}

fn fract(x: f32) -> f32 {
    x - x.floor()
}

/// Same as `hash2` in the scene shader.
fn hash2(p: Vec2) -> f32 {
    let q = Vec2::new(fract(p.x * 0.1031), fract(p.y * 0.1030));
    let d = q.dot(Vec2::new(q.y, q.x) + 33.33);
    let r = q + d;
    fract((r.x + r.y) * r.x)
}

fn value_noise(p: Vec2) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + Vec2::X);
    let c = hash2(i + Vec2::Y);
    let d = hash2(i + Vec2::ONE);
    let lerp = |x: f32, y: f32, t: f32| x + (y - x) * t;
    lerp(lerp(a, b, u.x), lerp(c, d, u.x), u.y)
}

/// A static set of sprites living on the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpriteBatch(pub(crate) u32);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct SpriteRaw {
    pos: [f32; 3],
    size: f32,
    color: [f32; 3],
    phase: f32,
    glyph: u32,
}

impl From<&GlyphSprite> for SpriteRaw {
    fn from(s: &GlyphSprite) -> Self {
        Self { pos: s.pos.to_array(), size: s.size, color: s.color.to_array(), phase: s.phase, glyph: s.glyph }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct SpriteStyleRaw {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
    f: [f32; 4],
    l: [f32; 4],
}

impl SpriteStyleRaw {
    /// `range`: the set's (first layer, count, glyph aspect); `first` and
    /// `count`: the draw's sprites in their buffer; `lit`: its first slot
    /// in the frame's sprite light buffer.
    pub fn new(s: &SpriteStyle, range: (u32, u32, f32), first: u32, count: u32, lit: u32) -> Self {
        let facing = match s.facing {
            Facing::Upright => 0.0,
            Facing::Camera => 1.0,
        };
        let mut raw = Self {
            a: [range.0 as f32, range.1 as f32, range.2, s.lean_steps as f32],
            b: [facing, s.wind, s.cutoff, if s.unlit { 1.0 } else { 0.0 }],
            c: [s.emissive.x, s.emissive.y, s.emissive.z, s.style_id],
            d: [s.tint.x, s.tint.y, s.tint.z, s.lean_sensitivity],
            // w: 1 = fade on, + 2 = no fog.
            e: match s.fade {
                Some((near, far)) => [s.gradient, near, far.max(near + 1e-3), 1.0],
                None => [s.gradient, 0.0, 0.0, 0.0],
            },
            f: [first as f32, count as f32, lit as f32, if s.field { 1.0 } else { 0.0 }],
            l: match s.lod {
                Some(l) => [l.full.max(1e-3), l.far.max(1e-3), l.widen.max(1.0), 1.0],
                None => [0.0; 4],
            },
        };
        if !s.fog {
            raw.e[3] += 2.0;
        }
        raw
    }
}

pub(crate) const SPRITE_STRIDE: u64 = std::mem::size_of::<SpriteRaw>() as u64;
/// One lit color (vec4) per sprite drawn this frame.
pub(crate) const SPRITE_LIT_STRIDE: u64 = 16;

/// Where a sprite draw reads its instances.
#[derive(Clone, Copy)]
pub(crate) enum SpriteSource {
    /// Sprites `first..first + count` of a batch.
    Batch { batch: SpriteBatch, first: u32 },
    /// A range of this frame's immediate sprites.
    Frame { first: u32, count: u32 },
}

#[derive(Clone, Copy)]
pub(crate) struct SpriteDraw {
    pub source: SpriteSource,
    /// Index into this frame's styles.
    pub style: u32,
    /// Sprites drawn and their first slot in the frame's light buffer.
    pub count: u32,
    pub lit: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wind_pushes_along_its_direction_and_varies() {
        let w = Wind { dir: Vec2::new(0.0, 2.0), ..Wind::default() };
        let a = w.at(Vec3::new(0.3, 0.0, 0.7), 1.0, 0.2);
        assert!(a.x.abs() < 1e-6 && a.y == 0.0 && a.z > 0.0, "{a}");
        let pushes: Vec<f32> = (0..40).map(|i| w.at(Vec3::new(i as f32 * 0.7, 0.0, 0.0), 0.0, 0.0).z).collect();
        let (lo, hi) = pushes.iter().fold((f32::MAX, f32::MIN), |(l, h), &p| (l.min(p), h.max(p)));
        assert!(hi - lo > 0.1, "gusts should vary over the field ({lo}..{hi})");
        assert_eq!(Wind::CALM.at(Vec3::ONE, 3.0, 0.5), Vec3::ZERO);
    }

    /// Rolling crests travel downwind at the wind's speed: the gust a
    /// moment later, further along, is the same (with patchy noise turned
    /// off by a zero gust scale, the crests are all there is).
    #[test]
    fn wave_crests_roll_downwind() {
        let w = Wind { dir: Vec2::new(1.0, 0.0), speed: 2.0, gust_scale: 0.0, waves: 1.0, ..Wind::default() };
        for i in 0..20 {
            let p = Vec3::new(i as f32 * 0.37, 0.0, i as f32 * 0.11);
            let later = p + Vec3::new(2.0 * 0.5, 0.0, 0.0);
            assert!((w.gust(p, 1.0) - w.gust(later, 1.5)).abs() < 1e-4, "crest at {p} should move downwind");
        }
        // And they vary across the wind's path (crests and troughs).
        let along: Vec<f32> = (0..30).map(|i| w.gust(Vec3::new(i as f32 * 0.4, 0.0, 0.0), 0.0)).collect();
        let (lo, hi) = along.iter().fold((f32::MAX, f32::MIN), |(l, h), &g| (l.min(g), h.max(g)));
        // (Peaks reach 0.6 here: crests are scaled by 0.6 + 0.4 × the gust noise, 0 with it off.)
        assert!(lo < 0.1 && hi > 0.55, "crests {lo}..{hi}");
    }
}
