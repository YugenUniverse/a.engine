//! Standing on the terrain: the world's ground ([`Terrain`]) and things
//! that follow it ([`OnGround`]).
//!
//! Each frame, before world transforms are computed, every root entity
//! with `OnGround` is set to the ground's height (plus its `offset`) and,
//! with `tilt`, leaned to the slope under its footprint. The height goes
//! into its `Transform` (games read it); the lean goes only into the world
//! transform, so a game that sets the rotation itself each step (a cart
//! turning along a road) never fights it. Children (wheels, a rider) follow.

use std::sync::Arc;

use ae_raster::HeightField;
use ae_raster::glam::{Quat, Vec3};
use bevy_ecs::prelude::*;

use crate::Transform;

/// The world's ground, for [`OnGround`] and for gameplay (heights,
/// slopes, holes): a [`ae_raster::Heightmap`] or any [`HeightField`] (an
/// endless procedural land, streamed with [`crate::stream::TerrainStream`]).
#[derive(Resource, Clone)]
pub struct Terrain(pub Arc<dyn HeightField>);

impl std::fmt::Debug for Terrain {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Terrain")
    }
}

impl Terrain {
    /// The ground is `heights`.
    pub fn new(heights: impl HeightField + 'static) -> Self {
        Self(Arc::new(heights))
    }

    /// Share a field already held elsewhere (the one a stream builds from).
    pub fn shared(field: Arc<dyn HeightField>) -> Self {
        Self(field)
    }

    /// The ground's height at (x, z).
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        self.0.height_at(x, z)
    }

    /// Whether there is no ground at (x, z) (a cave mouth).
    pub fn is_hole(&self, x: f32, z: f32) -> bool {
        self.0.is_hole(x, z)
    }

    /// The point on the ground under `p` (its x and z).
    pub fn ground(&self, p: Vec3) -> Vec3 {
        Vec3::new(p.x, self.height_at(p.x, p.z), p.z)
    }

    /// The ground's up direction averaged over a circle of `span` around
    /// `x`, `z` (a cart's wheelbase sees the hill, not each pebble).
    pub fn normal_over(&self, x: f32, z: f32, span: f32) -> Vec3 {
        self.0.normal_at(x, z, span.max(0.05))
    }
}

/// Keeps a root entity on the [`Terrain`]: at the ground's height plus
/// `offset`, leaned toward the slope by `tilt` (0 upright, 1 flush with the
/// ground) as seen over `span` around it. Saved in scenes.
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct OnGround {
    /// Height above the ground.
    pub offset: f32,
    /// How much it leans with the slope (0 upright, 1 flush).
    pub tilt: f32,
    /// The width the slope is measured over.
    pub span: f32,
    /// The lean applied this frame (world transform only).
    #[serde(skip)]
    pub lean: Quat,
}

impl Default for OnGround {
    fn default() -> Self {
        Self { offset: 0.0, tilt: 0.0, span: 0.5, lean: Quat::IDENTITY }
    }
}

impl OnGround {
    /// Upright on the ground, `offset` above it.
    pub fn at(offset: f32) -> Self {
        Self { offset, ..Self::default() }
    }

    /// Leaned to the slope by `tilt` over `span` (a cart: 1.0 over its
    /// wheelbase; a person stays upright: 0).
    pub fn tilted(self, tilt: f32, span: f32) -> Self {
        Self { tilt, span, ..self }
    }
}

/// Sets `OnGround` roots on the terrain (run by [`crate::Sim`] before
/// world transforms; nothing happens without a [`Terrain`]).
pub fn stand_on_ground(terrain: Option<Res<Terrain>>, mut q: Query<(&mut Transform, &mut OnGround), Without<ChildOf>>) {
    let Some(terrain) = terrain else { return };
    for (mut t, mut on) in &mut q {
        let p = t.translation;
        let y = terrain.height_at(p.x, p.z) + on.offset;
        if (t.translation.y - y).abs() > 1e-6 {
            t.translation.y = y;
        }
        let lean = if on.tilt > 0.0 {
            let n = terrain.normal_over(p.x, p.z, on.span);
            Quat::IDENTITY.slerp(Quat::from_rotation_arc(Vec3::Y, n), on.tilt.min(1.0))
        } else {
            Quat::IDENTITY
        };
        if on.lean != lean {
            on.lean = lean;
        }
    }
}

/// A piece of ground shaped and painted by hand (an editor's terrain
/// brushes, a crater dug in play): heights and four layer weights on a
/// square grid of `resolution × resolution` samples, `size` wide and
/// centred on its entity. Saved in scenes.
///
/// [`crate::render::draw_world`] meshes it, again whenever it changes, and draws
/// it with `material` (give that [`ae_raster::Splat`] layers to show the
/// paint). With `ground` set, it is also the world's [`Terrain`] (what
/// [`OnGround`] stands on): the first such patch drawn.
#[derive(Component, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[require(Transform)]
#[serde(default)]
pub struct TerrainPatch {
    /// The width it spans (world units).
    pub size: f32,
    /// Samples a side.
    pub resolution: u32,
    /// Row-major heights, z rows of x samples, from the -x -z corner.
    pub heights: Vec<f32>,
    /// Weights of layers 0–3 per sample (0–255 each); empty: all layer 0.
    pub paint: Vec<[u8; 4]>,
    /// How it is drawn.
    pub material: ae_raster::Material,
    /// It is the ground things stand on (the first such patch counts).
    pub ground: bool,
}

impl Default for TerrainPatch {
    fn default() -> Self {
        Self::flat(16.0, 33, ae_raster::Material::default())
    }
}

/// How much of a brush reaches `d` from its centre (1 in the middle, 0 at
/// the rim, smooth).
fn falloff(d: f32, radius: f32) -> f32 {
    let t = (1.0 - d / radius.max(1e-4)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl TerrainPatch {
    /// The most samples a side (a hand-shaped piece of ground; a whole
    /// land streams instead). Larger resolutions, from a file or a slip,
    /// are held to it.
    pub const MAX_RESOLUTION: u32 = 2049;

    /// A flat patch of `size`, `resolution` samples a side.
    pub fn flat(size: f32, resolution: u32, material: ae_raster::Material) -> Self {
        let n = resolution.clamp(2, Self::MAX_RESOLUTION);
        Self { size, resolution: n, heights: vec![0.0; (n * n) as usize], paint: Vec::new(), material, ground: true }
    }

    fn n(&self) -> usize {
        self.resolution.clamp(2, Self::MAX_RESOLUTION) as usize
    }

    /// Distance between samples.
    pub fn step(&self) -> f32 {
        self.size / (self.n() - 1) as f32
    }

    /// The heights as a [`ae_raster::Heightmap`] in the patch's own space
    /// (centred on 0), or placed at `at` (the entity's position).
    pub fn heightmap(&self, at: Vec3) -> ae_raster::Heightmap {
        let n = self.n();
        let mut heights = self.heights.clone();
        heights.resize(n * n, 0.0);
        for h in &mut heights {
            *h += at.y;
        }
        ae_raster::Heightmap {
            origin: ae_raster::glam::Vec2::new(at.x, at.z) - self.size / 2.0,
            size: self.size,
            resolution: n as u32,
            heights,
            holes: Vec::new(),
        }
    }

    /// The layer weights at local `x`, `z` (bilinear).
    pub fn weights_at(&self, x: f32, z: f32) -> ae_raster::glam::Vec4 {
        use ae_raster::glam::Vec4;
        let n = self.n();
        if self.paint.len() != n * n {
            return Vec4::X;
        }
        let g = (ae_raster::glam::Vec2::new(x, z) + self.size / 2.0) / self.step();
        let at = |i: f32, j: f32| {
            let (i, j) = (i.clamp(0.0, (n - 1) as f32) as usize, j.clamp(0.0, (n - 1) as f32) as usize);
            Vec4::from(self.paint[j * n + i].map(|w| w as f32 / 255.0))
        };
        let (i, j) = (g.x.floor(), g.y.floor());
        let (fx, fz) = (g.x - i, g.y - j);
        let a = at(i, j).lerp(at(i + 1.0, j), fx);
        let b = at(i, j + 1.0).lerp(at(i + 1.0, j + 1.0), fx);
        a.lerp(b, fz)
    }

    /// The mesh, a vertex per sample, the paint in its colors.
    pub fn mesh(&self) -> ae_raster::Mesh {
        let n = self.n() as u32;
        self.heightmap(Vec3::ZERO).splat_mesh(n - 1, |p, _| self.weights_at(p.x, p.z))
    }

    /// Every sample within `radius` of local `x`, `z`: its index and how
    /// much the brush reaches it.
    fn under(&self, x: f32, z: f32, radius: f32) -> Vec<(usize, f32)> {
        let n = self.n();
        let step = self.step();
        let half = self.size / 2.0;
        let lo = |c: f32| (((c - radius + half) / step).floor().max(0.0)) as usize;
        let hi = |c: f32| ((((c + radius + half) / step).ceil()) as usize).min(n - 1);
        let mut out = Vec::new();
        if self.heights.len() != n * n {
            return out;
        }
        for j in lo(z)..=hi(z) {
            for i in lo(x)..=hi(x) {
                let (px, pz) = (i as f32 * step - half, j as f32 * step - half);
                let w = falloff(((px - x).powi(2) + (pz - z).powi(2)).sqrt(), radius);
                if w > 0.0 {
                    out.push((j * n + i, w));
                }
            }
        }
        out
    }

    /// Raise (or, negative, lower) the ground around local `x`, `z` by up
    /// to `amount`.
    pub fn raise(&mut self, x: f32, z: f32, radius: f32, amount: f32) {
        for (i, w) in self.under(x, z, radius) {
            self.heights[i] += amount * w;
        }
    }

    /// Ease the ground around local `x`, `z` toward its neighbours' mean
    /// (`k` 0–1 a step).
    pub fn smooth(&mut self, x: f32, z: f32, radius: f32, k: f32) {
        let n = self.n();
        let old = self.heights.clone();
        let at =
            |i: isize, j: isize| old[(j.clamp(0, n as isize - 1) as usize) * n + i.clamp(0, n as isize - 1) as usize];
        for (idx, w) in self.under(x, z, radius) {
            let (i, j) = ((idx % n) as isize, (idx / n) as isize);
            let mean = (at(i - 1, j) + at(i + 1, j) + at(i, j - 1) + at(i, j + 1)) / 4.0;
            self.heights[idx] += (mean - old[idx]) * (k * w).min(1.0);
        }
    }

    /// Ease the ground around local `x`, `z` toward `height`.
    pub fn flatten(&mut self, x: f32, z: f32, radius: f32, height: f32, k: f32) {
        for (i, w) in self.under(x, z, radius) {
            self.heights[i] += (height - self.heights[i]) * (k * w).min(1.0);
        }
    }

    /// Paint `layer` (0–3) around local `x`, `z`, `k` (0–1) of the way.
    pub fn paint(&mut self, x: f32, z: f32, radius: f32, layer: usize, k: f32) {
        let n = self.n();
        if self.paint.len() != n * n {
            self.paint = vec![[255, 0, 0, 0]; n * n];
        }
        for (i, w) in self.under(x, z, radius) {
            let t = (k * w).min(1.0);
            let mut v = self.paint[i].map(|c| c as f32 / 255.0);
            for (l, c) in v.iter_mut().enumerate() {
                let to = if l == layer.min(3) { 1.0 } else { 0.0 };
                *c += (to - *c) * t;
            }
            self.paint[i] = v.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8);
        }
    }

    /// The local height at `x`, `z`.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        self.heightmap(Vec3::ZERO).height_at(x, z)
    }

    /// Whether local `x`, `z` is over the patch.
    pub fn covers(&self, x: f32, z: f32) -> bool {
        x.abs() <= self.size / 2.0 && z.abs() <= self.size / 2.0
    }
}
