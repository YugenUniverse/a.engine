//! The M5 benchmark scene: `model_viewer`'s meadow at 1080p (a million
//! grass blades with LOD, animated figures bent on the GPU, a campfire,
//! shadows, the ground field, surface and screen glyphs), the camera
//! circling the walkers. Frames are pipelined as in the app (the next one
//! is prepared while the GPU draws this one): waiting for the GPU after
//! each frame would add the CPU's time to the GPU's and read low.
//!
//! Slow (it builds the field), so it's ignored by default:
//!
//!     cargo test --release -p ae_gpu3d --test bench -- --ignored --nocapture
//!
//! Set `AE_BENCH_MAX_MS` to fail when the 8-figure frame is slower (a
//! guard for a given machine). It runs headless: the window adds the
//! cost of showing the frame (about 2 ms more on the UHD 620).

use std::time::Instant;

use ae_asset::Humanoid;
use ae_core::Rect;
use ae_gpu3d::*;
use ae_raster::glam::{Mat4, Vec2, Vec3};
use ae_raster::*;
use ae_render::gpu::headless_context;

const FRAMES: usize = 120;

#[test]
#[ignore]
fn meadow_at_1080p() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => return eprintln!("skipping benchmark: {e}"),
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let model = Humanoid::default().build();
    let first = g.upload_model(&model);
    let mut pack = vec![first.clone()];
    for _ in 1..32 {
        pack.push(g.copy_model(&first, &model));
    }
    let grass_set = g.add_glyph_set_ordered("\\|/(|)`!'", 0.4).unwrap();
    let letters = g.add_glyph_set_weighted(" .:-=+*xzcvunroaesdbpq08&$#@", 1.4).unwrap();
    let soil = g.add_glyph_set_weighted(" .,'`:;", 1.0).unwrap();
    let sparks = g.add_glyph_set_ordered("*+.", 1.0).unwrap();
    let fire = [
        g.add_particles(&ParticleEmitter::flame(Vec3::ZERO)),
        g.add_particles(&ParticleEmitter::embers(Vec3::Y * 0.3)),
    ];
    let mut seed = 5u32;
    let mut rand = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16_777_216.0
    };
    let blades: Vec<GlyphSprite> = (0..1_000_000)
        .map(|_| {
            let (a, d) = (rand() * std::f32::consts::TAU, 0.5 + 44.5 * rand().sqrt());
            GlyphSprite {
                phase: rand(),
                glyph: (rand() * 3.0) as u32,
                ..GlyphSprite::new(
                    Vec3::new(d * a.cos(), 0.0, d * a.sin()),
                    0.12 + 0.14 * rand(),
                    Vec3::new(0.15, 0.4, 0.13),
                )
            }
        })
        .collect();
    let field = g.upload_sprite_field(&blades, 4.0);
    let mut ground_mesh = Mesh::cylinder(50.0, 0.1, 96);
    ground_mesh.transform(Mat4::from_translation(Vec3::Y * -0.1));
    let ground = g.upload(&ground_mesh);
    let walk = &model.animations[1];

    let mut results = Vec::new();
    for (figures, scale) in [(8, 1.0), (32, 1.0), (8, 0.8)] {
        g.render_scale = scale;
        g.fit_pixels(Rect::new(0, 0, 240, 68), (1920, 1080));
        let mut start = Instant::now();
        // GPU time per frame too, from the timestamps (the slow end
        // matters as much as the average).
        ae_profile::set_enabled(true);
        for f in 0..FRAMES + 5 {
            if f == 5 {
                g.wait();
                g.flush_timings();
                ae_profile::clear();
                start = Instant::now();
            }
            ae_profile::frame();
            let t = f as f32 / 60.0;
            // The walkers round the circle, the camera following and
            // turning, so every side of the meadow is seen.
            let angle = t * 1.1 / 5.0;
            let place = |k: usize| {
                let a = angle - k.div_ceil(3) as f32 * 1.9 / 5.0;
                let r = 5.0 + [0.0, -1.3, 1.3][k % 3];
                (Vec3::new(r * a.cos(), 0.0, r * a.sin()), Vec3::new(-a.sin(), 0.0, a.cos()))
            };
            let lead = place(0).0;
            let mut orbit = Orbit { distance: 4.0, yaw: 0.6 + t * 2.0, pitch: -0.35, ..Orbit::default() };
            orbit.target = lead + Vec3::Y * 0.35;
            orbit.apply(&mut g.camera);
            g.time = t;
            g.winds = vec![Wind { strength: 0.25, ..Wind::default() }];
            g.lights = vec![
                Light::Directional { dir: Vec3::new(0.4, -0.6, 0.7).normalize(), color: Vec3::new(0.75, 0.8, 1.0) },
                Light::Point { pos: Vec3::Y * 0.4, color: Vec3::new(2.2, 1.1, 0.4), range: 6.0 },
            ];
            g.ambient = Vec3::new(0.12, 0.13, 0.2);
            g.fog = Some(Fog { color: Vec3::new(0.02, 0.025, 0.05), density: 0.04, start: 25.0 });
            g.shadow = Some(Shadow { center: lead, radius: 7.0, resolution: 1024, ..Shadow::default() });
            g.field = Some(GroundField {
                center: Vec2::new(lead.x, lead.z),
                size: 20.0,
                resolution: 256,
                grass: GrassLayer { recovery: 0.25, ..GrassLayer::default() },
                ..GroundField::default()
            });
            for k in 0..figures {
                let p = place(k).0;
                g.push_field(FieldPush::radial(Vec2::new(p.x, p.z), 0.35, 5.0).on(FieldLayers::GRASS));
            }
            g.begin(Vec3::new(0.02, 0.025, 0.05));
            g.draw(
                ground,
                Mat4::IDENTITY,
                &Material {
                    specular: 0.0,
                    field_lit: true,
                    glyphs: Some(SurfaceGlyphs::new(soil, 0.1).jitter(1.5).colors(Vec3::splat(1.3), Vec3::splat(0.35))),
                    ..Material::color(Vec3::new(0.16, 0.24, 0.12))
                },
            );
            let look = Some(
                SurfaceGlyphs::new(letters, 9.0)
                    .mapping(GlyphMapping::Screen)
                    .jitter(1.5)
                    .colors(Vec3::splat(1.6), Vec3::ZERO),
            );
            for (k, gpu) in pack.iter().take(figures).enumerate() {
                let (p, ahead) = place(k);
                let pose = walk.pose(&model, t + k as f32 * 0.37);
                let at = Mat4::from_translation(p) * Mat4::from_rotation_y(ahead.x.atan2(ahead.z));
                g.draw_model_posed(gpu, &model, &pose, at, |m| Material { glyphs: look, ..*m });
            }
            g.draw_sprite_field(
                &field,
                &SpriteStyle { lod: Some(SpriteLod::default()), ..SpriteStyle::grass(grass_set, 3) },
            );
            for p in fire {
                g.draw_particles(p, &SpriteStyle::glow(sparks));
            }
            g.render_layer();
        }
        g.wait();
        let ms = start.elapsed().as_secs_f64() * 1e3 / FRAMES as f64;
        g.flush_timings();
        ae_profile::frame();
        eprintln!(
            "{figures:2} figures, 1080p at {:3.0}% inside: {ms:5.1} ms a frame ({:3.0} fps)",
            scale * 100.0,
            1000.0 / ms
        );
        let r = ae_profile::report(FRAMES + 1);
        if let Some(gpu) = r.gpu {
            eprintln!("   GPU {gpu}");
            let mut passes = r.passes.clone();
            passes.sort_by(|a, b| b.ms.total_cmp(&a.ms));
            let top: Vec<String> = passes.iter().take(4).map(|p| format!("{} {:.2}", p.name, p.ms)).collect();
            eprintln!("   costliest passes (ms): {}", top.join(" · "));
        }
        ae_profile::set_enabled(false);
        results.push((figures, scale, ms));
    }
    if let Ok(max) = std::env::var("AE_BENCH_MAX_MS").map(|v| v.parse::<f64>().expect("AE_BENCH_MAX_MS: a number")) {
        let ms = results[0].2;
        assert!(ms <= max, "8 figures at 1080p: {ms:.1} ms, over the {max} ms guard");
    }
}
