//! Shader hot reload: edits show up, broken ones are reported and the
//! running pipelines kept. One test (the watched folder is per process).

use std::path::Path;

use ae_core::Rect;
use ae_gpu3d::{Gpu3D, GpuContext};
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Material, Mesh};
use ae_render::gpu::{Image, headless_context, read_texture};

/// A red ball, unlit, on black.
fn render(ctx: &GpuContext, g: &mut Gpu3D, ball: ae_gpu3d::MeshId) -> Image {
    g.begin(Vec3::ZERO);
    g.draw(ball, Mat4::IDENTITY, &Material { unlit: true, ..Material::color(Vec3::new(1.0, 0.2, 0.2)) });
    g.render_layer();
    read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap()
}

fn red(img: &Image) -> usize {
    img.rgba.chunks(4).filter(|p| p[0] > 150).count()
}

fn edit(dir: &Path, file: &str, from: &str, to: &str) {
    let path = dir.join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{file} has {from:?}");
    std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
}

/// Replace the final pass's last `return` line, whatever it says now
/// (the folder is a copy of the real one, edits and all).
fn set_return(dir: &Path, line: &str) {
    let path = dir.join("layer.wgsl");
    let text = std::fs::read_to_string(&path).unwrap();
    let at = text.rfind("    return ").expect("layer.wgsl returns");
    let end = at + text[at..].find('\n').unwrap();
    std::fs::write(&path, format!("{}    {line}{}", &text[..at], &text[end..])).unwrap();
}

#[test]
fn shaders_reload_and_bad_ones_are_caught() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => return eprintln!("skipping shader reload test: {e}"),
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, 50.0);
    g.fit_pixels(Rect::new(0, 0, 40, 20), (160, 120));
    let ball = g.upload(&Mesh::sphere(1.0, 24, 16));
    let before = render(&ctx, &mut g, ball);
    assert!(red(&before) > 2000);

    // A copy of the shaders to edit.
    let dir = std::env::temp_dir().join(format!("ae_shaders_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in std::fs::read_dir(Gpu3D::SHADER_SOURCE_DIR).unwrap().flatten() {
        if f.path().extension().is_some_and(|e| e == "wgsl") {
            std::fs::copy(f.path(), dir.join(f.file_name())).unwrap();
        }
    }
    let original = std::fs::read_to_string(dir.join("layer.wgsl")).unwrap();
    g.watch_shaders(&dir).unwrap();
    assert_eq!(render(&ctx, &mut g, ball).rgba, before.rgba, "the same shaders draw the same");

    // An edit: the final pass drops red.
    set_return(&dir, "return vec4<f32>(0.0, clamp(c.yz, vec2<f32>(0.0), vec2<f32>(1.0)), 1.0);");
    g.reload_shaders().unwrap();
    let edited = render(&ctx, &mut g, ball);
    assert_eq!(red(&edited), 0, "the edit shows");

    // A typo: reported with its file and line; the edited pipelines stay.
    edit(&dir, "sprites.wgsl", "fn ", "fn fn ");
    let err = g.reload_shaders().unwrap_err();
    assert!(err.starts_with("sprites.wgsl:"), "names the file: {err}");
    assert_eq!(render(&ctx, &mut g, ball).rgba, edited.rgba, "still drawing");
    edit(&dir, "sprites.wgsl", "fn fn ", "fn ");

    // Valid WGSL that doesn't fit the bindings: caught by wgpu, kept.
    edit(&dir, "layer.wgsl", "@binding(0)", "@binding(9)");
    assert!(g.reload_shaders().is_err(), "a binding the layout doesn't have");
    assert_eq!(render(&ctx, &mut g, ball).rgba, edited.rgba, "still drawing");

    // Back as it was, through the per-frame poll: nothing changed since
    // the last look, then a saved file is noticed and reloaded.
    edit(&dir, "layer.wgsl", "@binding(9)", "@binding(0)");
    g.reload_shaders().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(350));
    g.poll_shaders();
    std::thread::sleep(std::time::Duration::from_millis(350));
    assert_eq!(g.poll_shaders(), None, "nothing new to reload");
    std::fs::write(dir.join("layer.wgsl"), &original).unwrap();
    // (A clearly newer time: file times can be coarse.)
    std::fs::File::options()
        .write(true)
        .open(dir.join("layer.wgsl"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(2))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(350));
    assert_eq!(g.poll_shaders(), Some(Ok(())), "the save is noticed");
    assert_eq!(render(&ctx, &mut g, ball).rgba, before.rgba);
    let _ = std::fs::remove_dir_all(&dir);
}
