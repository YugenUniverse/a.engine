//! A world of entities (M6): a walker leads a cart round a windmill at
//! night, through grass that parts under the wheels and the walker's
//! feet. Everything is an entity drawn by `draw_world`: meshes, the
//! animated walker (its footsteps arrive as messages and kick up dust),
//! the lantern swinging from the cart with its flame and light, the
//! campfire with flames, embers and a flickering light, the ASCII cat by
//! the fire, fireflies, and the grass field itself.
//!
//! The land is terrain: rolling hills with the windmill on a rise, the
//! road graded flat across, a well dug into it, and four ground layers
//! (soil, dirt, rock, moss) that mix glyph by glyph. Things stand on it
//! with `OnGround`; the cart leans with the slope.
//!
//! The cart, its spoked wheels, the hook, the lantern and its flame are a
//! hierarchy (each placed relative to its parent); so are the windmill's
//! sails. Movement runs in fixed steps (60 Hz by default) and is drawn
//! between steps, so dropping the rate to 5 Hz still moves smoothly, until
//! interpolation is switched off.
//!
//!     cargo run --release --example caravan
//!
//! Mouse: drag to orbit, wheel to zoom. v: free camera (W A S D or arrows fly, E / Z up and
//! down, drag to look, wheel sets the speed; works while paused) · f: fixed rate (60 / 20 / 5 Hz) ·
//! i: interpolation (smoothing between steps) · [ ]: time scale · space: pause · .: one step while
//! paused · c: follow the cart · h: hide the lantern · g: grass · b: bloom
//! · o: fog · r: resolution (auto holds 60 fps / 100 / 75 / 50%) · p: save the scene as RON
//! (target/caravan.scene.ron) · l: reload it and the waymarker prefab after editing them · q: quit. The waymarkers come from
//! assets/prefabs/waymarker.ron, a hand-written prefab.
//!
//! Needs the GPU window; in a terminal it says so and quits.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use aengine::asset::{Humanoid, Play, Player};
use aengine::gpu3d::{
    Bloom, DynamicScale, EmitShape, FieldLayers, FieldPush, GlyphSprite, Gpu3D, GrassLayer, GroundField, MeshId,
    ParticleEmitter, SpriteLod, SpriteStyle, Wind,
};
use aengine::prelude::*;
use aengine::raster::glam::Vec4;
use aengine::raster::glam::{Quat, Vec2, Vec3};
use aengine::raster::{
    FlyCam, Fog, GlyphMapping, GlyphSetId, Heightmap, Light, Material, Mesh, Orbit, Shadow, Splat, SplatLayer,
    SurfaceGlyphs, Texture, Vertex, smooth_band,
};
use aengine::world::prelude::{
    AnimationEvent, Animator, AsciiSpriteDraw, BudgetWeight, ChildOf, Component, Entity, FieldPusher, GlobalTransform,
    Hidden, Interpolated, LightSource, MeshDraw, MessageReader, ModelDraw, ParticleSource, Query, Res, ResMut,
    Resource, Sim, SpriteBudgetRes, SpriteFieldDraw, Time, Transform, With, bevy_ecs, draw_world,
};
use aengine::world::prelude::{Children, IntoScheduleConfigs, OnGround, Terrain, Without, World};
use aengine::world::render::WorldDraws;
use aengine::world::serde::{Deserialize, Serialize};
use aengine::world::{Prefab, SceneRegistry};

const ROAD: f32 = 5.0;
/// The ground's radius; grass grows up to it.
const LAND: f32 = 13.5;
const BLADES: usize = 120_000;
const CAMP: Vec3 = Vec3::new(-2.1, 0.0, 1.9);
/// The well, on level ground at the foot of the windmill's rise.
const WELL: Vec3 = Vec3::new(-3.3, 0.0, -1.2);
/// The cart's size (its parts are modelled at 1).
const CART_SCALE: f32 = 1.5;
const WHEEL: f32 = 0.32;
const RATES: [f32; 3] = [60.0, 20.0, 5.0];
const SCALES: [f32; 5] = [0.25, 0.5, 1.0, 2.0, 4.0];
/// Render resolutions `r` steps through after auto.
const RESOLUTIONS: [f32; 3] = [1.0, 0.75, 0.5];
const CAT: [[&str; 4]; 3] = [
    [" /\\_/\\   ", "( o.o )  ", " > ^ <  )", "(_____)/ "],
    [" /\\_/\\   ", "( o.o )  ", " > ^ <   ", "(_____)__"],
    [" /\\_/\\   ", "( -.- )  ", " > ^ <  )", "(_____)/ "],
];
const CAT_SEQ: [usize; 10] = [0, 0, 0, 1, 1, 0, 0, 2, 0, 0];

/// Drives round the road.
#[derive(Component)]
struct Cart {
    angle: f32,
    speed: f32,
}

/// Turns with the distance its cart covers (`radius` in the world).
#[derive(Component)]
struct Wheel {
    radius: f32,
}

/// Turns steadily around a local axis (saved in scenes: the sails).
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(crate = "aengine::world::serde")]
struct Spin {
    axis: Vec3,
    rate: f32,
}

/// Swings like a pendulum around local X. Saved in scenes (the
/// waymarker prefab uses it).
#[derive(Component, Clone, Serialize, Deserialize)]
#[serde(crate = "aengine::world::serde")]
struct Swing {
    amplitude: f32,
    rate: f32,
}

/// A light whose brightness flickers like fire.
#[derive(Component)]
struct Flicker {
    color: Vec3,
    phase: f32,
}

/// Walks at the cart's pace (`stride` is the clip's ground speed),
/// `ahead` metres in front of it along the road, on its own feet.
#[derive(Component)]
struct Walker {
    stride: f32,
    ahead: f32,
}

/// Moved by the fixed step (gets `Interpolated` while interpolation is on).
#[derive(Component)]
struct Moving;

/// The terrain's mesh (for the benchmark).
#[derive(Component)]
struct Land;

/// A waymarker from the prefab file (reloaded from it by `l`, so not
/// saved in the scene).
#[derive(Component)]
struct Waymarker;

/// Where the scene is saved (`p`) and reloaded from (`l`).
const SCENE_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/target/caravan.scene.ron");
/// The waymarker prefab (edit it while the caravan runs: it reloads).
fn waymarker_file() -> std::path::PathBuf {
    aengine::asset_path!("prefabs/waymarker.ron")
}

/// Spawn the waymarkers from their prefab file, by the road.
fn spawn_waymarkers(w: &mut World, registry: &SceneRegistry) -> Result<(), String> {
    let waymarker: Prefab = registry.load_file(waymarker_file()).map_err(|e| e.to_string())?;
    for a in [0.35f32, 2.25, 4.15] {
        let at = Vec3::new(a.cos(), 0.0, a.sin()) * (ROAD + 0.8);
        // Facing the road (the prefab's -Z), toward the middle.
        for e in waymarker.spawn_at(w, Transform::from_translation(at).looking_at(Vec3::ZERO, Vec3::Y)) {
            w.entity_mut(e).insert(Waymarker);
        }
    }
    Ok(())
}

/// The roots the scene file holds: those whose whole tree saves (meshes,
/// lights, the windmill's sails). Trees with what scenes can't hold yet
/// (characters, ASCII sprites, particles, grass; the cart) stay as built,
/// and so do the waymarkers, which have their own file.
fn saved_roots(w: &mut World) -> Vec<Entity> {
    fn saves(w: &World, e: Entity) -> bool {
        let Ok(r) = w.get_entity(e) else { return false };
        let unsaved = r.contains::<ModelDraw>()
            || r.contains::<AsciiSpriteDraw>()
            || r.contains::<ParticleSource>()
            || r.contains::<SpriteFieldDraw>()
            || r.contains::<Cart>()
            || r.contains::<Flicker>()
            || r.contains::<Waymarker>();
        !unsaved && r.get::<Children>().is_none_or(|c| c.iter().all(|&child| saves(w, child)))
    }
    let mut q = w.query_filtered::<Entity, (With<Transform>, Without<ChildOf>)>();
    let mut roots: Vec<Entity> = q.iter(w).collect();
    roots.sort_by_key(|e| e.index());
    roots.retain(|&e| saves(w, e));
    roots
}

/// The hook and the lantern it carries (for hiding them).
#[derive(Component)]
struct Lantern;

/// Sprites a frame for the grass and the fires (see `SpriteBudgetRes`).
/// (The default view kept ~96k without it; zoomed out over the whole
/// land, far more.)
const SPRITES: u32 = 90_000;

/// The campfire's particles: glowing, thinned with distance in the budget.
fn fire_style(set: aengine::raster::GlyphSetId) -> SpriteStyle {
    SpriteStyle { lod: Some(SpriteLod { full: 12.0, far: 150.0, widen: 1.0 }), ..SpriteStyle::glow(set) }
}

/// Footstep dust: one-shot particle systems used in turn.
#[derive(Resource)]
struct DustPool {
    puffs: Vec<Entity>,
    next: usize,
}

fn drive(time: Res<Time>, mut carts: Query<(&mut Cart, &mut Transform)>) {
    for (mut cart, mut t) in &mut carts {
        cart.angle += cart.speed / ROAD * time.delta();
        let a = cart.angle;
        t.translation = Vec3::new(ROAD * a.cos(), 0.0, ROAD * a.sin());
        // Facing the way it goes: its forward (-Z) along the road's tangent
        // (-sin a, cos a).
        t.rotation = Quat::from_rotation_y(PI - a);
    }
}

/// The walker keeps ahead of the cart on the road, facing the way they go
/// (the figure faces +Z). It stands on the ground itself (`OnGround`), so
/// its feet meet the land where it is, not where the cart's slope says.
fn lead(carts: Query<&Cart>, mut walkers: Query<(&Walker, &mut Transform)>) {
    let Some(cart) = carts.iter().next() else { return };
    for (w, mut t) in &mut walkers {
        let a = cart.angle + w.ahead / ROAD;
        t.translation = Vec3::new(ROAD * a.cos(), 0.0, ROAD * a.sin());
        t.rotation = Quat::from_rotation_y(-a);
    }
}

fn roll(time: Res<Time>, carts: Query<&Cart>, mut wheels: Query<(&Wheel, &mut Transform)>) {
    let Some(cart) = carts.iter().next() else { return };
    for (w, mut t) in &mut wheels {
        t.rotate_local_x(-cart.speed * time.delta() / w.radius);
    }
}

fn spin(time: Res<Time>, mut q: Query<(&Spin, &mut Transform)>) {
    for (s, mut t) in &mut q {
        t.rotate_local(s.axis, s.rate * time.delta());
    }
}

fn swing(time: Res<Time>, carts: Query<&Cart>, mut q: Query<(&Swing, &mut Transform)>) {
    // Swings wider the faster the cart goes.
    let pace = carts.iter().next().map_or(1.0, |c| c.speed / 1.3);
    let now = time.elapsed() as f32;
    for (s, mut t) in &mut q {
        t.rotation = Quat::from_rotation_x(s.amplitude * pace * (now * s.rate).sin());
    }
}

/// The walker's steps keep pace with the cart (no sliding feet).
fn pace(carts: Query<&Cart>, mut walkers: Query<(&Walker, &mut Animator)>) {
    let Some(cart) = carts.iter().next() else { return };
    for (w, mut a) in &mut walkers {
        a.speed = cart.speed / w.stride.max(1e-3);
    }
}

fn flicker(time: Res<Time>, mut q: Query<(&Flicker, &mut LightSource)>) {
    let t = time.elapsed() as f32;
    for (f, mut light) in &mut q {
        let p = t + f.phase;
        // Gentle and slow: brightness picks glyphs, so a fast, deep flicker
        // would swap the glyphs of every lit surface each frame.
        let k = 1.0 + 0.05 * (p * 5.0).sin() * (p * 3.1).cos() + 0.025 * (p * 8.7).sin();
        if let Light::Point { color, .. } = &mut light.0 {
            *color = f.color * k;
        }
    }
}

/// Each footstep moves the next dust puff to the foot and fires it.
fn footstep_dust(
    mut steps: MessageReader<AnimationEvent>,
    mut pool: ResMut<DustPool>,
    mut puffs: Query<(&mut Transform, &mut ParticleSource)>,
) {
    for step in steps.read() {
        let Some(at) = step.at.filter(|_| step.event.name == "footstep" && step.event.weight > 0.5) else { continue };
        if pool.puffs.is_empty() {
            return;
        }
        let e = pool.puffs[pool.next % pool.puffs.len()];
        pool.next += 1;
        if let Ok((mut t, mut src)) = puffs.get_mut(e) {
            t.translation = at;
            src.burst();
        }
    }
}

/// Where feet landed this frame, for the sound (read from the same
/// animation events as the dust).
#[derive(Resource, Default)]
struct StepsHeard(Vec<Vec3>);

fn footstep_sound(mut steps: MessageReader<AnimationEvent>, mut heard: ResMut<StepsHeard>) {
    for step in steps.read() {
        if let Some(at) = step.at.filter(|_| step.event.name == "footstep" && step.event.weight > 0.5) {
            heard.0.push(at);
        }
    }
}

/// ASCII art as a grid: `rows` printed in `fg`, spaces left transparent,
/// with `eyes` (char, color) recolored.
fn art(rows: &[&str], fg: Rgba, eyes: (char, Rgba)) -> Grid {
    let w = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0) as i32;
    let mut g = Grid::new(w, rows.len() as i32);
    g.fill(g.rect(), Cell::TRANSPARENT);
    for (y, row) in rows.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            if c != ' ' {
                g.set(pt(x as i32, y as i32), Cell::new(c, if c == eyes.0 { eyes.1 } else { fg }, Rgba::TRANSPARENT));
            }
        }
    }
    g
}

/// A ring from `inner` to `outer` radius laid on the land, `lift` above
/// it: u runs around it (0..1), v across it (0 inside, 1 outside).
fn road_ring(inner: f32, outer: f32, segments: u32, land: &Heightmap, lift: f32) -> Mesh {
    const ACROSS: u32 = 4;
    let mut m = Mesh::default();
    for i in 0..=segments {
        let u = i as f32 / segments as f32;
        let (sin, cos) = (u * TAU).sin_cos();
        for j in 0..ACROSS {
            let v = j as f32 / (ACROSS - 1) as f32;
            let r = inner + (outer - inner) * v;
            let (x, z) = (r * cos, r * sin);
            let p = Vec3::new(x, land.height_at(x, z) + lift, z);
            m.vertices.push(Vertex::new(p, land.normal_at(x, z)).with_uv(Vec2::new(u, v)));
        }
    }
    for i in 0..segments {
        for j in 0..ACROSS - 1 {
            let a = i * ACROSS + j;
            let (b, c, d) = (a + 1, a + ACROSS, a + ACROSS + 1);
            m.indices.extend([a, c, b, b, c, d]);
        }
    }
    m
}

/// The rolling land before grading: low hills, the windmill's rise in
/// the middle, and the ground climbing toward the trees.
fn hills(x: f32, z: f32) -> f32 {
    let d = x.hypot(z);
    0.7 * (x * 0.36 + 0.6).sin() * (z * 0.31 - 0.3).cos()
        + 0.35 * (x * 0.7 - z * 0.55).sin()
        + 0.1 * (x * 1.9 + z * 1.5).sin() * (z * 1.2).cos()
        + 1.8 * (-(d / 3.4).powi(2)).exp()
        + 1.4 * smooth_band(d, 8.0, 13.5)
}

/// The road's height at angle `a` round the ring: the hills under it,
/// averaged over a long stretch and eased, so it climbs and dips gently
/// (a few degrees, as a cart road would) and the land meets it in banks.
fn road_height(a: f32) -> f32 {
    const N: usize = 24;
    let mean = (0..N)
        .map(|k| {
            let b = a + (k as f32 / (N - 1) as f32 - 0.5) * 1.4;
            hills(ROAD * b.cos(), ROAD * b.sin())
        })
        .sum::<f32>()
        / N as f32;
    mean * 0.6
}

/// The land: the hills with the road graded flat across its width and
/// level clearings for the campfire and the well.
fn land_height(x: f32, z: f32) -> f32 {
    let d = x.hypot(z);
    let a = z.atan2(x);
    let mut h = hills(x, z);
    // Wide banks where the land meets the road, so they slope, not cliff.
    h += (road_height(a) - h) * (1.0 - smooth_band((d - ROAD).abs(), 0.7, 2.6));
    // Level ground: the campfire's clearing, the well's, and last
    // (so nothing cuts into it) the windmill's platform on the hilltop.
    for (c, inner, outer) in [(CAMP, 1.1, 2.0), (WELL, 0.8, 1.3), (Vec3::ZERO, 0.95, 1.4)] {
        let k = 1.0 - smooth_band(Vec2::new(x - c.x, z - c.z).length(), inner, outer);
        h += (hills(c.x, c.z) - h) * k;
    }
    h
}

/// The ground's four layers at a point (soil, dirt, rock, moss): rock on
/// steep ground, the hilltop and outcrops; dirt trodden round the camp,
/// the well and the road's shoulders, and in dry patches; moss in the
/// hollows; soil elsewhere.
fn ground_layers(p: Vec3, n: Vec3) -> Vec4 {
    let d = Vec2::new(p.x, p.z).length();
    let noise = 0.5 * (p.x * 1.7 + 0.3).sin() * (p.z * 1.3 - 0.8).cos() + 0.25 * (p.x * 3.1 - p.z * 2.7).sin();
    let steep = 1.0 - smooth_band(n.y, 0.8, 0.9);
    let crown = 1.0 - smooth_band(d + noise * 0.4, 0.8, 1.15);
    let outcrop = smooth_band(noise + 0.4 * (p.x * 0.6 - p.z * 0.9).sin(), 0.88, 1.02);
    let rock = (steep + crown + outcrop).min(1.0);
    let near = |c: Vec3, inner: f32, outer: f32| {
        1.0 - smooth_band(Vec2::new(p.x - c.x, p.z - c.z).length() + noise * 0.3, inner, outer)
    };
    let shoulder = 1.0 - smooth_band((d - ROAD).abs() + noise * 0.2, 0.6, 1.0);
    let dirt = (0.8 * smooth_band(noise, 0.25, 0.6) + near(CAMP, 0.9, 1.6) + near(WELL, 0.5, 1.0) + 0.7 * shoulder)
        .min(1.0)
        * (1.0 - rock);
    let moss = (1.0 - smooth_band(p.y, -0.35, -0.1)) * (1.0 - rock) * (1.0 - dirt);
    let soil = (1.0 - rock - dirt - moss).max(0.0) + 0.05;
    Vec4::new(soil, dirt, rock, moss)
}

/// Smooth noise that tiles over a `size`-pixel texture (sums of waves
/// with whole periods), about -1..1.
fn tiling_noise(x: f32, y: f32, size: f32, seed: u32) -> f32 {
    let mut n = 0.0;
    for k in 0..6u32 {
        let fx = (1 + (hash(seed + k * 7) * 5.0) as u32) as f32;
        let fy = (1 + (hash(seed + k * 7 + 1) * 5.0) as u32) as f32;
        let sx = if hash(seed + k * 7 + 2) < 0.5 { -1.0 } else { 1.0 };
        let phase = hash(seed + k * 7 + 3) * TAU;
        n += ((sx * fx * x + fy * y) / size * TAU + phase).sin() / (1.0 + k as f32 * 0.6);
    }
    n / 2.2
}

/// Soil detail: dry and damp patches, moss, and pebbles, as a multiplier
/// around 1 over the terrain layers' colors.
fn soil_texture() -> Texture {
    const N: usize = 128;
    Texture::from_fn(N, N, |x, y| {
        let (fx, fy) = (x as f32, y as f32);
        let patch = tiling_noise(fx, fy, N as f32, 11);
        let fine = tiling_noise(fx * 4.0, fy * 4.0, N as f32, 29) * 0.5;
        let moss = (tiling_noise(fx, fy, N as f32, 47) - 0.35).max(0.0) * 2.0;
        let earth = Vec3::new(0.24, 0.23, 0.14);
        let dry = Vec3::new(0.36, 0.31, 0.2);
        let damp = Vec3::new(0.12, 0.11, 0.08);
        let mut c = if patch > 0.0 { earth.lerp(dry, patch) } else { earth.lerp(damp, -patch) };
        c = c.lerp(Vec3::new(0.15, 0.3, 0.11), moss.min(1.0));
        c *= 1.0 + fine * 0.35;
        // Pebbles: a few cells of an 8-pixel grid hold a pale stone.
        let (cx, cy) = (x / 8, y / 8);
        let h = hash((cx * 131 + cy * 17) as u32 + 5);
        if h > 0.9 {
            let (px, py) =
                (cx as f32 * 8.0 + 2.0 + 4.0 * hash(h.to_bits()), cy as f32 * 8.0 + 2.0 + 4.0 * hash(h.to_bits() + 1));
            if (fx - px).hypot(fy - py) < 1.6 {
                c = Vec3::new(0.48, 0.47, 0.44);
            }
        }
        // Detail around 1: the terrain layers give the color.
        (c / earth).extend(1.0)
    })
}

/// Packed road dirt (u along, v across): paler in the middle, two dark
/// ruts where the wheels run, grass creeping in at the edges.
fn road_texture() -> Texture {
    // Long along the road (repeated only a dozen times round the ring, so
    // no pattern lines up), short across it.
    const W: usize = 256;
    const H: usize = 32;
    Texture::from_fn(W, H, |x, y| {
        let (u, v) = (x as f32, y as f32 / (H - 1) as f32);
        let grain = tiling_noise(u * 8.0, v * 150.0, W as f32, 71) * 0.18;
        let mut c = Vec3::new(0.34, 0.29, 0.2) * (1.0 + grain);
        for rut in [0.3, 0.7] {
            let d = ((v - rut) / 0.07).abs();
            if d < 1.0 {
                c = c.lerp(Vec3::new(0.13, 0.11, 0.08), 1.0 - d * d);
            }
        }
        // Darker damp patches along the road, and scattered pebbles.
        let damp = (tiling_noise(u * 3.0, v * 9.0, W as f32, 83) - 0.3).max(0.0) * 1.4;
        c = c.lerp(Vec3::new(0.15, 0.13, 0.1), damp.min(0.8));
        let h = hash((x as u32 / 3) * 977 + (y as u32 / 3) * 131 + 3);
        if h > 0.93 && x % 3 == 1 && y % 3 == 1 {
            c = Vec3::new(0.5, 0.48, 0.44);
        }
        let edge = (v.min(1.0 - v) / 0.12).min(1.0);
        c = Vec3::new(0.16, 0.26, 0.11).lerp(c, edge);
        Vec4::new(c.x, c.y, c.z, 1.0)
    })
}

/// A tiny hash for scattering things (0..1).
fn hash(k: u32) -> f32 {
    let mut x = k.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFF_FFFF) as f32 / 16_777_216.0
}

struct Scene {
    r: Gpu3D,
    grass: Entity,
    /// What saves and loads: components and the names of meshes, glyph
    /// sets and textures.
    registry: SceneRegistry,
}

struct Caravan {
    /// Solids as letters, one per cell (the converter picks them by
    /// shape and light), strokes and particles free behind them
    /// (`y`: the painted look instead).
    letters: bool,
    /// Letters across each grid cell when `letters` is on (1 or 2).
    fine: u32,
    style: aengine::raster::Style,
    scene: Option<Scene>,
    error: Option<String>,
    sim: Sim,
    orbit: Orbit,
    drag: Option<Point>,
    rate: usize,
    scale: usize,
    interpolate: bool,
    follow: bool,
    lantern_hidden: bool,
    grass: bool,
    bloom: bool,
    fog: bool,
    /// Automatic resolution (holds 60 fps), or an index into RESOLUTIONS.
    auto: DynamicScale,
    resolution: Option<usize>,
    /// No keys: switched off by the benchmark to measure them.
    shadows: bool,
    field: bool,
    /// The free camera, while it's on (instead of the orbit).
    fly: Option<FlyCam>,
    /// A line for the status bar (after saving).
    notice: Option<String>,
    /// What it sounds like (`None`: silent, as in the benchmark).
    sound: Option<sound::CaravanSound>,
}

impl Caravan {
    fn new() -> Self {
        let mut sim = Sim::new();
        sim.add_animation();
        sim.add_fixed(((drive, lead).chain(), roll, spin, swing));
        sim.add_update((pace, flicker, footstep_dust, footstep_sound));
        sim.world.insert_resource(StepsHeard::default());
        Self {
            letters: true,
            fine: 2,
            style: aengine::raster::Style {
                exposure: 0.6,
                auto_exposure: Some(Default::default()),
                ..aengine::raster::Style::letters()
            },
            scene: None,
            error: None,
            sim,
            orbit: Orbit { distance: 10.5, yaw: 0.5, pitch: -0.55, ..Orbit::default() },
            drag: None,
            rate: 0,
            scale: 2,
            interpolate: true,
            follow: false,
            lantern_hidden: false,
            grass: true,
            bloom: true,
            fog: true,
            // Fewer blades (down to half the budget) before fewer pixels.
            auto: DynamicScale::new(60.0).with_detail_min(0.5),
            resolution: None,
            shadows: true,
            field: true,
            fly: None,
            notice: None,
            sound: None,
        }
    }

    /// Meshes, art and particle systems onto the GPU, then the world's entities.
    fn build(&mut self, mut r: Gpu3D) -> Result<Scene, String> {
        let grain = r.add_glyph_set_weighted(" .:-=+*#%@", 1.4)?;
        // Soil from bare to full: dots and specks, then clods and stones.
        let soil = r.add_glyph_set_weighted(" .,'`:;-~=+*o%#", 1.2)?;
        // Packed dirt: rows of dashes and ruts along the road.
        let dirt = r.add_glyph_set_weighted(" .,-~=:+*#", 1.2)?;
        let soil_tex = r.add_texture(&soil_texture());
        let road_tex = r.add_texture(&road_texture());
        // The land: hills, a graded road, level clearings, a well dug in.
        let mut land = Heightmap::from_fn(Vec2::ZERO, 2.0 * LAND + 2.0, 233, land_height);
        land.dig(WELL.x, WELL.z, 0.25);
        let ground = r.upload(&land.splat_mesh(116, ground_layers));
        r.set_terrain(Some(&land));
        let road = r.upload(&road_ring(ROAD - 0.55, ROAD + 0.55, 320, &land, 0.02));
        let leaves = r.add_glyph_set_weighted(" .:*&%@", 1.3)?;
        let stones = r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8", 1.5)?;
        let letters = r.add_glyph_set_weighted(" .:-=+*xzcvunroaesdbpq08&$#@", 1.4)?;
        let blade_set = r.add_glyph_set_ordered("\\|/", -1.5)?; // hairline blades
        let flame_set = r.add_glyph_set_ordered("*'.^,", 1.2)?;
        let cooling = r.add_glyph_set_ordered("*+.", 1.0)?;
        let puffs = r.add_glyph_set_ordered("o:.", 1.0)?;
        let cube = r.upload(&Mesh::cube(1.0));
        // Stones of a few shapes (lumpy, crisp faces).
        let boulders: Vec<_> = (0..4).map(|k| r.upload(&Mesh::rock(0.6, k + 20))).collect();
        let disc = r.upload(&Mesh::cylinder(1.0, 1.0, 40));
        let rod = r.upload(&Mesh::cylinder(1.0, 1.0, 10));
        let ball = r.upload(&Mesh::sphere(1.0, 16, 10));
        let v = Vec2::new;
        let tower = r.upload(&Mesh::lathe(&[v(0.0, 0.0), v(0.8, 0.0), v(0.74, 1.2), v(0.58, 3.0), v(0.0, 3.0)], 24));
        let dome = r.upload(&Mesh::lathe(&[v(0.68, 0.0), v(0.66, 0.2), v(0.5, 0.45), v(0.25, 0.62), v(0.0, 0.68)], 24));
        let pine = r.upload(&Mesh::lathe(
            &[v(0.0, 0.0), v(1.0, 0.0), v(0.45, 0.55), v(0.75, 0.55), v(0.3, 1.0), v(0.5, 1.0), v(0.0, 1.6)],
            14,
        ));
        let font = aengine::font::FontSpec::default_px(32.0).load().map_err(|e| e.to_string())?;
        let fur = Rgba::new(205, 215, 240, 255);
        let cat_frames: Vec<Grid> = CAT.iter().map(|rows| art(rows, fur, ('o', rgb(120, 255, 140)))).collect();
        let cat = Arc::new(r.upload_ascii_weighted(&cat_frames, &font, 1.5));
        let mut walker_model = Humanoid::default().build();
        let walk = 1;
        walker_model.mark_footsteps(walk);
        let stride = walker_model.stride(walk);
        let walker_model = Arc::new(walker_model);
        let walker_gpu = r.upload_model(&walker_model);

        // The grass: a field of blades over the land, leaving the road,
        // the windmill's foot and the campfire's clearing bare.
        let mut blades = Vec::with_capacity(BLADES);
        let mut k = 0u32;
        while blades.len() < BLADES {
            k += 1;
            let (a, d) = (hash(k * 3) * TAU, LAND * hash(k * 3 + 1).sqrt());
            let (x, z) = (d * a.cos(), d * a.sin());
            let p = land.ground(x, z);
            // Not on the road, on rock, on trodden dirt or down the well.
            let w = ground_layers(p, land.normal_at(x, z));
            let w = w / (w.x + w.y + w.z + w.w);
            if (d - ROAD).abs() < 0.6 || w.z > 0.45 || w.y > 0.55 || land.is_hole(x, z) {
                continue;
            }
            // Hairline blades carry less ink: brighter, cool greens (deep
            // teal to sea green), a few dry ones.
            let shade = 0.8 + 1.0 * hash(k * 3 + 2);
            let dry = (hash(k * 7) - 0.85).max(0.0) * 1.5;
            let green = Vec3::new(0.1, 0.42, 0.3).lerp(Vec3::new(0.2, 0.55, 0.34), hash(k * 17));
            blades.push(GlyphSprite {
                phase: hash(k * 5),
                glyph: (hash(k * 11) * 3.0) as u32,
                ..GlyphSprite::new(
                    p,
                    0.16 + 0.18 * hash(k * 13),
                    (green * shade + Vec3::new(0.25, 0.12, 0.0) * dry).min(Vec3::ONE),
                )
            });
        }
        let field = Arc::new(r.upload_sprite_field(&blades, 3.0));

        // Textures for the letters look: a flat color turns into rows of
        // one letter, a texture varies them cell by cell. Placed by world
        // position (`world_uv`), so parts that meet continue one texture
        // and the density is the same on every part.
        use aengine::raster::texgen;
        let tex_planks = r.add_texture(&texgen::planks(128, 6, 3));
        let tex_plaster = r.add_texture(&texgen::mottle(128, 8));
        let tex_straw = r.add_texture(&texgen::bark(128, 5));
        let tex_rock = r.add_texture(&texgen::rock(128, 9));
        let tex_cloth = r.add_texture(&texgen::mottle(64, 12));
        let textured = |m: Material, tex: aengine::raster::TextureId, per_m: f32| Material {
            texture: Some(tex),
            world_uv: true,
            uv_scale: Vec2::splat(per_m),
            ..m
        };
        let w = &mut self.sim.world;
        let look = |set: GlyphSetId, size: f32, color: Vec3| Material {
            // A night scene is dim: a high gain still picks dense glyphs.
            glyphs: Some(SurfaceGlyphs {
                gain: 3.5,
                ..SurfaceGlyphs::new(set, size).jitter(2.0).colors(Vec3::splat(1.5), Vec3::splat(0.4))
            }),
            specular: 0.0,
            ..Material::color(color)
        };
        let wood = textured(look(grain, 0.035, Vec3::new(0.55, 0.36, 0.2)), tex_planks, 1.2);
        let dark_wood = textured(look(grain, 0.03, Vec3::new(0.32, 0.2, 0.12)), tex_planks, 1.5);
        // Near the fire: a lower gain keeps the lit side from filling with `@`.
        let plaster = Material {
            glyphs: Some(SurfaceGlyphs {
                gain: 1.6,
                ..SurfaceGlyphs::new(stones, 0.045).jitter(2.0).colors(Vec3::splat(1.4), Vec3::splat(0.4))
            }),
            ..textured(look(stones, 0.045, Vec3::new(0.5, 0.48, 0.46)), tex_plaster, 0.8)
        };
        let thatch = textured(look(grain, 0.035, Vec3::new(0.5, 0.4, 0.22)), tex_straw, 1.0);
        // Pale cloth catches the light: a lower gain keeps it from filling with `@`.
        let cloth = Material {
            glyphs: look(grain, 0.04, Vec3::ONE).glyphs.map(|g| SurfaceGlyphs { gain: 1.8, ..g }),
            ..textured(look(grain, 0.04, Vec3::new(0.85, 0.82, 0.7)), tex_cloth, 1.5)
        };
        let rock = textured(look(stones, 0.025, Vec3::new(0.3, 0.3, 0.33)), tex_rock, 2.0);
        // The cart's load: canvas sacks, fine weave.
        let canvas = textured(look(grain, 0.025, Vec3::new(0.42, 0.36, 0.26)), tex_cloth, 2.0);
        let iron = Material { specular: 0.6, shininess: 24.0, ..Material::color(Vec3::new(0.25, 0.25, 0.28)) };
        // Glyphs follow curved meshes along their surface (rows wrap round
        // a dome or trunk in one direction); boxes keep the box layout,
        // upright on each face.
        let mesh = |m: MeshId, mat: Material| {
            let mapping = if m == cube { GlyphMapping::Box } else { GlyphMapping::Surface };
            MeshDraw::new(m, Material { glyphs: mat.glyphs.map(|g| g.mapping(mapping)), ..mat })
        };
        let scaled = |x: f32, y: f32, z: f32, s: Vec3| Transform::from_xyz(x, y, z).with_scale(s);

        // The land, the moon, the grass and the fireflies over it. The
        // ground has four layers, each glyph cell drawing one of them (so
        // soil frays into rock glyph by glyph); the texture varies them cell
        // by cell (dry, damp, pebbles).
        w.insert_resource(Terrain::new(land));
        // The grass and the fires share a steady number of sprites a frame
        // (the fire's at twice the weight: it's what the eye goes to).
        w.insert_resource(SpriteBudgetRes::new(SPRITES));
        let terrain_layers = Splat::new(&[
            SplatLayer::new(soil, Vec3::new(0.24, 0.23, 0.14)).gain(3.0),
            SplatLayer::new(dirt, Vec3::new(0.36, 0.3, 0.2)).gain(2.6),
            SplatLayer::new(stones, Vec3::new(0.36, 0.33, 0.29)).gain(1.4),
            SplatLayer::new(soil, Vec3::new(0.12, 0.25, 0.1)).gain(3.2),
        ]);
        w.spawn((
            Transform::default(),
            Land,
            MeshDraw::new(
                ground,
                Material {
                    field_lit: true,
                    painted: true,
                    texture: Some(soil_tex),
                    uv_scale: Vec2::splat(LAND / 2.0),
                    splat: Some(terrain_layers),
                    glyphs: look(soil, 0.055, Vec3::ONE).glyphs.map(|g| SurfaceGlyphs {
                        jitter: 3.5,
                        paper: Vec3::splat(0.5),
                        ..g
                    }),
                    ..look(soil, 0.055, Vec3::ONE)
                },
            ),
        ));
        // The road: a ring of packed dirt laid on the land, its glyph rows
        // running along it (surface layout), two darker wheel ruts.
        w.spawn((
            Transform::default(),
            MeshDraw::new(
                road,
                Material {
                    field_lit: true,
                    painted: true,
                    texture: Some(road_tex),
                    uv_scale: Vec2::new(12.0, 1.0),
                    glyphs: look(dirt, 0.045, Vec3::ONE).glyphs.map(|g| SurfaceGlyphs {
                        gain: 3.0,
                        jitter: 4.5,
                        paper: Vec3::splat(0.5),
                        mapping: GlyphMapping::Surface,
                        ..g
                    }),
                    ..look(dirt, 0.045, Vec3::ONE)
                },
            ),
        ));
        w.spawn((
            Transform::default(),
            LightSource(Light::Directional {
                dir: Vec3::new(0.4, -0.7, 0.55).normalize(),
                color: Vec3::new(0.5, 0.58, 0.82),
            }),
        ));
        let grass_style = SpriteStyle { lod: Some(SpriteLod::default()), ..SpriteStyle::grass(blade_set, 3) };
        let grass = w.spawn(SpriteFieldDraw { field, style: grass_style }).id();
        w.spawn((
            Transform::from_xyz(0.0, 1.2, 0.0),
            ParticleSource::add(
                &mut r,
                ParticleEmitter { count: 160, ..ParticleEmitter::fireflies(Vec3::ZERO, Vec3::new(10.0, 0.7, 10.0)) },
                SpriteStyle::glow(cooling),
            ),
        ));

        // Trees round the edge: round ones and pines (each kind one
        // instanced draw per part), and stones in the grass.
        let crown = look(leaves, 0.06, Vec3::new(0.12, 0.3, 0.12));
        let needles = look(leaves, 0.05, Vec3::new(0.08, 0.24, 0.12));
        for k in 0..26u32 {
            let a = k as f32 / 26.0 * TAU + 0.15 * (k as f32 * 2.3).sin();
            let d = 9.5 + 3.0 * hash(k * 17);
            let size = 0.8 + 0.5 * hash(k * 19);
            let at = Transform::from_xyz(d * a.cos(), 0.0, d * a.sin())
                .with_scale(Vec3::splat(size))
                .with_rotation(Quat::from_rotation_y(a * 3.0));
            let tree = w.spawn((at, OnGround::at(-0.05))).id();
            w.spawn((scaled(0.0, 0.7, 0.0, Vec3::new(0.14, 1.4, 0.14)), mesh(rod, dark_wood), ChildOf(tree)));
            if k % 3 == 0 {
                w.spawn((scaled(0.0, 0.5, 0.0, Vec3::new(1.0, 2.2, 1.0)), mesh(pine, needles), ChildOf(tree)));
            } else {
                for (x, y, z, s) in
                    [(0.0, 1.8, 0.0, 0.85), (0.45, 1.5, 0.2, 0.55), (-0.35, 1.45, -0.3, 0.6), (0.05, 2.35, 0.1, 0.5)]
                {
                    w.spawn((scaled(x, y, z, Vec3::splat(s)), mesh(ball, crown), ChildOf(tree)));
                }
            }
        }
        for k in 0..40u32 {
            let (a, d) = (hash(k * 23) * TAU, 1.5 + 11.0 * hash(k * 29));
            let s = 0.1 + 0.2 * hash(k * 31);
            let at = Vec3::new(d * a.cos(), 0.0, d * a.sin());
            // Not down the well or in the fire.
            if at.distance(WELL) < 1.0 || at.distance(CAMP) < 0.9 {
                continue;
            }
            w.spawn((
                Transform::from_xyz(d * a.cos(), 0.0, d * a.sin())
                    .with_rotation(Quat::from_rotation_y(a * 5.0))
                    .with_scale(Vec3::new(s * 1.4, s * 1.2, s * 1.1)),
                // Sat a little into the ground.
                OnGround::at(-s * 0.05),
                mesh(boulders[k as usize % boulders.len()], rock),
            ));
        }

        // Waymarkers by the road, from a hand-written prefab file. The
        // registry names what the file refers to.
        let mut registry = SceneRegistry::new();
        registry.register::<Swing>("Swing").register::<Spin>("Spin");
        for (id, name) in [
            (cube, "cube"),
            (boulders[0], "boulder0"),
            (boulders[1], "boulder1"),
            (boulders[2], "boulder2"),
            (boulders[3], "boulder3"),
            (disc, "disc"),
            (rod, "rod"),
            (ball, "ball"),
            (tower, "tower"),
            (dome, "dome"),
            (pine, "pine"),
            (road, "road"),
            (ground, "terrain"),
        ] {
            registry.name_mesh(id, name);
        }
        for (id, name) in [
            (grain, "grain"),
            (soil, "soil"),
            (dirt, "dirt"),
            (leaves, "leaves"),
            (stones, "stones"),
            (letters, "letters"),
        ] {
            registry.name_glyph_set(id, name);
        }
        registry.name_texture(soil_tex, "soil").name_texture(road_tex, "road");
        for (id, name) in [
            (tex_planks, "planks"),
            (tex_plaster, "plaster"),
            (tex_straw, "straw"),
            (tex_rock, "rock"),
            (tex_cloth, "cloth"),
        ] {
            registry.name_texture(id, name);
        }
        spawn_waymarkers(w, &registry)?;

        // The windmill: a tapered tower with a door and a lit window, a
        // domed cap, and a hub whose four arms carry spars, crossbars and
        // sails.
        // Its foot set into the ground.
        let mill = w.spawn((Transform::default(), OnGround::at(-0.25))).id();
        w.spawn((Transform::default(), mesh(tower, plaster), ChildOf(mill)));
        w.spawn((scaled(0.0, 0.45, 0.76, Vec3::new(0.45, 0.9, 0.1)), mesh(cube, dark_wood), ChildOf(mill)));
        w.spawn((
            scaled(0.0, 2.0, 0.64, Vec3::new(0.22, 0.3, 0.06)),
            mesh(cube, Material { emissive: Vec3::new(0.9, 0.55, 0.2), ..Material::color(Vec3::new(0.6, 0.4, 0.2)) }),
            ChildOf(mill),
        ));
        w.spawn((Transform::from_xyz(0.0, 2.95, 0.0), mesh(dome, thatch), ChildOf(mill)));
        let hub = w
            .spawn((Transform::from_xyz(0.0, 3.1, 0.75), Spin { axis: Vec3::Z, rate: 0.9 }, Moving, ChildOf(mill)))
            .id();
        w.spawn((
            Transform::from_rotation(Quat::from_rotation_x(FRAC_PI_2)).with_scale(Vec3::new(0.12, 0.25, 0.12)),
            mesh(rod, iron),
            ChildOf(hub),
        ));
        for k in 0..4 {
            let arm =
                w.spawn((Transform::from_rotation(Quat::from_rotation_z(k as f32 * FRAC_PI_2)), ChildOf(hub))).id();
            w.spawn((scaled(0.0, 1.2, 0.0, Vec3::new(0.07, 2.4, 0.07)), mesh(cube, wood), ChildOf(arm)));
            w.spawn((scaled(0.26, 1.45, 0.03, Vec3::new(0.4, 1.7, 0.02)), mesh(cube, cloth), ChildOf(arm)));
            for b in 0..5 {
                let y = 0.65 + b as f32 * 0.4;
                w.spawn((scaled(0.24, y, 0.05, Vec3::new(0.5, 0.03, 0.03)), mesh(cube, dark_wood), ChildOf(arm)));
            }
        }

        // The campfire: logs, a ring of stones, flames, embers and a
        // flickering light, and a cat beside it turning to the camera.
        let camp = w.spawn((Transform::from_translation(CAMP), OnGround::default())).id();
        for a in [0.4, 2.0] {
            w.spawn((
                Transform::from_xyz(0.0, 0.07, 0.0)
                    .with_rotation(Quat::from_rotation_y(a) * Quat::from_rotation_z(FRAC_PI_2))
                    .with_scale(Vec3::new(0.07, 0.6, 0.07)),
                mesh(rod, dark_wood),
                ChildOf(camp),
            ));
        }
        for k in 0..9 {
            let a = k as f32 / 9.0 * TAU;
            w.spawn((
                Transform::from_xyz(0.45 * a.cos(), 0.06, 0.45 * a.sin())
                    .with_rotation(Quat::from_rotation_y(a * 1.7))
                    .with_scale(Vec3::new(0.2, 0.14, 0.16)),
                mesh(cube, rock),
                ChildOf(camp),
            ));
        }
        w.spawn((
            Transform::from_xyz(0.0, 0.05, 0.0),
            ParticleSource::add(&mut r, ParticleEmitter::flame(Vec3::ZERO), fire_style(flame_set)),
            BudgetWeight(2.0),
            ChildOf(camp),
        ));
        let embers = ParticleEmitter { count: 200, ..ParticleEmitter::embers(Vec3::ZERO) };
        w.spawn((
            Transform::from_xyz(0.0, 0.3, 0.0),
            ParticleSource::add(&mut r, embers, fire_style(cooling)),
            BudgetWeight(2.0),
            ChildOf(camp),
        ));
        let fire_light = Vec3::new(2.4, 1.1, 0.4);
        w.spawn((
            Transform::from_xyz(0.0, 0.5, 0.0),
            LightSource(Light::Point { pos: Vec3::ZERO, color: fire_light, range: 7.0 }),
            Flicker { color: fire_light, phase: 0.0 },
            ChildOf(camp),
        ));
        w.spawn((
            Transform::from_xyz(0.85, 0.0, 0.55),
            AsciiSpriteDraw::new(cat, 0.5).animated(3.0, &CAT_SEQ).material(Material {
                specular: 0.0,
                emissive: Vec3::splat(0.25),
                ..Material::default()
            }),
            ChildOf(camp),
        ));

        // The well, dug into the land: a stone shaft down to dark water, a
        // ring of stones round the hole in two courses, and a frame with a
        // crossbar and a bucket swinging on its rope.
        let well = w.spawn((Transform::from_translation(WELL), OnGround::default())).id();
        let shaft = r.upload(&Mesh::lathe(&[v(0.44, -1.0), v(0.44, 0.1)], 18));
        w.spawn((
            Transform::default(),
            mesh(shaft, Material { double_sided: true, ..look(stones, 0.025, Vec3::new(0.22, 0.22, 0.24)) }),
            ChildOf(well),
        ));
        w.spawn((
            scaled(0.0, -0.75, 0.0, Vec3::new(0.44, 0.02, 0.44)),
            mesh(disc, Material { specular: 0.9, shininess: 60.0, ..Material::color(Vec3::new(0.03, 0.05, 0.09)) }),
            ChildOf(well),
        ));
        for course in 0..2 {
            for k in 0..12 {
                let a = (k as f32 + course as f32 * 0.5) / 12.0 * TAU;
                w.spawn((
                    Transform::from_xyz(0.55 * a.cos(), 0.07 + course as f32 * 0.13, 0.55 * a.sin())
                        .with_rotation(Quat::from_rotation_y(-a + 0.1 * hash(k * 41 + course)))
                        .with_scale(Vec3::new(0.16, 0.13, 0.27)),
                    mesh(cube, rock),
                    ChildOf(well),
                ));
            }
        }
        for x in [0.62, -0.62] {
            w.spawn((scaled(x, 0.6, 0.0, Vec3::new(0.045, 1.2, 0.045)), mesh(rod, dark_wood), ChildOf(well)));
        }
        w.spawn((
            Transform::from_xyz(0.0, 1.15, 0.0)
                .with_rotation(Quat::from_rotation_z(FRAC_PI_2))
                .with_scale(Vec3::new(0.04, 1.3, 0.04)),
            mesh(rod, dark_wood),
            ChildOf(well),
        ));
        let rope =
            w.spawn((Transform::from_xyz(0.0, 1.13, 0.0), Swing { amplitude: 0.06, rate: 1.3 }, ChildOf(well))).id();
        w.spawn((scaled(0.0, -0.25, 0.0, Vec3::new(0.006, 0.5, 0.006)), mesh(rod, iron), ChildOf(rope)));
        w.spawn((scaled(0.0, -0.56, 0.0, Vec3::new(0.09, 0.14, 0.09)), mesh(rod, wood), ChildOf(rope)));

        // The cart: a body with side boards and a load, shafts reaching
        // forward to the walker, four axles turning spoked wheels (each
        // pushing the grass aside), a post and arm with a hook, and the
        // lantern swinging from it with its flame and light.
        let cart = w
            .spawn((
                Transform::from_xyz(ROAD, 0.0, 0.0).with_scale(Vec3::splat(CART_SCALE)),
                Cart { angle: 0.0, speed: 1.3 },
                // On the road's slope, leaned to it over the wheelbase.
                OnGround::default().tilted(1.0, 0.42 * CART_SCALE),
                Moving,
            ))
            .id();
        w.spawn((scaled(0.0, 0.5, 0.0, Vec3::new(0.8, 0.12, 1.3)), mesh(cube, wood), ChildOf(cart)));
        for x in [0.38, -0.38] {
            w.spawn((scaled(x, 0.68, 0.0, Vec3::new(0.05, 0.26, 1.3)), mesh(cube, dark_wood), ChildOf(cart)));
        }
        w.spawn((scaled(0.0, 0.68, 0.64, Vec3::new(0.8, 0.26, 0.05)), mesh(cube, dark_wood), ChildOf(cart)));
        for (k, (x, z)) in [(0.12, 0.25), (-0.15, 0.3), (0.0, -0.2), (0.15, -0.35)].into_iter().enumerate() {
            let s = 0.22 + 0.06 * hash(k as u32 * 37);
            w.spawn((
                Transform::from_xyz(x, 0.56 + s * 0.5, z)
                    .with_rotation(Quat::from_rotation_y(k as f32))
                    .with_scale(Vec3::new(s, s, s * 1.2)),
                mesh(cube, canvas),
                ChildOf(cart),
            ));
        }
        for x in [0.3, -0.3] {
            w.spawn((
                Transform::from_xyz(x, 0.45, -1.05)
                    .with_rotation(Quat::from_rotation_x(FRAC_PI_2 - 0.12))
                    .with_scale(Vec3::new(0.03, 0.9, 0.03)),
                mesh(rod, dark_wood),
                ChildOf(cart),
            ));
        }
        for (x, z) in [(0.48, 0.42), (-0.48, 0.42), (0.48, -0.42), (-0.48, -0.42)] {
            let axle = w
                .spawn((
                    Transform::from_xyz(x, WHEEL, z),
                    Wheel { radius: WHEEL * CART_SCALE },
                    FieldPusher(FieldPush::radial(Vec2::ZERO, 0.3, 4.0).on(FieldLayers::GRASS)),
                    Moving,
                    ChildOf(cart),
                ))
                .id();
            // Cylinders stand along Y: lie the rim along the axle (X).
            let rim =
                Transform::from_rotation(Quat::from_rotation_z(FRAC_PI_2)).with_scale(Vec3::new(WHEEL, 0.05, WHEEL));
            w.spawn((rim, mesh(disc, dark_wood), ChildOf(axle)));
            for k in 0..3 {
                let spoke = Transform::from_rotation(Quat::from_rotation_x(k as f32 * PI / 3.0)).with_scale(Vec3::new(
                    0.07,
                    WHEEL * 2.05,
                    0.04,
                ));
                w.spawn((spoke, mesh(cube, wood), ChildOf(axle)));
            }
            w.spawn((
                Transform::from_rotation(Quat::from_rotation_z(FRAC_PI_2)).with_scale(Vec3::new(0.05, 0.08, 0.05)),
                mesh(rod, iron),
                ChildOf(axle),
            ));
        }
        w.spawn((scaled(0.0, 1.15, 0.55, Vec3::new(0.035, 1.0, 0.035)), mesh(rod, dark_wood), ChildOf(cart)));
        w.spawn((scaled(0.0, 1.62, 0.4, Vec3::new(0.035, 0.035, 0.34)), mesh(cube, dark_wood), ChildOf(cart)));
        let hook = w
            .spawn((
                Transform::from_xyz(0.0, 1.62, 0.25),
                Swing { amplitude: 0.45, rate: 3.1 },
                Moving,
                Lantern,
                ChildOf(cart),
            ))
            .id();
        w.spawn((scaled(0.0, -0.1, 0.0, Vec3::new(0.008, 0.2, 0.008)), mesh(rod, iron), ChildOf(hook)));
        w.spawn((scaled(0.0, -0.21, 0.0, Vec3::new(0.08, 0.025, 0.08)), mesh(cube, iron), ChildOf(hook)));
        w.spawn((scaled(0.0, -0.38, 0.0, Vec3::new(0.09, 0.02, 0.09)), mesh(cube, iron), ChildOf(hook)));
        let glass = Material { emissive: Vec3::new(1.4, 0.8, 0.3), ..Material::color(Vec3::new(1.0, 0.8, 0.4)) };
        let lamp_light = Vec3::new(1.5, 0.85, 0.35);
        w.spawn((
            scaled(0.0, -0.3, 0.0, Vec3::new(0.06, 0.08, 0.06)),
            mesh(ball, glass),
            LightSource(Light::Point { pos: Vec3::ZERO, color: lamp_light, range: 5.5 }),
            Flicker { color: lamp_light, phase: 3.7 },
            ChildOf(hook),
        ));
        let lamp_flame = ParticleEmitter {
            count: 50,
            shape: EmitShape::Disc(0.01),
            speed: (0.05, 0.15),
            life: (0.15, 0.3),
            gravity: Vec3::Y * 0.8,
            turbulence: 0.6,
            wind: 0.1,
            size: (0.05, 0.015),
            ..ParticleEmitter::flame(Vec3::ZERO)
        };
        w.spawn((
            Transform::from_xyz(0.0, -0.33, 0.0),
            ParticleSource::add(&mut r, lamp_flame, SpriteStyle::glow(flame_set)),
            ChildOf(hook),
        ));

        // The walker between the shafts, ahead of the cart and walking at its
        // pace in the glyph look, parting the grass where it treads. Its own
        // entity, upright on the ground (the cart leans with the slope; a
        // person doesn't).
        let mut player = Player::new();
        player.play(&walker_model, 0, walk, Play::default());
        w.spawn((
            Transform::from_xyz(ROAD, 0.0, 0.0),
            OnGround::at(-stride.ground),
            Moving,
            ModelDraw::new(walker_gpu, walker_model.clone()).figure().with_glyphs(SurfaceGlyphs {
                gain: 2.5,
                ..SurfaceGlyphs::new(letters, 7.0)
                    .mapping(GlyphMapping::Screen)
                    .jitter(1.5)
                    .colors(Vec3::splat(1.8), Vec3::splat(0.2))
            }),
            Animator::new(player),
            Walker { stride: stride.speed, ahead: 1.75 * CART_SCALE },
            FieldPusher(FieldPush::radial(Vec2::ZERO, 0.4, 4.0).on(FieldLayers::GRASS)),
        ));

        // Footstep dust: a pool of one-shot puffs.
        let pool: Vec<Entity> = (0..8)
            .map(|_| {
                let src = ParticleSource::add(&mut r, ParticleEmitter::dust(Vec3::ZERO), SpriteStyle::glow(puffs));
                w.spawn((Transform::default(), src)).id()
            })
            .collect();
        w.insert_resource(DustPool { puffs: pool, next: 0 });

        self.set_interpolation(true);
        self.sim.propagate();
        Ok(Scene { r, grass, registry })
    }

    /// The 3D scene into a layer of `px` pixels covering `view` (also run
    /// headless by the benchmark in `tests/caravan_bench.rs`).
    fn render(&mut self, s: &mut Grid, view: Rect, px: (u32, u32)) -> Option<(aengine::gpu3d::Layer, WorldDraws)> {
        let (letters, ascii) = (self.letters, self.style.clone());
        let follow = self.follow.then(|| self.cart_position()).flatten();
        let sc = self.scene.as_mut()?;
        let r = &mut sc.r;
        match &self.fly {
            Some(fly) => fly.apply(&mut r.camera),
            None => self.orbit.apply(&mut r.camera),
        }
        r.render_scale = match self.resolution {
            None => self.auto.scale(),
            Some(i) => RESOLUTIONS[i],
        };
        // Auto resolution lowers the painted ground first.
        r.painted_scale = if self.resolution.is_none() { self.auto.painted() } else { 1.0 };
        if letters {
            r.fine_letters = self.fine;
            // (Grid letters: last frame's cells, the CPU never waits.)
            r.pipelined_letters = true;
            r.fit_hybrid(view, px);
        } else {
            r.fit_pixels(view, px);
        }
        r.time = self.sim.time().elapsed() as f32;
        r.ambient = Vec3::new(0.08, 0.09, 0.15);
        // Characters: a cool rim, darker bodies (they stand out).
        r.rim = Vec3::new(0.3, 0.34, 0.45);
        r.figure_shade = 0.45;
        r.winds = vec![Wind { strength: 0.2, ..Wind::default() }];
        r.bloom = self.bloom.then_some(Bloom { threshold: 0.55, radius: 0.045, strength: 2.0 });
        r.fog = self.fog.then_some(Fog { color: Vec3::new(0.02, 0.025, 0.06), density: 0.045, start: 8.0 });
        r.shadow = self.shadows.then(|| Shadow {
            center: follow.unwrap_or(Vec3::ZERO),
            radius: 9.0,
            resolution: 1024,
            ..Shadow::default()
        });
        r.field = self.field.then(|| GroundField {
            center: Vec2::ZERO,
            // Over the whole land: all the ground and grass take their
            // point light from the field (one texel, not a loop over lights).
            size: 2.0 * LAND + 1.0,
            resolution: 320,
            grass: GrassLayer { recovery: 0.2, ..GrassLayer::default() },
            ..GroundField::default()
        });
        r.lights.clear();
        r.begin(Vec3::new(0.01, 0.012, 0.03));
        let drawn = draw_world(&mut self.sim.world, r);
        Some(((if letters { r.render_hybrid(s, &ascii).ok()? } else { r.render_layer() }), drawn))
    }

    fn set_interpolation(&mut self, on: bool) {
        let w = &mut self.sim.world;
        let movers: Vec<Entity> = w.query_filtered::<Entity, With<Moving>>().iter(w).collect();
        for e in movers {
            if on {
                w.entity_mut(e).insert(Interpolated::default());
            } else {
                w.entity_mut(e).remove::<Interpolated>();
            }
        }
    }

    fn set_hidden(&mut self, e: Entity, hidden: bool) {
        let mut e = self.sim.world.entity_mut(e);
        if hidden {
            e.insert(Hidden);
        } else {
            e.remove::<Hidden>();
        }
    }

    /// Save what scenes can hold (see `saved_roots`) to SCENE_FILE.
    fn save_scene(&mut self) -> String {
        let Some(sc) = &self.scene else { return "no scene".into() };
        let roots = saved_roots(&mut self.sim.world);
        let scene = sc.registry.capture(&self.sim.world, &roots);
        match sc.registry.save_file(&scene, SCENE_FILE) {
            Ok(()) => format!("saved {} entities to target/caravan.scene.ron · edit it, then l", scene.len()),
            Err(e) => format!("save failed: {e}"),
        }
    }

    /// Replace the saved part of the world with SCENE_FILE (if saved) and
    /// the waymarkers with their prefab file: edit either, press `l`. A
    /// file with a mistake changes nothing and says where it is.
    fn reload_scene(&mut self) -> String {
        let Some(sc) = &self.scene else { return "no scene".into() };
        let scene = match std::path::Path::new(SCENE_FILE).exists() {
            true => match sc.registry.load_file(SCENE_FILE) {
                Ok(s) => Some(s),
                Err(e) => return format!("[#f88]{e}[/]"),
            },
            false => None,
        };
        // Check the prefab before changing anything.
        if let Err(e) = sc.registry.load_file(waymarker_file()) {
            return format!("[#f88]{e}[/]");
        }
        let w = &mut self.sim.world;
        let mut note = String::new();
        if let Some(scene) = &scene {
            for e in saved_roots(w) {
                w.despawn(e); // children go with it
            }
            scene.spawn(w);
            note = format!("reloaded {} entities from the scene · ", scene.len());
        }
        let old: Vec<Entity> = w.query_filtered::<Entity, With<Waymarker>>().iter(w).collect();
        for e in old {
            w.despawn(e);
        }
        if let Err(e) = spawn_waymarkers(w, &sc.registry) {
            return format!("[#f88]{e}[/]");
        }
        self.sim.propagate();
        match scene {
            Some(_) => format!("{note}waymarkers from their file"),
            None => "reloaded the waymarkers (p saves the scene to reload it too)".into(),
        }
    }

    fn lantern(&mut self) -> Option<Entity> {
        let w = &mut self.sim.world;
        w.query_filtered::<Entity, With<Lantern>>().iter(w).next()
    }

    /// The frame's sound: steps where the walker's feet landed, the cart
    /// rumbling and creaking as fast as it goes, heard from the camera.
    fn hear(&mut self, dt: f32) {
        let steps = std::mem::take(&mut self.sim.world.resource_mut::<StepsHeard>().0);
        let paused = self.sim.time().paused;
        let cart = self.cart_position();
        let speed = {
            let w = &mut self.sim.world;
            w.query::<&Cart>().iter(w).next().map_or(0.0, |c| c.speed)
        };
        let mut cam = aengine::raster::Camera3D::default();
        match &self.fly {
            Some(fly) => fly.apply(&mut cam),
            None => self.orbit.apply(&mut cam),
        }
        let Some(snd) = &mut self.sound else { return };
        let rotation = Quat::from_mat3(&aengine::raster::glam::Mat3::from_cols(cam.right(), cam.up(), -cam.forward()));
        snd.update(
            &steps,
            cart,
            if paused { 0.0 } else { speed },
            cam.position,
            rotation,
            if paused { 0.0 } else { dt },
        );
    }

    fn cart_position(&mut self) -> Option<Vec3> {
        let w = &mut self.sim.world;
        w.query_filtered::<&GlobalTransform, With<Cart>>().iter(w).next().map(|g| g.translation())
    }
}

impl Game for Caravan {
    fn update(&mut self, ctx: &mut Ctx) {
        if self.scene.is_none() && self.error.is_none() {
            match ctx.gpu().map(Gpu3D::with_context) {
                Some(Ok(r)) => match self.build(r) {
                    Ok(s) => self.scene = Some(s),
                    Err(e) => self.error = Some(e),
                },
                Some(Err(e)) => self.error = Some(e),
                None => self.error = Some("caravan needs the GPU window (run without --term)".into()),
            }
        }
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        if ctx.pressed(Key::Char('f')) {
            self.rate = (self.rate + 1) % RATES.len();
            self.sim.time_mut().fixed_step = 1.0 / RATES[self.rate];
        }
        if ctx.pressed(Key::Char('i')) {
            self.interpolate = !self.interpolate;
            self.set_interpolation(self.interpolate);
        }
        if ctx.pressed(Key::Char('[')) {
            self.scale = self.scale.saturating_sub(1);
        }
        if ctx.pressed(Key::Char(']')) {
            self.scale = (self.scale + 1).min(SCALES.len() - 1);
        }
        self.sim.time_mut().scale = SCALES[self.scale];
        if ctx.pressed(Key::Char(' ')) {
            let mut t = self.sim.time_mut();
            t.paused = !t.paused;
        }
        if ctx.pressed(Key::Char('.')) {
            self.sim.time_mut().step_once();
        }
        if ctx.pressed(Key::Char('v')) {
            self.fly = match self.fly {
                Some(_) => None,
                // Start from wherever the view is now.
                None => self.scene.as_ref().map(|sc| FlyCam::from_camera(&sc.r.camera)),
            };
        }
        if let Some(fly) = &mut self.fly {
            let axis = |plus: &[Key], minus: &[Key]| {
                let held = |keys: &[Key]| keys.iter().any(|k| ctx.down(*k));
                held(plus) as i32 as f32 - held(minus) as i32 as f32
            };
            let forward = axis(&[Key::Char('w'), Key::Up], &[Key::Char('s'), Key::Down]);
            let right = axis(&[Key::Char('d'), Key::Right], &[Key::Char('a'), Key::Left]);
            let up = axis(&[Key::Char('e')], &[Key::Char('z')]);
            // Real time: flies while the world is paused.
            fly.update(forward, right, up, ctx.dt());
        }
        if self.fly.is_none() && ctx.pressed(Key::Char('c')) {
            self.follow = !self.follow;
            self.orbit.distance = if self.follow { 6.0 } else { 12.0 };
        }
        if ctx.pressed(Key::Char('p')) {
            self.notice = Some(self.save_scene());
        }
        if ctx.pressed(Key::Char('l')) {
            self.notice = Some(self.reload_scene());
        }
        if ctx.pressed(Key::Char('h')) {
            self.lantern_hidden = !self.lantern_hidden;
            if let Some(e) = self.lantern() {
                self.set_hidden(e, self.lantern_hidden);
            }
        }
        if ctx.pressed(Key::Char('g')) {
            self.grass = !self.grass;
            if let Some(e) = self.scene.as_ref().map(|s| s.grass) {
                self.set_hidden(e, !self.grass);
            }
        }
        if ctx.pressed(Key::Char('b')) {
            self.bloom = !self.bloom;
        }
        if ctx.pressed(Key::Char('o')) {
            self.fog = !self.fog;
        }
        if ctx.pressed(Key::Char('y')) {
            // Fine letters, then grid letters, then the painted look.
            (self.letters, self.fine) = match (self.letters, self.fine) {
                (true, 2) => (true, 1),
                (true, _) => (false, 1),
                _ => (true, 2),
            };
        }
        if ctx.pressed(Key::Char('r')) {
            self.resolution = match self.resolution {
                None => Some(0),
                Some(i) if i + 1 < RESOLUTIONS.len() => Some(i + 1),
                Some(_) => None,
            };
        }
        self.auto.update(ctx.dt());
        let detail = if self.resolution.is_none() { self.auto.detail() } else { 1.0 };
        if let Some(mut b) = self.sim.world.get_resource_mut::<SpriteBudgetRes>() {
            b.budget.total = (SPRITES as f32 * detail) as u32;
        }
        for e in ctx.events() {
            let Event::Mouse(m) = e else { continue };
            match m.kind {
                MouseKind::Down(MouseButton::Left) => self.drag = Some(m.pos),
                MouseKind::Drag(MouseButton::Left) => {
                    if let Some(last) = self.drag {
                        let d = m.pos - last;
                        match &mut self.fly {
                            Some(fly) => fly.rotate(d.x as f32 * 0.02, -d.y as f32 * 0.035),
                            None => self.orbit.rotate(d.x as f32 * 0.03, -d.y as f32 * 0.05),
                        }
                    }
                    self.drag = Some(m.pos);
                }
                MouseKind::Up(_) => self.drag = None,
                MouseKind::ScrollUp => match &mut self.fly {
                    Some(fly) => fly.speed_by(1.25),
                    None => self.orbit.zoom_by(1.12),
                },
                MouseKind::ScrollDown => match &mut self.fly {
                    Some(fly) => fly.speed_by(0.8),
                    None => self.orbit.zoom_by(1.0 / 1.12),
                },
                _ => {}
            }
        }
        self.orbit.pitch = self.orbit.pitch.clamp(-1.4, -0.05);
        self.orbit.distance = self.orbit.distance.clamp(1.5, 40.0);
        if self.scene.is_some() {
            self.sim.frame(ctx.dt());
        }
        self.hear(ctx.dt());
        // The camera follows what's drawn (interpolated), so it's as smooth.
        self.orbit.target = match self.follow.then(|| self.cart_position()).flatten() {
            Some(p) => p + Vec3::Y * 1.0,
            None => Vec3::Y * 1.8,
        };
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        s.fill(s.rect(), Cell::TRANSPARENT);
        if let Some(e) = &self.error {
            s.print(pt(2, 1), e, Rgba::WHITE, rgb(120, 20, 20));
            return;
        }
        let Some(px) = ctx.layer_px() else { return };
        let view = s.rect();
        let Some((layer, drawn)) = self.render(s, view, px) else { return };
        ctx.set_backdrop(Some(layer));

        // Two lines: what's happening, then the keys with their settings.
        let time = self.sim.time();
        let on = |b: bool| if b { "[#8cf]on[/]" } else { "[#678]off[/]" };
        let resolution = match self.resolution {
            None => format!("auto {}%", (self.auto.scale() * 100.0).round()),
            Some(i) => format!("{}%", RESOLUTIONS[i] * 100.0),
        };
        let clock = if time.paused {
            format!("[#f84]paused[/] at step {}", time.ticks())
        } else {
            format!("step {}", time.ticks())
        };
        let status = format!(
            " caravan · [#fff]{}[/] fps at [#8cf]{resolution}[/] · {} entities: {} meshes, {} models, {} particle systems, \
             {} lights, {}k sprites · {clock} ",
            ctx.fps().round(),
            self.sim.world.entities().len(),
            drawn.meshes,
            drawn.models,
            drawn.particles,
            drawn.lights,
            drawn.budgeted / 1000,
        );
        let status = match &self.notice {
            Some(n) => format!("{status}· [#fc8]{n}[/] "),
            None => status,
        };
        let keys = format!(
            " [#fff]f[/] rate [#8cf]{} Hz[/] · [#fff]i[/] smoothing {} · [#fff][ ][/] time [#8cf]×{}[/] · \
             [#fff]space[/] pause · [#fff].[/] step · [#fff]c[/] follow {} · [#fff]h[/] lantern {} · [#fff]g[/] grass {} · \
             [#fff]b[/] bloom {} · [#fff]o[/] fog {} · [#fff]r[/] resolution · [#fff]v[/] free cam · [#fff]p[/] save · [#fff]l[/] reload scene · [#fff]q[/] quit ",
            RATES[self.rate],
            on(self.interpolate),
            SCALES[self.scale],
            on(self.follow),
            on(!self.lantern_hidden),
            on(self.grass),
            on(self.bloom),
            on(self.fog),
        );
        // In free cam the second line shows its own keys.
        let keys = match &self.fly {
            Some(fly) => format!(
                " [#fc8]free cam[/] · [#fff]W A S D[/] / [#fff]arrows[/] fly · [#fff]E Z[/] up, down · [#fff]drag[/] look · \
                 [#fff]wheel[/] speed [#8cf]{:.1} m/s[/] · [#fff]v[/] back to orbit · [#fff]space[/] pause · [#fff].[/] step · \
                 [#fff]g[/] grass · [#fff]h[/] lantern · [#fff]q[/] quit ",
                fly.speed
            ),
            None => keys,
        };
        let bar = Rect::new(0, 0, s.width(), 2);
        s.fill(bar, Cell::new(' ', Rgba::WHITE, Rgba::new(0, 0, 0, 160)));
        s.print_markup(pt(1, 0), &status, rgb(170, 180, 200), Rgba::TRANSPARENT);
        s.print_markup(pt(1, 1), &keys, rgb(140, 150, 170), Rgba::TRANSPARENT);
    }
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let config =
        Config { title: "a.engine · caravan".into(), cols: 160, rows: 50, fit_window: true, ..Default::default() };
    let mut caravan = Caravan::new();
    match sound::CaravanSound::open() {
        Ok(s) => caravan.sound = Some(s),
        Err(e) => eprintln!("caravan: silent: {e}"),
    }
    aengine::run(config, caravan)
}

/// The caravan's sound: wind over the hills, the campfire, the windmill's
/// sails creaking round, the cart rumbling on the road (its wood creaking,
/// the lantern clinking), and the walker's steps on the dirt road (from
/// the walk's animation events, through the ECS).
mod sound {
    use super::{CAMP, land_height};
    use aengine::audio::synth::{self, Pass, Samples};
    use aengine::audio::{Audio, Bus, Emitter, Sfx, Sound, Spatial};
    use aengine::raster::glam::{Quat, Vec3};

    fn load(name: &str) -> Result<Sound, String> {
        Sound::load(aengine::asset_path!(format!("sounds/kenney_rpg/{name}.ogg")))
    }

    /// Wheels on a dirt road: a low rumble with the bumps of stones (a
    /// seamless loop).
    fn rumble(secs: f32, seed: u64) -> Samples {
        let mut rng = synth::Rng::new(seed);
        let mut v = synth::brown(secs + 0.5, &mut rng);
        synth::filter(&mut v, Pass::Low, 260.0, 0.8);
        let mut out = Samples::mono(v);
        let mut t = 0.0;
        while t < secs {
            t += rng.range(0.08, 0.35);
            let mut bump = synth::sine(0.08, |x| 70.0 - 200.0 * x);
            synth::shape(&mut bump, synth::strike(0.002, 0.08));
            out.mix(&Samples::mono(bump), t, rng.range(0.2, 0.6), rng.signed() * 0.3);
        }
        out.looped(0.5).normalized(0.6)
    }

    pub struct CaravanSound {
        audio: Audio,
        steps: Sfx,
        creak: Sfx,
        clink: Sfx,
        cart: Emitter,
        mill: Emitter,
        _fire: Emitter,
        rng: synth::Rng,
        next_mill: f32,
        next_cart: f32,
    }

    impl CaravanSound {
        pub fn open() -> Result<Self, String> {
            let mut audio = Audio::open()?;
            let steps: Vec<Sound> = (0..10).map(|i| load(&format!("footstep0{i}"))).collect::<Result<_, _>>()?;
            // The road's dirt: the recorded step muffled a little, over grit.
            let dirt = steps.iter().enumerate().map(|(i, s)| {
                let mut out = s.samples().filtered(|v| synth::filter(v, Pass::Low, 3000.0, 0.7));
                out.scale(0.6);
                out.mix(&synth::gravel_step(i as u64 + 50), 0.0, 0.6, 0.0);
                out.normalized(0.7)
            });
            let steps = Sfx::made(dirt).vary(1.5, 2.0).gain(0.6);
            let creak = Sfx::new(vec![load("creak1")?, load("creak2")?]).vary(2.0, 3.0).gain(0.5);
            let clink = Sfx::new(vec![load("metalClick")?, load("metalLatch")?]).vary(2.0, 3.0).gain(0.25);
            let wind = Sfx::one(Sound::from_samples(&synth::wind(14.0, 9)).looping());
            audio.play(&wind, Bus::Ambience, 0.35, 0.0);
            let fire = Sfx::one(Sound::from_samples(&synth::fire(7.0, 31)).looping()).gain(0.7);
            let camp = CAMP + Vec3::Y * (land_height(CAMP.x, CAMP.z) + 0.3);
            let mut _fire = audio.emitter(Bus::Ambience, camp, Spatial { near: 1.0, far: 18.0, ..Spatial::default() });
            _fire.play(&fire);
            let mill = audio.emitter(
                Bus::Ambience,
                Vec3::new(0.0, 4.0, 0.0),
                Spatial { near: 2.0, far: 30.0, ..Spatial::default() },
            );
            let mut cart =
                audio.emitter(Bus::Effects, Vec3::ZERO, Spatial { near: 1.5, far: 25.0, ..Spatial::default() });
            cart.play(&Sfx::one(Sound::from_samples(&rumble(5.0, 3)).looping()));
            cart.set_gain(0.0, 0.0);
            Ok(Self {
                audio,
                steps,
                creak,
                clink,
                cart,
                mill,
                _fire,
                rng: synth::Rng::new(1),
                next_mill: 2.0,
                next_cart: 1.0,
            })
        }

        pub fn update(&mut self, steps: &[Vec3], cart: Option<Vec3>, speed: f32, ear: Vec3, rotation: Quat, dt: f32) {
            self.audio.set_listener(ear, rotation);
            let near = Spatial { near: 1.0, far: 20.0, ..Spatial::default() };
            for &at in steps {
                self.audio.play_at(&self.steps, Bus::Effects, at, near, 0.0);
            }
            // The cart: rumbling as fast as it rolls; now and then its wood
            // creaks or the lantern clinks on its hook.
            if let Some(at) = cart {
                self.cart.set_position(at + Vec3::Y * 0.4);
            }
            self.cart.set_gain((speed / 1.3).clamp(0.0, 1.5) * 0.8, 0.2);
            self.next_cart -= dt * (speed / 1.3).min(2.0);
            if self.next_cart <= 0.0 {
                self.next_cart = self.rng.range(0.8, 3.0);
                let sfx = if self.rng.unit() < 0.5 { &self.creak } else { &self.clink };
                if let Some(at) = cart {
                    self.audio.play_at(sfx, Bus::Effects, at + Vec3::Y * 0.8, near, 0.0);
                }
            }
            // The windmill's sails creak round.
            self.next_mill -= dt;
            if self.next_mill <= 0.0 {
                self.next_mill = self.rng.range(2.5, 5.0);
                self.mill.play(&self.creak);
            }
            self.audio.update();
        }
    }
}

/// Where the frame goes: the scene headless at 1080p, the camera circling,
/// frames pipelined as in the app (the next prepared while the GPU draws),
/// each part switched off in turn.
///
///     cargo test --release --example caravan -- --ignored --nocapture
#[cfg(test)]
mod bench {
    use super::*;
    use std::time::Instant;

    fn hide_all<C: Component>(c: &mut Caravan) {
        let w = &mut c.sim.world;
        let all: Vec<Entity> = w.query_filtered::<Entity, With<C>>().iter(w).collect();
        for e in all {
            c.set_hidden(e, true);
        }
    }

    fn scene() -> Option<Caravan> {
        let ctx = match aengine::render::gpu::headless_context() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("skipping caravan benchmark: {e}");
                return None;
            }
        };
        eprintln!("on {}", ctx.adapter);
        let mut c = Caravan::new();
        let r = Gpu3D::with_context(&ctx).unwrap();
        let scene = c.build(r).unwrap();
        c.scene = Some(scene);
        c.resolution = Some(0);
        Some(c)
    }

    /// The waymarkers came from their prefab file; the saved part of the
    /// scene saves and loads back the same; `l` puts back exactly what was
    /// there.
    /// The walker's footsteps reach the sound through the ECS (the walk's
    /// animation events), at its feet, about two a second at its pace.
    #[test]
    fn the_walker_is_heard() {
        let Some(mut c) = scene() else { return };
        let mut heard = 0;
        for _ in 0..180 {
            c.sim.frame(1.0 / 60.0);
            let steps = std::mem::take(&mut c.sim.world.resource_mut::<StepsHeard>().0);
            let w = &mut c.sim.world;
            let walker = w.query_filtered::<&GlobalTransform, With<Walker>>().iter(w).next().unwrap().translation();
            for p in &steps {
                assert!(Vec2::new(p.x - walker.x, p.z - walker.z).length() < 0.8, "at its feet: {p} vs {walker}");
            }
            heard += steps.len();
        }
        assert!((4..=12).contains(&heard), "{heard} steps in 3 s");
    }

    #[test]
    fn the_scene_saves_and_reloads() {
        let Some(mut c) = scene() else { return };
        let count = |w: &mut World| (w.query::<&MeshDraw>().iter(w).count(), w.entities().len());
        let w = &mut c.sim.world;
        assert_eq!(w.query_filtered::<Entity, With<Waymarker>>().iter(w).count(), 3);
        let before = count(&mut c.sim.world);
        let sc = c.scene.as_ref().unwrap();
        let roots = saved_roots(&mut c.sim.world);
        let saved = sc.registry.capture(&c.sim.world, &roots);
        let text = sc.registry.save(&saved).unwrap();
        assert_eq!(sc.registry.save(&sc.registry.load(&text).unwrap()).unwrap(), text);
        eprintln!("{} entities saved, {} KB of RON", saved.len(), text.len() / 1024);
        // Save, reload: same world.
        assert!(c.save_scene().starts_with("saved"), "{}", c.save_scene());
        let note = c.reload_scene();
        assert!(note.starts_with("reloaded"), "{note}");
        assert_eq!(count(&mut c.sim.world), before);
        // The sails still turn after a reload (Spin is saved).
        let w = &mut c.sim.world;
        assert!(w.query::<&Spin>().iter(w).count() > 0);
    }

    /// Everything hidden but the terrain, and the effects off.
    fn only_ground(c: &mut Caravan) {
        hide_all::<SpriteFieldDraw>(c);
        hide_all::<ParticleSource>(c);
        hide_all::<ModelDraw>(c);
        let w = &mut c.sim.world;
        let ground = w.query_filtered::<Entity, With<Land>>().iter(w).next();
        let meshes: Vec<Entity> = w.query_filtered::<Entity, With<MeshDraw>>().iter(w).collect();
        for e in meshes.into_iter().filter(|e| Some(*e) != ground) {
            c.set_hidden(e, true);
        }
        c.shadows = false;
        c.field = false;
        c.bloom = false;
        c.fog = false;
    }

    /// Milliseconds a frame over 120 pipelined frames, and the CPU's part.
    fn time(c: &mut Caravan) -> (f64, f64) {
        let frames = 120;
        let mut start = Instant::now();
        let mut cpu = 0.0;
        for f in 0..frames + 10 {
            if f == 10 {
                c.scene.as_ref().unwrap().r.wait();
                start = Instant::now();
            }
            let t = Instant::now();
            c.orbit.yaw += 0.01;
            c.sim.frame(1.0 / 60.0);
            c.render(&mut Grid::new(240, 68), Rect::new(0, 0, 240, 68), (1920, 1080));
            if f >= 10 {
                cpu += t.elapsed().as_secs_f64() * 1e3;
            }
        }
        c.scene.as_ref().unwrap().r.wait();
        (start.elapsed().as_secs_f64() * 1e3 / frames as f64, cpu / frames as f64)
    }

    #[test]
    #[ignore]
    fn where_the_frame_goes() {
        type Change = fn(&mut Caravan);
        let variants: [(&str, Change); 15] = [
            ("everything", |_| {}),
            ("half the sprites", |c| c.sim.world.resource_mut::<SpriteBudgetRes>().budget.total = SPRITES / 2),
            ("at 75%", |c| c.resolution = Some(1)),
            ("no grass", |c| hide_all::<SpriteFieldDraw>(c)),
            ("no particles", |c| hide_all::<ParticleSource>(c)),
            ("no walker", |c| hide_all::<ModelDraw>(c)),
            ("no shadows", |c| c.shadows = false),
            ("no ground field", |c| c.field = false),
            ("no bloom", |c| c.bloom = false),
            ("no fog", |c| c.fog = false),
            ("no point lights", |c| hide_all::<Flicker>(c)),
            ("no surface glyphs", |c| {
                let w = &mut c.sim.world;
                for mut d in w.query::<&mut MeshDraw>().iter_mut(w) {
                    d.material.glyphs = None;
                }
            }),
            ("only the ground", only_ground),
            ("only the ground, one layer", |c| {
                only_ground(c);
                let w = &mut c.sim.world;
                for mut d in w.query_filtered::<&mut MeshDraw, With<Land>>().iter_mut(w) {
                    d.material.splat = None;
                }
            }),
            ("only the ground, no glyphs", |c| {
                only_ground(c);
                let w = &mut c.sim.world;
                for mut d in w.query_filtered::<&mut MeshDraw, With<Land>>().iter_mut(w) {
                    d.material.glyphs = None;
                }
            }),
        ];
        let mut base = 0.0;
        let only = std::env::var("AE_BENCH_ONLY").unwrap_or_default();
        for (name, change) in variants.into_iter().filter(|(n, _)| n.contains(only.as_str())) {
            let Some(mut c) = scene() else { return };
            change(&mut c);
            let (ms, cpu) = time(&mut c);
            if base == 0.0 {
                base = ms;
            }
            eprintln!("{name:20} {ms:5.1} ms ({:3.0} fps)  {:+5.1} ms   cpu {cpu:4.1} ms", 1000.0 / ms, ms - base);
        }
    }
}
