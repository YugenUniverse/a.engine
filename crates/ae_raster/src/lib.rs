//! a.engine raster → ASCII.
//!
//! - [`Renderer3D`]: a small software rasterizer (meshes, lights, depth) into a
//!   [`Raster`], sized for a rectangle of grid cells. Frozen: the reference
//!   the GPU renderer is tested against and the no-GPU fallback; new look
//!   features are GPU only (see its docs).
//! - [`Camera3D`] / [`Orbit`]: 3D cameras (perspective or orthographic) and picking.
//! - [`Mesh`]: primitives (cube, sphere, torus, cylinder, plane) and OBJ loading.
//! - [`ascii`]: pixels → glyphs (ramp, edges, half blocks, quadrants, braille,
//!   shape matching), with color, background and dithering options.
//! - [`picture`]: pictures → raster, for converting images.

#![warn(missing_docs)]

pub mod ascii;
pub mod camera;
pub mod camera_rigs;
pub mod lighting;
pub mod mesh;
pub mod names;
pub mod picture;
pub mod render;
pub mod terrain;
pub mod texgen;
pub mod texture;

pub use ascii::{AutoExposure, Background, ColorStyle, Glow, GlyphSet, History, Mode, Stability, Style};
pub use camera::{Camera3D, FlyCam, Follow, Orbit, Projection, Ray};
pub use camera_rigs::{CameraBlend, CameraPath, FirstPerson, Isometric, ShotKey, blend_cameras};
pub use glam;
pub use lighting::{Fog, Shadow, ShadowMap};
pub use mesh::{Mesh, MeshLod, Vertex};
pub use render::{
    FieldSurface, GlyphMapping, GlyphSetId, Light, Material, Raster, Renderer3D, Splat, SplatLayer, Stats,
    SurfaceGlyphs,
};
pub use serde;
pub use terrain::{HeightField, Heightmap, chunk_mesh, smooth_band, splat_color};
pub use texture::{Texture, TextureId};
