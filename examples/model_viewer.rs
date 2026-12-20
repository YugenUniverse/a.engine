//! M5 first look: a glTF model with skeletal animation, in glyphs. The
//! Khronos sample Fox (see assets/models/CREDITS.md) trots in a circle
//! through a meadow of a million grass blades under a low moon, cross-fading between its clips; its
//! feet part the grass. A campfire burns in the middle of the circle (GPU
//! particles: flames, embers on the wind, fireflies over the meadow). Three looks for the model (t):
//! - **screen** (default, the reference game's look): tiny glyphs in level
//!   rows on a fixed screen grid, brightness picking each one, colored by
//!   the texture; the dark side falls away to black.
//! - **fur**: glyphs stuck to the skin (along its UVs), bending with it.
//! - **plain**: the textured model, no glyphs.
//!
//!     cargo run --release --example model_viewer [path/to/model.glb | figure]
//!
//! `figure`: our own robed wanderer, built and animated in code
//! (`ae_asset::Humanoid`) instead of loaded from a file.
//!
//! A file loads in the background (`ae_asset::Assets`) and reloads when it
//! changes on disk: export again from your modeller and watch it update.
//!
//! 1 / 2 / 3 (or tab): clip · n: pack of 1 / 8 / 32 foxes (all bent on
//! the GPU) · l: grass level of detail on / off (off: every blade in
//! view, to compare) · r: resolution (auto by default: fewer pixels when
//! the frame gets heavy, to hold 60 fps; or fixed 100 / 75 / 50%) · t: look · [ / ]: glyph size · drag: orbit · wheel:
//! zoom · , / .: this clip's pace (legs and ground speed together, so
//! the feet stay planted) · - / +: slow motion / fast forward (all
//! time) · space: pause · q: quit.
//!
//! Skeletons bend the meshes on the GPU. Needs the GPU window.

use std::f32::consts::TAU;

use aengine::asset::{AssetEventKind, Assets, Handle, Humanoid, Model, Play, Player, Pose};
use aengine::gpu3d::{
    DynamicScale, FieldLayers, FieldPush, GlyphSprite, Gpu3D, GpuModel, GrassLayer, GroundField, MeshId,
    ParticleEmitter, Particles, SpriteField, SpriteLod, SpriteStyle, Wind,
};
use aengine::prelude::*;
use aengine::raster::glam::{Mat4, Vec2, Vec3};
use aengine::raster::{Fog, Follow, GlyphMapping, GlyphSetId, Light, Material, Mesh, Orbit, Shadow, SurfaceGlyphs};

/// The fox, the model shown when none is named.
fn fox_path() -> String {
    aengine::asset_path!("models/fox/fox.glb").to_string_lossy().into_owned()
}
/// Radius of the circle the model walks.
/// (Wide: a 1.5 m fox running a tight circle looks like it skids.)
const PATH: f32 = 5.0;
/// Seconds to cross-fade between clips.
const FADE: f32 = 0.35;
/// Blades in the meadow (a disc `MEADOW` metres across), drawn with a
/// density level of detail.
const GRASS: usize = 1_000_000;
const MEADOW: f32 = 45.0;
/// Pace of the Fox's run clip (see `Viewer::new`).
const RUN_PACE: f32 = 1.7;
/// Pack sizes (n cycles): every fox is bent on the GPU.
const PACKS: [usize; 3] = [1, 8, 32];
/// Dust puffs alive at once (one per footstep, reused in turn).
const DUST_POOL: usize = 24;
/// Fixed render scales (r cycles: auto, then these).
const SCALES: [f32; 3] = [1.0, 0.75, 0.5];
const LOOKS: [&str; 3] = ["screen", "fur", "plain"];

/// What the loaded model needs from the renderer.
struct Scene {
    r: Gpu3D,
    /// The leader, then the rest of the pack (copies posed on their own).
    pack: Vec<GpuModel>,
    ground: MeshId,
    grass: SpriteField,
    grass_set: GlyphSetId,
    fur: GlyphSetId,
    letters: GlyphSetId,
    soil: GlyphSetId,
    /// A campfire in the middle of the circle (GPU particles): flames,
    /// embers on the wind, fireflies over the meadow.
    fire: [Particles; 3],
    sparks: GlyphSetId,
    motes: GlyphSetId,
    /// Dust kicked up by footsteps: a pool of one-shot systems, used in turn.
    dust: Vec<Particles>,
    next_dust: usize,
    puffs: GlyphSetId,
}

struct Viewer {
    /// Solids as letters, one per cell (the converter picks them by
    /// shape and light), strokes and particles free behind them
    /// (`y`: the painted look instead).
    letters: bool,
    /// Letters across each grid cell when `letters` is on (1 or 2).
    fine: u32,
    style: aengine::raster::Style,
    path: String,
    model: Option<Model>,
    /// The model file, loading in the background and reloading when it
    /// changes (none for the figure, made in code).
    assets: Assets,
    file: Option<Handle<Model>>,
    /// The model changed since it was uploaded.
    reupload: bool,
    /// A passing message (reloaded, reload failed) and when it was shown.
    notice: Option<(String, f32)>,
    /// A shader error, shown until it's fixed (the shaders are watched:
    /// edit a `.wgsl` in crates/ae_gpu3d/src and it shows).
    shader_error: Option<String>,
    /// Scale to metres.
    scale: f32,
    /// Per clip: ground speed (m/s) that keeps its feet from sliding, and
    /// the lift (m) that puts its planted feet on the ground.
    strides: Vec<(f32, f32)>,
    /// Current lift, easing between clips like the speed.
    lift: f32,
    scene: Option<Scene>,
    error: Option<String>,
    clip: usize,
    /// One per character (the leader first), each a little out of step:
    /// cross-fades and footstep events.
    players: Vec<Player>,
    /// Where feet landed since the last frame (in the world), for dust.
    footfalls: Vec<Vec3>,
    speed: f32,
    angle: f32,
    rate: f32,
    /// Per clip: playback pace (1 = as authored). Ground speed follows it.
    pace: Vec<f32>,
    /// 0 screen, 1 fur, 2 plain.
    look: usize,
    /// Index into PACKS: how many foxes run.
    pack: usize,
    /// Grass density LOD on (l toggles, to compare).
    lod: bool,
    /// Fixed render scale (index into SCALES), or `None`: automatic, fewer
    /// pixels when the frame gets heavy to hold 60 fps.
    scale_pick: Option<usize>,
    auto: DynamicScale,
    /// Screen glyph height in output pixels.
    glyph_px: f32,
    paused: bool,
    camera: Follow,
    drag: Option<Point>,
    t: f32,
}

impl Viewer {
    fn new(path: String) -> Self {
        let orbit =
            Orbit { distance: 4.0, yaw: 0.6, pitch: -0.35, min_distance: 0.8, max_distance: 20.0, ..Orbit::default() };
        let mut camera = Follow::new(orbit);
        camera.lag = 0.25;
        let mut v = Self {
            letters: true,
            fine: 2,
            style: aengine::raster::Style {
                exposure: 1.0,
                auto_exposure: Some(Default::default()),
                ..aengine::raster::Style::letters()
            },
            path,
            model: None,
            assets: Assets::new(".").hot_reload(true),
            file: None,
            reupload: false,
            notice: None,
            shader_error: None,
            scale: 1.0,
            lift: 0.0,
            strides: Vec::new(),
            scene: None,
            error: None,
            clip: 0,
            players: Vec::new(),
            footfalls: Vec::new(),
            speed: 0.0,
            angle: 0.0,
            rate: 1.0,
            pace: Vec::new(),
            look: 0,
            pack: 0,
            lod: true,
            scale_pick: None,
            auto: DynamicScale::new(60.0),
            glyph_px: 9.0,
            paused: false,
            camera,
            drag: None,
            t: 0.0,
        };
        if v.path == "figure" {
            v.set_model(Humanoid::default().build());
        } else {
            v.file = Some(v.assets.load::<Model>(&v.path));
        }
        v
    }

    /// Take a model (first or reloaded): measure its clips, find its
    /// footsteps, start everyone on the clip playing (or the walk).
    fn set_model(&mut self, mut m: Model) {
        // `AE_ANIMS=library.glb`: clips from an animation pack on the
        // same skeleton.
        if let Some(lib) = std::env::var_os("AE_ANIMS") {
            match Model::load(&lib) {
                Ok(lib) => {
                    m.add_animations_from(&lib);
                }
                Err(e) => eprintln!("AE_ANIMS: {e}"),
            }
        }
        // Footstep events in every clip (from where the feet land).
        for c in 0..m.animations.len() {
            m.mark_footsteps(c);
        }
        // Fit about a metre tall model whatever its units.
        let (lo, hi) = m.bounds();
        let size = (hi - lo).max_element().max(1e-6);
        self.scale = if size > 20.0 { 0.01 } else { 1.0 };
        self.lift = -lo.y * self.scale;
        let scale = self.scale;
        self.strides = (0..m.animations.len())
            .map(|c| {
                let st = m.stride(c);
                (st.speed * scale, -st.ground * scale)
            })
            .collect();
        // The Fox's run is authored slow (a lazy lope at 1x): 1.7x reads
        // as a run, tuned by eye.
        let fox = self.path == fox_path();
        self.pace = m.animations.iter().map(|a| if fox && a.name == "Run" { RUN_PACE } else { 1.0 }).collect();
        // Keep the clip on a reload; start on the walk if there is one.
        let walk = m.animations.iter().position(|a| a.name.eq_ignore_ascii_case("walk")).unwrap_or(0);
        if self.model.is_none() || self.clip >= m.animations.len() {
            self.clip = walk;
        }
        let pace = self.pace.get(self.clip).copied().unwrap_or(1.0);
        self.players = (0..PACKS[PACKS.len() - 1])
            .map(|k| {
                let mut p = Player::new();
                p.play(&m, 0, self.clip, Play::default().speed(pace));
                p.update(&m, k as f32 * 0.37);
                p
            })
            .collect();
        (self.speed, self.lift) = self.strides.get(self.clip).copied().unwrap_or((0.0, self.lift));
        self.reupload = self.model.is_some();
        self.model = Some(m);
    }

    /// Take in finished loads and reloads of the model file.
    fn poll_assets(&mut self) {
        let Some(file) = self.file else { return };
        for e in self.assets.update() {
            if !e.is(file) {
                continue;
            }
            match e.kind {
                AssetEventKind::Failed(err) if self.model.is_none() => self.error = Some(err),
                AssetEventKind::Failed(err) => self.notice = Some((format!("reload failed: {err}"), self.t)),
                kind => {
                    if let Some(m) = self.assets.get(file).cloned() {
                        self.set_model(m);
                    }
                    if kind == AssetEventKind::Reloaded {
                        self.notice = Some(("reloaded from disk".into(), self.t));
                    }
                }
            }
        }
    }

    fn set_clip(&mut self, clip: usize) {
        let Some(m) = &self.model else { return };
        if clip >= m.animations.len() || clip == self.clip {
            return;
        }
        self.clip = clip;
        // In step: gaits begin on the same footfall, so the legs don't
        // scramble in the fade.
        let play = Play::default().fade(FADE).speed(self.pace.get(clip).copied().unwrap_or(1.0)).synced();
        for p in &mut self.players {
            p.play(m, 0, clip, play);
        }
    }

    /// Where the model stands and which way it faces.
    /// Where fox `k` stands and which way it faces: the leader on the
    /// path, the rest behind it in three lanes.
    fn placement(&self, k: usize) -> (Vec3, Vec3) {
        let a = self.angle - (k.div_ceil(3)) as f32 * 1.9 / PATH;
        let radius = PATH + [0.0, -1.3, 1.3][k % 3];
        let pos = Vec3::new(radius * a.cos(), 0.0, radius * a.sin());
        (pos, Vec3::new(-a.sin(), 0.0, a.cos()))
    }
}

impl Scene {
    fn new(mut r: Gpu3D, model: &Model) -> Result<Self, String> {
        let grass_set = r.add_glyph_set_ordered("\\|/", -1.5)?; // hairline blades
        let fur = r.add_glyph_set_weighted(" .,:;~-=+*#%", 1.3)?;
        // Sparse to dense, letters in the middle like the reference.
        let letters = r.add_glyph_set_weighted(" .:-=+*xzcvunroaesdbpq08&$#@", 1.4)?;
        let soil = r.add_glyph_set_weighted(" .,'`:;", 1.0)?;
        // In order over a particle's life: hot, cooling, ash.
        let sparks = r.add_glyph_set_ordered("*+.", 1.0)?;
        let motes = r.add_glyph_set_ordered(".", 1.0)?;
        let puffs = r.add_glyph_set_ordered("o:.", 1.0)?;
        let fire = [
            r.add_particles(&ParticleEmitter::flame(Vec3::ZERO)),
            r.add_particles(&ParticleEmitter::embers(Vec3::Y * 0.3)),
            r.add_particles(&ParticleEmitter::fireflies(Vec3::Y * 0.8, Vec3::new(14.0, 0.6, 14.0))),
        ];
        let dust = (0..DUST_POOL).map(|_| r.add_particles(&ParticleEmitter::dust(Vec3::ZERO))).collect();
        let mut rng = Rng::new(5);
        let grass: Vec<GlyphSprite> = (0..GRASS)
            .map(|_| {
                // (Not in the fire.)
                let (a, d) = (rng.f32() * TAU, 0.5 + (MEADOW - 0.5) * rng.f32().sqrt());
                let shade = rng.range_f32(0.5, 1.2);
                GlyphSprite {
                    pos: Vec3::new(d * a.cos(), 0.0, d * a.sin()),
                    size: rng.range_f32(0.12, 0.26),
                    color: Vec3::new(0.15, 0.4, 0.13) * shade,
                    phase: rng.f32(),
                    glyph: (rng.f32() * 3.0) as u32,
                }
            })
            .collect();
        let mut ground = Mesh::cylinder(MEADOW + 5.0, 0.1, 96);
        ground.transform(Mat4::from_translation(Vec3::Y * -0.1));
        Ok(Self {
            pack: vec![r.upload_model(model)],
            ground: r.upload(&ground),
            grass: r.upload_sprite_field(&grass, 4.0),
            r,
            grass_set,
            fur,
            letters,
            soil,
            fire,
            sparks,
            motes,
            dust,
            next_dust: 0,
            puffs,
        })
    }
}

impl Game for Viewer {
    fn update(&mut self, ctx: &mut Ctx) {
        self.poll_assets();
        if let Some(sc) = &mut self.scene
            && let Some(result) = sc.r.poll_shaders()
        {
            match result {
                Ok(()) => {
                    self.shader_error = None;
                    self.notice = Some(("shaders reloaded".into(), self.t));
                }
                Err(e) => self.shader_error = Some(e),
            }
        }
        if self.scene.is_none()
            && self.error.is_none()
            && let Some(model) = &self.model
        {
            self.reupload = false;
            match ctx.gpu().map(Gpu3D::with_context) {
                Some(Ok(r)) => match Scene::new(r, model) {
                    Ok(mut s) => {
                        // Shader hot reload while developing.
                        if let Err(e) = s.r.watch_shaders(Gpu3D::SHADER_SOURCE_DIR) {
                            self.shader_error = Some(e);
                        }
                        self.scene = Some(s);
                    }
                    Err(e) => self.error = Some(e),
                },
                Some(Err(e)) => self.error = Some(e),
                None => self.error = Some("model_viewer needs the GPU window (run without --term)".into()),
            }
        }
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        let clips = self.model.as_ref().map_or(0, |m| m.animations.len());
        for (i, k) in ['1', '2', '3', '4', '5', '6', '7', '8', '9'].into_iter().enumerate() {
            if ctx.pressed(Key::Char(k)) {
                self.set_clip(i);
            }
        }
        if ctx.pressed(Key::Tab) && clips > 0 {
            self.set_clip((self.clip + 1) % clips);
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
            self.scale_pick = match self.scale_pick {
                None => Some(0),
                Some(i) if i + 1 < SCALES.len() => Some(i + 1),
                Some(_) => None,
            };
        }
        if ctx.pressed(Key::Char('l')) {
            self.lod = !self.lod;
        }
        if ctx.pressed(Key::Char('n')) {
            self.pack = (self.pack + 1) % PACKS.len();
        }
        if ctx.pressed(Key::Char('t')) {
            self.look = (self.look + 1) % LOOKS.len();
        }
        if ctx.pressed(Key::Char('[')) {
            self.glyph_px = (self.glyph_px - 1.0).max(4.0);
        }
        if ctx.pressed(Key::Char(']')) {
            self.glyph_px = (self.glyph_px + 1.0).min(24.0);
        }
        if ctx.pressed(Key::Char('-')) {
            self.rate = (self.rate / 1.5).max(0.1);
        }
        if ctx.pressed_any(&[Key::Char('+'), Key::Char('=')]) {
            self.rate = (self.rate * 1.5).min(3.0);
        }
        if let Some(p) = self.pace.get_mut(self.clip) {
            if ctx.pressed(Key::Char(',')) {
                *p = (*p / 1.1).max(0.3);
            }
            if ctx.pressed(Key::Char('.')) {
                *p = (*p * 1.1).min(4.0);
            }
            if let Some(m) = &self.model {
                let play = Play::default().speed(*p);
                self.players.iter_mut().for_each(|pl| pl.play(m, 0, self.clip, play));
            }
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
                MouseKind::ScrollUp => self.camera.zoom_by(1.0 / 1.15),
                MouseKind::ScrollDown => self.camera.zoom_by(1.15),
                _ => {}
            }
        }
        self.camera.orbit.pitch = self.camera.orbit.pitch.clamp(-1.4, -0.03);
        self.auto.update(ctx.dt());
        let dt = if self.paused { 0.0 } else { ctx.dt().min(0.1) * self.rate };
        self.t += dt;
        let pace = |c: usize| self.pace.get(c).copied().unwrap_or(1.0);
        // Play on; note where each running character's feet land.
        if let Some(m) = &self.model {
            let placed: Vec<Mat4> = (0..PACKS[self.pack])
                .map(|k| {
                    let (pos, ahead) = self.placement(k);
                    Mat4::from_translation(pos + Vec3::Y * self.lift)
                        * Mat4::from_rotation_y(ahead.x.atan2(ahead.z))
                        * Mat4::from_scale(Vec3::splat(self.scale))
                })
                .collect();
            let mut falls = Vec::new();
            for (k, p) in self.players.iter_mut().take(PACKS[self.pack]).enumerate() {
                let step = p.update(m, dt);
                let feet: Vec<usize> = step
                    .events
                    .iter()
                    .filter(|e| e.name == "footstep" && e.weight > 0.5)
                    .filter_map(|e| e.node)
                    .collect();
                if !feet.is_empty() {
                    let world = p.pose(m).world(m);
                    falls.extend(feet.iter().map(|&f| placed[k].transform_point3(world[f].w_axis.truncate())));
                }
            }
            self.footfalls.extend(falls);
        }
        // Ground speed eases toward the clip's, matching the cross-fade.
        let (goal, lift) = self.strides.get(self.clip).copied().unwrap_or((0.0, self.lift));
        let goal = goal * pace(self.clip);
        let ease = 1.0 - (-dt / (FADE * 0.6)).exp();
        self.speed += (goal - self.speed) * ease;
        self.lift += (lift - self.lift) * ease;
        self.angle += self.speed * dt / PATH;
        let (pos, ahead) = self.placement(0);
        self.camera.track(pos + Vec3::Y * 0.35, Some(ahead));
        self.camera.turn = 0.0;
        self.camera.update(ctx.dt());
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        s.fill(s.rect(), Cell::TRANSPARENT);
        if let Some(e) = &self.error {
            s.print(pt(2, 1), e, Rgba::WHITE, rgb(120, 20, 20));
            return;
        }
        if self.model.is_none() {
            s.print(pt(2, 1), &format!("loading {}…", self.path), rgb(170, 180, 200), Rgba::TRANSPARENT);
            return;
        }
        let Some(px) = ctx.layer_px() else { return };
        let view = s.rect();
        let Some(layer) = self.render(s, view, px) else { return };
        ctx.set_backdrop(Some(layer));
        let Some(m) = &self.model else { return };
        let clips: Vec<String> = m
            .animations
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let name = if a.name.is_empty() { format!("clip {}", i + 1) } else { a.name.clone() };
                if i == self.clip {
                    format!("[#fff]{}[/] [#8cf]{name}[/]", i + 1)
                } else {
                    format!("[#fff]{}[/] {name}", i + 1)
                }
            })
            .collect();
        let status = format!(
            " model viewer · [#fff]{}[/] fps · resolution [#8cf]{}[/] · {} · {} triangles · {:.1} m/s · pace [#8cf]{:.2}x[/] · time [#8cf]{:.2}x[/] · \
             grass [#8cf]{}k[/] of {}k blades drawn",
            ctx.fps().round(),
            match self.scale_pick {
                None => format!("auto {}%", (self.auto.scale() * 100.0).round()),
                Some(i) => format!("{}%", (SCALES[i] * 100.0).round()),
            },
            self.path,
            m.meshes.iter().flat_map(|x| &x.primitives).map(|p| p.mesh.triangle_count()).sum::<usize>(),
            self.speed,
            self.pace.get(self.clip).copied().unwrap_or(1.0),
            self.rate,
            self.scene.as_ref().map_or(0, |sc| sc.r.stats.sprites / 1000),
            GRASS / 1000,
        );
        let keys = format!(
            " clip: {} · [#fff]tab[/] next · [#fff]n[/] foxes [#8cf]{}[/] · [#fff]l[/] grass LOD [#8cf]{}[/] · [#fff]r[/] resolution · [#fff]t[/] look [#8cf]{}[/] · [#fff][ ][/] glyph [#8cf]{}px[/] · [#fff]drag[/] orbit · [#fff]wheel[/] zoom · \
             [#fff], .[/] pace · [#fff]- +[/] time · [#fff]space[/] pause · [#fff]q[/] quit ",
            clips.join(" "),
            PACKS[self.pack],
            if self.lod { "on" } else { "off" },
            LOOKS[self.look],
            self.glyph_px,
        );
        let bar = Rect::new(0, 0, s.width(), 2);
        s.fill(bar, Cell::new(' ', Rgba::WHITE, Rgba::new(0, 0, 0, 160)));
        s.print_markup(pt(1, 0), &status, rgb(170, 180, 200), Rgba::TRANSPARENT);
        s.print_markup(pt(1, 1), &keys, rgb(140, 150, 170), Rgba::TRANSPARENT);
        if let Some(e) = &self.shader_error {
            s.print(pt(1, 2), &format!(" shader error: {e} "), Rgba::WHITE, Rgba::new(120, 25, 25, 220));
        } else if let Some((text, at)) = &self.notice
            && self.t - at < 4.0
        {
            s.print(pt(1, 2), &format!(" {text} "), Rgba::WHITE, Rgba::new(30, 60, 90, 200));
        }
    }
}

impl Viewer {
    fn render(&mut self, s: &mut Grid, view: Rect, px: (u32, u32)) -> Option<aengine::gpu3d::Layer> {
        let (letters, ascii) = (self.letters, self.style.clone());
        let model = self.model.as_ref()?;
        let foxes = PACKS[self.pack];
        let poses: Vec<(Pose, (Vec3, Vec3))> =
            (0..foxes).map(|k| (self.players[k].pose(model), self.placement(k))).collect();
        let (pos, _) = poses[0].1;
        let sc = self.scene.as_mut()?;
        if std::mem::take(&mut self.reupload) {
            // Free the old model's GPU memory: the copies, then the original
            // (whose meshes and textures they shared).
            for old in std::mem::take(&mut sc.pack).into_iter().rev() {
                sc.r.free_model(old);
            }
            sc.pack = vec![sc.r.upload_model(model)];
        }
        while sc.pack.len() < foxes {
            let copy = sc.r.copy_model(&sc.pack[0], model);
            sc.pack.push(copy);
        }
        let r = &mut sc.r;
        self.camera.apply(&mut r.camera);
        r.render_scale = match self.scale_pick {
            None => self.auto.scale(),
            Some(i) => SCALES[i],
        };
        // Auto resolution lowers the painted ground first.
        r.painted_scale = if self.scale_pick.is_none() { self.auto.painted() } else { 1.0 };
        if letters {
            r.fine_letters = self.fine;
            // (Grid letters: last frame's cells, the CPU never waits.)
            r.pipelined_letters = true;
            r.fit_hybrid(view, px);
        } else {
            r.fit_pixels(view, px);
        }
        r.time = self.t;
        r.winds = vec![Wind { strength: 0.25, ..Wind::default() }];
        r.lights =
            vec![Light::Directional { dir: Vec3::new(0.4, -0.6, 0.7).normalize(), color: Vec3::new(0.75, 0.8, 1.0) }];
        r.ambient = Vec3::new(0.12, 0.13, 0.2);
        // The campfire's light, flickering.
        let flicker = 1.0 + 0.12 * (self.t * 13.0).sin() + 0.08 * (self.t * 29.0 + 1.3).sin();
        r.lights.push(Light::Point { pos: Vec3::Y * 0.4, color: Vec3::new(2.2, 1.1, 0.4) * flicker, range: 6.0 });
        r.fog = Some(Fog { color: Vec3::new(0.02, 0.025, 0.05), density: 0.04, start: 25.0 });
        r.shadow = Some(Shadow { center: pos, radius: 7.0, resolution: 1024, ..Shadow::default() });
        r.field = Some(GroundField {
            center: Vec2::new(pos.x, pos.z),
            size: 20.0,
            resolution: 256,
            grass: GrassLayer { recovery: 0.25, ..GrassLayer::default() },
            ..GroundField::default()
        });
        for (_, (p, _)) in &poses {
            r.push_field(FieldPush::radial(Vec2::new(p.x, p.z), 0.35, 5.0).on(FieldLayers::GRASS));
        }

        r.begin(Vec3::new(0.02, 0.025, 0.05));
        let sg = |set, size| SurfaceGlyphs::new(set, size);
        r.draw(
            sc.ground,
            Mat4::IDENTITY,
            &Material {
                specular: 0.0,
                field_lit: true,
                painted: true,
                glyphs: Some(sg(sc.soil, 0.1).jitter(1.5).colors(Vec3::splat(1.3), Vec3::splat(0.35))),
                ..Material::color(Vec3::new(0.16, 0.24, 0.12))
            },
        );
        let glyphs = match self.look {
            // Level rows on the screen grid; no paper, so shade is empty.
            0 => Some(
                sg(sc.letters, self.glyph_px)
                    .mapping(GlyphMapping::Screen)
                    .jitter(1.5)
                    .colors(Vec3::splat(1.6), Vec3::ZERO),
            ),
            // Fur glyphs follow the skin's UVs, so they ride along as it bends.
            1 => Some(sg(sc.fur, 0.03).mapping(GlyphMapping::Surface).jitter(2.0)),
            _ => None,
        };
        for ((pose, (pos, ahead)), gpu) in poses.iter().zip(&sc.pack) {
            let placement = Mat4::from_translation(*pos + Vec3::Y * self.lift)
                * Mat4::from_rotation_y(ahead.x.atan2(ahead.z))
                * Mat4::from_scale(Vec3::splat(self.scale));
            r.draw_model_posed(gpu, model, pose, placement, |m| Material { glyphs, ..*m });
        }
        let lod = self.lod.then_some(SpriteLod::default());
        r.draw_sprite_field(&sc.grass, &SpriteStyle { lod, ..SpriteStyle::grass(sc.grass_set, 3) });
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
        let [flame, embers, flies] = sc.fire;
        r.draw_particles(flame, &SpriteStyle::glow(sc.sparks));
        r.draw_particles(embers, &SpriteStyle::glow(sc.sparks));
        r.draw_particles(flies, &SpriteStyle::glow(sc.motes));
        Some(if letters { r.render_hybrid(s, &ascii).ok()? } else { r.render_layer() })
    }
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let path = std::env::args().nth(1).unwrap_or_else(fox_path);
    let config =
        Config {
            title: "a.engine · model viewer".into(), cols: 160, rows: 50, fit_window: true, ..Default::default()
        };
    aengine::run(config, Viewer::new(path))
}
