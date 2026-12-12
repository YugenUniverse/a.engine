//! GPU particles: born at their emitter, moved on the GPU, drawn as glyph
//! sprites.

use ae_core::Rect;
use ae_gpu3d::{Gpu3D, GpuContext, ParticleEmitter, SpriteStyle, Wind};
use ae_raster::glam::{Vec2, Vec3};
use ae_raster::{Camera3D, Projection};
use ae_render::gpu::{Image, headless_context, read_texture};

const SIZE: (u32, u32) = (200, 200);

/// Looking at the origin from the front, 6 m of world across.
fn setup() -> Option<(GpuContext, Gpu3D)> {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping particle test: {e}");
            return None;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).ok()?;
    let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 60.0);
    cam.projection = Projection::Orthographic { height: 6.0 };
    g.camera = cam;
    g.winds = vec![Wind::CALM];
    g.fit_pixels(Rect::new(0, 0, 50, 50), SIZE);
    Some((ctx, g))
}

/// Run `frames` frames of 1/30 s, drawing `draw` each, and read the last.
fn run(ctx: &GpuContext, g: &mut Gpu3D, frames: usize, mut draw: impl FnMut(&mut Gpu3D)) -> Image {
    for _ in 0..frames {
        g.time += 1.0 / 30.0;
        g.begin(Vec3::ZERO);
        draw(g);
        g.render_layer();
    }
    read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap()
}

/// Lit pixels above and below the middle row.
fn halves(img: &Image) -> (usize, usize) {
    let (mut up, mut down) = (0, 0);
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            let p = img.pixel(x, y);
            if p.r as u32 + p.g as u32 + p.b as u32 > 60 {
                if y < SIZE.1 / 2 { up += 1 } else { down += 1 }
            }
        }
    }
    (up, down)
}

#[test]
fn flames_rise_from_their_emitter() {
    let Some((ctx, mut g)) = setup() else { return };
    let set = g.add_glyph_set_ordered("*+.", 1.0).unwrap();
    let fire = g.add_particles(&ParticleEmitter::flame(Vec3::ZERO));
    let style = SpriteStyle::glow(set);
    let img = run(&ctx, &mut g, 45, |g| g.draw_particles(fire, &style));
    let (up, down) = halves(&img);
    // (Small tongues, not a blob: a few hundred pixels.)
    assert!(up > 150, "flames should show above the fire ({up} px)");
    assert!(down < up / 20, "and not sink below it ({down} px under, {up} above)");
    assert_eq!(g.stats.sprites, 380);
}

#[test]
fn bursts_come_and_go() {
    let Some((ctx, mut g)) = setup() else { return };
    let set = g.add_glyph_set_ordered("*+.", 1.0).unwrap();
    let sparks = g.add_particles(&ParticleEmitter { gravity: Vec3::ZERO, ..ParticleEmitter::sparks(Vec3::ZERO) });
    let style = SpriteStyle::glow(set);
    let lit = |img: &Image| img.rgba.chunks(4).filter(|p| p[0] as u32 + p[1] as u32 > 60).count();
    let before = run(&ctx, &mut g, 5, |g| g.draw_particles(sparks, &style));
    assert_eq!(lit(&before), 0, "nothing before the burst");
    g.burst_particles(sparks);
    let during = run(&ctx, &mut g, 6, |g| g.draw_particles(sparks, &style));
    assert!(lit(&during) > 100, "the burst shows ({} px)", lit(&during));
    // Their longest life is 1 s.
    let after = run(&ctx, &mut g, 40, |g| g.draw_particles(sparks, &style));
    assert_eq!(lit(&after), 0, "all burned out");
}

#[test]
fn the_wind_carries_them() {
    let Some((ctx, mut g)) = setup() else { return };
    let set = g.add_glyph_set_ordered("*", 1.0).unwrap();
    // Slow embers with no lift: only the wind moves them sideways.
    let e = ParticleEmitter {
        count: 300,
        speed: (0.0, 0.05),
        gravity: Vec3::ZERO,
        turbulence: 0.0,
        wind: 3.0,
        life: (3.0, 3.0),
        size: (0.12, 0.12),
        colors: [Vec3::ONE; 3],
        ..ParticleEmitter::default()
    };
    let p = g.add_particles(&e);
    g.winds = vec![Wind { dir: Vec2::X, strength: 0.5, flutter: 0.0, ..Wind::default() }];
    let img = run(&ctx, &mut g, 45, |g| g.draw_particles(p, &SpriteStyle::glow(set)));
    let (mut left, mut right) = (0, 0);
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            if img.pixel(x, y).r > 60 {
                if x < SIZE.0 / 2 { left += 1 } else { right += 1 }
            }
        }
    }
    assert!(right > 4 * left.max(10), "blown downwind: {left} px left, {right} right");
}
