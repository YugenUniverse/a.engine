//! A world of entities (M6): a cart drives round a windmill at night. The
//! cart, its spoked wheels, the hook its lantern swings from, the lantern
//! and its light are a hierarchy of entities, each placed relative to its
//! parent; so are the windmill's sails. Everything moves in fixed steps
//! (60 Hz by default) and is drawn between steps, so dropping the rate to
//! 5 Hz still moves smoothly, until interpolation is switched off.
//!
//!     cargo run --release --example caravan
//!
//! Mouse: drag to orbit, wheel to zoom. f: fixed rate (60 / 20 / 5 Hz) ·
//! i: interpolation · [ ]: time scale · space: pause · .: one step while
//! paused · c: follow the cart · h: hide the lantern · q: quit.
//!
//! Needs the GPU window; in a terminal it says so and quits.

use std::f32::consts::{FRAC_PI_2, TAU};

use aengine::gpu3d::{Gpu3D, MeshId};
use aengine::prelude::*;
use aengine::raster::glam::{Quat, Vec3};
use aengine::raster::{GlyphSetId, Light, Material, Mesh, Orbit, Shadow, SurfaceGlyphs};
use aengine::world::prelude::{
    ChildOf, Component, Entity, GlobalTransform, Hidden, Interpolated, LightSource, MeshDraw, Query, Res, Sim, Time,
    Transform, With, bevy_ecs, draw_world,
};

const ROAD: f32 = 5.0;
const RATES: [f32; 3] = [60.0, 20.0, 5.0];
const SCALES: [f32; 5] = [0.25, 0.5, 1.0, 2.0, 4.0];

/// Drives round the road.
#[derive(Component)]
struct Cart {
    angle: f32,
    speed: f32,
}

/// Turns with the distance its cart covers.
#[derive(Component)]
struct Wheel {
    radius: f32,
}

/// Turns steadily around a local axis.
#[derive(Component)]
struct Spin {
    axis: Vec3,
    rate: f32,
}

/// Swings like a pendulum around local X.
#[derive(Component)]
struct Swing {
    amplitude: f32,
    rate: f32,
}

/// Moved by the fixed step (gets `Interpolated` while interpolation is on).
#[derive(Component)]
struct Moving;

/// The swinging lantern (for hiding it).
#[derive(Component)]
struct Lantern;

fn drive(time: Res<Time>, mut carts: Query<(&mut Cart, &mut Transform)>) {
    for (mut cart, mut t) in &mut carts {
        cart.angle += cart.speed / ROAD * time.delta();
        let a = cart.angle;
        t.translation = Vec3::new(ROAD * a.cos(), 0.0, ROAD * a.sin());
        // Facing along the road (forward is -Z).
        t.rotation = Quat::from_rotation_y(-a);
    }
}

fn roll(time: Res<Time>, carts: Query<&Cart>, mut wheels: Query<(&Wheel, &mut Transform)>) {
    let Some(cart) = carts.iter().next() else { return };
    for (w, mut t) in &mut wheels {
        t.rotate_local_x(-cart.speed * time.delta() / w.radius);
    }
}

fn spin(time: Res<Time>, mut q: Query<(&Spin, &mut Transform)>) {
    for (s, mut t) in &mut q {
        t.rotate_local(s.axis, s.rate * time.delta());
    }
}

fn swing(time: Res<Time>, carts: Query<&Cart>, mut q: Query<(&Swing, &mut Transform)>) {
    // Swings wider the faster the cart goes.
    let pace = carts.iter().next().map_or(1.0, |c| c.speed / 1.4);
    let t_now = time.elapsed() as f32;
    for (s, mut t) in &mut q {
        t.rotation = Quat::from_rotation_x(s.amplitude * pace * (t_now * s.rate).sin());
    }
}

struct Scene {
    r: Gpu3D,
}

struct Caravan {
    scene: Option<Scene>,
    error: Option<String>,
    sim: Sim,
    orbit: Orbit,
    drag: Option<Point>,
    rate: usize,
    scale: usize,
    interpolate: bool,
    follow: bool,
    lantern_hidden: bool,
}

impl Caravan {
    fn new() -> Self {
        let mut sim = Sim::new();
        sim.add_fixed((drive, roll, spin, swing));
        Self {
            scene: None,
            error: None,
            sim,
            orbit: Orbit { distance: 11.0, yaw: 0.5, pitch: -0.45, ..Orbit::default() },
            drag: None,
            rate: 0,
            scale: 2,
            interpolate: true,
            follow: false,
            lantern_hidden: false,
        }
    }

    /// Meshes onto the GPU, then the world's entities.
    fn build(&mut self, mut r: Gpu3D) -> Result<Scene, String> {
        let grain = r.add_glyph_set_weighted(" .:-=+*#%@", 1.4)?;
        let soil = r.add_glyph_set_weighted(" .,'`:;", 1.0)?;
        let leaves = r.add_glyph_set_weighted(" .:*&%@", 1.3)?;
        let cube = r.upload(&Mesh::cube(1.0));
        let disc = r.upload(&Mesh::cylinder(1.0, 1.0, 48));
        let rod = r.upload(&Mesh::cylinder(1.0, 1.0, 12));
        let ball = r.upload(&Mesh::sphere(1.0, 16, 10));

        let w = &mut self.sim.world;
        let look = |set: GlyphSetId, size: f32, color: Vec3| Material {
            // A night scene is dim: a high gain still picks dense glyphs.
            glyphs: Some(SurfaceGlyphs {
                gain: 3.5,
                ..SurfaceGlyphs::new(set, size).jitter(2.0).colors(Vec3::splat(1.5), Vec3::splat(0.3))
            }),
            ..Material::color(color)
        };
        let wood = look(grain, 0.14, Vec3::new(0.55, 0.36, 0.2));
        let dark_wood = look(grain, 0.12, Vec3::new(0.32, 0.2, 0.12));
        let stone = look(grain, 0.3, Vec3::new(0.5, 0.5, 0.55));
        let cloth = look(grain, 0.2, Vec3::new(0.85, 0.82, 0.7));
        let iron = Material { specular: 0.6, shininess: 24.0, ..Material::color(Vec3::new(0.25, 0.25, 0.28)) };
        let mesh = |m: MeshId, mat: Material| MeshDraw::new(m, mat);
        let scaled = |x: f32, y: f32, z: f32, s: Vec3| Transform::from_xyz(x, y, z).with_scale(s);

        // The ground, the moon, trees round the edge (one instanced draw).
        w.spawn((
            scaled(0.0, -0.05, 0.0, Vec3::new(14.0, 0.1, 14.0)),
            mesh(disc, Material { specular: 0.0, ..look(soil, 0.3, Vec3::new(0.2, 0.28, 0.14)) }),
        ));
        w.spawn((
            Transform::default(),
            LightSource(Light::Directional {
                dir: Vec3::new(0.4, -0.7, 0.55).normalize(),
                color: Vec3::new(0.55, 0.62, 0.85),
            }),
        ));
        let crown = look(leaves, 0.25, Vec3::new(0.12, 0.3, 0.12));
        for k in 0..18 {
            let a = k as f32 / 18.0 * TAU + 0.2 * (k as f32 * 2.3).sin();
            let d = 9.0 + 2.5 * (k as f32 * 1.7).sin().abs();
            let tree = w.spawn(Transform::from_xyz(d * a.cos(), 0.0, d * a.sin())).id();
            w.spawn((scaled(0.0, 0.6, 0.0, Vec3::new(0.15, 1.2, 0.15)), mesh(rod, dark_wood), ChildOf(tree)));
            w.spawn((scaled(0.0, 1.7, 0.0, Vec3::splat(0.9)), mesh(ball, crown), ChildOf(tree)));
        }

        // The windmill: tower, cap, and a hub whose four arms carry the sails.
        let mill = w.spawn(Transform::default()).id();
        w.spawn((scaled(0.0, 1.5, 0.0, Vec3::new(0.9, 3.0, 0.9)), mesh(disc, stone), ChildOf(mill)));
        w.spawn((scaled(0.0, 3.2, 0.1, Vec3::new(1.1, 0.5, 1.3)), mesh(cube, dark_wood), ChildOf(mill)));
        let hub = w
            .spawn((Transform::from_xyz(0.0, 3.2, 0.8), Spin { axis: Vec3::Z, rate: 0.9 }, Moving, ChildOf(mill)))
            .id();
        w.spawn((
            Transform::from_rotation(Quat::from_rotation_x(FRAC_PI_2)).with_scale(Vec3::new(0.12, 0.2, 0.12)),
            mesh(rod, iron),
            ChildOf(hub),
        ));
        for k in 0..4 {
            let arm =
                w.spawn((Transform::from_rotation(Quat::from_rotation_z(k as f32 * FRAC_PI_2)), ChildOf(hub))).id();
            w.spawn((scaled(0.0, 1.1, 0.0, Vec3::new(0.06, 2.2, 0.06)), mesh(cube, wood), ChildOf(arm)));
            w.spawn((scaled(0.22, 1.35, 0.02, Vec3::new(0.38, 1.6, 0.02)), mesh(cube, cloth), ChildOf(arm)));
        }

        // The cart: a body, four axles turning their spoked wheels, a post
        // with a hook, the lantern swinging from it, and the lantern's light.
        let cart = w.spawn((Transform::from_xyz(ROAD, 0.0, 0.0), Cart { angle: 0.0, speed: 1.4 }, Moving)).id();
        w.spawn((scaled(0.0, 0.55, 0.0, Vec3::new(0.8, 0.3, 1.3)), mesh(cube, wood), ChildOf(cart)));
        w.spawn((scaled(0.38, 0.85, 0.0, Vec3::new(0.05, 0.3, 1.3)), mesh(cube, dark_wood), ChildOf(cart)));
        w.spawn((scaled(-0.38, 0.85, 0.0, Vec3::new(0.05, 0.3, 1.3)), mesh(cube, dark_wood), ChildOf(cart)));
        let radius = 0.32;
        for (x, z) in [(0.48, 0.42), (-0.48, 0.42), (0.48, -0.42), (-0.48, -0.42)] {
            let axle = w.spawn((Transform::from_xyz(x, radius, z), Wheel { radius }, Moving, ChildOf(cart))).id();
            // Cylinders stand along Y: lie the wheel along the axle (X).
            let rim =
                Transform::from_rotation(Quat::from_rotation_z(FRAC_PI_2)).with_scale(Vec3::new(radius, 0.06, radius));
            w.spawn((rim, mesh(disc, dark_wood), ChildOf(axle)));
            for s in [Vec3::new(0.08, radius * 2.1, 0.06), Vec3::new(0.08, 0.06, radius * 2.1)] {
                w.spawn((Transform::from_scale(s), mesh(cube, wood), ChildOf(axle)));
            }
        }
        w.spawn((scaled(0.0, 1.2, 0.55, Vec3::new(0.04, 1.1, 0.04)), mesh(rod, dark_wood), ChildOf(cart)));
        w.spawn((scaled(0.0, 1.72, 0.4, Vec3::new(0.04, 0.04, 0.34)), mesh(cube, dark_wood), ChildOf(cart)));
        let hook = w
            .spawn((Transform::from_xyz(0.0, 1.72, 0.25), Swing { amplitude: 0.5, rate: 3.1 }, Moving, ChildOf(cart)))
            .id();
        w.spawn((scaled(0.0, -0.12, 0.0, Vec3::new(0.01, 0.24, 0.01)), mesh(rod, iron), ChildOf(hook)));
        let glow = Material { emissive: Vec3::new(1.6, 0.9, 0.35), ..Material::color(Vec3::new(1.0, 0.8, 0.4)) };
        w.spawn((
            scaled(0.0, -0.3, 0.0, Vec3::splat(0.09)),
            mesh(ball, glow),
            LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(2.2, 1.2, 0.45), range: 6.0 }),
            Lantern,
            ChildOf(hook),
        ));
        self.set_interpolation(true);
        self.sim.propagate();
        Ok(Scene { r })
    }

    fn set_interpolation(&mut self, on: bool) {
        let w = &mut self.sim.world;
        let movers: Vec<Entity> = w.query_filtered::<Entity, With<Moving>>().iter(w).collect();
        for e in movers {
            if on {
                w.entity_mut(e).insert(Interpolated::default());
            } else {
                w.entity_mut(e).remove::<Interpolated>();
            }
        }
    }

    fn set_lantern_hidden(&mut self, hidden: bool) {
        let w = &mut self.sim.world;
        let lanterns: Vec<Entity> = w.query_filtered::<Entity, With<Lantern>>().iter(w).collect();
        for e in lanterns {
            if hidden {
                w.entity_mut(e).insert(Hidden);
            } else {
                w.entity_mut(e).remove::<Hidden>();
            }
        }
    }

    fn cart_position(&mut self) -> Option<Vec3> {
        let w = &mut self.sim.world;
        w.query_filtered::<&GlobalTransform, With<Cart>>().iter(w).next().map(|g| g.translation())
    }
}

impl Game for Caravan {
    fn update(&mut self, ctx: &mut Ctx) {
        if self.scene.is_none() && self.error.is_none() {
            match ctx.gpu().map(Gpu3D::with_context) {
                Some(Ok(r)) => match self.build(r) {
                    Ok(s) => self.scene = Some(s),
                    Err(e) => self.error = Some(e),
                },
                Some(Err(e)) => self.error = Some(e),
                None => self.error = Some("caravan needs the GPU window (run without --term)".into()),
            }
        }
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        if ctx.pressed(Key::Char('f')) {
            self.rate = (self.rate + 1) % RATES.len();
            self.sim.time_mut().fixed_step = 1.0 / RATES[self.rate];
        }
        if ctx.pressed(Key::Char('i')) {
            self.interpolate = !self.interpolate;
            self.set_interpolation(self.interpolate);
        }
        if ctx.pressed(Key::Char('[')) {
            self.scale = self.scale.saturating_sub(1);
        }
        if ctx.pressed(Key::Char(']')) {
            self.scale = (self.scale + 1).min(SCALES.len() - 1);
        }
        self.sim.time_mut().scale = SCALES[self.scale];
        if ctx.pressed(Key::Char(' ')) {
            let mut t = self.sim.time_mut();
            t.paused = !t.paused;
        }
        if ctx.pressed(Key::Char('.')) {
            self.sim.time_mut().step_once();
        }
        if ctx.pressed(Key::Char('c')) {
            self.follow = !self.follow;
            self.orbit.distance = if self.follow { 5.0 } else { 11.0 };
        }
        if ctx.pressed(Key::Char('h')) {
            self.lantern_hidden = !self.lantern_hidden;
            self.set_lantern_hidden(self.lantern_hidden);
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
        self.orbit.pitch = self.orbit.pitch.clamp(-1.4, -0.05);
        self.orbit.distance = self.orbit.distance.clamp(1.5, 40.0);
        if self.scene.is_some() {
            self.sim.frame(ctx.dt());
        }
        // The camera follows what's drawn (interpolated), so it's as smooth.
        self.orbit.target = match self.follow.then(|| self.cart_position()).flatten() {
            Some(p) => p + Vec3::Y * 0.8,
            None => Vec3::Y * 1.0,
        };
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        s.fill(s.rect(), Cell::TRANSPARENT);
        if let Some(e) = &self.error {
            s.print(pt(2, 1), e, Rgba::WHITE, rgb(120, 20, 20));
            return;
        }
        let Some(px) = ctx.layer_px() else { return };
        let Some(sc) = self.scene.as_mut() else { return };
        let r = &mut sc.r;
        self.orbit.apply(&mut r.camera);
        r.fit_pixels(s.rect(), px);
        r.time = self.sim.time().elapsed() as f32;
        r.ambient = Vec3::new(0.1, 0.11, 0.17);
        r.shadow = Some(Shadow { center: Vec3::ZERO, radius: 9.0, resolution: 1024, ..Shadow::default() });
        r.lights.clear();
        r.begin(Vec3::new(0.01, 0.012, 0.03));
        let drawn = draw_world(&mut self.sim.world, r);
        ctx.set_backdrop(Some(r.render_layer()));

        let time = self.sim.time();
        let on = |b: bool| if b { "on" } else { "off" };
        let hud = format!(
            " caravan · [#fff]{}[/] fps · {} entities, {} meshes, {} lights · fixed step [#8cf]{} Hz[/] ([#fff]f[/]) · \
             interpolation [#8cf]{}[/] ([#fff]i[/]) · time [#8cf]×{}[/] ([#fff][ ][/]) · {} ([#fff]space[/], [#fff].[/] step) · \
             [#fff]c[/] follow [#8cf]{}[/] · [#fff]h[/] lantern · [#fff]q[/] quit ",
            ctx.fps().round(),
            self.sim.world.entities().len(),
            drawn.meshes,
            drawn.lights,
            RATES[self.rate],
            on(self.interpolate),
            SCALES[self.scale],
            if time.paused {
                format!("[#f84]paused[/], step {}", time.ticks())
            } else {
                format!("step {}", time.ticks())
            },
            on(self.follow),
        );
        let bar = Rect::new(0, 0, s.width(), 1);
        s.fill(bar, Cell::new(' ', Rgba::WHITE, Rgba::new(0, 0, 0, 160)));
        s.print_markup(pt(1, 0), &hud, rgb(170, 180, 200), Rgba::TRANSPARENT);
    }
}

fn main() -> std::io::Result<()> {
    let config =
        Config { title: "a.engine · caravan".into(), cols: 160, rows: 50, fit_window: true, ..Default::default() };
    aengine::run(config, Caravan::new())
}
