//! Utility scoring: pick the action that scores best right now.

/// A response curve from a measure (a distance, a time, health) to a score
/// in 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// 0 at `from`, 1 at `to` (either way round), straight between.
    Linear {
        /// Where it is 0.
        from: f32,
        /// Where it is 1.
        to: f32,
    },
    /// The same, eased at both ends (smoothstep).
    Smooth {
        /// Where it is 0.
        from: f32,
        /// Where it is 1.
        to: f32,
    },
    /// 1 from `at` on (or below it, if `below`).
    Step {
        /// Where it steps.
        at: f32,
        /// 1 below `at` instead of from it on.
        below: bool,
    },
    /// Always this.
    Constant(f32),
}

impl Curve {
    /// A [`Curve::Linear`].
    pub fn linear(from: f32, to: f32) -> Self {
        Curve::Linear { from, to }
    }

    /// A [`Curve::Smooth`].
    pub fn smooth(from: f32, to: f32) -> Self {
        Curve::Smooth { from, to }
    }

    /// 1 when `x >= at`.
    pub fn above(at: f32) -> Self {
        Curve::Step { at, below: false }
    }

    /// 1 when `x < at`.
    pub fn below(at: f32) -> Self {
        Curve::Step { at, below: true }
    }

    /// The curve's value at `x` (0..=1).
    pub fn eval(self, x: f32) -> f32 {
        let ramp = |from: f32, to: f32| {
            if (to - from).abs() < 1e-9 {
                if x >= to { 1.0 } else { 0.0 }
            } else {
                ((x - from) / (to - from)).clamp(0.0, 1.0)
            }
        };
        match self {
            Curve::Linear { from, to } => ramp(from, to),
            Curve::Smooth { from, to } => {
                let t = ramp(from, to);
                t * t * (3.0 - 2.0 * t)
            }
            Curve::Step { at, below } => {
                if (x < at) == below {
                    1.0
                } else {
                    0.0
                }
            }
            Curve::Constant(c) => c,
        }
    }
}

/// One thing an action weighs (a score in 0..=1 from the situation).
pub type Consider<C> = Box<dyn Fn(&C) -> f32 + Send + Sync>;

/// A consideration from a closure, for [`Utility::option`].
pub fn consider<C>(f: impl Fn(&C) -> f32 + Send + Sync + 'static) -> Consider<C> {
    Box::new(f)
}

struct Choice<C, A> {
    action: A,
    weight: f32,
    considerations: Vec<Consider<C>>,
}

/// A list of actions, each scored by multiplying its considerations (any
/// one at 0 rules it out) and its weight. [`Utility::choose`] picks the
/// best; the current choice gets `momentum` added, so it changes only for
/// a clearly better one.
///
/// ```
/// use ae_ai::{Curve, Utility, consider};
/// struct Wolf { hunger: f32, prey_near: bool }
/// let mut u = Utility::new()
///     .option("hunt", 1.0, [
///         consider(|w: &Wolf| Curve::smooth(0.3, 0.9).eval(w.hunger)),
///         consider(|w: &Wolf| w.prey_near as u8 as f32),
///     ])
///     .option("rest", 0.4, []);
/// assert_eq!(u.choose(&Wolf { hunger: 0.8, prey_near: true }), Some(&"hunt"));
/// assert_eq!(u.choose(&Wolf { hunger: 0.8, prey_near: false }), Some(&"rest"));
/// ```
pub struct Utility<C, A> {
    choices: Vec<Choice<C, A>>,
    current: Option<usize>,
    /// Added to the current choice's score.
    pub momentum: f32,
    scores: Vec<f32>,
}

impl<C, A> Default for Utility<C, A> {
    fn default() -> Self {
        Self { choices: Vec::new(), current: None, momentum: 0.1, scores: Vec::new() }
    }
}

impl<C, A> Utility<C, A> {
    /// No choices yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an action: its weight and what it considers.
    pub fn option(mut self, action: A, weight: f32, considerations: impl IntoIterator<Item = Consider<C>>) -> Self {
        self.choices.push(Choice { action, weight, considerations: considerations.into_iter().collect() });
        self
    }

    /// Score every action for `ctx` and pick the best (`None`: nothing
    /// scores above 0).
    pub fn choose(&mut self, ctx: &C) -> Option<&A> {
        self.scores.clear();
        for (i, c) in self.choices.iter().enumerate() {
            let mut s = c.weight;
            for f in &c.considerations {
                s *= f(ctx).max(0.0);
                if s <= 0.0 {
                    break;
                }
            }
            if s > 0.0 && self.current == Some(i) {
                s += self.momentum;
            }
            self.scores.push(s);
        }
        let best =
            self.scores.iter().enumerate().filter(|(_, s)| **s > 0.0).max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i);
        self.current = best;
        best.map(|i| &self.choices[i].action)
    }

    /// The last choice.
    pub fn current(&self) -> Option<&A> {
        self.current.map(|i| &self.choices[i].action)
    }

    /// The last scores, in the order the actions were added (to show why).
    pub fn scores(&self) -> impl Iterator<Item = (&A, f32)> {
        self.choices.iter().map(|c| &c.action).zip(self.scores.iter().copied())
    }
}
