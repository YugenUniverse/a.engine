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
