use ae_raster::Camera3D;
use ae_world::glam::Vec3;
use ae_world::prelude::*;
use ae_world::{CameraKey, CameraTrack};

#[test]
fn a_track_plays_back_the_views_its_keys_took() {
    let mut world = World::new();
    let track = world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), CameraTrack::default())).id();
    let views = [
        Camera3D::looking_at(Vec3::new(5.0, 4.0, 5.0), Vec3::ZERO, 50.0),
        Camera3D::looking_at(Vec3::new(-6.0, 2.0, 1.0), Vec3::new(0.0, 1.0, 0.0), 70.0),
        Camera3D::looking_at(Vec3::new(0.0, 9.0, -4.0), Vec3::new(1.0, 0.0, 0.0), 60.0),
    ];
    // Keyed out of order, under a raised track: put back in the track's space.
    for (i, cam) in views.iter().enumerate().rev() {
        let (key, mut t) = CameraKey::from_camera(cam, i as f32 * 2.0, 6.0);
        t.translation.y -= 1.0;
        world.spawn((t, key, ChildOf(track)));
    }
    assert_eq!(CameraTrack::keys(&world, track).len(), 3);
    let path = CameraTrack::path(&world, track);
    assert_eq!(path.duration(), 4.0);
    for (i, want) in views.iter().enumerate() {
        let mut cam = Camera3D::default();
        path.apply(i as f32 * 2.0, &mut cam);
        assert!(cam.position.distance(want.position) < 1e-4, "{i}: {:?} {:?}", cam.position, want.position);
        assert!(cam.forward().dot(want.forward()) > 0.9999, "{i}: looks the same way");
        match cam.projection {
            ae_raster::Projection::Perspective { fov_y } => {
                let want = match want.projection {
                    ae_raster::Projection::Perspective { fov_y } => fov_y,
                    _ => unreachable!(),
                };
                assert!((fov_y - want).abs() < 1e-4)
            }
            _ => panic!(),
        }
    }
    // Looped: past the end, round again.
    world.get_mut::<CameraTrack>(track).unwrap().looped = Some(2.0);
    let path = CameraTrack::path(&world, track);
    let (mut a, mut b) = (Camera3D::default(), Camera3D::default());
    path.apply(1.0, &mut a);
    path.apply(7.0, &mut b);
    assert!(a.position.distance(b.position) < 1e-3);
    // And they save.
    let reg = SceneRegistry::new();
    let text = reg.save(&reg.capture(&world, &[track])).unwrap();
    assert!(text.contains("CameraKey") && text.contains("looped"), "{text}");
}
