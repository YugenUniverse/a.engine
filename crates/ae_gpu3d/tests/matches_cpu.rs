//! The GPU renderer must match the CPU reference (ae_raster::Renderer3D).

use ae_core::{Grid, Rect};
use ae_gpu3d::Gpu3D;
use ae_raster::glam::{Mat4, Vec2, Vec3, Vec4};
use ae_raster::{
    Camera3D, Fog, Light, Material, Mesh, Mode, Raster, Renderer3D, Shadow, Style, Texture, TextureId, ascii,
};

struct Obj {
    mesh: Mesh,
    model: Mat4,
    mat: Material,
}

/// Registered in this order on both renderers: ids 0, 1, 2.
fn textures() -> Vec<Texture> {
    vec![
        Texture::checker(4, Vec4::new(0.9, 0.9, 0.9, 1.0), Vec4::new(0.3, 0.35, 0.4, 1.0)),
        Texture::from_fn(8, 8, |x, y| Vec4::new(x as f32 / 7.0, y as f32 / 7.0, 0.5, 1.0)),
        // Alpha stripes for cutout.
        Texture::from_fn(8, 1, |x, _| Vec4::new(1.0, 0.8, 0.3, if x % 2 == 0 { 1.0 } else { 0.0 })),
    ]
}

fn scene() -> (Vec<Obj>, Camera3D, Vec<Light>) {
    let objs = vec![
        Obj {
            mesh: Mesh::plane(12.0, 6),
            model: Mat4::IDENTITY,
            mat: Material {
                specular: 0.0,
                texture: Some(TextureId(0)),
                uv_scale: Vec2::splat(2.0),
                ..Material::color(Vec3::splat(0.4))
            },
        },
        Obj {
            mesh: Mesh::torus(0.8, 0.32, 40, 20),
            model: Mat4::from_translation(Vec3::new(0.0, 1.1, 0.0)) * Mat4::from_rotation_x(0.7),
            mat: Material::color(Vec3::new(1.0, 0.55, 0.2)),
        },
        Obj {
            mesh: Mesh::cube(1.2),
            model: Mat4::from_translation(Vec3::new(-2.4, 0.6, 0.5)) * Mat4::from_rotation_y(0.6),
            mat: Material { texture: Some(TextureId(1)), ..Material::color(Vec3::new(0.3, 0.75, 1.0)) },
        },
        Obj {
            mesh: Mesh::sphere(0.75, 32, 20),
            model: Mat4::from_translation(Vec3::new(2.3, 0.75, 0.3)),
            mat: Material { specular: 0.8, shininess: 48.0, ..Material::color(Vec3::new(0.6, 1.0, 0.45)) },
        },
        Obj {
            mesh: Mesh::plane(1.5, 1),
            model: Mat4::from_translation(Vec3::new(0.0, 1.0, -2.0)) * Mat4::from_rotation_x(1.2),
            mat: Material {
                double_sided: true,
                emissive: Vec3::new(0.3, 0.1, 0.0),
                texture: Some(TextureId(2)),
                alpha_cutoff: 0.5,
                ..Material::default()
            },
        },
    ];
    let cam = Camera3D::looking_at(Vec3::new(3.0, 3.5, 7.0), Vec3::new(0.0, 0.6, 0.0), 60.0);
    let lights = vec![
        Light::Directional { dir: Vec3::new(-0.4, -1.0, -0.5).normalize(), color: Vec3::splat(0.85) },
        Light::Point { pos: Vec3::new(2.0, 2.2, 2.0), color: Vec3::new(1.0, 0.3, 0.9) * 1.4, range: 7.0 },
    ];
    (objs, cam, lights)
}

const VIEW: Rect = Rect { x: 0, y: 0, w: 100, h: 40 };
const SUB: (u32, u32) = (4, 4);

/// Shadows and fog, for the `lit` variants.
fn env() -> (Shadow, Fog) {
    (
        Shadow { center: Vec3::new(0.0, 0.0, 0.0), radius: 7.0, resolution: 512, ..Shadow::default() },
        Fog { color: Vec3::new(0.05, 0.05, 0.12), density: 0.12, start: 4.0 },
    )
}

fn cpu() -> Raster {
    cpu_with(false)
}

fn cpu_with(lit: bool) -> Raster {
    cpu_lights(lit, scene().2)
}

fn cpu_lights(lit: bool, lights: Vec<Light>) -> Raster {
    let (objs, cam, _) = scene();
    let mut r = Renderer3D::for_view(VIEW, SUB, 0.5);
    r.camera = cam;
    r.lights = lights;
    r.ambient = Vec3::splat(0.12);
    if lit {
        (r.shadow, r.fog) = (Some(env().0), Some(env().1));
    }
    for t in textures() {
        r.add_texture(t);
    }
    r.begin(Vec3::ZERO);
    for o in &objs {
        r.draw(&o.mesh, o.model, &o.mat);
    }
    r.end();
    r.raster().clone()
}

fn gpu() -> Option<Raster> {
    gpu_with(false)
}

fn gpu_with(lit: bool) -> Option<Raster> {
    gpu_lights(lit, scene().2)
}

fn gpu_lights(lit: bool, lights: Vec<Light>) -> Option<Raster> {
    let mut g = match Gpu3D::new() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return None;
        }
    };
    let (objs, cam, _) = scene();
    g.camera = cam;
    g.lights = lights;
    g.ambient = Vec3::splat(0.12);
    if lit {
        (g.shadow, g.fog) = (Some(env().0), Some(env().1));
    }
    g.fit(VIEW, SUB, 0.5);
    for t in textures() {
        g.add_texture(&t);
    }
    let ids: Vec<_> = objs.iter().map(|o| g.upload(&o.mesh)).collect();
    g.begin(Vec3::ZERO);
    for (o, id) in objs.iter().zip(&ids) {
        g.draw(*id, o.model, &o.mat);
    }
    Some(g.render_raster().expect("render"))
}

#[test]
fn gpu_raster_matches_cpu_reference() {
    let Some(g) = gpu() else { return };
    compare(&cpu(), &g, 0.01);
}

#[test]
fn shadows_and_fog_match_cpu() {
    let Some(g) = gpu_with(true) else { return };
    let c = cpu_with(true);
    // Shadows really fall: the lit render is darker somewhere on the floor.
    let plain = cpu();
    let darker = (0..c.color.len()).filter(|&i| c.is_covered(i) && c.color[i].x < plain.color[i].x - 0.15).count();
    assert!(darker > 200, "shadowed pixels {darker}");
    // Shadow edges may land one texel apart (rasterization), so allow a bit more.
    compare(&c, &g, 0.02);
}

/// Hundreds of small colored lights over the scene (some off screen, some
/// behind the camera): clustered culling must give what the CPU gives by
/// trying every light at every pixel.
fn many_lights() -> Vec<Light> {
    let mut lights = scene().2;
    let mut seed = 11u64;
    let mut rnd = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 40) as f32) / (1u64 << 24) as f32
    };
    for _ in 0..400 {
        let pos = Vec3::new(rnd() * 16.0 - 8.0, rnd() * 2.5 + 0.05, rnd() * 16.0 - 8.0);
        let color = Vec3::new(rnd(), rnd(), rnd()) * 2.5;
        lights.push(Light::Point { pos, color, range: 0.4 + rnd() * 1.6 });
    }
    lights
}

#[test]
fn many_point_lights_match_cpu() {
    let Some(g) = gpu_lights(true, many_lights()) else { return };
    let c = cpu_lights(true, many_lights());
    // The lights really show: the floor is brighter than with the two base lights.
    let plain = cpu_with(true);
    let brighter = (0..c.color.len()).filter(|&i| c.is_covered(i) && c.color[i].x > plain.color[i].x + 0.1).count();
    eprintln!("pixels lit by the small lights: {brighter}");
    assert!(brighter > 1500, "pixels lit by the small lights: {brighter}");
    compare(&c, &g, 0.02);
}

fn compare(c: &Raster, g: &Raster, max_color: f64) {
    assert_eq!((g.width(), g.height()), (c.width(), c.height()));
    let n = c.width() * c.height();
    let (mut cover_diff, mut both, mut color_err, mut depth_err, mut normal_dot) = (0, 0, 0.0f64, 0.0f64, 0.0f64);
    for i in 0..n {
        match (c.is_covered(i), g.is_covered(i)) {
            (true, true) => {
                both += 1;
                color_err += (c.color[i] - g.color[i]).abs().max_element() as f64;
                depth_err += ((c.depth[i] - g.depth[i]).abs() / c.depth[i]) as f64;
                normal_dot += c.normal[i].dot(g.normal[i]) as f64;
            }
            (false, false) => {}
            _ => cover_diff += 1,
        }
    }
    let both_f = both.max(1) as f64;
    let (cover, color, depth, normal) =
        (cover_diff as f64 / n as f64, color_err / both_f, depth_err / both_f, normal_dot / both_f);
    eprintln!(
        "coverage mismatch {:.3}%  color err {color:.4}  depth err {:.4}%  normal dot {normal:.5}",
        cover * 100.0,
        depth * 100.0
    );
    assert!(cover < 0.01, "coverage differs on {:.2}% of pixels", cover * 100.0);
    assert!(color < max_color, "mean color error {color}");
    assert!(depth < 0.002, "mean depth error {depth}");
    assert!(normal > 0.999, "normals {normal}");

    // And the ASCII built from both agrees.
    let style = Style::new(Mode::Edges);
    let (mut gc, mut gg) = (Grid::new(VIEW.w, VIEW.h), Grid::new(VIEW.w, VIEW.h));
    ascii::draw(c, &mut gc, VIEW, &style);
    ascii::draw(g, &mut gg, VIEW, &style);
    let same = gc.cells().iter().zip(gg.cells()).filter(|(a, b)| a.glyph == b.glyph).count();
    let share = same as f64 / gc.cells().len() as f64;
    eprintln!("same glyph in {:.1}% of cells", share * 100.0);
    assert!(share > 0.97, "glyphs agree in only {:.1}% of cells", share * 100.0);
}

/// The GPU ASCII pass gives the same cells as the CPU converter, every mode.
#[test]
fn gpu_ascii_matches_cpu_ascii() {
    let Ok(mut g) = Gpu3D::new() else { return };
    let c = cpu();
    let glyphs = std::sync::Arc::new(ae_raster::GlyphSet::ascii(4, 4));
    for mode in Mode::ALL {
        // Glow and separation together take a combined GPU pass.
        for (color, bg, glow, sep) in [
            (ae_raster::ColorStyle::Full, ae_raster::Background::Keep, false, 0.0),
            (ae_raster::ColorStyle::Gray, ae_raster::Background::Shade(0.3), false, 0.0),
            (ae_raster::ColorStyle::Full, ae_raster::Background::Keep, true, 0.0),
            (ae_raster::ColorStyle::Full, ae_raster::Background::Keep, false, 0.3),
            (ae_raster::ColorStyle::Full, ae_raster::Background::Keep, true, 0.3),
        ] {
            let mut style = Style::new(mode);
            style.color = color;
            style.background = bg;
            style.glow = glow.then_some(ae_raster::Glow { threshold: 0.4, radius: 3.0, ..Default::default() });
            style.separation = sep;
            style.glyphs = Some(glyphs.clone());
            let (mut gc, mut gg) = (Grid::new(VIEW.w, VIEW.h), Grid::new(VIEW.w, VIEW.h));
            ascii::draw(&c, &mut gc, VIEW, &style);
            g.ascii_from_raster(&c, &mut gg, VIEW, &style).expect("gpu ascii");
            let n = gc.cells().len();
            let glyph_same = gc.cells().iter().zip(gg.cells()).filter(|(a, b)| a.glyph == b.glyph).count();
            let color_close = gc
                .cells()
                .iter()
                .zip(gg.cells())
                .filter(|(a, b)| {
                    let d = |x: u8, y: u8| (x as i32 - y as i32).abs() <= 2;
                    d(a.fg.r, b.fg.r)
                        && d(a.fg.g, b.fg.g)
                        && d(a.fg.b, b.fg.b)
                        && d(a.bg.r, b.bg.r)
                        && d(a.bg.a, b.bg.a)
                })
                .count();
            let (gs, cs) = (glyph_same as f64 / n as f64, color_close as f64 / n as f64);
            let tinted = gg.cells().iter().filter(|c| c.bg.a > 0 && (c.bg.r > 0 || c.bg.g > 0)).count();
            if glow {
                assert!(tinted > 100, "glow tints cells: {tinted}");
            }
            eprintln!(
                "{:8} {color:?} glow {glow} sep {sep}: glyphs {:.2}%  colors {:.2}%",
                mode.name(),
                gs * 100.0,
                cs * 100.0
            );
            assert!(gs > 0.995, "{} glyphs agree in {:.2}%", mode.name(), gs * 100.0);
            assert!(cs > 0.99, "{} colors agree in {:.2}%", mode.name(), cs * 100.0);
        }
    }
}

/// Alpha cutout drops the transparent stripes on both renderers.
#[test]
fn alpha_cutout_matches() {
    let Ok(mut g) = Gpu3D::new() else { return };
    let stripes = &textures()[2];
    let quad = Mesh::plane(2.0, 1);
    let model = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2); // face +Z, toward the camera
    let cam = Camera3D::looking_at(Vec3::new(0.0, 0.0, 3.0), Vec3::ZERO, 60.0);
    let view = Rect::new(0, 0, 40, 20);
    let count = |r: &Raster| (0..r.width() * r.height()).filter(|&i| r.is_covered(i)).count();
    let mut results = Vec::new();
    for cutoff in [0.0, 0.5] {
        let mat =
            Material { texture: Some(TextureId(0)), alpha_cutoff: cutoff, double_sided: true, ..Material::default() };
        let mut c = Renderer3D::for_view(view, SUB, 0.5);
        c.camera = cam;
        c.add_texture(stripes.clone());
        c.begin(Vec3::ZERO);
        c.draw(&quad, model, &mat);
        if cutoff == 0.0 {
            g.camera = cam;
            g.fit(view, SUB, 0.5);
            g.add_texture(stripes);
        }
        let id = g.upload(&quad);
        g.begin(Vec3::ZERO);
        g.draw(id, model, &mat);
        let gr = g.render_raster().unwrap();
        c.end();
        results.push((count(c.raster()), count(&gr)));
    }
    eprintln!("covered (cpu, gpu): full {:?}, cutout {:?}", results[0], results[1]);
    let (full, cut) = (results[0].0 as f64, results[1].0 as f64);
    assert!(full > 1000.0);
    assert!((cut / full - 0.5).abs() < 0.1, "about half survives: {cut} / {full}");
    let gpu_cut = results[1].1 as f64;
    assert!((gpu_cut - cut).abs() / cut < 0.02, "GPU {gpu_cut} vs CPU {cut}");
}

#[test]
fn layer_on_shared_device_matches_raster() {
    let ctx = match ae_render::gpu::headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping GPU layer test: {e}");
            return;
        }
    };
    let Ok(mut g) = Gpu3D::with_context(&ctx) else { return };
    let (objs, cam, lights) = scene();
    g.camera = cam;
    g.lights = lights;
    (g.shadow, g.fog) = (Some(env().0), Some(env().1));
    for t in textures() {
        g.add_texture(&t);
    }
    let ids: Vec<_> = objs.iter().map(|o| g.upload(&o.mesh)).collect();
    let frame = |g: &mut Gpu3D| {
        g.begin(Vec3::new(0.05, 0.05, 0.1));
        for (o, id) in objs.iter().zip(&ids) {
            g.draw(*id, o.model, &o.mat);
        }
    };
    let size = (300, 170);
    g.fit_pixels(VIEW, size);
    frame(&mut g);
    let layer = g.render_layer();
    assert_eq!(layer.size, size);
    let img = ae_render::gpu::read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    frame(&mut g);
    let r = g.render_raster().unwrap();
    assert_eq!((img.w as usize, img.h as usize), (r.width(), r.height()));
    let mut worst = 0;
    for (i, c) in r.color.iter().enumerate() {
        let c = (c.clamp(Vec3::ZERO, Vec3::ONE) * 255.0).round();
        let p = &img.rgba[i * 4..i * 4 + 3];
        for (a, b) in [c.x, c.y, c.z].iter().zip(p) {
            worst = worst.max((*a as i32 - *b as i32).abs());
        }
    }
    assert!(worst <= 1, "layer differs from raster by {worst}/255");

    // Same size again: the texture (and so the layer id) is reused, and
    // its contents follow the scene (a moved camera gives a new picture).
    g.camera.yaw += 0.4;
    frame(&mut g);
    assert_eq!(g.render_layer().id, layer.id);
    let moved = ae_render::gpu::read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    let changed = moved.rgba.chunks(4).zip(img.rgba.chunks(4)).filter(|(a, b)| a != b).count();
    assert!(changed > moved.rgba.len() / 4 / 10, "layer did not follow the scene: {changed} px changed");
    g.fit_pixels(VIEW, (200, 100));
    frame(&mut g);
    assert_ne!(g.render_layer().id, layer.id);

    // Switching to the ASCII path (another G-buffer size) and back must not
    // leave the layer reading the old G-buffer (a frozen picture).
    let read = |g: &Gpu3D| ae_render::gpu::read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    frame(&mut g);
    g.render_layer();
    let before = read(&g);
    g.fit(VIEW, SUB, 0.5);
    frame(&mut g);
    g.render_ascii(&mut Grid::new(VIEW.w, VIEW.h), &Style::default()).unwrap();
    g.fit_pixels(VIEW, (200, 100));
    g.camera.yaw += 0.4;
    frame(&mut g);
    g.render_layer();
    let after = read(&g);
    let changed = after.rgba.chunks(4).zip(before.rgba.chunks(4)).filter(|(a, b)| a != b).count();
    assert!(changed > after.rgba.len() / 4 / 10, "layer froze after an ASCII frame: {changed} px changed");
}

/// `render_scale` renders fewer pixels but still fills the whole window
/// layer, looking like the full-size render (only softer).
#[test]
fn render_scale_fills_the_layer() {
    let Ok(ctx) = ae_render::gpu::headless_context() else { return };
    let Ok(mut g) = Gpu3D::with_context(&ctx) else { return };
    let (objs, cam, lights) = scene();
    g.camera = cam;
    g.lights = lights;
    for t in textures() {
        g.add_texture(&t);
    }
    let ids: Vec<_> = objs.iter().map(|o| g.upload(&o.mesh)).collect();
    let size = (400, 240);
    let shot = |g: &mut Gpu3D, scale: f32| {
        g.render_scale = scale;
        g.fit_pixels(VIEW, size);
        g.begin(Vec3::new(0.05, 0.05, 0.1));
        for (o, id) in objs.iter().zip(&ids) {
            g.draw(*id, o.model, &o.mat);
        }
        let layer = g.render_layer();
        assert_eq!(layer.size, size, "the layer keeps the window size");
        let gbuffer = g.size();
        (ae_render::gpu::read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap(), gbuffer)
    };
    let (full, full_px) = shot(&mut g, 1.0);
    let (half, half_px) = shot(&mut g, 0.5);
    assert_eq!(full_px, size);
    assert_eq!(half_px, (200, 120));
    let mean = full.rgba.iter().zip(&half.rgba).map(|(a, b)| (*a as i32 - *b as i32).abs() as f64).sum::<f64>()
        / full.rgba.len() as f64;
    eprintln!("mean difference at half scale: {mean:.2}/255");
    assert!(mean < 6.0, "half-scale render differs by {mean:.2}/255 on average");
    // And back to full: exact again.
    let (again, _) = shot(&mut g, 1.0);
    assert_eq!(again.rgba, full.rgba);
}

/// The scene from a camera turned a little further each frame.
fn cpu_turning(frame: usize) -> Raster {
    let (objs, mut cam, lights) = scene();
    cam.yaw += frame as f32 * 0.003;
    let mut r = Renderer3D::for_view(VIEW, SUB, 0.5);
    r.camera = cam;
    r.lights = lights;
    r.ambient = Vec3::splat(0.12);
    for t in textures() {
        r.add_texture(t);
    }
    r.begin(Vec3::ZERO);
    for o in &objs {
        r.draw(&o.mesh, o.model, &o.mat);
    }
    r.end();
    r.raster().clone()
}

/// Glyphs that differ between two grids.
fn changed(a: &Grid, b: &Grid) -> usize {
    a.cells().iter().zip(b.cells()).filter(|(x, y)| x.glyph != y.glyph).count()
}

/// Screen-grid stability: over a slowly turning camera, the GPU pass with
/// memory gives the CPU reference's cells frame after frame, in every mode,
/// and memory cuts the glyph changes between frames.
#[test]
fn stable_ascii_matches_cpu_over_frames() {
    let Ok(mut g) = Gpu3D::new() else { return };
    let frames: Vec<Raster> = (0..8).map(cpu_turning).collect();
    let glyphs = std::sync::Arc::new(ae_raster::GlyphSet::ascii(4, 4));
    for mode in Mode::ALL {
        let style = Style { glyphs: Some(glyphs.clone()), dither: mode == Mode::Braille, ..Style::new(mode) };
        let plain = Style { stability: None, ..style.clone() };
        let mut history = ascii::History::new();
        let (mut last_cpu, mut last_plain): (Option<Grid>, Option<Grid>) = (None, None);
        let (mut changes_stable, mut changes_plain) = (0, 0);
        for (f, r) in frames.iter().enumerate() {
            let (mut gc, mut gg, mut gp) =
                (Grid::new(VIEW.w, VIEW.h), Grid::new(VIEW.w, VIEW.h), Grid::new(VIEW.w, VIEW.h));
            ascii::draw_stable(r, &mut gc, VIEW, &style, &mut history);
            g.ascii_from_raster_stable(r, &mut gg, VIEW, &style).expect("gpu ascii");
            ascii::draw(r, &mut gp, VIEW, &plain);
            let n = gc.cells().len();
            let same = n - changed(&gc, &gg);
            let share = same as f64 / n as f64;
            assert!(share > 0.995, "{} frame {f}: glyphs agree in {:.2}%", mode.name(), share * 100.0);
            if let (Some(lc), Some(lp)) = (&last_cpu, &last_plain) {
                changes_stable += changed(lc, &gc);
                changes_plain += changed(lp, &gp);
            }
            last_cpu = Some(gc);
            last_plain = Some(gp);
        }
        eprintln!("{:10} glyph changes over 7 steps: {changes_plain} plain, {changes_stable} stable", mode.name());
        if mode != Mode::HalfBlock {
            assert!(
                (changes_stable as f64) < changes_plain as f64 * 0.8,
                "{}: memory should cut changes ({changes_plain} → {changes_stable})",
                mode.name()
            );
        }
    }
}
