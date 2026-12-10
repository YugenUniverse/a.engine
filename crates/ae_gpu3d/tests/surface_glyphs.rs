//! Surface glyphs: world-anchored ASCII drawn in the pixel output.

use ae_core::Rect;
use ae_gpu3d::{Gpu3D, GpuContext};
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, GlyphMapping, Light, Material, Mesh, Projection, Style, SurfaceGlyphs};
use ae_render::gpu::{Image, headless_context, read_texture};

const SIZE: (u32, u32) = (320, 200);
const VIEW: Rect = Rect::new(0, 0, 80, 25);

struct Setup {
    ctx: GpuContext,
    g: Gpu3D,
    wall: ae_gpu3d::MeshId,
}

/// A wall facing the camera (+Z), lit head-on, seen orthographically.
fn setup() -> Option<Setup> {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping surface glyph test: {e}");
            return None;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).ok()?;
    let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
    cam.projection = Projection::Orthographic { height: 4.0 };
    g.camera = cam;
    g.lights = vec![Light::Directional { dir: Vec3::new(0.0, 0.0, -1.0), color: Vec3::splat(0.6) }];
    g.ambient = Vec3::splat(0.2);
    g.fit_pixels(VIEW, SIZE);
    let wall = g.upload(&Mesh::plane(20.0, 1));
    Some(Setup { ctx, g, wall })
}

fn wall_model() -> Mat4 {
    Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2) // floor plane turned to face +Z
}

fn layer(s: &mut Setup, mat: &Material) -> Image {
    s.g.begin(Vec3::ZERO);
    s.g.draw(s.wall, wall_model(), mat);
    s.g.render_layer();
    read_texture(&s.ctx.device, &s.ctx.queue, s.g.layer_texture().unwrap()).unwrap()
}

fn gray() -> Material {
    Material { specular: 0.0, ..Material::color(Vec3::splat(0.5)) }
}

#[test]
fn glyphs_only_in_pixel_output() {
    let Some(mut s) = setup() else { return };
    let set = s.g.add_glyph_set(" .:-=+*#%@").unwrap();
    let plain = layer(&mut s, &gray());
    let glyphs = Material { glyphs: Some(SurfaceGlyphs::new(set, 0.3)), ..gray() };
    let with = layer(&mut s, &glyphs);
    let differ = plain.rgba.chunks(4).zip(with.rgba.chunks(4)).filter(|(a, b)| a != b).count();
    assert!(differ > plain.rgba.len() / 4 / 4, "glyphs should show in the layer ({differ} px differ)");

    // The screen-grid and readback paths shade the surface plainly.
    let raster = |s: &mut Setup, m: &Material| {
        s.g.begin(Vec3::ZERO);
        s.g.draw(s.wall, wall_model(), m);
        s.g.render_raster().unwrap()
    };
    let a = raster(&mut s, &gray());
    let b = raster(&mut s, &glyphs);
    assert_eq!(a.color, b.color);
    let mut grid = ae_core::Grid::new(VIEW.w, VIEW.h);
    s.g.begin(Vec3::ZERO);
    s.g.draw(s.wall, wall_model(), &glyphs);
    s.g.render_ascii(&mut grid, &Style::default()).unwrap();
}

#[test]
fn glyphs_are_anchored_to_the_surface() {
    let Some(mut s) = setup() else { return };
    let set = s.g.add_glyph_set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ").unwrap();
    // Jitter: a varied pattern, so a wrong match can't pass by symmetry.
    let mat = Material { glyphs: Some(SurfaceGlyphs { jitter: 20.0, ..SurfaceGlyphs::new(set, 0.4) }), ..gray() };
    let a = layer(&mut s, &mat);
    // Move the camera right by exactly `dx` pixels.
    let dx = 7;
    let px_world = 4.0 / SIZE.1 as f32;
    s.g.camera.position.x += dx as f32 * px_world;
    let b = layer(&mut s, &mat);

    let mut varied = 0;
    let mut worst = 0;
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 - dx {
            let pa = a.pixel(x + dx, y);
            let pb = b.pixel(x, y);
            worst = worst.max((pa.r as i32 - pb.r as i32).abs());
            if x > 0 && a.pixel(x, y) != a.pixel(x - 1, y) {
                varied += 1;
            }
        }
    }
    assert!(varied > 2000, "the pattern is too uniform to test ({varied})");
    // Sub-pixel float differences only touch glyph edges slightly.
    assert!(worst <= 24, "the pattern slid on the surface (worst {worst}/255)");
}

/// Screen mapping is the opposite: glyphs stay on a fixed pixel grid and
/// the surface slides under them, so an evenly lit wall looks the same
/// wherever the camera is.
#[test]
fn screen_glyphs_stay_on_the_screen_grid() {
    let Some(mut s) = setup() else { return };
    let set = s.g.add_glyph_set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ").unwrap();
    let glyphs = SurfaceGlyphs { jitter: 20.0, ..SurfaceGlyphs::new(set, 10.0) }.mapping(GlyphMapping::Screen);
    let mat = Material { glyphs: Some(glyphs), ..gray() };
    let a = layer(&mut s, &mat);
    s.g.camera.position.x += 7.0 * 4.0 / SIZE.1 as f32;
    let b = layer(&mut s, &mat);
    let varied = (1..SIZE.0).filter(|&x| a.pixel(x, 100) != a.pixel(x - 1, 100)).count();
    assert!(varied > 40, "the pattern is too uniform to test ({varied})");
    let differ = a.rgba.chunks(4).zip(b.rgba.chunks(4)).filter(|(p, q)| p != q).count();
    assert_eq!(differ, 0, "screen glyphs moved with the camera");
}

#[test]
fn far_glyphs_fade_to_their_average_tone() {
    let Some(mut s) = setup() else { return };
    let set = s.g.add_glyph_set(" .:-=+*#%@").unwrap();
    let sg = SurfaceGlyphs::new(set, 0.002).colors(Vec3::splat(1.5), Vec3::new(0.1, 0.2, 0.3));
    let img = layer(&mut s, &Material { glyphs: Some(sg), ..gray() });

    // Lit = 0.5 × (0.2 + 0.6) = 0.4; brightness picks one glyph everywhere.
    let lit = 0.4f32;
    let inks = s.g.glyph_inks(set).unwrap();
    let idx = (lit * (inks.len() - 1) as f32).round() as usize;
    let want = lit * (sg.paper + (sg.ink - sg.paper) * inks[idx]) * 255.0;

    let (mut sum, mut n, mut worst_step) = (Vec3::ZERO, 0.0, 0);
    for y in 20..SIZE.1 - 20 {
        for x in 20..SIZE.0 - 20 {
            let p = img.pixel(x, y);
            sum += Vec3::new(p.r as f32, p.g as f32, p.b as f32);
            n += 1.0;
            worst_step = worst_step.max((p.r as i32 - img.pixel(x - 1, y).r as i32).abs());
        }
    }
    let mean = sum / n;
    assert!((mean - want).abs().max_element() < 3.0, "tone {mean} vs {want} (per channel: ink and paper colors)");
    assert!(worst_step <= 3, "far glyphs should be smooth, not noise (step {worst_step})");
}

#[test]
fn bloom_spreads_bright_light_only() {
    let Some(mut s) = setup() else { return };
    let orb = s.g.upload(&Mesh::sphere(0.3, 24, 16));
    let frame = |s: &mut Setup, bloom| {
        s.g.bloom = bloom;
        s.g.begin(Vec3::ZERO);
        s.g.draw(s.wall, Mat4::from_translation(Vec3::new(0.0, 0.0, -1.0)) * wall_model(), &gray());
        s.g.draw(orb, Mat4::IDENTITY, &Material { unlit: true, ..Material::color(Vec3::new(3.0, 1.5, 0.5)) });
        s.g.render_layer();
        read_texture(&s.ctx.device, &s.ctx.queue, s.g.layer_texture().unwrap()).unwrap()
    };
    let plain = frame(&mut s, None);
    let glow = frame(&mut s, Some(ae_gpu3d::Bloom::default()));
    let (cx, cy) = (SIZE.0 / 2, SIZE.1 / 2);
    // The orb is 0.6 of 4 world units tall: radius 15 px. Just outside it:
    let near = |img: &Image| img.pixel(cx + 20, cy);
    assert!(near(&glow).r as i32 > near(&plain).r as i32 + 20, "halo: {:?} vs {:?}", near(&glow), near(&plain));
    assert!(near(&glow).r > near(&glow).b, "warm light makes a warm halo");
    // Far from the orb nothing changes (the gray wall is below threshold).
    let far = |img: &Image| img.pixel(20, 20);
    assert_eq!(far(&glow), far(&plain));
}

/// Terrain splatting: the vertex colors pick layers, each glyph cell
/// draws in one layer's color, and between glyphs the colors blend.
#[test]
fn splat_layers_follow_the_vertex_weights() {
    let Some(mut s) = setup() else { return };
    let grass = s.g.add_glyph_set(" .,:;").unwrap();
    let rock = s.g.add_glyph_set(" -=#%@").unwrap();
    // Left half all layer 0, right half all layer 2.
    let mut plane = Mesh::plane(20.0, 40);
    for v in &mut plane.vertices {
        v.color = if v.pos.x < 0.0 { Vec3::ZERO } else { Vec3::new(0.0, 1.0, 0.0) };
    }
    let terrain = s.g.upload(&plane);
    let splat = ae_raster::Splat::new(&[
        ae_raster::SplatLayer::new(grass, Vec3::new(1.0, 0.15, 0.15)),
        ae_raster::SplatLayer::new(grass, Vec3::ONE),
        ae_raster::SplatLayer::new(rock, Vec3::new(0.15, 0.15, 1.0)).gain(2.0),
    ]);
    let image = |s: &mut Setup, glyphs: bool| {
        let mat = Material {
            splat: Some(splat),
            glyphs: glyphs.then(|| SurfaceGlyphs::new(grass, 0.25).colors(Vec3::splat(1.5), Vec3::splat(0.5))),
            ..gray()
        };
        s.g.begin(Vec3::ZERO);
        s.g.draw(terrain, wall_model(), &mat);
        s.g.render_layer();
        read_texture(&s.ctx.device, &s.ctx.queue, s.g.layer_texture().unwrap()).unwrap()
    };
    // Mean red and blue over a column band (x in pixels).
    let mean = |img: &Image, x0: u32, x1: u32| {
        let (mut r, mut b, mut n) = (0.0, 0.0, 0.0);
        for y in 20..img.h - 20 {
            for x in x0..x1 {
                let p = &img.rgba[((y * img.w + x) * 4) as usize..][..4];
                r += p[0] as f32;
                b += p[2] as f32;
                n += 1.0;
            }
        }
        (r / n, b / n)
    };
    for glyphs in [false, true] {
        let img = image(&mut s, glyphs);
        let (lr, lb) = mean(&img, 20, 140);
        let (rr, rb) = mean(&img, 180, 300);
        assert!(lr > lb * 2.0, "left is layer 0 (red): r {lr} b {lb} (glyphs {glyphs})");
        assert!(rb > rr * 2.0, "right is layer 2 (blue): r {rr} b {rb} (glyphs {glyphs})");
    }
}
