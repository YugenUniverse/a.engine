//! The classic spinning donut, rendered by the engine's 3D rasterizer.
//!
//!     cargo run --release --example donut3d
//!
//! Space: next mode (ramp, edges, half blocks, quadrants, braille, shapes)
//! · c: color · q: quit. The smallest 3D example: a mesh, a camera, a light.

use std::sync::Arc;

use aengine::prelude::*;
use aengine::raster::glam::{Mat4, Vec3};
use aengine::raster::{Camera3D, ColorStyle, GlyphSet, Light, Material, Mesh, Mode, Renderer3D, Style, ascii};

struct Donut {
    mesh: Mesh,
    r3d: Renderer3D,
    style: Style,
    /// Last frame's glyphs, so they don't shimmer as the donut turns.
    history: ascii::History,
    mode: usize,
    colored: bool,
}

impl Game for Donut {
    fn update(&mut self, ctx: &mut Ctx) {
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        if ctx.pressed(Key::Char(' ')) {
            self.mode = (self.mode + 1) % Mode::ALL.len();
            self.style.mode = Mode::ALL[self.mode];
        }
        if ctx.pressed(Key::Char('c')) {
            self.colored = !self.colored;
        }
    }

    fn draw(&mut self, ctx: &Ctx, screen: &mut Grid) {
        let t = ctx.time() as f32;
        let view = screen.rect();
        self.r3d.fit(view, self.style.mode.sub(), ctx.cell_aspect());
        self.r3d.begin(Vec3::ZERO);
        let spin = Mat4::from_rotation_x(t * 1.0) * Mat4::from_rotation_z(t * 0.5);
        let color = if self.colored { Vec3::new(1.0, 0.55, 0.2) } else { Vec3::ONE };
        self.r3d.draw(&self.mesh, spin, &Material::color(color));
        self.r3d.end();
        ascii::draw_stable(self.r3d.raster(), screen, view, &self.style, &mut self.history);
        let label = format!(" {} · space: mode · c: color ", self.style.mode.name());
        screen.print(pt(1, 0), &label, Rgba::GRAY, Rgba::TRANSPARENT);
    }
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let mut r3d = Renderer3D::new(1, 1, 1.0);
    r3d.camera = Camera3D::looking_at(Vec3::new(0.0, 0.0, 4.2), Vec3::ZERO, 50.0);
    r3d.lights = vec![Light::Directional { dir: Vec3::new(0.3, -1.0, -0.6).normalize(), color: Vec3::ONE }];
    r3d.ambient = Vec3::splat(0.05);
    let style = Style {
        ramp: ".,-~:;=!*#$@".chars().collect(),
        color: ColorStyle::Full,
        glyphs: Some(Arc::new(GlyphSet::ascii(4, 6))),
        ..Style::default()
    };
    let game = Donut {
        mesh: Mesh::torus(1.0, 0.45, 64, 32),
        r3d,
        style,
        history: ascii::History::new(),
        mode: 0,
        colored: false,
    };
    let config =
        Config { title: "a.engine · donut".into(), cols: 80, rows: 40, fit_window: true, ..Default::default() };
    aengine::run(config, game)
}
