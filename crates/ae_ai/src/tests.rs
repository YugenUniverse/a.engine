use super::*;
use ae_physics::{Collider, add_physics};
use ae_world::bevy_ecs::message::Messages;
use ae_world::glam::Vec3;
use ae_world::prelude::*;

/// A sim with physics and perception, a floor, `walls` (centre, half
/// size), a watcher at the origin looking along +X and a target.
fn scene(walls: &[(Vec3, Vec3)], target: Vec3) -> (Sim, Entity, Entity) {
    let mut sim = Sim::new();
    add_physics(&mut sim);
    add_perception(&mut sim);
    sim.world.spawn((Transform::from_xyz(0.0, -0.5, 0.0), Collider::cuboid(Vec3::new(30.0, 0.5, 30.0))));
    for &(at, half) in walls {
        sim.world.spawn((Transform::from_translation(at), Collider::cuboid(half)));
    }
    let watcher = sim
        .world
        .spawn((
            Transform::IDENTITY,
            Senses { look: Vec3::X, range: 12.0, fov: 90f32.to_radians(), ..Senses::default() },
        ))
        .id();
    let thing = sim.world.spawn((Transform::from_translation(target), Noticeable::default())).id();
    sim.frame(1.0 / 60.0);
    sim.frame(1.0 / 60.0);
    (sim, watcher, thing)
}

fn sees(sim: &Sim, w: Entity, t: Entity) -> bool {
    sim.world.get::<Perception>(w).unwrap().sees(t)
}

#[test]
fn sight_needs_range_cone_and_a_clear_line() {
    let (sim, w, t) = scene(&[], Vec3::new(8.0, 0.0, 2.0));
    assert!(sees(&sim, w, t), "ahead, in range");
    let (sim, w, t) = scene(&[], Vec3::new(14.0, 0.0, 0.0));
    assert!(!sees(&sim, w, t), "too far");
    let (sim, w, t) = scene(&[], Vec3::new(2.0, 0.0, 5.0));
    assert!(!sees(&sim, w, t), "outside the 90° cone");
    let (sim, w, t) = scene(&[], Vec3::new(-1.0, 0.0, 0.5));
    assert!(sees(&sim, w, t), "behind, but within `near`: noticed");
    let (sim, w, t) = scene(&[(Vec3::new(4.0, 1.5, 0.0), Vec3::new(0.2, 1.5, 2.0))], Vec3::new(8.0, 0.0, 0.0));
    assert!(!sees(&sim, w, t), "behind a wall");
    // A low wall: the eyes see over it to the target's middle.
    let (sim, w, t) = scene(&[(Vec3::new(4.0, 0.3, 0.0), Vec3::new(0.2, 0.3, 2.0))], Vec3::new(8.0, 0.0, 0.0));
    assert!(sees(&sim, w, t), "over a low wall");
}

#[test]
fn remembers_where_it_last_saw_then_forgets() {
    let (mut sim, w, t) = scene(&[(Vec3::new(4.0, 1.5, -3.0), Vec3::new(0.2, 1.5, 2.0))], Vec3::new(8.0, 0.0, 0.0));
    sim.world.get_mut::<Senses>(w).unwrap().memory = 2.0;
    assert!(sees(&sim, w, t));
    // It steps behind the wall.
    sim.world.get_mut::<Transform>(t).unwrap().translation = Vec3::new(8.0, 0.0, -3.0);
    for _ in 0..30 {
        sim.frame(1.0 / 60.0);
    }
    let s = *sim.world.get::<Perception>(w).unwrap().of(t).unwrap();
    assert!(!s.seen, "out of sight");
    assert!(s.at.distance(Vec3::new(8.0, 0.0, 0.0)) < 1e-3, "remembered where last seen: {:?}", s.at);
    assert!((s.ago - 0.5).abs() < 0.05, "half a second ago: {}", s.ago);
    for _ in 0..120 {
        sim.frame(1.0 / 60.0);
    }
    assert!(sim.world.get::<Perception>(w).unwrap().of(t).is_none(), "forgotten after its memory");
}

#[test]
fn hears_noises_within_their_loudness() {
    let (mut sim, w, t) = scene(&[], Vec3::new(-20.0, 0.0, 0.0));
    let send = |sim: &mut Sim, at: Vec3, loudness: f32| {
        sim.world.resource_mut::<Messages<Noise>>().write(Noise { at, loudness, source: Some(t) });
        sim.frame(1.0 / 60.0);
    };
    send(&mut sim, Vec3::new(-8.0, 0.0, 0.0), 5.0);
    assert!(sim.world.get::<Perception>(w).unwrap().of(t).is_none(), "too quiet that far");
    send(&mut sim, Vec3::new(-8.0, 0.0, 0.0), 10.0);
    let s = *sim.world.get::<Perception>(w).unwrap().of(t).unwrap();
    assert!(!s.seen && s.at.x == -8.0, "heard behind it, where the noise was: {s:?}");
}

#[test]
fn trees_interrupt_lower_priorities_and_resume_sequences() {
    #[derive(Default)]
    struct C {
        danger: bool,
        log: Vec<&'static str>,
    }
    let mut tree = BehaviorTree::new(Bt::select([
        Bt::sequence([Bt::check(|c: &C| c.danger), Bt::run(|c: &mut C| c.log.push("flee"))]),
        Bt::sequence([
            Bt::run(|c: &mut C| c.log.push("walk")),
            Bt::wait(1.0),
            Bt::run(|c: &mut C| c.log.push("sniff")),
        ]),
    ]));
    let mut c = C::default();
    assert_eq!(tree.tick(&mut c, 0.4), Status::Running);
    assert_eq!(tree.tick(&mut c, 0.4), Status::Running, "waiting, not walking again");
    assert_eq!(c.log, ["walk"]);
    c.danger = true;
    assert_eq!(tree.tick(&mut c, 0.4), Status::Success);
    assert_eq!(c.log, ["walk", "flee"], "danger interrupts the walk");
    c.danger = false;
    tree.tick(&mut c, 0.4);
    assert_eq!(c.log, ["walk", "flee", "walk"], "the walk starts over (its wait was reset)");
    tree.tick(&mut c, 0.7);
    assert_eq!(c.log, ["walk", "flee", "walk", "sniff"]);
}

#[test]
fn until_fail_and_not() {
    let mut n = 0;
    let mut tree: BehaviorTree<i32> =
        BehaviorTree::new(Bt::sequence([!!Bt::check(|c: &i32| *c < 3), Bt::run(|c: &mut i32| *c += 1)]).until_fail());
    let mut status = Status::Running;
    while status == Status::Running {
        status = tree.tick(&mut n, 0.1);
    }
    assert_eq!((status, n), (Status::Success, 3));
}

#[test]
fn utility_keeps_its_choice_through_close_calls() {
    // Two actions crossing over as `x` goes from 0 to 1.
    let mut u =
        Utility::new().option("a", 1.0, [consider(|x: &f32| 1.0 - *x)]).option("b", 1.0, [consider(|x: &f32| *x)]);
    u.momentum = 0.1;
    let mut flips = 0;
    let mut last = "";
    for i in 0..=100 {
        // Noise around the crossing.
        let x = i as f32 / 100.0 + if i % 2 == 0 { 0.03 } else { -0.03 };
        let c = *u.choose(&x).unwrap();
        flips += (c != last && !last.is_empty()) as usize;
        last = c;
    }
    assert_eq!(flips, 1, "one change over, no flicker");
    let mut never = Utility::new().option("never", 1.0, [consider(|_: &f32| 0.0)]);
    assert!(never.choose(&0.5).is_none(), "nothing scoring above 0 is chosen");
    assert_eq!(Curve::smooth(0.0, 2.0).eval(1.0), 0.5);
    assert_eq!(Curve::linear(4.0, 0.0).eval(1.0), 0.75);
    assert_eq!((Curve::below(2.0).eval(1.0), Curve::above(2.0).eval(1.0)), (1.0, 0.0));
}
