//! Particles: short-lived glyphs that fly, fade and change shape.

use std::f32::consts::TAU;
use std::sync::Arc;

use ae_core::{Grid, Point, Rgba, Rng, pt};

/// How a burst of particles looks and moves.
#[derive(Clone, Debug)]
pub struct ParticleSpec {
    /// Glyphs over the lifetime, first to last.
    pub glyphs: Vec<char>,
    /// Color gradient over the lifetime.
    pub colors: Vec<Rgba>,
    /// Speed range, cells per second.
    pub speed: (f32, f32),
    /// Direction range in radians (0 = right, π/2 = down).
    pub angle: (f32, f32),
    /// Lifetime range in seconds.
    pub life: (f32, f32),
    /// Downward acceleration, cells/s².
    pub gravity: f32,
    /// How fast particles slow down: velocity × e^(−drag) each second
    /// (2.5 keeps under a tenth after a second), whatever the frame rate.
    pub drag: f32,
    /// Optional background glow (alpha-blended).
    pub glow: Option<Rgba>,
}

impl ParticleSpec {
    /// Bright sparks flying in all directions.
    pub fn sparks(color: Rgba) -> Self {
        Self {
            glyphs: vec!['*', '+', '·', '.'],
            colors: vec![Rgba::WHITE, color, color.scale(0.4)],
            speed: (6.0, 16.0),
            angle: (0.0, TAU),
            life: (0.2, 0.5),
            gravity: 8.0,
            drag: 2.5,
            glow: Some(color.with_alpha(60)),
        }
    }

    /// Blood droplets that arc and fall.
    pub fn blood() -> Self {
        Self {
            glyphs: vec!['*', ',', '.'],
            colors: vec![Rgba::rgb(230, 30, 30), Rgba::rgb(120, 0, 0)],
            speed: (3.0, 9.0),
            angle: (-2.6, -0.5),
            life: (0.3, 0.7),
            gravity: 22.0,
            drag: 1.0,
            glow: None,
        }
    }

    /// Slow rising smoke.
    pub fn smoke() -> Self {
        Self {
            glyphs: vec!['░', '░', '·'],
            colors: vec![Rgba::rgb(140, 140, 140), Rgba::rgb(50, 50, 55)],
            speed: (0.5, 2.0),
            angle: (-2.1, -1.0),
            life: (0.8, 1.6),
            gravity: -1.0,
            drag: 0.8,
            glow: None,
        }
    }

    /// Embers rising from a fire.
    pub fn embers() -> Self {
        Self {
            glyphs: vec!['\'', '·', '.'],
            colors: vec![Rgba::rgb(255, 230, 120), Rgba::rgb(255, 120, 20), Rgba::rgb(90, 20, 0)],
            speed: (1.0, 3.5),
            angle: (-2.0, -1.1),
            life: (0.4, 1.0),
            gravity: -2.0,
            drag: 0.5,
            glow: Some(Rgba::rgb(255, 120, 20).with_alpha(40)),
        }
    }

    /// A magic ring expanding outward.
    pub fn magic(color: Rgba) -> Self {
        Self {
            glyphs: vec!['*', '+', '·', '.'],
            colors: vec![Rgba::WHITE, color, color.scale(0.3)],
            speed: (5.0, 6.0),
            angle: (0.0, TAU),
            life: (0.35, 0.45),
            gravity: 0.0,
            drag: 1.5,
            glow: Some(color.with_alpha(80)),
        }
    }
}

#[derive(Clone, Debug)]
struct Particle {
    pos: (f32, f32),
    vel: (f32, f32),
    age: f32,
    life: f32,
    spec: Arc<ParticleSpec>,
}

fn sample<T: Copy>(items: &[T], t: f32) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    let i = ((t.clamp(0.0, 0.9999)) * items.len() as f32) as usize;
    Some(items[i])
}

fn gradient(colors: &[Rgba], t: f32) -> Rgba {
    match colors.len() {
        0 => Rgba::WHITE,
        1 => colors[0],
        n => {
            let f = t.clamp(0.0, 1.0) * (n - 1) as f32;
            let i = (f as usize).min(n - 2);
            colors[i].lerp(colors[i + 1], f - i as f32)
        }
    }
}

/// A particle system. Positions are in grid cells.
#[derive(Clone, Debug)]
pub struct Particles {
    list: Vec<Particle>,
    /// Cell width / height, so motion looks round with tall cells
    /// (vertical speeds are multiplied by it). 1.0 for square cells.
    pub aspect: f32,
}

impl Default for Particles {
    fn default() -> Self {
        Self::new()
    }
}

impl Particles {
    /// No particles.
    pub fn new() -> Self {
        Self { list: Vec::new(), aspect: 1.0 }
    }

    /// Particles alive.
    pub fn len(&self) -> usize {
        self.list.len()
    }
    /// No particles alive.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
    /// Removes every particle.
    pub fn clear(&mut self) {
        self.list.clear();
    }

    /// Emit `count` particles from the center of cell `at`.
    pub fn burst(&mut self, at: Point, count: usize, spec: &ParticleSpec, rng: &mut Rng) {
        let spec = Arc::new(spec.clone());
        for _ in 0..count {
            let a = rng.range_f32(spec.angle.0, spec.angle.1);
            let s = rng.range_f32(spec.speed.0, spec.speed.1);
            self.list.push(Particle {
                pos: (at.x as f32 + 0.5, at.y as f32 + 0.5),
                vel: (a.cos() * s, a.sin() * s),
                age: 0.0,
                life: rng.range_f32(spec.life.0, spec.life.1).max(0.01),
                spec: spec.clone(),
            });
        }
    }

    /// Moves, ages and fades the particles by `dt` seconds; the dead ones go.
    pub fn update(&mut self, dt: f32) {
        let aspect = self.aspect;
        for p in &mut self.list {
            let s = &p.spec;
            p.vel.1 += s.gravity * dt;
            let k = (-s.drag.max(0.0) * dt).exp();
            p.vel = (p.vel.0 * k, p.vel.1 * k);
            p.pos.0 += p.vel.0 * dt;
            p.pos.1 += p.vel.1 * dt * aspect;
            p.age += dt;
        }
        self.list.retain(|p| p.age < p.life);
    }

    /// Draw onto `g`, shifted by `offset` (map → screen).
    pub fn draw(&self, g: &mut Grid, offset: Point) {
        self.draw_mapped(g, |x, y| Some(pt(x.floor() as i32, y.floor() as i32) + offset));
    }

    /// Draw with a custom world → screen mapping, e.g.
    /// `|x, y| Some(camera.world_to_screen((x, y)))`. Return `None` to skip.
    pub fn draw_mapped(&self, g: &mut Grid, map: impl Fn(f32, f32) -> Option<Point>) {
        for p in &self.list {
            let t = p.age / p.life;
            let Some(cell) = map(p.pos.0, p.pos.1) else {
                continue;
            };
            let Some(glyph) = sample(&p.spec.glyphs, t) else {
                continue;
            };
            let bg = p.spec.glow.map(|c| c.with_alpha((c.a as f32 * (1.0 - t)) as u8)).unwrap_or(Rgba::TRANSPARENT);
            g.put(cell, glyph, gradient(&p.spec.colors, t), bg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particles_move_and_expire() {
        let mut ps = Particles::new();
        let mut rng = Rng::new(1);
        ps.burst(pt(10, 10), 20, &ParticleSpec::sparks(Rgba::YELLOW), &mut rng);
        assert_eq!(ps.len(), 20);
        let mut g = Grid::new(20, 20);
        ps.update(0.05);
        ps.draw(&mut g, Point::ZERO);
        assert!(g.cells().iter().any(|c| c.glyph != ' '));
        for _ in 0..40 {
            ps.update(0.05);
        }
        assert!(ps.is_empty());
    }

    /// Drag slows particles by the time passed, not by the number of
    /// frames: a hitch (one long frame) leaves them as fast as many short
    /// ones would.
    #[test]
    fn drag_does_not_depend_on_the_frame_rate() {
        let spec = ParticleSpec {
            speed: (10.0, 10.0),
            angle: (0.0, 0.0),
            life: (5.0, 5.0),
            gravity: 0.0,
            drag: 2.5,
            ..ParticleSpec::sparks(Rgba::WHITE)
        };
        let speed_after_a_second = |steps: usize| {
            let mut ps = Particles::new();
            ps.burst(pt(0, 0), 1, &spec, &mut Rng::new(1));
            for _ in 0..steps {
                ps.update(1.0 / steps as f32);
            }
            ps.list[0].vel.0
        };
        let (smooth, hitchy) = (speed_after_a_second(240), speed_after_a_second(4));
        assert!((smooth - hitchy).abs() < 0.01 * smooth, "{smooth} at 240 fps, {hitchy} at 4 fps");
    }

    #[test]
    fn gradient_ends() {
        let c = [Rgba::BLACK, Rgba::WHITE];
        assert_eq!(gradient(&c, 0.0), Rgba::BLACK);
        assert_eq!(gradient(&c, 1.0), Rgba::WHITE);
    }
}
