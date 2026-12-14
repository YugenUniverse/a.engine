//! `ae_editor`: build a scene from the engine's own parts and save it.
//!
//!     cargo run --release -p ae_editor                  # a starter scene
//!     cargo run --release -p ae_editor -- yard.ron      # open (or start) a file
//!
//! The scene file is a prefab: a game loads it with the same names
//! (meshes `cube`, `ball`, `ground`, `pillar`, `ring`, `rock`; glyph sets
//! `grain`, `stones`, `letters`) and `SceneRegistry::load_file`.
//!
//! Click to select (or in the list); w e r move, turn, scale; drag the
//! gizmo; arrows and pgup/pgdn nudge (shift: a metre). Right drag orbits,
//! middle pans, the wheel zooms, f looks at the selection. n adds an
//! entity (N: under the selection), ctrl+d copies, del deletes, h hides,
//! F2 names, + adds a component. ctrl+z / ctrl+y undo, redo; ctrl+s
//! save, ctrl+shift+s save as, ctrl+o open; ctrl+q quit.

use ae_editor::{EditInput, Editor, InScene, Scene};
use aengine::gpu3d::Gpu3D;
use aengine::prelude::*;
use aengine::raster::glam::{Quat, Vec3};
use aengine::raster::{Light, Material, Mesh, Style, SurfaceGlyphs};
use aengine::world::bevy_ecs::name::Name;
use aengine::world::prelude::{LightSource, MeshDraw, draw_world};
use aengine::world::{SceneRegistry, Sim, Transform};

struct App {
    sim: Sim,
    ed: Editor,
    gpu: Option<(Gpu3D, SceneRegistry, Parts)>,
    file: Option<String>,
    error: Option<String>,
    style: Style,
}

/// What the starter scene is made of.
#[derive(Clone, Copy)]
struct Parts {
    cube: aengine::gpu3d::MeshId,
    ball: aengine::gpu3d::MeshId,
    ground: aengine::gpu3d::MeshId,
    pillar: aengine::gpu3d::MeshId,
    ring: aengine::gpu3d::MeshId,
    rock: aengine::gpu3d::MeshId,
    grain: aengine::raster::GlyphSetId,
    stones: aengine::raster::GlyphSetId,
    letters: aengine::raster::GlyphSetId,
}

impl App {
    /// Meshes and glyph sets onto the GPU, named for the scene file.
    fn setup(ctx: &Ctx) -> Result<(Gpu3D, SceneRegistry, Parts), String> {
        let gpu = ctx.gpu().ok_or("ae_editor needs the GPU window (run without --term)")?;
        let mut r = Gpu3D::with_context(gpu)?;
        let parts = Parts {
            cube: r.upload(&Mesh::cube(1.0)),
            ball: r.upload(&Mesh::sphere(0.5, 32, 16)),
            ground: r.upload(&Mesh::plane(24.0, 24)),
            pillar: r.upload(&Mesh::cylinder(0.35, 2.0, 24)),
            ring: r.upload(&Mesh::torus(0.6, 0.18, 40, 16)),
            rock: r.upload(&Mesh::rock(0.6, 21)),
            grain: r.add_glyph_set_weighted(" .:-=+*#%@", 1.4)?,
            stones: r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8", 1.5)?,
            letters: r.add_glyph_set_weighted(" .:-=+*xzcvunroaesdbpq08&$#@", 1.4)?,
        };
        let mut reg = SceneRegistry::new();
        let p = parts;
        for (id, name) in [
            (p.cube, "cube"),
            (p.ball, "ball"),
            (p.ground, "ground"),
            (p.pillar, "pillar"),
            (p.ring, "ring"),
            (p.rock, "rock"),
        ] {
            reg.name_mesh(id, name);
        }
        for (id, name) in [(p.grain, "grain"), (p.stones, "stones"), (p.letters, "letters")] {
            reg.name_glyph_set(id, name);
        }
        Ok((r, reg, parts))
    }

    /// A ground, a few things on it, a sun and a lamp.
    fn starter(&mut self, p: Parts) {
        let w = &mut self.sim.world;
        let mat = |color: Vec3, set, size: f32| Material {
            glyphs: Some(SurfaceGlyphs::new(set, size)),
            ..Material::color(color)
        };
        let mut put = |name: &str, t: Transform, extra: Option<MeshDraw>, light: Option<LightSource>| {
            let mut e = w.spawn((t, Name::new(name.to_string()), InScene));
            if let Some(m) = extra {
                e.insert(m);
            }
            if let Some(l) = light {
                e.insert(l);
            }
        };
        put(
            "ground",
            Transform::default(),
            Some(MeshDraw::new(p.ground, mat(Vec3::new(0.25, 0.32, 0.18), p.grain, 0.12))),
            None,
        );
        put(
            "crate",
            Transform::from_xyz(-1.5, 0.5, 0.0).with_rotation(Quat::from_rotation_y(0.4)),
            Some(MeshDraw::new(p.cube, mat(Vec3::new(0.62, 0.42, 0.22), p.letters, 0.1))),
            None,
        );
        put(
            "ball",
            Transform::from_xyz(1.2, 0.5, 0.8),
            Some(MeshDraw::new(p.ball, mat(Vec3::new(0.35, 0.55, 0.85), p.letters, 0.08))),
            None,
        );
        put(
            "pillar",
            Transform::from_xyz(0.3, 1.0, -1.8),
            Some(MeshDraw::new(p.pillar, mat(Vec3::new(0.75, 0.74, 0.7), p.stones, 0.1))),
            None,
        );
        put(
            "rock",
            Transform::from_xyz(2.6, 0.3, -1.0),
            Some(MeshDraw::new(p.rock, mat(Vec3::new(0.45, 0.45, 0.5), p.stones, 0.1))),
            None,
        );
        put(
            "sun",
            Transform::default(),
            None,
            Some(LightSource(Light::Directional {
                dir: Vec3::new(-0.4, -1.0, -0.3),
                color: Vec3::new(0.9, 0.85, 0.75),
            })),
        );
        put("lamp", Transform::from_xyz(0.0, 1.6, 1.2), None, Some(LightSource::default()));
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
        self.sim.frame(ctx.dt());
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        s.fill(s.rect(), Cell::TRANSPARENT);
        if self.gpu.is_none() && self.error.is_none() {
            match Self::setup(ctx) {
                Ok((r, reg, parts)) => {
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
        r.ambient = Vec3::new(0.1, 0.11, 0.16);
        r.lights.clear();
        r.time = self.sim.time().elapsed() as f32;
        r.begin(Vec3::new(0.01, 0.012, 0.03));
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
    let config = Config {
        title: "ae_editor".into(),
        cols: 160,
        rows: 50,
        fit_window: true,
        zoom_keys: false,
        ..Default::default()
    };
    let style = Style { exposure: 0.6, auto_exposure: Some(Default::default()), ..Style::letters() };
    aengine::run(config, App { sim, ed: Editor::new(), gpu: None, file, error: None, style })
}
