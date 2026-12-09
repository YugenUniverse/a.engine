//! ASCII art in the world: grids baked into textures, stood on quads.

use ae_core::{Cell, Grid, Rect, Rgba, pt};
use ae_font::FontSpec;
use ae_gpu3d::{Facing, Gpu3D, GpuContext, bake_ascii};
use ae_raster::glam::Vec3;
use ae_raster::{Camera3D, Material, Projection};
use ae_render::gpu::{Image, headless_context, read_texture};

const SIZE: (u32, u32) = (200, 200);

/// Two cells: a red `@` on nothing, then a space on blue.
fn art() -> Grid {
    let mut g = Grid::new(2, 1);
    g.fill(g.rect(), Cell::TRANSPARENT);
    g.print(pt(0, 0), "@", Rgba::new(255, 0, 0, 255), Rgba::TRANSPARENT);
    g.print(pt(1, 0), " ", Rgba::WHITE, Rgba::new(0, 0, 255, 255));
    g
}

#[test]
fn baking_fills_backgrounds_and_cuts_out_around_glyphs() {
    let font = FontSpec::default_px(24.0).load().unwrap();
    let (cw, ch) = font.cell_size();
    let tex = bake_ascii(&art(), &font, 0.0);
    assert_eq!((tex.width(), tex.height()), (2 * cw as usize, ch as usize));
    let px = |x: usize, y: usize| {
        let i = (y * tex.width() + x) * 4;
        <[u8; 4]>::try_from(&tex.rgba()[i..i + 4]).unwrap()
    };
    // The blue cell: solid.
    assert_eq!(px(cw as usize + 2, 2), [0, 0, 255, 255]);
    // The @ cell: some ink, solid red; the rest clear, but red too (no
    // dark fringe when filtered).
    let cell: Vec<[u8; 4]> =
        (0..ch as usize).flat_map(|y| (0..cw as usize).map(move |x| (x, y))).map(|(x, y)| px(x, y)).collect();
    assert!(cell.contains(&[255, 0, 0, 255]), "the glyph is inked");
    assert!(cell.iter().filter(|p| p[3] == 0).count() > cell.len() / 3, "around it is clear");
    assert!(cell.iter().all(|p| p[0] == 255 && p[2] == 0), "clear pixels keep the ink color");
}

fn setup() -> Option<(GpuContext, Gpu3D)> {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping ascii sprite test: {e}");
            return None;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).ok()?;
    let mut cam = Camera3D::looking_at(Vec3::new(3.0, 1.0, 10.0), Vec3::new(0.0, 1.0, 0.0), 60.0);
    cam.projection = Projection::Orthographic { height: 4.0 };
    g.camera = cam;
    g.fit_pixels(Rect::new(0, 0, 50, 50), SIZE);
    Some((ctx, g))
}

fn count(img: &Image, f: impl Fn([u8; 3]) -> bool) -> usize {
    img.rgba.chunks(4).filter(|p| f([p[0], p[1], p[2]])).count()
}

#[test]
fn billboards_show_the_art_and_cut_out_the_clear_cells() {
    let Some((ctx, mut g)) = setup() else { return };
    let font = FontSpec::default_px(32.0).load().unwrap();
    let art = g.upload_ascii(&[art()], &font);
    let unlit = Material { unlit: true, ..Material::default() };
    // The camera looks from the side (x = 3): an upright billboard still
    // faces it square on.
    let at = art.billboard(&g.camera, Vec3::ZERO, 2.0, Facing::Upright);
    g.begin(Vec3::new(0.0, 0.3, 0.0));
    g.draw_ascii(&art, 0, at, &unlit);
    g.render_layer();
    let img = read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    let blue = count(&img, |p| p[2] > 200 && p[0] < 60 && p[1] < 60);
    let red = count(&img, |p| p[0] > 200 && p[1] < 80 && p[2] < 80);
    let backdrop = count(&img, |p| p[1] > 40 && p[0] < 40 && p[2] < 40);
    // 2 m tall in 4 m of view: the blue cell is about half the art's
    // width (~0.6 of its 2 m height) by 2 m, i.e. 0.3 × 0.5 of the image.
    let cell = (SIZE.0 * SIZE.1) as f32 * 0.15 * 0.5;
    assert!((blue as f32) > cell * 0.6 && (blue as f32) < cell * 1.5, "blue cell: {blue} px, about {cell}");
    assert!(red > 200, "the @ shows ({red} px)");
    assert!(red < blue, "but only its strokes ({red} px against the full cell's {blue})");
    assert!(backdrop > (SIZE.0 * SIZE.1) as usize / 2, "the rest is the backdrop");
}

#[test]
fn frames_switch_and_loop() {
    let Some((ctx, mut g)) = setup() else { return };
    let font = FontSpec::default_px(16.0).load().unwrap();
    let solid = |c: Rgba| {
        let mut g = Grid::new(1, 1);
        g.print(pt(0, 0), " ", Rgba::WHITE, c);
        g
    };
    let art = g.upload_ascii(&[solid(Rgba::new(255, 0, 0, 255)), solid(Rgba::new(0, 255, 0, 255))], &font);
    assert_eq!(art.frame_at(0.1, 4.0), 0);
    assert_eq!(art.frame_at(0.3, 4.0), 1);
    assert_eq!(art.frame_at(0.6, 4.0), 0);
    let unlit = Material { unlit: true, ..Material::default() };
    let mut shown = Vec::new();
    for t in [0.1, 0.3] {
        let at = art.billboard(&g.camera, Vec3::ZERO, 2.0, Facing::Camera);
        g.begin(Vec3::ZERO);
        g.draw_ascii(&art, art.frame_at(t, 4.0), at, &unlit);
        g.render_layer();
        let img = read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
        shown.push((count(&img, |p| p[0] > 200 && p[1] < 50), count(&img, |p| p[1] > 200 && p[0] < 50)));
    }
    assert!(shown[0].0 > 1000 && shown[0].1 == 0, "first frame red: {:?}", shown[0]);
    assert!(shown[1].1 > 1000 && shown[1].0 == 0, "then green: {:?}", shown[1]);
}

#[test]
fn weight_thickens_the_strokes() {
    let font = FontSpec::default_px(32.0).load().unwrap();
    let ink = |weight: f32| {
        let t = bake_ascii(&art(), &font, weight);
        let w = t.width() / 2;
        // Total ink (alpha) in the @ cell.
        t.rgba().chunks(4).enumerate().filter(|(i, _)| i % t.width() < w).map(|(_, p)| p[3] as u32).sum::<u32>()
    };
    let (thin, half, bold) = (ink(0.0), ink(0.5), ink(2.0));
    assert!(thin < half && half < bold, "more ink with weight: {thin} < {half} < {bold}");
    assert!(bold > thin * 2, "2 px each side at least doubles a thin glyph ({thin} -> {bold})");
}
