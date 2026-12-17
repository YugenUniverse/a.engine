//! A 3D scene in letters: the starting point of the "Going 3D" guide
//! (docs/book/src/guides/3d.md) and the `3d` template.
//!
//!     cargo run --release --example tutorial3d
//!
//! Arrows orbit the camera, the wheel zooms. Needs the GPU window.

use aengine::gpu3d::Gpu3D;
use aengine::prelude::*;
use aengine::raster::glam::{Mat4, Quat, Vec3};
use aengine::raster::{Light, Material, Mesh, Orbit, Shadow, Style};

/// What the scene draws: meshes uploaded to the GPU once.
struct Scene {
    gpu: Gpu3D,
    floor: aengine::gpu3d::MeshId,
    rock: aengine::gpu3d::MeshId,
    ring: aengine::gpu3d::MeshId,
}

struct Scene3D {
    scene: Option<Scene>,
    error: Option<String>,
    orbit: Orbit,
    style: Style,
    time: f32,
}

impl Scene3D {
    /// The GPU renderer, on the window's device, with the meshes on it.
    fn start(ctx: &Ctx) -> Result<Scene, String> {
        let device = ctx.gpu().ok_or("this needs the GPU window (run without --term)")?;
        let mut gpu = Gpu3D::with_context(device)?;
        let floor = gpu.upload(&Mesh::plane(16.0, 16));
        let rock = gpu.upload(&Mesh::rock(0.6, 3));
        let ring = gpu.upload(&Mesh::torus(1.0, 0.35, 48, 16));
        Ok(Scene { gpu, floor, rock, ring })
    }
}

impl Game for Scene3D {
    fn update(&mut self, ctx: &mut Ctx) {
        self.time += ctx.dt();
        let turn = 1.5 * ctx.dt();
        if ctx.down(Key::Left) {
            self.orbit.yaw -= turn;
        }
        if ctx.down(Key::Right) {
            self.orbit.yaw += turn;
        }
        // (The camera's pitch: below 0 looks down, from above.)
        if ctx.down(Key::Up) {
            self.orbit.pitch = (self.orbit.pitch - turn).max(-1.4);
        }
        if ctx.down(Key::Down) {
            self.orbit.pitch = (self.orbit.pitch + turn).min(-0.05);
        }
        for e in ctx.events() {
            if let Event::Mouse(MouseEvent { kind: MouseKind::ScrollUp, .. }) = e {
                self.orbit.distance = (self.orbit.distance * 0.9).max(3.0);
            }
            if let Event::Mouse(MouseEvent { kind: MouseKind::ScrollDown, .. }) = e {
                self.orbit.distance = (self.orbit.distance * 1.1).min(30.0);
            }
        }
        if ctx.pressed(Key::Escape) {
            ctx.quit();
        }
    }

    fn draw(&mut self, ctx: &Ctx, screen: &mut Grid) {
        if self.scene.is_none() && self.error.is_none() {
            match Scene3D::start(ctx) {
                Ok(s) => self.scene = Some(s),
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(e) = &self.error {
            screen.print(pt(1, 1), e, Rgba::WHITE, rgb(120, 20, 20));
            return;
        }
        let (Some(s), Some(px)) = (&mut self.scene, ctx.layer_px()) else { return };
        let r = &mut s.gpu;

        // Where the picture goes, and from where it is seen.
        r.fit_hybrid_in(screen.rect(), (screen.width(), screen.height()), px);
        self.orbit.apply(&mut r.camera);

        // Moonlight with shadows, and a warm lantern going round.
        let t = self.time;
        let lantern = Vec3::new(3.0 * t.cos(), 1.2, 3.0 * t.sin());
        r.lights = vec![
            Light::Directional { dir: Vec3::new(-0.4, -1.0, -0.3).normalize(), color: Vec3::new(0.6, 0.65, 0.9) },
            Light::Point { pos: lantern, color: Vec3::new(1.6, 1.0, 0.5), range: 7.0 },
        ];
        r.shadow = Some(Shadow { center: Vec3::ZERO, radius: 8.0, ..Shadow::default() });

        // The frame: begin, draw everything, render.
        r.begin(Vec3::new(0.01, 0.01, 0.03));
        r.draw(s.floor, Mat4::IDENTITY, &Material::color(Vec3::new(0.16, 0.14, 0.12)));
        let stone = Material::color(Vec3::new(0.6, 0.6, 0.65));
        for k in 0..7 {
            let a = k as f32 / 7.0 * std::f32::consts::TAU;
            r.draw(s.rock, Mat4::from_translation(Vec3::new(5.0 * a.cos(), 0.3, 5.0 * a.sin())), &stone);
        }
        let spin =
            Mat4::from_rotation_translation(Quat::from_rotation_x(t * 0.7) * Quat::from_rotation_z(t), Vec3::Y * 1.6);
        r.draw(s.ring, spin, &Material::color(Vec3::new(0.9, 0.6, 0.3)));
        match r.render_hybrid(screen, &self.style) {
            Ok(layer) => ctx.set_backdrop(Some(layer)),
            Err(e) => self.error = Some(e),
        }

        screen.print(pt(1, 0), "arrows: orbit · wheel: zoom · esc: quit", Rgba::GRAY, Rgba::TRANSPARENT);
    }
}

fn main() -> std::io::Result<()> {
    let config =
        Config { title: "a.engine · 3D".into(), cols: 160, rows: 60, fit_window: true, zoom: 1, ..Default::default() };
    let orbit = Orbit { target: Vec3::Y * 0.8, distance: 11.0, yaw: 0.6, pitch: -0.45, ..Orbit::default() };
    // Letters, brightened or darkened to suit what is on screen.
    let style = Style { auto_exposure: Some(Default::default()), ..Style::letters() };
    let game = Scene3D { scene: None, error: None, orbit, style, time: 0.0 };
    aengine::run(config, game)
}
