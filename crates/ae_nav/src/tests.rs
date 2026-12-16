use super::*;
use ae_physics::{Collider, add_physics};
use ae_world::glam::Quat;

/// A sim with physics and navigation, a 20×20 m floor at y = 0, and
/// `scenery` (position, collider) on it.
fn world(scenery: &[(Vec3, Quat, Collider)]) -> Sim {
    let mut sim = Sim::new();
    add_physics(&mut sim);
    add_navigation(&mut sim);
    sim.world.spawn((Transform::from_xyz(0.0, -0.5, 0.0), Collider::cuboid(Vec3::new(10.0, 0.5, 10.0))));
    for (at, rot, c) in scenery {
        sim.world.spawn((Transform::from_translation(*at).with_rotation(*rot), c.clone()));
    }
    sim.frame(1.0 / 60.0);
    sim
}

fn grid(sim: &Sim) -> NavGrid {
    let settings = NavSettings { top: 10.0, depth: 20.0, ..NavSettings::default() };
    NavGrid::from_physics(sim.world.resource::<Physics>(), Vec2::splat(-10.0), Vec2::splat(10.0), settings)
}

fn block(at: Vec3, half: Vec3) -> (Vec3, Quat, Collider) {
    (at, Quat::IDENTITY, Collider::cuboid(half))
}

/// Points every `step` along `from` then `path`.
fn along(from: Vec3, path: &[Vec3], step: f32) -> Vec<Vec3> {
    let mut out = vec![];
    let mut a = from;
    for &b in path {
        let n = (a.distance(b) / step).ceil().max(1.0) as usize;
        out.extend((0..n).map(|i| a.lerp(b, i as f32 / n as f32)));
        a = b;
    }
    out.push(a);
    out
}

fn length(from: Vec3, path: &[Vec3]) -> f32 {
    let mut a = from;
    path.iter().map(|&b| std::mem::replace(&mut a, b).distance(b)).sum()
}

#[test]
fn open_ground_is_one_straight_leg() {
    let sim = world(&[]);
    let g = grid(&sim);
    assert_eq!(g.len(), 80 * 80, "one floor a column");
    let (a, b) = (Vec3::new(-7.0, 0.0, -6.0), Vec3::new(6.0, 0.0, 5.0));
    let path = g.path(a, b, 0.3).unwrap();
    assert_eq!(path.len(), 1, "{path:?}");
    assert!(path[0].distance(b) < 1e-3);
}

#[test]
fn paths_go_round_walls_keeping_clear() {
    // A wall across the middle with a gap at one end.
    let sim = world(&[block(Vec3::new(-1.5, 1.0, 0.0), Vec3::new(8.5, 1.0, 0.2))]);
    let g = grid(&sim);
    let (a, b) = (Vec3::new(-5.0, 0.0, -4.0), Vec3::new(-5.0, 0.0, 4.0));
    let path = g.path(a, b, 0.3).unwrap();
    let len = length(a, &path);
    // Round the end at x = 7 and back: about 2 × √(12² + 4²).
    assert!(len > 24.0 && len < 27.5, "the way round: {len:.2} m via {path:?}");
    assert!(path.len() <= 4, "pulled straight: {path:?}");
    for q in along(a, &path, 0.05) {
        // Outside the wall by the walker's radius (less a cell's slack).
        let out = Vec2::new((q.x + 1.5).abs() - 8.5, q.z.abs() - 0.2).max(Vec2::ZERO).length();
        let inside = (q.x + 1.5).abs() <= 8.5 && q.z.abs() <= 0.2;
        assert!(!inside && out > 0.3 - 0.13, "too close to the wall at {q:?}: {out:.2}");
    }
    // A wider walker fits the 3 m gap too; one wider than it doesn't.
    assert!(g.path(a, b, 1.2).is_some());
    assert!(g.path(a, b, 1.8).is_none());
}

#[test]
fn under_an_arch_and_not_onto_it() {
    // Two pillars and a lintel over them: the way through goes under it;
    // the lintel's top is a floor of its own, out of reach.
    let sim = world(&[
        block(Vec3::new(-1.2, 1.25, 0.0), Vec3::new(0.3, 1.25, 0.3)),
        block(Vec3::new(1.2, 1.25, 0.0), Vec3::new(0.3, 1.25, 0.3)),
        block(Vec3::new(0.0, 2.75, 0.0), Vec3::new(1.6, 0.25, 0.3)),
        // Walls from the pillars out to the edges: the arch is the only way.
        block(Vec3::new(-5.75, 1.0, 0.0), Vec3::new(4.25, 1.0, 0.2)),
        block(Vec3::new(5.75, 1.0, 0.0), Vec3::new(4.25, 1.0, 0.2)),
    ]);
    let g = grid(&sim);
    let under = g.floor_at(Vec3::new(0.0, 0.0, 0.0)).unwrap();
    let over = g.floor_at(Vec3::new(0.0, 3.0, 0.0)).unwrap();
    assert!(g.pos(under).y.abs() < 0.01 && (g.pos(over).y - 3.0).abs() < 0.01, "two floors in the arch's columns");
    let (a, b) = (Vec3::new(0.0, 0.0, -5.0), Vec3::new(0.0, 0.0, 5.0));
    let path = g.path(a, b, 0.3).unwrap();
    assert!(length(a, &path) < 10.5, "straight through: {path:?}");
    assert!(path.iter().all(|q| q.y.abs() < 0.01), "on the ground: {path:?}");
    assert!(g.route(under, over, 0.3).is_none(), "the lintel's top is out of reach");
}

#[test]
fn slopes_and_steps_as_a_character_walks_them() {
    // East: a 30° ramp up to a deck; west: a 60° one to another. North:
    // stairs of 0.2 m risers; south: one 0.8 m block.
    let ramp = |x: f32, angle: f32, side: f32| {
        let half = Vec3::new(1.5, 0.05, 1.0);
        let rot = Quat::from_rotation_z(angle * side);
        let rise = 1.5 * angle.sin();
        (Vec3::new(x, rise - 0.05 * angle.cos(), 6.0), rot, Collider::cuboid(half))
    };
    let r30 = 30f32.to_radians();
    let r60 = 60f32.to_radians();
    let mut scenery = vec![ramp(4.0, r30, 1.0), ramp(-4.0, r60, -1.0)];
    for i in 0..4 {
        let h = 0.2 * (i + 1) as f32;
        scenery.push(block(Vec3::new(0.0, h / 2.0, -3.0 - 0.6 * i as f32), Vec3::new(1.0, h / 2.0, 0.3)));
    }
    scenery.push(block(Vec3::new(6.0, 0.4, -4.0), Vec3::new(1.0, 0.4, 1.0)));
    let sim = world(&scenery);
    let g = grid(&sim);
    let reach = |to: Vec3| {
        let from = g.nearest(Vec3::new(0.0, 0.0, 1.0), 0.3, 1.0).unwrap();
        g.floor_at(to).is_some_and(|n| g.route(from, n, 0.3).is_some())
    };
    // Up each slope's middle (its height there).
    assert!(reach(Vec3::new(4.0 + 0.2, 1.5 * r30.sin() + 0.2 * r30.tan() + 0.1, 6.0)), "30° climbs");
    assert!(g.floor_at(Vec3::new(-4.2, 3.0, 6.0)).is_none_or(|n| g.pos(n).y < 0.1), "60° is not a floor");
    assert!(reach(Vec3::new(0.0, 0.8, -4.6)), "stairs of 0.2 m");
    assert!(!reach(Vec3::new(6.0, 0.8, -4.0)), "not onto a 0.8 m block");
}

#[test]
fn thin_walls_between_columns_still_block() {
    // A 4 cm wall (thinner than a column) with no way round: no path.
    let sim = world(&[block(Vec3::new(0.0, 1.0, 0.13), Vec3::new(10.0, 1.0, 0.02))]);
    let g = grid(&sim);
    assert!(g.path(Vec3::new(0.0, 0.0, -3.0), Vec3::new(0.0, 0.0, 3.0), 0.1).is_none());
}

/// Spawn a walking agent at `at` going to `goal`.
fn agent(sim: &mut Sim, at: Vec3, goal: Vec3) -> Entity {
    let ch = CharacterController { radius: 0.3, ..Default::default() };
    sim.world.spawn((Transform::from_translation(at), ch, NavAgent::new(1.6).going_to(goal))).id()
}

fn feet(sim: &Sim, e: Entity) -> Vec3 {
    sim.world.get::<Transform>(e).unwrap().translation
}

#[test]
fn an_agent_walks_round_the_wall_to_its_goal() {
    let mut sim = world(&[block(Vec3::new(-1.5, 1.0, 0.0), Vec3::new(8.5, 1.0, 0.2))]);
    let g = grid(&sim);
    sim.world.insert_resource(Navigation(g));
    let goal = Vec3::new(-5.0, 0.0, 4.0);
    let a = agent(&mut sim, Vec3::new(-5.0, 0.0, -4.0), goal);
    let mut t = 0.0;
    while sim.world.get::<NavAgent>(a).unwrap().status != NavStatus::Arrived {
        sim.frame(1.0 / 60.0);
        t += 1.0 / 60.0;
        assert!(t < 25.0, "arrives in time: at {:?}", feet(&sim, a));
    }
    // About 26 m at 1.6 m/s.
    assert!(t > 14.0, "walked the way round, not through: {t:.1} s");
    assert!(feet(&sim, a).distance(goal) < 0.35);
}

#[test]
fn agents_pass_each_other_head_on() {
    // A 3 m corridor; two agents swap ends, two more cross it.
    let mut sim = world(&[
        block(Vec3::new(0.0, 1.0, 1.7), Vec3::new(10.0, 1.0, 0.2)),
        block(Vec3::new(0.0, 1.0, -1.7), Vec3::new(10.0, 1.0, 0.2)),
    ]);
    sim.world.insert_resource(Navigation(grid(&sim)));
    let (l, r) = (Vec3::new(-6.0, 0.0, 0.0), Vec3::new(6.0, 0.0, 0.0));
    let ends = [(l, r), (r, l), (l + Vec3::Z * 0.8, r - Vec3::Z * 0.6), (r + Vec3::Z * 0.8, l)];
    let agents: Vec<Entity> = ends.iter().map(|&(a, b)| agent(&mut sim, a, b)).collect();
    let mut closest = f32::INFINITY;
    for _ in 0..(20 * 60) {
        sim.frame(1.0 / 60.0);
        for i in 0..agents.len() {
            for j in i + 1..agents.len() {
                closest = closest.min(feet(&sim, agents[i]).xz().distance(feet(&sim, agents[j]).xz()));
            }
        }
    }
    for (k, &a) in agents.iter().enumerate() {
        let n = sim.world.get::<NavAgent>(a).unwrap();
        assert_eq!(n.status, NavStatus::Arrived, "agent {k} arrived (at {:?})", feet(&sim, a));
    }
    // Capsules of 0.3 m never overlap (their controllers keep them apart;
    // the avoidance keeps them from even touching much).
    assert!(closest > 0.55, "kept apart: {closest:.2} m");
}

/// An agent whose goal lies just past someone standing still (not an
/// agent: a player) walks round them, and never shoves them aside.
#[test]
fn an_agent_does_not_shove_one_standing_in_its_way() {
    let mut sim = world(&[]);
    sim.world.insert_resource(Navigation(grid(&sim)));
    let stand = Vec3::new(0.0, 0.0, 0.0);
    let still = agent(&mut sim, stand, stand);
    sim.world.get_mut::<NavAgent>(still).unwrap().goal = None;
    // Its goal just behind the one standing, so it keeps pressing on.
    let a = agent(&mut sim, Vec3::new(-3.0, 0.0, 0.0), Vec3::new(0.45, 0.0, 0.0));
    let start = feet(&sim, still);
    for _ in 0..(10 * 60) {
        sim.frame(1.0 / 60.0);
    }
    let moved = feet(&sim, still).xz().distance(start.xz());
    assert!(moved < 0.05, "the one standing stays put: moved {moved:.2} m");
    assert!(feet(&sim, a).x > -2.0, "the agent came up to it");
}

#[test]
fn a_crowd_crosses_a_square() {
    // Ten agents on a circle, each to the opposite side.
    let mut sim = world(&[]);
    sim.world.insert_resource(Navigation(grid(&sim)));
    let n = 10;
    let agents: Vec<Entity> = (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            let p = Vec3::new(a.cos(), 0.0, a.sin()) * 6.0;
            agent(&mut sim, p, -p)
        })
        .collect();
    if std::env::var("NAV_NO_AVOID").is_ok() {
        for &a in &agents {
            sim.world.get_mut::<NavAgent>(a).unwrap().avoid = false;
        }
    }
    let (mut t, mut closest) = (0.0, f32::INFINITY);
    while agents.iter().any(|&a| sim.world.get::<NavAgent>(a).unwrap().status != NavStatus::Arrived) {
        sim.frame(1.0 / 60.0);
        t += 1.0 / 60.0;
        assert!(t < 30.0, "all arrive in time");
        for i in 0..n {
            for j in i + 1..n {
                closest = closest.min(feet(&sim, agents[i]).xz().distance(feet(&sim, agents[j]).xz()));
            }
        }
    }
    eprintln!("crowd crossed in {t:.1} s, closest {closest:.2} m");
    // Straight across is 12 m at 1.6 m/s, 7.5 s.
    assert!(t < 12.0, "without long jams: {t:.1} s");
    assert!(closest > 0.55, "kept apart: {closest:.2} m");
}

#[test]
fn columns_on_a_heightfields_grid_lines_find_it() {
    // Heights every 0.25 m, columns every 0.3 m from a vertex: every fifth
    // column's centre lies on a grid line, where a ray down can slip
    // between the triangles. Every column must still find the ground.
    use ae_world::glam::Vec2 as V2;
    let land = ae_raster::Heightmap::from_fn(V2::new(5.0, 5.0), 10.0, 41, |x, z| 0.1 * (x * 0.5).sin() + 0.05 * z);
    let mut sim = Sim::new();
    add_physics(&mut sim);
    sim.world.spawn((Transform::IDENTITY, Collider::terrain(&land)));
    sim.frame(1.0 / 60.0);
    let settings = NavSettings { cell: 0.3, top: 10.0, depth: 20.0, ..NavSettings::default() };
    let lo = land.origin + V2::splat(0.5);
    let g = NavGrid::from_physics(sim.world.resource::<Physics>(), lo, lo + V2::splat(9.0), settings);
    assert_eq!(g.len(), 30 * 30, "a floor in every column");
}

/// A cell size of zero or less is held to the smallest (1 mm) everywhere,
/// not only when sizing the grid: floors are where their columns are and
/// the way across is found.
#[test]
fn a_zero_cell_is_the_smallest_cell() {
    let settings = NavSettings { cell: 0.0, ..NavSettings::default() };
    let flat = |_: Vec2| vec![Floor { y: 0.0, up: 1.0, headroom: f32::INFINITY }];
    let g = NavGrid::build(Vec2::ZERO, Vec2::splat(0.01), settings, flat, |_, _| false);
    assert_eq!(g.len(), 100);
    assert_eq!(g.settings().cell, 1e-3);
    let far = g.pos(99);
    assert!((far - Vec3::new(0.0095, 0.0, 0.0095)).length() < 1e-5, "{far}");
    assert_eq!(g.floor_at(Vec3::new(0.0095, 0.0, 0.0095)), Some(99));
    let path = g.path(Vec3::new(0.0005, 0.0, 0.0005), Vec3::new(0.0095, 0.0, 0.0095), 0.0).unwrap();
    assert!((path.last().unwrap().xz() - Vec2::splat(0.0095)).length() < 1e-4);
}
