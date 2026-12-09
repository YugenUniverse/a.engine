//! Screen shake driven by "trauma" that decays over time (big hits shake
//! much more than small ones because the offset grows with trauma²).

use ae_core::{Point, pt};

use crate::noise::noise1;

#[derive(Clone, Copy, Debug)]
pub struct Shake {
    trauma: f32,
    time: f32,
    /// Largest offset in cells.
    pub max_offset: f32,
    /// Trauma lost per second.
    pub decay: f32,
}

impl Default for Shake {
    fn default() -> Self {
        Self { trauma: 0.0, time: 0.0, max_offset: 2.0, decay: 1.8 }
    }
}

impl Shake {
    /// Add trauma (0..=1 total).
    pub fn add(&mut self, amount: f32) {
        self.trauma = (self.trauma + amount).min(1.0);
    }

    pub fn update(&mut self, dt: f32) {
        self.time += dt;
        self.trauma = (self.trauma - self.decay * dt).max(0.0);
    }

    pub fn trauma(&self) -> f32 {
        self.trauma
    }

    /// The current offset to apply to the shaken layers.
    pub fn offset(&self) -> Point {
        let s = self.trauma * self.trauma * self.max_offset;
        let x = noise1(self.time * 30.0, 11) * s;
        let y = noise1(self.time * 30.0, 23) * s * 0.5;
        pt(x.round() as i32, y.round() as i32)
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
}
