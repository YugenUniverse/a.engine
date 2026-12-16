//! a.engine rope bridge: 2D physics and joints, drawn in letters (runs in
//! a terminal too). A plank bridge hinged between two cliffs, a lantern
//! on a chain, a wrecking ball, a seesaw and a windmill turned by a motor;
//! walk across, drop crates on it all.
//!
//!     cargo run --release --example rope_bridge
//!     cargo run --release --example rope_bridge -- --term
//!
//! Keys: arrows / a d walk · space / w jump · c drop a crate over you ·
//! click drop one there · b swing the wrecking ball · r start again ·
//! q quit.

use aengine::physics::{
    Body, CharacterController, CharacterMove, CharacterState, Collider, Joint, Motor, Physics, Planar, add_physics,
};
use aengine::prelude::*;
use aengine::raster::glam::{Quat, Vec2, Vec3};
use aengine::world::bevy_ecs::entity::Entity;
use aengine::world::{Sim, Transform};

/// The world shown: metres across and up.
const W: f32 = 40.0;
const H: f32 = 22.0;
/// The cliffs' tops and inner edges, and the bridge between.
const CLIFF_TOP: f32 = 8.0;
const LEFT_EDGE: f32 = 13.0;
const RIGHT_EDGE: f32 = 27.0;
const PLANKS: usize = 14;
/// How far the bridge sags in the middle (it is longer than the gap).
const SAG: f32 = 1.2;
const LINK: f32 = 0.45;
/// Friction in the bridge's hinges (newton metres).
const FRICTION: Motor = Motor::Speed { speed: 0.0, max_force: 200.0 };

#[derive(Clone, Debug)]
enum Shape {
    Rect(Vec2),
    Circle(f32),
    Poly(Vec<Vec2>),
}

/// What a thing is drawn as.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Rock,
    Plank,
    Crate,
    Iron,
    Lantern,
    Sail,
}

struct Thing {
    entity: Entity,
    shape: Shape,
    look: Look,
}

/// A chain of links drawn as a line from its anchor.
struct Chain {
    anchor: Vec2,
    links: Vec<Entity>,
}

struct Bridge {
    sim: Sim,
    things: Vec<Thing>,
    chains: Vec<Chain>,
    walker: Entity,
    lantern: Entity,
    ball: Entity,
    facing: f32,
    stride: f32,
    stars: Vec<(Vec2, char)>,
    crates: usize,
}

fn planar_box(sim: &mut Sim, at: Vec2, angle: f32, half: Vec2, density: f32) -> Entity {
    sim.world
        .spawn((
            Transform::from_translation(at.extend(0.0)).with_rotation(Quat::from_rotation_z(angle)),
            Body::Dynamic,
            Planar,
            Collider::rect(half).density(density),
        ))
        .id()
}

impl Bridge {
    fn new() -> Self {
        let mut sim = Sim::new();
        add_physics(&mut sim);
        let mut things = Vec::new();
        let mut chains = Vec::new();
        // The ground and the two cliffs (fixed scenery).
        let mut rock = |sim: &mut Sim, lo: Vec2, hi: Vec2| {
            let (c, half) = ((lo + hi) / 2.0, (hi - lo) / 2.0);
            let e = sim.world.spawn((Transform::from_translation(c.extend(0.0)), Collider::rect(half))).id();
            things.push(Thing { entity: e, shape: Shape::Rect(half), look: Look::Rock });
        };
        rock(&mut sim, Vec2::new(-1.0, -1.0), Vec2::new(W + 1.0, 1.0));
        // (The faces stand a little back from the bridge's hinges: an end
        // plank's corner pressing into the face as it hangs would fight
        // its hinge, and the bridge would never stop trembling.)
        rock(&mut sim, Vec2::new(-1.0, 0.0), Vec2::new(LEFT_EDGE - 0.2, CLIFF_TOP));
        rock(&mut sim, Vec2::new(RIGHT_EDGE + 0.2, 0.0), Vec2::new(W + 1.0, CLIFF_TOP));
        rock(&mut sim, Vec2::new(-2.0, 0.0), Vec2::new(-1.0, H + 4.0));
        rock(&mut sim, Vec2::new(W + 1.0, 0.0), Vec2::new(W + 2.0, H + 4.0));

        // The bridge: planks laid on a sagging curve, each hinged to the one
        // before at their meeting point, the ends to the cliff edges.
        let curve = |t: f32| Vec2::new(LEFT_EDGE + t * (RIGHT_EDGE - LEFT_EDGE), CLIFF_TOP - SAG * 4.0 * t * (1.0 - t));
        let ends: Vec<Vec2> = (0..=PLANKS).map(|i| curve(i as f32 / PLANKS as f32)).collect();
        let mut prev: Option<Entity> = None;
        for w in ends.windows(2) {
            let (a, b) = (w[0], w[1]);
            let d = b - a;
            let half = Vec2::new(d.length() / 2.0 - 0.02, 0.09);
            let plank = planar_box(&mut sim, (a + b) / 2.0, d.y.atan2(d.x), half, 500.0);
            things.push(Thing { entity: plank, shape: Shape::Rect(half), look: Look::Plank });
            // Stiff hinges: a motor holding still with a small force is
            // friction in the joint (the bridge settles instead of swaying
            // on and on).
            let j = Joint::hinge(plank, Vec3::Z).pivot(a.extend(0.0)).motor(FRICTION);
            sim.world.spawn(match prev {
                Some(p) => j.to(p),
                None => j,
            });
            prev = Some(plank);
        }
        if let Some(p) = prev {
            sim.world.spawn(Joint::hinge(p, Vec3::Z).pivot(ends[PLANKS].extend(0.0)).motor(FRICTION));
        }

        // A gallows on the left cliff with a lantern on a chain.
        let beam = Vec2::new(5.0, CLIFF_TOP + 5.0);
        let post = sim
            .world
            .spawn((Transform::from_xyz(3.0, CLIFF_TOP + 2.5, 0.0), Collider::rect(Vec2::new(0.15, 2.5))))
            .id();
        things.push(Thing { entity: post, shape: Shape::Rect(Vec2::new(0.15, 2.5)), look: Look::Plank });
        let arm = sim
            .world
            .spawn((Transform::from_xyz(4.2, CLIFF_TOP + 5.0, 0.0), Collider::rect(Vec2::new(1.3, 0.12))))
            .id();
        things.push(Thing { entity: arm, shape: Shape::Rect(Vec2::new(1.3, 0.12)), look: Look::Plank });
        let (links, lantern) = Self::chain(&mut sim, beam, 5, Vec2::new(0.25, 0.3), 300.0);
        things.push(Thing { entity: lantern, shape: Shape::Rect(Vec2::new(0.25, 0.3)), look: Look::Lantern });
        chains.push(Chain { anchor: beam, links });

        // A crane over the right cliff: a wrecking ball on a long chain,
        // and crates stacked where it swings.
        let hook = Vec2::new(33.0, H - 1.5);
        let ball = {
            let mut prev: Option<Entity> = None;
            let mut links = Vec::new();
            // (Long enough to hang at the crates' height, beside them.)
            let n = 24;
            for i in 1..=n {
                let p = hook - Vec2::Y * LINK * i as f32;
                let r = if i == n { 0.7 } else { 0.06 };
                let density = if i == n { 2500.0 } else { 800.0 };
                let e = sim
                    .world
                    .spawn((
                        Transform::from_translation(p.extend(0.0)),
                        Body::Dynamic,
                        Planar,
                        Collider::circle(r).density(density),
                    ))
                    .id();
                let j = Joint::ball(e).pivot((p + Vec2::Y * LINK).extend(0.0));
                sim.world.spawn(match prev {
                    Some(o) => j.to(o),
                    None => j,
                });
                links.push(e);
                prev = Some(e);
            }
            let ball = *links.last().unwrap();
            // A ball thousands of times heavier than a link stretches a
            // chain of joints (the solver can't hold the ratio): a rope
            // from the hook holds its length, the links hang along it.
            sim.world.spawn(Joint::rope(ball, LINK * n as f32).at(Vec2::ZERO.extend(0.0), hook.extend(0.0)));
            things.push(Thing { entity: ball, shape: Shape::Circle(0.7), look: Look::Iron });
            chains.push(Chain { anchor: hook, links });
            ball
        };
        for row in 0..3 {
            for col in 0..(3 - row) {
                let at = Vec2::new(29.5 + col as f32 * 1.05 + row as f32 * 0.52, CLIFF_TOP + 0.5 + row as f32 * 1.0);
                let c = planar_box(&mut sim, at, 0.0, Vec2::splat(0.48), 400.0);
                things.push(Thing { entity: c, shape: Shape::Rect(Vec2::splat(0.48)), look: Look::Crate });
            }
        }

        // Down in the ravine: a seesaw on a rock wedge, and a windmill
        // turned by a motor.
        let wedge = vec![Vec2::new(-0.8, 0.0), Vec2::new(0.8, 0.0), Vec2::new(0.0, 1.2)];
        let fulcrum = sim.world.spawn((Transform::from_xyz(17.0, 1.0, 0.0), Collider::polygon(&wedge))).id();
        things.push(Thing { entity: fulcrum, shape: Shape::Poly(wedge), look: Look::Rock });
        let saw = planar_box(&mut sim, Vec2::new(17.0, 2.3), 0.0, Vec2::new(2.6, 0.1), 600.0);
        things.push(Thing { entity: saw, shape: Shape::Rect(Vec2::new(2.6, 0.1)), look: Look::Plank });
        sim.world.spawn(Joint::hinge(saw, Vec3::Z).pivot(Vec3::new(17.0, 2.2, 0.0)));

        let hub = Vec2::new(23.0, 3.6);
        // (Drawn only: the turning blades sweep past it.)
        let mill = sim.world.spawn(Transform::from_xyz(23.0, 1.8, 0.0)).id();
        things.push(Thing { entity: mill, shape: Shape::Rect(Vec2::new(0.15, 0.9)), look: Look::Plank });
        let blade = |sim: &mut Sim, angle: f32| planar_box(sim, hub, angle, Vec2::new(1.9, 0.12), 300.0);
        let (b1, b2) = (blade(&mut sim, 0.0), blade(&mut sim, std::f32::consts::FRAC_PI_2));
        for b in [b1, b2] {
            things.push(Thing { entity: b, shape: Shape::Rect(Vec2::new(1.9, 0.12)), look: Look::Sail });
        }
        sim.world.spawn(Joint::fixed(b2).to(b1));
        sim.world.spawn(
            Joint::hinge(b1, Vec3::Z).pivot(hub.extend(0.0)).motor(Motor::Speed { speed: -0.8, max_force: 3000.0 }),
        );

        // The walker, on the left cliff.
        let walker = sim
            .world
            .spawn((
                Transform::from_xyz(8.0, CLIFF_TOP, 0.0),
                CharacterController { radius: 0.3, height: 1.6, mass: 70.0, ..CharacterController::default() },
                Planar,
            ))
            .id();

        let mut rng = Rng::new(7);
        let stars = (0..70)
            .map(|_| {
                let p = Vec2::new(rng.range_f32(0.0, W), rng.range_f32(CLIFF_TOP + 3.0, H));
                (p, ['.', '.', '.', '+', '*'][rng.range(0, 5) as usize])
            })
            .collect();
        Self { sim, things, chains, walker, lantern, ball, facing: 1.0, stride: 0.0, stars, crates: 0 }
    }

    /// A chain of `n` links hanging from `top`, its last link a box of
    /// `half` (a lantern): the links and the box.
    fn chain(sim: &mut Sim, top: Vec2, n: usize, half: Vec2, density: f32) -> (Vec<Entity>, Entity) {
        let mut prev: Option<Entity> = None;
        let mut links = Vec::new();
        for i in 1..=n {
            let p = top - Vec2::Y * LINK * i as f32;
            let last = i == n;
            let collider = if last { Collider::rect(half).density(density) } else { Collider::circle(0.05) };
            let at = if last { p - Vec2::Y * half.y } else { p };
            let e =
                sim.world.spawn((Transform::from_translation(at.extend(0.0)), Body::Dynamic, Planar, collider)).id();
            let pivot = if last { p } else { p + Vec2::Y * LINK };
            let j = Joint::ball(e).pivot(pivot.extend(0.0));
            sim.world.spawn(match prev {
                Some(o) => j.to(o),
                None => j,
            });
            if !last {
                links.push(e);
            }
            prev = Some(e);
        }
        let end = prev.unwrap();
        links.push(end);
        (links, end)
    }

    fn drop_crate(&mut self, at: Vec2) {
        if self.crates >= 40 {
            return;
        }
        self.crates += 1;
        let half = Vec2::splat(0.4);
        let c = planar_box(&mut self.sim, at, 0.3 * (self.crates as f32).sin(), half, 400.0);
        self.things.push(Thing { entity: c, shape: Shape::Rect(half), look: Look::Crate });
    }

    fn pos(&self, e: Entity) -> Vec2 {
        self.sim.world.get::<Transform>(e).map_or(Vec2::ZERO, |t| t.translation.truncate())
    }

    /// Walk (-1..1) and jump, then step the world.
    fn step(&mut self, walk: f32, jump: bool, dt: f32) {
        let mut m = self.sim.world.get_mut::<CharacterMove>(self.walker).unwrap();
        m.velocity = Vec3::X * walk * 3.0;
        m.jump |= jump;
        if walk != 0.0 {
            self.facing = walk.signum();
        }
        self.sim.frame(dt);
        let st = *self.sim.world.get::<CharacterState>(self.walker).unwrap();
        self.stride += st.velocity.x.abs() * dt;
    }
}

/// How the world maps to the screen: cells per metre, below a top bar.
#[derive(Clone, Copy)]
struct View {
    sx: f32,
    sy: f32,
    top: i32,
}

impl View {
    fn new(size: Point) -> Self {
        Self { sx: size.x as f32 / W, sy: (size.y - 2) as f32 / H, top: 2 }
    }

    fn cell(&self, p: Vec2) -> Point {
        pt((p.x * self.sx).floor() as i32, ((H - p.y) * self.sy).floor() as i32 + self.top)
    }

    fn world(&self, c: Point) -> Vec2 {
        Vec2::new((c.x as f32 + 0.5) / self.sx, H - ((c.y - self.top) as f32 + 0.5) / self.sy)
    }
}

/// A stroke glyph for a direction (for planks and chains).
fn stroke(angle: f32) -> char {
    let a = angle.rem_euclid(std::f32::consts::PI);
    match (a / std::f32::consts::FRAC_PI_8) as i32 {
        0 | 7 => '-',
        1 | 2 => '/',
        3 | 4 => '|',
        _ => '\\',
    }
}

fn angle_of(q: Quat) -> f32 {
    2.0 * q.z.atan2(q.w)
}

impl Game for Bridge {
    fn update(&mut self, ctx: &mut Ctx) {
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        if ctx.pressed(Key::Char('r')) {
            *self = Bridge::new();
        }
        let view = View::new(ctx.size());
        if ctx.pressed(Key::Char('c')) {
            self.drop_crate(self.pos(self.walker) + Vec2::new(self.facing * 0.5, 4.0));
        }
        for e in ctx.events() {
            if let Event::Mouse(m) = e
                && m.kind == MouseKind::Down(MouseButton::Left)
            {
                let at = view.world(m.pos);
                self.drop_crate(at);
            }
        }
        if ctx.pressed(Key::Char('b')) {
            let ball = self.ball;
            self.sim.world.resource_mut::<Physics>().impulse(ball, Vec3::new(-15000.0, 2000.0, 0.0));
        }
        let held = |k: char, k2: Key| ctx.down(Key::Char(k)) || ctx.down(k2);
        let walk = held('d', Key::Right) as i32 as f32 - held('a', Key::Left) as i32 as f32;
        let jump = ctx.pressed_any(&[Key::Char(' '), Key::Char('w'), Key::Up]);
        self.step(walk, jump, ctx.dt().clamp(1.0 / 240.0, 1.0 / 30.0));
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        let view = View::new(ctx.size());
        let (cols, rows) = (s.width(), s.height());
        let lantern = self.pos(self.lantern);
        // Night, lit by the lantern.
        let light = |p: Vec2| {
            let d = p.distance(lantern);
            0.25 + 1.6 / (1.0 + d * d * 0.12)
        };
        let shade = |c: (f32, f32, f32), l: f32| {
            rgb((c.0 * l).min(255.0) as u8, (c.1 * l).min(255.0) as u8, (c.2 * l).min(255.0) as u8)
        };
        for y in view.top..rows {
            for x in 0..cols {
                let p = view.world(pt(x, y));
                let l = (light(p) - 0.25) * 0.5;
                s.put(pt(x, y), ' ', Rgba::WHITE, shade((40.0, 28.0, 12.0), l));
            }
        }
        for (p, ch) in &self.stars {
            s.put(view.cell(*p), *ch, rgb(150, 160, 200), Rgba::TRANSPARENT);
        }
        // Chains: a stroke from link to link.
        for chain in &self.chains {
            let mut last = chain.anchor;
            for &e in &chain.links {
                let p = self.pos(e);
                let d = p - last;
                let ch = stroke(d.y.atan2(d.x));
                let n = ((d.x * view.sx).abs().max((d.y * view.sy).abs()).ceil() as i32).max(1);
                for k in 0..=n {
                    let q = last + d * (k as f32 / n as f32);
                    s.put(view.cell(q), ch, shade((150.0, 140.0, 120.0), light(q)), Rgba::TRANSPARENT);
                }
                last = p;
            }
        }
        // Bodies: every cell whose middle is inside the shape.
        for (n, t) in self.things.iter().enumerate() {
            let Some(tr) = self.sim.world.get::<Transform>(t.entity) else { continue };
            let (c, a) = (tr.translation.truncate(), angle_of(tr.rotation));
            let reach = match &t.shape {
                Shape::Rect(h) => h.length(),
                Shape::Circle(r) => *r,
                Shape::Poly(ps) => ps.iter().map(|p| p.length()).fold(0.0, f32::max),
            };
            let (lo, hi) = (view.cell(c + Vec2::new(-reach, reach)), view.cell(c + Vec2::new(reach, -reach)));
            let rot = Vec2::from_angle(-a);
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let p = view.world(pt(x, y));
                    let q = rot.rotate(p - c);
                    let inside = match &t.shape {
                        Shape::Rect(h) => q.x.abs() <= h.x.max(0.5 / view.sx) && q.y.abs() <= h.y.max(0.5 / view.sy),
                        Shape::Circle(r) => q.length() <= *r,
                        Shape::Poly(ps) => {
                            ps.iter().zip(ps.iter().cycle().skip(1)).all(|(u, v)| (*v - *u).perp_dot(q - *u) >= 0.0)
                        }
                    };
                    if !inside {
                        continue;
                    }
                    let l = light(p);
                    let (ch, col) = match t.look {
                        Look::Rock => {
                            let edge = !matches!(&t.shape, Shape::Rect(h) if q.y < h.y - 1.0 / view.sy);
                            let h = (x * 7 + y * 13).rem_euclid(5) as usize;
                            if edge {
                                ('"', (90.0, 140.0, 70.0))
                            } else {
                                (['#', '%', '#', '&', '#'][h], (95.0, 85.0, 75.0))
                            }
                        }
                        Look::Plank => (
                            if let Shape::Rect(h) = &t.shape { if h.x > h.y { '=' } else { '|' } } else { '=' },
                            (170.0, 120.0, 70.0),
                        ),
                        Look::Sail => (stroke(a), (200.0, 190.0, 160.0)),
                        Look::Crate => {
                            let h = match &t.shape {
                                Shape::Rect(h) => *h,
                                _ => Vec2::splat(0.4),
                            };
                            // A frame of darker boards round each crate, and
                            // each its own wood: side by side they read as
                            // two (`|x||x|`), not one block of `#`.
                            let side = q.x.abs() > h.x - 1.0 / view.sx;
                            let lid = q.y.abs() > h.y - 1.0 / view.sy;
                            let wood = [(190.0, 140.0, 80.0), (160.0, 118.0, 72.0), (205.0, 165.0, 105.0)][n % 3];
                            match (side, lid) {
                                (true, true) => ('+', (wood.0 * 0.6, wood.1 * 0.6, wood.2 * 0.6)),
                                (true, false) => ('|', (wood.0 * 0.6, wood.1 * 0.6, wood.2 * 0.6)),
                                (false, true) => ('-', (wood.0 * 0.6, wood.1 * 0.6, wood.2 * 0.6)),
                                _ => ('x', wood),
                            }
                        }
                        Look::Iron => ('@', (120.0, 125.0, 135.0)),
                        Look::Lantern => ('*', (255.0, 210.0, 120.0)),
                    };
                    let l = if t.look == Look::Lantern { 1.4 } else { l };
                    s.put(pt(x, y), ch, shade(col, l), Rgba::TRANSPARENT);
                }
            }
        }
        // The walker: head, arms and legs, its legs walking.
        let feet = self.pos(self.walker);
        let l = light(feet + Vec2::Y);
        let color = shade((230.0, 220.0, 200.0), l.max(0.8));
        let base = view.cell(feet + Vec2::Y * 0.1);
        let legs = if (self.stride * 2.0) as i32 % 2 == 0 { "/ \\" } else { " | " };
        let rows_up = (1.6 * view.sy).round().max(3.0) as i32;
        s.print(base - pt(1, 0), legs, color, Rgba::TRANSPARENT);
        for k in 1..rows_up - 1 {
            s.print(base - pt(1, k), if k == 1 { "/|\\" } else { " | " }, color, Rgba::TRANSPARENT);
        }
        s.put(base - pt(0, rows_up - 1), 'o', color, Rgba::TRANSPARENT);

        let bar = Rect::new(0, 0, cols, 2);
        s.fill(bar, Cell::new(' ', Rgba::WHITE, rgb(10, 10, 16)));
        s.print_markup(
            pt(1, 0),
            &format!(
                " rope bridge · [#fff]{}[/] fps · {} crates · 2D physics and joints in letters",
                ctx.fps().round(),
                self.crates
            ),
            rgb(170, 180, 200),
            Rgba::TRANSPARENT,
        );
        s.print_markup(
            pt(1, 1),
            " [#fff]arrows/ad[/] walk · [#fff]space[/] jump · [#fff]c[/] crate · [#fff]click[/] crate there · \
             [#fff]b[/] wrecking ball · [#fff]r[/] again · [#fff]q[/] quit",
            rgb(140, 150, 170),
            Rgba::TRANSPARENT,
        );
    }
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let config =
        Config { title: "a.engine · rope bridge".into(), cols: 160, rows: 50, fit_window: true, ..Default::default() };
    aengine::run(config, Bridge::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Walking from the left cliff, the figure crosses the bridge to the
    /// right cliff; the bridge sags under it but holds, and comes back.
    #[test]
    fn the_walker_crosses_the_bridge() {
        let mut b = Bridge::new();
        for _ in 0..60 {
            b.step(0.0, false, 1.0 / 60.0);
        }
        let mid = b.things.iter().filter(|t| t.look == Look::Plank).nth(PLANKS / 2).unwrap().entity;
        let rest = b.pos(mid).y;
        let (mut lowest, mut sag) = (f32::MAX, 0.0f32);
        for _ in 0..(10.0 * 60.0) as usize {
            b.step(1.0, false, 1.0 / 60.0);
            let p = b.pos(b.walker);
            lowest = lowest.min(p.y);
            if (p.x - (LEFT_EDGE + RIGHT_EDGE) / 2.0).abs() < 1.0 {
                sag = sag.max(rest - b.pos(mid).y);
            }
        }
        let p = b.pos(b.walker);
        assert!(p.x > RIGHT_EDGE + 1.0 && (p.y - CLIFF_TOP).abs() < 0.1, "across: {p}");
        assert!(lowest > CLIFF_TOP - SAG - 1.0, "never fell: {lowest}");
        assert!(sag > 0.02, "the bridge gave under the walker: {sag}");
        // The bridge hangs between the cliffs still, every plank.
        for t in b.things.iter().filter(|t| t.look == Look::Plank).take(PLANKS) {
            let q = b.pos(t.entity);
            assert!(q.x > LEFT_EDGE && q.x < RIGHT_EDGE && q.y > CLIFF_TOP - SAG - 0.6, "{q}");
        }
    }

    /// The lantern hangs below its beam, the windmill turns, the wrecking
    /// ball knocks the crates over, a crate dropped over the bridge comes
    /// to rest on it.
    #[test]
    fn the_machines_move() {
        let mut b = Bridge::new();
        let crates: Vec<Entity> = b.things.iter().filter(|t| t.look == Look::Crate).map(|t| t.entity).collect();
        let before: Vec<Vec2> = crates.iter().map(|&e| b.pos(e)).collect();
        let sail = b.things.iter().find(|t| t.look == Look::Sail).unwrap().entity;
        let a0 = angle_of(b.sim.world.get::<Transform>(sail).unwrap().rotation);
        // (Bodies are made on the first step.)
        b.step(0.0, false, 1.0 / 60.0);
        b.sim.world.resource_mut::<Physics>().impulse(b.ball, Vec3::new(-15000.0, 2000.0, 0.0));
        b.drop_crate(Vec2::new(20.0, 15.0));
        for _ in 0..(9.0 * 60.0) as usize {
            b.step(0.0, false, 1.0 / 60.0);
        }
        let lantern = b.pos(b.lantern);
        assert!((lantern.x - 5.0).abs() < 0.3 && lantern.y < CLIFF_TOP + 5.0 - LINK * 4.0, "{lantern}");
        let a1 = angle_of(b.sim.world.get::<Transform>(sail).unwrap().rotation);
        assert!((a1 - a0).abs() > 0.3, "the windmill turned: {a0} -> {a1}");
        let moved = crates.iter().zip(&before).filter(|(e, p)| b.pos(**e).distance(**p) > 0.5).count();
        assert!(moved >= 2, "the ball knocked crates: {moved}");
        let dropped = b.things.last().unwrap().entity;
        let c = b.pos(dropped);
        let speed = b.sim.world.resource::<Physics>().velocity(dropped).unwrap().length();
        assert!(
            c.y > CLIFF_TOP - SAG - 1.0 && c.y < CLIFF_TOP && speed < 0.3,
            "the crate rests on the bridge: {c} at {speed} m/s"
        );
    }

    /// Drawn through the app loop (headless): the bridge, the ball, the
    /// lantern, the walker.
    #[test]
    fn it_draws() {
        let mut backend = aengine::render::headless::Headless::new(30);
        let cfg = Config { cols: 160, rows: 50, fps: 1000, ..Default::default() };
        let grid = aengine::run_with(&cfg, Bridge::new(), &mut backend).unwrap();
        let text = grid.to_text();
        for (ch, what) in
            [('=', "planks"), ('@', "the wrecking ball"), ('*', "the lantern"), ('o', "a head"), ('x', "crates")]
        {
            assert!(text.contains(ch), "no {what} ({ch}):\n{text}");
        }
        if std::env::var_os("RB_PRINT").is_some() {
            eprintln!("{text}");
        }
    }
}
