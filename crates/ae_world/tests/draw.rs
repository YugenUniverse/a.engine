use ae_core::Rect;
use ae_gpu3d::Gpu3D;
use ae_raster::glam::{Quat, Vec3};
use ae_raster::{Camera3D, Light, Material, Mesh};
use ae_render::gpu::{headless_context, read_texture};
use ae_world::prelude::*;

const SIZE: (u32, u32) = (160, 120);

/// Brightness of the rendered picture, summed per screen half (left, right).
fn halves(g: &mut Gpu3D, ctx: &ae_render::gpu::GpuContext) -> (f32, f32) {
    let img = read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    img.save_png(std::env::temp_dir().join("ae_world.png")).ok();
    let (mut l, mut r) = (0.0, 0.0);
    for (i, p) in img.rgba.chunks(4).enumerate() {
        let b = (p[0] as f32 + p[1] as f32 + p[2] as f32) / 765.0;
        if (i % img.w as usize) < img.w as usize / 2 { l += b } else { r += b }
    }
    (l, r)
}

#[test]
fn a_world_draws_hides_and_carries_its_lights() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => return eprintln!("skipping world draw test: {e}"),
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let cube = g.upload(&Mesh::cube(1.0));
    let floor = g.upload(&Mesh::plane(10.0, 1));
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 6.0, 6.0), Vec3::ZERO, 50.0);
    g.ambient = Vec3::splat(0.02);
    g.fit_pixels(Rect::new(0, 0, 80, 30), SIZE);

    let mut sim = Sim::new();
    let w = &mut sim.world;
    w.spawn(MeshDraw::new(floor, Material::color(Vec3::splat(0.8))));
    // A carrier with a lamp on a pole: the lamp's light goes where the carrier goes.
    let carrier =
        w.spawn((Transform::from_xyz(-3.0, 0.5, 0.0), MeshDraw::new(cube, Material::color(Vec3::splat(0.5))))).id();
    let lamp = w
        .spawn((
            Transform::from_xyz(0.0, 1.0, 0.0),
            LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::splat(3.0), range: 4.0 }),
            ChildOf(carrier),
        ))
        .id();
    // A row of five same-material cubes: one instanced draw.
    for k in 0..5 {
        w.spawn((
            Transform::from_xyz(-2.0 + k as f32, 0.2, -3.5).with_scale(Vec3::splat(0.3)),
            MeshDraw::new(cube, Material::color(Vec3::ONE)),
            ChildOf(carrier),
        ));
    }
    let frame = |sim: &mut Sim, g: &mut Gpu3D| {
        sim.frame(1.0 / 60.0);
        g.lights.clear();
        g.begin(Vec3::ZERO);
        let d = draw_world(&mut sim.world, g);
        g.render_layer();
        d
    };

    let d = frame(&mut sim, &mut g);
    assert_eq!((d.meshes, d.lights), (7, 1));
    assert_eq!(g.lights.len(), 1);
    match g.lights[0] {
        Light::Point { pos, .. } => assert!((pos - Vec3::new(-3.0, 1.5, 0.0)).length() < 1e-4, "{pos}"),
        _ => panic!("a point light"),
    }
    let (l, r) = halves(&mut g, &ctx);
    assert!(l > r * 2.0, "lit on the left: {l} vs {r}");

    // Carried to the right, the light lights the right.
    sim.world.get_mut::<Transform>(carrier).unwrap().translation.x = 3.0;
    sim.world.get_mut::<Transform>(carrier).unwrap().rotation = Quat::from_rotation_y(0.3);
    frame(&mut sim, &mut g);
    let (l, r) = halves(&mut g, &ctx);
    assert!(r > l * 2.0, "lit on the right: {l} vs {r}");

    // Hiding the carrier hides everything under it, its light too.
    sim.world.entity_mut(carrier).insert(Hidden);
    let d = frame(&mut sim, &mut g);
    assert_eq!((d.meshes, d.lights), (1, 0));
    sim.world.entity_mut(carrier).remove::<Hidden>();
    sim.world.entity_mut(lamp).insert(Hidden);
    let d = frame(&mut sim, &mut g);
    assert_eq!((d.meshes, d.lights), (7, 0));
}
