# Performance

## See where the time goes

Press **F3** in any game for the profiler overlay. It shows CPU and GPU
time per frame as two graphs against the frame budget, the costliest
spans, the GPU passes in the order they ran, and the heap.
`AE_PROFILE=1` turns the overlay on from the start and prints a summary
when the game quits.

Time your own code with spans. A span costs one atomic load while
profiling is off.

<!-- from: crates/ae_profile/src/lib.rs -->
```rust
fn draw_world() {
    let _s = ae_profile::span("draw_world");
    // …
}
```

`ae_profile::value("monsters", n as f64)` records a number for the frame. With
the `tracy` feature, everything also goes to
[Tracy](https://github.com/wolfpld/tracy).

Measure release builds (`--release`). A debug build of the 3D examples is
several times slower.

## Threads

`aengine::core::jobs` spreads work over the CPU's cores:

```rust
use aengine::core::jobs;

let paths = jobs::map(&monsters, |m| plan(m, &map)); // in order
let (a, b) = jobs::join(|| bake_light(&map), || bake_sound(&map));
```

`for_each` and `rows_mut` (a buffer split into bands of rows) do the
same for other shapes of work. The engine uses them itself, for the CPU
rasterizer, the ASCII converters, transforms and culling, so most games
get the threads without asking.

The `parallel` feature (on by default) runs jobs on a thread pool. With
it off, or in the browser, the same calls run on one thread and give the
same results. `Sim::set_parallel(true)` also runs ECS systems that touch
different data at the same time.

## What costs what in 3D

Measured on a laptop GPU (Intel UHD 620), at 1080p:

- **Grass** is the largest cost, about 4–5 ms for a million blades. Near
  blades are big overlapping quads. Fewer, shorter near blades help most.
- **Far triangles.** A triangle one pixel wide still costs the GPU a 2×2
  block. Build big grounds fine only where they bend
  (`Mesh::plane_lines`).
- **Letters** cost about 2 ms, and fine letters (`fine_letters`) about 1
  more.
- **Shadows** cost about 1 ms. Keep `Shadow::radius` close to what is
  seen.
- **Resolution.** `render_scale` below 1 renders fewer pixels and
  stretches the result back. In letters you rarely see the difference.

`docs/ROADMAP.md` (M12) keeps every measurement and what is still to do.
