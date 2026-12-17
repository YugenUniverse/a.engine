//! Behavior trees over a context `C` (the creature's view of the world and
//! what it can do).

/// How a node did this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Done, and it worked.
    Success,
    /// Done, and it didn't.
    Failure,
    /// Not done yet: ticked again next time.
    Running,
}

type Cond<C> = Box<dyn Fn(&C) -> bool + Send + Sync>;
type Act<C> = Box<dyn FnMut(&mut C, f32) -> Status + Send + Sync>;

/// A behavior tree node (build with the functions on it: [`Bt::select`],
/// [`Bt::sequence`], [`Bt::check`], [`Bt::act`], [`Bt::wait`], `!node`, ...).
pub enum Bt<C> {
    /// The first child that doesn't fail, checked from the top each tick:
    /// a higher priority that becomes possible interrupts a running lower
    /// one (which is reset).
    Select(Vec<Bt<C>>),
    /// Each child in turn while they succeed; a running child is carried
    /// on with next tick.
    Sequence(Vec<Bt<C>>),
    /// Success if the condition holds, else failure.
    Check(Cond<C>),
    /// Runs over ticks (with the time step).
    Act(Act<C>),
    /// Running for this many seconds, then success.
    Wait(f32),
    /// Success and failure swapped.
    Not(Box<Bt<C>>),
    /// Always success (when done): try something, whatever comes of it.
    Try(Box<Bt<C>>),
    /// Run the child again and again (running) until it fails.
    UntilFail(Box<Bt<C>>),
}

impl<C> Bt<C> {
    /// A [`Bt::Select`] of `children`.
    pub fn select(children: impl IntoIterator<Item = Bt<C>>) -> Self {
        Bt::Select(children.into_iter().collect())
    }

    /// A [`Bt::Sequence`] of `children`.
    pub fn sequence(children: impl IntoIterator<Item = Bt<C>>) -> Self {
        Bt::Sequence(children.into_iter().collect())
    }

    /// A [`Bt::Check`]: success while `f` holds.
    pub fn check(f: impl Fn(&C) -> bool + Send + Sync + 'static) -> Self {
        Bt::Check(Box::new(f))
    }

    /// A [`Bt::Act`]: `f` gets the context and the time step, and says how it went.
    pub fn act(f: impl FnMut(&mut C, f32) -> Status + Send + Sync + 'static) -> Self {
        Bt::Act(Box::new(f))
    }

    /// An action done in one tick.
    pub fn run(mut f: impl FnMut(&mut C) + Send + Sync + 'static) -> Self {
        Bt::act(move |c, _| {
            f(c);
            Status::Success
        })
    }

    /// A [`Bt::Wait`] of `seconds`.
    pub fn wait(seconds: f32) -> Self {
        Bt::Wait(seconds)
    }

    /// This node, never failing ([`Bt::Try`]).
    pub fn try_it(self) -> Self {
        Bt::Try(Box::new(self))
    }

    /// This node, repeated until it fails ([`Bt::UntilFail`]).
    pub fn until_fail(self) -> Self {
        Bt::UntilFail(Box::new(self))
    }
}

/// `!node`: success and failure swapped.
impl<C> std::ops::Not for Bt<C> {
    type Output = Self;

    fn not(self) -> Self {
        Bt::Not(Box::new(self))
    }
}

/// Per node, what it remembers between ticks.
#[derive(Clone, Copy, Debug, Default)]
struct Memo {
    /// Sequence: the running child; select: the child that ran last.
    child: usize,
    /// Wait: time spent.
    time: f32,
    running: bool,
}

/// A tree and its memory: tick it with the context each update.
///
/// ```
/// use ae_ai::{BehaviorTree, Bt, Status};
/// struct Guard { sees_thief: bool, steps: u32, shouts: u32 }
/// let mut tree = BehaviorTree::new(Bt::select([
///     Bt::sequence([Bt::check(|g: &Guard| g.sees_thief), Bt::run(|g: &mut Guard| g.shouts += 1)]),
///     Bt::sequence([Bt::run(|g: &mut Guard| g.steps += 1), Bt::wait(1.0)]),
/// ]));
/// let mut g = Guard { sees_thief: false, steps: 0, shouts: 0 };
/// assert_eq!(tree.tick(&mut g, 0.5), Status::Running); // walking, then waiting
/// g.sees_thief = true;
/// tree.tick(&mut g, 0.5); // the patrol is interrupted
/// assert_eq!((g.steps, g.shouts), (1, 1));
/// ```
pub struct BehaviorTree<C> {
    root: Bt<C>,
    memo: Vec<Memo>,
}

impl<C> BehaviorTree<C> {
    /// A tree from its root node.
    pub fn new(root: Bt<C>) -> Self {
        let n = count(&root);
        Self { root, memo: vec![Memo::default(); n] }
    }

    /// Runs the tree once with the time step `dt`, saying how the root went.
    pub fn tick(&mut self, ctx: &mut C, dt: f32) -> Status {
        tick(&mut self.root, &mut self.memo, 0, ctx, dt)
    }

    /// Forget every running node (start over).
    pub fn reset(&mut self) {
        self.memo.fill(Memo::default());
    }
}

/// Nodes in the subtree (each node's memo index is its preorder number).
fn count<C>(n: &Bt<C>) -> usize {
    1 + match n {
        Bt::Select(c) | Bt::Sequence(c) => c.iter().map(count).sum(),
        Bt::Not(c) | Bt::Try(c) | Bt::UntilFail(c) => count(c),
        _ => 0,
    }
}

/// Clear the memory of the subtree at `at` (`len` nodes).
fn reset(memo: &mut [Memo], at: usize, len: usize) {
    memo[at..at + len].fill(Memo::default());
}

fn tick<C>(node: &mut Bt<C>, memo: &mut [Memo], at: usize, ctx: &mut C, dt: f32) -> Status {
    match node {
        Bt::Check(f) => {
            if f(ctx) {
                Status::Success
            } else {
                Status::Failure
            }
        }
        Bt::Act(f) => f(ctx, dt),
        Bt::Wait(secs) => {
            memo[at].time += dt;
            if memo[at].time >= *secs {
                memo[at].time = 0.0;
                Status::Success
            } else {
                Status::Running
            }
        }
        Bt::Not(c) => match tick(c, memo, at + 1, ctx, dt) {
            Status::Success => Status::Failure,
            Status::Failure => Status::Success,
            Status::Running => Status::Running,
        },
        Bt::Try(c) => match tick(c, memo, at + 1, ctx, dt) {
            Status::Running => Status::Running,
            _ => Status::Success,
        },
        Bt::UntilFail(c) => match tick(c, memo, at + 1, ctx, dt) {
            Status::Failure => Status::Success,
            _ => Status::Running,
        },
        Bt::Select(children) => {
            let mut out = Status::Failure;
            let mut start = at + 1;
            let last = memo[at].child;
            let was_running = memo[at].running;
            for (i, c) in children.iter_mut().enumerate() {
                let len = count(c);
                let s = tick(c, memo, start, ctx, dt);
                if s != Status::Failure {
                    // A different child than the one left running takes
                    // over: the old one starts over when it next runs.
                    if was_running && i != last {
                        let mut old = at + 1;
                        for c in children.iter().take(last) {
                            old += count(c);
                        }
                        let old_len = children.get(last).map_or(0, count);
                        if old_len > 0 {
                            reset(memo, old, old_len);
                        }
                    }
                    memo[at].child = i;
                    out = s;
                    break;
                }
                start += len;
            }
            memo[at].running = out == Status::Running;
            out
        }
        Bt::Sequence(children) => {
            let from = if memo[at].running { memo[at].child } else { 0 };
            let mut start = at + 1;
            for c in children.iter().take(from) {
                start += count(c);
            }
            let mut out = Status::Success;
            for (i, c) in children.iter_mut().enumerate().skip(from) {
                let len = count(c);
                let s = tick(c, memo, start, ctx, dt);
                if s != Status::Success {
                    memo[at].child = i;
                    out = s;
                    break;
                }
                start += len;
            }
            memo[at].running = out == Status::Running;
            if out != Status::Running {
                memo[at].child = 0;
            }
            out
        }
    }
}
