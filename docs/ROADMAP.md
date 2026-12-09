# a.engine: an ASCII game & art engine (Rust)

## Context
The user loves ASCII-styled games and art, the kind seen in roguelikes like Brogue and Cogmind, in "ASCII shader" 3D videos and in hand-animated ASCII like Stone Story RPG, and wants an engine that makes producing this kind of work easy.
`/home/yugen/Desktop/proj/a.engine` is empty (greenfield, not yet a git repo). Rust and cargo are installed.

**Decisions made:**
- **Language:** Rust.
- **Backends:** one cell-grid API with two backends: a GPU window (main) and a real terminal. WASM/web can be added later.
- **Scope, in milestone order:** (1) grid/roguelike games, (2) 3D/raster→ASCII, (3) art & animation editor.
- **Workflow:** code-first library. Games are Rust programs that use the engine; tools are built on top of it.

---

## Part 1: Deep dive (what ASCII rendering really is)

### 1.1 The universal model: a grid of cells
Every ASCII game or artwork reduces to a 2D grid of **cells**. Each cell holds:
- a **glyph** (a Unicode codepoint, or a CP437 index for classic roguelike fonts)
- a **fg color** and a **bg color** (RGBA, with alpha so layers can blend)
- optional **flags** (bold, underline, reverse, glow…)

Everything else is a way to fill that grid: drawing text and boxes, blitting sprites, computing field of view, converting a 3D render.
The engine's core job is a fast, well-designed grid plus good ways to fill it and to present it.

### 1.2 How the grid gets shown (backends)
| Backend | How it works | Good | Limits |
|---|---|---|---|
| **GPU window** (main) | A font atlas texture holds every glyph; each cell is one instanced quad with UVs, fg and bg. The whole screen is one draw call. | Any font, square or tall cells, thousands of FPS, post-FX (CRT, bloom, scanlines), smooth sub-cell offsets | Needs a window |
| **Terminal** | Diff the previous and next grids, then emit ANSI escapes (cursor move, 24-bit color) for changed cells only. | Authentic, works over SSH | Cells ~1:2 aspect, key-up events only with the kitty protocol, color support varies, slower |
| Web (later) | The same GPU path through wgpu→WebGPU/WebGL | Shareable | Build packaging |

Key insight: keep the **renderer separate from the grid**, so the same game runs in both backends unchanged.

### 1.3 Techniques that create "the look"
**Grid/roguelike**
- CP437 bitmap fonts (16×16 glyph sheets), box-drawing glyphs with automatic joining (┌─┬┐)
- Field of view (symmetric shadowcasting), lighting with colored light falloff, fog of war
- Pathfinding (A* / Dijkstra maps), procedural maps (BSP, cellular automata, drunkard's walk)
- Layers: map / entities / effects / UI, combined with alpha
- Particles and tweened colors bring a static grid to life (this matters most for "juice")

**Raster→ASCII (the "ASCII shader")**
Render a scene at a resolution of cells × subcells, then pick one glyph per cell:
1. **Luminance ramp:** pick a character by brightness from `" .:-=+*#%@"`. Simple and classic.
2. **Edge glyphs:** run Sobel or difference-of-Gaussians on the scene, take the gradient angle, and draw `| / - \ _` along outlines. This is the trick behind the well-known ASCII-shader videos.
3. **Shape matching:** compare each cell's subpixel block to every glyph's bitmap and choose the one with the smallest error. Best quality, highest cost; precompute the glyph masks.
4. **Block and braille modes:** `▀▄` half-blocks give 2× vertical resolution with 2 colors; quadrants `▖▗▘▝` give 2×2; braille `⣿` gives 2×4 dots per cell.
5. **Color:** the cell's fg = the average color of its block. A quantized palette and dithering give the retro feel.

3D needs a tiny software rasterizer (triangles, z-buffer, flat or Lambert shading) or a GPU pass. Start with CPU: a 160×90-cell grid with 2×4 subcells is only ~115k pixels, which is cheap.

**Art & animation**
- An animation is a sequence of grid frames with per-frame durations. Store diffs or layers for compactness.
- Painting tools: pencil, line, rect, flood fill, text, glyph picker, palette, color replace, select/copy/paste, layers, onion skin.
- Interop: import and export REXPaint `.xp` (the de-facto standard), plain `.txt`, ANSI `.ans`, PNG/GIF renders, HTML.

### 1.4 Prior art to learn from (study, don't copy)
- Libraries: libtcod (C), BearLibTerminal, bracket-lib (Rust), ratatui (TUI), doryen-rs
- Tools: REXPaint, Playscii, durdraw
- Concepts: donut.c (minimal 3D→ASCII), ASCII-shader edge detection, the Brogue and Cogmind color and lighting styles

What sets a.engine apart: **one engine spanning roguelike grids, raster→ASCII 3D and an animation pipeline**, with first-class color/FX and both GPU and terminal output.

---

## Part 2: Architecture

Cargo workspace, crates prefixed `ae_`:

```
a.engine/
├─ Cargo.toml                 (workspace)
├─ crates/
│  ├─ ae_core/      Cell, Color, Grid, Layer, Canvas drawing API, Sprite, Animation, Rect/Point math
│  ├─ ae_font/      Glyph atlas: CP437 bitmap sheets + TTF rasterized via fontdue; glyph bitmaps for shape-matching
│  ├─ ae_render/    Backend trait + wgpu backend (instanced quads, post-FX pass) + crossterm terminal backend
│  ├─ ae_app/       App runner: winit loop, fixed-timestep update / variable render, input abstraction, scene stack
│  ├─ ae_rogue/     FOV, lighting, A*/Dijkstra maps, map generators, RNG helpers
│  ├─ ae_raster/    Pixel buffer, software rasterizer (2D + 3D tris, z-buffer), raster→glyph converters
│  ├─ ae_fx/        Particles, tweens/easing, color gradients, screen shake, CRT/scanline shader params
│  ├─ ae_io/        Formats: native .aeg (serde, versioned), REXPaint .xp, .txt/.ans, PNG/GIF export
│  └─ aengine/      Facade crate re-exporting a prelude; feature flags per backend/module
├─ tools/
│  ├─ ae_paint/     The art & animation editor, built with the engine itself (dogfooding)
│  └─ ae_cli/       `ae convert img.png --mode braille`, `ae export anim.aeg out.gif`
├─ examples/        hello, colors, rogue_demo, donut3d, ascii_shader, anim_player
└─ assets/fonts/    a public-domain CP437 sheet + an OFL-licensed monospace TTF
```

### Core API sketch (ae_core)
```rust
pub struct Cell { pub glyph: char, pub fg: Rgba, pub bg: Rgba, pub flags: CellFlags }
pub struct Grid { w: u32, h: u32, cells: Vec<Cell> }          // row-major, contiguous
impl Grid {
    fn set(&mut self, p: IVec2, c: Cell); fn get(&self, p) -> Option<&Cell>;
    fn print(&mut self, p, text: &str, fg, bg);                 // supports inline color markup "[#f80]fire[/]"
    fn rect / fill / line / box_frame(style: BoxStyle) ;        // auto-joining box drawing
    fn blit(&mut self, src: &Grid, at: IVec2, blend: Blend);    // sprites, layers
}
pub struct Layers { stack: Vec<(Grid, Blend, z)> }  -> flatten() -> Grid
```
Game-facing trait (ae_app):
```rust
trait Game { fn update(&mut self, ctx: &mut Ctx, dt: f32); fn draw(&mut self, ctx: &mut Ctx, g: &mut Layers); }
aengine::run(Config { cols: 80, rows: 45, font: Font::Cp437("..."), backend: Backend::Auto }, MyGame::new());
```
`Backend::Auto` uses the GPU window, or falls back to the terminal with `--term` or when no display is present.

### Key dependencies
`wgpu`, `winit`, `crossterm`, `fontdue`, `image`, `gif`, `serde` + `ron`/`bincode`, `glam`, `rand` + `rand_pcg`, `bitflags`. Pin the latest versions at setup.
No ECS imposed: games bring their own structure (hecs or bevy_ecs if wanted). Keep the engine a library.

### Rendering details (ae_render, GPU)
- Per frame: upload a cell instance buffer (pos, uv, fg, bg, flags) → one instanced draw → optional post-FX fullscreen pass (CRT curve, scanlines, bloom, vignette).
- Integer-scale the grid to the window, letterboxed; support square (roguelike) and 1:2 (terminal-like) cell sizes.
- Terminal backend: diff against the previous frame, batch escapes, truecolor with a 256-color fallback, raw mode + alternate screen, and restore the terminal on panic.

---

## Part 3: Milestones

**M0: Foundation (hello grid)** ✅ done
- Workspace, `ae_core` Grid/Cell/Color/drawing, terminal backend, `examples/hello`
- Unit tests for grid ops, clipping and box joining

**M1: GPU backend** ✅ done
- `ae_font` CP437 sheet + TTF atlas, wgpu instanced renderer, winit app loop, unified input (keys incl. key-up, mouse in cell coords)
- Same `hello` runs in both backends; add a `colors` example
- As built: procedural box/block/braille glyphs (seamless at any cell size), a CPU
  software renderer that the GPU output is tested against pixel for pixel, a CRT post
  pass (scanlines, curvature, vignette), and `AE_FONT` / `AE_SNAPSHOT` / `AE_EXIT_AFTER` switches

**M2: Roguelike toolkit (first focus)** ✅ done
- Layers + blending, sprites, `ae_rogue` (shadowcasting FOV, colored lighting, A*, Dijkstra maps, BSP and cave generators)
- `ae_fx` particles + tweens, UI helpers (panels, message log, menus)
- **`examples/rogue_demo`**: a playable small dungeon with FOV, lighting and particles. This is the proof the engine works.
- Added along the way: `Camera2D` (world zoom, follow, bounds, picking), output zoom, and a grid that follows the window size (see "Cameras and zoom" below)

**M3: Raster→ASCII (second focus)** ✅ done
- `Camera3D` (see "Cameras and zoom"), drawing into a view rectangle like `Camera2D`
- `ae_raster` pixel buffer + CPU triangle rasterizer + z-buffer + simple camera/mesh (OBJ loading)
- Converters: luminance ramp, edge glyphs (Sobel/DoG), shape-matching, half-block, quadrant, braille; color + dithering options
- **`examples/donut3d`**, **`examples/ascii_shader`** (a rotating lit mesh with edge glyphs), and `ae_cli convert` for images

**M4: Art & animation (third focus)**
- `ae_io` native `.aeg` format (layers + frames), REXPaint `.xp` import/export, txt/ANSI/PNG/GIF export
- Animation player API (`Animation::play`, loop/ping-pong, events)
- **`tools/ae_paint`**: canvas, glyph picker, palette, pencil/line/rect/fill/text, layers, frame timeline, onion skin, undo/redo

**M5: Polish & reach (later)**
- Post-FX shader pass, WASM/web build, optional scripting (Rhai/Lua), docs + a book-style tutorial, audio hook

Each milestone ends with a runnable example; that example drives the API design.

---

## Cameras and zoom

"Zoom" means three different things, and the engine keeps them separate so they combine cleanly.

**1. Output zoom: how big a cell is on screen** (`ae_app` / `ae_render`)
- An integer pixel scale of the font (1–8×) in the GPU window. `Config::zoom` sets the start value (0 = largest that fits the monitor), and `Ctx::set_zoom` changes it.
- Built-in keys: Ctrl + wheel and Ctrl + `=` / `-` / `0`. Turn them off with `Config::zoom_keys = false`.
- `Config::fit_window = true` makes the grid follow the output. Resizing or zooming changes how many cells there are; the game gets `Event::Resize` and reads `Ctx::size()`. This works in a terminal too, where the terminal size counts.
- `fit_window = false` keeps a fixed `cols × rows` grid scaled to fit the window, with letterboxing.
- `Ctx::cell_aspect()` gives the cell width/height (≈0.5 for most fonts, 1.0 for square fonts). Motion, circles and 3D projection use it so things look round.

**2. World camera: which part of the world is shown** (`ae_core::Camera2D`)
- World coordinates are floats in tile units. The camera draws into a *view rectangle* of the grid, so several cameras can share one screen (split screen, minimap, picture-in-picture).
- `zoom` is cells per tile: 2 means a tile spans 2×2 cells; 0.5 means one cell covers 2×2 tiles, and `cell_tiles` tells the game which tiles to summarize into that cell.
- `world_to_screen` / `screen_to_world` / `screen_to_tile` handle drawing and mouse picking. `visible_tiles` is for culling.
- `follow` with a dead zone, `look_at`, `bounds` clamping (small worlds are centered), and `zoom_by(factor, anchor)`, which keeps the point under the mouse fixed.
- `smoothing` glides the position. `zoom_smoothing` is off by default, because in-between zooms make tiles cover uneven cell counts on a grid.
- `offset` is in screen cells, for screen shake. It is not affected by zoom.

**3. 3D camera** (`ae_raster::Camera3D`, done in M3)
- Position plus orientation (yaw/pitch/roll or look-at), perspective (fov) or orthographic, near/far planes.
- It renders into the same kind of view rectangle as `Camera2D`, at cells × subcells (e.g. 2×4 for braille, 1×2 for half blocks). Its aspect ratio = view cells × `cell_aspect`, so a sphere stays round on tall terminal cells and on square fonts alike.
- `screen_to_ray` for picking, the counterpart of `screen_to_tile`. Orbit, fly and follow controllers are helpers on top, not built in.
- Zoom in 3D is fov (perspective) or scale (orthographic), and output zoom still applies on top. A 2D UI and a 3D view can share one screen: each camera owns a view rectangle.
- As built: `Renderer3D::fit(view, sub, cell_aspect)` sizes the pixel buffers for a rectangle of the grid. `cell_ray(cell)` and `world_to_cell(point)` handle picking and labels. `ascii::draw(raster, grid, view, style)` turns the pixels into glyphs, and empty pixels leave the grid untouched, so 3D can be drawn over 2D.

## How the raster → ASCII modes work (M3)

| mode | pixels per cell | how |
|---|---|---|
| ramp | 2×2 | average brightness picks a character from a dark→bright ramp; optional Bayer dithering |
| edges | 4×4 | outline glyphs `- \ \| /` where depth jumps, normals bend or brightness changes; ramp inside |
| half blocks | 1×2 | `▀` with the top color as foreground and the bottom color as background |
| quadrants | 2×2 | the best two-color split of the four quadrants (`▘▝▖▗▚▞▙▛▜▟`…) |
| braille | 2×4 | one dot per sub-pixel above a brightness threshold |
| shapes | 4×6 | the glyph whose sampled bitmap is closest to the pixels (any font) |

How edges are found:
- Depth uses the Laplacian of *inverse* depth. 1/z changes linearly across any flat surface on screen, so slanted floors produce no false outlines; only real jumps count.
- Normals use a Sobel filter, which finds creases between faces.
- Brightness uses a Sobel filter, which finds borders in pictures.
- The outline direction comes from a structure tensor of these gradients, corrected for the cell aspect.

How the rasterizer works:
- Edge tests are exact integers on a 1/256-pixel grid, with a top-left fill rule: triangles sharing an edge leave no gaps and draw no pixel twice.
- Triangles are clipped at the near plane, so the camera can pass through geometry.
- Shading is perspective-correct and per pixel: ambient, directional and point lights, Blinn-Phong highlights.

---

## Part 4: First implementation step (after approval)
1. `git init`, create the workspace, `ae_core`, `ae_render` (terminal only at first), `aengine` facade
2. Implement Cell/Grid/Color/drawing + tests
3. Terminal backend + `examples/hello` (a colored box, text, an `@` you can move with the arrow keys)
4. Then M1 (GPU window)

## Verification
- `cargo test --workspace`: grid ops, clipping, box-joining, FOV symmetry, converter outputs on known images (golden tests: small expected `.txt` snapshots)
- `cargo run --example hello` in a terminal and `cargo run --example hello -- --gpu` in a window: same output
- From M2 on, each milestone's example must run at ≥60 FPS at 160×90 cells in the GPU backend (an FPS overlay built into `Ctx`)
- `cargo clippy --workspace -- -D warnings` stays clean
