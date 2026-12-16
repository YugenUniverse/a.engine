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

#[test]
fn terrain_patches_are_shaped_painted_and_saved() {
    use ae_world::TerrainPatch;
    let mut p = TerrainPatch::flat(10.0, 21, Default::default());
    assert_eq!(p.step(), 0.5);
    assert_eq!(p.height_at(1.0, 1.0), 0.0);

    // Raise: most in the middle, nothing past the rim.
    p.raise(0.0, 0.0, 2.0, 1.0);
    assert!((p.height_at(0.0, 0.0) - 1.0).abs() < 1e-5);
    let mid = p.height_at(1.0, 0.0);
    assert!(mid > 0.1 && mid < 0.9, "{mid}");
    assert_eq!(p.height_at(2.5, 0.0), 0.0);
    // Smooth takes the peak down; flatten brings it to a level.
    p.smooth(0.0, 0.0, 1.0, 1.0);
    assert!(p.height_at(0.0, 0.0) < 1.0);
    p.flatten(0.0, 0.0, 3.0, 0.25, 1.0);
    assert!((p.height_at(0.0, 0.0) - 0.25).abs() < 1e-5);
    // Off the edge does nothing (and doesn't panic).
    p.raise(40.0, 40.0, 2.0, 1.0);
    assert!(p.covers(5.0, -5.0) && !p.covers(5.1, 0.0));

    // Paint: layer 2 in the middle, layer 0 left elsewhere.
    p.paint(0.0, 0.0, 1.5, 2, 1.0);
    let w = p.weights_at(0.0, 0.0);
    assert!((w.z - 1.0).abs() < 0.01 && w.x < 0.01, "{w:?}");
    assert!((p.weights_at(4.0, 4.0).x - 1.0).abs() < 0.01);
    // The mesh carries it: a vertex per sample, the weights in its colours.
    let m = p.mesh();
    assert_eq!(m.vertices.len(), 21 * 21);
    let centre = m.vertices.iter().find(|v| v.pos.x.abs() < 1e-4 && v.pos.z.abs() < 1e-4).unwrap();
    assert!(centre.color.y > 0.9, "layer 2 is green in the splat colours: {:?}", centre.color);
    assert!((centre.pos.y - 0.25).abs() < 1e-5);

    // Saved and loaded with the scene, like any component.
    let mut world = World::new();
    let e = world.spawn((Transform::from_xyz(5.0, 1.0, 0.0), p.clone())).id();
    let reg = SceneRegistry::new();
    let text = reg.save(&reg.capture(&world, &[e])).unwrap();
    let mut back = World::new();
    let e2 = reg.load(&text).unwrap().spawn(&mut back)[0];
    assert_eq!(back.get::<TerrainPatch>(e2), Some(&p));
    // Placed in the world, its heights move with it.
    let map = p.heightmap(Vec3::new(5.0, 1.0, 0.0));
    assert!((map.height_at(5.0, 0.0) - 1.25).abs() < 1e-5);
}

/// A patch's resolution from a file (or a slip of the editor) is held to
/// `TerrainPatch::MAX_RESOLUTION`: no overflow, no allocation of billions.
#[test]
fn huge_patch_resolutions_are_held_down() {
    use ae_world::TerrainPatch;
    let p = TerrainPatch::flat(10.0, 70_000, Default::default());
    assert_eq!(p.resolution, TerrainPatch::MAX_RESOLUTION);
    assert_eq!(p.heights.len(), (TerrainPatch::MAX_RESOLUTION as usize).pow(2));
    // Read from a scene with no heights: the map is the capped size.
    let loaded = TerrainPatch { resolution: u32::MAX, heights: Vec::new(), ..TerrainPatch::default() };
    assert_eq!(loaded.heightmap(Vec3::ZERO).resolution, TerrainPatch::MAX_RESOLUTION);
    assert_eq!(loaded.height_at(0.0, 0.0), 0.0);
}
