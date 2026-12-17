//! Degenerate input across the engine: empty, zero, negative, huge and
//! NaN. None of it may panic (the review's checklist, kept as a test).

use aengine::core::{Grid, Point, Rect, Rgba, Rng, pt};
use aengine::raster::glam::{Mat4, Vec3};

const W: Rgba = Rgba::WHITE;
const T: Rgba = Rgba::TRANSPARENT;

#[test]
fn grids_of_no_size_and_drawing_off_them() {
    for (w, h) in [(0, 0), (-3, 5), (5, 0), (1, 1)] {
        let mut g = Grid::new(w, h);
        g.print(pt(-2, -2), "hello\nworld", W, T);
        g.print_markup(pt(0, 0), "[#f00]unclosed [/][/][", W, T);
        g.frame(Rect::new(-1, -1, 0, 0), aengine::core::boxdraw::BoxStyle::Light, W, T);
        g.frame(Rect::new(0, 0, -4, -4), aengine::core::boxdraw::BoxStyle::Light, W, T);
        g.frame_titled(Rect::new(0, 0, 3, 3), "a long title", aengine::core::boxdraw::BoxStyle::Light, W, T);
        g.line(pt(-100, -100), pt(100, 100), '*', W, T);
        g.blit(&Grid::new(3, 3), pt(1_000_000, -1_000_000), aengine::core::Blend::Over);
        g.resize(0, 7, aengine::core::Cell::BLANK);
        let _ = g.to_text();
    }
    let _ = aengine::core::ui::wrap("some words to wrap", 0, W, T);
    let _ = aengine::core::ui::wrap("", 3, W, T);
}

#[test]
fn cameras_with_no_view_and_odd_zooms() {
    let mut c = aengine::core::Camera2D::new(Rect::new(0, 0, 0, 0));
    c.bounds = Some(Rect::new(0, 0, 0, 0));
    for z in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e9] {
        c.set_zoom(z);
        c.zoom_by(z, Some(pt(3, 3)));
    }
    c.look_at((f32::NAN, f32::INFINITY));
    c.follow((1e30, -1e30));
    c.update(f32::NAN);
    let _ = (c.visible_tiles(), c.screen_to_tile(pt(5, 5)), c.world_to_screen((1.0, 1.0)));
}

#[test]
fn random_numbers_from_empty_ranges() {
    let mut r = Rng::new(0);
    assert_eq!(r.range(5, 5), 5);
    assert_eq!(r.range(5, -5), 5);
    let _ = r.range(i32::MIN, i32::MAX);
    assert!(r.pick::<u8>(&[]).is_none());
}

#[test]
fn roguelike_tools_on_empty_maps() {
    use aengine::rogue::{fov, mapgen, path};
    let mut f = fov::Fov::new(0, 0);
    f.update(pt(0, 0), 10, |_| false);
    f.update(pt(-5, 3), -1, |_| false);
    let mut f = fov::Fov::new(3, 3);
    f.update(pt(1, 1), i32::MAX / 4, |_| false);
    let mut rng = Rng::new(1);
    for (w, h) in [(0, 0), (1, 1), (2, 9), (-4, 4)] {
        let _ = mapgen::bsp(w, h, &mut rng, Default::default());
        let _ = mapgen::cave(w, h, &mut rng, f32::NAN, 3);
        let _ = mapgen::drunkard(w, h, &mut rng, 2.0);
    }
    let size = pt(0, 0);
    assert!(path::astar(pt(0, 0), pt(0, 0), size, path::Moves::Eight, |_| Some(1.0)).is_none());
    let d = path::DijkstraMap::new(pt(4, 4), &[pt(9, 9), pt(-1, 0)], path::Moves::Four, |_| Some(f32::NAN));
    let _ = (d.get(pt(-3, 2)), d.downhill(pt(100, 0), |_| true));
    let _ = d.flee(f32::NAN, |_| Some(1.0));
    let mut l = aengine::rogue::light::LightMap::new(0, 0);
    l.add(&aengine::rogue::light::Light::new(pt(0, 0), W, f32::NAN), |_| false);
    l.add(&aengine::rogue::light::Light::new(pt(0, 0), W, -3.0), |_| false);
}

#[test]
fn rasters_and_converters_of_no_size() {
    use aengine::raster::{Camera3D, Material, Mesh, Renderer3D, ascii};
    for (w, h) in [(0, 0), (1, 0), (1, 1), (3, 2)] {
        let mut r = Renderer3D::new(w, h, 1.0);
        r.camera = Camera3D::looking_at(Vec3::ZERO, Vec3::ZERO, f32::NAN);
        r.begin(Vec3::ZERO);
        r.draw(&Mesh::sphere(1.0, 0, 0), Mat4::IDENTITY, &Material::default());
        r.draw(&Mesh::cube(f32::NAN), Mat4::from_scale(Vec3::ZERO), &Material::default());
        r.draw(&Mesh::plane(1.0, 0), Mat4::IDENTITY, &Material::default());
        r.end();
        for mode in ascii::Mode::ALL {
            let mut g = Grid::new(4, 4);
            ascii::draw(r.raster(), &mut g, Rect::new(0, 0, 4, 4), &ascii::Style::new(mode));
            ascii::draw(r.raster(), &mut g, Rect::new(2, 2, 0, -1), &ascii::Style::new(mode));
        }
    }
}

#[test]
fn tweens_and_particles_with_zero_time() {
    use aengine::fx::ease::Tween;
    let mut t = Tween::new(0.0, 1.0, 0.0, aengine::fx::ease::linear);
    t.update(0.0);
    t.update(f32::NAN);
    assert!(t.value().is_finite() || t.value().is_nan());
    let mut p = aengine::fx::particles::Particles::new();
    p.update(f32::NAN);
    p.update(-1.0);
    let mut g = Grid::new(0, 0);
    p.draw(&mut g, Point::ZERO);
}

#[test]
fn stories_from_broken_text() {
    use aengine::story::{Script, Vars};
    let mut vars = Vars::default();
    for text in [
        "",
        "===",
        "=== a ===\n",
        "=== a ===\n-> nowhere\n",
        "=== a ===\n* \n",
        "=== a ===\n{ $x > }\nhello {$x\n",
        "=== a ===\n<<set $x = 1/0>>\n{$x}\n* [go] -> a\n",
        "=== a ===\n-> a\n",
    ] {
        let Ok(script) = Script::parse(text) else { continue };
        let _ = vars.fill("{unclosed {$y} }}{");
        for node in script.nodes().map(str::to_string).collect::<Vec<_>>() {
            let Some(mut d) = script.start(&node) else { continue };
            // A loop with no lines must still end (or at least not hang the test).
            for _ in 0..50 {
                d.choose(99);
                let _ = d.next(&mut vars);
            }
        }
    }
}

#[test]
fn navigation_over_nothing() {
    use aengine::nav::{NavGrid, NavSettings};
    use aengine::raster::glam::Vec2;
    let none = NavGrid::build(Vec2::ZERO, Vec2::ZERO, NavSettings::default(), |_| Vec::new(), |_, _| false);
    assert!(none.path(Vec3::ZERO, Vec3::ONE, 0.5).is_none());
    let nan =
        NavGrid::build(Vec2::NAN, Vec2::splat(f32::INFINITY), NavSettings::default(), |_| Vec::new(), |_, _| false);
    let _ = nan.path(Vec3::NAN, Vec3::ZERO, f32::NAN);
}

/// Bytes from a small xorshift: the same every run.
fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut s = seed | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s as u8
        })
        .collect()
}

#[test]
fn file_readers_take_garbage_and_cut_files() {
    use aengine::io::{aeg, ansi, xp};
    // Real files cut short at every length, and noise.
    let real_aeg = aeg::write(&aengine::io::Document::new(4, 3)).unwrap();
    let real_xp = xp::write(&aengine::io::Document::new(4, 3), 0).unwrap();
    for n in 0..real_aeg.len() {
        let _ = aeg::read(&real_aeg[..real_aeg.floor_char_boundary(n)]);
    }
    for n in 0..real_xp.len() {
        let _ = xp::read(&real_xp[..n]);
    }
    for seed in 1..200 {
        let bytes = noise(seed, (seed as usize * 37) % 700);
        let _ = xp::read(&bytes);
        let _ = ansi::read(&bytes, Some(seed as usize % 5));
        let _ = ansi::read(&bytes, None);
        let text = String::from_utf8_lossy(&bytes);
        let _ = aeg::read(&text);
        let _ = aengine::raster::Mesh::from_obj(&text);
    }
    // OBJ lines with too few or bad numbers, faces out of range.
    for obj in [
        "v 1\nf 1 2 3\n",
        "v 0 0 0\nf 0 -9 99\n",
        "f\nvt\nvn 1 2\nv nan inf -inf\nf 1 1 1\n",
        "v 1 2 3\nf 1/2/3 1// 1\n",
    ] {
        let _ = aengine::raster::Mesh::from_obj(obj);
    }
    let _ = ansi::read(b"\x1b[38;5;999;2;300;300;300m\x1b[9999999999999C\x1b[", Some(0));
    // Models: noise, and the fox cut short.
    let fox = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/models/fox/fox.glb")).unwrap();
    for n in (0..fox.len()).step_by(fox.len() / 60) {
        let _ = aengine::asset::Model::from_slice(&fox[..n]);
    }
    for seed in 1..50 {
        let mut bytes = noise(seed, 400);
        bytes[..4].copy_from_slice(b"glTF");
        let _ = aengine::asset::Model::from_slice(&bytes);
    }
}
