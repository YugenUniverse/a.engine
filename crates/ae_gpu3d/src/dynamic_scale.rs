//! Dynamic resolution: pick [`Gpu3D::render_scale`] from frame times so a
//! scene holds its frame rate where it gets heavy (close to glyph-covered
//! walls, a crowd, a big fire) and looks its sharpest elsewhere.
//!
//! Detail that is cheap to lose goes first, and comes back last:
//! - the game's sprite detail ([`DynamicScale::detail`]: the share of a
//!   [`SpriteBudget`](crate::SpriteBudget) to spend), for games that set
//!   [`DynamicScale::detail_min`] below 1: fewer far blades and specks,
//!   where nobody is looking. Only while it pays: a step that saves no
//!   time (sprites that cost pixels, not count) is taken back, and detail
//!   is left alone for a while;
//! - then the painted ground under the grass strokes, at a lower
//!   resolution ([`Gpu3D::painted_scale`]);
//! - then the whole picture's resolution, which blurs everything.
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
    /// The lowest [`DynamicScale::detail`], reached in steps before
    /// anything else goes down (1, the default: no detail steps, for
    /// games that don't scale a budget by it).
    pub detail_min: f32,
    scale: f32,
    painted: f32,
    detail: f32,
    /// The smoothed frame time before the last detail step down and the
    /// clock then (to see whether it paid), and the clock before which
    /// detail isn't tried.
    detail_before: Option<(f32, f32)>,
    detail_retry: f32,
    clock: f32,
    /// Smoothed frame time.
    avg: f32,
    /// The last frame times (a ring) and how many are in: a detail step
    /// is judged by their plain mean, without the smoothing's lag.
    recent: [f32; 8],
    recent_n: usize,
    /// Seconds since the scale last changed.
    since: f32,
    /// Seconds of room needed before stepping up again (longer right
    /// after a step down, so it doesn't bounce).
    wait: f32,
    /// Wait after a step down; doubles each time a step up fails at once
    /// (the scene can't afford it there), so a steady heavy view settles
    /// instead of hitching every few seconds.
    backoff: f32,
    /// What the last change raised, if it was a step up.
    last_up: Option<Stage>,
    /// A picture scale that just failed to hold, and the clock then: room
    /// below it goes to the detail first, for a while.
    ceiling: Option<(f32, f32)>,
}

/// What a step changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Detail,
    Painted,
    Picture,
}

impl DynamicScale {
    /// How much the scale changes in one step.
    pub const STEP: f32 = 0.05;
    /// How much the detail changes in one step.
    pub const DETAIL_STEP: f32 = 0.125;
    /// A detail step pays when it saves this share of the target frame.
    const PAYS: f32 = 0.02;
    /// Seconds detail is left alone after a step that didn't pay.
    const DETAIL_RETRY: f32 = 30.0;
    /// Seconds a picture scale that failed to hold caps the picture.
    const CEILING: f32 = 60.0;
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
            detail_min: 1.0,
            scale: 0.75,
            painted: 1.0,
            detail: 1.0,
            detail_before: None,
            detail_retry: 0.0,
            clock: 0.0,
            avg: target,
            recent: [0.0; 8],
            recent_n: 0,
            since: 0.0,
            wait: 1.5,
            backoff: 4.0,
            last_up: None,
            ceiling: None,
        }
    }

    /// With sprite detail steps down to `min` (see [`DynamicScale::detail`]).
    pub fn with_detail_min(self, min: f32) -> Self {
        Self { detail_min: min, ..self }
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

    /// The share of its sprite budget the game should spend now (1 = all;
    /// down to [`DynamicScale::detail_min`]): multiply the budget's total
    /// by it.
    pub fn detail(&self) -> f32 {
        self.detail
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
        self.recent[self.recent_n % 8] = dt;
        self.recent_n += 1;
        let last = &self.recent[..self.recent_n.min(8)];
        let mean = last.iter().sum::<f32>() / last.len() as f32;
        let spread = last.iter().fold(0.0f32, |m, t| m.max(*t)) - last.iter().fold(f32::MAX, |m, t| m.min(*t));
        // Frames steady enough to tell what a step did (not mid-change).
        let steady = self.recent_n >= 8 && spread < mean * 0.1;
        self.since += dt;
        self.clock += dt;
        let snap = |s: f32| (s / Self::STEP).round() * Self::STEP;
        let painted_min = self.painted_min.clamp(0.1, 1.0);
        let detail_min = self.detail_min.clamp(0.05, 1.0);
        if self.detail < detail_min {
            self.detail = detail_min;
        }
        let detail_on = self.clock >= self.detail_retry;
        let can_drop = self.scale > self.min || self.painted > painted_min || (detail_on && self.detail > detail_min);
        let can_raise = self.scale < self.max || self.painted < 1.0 || self.detail < 1.0;
        if self.avg > self.target * Self::SLOW && self.since > 0.25 && can_drop {
            // Too slow: a step down, then give it a moment to show. A step
            // up that failed at once is taken back itself (and backs off).
            let failed_up = self.last_up.filter(|_| self.since < 3.0);
            if failed_up.is_some() {
                self.backoff = (self.backoff * 2.0).min(30.0);
            }
            // Did the last detail step save time? If not, take that step
            // back (it costs nothing; the ones before it paid) and leave
            // the detail alone for a while.
            // (Judged only right after it: later, the scene has changed.)
            if let Some((before, at)) = self.detail_before.take()
                && self.clock - at < 2.0
                && mean > before - self.target * Self::PAYS
            {
                self.detail = (self.detail + Self::DETAIL_STEP).min(1.0);
                self.detail_retry = self.clock + Self::DETAIL_RETRY;
            }
            match failed_up {
                Some(Stage::Picture) => {
                    self.ceiling = Some((self.scale, self.clock));
                    self.scale = snap(self.scale - Self::STEP).max(self.min);
                }
                Some(Stage::Painted) => self.painted = painted_min,
                Some(Stage::Detail) => self.detail = (self.detail - Self::DETAIL_STEP).max(detail_min),
                // Otherwise the cheapest first: the detail, the painted
                // ground, then the picture.
                None if self.clock >= self.detail_retry && self.detail > detail_min => {
                    self.detail_before = steady.then_some((mean, self.clock));
                    self.detail = (self.detail - Self::DETAIL_STEP).max(detail_min);
                }
                None if self.painted > painted_min => self.painted = painted_min,
                None => self.scale = snap(self.scale - Self::STEP).max(self.min),
            }
            self.since = 0.0;
            self.wait = self.backoff;
            self.last_up = None;
        } else if self.avg < self.target * Self::ROOM && self.since > self.wait && can_raise {
            // A step up that holds for a while: the scene got lighter, so
            // be quick to try again.
            // (A detail step that held says nothing of the picture's.)
            if matches!(self.last_up, Some(Stage::Picture | Stage::Painted)) {
                self.backoff = 4.0;
            }
            self.detail_before = None;
            // The whole picture first, then the painted ground, the
            // sprite detail last; but right under a picture scale that
            // just failed to hold, the room goes to the detail first (no
            // hitch, and the scene can't afford those pixels).
            let capped = self
                .ceiling
                .is_some_and(|(c, at)| self.clock - at < Self::CEILING && snap(self.scale + Self::STEP) >= c - 1e-4);
            let stage = if self.scale < self.max && !capped {
                Stage::Picture
            } else if self.painted < 1.0 && !capped {
                Stage::Painted
            } else if self.detail < 1.0 {
                Stage::Detail
            } else if self.painted < 1.0 {
                Stage::Painted
            } else {
                Stage::Picture
            };
            match stage {
                Stage::Picture => self.scale = snap(self.scale + Self::STEP).min(self.max),
                Stage::Painted => self.painted = 1.0,
                Stage::Detail => self.detail = (self.detail + Self::DETAIL_STEP).min(1.0),
            }
            self.since = 0.0;
            self.wait = 1.5;
            self.last_up = Some(stage);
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
    fn sprite_detail_goes_before_anything_else_and_comes_back_last() {
        let mut auto = DynamicScale { scale: 1.0, detail_min: 0.5, ..DynamicScale::new(60.0) };
        let vsync = 1.0 / 60.0;
        // Sprites cost 6 ms at full detail, the rest 13 ms: fewer sprites
        // are enough, so neither the ground nor the picture moves.
        let cost = |a: &DynamicScale| (0.013 * a.scale() * a.scale() + 0.006 * a.detail()).max(vsync);
        let mut t = 0.0;
        while t < 5.0 {
            let dt = cost(&auto);
            auto.update(dt);
            t += dt;
        }
        assert!(auto.detail() < 1.0, "{}", auto.detail());
        assert_eq!((auto.painted(), auto.scale()), (1.0, 1.0));
        // Much heavier: detail is at its floor, then the ground and the picture go.
        let heavy = |a: &DynamicScale| (0.034 * a.scale() * a.scale() + 0.006 * a.detail()).max(vsync);
        let mut t = 0.0;
        while t < 8.0 {
            let dt = heavy(&auto);
            auto.update(dt);
            t += dt;
        }
        assert!(auto.scale() < 1.0 && auto.painted() == 0.5 && auto.detail() == 0.5);
        // Light again. The heavy view had just found 70% too much (it
        // probed and fell back to 65%), so the detail, which costs no
        // hitch, comes back first; then the ground and the picture, to full.
        let mut order = vec![];
        let mut t = 0.0;
        while t < 90.0 {
            auto.update(vsync);
            t += vsync;
            let now = (auto.scale(), auto.painted(), auto.detail());
            if order.last() != Some(&now) {
                order.push(now);
            }
        }
        assert_eq!(order.last(), Some(&(1.0, 1.0, 1.0)));
        assert!(order.iter().all(|&(s, _, d)| s <= 0.7 || d == 1.0), "{order:?}");
        // Off by default: the detail stays whole.
        let mut off = DynamicScale::new(60.0);
        run(&mut off, 6.0, 0.040, vsync);
        assert_eq!(off.detail(), 1.0);
    }

    #[test]
    fn detail_that_saves_nothing_is_taken_back() {
        let mut auto = DynamicScale::new(60.0).with_detail_min(0.4);
        auto.scale = 1.0;
        let vsync = 1.0 / 60.0;
        // Sprites cost pixels here, not count: detail changes nothing.
        run(&mut auto, 8.0, 0.025, vsync);
        assert_eq!(auto.detail(), 1.0, "taken back");
        assert!(auto.scale() < 1.0, "the resolution went instead: {}", auto.scale());
        // And it isn't spent again at once.
        let mut lowest = 1.0f32;
        for _ in 0..100 {
            run(&mut auto, 0.1, 0.025, vsync);
            lowest = lowest.min(auto.detail());
        }
        assert_eq!(lowest, 1.0);
    }

    #[test]
    fn room_the_picture_cant_use_buys_the_detail_back() {
        let mut auto = DynamicScale::new(60.0).with_detail_min(0.5);
        let vsync = 1.0 / 60.0;
        // A heavy start (sprites a share of it): everything goes down.
        let heavy = |a: &DynamicScale| (0.05 * a.scale() * a.scale() + 0.01 * a.detail()).max(vsync);
        let mut t = 0.0;
        while t < 6.0 {
            let dt = heavy(&auto);
            auto.update(dt);
            t += dt;
        }
        assert_eq!(auto.detail(), 0.5);
        // Then a scene where 85% of the pixels fit with all the sprites
        // (15.9 ms + 2 ms of sprites) but 90% doesn't (17.8 + 2): the
        // detail comes back, the picture stays near 85%.
        let cost = |a: &DynamicScale| (0.022 * a.scale() * a.scale() + 0.002 * a.detail()).max(vsync);
        let mut t = 0.0;
        while t < 120.0 {
            let dt = cost(&auto);
            auto.update(dt);
            t += dt;
        }
        assert_eq!(auto.detail(), 1.0, "the sprites are back (at {})", auto.scale());
        assert!(auto.scale() >= 0.8, "{}", auto.scale());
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
