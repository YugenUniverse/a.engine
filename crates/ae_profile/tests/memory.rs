//! The counting allocator as a program's allocator (a test binary of its own).

#[global_allocator]
static ALLOC: ae_profile::CountingAlloc = ae_profile::CountingAlloc;

#[test]
fn the_heap_and_each_frames_allocations_are_counted() {
    ae_profile::set_enabled(true);
    let before = ae_profile::memory().expect("installed");
    ae_profile::frame();
    let mut v: Vec<u8> = Vec::with_capacity(1 << 20);
    v.push(1);
    let boxes: Vec<Box<u64>> = (0..100).map(Box::new).collect();
    ae_profile::frame();
    let now = ae_profile::memory().unwrap();
    assert!(now.live >= before.live + (1 << 20), "{before:?} → {now:?}");
    assert!(now.peak >= now.live);
    let f = ae_profile::frames(1).pop().unwrap();
    assert!(f.allocs >= 102, "{} allocations", f.allocs);
    assert!(f.heap >= 1 << 20);
    drop(v);
    drop(boxes);
    let after = ae_profile::memory().unwrap();
    assert!(after.live + (1 << 20) <= now.live, "freed: {now:?} → {after:?}");
    assert_eq!(after.peak, now.peak.max(after.peak));
    // Growing in place counts the growth.
    let mut s = String::with_capacity(16);
    let at = ae_profile::memory().unwrap().live;
    s.reserve(1 << 16);
    assert!(ae_profile::memory().unwrap().live >= at + (1 << 16) - 16);
}
