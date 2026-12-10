//! The GPU renderer must draw exactly what the software renderer draws.
//! Skipped (with a note) on machines without a usable GPU adapter.

use ae_core::{BoxStyle, CellFlags, Grid, Rect, Rgba, pt};
use ae_font::{Atlas, FontSpec, software};
use ae_render::gpu::{PostFx, render_offscreen};

fn sample_grid() -> Grid {
    let mut g = Grid::new(24, 8);
    let none = Rgba::TRANSPARENT;
    g.frame_titled(g.rect(), "gpu", BoxStyle::Double, Rgba::CYAN, none);
    g.print_markup(pt(2, 2), "[#f80]fire[/] & [#8f8]ice[/] @#%", Rgba::WHITE, none);
    g.print(pt(2, 3), "bold", Rgba::YELLOW, Rgba::new(40, 0, 60, 255));
    for x in 2..6 {
        g.get_mut(pt(x, 3)).unwrap().flags = CellFlags::BOLD;
    }
    g.print(pt(8, 3), "under", Rgba::WHITE, none);
    for x in 8..13 {
        g.get_mut(pt(x, 3)).unwrap().flags = CellFlags::UNDERLINE;
    }
    for x in 2..22 {
        let h = x as f32 * 18.0;
        g.put(pt(x, 5), '▀', Rgba::from_hsv(h, 0.9, 1.0), Rgba::from_hsv(h, 0.9, 0.4));
    }
    g.print(pt(2, 6), "░▒▓█ ⣿⠿ ╭─╮ é漢", Rgba::LIGHT_GRAY, none);
    g.frame(Rect::new(14, 1, 8, 4), BoxStyle::Light, Rgba::GRAY, none);
    g
}

fn compare(font: FontSpec) {
    let grid = sample_grid();
    let name = match font.source {
        ae_font::FontSource::Builtin8x8 => "8x8",
        _ => "ttf",
    };
    let gpu = match render_offscreen(&grid, &font, 1, PostFx::NONE) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("skipping GPU comparison: {e}");
            return;
        }
    };
    let cpu = software::render(&grid, &mut Atlas::new(font.load().unwrap()));
    assert_eq!((gpu.w, gpu.h), (cpu.w, cpu.h));
    let mut worst = 0;
    let mut diff_px = 0;
    for (a, b) in gpu.rgba.chunks(4).zip(cpu.rgba.chunks(4)) {
        let d = a.iter().zip(b).map(|(x, y)| (*x as i32 - *y as i32).abs()).max().unwrap();
        worst = worst.max(d);
        if d > 1 {
            diff_px += 1;
        }
    }
    if let Ok(dir) = std::env::var("AE_TEST_OUT") {
        gpu.save_png(format!("{dir}/gpu_{name}.png")).unwrap();
        cpu.save_png(format!("{dir}/cpu_{name}.png")).unwrap();
    }
    // Allow ±1 for rounding differences in the blend.
    assert_eq!(diff_px, 0, "{diff_px} pixels differ (worst channel delta {worst})");
}

#[test]
fn gpu_matches_software_ttf() {
    compare(FontSpec::default());
}

#[test]
fn gpu_matches_software_8x8() {
    compare(FontSpec::builtin_8x8());
}

#[test]
fn crt_post_fx_darkens_edges() {
    let mut grid = Grid::new(20, 6);
    grid.fill_glyph(grid.rect(), '█', Rgba::WHITE, Rgba::TRANSPARENT);
    let img = match render_offscreen(&grid, &FontSpec::builtin_8x8(), 2, PostFx::CRT) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("skipping GPU post-fx test: {e}");
            return;
        }
    };
    if let Ok(dir) = std::env::var("AE_TEST_OUT") {
        img.save_png(format!("{dir}/crt.png")).unwrap();
    }
    assert_eq!((img.w, img.h), (320, 96));
    let center = img.pixel(160, 48).r;
    let corner = img.pixel(1, 1).r;
    assert!(center > 150, "center {center}");
    assert!(corner < center / 2, "corner {corner} vs center {center}");
}

#[test]
fn backdrop_shows_through_transparent_cells() {
    use ae_render::gpu::{Layer, headless_context, render_offscreen_on};
    let gpu = match headless_context() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipping GPU backdrop test: {e}");
            return;
        }
    };
    // A 4×2 layer: left half red, right half blue.
    let (tex, layer) = Layer::create(&gpu.device, (4, 2));
    let mut px = Vec::new();
    for _ in 0..2 {
        for x in 0..4 {
            px.extend_from_slice(if x < 2 { &[200, 0, 0, 255] } else { &[0, 0, 200, 255] });
        }
    }
    gpu.queue.write_texture(
        tex.as_image_copy(),
        &px,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(16), rows_per_image: Some(2) },
        wgpu::Extent3d { width: 4, height: 2, depth_or_array_layers: 1 },
    );
    let mut grid = Grid::filled(4, 1, ae_core::Cell::TRANSPARENT);
    // cell 0: clear (backdrop shows); 1: opaque green bg; 2: half-transparent
    // white bg over blue; 3: a full-block glyph with clear bg (glyph wins).
    grid.put(pt(1, 0), ' ', Rgba::WHITE, Rgba::new(0, 200, 0, 255));
    grid.put(pt(2, 0), ' ', Rgba::WHITE, Rgba::new(255, 255, 255, 128));
    grid.put(pt(3, 0), '█', Rgba::YELLOW, Rgba::TRANSPARENT);
    let font = FontSpec::builtin_8x8();
    let img = render_offscreen_on(&gpu, &grid, &font, 1, PostFx::NONE, Some(layer)).unwrap();
    let at = |cx: u32| img.pixel(cx * 8 + 4, 4);
    let near =
        |p: ae_core::Rgba, q: [u8; 3]| [p.r, p.g, p.b].iter().zip(q).all(|(a, b)| (*a as i32 - b as i32).abs() <= 2);
    assert!(near(at(0), [200, 0, 0]), "clear cell shows backdrop: {:?}", at(0));
    assert!(near(at(1), [0, 200, 0]), "opaque bg hides it: {:?}", at(1));
    assert!(near(at(2), [128, 128, 228]), "half bg blends: {:?}", at(2));
    let y = Rgba::YELLOW;
    assert!(near(at(3), [y.r, y.g, y.b]), "glyph on top: {:?}", at(3));

    // Without a backdrop the output is what it always was.
    let plain = render_offscreen_on(&gpu, &grid, &font, 1, PostFx::NONE, None).unwrap();
    assert!(near(plain.pixel(4, 4), [0, 0, 0]));
}
