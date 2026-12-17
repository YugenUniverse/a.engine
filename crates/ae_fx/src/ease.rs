//! Easing curves (`t` in 0..=1 → 0..=1, some overshoot) and a simple tween.

use std::f32::consts::PI;

/// An easing curve: progress 0..=1 in, eased progress out (0 at 0, 1 at 1).
pub type Ease = fn(f32) -> f32;

/// No easing.
pub fn linear(t: f32) -> f32 {
    t
}
/// Starts slow, speeds up.
pub fn quad_in(t: f32) -> f32 {
    t * t
}
/// Starts fast, slows down.
pub fn quad_out(t: f32) -> f32 {
    1.0 - (1.0 - t) * (1.0 - t)
}
/// Slow at both ends.
pub fn quad_in_out(t: f32) -> f32 {
    if t < 0.5 { 2.0 * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(2) / 2.0 }
}
/// Starts faster than `quad_out` and settles longer.
pub fn cubic_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}
/// Slow at both ends, gently (half a sine wave).
pub fn sine_in_out(t: f32) -> f32 {
    -((PI * t).cos() - 1.0) / 2.0
}
/// Overshoots a little, then settles.
pub fn back_out(t: f32) -> f32 {
    let (c1, c3) = (1.70158, 2.70158);
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}
/// Springy wobble.
pub fn elastic_out(t: f32) -> f32 {
    if t <= 0.0 || t >= 1.0 {
        return t.clamp(0.0, 1.0);
    }
    2f32.powf(-10.0 * t) * ((t * 10.0 - 0.75) * (2.0 * PI / 3.0)).sin() + 1.0
}
/// Lands and bounces, smaller each time.
pub fn bounce_out(t: f32) -> f32 {
    let (n, d) = (7.5625, 2.75);
    if t < 1.0 / d {
        n * t * t
    } else if t < 2.0 / d {
        let t = t - 1.5 / d;
        n * t * t + 0.75
    } else if t < 2.5 / d {
        let t = t - 2.25 / d;
        n * t * t + 0.9375
    } else {
        let t = t - 2.625 / d;
        n * t * t + 0.984375
    }
}

/// Animate a value from `from` to `to` over `duration` seconds.
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    /// The value at the start.
    pub from: f32,
    /// The value at the end.
    pub to: f32,
    /// Seconds from start to end.
    pub duration: f32,
    /// Seconds so far.
    pub elapsed: f32,
    /// How the value moves between them.
    pub ease: Ease,
}

impl Tween {
    /// From `from` to `to` in `duration` seconds, eased by `ease`.
    pub fn new(from: f32, to: f32, duration: f32, ease: Ease) -> Self {
        Self { from, to, duration, elapsed: 0.0, ease }
    }

    /// Moves on by `dt` seconds (it stops at the end).
    pub fn update(&mut self, dt: f32) {
        self.elapsed = (self.elapsed + dt).min(self.duration);
    }

    /// How far along, 0..=1, before easing.
    pub fn progress(&self) -> f32 {
        if self.duration <= 0.0 { 1.0 } else { self.elapsed / self.duration }
    }

    /// The value now.
    pub fn value(&self) -> f32 {
        self.from + (self.to - self.from) * (self.ease)(self.progress())
    }

    /// Whether it has reached the end.
    pub fn done(&self) -> bool {
        self.elapsed >= self.duration
    }

    /// Start again from the current value toward `to`.
    pub fn retarget(&mut self, to: f32) {
        self.from = self.value();
        self.to = to;
        self.elapsed = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        let all: [Ease; 9] =
            [linear, quad_in, quad_out, quad_in_out, cubic_out, sine_in_out, back_out, elastic_out, bounce_out];
        for e in all {
            assert!(e(0.0).abs() < 1e-4 && (e(1.0) - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn tween_runs() {
        let mut t = Tween::new(10.0, 20.0, 2.0, linear);
        t.update(1.0);
        assert_eq!(t.value(), 15.0);
        t.update(5.0);
        assert!(t.done() && t.value() == 20.0);
    }
}
