# a.engine

An engine for ASCII games and art, written in Rust. Everything is a grid of
cells (glyph + foreground + background). You draw into the grid; a backend
shows it in a terminal (now) or a GPU window (next milestone).

See [docs/ROADMAP.md](docs/ROADMAP.md) for the deep dive and the milestone plan.

## Try it

```sh
cargo run --example hello              # in a terminal: arrows/WASD/hjkl, mouse, q to quit
AE_HEADLESS=3 cargo run --example hello  # no terminal: prints frame 3 as text
cargo test --workspace
```

Environment: `AE_COLOR=truecolor|256` overrides color detection.

## Layout

| crate | what |
|---|---|
| `aengine` (root) | facade + `prelude` |
| `crates/ae_core` | `Cell`, `Rgba`, `Grid`, `Layers`, box drawing that auto-joins, color markup, geometry, input types |
| `crates/ae_render` | `Backend` trait; diffing terminal backend (crossterm); headless backend |
| `crates/ae_app` | `Game` trait, `Ctx` (time, input), the frame loop |

## Status

- [x] M0: core grid, terminal backend, `hello`
- [ ] M1: GPU backend (wgpu, CP437 / TTF font atlas)
- [ ] M2: roguelike toolkit (FOV, lighting, pathfinding, particles) + `rogue_demo`
- [ ] M3: raster → ASCII (ramps, edge glyphs, shape matching, braille) + 3D demos
- [ ] M4: formats (.xp, ANSI, GIF) + `ae_paint` editor
