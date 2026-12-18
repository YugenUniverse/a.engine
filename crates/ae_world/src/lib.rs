//! a.engine world: entities and components (`bevy_ecs`, re-exported),
//! transform hierarchies, fixed-step time, and drawing a world with
//! `ae_gpu3d` ([`render`]).
//!
//! ```
//! use ae_world::prelude::*;
//! use ae_world::glam::Vec3;
//!
//! #[derive(Component)]
//! struct Velocity(Vec3);
//!
//! fn movement(time: Res<Time>, mut q: Query<(&mut Transform, &Velocity)>) {
//!     for (mut t, v) in &mut q {
//!         t.translation += v.0 * time.delta();
//!     }
//! }
//!
//! let mut sim = Sim::new();
//! sim.add_fixed(movement);
//! let cart = sim.world.spawn((Transform::default(), Velocity(Vec3::X), Interpolated::default())).id();
//! let lamp = sim.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), ChildOf(cart))).id();
//! for _ in 0..30 {
//!     sim.frame(1.0 / 60.0); // half a second of 60 fps frames
//! }
//! let at = sim.world.get::<GlobalTransform>(lamp).unwrap().translation();
//! assert!((at - Vec3::new(0.5, 1.0, 0.0)).length() < 0.02);
//! ```

#![warn(missing_docs)]

pub mod camera_track;
pub mod grid;
pub mod grid_art;
pub mod ground;
pub mod inspect;
pub mod render;
pub mod scene;
mod sim;
pub mod spatial;
pub mod stream;
mod time;
mod transform;

pub use ae_raster::glam;
pub use ae_raster::serde;
pub use bevy_ecs;
pub use camera_track::{CameraKey, CameraTrack};
pub use grid::{
    BlocksMove, BlocksSight, GridGlyph, GridIndex, GridLight, GridLighting, GridMap, GridParticles, GridPos, GridSpace,
    GridStyle, Tile, Viewer, draw_grid, passable,
};
pub use grid_art::{
    Clip, GridArt, GridSlide, GridSprite, SpriteEvent, SpriteSheet, TileSpot, art, art_bg, draw_grid_art,
};
pub use ground::{OnGround, Terrain, TerrainPatch};
pub use inspect::Val;
pub use scene::{Prefab, SceneError, SceneRegistry};
pub use sim::Sim;
pub use spatial::{Indexed, SpatialIndex};
pub use stream::{ChunkLod, StreamStats, TerrainChunk, TerrainStream};
pub use time::Time;
pub use transform::{GlobalTransform, Interpolated, Transform, propagate, remember_previous, world_transform};

/// What most games use: `use ae_world::prelude::*;`.
pub mod prelude {
    // The derive macros (`Component`, `Resource`, `Message`) name the
    // `bevy_ecs` crate: in scope through the prelude, games need no
    // dependency of their own.
    pub use crate::bevy_ecs;
    pub use crate::grid::{
        BlocksMove, BlocksSight, GridGlyph, GridIndex, GridLight, GridLighting, GridMap, GridParticles, GridPos,
        GridSpace, GridStyle, Tile, Viewer, draw_grid, passable,
    };
    pub use crate::grid_art::{
        Clip, GridArt, GridSlide, GridSprite, SpriteEvent, SpriteSheet, TileSpot, art, art_bg, draw_grid_art,
    };
    pub use crate::ground::{OnGround, Terrain, TerrainPatch};
    pub use crate::render::{
        AnimationEvent, Animator, AsciiSpriteDraw, BudgetWeight, Environment, FieldPusher, Hidden, LightSource,
        MeshDraw, ModelDraw, ParticleSource, SpriteBudgetRes, SpriteFieldDraw, draw_world,
    };
    pub use crate::scene::{Prefab, SceneRegistry};
    pub use crate::spatial::{Indexed, SpatialIndex};
    pub use crate::{GlobalTransform, Interpolated, Sim, Time, Transform};
    pub use bevy_ecs::prelude::*;
}
