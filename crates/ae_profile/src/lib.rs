//! a.engine profiling: where a frame's time goes, on the CPU and the GPU,
//! and how much memory it holds.
//!
//! Mark the work to time with spans (they cost one atomic load while
//! profiling is off):
//!
//! ```
//! fn draw_world() {
//!     let _s = ae_profile::span("draw_world");
//!     // …
//! }
//! ae_profile::set_enabled(true);
//! ae_profile::frame(); // the app marks each frame (`ae_app` does)
//! draw_world();
//! ae_profile::frame();
//! let r = ae_profile::report(1);
//! assert_eq!(r.cpu[0].name, "draw_world");
//! ```
//!
//! - [`frame`] closes a frame and starts the next; the last
//!   [`HISTORY`] frames are kept ([`frames`], [`report`]).
//! - [`gpu`] adds a GPU pass's time to the frame it was drawn in (it
//!   arrives frames later: `ae_gpu3d`'s timer reads timestamps back
//!   without waiting).
//! - [`value`] keeps a number for the frame (blades drawn, draw calls).
//! - [`CountingAlloc`], installed as the program's allocator, counts the
//!   heap in use and the allocations each frame ([`memory`]).
//! - With the `tracy` feature, spans, frames and GPU times also go to
//!   [Tracy](https://github.com/wolfpld/tracy) while it is connected.
//!
//! `ae_app` turns it on with F3 (an overlay of the frame history) or
//! `AE_PROFILE=1`.

#![warn(missing_docs)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use web_time::Instant;

/// How many frames are kept.
pub const HISTORY: usize = 300;

static ENABLED: AtomicBool = AtomicBool::new(false);
static FRAME: AtomicU64 = AtomicU64::new(0);
static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::new()));

/// Profiling on or off (off: spans cost an atomic load and record nothing).
pub fn set_enabled(on: bool) {
    if on && !enabled() {
        let mut s = state();
        s.start = Instant::now();
        s.current = Frame::new(FRAME.load(Ordering::Relaxed));
        s.allocs_at = allocations();
        #[cfg(feature = "tracy")]
        let _ = tracy_client::Client::start();
    }
    ENABLED.store(on, Ordering::Relaxed);
}

/// Whether spans are being recorded.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The frame being recorded (counted whether or not profiling is on).
pub fn frame_index() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

fn state() -> MutexGuard<'static, State> {
    // (A panic while holding it leaves numbers, nothing to protect.)
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

// ----- spans --------------------------------------------------------------------------

/// A span of a thread's time, one row of a frame's timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpanTime {
    /// The span's name.
    pub name: &'static str,
    /// The thread (0: the first to record a span, usually the main one).
    pub thread: u32,
    /// How deep in other spans on its thread (0: none).
    pub depth: u8,
    /// Its start from the frame's start, and its length (milliseconds).
    pub start: f32,
    /// How long it ran (milliseconds).
    pub ms: f32,
    /// Allocations made while it ran (by any thread; counted with
    /// [`CountingAlloc`], else 0).
    pub allocs: u32,
}

thread_local! {
    static DEPTH: Cell<u8> = const { Cell::new(0) };
    static THREAD: u32 = {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        NEXT.fetch_add(1, Ordering::Relaxed)
    };
}

/// A span being timed: it ends when dropped.
#[must_use = "a span times until it's dropped: `let _s = span(..)`"]
pub struct Span {
    name: &'static str,
    start: Option<Instant>,
    allocs: u64,
    #[cfg(feature = "tracy")]
    _tracy: Option<tracy_client::Span>,
}

/// Starts timing `name` until the returned span is dropped.
pub fn span(name: &'static str) -> Span {
    if !enabled() {
        return Span {
            name,
            start: None,
            allocs: 0,
            #[cfg(feature = "tracy")]
            _tracy: None,
        };
    }
    DEPTH.with(|d| d.set(d.get().saturating_add(1)));
    Span {
        name,
        allocs: allocations(),
        start: Some(Instant::now()),
        #[cfg(feature = "tracy")]
        _tracy: tracy_client::Client::running().map(|c| c.span_alloc(Some(name), "", "", 0, 0)),
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let Some(start) = self.start else { return };
        let end = Instant::now();
        let allocs = allocations().saturating_sub(self.allocs).min(u32::MAX as u64) as u32;
        let depth = DEPTH.with(|d| {
            let n = d.get().saturating_sub(1);
            d.set(n);
            n
        });
        let thread = THREAD.with(|t| *t);
        let mut s = state();
        // (A span begun in the frame before starts before this one.)
        let from = match start.checked_duration_since(s.start) {
            Some(d) => d.as_secs_f32() * 1000.0,
            None => -(s.start - start).as_secs_f32() * 1000.0,
        };
        let ms = (end - start).as_secs_f32() * 1000.0;
        let span = SpanTime { name: self.name, thread, depth, start: from, ms, allocs };
        s.current.spans.push(span);
    }
}

// ----- frames -------------------------------------------------------------------------

/// One frame as recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// Counts frames from the start.
    pub index: u64,
    /// From this frame's mark to the next (milliseconds).
    pub ms: f32,
    /// The spans that ended in it, in the order they ended.
    pub spans: Vec<SpanTime>,
    /// GPU passes drawn in it and their times (milliseconds), in order.
    pub gpu: Vec<(&'static str, f32)>,
    /// Numbers kept for it ([`value`]).
    pub values: Vec<(&'static str, f64)>,
    /// Allocations made in it, and the heap in use at its end (with
    /// [`CountingAlloc`] installed).
    pub allocs: u64,
    /// Bytes of heap in use at the frame's end.
    pub heap: usize,
}

impl Frame {
    fn new(index: u64) -> Self {
        Self { index, ms: 0.0, spans: Vec::new(), gpu: Vec::new(), values: Vec::new(), allocs: 0, heap: 0 }
    }

    /// The GPU's time for the frame: its passes added up (None: not timed).
    pub fn gpu_ms(&self) -> Option<f32> {
        (!self.gpu.is_empty()).then(|| self.gpu.iter().map(|g| g.1).sum())
    }
}

struct State {
    start: Instant,
    current: Frame,
    history: VecDeque<Frame>,
    allocs_at: u64,
    #[cfg(feature = "tracy")]
    plots: std::collections::HashMap<&'static str, tracy_client::PlotName>,
}

impl State {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            current: Frame::new(0),
            history: VecDeque::new(),
            allocs_at: 0,
            #[cfg(feature = "tracy")]
            plots: Default::default(),
        }
    }

    #[cfg(feature = "tracy")]
    fn plot(&mut self, name: &'static str, v: f64) {
        if let Some(c) = tracy_client::Client::running() {
            let p = *self.plots.entry(name).or_insert_with(|| tracy_client::PlotName::new_leak(name.to_string()));
            c.plot(p, v);
        }
    }
}

/// Ends the frame being recorded and starts the next (the app calls it
/// once a frame, at the frame's start).
pub fn frame() {
    let next = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
    if !enabled() {
        return;
    }
    #[cfg(feature = "tracy")]
    if let Some(c) = tracy_client::Client::running() {
        c.frame_mark();
    }
    let now = Instant::now();
    let allocs = allocations();
    let mut s = state();
    let mut done = std::mem::replace(&mut s.current, Frame::new(next));
    done.ms = (now - s.start).as_secs_f32() * 1000.0;
    done.allocs = allocs.saturating_sub(s.allocs_at);
    done.heap = LIVE.load(Ordering::Relaxed);
    s.allocs_at = allocs;
    s.start = now;
    // (A GPU time can come before its frame is done: kept on it.)
    if s.history.len() == HISTORY {
        s.history.pop_front();
    }
    s.history.push_back(done);
}

/// A GPU pass of frame `frame` took `ms` (it may arrive frames later).
pub fn gpu(frame: u64, name: &'static str, ms: f32) {
    if !enabled() {
        return;
    }
    let mut s = state();
    #[cfg(feature = "tracy")]
    s.plot(name, ms as f64);
    if s.current.index == frame {
        s.current.gpu.push((name, ms));
    } else if let Some(f) = s.history.iter_mut().rev().find(|f| f.index == frame) {
        f.gpu.push((name, ms));
    }
}

/// Keeps a number for this frame (the last given for a name counts).
pub fn value(name: &'static str, v: f64) {
    if !enabled() {
        return;
    }
    let mut s = state();
    #[cfg(feature = "tracy")]
    s.plot(name, v);
    let values = &mut s.current.values;
    match values.iter_mut().find(|x| x.0 == name) {
        Some(x) => x.1 = v,
        None => values.push((name, v)),
    }
}

/// The last `n` frames recorded, oldest first.
pub fn frames(n: usize) -> Vec<Frame> {
    let s = state();
    s.history.iter().skip(s.history.len().saturating_sub(n)).cloned().collect()
}

/// Calls `f` with the frames kept, oldest first, without copying them.
/// (Starting or ending a span inside `f` waits forever: the history is
/// locked.)
pub fn with_frames<R>(f: impl FnOnce(&[Frame]) -> R) -> R {
    let mut s = state();
    f(s.history.make_contiguous())
}

/// Forgets the frames recorded (a new measurement).
pub fn clear() {
    let mut s = state();
    s.history.clear();
    s.current.spans.clear();
    s.current.gpu.clear();
}

// ----- reports ------------------------------------------------------------------------

/// Frame times summed up: the average and the slow end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// Frames summed.
    pub count: usize,
    /// The average (milliseconds).
    pub avg: f32,
    /// The median: half the frames took longer.
    pub p50: f32,
    /// One frame in twenty took longer.
    pub p95: f32,
    /// One frame in a hundred took longer.
    pub p99: f32,
    /// The slowest.
    pub max: f32,
}

impl FrameStats {
    /// From frame times (any unit; NaNs left out).
    pub fn from_times(times: &[f32]) -> Self {
        let mut t: Vec<f32> = times.iter().copied().filter(|x| !x.is_nan()).collect();
        if t.is_empty() {
            return Self::default();
        }
        t.sort_by(f32::total_cmp);
        let at = |q: f32| t[((t.len() - 1) as f32 * q).round() as usize];
        Self {
            count: t.len(),
            avg: t.iter().sum::<f32>() / t.len() as f32,
            p50: at(0.5),
            p95: at(0.95),
            p99: at(0.99),
            max: t[t.len() - 1],
        }
    }
}

impl std::fmt::Display for FrameStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "avg {:.2} · p50 {:.2} · p95 {:.2} · p99 {:.2} · max {:.2} ({} frames)",
            self.avg, self.p50, self.p95, self.p99, self.max, self.count
        )
    }
}

/// A span's or pass's time over some frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stat {
    /// The span's or pass's name.
    pub name: &'static str,
    /// How deep it usually sits (CPU spans).
    pub depth: u8,
    /// Milliseconds a frame, on average and at most.
    pub ms: f32,
    /// At most in one frame (milliseconds).
    pub max: f32,
    /// Times a frame it ran, on average.
    pub calls: f32,
    /// Allocations a frame while it ran, on average (CPU spans).
    pub allocs: f32,
}

/// The last frames summed up ([`report`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The frames' wall times.
    pub frame: FrameStats,
    /// The GPU's time a frame, over the frames it was timed in.
    pub gpu: Option<FrameStats>,
    /// CPU spans, the costliest first.
    pub cpu: Vec<Stat>,
    /// GPU passes, in the order drawn.
    pub passes: Vec<Stat>,
    /// Allocations a frame, on average, and the heap at the end.
    pub allocs: f32,
    /// Each value ([`value`]) averaged over the frames that kept it.
    pub values: Vec<(&'static str, f64)>,
    /// Bytes of heap in use at the last frame's end.
    pub heap: usize,
}

impl Report {
    /// The GPU's time and its passes as text, for benchmarks
    /// (`GPU avg … · p99 … | shadows 0.6 · sprites 4.4 …`); empty when no
    /// frame was timed.
    pub fn gpu_line(&self) -> String {
        let Some(gpu) = self.gpu else { return String::new() };
        let passes: Vec<String> = self.passes.iter().map(|p| format!("{} {:.2}", p.name, p.ms)).collect();
        format!("GPU {gpu}\n  passes (ms): {}", passes.join(" · "))
    }
}

/// The last `n` frames summed up.
pub fn report(n: usize) -> Report {
    let frames = frames(n);
    report_of(&frames)
}

/// Frames summed up (from [`frames`]).
pub fn report_of(frames: &[Frame]) -> Report {
    if frames.is_empty() {
        return Report::default();
    }
    let n = frames.len() as f32;
    // (A name, its depth, its time and its allocations.)
    type Entry = (&'static str, u8, f32, u32);
    // Averaged over the frames `n`.
    let gather = |of: &dyn Fn(&Frame) -> Vec<Entry>, n: f32| {
        let mut stats: Vec<Stat> = Vec::new();
        for f in frames {
            let mut this: Vec<(usize, f32)> = Vec::new();
            for (name, depth, ms, allocs) in of(f) {
                let i = match stats.iter().position(|s| s.name == name) {
                    Some(i) => i,
                    None => {
                        stats.push(Stat { name, depth, ms: 0.0, max: 0.0, calls: 0.0, allocs: 0.0 });
                        stats.len() - 1
                    }
                };
                stats[i].calls += 1.0;
                stats[i].allocs += allocs as f32;
                match this.iter_mut().find(|t| t.0 == i) {
                    Some(t) => t.1 += ms,
                    None => this.push((i, ms)),
                }
            }
            for (i, ms) in this {
                stats[i].ms += ms;
                stats[i].max = stats[i].max.max(ms);
            }
        }
        for s in &mut stats {
            s.ms /= n;
            s.calls /= n;
            s.allocs /= n;
        }
        stats
    };
    let mut cpu = gather(&|f| f.spans.iter().map(|s| (s.name, s.depth, s.ms, s.allocs)).collect(), n);
    cpu.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    // GPU passes over the frames that were timed (a frame may not be: its
    // readback was busy, or profiling just began).
    let timed = frames.iter().filter(|f| !f.gpu.is_empty()).count().max(1) as f32;
    let mut passes = gather(&|f| f.gpu.iter().map(|g| (g.0, 0, g.1, 0)).collect(), timed);
    // In the order drawn: by where each usually sits in its frame (a
    // frame may miss some).
    let place = |name: &str| {
        let at: Vec<usize> = frames.iter().filter_map(|f| f.gpu.iter().position(|g| g.0 == name)).collect();
        at.iter().sum::<usize>() as f32 / at.len().max(1) as f32
    };
    passes.sort_by(|a, b| place(a.name).total_cmp(&place(b.name)));
    let gpu: Vec<f32> = frames.iter().filter_map(Frame::gpu_ms).collect();
    Report {
        frame: FrameStats::from_times(&frames.iter().map(|f| f.ms).collect::<Vec<_>>()),
        gpu: (!gpu.is_empty()).then(|| FrameStats::from_times(&gpu)),
        cpu,
        passes,
        allocs: frames.iter().map(|f| f.allocs as f32).sum::<f32>() / n,
        values: {
            let mut sums: Vec<(&'static str, f64, u32)> = Vec::new();
            for (name, v) in frames.iter().flat_map(|f| &f.values) {
                match sums.iter_mut().find(|s| s.0 == *name) {
                    Some(s) => (s.1, s.2) = (s.1 + v, s.2 + 1),
                    None => sums.push((name, *v, 1)),
                }
            }
            sums.into_iter().map(|(name, sum, n)| (name, sum / n as f64)).collect()
        },
        heap: frames.last().map_or(0, |f| f.heap),
    }
}

// ----- memory -------------------------------------------------------------------------

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static ALLOCS: AtomicU64 = AtomicU64::new(0);

/// The system allocator, counting: install it to see the heap in the
/// profiler.
///
/// ```ignore
/// ae_profile::count_heap!(); // or aengine::profile::count_heap!();
/// ```
pub struct CountingAlloc;

fn grew(by: usize) {
    let now = LIVE.fetch_add(by, Ordering::Relaxed) + by;
    PEAK.fetch_max(now, Ordering::Relaxed);
}

// SAFETY: every call is passed to the system allocator as it came; the
// counting around it only touches atomics (it never allocates).
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            grew(layout.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            grew(layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            if new_size >= layout.size() {
                grew(new_size - layout.size());
            } else {
                LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        p
    }
}

/// Makes [`CountingAlloc`] the program's allocator (once, in the
/// program's main file): `ae_profile::count_heap!();`
#[macro_export]
macro_rules! count_heap {
    () => {
        #[global_allocator]
        static AE_PROFILE_HEAP: $crate::CountingAlloc = $crate::CountingAlloc;
    };
}

fn allocations() -> u64 {
    ALLOCS.load(Ordering::Relaxed)
}

/// The heap as [`CountingAlloc`] counts it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// Bytes in use now, and the most ever.
    pub live: usize,
    /// The most bytes ever in use at once.
    pub peak: usize,
    /// Allocations since the start.
    pub allocs: u64,
}

/// The heap (None: [`CountingAlloc`] isn't the program's allocator).
pub fn memory() -> Option<Memory> {
    let allocs = allocations();
    (allocs > 0).then(|| Memory { live: LIVE.load(Ordering::Relaxed), peak: PEAK.load(Ordering::Relaxed), allocs })
}

/// Bytes as a short text (`12.4 MB`).
pub fn bytes(n: usize) -> String {
    let n = n as f64;
    if n >= 1e9 {
        format!("{:.2} GB", n / 1e9)
    } else if n >= 1e6 {
        format!("{:.1} MB", n / 1e6)
    } else if n >= 1e3 {
        format!("{:.1} KB", n / 1e3)
    } else {
        format!("{n} B")
    }
}

#[cfg(test)]
mod tests;
