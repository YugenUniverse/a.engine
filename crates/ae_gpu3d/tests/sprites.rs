//! Glyph sprites: placement, depth, wind lean, batch vs per-frame.

use ae_core::Rect;
use ae_gpu3d::{GlyphSprite, Gpu3D, GpuContext, SpriteLod, SpriteStyle, Wind};
use ae_raster::glam::{Mat4, Vec2, Vec3};
use ae_raster::{Camera3D, Material, Mesh, Projection};
use ae_render::gpu::{Image, headless_context, read_texture};

const SIZE: (u32, u32) = (200, 200);

fn setup() -> Option<(GpuContext, Gpu3D)> {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping sprite test: {e}");
            return None;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).ok()?;
    let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.5, 5.0), Vec3::new(0.0, 0.5, 0.0), 60.0);
    cam.projection = Projection::Orthographic { height: 2.0 };
    g.camera = cam;
    g.lights.clear();
    g.ambient = Vec3::ONE;
    g.winds = vec![Wind::CALM];
    g.fit_pixels(Rect::new(0, 0, 50, 50), SIZE);
    Some((ctx, g))
}

fn read(ctx: &GpuContext, g: &Gpu3D) -> Image {
    read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap()
}

fn lit(img: &Image) -> usize {
    img.rgba.chunks(4).filter(|p| p[0] > 100).count()
}

#[test]
fn sprites_stand_in_the_world_with_depth() {
    let Some((ctx, mut g)) = setup() else { return };
    let set = g.add_glyph_set_ordered("#", 0.0).unwrap();
    let wall = g.upload(&Mesh::plane(4.0, 1));
    let blade = GlyphSprite::new(Vec3::ZERO, 1.0, Vec3::ONE);
    let style = SpriteStyle { unlit: true, ..SpriteStyle::new(set) };

    g.begin(Vec3::ZERO);
    g.draw_sprites(&[blade], &style);
    g.render_layer();
    let alone = read(&ctx, &g);
    let n = lit(&alone);
    // 1 world unit tall of 2 visible: about half the height, centered.
    assert!(n > 500, "the sprite should cover pixels ({n})");
    let rows: Vec<u32> = (0..SIZE.1).filter(|&y| (0..SIZE.0).any(|x| alone.pixel(x, y).r > 100)).collect();
    let (top, bottom) = (rows[0], *rows.last().unwrap());
    // Height 0..1 of a view spanning -0.5..1.5: rows 50..150 (the glyph's
    // box is cropped to its ink, so a few rows inside).
    assert!((48..=60).contains(&top) && (140..=152).contains(&bottom), "rows {top}..{bottom}");
    assert_eq!(g.stats.sprites, 1);

    // A dark wall in front (z = 1, facing the camera) hides it.
    g.begin(Vec3::ZERO);
    let front = Mat4::from_translation(Vec3::new(0.0, 0.5, 1.0)) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
    g.draw(wall, front, &Material { unlit: true, ..Material::color(Vec3::splat(0.1)) });
    g.draw_sprites(&[blade], &style);
    g.render_layer();
    assert_eq!(lit(&read(&ctx, &g)), 0, "the wall should hide the sprite");
}

#[test]
fn wind_lean_picks_the_matching_stroke() {
    let Some((ctx, mut g)) = setup() else { return };
    let set = g.add_glyph_set_ordered("\\|/", 1.0).unwrap();
    // Strong steady wind to +x (to the right on screen). With no gusts the
    // push is the base 25% of the strength: the CPU formula says so too.
    g.winds = vec![Wind {
        dir: Vec2::X,
        strength: 3.0,
        gust_scale: 0.0,
        speed: 0.0,
        flutter: 0.0,
        waves: 0.0,
        wavelength: 6.0,
    }];
    assert!((g.wind_at(Vec3::ZERO, 0.0).x - 0.75).abs() < 1e-6);
    let blade = GlyphSprite::new(Vec3::ZERO, 1.0, Vec3::ONE);
    let shot = |g: &mut Gpu3D, style: &SpriteStyle, glyph: u32| {
        g.begin(Vec3::ZERO);
        g.draw_sprites(&[GlyphSprite { glyph, ..blade }], style);
        g.render_layer();
        read(&ctx, g)
    };
    let base = SpriteStyle { unlit: true, wind: 1.0, ..SpriteStyle::new(set) };
    let by_lean = shot(&mut g, &SpriteStyle { lean_steps: 3, ..base }, 0);
    let forced = shot(&mut g, &base, 2); // '/', same bent quad
    assert!(lit(&by_lean) > 200);
    assert_eq!(by_lean.rgba, forced.rgba, "leaning right should pick '/'");

    // Calm: upright, '|'.
    g.winds = vec![Wind::CALM];
    let calm = shot(&mut g, &SpriteStyle { lean_steps: 3, ..base }, 0);
    let bar = shot(&mut g, &base, 1);
    assert_eq!(calm.rgba, bar.rgba, "no wind should pick '|'");
}

#[test]
fn batches_draw_like_frame_sprites() {
    let Some((ctx, mut g)) = setup() else { return };
    let set = g.add_glyph_set_ordered("/(|)\\", 1.0).unwrap();
    g.winds = vec![Wind::default()];
    g.time = 1.3;
    let field: Vec<GlyphSprite> = (0..60)
        .map(|i| GlyphSprite {
            pos: Vec3::new((i % 10) as f32 * 0.3 - 1.4, 0.0, (i / 10) as f32 * -0.3),
            size: 0.4,
            color: Vec3::new(0.2, 0.8, 0.3),
            phase: (i as f32 * 0.37).fract(),
            glyph: i,
        })
        .collect();
    let style = SpriteStyle { wind: 1.0, ..SpriteStyle::new(set) };
    g.begin(Vec3::ZERO);
    g.draw_sprites(&field, &style);
    g.render_layer();
    let frame = read(&ctx, &g);
    let batch = g.upload_sprites(&field);
    g.begin(Vec3::ZERO);
    g.draw_sprite_batch(batch, &style);
    g.render_layer();
    assert_eq!(read(&ctx, &g).rgba, frame.rgba);
    assert_eq!(g.stats.sprites, 60);
}

/// Sprites are lit once each by the lighting pass: a point light brightens
/// the blades near it only, and one batch drawn twice in a frame with two
/// tints keeps both colors (each draw has its own light slots).
#[test]
fn point_lights_light_sprites_per_draw() {
    use ae_raster::Light;
    let Some((ctx, mut g)) = setup() else { return };
    let set = g.add_glyph_set_ordered("#", 1.0).unwrap();
    g.ambient = Vec3::splat(0.1);
    let left = g.upload_sprites(&[GlyphSprite::new(Vec3::new(-0.6, 0.0, 0.0), 0.8, Vec3::ONE)]);
    let right = g.upload_sprites(&[GlyphSprite::new(Vec3::new(0.6, 0.0, 0.0), 0.8, Vec3::ONE)]);
    // A white light beside the left blade only.
    g.lights = vec![Light::Point { pos: Vec3::new(-0.6, 0.4, 0.4), color: Vec3::splat(3.0), range: 0.9 }];
    let style = SpriteStyle::new(set);
    g.begin(Vec3::ZERO);
    g.draw_sprite_batch(left, &style);
    g.draw_sprite_batch(right, &style);
    g.render_layer();
    let img = read(&ctx, &g);
    let brightest = |x0: u32, x1: u32| {
        (0..SIZE.1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| img.pixel(x, y).g).max().unwrap()
    };
    let (l, r) = (brightest(0, 100), brightest(100, 200));
    assert!(l > 100 && r < 40, "lit blade {l}, unlit blade {r}");

    // The left batch twice in one frame, red then blue. At equal depth the
    // first draw stays (depth test Less), so the left blade must be red:
    // were the two draws sharing light slots, the second (blue) lighting
    // would overwrite the first and it would come out blue.
    g.lights.clear();
    g.ambient = Vec3::ONE;
    let red = SpriteStyle { tint: Vec3::new(1.0, 0.0, 0.0), ..SpriteStyle::new(set) };
    let blue = SpriteStyle { tint: Vec3::new(0.0, 0.0, 1.0), ..SpriteStyle::new(set) };
    g.begin(Vec3::ZERO);
    g.draw_sprite_batch(left, &red);
    g.draw_sprite_batch(right, &blue);
    g.draw_sprite_batch(left, &blue);
    g.render_layer();
    let img = read(&ctx, &g);
    let has = |x0: u32, x1: u32, f: &dyn Fn([u8; 3]) -> bool| {
        (0..SIZE.1).any(|y| {
            (x0..x1).any(|x| {
                let p = img.pixel(x, y);
                f([p.r, p.g, p.b])
            })
        })
    };
    assert!(has(0, 100, &|p| p[0] > 200 && p[2] < 50), "left blade keeps its first (red) draw");
    assert!(has(100, 200, &|p| p[2] > 200 && p[0] < 50), "right blade is blue");
}

/// Thick fog hides a far wall and a far sprite, unless they are sky
/// (`fog: false`).
#[test]
fn sky_ignores_fog() {
    let Some((ctx, mut g)) = setup() else { return };
    let set = g.add_glyph_set_ordered("#", 0.0).unwrap();
    let wall = g.upload(&Mesh::plane(0.8, 1));
    g.fog = Some(ae_raster::Fog { color: Vec3::ZERO, density: 5.0, start: 0.0 });
    let mut red = |fog: bool| -> (usize, usize) {
        g.begin(Vec3::ZERO);
        let behind =
            Mat4::from_translation(Vec3::new(-0.5, 0.5, -1.0)) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
        g.draw(wall, behind, &Material { unlit: true, fog, ..Material::color(Vec3::new(1.0, 0.0, 0.0)) });
        let star = GlyphSprite::new(Vec3::new(0.5, 0.0, -1.0), 1.0, Vec3::new(1.0, 0.0, 0.0));
        g.draw_sprites(&[star], &SpriteStyle { fog, ..SpriteStyle::glow(set) });
        g.render_layer();
        let img = read(&ctx, &g);
        let red_in = |xs: std::ops::Range<u32>| {
            xs.flat_map(|x| (0..SIZE.1).map(move |y| (x, y))).filter(|&(x, y)| img.pixel(x, y).r > 200).count()
        };
        (red_in(0..SIZE.0 / 2), red_in(SIZE.0 / 2..SIZE.0))
    };
    let (wall_fog, star_fog) = red(true);
    let (wall_sky, star_sky) = red(false);
    assert_eq!((wall_fog, star_fog), (0, 0), "fog should swallow both");
    assert!(wall_sky > 1000 && star_sky > 200, "sky stays clear: wall {wall_sky}, star {star_sky}");
}

/// Frame sprites keep their light when their buffer grows between frames
/// (the lighting pass must follow the new buffers).
#[test]
fn sprites_stay_lit_when_buffers_grow() {
    let Some((ctx, mut g)) = setup() else { return };
    let set = g.add_glyph_set_ordered("#", 0.0).unwrap();
    let style = SpriteStyle::new(set);
    let one = GlyphSprite::new(Vec3::ZERO, 1.0, Vec3::ONE);
    for n in [1usize, 3000, 20_000] {
        // Many off to the side (out of view), the last one in the middle.
        let mut sprites = vec![GlyphSprite::new(Vec3::new(50.0, 0.0, 0.0), 0.1, Vec3::ONE); n - 1];
        sprites.push(one);
        g.begin(Vec3::ZERO);
        g.draw_sprites(&sprites, &style);
        g.render_layer();
        let lit_px = lit(&read(&ctx, &g));
        assert!(lit_px > 500, "{n} sprites: the middle one should be lit ({lit_px} px)");
    }
}

/// A meadow of `n` blades over `half`×2 metres square.
fn meadow(n: usize, half: f32) -> Vec<GlyphSprite> {
    let mut seed = 1u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    (0..n)
        .map(|_| {
            let pos = Vec3::new((next() * 2.0 - 1.0) * half, 0.0, (next() * 2.0 - 1.0) * half);
            GlyphSprite { phase: next(), ..GlyphSprite::new(pos, 0.3, Vec3::ONE) }
        })
        .collect()
}

/// Seen low over a wide meadow with a perspective camera.
fn meadow_view(g: &mut Gpu3D) {
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 1.6, 0.0), Vec3::new(0.0, 0.0, -25.0), 60.0);
    g.fit_pixels(Rect::new(0, 0, 80, 40), (320, 200));
}

/// The chunked field sends only what the GPU would keep: drawn with
/// culling and per-chunk counts, the picture is exactly the one sending
/// every blade gives (the GPU thinning each by its rank).
#[test]
fn sprite_field_chunks_lose_nothing_the_gpu_keeps() {
    let Some((ctx, mut g)) = setup() else { return };
    meadow_view(&mut g);
    let set = g.add_glyph_set_ordered("|", 0.0).unwrap();
    let blades = meadow(120_000, 60.0);
    let field = g.upload_sprite_field(&blades, 6.0);
    let all = g.upload_sprites(&blades);
    assert!(field.chunk_count() > 300);
    let style = SpriteStyle { lod: Some(SpriteLod { full: 6.0, far: 50.0, widen: 2.0 }), ..SpriteStyle::new(set) };
    g.begin(Vec3::ZERO);
    g.draw_sprite_field(&field, &style);
    g.render_layer();
    let sent = g.stats.sprites;
    let chunked = read(&ctx, &g);
    g.begin(Vec3::ZERO);
    g.draw_sprite_batch(all, &style);
    g.render_layer();
    let every = read(&ctx, &g);
    let differ = chunked.rgba.chunks(4).zip(every.rgba.chunks(4)).filter(|(a, b)| a != b).count();
    assert!(lit(&every) > 2000, "the meadow should show ({} px)", lit(&every));
    assert_eq!(differ, 0, "chunks dropped blades the GPU keeps");
    assert!(sent * 8 < blades.len(), "culling and LOD should send few blades ({sent} of {})", blades.len());
}

/// Thinned and widened, the far meadow covers about as much as the full
/// one (it doesn't go bald in the distance).
#[test]
fn sprite_lod_keeps_the_field_covered() {
    let Some((ctx, mut g)) = setup() else { return };
    meadow_view(&mut g);
    let set = g.add_glyph_set_ordered("|", 0.0).unwrap();
    let field = g.upload_sprite_field(&meadow(200_000, 40.0), 5.0);
    let mut shot = |lod: Option<SpriteLod>| {
        g.begin(Vec3::ZERO);
        g.draw_sprite_field(&field, &SpriteStyle { lod, ..SpriteStyle::new(set) });
        g.render_layer();
        (lit(&read(&ctx, &g)), g.stats.sprites)
    };
    let (full_px, full_n) = shot(None);
    let (lod_px, lod_n) = shot(Some(SpriteLod { full: 5.0, far: 200.0, widen: 3.0 }));
    eprintln!("full {full_px} px from {full_n} blades; lod {lod_px} px from {lod_n}");
    assert!(lod_n * 3 < full_n, "LOD should send far fewer ({lod_n} vs {full_n})");
    assert!(lod_px * 10 > full_px * 7, "coverage held ({lod_px} vs {full_px} px)");
}
