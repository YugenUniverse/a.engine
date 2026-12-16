//! A large world (M6): an endless land at night, streamed around the
//! camera. Rolling hills, ridged mountains with snow, rock on the steeps,
//! grass and dirt below: four ground layers mixing glyph by glyph.
//!
//! The land is a height function, built in 32 m chunks on worker threads,
//! fine near the camera and coarser with distance out to 400 m (where the
//! fog closes in), and dropped as you leave it behind. Near chunks are
//! populated with forests, rocks and lantern posts, which go with them.
//! Only the lanterns nearest the camera are lit: the spatial index finds
//! them each frame. Meshes out of view are culled.
//!
//!     cargo run --release --example expanse
//!
//! It starts on a tour (flying over the land by itself). W A S D / arrows
//! fly, E / Z up and down, drag to look (any of these takes over from the
//! tour), wheel: speed · t: tour · c: culling · o: fog · r: resolution
//! (auto holds 60 fps / 100 / 75 / 50%) · q: quit.
//!
//! Needs the GPU window; in a terminal it says so and quits.

use std::f32::consts::TAU;
use std::sync::Arc;

use aengine::fx::noise::noise2;
use aengine::gpu3d::{Bloom, DynamicScale, Gpu3D, MeshId};
use aengine::prelude::*;
use aengine::raster::glam::{IVec2, Quat, Vec2, Vec3, Vec4};
use aengine::raster::{
    FlyCam, Fog, GlyphMapping, GlyphSetId, HeightField, Light, Material, Mesh, Shadow, Splat, SplatLayer,
    SurfaceGlyphs, smooth_band,
};
use aengine::world::prelude::{
    ChildOf, Component, Entity, Indexed, LightSource, MeshDraw, Sim, SpatialIndex, Transform, With, World, bevy_ecs,
    draw_world,
};
use aengine::world::{ChunkLod, StreamStats, TerrainStream};

const CHUNK: f32 = 32.0;
const RESOLUTIONS: [f32; 3] = [1.0, 0.75, 0.5];
/// Lanterns lit at once (the nearest).
const LIT: usize = 6;
const LAMP: Vec3 = Vec3::new(1.6, 0.9, 0.4);

/// The land: rolling hills everywhere, ridged mountains where a slow mask
/// rises, and small bumps.
fn land(x: f32, z: f32) -> f32 {
    let n = |f: f32, seed: u32| noise2(x * f, z * f, seed);
    let hills = 0.5 * n(1.0 / 240.0, 1) + 0.25 * n(1.0 / 120.0, 2) + 0.125 * n(1.0 / 60.0, 3) + 0.06 * n(1.0 / 30.0, 4);
    let ridge = |f: f32, seed: u32| (1.0 - n(f, seed).abs()).powi(2);
    let mountains = (ridge(1.0 / 170.0, 5) + 0.5 * ridge(1.0 / 85.0, 6)) * mountain_mask(x, z);
    hills * 24.0 + mountains * 42.0 + n(1.0 / 9.0, 9) * 0.35
}

/// Where the mountains rise (0..1).
fn mountain_mask(x: f32, z: f32) -> f32 {
    smooth_band(noise2(x / 520.0, z / 520.0, 7), -0.1, 0.45)
}

/// Forest density (0..1): woods and clearings.
fn woods(x: f32, z: f32) -> f32 {
    smooth_band(noise2(x / 90.0, z / 90.0, 31) + 0.3 * noise2(x / 25.0, z / 25.0, 32), -0.05, 0.45)
}

/// Where the tour starts: low land with mountains ahead (north, -z).
fn start() -> Vec3 {
    let (x, _) = (0..200)
        .map(|i| i as f32 * 48.0)
        .map(|x| (x, mountain_mask(x, -300.0) - mountain_mask(x, 0.0) - 0.3 * woods(x, 0.0)))
        .fold((0.0, f32::MIN), |best, c| if c.1 > best.1 { c } else { best });
    Vec3::new(x, land(x, 0.0) + 16.0, 0.0)
}

/// The ground's layers (grass, dirt, rock, snow) by height, slope and
/// patches.
fn layers(p: Vec3, n: Vec3) -> Vec4 {
    let patch = noise2(p.x / 14.0, p.z / 14.0, 21);
    let rock = 1.0 - smooth_band(n.y, 0.72, 0.86);
    let snow = smooth_band(p.y + patch * 5.0, 34.0, 42.0) * (1.0 - 0.7 * rock);
    let dirt = (0.8 * smooth_band(patch, 0.25, 0.6) + 0.6 * smooth_band(p.y, 20.0, 30.0)).min(1.0);
    let open = (1.0 - rock) * (1.0 - snow);
    Vec4::new(open * (1.0 - dirt) + 0.02, open * dirt, rock * (1.0 - snow), snow)
}

/// A tiny hash for scattering (0..1).
fn hash(k: u32) -> f32 {
    let mut x = k.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFF_FFFF) as f32 / 16_777_216.0
}

fn chunk_seed(key: IVec2) -> u32 {
    (key.x as u32).wrapping_mul(73_856_093) ^ (key.y as u32).wrapping_mul(19_349_663)
}

/// A lamp on a lantern post (lit when among the nearest).
#[derive(Component)]
struct Lamp;

struct Props {
    rod: MeshId,
    ball: MeshId,
    pine: MeshId,
    cube: MeshId,
    bark: Material,
    leaves: Material,
    needles: Material,
    stone: Material,
    wood: Material,
    glass: Material,
}

/// A chunk's forest, rocks and (now and then) a lantern post, the same
/// every time it loads.
fn populate(props: &Props, w: &mut World, parent: Entity, key: IVec2) {
    let seed = chunk_seed(key);
    let corner = key.as_vec2() * CHUNK;
    let at = |k: u32| {
        corner
            + Vec2::new(hash(seed ^ k.wrapping_mul(2_654_435_761)), hash(seed ^ k.wrapping_mul(40_503).wrapping_add(7)))
                * CHUNK
    };
    let ground = |p: Vec2| Vec3::new(p.x, land(p.x, p.y), p.y);
    let slope = |p: Vec2| land.normal_at(p.x, p.y, 0.5).y;
    for k in 0..28u32 {
        let p = at(k);
        let g = ground(p);
        if slope(p) < 0.85 || g.y > 30.0 || hash(seed ^ (k + 400)) > woods(p.x, p.y) {
            continue;
        }
        let size = 0.8 + 0.6 * hash(seed ^ (k + 100));
        let tree = w
            .spawn((
                Transform::from_translation(g - Vec3::Y * 0.1)
                    .with_scale(Vec3::splat(size * 1.6))
                    .with_rotation(Quat::from_rotation_y(hash(seed ^ (k + 200)) * TAU)),
                ChildOf(parent),
            ))
            .id();
        w.spawn((
            Transform::from_xyz(0.0, 0.7, 0.0).with_scale(Vec3::new(0.14, 1.4, 0.14)),
            MeshDraw::new(props.rod, props.bark),
            ChildOf(tree),
        ));
        // Pines higher up, round trees below.
        if g.y > 6.0 + 8.0 * hash(seed ^ (k + 300)) {
            w.spawn((
                Transform::from_xyz(0.0, 0.5, 0.0).with_scale(Vec3::new(1.0, 2.2, 1.0)),
                MeshDraw::new(props.pine, props.needles),
                ChildOf(tree),
            ));
        } else {
            for (x, y, z, s) in [(0.0, 1.8, 0.0, 0.85), (0.45, 1.5, 0.2, 0.55), (-0.35, 1.45, -0.3, 0.6)] {
                w.spawn((
                    Transform::from_xyz(x, y, z).with_scale(Vec3::splat(s)),
                    MeshDraw::new(props.ball, props.leaves),
                    ChildOf(tree),
                ));
            }
        }
    }
    for k in 0..6u32 {
        let p = at(k + 1000);
        let s = 0.3 + 0.9 * hash(seed ^ (k + 1100));
        w.spawn((
            Transform::from_translation(ground(p) + Vec3::Y * s * 0.2)
                .with_rotation(Quat::from_euler(aengine::raster::glam::EulerRot::YXZ, k as f32 * 2.1, 0.3, 0.2))
                .with_scale(Vec3::new(s * 1.4, s, s * 1.1)),
            MeshDraw::new(props.cube, props.stone),
            ChildOf(parent),
        ));
    }
    // A lantern post in about one chunk in six, on flat ground.
    let p = at(5000);
    if hash(seed ^ 77) < 0.17 && slope(p) > 0.9 {
        let post = w.spawn((Transform::from_translation(ground(p)), ChildOf(parent))).id();
        w.spawn((
            Transform::from_xyz(0.0, 1.1, 0.0).with_scale(Vec3::new(0.08, 2.2, 0.08)),
            MeshDraw::new(props.rod, props.wood),
            ChildOf(post),
        ));
        w.spawn((
            Transform::from_xyz(0.0, 2.15, 0.15).with_scale(Vec3::new(0.05, 0.05, 0.4)),
            MeshDraw::new(props.cube, props.wood),
            ChildOf(post),
        ));
        w.spawn((
            Transform::from_xyz(0.0, 1.95, 0.32).with_scale(Vec3::new(0.12, 0.16, 0.12)),
            MeshDraw::new(props.ball, props.glass),
            Lamp,
            Indexed,
            ChildOf(post),
        ));
    }
}

struct Scene {
    r: Gpu3D,
    stream: TerrainStream,
}

struct Expanse {
    /// Solids as letters, one per cell (the converter picks them by
    /// shape and light), strokes and particles free behind them
    /// (`y`: the painted look instead).
    letters: bool,
    /// Letters across each grid cell when `letters` is on (1 or 2).
    fine: u32,
    /// Grid letters from last frame's cells (the CPU never waits).
    pipelined: bool,
    style: aengine::raster::Style,
    scene: Option<Scene>,
    error: Option<String>,
    sim: Sim,
    fly: FlyCam,
    /// Flying itself over the land; any move or drag takes over.
    tour: bool,
    tour_time: f32,
    drag: Option<Point>,
    fog: bool,
    auto: DynamicScale,
    resolution: Option<usize>,
    stats: StreamStats,
    lit: usize,
}

impl Expanse {
    fn new() -> Self {
        let start = start();
        Self {
            letters: true,
            fine: 2,
            pipelined: true,
            style: aengine::raster::Style {
                exposure: 1.0,
                auto_exposure: Some(Default::default()),
                ..aengine::raster::Style::letters()
            },
            scene: None,
            error: None,
            sim: Sim::new(),
            fly: FlyCam { position: start, pitch: -0.28, speed: 14.0, max_speed: 200.0, ..FlyCam::default() },
            tour: true,
            tour_time: 0.0,
            drag: None,
            fog: true,
            auto: DynamicScale::new(60.0),
            resolution: None,
            stats: StreamStats::default(),
            lit: 0,
        }
    }

    fn build(&mut self, mut r: Gpu3D) -> Result<Scene, String> {
        let grass = r.add_glyph_set_weighted(" .,'`\":;", 1.2)?;
        let dirt = r.add_glyph_set_weighted(" .,-~=:+*", 1.2)?;
        let stones = r.add_glyph_set_weighted(" .,:;-=+*%#&$@", 1.5)?;
        let snow = r.add_glyph_set_weighted(" .'`:*", 1.1)?;
        let leaves = r.add_glyph_set_weighted(" .:*&%@", 1.3)?;
        let grain = r.add_glyph_set_weighted(" .:-=+*#%@", 1.4)?;
        let look = |set: GlyphSetId, size: f32, color: Vec3, mapping: GlyphMapping| Material {
            glyphs: Some(SurfaceGlyphs {
                gain: 3.0,
                ..SurfaceGlyphs::new(set, size).mapping(mapping).jitter(2.0).colors(Vec3::splat(1.5), Vec3::splat(0.4))
            }),
            specular: 0.0,
            ..Material::color(color)
        };
        // Textures for the letters look (flat colors give rows of one
        // letter), placed by world position.
        use aengine::raster::texgen;
        let textured = |m: Material, tex: aengine::raster::Texture, per_m: f32, r: &mut Gpu3D| Material {
            texture: Some(r.add_texture(&tex)),
            world_uv: true,
            uv_scale: Vec2::splat(per_m),
            ..m
        };
        let v = Vec2::new;
        let bark = textured(
            look(grain, 0.12, Vec3::new(0.3, 0.2, 0.12), GlyphMapping::Surface),
            texgen::bark(64, 3),
            2.0,
            &mut r,
        );
        let leaves_m = textured(
            look(leaves, 0.22, Vec3::new(0.2, 0.46, 0.2), GlyphMapping::Surface),
            texgen::foliage(128, 5),
            0.8,
            &mut r,
        );
        let needles = textured(
            look(leaves, 0.2, Vec3::new(0.12, 0.36, 0.2), GlyphMapping::Surface),
            texgen::foliage(128, 6),
            1.0,
            &mut r,
        );
        let stone = textured(
            look(stones, 0.12, Vec3::new(0.32, 0.31, 0.33), GlyphMapping::Box),
            texgen::rock(128, 7),
            1.0,
            &mut r,
        );
        let wood = textured(
            look(grain, 0.08, Vec3::new(0.35, 0.22, 0.12), GlyphMapping::Box),
            texgen::planks(128, 6, 2),
            1.2,
            &mut r,
        );
        let props = Props {
            rod: r.upload(&Mesh::cylinder(1.0, 1.0, 10)),
            ball: r.upload(&Mesh::sphere(1.0, 14, 9)),
            pine: r.upload(&Mesh::lathe(
                &[v(0.0, 0.0), v(1.0, 0.0), v(0.45, 0.55), v(0.75, 0.55), v(0.3, 1.0), v(0.5, 1.0), v(0.0, 1.6)],
                12,
            )),
            cube: r.upload(&Mesh::cube(1.0)),
            bark,
            leaves: leaves_m,
            needles,
            stone,
            wood,
            glass: Material { emissive: Vec3::new(1.5, 0.85, 0.3), ..Material::color(Vec3::new(1.0, 0.8, 0.4)) },
        };

        let ground = Material {
            splat: Some(Splat::new(&[
                SplatLayer::new(grass, Vec3::new(0.2, 0.34, 0.14)).gain(3.0),
                SplatLayer::new(dirt, Vec3::new(0.34, 0.28, 0.18)).gain(2.6),
                SplatLayer::new(stones, Vec3::new(0.36, 0.35, 0.36)).gain(1.6),
                SplatLayer::new(snow, Vec3::new(0.8, 0.84, 0.92)).gain(1.2),
            ])),
            glyphs: Some(SurfaceGlyphs {
                gain: 3.0,
                ..SurfaceGlyphs::new(grass, 0.35).jitter(3.0).colors(Vec3::splat(1.5), Vec3::splat(0.5))
            }),
            specular: 0.0,
            painted: true,
            ..Material::default()
        };
        let field: Arc<dyn HeightField> = Arc::new(land);
        let mut stream = TerrainStream::with_weights(field, CHUNK, ground, Some(Arc::new(layers)))
            .populate(move |w, parent, key| populate(&props, w, parent, key));
        stream.lods = vec![
            ChunkLod { within: 64.0, div: 64 },
            ChunkLod { within: 128.0, div: 32 },
            ChunkLod { within: 224.0, div: 16 },
            ChunkLod { within: 400.0, div: 8 },
        ];
        stream.populate_within = 120.0;
        self.sim.world.insert_resource(SpatialIndex::new(32.0));

        // Load what's around the start before the first frame.
        stream.uploads_per_frame = 64;
        let t = std::time::Instant::now();
        while t.elapsed().as_secs_f32() < 5.0 {
            let s = stream.update(&mut self.sim.world, &mut r, self.fly.position);
            if s.building == 0 && s.uploaded == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        stream.uploads_per_frame = 6;
        self.sim.propagate();
        Ok(Scene { r, stream })
    }

    /// Glide over the land: a slow wandering heading, height following the
    /// ground ahead.
    fn tour(&mut self, dt: f32) {
        self.tour_time += dt;
        let t = self.tour_time;
        let f = &mut self.fly;
        f.yaw = 0.7 * (t * 0.045).sin() + 0.35 * (t * 0.11).sin();
        f.pitch = -0.28;
        let dir = Vec3::new(f.yaw.sin(), 0.0, -f.yaw.cos());
        f.position += dir * 14.0 * dt;
        let p = f.position;
        let ahead = [0.0, 15.0, 30.0, 45.0]
            .map(|k| land(p.x + dir.x * k, p.z + dir.z * k))
            .into_iter()
            .fold(f32::MIN, f32::max);
        f.position.y += (ahead + 16.0 - p.y) * (1.0 - (-dt * 1.2).exp());
        f.velocity = Vec3::ZERO;
    }

    /// Light the lanterns nearest the camera (the spatial index finds
    /// them), put the others out.
    fn light_nearest(&mut self) {
        let w = &mut self.sim.world;
        let near: Vec<Entity> =
            w.resource::<SpatialIndex>().nearest(self.fly.position, 90.0, LIT).into_iter().map(|(e, _)| e).collect();
        let lit: Vec<Entity> = w.query_filtered::<Entity, (With<Lamp>, With<LightSource>)>().iter(w).collect();
        for e in lit.into_iter().filter(|e| !near.contains(e)) {
            w.entity_mut(e).remove::<LightSource>();
        }
        for &e in &near {
            if w.get::<LightSource>(e).is_none()
                && let Ok(mut e) = w.get_entity_mut(e)
            {
                e.insert(LightSource(Light::Point { pos: Vec3::ZERO, color: LAMP, range: 14.0 }));
            }
        }
        self.lit = near.len();
    }

    /// Stream, light and draw into a layer of `px` pixels over `view`.
    fn render(&mut self, s: &mut Grid, view: Rect, px: (u32, u32)) -> Option<(aengine::gpu3d::Layer, usize)> {
        let (letters, ascii) = (self.letters, self.style.clone());
        let sc = self.scene.as_mut()?;
        self.stats = sc.stream.update(&mut self.sim.world, &mut sc.r, self.fly.position);
        let r = &mut sc.r;
        self.fly.apply(&mut r.camera);
        r.camera.far = 700.0;
        r.render_scale = match self.resolution {
            None => self.auto.scale(),
            Some(i) => RESOLUTIONS[i],
        };
        // Auto resolution lowers the painted ground first.
        r.painted_scale = if self.resolution.is_none() { self.auto.painted() } else { 1.0 };
        if letters {
            r.fine_letters = self.fine;
            // (Grid letters: last frame's cells, the CPU never waits.)
            r.pipelined_letters = self.pipelined;
            r.fit_hybrid(view, px);
        } else {
            r.fit_pixels(view, px);
        }
        r.time = self.sim.time().elapsed() as f32;
        r.ambient = Vec3::new(0.13, 0.14, 0.22);
        r.bloom = Some(Bloom { threshold: 0.55, radius: 0.04, strength: 1.6 });
        r.fog = self.fog.then_some(Fog { color: Vec3::new(0.02, 0.025, 0.06), density: 0.012, start: 70.0 });
        // Shadows where the camera looks: the map's square reaches from
        // a little behind the camera to 100 m ahead, fading out at its edge.
        let ahead = self.fly.position + Vec3::new(self.fly.yaw.sin(), 0.0, -self.fly.yaw.cos()) * 45.0;
        r.shadow = Some(Shadow {
            center: Vec3::new(ahead.x, land(ahead.x, ahead.z), ahead.z),
            radius: 60.0,
            resolution: 2048,
            ..Shadow::default()
        });
        r.lights = vec![Light::Directional {
            dir: Vec3::new(0.4, -0.7, 0.55).normalize(),
            color: Vec3::new(0.85, 0.92, 1.25),
        }];
        r.begin(Vec3::new(0.01, 0.012, 0.03));
        let drawn = draw_world(&mut self.sim.world, r);
        Some(((if letters { r.render_hybrid(s, &ascii).ok()? } else { r.render_layer() }), drawn.lights))
    }
}

impl Game for Expanse {
    fn update(&mut self, ctx: &mut Ctx) {
        if self.scene.is_none() && self.error.is_none() {
            match ctx.gpu().map(Gpu3D::with_context) {
                Some(Ok(r)) => match self.build(r) {
                    Ok(s) => self.scene = Some(s),
                    Err(e) => self.error = Some(e),
                },
                Some(Err(e)) => self.error = Some(e),
                None => self.error = Some("expanse needs the GPU window (run without --term)".into()),
            }
        }
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        if ctx.pressed(Key::Char('t')) {
            self.tour = !self.tour;
        }
        if ctx.pressed(Key::Char('o')) {
            self.fog = !self.fog;
        }
        if ctx.pressed(Key::Char('c'))
            && let Some(sc) = &mut self.scene
        {
            sc.r.cull = !sc.r.cull;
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
        let axis = |plus: &[Key], minus: &[Key]| {
            let held = |keys: &[Key]| keys.iter().any(|k| ctx.down(*k));
            held(plus) as i32 as f32 - held(minus) as i32 as f32
        };
        let forward = axis(&[Key::Char('w'), Key::Up], &[Key::Char('s'), Key::Down]);
        let right = axis(&[Key::Char('d'), Key::Right], &[Key::Char('a'), Key::Left]);
        let up = axis(&[Key::Char('e')], &[Key::Char('z')]);
        if forward != 0.0 || right != 0.0 || up != 0.0 {
            self.tour = false;
        }
        for e in ctx.events() {
            let Event::Mouse(m) = e else { continue };
            match m.kind {
                MouseKind::Down(MouseButton::Left) => self.drag = Some(m.pos),
                MouseKind::Drag(MouseButton::Left) => {
                    if let Some(last) = self.drag {
                        let d = m.pos - last;
                        self.tour = false;
                        self.fly.rotate(d.x as f32 * 0.02, -d.y as f32 * 0.035);
                    }
                    self.drag = Some(m.pos);
                }
                MouseKind::Up(_) => self.drag = None,
                MouseKind::ScrollUp => self.fly.speed_by(1.25),
                MouseKind::ScrollDown => self.fly.speed_by(0.8),
                _ => {}
            }
        }
        let dt = ctx.dt();
        if self.tour {
            self.tour(dt);
        } else {
            self.fly.update(forward, right, up, dt);
        }
        // Never into the ground.
        let p = self.fly.position;
        self.fly.position.y = p.y.max(land(p.x, p.z) + 1.5);
        if self.scene.is_some() {
            self.sim.frame(dt);
            self.light_nearest();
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
        let Some((layer, lights)) = self.render(s, view, px) else { return };
        ctx.set_backdrop(Some(layer));
        let Some(sc) = &self.scene else { return };
        let st = sc.r.stats;
        let on = |b: bool| if b { "[#8cf]on[/]" } else { "[#678]off[/]" };
        let resolution = match self.resolution {
            None => format!("auto {}%", (self.auto.scale() * 100.0).round()),
            Some(i) => format!("{}%", RESOLUTIONS[i] * 100.0),
        };
        let p = self.fly.position;
        let status = format!(
            " expanse · [#fff]{}[/] fps at [#8cf]{resolution}[/] · chunks [#fff]{}[/] ({} building, {} with content) · \
             {} entities · {} instances drawn, [#fff]{}[/] culled · {}k triangles · {} lanterns lit ({} lights) · \
             at {:.0}, {:.0} ",
            ctx.fps().round(),
            self.stats.loaded,
            self.stats.building,
            self.stats.populated,
            self.sim.world.entities().len(),
            st.instances,
            st.culled,
            st.triangles / 1000,
            self.lit,
            lights,
            p.x,
            p.z,
        );
        let keys = format!(
            " [#fff]t[/] tour {} · [#fff]W A S D[/] / [#fff]arrows[/] fly · [#fff]E Z[/] up, down · [#fff]drag[/] look · \
             [#fff]wheel[/] speed [#8cf]{:.0} m/s[/] · [#fff]c[/] culling {} · [#fff]o[/] fog {} · [#fff]r[/] resolution · \
             [#fff]q[/] quit ",
            on(self.tour),
            self.fly.speed,
            on(sc.r.cull),
            on(self.fog),
        );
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
        Config { title: "a.engine · expanse".into(), cols: 160, rows: 50, fit_window: true, ..Default::default() };
    aengine::run(config, Expanse::new())
}

/// The tour headless at 1080p, frames pipelined as in the app, the
/// stream loading as it goes.
///
///     cargo test --release --example expanse -- --ignored --nocapture
#[cfg(test)]
mod bench {
    use super::*;
    use std::time::Instant;

    fn scene() -> Option<Expanse> {
        let ctx = match aengine::render::gpu::headless_context() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("skipping expanse benchmark: {e}");
                return None;
            }
        };
        let mut e = Expanse::new();
        let r = Gpu3D::with_context(&ctx).unwrap();
        let scene = e.build(r).unwrap();
        e.scene = Some(scene);
        e.resolution = Some(0);
        Some(e)
    }

    /// The world streams in, content appears, lanterns light, and things
    /// out of view are culled.
    #[test]
    fn the_land_streams_in() {
        let Some(mut e) = scene() else { return };
        let view = Rect::new(0, 0, 160, 50);
        for _ in 0..30 {
            e.tour(1.0 / 60.0);
            e.sim.frame(1.0 / 60.0);
            e.light_nearest();
            e.render(&mut Grid::new(view.w, view.h), view, (640, 360));
        }
        let st = e.scene.as_ref().unwrap().r.stats;
        assert!(e.stats.loaded > 100, "{:?}", e.stats);
        assert!(e.stats.populated > 10, "{:?}", e.stats);
        assert!(st.culled > st.instances / 4, "{st:?}");
        eprintln!("{:?} · {st:?} · {} entities, {} lit", e.stats, e.sim.world.entities().len(), e.lit);
    }

    /// A frame to look at: `EXPANSE_SHOT=out.png`, `EXPANSE_AT=<seconds
    /// into the tour>`.
    #[test]
    #[ignore]
    fn snapshot() {
        let Ok(out) = std::env::var("EXPANSE_SHOT") else { return };
        let secs: f32 = std::env::var("EXPANSE_AT").ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let ctx = aengine::render::gpu::headless_context().unwrap();
        let mut e = Expanse::new();
        let scene = e.build(Gpu3D::with_context(&ctx).unwrap()).unwrap();
        e.scene = Some(scene);
        e.resolution = Some(0);
        e.tour(secs);
        e.tour_time = secs;
        for _ in 0..90 {
            e.tour(1.0 / 60.0);
            e.sim.frame(1.0 / 60.0);
            e.light_nearest();
            e.render(&mut Grid::new(240, 68), Rect::new(0, 0, 240, 68), (1920, 1080));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let r = &e.scene.as_ref().unwrap().r;
        let img = aengine::render::gpu::read_texture(&ctx.device, &ctx.queue, r.layer_texture().unwrap()).unwrap();
        img.save_png(&out).unwrap();
    }

    #[test]
    #[ignore]
    fn frame_time() {
        // (name, culling, letters, fine letters); `AE_BENCH_ONLY` picks by name.
        let only = std::env::var("AE_BENCH_ONLY").unwrap_or_default();
        for (name, cull, letters, fine) in [
            ("fine letters", true, true, 2),
            ("grid letters", true, true, 1),
            ("grid waited", true, true, 1),
            ("painted", true, false, 1),
            ("no culling", false, true, 2),
        ] {
            if !only.is_empty() && !name.contains(only.as_str()) {
                continue;
            }
            let Some(mut e) = scene() else { return };
            e.scene.as_mut().unwrap().r.cull = cull;
            (e.letters, e.fine) = (letters, fine);
            e.pipelined = name != "grid waited";
            // `AE_BENCH_RES`: an index into RESOLUTIONS (0 = 100%).
            e.resolution = Some(std::env::var("AE_BENCH_RES").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
            let view = Rect::new(0, 0, 240, 68);
            let frames = 240;
            let mut start = Instant::now();
            for f in 0..frames + 10 {
                if f == 10 {
                    e.scene.as_ref().unwrap().r.wait();
                    start = Instant::now();
                }
                e.tour(1.0 / 60.0);
                e.sim.frame(1.0 / 60.0);
                e.light_nearest();
                e.render(&mut Grid::new(view.w, view.h), view, (1920, 1080));
            }
            e.scene.as_ref().unwrap().r.wait();
            let ms = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
            let st = e.scene.as_ref().unwrap().r.stats;
            eprintln!(
                "{name:<12} {ms:5.1} ms ({:3.0} fps) · {} chunks · {} instances, {} culled · {}k triangles",
                1000.0 / ms,
                e.stats.loaded,
                st.instances,
                st.culled,
                st.triangles / 1000
            );
        }
    }
}
