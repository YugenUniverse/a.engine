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
//! Arrows / WASD: walk (relative to the camera; o: the figure walks its
//! trail by itself, until you walk it again) · space: jump · mouse: drag to orbit,
//! wheel to zoom · 1 / 2 / 3: wide / mid / close shot · c: cinematic (the
//! shot changes by itself) · g: grass · b: bloom · f: fog · r: resolution
//! (auto by default: fewer pixels where the scene gets heavy, like close to
//! the ruin, to hold 60 fps; or fixed 100 / 75 / 50%)
//! · p: pause · j: journal · esc: the menu (journal, settings with
//! volumes and the language, controls, save, load) · q: quit.
//!
//! Lanterns (the flagship slice grows here): Wren, the lantern keeper,
//! sits by the fire. Talk to her (t): the meadow's lanterns went dark when
//! a shade-wolf came with the fog. Take it on and it comes up out of the
//! west meadow: it closes in, crouches (eyes flaring), lunges and bites,
//! stands winded a moment, backs off and comes again. Swing your lantern
//! (e, or the right mouse button) when it's in reach: four blows. It bites
//! five times and you wake by the fire. Bring the news back to Wren, and
//! the lanterns are lit again.
//!
//! Needs the GPU window (the picture goes straight to the screen); in a
//! terminal it says so and quits.

mod screens;
mod sound;
mod title;
mod wolf;

use std::f32::consts::{PI, TAU};

use aengine::story::Conversation;
use screens::Screen;
use wolf::WolfDo;
use wolf::{WOLF_HP, WOLF_SCALE, Wolf, crouch_pose, eye_spots, shade_wolf};

use aengine::ai::{Curve, Fsm, Noise, Noticeable, Perception, Senses, Utility, add_perception, consider};
use aengine::app::actions::{Binding, InputMap};
use aengine::asset::humanoid::clips;
use aengine::asset::{Model, Play, Player, Pose};
use aengine::core::{PadAxis, PadButton};
use aengine::fx::Shake;
use aengine::gpu3d::{
    AsciiSprite, FieldLayers, FieldPush, GlyphSprite, Gpu3D, GrassLayer, GroundField, MeshId, ParticleEmitter,
    Particles, SpriteBatch, SpriteStyle, Wind,
};
use aengine::gpu3d::{Bloom, DynamicScale, GpuModel};
use aengine::nav::{NavAgent, NavGrid, NavSettings, Navigation, add_navigation};
use aengine::physics::{
    Body, CharacterController, CharacterMove, CharacterState, Collider, Contact, Physics, ReportContacts, Surface,
    add_physics, surface_under,
};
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
/// The ending: seconds the camera takes to swing out over the meadow
/// before the first lantern lights, and to linger once the last is lit.
const SHOW_LEAD: f32 = 2.0;
const SHOW_TAIL: f32 = 2.5;
/// When, in the dip to black that starts it, the ending cuts to the meadow.
const SHOW_CUT: f32 = 0.6;
/// The ending card: seconds it stays up unless a key is pressed.
const CARD_HOLD: f32 = 14.0;
/// With the wolf near, the figure hurries (runs).
const ALERT_SPEED: f32 = 2.6;
const ALERT_RANGE: f32 = 10.0;
/// The body's clips (the order `folk` puts them in).
const IDLE_CLIP: usize = 0;
const WALK: usize = 1;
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

/// A lantern catching: brighter (up to 4×) while it lights (`lit` 0..1),
/// settling to 1 once lit.
fn flare(lit: f32) -> f32 {
    if lit < 1.0 { 1.0 + 3.0 * (lit * PI).sin() } else { 1.0 }
}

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
/// What's underfoot at `at` (for `who`, passed through): a tagged
/// collider's surface (the ruin's stone, the posts' wood), else the land:
/// the trail's dirt, or grass.
fn surface_of(world: &aengine::world::bevy_ecs::world::World, at: Vec3, who: Entity) -> &'static str {
    match surface_under(world, at, &[who]) {
        Some((_, Some(s))) => s.0,
        _ if trail_distance(Vec2::new(at.x, at.z)) < 0.45 => Surface::DIRT.0,
        _ => Surface::GRASS.0,
    }
}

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
const FOX_SCALE: f32 = 0.0065;
/// Its run is authored slow (a lazy lope at 1x, as the model viewer found).
const FOX_RUN_PACE: f32 = 1.7;

/// Wren, the lantern keeper: where she sits by the fire (from the ruin's
/// centre), and how near to talk.
const KEEPER_SPOT: Vec2 = Vec2::new(-1.0, -1.9);
const TALK_RANGE: f32 = 2.3;
/// The shade-wolf's den, in the west meadow.
const WOLF_DEN: Vec2 = Vec2::new(-11.0, 7.0);
/// Lantern posts along the lower trail: dark while the wolf hunts.
const POSTS: [Vec2; 4] = [Vec2::new(6.1, 5.95), Vec2::new(6.4, 0.4), Vec2::new(-5.4, 0.15), Vec2::new(-4.0, 6.7)];
/// The figure's health, its swing (the attack clip's length; the blow lands
/// at SWING_HIT) and its reach in front.
const HERO_HP: i32 = 5;
const SWING: f32 = 0.55;
const SWING_HIT: f32 = 0.26;
const REACH: f32 = 1.75;
/// Down this long before waking by the fire (s).
const DOWN: f32 = 3.0;

/// What a choice in a talk does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deed {
    /// Take on the wolf (it comes up out of the meadow).
    Hunt,
    /// The news brought back: the lanterns are lit again.
    Thanks,
}

/// How the quest stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Quest {
    Unasked,
    Hunting,
    /// The wolf is down; Wren doesn't know yet.
    Slain,
    Done,
}

/// What the player can do (bound to keys, mouse and gamepad in
/// `controls()`; rebound on the controls screen, `k`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Forward,
    Back,
    Left,
    Right,
    Jump,
    Attack,
    Talk,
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
    Journal,
    Menu,
    Quit,
    // The controls screen.
    MenuUp,
    MenuDown,
    MenuPick,
    MenuBack,
    MenuReset,
}

/// The actions the controls screen lists (rebindable).
const PLAY_ACTS: [Act; 20] = [
    Act::Forward,
    Act::Back,
    Act::Left,
    Act::Right,
    Act::Jump,
    Act::Attack,
    Act::Talk,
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
    Act::Journal,
    Act::Menu,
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
        (Act::Attack, vec![c('e'), Mouse(aengine::core::MouseButton::Right), Pad(PadButton::West)]),
        (Act::Talk, vec![c('t'), K(Key::Enter), Pad(PadButton::East)]),
        (Act::LookLeft, vec![c('z'), Axis(PadAxis::RightX, false)]),
        (Act::LookRight, vec![c('x'), Axis(PadAxis::RightX, true)]),
        (Act::LookUp, vec![Axis(PadAxis::RightY, true)]),
        (Act::LookDown, vec![Axis(PadAxis::RightY, false)]),
        (Act::ZoomIn, vec![Scroll(true), Pad(PadButton::RightBumper)]),
        (Act::ZoomOut, vec![Scroll(false), Pad(PadButton::LeftBumper)]),
        (Act::Trail, vec![c('o'), Pad(PadButton::North)]),
        (Act::Pause, vec![c('p')]),
        (Act::View, vec![c('v'), Pad(PadButton::RightStick)]),
        (Act::Controls, vec![c('k')]),
        (Act::Journal, vec![c('j'), Pad(PadButton::Select)]),
        (Act::Menu, vec![K(Key::Escape), Pad(PadButton::Start)]),
        (Act::Quit, vec![c('q')]),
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
        (Act::Attack, "swing the lantern"),
        (Act::Talk, "talk"),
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
        (Act::Journal, "journal"),
        (Act::Menu, "menu"),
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
    m = m.context("play", false).context("menu", true).context("talk", true);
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
    // Talking: up and down through the choices, on, away.
    let talk = [
        (Act::MenuUp, vec![K(Key::Up), c('w'), Pad(PadButton::DPadUp), Axis(PadAxis::LeftY, true)]),
        (Act::MenuDown, vec![K(Key::Down), c('s'), Pad(PadButton::DPadDown), Axis(PadAxis::LeftY, false)]),
        (
            Act::MenuPick,
            vec![K(Key::Enter), c(' '), c('t'), c('e'), Pad(PadButton::South), Mouse(aengine::core::MouseButton::Left)],
        ),
        (Act::MenuBack, vec![K(Key::Escape), Pad(PadButton::East)]),
    ];
    for (a, bs) in talk {
        for b in bs {
            m = m.bind("talk", a, b);
        }
    }
    m.set_active("menu", false);
    m.set_active("talk", false);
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

/// The world the figure walks in.
struct World3 {
    sim: Sim,
    walker: Entity,
    keeper: Entity,
    ground: Entity,
    rubble: Vec<(Entity, f32)>,
    fox: Entity,
    posts: Vec<Entity>,
}

fn build_world(land: &Heightmap, start: Vec3) -> World3 {
    let mut sim = Sim::new();
    add_physics(&mut sim);
    add_navigation(&mut sim);
    add_perception(&mut sim);
    let w = &mut sim.world;
    let ground = w.spawn((Transform::IDENTITY, Collider::terrain(land))).id();
    let top = land.height_at(RUIN.x, RUIN.y);
    w.spawn((Transform::from_xyz(RUIN.x, top - 0.05, RUIN.y), Collider::cylinder(0.08, RING + 0.5), Surface::STONE));
    for (i, &h) in PILLARS.iter().enumerate() {
        if h > 0.0 {
            let at = pillar_at(i);
            w.spawn((
                Transform::from_xyz(at.x, top + h / 2.0, at.y),
                Collider::cylinder(h / 2.0, 0.42),
                Surface::STONE,
            ));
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
            Surface::STONE,
        ));
    }
    let fallen = pillar_at(1) + Vec2::new(1.0, 0.9);
    w.spawn((
        Transform::from_translation(land.ground(fallen.x, fallen.y) + Vec3::Y * 0.3)
            .with_rotation(Quat::from_rotation_y(0.7) * Quat::from_rotation_z(PI / 2.0)),
        Collider::cylinder(0.85, 0.42),
        Surface::STONE,
    ));
    // The fire and its ring of stones: walked around, not through.
    let fire = land.ground(RUIN.x, RUIN.y);
    w.spawn((Transform::from_translation(fire + Vec3::Y * 0.2), Collider::cylinder(0.25, 0.6), Surface::STONE));
    let post = land.ground(SIGN.x, SIGN.y);
    w.spawn((Transform::from_translation(post + Vec3::Y * 0.6), Collider::cylinder(0.6, 0.08), Surface::WOOD));
    let posts = POSTS
        .iter()
        .map(|p| {
            w.spawn((
                Transform::from_translation(land.ground(p.x, p.y) + Vec3::Y * 0.8),
                Collider::cylinder(0.8, 0.07),
                Surface::WOOD,
            ))
            .id()
        })
        .collect();
    // Wren, sitting it out by the fire (a character: walked round).
    let spot = RUIN + KEEPER_SPOT;
    let keeper = w
        .spawn((
            Transform::from_translation(land.ground(spot.x, spot.y)),
            CharacterController { radius: 0.25, height: 1.55, ..CharacterController::default() },
            Interpolated::default(),
        ))
        .id();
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
                Surface::STONE,
                ReportContacts,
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
    World3 { sim, walker, keeper, ground, rubble, fox, posts }
}

/// The wolf's body in the world: a character the size of a big wolf that
/// walks itself, sees well in the dark and hears footsteps.
fn spawn_wolf(sim: &mut Sim, at: Vec3) -> Entity {
    sim.world
        .spawn((
            Transform::from_translation(at),
            CharacterController { radius: 0.3, height: 0.85, step: 0.3, mass: 45.0, ..CharacterController::default() },
            NavAgent::new(2.6).arriving(0.3, 0.8),
            Senses { range: 13.0, fov: 220f32.to_radians(), near: 3.0, eye: 0.6, memory: 6.0, ..Senses::default() },
            Interpolated::default(),
        ))
        .id()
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
    /// How fast it goes with the stick all the way (it hurries when
    /// there's danger near).
    top: f32,
    /// How fast it turns (rad/s) and how long it has stood idle (s).
    turn: f32,
    rest: f32,
}

impl Figure {
    /// Walk toward `dir` (horizontal, length 0..1) for `dt` seconds: the
    /// velocity it wants over the ground (the physics moves it).
    fn walk(&mut self, dir: Vec3, dt: f32) -> Vec3 {
        let want = dir.length().min(1.0) * self.top;
        self.speed += (want - self.speed) * (1.0 - (-dt * 6.0).exp());
        if dir.length_squared() > 1e-6 {
            let d = dir.normalize();
            // Turn toward it (quickly, but not in one frame).
            let k = 1.0 - (-dt * 8.0).exp();
            let was = self.facing;
            self.facing = (self.facing + (d - self.facing) * k).normalize_or(d);
            self.turn = was.angle_between(self.facing) / dt.max(1e-4);
        } else {
            self.turn = 0.0;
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

/// Wren: her body (folk in a keeper's colors), playing idle, and
/// where she faces (the fire, or whoever talks to her).
struct Keeper {
    entity: Entity,
    model: Model,
    player: Player,
    facing: Vec3,
    /// How fast she turns (rad/s) and how long she has stood idle (s).
    turn: f32,
    rest: f32,
}

/// The figure in a fight.
/// The ending card (see `Garden::fade`): seconds up, and seconds since it
/// began to fade out.
struct Card {
    t: f32,
    out: Option<f32>,
}

struct Hero {
    hp: i32,
    /// Seconds into a swing of the lantern, and whether it has landed.
    swing: Option<f32>,
    landed: bool,
    /// A bite's red flash, and the moment it reels (no walking) (s left).
    flash: f32,
    reel: f32,
    /// Down (s so far), then waking by the fire.
    down: Option<f32>,
}

impl Hero {
    fn new() -> Self {
        Self { hp: HERO_HP, swing: None, landed: false, flash: 0.0, reel: 0.0, down: None }
    }

    fn up(&self) -> bool {
        self.down.is_none()
    }
}

/// How long a [`Pop`] floats (s).
const POP_LIFE: f32 = 0.9;

/// A word that pops up in the world where something happened.
struct Pop {
    at: Vec3,
    text: &'static str,
    color: Rgba,
    age: f32,
}

impl Pop {
    fn new(at: Vec3, text: &'static str, color: Rgba) -> Self {
        Self { at, text, color, age: 0.0 }
    }
}

/// A lantern at `m` (a unit lantern: about a unit tall, centered): a
/// glass box in `glass`, its dark iron frame (corner posts, a base, a
/// cap with a little roof) and a ring to hang it by, so it reads as a
/// lantern close up, not a glowing cube.
fn draw_lantern(r: &mut Gpu3D, cube: MeshId, m: Mat4, glass: &Material) {
    let iron = Material { specular: 0.5, shininess: 24.0, ..Material::color(Vec3::new(0.09, 0.08, 0.08)) };
    let part = |at: Vec3, size: Vec3| m * Mat4::from_translation(at) * Mat4::from_scale(size);
    r.draw(cube, part(Vec3::ZERO, Vec3::new(0.66, 0.78, 0.66)), glass);
    r.draw(cube, part(Vec3::new(0.0, -0.45, 0.0), Vec3::new(0.86, 0.12, 0.86)), &iron);
    r.draw(cube, part(Vec3::new(0.0, 0.45, 0.0), Vec3::new(0.9, 0.12, 0.9)), &iron);
    r.draw(cube, part(Vec3::new(0.0, 0.57, 0.0), Vec3::new(0.55, 0.14, 0.55)), &iron);
    r.draw(cube, part(Vec3::new(0.0, 0.72, 0.0), Vec3::new(0.08, 0.2, 0.3)), &iron);
    for (x, z) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
        r.draw(cube, part(Vec3::new(0.36 * x, 0.0, 0.36 * z), Vec3::new(0.09, 0.84, 0.09)), &iron);
    }
}

/// The sky dome (unit radius, seen from inside): near black overhead, a
/// deep blue glow down at the horizon, warmer and brighter toward the moon
/// (behind the ruin, opposite the moonlight's direction), and dark again
/// below it (under the hills).
fn sky_dome() -> Mesh {
    let mut m = Mesh::sphere(1.0, 48, 24);
    let toward = Vec3::new(-0.12, 0.0, -1.0).normalize();
    for v in &mut m.vertices {
        let d = v.pos.normalize_or_zero();
        let up = d.y;
        // The glow: strongest just above the horizon, gone by 35° up.
        let band = (1.0 - (up.max(0.0) / 0.6)).clamp(0.0, 1.0).powf(2.5) * (up + 0.08).clamp(0.0, 0.08) / 0.08;
        let moon = d.dot(toward).max(0.0).powf(6.0);
        let horizon = Vec3::new(0.035, 0.05, 0.11) + Vec3::new(0.05, 0.055, 0.07) * moon;
        v.color = Vec3::new(0.004, 0.005, 0.012) + horizon * band;
    }
    m
}

/// A standing figure's clip: talking (with its hands), stepping round
/// on the spot while it turns faster than about 45°/s, or idle, breaking
/// a long idle (`rest`, s) with a fidget.
fn stand(player: &mut Player, model: &Model, turn: f32, rest: &mut f32, talking: bool, dt: f32) {
    let now = player.current(0).map(|(c, _)| c);
    let mut play = |clip: usize, how: Play| {
        if now != Some(clip) {
            player.play(model, 0, clip, how);
        }
    };
    if talking {
        play(clips::TALK, Play::default().fade(0.35));
        *rest = 0.0;
    } else if turn > 0.8 {
        play(clips::TURN, Play::default().fade(0.15));
        *rest = 0.0;
    } else if now == Some(clips::LOOK) && !player.finished(0, model) {
        // (The fidget plays out.)
    } else {
        *rest += dt;
        if *rest > 9.0 {
            *rest = 0.0;
            player.play(model, 0, clips::LOOK, Play::default().fade(0.5).once());
        } else if now != Some(IDLE_CLIP) {
            player.play(model, 0, IDLE_CLIP, Play::default().fade(0.4));
        }
    }
}

/// The fox's body and how it moves: the model, its clips (Survey, Walk,
/// Bones of the fox model (the Khronos sample Fox) its sitting moves.
struct FoxBones {
    root: usize,
    hip: usize,
    neck: usize,
    head: usize,
    /// Front legs: upper arm, forearm, paw (left, right).
    arms: [[usize; 3]; 2],
    /// Hind legs: thigh, shin, hock, toes (left, right).
    legs: [[usize; 4]; 2],
    tail: [usize; 3],
}

impl FoxBones {
    fn find(model: &Model) -> Option<Self> {
        let n = |name: &str| model.nodes.iter().position(|x| x.name == name);
        Some(Self {
            root: n("b_Root_00")?,
            hip: n("b_Hip_01")?,
            neck: n("b_Neck_04")?,
            head: n("b_Head_05")?,
            arms: [
                [n("b_LeftUpperArm_09")?, n("b_LeftForeArm_010")?, n("b_LeftHand_011")?],
                [n("b_RightUpperArm_06")?, n("b_RightForeArm_07")?, n("b_RightHand_08")?],
            ],
            legs: [
                [n("b_LeftLeg01_015")?, n("b_LeftLeg02_016")?, n("b_LeftFoot01_017")?, n("b_LeftFoot02_018")?],
                [n("b_RightLeg01_019")?, n("b_RightLeg02_020")?, n("b_RightFoot01_021")?, n("b_RightFoot02_022")?],
            ],
            tail: [n("b_Tail01_012")?, n("b_Tail02_013")?, n("b_Tail03_014")?],
        })
    }
}

/// Model-space transforms of a pose.
fn pose_world(model: &Model, pose: &Pose) -> Vec<Mat4> {
    model.world_from_local(&pose.locals.iter().map(|t| t.matrix()).collect::<Vec<_>>())
}

/// Turn node `i` by `q` in model space (about its own joint).
/// A recolouring of a texture's colours (`folk`).
type Dye = fn(Vec3) -> Vec3;

/// A figure from the folk models (assets/models/folk, see its CREDITS):
/// a body, the clothes on it and its hair, coloured its own way
/// (`dye` recolours the clothes' texture, `hair` tints the hair), with the
/// animation library's clips in the order the game plays them ([`clips`]).
/// The body is hidden where the clothes cover it, and the hair where it
/// would poke out of a hood.
fn folk(body: &str, clothes: &[(&str, Dye)], hair: &str, hair_tint: Vec3) -> Model {
    let load = |name: &str| {
        let path = aengine::asset_path!("models/folk").join(name);
        Model::load(&path).unwrap_or_else(|e| panic!("a folk model (assets/models/folk): {e}"))
    };
    let library = load("animations.glb");
    let animated = |n: &str| {
        let mut m = load(n);
        m.add_animations_from(&library);
        m
    };
    let (mut body, mut hair) = (animated(body), animated(hair));
    let mut pieces: Vec<Model> = clothes.iter().map(|(n, _)| animated(n)).collect();
    // (Compared as they'll stand once worn: on the body's bones.)
    hair.stand_on(&body);
    for piece in &mut pieces {
        piece.stand_on(&body);
    }
    for piece in &pieces {
        body.hide_under(piece, 0.03, Some("Idle_Loop"));
        hair.hide_under(piece, 0.035, Some("Idle_Loop"));
    }
    for (piece, (_, dye)) in pieces.iter_mut().zip(clothes) {
        for t in &mut piece.textures {
            let px: Vec<u8> = t
                .rgba()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| {
                    let c = dye(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0) * 255.0;
                    [c.x as u8, c.y as u8, c.z as u8, p[3]]
                })
                .collect();
            *t = Texture::new(t.width(), t.height(), px);
        }
    }
    // The hair, and the body's own hair material (its brows).
    for m in hair.materials.iter_mut().chain(body.materials.iter_mut().filter(|m| m.name.contains("Hair"))) {
        m.material.color *= hair_tint;
    }
    for piece in &pieces {
        body.wear(piece);
    }
    body.wear(&hair);
    let order = [
        "Idle_Loop",
        "Walk_Loop",
        "Jog_Fwd_Loop",
        "Sword_Attack",
        "Hit_Chest",
        "Death01",
        "Idle_Talking_Loop",
        "Walk_Loop",
        "Idle_Loop",
    ];
    body.animations =
        order.iter().map(|n| body.animation(n).cloned().expect("a clip of the folk animations")).collect();
    body
}

/// Wren: the peasant's clothes in slate under a ranger's hood dyed to
/// match, long silver hair framing her face. (The hood also covers where
/// her shoulders meet the collar: the shirt was made for a flatter-
/// shouldered body, and bare skin stood out over it there.)
fn wren_folk() -> Model {
    folk(
        "woman.glb",
        &[("peasant_woman.glb", slate), ("hood_woman.glb", slate_greens)],
        "hair_long.glb",
        Vec3::new(0.95, 0.95, 0.95),
    )
}

/// A ranger's greens dyed Wren's slate blue.
fn slate_greens(c: Vec3) -> Vec3 {
    let k = hsv(c);
    let w = band(k.x, 0.18, 0.5, 0.04) * smooth(0.15, 0.3, k.y);
    c.lerp(from_hsv(Vec3::new(0.6, k.y * 0.45, k.z * 1.1)), w)
}

/// Hue (0..1), saturation, value of a colour, and back.
fn hsv(c: Vec3) -> Vec3 {
    let (max, min) = (c.max_element(), c.min_element());
    let d = max - min;
    let h = if d < 1e-6 {
        0.0
    } else if max == c.x {
        ((c.y - c.z) / d).rem_euclid(6.0)
    } else if max == c.y {
        (c.z - c.x) / d + 2.0
    } else {
        (c.x - c.y) / d + 4.0
    };
    Vec3::new(h / 6.0, if max > 0.0 { d / max } else { 0.0 }, max)
}

fn from_hsv(c: Vec3) -> Vec3 {
    let (h, s, v) = (c.x.rem_euclid(1.0) * 6.0, c.y, c.z);
    let f = |n: f32| {
        let k = (n + h) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Vec3::new(f(5.0), f(3.0), f(1.0))
}

/// The hero's clothes: the ranger's greens turned to the rust red of the
/// old road.
fn rust(c: Vec3) -> Vec3 {
    let k = hsv(c);
    let w = band(k.x, 0.18, 0.5, 0.04) * smooth(0.15, 0.3, k.y);
    c.lerp(from_hsv(Vec3::new(0.02, (k.y * 0.85).min(0.75), k.z * 0.95)), w)
}

/// Wren's clothes: the peasant's dark brown cloth dyed slate blue (the
/// light leather and linen stay; soft edges, so no flecks of brown are
/// left where the cloth's shading crosses a line).
fn slate(c: Vec3) -> Vec3 {
    let k = hsv(c);
    let w = band(k.x, 0.0, 0.16, 0.04) * smooth(0.08, 0.22, k.y) * (1.0 - smooth(0.4, 0.6, k.z));
    c.lerp(from_hsv(Vec3::new(0.6, k.y * 0.45, k.z * 1.15)), w)
}

/// 0 to 1 as `x` goes from `a` to `b`, eased.
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 1 inside `lo..hi`, easing to 0 over `soft` outside it.
fn band(x: f32, lo: f32, hi: f32, soft: f32) -> f32 {
    smooth(lo - soft, lo + soft, x) * (1.0 - smooth(hi - soft, hi + soft, x))
}

fn turn_bone(model: &Model, pose: &mut Pose, i: usize, q: Quat) {
    let world = pose_world(model, pose);
    let parent = model.nodes[i].parent.map_or(Quat::IDENTITY, |p| world[p].to_scale_rotation_translation().1);
    let l = &mut pose.locals[i];
    l.rotation = (parent.inverse() * q * parent * l.rotation).normalize();
}

/// Point bone `i` (its +x runs along it, in this model) toward `dir` in
/// model space, by `k` (0 = as it is, 1 = all the way).
fn aim_bone(model: &Model, pose: &mut Pose, i: usize, dir: Vec3, k: f32) {
    let along = pose_world(model, pose)[i].transform_vector3(Vec3::X).normalize_or_zero();
    let q = Quat::IDENTITY.slerp(Quat::from_rotation_arc(along, dir.normalize()), k);
    turn_bone(model, pose, i, q);
}

/// The fox sitting, by `k` (0 = the pose as it is, 1 = sat): its body
/// tipped back at the hips, which come down to the ground, front legs
/// straight under the chest, hind legs folded beside it (thigh forward,
/// shin back, the hock flat on the ground), the head kept level (it still
/// looks about), the tail laid round its feet. The body is lowered until
/// the lowest paw is on the ground where it stood.
fn fox_sit(model: &Model, b: &FoxBones, pose: &mut Pose, k: f32) {
    if k <= 0.0 {
        return;
    }
    let paws = |pose: &Pose| {
        let w = pose_world(model, pose);
        let y = |i: usize| w[i].transform_point3(Vec3::ZERO).y;
        b.arms.iter().map(|a| y(a[2])).chain(b.legs.iter().map(|l| y(l[3]))).fold(f32::INFINITY, f32::min)
    };
    let ground = paws(pose);
    // (Model space: +z ahead, +y up; a turn about -x lifts the front.)
    turn_bone(model, pose, b.hip, Quat::from_rotation_x(-0.75 * k));
    for (side, a) in b.arms.iter().enumerate() {
        let out = if side == 0 { 0.03 } else { -0.03 };
        aim_bone(model, pose, a[0], Vec3::new(out, -1.0, 0.06), k);
        aim_bone(model, pose, a[1], Vec3::new(0.0, -1.0, 0.02), k);
        aim_bone(model, pose, a[2], Vec3::new(0.0, -0.45, 0.9), k);
    }
    for (side, l) in b.legs.iter().enumerate() {
        let out = if side == 0 { 0.25 } else { -0.25 };
        aim_bone(model, pose, l[0], Vec3::new(out, -0.35, 0.94), k);
        aim_bone(model, pose, l[1], Vec3::new(out * 0.5, -0.6, -0.8), k);
        aim_bone(model, pose, l[2], Vec3::new(0.0, -0.1, 1.0), k);
        aim_bone(model, pose, l[3], Vec3::new(0.0, -0.05, 1.0), k);
    }
    turn_bone(model, pose, b.neck, Quat::from_rotation_x(0.45 * k));
    turn_bone(model, pose, b.head, Quat::from_rotation_x(0.3 * k));
    aim_bone(model, pose, b.tail[0], Vec3::new(0.15, -0.35, -0.92), k);
    aim_bone(model, pose, b.tail[1], Vec3::new(0.6, -0.15, -0.78), k);
    aim_bone(model, pose, b.tail[2], Vec3::new(0.95, -0.05, -0.2), k);
    // Down onto the paws (the root's parent is the model's own space).
    let drop = paws(pose) - ground;
    pose.locals[b.root].translation.y -= drop;
}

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
    /// How far it has sat down (0 standing, 1 sat), and for how long it
    /// has been resting (it sits after a moment).
    sit: f32,
    resting: f32,
    bones: Option<FoxBones>,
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
    /// The figure is talking (with Wren): the fox sits by, it doesn't
    /// wander about underfoot.
    talking: bool,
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
                    consider(|v: &FoxView| (!v.talking) as u8 as f32),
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
        talking: bool,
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
            talking,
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
        self.resting = if pick == FoxDo::Rest { self.resting + dt } else { 0.0 };
        self.mind.tick(dt);
        // Sat, it gets up before it goes anywhere.
        if self.sit > 0.2 && out.0.is_some() {
            return (None, out.1);
        }
        out
    }

    /// The pose to draw: its clip, and sitting as far as it has sat.
    fn pose(&self) -> Pose {
        let mut pose = self.player.pose(&self.model);
        if let Some(b) = &self.bones {
            let k = self.sit * self.sit * (3.0 - 2.0 * self.sit);
            fox_sit(&self.model, b, &mut pose, k);
        }
        pose
    }

    fn new(entity: Entity) -> Self {
        let mut model =
            Model::load(aengine::asset_path!("models/fox/fox.glb")).expect("the fox model (assets/models/fox)");
        let clip = |name: &str| model.animations.iter().position(|a| a.name == name).unwrap_or(0);
        let (idle, walk, run) = (clip("Survey"), clip("Walk"), clip("Run"));
        let speed = |c: usize, pace: f32| (model.stride(c).speed * FOX_SCALE * pace).max(0.1);
        let (walk_speed, run_speed) = (speed(walk, 1.0), speed(run, FOX_RUN_PACE));
        model.mark_footsteps(walk);
        model.mark_footsteps(run);
        let lift = -model.bounds().0.y * FOX_SCALE;
        let bones = FoxBones::find(&model);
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
            sit: 0.0,
            resting: 0.0,
            bones,
        }
    }

    /// Animate for its velocity over the ground: looking about when still,
    /// walking or running at the pace that matches its speed, turning to
    /// where it goes.
    /// Returns how many paws landed.
    fn update(&mut self, velocity: Vec3, dt: f32) -> usize {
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
        // Resting a moment by the figure, it sits down (slowly), and gets
        // up quicker when it's off again.
        let sit = self.doing() == FoxDo::Rest && self.resting > 0.8 && speed < 0.08;
        self.sit = if sit { (self.sit + dt / 0.7).min(1.0) } else { (self.sit - dt / 0.35).max(0.0) };
        if speed > 0.1 {
            let d = Vec3::new(v.x, 0.0, v.y) / speed;
            let k = 1.0 - (-dt * 7.0).exp();
            self.facing = (self.facing + (d - self.facing) * k).normalize_or(d);
        }
        let step = self.player.update(&self.model, dt);
        step.events.iter().filter(|e| e.name == "footstep" && e.weight > 0.5).count()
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
    /// The sky round the camera: dark overhead, a deep blue glow along the
    /// horizon, brightest under the moon (vertex colors).
    sky: MeshId,
    body: GpuModel,
    grass: SpriteBatch,
    flowers: SpriteBatch,
    grass_set: GlyphSetId,
    flower_set: GlyphSetId,
    spark_set: GlyphSetId,
    /// ASCII art standing in the world: the signpost's board.
    sign: AsciiSprite,
    fox: GpuModel,
    keeper: GpuModel,
    wolf: GpuModel,
    /// One-off sprays used in turn: sparks off a blow, the wolf's embers.
    sparks: Vec<Particles>,
    next_spark: usize,
    fur: GlyphSetId,
    /// The fire (GPU particles): flames and embers on the wind, their
    /// glyphs cooling `*` `+` `.`.
    fire: [Particles; 2],
    cooling: GlyphSetId,
    tongues: GlyphSetId,
    /// Dust where the figure's feet land: one-shot puffs used in turn.
    dust: Vec<Particles>,
    next_dust: usize,
    puffs: GlyphSetId,
    ramp: GlyphSetId,
    stone: GlyphSetId,
    soil: GlyphSetId,
    cloth: GlyphSetId,
    moss: TextureId,
    /// Wood grain for the lantern posts.
    grain: TextureId,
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
    /// The lantern posts' colliders (thin: the camera passes them).
    posts: Vec<Entity>,
    keeper: Keeper,
    /// The shade-wolf once it's out (and its body, built once).
    wolf: Option<Wolf>,
    wolf_model: Model,
    /// Its eyes on its head (the head bone's space).
    wolf_eyes: [Vec3; 2],
    quest: Quest,
    /// Talking with Wren: the conversation, its box, the box's own UI
    /// (warm colours) and layer.
    talk: Option<Conversation>,
    speech: aengine::ui::Speech,
    talk_ui: aengine::ui::Ui,
    talk_layer: Grid,
    hero: Hero,
    /// A blow freezes the world a moment (s left): it reads as weight.
    hitstop: f32,
    /// How lit each lantern post is (0..1, lit one after another).
    lit: [f32; 4],
    /// Sparks to throw this frame (where a blow landed), embers (where the
    /// wolf came apart).
    sparks_at: Vec<Vec3>,
    embers_at: Vec<Vec3>,
    /// A line across the screen a few seconds (text, when).
    note: Option<(String, f32)>,
    /// Words that pop up where something happened (a blow, a bite, a
    /// lantern lit) and float up, fading.
    pops: Vec<Pop>,
    /// The figure's body (folk: see [`folk`]), its walk
    /// clip's ground speed, and the player fading between its clips.
    body: Model,
    walk_speed: f32,
    run_speed: f32,
    player: Player,
    /// Where the feet landed since the last frame, for dust.
    footfalls: Vec<Vec3>,
    drag: Option<Point>,
    /// Actions and their bindings; the controls screen when it's open.
    input: InputMap<Act>,
    /// The story (Wren's script, the journal, the languages) and the
    /// screens over the play.
    story: screens::Story,
    /// The figure walks its trail by itself (`o`; any walk key, a jump or
    /// a swing takes it back). Off at the start: it stands where it's put.
    trail: bool,
    cinematic: bool,
    /// The renderer's status and the look's switches across the top (F3;
    /// `NG_DEBUG` starts with it): for working on the game, not playing it.
    debug: bool,
    /// Seconds since the start, running while the world is frozen (the
    /// title's lantern swings on).
    clock: f32,
    /// The title's scene, drawn finer than the window's grid (its cell
    /// size as a key, the layer, its grid), on a GPU.
    title_layer: Option<(u32, aengine::render::GridLayer, Grid)>,
    /// How dark the screen still is, fading in (1: black): after the title
    /// and after waking by the fire. `was_title`: last frame was the title.
    dark: f32,
    was_title: bool,
    /// The ending: seconds since the camera turned to watch the lanterns
    /// light (`None`: not showing); the camera as it was before.
    show: Option<f32>,
    show_from: (f32, f32, f32),
    /// The ending card over the screen, once the lanterns are lit.
    card: Option<Card>,
    /// Changing view, the camera eases from the last one drawn (`drawn`,
    /// at game time `drawn_t`) instead of cutting.
    blend: aengine::raster::CameraBlend,
    drawn: Option<aengine::raster::Camera3D>,
    drawn_t: f32,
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
    /// What was heard happen this frame (played, then cleared), and what
    /// plays it: `None` silent (no sound card, or in tests).
    cues: Vec<sound::Cue>,
    sounds: Option<sound::Sounds>,
    /// Where the physics' contacts were last read (the rubble's knocks).
    contacts: aengine::world::bevy_ecs::message::MessageCursor<Contact>,
    /// Why it's silent, if it is; a line about the sound a moment (volume
    /// changed).
    sound_note: Option<(String, f32)>,
    t: f32,
}

impl Scene {
    fn new(mut r: Gpu3D, land: &Heightmap, models: [&Model; 4]) -> Result<Self, String> {
        let [body, fox, keeper, wolf] = models;
        let grass_set = r.add_glyph_set_ordered("\\|/", -1.5)?; // hairline blades
        let flower_set = r.add_glyph_set_ordered("*.o+", 1.0)?;
        let spark_set = r.add_glyph_set_ordered("*'.^,", 1.2)?;
        let cooling = r.add_glyph_set_ordered("*+.", 1.0)?;
        // Flames: tongues pointing up, from the hot core to the cooling tips.
        let tongues = r.add_glyph_set_ordered("A^'.", 1.0)?;
        let font = aengine::font::FontSpec::default_px(32.0).load().map_err(|e| e.to_string())?;
        let wood = Rgba::new(70, 45, 28, 255);
        let sign =
            r.upload_ascii_weighted(&[art(&SIGN_BOARD, Rgba::new(235, 215, 170, 255), wood, None)], &font, SIGN_WEIGHT);
        let fur = r.add_glyph_set_weighted(" .,:;~-=+*#%", 1.3)?;
        let body_gpu = r.upload_model(body);
        let fox = r.upload_model(fox);
        let keeper = r.upload_model(keeper);
        let wolf = r.upload_model(wolf);
        let sparks = (0..6).map(|_| r.add_particles(&ParticleEmitter::sparks(Vec3::ZERO))).collect();
        let puffs = r.add_glyph_set_ordered("o:.", 1.0)?;
        let hearth = land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.08;
        let fire = [
            r.add_particles(&ParticleEmitter::flame(hearth)),
            // (Few and small: up close at the fire they drift past the
            // camera, and large ones turn into big crosses.)
            r.add_particles(&ParticleEmitter {
                count: 170,
                size: (0.05, 0.02),
                life: (1.2, 3.0),
                ..ParticleEmitter::embers(hearth + Vec3::Y * 0.3)
            }),
        ];
        let dust = (0..8).map(|_| r.add_particles(&ParticleEmitter::dust(Vec3::ZERO))).collect();
        let ramp = r.add_glyph_set_weighted(" .:-=+*#%@", 1.5)?;
        let stone = r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8bdpqNDO0", 1.5)?;
        let soil = r.add_glyph_set_weighted(" .,'`:;", 1.0)?;
        let cloth = r.add_glyph_set_weighted(" .:-=+xX#", 1.3)?;
        let moss = r.add_texture(&moss_texture());
        let grain = r.add_texture(&aengine::raster::texgen::planks(128, 3, 7));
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
            // 1 m cells: the hills are gentle, and finer far triangles
            // cost ~0.8 ms (shadows, solids, painted) for no visible gain.
            ground: r.upload(&land.mesh(120)),
            pillar: r.upload(&Mesh::cylinder(0.42, 1.0, 24)),
            floor: r.upload(&Mesh::cylinder(RING + 0.5, 0.16, 64)),
            cube: r.upload(&Mesh::cube(1.0)),
            stones: (0..5).map(|k| r.upload(&Mesh::rock(0.17, k + 10))).collect(),
            body: body_gpu,
            ball: r.upload(&Mesh::sphere(1.0, 32, 20)),
            sky: r.upload(&sky_dome()),
            grass: r.upload_sprites(&grass),
            flowers: r.upload_sprites(&flowers),
            r,
            grass_set,
            flower_set,
            spark_set,
            sign,
            fox,
            keeper,
            wolf,
            sparks,
            next_spark: 0,
            fur,
            fire,
            cooling,
            tongues,
            dust,
            next_dust: 0,
            puffs,
            ramp,
            stone,
            soil,
            cloth,
            moss,
            grain,
        })
    }
}

impl Garden {
    fn new() -> Self {
        let wolf_model = shade_wolf();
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
        let body = folk("man.glb", &[("ranger_man.glb", rust)], "hair_parted.glb", Vec3::new(0.42, 0.27, 0.16));
        let walk_speed = body.stride(WALK).speed.max(0.1);
        let run_speed = body.stride(clips::RUN).speed.max(0.1);
        let mut body = body;
        body.mark_footsteps(WALK);
        body.mark_footsteps(clips::RUN);
        let mut player = Player::new();
        player.play(&body, 0, IDLE_CLIP, Play::default());
        let World3 { sim, walker, keeper, ground, rubble, fox, posts } = build_world(&land, start);
        let fox = Fox::new(fox);
        let wren = wren_folk();
        let mut wren_player = Player::new();
        wren_player.play(&wren, 0, IDLE_CLIP, Play::default());
        let keeper = Keeper {
            entity: keeper,
            model: wren,
            player: wren_player,
            facing: Vec3::new(-KEEPER_SPOT.x, 0.0, -KEEPER_SPOT.y).normalize(),
            turn: 0.0,
            rest: 0.0,
        };
        Self {
            sim,
            walker,
            ground,
            rubble,
            fox,
            keeper,
            posts,
            wolf: None,
            wolf_eyes: eye_spots(&wolf_model),
            wolf_model,
            quest: Quest::Unasked,
            talk: None,
            speech: aengine::ui::Speech::new(),
            talk_ui: aengine::ui::Ui::new(screens::talk_theme()),
            talk_layer: Grid::transparent(1, 1),
            hero: Hero::new(),
            hitstop: 0.0,
            lit: [0.0; 4],
            sparks_at: Vec::new(),
            embers_at: Vec::new(),
            note: None,
            pops: Vec::new(),
            letters: true,
            fine: 2,
            style: aengine::raster::Style {
                exposure: 1.0,
                auto_exposure: Some(Default::default()),
                ..aengine::raster::Style::letters()
            },
            scene: None,
            error: None,
            body,
            walk_speed,
            run_speed,
            figure: Figure {
                pos: start,
                facing: Vec3::new(0.3, 0.0, -1.0).normalize(),
                speed: 0.0,
                next: 1,
                top: WALK_SPEED,
                turn: 0.0,
                rest: 0.0,
            },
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
            story: screens::Story::new(),
            trail: false,
            cinematic: false,
            debug: std::env::var_os("NG_DEBUG").is_some(),
            clock: 0.0,
            title_layer: None,
            dark: 0.0,
            was_title: false,
            show: None,
            show_from: (0.0, 0.0, 0.0),
            card: None,
            blend: Default::default(),
            drawn: None,
            drawn_t: 0.0,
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
            cues: Vec::new(),
            sounds: None,
            contacts: Default::default(),
            sound_note: None,
            t: 0.0,
        }
    }

    /// Move the world on by `dt`: the figure walks `dir` (or its trail
    /// when idle), the camera follows.
    fn advance(&mut self, dt: f32, mut dir: Vec3) {
        // A blow's weight: the world stands still a moment.
        if self.hitstop > 0.0 {
            self.hitstop -= dt;
            return;
        }
        for p in &mut self.pops {
            p.age += dt;
        }
        self.pops.retain(|p| p.age < POP_LIFE);
        self.hero.flash = (self.hero.flash - dt).max(0.0);
        self.hero.reel = (self.hero.reel - dt).max(0.0);
        if let Some(d) = self.hero.down.as_mut() {
            *d += dt;
            if *d >= DOWN {
                self.wake();
            }
        }
        // Talking, down or reeling from a bite, the figure stands.
        let busy = self.talk.is_some() || !self.hero.up() || self.hero.reel > 0.0;
        if busy {
            dir = Vec3::ZERO;
            self.trail = false;
        } else if dir.length_squared() > 1e-4 {
            self.trail = false;
            // (A stick pushed part way walks slower.)
            dir = dir.clamp_length_max(1.0);
        }
        // (Not with the wolf about: the figure doesn't wander into it.)
        let auto = self.trail && self.wolf.as_ref().is_none_or(|w| !w.alive());
        if auto {
            dir = self.figure.autopilot();
        }
        let near = self.wolf.as_ref().is_some_and(|w| {
            w.alive()
                && self.sim.world.get::<Transform>(w.entity).unwrap().translation.distance(self.figure.pos)
                    < ALERT_RANGE
        });
        self.figure.top = if near { ALERT_SPEED } else { WALK_SPEED };
        let mut v = self.figure.walk(dir, dt);
        if self.hero.swing.is_some() {
            v *= 0.35; // (a step into the swing, not a stroll)
        }
        self.sim.world.get_mut::<CharacterMove>(self.walker).unwrap().velocity = v;
        // The wolf decides from what it knows of the figure.
        let mut bite = None;
        if let Some(w) = &mut self.wolf {
            let at = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
            let known = self.sim.world.get::<Perception>(w.entity).unwrap().of(self.walker).map(|k| k.at);
            let hero = self.hero.up().then_some(self.figure.pos);
            let was = w.doing();
            let out = w.think(at, known, hero, dt);
            // It growls as it crouches to spring, and the spring whooshes.
            match (was, w.doing()) {
                (a, WolfDo::Crouch) if a != WolfDo::Crouch => self.cues.push(sound::Cue::Growl { at }),
                (a, WolfDo::Strike) if a != WolfDo::Strike => self.cues.push(sound::Cue::Lunge { at }),
                (WolfDo::Prowl, WolfDo::Hunt) => self.cues.push(sound::Cue::Growl { at }),
                _ => {}
            }
            let mut agent = self.sim.world.get_mut::<NavAgent>(w.entity).unwrap();
            agent.goal = if w.alive() { out.goal } else { None };
            agent.speed = out.speed;
            self.sim.world.get_mut::<CharacterMove>(w.entity).unwrap().shove(out.shove);
            self.sim.world.get_mut::<Senses>(w.entity).unwrap().look = w.facing;
            bite = out.bite;
        }
        if let Some(from) = bite {
            self.bitten(from);
        }
        // The fox decides what to do from what it sees and hears.
        let fox_at = self.sim.world.get::<Transform>(self.fox.entity).unwrap().translation;
        let known = self.sim.world.get::<Perception>(self.fox.entity).unwrap().of(self.walker).copied();
        let home = self.land.ground(RUIN.x, RUIN.y) + FOX_SPOT;
        let (goal, speed) = self.fox.think(known, fox_at, &self.figure, home, self.talk.is_some(), dt);
        let mut agent = self.sim.world.get_mut::<NavAgent>(self.fox.entity).unwrap();
        agent.goal = goal;
        agent.speed = speed;
        self.sim.world.get_mut::<Senses>(self.fox.entity).unwrap().look = self.fox.look;
        let phys = self.sim.world.resource::<Physics>();
        let before: Vec<Vec3> = self.rubble.iter().map(|&(e, _)| phys.velocity(e).unwrap_or(Vec3::ZERO)).collect();
        self.sim.frame(dt);
        self.knocks(&before);
        let st = *self.sim.world.get::<CharacterState>(self.fox.entity).unwrap();
        if self.fox.update(st.velocity, dt) > 0 {
            let at = self.sim.world.get::<Transform>(self.fox.entity).unwrap().translation;
            let surface = self.surface_at(at, self.fox.entity);
            self.cues.push(sound::Cue::Paw { at, big: false, surface });
        }
        if let Some(w) = &mut self.wolf {
            let st = *self.sim.world.get::<CharacterState>(w.entity).unwrap();
            let paws = w.animate(&self.wolf_model, st.velocity, dt);
            let (e, at) = (w.entity, self.sim.world.get::<Transform>(w.entity).unwrap().translation);
            if paws > 0 {
                let surface = self.surface_at(at, e);
                self.cues.push(sound::Cue::Paw { at, big: true, surface });
            }
            let Some(w) = &mut self.wolf else { unreachable!() };
            if w.gone() {
                // It comes apart in sparks.
                let at = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
                self.embers_at.push(at + Vec3::Y * 0.4);
                self.cues.push(sound::Cue::Embers { at: at + Vec3::Y * 0.4 });
                self.sim.world.despawn(w.entity);
                self.wolf = None;
            }
        }
        // Wren watches the fire, or whoever comes near.
        let wren = self.sim.world.get::<Transform>(self.keeper.entity).unwrap().translation;
        let fire = self.land.ground(RUIN.x, RUIN.y);
        let look = if self.figure.pos.distance(wren) < 4.0 { self.figure.pos } else { fire };
        if let Some(d) = Vec3::new(look.x - wren.x, 0.0, look.z - wren.z).try_normalize() {
            let k = 1.0 - (-dt * 3.0).exp();
            let was = self.keeper.facing;
            self.keeper.facing = (self.keeper.facing + (d - self.keeper.facing) * k).normalize_or(d);
            self.keeper.turn = was.angle_between(self.keeper.facing) / dt.max(1e-4);
        }
        // Talking, she talks with her hands.
        let kp = &mut self.keeper;
        stand(&mut kp.player, &kp.model, kp.turn, &mut kp.rest, self.talk.is_some(), dt);
        self.keeper.player.update(&self.keeper.model, dt);
        // The lanterns, lit one after another once Wren has had her say:
        // the camera turns out over the meadow to watch (`show`), then the
        // ending card.
        if self.quest == Quest::Done && self.talk.is_none() && self.show.is_none() && self.lit.iter().any(|&l| l < 1.0)
        {
            self.show = Some(0.0);
            self.show_from = (self.camera.orbit.yaw, self.camera.orbit.pitch, self.camera.goal_distance);
            self.say_tr("note.lit");
        }
        let show = self.show.map(|s| s + dt);
        self.show = show;
        if show.is_some_and(|s| s > SHOW_LEAD + 4.0 / 0.8 + SHOW_TAIL) && self.lit == [1.0; 4] && self.card.is_none() {
            self.card = Some(Card { t: 0.0, out: None });
        }
        // Once the card covers the screen, the camera is back behind the
        // figure as it was (at once: nobody sees it move).
        if self.show.is_some() && self.card.as_ref().is_some_and(|c| c.t >= 1.0) {
            self.show = None;
            (self.camera.orbit.yaw, self.camera.orbit.pitch) = (self.show_from.0, self.show_from.1);
            self.camera.zoom_to(self.show_from.2);
            self.camera.track(self.figure.pos, None);
            self.camera.snap();
        }
        if show.is_some_and(|s| s > SHOW_LEAD)
            && let Some(i) = self.lit.iter().position(|&l| l < 1.0)
        {
            if self.lit[i] == 0.0 {
                let p = POSTS[i];
                let at = self.land.ground(p.x, p.y) + Vec3::Y * 1.9;
                self.pops.push(Pop::new(at, "lit", rgb(255, 214, 120)));
                self.cues.push(sound::Cue::Lit { at: at - Vec3::Y * 0.4 });
            }
            self.lit[i] = (self.lit[i] + dt * 0.8).min(1.0);
        }
        if let Some(g) = self.sim.world.get::<GlobalTransform>(self.walker) {
            self.figure.pos = g.translation();
        }
        // How fast it really goes over the ground (against a pillar: not).
        let st = *self.sim.world.get::<CharacterState>(self.walker).unwrap();
        // A hard landing shakes the camera (a jump on the flat barely).
        if let Some(v) = st.landed {
            if v > 3.0 {
                self.cues.push(sound::Cue::Land { at: self.figure.pos });
            }
            self.shake.add(((v - 2.5) / 8.0).clamp(0.0, 0.7));
            self.eyes.land(v);
        }
        self.shake.update(dt);
        self.eyes.update(self.figure.pos, st.velocity, st.grounded, dt);
        self.iso.track(self.figure.pos);
        self.iso.update(dt);
        self.fly_t += dt;
        // The lantern's swing: the blow lands partway through.
        if let Some(t) = self.hero.swing.as_mut() {
            *t += dt;
            let t = *t;
            if !self.hero.landed && t >= SWING_HIT {
                self.hero.landed = true;
                self.strike();
            }
            if t >= SWING {
                self.hero.swing = None;
            }
        }
        // Walking past a slow amble, standing below a slower one (apart, so
        // it doesn't flicker at the edge); the walk runs with the ground,
        // feet planted at any speed.
        let speed = Vec2::new(st.velocity.x, st.velocity.z).length().min(self.figure.speed);
        let now = self.player.current(0).map(|(c, _)| c);
        let walking = now == Some(WALK) || now == Some(clips::RUN);
        let rate = (speed / self.walk_speed).max(0.35);
        // Running above a brisk walk (apart both ways, as for standing).
        let run = speed > if now == Some(clips::RUN) { 1.5 } else { 1.8 };
        if !self.hero.up() {
            // Down: the knees go, onto its back (and it lies there).
            if now != Some(clips::FALL) {
                self.player.play(&self.body, 0, clips::FALL, Play::default().fade(0.1).once());
            }
        } else if self.hero.swing.is_some() || (now == Some(clips::HIT) && !self.player.finished(0, &self.body)) {
            // (The swing, or a flinch, plays out.)
        } else if now == Some(clips::ATTACK) || now == Some(clips::HIT) || now == Some(clips::FALL) {
            if now != Some(IDLE_CLIP) {
                self.player.play(&self.body, 0, IDLE_CLIP, Play::default().fade(0.25));
            }
        } else if walking && speed < 0.12 * WALK_SPEED {
            self.player.play(&self.body, 0, IDLE_CLIP, Play::default().fade(0.4));
            self.figure.rest = 0.0;
        } else if !walking && speed <= 0.25 * WALK_SPEED {
            // Standing: stepping round as it turns, a fidget now and then.
            stand(&mut self.player, &self.body, self.figure.turn, &mut self.figure.rest, false, dt);
        } else if walking || speed > 0.25 * WALK_SPEED {
            // (Only the rate changes while it walks on.)
            if run {
                // (The folk's run is paced for ~6 m/s; the figure hurries at
                // 2.6, so it plays slower, feet still with the ground.)
                let pace = (speed / self.run_speed).clamp(0.3, 1.6);
                self.player.play(&self.body, 0, clips::RUN, Play::default().fade(0.25).speed(pace));
            } else {
                self.player.play(&self.body, 0, WALK, Play::default().fade(0.3).speed(rate));
            }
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
            for &at in &falls {
                let surface = surface_of(&self.sim.world, at, self.walker);
                self.cues.push(sound::Cue::Step { at, surface });
            }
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
        if let Some(s) = self.show {
            // The ending: over the meadow from the ruin's side, looking down
            // at the lanterns as they light. Cut to in the dark of a dip to
            // black (`SHOW_CUT`: a swing would fly through the stones).
            let mid = POSTS.iter().copied().sum::<Vec2>() / POSTS.len() as f32;
            let from = (mid - RUIN).normalize();
            if s >= SHOW_CUT {
                (self.camera.orbit.yaw, self.camera.orbit.pitch) = (from.x.atan2(-from.y), -0.62);
                self.camera.turn = 0.0;
                self.camera.zoom_to(12.0);
                self.camera.track(self.land.ground(mid.x, mid.y) + Vec3::Y, None);
                if s - dt < SHOW_CUT {
                    self.camera.snap();
                }
            }
        } else {
            self.camera.turn = if auto && self.drag.is_none() { 0.25 } else { 0.0 };
            self.camera.track(self.figure.pos, moving);
        }
        self.camera.update(dt);
        // Out of the stone: balls cast from the looked-at point back toward
        // the camera.
        let mut cam = aengine::raster::Camera3D::default();
        self.camera.orbit.apply(&mut cam);
        let target = self.camera.orbit.target;
        let back = cam.position - target;
        // A ball the camera's size (never inside the stone) and a wide one
        // (sees a pillar coming from the side, so the camera ramps in).
        let mut skip = vec![self.walker, self.fox.entity, self.keeper.entity, self.ground];
        skip.extend(self.wolf.as_ref().map(|w| w.entity));
        skip.extend(&self.posts);
        let phys = self.sim.world.resource::<Physics>();
        let reach = self.camera.clear_reach();
        let free = |radius: f32| {
            // The hill itself is handled by rising over it (below).
            // (Nor do the characters or the thin lantern posts stop it.)
            phys.sphere_cast(target, back, radius, reach, &skip).map(|h| (h.distance - 0.1).max(0.0))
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

    /// Swing the lantern (if not already).
    fn swing(&mut self) {
        if self.hero.up() && self.hero.swing.is_none() && self.talk.is_none() {
            self.hero.swing = Some(0.0);
            self.hero.landed = false;
            self.cues.push(sound::Cue::Swing { at: self.figure.pos + self.figure.facing * 0.5 + Vec3::Y });
            self.trail = false;
            self.player.play(&self.body, 0, clips::ATTACK, Play::default().fade(0.06).once());
        }
    }

    /// The swing's moment: the wolf in reach, in front, takes the blow.
    fn strike(&mut self) {
        let Some(w) = &mut self.wolf else { return };
        if !w.alive() {
            return;
        }
        let at = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
        let d = Vec3::new(at.x - self.figure.pos.x, 0.0, at.z - self.figure.pos.z);
        let ahead = d.normalize_or_zero().dot(self.figure.facing);
        if d.length() > REACH || (ahead < 0.35 && d.length() > 0.8) {
            if d.length() < REACH * 2.0 {
                self.pops.push(Pop::new(
                    self.figure.pos + self.figure.facing * 0.8 + Vec3::Y,
                    "miss",
                    rgb(150, 156, 170),
                ));
            }
            return;
        }
        let shove = w.struck(at, self.figure.pos);
        let dead = !w.alive();
        let (word, color) = if dead { ("down!", rgb(255, 236, 180)) } else { ("hit", rgb(255, 196, 110)) };
        self.pops.push(Pop::new(at + Vec3::Y * 1.0, word, color));
        self.cues.push(sound::Cue::Hit { at: at + Vec3::Y * 0.5, dead });
        self.sim.world.get_mut::<CharacterMove>(w.entity).unwrap().shove(shove);
        self.sparks_at.push(at + Vec3::Y * 0.5 - d.normalize_or_zero() * 0.3);
        self.shake.add(if dead { 0.5 } else { 0.3 });
        self.hitstop = if dead { 0.12 } else { 0.07 };
        if dead {
            self.quest = Quest::Slain;
            self.reach("wolf", "slain");
            self.say_tr("note.wolf_falls");
        }
    }

    /// The wolf's bite lands (it sprang from `from`).
    fn bitten(&mut self, from: Vec3) {
        if !self.hero.up() {
            return;
        }
        self.hero.hp -= 1;
        self.hero.flash = 0.25;
        self.cues.push(sound::Cue::Bite { at: self.figure.pos + Vec3::Y * 0.8 });
        self.pops.push(Pop::new(self.figure.pos + Vec3::Y * 1.8, "-1", rgb(235, 80, 70)));
        self.hero.reel = 0.35;
        self.hero.swing = None;
        // A flinch, from the top even mid-flinch.
        self.player.play(&self.body, 0, clips::HIT, Play::default().fade(0.05).once().restart());
        let away = Vec3::new(self.figure.pos.x - from.x, 0.0, self.figure.pos.z - from.z).normalize_or_zero();
        self.sim.world.get_mut::<CharacterMove>(self.walker).unwrap().shove(away * 5.0 + Vec3::Y * 2.5);
        self.shake.add(0.45);
        self.hitstop = 0.05;
        if self.hero.hp <= 0 {
            self.hero.down = Some(0.0);
            self.cues.push(sound::Cue::Down { at: self.figure.pos });
            self.say_tr("note.dragged");
        }
    }

    /// The screen's fades: in from black after the title and after `woke`
    /// (up by the fire again); down to black while the figure lies downed;
    /// round the ending card.
    fn fade(&mut self, ctx: &mut Ctx, woke: bool) {
        let title = self.story.screens.has(&Screen::Title);
        if (self.was_title && !title) || woke {
            self.dark = 1.0;
        }
        self.was_title = title;
        self.dark = (self.dark - ctx.dt().min(0.1) / 1.4).max(0.0);
        let falling = self.hero.down.map_or(0.0, |d| smoothstep(DOWN * 0.35, DOWN, d));
        // The ending card: down to black, the card fades in, and out to
        // black again when it's done (then the meadow fades back in).
        let mut card = 0.0;
        if let Some(c) = &mut self.card {
            c.t += ctx.dt().min(0.1);
            card = if c.t < 1.0 { c.t } else { (2.0 - c.t).max(0.0) };
            if c.out.is_none() && c.t > CARD_HOLD {
                c.out = Some(0.0);
            }
            if let Some(o) = &mut c.out {
                *o += ctx.dt().min(0.1);
                card = card.max(*o);
                if *o >= 1.0 {
                    self.card = None;
                    self.dark = 1.0;
                }
            }
        }
        // The ending's dip to black round its cut to the meadow.
        let dip =
            self.show.map_or(0.0, |s| if s < SHOW_CUT { s / SHOW_CUT } else { (1.0 - (s - SHOW_CUT) / 0.8).max(0.0) });
        let k = self.dark.max(falling).max(card).max(dip);
        // (Eased at both ends.)
        let fx = ctx.post_fx().faded(k * k * (3.0 - 2.0 * k));
        if fx != ctx.post_fx() {
            ctx.set_post_fx(fx);
        }
    }

    /// Up again by the fire, mended; the wolf back at its den, mended too.
    fn wake(&mut self) {
        self.hero = Hero::new();
        let spot = RUIN + KEEPER_SPOT + Vec2::new(1.1, 0.6);
        let at = self.land.ground(spot.x, spot.y);
        self.teleport(at);
        // The camera with it at once (in the dark of the fade), not flying
        // back from where it fell.
        self.camera.track(at, None);
        self.camera.snap();
        if let Some(w) = &mut self.wolf {
            self.sim.world.get_mut::<Transform>(w.entity).unwrap().translation = w.den;
            *w = Wolf::new(w.entity, &self.wolf_model, w.den);
        }
        self.cues.push(sound::Cue::Wake);
        self.say_tr("note.wake");
    }

    /// Puts the figure at `at` at once (not sliding there between physics
    /// steps; drawn there before the next one).
    fn teleport(&mut self, at: Vec3) {
        let w = self.walker;
        self.sim.world.get_mut::<Transform>(w).unwrap().translation = at;
        if let Some(mut i) = self.sim.world.get_mut::<Interpolated>(w) {
            i.snap();
        }
        if let Some(mut g) = self.sim.world.get_mut::<GlobalTransform>(w) {
            g.0.w_axis = at.extend(1.0);
        }
        self.figure.pos = at;
    }

    /// What a choice does.
    fn deed(&mut self, d: Deed) {
        match d {
            Deed::Hunt if self.quest == Quest::Unasked => {
                self.quest = Quest::Hunting;
                let den = self.land.ground(WOLF_DEN.x, WOLF_DEN.y);
                let e = spawn_wolf(&mut self.sim, den);
                self.wolf = Some(Wolf::new(e, &self.wolf_model, den));
            }
            Deed::Thanks => {
                self.quest = Quest::Done;
            }
            _ => {}
        }
    }

    /// What's underfoot at `at` for `who` (see [`surface_of`]).
    fn surface_at(&self, at: Vec3, who: Entity) -> &'static str {
        surface_of(&self.sim.world, at, who)
    }

    /// Loose stones knocking on the ground or each other as they land:
    /// louder the faster they were going (`before`: their velocities
    /// before the physics step).
    fn knocks(&mut self, before: &[Vec3]) {
        let messages = self.sim.world.resource::<aengine::world::bevy_ecs::message::Messages<Contact>>();
        let mut hits = Vec::new();
        for c in self.contacts.read(messages) {
            if !c.started || c.sensor {
                continue;
            }
            for (i, &(e, size)) in self.rubble.iter().enumerate() {
                if c.a == e || c.b == e {
                    let gain = aengine::audio::impact_gain(before[i].length(), 0.6, 4.0) * (size / 0.45).sqrt();
                    if gain > 0.05 {
                        hits.push((e, gain));
                    }
                }
            }
        }
        for (e, gain) in hits {
            let at = self.sim.world.get::<Transform>(e).unwrap().translation;
            self.cues.push(sound::Cue::Knock { at, gain });
        }
    }

    /// How the music should go: tense with the wolf about, more so near
    /// it and when it's after you; warm once the lanterns are lit.
    fn mood(&self) -> sound::Mood {
        let tension = match &self.wolf {
            Some(w) if w.alive() => {
                let at = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
                let near = at.distance(self.figure.pos) < ALERT_RANGE * 1.5;
                match (w.doing(), near) {
                    (WolfDo::Prowl, false) => 0.25,
                    (WolfDo::Prowl, true) => 0.6,
                    (_, true) => 1.0,
                    (_, false) => 0.5,
                }
            }
            _ => 0.0,
        };
        sound::Mood { tension, done: self.quest == Quest::Done }
    }

    /// How hidden the fire is from `ear` (1: stone between them).
    fn fire_hidden(&self, ear: Vec3) -> f32 {
        let fire = self.land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.3;
        let d = fire - ear;
        let mut skip = vec![self.walker, self.fox.entity, self.keeper.entity, self.ground];
        skip.extend(self.wolf.as_ref().map(|w| w.entity));
        skip.extend(&self.posts);
        let phys = self.sim.world.resource::<Physics>();
        match phys.ray(ear, d.normalize_or_zero(), d.length(), &skip) {
            Some(h) if h.distance < d.length() - 0.4 => 1.0,
            _ => 0.0,
        }
    }

    /// The frame's sound: what was heard happen, from where the figure
    /// stands (ears along the camera's right), and the volume keys.
    fn hear(&mut self, ctx: &Ctx) {
        let menu = self.story.open() || self.story.was_open || self.talk.is_some();
        let step = [('m', 0.0), ('-', -0.1), ('=', 0.1), ('+', 0.1)]
            .into_iter()
            .find(|&(k, _)| !menu && ctx.pressed(Key::Char(k)));
        if let (Some((k, by)), Some(snd)) = (step, self.sounds.as_mut()) {
            let mut v = snd.audio.volumes();
            if k == 'm' {
                v.muted = !v.muted;
            } else {
                v.master = ((v.master + by) * 10.0).round().clamp(0.0, 10.0) / 10.0;
                v.muted = false;
            }
            snd.set_volumes(v);
            let what =
                if v.muted { "sound off".to_string() } else { format!("volume {}%", (v.master * 100.0).round()) };
            self.sound_note = Some((what, self.t));
        }
        // (Works while talking too, to hear the difference.)
        if !self.story.open()
            && ctx.pressed(Key::Char('n'))
            && let Some(snd) = self.sounds.as_mut()
        {
            snd.talk = snd.talk.next();
            self.sound_note = Some((format!("talk sound: {}", snd.talk.name()), self.t));
        }
        let cues = std::mem::take(&mut self.cues);
        if self.sounds.is_none() {
            return;
        }
        let ear = self.figure.pos + Vec3::Y * 1.5;
        let cam = self.drawn.unwrap_or_default();
        let rotation = Quat::from_mat3(&aengine::raster::glam::Mat3::from_cols(cam.right(), cam.up(), -cam.forward()));
        let hidden = self.fire_hidden(ear);
        let mood = self.mood();
        let dt = if self.paused || self.story.frozen() { 0.0 } else { ctx.dt().min(0.1) };
        if let Some(snd) = &mut self.sounds {
            snd.update(&cues, ear, rotation, hidden, mood, dt);
        }
    }

    /// Opens the sound card and starts the garden's sound (silent without
    /// one: says why).
    fn open_sound(&mut self) {
        let fire = self.land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.3;
        let ruin = self.land.ground(RUIN.x, RUIN.y) + Vec3::Y;
        let posts: Vec<Vec3> = POSTS.iter().map(|p| self.land.ground(p.x, p.y) + Vec3::Y * 1.5).collect();
        match sound::Sounds::open(fire, ruin, &posts) {
            Ok(s) => self.sounds = Some(s),
            Err(e) => {
                eprintln!("night garden: silent: {e}");
                self.sound_note = Some((format!("silent: {e}"), f32::INFINITY));
            }
        }
    }

    fn say(&mut self, text: &str) {
        self.note = Some((text.to_string(), self.t));
    }

    /// What to do next, for the status line.
    fn quest_line(&self) -> &str {
        self.tr(match self.quest {
            Quest::Unasked => "quest.unasked",
            Quest::Hunting => "quest.hunting",
            Quest::Slain => "quest.slain",
            Quest::Done => "quest.done",
        })
    }

    /// Names and health over heads, in the grid's own cells over the 3D
    /// view: the figure's health, Wren (and how to talk to her, near), the
    /// wolf's health once it's out.
    fn labels(&self, s: &mut Grid, view: Rect) {
        let Some(sc) = &self.scene else { return };
        if self.view == View::Eyes || self.view == View::Flyover {
            return self.hearts(s);
        }
        let (r, aspect) = (&sc.r, sc.r.aspect());
        let at = |p: Vec3| -> Option<Point> {
            let ndc = r.camera.project(p, aspect)?;
            let x = view.x + ((ndc.x * 0.5 + 0.5) * view.w as f32) as i32;
            let y = view.y + ((0.5 - ndc.y * 0.5) * view.h as f32) as i32;
            (x >= view.x && x < view.x + view.w && y >= view.y + 3 && y < view.y + view.h).then_some(pt(x, y))
        };
        let pale = rgb(200, 204, 214);
        let bar = |s: &mut Grid, c: Point, hp: i32, max: i32, lit: Rgba| {
            let w = max * 2;
            for i in 0..w {
                let on = i < hp.max(0) * 2;
                let fg = if on { lit } else { rgb(60, 60, 70) };
                s.set(pt(c.x - w / 2 + i, c.y), Cell { glyph: '━', fg, bg: Rgba::BLACK, ..Cell::default() });
            }
        };
        let wren = self.sim.world.get::<Transform>(self.keeper.entity).unwrap().translation;
        if let Some(c) = at(wren + Vec3::Y * 1.85) {
            s.print(pt(c.x - 2, c.y - 1), "Wren", rgb(245, 205, 130), Rgba::BLACK);
            if self.talk.is_none() && self.hero.up() && self.figure.pos.distance(wren) < TALK_RANGE {
                let talk = format!("[#fff]{}[/] talk", self.input.hint("play", Act::Talk, false));
                s.print_markup(pt(c.x - 4, c.y), &talk, pale, Rgba::BLACK);
            }
        }
        if let Some(w) = &self.wolf
            && w.alive()
        {
            let p = self.sim.world.get::<Transform>(w.entity).unwrap().translation;
            if p.distance(self.figure.pos) < 18.0
                && let Some(c) = at(p + Vec3::Y * 1.1)
            {
                s.print(pt(c.x - 5, c.y - 1), "shade-wolf", pale, Rgba::BLACK);
                bar(s, c, w.hp, WOLF_HP, rgb(220, 70, 60));
            }
        }
        // What just happened, floating up and fading (dimmer as it goes).
        for p in &self.pops {
            let u = p.age / POP_LIFE;
            let rise = Vec3::Y * (0.6 * (1.0 - (1.0 - u) * (1.0 - u)));
            if let Some(c) = at(p.at + rise) {
                let k = 1.0 - u * u;
                let fg =
                    Rgba::rgb((p.color.r as f32 * k) as u8, (p.color.g as f32 * k) as u8, (p.color.b as f32 * k) as u8);
                s.print(pt(c.x - p.text.len() as i32 / 2, c.y), p.text, fg, Rgba::BLACK);
            }
        }
        // The figure's own, once it has something to fear.
        if self.quest != Quest::Unasked
            && let Some(c) = at(self.figure.pos + Vec3::Y * 1.95)
        {
            bar(s, c, self.hero.hp, HERO_HP, rgb(90, 200, 120));
        }
    }

    /// Health in a corner (where no head is seen to put it over).
    fn hearts(&self, s: &mut Grid) {
        if self.quest == Quest::Unasked {
            return;
        }
        for i in 0..HERO_HP {
            let fg = if i < self.hero.hp { rgb(90, 200, 120) } else { rgb(60, 60, 70) };
            s.print(pt(2 + i * 3, s.height() - 3), "━━", fg, Rgba::BLACK);
        }
    }

    /// The models the scene uploads: the figure, the fox, Wren, the wolf.
    fn models(&self) -> [&Model; 4] {
        [&self.body, &self.fox.model, &self.keeper.model, &self.wolf_model]
    }

    fn set_shot(&mut self, shot: usize) {
        self.shot = shot;
        self.shot_t = self.t;
        self.camera.zoom_to(SHOTS[shot]);
    }
}

impl Garden {
    fn save_controls(&self) {
        if let Some(f) = controls_file() {
            let _ = f.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(f, self.input.save());
        }
    }
}

impl Game for Garden {
    fn update(&mut self, ctx: &mut Ctx) {
        self.clock += ctx.dt().min(0.1);
        let woke = self.hero.down.is_some();
        self.play(ctx);
        self.hear(ctx);
        self.fade(ctx, woke && self.hero.down.is_none());
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        self.draw_all(ctx, s);
    }
}

impl Garden {
    /// A frame of the game.
    fn play(&mut self, ctx: &mut Ctx) {
        if self.scene.is_none() && self.error.is_none() {
            match ctx.gpu().map(Gpu3D::with_context) {
                Some(Ok(r)) => match Scene::new(r, &self.land, self.models()) {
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
                None => self.error = Some("Lanterns needs the GPU window (run without --term)".into()),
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
        // The screens over the play (title, pause menu, settings, journal,
        // controls) take the input first.
        self.screens(ctx);
        let screen = self.story.open() || self.story.was_open;
        if !screen && self.input.pressed(ctx, Act::Quit) {
            ctx.quit();
        }
        // Talking: through the lines and choices.
        if screen {
        } else if let Some(c) = &mut self.card {
            // The ending card: a key (once it's up) closes it.
            if c.out.is_none()
                && c.t > 2.5
                && (self.input.pressed(ctx, Act::Talk) || self.input.pressed(ctx, Act::Attack))
            {
                c.out = Some(0.0);
            }
        } else if self.show.is_some() {
        } else if self.talk.is_some() {
            self.talking(ctx);
        } else {
            if self.input.pressed(ctx, Act::Talk) {
                self.talk_to_wren();
            }
            if self.input.pressed(ctx, Act::Attack) {
                self.swing();
            }
        }
        // (Keys typed on the controls screen or in a talk are for them.)
        let menu = screen || self.talk.is_some();
        let typed = |k: char| !menu && ctx.pressed(Key::Char(k));
        for (k, shot) in [('1', 0), ('2', 1), ('3', 2)] {
            if typed(k) {
                self.cinematic = false;
                self.camera.zoom_lag = 1.2;
                self.set_shot(shot);
            }
        }
        if ctx.pressed(Key::F(3)) {
            self.debug = !self.debug;
        }
        if typed('c') {
            self.cinematic = !self.cinematic;
            self.camera.zoom_lag = 2.5;
            self.set_shot(0);
        }
        if self.input.pressed(ctx, Act::Trail) {
            self.trail = !self.trail;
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
            if let Some(was) = self.drawn {
                self.blend.start(was);
            }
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
            self.trail = false;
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
        if self.paused || self.story.frozen() {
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
        let walk = if self.show.is_some() || self.card.is_some() { Vec3::ZERO } else { ahead * fw + right * rt };
        self.advance(dt, walk);
    }

    /// The title's scene: on a GPU, up to three times as fine as the
    /// window's grid (nine glyphs to a cell, while each keeps 3 × 6 pixels
    /// at least), in a layer under it; else in the grid. `NG_TITLE_FINE`
    /// (1..=4) forces the fineness.
    fn draw_title(&mut self, ctx: &Ctx, s: &mut Grid) {
        let window = (s.width(), s.height());
        let (Some(gpu), Some(px)) = (ctx.gpu(), ctx.layer_px()) else {
            ctx.set_backdrop(None);
            return title::draw(s, self.clock, 1, window);
        };
        // A window cell in pixels, and a layer cell at fineness `k`.
        let win_cell = (px.0 / window.0.max(1) as u32, px.1 / window.1.max(1) as u32);
        let fine = |k: u32| (win_cell.0 / k, win_cell.1 / k);
        let env = std::env::var("NG_TITLE_FINE").ok().and_then(|v| v.parse::<u32>().ok());
        let k =
            env.unwrap_or_else(|| (1..=3).rev().find(|&k| fine(k).0 >= 3 && fine(k).1 >= 6).unwrap_or(1)).clamp(1, 4);
        if k == 1 {
            ctx.set_backdrop(None);
            return title::draw(s, self.clock, 1, window);
        }
        let cell = (fine(k).0.max(2), fine(k).1.max(4));
        let key = (k << 24) | (cell.0 << 12) | cell.1;
        if self.title_layer.as_ref().is_none_or(|(had, ..)| *had != key) {
            let font = aengine::font::FontSpec::default_px(cell.1 as f32 * 0.82).cell(cell.0, cell.1);
            self.title_layer = aengine::render::GridLayer::new(gpu, &font).ok().map(|l| (key, l, Grid::new(1, 1)));
        }
        let Some((_, layer, fine)) = &mut self.title_layer else {
            ctx.set_backdrop(None);
            return title::draw(s, self.clock, 1, window);
        };
        let (cols, rows) = (window.0 * k as i32, window.1 * k as i32);
        if (fine.width(), fine.height()) != (cols, rows) {
            *fine = Grid::new(cols, rows);
        }
        title::draw(fine, self.clock, k as i32, window);
        ctx.set_backdrop(Some(layer.draw(gpu, fine)));
        s.fill(s.rect(), Cell::TRANSPARENT);
    }

    fn draw_all(&mut self, ctx: &Ctx, s: &mut Grid) {
        s.fill(s.rect(), Cell::TRANSPARENT);
        // The title is a scene of its own, drawn in the grid: no 3D frame.
        if self.card.as_ref().is_some_and(|c| c.t >= 1.0 && c.out.is_none_or(|o| o < 1.0)) {
            self.draw_title(ctx, s);
            let t = self.card.as_ref().map_or(0.0, |c| c.t);
            let below = title::Layout::new(s.width(), s.height(), self.clock).below();
            title::line(s, below + 3, self.tr("end.lit"), rgb(255, 205, 130));
            title::line(s, below + 5, self.tr("end.walk"), rgb(150, 156, 176));
            if t > 2.5 {
                let go = format!("{}  {}", self.input.hint("play", Act::Talk, false), self.tr("end.go"));
                title::line(s, below + 10, &go, rgb(96, 102, 124));
            }
            return;
        }
        if self.story.screens.has(&Screen::Title) {
            self.draw_title(ctx, s);
            if self.story.open() {
                s.blit(&self.story.overlay, Point::ZERO, aengine::core::Blend::Over);
            }
            return;
        }
        // (After the title: it needs no GPU, the rest does.)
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
        let walk = if self.trail { "trail" } else { "you" };
        // Two lines, status first, so the numbers stay on screen however
        // narrow the window is.
        let resolution = match self.scale {
            None => format!("auto {}%", (self.auto.scale() * 100.0).round()),
            Some(i) => format!("{}%", (SCALES[i] * 100.0).round()),
        };
        let status = format!(
            " Lanterns · [#fff]{}[/] fps · resolution [#8cf]{resolution}[/] · view [#8cf]{}[/] · shot [#8cf]{}[/] · walking [#8cf]{walk}[/] · \
             fox [#8cf]{}[/] · {}k glyph sprites · {} lights",
            ctx.fps().round(),
            self.view.name(),
            ["wide", "mid", "close"][self.shot],
            self.fox.doing().name(),
            sc.r.stats.sprites / 1000,
            sc.r.stats.point_lights,
        );
        // (The actions' keys as bound now: a rebinding shows here.)
        let k = |a| self.input.hint("play", a, false);
        let walk: Vec<String> = [Act::Forward, Act::Left, Act::Back, Act::Right].map(k).into();
        let walk = if walk.iter().all(|w| w.len() == 1) { walk.concat() } else { walk.join(" ") };
        // (Three lines, each within the window's ~160 columns: what's
        // going on, the play keys, the look's switches.)
        let keys = format!(
            " [#fff]{walk}[/] walk · [#fff]{}[/] jump · [#fff]{}[/] swing · [#fff]{}[/] talk · [#fff]{}[/] trail · [#fff]{}[/] view · \
             [#fff]{} {}[/] turn · [#fff]drag/wheel[/] camera · [#fff]{}[/] pause · [#fff]{}[/] journal · [#fff]{}[/] menu",
            k(Act::Jump),
            k(Act::Attack),
            k(Act::Talk),
            k(Act::Trail),
            k(Act::View),
            k(Act::LookLeft),
            k(Act::LookRight),
            k(Act::Pause),
            k(Act::Journal),
            k(Act::Menu),
        );
        let look = format!(
            " [#fff]1 2 3[/] shot · [#fff]c[/] cinematic [#8cf]{}[/] · [#fff]r[/] resolution · [#fff]g[/] grass [#8cf]{}[/] · \
             [#fff]b[/] bloom [#8cf]{}[/] · [#fff]f[/] fog [#8cf]{}[/] · [#fff]m - =[/] sound [#8cf]{}[/] · [#fff]n[/] talk [#8cf]{}[/]",
            on(self.cinematic),
            on(self.grass_on),
            on(self.bloom),
            on(self.fog),
            match &self.sounds {
                None => "none".to_string(),
                Some(s) if s.audio.volumes().muted => "off".to_string(),
                Some(s) => format!("{}%", (s.audio.volumes().master * 100.0).round()),
            },
            self.sounds.as_ref().map_or("none", |s| s.talk.name()),
        );
        // The title shows the garden and its menu, nothing else.
        let title = self.story.screens.has(&Screen::Title);
        if self.debug && !title {
            let bar = Rect::new(0, 0, s.width(), 3);
            s.fill(bar, Cell::new(' ', Rgba::WHITE, Rgba::new(0, 0, 0, 160)));
            s.print_markup(pt(1, 0), &status, rgb(170, 180, 200), Rgba::TRANSPARENT);
            s.print_markup(pt(1, 1), &keys, rgb(140, 150, 170), Rgba::TRANSPARENT);
            s.print_markup(pt(1, 2), &look, rgb(120, 130, 150), Rgba::TRANSPARENT);
        }
        if let Some((text, at, failed)) = &self.shader_note
            && (*failed || self.t - at < 3.0)
        {
            let bg = if *failed { Rgba::new(120, 25, 25, 220) } else { Rgba::new(30, 60, 90, 200) };
            s.print(pt(1, 3), &format!(" {text} "), Rgba::WHITE, bg);
        } else if let Some((text, at)) = &self.sound_note
            && (at.is_infinite() && self.t < 6.0 || self.t - at < 2.0)
        {
            s.print(pt(1, 3), &format!(" {text} "), Rgba::WHITE, Rgba::new(30, 60, 90, 200));
        }
        self.labels(s, view);
        // The quest, at the foot (and what the wolf is up to, once it's out).
        let wolf = self.wolf.as_ref().map_or(String::new(), |w| {
            let name = w.doing().name();
            let doing = self.story.strings.find(&format!("wolf.{name}")).unwrap_or(name);
            format!(" {}", self.story.strings.fmt("quest.wolf_doing", &[("doing", &doing)]))
        });
        let quest = format!(" [#fc8]◆[/] {}{wolf} ", self.quest_line());
        if !title {
            s.print_markup(pt(1, s.height() - 1), &quest, rgb(215, 205, 185), Rgba::new(0, 0, 0, 160));
        }
        if let Some((text, at)) = &self.note
            && self.t - at < 4.5
        {
            let w = text.chars().count() as i32 + 4;
            let p = pt((s.width() - w) / 2, 4);
            s.print(p, &format!("  {text}  "), rgb(240, 225, 190), Rgba::new(8, 9, 16, 210));
        }
        if self.talk.is_some() {
            s.blit(&self.talk_layer, Point::ZERO, aengine::core::Blend::Over);
        }
        if self.story.open() {
            s.blit(&self.story.overlay, Point::ZERO, aengine::core::Blend::Over);
        }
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
        // Just after a change of view: eased in from the last view (fog
        // and grass moved by as much as the camera stands off from where
        // the new view has it).
        let (fog_start, grass_near) = if self.blend.active() {
            let focus = self.figure.pos + Vec3::Y * 0.9;
            let rig = r.camera.position.distance(focus);
            r.camera = self.blend.apply(r.camera, focus, (self.t - self.drawn_t).max(0.0));
            let off = r.camera.position.distance(focus) - rig;
            (fog_start + off, grass_near + off)
        } else {
            (fog_start, grass_near)
        };
        self.drawn = Some(r.camera);
        self.drawn_t = self.t;
        r.camera = r.camera.turned(self.shake.rotation());
        r.render_scale = match self.scale {
            None => self.auto.scale(),
            Some(i) => SCALES[i],
        };
        // Auto resolution lowers the painted ground first.
        r.painted_scale = if self.scale.is_none() { self.auto.painted() } else { 1.0 };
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
        // The sky's own faint light from the meadow side: the slope up to
        // the ruin faces away from the moon, and was all but black.
        r.lights.push(Light::Directional {
            dir: Vec3::new(-0.15, -0.55, -1.0).normalize(),
            color: Vec3::new(0.15, 0.18, 0.29),
        });
        let fire = self.land.ground(RUIN.x, RUIN.y) + Vec3::Y * 0.08;
        let flicker = 1.0 + 0.12 * (t * 13.0).sin() * (t * 7.3).cos() + 0.06 * (t * 23.0).sin();
        r.lights.push(Light::Point {
            pos: fire + Vec3::Y * 0.6,
            color: Vec3::new(2.4, 1.05, 0.4) * flicker,
            range: 9.0,
        });
        r.ambient = Vec3::new(0.07, 0.08, 0.13);
        // Characters: a cool rim of moonlight, darker bodies (they stand
        // out from the fire-lit stone).
        r.rim = Vec3::new(0.32, 0.38, 0.55);
        r.figure_shade = 0.55;
        // The field rides along with the figure.
        r.field = Some(GroundField {
            center: Vec2::new(me.x, me.z),
            size: 30.0,
            resolution: 256,
            grass: GrassLayer { recovery: 0.2, ..GrassLayer::default() },
            ..GroundField::default()
        });
        let pose = self.player.pose(&self.body);
        // (Down, its Fall clip lays it on its back.)
        let place =
            Mat4::from_translation(me) * Mat4::from_rotation_y(self.figure.facing.x.atan2(self.figure.facing.z));
        // The lantern hangs below the right hand (straight down, whichever
        // way the hand bone's own axes point).
        let hand = pose.world(&self.body)[self.body.node("hand_r").unwrap_or(0)];
        let lantern = (place * hand).transform_point3(Vec3::ZERO) - Vec3::Y * 0.2;
        let feet = Vec2::new(me.x, me.z);
        r.push_field(FieldPush::radial(feet, 0.4, 6.0).on(FieldLayers::GRASS));
        let glow = 1.0 + 0.05 * (t * 17.0).sin();
        // (Wren's lamp oil: it burns brighter once the wolf is gone.)
        let reach = if self.quest == Quest::Done { 4.5 } else { 3.2 };
        r.lights.push(Light::Point { pos: lantern, color: Vec3::new(1.6, 1.1, 0.55) * glow, range: reach });
        // The lantern posts down the meadow: dark while the wolf hunts.
        for (i, p) in POSTS.iter().enumerate() {
            if self.lit[i] > 0.0 {
                let lamp = self.land.ground(p.x, p.y) + Vec3::new(0.15, 1.47, 0.0);
                let flick = 1.0 + 0.06 * (t * 11.0 + i as f32 * 2.0).sin();
                r.lights.push(Light::Point {
                    pos: lamp,
                    color: Vec3::new(2.0, 1.25, 0.5) * self.lit[i] * flick * flare(self.lit[i]),
                    range: 6.0 + 2.0 * (flare(self.lit[i]) - 1.0),
                });
            }
        }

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
                // Pale limestone paving: lighter than the dark stones
                // ringing the fire, the grey-green pillars and the grass,
                // and less orange than the fox, so in letters they read
                // apart (warm sandstone hid the fox's fur).
                ..Material::color(Vec3::new(0.44, 0.42, 0.38))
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
        r.draw_model_posed(&sc.fox, &self.fox.model, &self.fox.pose(), fox_place, |m| Material {
            emissive: Vec3::splat(0.0),
            specular: 0.05,
            glyphs: fur,
            // (Not a pale character in letters: low on the paving, its
            // orange is what picks it out, and sparse pale letters lost it.)
            figure: !self.letters,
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
                    // Dark, cool, soot-blackened stone (against the warm
                    // paving around it).
                    ..Material::color(Vec3::new(0.17, 0.19, 0.24))
                },
            );
        }

        // Wren by the fire, in the same cloth glyphs as the figure.
        let wren = self.sim.world.get::<GlobalTransform>(self.keeper.entity).map_or(fire, |g| g.translation());
        let wren_place =
            Mat4::from_translation(wren) * Mat4::from_rotation_y(self.keeper.facing.x.atan2(self.keeper.facing.z));
        r.draw_model_posed(
            &sc.keeper,
            &self.keeper.model,
            &self.keeper.player.pose(&self.keeper.model),
            wren_place,
            |m| Material {
                emissive: Vec3::splat(0.05),
                figure: true,
                glyphs: Some(
                    sg(sc.cloth, 0.03).mapping(GlyphMapping::Surface).colors(Vec3::splat(1.4), Vec3::splat(0.4)),
                ),
                ..*m
            },
        );
        // The lantern posts: a post, an arm, a lantern hung from it (glass,
        // dark or lit).
        for (i, p) in POSTS.iter().enumerate() {
            let foot = self.land.ground(p.x, p.y);
            let wood = Material {
                specular: 0.0,
                texture: Some(sc.grain),
                world_uv: true,
                uv_scale: Vec2::splat(1.5),
                ..Material::color(Vec3::new(0.34, 0.25, 0.16))
            };
            r.draw(
                sc.cube,
                Mat4::from_translation(foot + Vec3::Y * 0.85) * Mat4::from_scale(Vec3::new(0.1, 1.7, 0.1)),
                &wood,
            );
            r.draw(
                sc.cube,
                Mat4::from_translation(foot + Vec3::Y * 1.68) * Mat4::from_scale(Vec3::new(0.34, 0.06, 0.06)),
                &wood,
            );
            // A brace under the arm.
            r.draw(
                sc.cube,
                Mat4::from_translation(foot + Vec3::new(0.07, 1.6, 0.0))
                    * Mat4::from_rotation_z(0.8)
                    * Mat4::from_scale(Vec3::new(0.2, 0.04, 0.04)),
                &wood,
            );
            let lamp = Mat4::from_translation(foot + Vec3::new(0.15, 1.47, 0.0)) * Mat4::from_scale(Vec3::splat(0.2));
            let lit = self.lit[i];
            let glass = if lit > 0.0 {
                Material { unlit: true, ..Material::color(Vec3::new(1.9, 1.3, 0.55) * (0.15 + 0.85 * lit)) }
            } else {
                Material { specular: 0.3, ..Material::color(Vec3::new(0.12, 0.12, 0.14)) }
            };
            draw_lantern(r, sc.cube, lamp, &glass);
        }
        // The shade-wolf: the fox's body grown to a wolf's, its fur dark
        // and cold (the coat's pattern kept, so the chest and legs read),
        // a faint sheen on the dark meadow, white for a moment when struck;
        // crouching low before it springs; on its side when it falls.
        let mut eyes = Vec::new();
        if let Some(w) = &self.wolf {
            let at = self.sim.world.get::<GlobalTransform>(w.entity).map_or(Vec3::ZERO, |g| g.translation());
            let model = &self.wolf_model;
            let mut pose = w.player.pose(model);
            // (Crouching over its standing clip, not its others.)
            if w.player.current(0).map(|(c, _)| c) == Some(clips::IDLE) {
                crouch_pose(model, &mut pose, w.crouch());
            }
            // (Struck, its Hit clip recoils it; slain, its Fall clip lays
            // it on its side.)
            let place = Mat4::from_translation(at)
                * Mat4::from_rotation_y(w.facing.x.atan2(w.facing.z))
                * Mat4::from_scale(Vec3::splat(WOLF_SCALE));
            let flash = w.flash / 0.15;
            r.draw_model_posed(&sc.wolf, model, &pose, place, |m| Material {
                color: m.color * Vec3::new(0.42, 0.46, 0.62),
                emissive: Vec3::new(0.02, 0.025, 0.045) + Vec3::splat(2.5 * flash),
                specular: 0.15,
                // (As the fox: in letters, lit letters by its shape and
                // coat, not a character's even pale ones, which made its
                // body one flat band.)
                figure: !self.letters,
                ..*m
            });
            // Coal eyes, flaring as it crouches (gone dark when it falls).
            if w.alive() {
                let head = place * pose.world(model)[model.node("head").unwrap_or(0)];
                let burn = 1.2 + 3.0 * w.crouch();
                for spot in self.wolf_eyes {
                    let p = head.transform_point3(spot);
                    eyes.push(GlyphSprite {
                        glyph: 0,
                        ..GlyphSprite::new(p, 0.05 + 0.03 * w.crouch(), Vec3::new(2.6, 0.55, 0.12) * burn)
                    });
                }
                if w.crouch() > 0.0 {
                    let p = head.transform_point3((self.wolf_eyes[0] + self.wolf_eyes[1]) * 0.5);
                    r.lights.push(Light::Point { pos: p, color: Vec3::new(1.5, 0.3, 0.05) * w.crouch(), range: 2.0 });
                }
            }
        }

        // The moon, far away, glowing a little, beyond the fog. (Not from
        // above, orthographic: no sky in view, and "far away" isn't.)
        let moon = r.camera.position - moon_dir * 110.0;
        if self.view != View::Isometric {
            // Behind it all, the sky: painted as it is (not letters), so the
            // hills and the ruin stand dark against the glow at the horizon.
            r.draw(
                sc.sky,
                Mat4::from_translation(r.camera.position) * Mat4::from_scale(Vec3::splat(180.0)),
                &Material {
                    unlit: true,
                    fog: false,
                    double_sided: true,
                    painted: true,
                    painted_full: true,
                    ..Material::color(Vec3::ONE)
                },
            );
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

        // The figure (folk: see `folk`), in
        // fine cloth glyphs, a lantern in hand. A faint glow of its own,
        // so it reads against the moonlit sky.
        // (Not through its own eyes: its light still lights the way.)
        let cloth = sc.cloth;
        if self.view != View::Eyes {
            let bite = self.hero.flash / 0.25;
            r.draw_model_posed(&sc.body, &self.body, &pose, place, |m| Material {
                // (Its colors are vertex colors: the material is white;
                // red for a moment when bitten.)
                emissive: Vec3::splat(0.07) + Vec3::new(2.0, 0.15, 0.1) * bite,
                figure: true,
                // Along the body's UVs: the glyphs ride on the cloth as it bends.
                glyphs: Some(sg(cloth, 0.03).mapping(GlyphMapping::Surface).colors(Vec3::splat(1.4), Vec3::splat(0.4))),
                ..*m
            });
            let lamp = Mat4::from_translation(lantern) * Mat4::from_scale(Vec3::splat(0.12));
            draw_lantern(r, sc.cube, lamp, &Material { unlit: true, ..Material::color(Vec3::new(1.8, 1.2, 0.5)) });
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
        for (i, p) in POSTS.iter().enumerate() {
            if self.lit[i] > 0.0 {
                let at = self.land.ground(p.x, p.y) + Vec3::new(0.0, 1.5, 0.0);
                sparks.push(GlyphSprite {
                    glyph: 0,
                    ..GlyphSprite::new(at, 0.1 * self.lit[i] * flare(self.lit[i]), Vec3::new(2.6, 1.7, 0.6))
                });
            }
        }
        sparks.extend(eyes);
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
        r.draw_particles(flame, &SpriteStyle::glow(sc.tongues));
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
        // Sparks off a blow; the wolf coming apart: cold embers rising.
        let blows = self.sparks_at.drain(..).map(|at| ParticleEmitter { count: 90, ..ParticleEmitter::sparks(at) });
        let ends = self.embers_at.drain(..).map(|at| ParticleEmitter {
            count: 400,
            shape: aengine::gpu3d::EmitShape::Disc(0.5),
            spread: 0.8,
            speed: (0.4, 1.8),
            life: (1.0, 2.6),
            gravity: Vec3::Y * 0.8,
            turbulence: 1.5,
            colors: [Vec3::new(1.2, 1.6, 2.6), Vec3::new(2.4, 0.8, 0.2), Vec3::new(0.3, 0.05, 0.02)],
            ..ParticleEmitter::sparks(at)
        });
        for e in blows.chain(ends).collect::<Vec<_>>() {
            let d = sc.sparks[sc.next_spark];
            sc.next_spark = (sc.next_spark + 1) % sc.sparks.len();
            r.set_particles(d, &e);
            r.burst_particles(d);
        }
        for &d in &sc.sparks {
            r.draw_particles(d, &SpriteStyle::glow(sc.cooling));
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

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let config = Config { title: "Lanterns".into(), cols: 160, rows: 50, fit_window: true, ..Default::default() };
    let mut garden = Garden::new();
    garden.open_sound();
    // The language and talk sound chosen in an earlier run; the title.
    garden.load_settings();
    // `NG_AT=wren|den|fire|hill|slain`: start there, past the title (to
    // try a part of the game, or film it): `den` on the hunt, `hill` on
    // the slope up to the ruin, `slain` by Wren with the wolf down.
    match std::env::var("NG_AT").as_deref() {
        Ok(at @ ("wren" | "den" | "fire" | "hill" | "slain")) => {
            let xz = match at {
                "wren" | "slain" => RUIN + KEEPER_SPOT + Vec2::new(1.4, 0.6),
                "den" => WOLF_DEN + Vec2::new(5.0, -1.0),
                "hill" => RUIN.lerp(TRAIL[0], 0.45),
                _ => RUIN + Vec2::new(2.0, 2.0),
            };
            garden.teleport(garden.land.ground(xz.x, xz.y) + Vec3::Y * 0.1);
            if at == "den" || at == "slain" {
                garden.deed(Deed::Hunt);
            }
            if at == "slain" {
                garden.quest = Quest::Slain;
                garden.reach("wolf", "slain");
                if let Some(w) = garden.wolf.take() {
                    garden.sim.world.despawn(w.entity);
                }
            }
        }
        _ => garden.story.screens.push(Screen::Title),
    }
    // Controls rebound in an earlier run (ignored if unreadable).
    if let Some(text) = controls_file().and_then(|f| std::fs::read_to_string(f).ok())
        && let Err(e) = garden.input.load(&text)
    {
        eprintln!("night garden: controls file: {e}");
    }
    // (Before M9, escape quit: it opens the menu now.)
    let esc = Binding::Key(Key::Escape);
    if garden.input.bindings("play", Act::Quit).contains(&esc) {
        garden.input.unbind("play", Act::Quit, esc);
        if !garden.input.bindings("play", Act::Menu).contains(&esc) {
            garden.input.rebind("play", Act::Menu, None, esc);
        }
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
        // (The figure walks its trail by itself, as after o.)
        g.trail = true;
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
        // (The figure walks its trail by itself, as after o.)
        g.trail = true;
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
        // Trotting after, its paws are heard (on the grass).
        let paws = g.cues.iter().filter(|c| matches!(c, sound::Cue::Paw { big: false, surface: "grass", .. })).count();
        assert!(paws >= 20, "the fox's paws: {paws}");
    }

    /// The fox's choices: it follows the figure walking up, rests beside
    /// it when it stops, sniffs about once it has stood a while, and
    /// follows again when it walks off.
    #[test]
    fn controls_rebind_on_the_controls_screen() {
        use aengine::core::{KeyEvent, KeyState, Mods, PadEvent};
        struct Probe<'a>(&'a mut Garden, &'a mut Vec<(u64, bool, bool)>);
        impl Game for Probe<'_> {
            fn update(&mut self, ctx: &mut Ctx) {
                self.0.update(ctx);
                self.1.push((ctx.frame(), self.0.trail, self.0.story.open()));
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
            .with_event(16, key(Key::Char('o')))
            .with_event(20, pad(PadButton::North));
        let mut log = Vec::new();
        let cfg = Config { cols: 80, rows: 30, fps: 1000, ..Default::default() };
        aengine::run_with(&cfg, Probe(&mut g, &mut log), &mut b).unwrap();
        // (The backend's frame n is the game's frame n + 1.)
        let open = |f: u64| log.iter().find(|l| l.0 == f + 1).unwrap().2;
        assert!(!open(1) && open(2) && open(12) && !open(13), "opened on k, closed on esc");
        assert_eq!(g.input.bindings("play", Act::Jump), [Binding::Key(Key::Char(' ')), Binding::Pad(PadButton::North)]);
        assert_eq!(g.input.bindings("play", Act::Trail), [Binding::Key(Key::Char('o'))], "taken from the trail");
        // o sends the figure down the trail; the north button now jumps
        // (taking the figure back) and no longer toggles the trail.
        let trail = |f: u64| log.iter().find(|l| l.0 == f + 1).unwrap().1;
        assert!(!trail(15) && trail(16) && trail(19) && !trail(20), "o, then the north button");
        // The screen lists each action with what's bound to it.
        let mut b = aengine::render::headless::Headless::new(4).with_event(1, key(Key::Char('k')));
        let mut log = Vec::new();
        aengine::run_with(&cfg, Probe(&mut g, &mut log), &mut b).unwrap();
        let text = g.story.overlay.to_text();
        if std::env::var_os("NG_PRINT").is_some() {
            eprintln!("{text}");
        }
        assert!(text.contains("jump") && text.contains("key:space  pad:north"), "{text}");
        assert!(text.contains("walk forward") && text.contains("key:w  key:up  axis:left_y+"), "{text}");
    }

    /// While the figure talks with Wren, the fox comes and sits by: it
    /// doesn't sniff about underfoot, and never shoves the figure (it did:
    /// metres in twenty seconds).
    #[test]
    fn the_fox_sits_by_while_the_figure_talks() {
        let mut g = Garden::new();
        put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
        for _ in 0..120 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        g.talk_to_wren();
        assert!(g.talk.is_some());
        let start = g.figure.pos;
        let (mut most, mut sat) = (0.0f32, 0.0f32);
        for _ in 0..60 * 30 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
            if g.talk.is_none() {
                g.talk_to_wren();
            }
            most = most.max(g.figure.pos.distance(start));
            sat = sat.max(g.fox.sit);
            assert_ne!(g.fox.doing(), FoxDo::Sniff, "no sniffing about while it talks");
        }
        assert!(most < 0.1, "the figure stays where it stood: moved {most:.2} m");
        assert!(sat > 0.99 && g.fox.sit > 0.99, "the fox sat down by it");
        let fox = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation;
        assert!(fox.distance(g.figure.pos) < 3.0, "near it");
    }

    /// Sitting: the paws stay on the ground, the hips come down, the
    /// shoulders stay up (front legs straight), the tail lies low.
    #[test]
    fn the_fox_sits_on_its_haunches() {
        let fox = Fox::new(Garden::new().fox.entity);
        let b = fox.bones.as_ref().expect("the fox's bones");
        let at = |pose: &Pose, i: usize| pose_world(&fox.model, pose)[i].transform_point3(Vec3::ZERO) * FOX_SCALE;
        let stand = fox.player.pose(&fox.model);
        let mut sat = stand.clone();
        fox_sit(&fox.model, b, &mut sat, 1.0);
        let paws = |p: &Pose| {
            let ys: Vec<f32> =
                [b.arms[0][2], b.arms[1][2], b.legs[0][3], b.legs[1][3]].iter().map(|&i| at(p, i).y).collect();
            ys.iter().copied().fold(f32::INFINITY, f32::min)
        };
        assert!((paws(&sat) - paws(&stand)).abs() < 0.005, "paws on the ground");
        assert!(
            at(&sat, b.hip).y < at(&stand, b.hip).y - 0.08,
            "hips down: {} from {}",
            at(&sat, b.hip).y,
            at(&stand, b.hip).y
        );
        assert!(at(&sat, b.neck).y > at(&stand, b.neck).y - 0.03, "shoulders up");
        assert!(at(&sat, b.tail[2]).y < 0.08, "tail on the ground: {}", at(&sat, b.tail[2]).y);
    }

    /// Put the figure at `p` (on the ground).
    fn put(g: &mut Garden, p: Vec2) {
        let at = g.land.ground(p.x, p.y);
        g.sim.world.get_mut::<Transform>(g.walker).unwrap().translation = at;
        g.figure.pos = at;
    }

    fn wolf_at(g: &Garden) -> Vec3 {
        g.sim.world.get::<Transform>(g.wolf.as_ref().unwrap().entity).unwrap().translation
    }

    /// Talking to Wren by keys: t opens, enter spells a line out, a number
    /// picks; asking about the lanterns and taking the wolf on starts the
    /// quest, and the wolf comes out at its den.
    /// A blip as the talk opens (no voice under the lines: the babble
    /// was tried and not liked).
    #[test]
    fn a_blip_as_the_talk_opens() {
        let mut g = Garden::new();
        put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
        g.talk_to_wren();
        assert!(g.cues.contains(&sound::Cue::Blip));
    }

    #[test]
    fn wren_gives_the_quest() {
        struct Probe<'a>(&'a mut Garden);
        impl Game for Probe<'_> {
            fn update(&mut self, ctx: &mut Ctx) {
                self.0.update(ctx);
            }
            fn draw(&mut self, _: &Ctx, _: &mut Grid) {}
        }
        let mut g = Garden::new();
        put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
        // (Settled there: the figure is drawn between physics steps.)
        for _ in 0..3 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        let key = |c| Event::press(Key::Char(c));
        let mut b = aengine::render::headless::Headless::new(30)
            .with_event(2, key('t'))
            .with_event(4, Event::press(Key::Enter))
            .with_event(6, key('1'))
            .with_event(8, Event::press(Key::Enter))
            .with_event(10, key('1'))
            .with_event(12, Event::press(Key::Enter))
            .with_event(14, Event::press(Key::Enter));
        let cfg = Config { cols: 80, rows: 30, fps: 1000, ..Default::default() };
        aengine::run_with(&cfg, Probe(&mut g), &mut b).unwrap();
        assert_eq!(g.quest, Quest::Hunting);
        assert!(g.talk.is_none(), "closed");
        assert_eq!(g.shot, 1, "the number keys picked choices, not camera shots");
        let den = g.land.ground(WOLF_DEN.x, WOLF_DEN.y);
        assert!(wolf_at(&g).distance(den) < 1.0, "the wolf is out at its den");
        assert_eq!(g.story.journal.stage("wolf"), Some("asked"), "the journal has it");
        // The box: who speaks, the line, the choices.
        g.quest = Quest::Unasked;
        g.story.vars.set("quest", "unasked");
        let (c, _) = Conversation::start(&g.story.script, "Wren", &mut g.story.vars).unwrap();
        let mut speech = aengine::ui::Speech::new();
        speech.say(c.serial, &c.who, &c.text, &c.choices);
        speech.finish();
        let mut s = Grid::new(100, 30);
        let area = s.rect();
        let mut ui = aengine::ui::Ui::new(screens::talk_theme());
        let mut f = ui.frame(Default::default(), &mut s);
        f.speech(area, aengine::ui::id("talk"), &mut speech);
        f.end();
        let text = s.to_text();
        if std::env::var_os("NG_PRINT").is_some() {
            eprintln!("{text}");
        }
        assert!(text.contains("Wren, the lantern keeper") && text.contains("1. What put them out?"), "{text}");
        assert_eq!(speech.picked(), 0);
    }

    /// The fight, played the way Wren says: keep back while it closes in
    /// and crouches, strike while it stands winded. The wolf goes down in
    /// four blows and comes apart; the figure stays up.
    #[test]
    fn the_wolf_can_be_beaten() {
        let mut g = Garden::new();
        g.deed(Deed::Hunt);
        put(&mut g, WOLF_DEN + Vec2::new(5.0, -2.0));
        let (mut blows, mut bites, mut low) = (0, 0, HERO_HP);
        let mut hp = WOLF_HP;
        for f in 0..60 * 60 {
            let Some(w) = &g.wolf else { break };
            let d = wolf_at(&g) - g.figure.pos;
            let flat = Vec3::new(d.x, 0.0, d.z);
            let dir = match w.doing() {
                // Open: in and swing.
                WolfDo::Winded | WolfDo::Hurt if flat.length() > 1.2 => flat.normalize() * 0.6,
                WolfDo::Winded => {
                    g.swing();
                    flat.normalize() * 0.05
                }
                // Springing: a step aside out of the lunge's line, just
                // as it comes (watching the crouch).
                WolfDo::Crouch if w.time() > 0.3 => Vec3::new(-flat.z, 0.0, flat.x).normalize(),
                WolfDo::Strike if w.time() < 0.45 => Vec3::new(-flat.z, 0.0, flat.x).normalize(),
                _ => flat.normalize() * 0.05,
            };
            g.advance(1.0 / 60.0, dir);
            if let Some(w) = &g.wolf
                && w.hp < hp
            {
                hp = w.hp;
                blows += 1;
            }
            if g.hero.hp < low {
                low = g.hero.hp;
                bites += 1;
            }
            assert!(g.hero.up(), "kept on its feet (frame {f})");
        }
        eprintln!("fight: {blows} blows, {bites} bites taken");
        assert!(g.wolf.is_none(), "the wolf is gone ({:?})", g.wolf.as_ref().map(|w| (w.doing(), w.hp)));
        assert_eq!(blows, WOLF_HP);
        assert!(bites <= 1, "dodging the lunges works: {bites} bites taken");
        assert_eq!(g.quest, Quest::Slain);
        // And all of it heard: growls before the springs, the lunges, the
        // swings, the blows (the last one fells it), the embers.
        use sound::Cue;
        let count = |f: fn(&Cue) -> bool| g.cues.iter().filter(|c| f(c)).count();
        assert!(count(|c| matches!(c, Cue::Growl { .. })) >= 2);
        assert!(count(|c| matches!(c, Cue::Lunge { .. })) >= 2);
        assert!(count(|c| matches!(c, Cue::Swing { .. })) >= WOLF_HP as usize);
        assert_eq!(count(|c| matches!(c, Cue::Hit { .. })), WOLF_HP as usize);
        assert_eq!(count(|c| matches!(c, Cue::Hit { dead: true, .. })), 1);
        assert_eq!(count(|c| matches!(c, Cue::Embers { .. })), 1);
        assert_eq!(count(|c| matches!(c, Cue::Bite { .. })), bites);
        assert_eq!(g.mood(), sound::Mood { tension: 0.0, done: false }, "calm again");
    }

    /// Footsteps sound of what they land on (the ruin's paving, the
    /// grass), and the music tenses as the wolf comes.
    #[test]
    fn footsteps_and_the_music_follow_the_ground_and_the_wolf() {
        use sound::Cue;
        let mut g = Garden::new();
        let steps = |g: &mut Garden, from: Vec2, dir: Vec3| {
            put(g, from);
            g.cues.clear();
            for _ in 0..90 {
                g.advance(1.0 / 60.0, dir);
            }
            let stone = g.cues.iter().filter(|c| matches!(c, Cue::Step { surface: "stone", .. })).count();
            let grass = g.cues.iter().filter(|c| matches!(c, Cue::Step { surface: "grass", .. })).count();
            (stone, grass)
        };
        let (stone, grass) = steps(&mut g, RUIN + Vec2::new(-1.8, 0.8), Vec3::X);
        assert!(stone >= 2 && grass == 0, "on the paving: {stone} stone, {grass} grass");
        let (stone, grass) = steps(&mut g, Vec2::new(8.0, 4.0), Vec3::X);
        assert!(grass >= 2 && stone == 0, "in the meadow: {stone} stone, {grass} grass");
        // Along the trail: dirt (from one point toward the next).
        let (a, b) = (TRAIL[1], TRAIL[2]);
        let d = (b - a).normalize();
        steps(&mut g, a, Vec3::new(d.x, 0.0, d.y));
        let dirt = g.cues.iter().filter(|c| matches!(c, Cue::Step { surface: "dirt", .. })).count();
        assert!(dirt >= 2, "on the trail: {dirt} dirt steps");
        let paws =
            |g: &Garden, big: bool| g.cues.iter().filter(|c| matches!(c, Cue::Paw { big: b, .. } if *b == big)).count();
        // A stone dropped from a height knocks as it lands; set down, not.
        let (block, _) = g.rubble[0];
        let at = g.sim.world.get::<Transform>(block).unwrap().translation;
        g.cues.clear();
        for _ in 0..60 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        assert!(!g.cues.iter().any(|c| matches!(c, Cue::Knock { .. })), "lying still: quiet");
        // (A new stone: the physics moves a dynamic body, not its transform.)
        let drop = g
            .sim
            .world
            .spawn((
                Transform::from_translation(at + Vec3::new(1.5, 1.5, 0.0)),
                Body::Dynamic,
                Collider::cuboid(Vec3::new(0.7, 0.5, 0.5) * 0.3).density(2300.0),
                Surface::STONE,
                ReportContacts,
            ))
            .id();
        g.rubble.push((drop, 0.3));
        for _ in 0..90 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        let knocks: Vec<f32> =
            g.cues.iter().filter_map(|c| if let Cue::Knock { gain, .. } = c { Some(*gain) } else { None }).collect();
        assert!(!knocks.is_empty() && knocks[0] > 0.3, "it lands with a knock: {knocks:?}");
        assert_eq!(g.mood().tension, 0.0);
        g.deed(Deed::Hunt);
        assert!(g.mood().tension > 0.0 && g.mood().tension < 0.5, "out, far off: uneasy");
        put(&mut g, WOLF_DEN + Vec2::new(3.0, 0.0));
        for _ in 0..60 * 4 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        assert!(g.mood().tension >= 0.6, "near it: tense ({:?})", g.wolf.as_ref().map(|w| w.doing()));
        assert!(paws(&g, true) >= 2, "the wolf's paws as it comes: {}", paws(&g, true));
        assert_eq!(sound::Mood { tension: 1.0, done: false }.mix(), [0.55, 1.0, 0.0]);
        assert_eq!(sound::Mood { tension: 0.0, done: true }.mix(), [0.0, 0.0, 1.0]);
    }

    /// Standing there, the figure is bitten down (each bite knocks it
    /// back), wakes by the fire mended, and the wolf is back at its den.
    #[test]
    fn bitten_down_you_wake_by_the_fire() {
        let mut g = Garden::new();
        g.deed(Deed::Hunt);
        put(&mut g, WOLF_DEN + Vec2::new(4.0, 0.0));
        let mut knocked = 0.0f32;
        let mut went_down = None;
        for f in 0..60 * 40 {
            let before = g.figure.pos;
            g.advance(1.0 / 60.0, Vec3::ZERO);
            if g.hero.up() && went_down.is_none() {
                knocked = knocked.max(g.figure.pos.distance(before) * 60.0);
            }
            if went_down.is_none() && !g.hero.up() {
                went_down = Some(f);
            }
            if went_down.is_some() && g.hero.up() {
                break;
            }
        }
        let f = went_down.expect("bitten down");
        eprintln!("down after {:.1} s; knocked back at up to {knocked:.1} m/s", f as f32 / 60.0);
        assert!(knocked > 2.0, "bites knock it back: {knocked}");
        assert!(g.hero.up() && g.hero.hp == HERO_HP, "woke mended");
        let wren = g.sim.world.get::<Transform>(g.keeper.entity).unwrap().translation;
        assert!(g.figure.pos.distance(wren) < 2.0, "by the fire, near Wren");
        let den = g.land.ground(WOLF_DEN.x, WOLF_DEN.y);
        assert!(wolf_at(&g).distance(den) < 1.0 && g.wolf.as_ref().unwrap().hp == WOLF_HP, "the wolf went home");
    }

    /// The news brought back, the lanterns are lit one after another.
    #[test]
    fn the_lanterns_are_lit_again() {
        let mut g = Garden::new();
        g.quest = Quest::Slain;
        put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
        g.talk_to_wren();
        let t = g.talk.as_mut().expect("talking");
        let cmds = t.next(Some(0), &mut g.story.vars);
        assert!(cmds.iter().any(|(c, a)| c == "deed" && a[0] == "thanks"), "{cmds:?}");
        g.commands(cmds);
        assert_eq!(g.quest, Quest::Done);
        assert_eq!(g.story.journal.stage("wolf"), Some("done"));
        // Not while she's still talking.
        g.advance(1.0 / 60.0, Vec3::ZERO);
        assert!(g.lit == [0.0; 4] && g.show.is_none());
        // Done talking: the camera cuts out over the meadow, and they light.
        g.talk = None;
        for _ in 0..(SHOW_LEAD * 60.0) as usize + 2 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        assert!(g.show.is_some() && g.camera.goal_distance > 10.0, "watching from above");
        assert!(g.lit[0] > 0.0 && g.lit[1] == 0.0, "one after another");
        assert!(g.pops.iter().any(|p| p.text == "lit"), "\"lit\" pops up over it");
        for _ in 0..60 * 6 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        assert_eq!(g.lit, [1.0; 4]);
        // Then the ending card; once it covers the screen, the camera is
        // back on the figure.
        for _ in 0..(SHOW_TAIL * 60.0) as usize + 2 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        assert!(g.card.is_some(), "the ending card");
        g.card.as_mut().unwrap().t = 1.0;
        g.advance(1.0 / 60.0, Vec3::ZERO);
        assert!(g.show.is_none() && g.camera.goal_distance < 10.0);
        let lit = g.cues.iter().filter(|c| matches!(c, sound::Cue::Lit { .. })).count();
        assert_eq!(lit, 4, "each lights with a chime");
        assert!(g.mood().done);
        // Talking doesn't let the figure wander off down the trail.
        assert!(!g.trail);
    }

    /// Runs the garden headless through `events` (frame, event), logging
    /// the top screen each frame; returns the log and the last overlay.
    fn drive(g: &mut Garden, frames: u32, events: Vec<(u32, Event)>) -> Vec<Screen> {
        struct Probe<'a>(&'a mut Garden, &'a mut Vec<Screen>);
        impl Game for Probe<'_> {
            fn update(&mut self, ctx: &mut Ctx) {
                self.0.update(ctx);
                self.1.push(*self.0.story.screens.top());
            }
            fn draw(&mut self, _: &Ctx, _: &mut Grid) {}
        }
        let mut b = aengine::render::headless::Headless::new(frames);
        for (f, e) in events {
            b = b.with_event(f, e);
        }
        let mut log = Vec::new();
        let cfg = Config { cols: 100, rows: 34, fps: 1000, ..Default::default() };
        aengine::run_with(&cfg, Probe(g, &mut log), &mut b).unwrap();
        log
    }

    /// Escape opens the pause menu over the garden (the world stops), its
    /// journal opens from it and escape steps back out; j opens the
    /// journal straight away.
    #[test]
    fn the_pause_menu_and_the_journal() {
        let mut g = Garden::new();
        g.deed(Deed::Hunt);
        g.reach("wolf", "asked");
        let key = |k| Event::press(k);
        let log = drive(
            &mut g,
            24,
            vec![
                (2, key(Key::Escape)),
                (4, key(Key::Down)),
                (6, key(Key::Enter)),
                (8, key(Key::Escape)),
                (10, key(Key::Escape)),
                (14, key(Key::Char('j'))),
            ],
        );
        let at = |f: usize| log[f - 1];
        assert_eq!(at(1), Screen::Play);
        assert_eq!(at(3), Screen::Pause, "escape: the pause menu");
        assert_eq!(at(7), Screen::Journal, "down to the journal, enter");
        assert_eq!(at(9), Screen::Pause, "escape: back to the menu");
        assert_eq!(at(11), Screen::Play, "escape: back to the garden");
        assert_eq!(at(15), Screen::Journal, "j: the journal");
        let text = g.story.overlay.to_text();
        if std::env::var_os("NG_PRINT").is_some() {
            eprintln!("{text}");
        }
        assert!(text.contains("journal") && text.contains("The shade-wolf") && text.contains("west meadow"), "{text}");
        assert!(text.contains("from Wren · go to: west meadow"), "the quest's own fields: {text}");
    }

    /// The title: new game starts; with a save, continue loads it.
    #[test]
    fn the_title_and_a_save() {
        let dir = std::env::temp_dir().join(format!("ng_save_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = aengine::game::Store::at(&dir, screens::SAVE_VERSION);
        // Into the hunt, hurt, then saved.
        let mut g = Garden::new();
        g.story.store = store.clone();
        g.deed(Deed::Hunt);
        g.reach("wolf", "asked");
        g.hero.hp = 2;
        g.story.vars.set("visits", 1);
        put(&mut g, RUIN + Vec2::new(3.0, 2.0));
        g.save().unwrap();
        let saved = g.saved();
        // A new run: the title has continue first; enter loads the save.
        let mut g = Garden::new();
        g.story.store = store.clone();
        g.story.screens.push(Screen::Title);
        let log = drive(&mut g, 8, vec![(3, Event::press(Key::Enter))]);
        assert_eq!(log[1], Screen::Title);
        assert_eq!(*log.last().unwrap(), Screen::Play, "continue");
        assert_eq!(g.quest, Quest::Hunting);
        assert!(g.wolf.is_some(), "the wolf is out again");
        assert_eq!(g.hero.hp, 2);
        assert_eq!(g.story.journal, saved.journal);
        assert_eq!(g.story.vars.get("visits"), aengine::story::Value::from(1));
        assert!(g.figure.pos.distance(Vec3::from(saved.at)) < 0.5, "{} vs {:?}", g.figure.pos, saved.at);
        // Without a save, new game is first.
        store.delete(screens::SLOT).unwrap();
        let mut g = Garden::new();
        g.story.store = store;
        g.story.screens.push(Screen::Title);
        drive(&mut g, 3, vec![]);
        let text = g.story.overlay.to_text();
        assert!(
            text.contains("three nights ago") && text.contains("•  new game  •") && !text.contains("continue"),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Wren's script asks the game: `visited_count("Wren")` greets you
    /// back, and `hp() < max_hp()` while hunting has her mend you
    /// (`<<heal>>`).
    #[test]
    fn wren_greets_you_back_and_mends_you() {
        let mut g = Garden::new();
        put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
        g.talk_to_wren();
        assert!(g.talk.as_ref().unwrap().text.starts_with("Evening"));
        g.talk = None;
        g.talk_to_wren();
        assert!(g.talk.as_ref().unwrap().text.starts_with("Back again"), "the second time");
        g.talk = None;
        g.deed(Deed::Hunt);
        g.hero.hp = 2;
        g.talk_to_wren();
        let t = g.talk.as_ref().unwrap();
        assert!(t.text.contains("hurt"), "{}", t.text);
        assert_eq!(g.hero.hp, HERO_HP, "mended");
        g.talk = None;
        g.talk_to_wren();
        assert!(g.talk.as_ref().unwrap().text.starts_with("It's still out there"), "not hurt: no mending");
    }

    /// The controls screen speaks the language too: its words and the
    /// actions' names.
    #[test]
    fn the_controls_in_french() {
        let mut g = Garden::new();
        g.story.strings.set("fr");
        g.story.relang();
        drive(&mut g, 4, vec![(1, Event::press(Key::Char('k')))]);
        let text = g.story.overlay.to_text();
        if std::env::var_os("NG_PRINT").is_some() {
            eprintln!("{text}");
        }
        assert!(text.contains("commandes") && text.contains("frapper avec la lanterne"), "{text}");
        assert!(text.contains("par défaut") && text.contains("key:space"), "{text}");
    }

    /// The settings, from the pause menu: the language button switches
    /// the garden to French at once (the screen, the quest line).
    #[test]
    fn settings_switch_the_language() {
        let mut g = Garden::new();
        let key = |k| Event::press(k);
        let log = drive(
            &mut g,
            12,
            vec![
                (2, key(Key::Escape)),
                (4, key(Key::Down)),
                (5, key(Key::Down)),
                (7, key(Key::Enter)),
                (9, key(Key::Enter)),
            ],
        );
        assert_eq!(log[8], Screen::Settings);
        assert_eq!(g.story.strings.code(), "fr");
        assert_eq!(g.quest_line(), "parler à Wren près du feu");
        let text = g.story.overlay.to_text();
        if std::env::var_os("NG_PRINT").is_some() {
            eprintln!("{text}");
        }
        assert!(text.contains("réglages") && text.contains("‹ Français ›") && text.contains("[x] herbe"), "{text}");
    }

    /// In French: the screens, the quest line and Wren herself; every key
    /// and every line of hers is translated.
    #[test]
    fn the_garden_in_french() {
        let mut g = Garden::new();
        assert!(g.story.strings.missing("fr").is_empty(), "untranslated: {:?}", g.story.strings.missing("fr"));
        for (id, _) in g.story.written.lines() {
            let key = format!("line.{id}");
            g.story.strings.set("fr");
            let fr = g.story.strings.find(&key).map(str::to_string);
            g.story.strings.set("en");
            assert!(fr.is_some(), "no French for Wren's {id}");
        }
        g.story.strings.set("fr");
        g.story.relang();
        assert_eq!(g.quest_line(), "parler à Wren près du feu");
        put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
        g.talk_to_wren();
        let t = g.talk.as_ref().expect("talking");
        assert_eq!(t.who, "Wren, la gardienne des lanternes");
        assert!(t.text.starts_with("Bonsoir, voyageur"), "{}", t.text);
        assert_eq!(t.choices[0], "Qu'est-ce qui les a éteintes ?");
    }

    /// Blows, misses and bites say so where they happen, and the words
    /// float away.
    #[test]
    fn what_happens_pops_up() {
        let mut g = Garden::new();
        g.deed(Deed::Hunt);
        let at = wolf_at(&g);
        put(&mut g, Vec2::new(at.x, at.z) + Vec2::new(1.0, 0.0));
        g.figure.facing = Vec3::NEG_X;
        g.strike();
        g.figure.facing = Vec3::X;
        g.strike();
        g.bitten(at);
        let words: Vec<&str> = g.pops.iter().map(|p| p.text).collect();
        assert_eq!(words, ["hit", "miss", "-1"]);
        for _ in 0..60 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
        }
        assert!(g.pops.is_empty(), "gone after a moment: {}", g.pops.len());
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
        // (The figure walks its trail by itself, as after o.)
        g.trail = true;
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
        g.trail = false;
        for _ in 0..60 * 8 {
            g.advance(1.0 / 60.0, Vec3::ZERO);
            g.trail = false;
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
        g.scene = Some(Scene::new(Gpu3D::with_context(&ctx).unwrap(), &g.land, g.models()).unwrap());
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
        // `NG_FIGHT`: the wolf out in the meadow, crouching to spring at the
        // figure (`NG_WREN`: at Wren by the fire instead).
        if std::env::var("NG_FIGHT").is_ok() {
            g.deed(Deed::Hunt);
            put(&mut g, WOLF_DEN + Vec2::new(4.0, -1.0));
            for _ in 0..60 * 20 {
                let w = g.wolf.as_ref().unwrap();
                if w.doing() == WolfDo::Crouch && w.time() > 0.3 {
                    break;
                }
                let d = wolf_at(&g) - g.figure.pos;
                g.advance(1.0 / 60.0, Vec3::new(d.x, 0.0, d.z).normalize() * 0.02);
            }
            // `NG_END`: then the last blow lands (the wolf falls), and the
            // figure is bitten down too (both lying where they fell).
            if std::env::var("NG_END").is_ok() {
                let at = wolf_at(&g);
                let w = g.wolf.as_mut().unwrap();
                w.hp = 1;
                w.struck(at, g.figure.pos);
                g.hero.hp = 1;
                g.bitten(at);
                for _ in 0..90 {
                    g.advance(1.0 / 60.0, Vec3::ZERO);
                }
            }
            g.camera.orbit.target = (wolf_at(&g) + g.figure.pos) / 2.0 + Vec3::Y * 0.5;
        }
        if std::env::var("NG_WREN").is_ok() {
            put(&mut g, RUIN + KEEPER_SPOT + Vec2::new(1.2, 0.4));
            for _ in 0..60 {
                g.advance(1.0 / 60.0, Vec3::ZERO);
            }
            // `NG_TALK`: talking with her.
            if std::env::var("NG_TALK").is_ok() {
                g.talk_to_wren();
                for _ in 0..50 {
                    g.advance(1.0 / 60.0, Vec3::ZERO);
                }
            }
            let wren = g.sim.world.get::<Transform>(g.keeper.entity).unwrap().translation;
            g.camera.orbit.target = (wren + g.figure.pos) / 2.0 + Vec3::Y * 0.8;
        }
        // `NG_FACE`: look the figure in the face (`NG_FACE=wren`: Wren).
        if let Ok(who) = std::env::var("NG_FACE") {
            let at = if who == "wren" {
                g.sim.world.get::<Transform>(g.keeper.entity).unwrap().translation + Vec3::Y * 1.38
            } else {
                // (Facing +z, so `NG_YAW` 0 looks it in the face.)
                g.figure.facing = Vec3::Z;
                g.figure.pos + Vec3::Y * 1.5
            };
            g.camera.orbit.target = at;
        }
        // `NG_POST`: look at the first lantern post (`NG_POST=lit`: lit).
        if let Ok(how) = std::env::var("NG_POST") {
            if how == "lit" {
                g.lit = [1.0; 4];
            }
            let p = POSTS[0];
            g.camera.orbit.target = g.land.ground(p.x, p.y) + Vec3::Y * 1.3;
        }
        // `NG_WOLF_CLIP=c:t`: the wolf in clip c, t seconds in.
        if let Ok(v) = std::env::var("NG_WOLF_CLIP") {
            let (c, t) = v.split_once(':').unwrap();
            let w = g.wolf.as_mut().unwrap();
            w.player.play(&g.wolf_model, 0, c.parse().unwrap(), Play::default().once());
            w.player.update(&g.wolf_model, t.parse().unwrap());
        }
        // `NG_WOLF`: look at the wolf itself.
        if std::env::var("NG_WOLF").is_ok() {
            g.camera.orbit.target = wolf_at(&g) + Vec3::Y * 0.3;
        }
        // `NG_SIT`: the fox sat (0..1).
        if let Ok(v) = std::env::var("NG_SIT") {
            g.fox.sit = v.parse().unwrap();
        }
        // `NG_FOX`: look at the fox itself.
        if std::env::var("NG_FOX").is_ok() {
            g.camera.orbit.target = g.sim.world.get::<Transform>(g.fox.entity).unwrap().translation + Vec3::Y * 0.3;
        }
        g.camera.orbit.yaw = env("NG_YAW", 2.3);
        g.camera.orbit.pitch = env("NG_PITCH", -0.15);
        g.camera.orbit.distance = env("NG_DIST", 2.2);
        g.camera.clear = f32::INFINITY;
        g.lift = 0.0;
        g.trail = false;
        g.paused = true;
        if let Ok(v) = std::env::var("NG_SEP") {
            g.style.separation = v.parse().unwrap();
        }
        let view = Rect::new(0, 0, 160, 50);
        // `NG_BLEND=n`: from the follow view into `NG_VIEW`, shot after n
        // frames of the blend (48 frames = all of it).
        let frames = match std::env::var("NG_BLEND") {
            Ok(n) => {
                let _ = g.render(&mut Grid::new(view.w, view.h), view, (1480, 900));
                g.blend.start(g.drawn.unwrap());
                n.parse().unwrap()
            }
            Err(_) => 20,
        };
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
        for _ in 0..frames {
            g.t += 1.0 / 60.0;
            let _ = g.render(&mut Grid::new(view.w, view.h), view, (1480, 900));
        }
        let sc = g.scene.as_ref().unwrap();
        sc.r.wait();
        let img = aengine::render::gpu::read_texture(&ctx.device, &ctx.queue, sc.r.layer_texture().unwrap()).unwrap();
        img.save_png(&format!("{dir}/ng_shot.png")).unwrap();
    }

    /// Frame time headless at 1080p, at full resolution, every lantern lit:
    /// `fire` circles the ruin's fire up close (letters fill the screen),
    /// `iso` the isometric view over the garden (`AE_BENCH_ONLY` picks one):
    /// `cargo test --release --example night_garden frame_time -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn frame_time() {
        let only = std::env::var("AE_BENCH_ONLY").unwrap_or_default();
        for name in ["fire", "iso"] {
            if !only.is_empty() && !name.contains(only.as_str()) {
                continue;
            }
            let ctx = match aengine::render::gpu::headless_context() {
                Ok(c) => c,
                Err(e) => return eprintln!("skipping Lanterns benchmark: {e}"),
            };
            eprintln!("on {}", ctx.adapter);
            let mut g = Garden::new();
            g.scene = Some(Scene::new(Gpu3D::with_context(&ctx).unwrap(), &g.land, g.models()).unwrap());
            for _ in 0..30 {
                g.advance(1.0 / 60.0, Vec3::ZERO);
            }
            (g.lit, g.scale, g.paused, g.lift, g.trail) = ([1.0; 4], Some(0), true, 0.0, false);
            let fire = g.land.ground(RUIN.x, RUIN.y);
            g.camera.orbit.target = fire + Vec3::Y * 0.6;
            g.camera.orbit.pitch = -0.2;
            g.camera.clear = f32::INFINITY;
            if name == "iso" {
                g.view = View::Isometric;
                g.iso.goal_height = 14.0;
                g.iso.track(g.figure.pos);
                g.iso.snap();
            }
            let view = Rect::new(0, 0, 240, 68);
            let frames = 300;
            let mut start = std::time::Instant::now();
            aengine::profile::set_enabled(true);
            for f in 0..frames + 10 {
                if f == 10 {
                    g.scene.as_ref().unwrap().r.wait();
                    g.scene.as_mut().unwrap().r.flush_timings();
                    aengine::profile::clear();
                    start = std::time::Instant::now();
                }
                aengine::profile::frame();
                g.t += 1.0 / 60.0;
                // Round the fire, in close and back out.
                g.camera.orbit.yaw = f as f32 * 0.02;
                g.camera.orbit.distance = 4.0 + 2.0 * (f as f32 * 0.03).sin();
                let _ = g.render(&mut Grid::new(view.w, view.h), view, (1920, 1080));
                if f == frames + 9 {
                    eprintln!("  last frame: {:?}", g.scene.as_ref().unwrap().r.stats);
                }
            }
            g.scene.as_ref().unwrap().r.wait();
            let ms = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
            g.scene.as_mut().unwrap().r.flush_timings();
            aengine::profile::frame();
            let report = aengine::profile::report(frames + 1);
            aengine::profile::set_enabled(false);
            eprintln!("{name:<5} {ms:5.1} ms ({:3.0} fps)\n  {}", 1000.0 / ms, report.gpu_line());
        }
    }

    /// Letters in motion: how much of the picture changes from frame to
    /// frame in letters, against the painted look in the same motion (what
    /// the motion itself changes): standing, a slow pan, walking with the
    /// follow camera. `cargo test --release --example night_garden
    /// letters_in_motion -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn letters_in_motion() {
        let ctx = aengine::render::gpu::headless_context().unwrap();
        type Step = fn(&mut Garden, usize) -> Vec3;
        let runs: [(&str, Step); 3] = [
            ("standing", |_, _| Vec3::ZERO),
            ("slow pan", |g, _| {
                g.camera.orbit.yaw += 0.15 / 60.0;
                Vec3::ZERO
            }),
            ("walking", |_, _| Vec3::new(-1.0, 0.0, 0.3).normalize()),
        ];
        for (name, step) in runs {
            let mut churn = [0.0f32; 2];
            for (k, letters) in [true, false].into_iter().enumerate() {
                let mut g = Garden::new();
                g.scene = Some(Scene::new(Gpu3D::with_context(&ctx).unwrap(), &g.land, g.models()).unwrap());
                g.letters = letters;
                let view = Rect::new(0, 0, 160, 50);
                let mut last: Option<Vec<u8>> = None;
                let (mut changed, mut frames) = (0.0, 0);
                for f in 0..70 {
                    let d = step(&mut g, f);
                    g.advance(1.0 / 60.0, d);
                    g.t += 1.0 / 60.0;
                    let _ = g.render(&mut Grid::new(view.w, view.h), view, (1480, 900));
                    if f < 30 {
                        continue;
                    }
                    let sc = g.scene.as_ref().unwrap();
                    sc.r.wait();
                    let img =
                        aengine::render::gpu::read_texture(&ctx.device, &ctx.queue, sc.r.layer_texture().unwrap())
                            .unwrap();
                    let luma: Vec<u8> = (0..img.h)
                        .flat_map(|y| (0..img.w).map(move |x| (x, y)))
                        .map(|(x, y)| {
                            let p = img.pixel(x, y);
                            ((p.r as u32 * 2 + p.g as u32 * 5 + p.b as u32) / 8) as u8
                        })
                        .collect();
                    if let Some(l) = &last {
                        let n = l.iter().zip(&luma).filter(|(a, b)| a.abs_diff(**b) > 16).count();
                        changed += n as f32 / luma.len() as f32;
                        frames += 1;
                    }
                    last = Some(luma);
                }
                churn[k] = changed / frames as f32 * 100.0;
            }
            eprintln!("{name:<9} letters {:5.2}% · painted {:5.2}% of pixels change a frame", churn[0], churn[1]);
        }
    }
}
