# a.engine

An engine for ASCII games and art, written in Rust. Everything is a grid of
cells (glyph + foreground + background). You draw into the grid; a backend
shows it in a GPU window or a real terminal, unchanged.

**New here? Read [the book](docs/book/src/SUMMARY.md)**: getting started, a
tutorial that builds a small roguelike in five steps, and guides to 3D,
worlds, UI, sound, art, scripting, performance and shipping. It reads on
GitHub as it is; `mdbook serve docs/book` shows it as a site.

See [docs/ROADMAP.md](docs/ROADMAP.md) for the deep dive, the milestone plan and
how cameras and zoom work (2D now, 3D in M3).

## Lanterns

![Lanterns: the title, Wren by the fire, the shade-wolf, the lanterns lit again](docs/media/lanterns.gif)

**Lanterns** is the engine's flagship: a small third-person game drawn
entirely in letters. The meadow's lanterns went out three nights ago;
Wren keeps the last fire on the hill. Download it for Linux, Windows or
macOS from the [releases](https://github.com/YugenUniverse/a.engine/releases),
or run it from source:

```sh
cargo run --release --example night_garden
```

## Try it

```sh
cargo run --example hello                 # GPU window (terminal if there is no display)
cargo run --example tutorial5             # Delve: the small roguelike the book builds
cargo run --example colors                # colors, box styles, blocks, braille
cargo run --example rogue_demo            # playable roguelike (M2 showcase)
cargo run --release --example ascii_shader [model.obj]   # 3D scene in every ASCII mode, GPU by default (g: CPU)
cargo run --release --example night_garden               # Lanterns (above): walk the meadow, talk to Wren, drive off the shade-wolf, light the lanterns again (GPU window)
cargo run --release --example model_viewer [model.glb]  # M5: a glTF model with skeletal animation (the Khronos Fox by default) in a million-blade meadow; 1 2 3 / tab clips, n pack of foxes, t look, l grass LOD (GPU window)
cargo run --release --example meadow                     # night meadow: grass and a pond by a bonfire on one fluid field, crossing winds rolling in waves, a walking @ trampling, fireflies, glyph fire; x: crosswind, p: stone, e: shockwave (GPU window)
cargo run --release --example bench3d                    # CPU vs GPU 3D → ASCII timings
cargo run --release --example donut3d     # the classic spinning donut
cargo run --release --example caravan                    # M6: a walker leads a cart round a windmill at night; meshes, an animated walker, lantern, campfire, cat, fireflies, grass, all entities (GPU window)
cargo run --release --example crypt                      # M6: a cave crawl in the ECS: turns, field of view, coloured light, Dijkstra chasing; v: grid, 2.5D or 3D views
cargo run --release --example expanse                    # M6: an endless land streamed round the camera: hills, mountains, forests, out to 400 m (GPU window)
cargo run --release --example rope_bridge                # 2D physics and joints in letters: a plank bridge, chain, wrecking ball, seesaw, windmill (also --term)
cargo run --release --example ui_gallery                 # ae_ui's widgets: an item grid, a list, settings, themes (also --term)
cargo run --release --example hollow                     # M11: an area built in ae_editor with scripted lanterns, sentry and gate (GPU window)
cargo run --release -p ae_cli -- convert photo.jpg --mode edges   # image → ASCII art
cargo run --release -p ae_cli -- new my_game --template 3d        # a game of your own to start from
cargo run --release -p ae_cli -- pack night_garden --example      # a game to ship (dist/)
cargo run --release -p ae_cli -- web rogue_demo --example --serve # a game in the browser (2D for now)
cargo run --example hello -- --term       # force the terminal
AE_FONT=8x8 cargo run --example colors    # classic square 8×8 font
AE_FONT=4x6 cargo run --release --example ascii_shader   # tiny 4×6 font: a dense grid (also 6x8)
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

`ascii_shader`:
- Drag to orbit, use the wheel to zoom, and hover to pick an object.
- `1`–`6` switch the mode: ramp, edges, half blocks, quadrants, braille, shapes.
- `c` color, `b` background, `d` dither, `[` `]` edge sensitivity, `e` / `E` exposure, `o` orthographic.
- `g` switches between the GPU renderer (default) and the CPU reference.
- `p` switches the 3D view between ASCII and pixels: the picture is drawn straight into the window on its own GPU device, under the grid, and the panel and labels stay on top.
- `u` toggles surface glyphs in pixels mode: glyphs painted on the surfaces themselves, anchored as the camera moves and zooms (wheel), fading to tone far away.
- `l` (glow) also drives bloom in pixels mode: bright light, such as the orb and hot glyphs, spreads a soft halo.
- `t` switches textures on and off (tiled floor, wooden crate).
- `s` toggles shadows (on by default), `f` toggles distance fog.
- `l` toggles glow (on by default): the orb marking the purple light glows and tints the cells around it.

`ae convert` (see `ae help`): writes `.txt`, `.ans` (ANSI colors) or `.png`, or prints to the terminal.

## Runtime switches (work for any game)

| variable / flag | effect |
|---|---|
| `--gpu`, `--term`, `AE_BACKEND=gpu\|term` | choose the backend |
| `AE_FONT=…` | `default`, `default:20`, `8x8`, `6x8`, `4x6`, `my.ttf:18`, `cp437_sheet.png`, plus optional `@WxH` cell size |
| `AE_HEADLESS=N` | run N frames with no output (fixed time step) and print the last frame as text |
| `AE_KEYS="5:Right 9:+w 40:-w 60:shot"` | scripted input on given frames, any backend: a tap, `+`/`-` to hold and let go, `shot` to save that frame (at `AE_SNAPSHOT`, numbered) |
| `AE_SNAPSHOT=out.png` | save the last frame as a PNG when the program ends |
| `AE_EXIT_AFTER=N` | quit after N frames (smoke tests) |
| `AE_COLOR=truecolor\|256` | terminal color mode |
| F3, `AE_PROFILE=1` | the profiler: CPU and GPU time a frame against the budget, the costliest spans and GPU passes, the heap; `AE_PROFILE=1` starts with it shown and prints a summary at exit |

## Layout

| crate | what |
|---|---|
| `aengine` (root) | facade + `prelude` |
| `crates/ae_core` | `Cell`, `Rgba`, `Grid`, `Layers`, auto-joining box drawing, color markup, CP437, geometry, input types, `Camera2D`, `Array2D`, `Rng`, text wrapping, bars, `MessageLog`, `jobs` (work on several threads; the root's default `parallel` feature, off for the web) |
| `crates/ae_font` | fonts (bundled Noto Sans Mono, TTF, CP437 sheets, built-in 8×8), procedural box/block/braille glyphs, glyph atlas, software renderer |
| `crates/ae_render` | `Backend` trait; GPU window (wgpu + winit, CRT post pass); diffing terminal backend; headless backend |
| `crates/ae_app` | `Game` trait, `Ctx` (time, input, post FX, zoom), frame loop, backend selection, grid that follows the window, the profiler overlay (F3) |
| `crates/ae_profile` | profiling: CPU spans, GPU pass times, frame history and reports (p99, max), a counting allocator, optional Tracy (`tracy` feature) |
| `crates/ae_rogue` | symmetric shadowcasting FOV, colored lights, A*, Dijkstra maps (chase/flee), BSP / cave / drunkard map generators |
| `crates/ae_gpu3d` | wgpu 3D renderer (`Gpu3D`): meshes on the GPU, instanced draws, G-buffer, the ASCII pass as a compute shader (all modes, tested against `ae_raster`) |
| `crates/ae_raster` | software 3D rasterizer (`Renderer3D`, depth/normal buffers, lights), `Camera3D` + `Orbit` + picking, meshes (primitives, OBJ), raster → glyph converters (ramp, edges, half/quadrant blocks, braille, shape matching), image conversion |
| `tools/ae_cli` | `ae convert`: images → ASCII art (terminal, .txt, .ans, .png); `ae export`/`show`/`info` for art files; `ae new`: a game from a template; `ae pack`: a game + assets for Linux, Windows, macOS; `ae web`: a game as a web page |
| `crates/ae_fx` | particles (sparks, blood, smoke, embers, magic), easing + `Tween`, trauma screen shake, smooth noise + flicker |

## Status

- [x] M0: core grid, terminal backend, `hello`
- [x] M1: GPU backend (wgpu, font atlas, TTF / CP437 / 8×8 fonts, procedural glyphs, CRT post FX), `colors`
- [x] M2: roguelike toolkit (FOV, lighting, pathfinding, particles, camera + zoom) + `rogue_demo`
- [x] M3: raster → ASCII (3D rasterizer, camera, ramps, edge glyphs, shape matching, blocks, braille) + `ascii_shader`, `donut3d`, `ae convert`
- [ ] M4 (in progress: GPU renderer, ASCII pass, textures, shadows, fog and glow are done): next, direct-to-window 3D, surface glyphs (world-anchored ASCII at any zoom), stroke grass, many lights, no shimmer, and a style-test scene
- [ ] M5: assets & animation (glTF, skeletal animation, instanced grass/foliage, hot reload)
- [ ] M6: world & scene architecture (ECS, prefabs, terrain, streaming, culling)
- [ ] M7: physics & gameplay (rapier, character controller, navmesh, AI, input actions, camera rigs)
- [ ] M8: audio (kira, spatial 3D sound, music layers)
- [ ] M9: UI, dialogue, save/load, game state, localization
- [ ] M10: art & animation tools (.aeg, .xp, `ae_paint`)
- [ ] M11: world editor + scripting (Rhai)
- [ ] M12: profiling, multithreading, platform builds, web, docs
- [ ] M13: beyond (SSAO, volumetrics in glyphs, procedural worlds, networking/multiplayer)

The flagship sample **Lanterns** (a third-person ASCII action-RPG slice) grows with each milestone.

## Licenses

The bundled font `assets/fonts/NotoSansMono-Regular.ttf` is under the SIL Open Font
License 1.1 (`assets/fonts/NotoSansMono-OFL.txt`). The built-in 8×8 font comes from the
public-domain `font8x8` crate. The tiny 4×6 and 6×8 fonts were drawn for this engine.
