//! Drawing a world with `ae_gpu3d`. Each component below is drawn by
//! [`draw_world`] where the entity's [`GlobalTransform`] puts it:
//!
//! - [`MeshDraw`]: a mesh in a material;
//! - [`ModelDraw`]: a model (glTF or built), posed by an [`Animator`] if
//!   it has one, whose clip events arrive as [`AnimationEvent`] messages;
//! - [`AsciiSpriteDraw`]: ASCII art, turned to the camera or placed;
//! - [`ParticleSource`]: a GPU particle system emitting from the entity;
//! - [`SpriteFieldDraw`]: a field of glyph sprites (grass) in world space;
//! - [`LightSource`]: a light carried by the entity;
//! - [`FieldPusher`]: pushes the ground field (grass, water) where it goes.
//!
//! [`Hidden`] hides an entity and everything under it. With a
//! [`SpriteBudgetRes`], the fields and particle systems in view share a
//! fixed number of sprites a frame.

use std::sync::Arc;

use ae_asset::{FiredEvent, Model, Player};
use ae_gpu3d::{
    AsciiSprite, Budgeted, Facing, FieldPush, Gpu3D, GpuModel, MeshId, ParticleEmitter, Particles, SpriteBudget,
    SpriteField, SpriteStyle,
};
use ae_raster::glam::{Mat4, Vec2, Vec3};
use ae_raster::{Light, Material, SurfaceGlyphs};
use bevy_ecs::prelude::*;

use crate::ground::TerrainPatch;
use crate::{GlobalTransform, Time, Transform};

/// A mesh drawn at the entity, in a material.
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[require(Transform)]
pub struct MeshDraw {
    /// The mesh.
    pub mesh: MeshId,
    /// How it looks.
    pub material: Material,
}

/// The first mesh uploaded, plain (what an editor adds before a mesh is chosen).
impl Default for MeshDraw {
    fn default() -> Self {
        Self { mesh: MeshId::from_index(0), material: Material::default() }
    }
}

impl MeshDraw {
    /// `mesh` in `material`.
    pub fn new(mesh: MeshId, material: Material) -> Self {
        Self { mesh, material }
    }
}

/// A light carried by the entity: a point light sits at the entity
/// (its `pos` is an offset in the entity's frame), a directional one
/// turns with it (its `dir` is in the entity's frame).
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[require(Transform)]
pub struct LightSource(pub Light);

/// A warm point light reaching 6 m.
impl Default for LightSource {
    fn default() -> Self {
        Self(Light::Point { pos: Vec3::ZERO, color: Vec3::new(1.0, 0.85, 0.6), range: 6.0 })
    }
}

/// The air of a scene, saved with it: the light everywhere, the colour
/// behind everything, and fog. An editor sets it like any component; the
/// game gives it to its renderer ([`Environment::apply`], before
/// `begin`). The first one in the world counts ([`Environment::of`]).
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Environment {
    /// Light that reaches everywhere.
    pub ambient: Vec3,
    /// The colour behind everything.
    pub background: Vec3,
    /// Distance fog (`None` = clear air).
    pub fog: Option<ae_raster::Fog>,
}

impl Default for Environment {
    /// A dim blue night.
    fn default() -> Self {
        Self { ambient: Vec3::new(0.1, 0.11, 0.16), background: Vec3::new(0.01, 0.012, 0.03), fog: None }
    }
}

impl Environment {
    /// The world's environment (the first one), if it has one.
    pub fn of(world: &mut World) -> Option<Environment> {
        world.query::<&Environment>().iter(world).next().copied()
    }

    /// Sets `g`'s ambient light and fog; begin the frame with the
    /// background: `g.begin(env.background)`.
    pub fn apply(&self, g: &mut Gpu3D) {
        g.ambient = self.ambient;
        g.fog = self.fog;
    }
}

/// A model drawn at the entity: at rest, or posed by the entity's
/// [`Animator`]. `glyphs` replaces every material's surface glyphs (the
/// glyph look on a whole character).
#[derive(Component, Clone, Debug)]
#[require(Transform)]
pub struct ModelDraw {
    /// The model's meshes on the GPU.
    pub gpu: GpuModel,
    /// The model (nodes, skins, clips).
    pub model: Arc<Model>,
    /// Surface glyphs over every material (`None`: the materials' own).
    pub glyphs: Option<SurfaceGlyphs>,
    /// A character: drawn with `Material::figure` (a silhouette with pale
    /// letters and a ring in letters).
    pub figure: bool,
}

impl ModelDraw {
    /// The model at rest, its own materials.
    pub fn new(gpu: GpuModel, model: Arc<Model>) -> Self {
        Self { gpu, model, glyphs: None, figure: false }
    }

    /// The same, these glyphs over every material.
    pub fn with_glyphs(self, glyphs: SurfaceGlyphs) -> Self {
        Self { glyphs: Some(glyphs), ..self }
    }

    /// Mark it a character (see [`ModelDraw::figure`]).
    pub fn figure(self) -> Self {
        Self { figure: true, ..self }
    }
}

/// Plays the clips of the entity's [`ModelDraw`] (see [`animate`]):
/// `speed` scales the game time it advances by. With root motion the
/// entity's `Transform` moves by the clip's steps.
#[derive(Component, Clone, Debug)]
pub struct Animator {
    /// What plays: clips, layers, fades.
    pub player: Player,
    /// Game time multiplier (1 = as is).
    pub speed: f32,
}

impl Animator {
    /// Plays `player` at speed 1.
    pub fn new(player: Player) -> Self {
        Self { player, speed: 1.0 }
    }
}

/// A clip event an [`Animator`] played past (a footstep, a sword's
/// swing), with where its node was in the world.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct AnimationEvent {
    /// Whose animation.
    pub entity: Entity,
    /// The event.
    pub event: FiredEvent,
    /// The event node's world position (the foot that landed), if it has
    /// a node.
    pub at: Option<Vec3>,
}

/// Advance every [`Animator`] by the frame's game time: poses for
/// drawing, root motion into the `Transform`, events as
/// [`AnimationEvent`] messages. `Sim::add_animation` adds it.
pub fn animate(
    time: Res<Time>,
    mut q: Query<(Entity, &ModelDraw, &mut Animator, &mut Transform, &GlobalTransform)>,
    mut events: MessageWriter<AnimationEvent>,
) {
    for (e, draw, mut anim, mut t, global) in &mut q {
        let dt = time.delta() * anim.speed;
        let step = anim.player.update(&draw.model, dt);
        if step.motion != Vec3::ZERO {
            let by = t.rotation * (t.scale * step.motion);
            t.translation += by;
        }
        if step.events.is_empty() {
            continue;
        }
        let world =
            step.events.iter().any(|ev| ev.node.is_some()).then(|| anim.player.pose(&draw.model).world(&draw.model));
        for ev in step.events {
            let at = ev.node.zip(world.as_ref()).map(|(n, w)| global.transform_point(w[n].w_axis.truncate()));
            events.write(AnimationEvent { entity: e, event: ev, at });
        }
    }
}

/// ASCII art (from [`Gpu3D::upload_ascii`]) drawn at the entity,
/// `height` tall: turned to the camera by `facing`, or with `facing`
/// `None` placed by the entity's own orientation (its -Z faces the
/// viewer side, +X is the art's right). Frames play at `fps`, in
/// `sequence` order if given, or each its own time (`times`; see
/// [`AsciiSpriteDraw::playing`] for an `.aeg` animation's tag).
#[derive(Component, Clone, Debug)]
#[require(Transform)]
pub struct AsciiSpriteDraw {
    /// The art on the GPU.
    pub sprite: Arc<AsciiSprite>,
    /// Its height in world units (the width follows).
    pub height: f32,
    /// How it turns to the camera (`None`: placed).
    pub facing: Option<Facing>,
    /// Frames a second.
    pub fps: f32,
    /// The frames in play order (empty: each in turn).
    pub sequence: Vec<usize>,
    /// Each step of `sequence`'s time (s), when they differ (empty: `1 / fps`).
    pub times: Vec<f32>,
    /// How it is lit.
    pub material: Material,
}

impl AsciiSpriteDraw {
    /// Turned upright to the camera, one frame.
    pub fn new(sprite: Arc<AsciiSprite>, height: f32) -> Self {
        Self {
            sprite,
            height,
            facing: Some(Facing::Upright),
            fps: 0.0,
            sequence: Vec::new(),
            times: Vec::new(),
            material: Material::default(),
        }
    }

    /// Plays `tag` of `anim` (the animation the sprite was uploaded from:
    /// `upload_ascii` of its frames' grids), each frame its own time, a
    /// ping-pong's way back included. An unknown tag plays every frame.
    pub fn playing(self, anim: &ae_core::Animation, tag: &str) -> Self {
        let last = anim.frames.len().saturating_sub(1);
        let (from, to, pingpong) = anim.tag(tag).map_or((0, last, false), |t| {
            (t.from.min(last), t.to.min(last), t.playback == ae_core::Playback::PingPong)
        });
        let mut sequence: Vec<usize> = (from..=to.max(from)).collect();
        if pingpong && to > from + 1 {
            sequence.extend((from + 1..to).rev());
        }
        let times = sequence.iter().map(|&i| anim.frames[i].duration.max(1e-3)).collect();
        Self { fps: 10.0, sequence, times, ..self }
    }

    /// The same, playing `sequence` at `fps`.
    pub fn animated(self, fps: f32, sequence: &[usize]) -> Self {
        Self { fps, sequence: sequence.to_vec(), ..self }
    }

    /// The same, placed by the entity instead of facing the camera.
    pub fn placed(self) -> Self {
        Self { facing: None, ..self }
    }

    /// The same, in `material`.
    pub fn material(self, material: Material) -> Self {
        Self { material, ..self }
    }

    /// The frame shown at `time` seconds.
    pub fn frame_at(&self, time: f32) -> usize {
        if self.sequence.is_empty() {
            return self.sprite.frame_at(time, self.fps);
        }
        if self.times.len() == self.sequence.len() {
            let mut t = time.max(0.0) % self.times.iter().sum::<f32>().max(1e-3);
            for (k, d) in self.times.iter().enumerate() {
                if t < *d {
                    return self.sequence[k];
                }
                t -= d;
            }
            return *self.sequence.last().unwrap_or(&0);
        }
        let k = (time * self.fps).max(0.0) as usize % self.sequence.len();
        self.sequence[k]
    }
}

/// A GPU particle system (from [`Gpu3D::add_particles`]) emitting from
/// the entity: the emitter's `pos` is an offset and its `dir` a
/// direction in the entity's frame. [`ParticleSource::burst`] fires
/// every particle at the next draw.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(Transform)]
pub struct ParticleSource {
    /// The system on the GPU.
    pub system: Particles,
    /// How it emits (`pos` relative to the entity).
    pub emitter: ParticleEmitter,
    /// How particles look.
    pub style: SpriteStyle,
    burst: bool,
}

impl ParticleSource {
    /// Make the system on the GPU (`emitter.pos` relative to the entity).
    pub fn add(g: &mut Gpu3D, emitter: ParticleEmitter, style: SpriteStyle) -> Self {
        Self { system: g.add_particles(&emitter), emitter, style, burst: false }
    }

    /// Fires every particle at the next draw.
    pub fn burst(&mut self) {
        self.burst = true;
    }
}

/// A field of glyph sprites (from [`Gpu3D::upload_sprite_field`]): the
/// sprites keep their world positions (the entity places nothing; it
/// can hide them).
#[derive(Component, Clone, Debug)]
#[require(Transform)]
pub struct SpriteFieldDraw {
    /// The sprites on the GPU.
    pub field: Arc<SpriteField>,
    /// How they look and move.
    pub style: SpriteStyle,
}

/// One [`SpriteBudget`] for the world: [`draw_world`] shares it between
/// every visible [`SpriteFieldDraw`] and [`ParticleSource`] whose style
/// has a level of detail ([`SpriteStyle::lod`], the shape of its share:
/// full up to `full`, thinning with the square of the distance, none
/// past `far`). Those without one are drawn whole, outside the budget.
/// [`BudgetWeight`] sets an entity's weight (default 1).
#[derive(Resource, Clone, Debug)]
pub struct SpriteBudgetRes {
    /// The budget (its `total` can change any frame; the share eases).
    pub budget: SpriteBudget,
    last: Option<f32>,
}

impl SpriteBudgetRes {
    /// A budget of `total` sprites a frame.
    pub fn new(total: u32) -> Self {
        Self { budget: SpriteBudget::new(total), last: None }
    }
}

/// How much a field's or particle system's share of the
/// [`SpriteBudgetRes`] counts (2 = twice the density of weight 1 at the
/// same distance; flowers and fire over plain grass).
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BudgetWeight(pub f32);

/// Pushes the ground field (`Gpu3D::field`: grass, water, soft ground)
/// where the entity is, every frame: the push's `at` is an xz offset in
/// the entity's frame.
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[require(Transform)]
pub struct FieldPusher(pub FieldPush);

/// Not drawn, nor anything under it (its children, theirs…); its lights
/// are off.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Hidden;

/// What [`draw_world`] queued.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldDraws {
    /// Mesh draws.
    pub meshes: usize,
    /// Model draws.
    pub models: usize,
    /// ASCII sprite draws.
    pub ascii: usize,
    /// Particle systems.
    pub particles: usize,
    /// Sprite fields.
    pub fields: usize,
    /// Sprites the budget planned (0 without a [`SpriteBudgetRes`]).
    pub budgeted: u32,
    /// Lights.
    pub lights: usize,
    /// Field pushes.
    pub pushes: usize,
}

/// Queue everything visible into `g` (see the [module](self)), and add
/// every visible [`LightSource`] to `g.lights` (after what's there: set
/// the scene's own lights first). Meshes with the same mesh and material
/// go in one instanced draw. Call between `g.begin` and rendering, after
/// the world's transforms are propagated (`Sim::frame` does it), with
/// `g.camera` and `g.time` set (sprites turn to the camera, frames and
/// particles go by the time).
pub fn draw_world(world: &mut World, g: &mut Gpu3D) -> WorldDraws {
    let _s = ae_profile::span("draw_world");
    let patches = {
        let _s = ae_profile::span("terrain patches");
        mesh_patches(world, g)
    };
    let walk = ae_profile::span("visible");
    let mut visible = Vec::new();
    let mut roots = world.query_filtered::<Entity, (With<Transform>, Without<ChildOf>, Without<Hidden>)>();
    let mut stack: Vec<Entity> = roots.iter(world).collect();
    let mut nodes = world.query_filtered::<(Entity, Option<&Children>), Without<Hidden>>();
    while let Some(e) = stack.pop() {
        let Ok((e, children)) = nodes.get(world, e) else { continue };
        visible.push(e);
        if let Some(children) = children {
            stack.extend(children.iter());
        }
    }

    drop(walk);
    let gather = ae_profile::span("gather");
    let mut out = WorldDraws::default();
    // Kept between frames: the lists keep their memory.
    let mut groups = world.remove_resource::<DrawGroups>().unwrap_or_default();
    groups.begin();
    // Everything an entity may draw, in one lookup per entity (the query
    // kept between frames).
    let mut parts = groups.parts.take().unwrap_or_else(|| world.query::<Drawn>());
    // Fields and particles are drawn after the budget's plan, below.
    let mut fields: Vec<(Arc<SpriteField>, SpriteStyle, f32)> = Vec::new();
    for &e in &visible {
        let Ok((global, patch, mesh_draw, model_draw, animator, ascii, field, pusher, light, weight)) =
            parts.get(world, e)
        else {
            continue;
        };
        if let (Some(p), Some(&mesh)) = (patch, patches.get(&e)) {
            groups.add(mesh, &p.material, global.0);
            out.meshes += 1;
        }
        if let Some(d) = mesh_draw {
            groups.add(d.mesh, &d.material, global.0);
            out.meshes += 1;
        }
        if let Some(d) = model_draw {
            let restyle = |m: &Material| Material { glyphs: d.glyphs.or(m.glyphs), figure: d.figure || m.figure, ..*m };
            match animator {
                Some(a) => {
                    let pose = a.player.pose(&d.model);
                    g.draw_model_posed(&d.gpu, &d.model, &pose, global.0, restyle);
                }
                None => g.draw_model_with(&d.gpu, global.0, restyle),
            }
            out.models += 1;
        }
        if let Some(d) = ascii {
            let at = global.translation();
            let frame = d.frame_at(g.time);
            let place = match d.facing {
                Some(facing) => d.sprite.billboard(&g.camera, at, d.height, facing),
                None => d.sprite.placed(
                    at,
                    -global.transform_vector(Vec3::NEG_Z),
                    global.transform_vector(Vec3::X),
                    d.height,
                ),
            };
            g.draw_ascii(&d.sprite, frame, place, &d.material);
            out.ascii += 1;
        }
        if let Some(d) = field {
            fields.push((d.field.clone(), d.style, weight.map_or(1.0, |w| w.0)));
        }
        if let Some(FieldPusher(push)) = pusher {
            let at = global.transform_point(Vec3::new(push.at.x, 0.0, push.at.y));
            g.push_field(FieldPush { at: Vec2::new(at.x, at.z), ..*push });
            out.pushes += 1;
        }
        if let Some(LightSource(light)) = light {
            g.lights.push(match *light {
                Light::Point { pos, color, range } => Light::Point { pos: global.transform_point(pos), color, range },
                Light::Directional { dir, color } => {
                    Light::Directional { dir: global.transform_vector(dir).normalize_or(dir), color }
                }
            });
            out.lights += 1;
        }
    }
    drop(gather);
    groups.parts = Some(parts);
    // Particles last: bursts are consumed (a mutable borrow per entity).
    let mut systems: Vec<(Particles, SpriteStyle, f32)> = Vec::new();
    for &e in &visible {
        let Some(global) = world.get::<GlobalTransform>(e).copied() else { continue };
        let weight = world.get::<BudgetWeight>(e).map_or(1.0, |w| w.0);
        let Some(mut src) = world.get_mut::<ParticleSource>(e) else { continue };
        let mut emitter = src.emitter;
        emitter.pos = global.transform_point(emitter.pos);
        emitter.dir = global.transform_vector(emitter.dir).normalize_or(emitter.dir);
        g.set_particles(src.system, &emitter);
        if std::mem::take(&mut src.burst) {
            g.burst_particles(src.system);
        }
        systems.push((src.system, src.style, weight));
    }
    if let Some(mut res) = world.get_resource_mut::<SpriteBudgetRes>() {
        let res = &mut *res;
        let dt = res.last.map_or(0.0, |l| (g.time - l).clamp(0.0, 0.25));
        res.last = Some(g.time);
        let mut plan: Vec<(Budgeted, ae_gpu3d::SpriteLod, f32)> = Vec::new();
        let mut whose = Vec::new();
        for (k, (f, s, w)) in fields.iter().enumerate() {
            if let Some(lod) = s.lod {
                plan.push((Budgeted::Field(f), lod, *w));
                whose.push((true, k));
            }
        }
        for (k, (p, s, w)) in systems.iter().enumerate() {
            if let Some(lod) = s.lod {
                plan.push((Budgeted::Particles(*p), lod, *w));
                whose.push((false, k));
            }
        }
        if !plan.is_empty() {
            let lods = g.plan_sprite_budget(&mut res.budget, &plan, dt);
            out.budgeted = res.budget.planned();
            drop(plan);
            for ((field, k), lod) in whose.into_iter().zip(lods) {
                if field { fields[k].1.lod = Some(lod) } else { systems[k].1.lod = Some(lod) }
            }
        }
    }
    for (f, style, _) in &fields {
        g.draw_sprite_field(f, style);
        out.fields += 1;
    }
    for (p, style, _) in &systems {
        g.draw_particles(*p, style);
        out.particles += 1;
    }
    let _s = ae_profile::span("instanced");
    for (mesh, material, at) in &groups.list[..groups.used] {
        g.draw_instanced(*mesh, at, material);
    }
    world.insert_resource(groups);
    out
}

/// What `draw_world` reads of a visible entity.
type Drawn = (
    &'static GlobalTransform,
    Option<&'static TerrainPatch>,
    Option<&'static MeshDraw>,
    Option<&'static ModelDraw>,
    Option<&'static Animator>,
    Option<&'static AsciiSpriteDraw>,
    Option<&'static SpriteFieldDraw>,
    Option<&'static FieldPusher>,
    Option<&'static LightSource>,
    Option<&'static BudgetWeight>,
);

/// `draw_world`'s instances by (mesh, material), in first-seen order.
#[derive(Resource, Default)]
struct DrawGroups {
    parts: Option<QueryState<Drawn>>,
    /// The groups; the first `used` are this frame's, the rest keep their
    /// memory for later frames.
    list: Vec<(MeshId, Material, Vec<Mat4>)>,
    used: usize,
    /// The groups of each mesh (materials are compared only among those).
    by_mesh: std::collections::HashMap<MeshId, Vec<usize>>,
}

impl DrawGroups {
    fn begin(&mut self) {
        self.used = 0;
        self.by_mesh.values_mut().for_each(Vec::clear);
        // (Meshes not drawn lately: let their entries go.)
        if self.by_mesh.len() > 4 * self.list.len().max(64) {
            self.by_mesh.clear();
        }
    }

    fn add(&mut self, mesh: MeshId, material: &Material, at: Mat4) {
        let ids = self.by_mesh.entry(mesh).or_default();
        if let Some(&k) = ids.iter().find(|&&k| self.list[k].1 == *material) {
            self.list[k].2.push(at);
            return;
        }
        let k = self.used;
        self.used += 1;
        if k == self.list.len() {
            self.list.push((mesh, *material, Vec::new()));
        }
        let group = &mut self.list[k];
        (group.0, group.1) = (mesh, *material);
        group.2.clear();
        group.2.push(at);
        ids.push(k);
    }
}

/// The meshes of the world's [`TerrainPatch`]es, made again when one
/// changes (its heights, paint or place) and freed when it goes.
#[derive(Resource, Default)]
struct PatchMeshes(std::collections::HashMap<Entity, (MeshId, u64)>);

fn mesh_patches(world: &mut World, g: &mut Gpu3D) -> std::collections::HashMap<Entity, MeshId> {
    use std::hash::{Hash, Hasher};
    let mut q = world.query::<(Entity, &TerrainPatch, Option<&GlobalTransform>)>();
    let patches: Vec<(Entity, u64, Vec3)> = q
        .iter(world)
        .map(|(e, p, global)| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            p.size.to_bits().hash(&mut h);
            p.resolution.hash(&mut h);
            p.heights.iter().for_each(|x| x.to_bits().hash(&mut h));
            p.paint.hash(&mut h);
            let at = global.map_or(Vec3::ZERO, |g| g.translation());
            at.to_array().map(f32::to_bits).hash(&mut h);
            p.ground.hash(&mut h);
            (e, h.finish(), at)
        })
        .collect();
    if patches.is_empty() && !world.contains_resource::<PatchMeshes>() {
        return Default::default();
    }
    let mut known = world.remove_resource::<PatchMeshes>().unwrap_or_default();
    let mut out = std::collections::HashMap::new();
    for &(e, hash, at) in &patches {
        let p = world.get::<TerrainPatch>(e).expect("listed");
        match known.0.get_mut(&e) {
            Some((mesh, h)) if *h == hash => {
                out.insert(e, *mesh);
                continue;
            }
            Some((mesh, h)) => {
                g.update_mesh(*mesh, &p.mesh());
                *h = hash;
                out.insert(e, *mesh);
            }
            None => {
                let mesh = g.upload(&p.mesh());
                known.0.insert(e, (mesh, hash));
                out.insert(e, mesh);
            }
        }
        if p.ground {
            world.insert_resource(crate::ground::Terrain::new(p.heightmap(at)));
        }
    }
    known.0.retain(|e, (mesh, _)| {
        let keep = out.contains_key(e);
        if !keep {
            g.free_mesh(*mesh);
        }
        keep
    });
    world.insert_resource(known);
    out
}
