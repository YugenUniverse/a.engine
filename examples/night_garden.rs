//! The M4 style test: a night hill in glyphs. A meadow of wind-swept
//! stroke grass climbs to high ground where a ring of mossy stone pillars
//! stands around a fire; a glyph moon hangs behind the ruin. A stand-in
//! figure carrying a lantern walks the trail up and around the fire, and
//! a follow camera glides after it, opening on the whole valley and
//! zooming in close.
//!
//!     cargo run --release --example night_garden
//!
//! Arrows / WASD: walk (relative to the camera; the figure walks its trail
//! by itself after a few idle seconds, or press o) · mouse: drag to orbit,
//! wheel to zoom · 1 / 2 / 3: wide / mid / close shot · c: cinematic (the
//! shot changes by itself) · g: grass · b: bloom · f: fog · r: resolution
//! (auto by default: fewer pixels where the scene gets heavy, like close to
//! the ruin, to hold 60 fps; or fixed 100 / 75 / 50%)
//! · space: pause · q: quit.
//!
//! Needs the GPU window (the picture goes straight to the screen); in a
//! terminal it says so and quits.

use std::f32::consts::{PI, TAU};

use aengine::gpu3d::{Bloom, DynamicScale};
use aengine::gpu3d::{
    FieldLayers, FieldPush, GlyphSprite, Gpu3D, GrassLayer, GroundField, MeshId, SpriteBatch, SpriteStyle, Wind,
};
use aengine::prelude::*;
use aengine::raster::glam::{Mat4, Vec2, Vec3, Vec4};
use aengine::raster::{
    Fog, Follow, GlyphMapping, GlyphSetId, Heightmap, Light, Material, Mesh, Orbit, Shadow, SurfaceGlyphs, Texture,
    TextureId,
};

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
const WALK_SPEED: f32 = 1.5;
/// Seconds without input before the figure walks its trail again.
const IDLE: f32 = 4.0;
/// The trail (xz): up from the meadow, in through the gap, round the fire,
/// out and back down.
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

/// Small deterministic random numbers (no extra dependency).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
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

fn moss_texture() -> Texture {
    Texture::from_fn(128, 128, |x, y| {
        let (fx, fy) = (x as f32, y as f32);
        let n = ((fx * 0.11).sin() * (fy * 0.07).cos() + (fx * 0.05 + fy * 0.09).sin()) * 0.5;
        // Moss creeps up from the bottom of the texture (v = 1 at the base).
        let base = fy / 128.0;
        if n + base * 0.9 > 0.75 { Vec4::new(0.32, 0.62, 0.25, 1.0) } else { Vec4::new(0.6, 0.58, 0.55, 1.0) }
    })
}

/// The stand-in figure: walks where it's told, turning smoothly, its
/// limbs swinging with the distance covered.
struct Figure {
    pos: Vec3,
    /// Which way it faces (unit, horizontal).
    facing: Vec3,
    /// How fast it walks now (eases toward the goal speed).
    speed: f32,
    /// Gait phase (radians, advances with distance).
    phase: f32,
    /// Next trail point when walking by itself.
    next: usize,
}

impl Figure {
    /// Walk toward `dir` (horizontal, length 0..1) for `dt` seconds on `ground`.
    fn walk(&mut self, dir: Vec3, dt: f32, ground: &Heightmap) {
        let want = dir.length().min(1.0) * WALK_SPEED;
        self.speed += (want - self.speed) * (1.0 - (-dt * 6.0).exp());
        if dir.length_squared() > 1e-6 {
            let d = dir.normalize();
            // Turn toward it (quickly, but not in one frame).
            let k = 1.0 - (-dt * 8.0).exp();
            self.facing = (self.facing + (d - self.facing) * k).normalize_or(d);
        }
        let step = self.facing * self.speed * dt;
        self.pos = ground.ground(self.pos.x + step.x, self.pos.z + step.z);
        self.phase = (self.phase + self.speed * dt * 5.5) % TAU;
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

    /// The body's frame: at its feet, local +Z along its facing.
    fn frame(&self) -> Mat4 {
        let bob = (self.phase * 2.0).sin().abs() * 0.025 * (self.speed / WALK_SPEED);
        Mat4::from_translation(self.pos + Vec3::Y * bob) * Mat4::from_rotation_y(self.facing.x.atan2(self.facing.z))
    }

    /// Model matrices of its parts (unit cube / sphere meshes): torso,
    /// head, legs, arms; and where the lantern hangs (world).
    fn parts(&self) -> ([Mat4; 6], Vec3) {
        let body = self.frame();
        let swing = self.phase.sin() * 0.6 * (self.speed / WALK_SPEED).min(1.0);
        // A limb hanging from `joint`, turned forward by `angle`.
        let limb = |joint: Vec3, angle: f32, len: f32, w: f32| {
            body * Mat4::from_translation(joint)
                * Mat4::from_rotation_x(-angle)
                * Mat4::from_translation(Vec3::new(0.0, -len / 2.0, 0.0))
                * Mat4::from_scale(Vec3::new(w, len, w))
        };
        let torso = body * Mat4::from_translation(Vec3::Y * 0.76) * Mat4::from_scale(Vec3::new(0.36, 0.48, 0.22));
        let head = body * Mat4::from_translation(Vec3::Y * 1.12) * Mat4::from_scale(Vec3::splat(0.14));
        let legs = [
            limb(Vec3::new(0.09, 0.53, 0.0), swing, 0.53, 0.13),
            limb(Vec3::new(-0.09, 0.53, 0.0), -swing, 0.53, 0.13),
        ];
        // The left arm swings against the left leg; the right one holds the
        // lantern a little forward and swings less.
        let lantern_arm = 0.35 + swing * 0.2;
        let arms = [
            limb(Vec3::new(0.24, 0.97, 0.0), -swing * 0.8, 0.44, 0.1),
            limb(Vec3::new(-0.24, 0.97, 0.0), lantern_arm, 0.44, 0.1),
        ];
        let hand = body
            * Mat4::from_translation(Vec3::new(-0.24, 0.97, 0.0))
            * Mat4::from_rotation_x(-lantern_arm)
            * Vec4::new(0.0, -0.44, 0.0, 1.0);
        ([torso, head, legs[0], legs[1], arms[0], arms[1]], hand.truncate() - Vec3::Y * 0.12)
    }
}

struct Scene {
    r: Gpu3D,
    ground: MeshId,
    pillar: MeshId,
    floor: MeshId,
    cube: MeshId,
    ball: MeshId,
    grass: SpriteBatch,
    flowers: SpriteBatch,
    grass_set: GlyphSetId,
    flower_set: GlyphSetId,
    spark_set: GlyphSetId,
    ramp: GlyphSetId,
    stone: GlyphSetId,
    soil: GlyphSetId,
    cloth: GlyphSetId,
    moss: TextureId,
}

struct Garden {
    scene: Option<Scene>,
    error: Option<String>,
    land: Heightmap,
    camera: Follow,
    figure: Figure,
    drag: Option<Point>,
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
    t: f32,
}

impl Scene {
    fn new(mut r: Gpu3D, land: &Heightmap) -> Result<Self, String> {
        let grass_set = r.add_glyph_set_ordered("\\|/(|)`!'", 0.4)?;
        let flower_set = r.add_glyph_set_ordered("*.o+", 1.0)?;
        let spark_set = r.add_glyph_set_ordered("*'.^,", 1.2)?;
        let ramp = r.add_glyph_set_weighted(" .:-=+*#%@", 1.5)?;
        let stone = r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8bdpqNDO0", 1.5)?;
        let soil = r.add_glyph_set_weighted(" .,'`:;", 1.0)?;
        let cloth = r.add_glyph_set_weighted(" .:-=+xX#", 1.3)?;
        let moss = r.add_texture(&moss_texture());
        r.set_terrain(Some(land));

        let mut rng = Rng(11);
        let mut grass = Vec::with_capacity(GRASS);
        let mut flowers = Vec::new();
        while grass.len() < GRASS {
            let xz = Vec2::new(rng.range(-16.0, 16.0), rng.range(-19.0, 13.0));
            // The hilltop inside the ring is paved; the trail is worn bare
            // (thinning toward its edges).
            if xz.distance(RUIN) < RING + 0.6 || trail_distance(xz) < 0.25 + rng.next() * 0.35 {
                continue;
            }
            // Fewer, shorter blades up on the windy high ground.
            let up = land.height_at(xz.x, xz.y) / HILL;
            if rng.next() < up * 0.35 {
                continue;
            }
            let shade = rng.range(0.5, 1.25);
            let dry = (rng.next() - 0.8 + up * 0.15).max(0.0) * 1.5;
            let green = (Vec3::new(0.14, 0.42, 0.13) * shade + Vec3::new(0.25, 0.12, 0.0) * dry).min(Vec3::ONE);
            let pos = land.ground(xz.x, xz.y);
            grass.push(GlyphSprite {
                pos,
                size: rng.range(0.14, 0.32) * (1.0 - up * 0.3),
                color: green,
                phase: rng.next(),
                glyph: (rng.next() * 3.0) as u32,
            });
            if rng.next() < 0.02 * (1.0 - up) {
                let c = if rng.next() < 0.7 { Vec3::new(0.95, 0.95, 0.9) } else { Vec3::new(0.75, 0.65, 1.0) };
                flowers.push(GlyphSprite {
                    pos: pos + Vec3::new(0.03, 0.0, 0.0),
                    size: rng.range(0.07, 0.11),
                    color: c,
                    phase: rng.next(),
                    glyph: (rng.next() * 4.0) as u32,
                });
            }
        }
        Ok(Self {
            ground: r.upload(&land.mesh(240)),
            pillar: r.upload(&Mesh::cylinder(0.42, 1.0, 24)),
            floor: r.upload(&Mesh::cylinder(RING + 0.5, 0.16, 64)),
            cube: r.upload(&Mesh::cube(1.0)),
            ball: r.upload(&Mesh::sphere(1.0, 32, 20)),
            grass: r.upload_sprites(&grass),
            flowers: r.upload_sprites(&flowers),
            r,
            grass_set,
            flower_set,
            spark_set,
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
        Self {
            scene: None,
            error: None,
            figure: Figure {
                pos: start,
                facing: Vec3::new(0.3, 0.0, -1.0).normalize(),
                speed: 0.0,
                phase: 0.0,
                next: 1,
            },
            land,
            camera,
            drag: None,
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
            t: 0.0,
        }
    }

    /// Move the world on by `dt`: the figure walks `dir` (or its trail
    /// when idle), the camera follows.
    fn advance(&mut self, dt: f32, mut dir: Vec3) {
        if dir.length_squared() > 0.0 {
            self.idle = 0.0;
            dir = dir.normalize();
        } else {
            self.idle += dt;
        }
        let auto = self.idle >= IDLE;
        if auto {
            dir = self.figure.autopilot();
        }
        self.figure.walk(dir, dt, &self.land);

        if self.cinematic && self.t - self.shot_t > 9.0 {
            self.set_shot((self.shot + 1) % SHOTS.len());
        }
        // On its own the camera swings behind the figure as it walks; by
        // hand (keys or drag) it stays where it's put.
        let moving = (self.figure.speed > 0.2).then_some(self.figure.facing);
        self.camera.turn = if auto && self.drag.is_none() { 0.25 } else { 0.0 };
        self.camera.track(self.figure.pos, moving);
        self.camera.update(dt);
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

impl Game for Garden {
    fn update(&mut self, ctx: &mut Ctx) {
        if self.scene.is_none() && self.error.is_none() {
            match ctx.gpu().map(Gpu3D::with_context) {
                Some(Ok(r)) => match Scene::new(r, &self.land) {
                    Ok(s) => self.scene = Some(s),
                    Err(e) => self.error = Some(e),
                },
                Some(Err(e)) => self.error = Some(e),
                None => self.error = Some("night_garden needs the GPU window (run without --term)".into()),
            }
        }
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        for (k, shot) in [('1', 0), ('2', 1), ('3', 2)] {
            if ctx.pressed(Key::Char(k)) {
                self.cinematic = false;
                self.camera.zoom_lag = 1.2;
                self.set_shot(shot);
            }
        }
        if ctx.pressed(Key::Char('c')) {
            self.cinematic = !self.cinematic;
            self.camera.zoom_lag = 2.5;
            self.set_shot(0);
        }
        if ctx.pressed(Key::Char('o')) {
            self.idle = IDLE;
        }
        if ctx.pressed(Key::Char('g')) {
            self.grass_on = !self.grass_on;
        }
        if ctx.pressed(Key::Char('b')) {
            self.bloom = !self.bloom;
        }
        if ctx.pressed(Key::Char('f')) {
            self.fog = !self.fog;
        }
        if ctx.pressed(Key::Char('r')) {
            self.scale = match self.scale {
                None => Some(0),
                Some(i) if i + 1 < SCALES.len() => Some(i + 1),
                Some(_) => None,
            };
        }
        if ctx.pressed(Key::Char(' ')) {
            self.paused = !self.paused;
        }
        for e in ctx.events() {
            let Event::Mouse(m) = e else { continue };
            match m.kind {
                MouseKind::Down(MouseButton::Left) => self.drag = Some(m.pos),
                MouseKind::Drag(MouseButton::Left) => {
                    if let Some(last) = self.drag {
                        let d = m.pos - last;
                        self.camera.orbit.rotate(d.x as f32 * 0.03, -d.y as f32 * 0.05);
                    }
                    self.drag = Some(m.pos);
                }
                MouseKind::Up(_) => self.drag = None,
                MouseKind::ScrollUp => {
                    self.camera.zoom_lag = 0.3;
                    self.camera.zoom_by(1.15);
                }
                MouseKind::ScrollDown => {
                    self.camera.zoom_lag = 0.3;
                    self.camera.zoom_by(1.0 / 1.15);
                }
                _ => {}
            }
        }
        self.camera.orbit.pitch = self.camera.orbit.pitch.clamp(-1.35, -0.02);
        // Frames still render while paused (the camera moves): keep tuning.
        self.auto.update(ctx.dt());
        if self.paused {
            return;
        }
        let dt = ctx.dt().min(0.1);
        self.t += dt;

        // Walk keys move relative to where the camera looks.
        let key = |c: char, k: Key| ctx.down(Key::Char(c)) || ctx.down(k);
        let (fw, rt) = (
            key('w', Key::Up) as i32 - key('s', Key::Down) as i32,
            key('d', Key::Right) as i32 - key('a', Key::Left) as i32,
        );
        let yaw = self.camera.orbit.yaw;
        let ahead = Vec3::new(yaw.sin(), 0.0, -yaw.cos());
        let right = Vec3::new(yaw.cos(), 0.0, yaw.sin());
        self.advance(dt, ahead * fw as f32 + right * rt as f32);
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        s.fill(s.rect(), Cell::TRANSPARENT);
        if let Some(e) = &self.error {
            s.print(pt(2, 1), e, Rgba::WHITE, rgb(120, 20, 20));
            return;
        }
        let Some(px) = ctx.layer_px() else { return };
        let Some(layer) = self.render(s.rect(), px) else { return };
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
            " night garden · [#fff]{}[/] fps · resolution [#8cf]{resolution}[/] · shot [#8cf]{}[/] · walking [#8cf]{walk}[/] · \
             {}k glyph sprites · {} lights",
            ctx.fps().round(),
            ["wide", "mid", "close"][self.shot],
            sc.r.stats.sprites / 1000,
            sc.r.stats.point_lights,
        );
        let keys = format!(
            " [#fff]arrows/wasd[/] walk · [#fff]o[/] trail · [#fff]1 2 3[/] shot · [#fff]c[/] cinematic [#8cf]{}[/] · \
             [#fff]drag[/] orbit · [#fff]wheel[/] zoom · [#fff]r[/] resolution · [#fff]g[/] grass [#8cf]{}[/] · \
             [#fff]b[/] bloom [#8cf]{}[/] · [#fff]f[/] fog [#8cf]{}[/] · [#fff]space[/] pause · [#fff]q[/] quit ",
            on(self.cinematic),
            on(self.grass_on),
            on(self.bloom),
            on(self.fog),
        );
        let bar = Rect::new(0, 0, s.width(), 2);
        s.fill(bar, Cell::new(' ', Rgba::WHITE, Rgba::new(0, 0, 0, 160)));
        s.print_markup(pt(1, 0), &status, rgb(170, 180, 200), Rgba::TRANSPARENT);
        s.print_markup(pt(1, 1), &keys, rgb(140, 150, 170), Rgba::TRANSPARENT);
    }
}

impl Garden {
    /// The 3D scene into a window layer of `px` pixels covering `view`.
    fn render(&mut self, view: Rect, px: (u32, u32)) -> Option<aengine::gpu3d::Layer> {
        let sc = self.scene.as_mut()?;
        let t = self.t;
        let r = &mut sc.r;
        self.camera.apply(&mut r.camera);
        // Raised to see over the ground (looking at the same point).
        let target = self.camera.orbit.target;
        let floor = self.land.height_at(r.camera.position.x, r.camera.position.z) + 0.3;
        r.camera.position.y = (r.camera.position.y + self.lift).max(floor);
        r.camera.look_at(target);
        let dist = self.camera.orbit.distance;
        r.render_scale = match self.scale {
            None => self.auto.scale(),
            Some(i) => SCALES[i],
        };
        r.fit_pixels(view, px);
        r.time = t;
        r.winds = vec![Wind { strength: 0.3, ..Wind::default() }];
        r.bloom = self.bloom.then_some(Bloom { threshold: 0.55, radius: 0.045, strength: 2.2 });
        // Fog and shadows widen with the shot.
        r.fog = self.fog.then_some(Fog {
            color: Vec3::new(0.03, 0.04, 0.09),
            density: 0.03,
            start: (dist * 0.7).max(10.0),
        });
        let me = self.figure.pos;
        r.shadow =
            Some(Shadow { center: me, radius: (dist * 0.7).clamp(9.0, 26.0), resolution: 1024, ..Shadow::default() });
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
        let (parts, lantern) = self.figure.parts();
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
                glyphs: Some(sg(sc.soil, 0.12).jitter(1.5).colors(Vec3::splat(1.3), Vec3::splat(0.35))),
                ..Material::color(Vec3::new(0.16, 0.26, 0.12))
            },
        );

        // The ruin: a paved floor, a ring of mossy pillars (some broken),
        // lintels across the tallest, rubble.
        let top = self.land.height_at(RUIN.x, RUIN.y);
        let stone = |size: f32, jitter: f32| Material {
            texture: Some(sc.moss),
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
        let mut rng = Rng(3);
        for _ in 0..14 {
            let a = rng.range(0.0, TAU);
            let d = RING + rng.range(-0.6, 1.6);
            let p = RUIN + Vec2::new(a.cos(), a.sin()) * d;
            let size = rng.range(0.15, 0.45);
            if trail_distance(p) < 0.6 {
                continue;
            }
            let m = Mat4::from_translation(self.land.ground(p.x, p.y) + Vec3::Y * size * 0.3)
                * Mat4::from_rotation_y(rng.range(0.0, TAU))
                * Mat4::from_rotation_x(rng.range(-0.3, 0.3))
                * Mat4::from_scale(Vec3::new(size * 1.4, size, size));
            r.draw(sc.cube, m, &Material { glyphs: Some(sg(sc.stone, 0.04).jitter(3.0)), ..stone(0.04, 3.0) });
        }
        // Stones ringing the fire.
        for i in 0..8 {
            let a = i as f32 / 8.0 * TAU;
            let p = fire + Vec3::new(a.cos(), 0.0, a.sin()) * 0.6;
            let m = Mat4::from_translation(p) * Mat4::from_rotation_y(a * 1.7) * Mat4::from_scale(Vec3::splat(0.24));
            r.draw(
                sc.cube,
                m,
                &Material {
                    specular: 0.0,
                    glyphs: Some(sg(sc.stone, 0.04).jitter(3.0)),
                    ..Material::color(Vec3::splat(0.55))
                },
            );
        }

        // The moon, far away, glowing a little, beyond the fog.
        let moon = r.camera.position - moon_dir * 110.0;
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

        // The figure: cloth and skin in fine glyphs, a lantern in hand.
        // A faint glow of its own, so it reads against the moonlit sky.
        let cloth = |color: Vec3| Material {
            specular: 0.1,
            emissive: color * 0.15,
            glyphs: Some(sg(sc.cloth, 0.045).colors(Vec3::splat(1.4), Vec3::splat(0.4))),
            ..Material::color(color)
        };
        let coat = cloth(Vec3::new(0.5, 0.2, 0.13));
        let dark = cloth(Vec3::new(0.22, 0.2, 0.18));
        let skin = Material {
            glyphs: Some(sg(sc.ramp, 0.035).mapping(GlyphMapping::Surface)),
            ..cloth(Vec3::new(0.85, 0.72, 0.6))
        };
        let [torso, head, leg_l, leg_r, arm_l, arm_r] = parts;
        r.draw(sc.cube, torso, &coat);
        r.draw(sc.ball, head, &skin);
        r.draw(sc.cube, leg_l, &dark);
        r.draw(sc.cube, leg_r, &dark);
        r.draw(sc.cube, arm_l, &coat);
        r.draw(sc.cube, arm_r, &coat);
        let lamp = Mat4::from_translation(lantern) * Mat4::from_scale(Vec3::splat(0.09));
        r.draw(sc.cube, lamp, &Material { unlit: true, ..Material::color(Vec3::new(1.8, 1.2, 0.5)) });

        if self.grass_on {
            // Far grass fades into the ground's green; the fade moves out
            // with the shot so wide views still show the meadow near the
            // figure.
            let near = (dist * 0.8).max(7.0);
            let fade = Some((near, near + 10.0));
            let grass = SpriteStyle { fade, ..SpriteStyle::grass(sc.grass_set, 3) };
            r.draw_sprite_batch(sc.grass, &grass);
            let flowers = SpriteStyle { wind: 0.7, fade, field: true, ..SpriteStyle::new(sc.flower_set) };
            r.draw_sprite_batch(sc.flowers, &flowers);
        }

        // The fire: dense flame glyphs at the base, embers rising and
        // drifting, cooling from yellow to red.
        let mut sparks = Vec::new();
        for i in 0..110 {
            let seed = (i as f32 * 0.6180339).fract();
            let life = (t * (0.35 + seed * 0.4) + seed * 7.0).fract();
            let drift = r.wind_at(fire, seed) * life * 2.0;
            let swirl = Vec3::new((t * 3.0 + seed * 40.0).sin(), 0.0, (t * 2.3 + seed * 31.0).cos()) * 0.14 * life;
            let pos = fire
                + Vec3::new((seed - 0.5) * 0.4, 0.1 + life * 2.2, ((seed * 7.0).fract() - 0.5) * 0.4)
                + drift
                + swirl;
            let heat = 1.0 - life;
            let color = Vec3::new(2.6, 1.0 + 1.2 * heat, 0.25 * heat) * (0.4 + heat);
            sparks.push(GlyphSprite { pos, size: 0.07 + 0.05 * heat, color, phase: seed, glyph: i as u32 });
        }
        for i in 0..40 {
            let seed = (i as f32 * 0.7548776).fract();
            let life = (t * 1.6 + seed * 5.0).fract();
            let a = seed * TAU;
            let pos = fire + Vec3::new(a.cos() * 0.22 * (1.0 - life), life * 0.65, a.sin() * 0.22 * (1.0 - life));
            let color = Vec3::new(3.0, 1.4 + (1.0 - life), 0.3) * (1.0 - life * 0.6);
            sparks.push(GlyphSprite { pos, size: 0.22 * (1.0 - life * 0.6), color, phase: seed, glyph: 3 });
        }
        // The lantern's flame.
        sparks.push(GlyphSprite {
            glyph: 0,
            ..GlyphSprite::new(lantern - Vec3::Y * 0.02, 0.08, Vec3::new(2.5, 1.6, 0.6))
        });
        // The hottest embers light the stones around them a little.
        for e in sparks.iter().take(110).step_by(8) {
            let heat = (e.color.y - 1.0).max(0.0) / 1.2;
            r.lights.push(Light::Point { pos: e.pos, color: Vec3::new(1.0, 0.45, 0.12) * heat, range: 1.3 });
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

        Some(r.render_layer())
    }
}

fn main() -> std::io::Result<()> {
    let config =
        Config {
            title: "a.engine · night garden".into(), cols: 160, rows: 50, fit_window: true, ..Default::default()
        };
    aengine::run(config, Garden::new())
}
