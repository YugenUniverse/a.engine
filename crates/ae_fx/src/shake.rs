//! Screen shake driven by "trauma" that decays over time (big hits shake
//! much more than small ones because the offset grows with trauma²).
//!
//! The same trauma shakes a grid ([`Shake::offset`], in cells) or a 3D
//! camera ([`Shake::rotation`], small turns in radians to add to its yaw,
//! pitch and roll: turning shakes the whole view, near and far alike).

use ae_core::{Point, pt};

use crate::noise::noise1;

#[derive(Clone, Copy, Debug)]
/// Screen shake from trauma: `add` some on a hit, read `offset` (cells) or the 3D angles each frame; it fades by itself. Movement grows with trauma squared, so small hits stay small.
pub struct Shake {
    trauma: f32,
    time: f32,
    /// Largest offset in cells.
    pub max_offset: f32,
    /// Trauma lost per second.
    pub decay: f32,
    /// Largest turn of a 3D camera, yaw and pitch (radians).
    pub max_angle: f32,
    /// Largest roll of a 3D camera (radians).
    pub max_roll: f32,
    /// How fast it shakes (noise samples per second).
    pub frequency: f32,
}

impl Default for Shake {
    fn default() -> Self {
        Self { trauma: 0.0, time: 0.0, max_offset: 2.0, decay: 1.8, max_angle: 0.035, max_roll: 0.03, frequency: 30.0 }
    }
}

impl Shake {
    /// Add trauma (0..=1 total).
    pub fn add(&mut self, amount: f32) {
        self.trauma = (self.trauma + amount).min(1.0);
    }

    /// Moves on by `dt` seconds, losing trauma at `decay`.
    pub fn update(&mut self, dt: f32) {
        self.time += dt;
        self.trauma = (self.trauma - self.decay * dt).max(0.0);
    }

    /// The trauma now (0..=1).
    pub fn trauma(&self) -> f32 {
        self.trauma
    }

    /// The current offset to apply to the shaken layers.
    pub fn offset(&self) -> Point {
        let s = self.trauma * self.trauma * self.max_offset;
        let x = noise1(self.time * self.frequency, 11) * s;
        let y = noise1(self.time * self.frequency, 23) * s * 0.5;
        pt(x.round() as i32, y.round() as i32)
    }

    /// The current turn of a shaken 3D camera: `[yaw, pitch, roll]` in
    /// radians (smooth noise, scaled by trauma²), to add to its angles.
    /// At half the grid's `frequency`: a whole view turning reads as
    /// shaking at a slower rate than cells jumping.
    pub fn rotation(&self) -> [f32; 3] {
        let s = self.trauma * self.trauma;
        let t = self.time * self.frequency * 0.5;
        [
            noise1(t, 31) * s * self.max_angle,
            noise1(t, 47) * s * self.max_angle,
            noise1(t * 0.7, 59) * s * self.max_roll,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decays_to_rest() {
        let mut s = Shake::default();
        s.add(1.0);
        let mut moved = false;
        for _ in 0..10 {
            s.update(0.016);
            moved |= s.offset() != Point::ZERO;
        }
        assert!(moved);
        for _ in 0..200 {
            s.update(0.016);
        }
        assert_eq!(s.offset(), Point::ZERO);
    }

    #[test]
    fn shakes_a_camera_smoothly_then_rests() {
        let mut s = Shake::default();
        s.add(0.8);
        let (mut most, mut last, mut biggest_step) = (0.0f32, s.rotation(), 0.0f32);
        for _ in 0..30 {
            s.update(1.0 / 60.0);
            let r = s.rotation();
            most = most.max(r[0].abs()).max(r[1].abs());
            biggest_step = biggest_step.max((r[0] - last[0]).abs());
            last = r;
        }
        assert!(most > 0.005 && most <= s.max_angle, "{most}");
        // Smooth: no frame turns more than half the largest turn.
        assert!(biggest_step < s.max_angle * 0.5, "{biggest_step}");
        // A small knock shakes much less than a big one (trauma²).
        let peak = |amount: f32| {
            let mut s = Shake::default();
            s.add(amount);
            (0..20).fold(0.0f32, |m, _| {
                s.update(0.01);
                m.max(s.rotation()[0].abs())
            })
        };
        assert!(peak(0.2) * 5.0 < peak(1.0), "{} {}", peak(0.2), peak(1.0));
        for _ in 0..200 {
            s.update(1.0 / 60.0);
        }
        assert_eq!(s.rotation(), [0.0; 3]);
    }
}
