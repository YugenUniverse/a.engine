/// A finite state machine's bookkeeping: the state, the one before, how long
/// the state has held, and whether it was entered this tick.
///
/// ```
/// use ae_ai::Fsm;
/// #[derive(Clone, Copy, PartialEq, Debug)]
/// enum Rat { Sleep, Chase }
/// let mut m = Fsm::new(Rat::Sleep);
/// m.go(Rat::Chase);
/// assert!(m.entered() && m.previous() == Some(Rat::Sleep));
/// m.tick(0.5);
/// assert!(!m.entered() && m.time() == 0.5);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Fsm<S> {
    state: S,
    previous: Option<S>,
    time: f32,
    entered: bool,
}

impl<S: Copy + PartialEq> Fsm<S> {
    /// Starts in `state` (entered, as if just switched to).
    pub fn new(state: S) -> Self {
        Self { state, previous: None, time: 0.0, entered: true }
    }

    /// The state now.
    pub fn state(&self) -> S {
        self.state
    }

    /// The state before this one.
    pub fn previous(&self) -> Option<S> {
        self.previous
    }

    /// Seconds in this state.
    pub fn time(&self) -> f32 {
        self.time
    }

    /// Entered since the last [`Fsm::tick`] (do the entering once).
    pub fn entered(&self) -> bool {
        self.entered
    }

    /// Whether the state now is `s`.
    pub fn is(&self, s: S) -> bool {
        self.state == s
    }

    /// Change state (staying in the same one changes nothing). Returns
    /// whether it changed.
    pub fn go(&mut self, s: S) -> bool {
        if s == self.state {
            return false;
        }
        self.previous = Some(self.state);
        self.state = s;
        self.time = 0.0;
        self.entered = true;
        true
    }

    /// Time passes (call once per update, after deciding).
    pub fn tick(&mut self, dt: f32) {
        self.time += dt;
        self.entered = false;
    }
}
