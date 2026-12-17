//! Time: the frame's delta, pause and time scale, and the fixed-step
//! clock (simulation at a steady rate, drawing between steps).

use bevy_ecs::prelude::*;

/// Frame and simulation time. A resource in [`crate::Sim`], also usable
/// on its own: [`Time::advance`] each frame with the real time passed
/// gives the number of fixed steps to run.
///
/// Inside fixed-step systems `delta` is the fixed step; elsewhere it's
/// the frame's (scaled, zero when paused).
#[derive(Resource, Clone, Debug)]
pub struct Time {
    /// Game seconds per real second (0.5 = slow motion).
    pub scale: f32,
    /// Stopped: no fixed steps, zero deltas.
    pub paused: bool,
    /// Seconds per fixed step (default 1/60).
    pub fixed_step: f32,
    /// Most steps in one frame. After a long stall the rest is dropped
    /// (the game slows down instead of freezing to catch up).
    pub max_steps: u32,
    real_delta: f32,
    delta: f32,
    elapsed: f64,
    accumulator: f32,
    alpha: f32,
    frame: u64,
    ticks: u64,
    in_fixed: bool,
    step_once: bool,
}

impl Default for Time {
    fn default() -> Self {
        Self::new(1.0 / 60.0)
    }
}

impl Time {
    /// A clock with fixed steps of `fixed_step` seconds.
    pub fn new(fixed_step: f32) -> Self {
        Self {
            scale: 1.0,
            paused: false,
            fixed_step,
            max_steps: 8,
            real_delta: 0.0,
            delta: 0.0,
            elapsed: 0.0,
            accumulator: 0.0,
            alpha: 0.0,
            frame: 0,
            ticks: 0,
            in_fixed: false,
            step_once: false,
        }
    }

    /// Fixed steps per second.
    pub fn with_rate(hz: f32) -> Self {
        Self::new(1.0 / hz.max(1e-3))
    }

    /// Start a frame with `real` seconds passed: returns how many fixed
    /// steps to run.
    pub fn advance(&mut self, real: f32) -> u32 {
        let real = if real.is_finite() { real.max(0.0) } else { 0.0 };
        self.real_delta = real;
        self.frame += 1;
        let step = self.fixed_step.max(1e-6);
        if self.paused {
            self.delta = 0.0;
            if std::mem::take(&mut self.step_once) {
                self.elapsed += step as f64;
                return 1;
            }
            return 0;
        }
        self.delta = real * self.scale.max(0.0);
        self.elapsed += self.delta as f64;
        self.accumulator += self.delta;
        let mut steps = (self.accumulator / step) as u32;
        if steps > self.max_steps {
            steps = self.max_steps;
            self.accumulator = self.accumulator.min(step * (steps + 1) as f32);
        }
        self.accumulator -= steps as f32 * step;
        self.alpha = (self.accumulator / step).clamp(0.0, 1.0);
        steps
    }

    /// While paused, run exactly one fixed step next frame (frame-by-frame
    /// debugging).
    pub fn step_once(&mut self) {
        self.step_once = true;
    }

    /// Seconds this frame: the fixed step inside fixed-step systems,
    /// otherwise the frame's scaled time (0 when paused).
    pub fn delta(&self) -> f32 {
        if self.in_fixed { self.fixed_step } else { self.delta }
    }

    /// Real seconds this frame (unscaled, counts while paused: UI,
    /// cameras).
    pub fn real_delta(&self) -> f32 {
        self.real_delta
    }

    /// Game seconds since the start: in fixed-step systems, the
    /// simulation's time (steps × step).
    pub fn elapsed(&self) -> f64 {
        if self.in_fixed { self.ticks as f64 * self.fixed_step as f64 } else { self.elapsed }
    }

    /// How far between the last fixed step and the next one (0..1): what
    /// interpolated drawing blends by.
    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    /// Frames since the start.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Fixed steps run since the start.
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Whether a fixed step is running now.
    pub fn in_fixed(&self) -> bool {
        self.in_fixed
    }

    pub(crate) fn enter_fixed(&mut self) {
        self.in_fixed = true;
    }

    pub(crate) fn leave_fixed(&mut self) {
        self.in_fixed = false;
        self.ticks += 1;
    }
}
