use super::*;
use ae_raster::glam::Vec2;

fn sim() -> Sim {
    let mut sim = Sim::new();
    add_physics(&mut sim);
    sim
}

fn run(sim: &mut Sim, seconds: f32) {
    for _ in 0..(seconds * 60.0).round() as usize {
        sim.frame(1.0 / 60.0);
    }
}

fn floor(sim: &mut Sim) -> Entity {
    sim.world.spawn((Transform::from_xyz(0.0, -0.5, 0.0), Collider::cuboid(Vec3::new(30.0, 0.5, 30.0)))).id()
}

fn walker(sim: &mut Sim, at: Vec3) -> Entity {
    sim.world.spawn((Transform::from_translation(at), CharacterController::default())).id()
}

fn at(sim: &Sim, e: Entity) -> Vec3 {
    sim.world.get::<Transform>(e).unwrap().translation
}

fn walk(sim: &mut Sim, e: Entity, v: Vec3, seconds: f32) {
    for _ in 0..(seconds * 60.0).round() as usize {
        sim.world.get_mut::<CharacterMove>(e).unwrap().velocity = v;
        sim.frame(1.0 / 60.0);
    }
}

#[test]
fn the_terrain_collider_is_where_the_heightmap_is() {
    let mut sim = sim();
    let map = Heightmap::from_fn(Vec2::new(5.0, -3.0), 20.0, 33, |x, z| 0.3 * x + 0.1 * z * z.sin());
    sim.world.spawn((Transform::IDENTITY, Collider::terrain(&map)));
    run(&mut sim, 0.05);
    let phys = sim.world.resource::<Physics>();
    for (x, z) in [(0.0, 0.0), (5.0, -3.0), (12.3, 4.1), (-3.7, -11.0)] {
        let hit = phys.ray(Vec3::new(x, 50.0, z), -Vec3::Y, 100.0, &[]).expect("hits the ground");
        assert!(
            (hit.point.y - map.height_at(x, z)).abs() < 0.05,
            "at {x},{z}: {} vs {}",
            hit.point.y,
            map.height_at(x, z)
        );
        assert!(hit.normal.y > 0.5);
    }
}

#[test]
fn a_character_stands_walks_and_jumps() {
    let mut sim = sim();
    floor(&mut sim);
    let w = walker(&mut sim, Vec3::new(0.0, 1.0, 0.0));
    run(&mut sim, 1.0);
    let s = *sim.world.get::<CharacterState>(w).unwrap();
    assert!(s.grounded && at(&sim, w).y.abs() < 0.05, "fell to its feet: {:?}", at(&sim, w));
    walk(&mut sim, w, Vec3::new(2.0, 0.0, 0.0), 1.0);
    assert!((at(&sim, w).x - 2.0).abs() < 0.1, "walked 2 m: {:?}", at(&sim, w));
    sim.world.get_mut::<CharacterMove>(w).unwrap().jump = true;
    let mut top = 0.0f32;
    for _ in 0..60 {
        sim.frame(1.0 / 60.0);
        top = top.max(at(&sim, w).y);
    }
    // v²/2g = 6.5² / 40 ≈ 1.06 m.
    assert!((top - 1.06).abs() < 0.15, "jumped {top} m");
    assert!(sim.world.get::<CharacterState>(w).unwrap().grounded, "landed");
}

/// A shove (knockback) carries a character about v / PUSH_DRAG metres on
/// top of its walk and dies away; its upward part lifts it off the ground;
/// a wall stops it like walking does.
#[test]
fn a_shoved_character_slides_and_stops() {
    let mut sim = sim();
    floor(&mut sim);
    sim.world.spawn((Transform::from_xyz(-3.0, 1.0, 5.0), Collider::cuboid(Vec3::new(0.2, 1.0, 2.0))));
    let w = walker(&mut sim, Vec3::ZERO);
    let walled = walker(&mut sim, Vec3::new(0.0, 0.0, 5.0));
    run(&mut sim, 0.3);
    sim.world.get_mut::<CharacterMove>(w).unwrap().shove(Vec3::new(7.0, 0.0, 0.0));
    sim.world.get_mut::<CharacterMove>(walled).unwrap().shove(Vec3::new(-20.0, 0.0, 0.0));
    run(&mut sim, 2.0);
    let x = at(&sim, w).x;
    assert!((x - 1.0).abs() < 0.15, "slid about 7 / 7 = 1 m: {x}");
    assert_eq!(sim.world.get::<CharacterMove>(w).unwrap().push, Vec3::ZERO, "and stopped");
    assert!(at(&sim, walled).x > -2.85, "the wall stopped it: {:?}", at(&sim, walled));
    // Up and away: off the ground, then down again.
    sim.world.get_mut::<CharacterMove>(w).unwrap().shove(Vec3::new(0.0, 3.0, 4.0));
    let mut top = 0.0f32;
    for _ in 0..60 {
        sim.frame(1.0 / 60.0);
        top = top.max(at(&sim, w).y);
    }
    assert!(top > 0.15, "lifted: {top}");
    assert!(sim.world.get::<CharacterState>(w).unwrap().grounded && at(&sim, w).z > 0.4, "landed further on");
}

#[test]
fn slopes_up_to_the_limit_and_ledges_up_to_a_step() {
    // A ramp at 30° (walkable), one at 60° (not), a 0.2 m ledge (stepped
    // on), a 0.8 m wall (not).
    let ramp = |sim: &mut Sim, deg: f32, z: f32| {
        let a = deg.to_radians();
        sim.world.spawn((
            Transform::from_xyz(4.0, 0.0, z).with_rotation(Quat::from_rotation_z(a)),
            Collider::cuboid(Vec3::new(4.0, 0.05, 1.0)),
        ));
    };
    let mut sim = sim();
    floor(&mut sim);
    ramp(&mut sim, 30.0, 0.0);
    ramp(&mut sim, 60.0, 5.0);
    sim.world.spawn((Transform::from_xyz(8.0, 0.1, 10.0), Collider::cuboid(Vec3::new(6.0, 0.1, 1.0))));
    sim.world.spawn((Transform::from_xyz(8.0, 0.4, 15.0), Collider::cuboid(Vec3::new(6.0, 0.4, 1.0))));
    let gentle = walker(&mut sim, Vec3::new(0.0, 0.0, 0.0));
    let steep = walker(&mut sim, Vec3::new(0.0, 0.0, 5.0));
    let low = walker(&mut sim, Vec3::new(0.0, 0.0, 10.0));
    let high = walker(&mut sim, Vec3::new(0.0, 0.0, 15.0));
    run(&mut sim, 0.3);
    for e in [gentle, steep, low, high] {
        sim.world.get_mut::<CharacterMove>(e).unwrap().velocity = Vec3::X * 2.0;
    }
    run(&mut sim, 3.5);
    assert!(at(&sim, gentle).y > 0.8, "climbed the 30° ramp: {:?}", at(&sim, gentle));
    assert!(at(&sim, steep).y < 0.4, "the 60° ramp stopped it: {:?}", at(&sim, steep));
    assert!((at(&sim, low).y - 0.2).abs() < 0.05 && at(&sim, low).x > 2.5, "stepped up: {:?}", at(&sim, low));
    assert!(at(&sim, high).x < 2.0 && at(&sim, high).y < 0.1, "the wall stopped it: {:?}", at(&sim, high));
}

#[test]
fn going_down_a_slope_it_stays_on_the_ground() {
    let mut sim = sim();
    let map = Heightmap::from_fn(Vec2::ZERO, 40.0, 41, |x, _| -0.35 * x);
    sim.world.spawn((Transform::IDENTITY, Collider::terrain(&map)));
    let w = walker(&mut sim, Vec3::new(-10.0, 4.0, 0.0));
    run(&mut sim, 0.5);
    let mut airborne = 0;
    for _ in 0..90 {
        sim.world.get_mut::<CharacterMove>(w).unwrap().velocity = Vec3::X * 4.0;
        sim.frame(1.0 / 60.0);
        airborne += !sim.world.get::<CharacterState>(w).unwrap().grounded as usize;
    }
    let p = at(&sim, w);
    assert!((p.y - map.height_at(p.x, p.z)).abs() < 0.1, "on the ground: {p:?}");
    assert!(airborne <= 2, "snapped down the slope, {airborne} frames off it");
}

#[test]
fn triggers_report_entering_and_leaving() {
    let mut sim = sim();
    floor(&mut sim);
    let zone = sim.world.spawn((Transform::from_xyz(3.0, 1.0, 0.0), Collider::cuboid(Vec3::splat(1.0)).sensor())).id();
    let w = walker(&mut sim, Vec3::ZERO);
    let mut seen = Vec::new();
    let mut cursor = sim.world.resource::<ae_world::bevy_ecs::message::Messages<Contact>>().get_cursor();
    for _ in 0..180 {
        sim.world.get_mut::<CharacterMove>(w).unwrap().velocity = Vec3::X * 3.0;
        sim.frame(1.0 / 60.0);
        let msgs = sim.world.resource::<ae_world::bevy_ecs::message::Messages<Contact>>();
        for c in cursor.read(msgs) {
            if c.other(zone) == Some(w) {
                seen.push(c.started);
            }
        }
    }
    assert_eq!(seen, vec![true, false], "entered then left");
    assert!(at(&sim, w).x > 6.0, "the trigger didn't stop it");
}

#[test]
fn a_character_shoves_a_crate_and_rays_see_it() {
    let mut sim = sim();
    floor(&mut sim);
    let crate_ = sim
        .world
        .spawn((Transform::from_xyz(2.0, 0.3, 0.0), Body::Dynamic, Collider::cuboid(Vec3::splat(0.3)).density(100.0)))
        .id();
    let w = walker(&mut sim, Vec3::ZERO);
    run(&mut sim, 0.3);
    let hit = sim.world.resource::<Physics>().ray(Vec3::new(0.0, 0.3, 0.0), Vec3::X, 10.0, &[w]).unwrap();
    assert_eq!(hit.entity, crate_);
    assert!((hit.distance - 1.7).abs() < 0.05 && hit.normal.x < -0.9);
    walk(&mut sim, w, Vec3::X * 2.0, 2.0);
    assert!(at(&sim, crate_).x > 3.0, "pushed along: {:?}", at(&sim, crate_));
    // Gone from the physics with the entity.
    sim.world.despawn(crate_);
    run(&mut sim, 0.05);
    assert!(sim.world.resource::<Physics>().ray(Vec3::new(0.0, 0.3, 0.0), Vec3::X, 10.0, &[w]).is_none());
}

#[test]
fn sphere_casts_stop_short_of_walls() {
    let mut sim = sim();
    sim.world.spawn((Transform::from_xyz(0.0, 0.0, -5.0), Collider::cuboid(Vec3::new(5.0, 5.0, 0.5))));
    run(&mut sim, 0.05);
    let hit = sim.world.resource::<Physics>().sphere_cast(Vec3::ZERO, -Vec3::Z, 0.3, 20.0, &[]).unwrap();
    assert!((hit.distance - 4.2).abs() < 0.05, "{}", hit.distance);
    // Scaled scenery: the shape takes the entity's scale.
    let mut sim2 = self::sim();
    sim2.world
        .spawn((Transform::from_xyz(0.0, 0.0, -5.0).with_scale(Vec3::splat(2.0)), Collider::cuboid(Vec3::splat(0.5))));
    run(&mut sim2, 0.05);
    let hit = sim2.world.resource::<Physics>().ray(Vec3::ZERO, -Vec3::Z, 20.0, &[]).unwrap();
    assert!((hit.distance - 4.0).abs() < 0.02, "{}", hit.distance);
}

// Joints and planar bodies.

fn ball_at(sim: &mut Sim, p: Vec3, r: f32) -> Entity {
    sim.world.spawn((Transform::from_translation(p), Body::Dynamic, Collider::ball(r))).id()
}

/// Seconds between the first and last upward zero crossings of `f`'s
/// samples (every 1/60 s), and how many periods that is.
fn period(samples: &[f32], mean: f32) -> f32 {
    let ups: Vec<f32> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < mean && w[1] >= mean)
        .map(|(i, w)| (i as f32 + (mean - w[0]) / (w[1] - w[0])) / 60.0)
        .collect();
    assert!(ups.len() >= 3, "not swinging: {ups:?}");
    (ups[ups.len() - 1] - ups[0]) / (ups.len() - 1) as f32
}

#[test]
fn a_pendulum_swings_with_its_length() {
    let mut sim = sim();
    // 1 m from the pivot, 0.2 rad out: T = 2π √(L / g) ≈ 2.006 s.
    let pivot = Vec3::new(0.0, 3.0, 0.0);
    let bob = ball_at(&mut sim, pivot + Vec3::new(0.2f32.sin(), -0.2f32.cos(), 0.0), 0.03);
    let j = sim.world.spawn(Joint::ball(bob).pivot(pivot)).id();
    let mut xs = Vec::new();
    for _ in 0..600 {
        sim.frame(1.0 / 60.0);
        xs.push(at(&sim, bob).x);
    }
    let t = period(&xs, 0.0);
    assert!((t - 2.006).abs() < 0.06, "{t}");
    let len = sim.world.resource::<Physics>().joint_position(j).unwrap();
    assert!(len < 0.01, "a ball joint keeps its points together: {len}");
    assert!((at(&sim, bob).distance(pivot) - 1.0).abs() < 0.01);
}

#[test]
fn a_motor_turns_a_hinged_door_to_its_limit_then_holds_it() {
    let mut sim = sim();
    sim.world.resource_mut::<Physics>().set_gravity(Vec3::ZERO);
    // A door 1 m wide, its hinge up its left edge.
    let door = sim
        .world
        .spawn((Transform::from_xyz(0.5, 1.0, 0.0), Body::Dynamic, Collider::cuboid(Vec3::new(0.5, 1.0, 0.03))))
        .id();
    let hinge = Joint::hinge(door, Vec3::Y)
        .pivot(Vec3::new(0.0, 1.0, 0.0))
        .motor(Motor::Speed { speed: 1.0, max_force: 500.0 });
    let j = sim.world.spawn(hinge).id();
    run(&mut sim, 1.0);
    let angle = |sim: &Sim| sim.world.resource::<Physics>().joint_position(j).unwrap();
    assert!((angle(&sim).abs() - 1.0).abs() < 0.12, "1 rad/s for 1 s: {}", angle(&sim));
    // The far edge is still 1 m from the hinge.
    let edge = sim.world.get::<Transform>(door).unwrap().transform_point(Vec3::new(0.5, 0.0, 0.0));
    assert!((Vec2::new(edge.x, edge.z).length() - 1.0).abs() < 0.01);
    // Limited to 1.2 rad (whichever way the motor turns it).
    let dir = angle(&sim).signum();
    let (lo, hi) = if dir > 0.0 { (0.0, 1.2) } else { (-1.2, 0.0) };
    sim.world.entity_mut(j).insert(hinge.limits(lo, hi));
    run(&mut sim, 2.0);
    assert!((angle(&sim).abs() - 1.2).abs() < 0.03, "stopped at the limit: {}", angle(&sim));
    // Then held at 0.3 rad: measured from where it was joined, not from now.
    sim.world.entity_mut(j).insert(hinge.limits(lo, hi).motor(Motor::Hold {
        target: 0.3 * dir,
        stiffness: 60.0,
        damping: 15.0,
    }));
    run(&mut sim, 3.0);
    assert!((angle(&sim) - 0.3 * dir).abs() < 0.03, "{}", angle(&sim));
}

#[test]
fn a_slider_lift_rides_its_rail() {
    let mut sim = sim();
    let lift =
        sim.world.spawn((Transform::from_xyz(2.0, 1.0, 0.0), Body::Dynamic, Collider::cuboid(Vec3::splat(0.4)))).id();
    let rail = Joint::slider(lift, Vec3::Y).limits(0.0, 2.0);
    let j = sim.world.spawn(rail).id();
    // Gravity holds it at the bottom of its rail, not the ground.
    run(&mut sim, 1.0);
    assert!((at(&sim, lift).y - 1.0).abs() < 0.02 && (at(&sim, lift).x - 2.0).abs() < 1e-3, "{}", at(&sim, lift));
    // A motor weaker than its weight (0.8 m of wood: ~3000 N) can't lift it.
    sim.world.entity_mut(j).insert(rail.motor(Motor::Speed { speed: 0.5, max_force: 1500.0 }));
    run(&mut sim, 1.0);
    assert!(at(&sim, lift).y < 1.05, "{}", at(&sim, lift));
    // Up at 0.5 m/s, stopping at the top.
    sim.world.entity_mut(j).insert(rail.motor(Motor::Speed { speed: 0.5, max_force: 5000.0 }));
    run(&mut sim, 2.0);
    let off = sim.world.resource::<Physics>().joint_position(j).unwrap();
    assert!((off - 1.0).abs() < 0.1, "{off}");
    run(&mut sim, 3.0);
    assert!((at(&sim, lift).y - 3.0).abs() < 0.03, "{}", at(&sim, lift));
}

#[test]
fn a_rope_is_slack_until_taut_and_lets_go_when_despawned() {
    let mut sim = sim();
    let pivot = Vec3::new(0.0, 5.0, 0.0);
    let weight = ball_at(&mut sim, pivot - Vec3::Y * 0.5, 0.1);
    let rope = sim.world.spawn(Joint::rope(weight, 2.0).at(Vec3::ZERO, pivot)).id();
    // Falls freely for the first 1.5 m (½ g t²: 0.3 s).
    run(&mut sim, 0.3);
    let fell = 4.5 - at(&sim, weight).y;
    assert!((fell - 0.44).abs() < 0.05, "free fall: {fell}");
    run(&mut sim, 2.0);
    let d = at(&sim, weight).distance(pivot);
    assert!((d - 2.0).abs() < 0.03, "taut at 2 m: {d}");
    sim.world.despawn(rope);
    run(&mut sim, 0.5);
    assert!(at(&sim, weight).y < 2.5, "let go: {}", at(&sim, weight));
}

#[test]
fn a_spring_bounces_with_its_stiffness_and_mass() {
    let mut sim = sim();
    sim.world.resource_mut::<Physics>().set_gravity(Vec3::ZERO);
    let anchor = Vec3::new(0.0, 2.0, 0.0);
    let b = ball_at(&mut sim, anchor + Vec3::X * 1.3, 0.1);
    sim.world.spawn(Joint::spring(b, 1.0, 200.0, 0.0).at(Vec3::ZERO, anchor));
    run(&mut sim, 1.0 / 60.0);
    let m = sim.world.resource::<Physics>().mass(b).unwrap();
    let mut xs = Vec::new();
    for _ in 0..300 {
        sim.frame(1.0 / 60.0);
        xs.push(at(&sim, b).x);
    }
    // T = 2π √(m / k).
    let want = std::f32::consts::TAU * (m / 200.0).sqrt();
    let t = period(&xs, 1.0);
    assert!((t - want).abs() < want * 0.05, "{t} vs {want} (mass {m})");
}

#[test]
fn a_chain_of_links_hangs_its_length_and_welded_parts_stay_put() {
    let mut sim = sim();
    floor(&mut sim);
    // Ten 0.2 m links from a beam at 4 m, hanging (a little aslant): they
    // swing straight and hang 2 m, not stretched.
    let top = Vec3::new(0.0, 4.0, 0.0);
    let step = Vec3::new(0.03, -0.2, 0.0).normalize() * 0.2;
    let mut prev = None;
    let mut last = Entity::PLACEHOLDER;
    for i in 1..=10 {
        let p = top + step * i as f32;
        let link = ball_at(&mut sim, p, 0.05);
        let j = Joint::ball(link).pivot(p - step);
        sim.world.spawn(match prev {
            Some(other) => j.to(other),
            None => j,
        });
        prev = Some(link);
        last = link;
    }
    run(&mut sim, 4.0);
    let end = at(&sim, last);
    assert!(end.distance(top) < 2.02 && top.y - end.y > 1.95, "{end}");
    // A box welded to another, both dropped: the second keeps its place on
    // the first as they land and tip.
    let a =
        sim.world.spawn((Transform::from_xyz(5.0, 2.0, 0.0), Body::Dynamic, Collider::cuboid(Vec3::splat(0.3)))).id();
    let b =
        sim.world.spawn((Transform::from_xyz(5.6, 2.3, 0.0), Body::Dynamic, Collider::cuboid(Vec3::splat(0.2)))).id();
    sim.world.spawn(Joint::fixed(b).to(a));
    run(&mut sim, 3.0);
    let (ta, tb) = (*sim.world.get::<Transform>(a).unwrap(), *sim.world.get::<Transform>(b).unwrap());
    let local = ta.rotation.inverse() * (tb.translation - ta.translation);
    assert!(local.distance(Vec3::new(0.6, 0.3, 0.0)) < 0.02, "{local}");
    assert!(ta.rotation.angle_between(tb.rotation) < 0.02);
    assert!(ta.translation.y < 1.0, "landed: {}", ta.translation);
}

#[test]
fn planar_bodies_and_characters_stay_in_their_plane() {
    let mut sim = sim();
    floor(&mut sim);
    // A crate shoved sideways and out of the plane, tumbling: z stays,
    // it turns only about z.
    let crate_ = sim
        .world
        .spawn((Transform::from_xyz(0.0, 1.0, 2.0), Body::Dynamic, Planar, Collider::rect(Vec2::new(0.3, 0.3))))
        .id();
    run(&mut sim, 1.0 / 60.0);
    sim.world.resource_mut::<Physics>().set_velocity(crate_, Vec3::new(3.0, 2.0, 4.0));
    run(&mut sim, 2.0);
    let t = *sim.world.get::<Transform>(crate_).unwrap();
    assert!((t.translation.z - 2.0).abs() < 1e-4 && t.translation.x > 1.0, "{}", t.translation);
    let (axis, angle) = t.rotation.to_axis_angle();
    assert!(angle < 1e-3 || axis.z.abs() > 0.999, "{axis} {angle}");
    // A seesaw: a plank on a hinge about z, a heavy ball dropped on its
    // right end tips it right side down.
    let plank = sim
        .world
        .spawn((Transform::from_xyz(4.0, 1.0, 0.0), Body::Dynamic, Planar, Collider::rect(Vec2::new(1.5, 0.05))))
        .id();
    let tilt = sim.world.spawn(Joint::hinge(plank, Vec3::Z)).id();
    let heavy = sim
        .world
        .spawn((Transform::from_xyz(5.2, 2.0, 0.0), Body::Dynamic, Planar, Collider::circle(0.2).density(3000.0)))
        .id();
    run(&mut sim, 1.5);
    let a = sim.world.resource::<Physics>().joint_position(tilt).unwrap();
    assert!(a < -0.3, "tipped clockwise (right down): {a}");
    assert!(at(&sim, heavy).z.abs() < 1e-4);
    // A planar character walking with some z in its move stays at z = 0.
    let w = sim.world.spawn((Transform::from_xyz(-4.0, 0.0, 0.0), CharacterController::default(), Planar)).id();
    walk(&mut sim, w, Vec3::new(1.0, 0.0, 1.0), 1.0);
    assert!(at(&sim, w).z.abs() < 1e-5 && (at(&sim, w).x + 3.0).abs() < 0.1, "{}", at(&sim, w));
    // A polygon (a wedge) rests on the floor.
    let wedge = sim
        .world
        .spawn((
            Transform::from_xyz(-2.0, 1.0, 0.0),
            Body::Dynamic,
            Planar,
            Collider::polygon(&[Vec2::new(-0.5, 0.0), Vec2::new(0.5, 0.0), Vec2::new(0.5, 0.4)]),
        ))
        .id();
    run(&mut sim, 2.0);
    assert!(at(&sim, wedge).y.abs() < 0.03, "{}", at(&sim, wedge));
}

/// Planar bodies hinged to each other (a plank bridge): calm, as in 3D.
/// (Locking what both already can't do left the solver no mass: the
/// planks flew apart at over 1000 m/s.)
#[test]
fn hinged_planar_bodies_stay_calm() {
    for planar in [false, true] {
        let mut sim = sim();
        let n = 6;
        let ends: Vec<Vec2> = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                Vec2::new(t * 6.0, 5.0 - 2.0 * t * (1.0 - t))
            })
            .collect();
        let mut prev: Option<Entity> = None;
        let mut planks = Vec::new();
        for w in ends.windows(2) {
            let d = w[1] - w[0];
            let mut e = sim.world.spawn((
                Transform::from_translation(((w[0] + w[1]) / 2.0).extend(0.0))
                    .with_rotation(Quat::from_rotation_z(d.y.atan2(d.x))),
                Body::Dynamic,
                Collider::rect(Vec2::new(d.length() / 2.0 - 0.02, 0.09)),
            ));
            if planar {
                e.insert(Planar);
            }
            let e = e.id();
            let j = Joint::hinge(e, Vec3::Z).pivot(w[0].extend(0.0));
            sim.world.spawn(match prev {
                Some(p) => j.to(p),
                None => j,
            });
            prev = Some(e);
            planks.push(e);
        }
        sim.world.spawn(Joint::hinge(prev.unwrap(), Vec3::Z).pivot(ends[n].extend(0.0)));
        let mut fastest = 0.0f32;
        for _ in 0..120 {
            sim.frame(1.0 / 60.0);
            for &p in &planks {
                fastest = fastest.max(sim.world.resource::<Physics>().velocity(p).unwrap().length());
            }
        }
        assert!(fastest < 1.0, "planar {planar}: {fastest} m/s");
    }
}

#[test]
fn what_is_underfoot() {
    let mut sim = sim();
    let ground = floor(&mut sim);
    let slab = sim
        .world
        .spawn((Transform::from_xyz(3.0, 0.1, 0.0), Collider::cuboid(Vec3::new(1.0, 0.1, 1.0)), Surface::WOOD))
        .id();
    let w = walker(&mut sim, Vec3::new(3.0, 0.2, 0.0));
    run(&mut sim, 0.1);
    // On the slab: wood (the walker itself passed through).
    assert_eq!(surface_under(&sim.world, Vec3::new(3.0, 0.2, 0.0), &[w]), Some((slab, Some(Surface::WOOD))));
    // On the floor: untagged, the game decides.
    assert_eq!(surface_under(&sim.world, Vec3::new(-3.0, 0.0, 0.0), &[w]), Some((ground, None)));
    // In the air: nothing.
    assert_eq!(surface_under(&sim.world, Vec3::new(-3.0, 3.0, 0.0), &[w]), None);
}

/// Setting a dynamic body's `Transform` moves it there (a respawn, a
/// teleport), instead of the next step putting it back.
#[test]
fn a_dynamic_body_moved_by_the_game_goes_there() {
    let mut sim = sim();
    floor(&mut sim);
    let ball = ball_at(&mut sim, Vec3::new(0.0, 0.5, 0.0), 0.25);
    run(&mut sim, 1.0);
    sim.world.get_mut::<Transform>(ball).unwrap().translation = Vec3::new(8.0, 3.0, -2.0);
    run(&mut sim, 0.05);
    let p = at(&sim, ball);
    assert!((p.x - 8.0).abs() < 0.05 && (p.z + 2.0).abs() < 0.05 && p.y > 2.5, "{p}");
    // It falls from there and lands.
    run(&mut sim, 2.0);
    let p = at(&sim, ball);
    assert!((p - Vec3::new(8.0, 0.25, -2.0)).length() < 0.1, "{p}");
}

/// Something despawned inside a trigger leaves it: a "stopped" contact,
/// so a pressure plate or a zone count doesn't keep it for ever.
#[test]
fn despawned_things_leave_their_triggers() {
    let mut sim = sim();
    let zone = sim.world.spawn((Transform::IDENTITY, Collider::cuboid(Vec3::splat(2.0)).sensor())).id();
    let w = walker(&mut sim, Vec3::new(0.0, -0.5, 0.0));
    sim.world.get_mut::<CharacterController>(w).unwrap().gravity = 0.0;
    let mut seen = Vec::new();
    let mut cursor = sim.world.resource::<ae_world::bevy_ecs::message::Messages<Contact>>().get_cursor();
    let mut read = |sim: &mut Sim, seen: &mut Vec<bool>| {
        let msgs = sim.world.resource::<ae_world::bevy_ecs::message::Messages<Contact>>();
        seen.extend(cursor.read(msgs).filter(|c| c.other(zone) == Some(w)).map(|c| c.started));
    };
    for _ in 0..10 {
        sim.frame(1.0 / 60.0);
        read(&mut sim, &mut seen);
    }
    assert_eq!(seen, [true], "entered");
    sim.world.despawn(w);
    for _ in 0..10 {
        sim.frame(1.0 / 60.0);
        read(&mut sim, &mut seen);
    }
    assert_eq!(seen, [true, false], "left when despawned");
}

/// A joint from a body to itself (an editor slip) joins nothing: no panic,
/// the body falls as if it weren't there.
#[test]
fn a_joint_to_itself_is_ignored() {
    let mut sim = sim();
    floor(&mut sim);
    let ball = ball_at(&mut sim, Vec3::new(0.0, 2.0, 0.0), 0.25);
    sim.world.spawn(Joint::ball(ball).to(ball));
    run(&mut sim, 1.5);
    assert!((at(&sim, ball).y - 0.25).abs() < 0.05, "{}", at(&sim, ball));
}

/// Odd and broken shapes (a NaN size from bad maths or a file, a zero
/// scale, a mesh indexing past its vertices) make no collider, instead of
/// panicking inside rapier, and leave the rest of the world working.
#[test]
fn broken_shapes_are_left_out() {
    let mut sim = sim();
    floor(&mut sim);
    let shapes = [
        Collider::ball(-1.0),
        Collider::ball(0.0),
        Collider::cuboid(Vec3::new(0.0, -1.0, 1.0)),
        Collider::capsule(-1.0, 0.0),
        Collider::new(Shape::ConvexHull(vec![Vec3::ZERO, Vec3::X])),
        Collider::new(Shape::TriMesh { vertices: vec![Vec3::ZERO], indices: vec![[0, 1, 2]] }),
        Collider::new(Shape::HeightField { heights: vec![0.0; 3], resolution: 2, size: 1.0 }),
        Collider::ball(f32::NAN),
        Collider::cuboid(Vec3::new(1.0, f32::INFINITY, 1.0)),
        Collider::ball(1.0).offset(Vec3::NAN),
    ];
    for c in shapes {
        sim.world.spawn((Transform::from_xyz(3.0, 2.0, 0.0), Body::Dynamic, c.clone()));
        sim.world.spawn((Transform::from_xyz(3.0, 2.0, 0.0), c));
    }
    sim.world.spawn((Transform::from_scale(Vec3::ZERO), Body::Dynamic, Collider::ball(1.0)));
    sim.world.spawn((Transform::from_xyz(f32::NAN, 1.0, 0.0), Body::Dynamic, Collider::ball(1.0)));
    let ball = ball_at(&mut sim, Vec3::new(-3.0, 2.0, 0.0), 0.25);
    // Made, then sent to NaN; a character asked to walk at NaN.
    let lost = ball_at(&mut sim, Vec3::new(6.0, 2.0, 0.0), 0.25);
    let lift = sim.world.spawn((Transform::from_xyz(-6.0, 1.0, 0.0), Body::Kinematic, Collider::ball(0.5))).id();
    let w = walker(&mut sim, Vec3::new(0.0, 0.0, 5.0));
    run(&mut sim, 0.1);
    sim.world.get_mut::<Transform>(lost).unwrap().translation = Vec3::NAN;
    sim.world.get_mut::<Transform>(lift).unwrap().rotation = Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0);
    sim.world.get_mut::<CharacterMove>(w).unwrap().velocity = Vec3::new(f32::NAN, 0.0, 1.0);
    sim.world.get_mut::<CharacterMove>(w).unwrap().push = Vec3::INFINITY;
    run(&mut sim, 1.5);
    assert!((at(&sim, ball).y - 0.25).abs() < 0.05, "the rest still works: {}", at(&sim, ball));
    assert!(at(&sim, w).is_finite(), "the walker stays somewhere: {}", at(&sim, w));
}
