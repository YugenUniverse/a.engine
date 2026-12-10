use ae_raster::Heightmap;
use ae_world::glam::{Quat, Vec2, Vec3};
use ae_world::prelude::*;

/// A ramp rising 0.5 per unit along x.
fn ramp() -> Terrain {
    Terrain::new(Heightmap::from_fn(Vec2::ZERO, 40.0, 81, |x, _| x * 0.5))
}

#[derive(Component)]
struct Drive;

fn drive(time: Res<Time>, mut q: Query<&mut Transform, With<Drive>>) {
    for mut t in &mut q {
        t.translation.x += time.delta();
        // Sets its own heading every step, as a game would.
        t.rotation = Quat::from_rotation_y(0.3);
    }
}

#[test]
fn things_stand_on_the_ground_and_lean_with_it() {
    let mut sim = Sim::new();
    sim.world.insert_resource(ramp());
    sim.add_fixed(drive);
    let cart = sim.world.spawn((Transform::from_xyz(2.0, 0.0, 0.0), OnGround::at(0.1).tilted(1.0, 1.0), Drive)).id();
    let rider = sim.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), ChildOf(cart))).id();
    let post = sim.world.spawn((Transform::from_xyz(-4.0, 9.0, 3.0), OnGround::default())).id();
    for _ in 0..60 {
        sim.frame(1.0 / 60.0);
    }
    let t = *sim.world.get::<Transform>(cart).unwrap();
    assert!((t.translation.y - (t.translation.x * 0.5 + 0.1)).abs() < 1e-4, "{}", t.translation);
    // The game's own rotation is untouched; the lean is in the world transform.
    assert_eq!(t.rotation, Quat::from_rotation_y(0.3));
    let g = sim.world.get::<GlobalTransform>(cart).unwrap().0;
    let up = g.transform_vector3(Vec3::Y).normalize();
    let slope_up = Vec3::new(-0.5, 1.0, 0.0).normalize();
    assert!(up.dot(slope_up) > 0.999, "leans to the slope: {up}");
    // The child rides along, one unit up the slope's normal.
    let r = sim.world.get::<GlobalTransform>(rider).unwrap().translation();
    assert!((r - (t.translation + slope_up)).length() < 1e-3, "{r}");
    assert_eq!(
        ae_world::world_transform(&sim.world, rider).unwrap(),
        sim.world.get::<GlobalTransform>(rider).unwrap().0
    );
    // Upright things stay upright.
    let p = *sim.world.get::<Transform>(post).unwrap();
    assert!((p.translation.y + 2.0).abs() < 1e-4);
    let up = sim.world.get::<GlobalTransform>(post).unwrap().0.transform_vector3(Vec3::Y);
    assert!((up - Vec3::Y).length() < 1e-6);
}

#[test]
fn without_terrain_nothing_moves() {
    let mut sim = Sim::new();
    let e = sim.world.spawn((Transform::from_xyz(1.0, 3.0, 0.0), OnGround::at(0.5).tilted(1.0, 1.0))).id();
    sim.frame(1.0 / 60.0);
    assert_eq!(sim.world.get::<Transform>(e).unwrap().translation, Vec3::new(1.0, 3.0, 0.0));
}

#[test]
fn on_ground_saves_in_scenes() {
    let reg = SceneRegistry::new();
    let p = reg.load(r#"(entities: [(name: "post", components: { "OnGround": (offset: 0.2) })])"#).unwrap();
    let mut sim = Sim::new();
    sim.world.insert_resource(ramp());
    let e = p.spawn_at(&mut sim.world, Transform::from_xyz(4.0, 0.0, 0.0))[0];
    sim.frame(1.0 / 60.0);
    assert!((sim.world.get::<Transform>(e).unwrap().translation.y - 2.2).abs() < 1e-4);
}
