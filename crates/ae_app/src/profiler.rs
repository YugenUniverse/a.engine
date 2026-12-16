//! The profiler overlay (F3): the last frames' CPU and GPU time against
//! the frame budget, the costliest spans and GPU passes, and the heap.

use ae_core::{BoxStyle, Grid, Rect, Rgba, pt};
use ae_profile::{Frame, Report};

/// Frames the span and pass averages cover.
const AVERAGE: usize = 30;
/// Frames between refreshes of the numbers (readable, not flickering).
const REFRESH: u64 = 10;
/// The overlay's size in cells (smaller grids get what fits).
const W: i32 = 48;
const GRAPH_ROWS: i32 = 4;
const SPANS: usize = 8;
const PASSES: usize = 10;

/// The time on the CPU a frame, its work without the wait for the next.
pub(crate) const CPU: &str = "cpu ms";

pub(crate) struct Overlay {
    pub shown: bool,
    /// The milliseconds a frame may take (1000 / the frame rate).
    budget: f32,
    report: Report,
    refreshed: u64,
}

impl Overlay {
    pub fn new(fps: u32) -> Self {
        Self { shown: false, budget: 1000.0 / fps.max(1) as f32, report: Report::default(), refreshed: 0 }
    }

    pub fn toggle(&mut self) {
        self.show(!self.shown);
    }

    pub fn show(&mut self, on: bool) {
        self.shown = on;
        // Profiling runs only while it's shown: otherwise it costs nothing.
        ae_profile::set_enabled(on);
        if on {
            ae_profile::clear();
            self.refreshed = 0;
        }
    }

    pub fn draw(&mut self, screen: &mut Grid) {
        let now = ae_profile::frame_index();
        let refresh = now >= self.refreshed + REFRESH || self.report.frame.count == 0;
        ae_profile::with_frames(|frames| {
            if refresh {
                self.report = ae_profile::report_of(&frames[frames.len().saturating_sub(AVERAGE)..]);
                self.refreshed = now;
            }
            draw(screen, frames, &self.report, self.budget);
        });
    }
}

const BG: Rgba = Rgba::new(8, 10, 14, 235);
const DIM: Rgba = Rgba::rgb(110, 118, 130);
const TEXT: Rgba = Rgba::rgb(220, 224, 230);
const GPU: Rgba = Rgba::rgb(90, 200, 255);

fn cpu_ms(f: &Frame) -> f32 {
    f.values.iter().find(|v| v.0 == CPU).map_or(f.ms, |v| v.1 as f32)
}

/// Green within the budget, yellow within twice it, red beyond.
fn heat(ms: f32, budget: f32) -> Rgba {
    if ms <= budget {
        Rgba::rgb(110, 220, 120)
    } else if ms <= budget * 2.0 {
        Rgba::rgb(240, 200, 80)
    } else {
        Rgba::rgb(255, 90, 80)
    }
}

fn draw(screen: &mut Grid, frames: &[Frame], r: &Report, budget: f32) {
    let spans = SPANS.min(r.cpu.len()).max(1) as i32;
    let passes = PASSES.min(r.passes.len()) as i32;
    // Border, the two headlines and graphs, the span header and spans,
    // the passes and their header, the heap.
    let heap = if ae_profile::memory().is_some() { 2 } else { 1 };
    let rows = 2 + 2 + 2 * GRAPH_ROWS + 1 + spans + passes + i32::from(passes > 0) + heap;
    let w = W.min(screen.width());
    let h = rows.min(screen.height());
    if w < 12 || h < 4 {
        return;
    }
    let area = Rect::new(screen.width() - w, 0, w, h);
    screen.fill(area, ae_core::Cell::new(' ', TEXT, BG));
    screen.frame(area, BoxStyle::Rounded, DIM, BG);
    let fps = if r.frame.avg > 0.0 { 1000.0 / r.frame.avg } else { 0.0 };
    screen.print(pt(area.x + 2, area.y), &format!(" profile · {fps:.0} fps · F3 "), TEXT, BG);
    let inner = Rect::new(area.x + 2, area.y + 1, w - 4, h - 2);
    let mut y = inner.y;
    let line = |screen: &mut Grid, y: &mut i32, text: &str, fg: Rgba| {
        if *y <= inner.bottom() {
            let text: String = text.chars().take(inner.w as usize).collect();
            screen.print(pt(inner.x, *y), &text, fg, BG);
        }
        *y += 1;
    };

    // CPU and GPU time: the average of the last frames, the slow end of
    // all kept, and a graph of each on the same scale (a column a frame,
    // the newest on the right).
    let shown = &frames[frames.len().saturating_sub(inner.w as usize)..];
    let top = shown.iter().map(|f| cpu_ms(f).max(f.gpu_ms().unwrap_or(0.0))).fold(budget * 2.0, f32::max);
    let recent = &frames[frames.len().saturating_sub(AVERAGE)..];
    let all_cpu: Vec<f32> = frames.iter().map(cpu_ms).collect();
    let all_gpu: Vec<f32> = frames.iter().filter_map(Frame::gpu_ms).collect();
    // (Its name, the recent times, all times, a frame's time.)
    type Row<'a> = (&'static str, Vec<f32>, &'a [f32], fn(&Frame) -> Option<f32>);
    let both: [Row; 2] = [
        ("CPU", recent.iter().map(cpu_ms).collect(), &all_cpu, |f| Some(cpu_ms(f))),
        ("GPU", recent.iter().filter_map(Frame::gpu_ms).collect(), &all_gpu, Frame::gpu_ms),
    ];
    for (name, recent, all, of) in both {
        let slow = ae_profile::FrameStats::from_times(all);
        if recent.is_empty() {
            line(screen, &mut y, &format!("{name}  — (no timestamps on this device)"), DIM);
        } else {
            let avg = recent.iter().sum::<f32>() / recent.len() as f32;
            let text = format!("{name} {avg:6.2} ms · p99 {:.1} · max {:.1}", slow.p99, slow.max);
            line(screen, &mut y, &text, if name == "GPU" { GPU } else { heat(avg, budget) });
        }
        if y + GRAPH_ROWS <= inner.bottom() + 1 {
            let colour = (name == "GPU").then_some(GPU);
            graph(screen, Rect::new(inner.x, y, inner.w, GRAPH_ROWS), shown, of, top, budget, colour);
            y += GRAPH_ROWS;
        }
    }

    line(screen, &mut y, &format!("{:<28}{:>8}{:>8}", "CPU spans", "ms", "max"), DIM);
    if r.cpu.is_empty() {
        line(screen, &mut y, " (none: ae_profile::span)", DIM);
    }
    for s in r.cpu.iter().take(SPANS) {
        let name = format!("{}{}", " ".repeat(1 + s.depth as usize), s.name);
        let name: String = name.chars().take(27).collect();
        line(screen, &mut y, &format!("{name:<28}{:>8.2}{:>8.2}", s.ms, s.max), TEXT);
    }
    if passes > 0 {
        line(screen, &mut y, &format!("{:<28}{:>8}{:>8}", "GPU passes", "ms", "max"), DIM);
        for p in r.passes.iter().take(PASSES) {
            let name: String = p.name.chars().take(26).collect();
            line(screen, &mut y, &format!(" {name:<27}{:>8.2}{:>8.2}", p.ms, p.max), GPU);
        }
    }
    match ae_profile::memory() {
        Some(m) => {
            let heap = format!("heap {} · peak {}", ae_profile::bytes(m.live), ae_profile::bytes(m.peak));
            line(screen, &mut y, &heap, DIM);
            line(screen, &mut y, &format!("{:.0} allocations a frame", r.allocs), DIM);
        }
        None => line(screen, &mut y, "heap not counted (ae_profile::count_heap!)", DIM),
    }
}

/// Bars of a time a frame up to `top` ms, over a dotted budget line;
/// coloured by the budget, or `colour`.
fn graph(
    screen: &mut Grid,
    r: Rect,
    frames: &[Frame],
    of: fn(&Frame) -> Option<f32>,
    top: f32,
    budget: f32,
    colour: Option<Rgba>,
) {
    const BARS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let eighths = (r.h * 8) as f32;
    let level = |ms: f32| ((ms / top) * eighths).round().clamp(0.0, eighths) as i32;
    let budget_row = r.bottom() - (level(budget) - 1).max(0) / 8;
    for x in 0..r.w {
        screen.put(pt(r.x + x, budget_row), '·', DIM, BG);
    }
    let x0 = r.right() + 1 - frames.len() as i32;
    for (i, f) in frames.iter().enumerate() {
        let Some(ms) = of(f) else { continue };
        let fg = colour.unwrap_or_else(|| heat(ms, budget));
        // (Never nothing: a frame that ran shows.)
        let mut n = level(ms).max(1);
        for row in (r.y..=r.bottom()).rev() {
            if n > 0 {
                screen.put(pt(x0 + i as i32, row), BARS[n.min(8) as usize], fg, BG);
            }
            n -= 8;
        }
    }
}

/// The last frames summed up as text, for the end of a run (`AE_PROFILE`).
pub(crate) fn summary(budget_fps: u32) -> String {
    let mut frames = ae_profile::frames(ae_profile::HISTORY);
    // The first second (loading, first uses) apart, when there's more.
    let warm = budget_fps.max(1) as usize;
    let first = frames.first().map_or(0, |f| f.index);
    if frames.len() >= 2 * warm && first <= warm as u64 {
        frames.retain(|f| f.index > first + warm as u64);
    }
    let r = ae_profile::report_of(&frames);
    let cpu = ae_profile::FrameStats::from_times(&frames.iter().map(cpu_ms).collect::<Vec<_>>());
    let mut out = format!(
        "a.engine profile: {} frames from frame {}, budget {:.1} ms\n",
        r.frame.count,
        frames.first().map_or(0, |f| f.index),
        1000.0 / budget_fps.max(1) as f32
    );
    out += &format!("  CPU   {cpu}\n  wall  {}\n", r.frame);
    if let Some(g) = r.gpu {
        out += &format!("  GPU   {g}\n");
    }
    for s in &r.cpu {
        out += &format!(
            "  {:<28}{:>8.3} ms  max {:>8.3}  ×{:<5.1} {:>6.0} allocs\n",
            format!("{}{}", "  ".repeat(s.depth as usize), s.name),
            s.ms,
            s.max,
            s.calls,
            s.allocs
        );
    }
    for (name, v) in r.values.iter().filter(|v| v.0 != CPU) {
        out += &format!("  {name:<28}{v:>10.1}\n");
    }
    for p in &r.passes {
        out += &format!("  gpu {:<24}{:>8.3} ms  max {:>8.3}\n", p.name, p.ms, p.max);
    }
    if let Some(m) = ae_profile::memory() {
        out += &format!(
            "  heap {} · peak {} · {:.0} allocs/frame\n",
            ae_profile::bytes(m.live),
            ae_profile::bytes(m.peak),
            r.allocs
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, Ctx, Game, run_with};
    use ae_core::{Event, Key};
    use ae_render::headless::Headless;

    struct Busy;
    impl Game for Busy {
        fn update(&mut self, _: &mut Ctx) {
            let _s = ae_profile::span("think");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        fn draw(&mut self, _: &Ctx, _: &mut Grid) {}
    }

    fn text(g: &Grid) -> String {
        g.to_text()
    }

    /// (One test: the profiler is one per program.)
    #[test]
    fn f3_shows_the_profiler_and_hides_it() {
        let config = Config { cols: 80, rows: 30, fps: 1000, ..Default::default() };
        // Shown from frame 1 on: the graph, the spans and the heap line.
        let mut b = Headless::new(40).with_event(1, Event::press(Key::F(3)));
        let last = run_with(&config, Busy, &mut b).unwrap();
        let shown = text(&last);
        for want in ["profile ·", "· F3", "CPU spans", " update", "  think", "heap not counted", "fps", "GPU  —"] {
            assert!(shown.contains(want), "{want:?} in\n{shown}");
        }
        assert!(shown.lines().any(|l| l.contains('█') || l.contains('▂')), "a graph in\n{shown}");
        assert!(ae_profile::enabled());
        // Pressed again it goes, and profiling stops.
        let mut b = Headless::new(6).with_event(1, Event::press(Key::F(3))).with_event(3, Event::press(Key::F(3)));
        let last = run_with(&config, Busy, &mut b).unwrap();
        assert!(!text(&last).contains("profile"), "{}", text(&last));
        assert!(!ae_profile::enabled());

        // Any grid, however small, takes what fits without a panic.
        ae_profile::set_enabled(true);
        for _ in 0..3 {
            ae_profile::frame();
        }
        let mut o = Overlay::new(60);
        for (w, h) in [(1, 1), (11, 3), (12, 4), (20, 6), (46, 9), (200, 60)] {
            let mut g = Grid::new(w, h);
            o.draw(&mut g);
        }
        ae_profile::set_enabled(false);
        assert!(summary(60).contains("budget 16.7 ms"));
    }
}
