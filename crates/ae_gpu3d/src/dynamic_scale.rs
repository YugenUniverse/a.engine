//! Dynamic resolution: pick [`Gpu3D::render_scale`] from frame times so a
//! scene holds its frame rate where it gets heavy (close to glyph-covered
//! walls, a crowd, a big fire) and looks its sharpest elsewhere.
//!
//! Detail that is cheap to lose goes first: the painted ground under the
//! grass strokes drops to a lower resolution ([`Gpu3D::painted_scale`])
//! before the whole picture does, and comes back last.
//!
//! [`Gpu3D::render_scale`]: crate::Gpu3D::render_scale
//! [`Gpu3D::painted_scale`]: crate::Gpu3D::painted_scale

/// Steps [`Gpu3D::render_scale`](crate::Gpu3D::render_scale) down quickly
/// when frames run long and back up slowly when there is room again.
/// Scale moves in steps of [`DynamicScale::STEP`] so render targets are
/// remade only now and then.
///
/// ```
/// # use ae_gpu3d::DynamicScale;
/// let mut auto = DynamicScale::new(60.0);
/// // Each frame: feed the frame time, use the scale (or `auto.apply(&mut
/// // gpu3d)`, which also sets the painted ground's).
/// let scale = auto.update(1.0 / 40.0);
/// assert!(scale <= DynamicScale::new(60.0).scale());
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynamicScale {
    /// Frame time to hold (seconds).
    pub target: f32,
    /// The lowest render scale it goes to.
    pub min: f32,
    /// The highest render scale it goes to.
    pub max: f32,
    /// The lowest [`Gpu3D::painted_scale`](crate::Gpu3D::painted_scale),
    /// reached in one step before the render scale goes down (1: leave
    /// the painted ground alone).
    pub painted_min: f32,
    scale: f32,
    painted: f32,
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
    /// How much the scale changes in one step.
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
            painted_min: 0.5,
            scale: 0.75,
            painted: 1.0,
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

    /// The painted ground's scale to use now
    /// ([`Gpu3D::painted_scale`](crate::Gpu3D::painted_scale)).
    pub fn painted(&self) -> f32 {
        self.painted
    }

    /// Sets the renderer's render scale and painted scale (call after
    /// [`DynamicScale::update`]).
    pub fn apply(&self, g: &mut crate::Gpu3D) {
        g.render_scale = self.scale;
        g.painted_scale = self.painted;
    }

    /// Feed the last frame's duration (seconds); returns the scale to use.
    pub fn update(&mut self, dt: f32) -> f32 {
        let dt = dt.clamp(0.0, 0.5);
        // Limits changed since the last frame hold at once.
        let (min, max) = (self.min.min(self.max), self.max);
        if !(min..=max).contains(&self.scale) {
            self.scale = self.scale.clamp(min, max);
            self.since = 0.0;
        }
        self.avg += (dt - self.avg) * 0.15;
        self.since += dt;
        let snap = |s: f32| (s / Self::STEP).round() * Self::STEP;
        let painted_min = self.painted_min.clamp(0.1, 1.0);
        let can_drop = self.scale > self.min || self.painted > painted_min;
        let can_raise = self.scale < self.max || self.painted < 1.0;
        if self.avg > self.target * Self::SLOW && self.since > 0.25 && can_drop {
            // Too slow: a step down (the painted ground first), then give
            // it a moment to show.
            if self.tried_up && self.since < 3.0 {
                self.backoff = (self.backoff * 2.0).min(60.0);
            }
            if self.painted > painted_min {
                self.painted = painted_min;
            } else {
                self.scale = snap(self.scale - Self::STEP).max(self.min);
            }
            self.since = 0.0;
            self.wait = self.backoff;
            self.tried_up = false;
        } else if self.avg < self.target * Self::ROOM && self.since > self.wait && can_raise {
            // A step up that holds for a while: the scene got lighter, so
            // be quick to try again.
            if self.tried_up {
                self.backoff = 4.0;
            }
            // The whole picture first, the painted ground last.
            if self.scale < self.max {
                self.scale = snap(self.scale + Self::STEP).min(self.max);
            } else {
                self.painted = 1.0;
            }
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
    fn the_painted_ground_goes_first_and_comes_back_last() {
        let mut auto = DynamicScale { scale: 1.0, ..DynamicScale::new(60.0) };
        let vsync = 1.0 / 60.0;
        // A little too heavy, and the ground's step is enough.
        let mut t = 0.0;
        while t < 3.0 {
            let dt = if auto.painted() < 1.0 { vsync } else { 0.020 };
            auto.update(dt);
            t += dt;
        }
        assert_eq!((auto.painted(), auto.scale()), (0.5, 1.0));
        // Heavier: then the picture.
        run(&mut auto, 3.0, 0.040, vsync);
        assert!(auto.scale() < 1.0 && auto.painted() == 0.5);
        // Light again: the picture back to full, then the ground.
        let mut order = vec![];
        let mut t = 0.0;
        while t < 60.0 {
            auto.update(vsync);
            t += vsync;
            let now = (auto.scale(), auto.painted());
            if order.last() != Some(&now) {
                order.push(now);
            }
        }
        assert_eq!(order.last(), Some(&(1.0, 1.0)));
        assert!(order.iter().all(|&(s, p)| p == 0.5 || s == 1.0), "{order:?}");
        // Off: the ground stays at full.
        let mut off = DynamicScale { painted_min: 1.0, ..DynamicScale::new(60.0) };
        run(&mut off, 6.0, 0.040, vsync);
        assert_eq!(off.painted(), 1.0);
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

    #[test]
    fn limits_set_after_it_starts_hold_at_once() {
        // It starts at 0.75: a cap below that, or a floor above, holds from
        // the next frame, whatever the frame times.
        let mut capped = DynamicScale { max: 0.6, ..DynamicScale::new(60.0) };
        assert_eq!(capped.update(1.0 / 60.0), 0.6);
        let mut floored = DynamicScale { min: 0.9, ..DynamicScale::new(60.0) };
        assert_eq!(floored.update(1.0 / 60.0), 0.9);
        floored.max = 0.95;
        run(&mut floored, 10.0, 1.0, 1.0 / 60.0);
        assert_eq!(floored.scale(), 0.9);
    }
}
