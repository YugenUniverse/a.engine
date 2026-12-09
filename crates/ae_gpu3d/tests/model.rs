//! glTF models drawn by the GPU renderer.

use ae_asset::Model;
use ae_core::Rect;
use ae_gpu3d::Gpu3D;
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Light};
use ae_render::gpu::{headless_context, read_texture};

const SIZE: (u32, u32) = (320, 240);

fn asset(path: &str) -> String {
    format!("{}/../../assets/models/{path}", env!("CARGO_MANIFEST_DIR"))
}

/// The fox, uploaded and drawn at rest from the side: it covers a fair part
/// of the view in its texture's orange.
#[test]
fn draws_the_fox_textured() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping model test: {e}");
            return;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let fox = Model::load(asset("fox/fox.glb")).unwrap();
    let gpu_fox = g.upload_model(&fox);
    assert_eq!(gpu_fox.primitive_count(), 1);
    // Centimetres → metres; the fox is about 1 m long.
    let (lo, hi) = fox.bounds();
    let center = (lo + hi) * 0.5 * 0.01;
    g.camera = Camera3D::looking_at(center + Vec3::new(2.2, 0.3, 0.0), center, 45.0);
    g.lights = vec![Light::Directional { dir: Vec3::new(-0.6, -0.7, -0.3).normalize(), color: Vec3::splat(0.9) }];
    g.ambient = Vec3::splat(0.3);
    g.fit_pixels(Rect::new(0, 0, 80, 30), SIZE);
    g.begin(Vec3::ZERO);
    g.draw_model(&gpu_fox, Mat4::from_scale(Vec3::splat(0.01)));
    g.render_layer();
    let img = read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    img.save_png(std::env::temp_dir().join("ae_fox.png")).ok();
    let px: Vec<&[u8]> = img.rgba.chunks(4).collect();
    let covered = px.iter().filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 30).count();
    let orange = px.iter().filter(|p| p[0] > 90 && p[0] as f32 > p[2] as f32 * 1.6 && p[1] > 20).count();
    let total = (SIZE.0 * SIZE.1) as usize;
    eprintln!("fox covers {covered} px, {orange} orange, of {total}");
    assert!(covered > total / 20, "the fox should fill part of the view ({covered})");
    assert!(orange > covered / 3, "mostly its orange fur ({orange} of {covered})");
}

/// Posed drawing bends the uploaded mesh: half a stride into the walk,
/// the picture differs from the rest pose, and drawing the same pose
/// twice gives the same picture (the mesh is updated, not stacked).
#[test]
fn draws_the_fox_posed() {
    let Ok(ctx) = headless_context() else { return };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let fox = Model::load(asset("fox/fox.glb")).unwrap();
    let gpu_fox = g.upload_model(&fox);
    let (lo, hi) = fox.bounds();
    let center = (lo + hi) * 0.5 * 0.01;
    g.camera = Camera3D::looking_at(center + Vec3::new(2.2, 0.3, 0.0), center, 45.0);
    g.lights = vec![Light::Directional { dir: Vec3::new(-0.6, -0.7, -0.3).normalize(), color: Vec3::splat(0.9) }];
    g.ambient = Vec3::splat(0.3);
    g.fit_pixels(Rect::new(0, 0, 80, 30), SIZE);
    let walk = fox.animation("Walk").unwrap();
    let mut shot = |pose: &ae_asset::Pose| {
        g.begin(Vec3::ZERO);
        g.draw_model_posed(&gpu_fox, &fox, pose, Mat4::from_scale(Vec3::splat(0.01)), |m| *m);
        g.render_layer();
        read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap()
    };
    let rest = shot(&ae_asset::Pose::rest(&fox));
    let mid = shot(&walk.pose(&fox, walk.duration * 0.5));
    let again = shot(&walk.pose(&fox, walk.duration * 0.5));
    mid.save_png(std::env::temp_dir().join("ae_fox_walk.png")).ok();
    let diff = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p[..3] != q[..3]).count();
    let moved = diff(&rest.rgba, &mid.rgba);
    assert!(moved > 300, "mid-stride should look different from rest ({moved} px)");
    assert_eq!(diff(&mid.rgba, &again.rgba), 0, "same pose, same picture");
}
