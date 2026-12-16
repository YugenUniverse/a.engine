use super::*;
use std::time::Duration;

/// The profiler is one per program: tests take turns.
static TURN: Mutex<()> = Mutex::new(());

fn fresh() -> MutexGuard<'static, ()> {
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    set_enabled(false);
    set_enabled(true);
    clear();
    turn
}

fn work(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[test]
fn spans_are_timed_nested_and_kept_by_frame() {
    let _t = fresh();
    frame();
    {
        let _a = span("update");
        work(3);
        let _b = span("physics");
        work(2);
    }
    frame();
    let f = frames(1).pop().unwrap();
    assert_eq!(f.spans.len(), 2);
    let (physics, update) = (f.spans[0], f.spans[1]);
    assert_eq!((physics.name, physics.depth, update.name, update.depth), ("physics", 1, "update", 0));
    assert!(update.ms >= 5.0 && physics.ms >= 2.0 && physics.ms < update.ms, "{update:?} {physics:?}");
    assert!(physics.start >= update.start + 3.0 - 0.5);
    assert!(f.ms >= update.ms);
    assert_eq!(f.spans.iter().map(|s| s.thread).collect::<Vec<_>>(), vec![update.thread; 2]);
}

#[test]
fn off_it_records_nothing() {
    let _t = fresh();
    set_enabled(false);
    let before = frame_index();
    {
        let _s = span("ignored");
    }
    gpu(before, "shadows", 1.0);
    value("blades", 4.0);
    frame();
    assert_eq!(frame_index(), before + 1, "frames still counted");
    set_enabled(true);
    frame();
    assert!(frames(HISTORY).iter().all(|f| f.spans.is_empty() && f.gpu.is_empty() && f.values.is_empty()));
}

#[test]
fn gpu_times_reach_their_frame_late() {
    let _t = fresh();
    frame();
    let drawn = frame_index();
    gpu(drawn, "scene", 4.0); // read back at once: still the current frame
    frame();
    frame();
    gpu(drawn, "letters", 2.0); // two frames later
    gpu(drawn + 1, "scene", 3.0);
    gpu(drawn + 50, "scene", 9.0); // a frame not recorded: dropped
    frame();
    let fs = frames(3);
    assert_eq!(fs[0].index, drawn);
    assert_eq!(fs[0].gpu, vec![("scene", 4.0), ("letters", 2.0)]);
    assert_eq!(fs[0].gpu_ms(), Some(6.0));
    assert_eq!(fs[1].gpu_ms(), Some(3.0));
    assert_eq!(fs[2].gpu_ms(), None);
}

#[test]
fn spans_on_other_threads_are_kept_apart() {
    let _t = fresh();
    frame();
    let here = {
        let _s = span("main");
        THREAD.with(|t| *t)
    };
    std::thread::spawn(|| {
        let _s = span("worker");
        work(1);
    })
    .join()
    .unwrap();
    frame();
    let f = frames(1).pop().unwrap();
    let worker = f.spans.iter().find(|s| s.name == "worker").unwrap();
    assert!(worker.thread != here && worker.depth == 0);
}

#[test]
fn a_report_sums_frames_up() {
    let _t = fresh();
    for i in 0..10 {
        frame();
        {
            let _s = span("draw");
            work(if i == 9 { 6 } else { 1 });
        }
        {
            let _s = span("light");
        }
        {
            let _s = span("light");
        }
        gpu(frame_index(), "shadows", 1.0);
        gpu(frame_index(), "scene", 3.0);
        value("blades", i as f64);
        value("blades", 7.0);
    }
    frame();
    let r = report(10);
    assert_eq!(r.frame.count, 10);
    assert_eq!(r.cpu[0].name, "draw", "the costliest first");
    assert!(r.cpu[0].max >= 6.0 && r.cpu[0].ms < r.cpu[0].max && r.cpu[0].calls == 1.0);
    let light = r.cpu.iter().find(|s| s.name == "light").unwrap();
    assert_eq!(light.calls, 2.0);
    assert_eq!(r.passes.iter().map(|p| (p.name, p.ms)).collect::<Vec<_>>(), vec![("shadows", 1.0), ("scene", 3.0)]);
    assert_eq!(r.gpu.unwrap().avg, 4.0);
    // Frames not timed on the GPU don't thin the passes' averages.
    let mut fs = frames(10);
    for f in &mut fs[..5] {
        f.gpu.clear();
    }
    let r = report_of(&fs);
    assert_eq!((r.passes[1].name, r.passes[1].ms, r.passes[1].calls), ("scene", 3.0, 1.0));
    assert_eq!(r.gpu.unwrap().count, 5);
    // A frame missing its first pass doesn't reorder them.
    let mut fs = frames(10);
    fs[0].gpu.remove(0);
    let names: Vec<_> = report_of(&fs).passes.iter().map(|p| p.name).collect();
    assert_eq!(names, vec!["shadows", "scene"]);
    assert!(r.frame.max >= 6.0 && r.frame.p50 < r.frame.max);
    assert_eq!(frames(1)[0].values, vec![("blades", 7.0)]);
}

#[test]
fn frame_stats_find_the_slow_end() {
    let mut t: Vec<f32> = vec![10.0; 98];
    t.extend([30.0, 50.0, f32::NAN]);
    let s = FrameStats::from_times(&t);
    assert_eq!((s.count, s.p50, s.max), (100, 10.0, 50.0));
    assert_eq!(s.p99, 30.0);
    assert!((s.avg - 10.6).abs() < 1e-4);
    assert_eq!(FrameStats::from_times(&[]), FrameStats::default());
    assert!(s.to_string().contains("p99 30.00"));
}

#[test]
fn the_history_keeps_the_last_frames() {
    let _t = fresh();
    for _ in 0..HISTORY + 20 {
        frame();
    }
    let fs = frames(usize::MAX);
    assert_eq!(fs.len(), HISTORY);
    assert!(fs.windows(2).all(|w| w[1].index == w[0].index + 1));
    assert_eq!(fs.last().unwrap().index + 1, frame_index());
}

#[test]
fn bytes_read_short() {
    assert_eq!(bytes(512), "512 B");
    assert_eq!(bytes(12_400_000), "12.4 MB");
    assert_eq!(bytes(3_210_000_000), "3.21 GB");
}
