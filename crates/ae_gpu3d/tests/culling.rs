//! Mesh instances out of view are skipped, unless they may cast a shadow
//! into view.

use ae_core::Rect;
use ae_gpu3d::Gpu3D;
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Material, Mesh, Shadow};
use ae_render::gpu::headless_context;

#[test]
fn out_of_view_instances_are_culled() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping culling test: {e}");
            return;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    g.fit_pixels(Rect::new(0, 0, 80, 25), (320, 200));
    // Looking down -Z from the origin.
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -10.0), 60.0);
    let cube = g.upload(&Mesh::cube(1.0));
    let ahead = Mat4::from_translation(Vec3::new(0.0, 1.0, -5.0));
    let behind = Mat4::from_translation(Vec3::new(0.0, 1.0, 5.0));
    let far_side = Mat4::from_translation(Vec3::new(60.0, 1.0, -5.0));
    // A big box mostly off to the side but reaching into view.
    let reaching = Mat4::from_translation(Vec3::new(8.0, 1.0, -5.0)) * Mat4::from_scale(Vec3::new(14.0, 1.0, 1.0));

    let frame = |g: &mut Gpu3D| {
        g.begin(Vec3::ZERO);
        g.draw_instanced(cube, &[ahead, behind, far_side, reaching], &Material::default());
        g.render_layer();
        g.stats
    };
    let s = frame(&mut g);
    assert_eq!((s.instances, s.culled), (2, 2), "{s:?}");

    // Shadows around the camera: the cube just behind may shade the view,
    // the far one can't.
    g.shadow = Some(Shadow { center: Vec3::ZERO, radius: 8.0, ..Shadow::default() });
    let s = frame(&mut g);
    assert_eq!((s.instances, s.culled), (3, 1), "{s:?}");

    // Culling off: everything drawn.
    g.cull = false;
    let s = frame(&mut g);
    assert_eq!((s.instances, s.culled), (4, 0), "{s:?}");

    // A big group (culled in chunks on several threads): the same choice
    // for each instance.
    g.cull = true;
    let many: Vec<Mat4> = [ahead, behind, far_side, reaching].into_iter().cycle().take(5000).collect();
    for (shadow, culled) in
        [(None, 2500), (Some(Shadow { center: Vec3::ZERO, radius: 8.0, ..Shadow::default() }), 1250)]
    {
        g.shadow = shadow;
        g.begin(Vec3::ZERO);
        g.draw_instanced(cube, &many, &Material::default());
        g.render_layer();
        assert_eq!((g.stats.instances, g.stats.culled), (5000 - culled, culled), "{:?}", g.stats);
    }

    // All culled: no draw at all.
    g.cull = true;
    g.shadow = None;
    g.begin(Vec3::ZERO);
    g.draw(cube, behind, &Material::default());
    g.render_layer();
    assert_eq!((g.stats.draws, g.stats.culled), (0, 1));
}
