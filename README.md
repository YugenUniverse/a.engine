<div align="center">

# a.engine

**An engine for games and art made of letters. Written in Rust.**

From a terminal roguelike to a third-person 3D game drawn entirely in glyphs:
the same grid of cells, shown in a GPU window or a real terminal, unchanged.

[![CI](https://github.com/YugenUniverse/a.engine/actions/workflows/ci.yml/badge.svg)](https://github.com/YugenUniverse/a.engine/actions/workflows/ci.yml)
![Rust 2024](https://img.shields.io/badge/rust-2024-orange)
![Linux · Windows · macOS · Web](https://img.shields.io/badge/runs_on-Linux%20·%20Windows%20·%20macOS%20·%20Web-informational)

![Lanterns: the title, Wren by the fire, the shade-wolf, the lanterns lit again](docs/media/lanterns.gif)

**[The book](docs/book/src/SUMMARY.md)** · **[Download Lanterns](https://github.com/YugenUniverse/a.engine/releases)** · **[Roadmap](docs/ROADMAP.md)**

</div>

---

## Lanterns

The engine's flagship: a small third-person game drawn in letters. The
meadow's lanterns went out three nights ago. Wren keeps the last fire on the
hill; a shade-wolf walks in the fog. Talk, fight, light the lanterns again.

Download it for Linux, Windows or macOS from the
[releases](https://github.com/YugenUniverse/a.engine/releases), or run it from source:

```sh
cargo run --release --example night_garden
```

## What it does

|  |  |
|---|---|
| 🔤 **One grid, two screens** | Cells of glyph, foreground and background. A wgpu window with a CRT pass, or a diffing terminal backend (also over SSH), from the same code. 2D games also run in the browser. |
| 🧱 **3D in letters** | A GPU renderer whose last pass turns the picture into glyphs: luminance ramps, edge glyphs, shape matching, blocks, braille. Or glyphs painted onto surfaces, anchored to the world as the camera moves. |
| 🌾 **A living world** | A million instanced grass blades, glyph fire, particles, wind, shadows, fog, glow, many lights; glTF models with skeletal animation, clips shared between bodies by bone name. |
| 🗡️ **Game systems** | ECS (`bevy_ecs`), physics and a character controller, navmesh, perception and AI, spatial sound, dialogue and quests, menus, saves, localization. |
| 🗺️ **Roguelike toolkit** | Symmetric shadowcasting, coloured light, A* and Dijkstra maps, BSP, cave and drunkard maps, box drawing that joins itself. |
| 🛠️ **Tools** | An art and animation editor, a world editor with Rhai scripting, a profiler (F3), and `ae`: convert images, start a game from a template, pack it for every platform or the web. |

## Quick start

```sh
cargo run --example hello                    # a GPU window (a terminal if there's no display)
cargo run --example hello -- --term          # the same, in the terminal
cargo run --example tutorial5                # Delve: the small roguelike the book builds
cargo run --release -p ae_cli -- new my_game --template 3d   # a game of your own
```

New here? **[The book](docs/book/src/SUMMARY.md)** has getting started, a
five-step tutorial, and guides to 3D, worlds, UI, sound, art, scripting,
performance and shipping. It reads on GitHub as it is; `mdbook serve docs/book`
shows it as a site.

## Examples

| run | what you'll see |
|---|---|
| `--release --example night_garden` | **Lanterns**: walk the meadow, talk to Wren, drive off the shade-wolf |
| `--release --example meadow` | grass and a pond on one fluid field, rolling winds, glyph fire; `x` crosswind, `e` shockwave |
| `--release --example model_viewer [model.glb]` | a glTF model with skeletal animation in a million-blade meadow |
| `--release --example ascii_shader [model.obj]` | one 3D scene in every ASCII mode; `1`–`6` modes, `p` surface glyphs |
| `--release --example crypt` | a cave crawl: field of view, coloured light, chasing; `v` 2D, grid, 2.5D or 3D |
| `--release --example caravan` | a walker leads a cart round a windmill at night |
| `--release --example expanse` | an endless land streamed round the camera, out to 400 m |
| `--release --example hollow` | an area built in the editor, with scripted lanterns, a sentry and a gate |
| `--release --example rope_bridge` | 2D physics in letters: a plank bridge, a chain, a wrecking ball |
| `--release --example ui_gallery` | the UI widgets and themes (also `--term`) |
| `--example rogue_demo` | a playable roguelike |
| `--example colors` | colours, box styles, blocks, braille |
| `--release --example donut3d` | the classic spinning donut |
| `--release --example bench3d` | CPU against GPU timings for 3D to ASCII |

Each runs with `cargo run`. In the examples F2 toggles the CRT effect (GPU
window), q or Esc quits; in any game F3 shows the profiler and Ctrl + wheel
zooms the font.

<details>
<summary><b>Controls of <code>rogue_demo</code> and <code>ascii_shader</code></b></summary>

`rogue_demo`: move with the arrows, WASD, hjkl or numpad; `.` waits, `>` takes
the stairs. Hover to look, click to travel. Wheel or `[` `]` zooms the map.
`AE_SEED=42` replays a dungeon.

`ascii_shader`: drag to orbit, wheel to zoom, hover to pick. `1`–`6`: ramp,
edges, half blocks, quadrants, braille, shapes. `c` colour, `b` background,
`d` dither, `[` `]` edge sensitivity, `e` / `E` exposure, `o` orthographic,
`g` GPU or CPU, `p` pixels or ASCII, `u` surface glyphs, `t` textures,
`s` shadows, `f` fog, `l` glow.

</details>

## The `ae` tool

```sh
cargo run --release -p ae_cli -- convert photo.jpg --mode edges    # an image as ASCII art (.txt, .ans, .png)
cargo run --release -p ae_cli -- new my_game --template 3d         # a game to start from (grid, 3d, walk)
cargo run --release -p ae_cli -- pack night_garden --example       # a game and its assets, ready to ship
cargo run --release -p ae_cli -- web rogue_demo --example --serve  # a 2D game in the browser
```

## Runtime switches

They work for any game made with the engine.

| variable / flag | effect |
|---|---|
| `--gpu`, `--term`, `AE_BACKEND=gpu\|term` | choose the backend |
| `AE_FONT=…` | `default`, `default:20`, `8x8`, `6x8`, `4x6`, `my.ttf:18`, `cp437_sheet.png`, plus an optional `@WxH` cell size |
| `AE_HEADLESS=N` | run N frames with no output (fixed time step) and print the last frame as text |
| `AE_KEYS="5:Right 9:+w 40:-w 60:shot"` | scripted input on given frames, any backend: a tap, `+`/`-` to hold and let go, `shot` to save that frame (at `AE_SNAPSHOT`, numbered) |
| `AE_FIXED_STEP=1` | every frame advances one frame's time however long it took: smooth recordings with `AE_KEYS` shots |
| `AE_SNAPSHOT=out.png` | save the last frame as a PNG when the program ends |
| `AE_EXIT_AFTER=N` | quit after N frames (smoke tests) |
| `AE_COLOR=truecolor\|256` | terminal colour mode |
| F3, `AE_PROFILE=1` | the profiler: CPU and GPU time a frame against the budget, the costliest spans and GPU passes, the heap; `AE_PROFILE=1` starts with it shown and prints a summary at exit |

## Inside

<details>
<summary><b>The crates</b></summary>

| crate | what |
|---|---|
| `aengine` (root) | the facade and its `prelude` |
| `ae_core` | `Cell`, `Rgba`, `Grid`, layers, box drawing, colour markup, CP437, geometry, input, `Camera2D`, `Rng`, text, `jobs` (work on several threads) |
| `ae_font` | fonts (bundled Noto Sans Mono, TTF, CP437 sheets, built-in 8×8), drawn box, block and braille glyphs, the glyph atlas |
| `ae_render` | the `Backend` trait: GPU window (wgpu + winit, CRT pass), diffing terminal, headless |
| `ae_app` | the `Game` trait, `Ctx`, the frame loop, backend choice, the profiler overlay |
| `ae_profile` | CPU spans, GPU pass times, frame history (p99, max), a counting allocator, optional Tracy |
| `ae_raster` | the CPU 3D rasterizer and reference, `Camera3D`, meshes, picture-to-glyph converters, image conversion |
| `ae_gpu3d` | the GPU 3D renderer: G-buffer, shadows, lights, grass, particles, surface glyphs, the ASCII pass as a compute shader |
| `ae_asset` | glTF models, skeletal animation and clips, characters built in code, clothes worn by bone name |
| `ae_world` | entities on `bevy_ecs`, transforms, time, prefabs, terrain, streaming, culling |
| `ae_physics` | rigid bodies, colliders, triggers, casts, the character controller |
| `ae_nav` | navmeshes and paths for 3D worlds |
| `ae_ai` | what a creature notices, and ways to decide |
| `ae_audio` | sound on kira: files or made in code, spatial, music layers |
| `ae_story` | conversations as scripts, quests and the journal |
| `ae_ui` | widgets drawn in cells: menus, lists, grids, inventories, settings, themes |
| `ae_game` | what games need around play: states, settings, saves, localization |
| `ae_rogue` | FOV, coloured light, A*, Dijkstra maps, map generators |
| `ae_fx` | particles, easing and tweens, screen shake, noise and flicker |
| `ae_io` | art files: `.aeg`, REXPaint `.xp`, text and ANSI |
| `ae_script` | gameplay in Rhai scripts |
| `tools/ae_cli` | `ae`: convert, export, new, pack, web |
| `tools/ae_paint` | the art and animation editor |
| `tools/ae_editor` | the world editor |

</details>

## Status

| | milestone | |
|---|---|---|
| ✅ | M0–M3 | the grid, terminal and GPU backends, roguelike toolkit, 3D to ASCII |
| ✅ | M4 | the GPU 3D pipeline and the art direction: surface glyphs, grass, lights, shadows |
| ✅ | M5 | assets and animation: glTF, skeletons, instancing, hot reload |
| ✅ | M6 | world and scenes: ECS, prefabs, terrain, streaming, culling |
| ✅ | M7 | physics and gameplay: controller, navmesh, AI, input, camera rigs |
| ✅ | M8 | audio: spatial sound and music layers |
| ✅ | M9 | UI, dialogue, saves, game state, localization |
| ✅ | M10 | the art and animation editor |
| ✅ | M11 | the world editor and Rhai scripting |
| 🔨 | M12 | performance, platforms and shipping: **Lanterns' release** |
| 🔭 | M13 | beyond: volumetrics in glyphs, procedural worlds, multiplayer |

Every milestone moves **Lanterns** forward. The full plan, with what was
measured and learned along the way, is in [docs/ROADMAP.md](docs/ROADMAP.md).

```sh
cargo test --workspace
```

## Credits

- Font: Noto Sans Mono, SIL Open Font License 1.1 (`assets/fonts/NotoSansMono-OFL.txt`).
  The 8×8 font is from the public-domain `font8x8` crate; the 4×6 and 6×8 fonts were
  drawn for this engine.
- Lanterns' people: [Quaternius](https://quaternius.com)' characters, outfits and
  animations, CC0. Test models from the Khronos glTF samples. See
  [assets/models/CREDITS.md](assets/models/CREDITS.md).
