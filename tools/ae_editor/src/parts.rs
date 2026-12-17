//! The engine's own parts, named: what the standalone editor builds
//! scenes from, and what a game loads them with (the same names: meshes
//! `cube`, `ball`, `pillar`, `post`, `ring`, `rock`; glyph sets `grain`,
//! `soil`, `stones`, `leaves`, `letters`; components `Spin`, `Bob` and
//! `Script`).
//!
//! ```ignore
//! let parts = Parts::upload(&mut gpu3d)?;
//! let registry = parts.registry();      // plus the game's own components
//! let area = registry.load_file("assets/scenes/hollow.ron")?;
//! ```

use aengine::gpu3d::{Gpu3D, MeshId};
use aengine::raster::glam::Vec3;
use aengine::raster::{GlyphSetId, Light, Material, Mesh, Splat, SplatLayer, SurfaceGlyphs};
use aengine::script::Script;
use aengine::world::bevy_ecs;
use aengine::world::bevy_ecs::name::Name;
use aengine::world::bevy_ecs::prelude::{ChildOf, Component, Query, Res, World};
use aengine::world::prelude::{LightSource, MeshDraw};
use aengine::world::{SceneRegistry, Sim, Time, Transform};
use serde::{Deserialize, Serialize};

use crate::PaletteItem;

/// Turns about its own up axis (degrees a second). Runs while playing.
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spin {
    /// Degrees a second.
    pub speed: f32,
}

impl Default for Spin {
    fn default() -> Self {
        Self { speed: 90.0 }
    }
}

/// Floats up and down `height` metres, `speed` times a second, about
/// where it stood when play began.
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bob {
    /// How far up and down (metres).
    pub height: f32,
    /// Times up and down a second.
    pub speed: f32,
    #[serde(skip)]
    base: Option<f32>,
}

impl Default for Bob {
    fn default() -> Self {
        Self { height: 0.25, speed: 0.5, base: None }
    }
}

/// Turns every `Spin` (a system; runs while playing).
pub fn spin(time: Res<Time>, mut q: Query<(&Spin, &mut Transform)>) {
    for (s, mut t) in &mut q {
        t.rotate_local_y(s.speed.to_radians() * time.delta());
    }
}

/// Moves every `Bob` (a system; runs while playing).
pub fn bob(time: Res<Time>, mut q: Query<(&mut Bob, &mut Transform)>) {
    for (mut b, mut t) in &mut q {
        let base = *b.base.get_or_insert(t.translation.y);
        t.translation.y = base + b.height * (time.elapsed() as f32 * b.speed * std::f32::consts::TAU).sin();
    }
}

/// What the starter scene and the palette are made of.
#[derive(Clone, Copy, Debug)]
pub struct Parts {
    /// A unit cube.
    pub cube: MeshId,
    /// A ball 1 m across.
    pub ball: MeshId,
    /// A pillar 2 m high.
    pub pillar: MeshId,
    /// A post 1.8 m high.
    pub post: MeshId,
    /// A ring (a torus 1.2 m across).
    pub ring: MeshId,
    /// A rock about 1.2 m across.
    pub rock: MeshId,
    /// A plain ramp of marks, dark to bright (` .:-=+*#%@`).
    pub grain: GlyphSetId,
    /// Glyphs for soil.
    pub soil: GlyphSetId,
    /// Glyphs for stone.
    pub stones: GlyphSetId,
    /// Glyphs for leaves.
    pub leaves: GlyphSetId,
    /// Letters and marks, dark to bright (the most varied set).
    pub letters: GlyphSetId,
}

/// A coloured material drawn in `set`'s glyphs, `size` metres a glyph.
pub fn mat(color: Vec3, set: GlyphSetId, size: f32) -> Material {
    Material { glyphs: Some(SurfaceGlyphs::new(set, size)), ..Material::color(color) }
}

impl Parts {
    /// The meshes and glyph sets, onto the GPU.
    pub fn upload(r: &mut Gpu3D) -> Result<Self, String> {
        Ok(Parts {
            cube: r.upload(&Mesh::cube(1.0)),
            ball: r.upload(&Mesh::sphere(0.5, 32, 16)),
            pillar: r.upload(&Mesh::cylinder(0.35, 2.0, 24)),
            post: r.upload(&Mesh::cylinder(0.12, 1.8, 12)),
            ring: r.upload(&Mesh::torus(0.6, 0.18, 40, 16)),
            rock: r.upload(&Mesh::rock(0.6, 21)),
            grain: r.add_glyph_set_weighted(" .:-=+*#%@", 1.4)?,
            soil: r.add_glyph_set_weighted(" .,'`:;-~=+*o%#", 1.2)?,
            stones: r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8", 1.5)?,
            leaves: r.add_glyph_set_weighted(" .:*&%@", 1.3)?,
            letters: r.add_glyph_set_weighted(" .:-=+*xzcvunroaesdbpq08&$#@", 1.4)?,
        })
    }

    /// Ids standing in for the parts, without a GPU: enough to read and
    /// write scene files (tools, tests), not to draw.
    pub fn unloaded() -> Self {
        let m = MeshId::from_index;
        let g = GlyphSetId;
        Parts {
            cube: m(0),
            ball: m(1),
            pillar: m(2),
            post: m(3),
            ring: m(4),
            rock: m(5),
            grain: g(0),
            soil: g(1),
            stones: g(2),
            leaves: g(3),
            letters: g(4),
        }
    }

    /// Gives the meshes and glyph sets their names in `reg`, and registers
    /// `Spin`, `Bob` and `Script`.
    pub fn name_in(&self, reg: &mut SceneRegistry) {
        reg.register_default::<Spin>("Spin").register_default::<Bob>("Bob").register_default::<Solid>("Solid");
        let p = self;
        for (id, name) in [
            (p.cube, "cube"),
            (p.ball, "ball"),
            (p.pillar, "pillar"),
            (p.post, "post"),
            (p.ring, "ring"),
            (p.rock, "rock"),
        ] {
            reg.name_mesh(id, name);
        }
        for (id, name) in
            [(p.grain, "grain"), (p.soil, "soil"), (p.stones, "stones"), (p.leaves, "leaves"), (p.letters, "letters")]
        {
            reg.name_glyph_set(id, name);
        }
        aengine::script::register(reg);
    }

    /// A registry that knows the parts (and the engine's components).
    pub fn registry(&self) -> SceneRegistry {
        let mut reg = SceneRegistry::new();
        self.name_in(&mut reg);
        reg
    }

    /// Grass, dirt, rock and sand, painted.
    pub fn ground(&self) -> Material {
        Material {
            glyphs: Some(SurfaceGlyphs::new(self.grain, 0.12)),
            splat: Some(Splat::new(&[
                // Dim green grass, bright warm dirt, cool grey rock, pale sand:
                // apart in hue and brightness, so they part in letters too.
                SplatLayer::new(self.grain, Vec3::new(0.16, 0.38, 0.12)),
                SplatLayer::new(self.soil, Vec3::new(0.85, 0.5, 0.22)).gain(1.3),
                SplatLayer::new(self.stones, Vec3::new(0.55, 0.6, 0.75)).gain(0.9),
                SplatLayer::new(self.soil, Vec3::new(1.0, 0.92, 0.6)).gain(1.4),
            ])),
            ..Material::color(Vec3::ONE)
        }
    }

    /// The palette: one-entity things and a few made of parts.
    pub fn palette(&self, reg: &SceneRegistry) -> Vec<PaletteItem> {
        let wood = mat(Vec3::new(0.62, 0.42, 0.22), self.letters, 0.1);
        let bark = mat(Vec3::new(0.42, 0.28, 0.16), self.soil, 0.09);
        let leaf = mat(Vec3::new(0.25, 0.62, 0.3), self.leaves, 0.09);
        let stone = mat(Vec3::new(0.5, 0.5, 0.56), self.stones, 0.1);
        let pale = mat(Vec3::new(0.78, 0.76, 0.7), self.stones, 0.1);
        let item = |name: &str, build: &dyn Fn(&mut World) -> aengine::world::bevy_ecs::prelude::Entity| {
            let mut w = World::new();
            let e = build(&mut w);
            PaletteItem::new(name, reg.capture(&w, &[e]))
        };
        let one = |name: &'static str, t: Transform, d: MeshDraw| {
            item(name, &move |w: &mut World| w.spawn((t, Name::new(name), d)).id())
        };
        let p = *self;
        vec![
            one("crate", Transform::from_xyz(0.0, 0.5, 0.0), MeshDraw::new(p.cube, wood)),
            one("boulder", Transform::from_xyz(0.0, 0.25, 0.0), MeshDraw::new(p.rock, stone)),
            one(
                "stone",
                Transform::from_xyz(0.0, 0.08, 0.0).with_scale(Vec3::splat(0.3)),
                MeshDraw::new(p.rock, stone),
            ),
            one(
                "bush",
                Transform::from_xyz(0.0, 0.3, 0.0).with_scale(Vec3::new(1.2, 0.8, 1.2)),
                MeshDraw::new(p.ball, leaf),
            ),
            one("pillar", Transform::from_xyz(0.0, 1.0, 0.0), MeshDraw::new(p.pillar, pale)),
            item("ring", &move |w: &mut World| {
                w.spawn((
                    Transform::from_xyz(0.0, 0.8, 0.0),
                    Name::new("ring"),
                    MeshDraw::new(p.ring, mat(Vec3::new(0.85, 0.65, 0.3), p.letters, 0.08)),
                    Spin::default(),
                    Bob::default(),
                ))
                .id()
            }),
            item("tree", &move |w: &mut World| {
                let trunk =
                    w.spawn((Transform::from_xyz(0.0, 0.9, 0.0), Name::new("tree"), MeshDraw::new(p.post, bark))).id();
                w.spawn((
                    Transform::from_xyz(0.0, 1.3, 0.0).with_scale(Vec3::new(2.0, 1.7, 2.0)),
                    Name::new("crown"),
                    MeshDraw::new(p.ball, leaf),
                    ChildOf(trunk),
                ));
                trunk
            }),
            item("lamp post", &move |w: &mut World| {
                let post = w
                    .spawn((
                        Transform::from_xyz(0.0, 0.9, 0.0),
                        Name::new("lamp post"),
                        MeshDraw::new(p.post, mat(Vec3::new(0.3, 0.3, 0.34), p.stones, 0.08)),
                    ))
                    .id();
                w.spawn((
                    Transform::from_xyz(0.0, 1.0, 0.0).with_scale(Vec3::splat(0.3)),
                    Name::new("flame"),
                    MeshDraw::new(
                        p.ball,
                        Material {
                            emissive: Vec3::new(1.0, 0.7, 0.3),
                            ..mat(Vec3::new(1.0, 0.8, 0.4), p.letters, 0.06)
                        },
                    ),
                    LightSource::default(),
                    ChildOf(post),
                ));
                post
            }),
            item("firefly", &move |w: &mut World| {
                w.spawn((
                    Transform::from_xyz(0.0, 1.2, 0.0).with_scale(Vec3::splat(0.15)),
                    Name::new("firefly"),
                    MeshDraw::new(
                        p.ball,
                        Material {
                            emissive: Vec3::new(0.8, 1.0, 0.3),
                            ..mat(Vec3::new(0.9, 1.0, 0.4), p.letters, 0.05)
                        },
                    ),
                    LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(0.9, 1.0, 0.35), range: 3.0 }),
                    Script::new("firefly.rhai"),
                ))
                .id()
            }),
            item("sentry", &move |w: &mut World| {
                w.spawn((
                    Transform::from_xyz(0.0, 0.6, 0.0).with_scale(Vec3::new(0.5, 1.2, 0.5)),
                    Name::new("sentry"),
                    MeshDraw::new(p.cube, mat(Vec3::new(0.75, 0.3, 0.3), p.letters, 0.08)),
                    Script::new("sentry.rhai").with("reach", 4.0),
                ))
                .id()
            }),
            item("light", &|w: &mut World| {
                w.spawn((Transform::from_xyz(0.0, 1.5, 0.0), Name::new("light"), LightSource::default())).id()
            }),
        ]
    }
}

/// Walkers can't enter it: a box on the ground, `half` its half sizes
/// along the entity's own x and z (so the default fits a unit cube, a
/// pillar or a post as scaled). Games decide who walks; see
/// [`Solid::push_out`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Solid {
    /// Half its size along x and z (metres, before the entity's scale).
    pub half: [f32; 2],
}

impl Default for Solid {
    fn default() -> Self {
        Self { half: [0.5, 0.5] }
    }
}

impl Solid {
    /// `at` moved out of every solid, kept `radius` from them (on the
    /// ground plane; heights are ignored).
    pub fn push_out(world: &mut World, mut at: Vec3, radius: f32) -> Vec3 {
        let mut q = world.query::<(&Solid, &aengine::world::GlobalTransform)>();
        for (solid, global) in q.iter(world) {
            let m = global.0;
            let (sx, sz) = (m.x_axis.truncate().length().max(1e-4), m.z_axis.truncate().length().max(1e-4));
            let local = m.inverse().transform_point3(at);
            // Half sizes and the radius in metres along the box's axes.
            let (hx, hz) = (solid.half[0] * sx, solid.half[1] * sz);
            let (lx, lz) = (local.x * sx, local.z * sz);
            let (cx, cz) = (lx.clamp(-hx, hx), lz.clamp(-hz, hz));
            let (dx, dz) = (lx - cx, lz - cz);
            let d = (dx * dx + dz * dz).sqrt();
            let (nx, nz) = if d > 1e-5 {
                if d >= radius {
                    continue;
                }
                (cx + dx / d * radius, cz + dz / d * radius)
            } else if hx - lx.abs() < hz - lz.abs() {
                // Inside: out through the nearest side.
                (lx.signum() * (hx + radius), lz)
            } else {
                (lx, lz.signum() * (hz + radius))
            };
            let moved = m.transform_point3(Vec3::new(nx / sx, local.y, nz / sz));
            at = Vec3::new(moved.x, at.y, moved.z);
        }
        at
    }
}

/// `Spin` and `Bob` run in `sim`'s frames.
pub fn add_systems(sim: &mut Sim) {
    sim.add_update((spin, bob));
}
