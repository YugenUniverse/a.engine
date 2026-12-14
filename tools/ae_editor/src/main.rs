//! `ae_editor`: build a scene from the engine's own parts and save it.
//!
//!     cargo run --release -p ae_editor                  # a starter scene
//!     cargo run --release -p ae_editor -- yard.ron      # open (or start) a file
//!
//! The scene file is a prefab: a game loads it with the same names
//! (meshes `cube`, `ball`, `pillar`, `post`, `ring`, `rock`; glyph sets
//! `grain`, `soil`, `stones`, `leaves`, `letters`) and
//! `SceneRegistry::load_file`. The palette holds the engine's parts and
//! every prefab file in a `prefabs` folder beside the scene.
//!
//! Click to select (or in the list); w e r move, turn, scale; drag the
//! gizmo; arrows and pgup/pgdn nudge (shift: a metre). p places the
//! palette's choice, s scatters it (shift clears), t sculpts the ground
//! (1–4 raise, lower, smooth, flatten), g paints it (1–4 layers); [ ] brush
//! size, { } strength. Right drag orbits, middle pans, the wheel zooms, f
//! looks at the selection. n adds an entity (N: under the selection),
//! ctrl+d copies, del deletes, h hides, F2 names, + adds a component.
//! ctrl+z / ctrl+y undo, redo; ctrl+s save, ctrl+shift+s save as, ctrl+o
//! open; ctrl+q quit.

use std::path::Path;
use std::sync::Arc;

use aengine::script::{Script, ScriptInput, Scripts};

use aengine::world::Time;
use aengine::world::bevy_ecs;
use aengine::world::bevy_ecs::prelude::{Component, Query, Res};
use serde::{Deserialize, Serialize};

use ae_editor::{EditInput, Editor, InScene, PaletteItem, Scene};
use aengine::gpu3d::{Gpu3D, MeshId};
use aengine::prelude::*;
use aengine::raster::glam::{Quat, Vec3};
use aengine::raster::{GlyphSetId, Light, Material, Mesh, Splat, SplatLayer, Style, SurfaceGlyphs};
use aengine::world::bevy_ecs::name::Name;
use aengine::world::bevy_ecs::prelude::{ChildOf, World};
use aengine::world::prelude::{Environment, LightSource, MeshDraw, draw_world};
use aengine::world::{CameraKey, CameraTrack, SceneRegistry, Sim, TerrainPatch, Transform};

/// Turns about its own up axis (degrees a second). Runs while playing.
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Spin {
    speed: f32,
}

impl Default for Spin {
    fn default() -> Self {
        Self { speed: 90.0 }
    }
}

/// Floats up and down `height` metres, `speed` times a second, about
/// where it stood when play began.
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Bob {
    height: f32,
    speed: f32,
    #[serde(skip)]
    base: Option<f32>,
}

impl Default for Bob {
    fn default() -> Self {
        Self { height: 0.25, speed: 0.5, base: None }
    }
}

fn spin(time: Res<Time>, mut q: Query<(&Spin, &mut Transform)>) {
    for (s, mut t) in &mut q {
        t.rotate_local_y(s.speed.to_radians() * time.delta());
    }
}

fn bob(time: Res<Time>, mut q: Query<(&mut Bob, &mut Transform)>) {
    for (mut b, mut t) in &mut q {
        let base = *b.base.get_or_insert(t.translation.y);
        t.translation.y = base + b.height * (time.elapsed() as f32 * b.speed * std::f32::consts::TAU).sin();
    }
}

/// A file and when it last changed.
type Stamp = (std::path::PathBuf, Option<std::time::SystemTime>);

struct App {
    sim: Sim,
    ed: Editor,
    gpu: Option<(Gpu3D, Arc<SceneRegistry>, Parts)>,
    was_playing: bool,
    file: Option<String>,
    error: Option<String>,
    style: Style,
    /// The prefab files' folder, what was in it (names and times), and how
    /// many palette items come before them (the engine's parts).
    prefabs: Option<(std::path::PathBuf, Vec<Stamp>, usize)>,
    scan: f32,
}

/// What the starter scene and the palette are made of.
#[derive(Clone, Copy)]
struct Parts {
    cube: MeshId,
    ball: MeshId,
    pillar: MeshId,
    post: MeshId,
    ring: MeshId,
    rock: MeshId,
    grain: GlyphSetId,
    soil: GlyphSetId,
    stones: GlyphSetId,
    leaves: GlyphSetId,
    letters: GlyphSetId,
}

fn mat(color: Vec3, set: GlyphSetId, size: f32) -> Material {
    Material { glyphs: Some(SurfaceGlyphs::new(set, size)), ..Material::color(color) }
}

impl Parts {
    /// Grass, dirt, rock and sand, painted.
    fn ground(&self) -> Material {
        Material {
            glyphs: Some(SurfaceGlyphs::new(self.grain, 0.12)),
            splat: Some(Splat::new(&[
                // Dim green grass, bright warm dirt, cool grey rock, pale sand:
                // apart in hue and brightness, so they part in letters too.
                SplatLayer::new(self.grain, Vec3::new(0.16, 0.38, 0.12)),
                SplatLayer::new(self.soil, Vec3::new(0.85, 0.5, 0.22)).gain(1.3),
                SplatLayer::new(self.stones, Vec3::new(0.55, 0.6, 0.75)).gain(0.9),
                SplatLayer::new(self.soil, Vec3::new(1.0, 0.92, 0.6)).gain(1.4),
            ])),
            ..Material::color(Vec3::ONE)
        }
    }

    /// The palette: one-entity things and a few made of parts.
    fn palette(&self, reg: &SceneRegistry) -> Vec<PaletteItem> {
        let wood = mat(Vec3::new(0.62, 0.42, 0.22), self.letters, 0.1);
        let bark = mat(Vec3::new(0.42, 0.28, 0.16), self.soil, 0.09);
        let leaf = mat(Vec3::new(0.25, 0.62, 0.3), self.leaves, 0.09);
        let stone = mat(Vec3::new(0.5, 0.5, 0.56), self.stones, 0.1);
        let pale = mat(Vec3::new(0.78, 0.76, 0.7), self.stones, 0.1);
        let item = |name: &str, build: &dyn Fn(&mut World) -> aengine::world::bevy_ecs::prelude::Entity| {
            let mut w = World::new();
            let e = build(&mut w);
            PaletteItem::new(name, reg.capture(&w, &[e]))
        };
        let one = |name: &'static str, t: Transform, d: MeshDraw| {
            item(name, &move |w: &mut World| w.spawn((t, Name::new(name), d)).id())
        };
        let p = *self;
        vec![
            one("crate", Transform::from_xyz(0.0, 0.5, 0.0), MeshDraw::new(p.cube, wood)),
            one("boulder", Transform::from_xyz(0.0, 0.25, 0.0), MeshDraw::new(p.rock, stone)),
            one(
                "stone",
                Transform::from_xyz(0.0, 0.08, 0.0).with_scale(Vec3::splat(0.3)),
                MeshDraw::new(p.rock, stone),
            ),
            one(
                "bush",
                Transform::from_xyz(0.0, 0.3, 0.0).with_scale(Vec3::new(1.2, 0.8, 1.2)),
                MeshDraw::new(p.ball, leaf),
            ),
            one("pillar", Transform::from_xyz(0.0, 1.0, 0.0), MeshDraw::new(p.pillar, pale)),
            item("ring", &move |w: &mut World| {
                w.spawn((
                    Transform::from_xyz(0.0, 0.8, 0.0),
                    Name::new("ring"),
                    MeshDraw::new(p.ring, mat(Vec3::new(0.85, 0.65, 0.3), p.letters, 0.08)),
                    Spin::default(),
                    Bob::default(),
                ))
                .id()
            }),
            item("tree", &move |w: &mut World| {
                let trunk =
                    w.spawn((Transform::from_xyz(0.0, 0.9, 0.0), Name::new("tree"), MeshDraw::new(p.post, bark))).id();
                w.spawn((
                    Transform::from_xyz(0.0, 1.3, 0.0).with_scale(Vec3::new(2.0, 1.7, 2.0)),
                    Name::new("crown"),
                    MeshDraw::new(p.ball, leaf),
                    ChildOf(trunk),
                ));
                trunk
            }),
            item("lamp post", &move |w: &mut World| {
                let post = w
                    .spawn((
                        Transform::from_xyz(0.0, 0.9, 0.0),
                        Name::new("lamp post"),
                        MeshDraw::new(p.post, mat(Vec3::new(0.3, 0.3, 0.34), p.stones, 0.08)),
                    ))
                    .id();
                w.spawn((
                    Transform::from_xyz(0.0, 1.0, 0.0).with_scale(Vec3::splat(0.3)),
                    Name::new("flame"),
                    MeshDraw::new(
                        p.ball,
                        Material {
                            emissive: Vec3::new(1.0, 0.7, 0.3),
                            ..mat(Vec3::new(1.0, 0.8, 0.4), p.letters, 0.06)
                        },
                    ),
                    LightSource::default(),
                    ChildOf(post),
                ));
                post
            }),
            item("firefly", &move |w: &mut World| {
                w.spawn((
                    Transform::from_xyz(0.0, 1.2, 0.0).with_scale(Vec3::splat(0.15)),
                    Name::new("firefly"),
                    MeshDraw::new(
                        p.ball,
                        Material {
                            emissive: Vec3::new(0.8, 1.0, 0.3),
                            ..mat(Vec3::new(0.9, 1.0, 0.4), p.letters, 0.05)
                        },
                    ),
                    LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(0.9, 1.0, 0.35), range: 3.0 }),
                    Script::new("firefly.rhai"),
                ))
                .id()
            }),
            item("sentry", &move |w: &mut World| {
                w.spawn((
                    Transform::from_xyz(0.0, 0.6, 0.0).with_scale(Vec3::new(0.5, 1.2, 0.5)),
                    Name::new("sentry"),
                    MeshDraw::new(p.cube, mat(Vec3::new(0.75, 0.3, 0.3), p.letters, 0.08)),
                    Script::new("sentry.rhai").with("reach", 4.0),
                ))
                .id()
            }),
            item("light", &|w: &mut World| {
                w.spawn((Transform::from_xyz(0.0, 1.5, 0.0), Name::new("light"), LightSource::default())).id()
            }),
        ]
    }
}

impl App {
    /// Meshes and glyph sets onto the GPU, named for the scene file.
    fn setup(ctx: &Ctx) -> Result<(Gpu3D, Arc<SceneRegistry>, Parts), String> {
        let gpu = ctx.gpu().ok_or("ae_editor needs the GPU window (run without --term)")?;
        let mut r = Gpu3D::with_context(gpu)?;
        let parts = Parts {
            cube: r.upload(&Mesh::cube(1.0)),
            ball: r.upload(&Mesh::sphere(0.5, 32, 16)),
            pillar: r.upload(&Mesh::cylinder(0.35, 2.0, 24)),
            post: r.upload(&Mesh::cylinder(0.12, 1.8, 12)),
            ring: r.upload(&Mesh::torus(0.6, 0.18, 40, 16)),
            rock: r.upload(&Mesh::rock(0.6, 21)),
            grain: r.add_glyph_set_weighted(" .:-=+*#%@", 1.4)?,
            soil: r.add_glyph_set_weighted(" .,'`:;-~=+*o%#", 1.2)?,
            stones: r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8", 1.5)?,
            leaves: r.add_glyph_set_weighted(" .:*&%@", 1.3)?,
            letters: r.add_glyph_set_weighted(" .:-=+*xzcvunroaesdbpq08&$#@", 1.4)?,
        };
        let mut reg = SceneRegistry::new();
        reg.register_default::<Spin>("Spin").register_default::<Bob>("Bob");
        let p = parts;
        for (id, name) in [
            (p.cube, "cube"),
            (p.ball, "ball"),
            (p.pillar, "pillar"),
            (p.post, "post"),
            (p.ring, "ring"),
            (p.rock, "rock"),
        ] {
            reg.name_mesh(id, name);
        }
        for (id, name) in
            [(p.grain, "grain"), (p.soil, "soil"), (p.stones, "stones"), (p.leaves, "leaves"), (p.letters, "letters")]
        {
            reg.name_glyph_set(id, name);
        }
        aengine::script::register(&mut reg);
        Ok((r, Arc::new(reg), parts))
    }

    /// Reads the prefab files again when they change (every second).
    fn rescan_prefabs(&mut self, dt: f32) {
        self.scan -= dt;
        let (Some((dir, seen, parts)), Some((_, reg, _))) = (&mut self.prefabs, &self.gpu) else { return };
        if self.scan > 0.0 {
            return;
        }
        self.scan = 1.0;
        let mut now: Vec<_> = std::fs::read_dir(&*dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "ron"))
            .map(|p| {
                let t = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
                (p, t)
            })
            .collect();
        now.sort();
        if now == *seen {
            return;
        }
        let first = seen.is_empty();
        *seen = now;
        let chosen = self.ed.chosen.and_then(|i| self.ed.palette.get(i)).map(|p| p.name.clone());
        self.ed.palette.truncate(*parts);
        self.ed.palette.extend(Self::prefab_files(reg, dir));
        self.ed.chosen = chosen.and_then(|n| self.ed.palette.iter().position(|p| p.name == n));
        if !first {
            self.ed.say(format!("{}: the palette read again", dir.display()));
        }
    }

    /// The prefab files in `dir` as palette items (those that load).
    fn prefab_files(reg: &SceneRegistry, dir: &Path) -> Vec<PaletteItem> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "ron"))
            .collect();
        files.sort();
        files
            .into_iter()
            .filter_map(|f| match reg.load_file(&f) {
                Ok(prefab) => Some(PaletteItem::new(f.file_stem()?.to_string_lossy(), prefab)),
                Err(e) => {
                    eprintln!("ae_editor: {}: {e}", f.display());
                    None
                }
            })
            .collect()
    }

    /// Rolling ground, painted, with a few things on it, a sun and a lamp.
    fn starter(&mut self, p: Parts) {
        let mut ground = TerrainPatch::flat(28.0, 57, p.ground());
        let n = ground.resolution as usize;
        let step = ground.step();
        for j in 0..n {
            for i in 0..n {
                let (x, z) = (i as f32 * step - 14.0, j as f32 * step - 14.0);
                let hills = (x * 0.35).sin() * (z * 0.28).cos() * 0.5 + ((x + z) * 0.12).sin() * 0.6;
                // Flat in the middle where things stand.
                let k = ((x * x + z * z).sqrt() / 6.0).clamp(0.0, 1.0);
                ground.heights[j * n + i] = hills * k * k;
            }
        }
        // A dirt path through, rock on the far hills.
        for k in 0..40 {
            let t = k as f32 / 39.0;
            ground.paint(-12.0 + 24.0 * t, (t * 5.0).sin() * 2.0 + 3.0, 1.3, 1, 0.9);
        }
        ground.paint(-9.0, -9.0, 4.0, 2, 1.0);
        ground.paint(10.0, -8.0, 3.0, 3, 1.0);
        let w = &mut self.sim.world;
        let on = |x: f32, z: f32, lift: f32| Transform::from_xyz(x, ground.height_at(x, z) + lift, z);
        let things = [
            (
                "crate",
                on(-1.5, 0.0, 0.5).with_rotation(Quat::from_rotation_y(0.4)),
                MeshDraw::new(p.cube, mat(Vec3::new(0.62, 0.42, 0.22), p.letters, 0.1)),
            ),
            ("ball", on(1.2, 0.8, 0.5), MeshDraw::new(p.ball, mat(Vec3::new(0.35, 0.55, 0.85), p.letters, 0.08))),
            ("pillar", on(0.3, -1.8, 1.0), MeshDraw::new(p.pillar, mat(Vec3::new(0.78, 0.76, 0.7), p.stones, 0.1))),
            ("boulder", on(2.6, -1.0, 0.25), MeshDraw::new(p.rock, mat(Vec3::new(0.5, 0.5, 0.56), p.stones, 0.1))),
        ];
        w.spawn((Transform::default(), Name::new("ground"), InScene, ground.clone()));
        for (name, t, d) in things {
            w.spawn((t, Name::new(name), InScene, d));
        }
        w.spawn((
            Transform::default(),
            Name::new("sun"),
            InScene,
            LightSource(Light::Directional { dir: Vec3::new(-0.4, -1.0, -0.3), color: Vec3::new(0.9, 0.85, 0.75) }),
        ));
        w.spawn((Transform::from_xyz(0.0, 1.6, 1.2), Name::new("lamp"), InScene, LightSource::default()));
        w.spawn((Transform::default(), Name::new("air"), InScene, Environment::default()));
        // Two fireflies by the lamp and a sentry pacing the path (scripts:
        // F5 plays them).
        for (i, (x, z)) in [(-0.8, 1.8), (1.0, 2.2)].into_iter().enumerate() {
            w.spawn((
                on(x, z, 1.2).with_scale(Vec3::splat(0.15)),
                Name::new(format!("firefly {}", i + 1)),
                InScene,
                MeshDraw::new(
                    p.ball,
                    Material { emissive: Vec3::new(0.8, 1.0, 0.3), ..mat(Vec3::new(0.9, 1.0, 0.4), p.letters, 0.05) },
                ),
                LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(0.9, 1.0, 0.35), range: 3.0 }),
                Script::new("firefly.rhai"),
            ));
        }
        w.spawn((
            on(-4.0, 3.5, 0.6).with_scale(Vec3::new(0.5, 1.2, 0.5)).with_rotation(Quat::from_rotation_y(-1.4)),
            Name::new("sentry"),
            InScene,
            MeshDraw::new(p.cube, mat(Vec3::new(0.75, 0.3, 0.3), p.letters, 0.08)),
            Script::new("sentry.rhai").with("reach", 6.0),
        ));
        // A slow fly-around (select it, v plays it).
        let track =
            w.spawn((Transform::default(), Name::new("fly-around"), InScene, CameraTrack { looped: Some(3.0) })).id();
        for i in 0..4 {
            let a = i as f32 * std::f32::consts::FRAC_PI_2 + 0.6;
            let at = Vec3::new(a.sin() * 11.0, 4.5 + i as f32 % 2.0, a.cos() * 11.0);
            let cam = aengine::raster::Camera3D::looking_at(at, Vec3::new(0.0, 0.5, 0.0), 55.0);
            let (key, t) = CameraKey::from_camera(&cam, i as f32 * 3.0, at.length());
            w.spawn((t, key, Name::new(format!("key {}", i + 1)), ChildOf(track)));
        }
    }
}

impl Game for App {
    fn update(&mut self, ctx: &mut Ctx) {
        let ctrl_q = ctx.events().iter().any(|e| {
            matches!(e, Event::Key(k) if k.state != KeyState::Released && k.mods.contains(Mods::CTRL) && matches!(k.key, Key::Char('q' | 'Q')))
        });
        if ctrl_q || ctx.events().iter().any(|e| matches!(e, Event::Quit)) {
            ctx.quit();
        }
        // The scene runs only while playing; editing, it holds still. Each
        // play starts the scripts afresh, and the keys are theirs.
        let playing = self.ed.playing();
        if playing
            && !self.was_playing
            && let Some(mut sc) = self.sim.world.get_resource_mut::<Scripts>()
        {
            sc.restart();
        }
        self.was_playing = playing;
        if playing {
            if let Some(mut input) = self.sim.world.get_resource_mut::<ScriptInput>() {
                input.feed(ctx.events());
            }
            self.sim.frame(ctx.dt());
        } else {
            self.sim.propagate();
        }
        if let Some(mut sc) = self.sim.world.get_resource_mut::<Scripts>() {
            let said: Vec<String> = sc.take_errors().into_iter().chain(sc.take_log()).collect();
            if let Some(last) = said.last() {
                self.ed.say(last.clone());
            }
        }
        self.rescan_prefabs(ctx.dt());
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        s.fill(s.rect(), Cell::TRANSPARENT);
        if self.gpu.is_none() && self.error.is_none() {
            match Self::setup(ctx) {
                Ok((r, reg, parts)) => {
                    let palette = parts.palette(&reg);
                    let dir = self.file.as_ref().and_then(|f| Path::new(f).parent().map(Path::to_path_buf));
                    let dir = dir.filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| ".".into()).join("prefabs");
                    self.prefabs = Some((dir, Vec::new(), palette.len()));
                    self.ed.palette = palette;
                    // Scripts: the scene's `scripts` folder (else the engine's
                    // examples), and the mods beside it.
                    let here = self.file.as_ref().and_then(|f| Path::new(f).parent().map(Path::to_path_buf));
                    let here = here.filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| ".".into());
                    let root = match here.join("scripts") {
                        d if d.is_dir() => d,
                        _ => concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/scripts").into(),
                    };
                    let mut scripts = Scripts::new(root, reg.clone());
                    let mods = scripts.load_mods(here.join("mods"));
                    if !mods.is_empty() {
                        self.ed.say(format!("mods: {}", mods.join(", ")));
                    }
                    aengine::script::install(&mut self.sim, scripts);
                    self.gpu = Some((r, reg, parts));
                    let file = self.file.clone();
                    match file {
                        Some(f) if std::path::Path::new(&f).exists() => {
                            let (r, reg, _) = self.gpu.as_mut().expect("just set");
                            let mut sc =
                                Scene { world: &mut self.sim.world, registry: reg, camera: &mut r.camera, aspect: 1.0 };
                            self.ed.open(&mut sc, f.into());
                        }
                        f => {
                            self.starter(parts);
                            self.ed.orbit.distance = 15.0;
                            self.ed.orbit.pitch = -0.65;
                            self.ed.path = f.map(Into::into);
                        }
                    }
                    self.sim.propagate();
                }
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(e) = &self.error {
            s.print(pt(2, 1), e, Rgba::WHITE, rgb(120, 20, 20));
            return;
        }
        let Some(px) = ctx.layer_px() else { return };
        let Some((r, reg, _)) = &mut self.gpu else { return };
        let view = self.ed.viewport(s.size());
        // The camera where the editor holds it, then the picture, then the
        // editor over it (its panels and marks).
        self.ed.orbit.apply(&mut r.camera);
        r.fine_letters = 2;
        r.fit_hybrid_in(view, (s.size().x, s.size().y), px);
        let env = Environment::of(&mut self.sim.world).unwrap_or_default();
        env.apply(r);
        r.lights.clear();
        r.time = self.sim.time().elapsed() as f32;
        r.begin(env.background);
        draw_world(&mut self.sim.world, r);
        match r.render_hybrid(s, &self.style) {
            Ok(layer) => ctx.set_backdrop(Some(layer)),
            Err(e) => self.error = Some(e),
        }
        let cell_w = px.0 as f32 / s.size().x.max(1) as f32;
        let cell_h = px.1 as f32 / s.size().y.max(1) as f32;
        let aspect = view.w as f32 * cell_w / (view.h as f32 * cell_h).max(1.0);
        let mut sc = Scene { world: &mut self.sim.world, registry: reg, camera: &mut r.camera, aspect };
        self.ed.frame(&mut sc, &EditInput::from_ctx(ctx), s, ctx.dt());
    }
}

fn main() -> std::io::Result<()> {
    let file = std::env::args().skip(1).find(|a| !a.starts_with("--"));
    let mut sim = Sim::new();
    sim.add_animation();
    sim.add_update((spin, bob));
    let config = Config {
        title: "ae_editor".into(),
        cols: 160,
        rows: 50,
        fit_window: true,
        zoom_keys: false,
        ..Default::default()
    };
    let style = Style { exposure: 0.6, auto_exposure: Some(Default::default()), ..Style::letters() };
    aengine::run(
        config,
        App {
            sim,
            ed: Editor::new(),
            gpu: None,
            file,
            error: None,
            style,
            prefabs: None,
            scan: 0.0,
            was_playing: false,
        },
    )
}
