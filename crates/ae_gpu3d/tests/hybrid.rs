//! Hybrid frames: solids become letters in the grid, sprites stay strokes
//! in the layer, hidden behind the solids.

use ae_core::{Cell, Grid, Rect};
use ae_gpu3d::{GlyphSprite, Gpu3D, SpriteStyle, Wind};
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, GlyphMapping, Material, Mesh, Projection, Style, SurfaceGlyphs};
use ae_render::gpu::{headless_context, read_texture};

#[test]
fn solids_become_letters_and_sprites_stay_strokes_behind_them() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping hybrid test: {e}");
            return;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
    cam.projection = Projection::Orthographic { height: 4.0 };
    g.camera = cam;
    g.lights.clear();
    g.ambient = Vec3::ONE;
    g.winds = vec![Wind::CALM];
    // 40 × 20 cells over 400 × 300 px: 10 × 15 px a cell.
    let view = Rect::new(0, 0, 40, 20);
    g.fit_hybrid(view, (400, 300));
    let set = g.add_glyph_set_ordered("#", 0.0).unwrap();
    let style = SpriteStyle { unlit: true, ..SpriteStyle::new(set) };
    let cube = g.upload(&Mesh::cube(1.0));

    g.begin(Vec3::ZERO);
    // A bright cube on the left, in front (z = 1); a sprite behind it and
    // one alone on the right.
    g.draw(cube, Mat4::from_translation(Vec3::new(-1.0, 0.0, 1.0)), &Material::color(Vec3::ONE));
    g.draw_sprites(
        &[
            GlyphSprite::new(Vec3::new(-1.0, -0.4, 0.0), 0.8, Vec3::ONE),
            GlyphSprite::new(Vec3::new(1.2, -0.4, 0.0), 0.8, Vec3::ONE),
        ],
        &style,
    );
    let mut grid = Grid::new(40, 20);
    grid.fill(view, Cell::TRANSPARENT);
    let layer = g.render_hybrid(&mut grid, &Style::letters()).unwrap();

    // The cube's cells hold letters; the right side's don't.
    let letters = |x0: i32, x1: i32| {
        (0..20)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| grid.get(ae_core::pt(x, y)).unwrap().glyph != ' ')
            .count()
    };
    let (left, right) = (letters(10, 20), letters(25, 35));
    assert!(left > 20, "the cube is letters: {left}");
    assert_eq!(right, 0, "the sprite is not converted: {right}");

    // The layer has the right sprite's pixels, not the hidden one's (nor the
    // cube's: those are letters now).
    let _ = layer;
    let img = read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    let lit = |x0: u32, x1: u32| {
        (0..300).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| img.pixel(x, y).r > 100).count()
    };
    assert!(lit(250, 350) > 100, "the free sprite is drawn: {}", lit(250, 350));
    assert!(lit(100, 200) < 20, "behind the cube nothing shows: {}", lit(100, 200));
}

/// `GlyphMapping::Object`: a surface's letters are drawn in the layer, at
/// a height that is a proportion of the object's height on the screen.
#[test]
fn object_letters_are_sized_by_the_object_and_drawn_behind_the_cells() {
    let Ok(ctx) = headless_context() else { return };
    // Lit pixel rows of a cube of `size` with letters at `proportion`, and
    // the grid cells it filled.
    let shoot = |size: f32, proportion: f32| {
        let mut g = Gpu3D::with_context(&ctx).unwrap();
        let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
        cam.projection = Projection::Orthographic { height: 4.0 };
        g.camera = cam;
        g.lights.clear();
        g.ambient = Vec3::ONE;
        g.letter_px = (2.0, 200.0);
        let view = Rect::new(0, 0, 40, 20);
        g.fit_hybrid(view, (400, 300));
        let set = g.add_glyph_set_ordered("-", 0.0).unwrap();
        let cube = g.upload(&Mesh::cube(1.0));
        g.begin(Vec3::ZERO);
        let glyphs = SurfaceGlyphs::new(set, proportion).mapping(GlyphMapping::Object).colors(Vec3::ONE, Vec3::ZERO);
        let material = Material { glyphs: Some(glyphs), unlit: true, ..Material::color(Vec3::ONE) };
        g.draw(cube, Mat4::from_scale(Vec3::splat(size)), &material);
        let mut grid = Grid::new(40, 20);
        grid.fill(view, Cell::TRANSPARENT);
        g.render_hybrid(&mut grid, &Style::letters()).unwrap();
        let cells = grid.cells().iter().filter(|c| c.glyph != ' ').count();
        let img = read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
        // Count the dashes down the middle column: one per glyph row.
        let mut dashes = 0;
        let mut was = false;
        for y in 0..img.h {
            let on = (195..205).any(|x| img.pixel(x, y).r > 100);
            dashes += (on && !was) as u32;
            was = on;
        }
        (dashes, cells)
    };
    let (small, cells) = shoot(1.0, 0.1);
    assert_eq!(cells, 0, "object letters are not converted into the grid");
    assert!((6..=14).contains(&small), "about ten rows at 0.1: {small}");
    // Twice the object: the same rows, twice as tall each.
    let (big, _) = shoot(2.0, 0.1);
    assert!(big.abs_diff(small) <= 2, "rows follow the object's size: {small} vs {big}");
    // Half the proportion: twice the rows.
    let (fine, _) = shoot(1.0, 0.05);
    assert!(fine >= small * 3 / 2, "a smaller proportion, more rows: {small} vs {fine}");
}

/// `Style::separation`: a cube in front of a wall keeps a dark outline
/// instead of melting into the wall's letters.
#[test]
fn things_in_front_keep_a_dark_outline() {
    let Ok(ctx) = headless_context() else { return };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
    cam.projection = Projection::Orthographic { height: 4.0 };
    g.camera = cam;
    g.lights.clear();
    g.ambient = Vec3::ONE;
    let view = Rect::new(0, 0, 40, 20);
    g.fit_hybrid(view, (400, 300));
    let cube = g.upload(&Mesh::cube(1.0));
    g.begin(Vec3::ZERO);
    // A wall filling the view at z = -1, a cube in the middle at z = 1.
    g.draw(
        cube,
        Mat4::from_translation(Vec3::new(0.0, 0.0, -1.5)) * Mat4::from_scale(Vec3::new(20.0, 20.0, 1.0)),
        &Material::color(Vec3::ONE),
    );
    g.draw(cube, Mat4::from_translation(Vec3::new(0.0, 0.0, 1.0)), &Material::color(Vec3::ONE));
    let blank_around = |style: &Style, g: &mut Gpu3D| {
        let mut grid = Grid::new(40, 20);
        grid.fill(view, Cell::TRANSPARENT);
        g.render_hybrid(&mut grid, style).unwrap();
        // The cube spans columns ~16..24 and rows ~8..12 (5.3 m over 40
        // columns, 4 m over 20 rows): look along row 10 at its edges.
        let blank = |x: i32| grid.get(ae_core::pt(x, 10)).unwrap().glyph == ' ';
        (blank(14) || blank(15), blank(24) || blank(25), !blank(5))
    };
    let empty = Style { outline: 0.0, ..Style::letters() };
    let (left, right, wall) = blank_around(&empty, &mut g);
    assert!(left && right, "a dark gap each side of the cube: {left} {right}");
    assert!(wall, "the wall away from the cube is letters");
    let (left, right, _) = blank_around(&Style { separation: 0.0, ..empty.clone() }, &mut g);
    assert!(!(left && right), "without separation the cube melts into the wall");
    // `outline` > 0: the outline cells keep letters, dimmer than the wall's.
    let mut grid = Grid::new(40, 20);
    grid.fill(view, Cell::TRANSPARENT);
    g.render_hybrid(&mut grid, &Style::letters()).unwrap();
    let fg = |x: i32| grid.get(ae_core::pt(x, 10)).map(|c| (c.glyph, c.fg.r as u32 + c.fg.g as u32 + c.fg.b as u32));
    let dim = [14, 15].into_iter().filter_map(fg).filter(|c| c.0 != ' ').map(|c| c.1).min();
    let wall = fg(5).unwrap().1;
    assert!(dim.is_some_and(|d| d < wall), "outline cells dimmed letters: {dim:?} against the wall's {wall}");
}

/// `Gpu3D::fine_letters`: the letters are drawn into the layer on a finer
/// grid, and the window grid's cells are left alone.
#[test]
fn fine_letters_are_drawn_into_the_layer() {
    let Ok(ctx) = headless_context() else { return };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
    cam.projection = Projection::Orthographic { height: 4.0 };
    g.camera = cam;
    g.lights.clear();
    g.ambient = Vec3::ONE;
    g.fine_letters = 2;
    let view = Rect::new(0, 0, 40, 20);
    g.fit_hybrid(view, (400, 300));
    let cube = g.upload(&Mesh::cube(1.0));
    g.begin(Vec3::ZERO);
    g.draw(cube, Mat4::from_scale(Vec3::splat(2.0)), &Material::color(Vec3::ONE));
    let mut grid = Grid::new(40, 20);
    grid.fill(view, Cell::TRANSPARENT);
    g.render_hybrid(&mut grid, &Style::letters()).unwrap();
    assert!(grid.cells().iter().all(|c| c.glyph == ' '), "the grid's cells are left alone");
    let img = read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    // Over the cube (the middle 20 × 20 px): letters, so lit and dark pixels.
    let (mut lit, mut dark) = (0, 0);
    for y in 140..160 {
        for x in 190..210 {
            let p = img.pixel(x, y);
            if p.r > 128 {
                lit += 1
            } else if p.r < 40 {
                dark += 1
            }
        }
    }
    assert!(lit > 20 && dark > 20, "letters over the cube: {lit} lit, {dark} dark pixels");
}
