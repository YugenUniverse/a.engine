//! A night meadow in glyphs (M4 style test, first part): wind-swept stroke
//! grass with flowers, a mossy stone pillar in surface glyphs, two fires
//! with rising embers and warm glow, fireflies that each light the grass
//! around them (clustered point lights), a glyph moon and fog. The grass
//! and ground read a ground field: the grass sways as one fluid-like layer,
//! and a wandering `@` with a lantern tramples a trail through it. A pond
//! on the same field ripples where stones and water bugs land, and swells
//! roll along with each wind.
//!
//!     cargo run --release --example meadow
//!
//! Mouse: drag to orbit, wheel to zoom (from the whole field down to single
//! glyphs). w: wind (calm / breeze / gale) · x: a second, crossing wind ·
//! g: grass on/off · k: sprite budget (40k / 20k / 80k blades and flowers a frame, or
//! off: all the level of detail keeps) · l: firefly and ember lights on/off · e: shockwave from
//! the walker · p: throw a stone into the pond · r: render scale (auto by
//! default: fewer pixels when frames run slow, to hold 60 fps; or fixed
//! 100 / 75 / 50% of the window pixels) · h: the ground under the grass:
//! auto (automatic resolution lowers it to half first), full or half
//! resolution · b: bloom · f: fog · space:
//! pause · q: quit.
//!
//! Needs the GPU window (the picture goes straight to the screen); in a
//! terminal it says so and quits.

use aengine::gpu3d::{
    Bloom, Budgeted, DynamicScale, Facing, FieldLayers, FieldPush, GlyphSprite, Gpu3D, GrassLayer, GroundField, MeshId,
    SpriteBudget, SpriteField, SpriteLod, SpriteStyle, WaterLayer, Wind, cover_texture,
};
use aengine::prelude::*;
use aengine::raster::glam::{Mat4, Vec2, Vec3};
use aengine::raster::{
    FieldSurface, Fog, GlyphMapping, GlyphSetId, Light, Material, Mesh, Orbit, Shadow, SurfaceGlyphs, Texture,
    TextureId, Vertex,
};

const GRASS: usize = 90_000;
const FIELD: f32 = 14.0;
/// The bare ground's color (under the grass it takes the grass's).
const GROUND: Vec3 = Vec3::new(0.16, 0.26, 0.12);
/// The campfire, and a bonfire on the far shore of the pond (its light
/// falls across the water toward the camera, where water mirrors it).
const FIRES: [Vec3; 2] = [Vec3::new(-1.6, 0.0, 1.2), Vec3::new(-9.2, 0.0, -4.7)];
const PILLAR: Vec3 = Vec3::new(2.2, 0.0, -1.5);
const POND: Vec3 = Vec3::new(-7.6, 0.0, -2.0);
/// Seconds a thrown stone is in the air.
const FLIGHT: f32 = 0.9;
const POND_RADIUS: f32 = 2.4;
const FIREFLIES: usize = 140;
const SCALES: [f32; 3] = [1.0, 0.75, 0.5];
/// Grass blades sent a frame (`k` cycles; None: every blade the level of
/// detail keeps, however many that is).
const BUDGETS: [Option<u32>; 4] = [Some(40_000), Some(20_000), Some(80_000), None];
/// The grass's own level of detail: every blade within 7 m, then thinning
/// with the square of the distance (even blades per screen pixel), out to
/// the field's far side (40 m: no line where the blades stop). The budget
/// scales the share it keeps, so the far blades cost no more in all.
const GRASS_LOD: SpriteLod = SpriteLod { full: 7.0, far: 40.0, widen: 2.0 };
/// Flowers: all within 7 m, none past 30 m, barely wider when thinned
/// (a widened speck reads as a blot). In the grass's budget at weight 1.5:
/// pale specks carry the field's look, so they thin later than blades.
const FLOWER_LOD: SpriteLod = SpriteLod { full: 7.0, far: 30.0, widen: 1.2 };

/// A stone the walker throws into the pond.
struct Stone {
    from: Vec3,
    to: Vec2,
    t0: f32,
}

struct Scene {
    r: Gpu3D,
    ground: MeshId,
    pond: MeshId,
    water: GlyphSetId,
    pillar: MeshId,
    /// Stones of a few shapes (`Mesh::rock`).
    stones: Vec<MeshId>,
    moon: MeshId,
    grass: SpriteField,
    flowers: SpriteField,
    ground_cover: TextureId,
    grass_set: GlyphSetId,
    flower_set: GlyphSetId,
    spark_set: GlyphSetId,
    walker_set: GlyphSetId,
    /// `o` for stones, then droplets.
    throw_set: GlyphSetId,
    ramp: GlyphSetId,
    stone: GlyphSetId,
    soil: GlyphSetId,
    moss: TextureId,
}

struct Meadow {
    /// Solids as letters, one per cell (the converter picks them by
    /// shape and light), strokes and particles free behind them
    /// (`y`: the painted look instead).
    letters: bool,
    /// Letters across each grid cell when `letters` is on (1 or 2).
    fine: u32,
    style: aengine::raster::Style,
    scene: Option<Scene>,
    error: Option<String>,
    orbit: Orbit,
    drag: Option<Point>,
    wind: usize,
    grass_on: bool,
    small_lights: bool,
    /// Index into BUDGETS.
    budget: usize,
    grass_budget: SpriteBudget,
    /// Blades the last frame sent.
    grass_sent: usize,
    /// The last frame's seconds (the budget eases by it).
    dt: f32,
    /// Index into SCALES; None: automatic.
    scale: Option<usize>,
    auto: DynamicScale,
    bloom: bool,
    fog: bool,
    paused: bool,
    /// When the last shockwave started.
    blast: Option<f32>,
    crosswind: bool,
    /// The ground shaded at this share of the resolution (`h`: auto, then
    /// 100% or 50%); auto follows the automatic resolution, which lowers
    /// the ground first.
    painted_scale: Option<f32>,
    /// Stones in the air or just landed.
    stones: Vec<Stone>,
    rng: Rng,
    t: f32,
}

/// The pillar's skin, once around it: courses of stone blocks (about
/// 0.3 m high, 0.6 m long), each block its own shade with dark joints,
/// and moss creeping up from the base (v = 1) in tongues.
fn moss_texture() -> Texture {
    let blocks = aengine::raster::texgen::bricks(128, 4, 11);
    let (w, h) = (512, 384);
    Texture::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let stone = blocks.sample(Vec2::new(u * 4.0, v * 3.0)).truncate() * Vec3::new(0.66, 0.64, 0.6);
        let (fx, fy) = (x as f32, y as f32);
        let n = ((fx * 0.045).sin() * (fy * 0.06).cos() + (fx * 0.021 + fy * 0.033).sin()) * 0.5;
        let m = (n + v * 1.1 - 0.7).clamp(0.0, 0.25) * 4.0;
        let moss = Vec3::new(0.2, 0.5, 0.3) * (0.6 + 0.8 * stone.x);
        stone.lerp(moss, m).extend(1.0)
    })
}

impl Scene {
    fn new(mut r: Gpu3D) -> Result<Self, String> {
        // Hairline blades (eroded strokes), as the reference's grass.
        let grass_set = r.add_glyph_set_ordered("\\|/", -1.5)?;
        let flower_set = r.add_glyph_set_ordered("*.o+", 1.0)?;
        let spark_set = r.add_glyph_set_ordered("*'.^,", 1.2)?;
        let walker_set = r.add_glyph_set_ordered("@", 1.6)?;
        let throw_set = r.add_glyph_set_ordered("o'.,", 1.3)?;
        let ramp = r.add_glyph_set_weighted(" .:-=+*#%@", 1.5)?;
        let stone = r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8bdpqNDO0", 1.5)?;
        let soil = r.add_glyph_set_weighted(" .,'`:;", 1.0)?;
        let water = r.add_glyph_set_weighted(" .-~=", 1.4)?;
        let moss = r.add_texture(&moss_texture());

        let mut rng = Rng::new(7);
        let mut grass = Vec::with_capacity(GRASS);
        let mut flowers = Vec::new();
        while grass.len() < GRASS {
            let p = Vec3::new(rng.range_f32(-FIELD, FIELD), 0.0, rng.range_f32(-FIELD, FIELD));
            // Clearings around the fire and the pillar.
            if FIRES.iter().any(|f| p.distance(*f) < 1.3)
                || p.distance(PILLAR) < 1.25
                || p.distance(POND) < POND_RADIUS + 0.15
            {
                continue;
            }
            // Cool greens, deep teal to sea green, a few lighter.
            let shade = rng.range_f32(0.8, 1.8);
            let green = (Vec3::new(0.1, 0.42, 0.32).lerp(Vec3::new(0.2, 0.55, 0.36), rng.f32()) * shade).min(Vec3::ONE);
            grass.push(GlyphSprite {
                pos: p,
                size: rng.range_f32(0.14, 0.32),
                color: green,
                phase: rng.f32(),
                glyph: (rng.f32() * 3.0) as u32,
            });
            if rng.f32() < 0.02 {
                let c = if rng.f32() < 0.85 { Vec3::new(0.85, 0.88, 0.9) } else { Vec3::new(0.9, 0.8, 0.45) };
                flowers.push(GlyphSprite {
                    pos: p + Vec3::new(0.03, 0.0, 0.0),
                    size: rng.range_f32(0.09, 0.14),
                    color: c,
                    phase: rng.f32(),
                    glyph: (rng.f32() * 4.0) as u32,
                });
            }
        }
        Ok(Self {
            ground: r.upload(&ground_mesh()),
            pond: r.upload(&disc(POND_RADIUS, 48, 160)),
            water,
            pillar: r.upload(&Mesh::cylinder(0.8, 3.6, 32)),
            stones: (0..5).map(|k| r.upload(&Mesh::rock(0.17, k))).collect(),
            moon: r.upload(&Mesh::sphere(1.0, 32, 20)),
            // The ground takes the grass's color where it grows: far off,
            // past the last blades, the field still reads as grass.
            ground_cover: r.add_texture(&cover_texture(
                &grass,
                Vec2::splat(-FIELD),
                Vec2::splat(FIELD),
                (112, 112),
                GROUND,
                80.0,
            )),
            grass: r.upload_sprite_field(&grass, 2.0),
            flowers: r.upload_sprite_field(&flowers, 2.0),
            r,
            grass_set,
            flower_set,
            spark_set,
            walker_set,
            throw_set,
            ramp,
            stone,
            soil,
            moss,
        })
    }
}

impl Meadow {
    fn new() -> Self {
        Self {
            letters: true,
            fine: 2,
            style: aengine::raster::Style {
                exposure: 1.0,
                auto_exposure: Some(Default::default()),
                ..aengine::raster::Style::letters()
            },
            scene: None,
            error: None,
            orbit: Orbit {
                distance: 10.0,
                pitch: -0.55,
                yaw: 0.6,
                target: Vec3::new(-2.4, 0.6, -0.8),
                ..Orbit::default()
            },
            drag: None,
            wind: 1,
            grass_on: true,
            small_lights: true,
            budget: 0,
            grass_budget: SpriteBudget::new(40_000),
            grass_sent: 0,
            dt: 1.0 / 60.0,
            scale: None,
            // Fewer blades (down to 40% of the budget) before fewer pixels.
            auto: DynamicScale::new(60.0).with_detail_min(0.4),
            bloom: true,
            fog: true,
            paused: false,
            blast: None,
            crosswind: false,
            // `MEADOW_GROUND=0.5` starts with the ground at half resolution.
            painted_scale: std::env::var("MEADOW_GROUND").ok().and_then(|v| v.parse().ok()),
            stones: Vec::new(),
            rng: Rng::new(99),
            t: 0.0,
        }
        .still()
    }

    /// `MEADOW_STILL=<seconds>`: time stopped there, at full resolution
    /// and detail, so two renders (`AE_SNAPSHOT`) can be compared.
    fn still(mut self) -> Self {
        if let Some(t) = std::env::var("MEADOW_STILL").ok().and_then(|v| v.parse().ok()) {
            let full = SCALES.iter().position(|&s| s == 1.0);
            (self.t, self.paused, self.scale) = (t, true, full);
        }
        self
    }
}

/// Where the walker is at time `t`, and which way it heads: a slow loop
/// around the fire and the pillar, swaying a little.
fn walker_at(t: f32) -> (Vec3, Vec3) {
    let at = |t: f32| {
        let a = t * 0.16;
        Vec3::new(a.cos() * 4.2 + (a * 3.0).sin() * 0.8, 0.0, a.sin() * 3.4 + (a * 2.0).cos() * 0.6)
    };
    let p = at(t);
    (p, (at(t + 0.05) - p).normalize_or(Vec3::X))
}

/// The meadow floor: flat, with a smooth bowl dug for the pond.
fn ground_mesh() -> Mesh {
    // Fine (0.14 m) only across the pond's dip, coarse elsewhere: the
    // ground is flat there, and far triangles a pixel wide cost the GPU
    // (a uniform fine grid cost ~3 ms at 1080p).
    let dip = POND_RADIUS + 0.3;
    let lines = |c: f32| Mesh::lines(-FIELD, FIELD, 0.56, (c - dip, c + dip), 0.14);
    let mut m = Mesh::plane_lines(&lines(POND.x), &lines(POND.z));
    for v in &mut m.vertices {
        let d = Vec2::new(v.pos.x - POND.x, v.pos.z - POND.z).length() / (POND_RADIUS + 0.3);
        if d < 1.0 {
            v.pos.y -= 0.45 * (1.0 - d * d).powi(2);
        }
    }
    m.compute_normals(true);
    m
}

/// A flat disc (radius, rings, segments) facing up: a surface fine enough
/// for the water to move.
fn disc(radius: f32, rings: u32, segments: u32) -> Mesh {
    let mut m = Mesh::default();
    for j in 0..=rings {
        let r = radius * j as f32 / rings as f32;
        for i in 0..=segments {
            let a = std::f32::consts::TAU * i as f32 / segments as f32;
            let p = Vec3::new(a.cos() * r, 0.0, -a.sin() * r);
            m.vertices.push(Vertex::new(p, Vec3::Y).with_uv(Vec2::new(p.x, p.z) / (2.0 * radius) + 0.5));
        }
    }
    let w = segments + 1;
    for j in 0..rings {
        for i in 0..segments {
            let (a, b, c, d) = (j * w + i, j * w + i + 1, (j + 1) * w + i + 1, (j + 1) * w + i);
            m.indices.extend([a, d, c, a, c, b]);
        }
    }
    m
}

/// The winds: the main one at `level`, and with `cross` a second, gusty
/// wind crossing it at an angle (their gusts and swells add up).
fn winds(level: usize, cross: bool) -> Vec<Wind> {
    let main = match level {
        0 => Wind { strength: 0.08, flutter: 0.05, ..Wind::default() },
        1 => Wind::default(),
        _ => Wind { strength: 0.9, speed: 5.0, gust_scale: 0.25, flutter: 0.25, wavelength: 9.0, ..Wind::default() },
    };
    let mut w = vec![main];
    if cross {
        w.push(Wind {
            dir: Vec2::new(-0.4, 1.0),
            strength: 0.25,
            speed: 2.2,
            gust_scale: 0.5,
            waves: 0.4,
            wavelength: 3.5,
            ..Wind::default()
        });
    }
    w
}

impl Game for Meadow {
    fn update(&mut self, ctx: &mut Ctx) {
        if self.scene.is_none() && self.error.is_none() {
            match ctx.gpu().map(Gpu3D::with_context) {
                Some(Ok(r)) => match Scene::new(r) {
                    Ok(s) => self.scene = Some(s),
                    Err(e) => self.error = Some(e),
                },
                Some(Err(e)) => self.error = Some(e),
                None => self.error = Some("meadow needs the GPU window (run without --term)".into()),
            }
        }
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        self.auto.update(ctx.dt());
        self.dt = ctx.dt();
        if ctx.pressed(Key::Char('k')) {
            self.budget = (self.budget + 1) % BUDGETS.len();
        }
        if ctx.pressed(Key::Char('w')) {
            self.wind = (self.wind + 1) % 3;
        }
        if ctx.pressed(Key::Char('g')) {
            self.grass_on = !self.grass_on;
        }
        if ctx.pressed(Key::Char('l')) {
            self.small_lights = !self.small_lights;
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
            self.scale = match self.scale {
                None => Some(0),
                Some(i) if i + 1 < SCALES.len() => Some(i + 1),
                Some(_) => None,
            };
        }
        if ctx.pressed(Key::Char('b')) {
            self.bloom = !self.bloom;
        }
        if ctx.pressed(Key::Char('f')) {
            self.fog = !self.fog;
        }
        if ctx.pressed(Key::Char('e')) {
            self.blast = Some(self.t);
        }
        if ctx.pressed(Key::Char('h')) {
            self.painted_scale = match self.painted_scale {
                None => Some(1.0),
                Some(s) if s >= 1.0 => Some(0.5),
                Some(_) => None,
            };
        }
        if ctx.pressed(Key::Char('x')) {
            self.crosswind = !self.crosswind;
        }
        if ctx.pressed(Key::Char('p')) {
            // The walker throws it from the hand, at a random spot in the pond.
            let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
            let d = POND_RADIUS * 0.6 * self.rng.f32().sqrt();
            let (walker, _) = walker_at(self.t);
            self.stones.push(Stone {
                from: walker + Vec3::Y * 0.35,
                to: Vec2::new(POND.x + a.cos() * d, POND.z + a.sin() * d),
                t0: self.t,
            });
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
                        self.orbit.rotate(d.x as f32 * 0.03, -d.y as f32 * 0.05);
                    }
                    self.drag = Some(m.pos);
                }
                MouseKind::Up(_) => self.drag = None,
                MouseKind::ScrollUp => self.orbit.zoom_by(1.12),
                MouseKind::ScrollDown => self.orbit.zoom_by(1.0 / 1.12),
                _ => {}
            }
        }
        self.orbit.pitch = self.orbit.pitch.clamp(-1.4, -0.08);
        self.orbit.distance = self.orbit.distance.clamp(0.6, 40.0);
        if !self.paused {
            self.t += ctx.dt();
            if self.drag.is_none() {
                self.orbit.rotate(ctx.dt() * 0.04, 0.0);
            }
        }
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
        // Two lines (the window is about 150 cells wide): what's going on
        // first, then the keys.
        let status = format!(
            " meadow · [#fff]{}[/] fps · {}k sprites · {} lights · wind [#8cf]{}[/] · \
             cross [#8cf]{}[/] · grass [#8cf]{}[/] [#8cf]{}[/] · small lights [#8cf]{}[/] · \
             res [#8cf]{}[/] · ground [#8cf]{}[/] · bloom [#8cf]{}[/] · fog [#8cf]{}[/]",
            ctx.fps().round(),
            sc.r.stats.sprites / 1000,
            sc.r.stats.point_lights,
            ["calm", "breeze", "gale"][self.wind],
            on(self.crosswind),
            on(self.grass_on),
            match BUDGETS[self.budget] {
                Some(n) => format!("{}k ({}k)", n / 1000, self.grass_sent / 1000),
                None => format!("off ({}k)", self.grass_sent / 1000),
            },
            on(self.small_lights),
            match self.scale {
                None => format!("auto {}%", (self.auto.scale() * 100.0).round()),
                Some(i) => format!("{}%", (SCALES[i] * 100.0).round()),
            },
            match self.painted_scale {
                None => format!("auto {}%", (self.auto.painted() * 100.0).round()),
                Some(s) => format!("{}%", (s * 100.0).round()),
            },
            on(self.bloom),
            on(self.fog),
        );
        let keys = " [#fff]drag[/] orbit · [#fff]wheel[/] zoom · [#fff]w[/] wind · [#fff]x[/] cross · [#fff]g[/] grass · \
                    [#fff]k[/] budget · [#fff]l[/] lights · [#fff]e[/] shockwave · [#fff]p[/] stone · [#fff]r[/] res · \
                    [#fff]h[/] ground res · [#fff]b[/] bloom · [#fff]f[/] fog · [#fff]space[/] pause · [#fff]q[/] quit";
        let bar = Rect::new(0, 0, s.width(), 2);
        s.fill(bar, Cell::new(' ', Rgba::WHITE, Rgba::new(0, 0, 0, 160)));
        s.print_markup(pt(1, 0), &status, rgb(170, 180, 200), Rgba::TRANSPARENT);
        s.print_markup(pt(1, 1), keys, rgb(130, 140, 160), Rgba::TRANSPARENT);
    }
}

impl Meadow {
    /// The 3D scene into a window layer of `px` pixels covering `view`.
    fn render(&mut self, s: &mut Grid, view: Rect, px: (u32, u32)) -> Option<aengine::gpu3d::Layer> {
        let (letters, ascii, fine) = (self.letters, self.style.clone(), self.fine);
        let sc = self.scene.as_mut()?;
        let t = self.t;
        let r = &mut sc.r;
        self.orbit.apply(&mut r.camera);
        r.render_scale = match self.scale {
            None => self.auto.scale(),
            Some(i) => SCALES[i],
        };
        if letters {
            r.fine_letters = fine;
            // (Grid letters: last frame's cells, the CPU never waits.)
            r.pipelined_letters = true;
            r.fit_hybrid(view, px);
        } else {
            r.fit_pixels(view, px);
        }
        r.painted_scale = match (self.painted_scale, self.scale) {
            (Some(s), _) => s,
            // Auto resolution lowers the painted ground first.
            (None, None) => self.auto.painted(),
            (None, Some(_)) => 1.0,
        };
        r.time = t;
        r.winds = winds(self.wind, self.crosswind);
        r.bloom = self.bloom.then_some(Bloom { threshold: 0.55, radius: 0.045, strength: 2.2 });
        r.fog = self.fog.then_some(Fog { color: Vec3::new(0.02, 0.03, 0.07), density: 0.035, start: 9.0 });
        r.shadow = Some(Shadow { center: Vec3::ZERO, radius: 10.0, resolution: 1024, ..Shadow::default() });
        let flicker = 1.0 + 0.12 * (t * 13.0).sin() * (t * 7.3).cos() + 0.06 * (t * 23.0).sin();
        let moon_dir = Vec3::new(0.45, -0.6, 0.65).normalize();
        r.lights = vec![Light::Directional { dir: moon_dir, color: Vec3::new(0.32, 0.4, 0.62) }];
        for (k, fire) in FIRES.iter().enumerate() {
            // Each fire flickers on its own beat.
            let f = if k == 0 {
                flicker
            } else {
                1.0 + 0.12 * (t * 11.0).sin() * (t * 6.1).cos() + 0.06 * (t * 19.0).sin()
            };
            r.lights.push(Light::Point {
                pos: *fire + Vec3::Y * 0.5,
                color: Vec3::new(2.0, 0.9, 0.35) * f,
                range: 8.0,
            });
        }
        r.ambient = Vec3::new(0.05, 0.06, 0.1);
        // The ground field under the whole meadow: grass sways as one
        // layer, trampled grass recovers, point lights summed per cell.
        // The pond's water lives on the same field.
        r.field = Some(GroundField {
            size: FIELD * 2.0 + 2.0,
            resolution: 256,
            grass: GrassLayer { recovery: 0.2, ..GrassLayer::default() },
            water: WaterLayer { swell: 0.06, splash: 1.6, damping: 0.25, ..WaterLayer::default() },
            ..GroundField::default()
        });

        // The walker: an `@` with a lantern wandering a loop through the
        // grass, trampling it at its feet.
        let (walker, heading) = walker_at(t);
        r.push_field(FieldPush::radial(Vec2::new(walker.x, walker.z), 0.45, 6.0).on(FieldLayers::GRASS));
        if let Some(t0) = self.blast {
            let age = t - t0;
            if (0.0..0.35).contains(&age) {
                let at = Vec2::new(walker.x, walker.z);
                let radius = 0.5 + age * 16.0;
                // It flattens grass; water only feels its front arriving: a
                // wave rolls in from the shore facing the blast.
                r.push_field(FieldPush::radial(at, radius, 30.0).on(FieldLayers::GRASS | FieldLayers::SOFT));
                let pond = Vec2::new(POND.x, POND.z);
                let shore = pond + (at - pond).normalize_or(Vec2::X) * (POND_RADIUS - 0.4);
                if (radius - shore.distance(at)).abs() < 0.6 {
                    r.push_field(FieldPush::radial(shore, 0.5, 8.0).on(FieldLayers::WATER));
                }
            }
        }
        // Stones land with a splash for a few frames; water bugs tap the
        // surface now and then.
        self.stones.retain(|s| t - s.t0 < FLIGHT + 1.0);
        for s in &self.stones {
            if (FLIGHT..FLIGHT + 0.08).contains(&(t - s.t0)) {
                r.push_field(FieldPush::radial(s.to, 0.35, 14.0).on(FieldLayers::WATER));
            }
        }
        if !self.paused && self.rng.f32() < 0.04 {
            let a = self.rng.range_f32(0.0, std::f32::consts::TAU);
            let d = POND_RADIUS * 0.85 * self.rng.f32().sqrt();
            let at = Vec2::new(POND.x + a.cos() * d, POND.z + a.sin() * d);
            r.push_field(FieldPush::radial(at, 0.12, 4.0).on(FieldLayers::WATER));
        }
        // Held out to the side, at hip height.
        let side = Vec3::new(-heading.z, 0.0, heading.x);
        let lantern = walker + side * 0.3 + heading * 0.1 + Vec3::new(0.0, 0.22, 0.0);
        r.lights.push(Light::Point { pos: lantern, color: Vec3::new(1.6, 1.1, 0.55), range: 3.0 });

        r.begin(Vec3::new(0.01, 0.012, 0.03));
        let sg = |set, size| SurfaceGlyphs::new(set, size);
        r.draw(
            sc.ground,
            Mat4::IDENTITY,
            &Material {
                specular: 0.0,
                field_lit: true,
                painted: true,
                glyphs: Some(sg(sc.soil, 0.12).colors(Vec3::splat(1.3), Vec3::splat(0.35))),
                texture: Some(sc.ground_cover),
                // Brighter than the cover's own color: painted ground is
                // dimmed under grass, and where blades thin out it should
                // still read as grass, not as gaps.
                ..Material::color(Vec3::splat(1.6))
            },
        );
        // The pond: dark water whose surface and normals come from the
        // field (ripples, swells), glinting under the moon.
        r.draw(
            sc.pond,
            Mat4::from_translation(POND - Vec3::Y * 0.12),
            &Material {
                // Lit per pixel (not from the field's light map, which is
                // diffuse only): the fires and the moon glint in it.
                specular: 0.6,
                shininess: 40.0,
                // The night sky mirrored at grazing angles.
                painted: true,
                field_surface: FieldSurface::Water { reflect: Vec3::new(0.16, 0.22, 0.38) },
                glyphs: Some(sg(sc.water, 0.11).colors(Vec3::splat(2.2), Vec3::splat(0.45))),
                ..Material::color(Vec3::new(0.12, 0.26, 0.42))
            },
        );
        // The pillar: inscribed stone, moss creeping up from the base.
        r.draw(
            sc.pillar,
            Mat4::from_translation(PILLAR + Vec3::Y * 1.8),
            &Material {
                texture: Some(sc.moss),
                specular: 0.0,
                glyphs: Some(sg(sc.stone, 0.11).jitter(5.0).mapping(GlyphMapping::Surface)),
                ..Material::default()
            },
        );
        // Stones ringing the fires.
        for i in 0..14 {
            let a = i as f32 / 7.0 * std::f32::consts::TAU;
            let p = FIRES[i / 7] + Vec3::new(a.cos(), 0.08, a.sin()) * 0.55;
            // Stones of a few shapes and sizes, sat on the ground.
            let size = 0.8 + 0.4 * ((i * 7 % 5) as f32 / 4.0);
            let m = Mat4::from_translation(p - Vec3::Y * 0.08)
                * Mat4::from_rotation_y(a * 1.7)
                * Mat4::from_scale(Vec3::splat(size));
            r.draw(
                sc.stones[i % sc.stones.len()],
                m,
                &Material {
                    specular: 0.0,
                    glyphs: Some(sg(sc.stone, 0.06).jitter(3.0)),
                    // Dark grey-brown: the fire lights one side, not all
                    // of it to the densest letters.
                    ..Material::color(Vec3::new(0.36, 0.33, 0.3))
                },
            );
        }
        // The moon, far away, glowing a little.
        let moon = r.camera.position - moon_dir * 60.0;
        r.draw(
            sc.moon,
            Mat4::from_translation(moon) * Mat4::from_scale(Vec3::splat(4.5)),
            &Material {
                unlit: true,
                glyphs: Some(
                    sg(sc.ramp, 0.55).mapping(GlyphMapping::Surface).colors(Vec3::splat(1.2), Vec3::splat(0.25)),
                ),
                ..Material::color(Vec3::new(0.85, 0.88, 0.95))
            },
        );

        self.grass_sent = 0;
        if self.grass_on {
            // A fixed number of blades and flowers, shared by distance (see
            // `SpriteBudget`); the camera and fit are set above.
            let [grass_lod, flower_lod] = match BUDGETS[self.budget] {
                Some(total) => {
                    // Automatic resolution spends less of it first when slow.
                    let detail = if self.scale.is_none() { self.auto.detail() } else { 1.0 };
                    self.grass_budget.total = (total as f32 * detail) as u32;
                    let parts =
                        [(Budgeted::Field(&sc.grass), GRASS_LOD, 1.0), (Budgeted::Field(&sc.flowers), FLOWER_LOD, 1.5)];
                    let lods = r.plan_sprite_budget(&mut self.grass_budget, &parts, self.dt);
                    [lods[0], lods[1]]
                }
                None => [GRASS_LOD, FLOWER_LOD],
            };
            let grass = SpriteStyle { lod: Some(grass_lod), ..SpriteStyle::grass(sc.grass_set, 3) };
            let before = r.stats.sprites;
            r.draw_sprite_field(&sc.grass, &grass);
            let flowers =
                // Pale specks that read on the dark (as the reference's `* o`).
                SpriteStyle { wind: 0.7, lod: Some(flower_lod), field: true, unlit: true, ..SpriteStyle::new(sc.flower_set) };
            r.draw_sprite_field(&sc.flowers, &flowers);
            self.grass_sent = r.stats.sprites - before;
        }

        // Embers: rise, drift with the wind, cool from yellow to red. The
        // first 90 of each fire are embers (the hottest light the ground).
        let mut embers = Vec::new();
        for (k, &fire) in FIRES.iter().enumerate() {
            for i in 0..90 {
                let seed = ((i + 90 * k) as f32 * 0.6180339).fract();
                let life = (t * (0.35 + seed * 0.4) + seed * 7.0).fract();
                let drift = r.wind_at(fire, seed) * life * 2.0;
                let swirl = Vec3::new((t * 3.0 + seed * 40.0).sin(), 0.0, (t * 2.3 + seed * 31.0).cos()) * 0.12 * life;
                let pos = fire
                    + Vec3::new((seed - 0.5) * 0.4, 0.1 + life * 1.8, ((seed * 7.0).fract() - 0.5) * 0.4)
                    + drift
                    + swirl;
                let heat = 1.0 - life;
                let color = Vec3::new(2.6, 1.0 + 1.2 * heat, 0.25 * heat) * (0.4 + heat);
                embers.push(GlyphSprite { pos, size: 0.07 + 0.05 * heat, color, phase: seed, glyph: i as u32 });
            }
            // The fire itself: dense glyphs at the base.
            for i in 0..40 {
                let seed = ((i + 40 * k) as f32 * 0.7548776).fract();
                let life = (t * 1.6 + seed * 5.0).fract();
                let a = seed * std::f32::consts::TAU;
                let pos = fire + Vec3::new(a.cos() * 0.18 * (1.0 - life), life * 0.55, a.sin() * 0.18 * (1.0 - life));
                let color = Vec3::new(3.0, 1.4 + (1.0 - life), 0.3) * (1.2 - life * 0.6);
                embers.push(GlyphSprite { pos, size: 0.22 * (1.0 - life * 0.6), color, phase: seed, glyph: 3 });
            }
        }
        r.draw_sprites(&embers, &SpriteStyle::glow(sc.spark_set));

        // Stones in flight (an arc from the hand), then the splash: droplets
        // thrown up and out, falling back.
        let water_y = POND.y - 0.1;
        let mut thrown = Vec::new();
        for (k, s) in self.stones.iter().enumerate() {
            let age = t - s.t0;
            let to = Vec3::new(s.to.x, water_y, s.to.y);
            if age < FLIGHT {
                let u = age / FLIGHT;
                let height = 1.2 + s.from.distance(to) * 0.12;
                let pos = s.from.lerp(to, u) + Vec3::Y * 4.0 * height * u * (1.0 - u);
                thrown.push(GlyphSprite { glyph: 0, ..GlyphSprite::new(pos, 0.2, Vec3::new(0.8, 0.77, 0.72)) });
                continue;
            }
            let after = age - FLIGHT;
            for i in 0..18 {
                let seed = ((i * 7 + k * 13) as f32 * 0.6180339).fract();
                let a = i as f32 / 18.0 * std::f32::consts::TAU + seed;
                let out = 0.6 + seed * 1.2;
                let up = 1.6 + (seed * 5.0).fract() * 2.2;
                let y = up * after - 4.9 * after * after;
                if y < 0.0 {
                    continue;
                }
                let pos = to + Vec3::new(a.cos() * out * after, y, a.sin() * out * after);
                let glyph = 1 + (i % 3) as u32;
                thrown.push(GlyphSprite { glyph, ..GlyphSprite::new(pos, 0.1, Vec3::new(0.75, 0.88, 1.0)) });
            }
        }
        if !thrown.is_empty() {
            let style = SpriteStyle { unlit: true, facing: Facing::Camera, ..SpriteStyle::new(sc.throw_set) };
            r.draw_sprites(&thrown, &style);
        }

        // The walker and its lantern flame.
        let bob = (t * 9.0).sin().abs() * 0.03;
        let me =
            GlyphSprite { pos: walker + Vec3::Y * bob, ..GlyphSprite::new(walker, 0.42, Vec3::new(0.95, 0.9, 0.8)) };
        // Drawn in its own color (the lantern beside it would wash it out).
        let me = GlyphSprite { color: Vec3::new(0.62, 0.6, 0.55), ..me };
        // Facing the camera, so it reads as `@` from any angle, even above.
        let style = SpriteStyle { unlit: true, facing: Facing::Camera, ..SpriteStyle::new(sc.walker_set) };
        r.draw_sprites(&[me], &style);
        let flame =
            GlyphSprite { glyph: 0, ..GlyphSprite::new(lantern - Vec3::Y * 0.04, 0.09, Vec3::new(2.5, 1.6, 0.6)) };
        r.draw_sprites(&[flame], &SpriteStyle::glow(sc.spark_set));

        // The hottest embers light the ground under them a little.
        if self.small_lights {
            let hot = embers.chunks(130).flat_map(|fire| fire.iter().take(90).step_by(6));
            for e in hot.collect::<Vec<_>>() {
                let heat = (e.color.y - 1.0).max(0.0) / 1.2;
                r.lights.push(Light::Point { pos: e.pos, color: Vec3::new(1.0, 0.45, 0.12) * heat, range: 1.2 });
            }
        }

        // Fireflies wander over the field, each with its own small light:
        // the grass under them glows green as they blink.
        let flies: Vec<GlyphSprite> = (0..FIREFLIES)
            .map(|i| {
                let s = i as f32 * 1.37;
                let home = Vec3::new(((s * 0.618).fract() - 0.5) * 22.0, 0.0, ((s * 0.4142).fract() - 0.5) * 22.0);
                let p = home
                    + Vec3::new(
                        (t * 0.21 + s).sin() * 1.5,
                        0.3 + 0.25 * (t * 0.9 + s * 2.0).sin(),
                        (t * 0.17 + s * 1.3).cos() * 1.5,
                    );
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
        if self.small_lights {
            for f in &flies {
                r.lights.push(Light::Point { pos: f.pos, color: f.color * 0.9, range: 1.5 });
            }
        }
        r.draw_sprites(&flies, &SpriteStyle::glow(sc.spark_set));

        Some(if letters { r.render_hybrid(s, &ascii).ok()? } else { r.render_layer() })
    }
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let config =
        Config { title: "a.engine · meadow".into(), cols: 160, rows: 50, fit_window: true, ..Default::default() };
    aengine::run(config, Meadow::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Frame time headless at 1080p, the camera circling and the grass
    /// under each budget (`AE_BENCH_ONLY` picks by name; `AE_BENCH_RES`:
    /// an index into SCALES, 0 = 100%):
    /// `cargo test --release --example meadow frame_time -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn frame_time() {
        let only = std::env::var("AE_BENCH_ONLY").unwrap_or_default();
        let res = std::env::var("AE_BENCH_RES").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let runs = BUDGETS
            .iter()
            .enumerate()
            .map(|(k, b)| (b.map_or("budget off".to_string(), |n| format!("budget {}k", n / 1000)), k, true));
        for (name, k, grass) in runs.chain([("grass off".to_string(), 0, false)]) {
            if !only.is_empty() && !name.contains(only.as_str()) {
                continue;
            }
            let ctx = match aengine::render::gpu::headless_context() {
                Ok(c) => c,
                Err(e) => return eprintln!("skipping meadow benchmark: {e}"),
            };
            eprintln!("on {}", ctx.adapter);
            let mut m = Meadow::new();
            m.scene = Some(Scene::new(Gpu3D::with_context(&ctx).unwrap()).unwrap());
            (m.budget, m.scale, m.grass_on) = (k, Some(res), grass);
            // `AE_BENCH_PAINTED=0.5`: the ground at half resolution.
            m.painted_scale = Some(std::env::var("AE_BENCH_PAINTED").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0));
            let view = Rect::new(0, 0, 240, 68);
            let frames = 300;
            let (mut start, mut most, mut least, mut sent) = (Instant::now(), 0, usize::MAX, 0);
            // Each pass's GPU time too (`ae_profile`).
            aengine::profile::set_enabled(true);
            for f in 0..frames + 10 {
                if f == 10 {
                    m.scene.as_mut().unwrap().r.wait();
                    m.scene.as_mut().unwrap().r.flush_timings();
                    aengine::profile::clear();
                    start = Instant::now();
                }
                aengine::profile::frame();
                m.t += 1.0 / 60.0;
                // Round the meadow, in close and back out: light and heavy views.
                m.orbit.rotate(0.02, 0.0);
                m.orbit.distance = 7.0 + 5.0 * (f as f32 * 0.03).sin();
                m.render(&mut Grid::new(view.w, view.h), view, (1920, 1080));
                if f >= 10 {
                    let n = m.grass_sent;
                    (most, least, sent) = (most.max(n), least.min(n), sent + n);
                }
            }
            m.scene.as_ref().unwrap().r.wait();
            let ms = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
            m.scene.as_mut().unwrap().r.flush_timings();
            aengine::profile::frame();
            let report = aengine::profile::report(frames + 1);
            let cpu: Vec<String> = report.cpu.iter().take(4).map(|s| format!("{} {:.2}", s.name, s.ms)).collect();
            let gpu = format!("{}\n  CPU spans (ms): {}", report.gpu_line(), cpu.join(" · "));
            aengine::profile::set_enabled(false);
            eprintln!(
                "{name:<11} {ms:5.1} ms ({:3.0} fps) · grass blades a frame {}k avg, {}k–{}k",
                1000.0 / ms,
                sent / frames / 1000,
                least / 1000,
                most / 1000
            );
            eprintln!("  {gpu}");
        }
    }
}
