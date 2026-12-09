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

/// A camera and light on the fox, for the posed tests.
fn fox_view(g: &mut Gpu3D, fox: &Model) {
    let (lo, hi) = fox.bounds();
    let center = (lo + hi) * 0.5 * 0.01;
    g.camera = Camera3D::looking_at(center + Vec3::new(2.2, 0.3, 0.0), center, 45.0);
    g.lights = vec![Light::Directional { dir: Vec3::new(-0.6, -0.7, -0.3).normalize(), color: Vec3::splat(0.9) }];
    g.ambient = Vec3::splat(0.3);
    g.fit_pixels(Rect::new(0, 0, 80, 30), SIZE);
}

fn snap(ctx: &ae_gpu3d::GpuContext, g: &mut Gpu3D) -> ae_render::gpu::Image {
    g.render_layer();
    read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap()
}

fn differ(a: &ae_render::gpu::Image, b: &ae_render::gpu::Image) -> usize {
    a.rgba
        .chunks(4)
        .zip(b.rgba.chunks(4))
        .filter(|(p, q)| p[..3].iter().zip(&q[..3]).any(|(x, y)| x.abs_diff(*y) > 8))
        .count()
}

/// GPU skinning gives the picture CPU skinning (`skin_mesh`, the
/// reference) gives, mid-stride.
#[test]
fn gpu_skinning_matches_the_cpu() {
    let Ok(ctx) = headless_context() else { return };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let fox = Model::load(asset("fox/fox.glb")).unwrap();
    let gpu_fox = g.upload_model(&fox);
    assert_eq!(gpu_fox.skinned_count(), 1);
    fox_view(&mut g, &fox);
    let walk = fox.animation("Walk").unwrap();
    let pose = walk.pose(&fox, walk.duration * 0.37);
    let scale = Mat4::from_scale(Vec3::splat(0.01));
    g.begin(Vec3::ZERO);
    g.draw_model_posed(&gpu_fox, &fox, &pose, scale, |m| *m);
    let gpu = snap(&ctx, &mut g);

    let node = fox.nodes.iter().find(|n| n.skin.is_some()).unwrap();
    let prim = &fox.meshes[node.mesh.unwrap()].primitives[0];
    let cpu_mesh = g.upload(&ae_asset::skin_mesh(prim, &pose.skin_matrices(&fox, node.skin.unwrap())));
    let mm = &fox.materials[prim.material.unwrap()];
    let material = ae_raster::Material { texture: Some(ae_raster::TextureId(0)), ..mm.material };
    g.begin(Vec3::ZERO);
    g.draw(cpu_mesh, scale, &material);
    let cpu = snap(&ctx, &mut g);
    let lit = cpu.rgba.chunks(4).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 30).count();
    let d = differ(&gpu, &cpu);
    assert!(lit > 3000, "the fox should be in view ({lit})");
    assert!(d * 100 < lit, "GPU and CPU skinning differ in {d} of {lit} px");
}

/// Copies of a model pose on their own: two foxes in different poses in
/// one frame each look like a fox drawn alone in that pose.
#[test]
fn copies_pose_on_their_own() {
    let Ok(ctx) = headless_context() else { return };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let fox = Model::load(asset("fox/fox.glb")).unwrap();
    let a = g.upload_model(&fox);
    let b = g.copy_model(&a, &fox);
    fox_view(&mut g, &fox);
    let walk = fox.animation("Walk").unwrap();
    let (p1, p2) = (walk.pose(&fox, 0.1), walk.pose(&fox, walk.duration * 0.6));
    let scale = Mat4::from_scale(Vec3::splat(0.01));
    // Side by side along the view's depth would overlap: one far behind.
    let far = Mat4::from_translation(Vec3::new(-30.0, 0.0, 0.0)) * scale;
    g.begin(Vec3::ZERO);
    g.draw_model_posed(&a, &fox, &p1, scale, |m| *m);
    g.draw_model_posed(&b, &fox, &p2, far, |m| *m);
    let both = snap(&ctx, &mut g);
    g.begin(Vec3::ZERO);
    g.draw_model_posed(&a, &fox, &p1, scale, |m| *m);
    let alone = snap(&ctx, &mut g);
    g.begin(Vec3::ZERO);
    g.draw_model_posed(&a, &fox, &p2, scale, |m| *m);
    let other = snap(&ctx, &mut g);
    assert!(differ(&alone, &other) > 300, "the two poses should look different");
    // The far one is a few pixels at most; the near one must be pose 1.
    assert!(differ(&both, &alone) < 150, "copy b's pose leaked into a ({})", differ(&both, &alone));
    // And drawing at rest after posing shows the rest pose again.
    g.begin(Vec3::ZERO);
    g.draw_model(&a, scale);
    let rest = snap(&ctx, &mut g);
    g.begin(Vec3::ZERO);
    g.draw_model_posed(&a, &fox, &ae_asset::Pose::rest(&fox), scale, |m| *m);
    assert_eq!(differ(&rest, &snap(&ctx, &mut g)), 0);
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
