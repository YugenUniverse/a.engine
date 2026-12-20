//! A mesh uploaded with levels of detail is drawn coarser as it stands
//! smaller on screen, and whole up close or with `lod_pixels` at 0.

use ae_core::Rect;
use ae_gpu3d::Gpu3D;
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Material, Mesh, Projection};
use ae_render::gpu::headless_context;

#[test]
fn far_meshes_draw_fewer_triangles() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping levels of detail test: {e}");
            return;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    g.fit_pixels(Rect::new(0, 0, 160, 90), (1280, 720));
    g.camera = Camera3D::looking_at(Vec3::ZERO, Vec3::new(0.0, 0.0, -10.0), 50.0);
    let ball = Mesh::sphere(1.0, 64, 32);
    let full = ball.triangle_count();
    let lods = ball.lods(&[0.05, 0.1, 0.2, 0.4]);
    assert!(lods.len() >= 2, "{}", lods.len());
    let id = g.upload_with_lods(&ball, &lods);
    let tris = |g: &mut Gpu3D, at: f32| {
        g.begin(Vec3::ZERO);
        g.draw(id, Mat4::from_translation(Vec3::new(0.0, 0.0, -at)), &Material::default());
        g.render_layer();
        g.stats.triangles
    };
    let counts: Vec<usize> = [3.0, 30.0, 60.0, 250.0].iter().map(|&d| tris(&mut g, d)).collect();
    assert_eq!(counts[0], full, "up close, whole: {counts:?}");
    assert!(counts.windows(2).all(|w| w[1] <= w[0]), "coarser further off: {counts:?}");
    assert!(counts[3] < counts[1], "coarse far away: {counts:?}");
    assert!(counts.iter().all(|&c| c == full || lods.iter().any(|l| l.indices.len() / 3 == c)), "{counts:?}");
    // Grown with its placement, it stands larger: finer again.
    g.begin(Vec3::ZERO);
    g.draw(
        id,
        Mat4::from_translation(Vec3::new(0.0, 0.0, -250.0)) * Mat4::from_scale(Vec3::splat(80.0)),
        &Material::default(),
    );
    g.render_layer();
    assert_eq!(g.stats.triangles, full);
    // Off: always whole.
    g.lod_pixels = 0.0;
    assert_eq!(tris(&mut g, 250.0), full);
    // Orthographic: chosen by the view's height, not distance.
    g.lod_pixels = 2.0;
    g.camera.projection = Projection::Orthographic { height: 4.0 };
    assert_eq!(tris(&mut g, 300.0), full);
    g.camera.projection = Projection::Orthographic { height: 4000.0 };
    assert!(tris(&mut g, 3.0) < full);
}
