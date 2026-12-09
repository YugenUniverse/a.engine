//! Screen-grid stability through `Gpu3D::render_ascii` (memory kept in the
//! GPU pass between frames).

use ae_core::{Grid, Rect};
use ae_gpu3d::Gpu3D;
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Light, Material, Mesh, Mode, Style};

const VIEW: Rect = Rect::new(0, 0, 80, 30);

fn scene() -> Option<(Gpu3D, Vec<ae_gpu3d::MeshId>)> {
    let Ok(mut g) = Gpu3D::new() else { return None };
    g.lights = vec![Light::Directional { dir: Vec3::new(-0.4, -0.8, -0.5).normalize(), color: Vec3::splat(0.9) }];
    g.ambient = Vec3::splat(0.12);
    g.fit(VIEW, (4, 4), 0.5);
    let meshes = vec![g.upload(&Mesh::torus(1.0, 0.4, 48, 24)), g.upload(&Mesh::sphere(0.7, 32, 20))];
    Some((g, meshes))
}

fn frame(g: &mut Gpu3D, meshes: &[ae_gpu3d::MeshId], k: usize, style: &Style) -> Grid {
    // A slow orbit: a few hundredths of a degree of glyph light per frame.
    g.camera = Camera3D::looking_at(
        Vec3::new((k as f32 * 0.004).sin() * 4.5, 1.6, (k as f32 * 0.004).cos() * 4.5),
        Vec3::ZERO,
        60.0,
    );
    g.begin(Vec3::ZERO);
    g.draw(meshes[0], Mat4::from_rotation_x(0.6), &Material::color(Vec3::new(1.0, 0.6, 0.3)));
    g.draw(meshes[1], Mat4::from_translation(Vec3::new(1.8, 0.0, 0.0)), &Material::color(Vec3::new(0.5, 0.8, 1.0)));
    let mut grid = Grid::new(VIEW.w, VIEW.h);
    g.render_ascii(&mut grid, style).unwrap();
    grid
}

/// Cells that went A → B → A over three frames (flicker, not motion).
fn flickered(a: &Grid, b: &Grid, c: &Grid) -> usize {
    a.cells()
        .iter()
        .zip(b.cells())
        .zip(c.cells())
        .filter(|((x, y), z)| x.glyph == z.glyph && x.glyph != y.glyph)
        .count()
}

fn changed(a: &Grid, b: &Grid) -> usize {
    a.cells().iter().zip(b.cells()).filter(|(x, y)| x.glyph != y.glyph).count()
}

/// Orbiting slowly, glyphs change far less with memory; the first frame is
/// what a fresh pick gives.
#[test]
fn render_ascii_holds_glyphs_while_the_camera_moves() {
    let Some((mut g, meshes)) = scene() else { return };
    for mode in [Mode::Ramp, Mode::Edges] {
        let stable = Style::new(mode);
        let plain = Style { stability: None, ..Style::new(mode) };
        // Changes, and flicker: cells back to the glyph of two frames ago.
        let mut count = |style: &Style| {
            let (mut last, mut before): (Option<Grid>, Option<Grid>) = (None, None);
            let (mut changes, mut flicker) = (0, 0);
            for k in 0..12 {
                let grid = frame(&mut g, &meshes, k, style);
                if let Some(l) = &last {
                    changes += changed(l, &grid);
                    if let Some(b) = &before {
                        flicker += flickered(b, l, &grid);
                    }
                }
                before = last.take();
                last = Some(grid);
            }
            (changes, flicker)
        };
        let ((p, pf), (s, sf)) = (count(&plain), count(&stable));
        eprintln!(
            "{:6} over 11 steps: changes {p} plain, {s} with memory; flicker {pf} plain, {sf} with memory",
            mode.name()
        );
        assert!(sf <= pf, "{}: memory must not add flicker ({pf} → {sf})", mode.name());
        assert!(p > 50, "the orbit should move glyphs ({p})");
        assert!((s as f64) < p as f64 * 0.6, "{}: memory should hold glyphs ({p} → {s})", mode.name());
    }
}

/// What hold is for: a camera trembling by a hair (a hand on the mouse, a
/// shaking view) makes cells flip back and forth without memory; with it
/// they stay put.
#[test]
fn render_ascii_holds_still_under_a_trembling_camera() {
    let Some((mut g, meshes)) = scene() else { return };
    for mode in [Mode::Ramp, Mode::Edges] {
        let stable = Style::new(mode);
        let plain = Style { stability: None, ..Style::new(mode) };
        let mut flicker = |style: &Style| {
            let grids: Vec<Grid> = (0..12).map(|k| frame(&mut g, &meshes, 100 + k % 2, style)).collect();
            grids.windows(3).map(|w| flickered(&w[0], &w[1], &w[2])).sum::<usize>()
        };
        let (p, s) = (flicker(&plain), flicker(&stable));
        eprintln!("{:6} trembling camera, flicker over 10 frames: {p} plain, {s} with memory", mode.name());
        assert!(p >= 30, "the trembling should flicker without memory ({p})");
        // (Edges keep a little at silhouettes, where the depth under a cell
        // really changes and memory rightly lets go.)
        assert!(s * 5 <= p, "{}: memory should stop most flicker ({p} → {s})", mode.name());
    }
}

/// Memory never leaks across changes: the first frame after a new grid
/// size or mode is exactly a fresh pick.
#[test]
fn memory_resets_when_the_grid_changes() {
    let Some((mut g, meshes)) = scene() else { return };
    let stable = Style::new(Mode::Ramp);
    let plain = Style { stability: None, ..Style::new(Mode::Ramp) };
    for k in 0..4 {
        frame(&mut g, &meshes, k * 40, &stable);
    }
    // Same frame, fresh vs remembered after a mode switch and back.
    frame(&mut g, &meshes, 300, &Style::new(Mode::Edges));
    let after_switch = frame(&mut g, &meshes, 0, &stable);
    let fresh = frame(&mut g, &meshes, 0, &plain);
    assert_eq!(changed(&after_switch, &fresh), 0, "after a mode change, memory is dropped");
    // A new grid size.
    for k in 0..4 {
        frame(&mut g, &meshes, k * 40, &stable);
    }
    g.fit(Rect::new(0, 0, 60, 30), (4, 4), 0.5);
    let mut a = Grid::new(60, 30);
    let mut b = Grid::new(60, 30);
    for (grid, style) in [(&mut a, &stable), (&mut b, &plain)] {
        g.begin(Vec3::ZERO);
        g.draw(meshes[0], Mat4::from_rotation_x(0.6), &Material::color(Vec3::new(1.0, 0.6, 0.3)));
        g.render_ascii(grid, style).unwrap();
    }
    assert_eq!(changed(&a, &b), 0, "after a resize, memory is dropped");
}
