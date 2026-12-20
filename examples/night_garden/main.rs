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

mod controls;
mod folk;
mod fox;
mod garden;
mod land;
mod render;
mod screens;
mod sound;
#[cfg(test)]
mod tests;
mod title;
mod wolf;

use controls::*;
use folk::*;
use fox::*;
use land::*;
use render::*;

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
