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
