# a.engine

An engine for ASCII games and art, written in Rust. Everything is a grid of
cells (glyph + foreground + background). You draw into the grid; a backend
shows it in a GPU window or a real terminal, unchanged.

See [docs/ROADMAP.md](docs/ROADMAP.md) for the deep dive, the milestone plan and
how cameras and zoom work (2D now, 3D in M3).

## Try it

```sh
cargo run --example hello                 # GPU window (terminal if there is no display)
cargo run --example colors                # colors, box styles, blocks, braille
cargo run --example rogue_demo            # playable roguelike (M2 showcase)
cargo run --example hello -- --term       # force the terminal
AE_FONT=8x8 cargo run --example colors    # classic square 8×8 font
AE_HEADLESS=3 cargo run --example hello   # no output: print frame 3 as text
cargo test --workspace
```

In the examples: F2 toggles a CRT effect (GPU window), q / Esc quits.
In any game, Ctrl + wheel or Ctrl + `=` / `-` / `0` changes the font zoom in the GPU window.

`rogue_demo`:
- Move with the arrows, WASD, hjkl or numpad 8/4/6/2 (4 directions, no diagonals). `.` waits; `>` takes the stairs.
- Hover the map to look and click to travel.
- Wheel or `[` `]` zooms the map (1/4× to 4×).
- `AE_SEED=42` replays a dungeon.

## Runtime switches (work for any game)

| variable / flag | effect |
|---|---|
| `--gpu`, `--term`, `AE_BACKEND=gpu\|term` | choose the backend |
| `AE_FONT=…` | `default`, `default:20`, `8x8`, `my.ttf:18`, `cp437_sheet.png`, plus optional `@WxH` cell size |
| `AE_HEADLESS=N` | run N frames with no output (fixed time step) and print the last frame as text |
| `AE_KEYS="5:Right 9:a"` | with `AE_HEADLESS`: press keys on given frames (scripted tests) |
| `AE_SNAPSHOT=out.png` | save the last frame as a PNG when the program ends |
| `AE_EXIT_AFTER=N` | quit after N frames (smoke tests) |
| `AE_COLOR=truecolor\|256` | terminal color mode |

## Layout

| crate | what |
|---|---|
| `aengine` (root) | facade + `prelude` |
| `crates/ae_core` | `Cell`, `Rgba`, `Grid`, `Layers`, auto-joining box drawing, color markup, CP437, geometry, input types, `Camera2D`, `Array2D`, `Rng`, text wrapping, bars, `MessageLog` |
| `crates/ae_font` | fonts (bundled Noto Sans Mono, TTF, CP437 sheets, built-in 8×8), procedural box/block/braille glyphs, glyph atlas, software renderer |
| `crates/ae_render` | `Backend` trait; GPU window (wgpu + winit, CRT post pass); diffing terminal backend; headless backend |
| `crates/ae_app` | `Game` trait, `Ctx` (time, input, post FX, zoom), frame loop, backend selection, grid that follows the window |
| `crates/ae_rogue` | symmetric shadowcasting FOV, colored lights, A*, Dijkstra maps (chase/flee), BSP / cave / drunkard map generators |
| `crates/ae_fx` | particles (sparks, blood, smoke, embers, magic), easing + `Tween`, trauma screen shake, smooth noise + flicker |

## Status

- [x] M0: core grid, terminal backend, `hello`
- [x] M1: GPU backend (wgpu, font atlas, TTF / CP437 / 8×8 fonts, procedural glyphs, CRT post FX), `colors`
- [x] M2: roguelike toolkit (FOV, lighting, pathfinding, particles, camera + zoom) + `rogue_demo`
- [ ] M3: raster → ASCII (ramps, edge glyphs, shape matching, braille) + 3D demos
- [ ] M4: formats (.xp, ANSI, GIF) + `ae_paint` editor

## Licenses

The bundled font `assets/fonts/NotoSansMono-Regular.ttf` is under the SIL Open Font
License 1.1 (`assets/fonts/NotoSansMono-OFL.txt`). The built-in 8×8 font comes from the
public-domain `font8x8` crate.
