# Getting started

## What you need

- **Rust**, through [rustup](https://rustup.rs). The engine uses the 2024
  edition.
- **A GPU** that wgpu can use: Vulkan, Metal, DirectX 12, or OpenGL 4.3
  (on Linux without a Vulkan driver, wgpu uses OpenGL). Without one, grid
  games still run in the terminal.
- On Linux, the usual window libraries (Wayland or X11) and, for
  gamepads, `libudev`.

## Run the examples

From the engine's folder:

```sh
cargo run --example hello          # a window with a few things in it
cargo run --example rogue_demo     # a playable roguelike
cargo run --release --example night_garden   # 3D: Lanterns, the flagship
```

Build 3D examples with `--release`: a debug build is many times slower.
[The examples](reference/examples.md) lists them all.

Some keys work in every game:

| key | does |
|---|---|
| F3 | the profiler: CPU and GPU time per frame, the costliest parts, memory |
| Ctrl + wheel, Ctrl + `=` `-` `0` | the font's zoom (GPU window) |
| F2 | a CRT screen effect, in most examples |

## Window, terminal or nothing

The same program runs on any backend. By default it opens a GPU window,
and falls back to the terminal when there is no display:

```sh
cargo run --example hello -- --term     # in this terminal
AE_HEADLESS=3 cargo run --example hello # no output: print frame 3 as text
```

The [runtime switches](reference/switches.md) work for every game:
fonts, snapshots, scripted key presses, the profiler.

## A game of your own

A game is a crate that depends on `aengine`. The quickest start is a
template:

```sh
cargo run -p ae_cli -- new my_game              # Delve, the tutorial's roguelike
cargo run -p ae_cli -- new my_game --template 3d   # a lit 3D scene
cd my_game && cargo run --release
```

It makes a folder beside where you are with a `Cargo.toml` pointing at
this engine, a `src/main.rs` that runs, and an `assets/` folder. The
templates are the book's own examples: `grid` is the finished
[tutorial](tutorial/1-hello.md), `3d` is the scene from
[Going 3D](guides/3d.md), and `walk` is the tutorial's second step, a
dungeon and an `@`.

The new game's `Cargo.toml` builds the engine optimized even in debug
builds, so `cargo run` without `--release` is still smooth after the
first, longer build.
