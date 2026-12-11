//! The M4 style test: a night hill in glyphs. A meadow of wind-swept
//! stroke grass climbs to high ground where a ring of mossy stone pillars
//! stands around a fire; a glyph moon hangs behind the ruin. A stand-in
//! figure carrying a lantern walks the trail up and around the fire, and
//! a follow camera glides after it, opening on the whole valley and
//! zooming in close.
//!
//!     cargo run --release --example night_garden
//!
//! The figure walks with physics (`ae_physics`): the hill is its ground,
//! pillars, lintel stones, the signpost and the fire stop it, the rubble
//! is loose blocks it shoves aside, and the camera stays out of the stone.
//! The fox by the fire (the Khronos sample Fox, see
//! assets/models/CREDITS.md) has a mind of its own (`ae_ai`): it sees the
//! figure (a wide cone from low eyes, not through stone) and hears its
//! footsteps, and by utility scores follows it, searches where it last
//! noticed it, sniffs about when it stands still, rests beside it, or goes
//! home to the fire; it walks there with `ae_nav`, round the pillars and
//! the rubble, running when far behind. The status line says what it's
//! doing.
//!
//! Arrows / WASD: walk (relative to the camera; the figure walks its trail
//! by itself after a few idle seconds, or press o) · space: jump · mouse: drag to orbit,
//! wheel to zoom · 1 / 2 / 3: wide / mid / close shot · c: cinematic (the
//! shot changes by itself) · g: grass · b: bloom · f: fog · r: resolution
//! (auto by default: fewer pixels where the scene gets heavy, like close to
//! the ruin, to hold 60 fps; or fixed 100 / 75 / 50%)
//! · p: pause · q: quit.
//!
//! Needs the GPU window (the picture goes straight to the screen); in a
//! terminal it says so and quits.

use std::f32::consts::{PI, TAU};

use aengine::ai::{Curve, Fsm, Noise, Noticeable, Perception, Senses, Utility, add_perception, consider};
use aengine::app::actions::{Binding, InputMap};
use aengine::asset::{Humanoid, Model, Play, Player};
use aengine::core::{PadAxis, PadButton};
use aengine::fx::Shake;
use aengine::gpu3d::{
    AsciiSprite, FieldLayers, FieldPush, GlyphSprite, Gpu3D, GrassLayer, GroundField, MeshId, ParticleEmitter,
    Particles, SpriteBatch, SpriteStyle, Wind,
};
use aengine::gpu3d::{Bloom, DynamicScale, GpuModel};
use aengine::nav::{NavAgent, NavGrid, NavSettings, Navigation, add_navigation};
use aengine::physics::{Body, CharacterController, CharacterMove, CharacterState, Collider, Physics, add_physics};
use aengine::prelude::*;
use aengine::raster::glam::{Mat4, Quat, Vec2, Vec3};
use aengine::raster::{CameraPath, FirstPerson, Isometric};
use aengine::raster::{
    Fog, Follow, GlyphMapping, GlyphSetId, Heightmap, Light, Material, Mesh, Orbit, Shadow, SurfaceGlyphs, Texture,
    TextureId,
};
use aengine::world::bevy_ecs::entity::Entity;
use aengine::world::{GlobalTransform, Interpolated, Sim, Transform};

/// The ruin's centre on the hilltop, and the hilltop's height.
const RUIN: Vec2 = Vec2::new(0.0, -9.0);
const HILL: f32 = 4.2;
/// Flat top radius, and where the slope reaches the meadow.
const TOP: f32 = 4.6;
const FOOT: f32 = 13.0;
const RING: f32 = 3.4;
/// Pillar heights around the ring, from +x turning toward +z (0 = gone:
/// the way in, facing the meadow).
const PILLARS: [f32; 8] = [3.0, 1.1, 0.0, 1.6, 3.0, 3.0, 3.1, 3.1];
/// Pillars carrying a lintel across to the next one.
const LINTELS: [usize; 2] = [4, 6];
const GRASS: usize = 110_000;
const FIREFLIES: usize = 80;
const SCALES: [f32; 3] = [1.0, 0.75, 0.5];
/// Camera distance of the wide, mid and close shots.
const SHOTS: [f32; 3] = [30.0, 8.5, 2.4];
const WALK_SPEED: f32 = 1.2;
/// The body's clips (see `Humanoid::build`).
const IDLE_CLIP: usize = 0;
const WALK: usize = 1;
/// Seconds without input before the figure walks its trail again.
const IDLE: f32 = 4.0;
/// The trail (xz): up from the meadow, in through the gap, round the fire,
/// out and back down.
/// A signpost beside the trail's first bend, facing back down to the meadow.
const SIGN: Vec2 = Vec2::new(7.2, 2.7);
const SIGN_BOARD: [&str; 4] = ["╔══════════════╗", "║  old ruin  ↑ ║", "║  meadow    ↓ ║", "╚══════════════╝"];
/// Stroke weights (font pixels added on each side of every stroke, at the
/// 32 px the art is drawn with): bold reads from afar, 0 is the font as is.
const SIGN_WEIGHT: f32 = 0.5;

/// ASCII art as a grid: `rows` printed in `fg` on `bg` (transparent: the
/// art stands free), with `eyes` (char, color) recolored.
fn art(rows: &[&str], fg: Rgba, bg: Rgba, eyes: Option<(char, Rgba)>) -> Grid {
    let w = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0) as i32;
    let mut g = Grid::new(w, rows.len() as i32);
    g.fill(g.rect(), Cell::TRANSPARENT);
    for (y, row) in rows.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            let fg = match eyes {
                Some((e, col)) if c == e => col,
                _ => fg,
            };
            let bg = if c == ' ' && bg.a == 0 { Rgba::TRANSPARENT } else { bg };
            g.set(pt(x as i32, y as i32), Cell::new(c, fg, bg));
        }
    }
    g
}

const TRAIL: [Vec2; 13] = [
    Vec2::new(4.0, 8.0),
    Vec2::new(6.0, 3.0),
    Vec2::new(4.5, -1.5),
    Vec2::new(1.5, -4.2),
    Vec2::new(0.0, -6.0),
    Vec2::new(1.7, -8.4),
    Vec2::new(0.6, -10.7),
    Vec2::new(-1.6, -9.9),
    Vec2::new(-1.4, -7.6),
    Vec2::new(-0.4, -5.0),
    Vec2::new(-3.5, -2.0),
    Vec2::new(-5.0, 3.0),
    Vec2::new(-1.0, 9.0),
];

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The land: a meadow rolling gently, rising to a flat hilltop, with a
/// higher ridge behind and far hills all round for a skyline.
fn land(x: f32, z: f32) -> f32 {
    let p = Vec2::new(x, z);
    let hill = HILL * (1.0 - smoothstep(TOP, FOOT, p.distance(RUIN)));
    let ridge = 7.5 * (-(Vec2::new((x + 10.0) * 0.6, z + 25.0)).length_squared() / 90.0).exp();
    // Far hills: a broken ring rising beyond the valley.
    let a = (z + 6.0).atan2(x);
    let far = smoothstep(36.0, 58.0, p.distance(Vec2::new(0.0, -6.0)))
        * (9.0 + 4.0 * (a * 3.0).sin() + 2.5 * (a * 7.0 + 1.0).sin() + 1.2 * (a * 13.0).cos());
    let flat = smoothstep(TOP, TOP + 3.0, p.distance(RUIN));
    let roll = 0.35 * (x * 0.4 + 1.0).sin() * (z * 0.33).cos() + 0.12 * (x * 1.1).cos() * (z * 0.9 + 2.0).sin();
    // The hilltop stays flat; the rest rolls.
    hill + (ridge + roll) * flat + far
}

/// How high a camera at `eye` must be to see `target` over the ground
/// (`margin` above every point between).
fn clear_height(land: &Heightmap, target: Vec3, eye: Vec3, margin: f32) -> f32 {
    let mut need = land.height_at(eye.x, eye.z) + margin;
    for k in 1..=24 {
        let f = k as f32 / 24.0;
        let p = target.lerp(eye, f);
        let ground = land.height_at(p.x, p.z) + margin;
        // The line from the target through this point must pass above it.
        need = need.max(target.y + (ground - target.y) / f);
    }
    need
}

/// Distance from `p` to the trail.
fn trail_distance(p: Vec2) -> f32 {
    (0..TRAIL.len())
        .map(|i| {
            let (a, b) = (TRAIL[i], TRAIL[(i + 1) % TRAIL.len()]);
            let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            p.distance(a + (b - a) * t)
        })
        .fold(f32::MAX, f32::min)
}

fn pillar_at(i: usize) -> Vec2 {
    let a = i as f32 / PILLARS.len() as f32 * TAU;
    RUIN + Vec2::new(a.cos(), a.sin()) * RING
}

/// The ruin's stone, 2 m across (placed by world position): courses of
/// blocks, each its own shade with dark joints, and patches of moss.
fn moss_texture() -> Texture {
    let blocks = aengine::raster::texgen::bricks(256, 8, 4);
    Texture::from_fn(256, 256, |x, y| {
        let stone = blocks.sample(Vec2::new((x as f32 + 0.5) / 256.0, (y as f32 + 0.5) / 256.0)).truncate()
            * Vec3::new(0.62, 0.6, 0.56);
        let (fx, fy) = (x as f32 * std::f32::consts::TAU / 256.0, y as f32 * std::f32::consts::TAU / 256.0);
        // Tileable patches: sums of whole waves across the tile.
        let n = ((fx * 2.0).sin() * (fy * 3.0).cos() + (fx * 3.0 + fy * 2.0).sin() + (fx * 5.0 - fy).cos() * 0.5) / 2.5;
        let m = ((n - 0.2) * 4.0).clamp(0.0, 1.0);
        let moss = Vec3::new(0.2, 0.48, 0.24) * (0.6 + 0.8 * stone.x);
        stone.lerp(moss, m).extend(1.0)
    })
}

/// The physics world: the hill, the ruin's solid stones (pillars,
/// lintels, the fallen pillar, the paving), the fire and the signpost as
/// fixed scenery, the rubble as loose blocks, and the walker.
/// Where the fox waits by the fire (from the fire).
const FOX_SPOT: Vec3 = Vec3::new(0.95, 0.0, 0.7);
/// Further than this from where it's going the fox runs (m).
const FOX_RUN: f32 = 4.0;
/// The Fox model (centimetres): scaled to about a metre nose to tail.
const FOX_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/models/fox/fox.glb");
const FOX_SCALE: f32 = 0.0065;
/// Its run is authored slow (a lazy lope at 1x, as the model viewer found).
const FOX_RUN_PACE: f32 = 1.7;

/// What the player can do (bound to keys, mouse and gamepad in
/// `controls()`; rebound on the controls screen, `k`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Forward,
    Back,
    Left,
    Right,
    Jump,
    LookLeft,
    LookRight,
    LookUp,
    LookDown,
    ZoomIn,
    ZoomOut,
    Trail,
    Pause,
    View,
    Controls,
    Quit,
    // The controls screen.
    MenuUp,
    MenuDown,
    MenuPick,
    MenuBack,
    MenuReset,
}

/// The actions the controls screen lists (rebindable).
const PLAY_ACTS: [Act; 16] = [
    Act::Forward,
    Act::Back,
    Act::Left,
    Act::Right,
    Act::Jump,
    Act::LookLeft,
    Act::LookRight,
    Act::LookUp,
    Act::LookDown,
    Act::ZoomIn,
    Act::ZoomOut,
    Act::Trail,
    Act::Pause,
    Act::View,
    Act::Controls,
    Act::Quit,
];

/// The default bindings: keyboard and mouse, and a gamepad (left stick
/// walks, right stick looks).
fn controls() -> InputMap<Act> {
    use Binding::{Axis, Key as K, Mouse, Pad, Scroll};
    let c = |ch| K(Key::Char(ch));
    let play = [
        (Act::Forward, vec![c('w'), K(Key::Up), Axis(PadAxis::LeftY, true)]),
        (Act::Back, vec![c('s'), K(Key::Down), Axis(PadAxis::LeftY, false)]),
        (Act::Left, vec![c('a'), K(Key::Left), Axis(PadAxis::LeftX, false)]),
        (Act::Right, vec![c('d'), K(Key::Right), Axis(PadAxis::LeftX, true)]),
        (Act::Jump, vec![c(' '), Pad(PadButton::South)]),
        (Act::LookLeft, vec![c('z'), Axis(PadAxis::RightX, false)]),
        (Act::LookRight, vec![c('x'), Axis(PadAxis::RightX, true)]),
        (Act::LookUp, vec![Axis(PadAxis::RightY, true)]),
        (Act::LookDown, vec![Axis(PadAxis::RightY, false)]),
        (Act::ZoomIn, vec![Scroll(true), Pad(PadButton::RightBumper)]),
        (Act::ZoomOut, vec![Scroll(false), Pad(PadButton::LeftBumper)]),
        (Act::Trail, vec![c('o'), Pad(PadButton::North)]),
        (Act::Pause, vec![c('p'), Pad(PadButton::Start)]),
        (Act::View, vec![c('v'), Pad(PadButton::RightStick)]),
        (Act::Controls, vec![c('k'), Pad(PadButton::Select)]),
        (Act::Quit, vec![c('q'), K(Key::Escape)]),
    ];
    let menu = [
        (Act::MenuUp, vec![K(Key::Up), c('w'), Pad(PadButton::DPadUp), Axis(PadAxis::LeftY, true)]),
        (Act::MenuDown, vec![K(Key::Down), c('s'), Pad(PadButton::DPadDown), Axis(PadAxis::LeftY, false)]),
        (Act::MenuPick, vec![K(Key::Enter), Pad(PadButton::South), Mouse(aengine::core::MouseButton::Left)]),
        (Act::MenuBack, vec![K(Key::Escape), c('k'), Pad(PadButton::East), Pad(PadButton::Select)]),
        (Act::MenuReset, vec![K(Key::Delete), K(Key::Backspace), Pad(PadButton::West)]),
    ];
    let names = [
        (Act::Forward, "walk forward"),
        (Act::Back, "walk back"),
        (Act::Left, "walk left"),
        (Act::Right, "walk right"),
        (Act::Jump, "jump"),
        (Act::LookLeft, "look left"),
        (Act::LookRight, "look right"),
        (Act::LookUp, "look up"),
        (Act::LookDown, "look down"),
        (Act::ZoomIn, "zoom in"),
        (Act::ZoomOut, "zoom out"),
        (Act::Trail, "walk the trail"),
        (Act::Pause, "pause"),
        (Act::View, "change view"),
        (Act::Controls, "controls"),
        (Act::Quit, "quit"),
        (Act::MenuUp, "menu_up"),
        (Act::MenuDown, "menu_down"),
        (Act::MenuPick, "menu_pick"),
        (Act::MenuBack, "menu_back"),
        (Act::MenuReset, "menu_reset"),
    ];
    let mut m = InputMap::new();
    for (a, n) in names {
        m = m.action(a, &n.replace(' ', "_"));
    }
    m = m.context("play", false).context("menu", true);
    for (a, bs) in play {
        for b in bs {
            m = m.bind("play", a, b);
        }
    }
    for (a, bs) in menu {
        for b in bs {
            m = m.bind("menu", a, b);
        }
    }
    m.set_active("menu", false);
    m
}

/// Where rebound controls are kept between runs.
fn controls_file() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None; // (tests leave the player's controls alone)
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    Some(base.join("aengine").join("night_garden.keys"))
}

/// How the garden is seen (`v` cycles).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    /// Behind the figure (`Follow`, kept out of the stones).
    Follow,
    /// Through the figure's eyes (`FirstPerson`).
    Eyes,
    /// From above at an angle, orthographic (`Isometric`); z / x turn it.
    Isometric,
    /// A slow flight round the ruin (`CameraPath`).
    Flyover,
}

impl View {
    fn next(self) -> View {
        match self {
            View::Follow => View::Eyes,
            View::Eyes => View::Isometric,
            View::Isometric => View::Flyover,
            View::Flyover => View::Follow,
        }
    }

    fn name(self) -> &'static str {
        match self {
            View::Follow => "follow",
            View::Eyes => "first person",
            View::Isometric => "isometric",
            View::Flyover => "flyover",
        }
    }
}

/// The flyover: round the ruin, low between the far pillars' gaps and high
/// over the hill, banking a little; a loop of about 50 s.
fn flyover(land: &Heightmap) -> CameraPath {
    let centre = land.ground(RUIN.x, RUIN.y);
    let mut path = CameraPath::new();
    for i in 0..10 {
        let a = i as f32 / 10.0 * std::f32::consts::TAU + 0.4;
        let (r, h, fov, roll) = match i % 3 {
            0 => (8.5, 1.6, 50.0, 0.03),
            1 => (12.0, 4.5, 40.0, -0.02),
            _ => (16.0, 2.6, 34.0, 0.0),
        };
        let xz = RUIN + Vec2::new(a.cos(), a.sin()) * r;
        let at = Vec3::new(xz.x, land.ground(xz.x, xz.y).y.max(centre.y - 2.0) + h, xz.y);
        // Looking at the fire, a little ahead along the way round.
        let ahead = Vec2::new(-a.sin(), a.cos()) * 1.5;
        let target = centre + Vec3::new(ahead.x, 0.9, ahead.y);
        path = path.key(i as f32, at, target).lens(fov, roll);
    }
    path.looped(1.0).even_pace(50.0)
}

/// The controls screen: the row picked, and whether it waits for the
/// input to bind to it.
#[derive(Clone, Copy, Debug, Default)]
struct ControlsScreen {
    row: usize,
    listening: bool,
    /// What happened last (shown at the bottom).
    note: Option<&'static str>,
}

/// The world the figure walks in.
struct World3 {
    sim: Sim,
    walker: Entity,
    ground: Entity,
    rubble: Vec<(Entity, f32)>,
    fox: Entity,
}

fn build_world(land: &Heightmap, start: Vec3) -> World3 {
    let mut sim = Sim::new();
    add_physics(&mut sim);
    add_navigation(&mut sim);
    add_perception(&mut sim);
    let w = &mut sim.world;
    let ground = w.spawn((Transform::IDENTITY, Collider::terrain(land))).id();
    let top = land.height_at(RUIN.x, RUIN.y);
    w.spawn((Transform::from_xyz(RUIN.x, top - 0.05, RUIN.y), Collider::cylinder(0.08, RING + 0.5)));
    for (i, &h) in PILLARS.iter().enumerate() {
        if h > 0.0 {
            let at = pillar_at(i);
            w.spawn((Transform::from_xyz(at.x, top + h / 2.0, at.y), Collider::cylinder(h / 2.0, 0.42)));
        }
    }
    for &i in &LINTELS {
        let (a, b) = (pillar_at(i), pillar_at((i + 1) % PILLARS.len()));
        let h = PILLARS[i].min(PILLARS[(i + 1) % PILLARS.len()]);
        let (mid, along) = ((a + b) / 2.0, b - a);
        w.spawn((
            Transform::from_xyz(mid.x, top + h + 0.22, mid.y)
                .with_rotation(Quat::from_rotation_y(-along.y.atan2(along.x))),
            Collider::cuboid(Vec3::new((along.length() + 0.9) / 2.0, 0.22, 0.31)),
        ));
    }
    let fallen = pillar_at(1) + Vec2::new(1.0, 0.9);
    w.spawn((
        Transform::from_translation(land.ground(fallen.x, fallen.y) + Vec3::Y * 0.3)
            .with_rotation(Quat::from_rotation_y(0.7) * Quat::from_rotation_z(PI / 2.0)),
        Collider::cylinder(0.85, 0.42),
    ));
    // The fire and its ring of stones: walked around, not through.
    let fire = land.ground(RUIN.x, RUIN.y);
    w.spawn((Transform::from_translation(fire + Vec3::Y * 0.2), Collider::cylinder(0.25, 0.6)));
    let post = land.ground(SIGN.x, SIGN.y);
    w.spawn((Transform::from_translation(post + Vec3::Y * 0.6), Collider::cylinder(0.6, 0.08)));
    // Rubble around the ring: loose stone blocks (about 2.3 t a cubic
    // metre) the figure can shove.
    let mut rng = Rng::new(3);
    let mut rubble = Vec::new();
    for _ in 0..14 {
        let a = rng.range_f32(0.0, TAU);
        let d = RING + rng.range_f32(-0.6, 1.6);
        let p = RUIN + Vec2::new(a.cos(), a.sin()) * d;
        let size = rng.range_f32(0.15, 0.45);
        let (turn, tilt) = (rng.range_f32(0.0, TAU), rng.range_f32(-0.3, 0.3));
        if trail_distance(p) < 0.6 {
            continue;
        }
        let e = w
            .spawn((
                Transform::from_translation(land.ground(p.x, p.y) + Vec3::Y * size * 0.6)
                    .with_rotation(Quat::from_rotation_y(turn) * Quat::from_rotation_x(tilt)),
                Body::Dynamic,
                Collider::cuboid(Vec3::new(0.7, 0.5, 0.5) * size).density(2300.0).friction(0.9),
                Interpolated::default(),
            ))
            .id();
        rubble.push((e, size));
    }
    let walker = w
        .spawn((
            Transform::from_translation(start),
            CharacterController { radius: 0.22, height: 1.6, mass: 80.0, ..CharacterController::default() },
            Noticeable { height: 1.0 },
            Interpolated::default(),
        ))
        .id();
    // The fox: a small character that walks itself (navigation) after the
    // figure, round the pillars, the fire and the rubble.
    let fox = w
        .spawn((
            Transform::from_translation(fire + FOX_SPOT),
            CharacterController { radius: 0.2, height: 0.5, step: 0.3, mass: 6.0, ..CharacterController::default() },
            NavAgent::new(1.8).arriving(0.25, 0.6),
            // Low eyes and a wide view (a fox sees most of the way round);
            // what it saw it remembers a while.
            Senses { range: 22.0, fov: 230f32.to_radians(), near: 1.5, eye: 0.35, memory: 15.0, ..Senses::default() },
            Interpolated::default(),
        ))
        .id();
    // The walkable ground over the trail and the ruin, sampled from the
    // scenery once it is in the physics world.
    sim.frame(1.0 / 60.0);
    // (All the land, so the fox follows anywhere in the meadow.)
    let settings = NavSettings { cell: 0.3, height: 0.5, step: 0.3, top: 30.0, depth: 60.0, ..NavSettings::default() };
    let (lo, hi) = (land.origin + Vec2::ONE, land.origin + Vec2::splat(land.size - 1.0));
    let grid = NavGrid::from_physics(sim.world.resource::<Physics>(), lo, hi, settings);
    sim.world.insert_resource(Navigation(grid));
    World3 { sim, walker, ground, rubble, fox }
}

/// The stand-in figure: walks where it's told, turning smoothly, its
/// limbs swinging with the distance covered.
struct Figure {
    pos: Vec3,
    /// Which way it faces (unit, horizontal).
    facing: Vec3,
    /// How fast it walks now (eases toward the goal speed).
    speed: f32,
    /// Next trail point when walking by itself.
    next: usize,
}

impl Figure {
    /// Walk toward `dir` (horizontal, length 0..1) for `dt` seconds: the
    /// velocity it wants over the ground (the physics moves it).
    fn walk(&mut self, dir: Vec3, dt: f32) -> Vec3 {
        let want = dir.length().min(1.0) * WALK_SPEED;
        self.speed += (want - self.speed) * (1.0 - (-dt * 6.0).exp());
        if dir.length_squared() > 1e-6 {
            let d = dir.normalize();
            // Turn toward it (quickly, but not in one frame).
            let k = 1.0 - (-dt * 8.0).exp();
            self.facing = (self.facing + (d - self.facing) * k).normalize_or(d);
        }
        self.facing * self.speed
    }

    /// Follow the trail: head for the next point, move on when close.
    fn autopilot(&mut self) -> Vec3 {
        let here = Vec2::new(self.pos.x, self.pos.z);
        if here.distance(TRAIL[self.next]) < 0.6 {
            self.next = (self.next + 1) % TRAIL.len();
        }
        let d = TRAIL[self.next] - here;
        Vec3::new(d.x, 0.0, d.y).normalize_or_zero()
    }
}

/// The fox's body and how it moves: the model, its clips (Survey, Walk,
/// Run: index and the ground speed each keeps its feet planted at), the
/// player fading between them, and where it faces.
struct Fox {
    entity: Entity,
    model: Model,
    player: Player,
    facing: Vec3,
    /// Raises the model so its paws are on the ground (m).
    lift: f32,
    idle: usize,
    walk: (usize, f32),
    run: (usize, f32),
    /// What it is doing, and what it weighs to choose.
    mind: Fsm<FoxDo>,
    choices: Utility<FoxView, FoxDo>,
    /// Where it sniffs about next (picked near the figure).
    sniff: Vec3,
    sniff_t: f32,
    /// Where its eyes look, and the time it has been looking about.
    look: Vec3,
    glance: f32,
    /// How long the figure has stood still (s).
    still: f32,
    rng: Rng,
}

/// What the fox can be doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FoxDo {
    /// After the figure, seen walking off.
    Follow,
    /// To where it last saw or heard the figure.
    Search,
    /// About near the figure standing still, nose down.
    Sniff,
    /// Beside the figure, looking about.
    Rest,
    /// Back to its place by the fire (it knows of no one).
    Home,
}

impl FoxDo {
    fn name(self) -> &'static str {
        match self {
            FoxDo::Follow => "following",
            FoxDo::Search => "searching",
            FoxDo::Sniff => "sniffing about",
            FoxDo::Rest => "resting",
            FoxDo::Home => "going home",
        }
    }
}

/// What the fox goes by when it chooses.
struct FoxView {
    /// The figure in sight now; known at all (seen or heard lately).
    seen: bool,
    known: bool,
    /// Distance to where the figure is (or was last noticed).
    dist: f32,
    /// How long the figure has stood still (s).
    still: f32,
    /// Distance to its place by the fire.
    from_home: f32,
}

impl Fox {
    /// What it weighs: each choice scores by multiplying its
    /// considerations (see `ae_ai::Utility`).
    fn choices() -> Utility<FoxView, FoxDo> {
        let seen = |v: &FoxView| v.seen as u8 as f32;
        Utility::new()
            .option(
                FoxDo::Follow,
                1.0,
                [
                    consider(seen),
                    // Far, or the figure on the move.
                    consider(|v: &FoxView| {
                        Curve::smooth(1.6, 3.2).eval(v.dist).max(Curve::below(0.3).eval(v.still) * 0.5)
                    }),
                ],
            )
            .option(
                FoxDo::Search,
                0.9,
                [
                    consider(|v: &FoxView| (v.known && !v.seen) as u8 as f32),
                    consider(|v: &FoxView| Curve::linear(0.4, 1.2).eval(v.dist)),
                ],
            )
            .option(
                FoxDo::Sniff,
                0.7,
                [
                    consider(seen),
                    consider(|v: &FoxView| Curve::below(4.0).eval(v.dist)),
                    consider(|v: &FoxView| Curve::smooth(1.5, 4.0).eval(v.still)),
                ],
            )
            // (Only by a figure standing still: beside one walking on it
            // follows, or it would stop and go.)
            .option(
                FoxDo::Rest,
                0.4,
                [
                    consider(seen),
                    consider(|v: &FoxView| Curve::below(3.0).eval(v.dist)),
                    consider(|v: &FoxView| Curve::smooth(0.3, 0.6).eval(v.still)),
                ],
            )
            .option(FoxDo::Home, 0.2, [consider(|v: &FoxView| (!v.known) as u8 as f32)])
    }

    fn doing(&self) -> FoxDo {
        self.mind.state()
    }

    /// Choose what to do from what it knows of the figure (`known`), and
    /// where to go about it, at what speed.
    fn think(
        &mut self,
        known: Option<aengine::ai::Sighting>,
        at: Vec3,
        figure: &Figure,
        home: Vec3,
        dt: f32,
    ) -> (Option<Vec3>, f32) {
        self.still = if figure.speed < 0.1 { self.still + dt } else { 0.0 };
        let target = known.map(|k| k.at);
        let view = FoxView {
            seen: known.is_some_and(|k| k.seen),
            known: known.is_some(),
            dist: target.map_or(f32::INFINITY, |t| t.distance(at)),
            still: self.still,
            from_home: home.distance(at),
        };
        let pick = *self.choices.choose(&view).unwrap_or(&FoxDo::Rest);
        self.mind.go(pick);
        let (walk, run) = (self.walk.1, self.run.1);
        // Faster than the figure's walk to keep up; its own run far behind.
        let keep_up = if view.dist > FOX_RUN { run } else { (WALK_SPEED * 1.1).max(walk) };
        let out = match pick {
            FoxDo::Follow => (target.map(|t| t - figure.facing * 0.9), keep_up),
            FoxDo::Search => (target, keep_up),
            FoxDo::Sniff => {
                // A new spot near the figure every few seconds.
                self.sniff_t -= dt;
                if self.mind.entered() || self.sniff_t <= 0.0 || self.sniff.distance(at) < 0.3 {
                    let a = self.rng.range_f32(0.0, TAU);
                    let d = self.rng.range_f32(1.0, 2.5);
                    let t = target.unwrap_or(at);
                    self.sniff = t + Vec3::new(a.cos() * d, 0.0, a.sin() * d);
                    self.sniff_t = 3.5;
                }
                (Some(self.sniff), walk * 0.8)
            }
            FoxDo::Rest => (None, walk),
            FoxDo::Home => ((view.from_home > 0.4).then_some(home), walk),
        };
        // Standing, it looks about (as its Survey clip does); going, ahead.
        self.look = if out.0.is_none() || (pick == FoxDo::Home && view.from_home <= 0.4) {
            self.glance += dt;
            let a = (self.glance * 0.9).sin() * 1.6;
            let (s, c) = a.sin_cos();
            Vec3::new(self.facing.x * c - self.facing.z * s, 0.0, self.facing.x * s + self.facing.z * c)
        } else {
            self.facing
        };
        self.mind.tick(dt);
        out
    }

    fn new(entity: Entity) -> Self {
        let mut model = Model::load(FOX_PATH).expect("the fox model (assets/models/fox)");
        let clip = |name: &str| model.animations.iter().position(|a| a.name == name).unwrap_or(0);
        let (idle, walk, run) = (clip("Survey"), clip("Walk"), clip("Run"));
        let speed = |c: usize, pace: f32| (model.stride(c).speed * FOX_SCALE * pace).max(0.1);
        let (walk_speed, run_speed) = (speed(walk, 1.0), speed(run, FOX_RUN_PACE));
        model.mark_footsteps(walk);
        model.mark_footsteps(run);
        let lift = -model.bounds().0.y * FOX_SCALE;
        let mut player = Player::new();
        player.play(&model, 0, idle, Play::default());
        Self {
            entity,
            model,
            player,
            facing: Vec3::new(-0.6, 0.0, -0.8),
            lift,
            idle,
            walk: (walk, walk_speed),
            run: (run, run_speed),
            mind: Fsm::new(FoxDo::Home),
            choices: Self::choices(),
            sniff: Vec3::ZERO,
            sniff_t: 0.0,
            look: Vec3::NEG_Z,
            glance: 0.0,
            still: 0.0,
            rng: Rng::new(17),
        }
    }

    /// Animate for its velocity over the ground: looking about when still,
    /// walking or running at the pace that matches its speed, turning to
    /// where it goes.
    fn update(&mut self, velocity: Vec3, dt: f32) {
        let v = Vec2::new(velocity.x, velocity.z);
        let speed = v.length();
        let now = self.player.current(0).map(|(c, _)| c);
        let (walk, run) = (self.walk, self.run);
        // (Apart thresholds both ways, so it doesn't flicker between clips.)
        let clip = match now {
            _ if speed < 0.08 => self.idle,
            Some(c) if c == run.0 && speed > (walk.1 + run.1) * 0.4 => run.0,
            _ if speed > (walk.1 + run.1) * 0.5 => run.0,
            _ => walk.0,
        };
        let play = if clip == run.0 {
            Play::default().fade(0.3).speed(FOX_RUN_PACE * (speed / run.1).clamp(0.6, 1.6))
        } else if clip == walk.0 {
            Play::default().fade(0.3).speed((speed / walk.1).clamp(0.4, 2.0))
        } else {
            Play::default().fade(0.5)
        };
        if now != Some(clip) || clip != self.idle {
            self.player.play(&self.model, 0, clip, play);
        }
        if speed > 0.1 {
            let d = Vec3::new(v.x, 0.0, v.y) / speed;
            let k = 1.0 - (-dt * 7.0).exp();
            self.facing = (self.facing + (d - self.facing) * k).normalize_or(d);
        }
        self.player.update(&self.model, dt);
    }
}

struct Scene {
    r: Gpu3D,
    ground: MeshId,
    pillar: MeshId,
    floor: MeshId,
    cube: MeshId,
    /// Stones of a few shapes (`Mesh::rock`).
    stones: Vec<MeshId>,
    ball: MeshId,
    body: GpuModel,
    grass: SpriteBatch,
    flowers: SpriteBatch,
    grass_set: GlyphSetId,
    flower_set: GlyphSetId,
    spark_set: GlyphSetId,
    /// ASCII art standing in the world: the signpost's board.
    sign: AsciiSprite,
    fox: GpuModel,
    fur: GlyphSetId,
    /// The fire (GPU particles): flames and embers on the wind, their
    /// glyphs cooling `*` `+` `.`.
    fire: [Particles; 2],
    cooling: GlyphSetId,
    /// Dust where the figure's feet land: one-shot puffs used in turn.
    dust: Vec<Particles>,
    next_dust: usize,
    puffs: GlyphSetId,
    ramp: GlyphSetId,
    stone: GlyphSetId,
    soil: GlyphSetId,
    cloth: GlyphSetId,
    moss: TextureId,
}

struct Garden {
    /// Solids as letters, one per cell (the converter picks them by
    /// shape and light), strokes and particles free behind them
    /// (`y`: the painted look instead).
    letters: bool,
    /// Letters across each grid cell when `letters` is on (1 or 2).
    fine: u32,
    style: aengine::raster::Style,
    scene: Option<Scene>,
    error: Option<String>,
    land: Heightmap,
    camera: Follow,
    /// How it's seen, and the rigs of the other views.
    view: View,
    eyes: FirstPerson,
    iso: Isometric,
    flyover: CameraPath,
    fly_t: f32,
    /// Hard landings shake the camera.
    shake: Shake,
    figure: Figure,
    /// The world the figure walks in: the hill, the ruin's stones, loose
    /// rubble.
    sim: Sim,
    walker: Entity,
    /// The hill's collider (the camera rises over the hill, it doesn't
    /// dodge it).
    ground: Entity,
    /// Loose blocks (entity, size: length, height and depth are 1.4, 1, 1
    /// times it).
    rubble: Vec<(Entity, f32)>,
    /// The fox: follows the figure about (a navigation agent).
    fox: Fox,
    /// The figure's body (`ae_asset::Humanoid`, made in code), its walk
    /// clip's ground speed, and the player fading between its clips.
    body: Model,
    walk_speed: f32,
    player: Player,
    /// Where the feet landed since the last frame, for dust.
    footfalls: Vec<Vec3>,
    drag: Option<Point>,
    /// Actions and their bindings; the controls screen when it's open.
    input: InputMap<Act>,
    screen: Option<ControlsScreen>,
    /// Seconds since the last walk key (the trail resumes after IDLE).
    idle: f32,
    cinematic: bool,
    shot: usize,
    /// When the cinematic last changed shot.
    shot_t: f32,
    /// How far the camera is raised to see over the ground (eased).
    lift: f32,
    grass_on: bool,
    bloom: bool,
    fog: bool,
    /// Fixed render scale (index into SCALES), or `None`: automatic.
    scale: Option<usize>,
    auto: DynamicScale,
    paused: bool,
    /// The last shader reload (the shaders are watched: edit a `.wgsl` in
    /// crates/ae_gpu3d/src and it shows), when, and whether it failed.
    shader_note: Option<(String, f32, bool)>,
    t: f32,
}

impl Scene {
    fn new(mut r: Gpu3D, land: &Heightmap, body: &Model, fox: &Model) -> Result<Self, String> {
        let grass_set = r.add_glyph_set_ordered("\\|/", -1.5)?; // hairline blades
        let flower_set = r.add_glyph_set_ordered("*.o+", 1.0)?;
        let spark_set = r.add_glyph_set_ordered("*'.^,", 1.2)?;
        let cooling = r.add_glyph_set_ordered("*+.", 1.0)?;
        let font = aengine::font::FontSpec::default_px(32.0).load().map_err(|e| e.to_string())?;
        let wood = Rgba::new(70, 45, 28, 255);
        let sign =
            r.upload_ascii_weighted(&[art(&SIGN_BOARD, Rgba::new(235, 215, 170, 255), wood, None)], &font, SIGN_WEIGHT);
        let fur = r.add_glyph_set_weighted(" .,:;~-=+*#%", 1.3)?;
        let body_gpu = r.upload_model(body);
        let fox = r.upload_model(fox);
        let puffs = r.add_glyph_set_ordered("o:.", 1.0)?;
        let hearth = land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.08;
        let fire = [
            r.add_particles(&ParticleEmitter::flame(hearth)),
            r.add_particles(&ParticleEmitter { count: 220, ..ParticleEmitter::embers(hearth + Vec3::Y * 0.3) }),
        ];
        let dust = (0..8).map(|_| r.add_particles(&ParticleEmitter::dust(Vec3::ZERO))).collect();
        let ramp = r.add_glyph_set_weighted(" .:-=+*#%@", 1.5)?;
        let stone = r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8bdpqNDO0", 1.5)?;
        let soil = r.add_glyph_set_weighted(" .,'`:;", 1.0)?;
        let cloth = r.add_glyph_set_weighted(" .:-=+xX#", 1.3)?;
        let moss = r.add_texture(&moss_texture());
        r.set_terrain(Some(land));

        let mut rng = Rng::new(11);
        let mut grass = Vec::with_capacity(GRASS);
        let mut flowers = Vec::new();
        while grass.len() < GRASS {
            let xz = Vec2::new(rng.range_f32(-16.0, 16.0), rng.range_f32(-19.0, 13.0));
            // The hilltop inside the ring is paved; the trail is worn bare
            // (thinning toward its edges).
            if xz.distance(RUIN) < RING + 0.6 || trail_distance(xz) < 0.25 + rng.f32() * 0.35 {
                continue;
            }
            // Fewer, shorter blades up on the windy high ground.
            let up = land.height_at(xz.x, xz.y) / HILL;
            if rng.f32() < up * 0.35 {
                continue;
            }
            // Hairline blades carry less ink: brighter, cool greens (deep
            // teal to sea green), dry ones up high.
            let shade = rng.range_f32(0.8, 1.8);
            let dry = (rng.f32() - 0.85 + up * 0.15).max(0.0) * 1.5;
            let base = Vec3::new(0.1, 0.42, 0.3).lerp(Vec3::new(0.2, 0.55, 0.34), rng.f32());
            let green = (base * shade + Vec3::new(0.25, 0.12, 0.0) * dry).min(Vec3::ONE);
            let pos = land.ground(xz.x, xz.y);
            grass.push(GlyphSprite {
                pos,
                size: rng.range_f32(0.14, 0.32) * (1.0 - up * 0.3),
                color: green,
                phase: rng.f32(),
                glyph: (rng.f32() * 3.0) as u32,
            });
            if rng.f32() < 0.02 * (1.0 - up) {
                let c = if rng.f32() < 0.7 { Vec3::new(0.95, 0.95, 0.9) } else { Vec3::new(0.75, 0.65, 1.0) };
                flowers.push(GlyphSprite {
                    pos: pos + Vec3::new(0.03, 0.0, 0.0),
                    size: rng.range_f32(0.07, 0.11),
                    color: c,
                    phase: rng.f32(),
                    glyph: (rng.f32() * 4.0) as u32,
                });
            }
        }
        Ok(Self {
            ground: r.upload(&land.mesh(240)),
            pillar: r.upload(&Mesh::cylinder(0.42, 1.0, 24)),
            floor: r.upload(&Mesh::cylinder(RING + 0.5, 0.16, 64)),
            cube: r.upload(&Mesh::cube(1.0)),
            stones: (0..5).map(|k| r.upload(&Mesh::rock(0.17, k + 10))).collect(),
            body: body_gpu,
            ball: r.upload(&Mesh::sphere(1.0, 32, 20)),
            grass: r.upload_sprites(&grass),
            flowers: r.upload_sprites(&flowers),
            r,
            grass_set,
            flower_set,
            spark_set,
            sign,
            fox,
            fur,
            fire,
            cooling,
            dust,
            next_dust: 0,
            puffs,
            ramp,
            stone,
            soil,
            cloth,
            moss,
        })
    }
}

impl Garden {
    fn new() -> Self {
        let land = Heightmap::from_fn(Vec2::new(0.0, -6.0), 120.0, 481, land);
        let start = land.ground(TRAIL[0].x, TRAIL[0].y);
        // The opening shot: the whole valley from high up, gliding in.
        let mut camera = Follow::new(Orbit {
            distance: SHOTS[0] * 1.3,
            pitch: -0.3,
            yaw: -0.35,
            min_distance: 1.2,
            max_distance: 60.0,
            ..Orbit::default()
        });
        camera.offset = Vec3::Y * 0.8;
        camera.lag = 0.35;
        camera.zoom_lag = 2.5;
        camera.track(start, None);
        camera.snap();
        camera.zoom_to(SHOTS[1]);
        let body = Humanoid {
            robe: Some((Vec3::new(0.55, 0.22, 0.15), Vec3::new(0.8, 0.68, 0.5))),
            shirt: Vec3::new(0.45, 0.2, 0.14),
            ..Humanoid::default()
        }
        .build();
        let walk_speed = body.stride(WALK).speed.max(0.1);
        let mut body = body;
        body.mark_footsteps(WALK);
        let mut player = Player::new();
        player.play(&body, 0, IDLE_CLIP, Play::default());
        let World3 { sim, walker, ground, rubble, fox } = build_world(&land, start);
        let fox = Fox::new(fox);
        Self {
            sim,
            walker,
            ground,
            rubble,
            fox,
            letters: true,
            fine: 2,
            style: aengine::raster::Style { exposure: 8.0, ..aengine::raster::Style::letters() },
            scene: None,
            error: None,
            body,
            walk_speed,
            figure: Figure { pos: start, facing: Vec3::new(0.3, 0.0, -1.0).normalize(), speed: 0.0, next: 1 },
            player,
            footfalls: Vec::new(),
            view: View::Follow,
            eyes: FirstPerson::new(start, 0.0),
            iso: Isometric::new(start, 14.0),
            flyover: flyover(&land),
            fly_t: 0.0,
            shake: Shake::default(),
            land,
            camera,
            drag: None,
            input: controls(),
            screen: None,
            idle: IDLE,
            cinematic: false,
            shot: 1,
            shot_t: 0.0,
            lift: 0.0,
            grass_on: true,
            bloom: true,
            fog: true,
            scale: None,
            auto: DynamicScale::new(60.0),
            paused: false,
            shader_note: None,
            t: 0.0,
        }
    }

    /// Move the world on by `dt`: the figure walks `dir` (or its trail
    /// when idle), the camera follows.
    fn advance(&mut self, dt: f32, mut dir: Vec3) {
        if dir.length_squared() > 1e-4 {
            self.idle = 0.0;
            // (A stick pushed part way walks slower.)
            dir = dir.clamp_length_max(1.0);
        } else {
            self.idle += dt;
        }
        let auto = self.idle >= IDLE;
        if auto {
            dir = self.figure.autopilot();
        }
        let v = self.figure.walk(dir, dt);
        self.sim.world.get_mut::<CharacterMove>(self.walker).unwrap().velocity = v;
        // The fox decides what to do from what it sees and hears.
        let fox_at = self.sim.world.get::<Transform>(self.fox.entity).unwrap().translation;
        let known = self.sim.world.get::<Perception>(self.fox.entity).unwrap().of(self.walker).copied();
        let home = self.land.ground(RUIN.x, RUIN.y) + FOX_SPOT;
        let (goal, speed) = self.fox.think(known, fox_at, &self.figure, home, dt);
        let mut agent = self.sim.world.get_mut::<NavAgent>(self.fox.entity).unwrap();
        agent.goal = goal;
        agent.speed = speed;
        self.sim.world.get_mut::<Senses>(self.fox.entity).unwrap().look = self.fox.look;
        self.sim.frame(dt);
        let st = *self.sim.world.get::<CharacterState>(self.fox.entity).unwrap();
        self.fox.update(st.velocity, dt);
        if let Some(g) = self.sim.world.get::<GlobalTransform>(self.walker) {
            self.figure.pos = g.translation();
        }
        // How fast it really goes over the ground (against a pillar: not).
        let st = *self.sim.world.get::<CharacterState>(self.walker).unwrap();
        // A hard landing shakes the camera (a jump on the flat barely).
        if let Some(v) = st.landed {
            self.shake.add(((v - 2.5) / 8.0).clamp(0.0, 0.7));
            self.eyes.land(v);
        }
        self.shake.update(dt);
        self.eyes.update(self.figure.pos, st.velocity, st.grounded, dt);
        self.iso.track(self.figure.pos);
        self.iso.update(dt);
        self.fly_t += dt;
        // Walking past a slow amble, standing below a slower one (apart, so
        // it doesn't flicker at the edge); the walk runs with the ground,
        // feet planted at any speed.
        let speed = Vec2::new(st.velocity.x, st.velocity.z).length().min(self.figure.speed);
        let walking = self.player.current(0).map(|(c, _)| c) == Some(WALK);
        let rate = (speed / self.walk_speed).max(0.35);
        if walking && speed < 0.12 * WALK_SPEED {
            self.player.play(&self.body, 0, IDLE_CLIP, Play::default().fade(0.4));
        } else if walking || speed > 0.25 * WALK_SPEED {
            // (Only the rate changes while it walks on.)
            self.player.play(&self.body, 0, WALK, Play::default().fade(0.3).speed(rate));
        }
        let step = self.player.update(&self.body, dt);
        let feet: Vec<usize> =
            step.events.iter().filter(|e| e.name == "footstep" && e.weight > 0.5).filter_map(|e| e.node).collect();
        if !feet.is_empty() {
            let world = self.player.pose(&self.body).world(&self.body);
            let place = Mat4::from_translation(self.figure.pos)
                * Mat4::from_rotation_y(self.figure.facing.x.atan2(self.figure.facing.z));
            let falls: Vec<Vec3> = feet.iter().map(|&f| place.transform_point3(world[f].w_axis.truncate())).collect();
            // Footsteps carry about 7 m: the fox hears the figure behind it.
            let mut noises = self.sim.world.resource_mut::<aengine::world::bevy_ecs::message::Messages<Noise>>();
            for &at in &falls {
                noises.write(Noise { at, loudness: 7.0, source: Some(self.walker) });
            }
            self.footfalls.extend(falls);
        }

        if self.cinematic && self.t - self.shot_t > 9.0 {
            self.set_shot((self.shot + 1) % SHOTS.len());
        }
        // On its own the camera swings behind the figure as it walks; by
        // hand (keys or drag) it stays where it's put.
        let moving = (speed > 0.2).then_some(self.figure.facing);
        self.camera.turn = if auto && self.drag.is_none() { 0.25 } else { 0.0 };
        self.camera.track(self.figure.pos, moving);
        self.camera.update(dt);
        // Out of the stone: balls cast from the looked-at point back toward
        // the camera.
        let mut cam = aengine::raster::Camera3D::default();
        self.camera.orbit.apply(&mut cam);
        let target = self.camera.orbit.target;
        let back = cam.position - target;
        // A ball the camera's size (never inside the stone) and a wide one
        // (sees a pillar coming from the side, so the camera ramps in).
        let phys = self.sim.world.resource::<Physics>();
        let reach = self.camera.clear_reach();
        let free = |radius: f32| {
            // The hill itself is handled by rising over it (below).
            phys.sphere_cast(target, back, radius, reach, &[self.walker, self.fox.entity, self.ground])
                .map(|h| (h.distance - 0.1).max(0.0))
        };
        let (near, wide) = (free(0.25), free(self.camera.clear_width));
        self.camera.keep_clear(near, wide, dt);
        // Rise over hills between the camera and the figure: quickly up,
        // slowly back down.
        let mut cam = aengine::raster::Camera3D::default();
        self.camera.apply(&mut cam);
        let target = self.camera.orbit.target;
        let need = (clear_height(&self.land, target, cam.position, 0.35) - cam.position.y).max(0.0);
        let lag = if need > self.lift { 0.12 } else { 0.8 };
        self.lift += (need - self.lift) * (1.0 - (-dt / lag).exp());
    }

    fn set_shot(&mut self, shot: usize) {
        self.shot = shot;
        self.shot_t = self.t;
        self.camera.zoom_to(SHOTS[shot]);
    }
}

impl Garden {
    /// The controls screen: pick an action, press what to bind to it.
    fn controls_screen(&mut self, ctx: &Ctx) {
        let Some(mut sc) = self.screen else { return };
        if sc.listening {
            // The next key or button (not the one that opened the wait).
            if let Some(b) = self.input.capture(ctx) {
                let a = PLAY_ACTS[sc.row];
                if b == Binding::Key(Key::Escape) && a != Act::Quit {
                    sc.note = Some("not changed");
                } else {
                    // In place of the action's binding of the same kind
                    // (keyboard and mouse, or gamepad), so each keeps both.
                    let pad = |b: &Binding| matches!(b, Binding::Pad(_) | Binding::Axis(..));
                    let old = self.input.bindings("play", a).into_iter().find(|o| pad(o) == pad(&b));
                    let taken = self.input.rebind("play", a, old, b);
                    sc.note = Some(if taken.is_empty() { "bound" } else { "bound (taken from another action)" });
                    self.save_controls();
                }
                sc.listening = false;
            }
        } else if self.input.pressed(ctx, Act::MenuBack) {
            self.input.set_active("menu", false);
            self.screen = None;
            return;
        } else {
            if self.input.pressed(ctx, Act::MenuUp) {
                sc.row = (sc.row + PLAY_ACTS.len() - 1) % PLAY_ACTS.len();
            }
            if self.input.pressed(ctx, Act::MenuDown) {
                sc.row = (sc.row + 1) % PLAY_ACTS.len();
            }
            if self.input.pressed(ctx, Act::MenuPick) {
                sc.listening = true;
                sc.note = None;
            }
            if self.input.pressed(ctx, Act::MenuReset) {
                self.input = controls();
                self.input.set_active("menu", true);
                self.save_controls();
                sc.note = Some("back to the defaults");
            }
        }
        self.screen = Some(sc);
    }

    fn save_controls(&self) {
        if let Some(f) = controls_file() {
            let _ = f.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(f, self.input.save());
        }
    }

    /// Draw the controls screen over the scene.
    fn draw_controls(&self, s: &mut Grid) {
        let Some(sc) = self.screen else { return };
        let w = 64.min(s.width() - 2);
        let h = PLAY_ACTS.len() as i32 + 7;
        let r = Rect::new((s.width() - w) / 2, (s.height() - h) / 2, w, h);
        s.fill(r, Cell::new(' ', Rgba::WHITE, Rgba::new(8, 10, 18, 235)));
        s.frame(r, BoxStyle::Rounded, rgb(120, 130, 160), Rgba::TRANSPARENT);
        s.print_markup(pt(r.x + 2, r.y + 1), "[#fff]controls[/]", rgb(170, 180, 200), Rgba::TRANSPARENT);
        for (i, &a) in PLAY_ACTS.iter().enumerate() {
            let y = r.y + 3 + i as i32;
            let picked = i == sc.row;
            let bg = if picked { Rgba::new(40, 60, 100, 255) } else { Rgba::TRANSPARENT };
            if picked {
                s.fill(Rect::new(r.x + 1, y, r.w - 2, 1), Cell::new(' ', Rgba::WHITE, bg));
            }
            let name = self.input.name(a).replace('_', " ");
            s.print(pt(r.x + 3, y), &name, rgb(200, 205, 220), bg);
            let bound = if picked && sc.listening {
                "press a key or button…".to_string()
            } else {
                self.input.bindings("play", a).iter().map(|b| b.to_string()).collect::<Vec<_>>().join("  ")
            };
            s.print(
                pt(r.x + 20, y),
                &bound,
                if picked && sc.listening { rgb(255, 220, 120) } else { rgb(140, 200, 255) },
                bg,
            );
        }
        let help = sc.note.unwrap_or("up/down pick · enter rebind · delete defaults · esc/k close");
        s.print(pt(r.x + 2, r.y + h - 2), help, rgb(140, 150, 170), Rgba::TRANSPARENT);
    }
}

impl Game for Garden {
    fn update(&mut self, ctx: &mut Ctx) {
        if self.scene.is_none() && self.error.is_none() {
            match ctx.gpu().map(Gpu3D::with_context) {
                Some(Ok(r)) => match Scene::new(r, &self.land, &self.body, &self.fox.model) {
                    Ok(mut s) => {
                        // Shader hot reload while developing.
                        if let Err(e) = s.r.watch_shaders(Gpu3D::SHADER_SOURCE_DIR) {
                            self.shader_note = Some((format!("shader error: {e}"), self.t, true));
                        }
                        self.scene = Some(s);
                    }
                    Err(e) => self.error = Some(e),
                },
                Some(Err(e)) => self.error = Some(e),
                None => self.error = Some("night_garden needs the GPU window (run without --term)".into()),
            }
        }
        // Every frame: reload the shaders if a file changed.
        if let Some(sc) = &mut self.scene
            && let Some(result) = sc.r.poll_shaders()
        {
            self.shader_note = Some(match result {
                Ok(()) => ("shaders reloaded".into(), self.t, false),
                Err(e) => (format!("shader error: {e}"), self.t, true),
            });
        }
        if self.screen.is_some() {
            self.controls_screen(ctx);
        } else {
            if self.input.pressed(ctx, Act::Quit) {
                ctx.quit();
            }
            if self.input.pressed(ctx, Act::Controls) {
                self.screen = Some(ControlsScreen::default());
                self.input.set_active("menu", true);
            }
        }
        // (Keys typed on the controls screen are for it.)
        let menu = self.screen.is_some();
        let typed = |k: char| !menu && ctx.pressed(Key::Char(k));
        for (k, shot) in [('1', 0), ('2', 1), ('3', 2)] {
            if typed(k) {
                self.cinematic = false;
                self.camera.zoom_lag = 1.2;
                self.set_shot(shot);
            }
        }
        if typed('c') {
            self.cinematic = !self.cinematic;
            self.camera.zoom_lag = 2.5;
            self.set_shot(0);
        }
        if self.input.pressed(ctx, Act::Trail) {
            self.idle = IDLE;
        }
        if typed('g') {
            self.grass_on = !self.grass_on;
        }
        if typed('b') {
            self.bloom = !self.bloom;
        }
        if typed('f') {
            self.fog = !self.fog;
        }
        if typed('y') {
            // Fine letters, then grid letters, then the painted look.
            (self.letters, self.fine) = match (self.letters, self.fine) {
                (true, 2) => (true, 1),
                (true, _) => (false, 1),
                _ => (true, 2),
            };
        }
        if typed('r') {
            self.scale = match self.scale {
                None => Some(0),
                Some(i) if i + 1 < SCALES.len() => Some(i + 1),
                Some(_) => None,
            };
        }
        if self.input.pressed(ctx, Act::Pause) {
            self.paused = !self.paused;
        }
        if self.input.pressed(ctx, Act::View) {
            self.view = self.view.next();
            match self.view {
                // Looking the way the follow camera looked, level.
                View::Eyes => {
                    self.eyes.yaw = self.camera.orbit.yaw;
                    self.eyes.pitch = -0.1;
                }
                View::Isometric => {
                    self.iso.track(self.figure.pos);
                    self.iso.snap();
                }
                View::Flyover => self.fly_t = 0.0,
                View::Follow => {}
            }
        }
        if self.input.pressed(ctx, Act::Jump) {
            self.idle = 0.0;
            self.sim.world.get_mut::<CharacterMove>(self.walker).unwrap().jump = true;
        }
        for e in ctx.events() {
            let Event::Mouse(m) = e else { continue };
            match m.kind {
                MouseKind::Down(MouseButton::Left) => self.drag = Some(m.pos),
                MouseKind::Drag(MouseButton::Left) => {
                    if let Some(last) = self.drag {
                        let d = m.pos - last;
                        match self.view {
                            View::Eyes => self.eyes.look(d.x as f32 * 0.02, -d.y as f32 * 0.035),
                            _ => self.camera.orbit.rotate(d.x as f32 * 0.03, -d.y as f32 * 0.05),
                        }
                    }
                    self.drag = Some(m.pos);
                }
                MouseKind::Up(_) => self.drag = None,
                _ => {}
            }
        }
        for (a, k) in [(Act::ZoomIn, 1.15), (Act::ZoomOut, 1.0 / 1.15)] {
            if self.input.pressed(ctx, a) {
                self.camera.zoom_lag = 0.3;
                self.camera.zoom_by(k);
                self.iso.zoom_by(k);
            }
        }
        // Looking about with a stick (or keys bound to it); the isometric
        // view turns by quarters.
        let (lx, ly) = self.input.stick(ctx, Act::LookLeft, Act::LookRight, Act::LookDown, Act::LookUp);
        let dt = ctx.dt().min(0.1);
        match self.view {
            View::Isometric => {
                if self.input.pressed(ctx, Act::LookLeft) {
                    self.iso.turn(-1);
                }
                if self.input.pressed(ctx, Act::LookRight) {
                    self.iso.turn(1);
                }
            }
            View::Eyes => self.eyes.look(lx * 2.2 * dt, ly * 1.4 * dt),
            _ => self.camera.orbit.rotate(lx * 2.2 * dt, ly * 1.4 * dt),
        }
        self.camera.orbit.pitch = self.camera.orbit.pitch.clamp(-1.35, -0.02);
        // Frames still render while paused (the camera moves): keep tuning.
        self.auto.update(ctx.dt());
        if self.paused {
            return;
        }
        let dt = ctx.dt().min(0.1);
        self.t += dt;

        // Walking moves relative to where the camera looks.
        let (rt, fw) = self.input.stick(ctx, Act::Left, Act::Right, Act::Back, Act::Forward);
        let (right, ahead) = match self.view {
            View::Eyes => self.eyes.ground_axes(),
            View::Isometric => self.iso.ground_axes(),
            _ => {
                let c = aengine::raster::Camera3D { yaw: self.camera.orbit.yaw, ..Default::default() };
                (c.ground_right(), c.ground_forward())
            }
        };
        self.advance(dt, ahead * fw + right * rt);
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        s.fill(s.rect(), Cell::TRANSPARENT);
        if let Some(e) = &self.error {
            s.print(pt(2, 1), e, Rgba::WHITE, rgb(120, 20, 20));
            return;
        }
        let Some(px) = ctx.layer_px() else { return };
        let view = s.rect();
        let Some(layer) = self.render(s, view, px) else { return };
        ctx.set_backdrop(Some(layer));
        let Some(sc) = &self.scene else { return };
        let on = |b: bool| if b { "on" } else { "off" };
        let walk = if self.idle >= IDLE { "trail" } else { "you" };
        // Two lines, status first, so the numbers stay on screen however
        // narrow the window is.
        let resolution = match self.scale {
            None => format!("auto {}%", (self.auto.scale() * 100.0).round()),
            Some(i) => format!("{}%", (SCALES[i] * 100.0).round()),
        };
        let status = format!(
            " night garden · [#fff]{}[/] fps · resolution [#8cf]{resolution}[/] · view [#8cf]{}[/] · shot [#8cf]{}[/] · walking [#8cf]{walk}[/] · \
             fox [#8cf]{}[/] · {}k glyph sprites · {} lights",
            ctx.fps().round(),
            self.view.name(),
            ["wide", "mid", "close"][self.shot],
            self.fox.doing().name(),
            sc.r.stats.sprites / 1000,
            sc.r.stats.point_lights,
        );
        let keys = format!(
            " [#fff]arrows/wasd[/] walk · [#fff]o[/] trail · [#fff]v[/] view · [#fff]z x[/] turn · [#fff]1 2 3[/] shot · [#fff]c[/] cinematic [#8cf]{}[/] · \
             [#fff]drag[/] orbit · [#fff]wheel[/] zoom · [#fff]r[/] resolution · [#fff]g[/] grass [#8cf]{}[/] · \
             [#fff]b[/] bloom [#8cf]{}[/] · [#fff]f[/] fog [#8cf]{}[/] · [#fff]space[/] jump · [#fff]p[/] pause · [#fff]k[/] controls · [#fff]q[/] quit ",
            on(self.cinematic),
            on(self.grass_on),
            on(self.bloom),
            on(self.fog),
        );
        let bar = Rect::new(0, 0, s.width(), 2);
        s.fill(bar, Cell::new(' ', Rgba::WHITE, Rgba::new(0, 0, 0, 160)));
        s.print_markup(pt(1, 0), &status, rgb(170, 180, 200), Rgba::TRANSPARENT);
        s.print_markup(pt(1, 1), &keys, rgb(140, 150, 170), Rgba::TRANSPARENT);
        if let Some((text, at, failed)) = &self.shader_note
            && (*failed || self.t - at < 3.0)
        {
            let bg = if *failed { Rgba::new(120, 25, 25, 220) } else { Rgba::new(30, 60, 90, 200) };
            s.print(pt(1, 2), &format!(" {text} "), Rgba::WHITE, bg);
        }
        self.draw_controls(s);
    }
}

impl Garden {
    /// The 3D scene into a window layer of `px` pixels covering `view`.
    fn render(&mut self, s: &mut Grid, view: Rect, px: (u32, u32)) -> Option<aengine::gpu3d::Layer> {
        let (letters, ascii) = (self.letters, self.style.clone());
        let sc = self.scene.as_mut()?;
        let t = self.t;
        let r = &mut sc.r;
        // (Each view sets the lens it needs: back to the usual first.)
        let lens = aengine::raster::Camera3D::default();
        (r.camera.projection, r.camera.near, r.camera.far, r.camera.roll) = (lens.projection, lens.near, lens.far, 0.0);
        // How far off the camera is (fog and shadows widen with it), where
        // fog starts, and where grass starts fading.
        let (dist, fog_start, grass_near) = match self.view {
            View::Follow => {
                self.camera.apply(&mut r.camera);
                // Raised to see over the ground (looking at the same point).
                let target = self.camera.orbit.target;
                let floor = self.land.height_at(r.camera.position.x, r.camera.position.z) + 0.3;
                r.camera.position.y = (r.camera.position.y + self.lift).max(floor);
                r.camera.look_at(target);
                let d = self.camera.orbit.distance;
                (d, (d * 0.7).max(10.0), (d * 0.8).max(7.0))
            }
            View::Eyes => {
                self.eyes.apply(&mut r.camera);
                (6.0, 10.0, 7.0)
            }
            View::Isometric => {
                // Smoothly, not on the letter grid: following a walker, a
                // whole-cell pan jumps the picture a cell every few frames
                // (the user saw it shake with every step).
                self.iso.apply(&mut r.camera);
                // (Orthographic: everything is about `back()` from the eye;
                // fog starts round the looked-at point, grass is all seen.)
                let back = self.iso.back();
                (self.iso.height * 0.6, back - self.iso.height * 0.3, back + self.iso.height)
            }
            View::Flyover => {
                self.flyover.apply(self.fly_t, &mut r.camera);
                let d = self.flyover.sample(self.fly_t).map_or(12.0, |k| k.position.distance(k.target));
                (d, (d * 0.7).max(10.0), (d * 0.8).max(7.0))
            }
        };
        r.camera = r.camera.turned(self.shake.rotation());
        r.render_scale = match self.scale {
            None => self.auto.scale(),
            Some(i) => SCALES[i],
        };
        if letters {
            r.fine_letters = self.fine;
            r.fit_hybrid(view, px);
        } else {
            r.fit_pixels(view, px);
        }
        r.time = t;
        r.winds = vec![Wind { strength: 0.3, ..Wind::default() }];
        r.bloom = self.bloom.then_some(Bloom { threshold: 0.55, radius: 0.045, strength: 2.2 });
        // Fog and shadows widen with the shot.
        r.fog = self.fog.then_some(Fog { color: Vec3::new(0.03, 0.04, 0.09), density: 0.03, start: fog_start });
        let me = self.figure.pos;
        // (The flyover's shadows are round the ruin it circles.)
        let shade_at = if self.view == View::Flyover { self.land.ground(RUIN.x, RUIN.y) } else { me };
        r.shadow = Some(Shadow {
            center: shade_at,
            radius: (dist * 0.7).clamp(9.0, 26.0),
            resolution: 1024,
            ..Shadow::default()
        });
        // The moon behind the ruin, low: it rims the pillars, the fire
        // lights them from inside.
        // (Drawn lower in the sky than its light comes from, so it shows in
        // the shot while still lighting the ground.)
        let moon_dir = Vec3::new(0.12, -0.17, 1.0).normalize();
        let light_dir = Vec3::new(0.12, -0.5, 1.0).normalize();
        r.lights = vec![Light::Directional { dir: light_dir, color: Vec3::new(0.36, 0.44, 0.7) }];
        let fire = self.land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.08;
        let flicker = 1.0 + 0.12 * (t * 13.0).sin() * (t * 7.3).cos() + 0.06 * (t * 23.0).sin();
        r.lights.push(Light::Point {
            pos: fire + Vec3::Y * 0.6,
            color: Vec3::new(2.4, 1.05, 0.4) * flicker,
            range: 9.0,
        });
        r.ambient = Vec3::new(0.07, 0.08, 0.13);
        // The field rides along with the figure.
        r.field = Some(GroundField {
            center: Vec2::new(me.x, me.z),
            size: 30.0,
            resolution: 256,
            grass: GrassLayer { recovery: 0.2, ..GrassLayer::default() },
            ..GroundField::default()
        });
        let pose = self.player.pose(&self.body);
        let place =
            Mat4::from_translation(me) * Mat4::from_rotation_y(self.figure.facing.x.atan2(self.figure.facing.z));
        // The lantern hangs below the right hand.
        let hand = pose.world(&self.body)[self.body.node("hand.r").unwrap_or(0)];
        let lantern = (place * hand).transform_point3(Vec3::new(0.0, -0.1, 0.0)) - Vec3::Y * 0.1;
        let feet = Vec2::new(me.x, me.z);
        r.push_field(FieldPush::radial(feet, 0.4, 6.0).on(FieldLayers::GRASS));
        let glow = 1.0 + 0.05 * (t * 17.0).sin();
        r.lights.push(Light::Point { pos: lantern, color: Vec3::new(1.6, 1.1, 0.55) * glow, range: 3.2 });

        r.begin(Vec3::new(0.01, 0.012, 0.03));
        let sg = |set, size| SurfaceGlyphs::new(set, size);
        r.draw(
            sc.ground,
            Mat4::IDENTITY,
            &Material {
                specular: 0.0,
                field_lit: true,
                painted: true,
                glyphs: Some(sg(sc.soil, 0.12).jitter(1.5).colors(Vec3::splat(1.3), Vec3::splat(0.35))),
                ..Material::color(Vec3::new(0.16, 0.26, 0.12))
            },
        );

        // The ruin: a paved floor, a ring of mossy pillars (some broken),
        // lintels across the tallest, rubble.
        let top = self.land.height_at(RUIN.x, RUIN.y);
        let stone = |size: f32, jitter: f32| Material {
            texture: Some(sc.moss),
            world_uv: true,
            uv_scale: Vec2::splat(0.5),
            specular: 0.0,
            glyphs: Some(sg(sc.stone, size).jitter(jitter).mapping(GlyphMapping::Surface)),
            ..Material::default()
        };
        r.draw(
            sc.floor,
            Mat4::from_translation(Vec3::new(RUIN.x, top - 0.05, RUIN.y)),
            &Material {
                specular: 0.0,
                field_lit: true,
                glyphs: Some(sg(sc.stone, 0.08).jitter(2.0).colors(Vec3::splat(1.2), Vec3::splat(0.3))),
                ..Material::color(Vec3::new(0.32, 0.33, 0.3))
            },
        );
        for (i, &h) in PILLARS.iter().enumerate() {
            if h <= 0.0 {
                continue;
            }
            let at = pillar_at(i);
            let m =
                Mat4::from_translation(Vec3::new(at.x, top + h / 2.0, at.y)) * Mat4::from_scale(Vec3::new(1.0, h, 1.0));
            r.draw(sc.pillar, m, &stone(0.05, 5.0));
        }
        for &i in &LINTELS {
            let (a, b) = (pillar_at(i), pillar_at((i + 1) % PILLARS.len()));
            let h = PILLARS[i].min(PILLARS[(i + 1) % PILLARS.len()]);
            let mid = (a + b) / 2.0;
            let along = b - a;
            let m = Mat4::from_translation(Vec3::new(mid.x, top + h + 0.22, mid.y))
                * Mat4::from_rotation_y(-along.y.atan2(along.x))
                * Mat4::from_scale(Vec3::new(along.length() + 0.9, 0.44, 0.62));
            r.draw(sc.cube, m, &Material { glyphs: Some(sg(sc.stone, 0.05).jitter(5.0)), ..stone(0.05, 5.0) });
        }
        // The fallen top of the broken pillar by the way in, and rubble.
        let fallen = pillar_at(1) + Vec2::new(1.0, 0.9);
        let m = Mat4::from_translation(self.land.ground(fallen.x, fallen.y) + Vec3::Y * 0.3)
            * Mat4::from_rotation_y(0.7)
            * Mat4::from_rotation_z(PI / 2.0)
            * Mat4::from_scale(Vec3::new(1.0, 1.7, 1.0));
        r.draw(sc.pillar, m, &stone(0.05, 5.0));
        // The rubble where the physics has it (shoved, tumbled).
        for &(e, size) in &self.rubble {
            let Some(g) = self.sim.world.get::<GlobalTransform>(e) else { continue };
            let m = g.matrix() * Mat4::from_scale(Vec3::new(size * 1.4, size, size));
            r.draw(sc.cube, m, &Material { glyphs: Some(sg(sc.stone, 0.04).jitter(3.0)), ..stone(0.04, 3.0) });
        }
        // The signpost: a post, its board facing back down the trail.
        let post = self.land.ground(SIGN.x, SIGN.y);
        let facing = (Vec3::new(TRAIL[0].x, 0.0, TRAIL[0].y) - Vec3::new(SIGN.x, 0.0, SIGN.y)).normalize();
        r.draw(
            sc.cube,
            Mat4::from_translation(post + Vec3::Y * 0.6) * Mat4::from_scale(Vec3::new(0.09, 1.2, 0.09)),
            &Material { specular: 0.0, ..Material::color(Vec3::new(0.3, 0.2, 0.12)) },
        );
        let board = sc.sign.placed(post + Vec3::Y * 0.85 + facing * 0.06, facing, Vec3::Y.cross(facing), 0.42);
        r.draw_ascii(&sc.sign, 0, board, &Material { specular: 0.05, ..Material::default() });
        // The fox, in fur glyphs that follow its skin as it bends, lit by
        // the flames and the lantern.
        let at = self.sim.world.get::<GlobalTransform>(self.fox.entity).map_or(fire + FOX_SPOT, |g| g.translation());
        let fox_place = Mat4::from_translation(at + Vec3::Y * self.fox.lift)
            * Mat4::from_rotation_y(self.fox.facing.x.atan2(self.fox.facing.z))
            * Mat4::from_scale(Vec3::splat(FOX_SCALE));
        // (Fur glyphs only in the painted look: in letters it becomes
        // letters like the other solids, its fur's orange their color.)
        let fur = (!self.letters).then(|| sg(sc.fur, 0.03).mapping(GlyphMapping::Surface).jitter(2.0));
        r.draw_model_posed(&sc.fox, &self.fox.model, &self.fox.player.pose(&self.fox.model), fox_place, |m| Material {
            emissive: Vec3::splat(0.0),
            specular: 0.05,
            glyphs: fur,
            ..*m
        });
        // Stones ringing the fire.
        for i in 0..8 {
            let a = i as f32 / 8.0 * TAU;
            let p = fire + Vec3::new(a.cos(), 0.0, a.sin()) * 0.6;
            let size = 0.8 + 0.4 * ((i * 7 % 5) as f32 / 4.0);
            let m = Mat4::from_translation(p - Vec3::Y * 0.08)
                * Mat4::from_rotation_y(a * 1.7)
                * Mat4::from_scale(Vec3::splat(size));
            r.draw(
                sc.stones[i % sc.stones.len()],
                m,
                &Material {
                    specular: 0.0,
                    glyphs: Some(sg(sc.stone, 0.04).jitter(3.0)),
                    ..Material::color(Vec3::new(0.36, 0.33, 0.3))
                },
            );
        }

        // The moon, far away, glowing a little, beyond the fog. (Not from
        // above, orthographic: no sky in view, and "far away" isn't.)
        let moon = r.camera.position - moon_dir * 110.0;
        if self.view != View::Isometric {
            r.draw(
                sc.ball,
                Mat4::from_translation(moon) * Mat4::from_scale(Vec3::splat(5.5)),
                &Material {
                    unlit: true,
                    fog: false,
                    glyphs: Some(
                        sg(sc.ramp, 0.6).mapping(GlyphMapping::Surface).colors(Vec3::splat(1.2), Vec3::splat(0.25)),
                    ),
                    ..Material::color(Vec3::new(0.85, 0.88, 0.95))
                },
            );
        }

        // The figure: made and animated in code (ae_asset::Humanoid), in
        // fine cloth glyphs, a lantern in hand. A faint glow of its own,
        // so it reads against the moonlit sky.
        // (Not through its own eyes: its light still lights the way.)
        let cloth = sc.cloth;
        if self.view != View::Eyes {
            r.draw_model_posed(&sc.body, &self.body, &pose, place, |m| Material {
                // (Its colors are vertex colors: the material is white.)
                emissive: Vec3::splat(0.07),
                // Along the body's UVs: the glyphs ride on the cloth as it bends.
                glyphs: Some(sg(cloth, 0.03).mapping(GlyphMapping::Surface).colors(Vec3::splat(1.4), Vec3::splat(0.4))),
                ..*m
            });
            let lamp = Mat4::from_translation(lantern) * Mat4::from_scale(Vec3::splat(0.09));
            r.draw(sc.cube, lamp, &Material { unlit: true, ..Material::color(Vec3::new(1.8, 1.2, 0.5)) });
        }

        if self.grass_on {
            // Far grass fades into the ground's green; the fade moves out
            // with the shot so wide views still show the meadow near the
            // figure.
            let fade = Some((grass_near, grass_near + 10.0));
            let grass = SpriteStyle { fade, ..SpriteStyle::grass(sc.grass_set, 3) };
            r.draw_sprite_batch(sc.grass, &grass);
            let flowers = SpriteStyle { wind: 0.7, fade, field: true, ..SpriteStyle::new(sc.flower_set) };
            r.draw_sprite_batch(sc.flowers, &flowers);
        }

        let mut sparks = Vec::new();
        // The lantern's flame.
        sparks.push(GlyphSprite {
            glyph: 0,
            ..GlyphSprite::new(lantern - Vec3::Y * 0.02, 0.08, Vec3::new(2.5, 1.6, 0.6))
        });
        // The flames light the stones around them, flickering on their own.
        for k in 0..3 {
            let a = k as f32 * TAU / 3.0 + t * 0.7;
            let lick = (0.5 + 0.5 * (t * (9.0 + k as f32 * 2.7) + k as f32).sin()).powi(2);
            let pos = fire + Vec3::new(a.cos() * 0.15, 0.25 + 0.2 * lick, a.sin() * 0.15);
            r.lights.push(Light::Point { pos, color: Vec3::new(1.0, 0.45, 0.12) * (0.4 + 0.6 * lick), range: 1.4 });
        }

        // Fireflies over the meadow below, each with a small light.
        let flies: Vec<GlyphSprite> = (0..FIREFLIES)
            .map(|i| {
                let s = i as f32 * 1.37;
                let home = Vec2::new(((s * 0.618).fract() - 0.5) * 24.0, ((s * 0.4142).fract() - 0.5) * 14.0 + 5.0);
                let xz = home + Vec2::new((t * 0.21 + s).sin() * 1.5, (t * 0.17 + s * 1.3).cos() * 1.5);
                let p = self.land.ground(xz.x, xz.y) + Vec3::Y * (0.3 + 0.25 * (t * 0.9 + s * 2.0).sin());
                let blink = (0.5 + 0.5 * (t * 2.0 + s * 5.0).sin()).powi(3);
                GlyphSprite {
                    pos: p,
                    size: 0.06,
                    color: Vec3::new(1.6, 2.2, 0.6) * (0.2 + 1.3 * blink),
                    phase: 0.0,
                    glyph: 2,
                }
            })
            .collect();
        for f in &flies {
            r.lights.push(Light::Point { pos: f.pos, color: f.color * 0.9, range: 1.5 });
        }
        sparks.extend(flies);
        r.draw_sprites(&sparks, &SpriteStyle::glow(sc.spark_set));
        let [flame, embers] = sc.fire;
        r.draw_particles(flame, &SpriteStyle::glow(sc.cooling));
        r.draw_particles(embers, &SpriteStyle::glow(sc.cooling));
        // A puff of dust where each foot landed.
        for at in self.footfalls.drain(..) {
            let d = sc.dust[sc.next_dust];
            sc.next_dust = (sc.next_dust + 1) % sc.dust.len();
            r.set_particles(d, &ParticleEmitter::dust(at));
            r.burst_particles(d);
        }
        for &d in &sc.dust {
            r.draw_particles(d, &SpriteStyle::glow(sc.puffs));
        }

        // Stars on a dome round the camera, twinkling, beyond the fog.
        let eye = r.camera.position;
        let stars: Vec<GlyphSprite> = (0..900)
            .map(|i| {
                let u = (i as f32 * 0.6180339).fract();
                let v = (i as f32 * 0.7548776 + 0.3).fract();
                let a = u * TAU;
                // Denser toward the horizon, none below it.
                let up = 0.04 + 0.96 * v * v;
                let dir = Vec3::new(a.cos() * (1.0 - up * up).sqrt(), up, a.sin() * (1.0 - up * up).sqrt());
                let k = (i as f32 * 0.137).fract();
                let twinkle = 0.75 + 0.25 * (t * (1.5 + k * 3.0) + k * 40.0).sin();
                let color = Vec3::new(0.75 + 0.25 * k, 0.8, 1.0) * (0.35 + 1.1 * k * k) * twinkle;
                GlyphSprite {
                    pos: eye + dir * 150.0,
                    size: 1.0 + 1.6 * k * k,
                    color,
                    phase: 0.0,
                    glyph: [2, 0, 2, 1][i % 4],
                }
            })
            .collect();
        r.draw_sprites(&stars, &SpriteStyle { fog: false, ..SpriteStyle::glow(sc.spark_set) });

        Some(if letters { r.render_hybrid(s, &ascii).ok()? } else { r.render_layer() })
    }
}

fn main() -> std::io::Result<()> {
    let config =
        Config {
            title: "a.engine · night garden".into(), cols: 160, rows: 50, fit_window: true, ..Default::default()
        };
    let mut garden = Garden::new();
    // Controls rebound in an earlier run (ignored if unreadable).
    if let Some(text) = controls_file().and_then(|f| std::fs::read_to_string(f).ok())
        && let Err(e) = garden.input.load(&text)
    {
        eprintln!("night garden: controls file: {e}");
    }
    aengine::run(config, garden)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On its own the figure walks its whole trail round, through the
    /// ruin, with the physics in the way where the stones are.
    #[test]
    fn the_walker_does_its_round() {
        let mut g = Garden::new();
        let (mut visited, mut stuck, mut last) = (vec![false; TRAIL.len()], 0.0f32, g.figure.pos);
        // The camera around the ruin: how it moves in for the stones.
        g.set_shot(1);
        let (mut was, mut biggest, mut jumps) = (g.camera.distance(), 0.0f32, 0);
        // The fox following: how far behind, how long out of reach.
        // (It starts by the fire, the figure down in the meadow: counted
        // from when it first catches up.)
        let (mut fox_far, mut fox_lost, mut fox_moved, mut caught) = (0.0f32, 0, 0.0f32, None);
        let fox0 = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
        for f in 0..60 * 150 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
            let fox = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
            fox_moved = fox_moved.max(fox.distance(fox0));
            if caught.is_none() && fox.distance(g.figure.pos) < 2.4 {
                caught = Some(f as f32 / 60.0);
            }
            if caught.is_some() {
                fox_far = fox_far.max(fox.distance(g.figure.pos));
            }
            fox_lost +=
                (g.sim.world.get::<NavAgent>(g.fox.entity).unwrap().status == aengine::nav::NavStatus::NoPath) as usize;
            let d = g.camera.distance();
            if f > 120 {
                biggest = biggest.max(was - d);
                jumps += (was - d > 0.25) as usize;
            }
            was = d;
            visited[g.figure.next] = true;
            if f % 60 == 59 {
                // Stuck: under 0.3 m in a second.
                stuck = if g.figure.pos.distance(last) < 0.3 { stuck + 1.0 } else { 0.0 };
                assert!(stuck < 3.0, "stuck at {:?} heading for trail point {}", g.figure.pos, g.figure.next);
                last = g.figure.pos;
            }
            let p = g.figure.pos;
            assert!((p.y - g.land.height_at(p.x, p.z)).abs() < 0.4, "on the ground (or the paving): {p:?}");
        }
        assert!(visited.iter().all(|v| *v), "went round: {visited:?}");
        eprintln!(
            "fox: caught up at {caught:?} s, then furthest behind {fox_far:.1} m, {fox_lost} frames without a way"
        );
        assert!(caught.is_some_and(|t| t < 30.0), "the fox reaches the figure: {caught:?}");
        assert!(fox_moved > 10.0, "the fox follows down the trail: {fox_moved:.1} m");
        assert!(fox_far < 6.0, "and keeps up: {fox_far:.1} m behind at most");
        assert!(fox_lost < 60, "always finding a way: {fox_lost} frames lost");
        eprintln!("camera: biggest pull-in in one frame {biggest:.2} m, {jumps} frames over 0.25 m");
        assert!(jumps == 0, "the camera ramps in for stones, it doesn't jump: {jumps} jumps, biggest {biggest:.2} m");
    }

    /// Walked by hand off the trail, out across the meadow and round, the
    /// fox keeps up (the user lost it there when the walkable grid covered
    /// only the trail and the ruin).
    #[test]
    fn the_fox_follows_into_the_meadow() {
        let mut g = Garden::new();
        // Up to the ruin first, until the fox has noticed the figure.
        let mut t = 0;
        while g.sim.world.get::<Perception>(g.fox.entity).unwrap().of(g.walker).is_none() {
            g.advance(1.0 / 60.0, Vec3::ZERO);
            t += 1;
            assert!(t < 60 * 40, "the fox notices the figure coming up the trail");
        }
        eprintln!("meadow: noticed after {:.1} s", t as f32 / 60.0);
        let dirs =
            [Vec3::new(-1.0, 0.0, 0.3), Vec3::new(-0.2, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.6), Vec3::new(0.3, 0.0, -1.0)];
        let mut far = 0.0f32;
        let start = g.figure.pos;
        for f in 0..60 * 48 {
            g.advance(1.0 / 60.0, dirs[f / (60 * 12)].normalize());
            let fox = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
            if f > 60 * 6 {
                far = far.max(fox.distance(g.figure.pos));
            }
        }
        eprintln!("meadow: fox at most {far:.1} m behind, figure ended at {:?}", g.figure.pos);
        assert!(g.figure.pos.distance(start) > 8.0, "went off");
        assert!(far < 5.0, "the fox keeps up across the meadow: {far:.1} m behind at most");
    }

    /// The fox's choices: it follows the figure walking up, rests beside
    /// it when it stops, sniffs about once it has stood a while, and
    /// follows again when it walks off.
    #[test]
    fn controls_rebind_on_the_controls_screen() {
        use aengine::core::{KeyEvent, KeyState, Mods, PadEvent};
        struct Probe<'a>(&'a mut Garden, &'a mut Vec<(u64, f32, bool)>);
        impl Game for Probe<'_> {
            fn update(&mut self, ctx: &mut Ctx) {
                self.0.update(ctx);
                self.1.push((ctx.frame(), self.0.idle, self.0.screen.is_some()));
            }
            fn draw(&mut self, _: &Ctx, _: &mut Grid) {}
        }
        let key = |k| Event::press(k);
        let pad = |b| Event::Pad(PadEvent::Down(b));
        let mut g = Garden::new();
        // Jump is the fifth row: k opens, down ×4, enter, then the pad's
        // north button (the trail's) becomes jump's pad button; esc closes.
        let mut b = aengine::render::headless::Headless::new(40)
            .with_event(2, key(Key::Char('k')))
            .with_event(4, key(Key::Down))
            .with_event(5, key(Key::Down))
            .with_event(6, key(Key::Down))
            .with_event(7, key(Key::Down))
            .with_event(9, key(Key::Enter))
            .with_event(11, pad(PadButton::North))
            .with_event(13, Event::Key(KeyEvent { key: Key::Escape, mods: Mods::empty(), state: KeyState::Pressed }))
            .with_event(20, pad(PadButton::North));
        let mut log = Vec::new();
        let cfg = Config { cols: 80, rows: 30, fps: 1000, ..Default::default() };
        aengine::run_with(&cfg, Probe(&mut g, &mut log), &mut b).unwrap();
        // (The backend's frame n is the game's frame n + 1.)
        let open = |f: u64| log.iter().find(|l| l.0 == f + 1).unwrap().2;
        assert!(!open(1) && open(2) && open(12) && !open(13), "opened on k, closed on esc");
        assert_eq!(g.input.bindings("play", Act::Jump), [Binding::Key(Key::Char(' ')), Binding::Pad(PadButton::North)]);
        assert_eq!(g.input.bindings("play", Act::Trail), [Binding::Key(Key::Char('o'))], "taken from the trail");
        // The north button now jumps (the walker stops idling) and no
        // longer sends it down the trail.
        let idle = |f: u64| log.iter().find(|l| l.0 == f + 1).unwrap().1;
        assert!(idle(19) > 0.25 && idle(20) < 0.01, "{} {}", idle(19), idle(20));
        // The screen lists each action with what's bound to it.
        g.screen = Some(ControlsScreen { row: 4, listening: false, note: None });
        let mut s = Grid::new(80, 30);
        g.draw_controls(&mut s);
        let text = s.to_text();
        if std::env::var_os("NG_PRINT").is_some() {
            eprintln!("{text}");
        }
        assert!(text.contains("jump") && text.contains("key:space  pad:north"), "{text}");
        assert!(text.contains("walk forward") && text.contains("key:w  key:up  axis:left_y+"), "{text}");
    }

    #[test]
    fn the_other_views_see_from_good_places() {
        let mut g = Garden::new();
        // The flyover, every 0.1 s round its loop: above the hill and out
        // of every stone, never jumping.
        let phys = g.sim.world.resource::<Physics>();
        let pillar = g.land.ground(pillar_at(0).x, pillar_at(0).y) + Vec3::Y;
        assert!(!phys.overlapping_ball(pillar, 0.5, &[g.ground]).is_empty(), "(the check finds stone)");
        let (mut last, mut lowest, mut fastest) = (None::<Vec3>, f32::MAX, 0.0f32);
        for i in 0..=(g.flyover.duration() * 10.0) as i32 {
            let k = g.flyover.sample(i as f32 * 0.1).unwrap();
            let p = k.position;
            lowest = lowest.min(p.y - g.land.height_at(p.x, p.z));
            let inside = phys.overlapping_ball(p, 0.5, &[g.ground]);
            assert!(inside.is_empty(), "at {:.1} s inside {inside:?} at {p}", i as f32 * 0.1);
            if let Some(l) = last {
                fastest = fastest.max(p.distance(l) / 0.1);
            }
            last = Some(p);
        }
        assert!(lowest > 1.0, "{lowest}");
        assert!(fastest < 3.5, "{fastest} m/s");
        // Through the figure's eyes: walking ahead goes where it looks, the
        // eye at head height.
        g.view = View::Eyes;
        g.eyes.yaw = 1.0;
        let from = g.figure.pos;
        for _ in 0..120 {
            let (_, ahead) = g.eyes.ground_axes();
            g.advance(1.0 / 60.0, ahead);
        }
        let went = g.figure.pos - from;
        let (_, ahead) = g.eyes.ground_axes();
        assert!(went.dot(ahead) > 1.5 && went.dot(ahead) > 4.0 * went.cross(ahead).length(), "{went}");
        let eye = g.eyes.eye_position().y - g.figure.pos.y;
        assert!((1.5..1.7).contains(&eye), "{eye}");
        // The isometric view keeps the figure in the middle.
        g.view = View::Isometric;
        g.iso.snap();
        let mut cam = aengine::raster::Camera3D::default();
        g.iso.apply(&mut cam);
        let p = cam.project(g.figure.pos, 1.6).unwrap();
        assert!(p.x.abs() < 0.01 && p.y.abs() < 0.01, "{p}");
    }

    /// The isometric view pans smoothly after the walker: no frame moves
    /// the picture by a whole letter cell (snapped to the grid it jumped
    /// one every 10–11 frames, which read as a shake with every step).
    #[test]
    fn the_isometric_view_pans_smoothly() {
        let mut g = Garden::new();
        g.view = View::Isometric;
        g.iso.track(g.figure.pos);
        g.iso.snap();
        let mut cam = aengine::raster::Camera3D::default();
        let (cols, rows, aspect) = (296.0, 100.0, 1.64);
        let (mut last, mut biggest, mut went) = (None::<Vec3>, 0.0f32, 0.0f32);
        for _ in 0..240 {
            let (_, ahead) = g.iso.ground_axes();
            g.advance(1.0 / 60.0, ahead);
            g.iso.apply(&mut cam);
            if let Some(l) = last {
                let d = cam.position - l;
                let cells = Vec2::new(
                    d.dot(cam.right()) / (g.iso.height * aspect / cols),
                    d.dot(cam.up()) / (g.iso.height / rows),
                );
                biggest = biggest.max(cells.length());
                went += cells.length();
            }
            last = Some(cam.position);
        }
        assert!(went > 10.0, "it panned: {went} cells");
        assert!(biggest < 0.5, "a frame moved {biggest} cells");
    }

    #[test]
    fn the_fox_chooses_what_to_do() {
        let mut g = Garden::new();
        let mut log: Vec<FoxDo> = Vec::new();
        let note = |g: &Garden, log: &mut Vec<FoxDo>| {
            if log.last() != Some(&g.fox.doing()) {
                log.push(g.fox.doing());
            }
        };
        // The trail up until the fox has caught up.
        let mut t = 0;
        while g.fox.doing() != FoxDo::Follow
            || g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation.distance(g.figure.pos) > 2.5
        {
            g.advance(1.0 / 60.0, Vec3::ZERO);
            note(&g, &mut log);
            t += 1;
            assert!(t < 60 * 60, "the fox comes to the figure: {log:?}");
        }
        // Standing still (holding a key's worth of nothing: by hand, so the
        // trail doesn't resume) for 8 s.
        g.idle = 0.0;
        for _ in 0..60 * 8 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
            g.idle = 0.0;
            note(&g, &mut log);
        }
        // Then off down the hill.
        for _ in 0..60 * 5 {
            g.advance(1.0 / 60.0, Vec3::new(1.0, 0.0, 1.0).normalize());
            note(&g, &mut log);
        }
        eprintln!("fox did: {log:?}");
        let after = |a: FoxDo, b: FoxDo| {
            let i = log.iter().position(|&x| x == a);
            i.is_some_and(|i| log[i..].contains(&b))
        };
        assert!(log.contains(&FoxDo::Follow), "follows: {log:?}");
        assert!(after(FoxDo::Follow, FoxDo::Rest), "rests when the figure stops: {log:?}");
        assert!(after(FoxDo::Rest, FoxDo::Sniff), "sniffs about after a while: {log:?}");
        assert_eq!(log.last(), Some(&FoxDo::Follow), "follows again: {log:?}");
    }

    /// A frame by the fire and the fox, headless at the user's window size:
    /// `NG_SHOT=dir cargo test --release --example night_garden snapshot -- --ignored`
    /// (`NG_YAW`, `NG_DIST` turn and move the camera).
    #[test]
    #[ignore]
    fn snapshot() {
        let Ok(dir) = std::env::var("NG_SHOT") else { return };
        let ctx = aengine::render::gpu::headless_context().unwrap();
        let mut g = Garden::new();
        g.scene = Some(Scene::new(Gpu3D::with_context(&ctx).unwrap(), &g.land, &g.body, &g.fox.model).unwrap());
        let env = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let fire = g.land.ground(RUIN.x, RUIN.y);
        let fox = fire + FOX_SPOT;
        for _ in 0..30 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        // `NG_WALK` seconds: the figure walks off from the fire first (the
        // fox follows), and the shot looks at the fox.
        let walk = env("NG_WALK", 0.0);
        let mut fox = fox;
        if walk > 0.0 {
            let to = g.land.ground(RUIN.x, RUIN.y) - g.figure.pos;
            for f in 0..(walk * 60.0) as usize {
                let d = if f < 120 { Vec3::new(to.x, 0.0, to.z) } else { Vec3::new(-1.0, 0.0, 0.4) };
                g.advance(1.0 / 60.0, d.normalize());
            }
            fox = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
        }
        g.camera.orbit.target = (fire + fox) / 2.0 + Vec3::Y * 0.4;
        if walk > 0.0 {
            g.camera.orbit.target = (fox + g.figure.pos) / 2.0 + Vec3::Y * 0.5;
        }
        // `NG_PAINT`: the painted look (no letters), to see shapes.
        if std::env::var("NG_PAINT").is_ok() {
            g.letters = false;
        }
        let (lo, hi) = g.fox.model.bounds();
        eprintln!(
            "fox at {:?}, lift {:.2}, size {:?}, walk {:.2} run {:.2} m/s",
            g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation,
            g.fox.lift,
            (hi - lo) * FOX_SCALE,
            g.fox.walk.1,
            g.fox.run.1
        );
        // `NG_FOX`: look at the fox itself.
        if std::env::var("NG_FOX").is_ok() {
            g.camera.orbit.target = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation + Vec3::Y * 0.3;
        }
        g.camera.orbit.yaw = env("NG_YAW", 2.3);
        g.camera.orbit.pitch = env("NG_PITCH", -0.15);
        g.camera.orbit.distance = env("NG_DIST", 2.2);
        g.camera.clear = f32::INFINITY;
        g.lift = 0.0;
        g.idle = 0.0;
        g.paused = true;
        if let Ok(v) = std::env::var("NG_SEP") {
            g.style.separation = v.parse().unwrap();
        }
        // `NG_VIEW`: eyes (looking `NG_YAW`), iso (turned `NG_TURN`
        // quarters), or fly (at `NG_T` seconds).
        match std::env::var("NG_VIEW").as_deref() {
            Ok("eyes") => {
                g.view = View::Eyes;
                g.eyes.yaw = env("NG_YAW", 2.3);
                g.eyes.pitch = env("NG_PITCH", -0.1);
            }
            Ok("iso") => {
                g.view = View::Isometric;
                g.iso.quarter = env("NG_TURN", 0.0) as i32;
                g.iso.goal_height = env("NG_DIST", 14.0);
                g.iso.track(g.figure.pos);
                g.iso.snap();
            }
            Ok("fly") => {
                g.view = View::Flyover;
                g.fly_t = env("NG_T", 0.0);
            }
            _ => {}
        }
        let view = Rect::new(0, 0, 160, 50);
        for _ in 0..20 {
            let _ = g.render(&mut Grid::new(view.w, view.h), view, (1480, 900));
            g.t += 1.0 / 60.0;
        }
        let sc = g.scene.as_ref().unwrap();
        sc.r.wait();
        let img = aengine::render::gpu::read_texture(&ctx.device, &ctx.queue, sc.r.layer_texture().unwrap()).unwrap();
        img.save_png(&format!("{dir}/ng_shot.png")).unwrap();
    }
}
