use ae_world::bevy_ecs::system::RunSystemOnce;
use ae_world::glam::{Quat, Vec3};
use ae_world::prelude::*;
use ae_world::{remember_previous, world_transform};

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

#[derive(Component)]
struct Velocity(Vec3);

fn movement(time: Res<Time>, mut q: Query<(&mut Transform, &Velocity)>) {
    for (mut t, v) in &mut q {
        t.translation += v.0 * time.delta();
    }
}

#[test]
fn children_follow_parents_through_the_chain() {
    let mut sim = Sim::new();
    let root = sim
        .world
        .spawn(Transform::from_xyz(10.0, 0.0, 0.0).with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)))
        .id();
    let arm = sim.world.spawn((Transform::from_xyz(0.0, 0.0, -2.0).with_scale(Vec3::splat(2.0)), ChildOf(root))).id();
    let hand = sim.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), ChildOf(arm))).id();
    sim.propagate();
    // A quarter turn around Y takes -Z to -X; the arm's scale doubles the hand's offset.
    let at = sim.world.get::<GlobalTransform>(hand).unwrap().translation();
    assert!(close(at, Vec3::new(8.0, 2.0, 0.0)), "{at}");
    assert!(close(world_transform(&sim.world, hand).unwrap().w_axis.truncate(), at));

    // Moving the root moves the whole chain; re-parenting moves the hand with its new parent.
    sim.world.get_mut::<Transform>(root).unwrap().translation.x = 0.0;
    sim.world.entity_mut(hand).insert(ChildOf(root));
    sim.propagate();
    let at = sim.world.get::<GlobalTransform>(hand).unwrap().translation();
    assert!(close(at, Vec3::new(0.0, 1.0, 0.0)), "{at}");
    // Despawning a parent takes its children.
    sim.world.despawn(root);
    assert!(sim.world.get_entity(arm).is_err() && sim.world.get_entity(hand).is_err());
}

#[test]
fn fixed_steps_run_at_their_rate_whatever_the_frame_rate() {
    for frame in [1.0 / 144.0, 1.0 / 60.0, 1.0 / 25.0] {
        let mut sim = Sim::with_time(Time::with_rate(30.0));
        sim.add_fixed(movement);
        let e = sim.world.spawn((Transform::default(), Velocity(Vec3::X))).id();
        let frames = (2.0 / frame) as usize;
        for _ in 0..frames {
            sim.frame(frame);
        }
        let ticks = sim.time().ticks();
        assert!((59..=60).contains(&ticks), "{ticks} steps at {frame}");
        let x = sim.world.get::<Transform>(e).unwrap().translation.x;
        assert!((x - ticks as f32 / 30.0).abs() < 1e-4, "{x}");
    }
}

#[test]
fn interpolation_draws_between_steps() {
    let mut sim = Sim::with_time(Time::with_rate(10.0));
    sim.add_fixed(movement);
    let e = sim.world.spawn((Transform::default(), Velocity(Vec3::X), Interpolated::default())).id();
    let mut drawn = Vec::new();
    for _ in 0..40 {
        sim.frame(0.0125);
        drawn.push(sim.world.get::<GlobalTransform>(e).unwrap().translation().x);
    }
    // At 10 steps a second the simulation moves in 0.1 jumps, but what's
    // drawn moves every frame, never backwards, lagging at most a step.
    for w in drawn.windows(2) {
        assert!(w[1] > w[0] - 1e-6, "{drawn:?}");
    }
    // Still until the first step (frame 8, at 0.1 s), then moving every frame.
    assert!(drawn[..7].iter().all(|&x| x == 0.0), "{drawn:?}");
    assert!(drawn[8..].windows(2).all(|w| w[1] > w[0] + 1e-3), "{drawn:?}");
    let sim_x = sim.world.get::<Transform>(e).unwrap().translation.x;
    assert!(sim_x - drawn[39] <= 0.1 + 1e-4 && drawn[39] <= sim_x + 1e-6);

    // A teleport with `snap` doesn't slide.
    sim.world.get_mut::<Transform>(e).unwrap().translation.x = 100.0;
    sim.world.get_mut::<Interpolated>(e).unwrap().snap();
    sim.frame(0.0);
    assert_eq!(sim.world.get::<GlobalTransform>(e).unwrap().translation().x, 100.0);
}

#[test]
fn pause_scale_and_step_once() {
    let mut sim = Sim::with_time(Time::with_rate(60.0));
    sim.add_fixed(movement);
    let e = sim.world.spawn((Transform::default(), Velocity(Vec3::X))).id();
    let x = |sim: &Sim| sim.world.get::<Transform>(e).unwrap().translation.x;

    sim.time_mut().scale = 0.5;
    for _ in 0..60 {
        sim.frame(1.0 / 60.0);
    }
    assert!((x(&sim) - 0.5).abs() < 0.02, "half speed: {}", x(&sim));

    sim.time_mut().paused = true;
    let before = x(&sim);
    for _ in 0..30 {
        sim.frame(1.0 / 60.0);
    }
    assert_eq!(x(&sim), before);
    assert_eq!(sim.time().delta(), 0.0);
    assert!(sim.time().real_delta() > 0.0);

    sim.time_mut().step_once();
    sim.frame(1.0 / 60.0);
    assert!((x(&sim) - before - 1.0 / 60.0).abs() < 1e-5);
    sim.frame(1.0 / 60.0);
    assert!((x(&sim) - before - 1.0 / 60.0).abs() < 1e-5, "one step only");
}

#[test]
fn a_long_stall_is_dropped_not_caught_up() {
    let mut sim = Sim::with_time(Time::with_rate(60.0));
    sim.add_fixed(movement);
    sim.world.spawn((Transform::default(), Velocity(Vec3::X)));
    sim.frame(5.0);
    assert_eq!(sim.time().ticks(), 8);
    sim.frame(1.0 / 60.0);
    assert!(sim.time().ticks() <= 10, "{}", sim.time().ticks());
}

#[derive(Message)]
struct Hit(u32);

#[derive(Resource, Default)]
struct Seen(Vec<u32>);

#[test]
fn messages_from_fixed_steps_reach_frame_systems_once() {
    let mut sim = Sim::with_time(Time::with_rate(60.0));
    sim.add_message::<Hit>();
    sim.world.init_resource::<Seen>();
    sim.add_fixed(|time: Res<Time>, mut w: MessageWriter<Hit>| {
        w.write(Hit(time.ticks() as u32));
    });
    sim.add_update(|mut r: MessageReader<Hit>, mut seen: ResMut<Seen>| {
        seen.0.extend(r.read().map(|h| h.0));
    });
    for k in 0..20 {
        // Uneven frames: some run no step, some several.
        sim.frame([0.004, 0.03, 0.016][k % 3]);
    }
    let seen = &sim.world.resource::<Seen>().0;
    let ticks = sim.time().ticks() as u32;
    assert_eq!(seen, &(0..ticks).collect::<Vec<_>>());
}

#[test]
fn startup_runs_once_and_its_spawns_are_placed() {
    let mut sim = Sim::new();
    sim.add_startup(|mut c: Commands| {
        let p = c.spawn(Transform::from_xyz(1.0, 2.0, 3.0)).id();
        c.spawn((Transform::from_xyz(1.0, 0.0, 0.0), ChildOf(p), Name::new("child")));
    });
    sim.add_fixed(|q: Query<(&GlobalTransform, &Name)>| {
        for (g, _) in &q {
            assert!(close(g.translation(), Vec3::new(2.0, 2.0, 3.0)));
        }
    });
    for _ in 0..3 {
        sim.frame(1.0 / 60.0);
    }
    let n = sim.world.query::<&Name>().iter(&sim.world).count();
    assert_eq!(n, 1);
}

#[test]
fn looking_at_faces_the_target() {
    let t = Transform::from_xyz(1.0, 0.0, 1.0).looking_at(Vec3::new(1.0, 0.0, -5.0), Vec3::Y);
    assert!(close(t.forward(), Vec3::NEG_Z));
    let t = Transform::default().looking_at(Vec3::new(3.0, 0.0, 0.0), Vec3::Y);
    assert!(close(t.forward(), Vec3::X) && close(t.up(), Vec3::Y));
}

/// `propagate` computes only trees with a change in them, on several
/// threads when there are many: every world transform still matches the
/// one computed through the parents, after moves deep in a tree, new
/// children under a resting tree, re-parenting and un-parenting.
#[test]
fn only_changed_trees_are_computed_and_all_stay_right() {
    let mut sim = Sim::new();
    let mut nodes = Vec::new();
    // 100 trees (enough for several threads), each a chain of 6.
    for k in 0..100 {
        let mut parent = sim
            .world
            .spawn(Transform::from_xyz(k as f32, 0.0, 0.0).with_rotation(Quat::from_rotation_y(k as f32)))
            .id();
        nodes.push(parent);
        for d in 0..5 {
            let child = sim
                .world
                .spawn((Transform::from_xyz(0.0, 1.0, d as f32 * 0.5).with_scale(Vec3::splat(1.1)), ChildOf(parent)))
                .id();
            nodes.push(child);
            parent = child;
        }
    }
    let check = |sim: &Sim, nodes: &[Entity], what: &str| {
        for &e in nodes {
            let Some(global) = sim.world.get::<GlobalTransform>(e) else { continue };
            let want = world_transform(&sim.world, e).unwrap();
            assert!(close(global.translation(), want.w_axis.truncate()), "{what}: {e} at {}", global.translation());
        }
    };
    sim.propagate();
    check(&sim, &nodes, "first");
    // Nothing changed: still right.
    sim.propagate();
    check(&sim, &nodes, "resting");
    // A move deep in one tree (its root untouched).
    sim.world.get_mut::<Transform>(nodes[6 * 7 + 3]).unwrap().translation.x += 3.0;
    sim.propagate();
    check(&sim, &nodes, "deep move");
    // A new child under a resting tree.
    let leaf = sim.world.spawn((Transform::from_xyz(0.0, 0.0, 2.0), ChildOf(nodes[6 * 20 + 5]))).id();
    nodes.push(leaf);
    sim.propagate();
    check(&sim, &nodes, "new child");
    // Into another tree, then out of every tree.
    sim.world.entity_mut(nodes[6 * 30 + 2]).insert(ChildOf(nodes[6 * 40 + 4]));
    sim.propagate();
    check(&sim, &nodes, "re-parented");
    sim.world.entity_mut(nodes[6 * 50 + 3]).remove::<ChildOf>();
    sim.propagate();
    check(&sim, &nodes, "un-parented");
    let at = sim.world.get::<GlobalTransform>(nodes[6 * 50 + 3]).unwrap().translation();
    assert!(close(at, Vec3::new(0.0, 1.0, 1.0)), "a root now: its own transform, {at}");
}

/// Losing smoothing between steps moves an entity to where it is now.
#[test]
fn removing_interpolation_moves_to_the_present() {
    let mut sim = Sim::new();
    let e = sim.world.spawn((Transform::default(), Interpolated::default())).id();
    sim.frame(1.0 / 60.0);
    sim.world.get_mut::<Interpolated>(e).unwrap().snap();
    // Remembered at 0, moved to 1: drawn in between at an early alpha.
    let mut i = sim.world.get_mut::<Interpolated>(e).unwrap();
    *i = Interpolated::default();
    sim.world.run_system_once(remember_previous).unwrap();
    sim.world.get_mut::<Transform>(e).unwrap().translation.x = 1.0;
    sim.propagate();
    sim.world.entity_mut(e).remove::<Interpolated>();
    sim.propagate();
    let at = sim.world.get::<GlobalTransform>(e).unwrap().translation();
    assert!(close(at, Vec3::new(1.0, 0.0, 0.0)), "{at}");
}

#[derive(Component, Clone, Copy, PartialEq, Debug)]
struct Health(i32);

#[derive(Component, Clone, Copy, PartialEq, Debug)]
struct Hunger(i32);

fn starve(mut q: Query<&mut Hunger>) {
    for mut h in &mut q {
        h.0 += 1;
    }
}

fn hurt_by_hunger(mut q: Query<(&mut Health, &Hunger)>) {
    for (mut h, hunger) in &mut q {
        h.0 -= hunger.0;
    }
}

fn heal(mut q: Query<&mut Health>) {
    for mut h in &mut q {
        h.0 = (h.0 + 2).min(100);
    }
}

/// With systems on several threads, a world steps the same as with one:
/// independent systems run side by side, declared orders hold.
#[test]
fn parallel_systems_step_the_same() {
    let run = |parallel: bool| {
        let mut sim = Sim::new();
        sim.set_parallel(parallel);
        sim.add_fixed((movement, (starve, hurt_by_hunger, heal).chain()));
        for k in 0..500 {
            sim.world.spawn((
                Transform::from_xyz(k as f32, 0.0, 0.0),
                Velocity(Vec3::new(0.0, 0.0, 1.0 + k as f32 * 0.01)),
                Health(100),
                Hunger(k % 7),
            ));
        }
        for _ in 0..30 {
            sim.frame(1.0 / 60.0);
        }
        let mut q = sim.world.query::<(&GlobalTransform, &Health, &Hunger)>();
        let mut out: Vec<(Vec3, Health, Hunger)> =
            q.iter(&sim.world).map(|(g, h, u)| (g.translation(), *h, *u)).collect();
        out.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        out
    };
    assert_eq!(run(true), run(false));
}
