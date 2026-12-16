//! GPU pass times reach the profiler: each section of a frame's work is
//! timed on the GPU, read back without waiting, and filed under the frame
//! it was drawn in.

use ae_core::{Cell, Grid, Rect};
use ae_gpu3d::{GlyphSprite, Gpu3D, SpriteStyle, Wind};
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Light, Material, Mesh, Shadow, Style};
use ae_render::gpu::headless_context;

#[test]
fn gpu_passes_are_timed_and_filed_by_frame() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping GPU timing test: {e}");
            return;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    if !g.can_time() {
        eprintln!("skipping GPU timing test: {} has no timestamps", ctx.adapter);
        return;
    }
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 2.0, 6.0), Vec3::ZERO, 60.0);
    g.lights = vec![Light::Directional { dir: Vec3::new(-0.3, -1.0, -0.4), color: Vec3::ONE }];
    g.shadow = Some(Shadow { center: Vec3::ZERO, radius: 5.0, resolution: 512, ..Shadow::default() });
    g.winds = vec![Wind::CALM];
    let view = Rect::new(0, 0, 80, 40);
    g.fit_hybrid(view, (800, 600));
    let cube = g.upload(&Mesh::cube(1.0));
    let set = g.add_glyph_set_ordered("#", 0.0).unwrap();
    let style = SpriteStyle::new(set);

    ae_profile::set_enabled(true);
    let mut drawn = Vec::new();
    for _ in 0..12 {
        ae_profile::frame();
        drawn.push(ae_profile::frame_index());
        g.begin(Vec3::ZERO);
        g.draw(cube, Mat4::IDENTITY, &Material::color(Vec3::ONE));
        g.draw_sprites(&[GlyphSprite::new(Vec3::new(1.5, 0.0, 0.0), 0.8, Vec3::ONE)], &style);
        let mut grid = Grid::new(80, 40);
        grid.fill(view, Cell::TRANSPARENT);
        g.render_hybrid(&mut grid, &Style::letters()).unwrap();
    }
    g.flush_timings();
    ae_profile::frame();

    let frames = ae_profile::frames(ae_profile::HISTORY);
    let timed: Vec<_> = frames.iter().filter(|f| drawn.contains(&f.index) && !f.gpu.is_empty()).collect();
    assert!(timed.len() >= 8, "most frames timed: {} of 12", timed.len());
    for f in &timed {
        // The last section always counts (its end comes after all the
        // work); earlier ones may go untimed on a driver mixing clocks.
        assert_eq!(f.gpu.last().map(|p| p.0), Some("layer + bloom"), "frame {}", f.index);
        let total = f.gpu_ms().unwrap();
        assert!(total > 0.0 && total < 1000.0, "frame {}: {total} ms", f.index);
        assert!(f.gpu.iter().all(|p| p.1 >= 0.0 && p.1.is_finite()));
    }
    for want in ["shadows", "sprite light", "solids", "letters convert", "sprites"] {
        assert!(timed.iter().any(|f| f.gpu.iter().any(|p| p.0 == want)), "{want} timed in some frame");
    }
    // The CPU side is there too.
    let r = ae_profile::report_of(&frames);
    for want in ["gpu3d render", "gpu3d upload", "gpu3d submit", "letters readback"] {
        assert!(
            r.cpu.iter().any(|s| s.name == want),
            "{want} in {:?}",
            r.cpu.iter().map(|s| s.name).collect::<Vec<_>>()
        );
    }
    eprintln!("{} · GPU {}", ctx.adapter, r.gpu.unwrap());
    for p in &r.passes {
        eprintln!("  {:<16} {:.3} ms", p.name, p.ms);
    }
}
