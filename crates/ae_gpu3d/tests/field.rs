//! The ground field: its light map lights the ground like per-pixel
//! lighting does, pushes bend grass that then recovers, and the state
//! scrolls with the field's center.

use ae_core::Rect;
use ae_gpu3d::{FieldLayers, FieldPush, GlyphSprite, Gpu3D, GpuContext, GrassLayer, GroundField, SpriteStyle, Wind};
use ae_raster::glam::{Mat4, Vec2, Vec3};
use ae_raster::{Camera3D, Light, Material, Mesh, Projection};
use ae_render::gpu::{Image, headless_context, read_texture};

fn setup(size: (u32, u32)) -> Option<(GpuContext, Gpu3D)> {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping field test: {e}");
            return None;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).ok()?;
    g.fit_pixels(Rect::new(0, 0, 50, 50), size);
    g.winds = vec![Wind::CALM];
    Some((ctx, g))
}

fn read(ctx: &GpuContext, g: &Gpu3D) -> Image {
    read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap()
}

#[test]
fn field_light_matches_per_pixel_light() {
    let Some((ctx, mut g)) = setup((240, 240)) else { return };
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 9.0, 0.01), Vec3::ZERO, 60.0);
    g.ambient = Vec3::splat(0.05);
    let mut seed = 5u64;
    let mut rnd = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 40) as f32) / (1u64 << 24) as f32
    };
    g.lights = (0..60)
        .map(|_| Light::Point {
            pos: Vec3::new(rnd() * 8.0 - 4.0, 0.2 + rnd() * 0.4, rnd() * 8.0 - 4.0),
            color: Vec3::new(rnd(), rnd(), rnd()) * 1.5,
            range: 0.6 + rnd() * 1.2,
        })
        .collect();
    g.field = Some(GroundField { size: 12.0, resolution: 256, ..GroundField::default() });
    let ground = g.upload(&Mesh::plane(10.0, 1));
    let shot = |g: &mut Gpu3D, field_lit: bool| {
        g.begin(Vec3::ZERO);
        g.draw(ground, Mat4::IDENTITY, &Material { specular: 0.0, field_lit, ..Material::color(Vec3::splat(0.8)) });
        g.render_layer();
        read(&ctx, g)
    };
    let exact = shot(&mut g, false);
    let field = shot(&mut g, true);
    let lit = exact.rgba.chunks(4).filter(|p| p[0].max(p[1]).max(p[2]) > 60).count();
    assert!(lit > 5000, "the lights should light the ground ({lit} pixels)");
    let diff: Vec<i32> = exact.rgba.iter().zip(&field.rgba).map(|(a, b)| (*a as i32 - *b as i32).abs()).collect();
    let mean = diff.iter().sum::<i32>() as f64 / diff.len() as f64;
    let worst = *diff.iter().max().unwrap();
    eprintln!("field light vs per pixel: mean {mean:.2}/255, worst {worst}/255");
    assert!(mean < 1.5 && worst < 40, "mean {mean:.2}, worst {worst}");
}

/// On hills, with the ground's heightmap the field takes its light on the
/// slopes (facing their way) and still matches per-pixel light; without
/// it, light taken on the flat is far off.
#[test]
fn field_light_follows_the_terrain() {
    let Some((ctx, mut g)) = setup((240, 240)) else { return };
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 14.0, 0.01), Vec3::ZERO, 50.0);
    g.ambient = Vec3::splat(0.05);
    let hills = ae_raster::Heightmap::from_fn(Vec2::ZERO, 12.0, 97, |x, z| {
        1.6 * (-(x * x + z * z) / 6.0).exp() + 0.4 * (x * 0.9).sin() * (z * 0.7).cos()
    });
    // Low lights hugging the ground: on the hill and on its flanks.
    g.lights = (0..40)
        .map(|i| {
            let a = i as f32 * 2.4;
            let r = 0.4 + (i as f32 * 0.37).fract() * 3.6;
            let (x, z) = (a.cos() * r, a.sin() * r);
            Light::Point { pos: hills.ground(x, z) + Vec3::Y * 0.3, color: Vec3::new(1.2, 0.9, 0.6), range: 1.4 }
        })
        .collect();
    g.field = Some(GroundField { size: 12.0, resolution: 256, ..GroundField::default() });
    let ground = g.upload(&hills.mesh(120));
    let shot = |g: &mut Gpu3D, field_lit: bool| {
        g.begin(Vec3::ZERO);
        g.draw(ground, Mat4::IDENTITY, &Material { specular: 0.0, field_lit, ..Material::color(Vec3::splat(0.8)) });
        g.render_layer();
        read(&ctx, g)
    };
    let mean_diff = |a: &Image, b: &Image| {
        a.rgba.iter().zip(&b.rgba).map(|(x, y)| (*x as i32 - *y as i32).abs()).sum::<i32>() as f64 / a.rgba.len() as f64
    };
    let exact = shot(&mut g, false);
    let flat = shot(&mut g, true);
    g.set_terrain(Some(&hills));
    let on_hills = shot(&mut g, true);
    let (off, on) = (mean_diff(&exact, &flat), mean_diff(&exact, &on_hills));
    eprintln!("field light vs per pixel on hills: {off:.2}/255 taken flat, {on:.2}/255 on the terrain");
    assert!(on < 1.5, "on the terrain it should match ({on:.2})");
    assert!(off > on * 3.0, "taken flat it should be far off ({off:.2} vs {on:.2})");
}

/// Side view of one stroke blade standing at the origin on a field.
fn blade_setup() -> Option<(GpuContext, Gpu3D, ae_gpu3d::SpriteBatch, SpriteStyle, SpriteStyle)> {
    let (ctx, mut g) = setup((200, 200))?;
    let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.5, 5.0), Vec3::new(0.0, 0.5, 0.0), 60.0);
    cam.projection = Projection::Orthographic { height: 2.0 };
    g.camera = cam;
    g.lights.clear();
    g.ambient = Vec3::ONE;
    g.field = Some(GroundField {
        size: 8.0,
        resolution: 128,
        grass: GrassLayer { recovery: 3.0, ..GrassLayer::default() },
        ..GroundField::default()
    });
    let set = g.add_glyph_set_ordered("\\|/", 1.0).unwrap();
    let blade = g.upload_sprites(&[GlyphSprite::new(Vec3::ZERO, 1.0, Vec3::ONE)]);
    let lean = SpriteStyle::grass(set, 3);
    let forced = SpriteStyle { lean_steps: 0, ..lean };
    Some((ctx, g, blade, lean, forced))
}

fn frame(g: &mut Gpu3D, batch: ae_gpu3d::SpriteBatch, style: &SpriteStyle) {
    g.begin(Vec3::ZERO);
    g.draw_sprite_batch(batch, style);
    g.render_layer();
}

/// The blade as drawn by lean, and forced to each stroke, at this moment.
fn pick(ctx: &GpuContext, g: &mut Gpu3D, blade: ae_gpu3d::SpriteBatch, lean: &SpriteStyle) -> (Image, Vec<Image>) {
    frame(g, blade, lean);
    let by_lean = read(ctx, g);
    // Glyphs 0, 1, 2 forced: separate one-sprite batches, same place.
    let forced: Vec<Image> = (0..3)
        .map(|k| {
            let b = g.upload_sprites(&[GlyphSprite { glyph: k, ..GlyphSprite::new(Vec3::ZERO, 1.0, Vec3::ONE) }]);
            frame(g, b, &SpriteStyle { lean_steps: 0, ..*lean });
            read(ctx, g)
        })
        .collect();
    (by_lean, forced)
}

#[test]
fn pushes_bend_grass_which_recovers_and_scrolls_along() {
    let Some((ctx, mut g, blade, lean, _)) = blade_setup() else { return };
    let mut t = 0.0;
    let mut step = |g: &mut Gpu3D, push: bool| {
        t += 1.0 / 60.0;
        g.time = t;
        if push {
            // A foot just left of the blade: grass leans away, to +x.
            g.push_field(FieldPush::radial(Vec2::new(-0.25, 0.0), 0.6, 4.0));
        }
        frame(g, blade, &lean);
    };
    // Calm: upright.
    for _ in 0..5 {
        step(&mut g, false);
    }
    let (calm, forced) = pick(&ctx, &mut g, blade, &lean);
    assert_eq!(calm.rgba, forced[1].rgba, "calm grass stands as |");

    for _ in 0..30 {
        step(&mut g, true);
    }
    let (pushed, forced) = pick(&ctx, &mut g, blade, &lean);
    assert_eq!(pushed.rgba, forced[2].rgba, "pushed grass leans away as /");

    // The field follows a moving center: the trampled spot stays put in
    // the world (moved by whole cells, at the same instant).
    if let Some(f) = &mut g.field {
        f.center += Vec2::new(0.5, -0.25);
    }
    let (scrolled, forced) = pick(&ctx, &mut g, blade, &lean);
    assert_eq!(scrolled.rgba, forced[2].rgba, "the bend scrolls with the field");

    // Left alone, it stands back up.
    for _ in 0..150 {
        step(&mut g, false);
    }
    let (after, forced) = pick(&ctx, &mut g, blade, &lean);
    assert_eq!(after.rgba, forced[1].rgba, "recovered grass stands as | again");
}

/// Top-down orthographic view over a 4×4 surface on a calm field, for the
/// water and soft-ground tests (read back as a raster: depth and normals).
fn surface_setup(surface: ae_raster::FieldSurface) -> Option<(GpuContext, Gpu3D, ae_gpu3d::MeshId, Material)> {
    let (ctx, mut g) = setup((160, 160))?;
    let mut cam = Camera3D::looking_at(Vec3::new(0.0, 5.0, 0.001), Vec3::ZERO, 60.0);
    cam.projection = Projection::Orthographic { height: 4.0 };
    g.camera = cam;
    g.fit(Rect::new(0, 0, 40, 40), (4, 4), 1.0);
    g.lights = vec![Light::Directional { dir: Vec3::new(0.3, -1.0, 0.2).normalize(), color: Vec3::ONE }];
    g.field = Some(GroundField { size: 6.0, resolution: 192, ..GroundField::default() });
    let mesh = g.upload(&Mesh::plane(4.0, 160));
    let mat = Material { field_surface: surface, ..Material::color(Vec3::splat(0.5)) };
    Some((ctx, g, mesh, mat))
}

fn surface_frame(g: &mut Gpu3D, mesh: ae_gpu3d::MeshId, mat: &Material) -> ae_raster::Raster {
    g.begin(Vec3::ZERO);
    g.draw(mesh, Mat4::IDENTITY, mat);
    g.render_raster().unwrap()
}

/// Pixels whose normal tilts from straight up, and their mean distance from
/// the view centre (in pixels).
fn disturbed(r: &ae_raster::Raster) -> (usize, f32) {
    let (w, h) = (r.width(), r.height());
    let (mut n, mut dist) = (0, 0.0);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if r.is_covered(i) && r.normal[i].y < 0.999 {
                n += 1;
                dist += ((x as f32 - w as f32 / 2.0).powi(2) + (y as f32 - h as f32 / 2.0).powi(2)).sqrt();
            }
        }
    }
    (n, if n > 0 { dist / n as f32 } else { 0.0 })
}

#[test]
fn water_splashes_spread_as_rings() {
    let Some((_ctx, mut g, mesh, mat)) = surface_setup(ae_raster::FieldSurface::Water { reflect: Vec3::ZERO }) else {
        return;
    };
    let mut t = 0.0;
    for _ in 0..5 {
        t += 1.0 / 60.0;
        g.time = t;
        surface_frame(&mut g, mesh, &mat);
    }
    let (calm, _) = disturbed(&surface_frame(&mut g, mesh, &mat));
    assert_eq!(calm, 0, "calm water is flat");
    // A stone dropped in the middle (water only), then left to spread.
    let mut rings = Vec::new();
    for f in 0..50 {
        t += 1.0 / 60.0;
        g.time = t;
        if f < 4 {
            g.push_field(FieldPush::radial(Vec2::ZERO, 0.25, 6.0).on(FieldLayers::WATER));
        }
        let r = surface_frame(&mut g, mesh, &mat);
        if f == 15 || f == 45 {
            rings.push(disturbed(&r));
        }
    }
    eprintln!("ripples (pixels, mean radius): {rings:?}");
    let ((n1, r1), (n2, r2)) = (rings[0], rings[1]);
    assert!(n1 > 200 && n2 > 200, "the splash should ripple the surface");
    assert!(r2 > r1 * 1.4, "rings spread outward ({r1:.1} → {r2:.1} px)");
}

#[test]
fn soft_ground_keeps_dents_that_fill_back() {
    let depth = 0.2;
    let Some((_ctx, mut g, mesh, mat)) = surface_setup(ae_raster::FieldSurface::Soft { depth }) else { return };
    if let Some(f) = &mut g.field {
        f.soft = ae_gpu3d::SoftLayer { press: 2.0, fill: 0.0, slump: 0.0 };
    }
    let mut t = 0.0;
    let mut step = |g: &mut Gpu3D, push: Option<FieldPush>| {
        t += 1.0 / 60.0;
        g.time = t;
        if let Some(p) = push {
            g.push_field(p);
        }
        surface_frame(g, mesh, &mat)
    };
    let flat = step(&mut g, None);
    let centre = |r: &ae_raster::Raster| r.depth[(r.height() / 2) * r.width() + r.width() / 2];
    let d0 = centre(&flat);
    // Water-only pushes leave the ground alone.
    for _ in 0..30 {
        step(&mut g, Some(FieldPush::radial(Vec2::ZERO, 0.4, 3.0).on(FieldLayers::WATER)));
    }
    assert!((centre(&step(&mut g, None)) - d0).abs() < 1e-3, "a water push must not dent the ground");
    // A foot on soft ground: a full dent sinks it by `depth`.
    for _ in 0..30 {
        step(&mut g, Some(FieldPush::radial(Vec2::ZERO, 0.4, 3.0).on(FieldLayers::SOFT)));
    }
    let dented = step(&mut g, None);
    let sunk = centre(&dented) - d0;
    eprintln!("dent depth {sunk:.3} (full {depth})");
    assert!((sunk - depth).abs() < 0.02, "dent {sunk}");
    // It stays (fill 0)…
    for _ in 0..30 {
        step(&mut g, None);
    }
    assert!((centre(&step(&mut g, None)) - d0 - sunk).abs() < 0.01, "dents stay with no fill");
    // …and with fill on, it comes back up.
    if let Some(f) = &mut g.field {
        f.soft.fill = 3.0;
    }
    for _ in 0..60 {
        step(&mut g, None);
    }
    let back = centre(&step(&mut g, None)) - d0;
    assert!(back < 0.03, "filled back to {back}");
}

/// No push, however strong, lifts or sinks water past `max_height` (a
/// shockwave once threw a whole pond up into a wall).
#[test]
fn water_stays_within_its_height_limit() {
    let Some((_ctx, mut g, mesh, mat)) = surface_setup(ae_raster::FieldSurface::Water { reflect: Vec3::ZERO }) else {
        return;
    };
    let max = g.field.unwrap().water.max_height;
    let mut t = 0.0;
    let mut worst: f32 = 0.0;
    // Each pixel against its own depth at rest (the camera can't look
    // quite straight down, so a flat surface isn't one depth).
    let rest = surface_frame(&mut g, mesh, &mat);
    for f in 0..60 {
        t += 1.0 / 60.0;
        g.time = t;
        if f < 20 {
            // A blast-sized push: big, strong and growing.
            g.push_field(FieldPush::radial(Vec2::new(0.5, 0.0), 0.5 + f as f32 * 0.2, 300.0).on(FieldLayers::WATER));
        }
        let r = surface_frame(&mut g, mesh, &mat);
        for (i, &d) in r.depth.iter().enumerate() {
            if r.is_covered(i) && rest.is_covered(i) {
                worst = worst.max((d - rest.depth[i]).abs());
            }
        }
    }
    eprintln!("highest crest or trough: {worst:.3} (limit {max})");
    assert!(worst <= max + 0.01, "water went {worst} from rest");
    assert!(worst > max * 0.5, "the push should still move the water a lot");
}
