//! CPU vs GPU 3D → ASCII timing on the same scene at several grid sizes.
//!
//!   cargo run --release --example bench3d

use std::time::Instant;

use ae_core::{Grid, Rect};
use ae_gpu3d::Gpu3D;
use ae_profile::FrameStats;
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Light, Material, Mesh, Mode, Renderer3D, Style, SurfaceGlyphs, ascii};

fn scene(t: f32) -> Vec<(Mesh, Mat4, Material)> {
    let mut v = vec![
        (Mesh::plane(14.0, 8), Mat4::IDENTITY, Material { specular: 0.0, ..Material::color(Vec3::splat(0.35)) }),
        (
            Mesh::torus(0.8, 0.32, 48, 24),
            Mat4::from_translation(Vec3::new(0.0, 1.1, 0.0))
                * Mat4::from_rotation_x(t)
                * Mat4::from_rotation_z(t * 0.7),
            Material::color(Vec3::new(1.0, 0.55, 0.2)),
        ),
        (
            Mesh::sphere(0.75, 32, 20),
            Mat4::from_translation(Vec3::new(2.3, 0.75, 0.3)),
            Material::color(Vec3::new(0.6, 1.0, 0.45)),
        ),
    ];
    // A field of cubes, like props in a village.
    for i in 0..60 {
        let a = i as f32 * 0.61;
        let r = 3.0 + (i % 7) as f32 * 0.6;
        let m = Mat4::from_translation(Vec3::new(a.cos() * r, 0.25, a.sin() * r)) * Mat4::from_rotation_y(a);
        v.push((Mesh::cube(0.5), m, Material::color(Vec3::new(0.3, 0.6 + (i % 3) as f32 * 0.1, 1.0))));
    }
    v
}

fn lights() -> Vec<Light> {
    vec![
        Light::Directional { dir: Vec3::new(-0.4, -1.0, -0.5).normalize(), color: Vec3::splat(0.8) },
        Light::Point { pos: Vec3::new(2.0, 2.2, 2.0), color: Vec3::new(1.0, 0.6, 0.3) * 1.5, range: 8.0 },
    ]
}

/// Runs `frame` `n` times, timing each: the average and the slowest.
fn time(n: usize, mut frame: impl FnMut(usize)) -> FrameStats {
    let times: Vec<f32> = (0..n)
        .map(|f| {
            let start = Instant::now();
            frame(f);
            start.elapsed().as_secs_f32() * 1000.0
        })
        .collect();
    FrameStats::from_times(&times)
}

fn main() {
    let cam = Camera3D::looking_at(Vec3::new(4.0, 4.0, 8.0), Vec3::new(0.0, 0.5, 0.0), 60.0);
    let mut gpu = match Gpu3D::new() {
        Ok(g) => g,
        Err(e) => return eprintln!("no GPU: {e}"),
    };
    println!("GPU: {}", gpu.adapter_name());
    let frames = 30;
    for (w, h) in [(120, 40), (240, 68), (480, 135)] {
        let view = Rect::new(0, 0, w, h);
        for mode in [Mode::Edges, Mode::Braille] {
            let sub = mode.sub();
            let style = Style::new(mode);
            let mut grid = Grid::new(w, h);
            // CPU
            let mut cpu = Renderer3D::for_view(view, sub, 0.5);
            cpu.camera = cam;
            cpu.lights = lights();
            let cpu_t = time(frames, |f| {
                let sc = scene(f as f32 * 0.05);
                cpu.begin(Vec3::ZERO);
                for (m, model, mat) in &sc {
                    cpu.draw(m, *model, mat);
                }
                cpu.end();
                ascii::draw(cpu.raster(), &mut grid, view, &style);
            });
            // GPU (meshes uploaded once, like a real game)
            gpu.camera = cam;
            gpu.lights = lights();
            gpu.fit(view, sub, 0.5);
            let sc = scene(0.0);
            let ids: Vec<_> = sc.iter().map(|(m, _, _)| gpu.upload(m)).collect();
            let mut run = |f: usize, grid: &mut Grid| {
                let sc2 = scene(f as f32 * 0.05);
                gpu.begin(Vec3::ZERO);
                for ((_, model, mat), id) in sc2.iter().zip(&ids) {
                    gpu.draw(*id, *model, mat);
                }
                gpu.render_ascii(grid, &style).unwrap();
            };
            run(0, &mut grid); // warm up (shader compile)
            let gpu_t = time(frames, |f| run(f, &mut grid));
            println!(
                "{w:>3}×{h:<3} {:8} ({}×{} px): CPU {:7.2} ms (max {:7.2})   GPU {:6.2} ms (max {:6.2})   ×{:.1}",
                mode.name(),
                w as u32 * sub.0,
                h as u32 * sub.1,
                cpu_t.avg,
                cpu_t.max,
                gpu_t.avg,
                gpu_t.max,
                cpu_t.avg / gpu_t.avg
            );
        }
    }

    // Pixels straight to a window layer (no readback), plain and with
    // surface glyphs on every surface.
    let sc = scene(0.0);
    let ids: Vec<_> = sc.iter().map(|(m, _, _)| gpu.upload(m)).collect();
    let set = gpu.add_glyph_set(" .:-=+*#%@").unwrap();
    let cases = [
        ((960, 540), false, false),
        ((1920, 1080), false, false),
        ((1920, 1080), true, false),
        ((1920, 1080), true, true),
    ];
    for ((w, h), glyphs, bloom) in cases {
        gpu.fit_pixels(Rect::new(0, 0, 240, 135), (w, h));
        gpu.bloom = bloom.then(ae_gpu3d::Bloom::default);
        let run = |f: usize, gpu: &mut Gpu3D| {
            let sc2 = scene(f as f32 * 0.05);
            gpu.begin(Vec3::ZERO);
            for ((_, model, mat), id) in sc2.iter().zip(&ids) {
                let mut mat = *mat;
                if glyphs {
                    mat.glyphs = Some(SurfaceGlyphs::new(set, 0.1));
                }
                gpu.draw(*id, *model, &mat);
            }
            gpu.render_layer();
            gpu.wait();
        };
        run(0, &mut gpu);
        let t = time(frames, |f| run(f, &mut gpu));
        let extra = format!("{}{}", if glyphs { " + surface glyphs" } else { "" }, if bloom { " + bloom" } else { "" });
        println!("layer {w}×{h} px{extra}: GPU {t} ms");
    }
}
