//! A night meadow in glyphs (M4 style test, first part): wind-swept stroke
//! grass with flowers, a mossy stone pillar in surface glyphs, a campfire
//! with rising embers and warm glow, fireflies that each light the grass
//! around them (clustered point lights), a glyph moon and fog.
//!
//!     cargo run --release --example meadow
//!
//! Mouse: drag to orbit, wheel to zoom (from the whole field down to single
//! glyphs). w: wind (calm / breeze / gale) · g: grass on/off · l: firefly
//! and ember lights on/off · r: render scale (100 / 75 / 50% of the window
//! pixels; 75% by default) · b: bloom · f: fog · space: pause · q: quit.
//!
//! Needs the GPU window (the picture goes straight to the screen); in a
//! terminal it says so and quits.

use aengine::gpu3d::{Bloom, GlyphSprite, Gpu3D, MeshId, SpriteBatch, SpriteStyle, Wind};
use aengine::prelude::*;
use aengine::raster::glam::{Mat4, Vec3, Vec4};
use aengine::raster::{
    Fog, GlyphMapping, GlyphSetId, Light, Material, Mesh, Orbit, Shadow, SurfaceGlyphs, Texture, TextureId,
};

const GRASS: usize = 90_000;
const FIELD: f32 = 14.0;
const FIRE: Vec3 = Vec3::new(-1.6, 0.0, 1.2);
const PILLAR: Vec3 = Vec3::new(2.2, 0.0, -1.5);
const FIREFLIES: usize = 140;
const SCALES: [f32; 3] = [1.0, 0.75, 0.5];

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

struct Scene {
    r: Gpu3D,
    ground: MeshId,
    pillar: MeshId,
    rock: MeshId,
    moon: MeshId,
    grass: SpriteBatch,
    flowers: SpriteBatch,
    grass_set: GlyphSetId,
    flower_set: GlyphSetId,
    spark_set: GlyphSetId,
    ramp: GlyphSetId,
    stone: GlyphSetId,
    soil: GlyphSetId,
    moss: TextureId,
}

struct Meadow {
    scene: Option<Scene>,
    error: Option<String>,
    orbit: Orbit,
    drag: Option<Point>,
    wind: usize,
    grass_on: bool,
    small_lights: bool,
    /// Index into SCALES.
    scale: usize,
    bloom: bool,
    fog: bool,
    paused: bool,
    t: f32,
}

fn moss_texture() -> Texture {
    Texture::from_fn(128, 128, |x, y| {
        let (fx, fy) = (x as f32, y as f32);
        let n = ((fx * 0.11).sin() * (fy * 0.07).cos() + (fx * 0.05 + fy * 0.09).sin()) * 0.5;
        // Moss creeps up from the bottom of the texture (v = 1 at the base).
        let base = fy / 128.0;
        if n + base * 0.9 > 0.75 { Vec4::new(0.32, 0.62, 0.25, 1.0) } else { Vec4::new(0.62, 0.6, 0.56, 1.0) }
    })
}

impl Scene {
    fn new(mut r: Gpu3D) -> Result<Self, String> {
        let grass_set = r.add_glyph_set_ordered("\\|/(|)`!'", 0.4)?;
        let flower_set = r.add_glyph_set_ordered("*.o+", 1.0)?;
        let spark_set = r.add_glyph_set_ordered("*'.^,", 1.2)?;
        let ramp = r.add_glyph_set_weighted(" .:-=+*#%@", 1.5)?;
        let stone = r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8bdpqNDO0", 1.5)?;
        let soil = r.add_glyph_set_weighted(" .,'`:;", 1.0)?;
        let moss = r.add_texture(&moss_texture());

        let mut rng = Rng(7);
        let mut grass = Vec::with_capacity(GRASS);
        let mut flowers = Vec::new();
        while grass.len() < GRASS {
            let p = Vec3::new(rng.range(-FIELD, FIELD), 0.0, rng.range(-FIELD, FIELD));
            // Clearings around the fire and the pillar.
            if p.distance(FIRE) < 1.3 || p.distance(PILLAR) < 1.25 {
                continue;
            }
            // Mostly deep green, some lighter, a few dry yellow-green.
            let shade = rng.range(0.5, 1.25);
            let dry = (rng.next() - 0.8).max(0.0) * 1.5;
            let green = (Vec3::new(0.14, 0.42, 0.13) * shade + Vec3::new(0.25, 0.12, 0.0) * dry).min(Vec3::ONE);
            grass.push(GlyphSprite {
                pos: p,
                size: rng.range(0.14, 0.32),
                color: green,
                phase: rng.next(),
                glyph: (rng.next() * 3.0) as u32,
            });
            if rng.next() < 0.02 {
                let c = if rng.next() < 0.7 { Vec3::new(0.95, 0.95, 0.9) } else { Vec3::new(1.0, 0.85, 0.4) };
                flowers.push(GlyphSprite {
                    pos: p + Vec3::new(0.03, 0.0, 0.0),
                    size: rng.range(0.07, 0.11),
                    color: c,
                    phase: rng.next(),
                    glyph: (rng.next() * 4.0) as u32,
                });
            }
        }
        Ok(Self {
            ground: r.upload(&Mesh::plane(FIELD * 2.0, 1)),
            pillar: r.upload(&Mesh::cylinder(0.8, 3.6, 32)),
            rock: r.upload(&Mesh::cube(1.0)),
            moon: r.upload(&Mesh::sphere(1.0, 32, 20)),
            grass: r.upload_sprites(&grass),
            flowers: r.upload_sprites(&flowers),
            r,
            grass_set,
            flower_set,
            spark_set,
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
            scene: None,
            error: None,
            orbit: Orbit { distance: 9.0, pitch: -0.55, yaw: 0.6, target: Vec3::new(0.0, 0.6, 0.0), ..Orbit::default() },
            drag: None,
            wind: 1,
            grass_on: true,
            small_lights: true,
            scale: 1,
            bloom: true,
            fog: true,
            paused: false,
            t: 0.0,
        }
    }
}

fn wind(level: usize) -> Wind {
    match level {
        0 => Wind { strength: 0.08, flutter: 0.05, ..Wind::default() },
        1 => Wind::default(),
        _ => Wind { strength: 0.9, speed: 4.0, gust_scale: 0.25, flutter: 0.25, ..Wind::default() },
    }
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
        if ctx.pressed(Key::Char('w')) {
            self.wind = (self.wind + 1) % 3;
        }
        if ctx.pressed(Key::Char('g')) {
            self.grass_on = !self.grass_on;
        }
        if ctx.pressed(Key::Char('l')) {
            self.small_lights = !self.small_lights;
        }
        if ctx.pressed(Key::Char('r')) {
            self.scale = (self.scale + 1) % SCALES.len();
        }
        if ctx.pressed(Key::Char('b')) {
            self.bloom = !self.bloom;
        }
        if ctx.pressed(Key::Char('f')) {
            self.fog = !self.fog;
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
        let Some(layer) = self.render(s.rect(), px) else { return };
        ctx.set_backdrop(Some(layer));
        let Some(sc) = &self.scene else { return };
        let on = |b: bool| if b { "on" } else { "off" };
        let hud = format!(
            " meadow · [#fff]{}[/] fps · {}k glyph sprites · {} lights in view · [#fff]drag[/] orbit · \
             [#fff]wheel[/] zoom · [#fff]w[/] wind [#8cf]{}[/] · [#fff]g[/] grass [#8cf]{}[/] · \
             [#fff]l[/] small lights [#8cf]{}[/] · [#fff]r[/] resolution [#8cf]{}%[/] · [#fff]b[/] bloom [#8cf]{}[/] · \
             [#fff]f[/] fog [#8cf]{}[/] · [#fff]space[/] pause · [#fff]q[/] quit ",
            ctx.fps().round(),
            sc.r.stats.sprites / 1000,
            sc.r.stats.point_lights,
            ["calm", "breeze", "gale"][self.wind],
            on(self.grass_on),
            on(self.small_lights),
            (SCALES[self.scale] * 100.0) as u32,
            on(self.bloom),
            on(self.fog),
        );
        let bar = Rect::new(0, 0, s.width(), 1);
        s.fill(bar, Cell::new(' ', Rgba::WHITE, Rgba::new(0, 0, 0, 160)));
        s.print_markup(pt(1, 0), &hud, rgb(170, 180, 200), Rgba::TRANSPARENT);
    }
}

impl Meadow {
    /// The 3D scene into a window layer of `px` pixels covering `view`.
    fn render(&mut self, view: Rect, px: (u32, u32)) -> Option<aengine::gpu3d::Layer> {
        let sc = self.scene.as_mut()?;
        let t = self.t;
        let r = &mut sc.r;
        self.orbit.apply(&mut r.camera);
        r.render_scale = SCALES[self.scale];
        r.fit_pixels(view, px);
        r.time = t;
        r.wind = wind(self.wind);
        r.bloom = self.bloom.then_some(Bloom { threshold: 0.55, radius: 0.045, strength: 2.2 });
        r.fog = self.fog.then_some(Fog { color: Vec3::new(0.02, 0.03, 0.07), density: 0.035, start: 9.0 });
        r.shadow = Some(Shadow { center: Vec3::ZERO, radius: 10.0, resolution: 1024, ..Shadow::default() });
        let flicker = 1.0 + 0.12 * (t * 13.0).sin() * (t * 7.3).cos() + 0.06 * (t * 23.0).sin();
        let moon_dir = Vec3::new(0.45, -0.6, 0.65).normalize();
        r.lights = vec![
            Light::Directional { dir: moon_dir, color: Vec3::new(0.32, 0.4, 0.62) },
            Light::Point { pos: FIRE + Vec3::Y * 0.5, color: Vec3::new(2.0, 0.9, 0.35) * flicker, range: 8.0 },
        ];
        r.ambient = Vec3::new(0.05, 0.06, 0.1);

        r.begin(Vec3::new(0.01, 0.012, 0.03));
        let sg = |set, size| SurfaceGlyphs::new(set, size);
        r.draw(
            sc.ground,
            Mat4::IDENTITY,
            &Material {
                specular: 0.0,
                glyphs: Some(sg(sc.soil, 0.12).colors(Vec3::splat(1.3), Vec3::splat(0.35))),
                ..Material::color(Vec3::new(0.16, 0.26, 0.12))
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
        // Stones ringing the fire.
        for i in 0..7 {
            let a = i as f32 / 7.0 * std::f32::consts::TAU;
            let p = FIRE + Vec3::new(a.cos(), 0.08, a.sin()) * 0.55;
            let m = Mat4::from_translation(p) * Mat4::from_rotation_y(a * 1.7) * Mat4::from_scale(Vec3::splat(0.22));
            r.draw(
                sc.rock,
                m,
                &Material {
                    specular: 0.0,
                    glyphs: Some(sg(sc.stone, 0.06).jitter(3.0)),
                    ..Material::color(Vec3::splat(0.55))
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
                glyphs: Some(sg(sc.ramp, 0.55).mapping(GlyphMapping::Surface).colors(Vec3::splat(1.2), Vec3::splat(0.25))),
                ..Material::color(Vec3::new(0.85, 0.88, 0.95))
            },
        );

        if self.grass_on {
            let grass = SpriteStyle { fade: Some((7.0, 16.0)), ..SpriteStyle::grass(sc.grass_set, 3) };
            r.draw_sprite_batch(sc.grass, &grass);
            let flowers = SpriteStyle { wind: 0.7, fade: Some((7.0, 16.0)), ..SpriteStyle::new(sc.flower_set) };
            r.draw_sprite_batch(sc.flowers, &flowers);
        }

        // Embers: rise, drift with the wind, cool from yellow to red.
        let mut embers = Vec::new();
        for i in 0..90 {
            let seed = (i as f32 * 0.6180339).fract();
            let life = (t * (0.35 + seed * 0.4) + seed * 7.0).fract();
            let drift = r.wind.at(FIRE, t, seed) * life * 2.0;
            let swirl = Vec3::new((t * 3.0 + seed * 40.0).sin(), 0.0, (t * 2.3 + seed * 31.0).cos()) * 0.12 * life;
            let pos = FIRE + Vec3::new((seed - 0.5) * 0.4, 0.1 + life * 1.8, ((seed * 7.0).fract() - 0.5) * 0.4) + drift + swirl;
            let heat = 1.0 - life;
            let color = Vec3::new(2.6, 1.0 + 1.2 * heat, 0.25 * heat) * (0.4 + heat);
            embers.push(GlyphSprite { pos, size: 0.07 + 0.05 * heat, color, phase: seed, glyph: i });
        }
        // The fire itself: dense glyphs at the base.
        for i in 0..40 {
            let seed = (i as f32 * 0.7548776).fract();
            let life = (t * 1.6 + seed * 5.0).fract();
            let a = seed * std::f32::consts::TAU;
            let pos = FIRE + Vec3::new(a.cos() * 0.18 * (1.0 - life), life * 0.55, a.sin() * 0.18 * (1.0 - life));
            let color = Vec3::new(3.0, 1.4 + (1.0 - life), 0.3) * (1.2 - life * 0.6);
            embers.push(GlyphSprite { pos, size: 0.22 * (1.0 - life * 0.6), color, phase: seed, glyph: 3 });
        }
        r.draw_sprites(&embers, &SpriteStyle::glow(sc.spark_set));

        // The hottest embers light the ground under them a little.
        if self.small_lights {
            for e in embers.iter().take(90).step_by(6) {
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
                GlyphSprite { pos: p, size: 0.06, color: Vec3::new(1.6, 2.2, 0.6) * (0.2 + 1.3 * blink), phase: 0.0, glyph: 2 }
            })
            .collect();
        if self.small_lights {
            for f in &flies {
                r.lights.push(Light::Point { pos: f.pos, color: f.color * 0.9, range: 1.5 });
            }
        }
        r.draw_sprites(&flies, &SpriteStyle::glow(sc.spark_set));

        Some(r.render_layer())
    }
}

fn main() -> std::io::Result<()> {
    let config = Config { title: "a.engine · meadow".into(), cols: 160, rows: 50, fit_window: true, ..Default::default() };
    aengine::run(config, Meadow::new())
}
