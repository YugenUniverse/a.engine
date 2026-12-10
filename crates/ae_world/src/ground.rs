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

use ae_raster::Heightmap;
use ae_raster::glam::{Quat, Vec3};
use bevy_ecs::prelude::*;

use crate::Transform;

/// The world's ground, for [`OnGround`] and for gameplay (heights,
/// slopes, holes).
#[derive(Resource, Clone, Debug)]
pub struct Terrain(pub Arc<Heightmap>);

impl Terrain {
    pub fn new(heights: Heightmap) -> Self {
        Self(Arc::new(heights))
    }

    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        self.0.height_at(x, z)
    }

    /// The point on the ground under `p` (its x and z).
    pub fn ground(&self, p: Vec3) -> Vec3 {
        self.0.ground(p.x, p.z)
    }

    /// The ground's up direction averaged over a circle of `span` around
    /// `x`, `z` (a cart's wheelbase sees the hill, not each pebble).
    pub fn normal_over(&self, x: f32, z: f32, span: f32) -> Vec3 {
        let e = span.max(self.0.step());
        let dx = self.height_at(x + e, z) - self.height_at(x - e, z);
        let dz = self.height_at(x, z + e) - self.height_at(x, z - e);
        Vec3::new(-dx, 2.0 * e, -dz).normalize()
    }
}

/// Keeps a root entity on the [`Terrain`]: at the ground's height plus
/// `offset`, leaned toward the slope by `tilt` (0 upright, 1 flush with the
/// ground) as seen over `span` around it. Saved in scenes.
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct OnGround {
    pub offset: f32,
    pub tilt: f32,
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
