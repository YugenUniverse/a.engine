//! a.engine physics: rigid bodies, colliders, triggers, ray and sphere
//! casts and a character controller for an [`ae_world`] world, through
//! [`rapier3d`].
//!
//! Physics is components on entities, stepped in the world's fixed
//! schedule ([`add_physics`]):
//!
//! - a [`Collider`] alone is fixed scenery (a wall, a boulder, the ground:
//!   [`Collider::terrain`]);
//! - with a [`Body`] it moves: `Dynamic` bodies fall, tumble and are
//!   pushed (their `Transform` is written back each step; set it to move
//!   one somewhere new), `Kinematic`
//!   ones follow their `Transform` (a lift, a swinging door) and push the
//!   dynamic ones;
//! - a sensor collider ([`Collider::sensor`]) is a trigger: it reports
//!   [`Contact`] messages and stops nothing;
//! - a [`CharacterController`] walks: give it a [`CharacterMove`] each
//!   step (the wanted velocity over the ground, and jumps); it climbs
//!   slopes up to its limit, steps over small ledges, stays snapped to the
//!   ground going down, slides along walls and shoves dynamic bodies. Its
//!   `Transform` is its feet.
//!
//! - a [`Joint`] (an entity of its own) joins a body to another or to the
//!   world: fixed, ball, hinge, slider (with limits and motors), rope,
//!   spring;
//! - a [`Planar`] body or character stays in its plane, turning only about
//!   z: 2D physics in the same world ([`Collider::rect`],
//!   [`Collider::circle`], [`Collider::polygon`]).
//!
//! The [`Physics`] resource answers queries: [`Physics::ray`],
//! [`Physics::sphere_cast`] (a follow camera kept out of walls), and
//! gives bodies impulses and velocities.
//!
//! Bodies and characters are root entities (no parent): their
//! `Transform` is in the world. Colliders without a body may be children
//! (a wall of a building), placed where their world transform puts them.
//! Shapes take the entity's scale when they are made.
//!
//! ```
//! use ae_physics::*;
//! use ae_world::glam::Vec3;
//! use ae_world::prelude::*;
//!
//! let mut sim = Sim::new();
//! add_physics(&mut sim);
//! // A floor, and a crate dropped a metre above it.
//! sim.world.spawn((Transform::from_xyz(0.0, -0.5, 0.0), Collider::cuboid(Vec3::new(10.0, 0.5, 10.0))));
//! let cube = sim.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), Body::Dynamic, Collider::cuboid(Vec3::splat(0.25)))).id();
//! for _ in 0..120 {
//!     sim.frame(1.0 / 60.0);
//! }
//! let y = sim.world.get::<Transform>(cube).unwrap().translation.y;
//! assert!((y - 0.25).abs() < 0.02, "resting on the floor: {y}");
//! ```

#![warn(missing_docs)]

use std::collections::HashMap;
use std::sync::Mutex;

use ae_raster::glam::{Quat, Vec3};
use ae_raster::{HeightField, Heightmap, Mesh};
use ae_world::bevy_ecs::message::Message;
use ae_world::prelude::*;
use ae_world::world_transform;
use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::prelude as rp;

pub use rapier3d;

mod joints;
pub use joints::{Anchor, Joint, JointKind, Motor, Planar};

// rapier works in its own glam (a different version from the engine's):
// the same layout, converted field by field at the boundary.
fn to_r(v: Vec3) -> rp::Vector {
    rp::Vector::new(v.x, v.y, v.z)
}

fn from_r(v: rp::Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn to_rq(q: Quat) -> rp::Rotation {
    rp::Rotation::from_xyzw(q.x, q.y, q.z, q.w)
}

fn from_rq(q: rp::Rotation) -> Quat {
    Quat::from_xyzw(q.x, q.y, q.z, q.w)
}

/// The gap a character keeps to what it touches: its capsule floats this
/// high over its feet, so feet on the ground is a valid start.
const SKIN: f32 = 0.02;

fn pose(at: Vec3, rot: Quat) -> rp::Pose {
    rp::Pose::from_parts(to_r(at), to_rq(rot))
}

/// How a body moves.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// Falls, collides, is pushed; the physics writes its `Transform`.
    Dynamic,
    /// Follows its `Transform` (set by the game) and pushes dynamic
    /// bodies out of its way; nothing pushes it.
    Kinematic,
    /// Never moves (the same as a collider without a body).
    Fixed,
}

/// Half the depth of the flat 2D shapes ([`Collider::rect`],
/// [`Collider::polygon`]), in z.
pub const PLANAR_DEPTH: f32 = 0.5;

/// A collision shape, in the entity's own space (before its scale).
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A ball of this radius.
    Ball(f32),
    /// Half extents.
    Cuboid(Vec3),
    /// Upright: `half_height` of the straight part, then the round ends.
    Capsule {
        /// Half the straight part's height.
        half_height: f32,
        /// The radius.
        radius: f32,
    },
    /// Upright.
    Cylinder {
        /// Half its height.
        half_height: f32,
        /// The radius.
        radius: f32,
    },
    /// The smallest convex shape around the points (rocks, barrels).
    ConvexHull(Vec<Vec3>),
    /// Triangles as they are (buildings, static props; best not on
    /// dynamic bodies).
    TriMesh {
        /// The corners.
        vertices: Vec<Vec3>,
        /// Three corners a triangle.
        indices: Vec<[u32; 3]>,
    },
    /// Ground heights on a square grid: `heights` row-major, z rows of x
    /// samples (as [`Heightmap`]), `resolution` samples a side spanning
    /// `size`, centred on the shape's origin.
    HeightField {
        /// The heights, row-major.
        heights: Vec<f32>,
        /// Samples a side.
        resolution: u32,
        /// The width it spans.
        size: f32,
    },
}

/// A collider: its shape and surface. On its own it is fixed scenery;
/// with a [`Body`] it is that body's shape.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Collider {
    /// Its shape.
    pub shape: Shape,
    /// Where the shape sits in the entity's space.
    pub offset: Vec3,
    /// How much it grips (0 = ice).
    pub friction: f32,
    /// Bounciness (0 = dead, 1 = bounces back as high).
    pub restitution: f32,
    /// Mass per cubic metre (water = 1000; wood ~600).
    pub density: f32,
    /// A trigger: reports [`Contact`]s, blocks nothing.
    pub sensor: bool,
}

impl Collider {
    /// A collider of `shape`, with wood-like defaults.
    pub fn new(shape: Shape) -> Self {
        Self { shape, offset: Vec3::ZERO, friction: 0.7, restitution: 0.0, density: 600.0, sensor: false }
    }

    /// A ball.
    pub fn ball(radius: f32) -> Self {
        Self::new(Shape::Ball(radius))
    }

    /// A box of these half sizes.
    pub fn cuboid(half: Vec3) -> Self {
        Self::new(Shape::Cuboid(half))
    }

    /// An upright capsule.
    pub fn capsule(half_height: f32, radius: f32) -> Self {
        Self::new(Shape::Capsule { half_height, radius })
    }

    /// An upright cylinder.
    pub fn cylinder(half_height: f32, radius: f32) -> Self {
        Self::new(Shape::Cylinder { half_height, radius })
    }

    /// The convex hull of a mesh's vertices (a rock, a barrel).
    pub fn hull(mesh: &Mesh) -> Self {
        Self::new(Shape::ConvexHull(mesh.vertices.iter().map(|v| v.pos).collect()))
    }

    /// A mesh's triangles as they are (fixed scenery: walls, buildings).
    pub fn mesh(mesh: &Mesh) -> Self {
        Self::new(Shape::TriMesh {
            vertices: mesh.vertices.iter().map(|v| v.pos).collect(),
            indices: mesh.indices.as_chunks::<3>().0.to_vec(),
        })
    }

    /// The ground of a heightmap, placed in the world where the heightmap
    /// is (spawn it with an identity `Transform`).
    pub fn terrain(map: &Heightmap) -> Self {
        let half = map.size / 2.0;
        Self {
            offset: Vec3::new(map.origin.x + half, 0.0, map.origin.y + half),
            ..Self::new(Shape::HeightField { heights: map.heights.clone(), resolution: map.resolution, size: map.size })
        }
    }

    /// A square of any height field (an endless procedural land), `size`
    /// across centred on `center` (x, z), sampled `resolution` times a side.
    pub fn terrain_of(field: &dyn HeightField, center: ae_raster::glam::Vec2, size: f32, resolution: u32) -> Self {
        Self::terrain(&Heightmap::from_fn(center, size, resolution, |x, z| field.height_at(x, z)))
    }

    /// A box for 2D (on a [`Planar`] body): `half` its half width and
    /// height, [`PLANAR_DEPTH`] deep.
    pub fn rect(half: ae_raster::glam::Vec2) -> Self {
        Self::cuboid(half.extend(PLANAR_DEPTH))
    }

    /// A circle for 2D (a ball: round from every side).
    pub fn circle(radius: f32) -> Self {
        Self::ball(radius)
    }

    /// A convex polygon for 2D (x, y points; the hull of them),
    /// [`PLANAR_DEPTH`] deep.
    pub fn polygon(points: &[ae_raster::glam::Vec2]) -> Self {
        let pts = points.iter().flat_map(|p| [p.extend(-PLANAR_DEPTH), p.extend(PLANAR_DEPTH)]).collect();
        Self::new(Shape::ConvexHull(pts))
    }

    /// The same, moved in the entity's space.
    pub fn offset(self, offset: Vec3) -> Self {
        Self { offset, ..self }
    }

    /// The same, with this friction.
    pub fn friction(self, friction: f32) -> Self {
        Self { friction, ..self }
    }

    /// The same, this bouncy.
    pub fn restitution(self, restitution: f32) -> Self {
        Self { restitution, ..self }
    }

    /// The same, this dense.
    pub fn density(self, density: f32) -> Self {
        Self { density, ..self }
    }

    /// A trigger.
    pub fn sensor(self) -> Self {
        Self { sensor: true, ..self }
    }

    /// Every size and point finite (a NaN reaching rapier breaks the
    /// whole world, not just this shape).
    fn finite(&self) -> bool {
        let all = |v: &[Vec3]| v.iter().all(|p| p.is_finite());
        self.offset.is_finite()
            && match &self.shape {
                Shape::Ball(r) => r.is_finite(),
                Shape::Cuboid(h) => h.is_finite(),
                Shape::Capsule { half_height, radius } | Shape::Cylinder { half_height, radius } => {
                    half_height.is_finite() && radius.is_finite()
                }
                Shape::ConvexHull(points) => all(points),
                Shape::TriMesh { vertices, .. } => all(vertices),
                Shape::HeightField { heights, size, .. } => size.is_finite() && heights.iter().all(|h| h.is_finite()),
            }
    }

    /// The rapier collider, its shape scaled by `scale` (`None` for a
    /// shape rapier can't take: not finite, a hull of too few points, a
    /// mesh indexing past its vertices).
    fn build(&self, scale: Vec3, entity: Entity) -> Option<rp::Collider> {
        if !self.finite() || !scale.is_finite() {
            return None;
        }
        let s = scale.abs();
        let m = s.max_element();
        let builder = match &self.shape {
            Shape::Ball(r) => rp::ColliderBuilder::ball(r * m),
            Shape::Cuboid(h) => rp::ColliderBuilder::cuboid(h.x * s.x, h.y * s.y, h.z * s.z),
            Shape::Capsule { half_height, radius } => {
                rp::ColliderBuilder::capsule_y(half_height * s.y, radius * s.x.max(s.z))
            }
            Shape::Cylinder { half_height, radius } => {
                rp::ColliderBuilder::cylinder(half_height * s.y, radius * s.x.max(s.z))
            }
            Shape::ConvexHull(points) => {
                let pts: Vec<rp::Vector> = points.iter().map(|p| to_r(*p * s)).collect();
                rp::ColliderBuilder::convex_hull(&pts)?
            }
            Shape::TriMesh { vertices, indices } => {
                // (parry indexes the vertices without checking.)
                if indices.is_empty() || indices.iter().flatten().any(|&i| i as usize >= vertices.len()) {
                    return None;
                }
                let pts: Vec<rp::Vector> = vertices.iter().map(|p| to_r(*p * s)).collect();
                rp::ColliderBuilder::trimesh(pts, indices.clone()).ok()?
            }
            Shape::HeightField { heights, resolution, size } => {
                let n = *resolution as usize;
                if n < 2 || heights.len() != n * n {
                    return None;
                }
                // rapier's grid: rows along z, columns along x, stored
                // column by column.
                let mut data = vec![0.0; n * n];
                for z in 0..n {
                    for x in 0..n {
                        data[z + x * n] = heights[z * n + x];
                    }
                }
                let grid = rapier3d::parry::utils::Array2::new(n, n, data);
                rp::ColliderBuilder::heightfield(grid, rp::Vector::new(size * s.x, s.y, size * s.z))
            }
        };
        let mut events = rp::ActiveEvents::empty();
        if self.sensor {
            events |= rp::ActiveEvents::COLLISION_EVENTS;
        }
        Some(
            builder
                .translation(to_r(self.offset * s))
                .friction(self.friction)
                .restitution(self.restitution)
                .density(self.density)
                .sensor(self.sensor)
                .active_events(events)
                // A trigger notices characters (kinematic) and scenery
                // that moves, not only dynamic bodies.
                .active_collision_types(if self.sensor {
                    rp::ActiveCollisionTypes::all()
                } else {
                    rp::ActiveCollisionTypes::default()
                })
                .user_data(entity.to_bits() as u128)
                .build(),
        )
    }
}

/// Two colliders started or stopped touching: a sensor's (a trigger
/// entered or left) or a body's with [`ReportContacts`].
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contact {
    /// One of the two.
    pub a: Entity,
    /// The other.
    pub b: Entity,
    /// Started touching (false: stopped).
    pub started: bool,
    /// One of them is a sensor.
    pub sensor: bool,
}

impl Contact {
    /// The other entity, if `e` is one of the two.
    pub fn other(&self, e: Entity) -> Option<Entity> {
        if self.a == e {
            Some(self.b)
        } else if self.b == e {
            Some(self.a)
        } else {
            None
        }
    }
}

/// Report this entity's solid collisions as [`Contact`]s too (sensors
/// always report).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ReportContacts;

/// What a collider is made of, for the sounds of steps and knocks on it
/// (`Surface::STONE`, or a game's own name). Untagged ground is the game's
/// to decide (grass here, a path there: by where it is).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Surface(pub &'static str);

impl Surface {
    /// Stone.
    pub const STONE: Surface = Surface("stone");
    /// Wood.
    pub const WOOD: Surface = Surface("wood");
    /// Metal.
    pub const METAL: Surface = Surface("metal");
    /// Dirt.
    pub const DIRT: Surface = Surface("dirt");
    /// Grass.
    pub const GRASS: Surface = Surface("grass");
    /// Water.
    pub const WATER: Surface = Surface("water");
}

/// What's underfoot at `at`: the first solid thing a short ray down from
/// just above meets (the entities in `skip` passed through: the walker
/// itself), and its [`Surface`] if it has one.
pub fn surface_under(world: &World, at: Vec3, skip: &[Entity]) -> Option<(Entity, Option<Surface>)> {
    let hit = world.resource::<Physics>().ray(at + Vec3::Y * 0.3, Vec3::NEG_Y, 0.8, skip)?;
    Some((hit.entity, world.get::<Surface>(hit.entity).copied()))
}

/// A walking character: a capsule `radius` wide and `height` tall, its
/// `Transform` at its feet. Moved by [`CharacterMove`] each step.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(CharacterMove, CharacterState)]
pub struct CharacterController {
    /// The capsule's radius (m).
    pub radius: f32,
    /// Its full height (m).
    pub height: f32,
    /// Steepest ground it walks up (radians from flat).
    pub max_slope: f32,
    /// Highest ledge it steps up on its own (stairs, a kerb, a root).
    pub step: f32,
    /// Stays on the ground going down slopes and off small drops this
    /// high (instead of flying off them).
    pub snap: f32,
    /// Downward acceleration (m/s², positive).
    pub gravity: f32,
    /// Upward speed of a jump (m/s).
    pub jump_speed: f32,
    /// Its mass when it shoves dynamic bodies (kg; 0 = it doesn't).
    pub mass: f32,
}

impl Default for CharacterController {
    fn default() -> Self {
        Self {
            radius: 0.3,
            height: 1.7,
            max_slope: 45f32.to_radians(),
            step: 0.3,
            snap: 0.3,
            gravity: 20.0,
            jump_speed: 6.5,
            mass: 70.0,
        }
    }
}

/// What a character wants this step (set by the game: input, AI).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterMove {
    /// Velocity over the ground (m/s; the y part is ignored).
    pub velocity: Vec3,
    /// Jump if on the ground (cleared once used).
    pub jump: bool,
    /// A shove on top of the walk (knockback, a gust, a blast; m/s): it
    /// carries the character on and dies away (`PUSH_DRAG` a second), its
    /// upward part lifts it off the ground at once. Add to it with
    /// [`CharacterMove::shove`].
    pub push: Vec3,
}

/// How fast a [`CharacterMove::push`] dies away (per second): a shove of
/// v m/s carries a character about v / 7 m.
pub const PUSH_DRAG: f32 = 7.0;

impl CharacterMove {
    /// Shove the character: `v` m/s more, dying away.
    pub fn shove(&mut self, v: Vec3) {
        self.push += v;
    }
}

/// How a character moved in the last step (read by the game: animation,
/// footsteps, landing).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterState {
    /// Standing on something.
    pub grounded: bool,
    /// Sliding down ground too steep to stand on.
    pub sliding: bool,
    /// Its velocity in the last step (m/s), falling included.
    pub velocity: Vec3,
    /// Upward speed it carries (jumping, falling).
    pub vertical: f32,
    /// It just landed this step, at this downward speed.
    pub landed: Option<f32>,
}

/// A ray or sweep that hit something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// What it hit.
    pub entity: Entity,
    /// Where.
    pub point: Vec3,
    /// The surface's outward normal there.
    pub normal: Vec3,
    /// Along the cast, from its start.
    pub distance: f32,
}

#[derive(Default)]
struct Events(Mutex<Vec<rp::CollisionEvent>>);

impl rp::EventHandler for Events {
    fn handle_collision_event(
        &self,
        _: &rp::RigidBodySet,
        _: &rp::ColliderSet,
        event: rp::CollisionEvent,
        _: Option<&rp::ContactPair>,
    ) {
        self.0.lock().unwrap().push(event);
    }

    fn handle_contact_force_event(
        &self,
        _: f32,
        _: &rp::RigidBodySet,
        _: &rp::ColliderSet,
        _: &rp::ContactPair,
        _: f32,
    ) {
    }

    fn handle_soft_body_tear_event(&self, _: &rp::SoftBodySet, _: &rp::SoftBodyTearEvent) {}
}

/// The physics world (a resource, added by [`add_physics`]): queries and
/// pushes.
#[derive(Resource)]
pub struct Physics {
    world: rp::PhysicsWorld,
    bodies: HashMap<Entity, rp::RigidBodyHandle>,
    /// Colliders without a body (fixed scenery).
    colliders: HashMap<Entity, rp::ColliderHandle>,
    /// Joints made, by their entity, and the fixed body standing for the
    /// world in joints to it.
    joints: HashMap<Entity, joints::Made>,
    ground: Option<rp::RigidBodyHandle>,
    events: Events,
    /// Colliders removed since the last step, by owner and whether a
    /// sensor: their "stopped" contacts arrive after they're gone.
    removed: HashMap<rp::ColliderHandle, (Entity, bool)>,
}

impl Default for Physics {
    fn default() -> Self {
        let mut world = rp::PhysicsWorld::new();
        world.gravity = rp::Vector::new(0.0, -9.81, 0.0);
        Self {
            world,
            bodies: HashMap::new(),
            colliders: HashMap::new(),
            joints: HashMap::new(),
            ground: None,
            events: Events::default(),
            removed: HashMap::new(),
        }
    }
}

/// `v` without the parts along a body's locked translation axes.
fn unlocked(b: &rp::RigidBody, v: Vec3) -> Vec3 {
    let l = b.locked_axes();
    let keep = |axis, x: f32| if l.contains(axis) { 0.0 } else { x };
    Vec3::new(
        keep(rp::LockedAxes::TRANSLATION_LOCKED_X, v.x),
        keep(rp::LockedAxes::TRANSLATION_LOCKED_Y, v.y),
        keep(rp::LockedAxes::TRANSLATION_LOCKED_Z, v.z),
    )
}

fn owner(c: &rp::Collider) -> Entity {
    Entity::from_bits(c.user_data as u64)
}

impl Physics {
    /// Gravity (m/s²; down is −y).
    pub fn gravity(&self) -> Vec3 {
        from_r(self.world.gravity)
    }

    /// Changes gravity.
    pub fn set_gravity(&mut self, g: Vec3) {
        self.world.gravity = to_r(g);
    }

    /// The physics world itself, for what this API doesn't cover (joints,
    /// forces, other queries). Entities are in each collider's
    /// `user_data` (`Entity::from_bits`).
    pub fn rapier(&mut self) -> &mut rp::PhysicsWorld {
        &mut self.world
    }

    /// Run `f` with a filter leaving out sensors and `skip`'s colliders.
    fn filtered<R>(&self, skip: &[Entity], f: impl FnOnce(rp::QueryFilter) -> R) -> R {
        let keep = |_: rp::ColliderHandle, c: &rp::Collider| !skip.contains(&owner(c));
        let mut filter = rp::QueryFilter::default().exclude_sensors();
        if !skip.is_empty() {
            filter = filter.predicate(&keep);
        }
        f(filter)
    }

    /// The first solid thing along a ray from `from` toward `dir`, within
    /// `max` (sensors and the entities in `skip` are not hit).
    pub fn ray(&self, from: Vec3, dir: Vec3, max: f32, skip: &[Entity]) -> Option<Hit> {
        let dir = dir.normalize_or_zero();
        if dir == Vec3::ZERO {
            return None;
        }
        let ray = rp::Ray::new(to_r(from), to_r(dir));
        let (h, hit) = self.filtered(skip, |f| self.world.cast_ray_and_get_normal(&ray, max, true, f))?;
        Some(Hit {
            entity: owner(&self.world.colliders[h]),
            point: from + dir * hit.time_of_impact,
            normal: from_r(hit.normal),
            distance: hit.time_of_impact,
        })
    }

    /// Every surface a ray crosses within `max`, in order: entering a solid
    /// (the normal faces back along the ray) and leaving it (the normal
    /// faces along it), so a ray down through a lintel meets its top, its
    /// underside, then the ground below. `fixed_only`: only scenery
    /// (colliders without a body or on fixed bodies), not what moves.
    pub fn ray_hits(&self, from: Vec3, dir: Vec3, max: f32, fixed_only: bool) -> Vec<Hit> {
        let dir = dir.normalize_or_zero();
        let mut out = Vec::new();
        if dir == Vec3::ZERO {
            return out;
        }
        let filter = if fixed_only { rp::QueryFilter::only_fixed() } else { rp::QueryFilter::default() };
        let filter = filter.exclude_sensors();
        const EPS: f32 = 1e-3;
        let mut gone = 0.0;
        while gone < max && out.len() < 64 {
            let ray = rp::Ray::new(to_r(from + dir * gone), to_r(dir));
            // Inside a solid here? (A solid cast stops at once.) Then the
            // next surface is its far side, whose normal parry turns back
            // toward the ray's start: turned outward again here.
            let inside = self.world.cast_ray(&ray, EPS, true, filter).is_some_and(|(_, t)| t <= 0.0);
            // Not solid: a ray starting inside a shape meets its far side.
            let Some((h, hit)) = self.world.cast_ray_and_get_normal(&ray, max - gone, false, filter) else { break };
            gone += hit.time_of_impact;
            let n = from_r(hit.normal);
            out.push(Hit {
                entity: owner(&self.world.colliders[h]),
                point: from + dir * gone,
                normal: if inside { -n } else { n },
                distance: gone,
            });
            gone += EPS;
        }
        out
    }

    /// The first solid thing a ball of `radius` meets moving from `from`
    /// toward `dir`, within `max` (a camera's way back from its subject).
    /// A ball that starts inside something and moves out of it is not
    /// stopped by it (a wide ball from a figure's chest touching the
    /// ground it stands on).
    pub fn sphere_cast(&self, from: Vec3, dir: Vec3, radius: f32, max: f32, skip: &[Entity]) -> Option<Hit> {
        let dir = dir.normalize_or_zero();
        if dir == Vec3::ZERO {
            return None;
        }
        let ball = rp::Ball::new(radius);
        let options = rapier3d::parry::query::details::ShapeCastOptions {
            max_time_of_impact: max,
            stop_at_penetration: false,
            ..Default::default()
        };
        let at = pose(from, Quat::IDENTITY);
        let (h, hit) = self.filtered(skip, |f| self.world.cast_shape(&at, to_r(dir), &ball, options, f))?;
        Some(Hit {
            entity: owner(&self.world.colliders[h]),
            point: from_r(hit.witness1),
            normal: from_r(hit.normal1),
            distance: hit.time_of_impact,
        })
    }

    /// The solid things overlapping a ball (an explosion, a melee swing).
    pub fn overlapping_ball(&self, at: Vec3, radius: f32, skip: &[Entity]) -> Vec<Entity> {
        let ball = rp::Ball::new(radius);
        let mut out: Vec<Entity> = self.filtered(skip, |f| {
            self.world
                .intersect_shape(pose(at, Quat::IDENTITY), &ball, f)
                .map(|(h, _)| owner(&self.world.colliders[h]))
                .collect()
        });
        out.dedup();
        out
    }

    /// Push a dynamic body (an impulse: kg·m/s at its centre).
    pub fn impulse(&mut self, e: Entity, impulse: Vec3) {
        if let Some(b) = self.bodies.get(&e).and_then(|h| self.world.bodies.get_mut(*h)) {
            // (Locked axes take no impulse: rapier's lock is the solver's.)
            b.apply_impulse(to_r(unlocked(b, impulse)), true);
        }
    }

    /// A body's velocity (m/s).
    pub fn velocity(&self, e: Entity) -> Option<Vec3> {
        self.bodies.get(&e).and_then(|h| self.world.bodies.get(*h)).map(|b| from_r(b.linvel()))
    }

    /// Set a body's velocity (m/s); a [`Planar`] one keeps to its plane.
    pub fn set_velocity(&mut self, e: Entity, v: Vec3) {
        if let Some(b) = self.bodies.get(&e).and_then(|h| self.world.bodies.get_mut(*h)) {
            let v = unlocked(b, v);
            b.set_linvel(to_r(v), true);
        }
    }

    /// A body's mass (kg).
    pub fn mass(&self, e: Entity) -> Option<f32> {
        self.bodies.get(&e).and_then(|h| self.world.bodies.get(*h)).map(|b| b.mass())
    }

    /// Bodies and fixed colliders in the world.
    pub fn len(&self) -> usize {
        self.bodies.len() + self.colliders.len()
    }

    /// No bodies or colliders.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn remove(&mut self, e: Entity) {
        let mut gone: Vec<rp::ColliderHandle> = self.colliders.remove(&e).into_iter().collect();
        let body = self.bodies.remove(&e);
        if let Some(b) = body.and_then(|h| self.world.bodies.get(h)) {
            gone.extend(b.colliders().iter().copied());
        }
        for &h in &gone {
            if let Some(c) = self.world.colliders.get(h) {
                self.removed.insert(h, (owner(c), c.is_sensor()));
            }
        }
        if let Some(h) = body {
            self.world.remove_body(h);
        } else if let Some(&h) = gone.first() {
            self.world.remove_collider(h);
        }
    }
}

/// Add physics to a sim: the [`Physics`] resource, [`Contact`] messages,
/// and the step in the fixed schedule (bodies made and removed, kinematic
/// bodies and characters moved, the world stepped, dynamic bodies' and
/// characters' transforms written back).
pub fn add_physics(sim: &mut Sim) {
    sim.world.init_resource::<Physics>();
    sim.add_message::<Contact>();
    sim.add_fixed((sync_bodies, move_characters, step, write_back).chain().in_set(PhysicsStep));
}

/// The physics step in the fixed schedule: systems that steer characters
/// (set their [`CharacterMove`]) run `.before(PhysicsStep)`; those that
/// read where things ended up, `.after(PhysicsStep)`.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PhysicsStep;

/// The world placement of `e` (its translation, rotation, scale).
fn placement(world: &World, e: Entity) -> (Vec3, Quat, Vec3) {
    let m = world_transform(world, e).unwrap_or_default();
    let (s, r, t) = m.to_scale_rotation_translation();
    (t, r, s)
}

/// Make bodies for what's new, drop what's gone, move kinematic bodies
/// and fixed colliders that were moved.
fn sync_bodies(world: &mut World) {
    world.resource_scope(|world, mut phys: Mut<Physics>| {
        // Gone: removed components or despawned entities.
        let known: Vec<Entity> = phys.bodies.keys().chain(phys.colliders.keys()).copied().collect();
        for e in known {
            let alive = world
                .get_entity(e)
                .is_ok_and(|r| r.contains::<Collider>() || r.contains::<Body>() || r.contains::<CharacterController>());
            if !alive {
                phys.remove(e);
            }
        }
        // New.
        let mut fresh = Vec::new();
        let mut q = world.query::<(Entity, Option<&Body>, Option<&Collider>, Option<&CharacterController>)>();
        for (e, body, col, ch) in q.iter(world) {
            if (body.is_some() || col.is_some() || ch.is_some())
                && !phys.bodies.contains_key(&e)
                && !phys.colliders.contains_key(&e)
            {
                let flags = (world.get::<ReportContacts>(e).is_some(), world.get::<Planar>(e).is_some());
                fresh.push((e, body.copied(), col.cloned(), ch.copied(), flags));
            }
        }
        let added = !fresh.is_empty();
        for (e, body, col, ch, (report, planar)) in fresh {
            let (at, rot, scale) = placement(world, e);
            // Not placed anywhere real (a NaN from bad maths): tried again
            // next step.
            if !at.is_finite() || !rot.is_finite() {
                continue;
            }
            let phys = &mut *phys;
            if let Some(ch) = ch {
                // A kinematic capsule the controller moves (dynamic bodies
                // feel it), standing on its feet.
                let half = (ch.height / 2.0 - ch.radius).max(0.0);
                let b = phys.world.insert_body(
                    rp::RigidBodyBuilder::kinematic_position_based().pose(pose(at, Quat::IDENTITY)).build(),
                );
                let c = Collider::capsule(half, ch.radius).offset(Vec3::Y * (ch.height / 2.0 + SKIN)).friction(0.0);
                if let Some(c) = c.build(Vec3::ONE, e) {
                    phys.world.insert_collider(c, Some(b));
                }
                phys.bodies.insert(e, b);
                continue;
            }
            let mut built = col.as_ref().and_then(|c| c.build(scale, e));
            if report && let Some(c) = built.as_mut() {
                c.set_active_events(c.active_events() | rp::ActiveEvents::COLLISION_EVENTS);
            }
            match body {
                Some(kind) => {
                    let mut b = match kind {
                        Body::Dynamic => rp::RigidBodyBuilder::dynamic(),
                        Body::Kinematic => rp::RigidBodyBuilder::kinematic_position_based(),
                        Body::Fixed => rp::RigidBodyBuilder::fixed(),
                    };
                    if planar {
                        b = b.locked_axes(
                            rp::LockedAxes::TRANSLATION_LOCKED_Z
                                | rp::LockedAxes::ROTATION_LOCKED_X
                                | rp::LockedAxes::ROTATION_LOCKED_Y,
                        );
                    }
                    let h = phys.world.insert_body(b.pose(pose(at, rot)).build());
                    if let Some(c) = built {
                        phys.world.insert_collider(c, Some(h));
                    }
                    phys.bodies.insert(e, h);
                }
                None => {
                    let Some(mut c) = built else { continue };
                    c.set_position(pose(at, rot) * *c.position());
                    let h = phys.world.insert_collider(c, None);
                    phys.colliders.insert(e, h);
                }
            }
        }
        // Queries (characters' moves, rays) see new colliders before the
        // next step. Contacts it finds (something spawned inside a
        // trigger) are sent with the step's.
        if added {
            let phys = &mut *phys;
            phys.world.detect_collisions(&(), &phys.events);
        }
        // Kinematic bodies follow their transforms.
        let mut q = world.query_filtered::<(Entity, &Body, &Transform), Changed<Transform>>();
        let moved: Vec<(Entity, Body, Transform)> = q.iter(world).map(|(e, b, t)| (e, *b, *t)).collect();
        for (e, kind, t) in moved {
            if !t.translation.is_finite() || !t.rotation.is_finite() {
                continue; // (kept where it was)
            }
            let Some(b) = phys.bodies.get(&e).copied().and_then(|h| phys.world.bodies.get_mut(h)) else { continue };
            match kind {
                Body::Kinematic => b.set_next_kinematic_position(pose(t.translation, t.rotation)),
                Body::Fixed => b.set_position(pose(t.translation, t.rotation), true),
                // Moved by the game (a respawn, a teleport), not by the
                // write-back, which leaves the two the same.
                Body::Dynamic => {
                    if from_r(b.translation()) != t.translation || from_rq(*b.rotation()) != t.rotation {
                        b.set_position(pose(t.translation, t.rotation), true);
                    }
                }
            }
        }
        phys.sync_joints(world);
    });
}

/// What moving a character reads and writes.
type CharacterParts<'a> =
    (Entity, &'a mut Transform, &'a CharacterController, &'a mut CharacterMove, &'a mut CharacterState, Has<Planar>);

/// Walk the characters: their wanted moves, gravity and jumps, through
/// the world (slopes, ledges, walls), shoving dynamic bodies.
fn move_characters(time: Res<Time>, mut phys: ResMut<Physics>, mut q: Query<CharacterParts>) {
    let dt = time.delta();
    if dt <= 0.0 {
        return;
    }
    let phys = &mut *phys;
    for (e, mut t, ch, mut want, mut state, planar) in &mut q {
        let Some(&h) = phys.bodies.get(&e) else { continue };
        let ctl = KinematicCharacterController {
            up: rp::Vector::Y,
            offset: CharacterLength::Absolute(SKIN),
            slide: true,
            autostep: (ch.step > 0.0).then_some(CharacterAutostep {
                max_height: CharacterLength::Absolute(ch.step),
                min_width: CharacterLength::Absolute(ch.radius * 0.5),
                include_dynamic_bodies: false,
            }),
            max_slope_climb_angle: ch.max_slope,
            min_slope_slide_angle: ch.max_slope,
            snap_to_ground: (ch.snap > 0.0 && state.vertical <= 0.0).then_some(CharacterLength::Absolute(ch.snap)),
            ..Default::default()
        };
        // Gravity and jumps carry over between steps; on the ground a
        // small push down keeps it there.
        let mut vertical = state.vertical - ch.gravity * dt;
        if state.grounded && want.jump {
            vertical = ch.jump_speed;
        }
        want.jump = false;
        if want.push.y > 0.0 {
            vertical = vertical.max(want.push.y);
            want.push.y = 0.0;
        }
        let push = Vec3::new(want.push.x, 0.0, want.push.z);
        want.push = if push.length_squared() < 1e-4 { Vec3::ZERO } else { push * (-PUSH_DRAG * dt).exp() };
        let flat = Vec3::new(want.velocity.x, 0.0, want.velocity.z) + push;
        let desired = (flat + Vec3::Y * vertical) * dt;
        let half = (ch.height / 2.0 - ch.radius).max(0.0);
        let shape = rp::Capsule::new_y(half, ch.radius);
        let center = t.translation + Vec3::Y * (ch.height / 2.0 + SKIN);
        let mut hits = Vec::new();
        let moved = {
            let filter = rp::QueryFilter::default().exclude_rigid_body(h).exclude_sensors();
            let queries = phys.world.query_pipeline_with_filter(filter);
            ctl.move_shape(dt, &queries, &shape, &pose(center, Quat::IDENTITY), to_r(desired), |c| hits.push(c))
        };
        if ch.mass > 0.0 && !hits.is_empty() {
            let w = &mut phys.world;
            let filter = rp::QueryFilter::default().exclude_rigid_body(h).exclude_sensors();
            let mut queries = w.broad_phase.as_query_pipeline_mut(
                w.narrow_phase.query_dispatcher(),
                &mut w.bodies,
                &mut w.colliders,
                filter,
            );
            ctl.solve_character_collision_impulses(dt, &mut queries, &shape, ch.mass, &hits);
        }
        let mut step = from_r(moved.translation);
        if planar {
            step.z = 0.0;
        }
        let was_grounded = state.grounded;
        state.landed = (!was_grounded && moved.grounded).then_some(-state.vertical.min(0.0));
        if moved.grounded && vertical <= 0.0 {
            vertical = 0.0;
        } else if vertical > 0.0 && step.y < desired.y * 0.5 {
            // Hit its head.
            vertical = 0.0;
        }
        state.grounded = moved.grounded;
        state.sliding = moved.is_sliding_down_slope;
        state.vertical = vertical;
        state.velocity = step / dt;
        t.translation += step;
        if let Some(b) = phys.world.bodies.get_mut(h) {
            b.set_next_kinematic_position(pose(t.translation, Quat::IDENTITY));
        }
    }
}

/// Step the world and send its contacts.
fn step(time: Res<Time>, mut phys: ResMut<Physics>, mut contacts: MessageWriter<Contact>) {
    let dt = time.delta();
    if dt <= 0.0 {
        return;
    }
    let phys = &mut *phys;
    phys.world.integration_parameters.dt = dt;
    phys.world.step_with_events(&(), &phys.events);
    let events = std::mem::take(&mut *phys.events.0.lock().unwrap());
    for ev in events {
        let (a, b, started) = match ev {
            rp::CollisionEvent::Started(a, b, _) => (a, b, true),
            rp::CollisionEvent::Stopped(a, b, _) => (a, b, false),
        };
        // (A collider removed since keeps its owner for its last contacts.)
        let who = |h| match phys.world.colliders.get(h) {
            Some(c) => Some((owner(c), c.is_sensor())),
            None => phys.removed.get(&h).copied(),
        };
        let (Some((a, sa)), Some((b, sb))) = (who(a), who(b)) else { continue };
        contacts.write(Contact { a, b, started, sensor: sa || sb });
    }
    phys.removed.clear();
}

/// Dynamic bodies' places back into their transforms.
fn write_back(phys: Res<Physics>, mut q: Query<(Entity, &Body, &mut Transform)>) {
    for (e, kind, mut t) in &mut q {
        if *kind != Body::Dynamic {
            continue;
        }
        let Some(b) = phys.bodies.get(&e).and_then(|h| phys.world.bodies.get(*h)) else { continue };
        if b.is_sleeping() {
            continue;
        }
        let (at, rot) = (from_r(b.translation()), from_rq(*b.rotation()));
        if t.translation != at || t.rotation != rot {
            t.translation = at;
            t.rotation = rot;
        }
    }
}

#[cfg(test)]
mod tests;
