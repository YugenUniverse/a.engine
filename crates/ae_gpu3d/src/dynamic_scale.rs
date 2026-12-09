//! Dynamic resolution: pick [`Gpu3D::render_scale`] from frame times so a
//! scene holds its frame rate where it gets heavy (close to glyph-covered
//! walls, a crowd, a big fire) and looks its sharpest elsewhere.
//!
//! [`Gpu3D::render_scale`]: crate::Gpu3D::render_scale

/// Steps [`Gpu3D::render_scale`](crate::Gpu3D::render_scale) down quickly
/// when frames run long and back up slowly when there is room again.
/// Scale moves in steps of [`DynamicScale::STEP`] so render targets are
/// remade only now and then.
///
/// ```
/// # use ae_gpu3d::DynamicScale;
/// let mut auto = DynamicScale::new(60.0);
/// // Each frame: feed the frame time, use the scale.
/// let scale = auto.update(1.0 / 40.0);
/// assert!(scale <= DynamicScale::new(60.0).scale());
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynamicScale {
    /// Frame time to hold (seconds).
    pub target: f32,
    pub min: f32,
    pub max: f32,
    scale: f32,
    /// Smoothed frame time.
    avg: f32,
    /// Seconds since the scale last changed.
    since: f32,
    /// Seconds of room needed before stepping up again (longer right
    /// after a step down, so it doesn't bounce).
    wait: f32,
    /// Wait after a step down; doubles each time a step up fails at once
    /// (the scene can't afford it there), so a steady heavy view settles
    /// instead of hitching every few seconds.
    backoff: f32,
    /// The last change was a step up.
    tried_up: bool,
}

impl DynamicScale {
    pub const STEP: f32 = 0.05;
    /// Step down when frames average this much over the target.
    const SLOW: f32 = 1.1;
    /// Room to step up: frames within this of the target (with vsync,
    /// frames at the target mean there is room).
    const ROOM: f32 = 1.08;

    /// Hold `fps` frames per second, between 50% and 100% of the pixels,
    /// starting at 75%.
    pub fn new(fps: f32) -> Self {
        let target = 1.0 / fps.max(1.0);
        Self {
            target,
            min: 0.5,
            max: 1.0,
            scale: 0.75,
            avg: target,
            since: 0.0,
            wait: 1.5,
            backoff: 4.0,
            tried_up: false,
        }
    }

    /// The render scale to use now.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Feed the last frame's duration (seconds); returns the scale to use.
    pub fn update(&mut self, dt: f32) -> f32 {
        let dt = dt.clamp(0.0, 0.5);
        self.avg += (dt - self.avg) * 0.15;
        self.since += dt;
        let snap = |s: f32| (s / Self::STEP).round() * Self::STEP;
        if self.avg > self.target * Self::SLOW && self.since > 0.25 && self.scale > self.min {
            // Too slow: a step down, then give it a moment to show.
            if self.tried_up && self.since < 3.0 {
                self.backoff = (self.backoff * 2.0).min(60.0);
            }
            self.scale = snap(self.scale - Self::STEP).max(self.min);
            self.since = 0.0;
            self.wait = self.backoff;
            self.tried_up = false;
        } else if self.avg < self.target * Self::ROOM && self.since > self.wait && self.scale < self.max {
            // A step up that holds for a while: the scene got lighter, so
            // be quick to try again.
            if self.tried_up {
                self.backoff = 4.0;
            }
            self.scale = snap(self.scale + Self::STEP).min(self.max);
            self.since = 0.0;
            self.wait = 1.5;
            self.tried_up = true;
        }
        self.scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(auto: &mut DynamicScale, seconds: f32, cost_at_full: f32, vsync: f32) {
        let mut t = 0.0;
        while t < seconds {
            // Frame cost grows with the pixels drawn; vsync caps the rate.
            let s = auto.scale();
            let dt = (cost_at_full * s * s).max(vsync);
            auto.update(dt);
            t += dt;
        }
    }

    #[test]
    fn steps_down_when_heavy_and_back_up_when_light() {
        let mut auto = DynamicScale::new(60.0);
        let vsync = 1.0 / 60.0;
        // Heavy: 40 ms a frame at full scale holds 60 fps only at 0.6 or less.
        run(&mut auto, 6.0, 0.040, vsync);
        let heavy = auto.scale();
        assert!((0.5..=0.651).contains(&heavy), "{heavy}");
        // It settles: no more than one step of bouncing.
        let mut seen = vec![];
        for _ in 0..10 {
            run(&mut auto, 1.0, 0.040, vsync);
            seen.push(auto.scale());
        }
        let (lo, hi) = seen.iter().fold((1.0f32, 0.0f32), |(a, b), &s| (a.min(s), b.max(s)));
        assert!(hi - lo <= DynamicScale::STEP + 1e-4, "{seen:?}");
        // Staying heavy, it tries a step up less and less often: few
        // changes (each remakes render targets: a hitch) over a minute.
        let mut changes = 0;
        let mut last = auto.scale();
        for _ in 0..600 {
            run(&mut auto, 0.1, 0.040, vsync);
            if auto.scale() != last {
                changes += 1;
                last = auto.scale();
            }
        }
        assert!(changes <= 6, "{changes} changes in a minute");
        // Light again: back to full within a minute.
        run(&mut auto, 60.0, 0.008, vsync);
        assert_eq!(auto.scale(), 1.0);
        // Steps stay on the grid.
        let k = auto.scale() / DynamicScale::STEP;
        assert!((k - k.round()).abs() < 1e-4);
    }

    #[test]
    fn stays_within_limits() {
        let mut auto = DynamicScale::new(60.0);
        run(&mut auto, 10.0, 1.0, 1.0 / 60.0);
        assert_eq!(auto.scale(), 0.5);
        let mut auto = DynamicScale { max: 0.9, ..DynamicScale::new(30.0) };
        run(&mut auto, 30.0, 0.001, 1.0 / 30.0);
        assert!((auto.scale() - 0.9).abs() < 1e-4);
    }
}
