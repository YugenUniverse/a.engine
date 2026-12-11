# a.engine: an ASCII game & art engine (Rust)

## Context
The user loves ASCII-styled games and art, the kind seen in roguelikes like Brogue and Cogmind, in "ASCII shader" 3D videos and in hand-animated ASCII like Stone Story RPG, and wants an engine that makes producing this kind of work easy.
`/home/yugen/Desktop/proj/a.engine` is empty (greenfield, not yet a git repo). Rust and cargo are installed.

**Decisions made:**
- **Language:** Rust.
- **Backends:** one cell-grid API with two backends: a GPU window (main) and a real terminal. WASM/web can be added later.
- **Scope, in milestone order:** (1) grid/roguelike games, (2) 3D/raster→ASCII, (3) art & animation editor.
- **Workflow:** code-first library. Games are Rust programs that use the engine; tools are built on top of it.

**Goal update (after M3, 2026-12-09):** the engine must be able to ship a deep, full 3D game in the ASCII style and go beyond it. The reference is a third-person night scene rendered entirely in tiny colored glyphs:
- dense grass whose blades become stroke glyphs, textured roofs and stone
- lanterns casting warm light with glow, fireflies
- an animated character walking through a village

That needs a GPU 3D pipeline, real assets and animation, a world and gameplay layer, audio, UI and an editor. Milestones M4–M13 below get there. The art & animation editor (old M4) is now M10.

**Main inspiration (2026-12-09):** a video of a top-down ASCII action RPG in development ("Making the ASCII MMORPG of my dreams"). The plan from here on targets software capable of that. Studied frame by frame, it shows:
1. **Glyphs fixed to surfaces, not to the screen.** Stone is covered in characters (`WMMMQB#@`, `bedNN#0%z**` …). When the camera zooms, the same strings grow and stay on the stone. It is a text texture painted onto the world, not a fixed screen grid. *This is the biggest difference from M3's screen-space conversion.*
2. **A huge zoom range,** from glyphs of 2–4 px that read as fine texture to close-ups with large readable letters. This follows from (1): the output is pixels, not a fixed grid.
3. **Grass as strokes:** a dense field of individual blades drawn like curved glyph strokes, dark green with tiny white flowers. Brighter green moss and vines grow over stone.
4. **Animated characters** (a rider on a horse, running fighters, a cloaked figure with a sword) in fine, bright glyphs against a dark world.
5. **Fire** with warm glow and flames, a large glyph moon, and a high follow camera that zooms smoothly.
6. **Multiplayer** ("MMORPG"): many players in one world. *Kept under M13 "Beyond": the focus is the ASCII creation side.*

The engine therefore gets **two render paths**:
- **Screen-grid ASCII** (M3–M4 so far): the image is converted into a grid of cells. It works in terminals and suits UI and retro looks.
- **Surface glyphs** (new in M4): materials carry a glyph set and a glyph size in world units, lighting picks the glyph, and the GPU draws straight into the window. Far away, glyphs fade into their average tone (glyph mipmaps) instead of flickering. This also fixes shimmer for 3D.

**The video sets the quality bar, not the content.** The aim is not to recreate that game, but to give the engine full creative range in ASCII, so a game *like* it (or very different from it) can be built and managed comfortably:
- every visual choice exposed to the game: glyph sets, sizes, ramps, colors, per material and per object
- both render paths mixable in one scene
- tools and tests that keep the look stable

The engine and the Lanterns flagship stay original.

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

### The road to a full 3D ASCII game

Every milestone moves one flagship project forward: **"Lanterns"**, a small third-person ASCII action-RPG vertical slice modeled on the reference. It has a walkable night village with grass, lanterns, NPCs to talk to, simple combat, one quest, saving and sound. Each milestone ends with the slice visibly better, plus small focused examples.

**M4: GPU 3D pipeline + ASCII art direction** (the big step)
- `ae_gpu3d`: a wgpu scene renderer drawing into an offscreen G-buffer (color, depth, normal, emissive, material id, motion).
- The ASCII pass runs on the GPU: a compute shader picks one glyph per cell and writes the cell instances directly. Every M3 mode is ported, and the CPU `ae_raster` stays as the reference that tests compare against, and as the fallback for terminals and machines without a GPU.
- Textures (UVs, mipmaps, sampling) and materials: albedo, emissive, roughness, alpha cutout for leaves and grass.
- Many lights (forward+ / clustered), a shadow map for the sun or moon, and point lights with falloff.
- Atmosphere: distance fog, bloom/glow around emissive and bright cells, ambient darkness, color grading.
- ASCII art direction, which is what makes the reference look like itself:
  - per-material glyph sets and ramps (grass uses strokes, roofs use tile patterns, stone uses dense blocks), chosen through the material-id buffer
  - stroke direction taken from geometry (blade or tangent direction), not only from edges
  - temporal stability, so glyphs don't shimmer while the camera moves (hysteresis and motion-aware selection)
  - tiny-font presets (4×6, 6×8, 8×8) for 250+ column scenes
- Example: `night_garden`, the style test with ground, stones, lanterns, fireflies and a stand-in character.
- **Added after the main inspiration video:**
  - **Direct-to-window 3D:** `Gpu3D` shares the window backend's device and draws a 3D layer under the cell grid, with no readback. Required for surface glyphs, because the output is pixels.
  - **Surface glyphs** (world-anchored ASCII): a glyph atlas built from the font, with mipmaps, so far glyphs average into tone. Each material has a glyph mode:
    - a ramp chosen by lit brightness
    - or a fixed random "text" field weighted by brightness, like inscribed stone
    - plus a glyph size in world units
  - The glyph is chosen per glyph cell from the lighting at that cell, so it stays put while the camera moves and zooms. Each object chooses the surface-glyph path or the screen-grid path.
  - **Stroke grass:** instanced blades drawn as curved strokes, with wind sway and scattered flowers. M5 scales it up.
  - **Zoom range:** smooth camera zoom from about 2 px glyphs to large close-ups.

*M4 progress, step 1 (the GPU spike) is done:*
- [x] `ae_gpu3d::Gpu3D` uploads meshes once (`upload → MeshId`), queues `draw` / `draw_instanced` per frame (per-instance model and normal matrix plus a material index; materials and lights live in storage buffers), and renders a G-buffer: lit color in Rgba16Float with view depth in its alpha, and normal plus a material style id.
- [x] The GL backend can't copy depth textures (`DEPTH_TEXTURE_AND_BUFFER_COPIES` is missing), so view depth travels in the color alpha. That is accurate to about 0.04%.
- [x] The ASCII compute pass (`ascii.wgsl`) is a line-by-line port of all six CPU modes. Only the cells come back to the CPU, not the pixels. `render_ascii(grid, style)` covers the scene, and `ascii_from_raster` converts any `Raster`.
- [x] Tests: the GPU raster matches the CPU `Renderer3D` (0% coverage mismatch, color error 0.0002, normals dot 0.99996). GPU glyphs match CPU glyphs in more than 99.9% of cells in every mode, and colors match within 2/255. A naga test validates both shaders with line-numbered errors.
- [x] Quadrant mode's tie-break changed on both paths: the solid block goes first, and a split must beat it by 1e-4. Near-flat cells no longer flip from rounding, which also helps against shimmer.
- [x] `UV`s on `Vertex` (primitives generate them; OBJ reads `vt`), and `Camera3D::linear_depth` shared by both paths.
- [x] `ascii_shader` renders on the GPU by default (`g` toggles CPU/GPU). `bench3d` measures both paths.

Measured on the dev machine (Intel UHD 620, GL), 64 meshes, `cargo run --release --example bench3d`. The times include the synchronous readback:

| grid | mode | CPU | GPU |
|---|---|---|---|
| 120×40 | edges | 13.1 ms | 2.8 ms |
| 240×68 | edges | 43.3 ms | 6.0 ms |
| 240×68 | braille | 15.2 ms | 1.6 ms |
| 480×135 | edges | 147.9 ms | 17.9 ms |
| 480×135 | braille | 63.3 ms | 3.9 ms |

*Step 2, speed and textures:*
- [x] Edges mode now runs a separate per-pixel edge pass (one thread per pixel into a buffer) before the per-cell pass. At 480×135 it dropped from 17.9 to 10.8 ms, and at 240×68 from 6.0 to 3.4 ms. A shared-memory tiled version was tried and was *slower* on the Intel GPU (17 ms), because its texture cache already does that job.
- [x] Textures: `Texture` (RGBA8; `from_fn`, `checker`, `solid`, `load`; bilinear sampling with repeat; mip chain) and `TextureId`. Both renderers have an `add_texture` registry, and ids count from 0 on each, so one `Material` works on both. `Material` gained `texture`, `uv_scale` and `alpha_cutoff`. The GPU uses mipmaps; the CPU samples level 0.
- [x] Tests: the textured scene (checker floor, gradient cube, cutout panel) matches CPU and GPU (color error 0.0004, glyphs > 99.9% in every mode). Alpha cutout removes exactly the same pixels on both.
- [x] `ascii_shader` has a tiled floor and a wooden crate (`t` toggles them).

*Step 3, shadows and fog:*
- [x] `Shadow` (center, radius, resolution, bias, normal offset, strength) gives a shadow map for the first directional light: an orthographic depth pass from the light, then a 3×3 percentage-closer filter. Alpha-cutout surfaces cast cut-out shadows. On the GPU it is a depth-only pass. GL can't `textureLoad` depth, so each tap is a nearest-filtered compare sample, which gives the same math as the CPU's `ShadowMap::visibility`.
- [x] `Fog` (color, density, start) uses exponential distance fog.
- [x] The CPU `Renderer3D` now queues draws and renders in `end()` (the shadow map needs the whole scene first), so its frame is begin / draw / end, like the GPU path. The raster is read with `raster()`, which asserts in debug builds that `end()` ran. The exact coverage code is shared (`cover`) by the scene and shadow passes.
- [x] Tests: the shadowed and fogged scene matches CPU and GPU (color error 0.0003, the same glyph in 100% of cells), and checks that shadows actually darken the floor. CPU unit tests cover shadow visibility and fog.
- [x] `ascii_shader`: shadows on by default (`s`), fog (`f`). The shadow pass costs about 0.6 ms.

*Step 4, glow:*
- [x] `Style::glow: Option<Glow>` (threshold, radius in cell heights, strength, background). It works at cell level, as part of the ASCII look: each cell's brightness above the threshold is blurred over nearby cells (a separable Gaussian, wider in columns so the halo is round on screen). The glow is added to the glyphs' color and tone, and a tint is added to cell backgrounds, empty cells too, so a lantern lights the dark around it. Edge detection still reads the unglowed image, so glow makes no false edges.
- [x] GPU: three small per-cell passes (extract, blur across, blur down) before the cell pass; the tint comes back with each cell. Downlevel GPUs allow only 4 storage buffers per stage, so the ASCII pass now packs its data into one read-only table (ramp, glow weights, glyph shapes) and one scratch buffer (edge data, glow), plus the cells.
- [x] Tests: CPU halo test (spreads, is round on screen, warm light tints warm, far cells untouched). GPU matches CPU in every mode with glow on (glyphs ≥ 99.95%, colors and tints within 2/255).
- [x] `ascii_shader`: a glowing orb marks the purple light (`l` toggles glow). Cost: about 0.3 ms on the GPU, 1 ms on the CPU.
- [x] **Direct-to-window 3D (step 5):**
  - The window shares its device as a `GpuContext` (`Ctx::gpu`). With compute shaders available, it now asks for `downlevel_defaults` limits.
  - `Gpu3D::with_context` builds the 3D renderer on that device. `fit_pixels(view, Ctx::layer_px())` sizes it in screen pixels, and `render_layer()` returns a `Layer` texture that never leaves the GPU.
  - `Ctx::set_backdrop(layer)` draws it under the grid. Cells blend over it with their alpha: transparent cells show the picture, while glyphs and opaque backgrounds stay on top. Without a backdrop, the output is unchanged.
  - `Layer::create` also accepts textures painted on the CPU.
  - Tests: the backdrop composites correctly (clear, opaque, half-transparent and glyph cells). The layer on the shared device matches the read-back raster within 1/255, and its texture is reused while the size holds.
  - `ascii_shader`: `p` switches between ASCII and pixels. Cost: a 1920×1080 layer in 4.6 ms, 960×540 in 2.6 ms (`bench3d`, waiting on the GPU each frame).
- [x] **Surface glyphs (step 6):** world-anchored ASCII in the pixel output.
  - `Material::glyphs: Option<SurfaceGlyphs>` sets the glyph set, size (world or UV units), mapping, gain, jitter, ink and paper.
  - Mapping: `Box` projects from object space along the axis each surface faces most, so glyphs move and turn with the object. `Uv` follows the mesh UVs.
  - `Gpu3D::add_glyph_set(chars)` registers a set, sorted from the sparsest to the densest glyph by mean ink. All sets share a 256-layer mipmapped texture array (bundled font at 48 px, cropped to the inked band so rows pack like dense text).
  - Each glyph cell is lit once, at its center (found by inverting the screen-space derivatives), with texture color taken there too. That brightness picks the glyph; jitter spreads the pick for an "inscribed" look.
  - Far away, mipmaps fade glyphs into their exact average tone, with no flicker. Only `render_layer` draws them: the ASCII and read-back paths and the CPU renderer shade surfaces plainly, so the existing CPU-vs-GPU tests still hold.
  - Tests: glyphs appear only in the layer; moving the camera by 7 px moves the pattern by exactly 7 px (anchored); tiny glyphs average to the predicted tone within 3/255 and stay smooth; mip downsampling keeps mean ink.
  - `ascii_shader`: in pixels mode `u` toggles them (a ramp on the floor and the torus, varied text on the crate). Cost: 1.2 ms at 1080p (6.9 vs 5.7 ms for the layer, `bench3d`).
  - **Fuller and smoother (after testing):**
    - Each set is cropped to the box its glyphs ink and scaled to fill the cell, so rows pack tightly. The cell's shape is kept per set.
    - `add_glyph_set_weighted` thickens the strokes.
    - `ink` and `paper` are RGB colors. Since every glyph takes the texture color at its center, a painted texture colors glyphs one by one (moss over stone).
    - `GlyphMapping::Surface` lays glyph rows along the mesh UVs with sizes in world units (`Mesh::uv_world_scale`). The glyph count per UV unit is rounded, so rows wrap cleanly around a torus or sphere.
  - **Bloom for the pixel output:** `Gpu3D::bloom: Option<Bloom>` (threshold, radius, strength).
    - Light above the threshold is extracted at quarter resolution, blurred with a separable Gaussian (bilinear tap pairs), and added in the layer pass.
    - Tests: a warm halo around a bright orb, and nothing changes far from it.
  - Cost at 1080p (`bench3d`): layer 5.7 ms, + surface glyphs 7.6 ms, + bloom 9.0 ms.
  - **Fix: glyphs split down the middle on curved meshes.** The cell center moved the position and UV but not the normal, so pixels of one cell saw different light and picked different glyphs. The normal now moves to the center too. The paper between glyphs is lit per pixel, so it no longer steps at cell borders (a second lighting evaluation; re-measure the cost on an idle machine).
- [x] **Glyph sprites and stroke grass (step 7):**
  - `GlyphSprite` (position, size, color, phase, glyph) is one glyph standing in the world as an instanced quad. Static sets are uploaded once (`upload_sprites` → `SpriteBatch`, `draw_sprite_batch`); moving ones go per frame (`draw_sprites`).
  - `SpriteStyle` sets the glyph set, `Facing` (`Upright` turns around Y to the camera; `Camera` faces it fully), wind, cutout, tint, emissive, unlit and style id. Presets: `grass`, `glow`.
  - **Lean glyphs:** with `lean_steps`, the glyph is picked by how the sprite leans on screen. The set (`add_glyph_set_ordered`, kept in order) is read as rows from left lean to right lean (`\|/`, `(|)`, ``` `!' ```), so gusts visibly turn strokes as they pass.
  - `Wind` (direction, strength, gust size, speed, flutter) with `Gpu3D::wind` and `time`: traveling value-noise gusts plus a per-blade flutter. `Wind::at` is the same formula on the CPU, so other things can move with it (the meadow's embers drift with it).
  - `gradient` darkens roots so each stroke reads as a blade. `fade` thins sprites with distance (a stable per-sprite share, no flicker): far blades cost the most and show the least.
  - Sprites are lit once per vertex (one color per sprite), with wrap lighting since they are thin, plus shadows and fog. They write depth, normal and style id, so they also show in the screen-grid ASCII modes.
  - Tests: sprites stand where they should and are hidden by geometry in front; a steady wind to the right picks `/` and calm picks `|` (pixel-identical to forcing those glyphs); a static batch draws exactly like per-frame sprites; `Wind::at` pushes along its direction and varies over the field.
  - Example `meadow`: a night field of 90k stroke blades with flowers, a mossy inscribed pillar (surface glyphs, `Surface` mapping, moss texture), a campfire of glowing glyph flames and embers with a flickering light, fireflies, a glyph moon, fog and bloom. Drag to orbit, wheel to zoom; `w` cycles calm, breeze and gale.
  - Cost at 1080p, measured on a busy machine: grass about 5 ms in a wide view, 9 ms close up; the whole meadow 16–22 ms. Still to do: cheaper close-ups (overdraw) and density LOD in M5.
- [x] **Many point lights (step 8):**
  - Clustered culling: the view is cut into 32×18 screen tiles × 48 depth slices (logarithmic), and each cluster lists the point lights that reach into it. Lights cost by how many touch a pixel, not by how many exist (`MAX_LIGHTS` is now 4096).
  - Lists are built on the CPU each frame: the light sphere's slab per slice is projected to a tile rectangle, then each tile's box is tested against the sphere. Tile edges are kept as lines in depth, and the box distance splits into depth, column and row parts, so lights near the camera (covering most tiles) stay cheap: 12 → 4 ms of CPU for a close-up full of fireflies. Any stage can find a point's list with `cluster_index` (fragments, the glyph-cell centre, sprite vertices). A guard band past the screen edge covers points shaded just outside it.
  - Directional lights stay in a plain loop ahead of the clustered point lights; the shadowed light is still the first directional one.
  - `Stats::point_lights` (lights in view) and `Stats::light_refs` (list entries) show what culling left.
  - Cost-driven changes: a squared-distance reject and an inlined light loop (about 2× faster on the Intel GPU); `shade` has one call site in the fragment shader; sprites are drawn before meshes, so ground hidden by grass fails the depth test instead of being shaded.
  - Tests: every point a light reaches finds that light in its cluster (perspective and orthographic cameras, 20k random samples) and lists stay short; 400 colored lights on the GPU match the CPU reference, which tries every light at every pixel (a deliberately broken culler fails this test).
  - **Sprite lighting pass:** a compute pass lights each glyph sprite once per frame (at its middle) into a per-draw slot of a light buffer, which the vertex shader reads as a second instance buffer. Before, every one of a sprite's 6 vertices ran the whole light loop: 540k loops a frame for the meadow's grass, now 90k. Its bind layout leaves out the materials to stay within 4 storage buffers per stage.
  - **`Gpu3D::render_scale`:** the 3D renders at a share of the window's pixels and the layer pass upscales it smoothly (bilinear; exact at 1). 75% costs about 55% as much, 50% about 30%. It is the biggest lever on a weak GPU and the hook for dynamic resolution.
  - Tests: half scale still fills the window layer and differs from full by under 1/255 on average, and full again is exact; a point light brightens only the sprite near it; a batch drawn twice in one frame keeps each draw's own lighting (a deliberately shared slot fails this).
  - Meadow: 140 fireflies each carry a light that pools green on the grass as they blink; the hottest embers light the ground under them. `l` toggles the small lights; `r` cycles the render scale (100/75/50%, 75% by default); the top bar counts the lights in view.
  - Cost at 1080p (busy machine) with all the small lights: full scale 21 ms wide and 25 ms close up (it was 25 and 38 before the lighting pass and the faster lists); 75% scale 13 and 19 ms; 50% scale 10 and 12 ms. What remains is the GPU's raw rate (about 1 ns per light per pixel on the UHD 620) and surface-glyph materials lighting two points per pixel.
- [x] **Ground field (step 9):** grass treated as one layer instead of 90k separate blades.
  - `GroundField` (`Gpu3D::field`): a square grid laid over the ground (centre, size, resolution, height), simulated on the GPU every frame in two compute steps.
  - **Bend, like a thin fluid:** each cell is a spring pulled toward the wind's gusts plus any trampling, with damping and a coupling to its neighbours that carries ripples across the field. `Gpu3D::push_field(FieldPush { at, radius, strength, dir })` pushes outward (a foot, a blast) or along a direction (a cart, a spell); trampled grass recovers at `recovery` per second. Tunable: stiffness, damping, spread, wind gain, max lean.
  - **Light per cell:** all point lights are summed per cell once a frame, at grass height (wrapped, for thin blades) and at the ground (for an upward normal). Grass with `SpriteStyle::field` and materials with `Material::field_lit` read one texel instead of looping over the lights. The CPU renderer ignores the flag and lights as usual.
  - **Follows the camera or player:** move `center` and the state scrolls by whole cells, so trampled spots stay put in the world.
  - Blades on the field take their bend from it, plus their own flutter; off the field, or with no field, the plain wind. `SpriteStyle::grass` turns the field on.
  - Engine changes: the wind splits into traveling gusts (which the field follows) and per-blade flutter. Group 2 became the environment group: shadow map plus field state and light maps, ping-ponged. The field shader is `scene.wgsl` + `sprites.wgsl` + `field.wgsl`.
  - Tests: field-lit ground matches per-pixel lighting with 60 lights (mean 0.03/255, worst 3/255); a push left of a blade makes it lean away and pick `/`; moving the centre keeps the bend in place (a field that ignores the scroll fails); left alone, grass recovers to `|`.
  - Fix found by the scroll test: the scene was reading the field state one step old.
  - Meadow: the ground and grass use the field. A wandering `@` with a lantern tramples a trail that slowly recovers; `e` sends a shockwave out from it.
  - Cost at 1080p (busy machine): wide 17.6 ms at full scale and 11.9 ms at 75%; close up 25.8 and 15.8 ms. The field steps themselves (256², two compute passes) are not timed separately yet.
- [x] **Fluid field and winds (step 10):** the ground field generalized into layers on one grid, all driven by the same winds and pushes.
  - **Several winds:** `Gpu3D::winds: Vec<Wind>` (up to `MAX_WINDS` = 4; they add up). Each wind can roll in waves: `waves` (0 = patchy gusts, 1 = long crests sweeping across the field like swells on water, meandering through a slow noise) and `wavelength`. The whole pattern rides downwind at `speed`. `Gpu3D::wind_at` is the CPU twin for particles, leaves or cloth.
  - **Layers:** `GroundField { grass: GrassLayer, water: WaterLayer, soft: SoftLayer, .. }`. Pushes pick their layers: `FieldPush::radial(at, radius, strength).on(FieldLayers::WATER)`.
    - Grass: the bend from step 9.
    - Water: the wave equation (speed kept below what the grid can carry). Pushes splash rings that spread: down in the middle and up in a rim, adding up to zero, so splashes move water without removing it (the first version sank the pond a little with every stone). The rim needs at least 3 cells to cancel out on the grid, so water splashes are widened to that (same total push), and a gentle pull toward the rest level settles any drift left over. `max_height` is a hard limit on crests and troughs (a crest reaching it stops dead), so no push can tear the surface apart: the meadow's shockwave once threw the whole pond up into a wall. The gusts stir chop (centred, so the level does not creep); each wind adds two analytic swell trains along it, so crests travel with the wind.
    - Soft ground (snow, sand, mud): pushes press dents that slowly fill (`fill`) and slump into their neighbours (`slump`).
  - **Surfaces:** `Material::field_surface`: `Solid`, `Water { reflect }` (rises and falls, normals from the field per pixel, so ripples finer than the mesh still show; mirrors the `reflect` sky color more at grazing angles, Fresnel, so every ripple changes the light and the glyphs) or `Soft { depth }` (sinks up to `depth`). Use an upward-facing, finely divided mesh. The CPU renderer draws them flat.
  - Engine changes: the field simulation is split into two bind groups (simulation, light maps) to stay within 4 storage textures per pass. The environment group gained the dents and water textures. Grass on the field no longer works out the wind it would ignore.
  - Tests: crests roll downwind at the wind's speed; calm water is flat, and a stone's ripples spread outward (mean radius 12 → 30 px over half a second); a water-only push leaves soft ground alone, a soft push dents it by exactly `depth`, the dent stays with no fill and fills back with fill on; a blast-sized push (strength 300) keeps the water within `max_height`, which without the limit flew 73 units.
  - Meadow: a pond in a bowl dug into the ground, in the opening view, with a bonfire on its far shore whose light falls across the water (the water is lit per pixel, not from the field's diffuse-only light map, so the fires and the moon glint in it); `p` makes the walker throw a stone (an `o` flying in an arc, a splash of droplets, rings spreading to the shore); water bugs tap the surface now and then; `x` adds a second, gusty crosswind; `e`'s shockwave flattens grass and only sends a wave in from the pond's near shore when its front arrives; the gale rolls long crests through the grass.
  - Cost: the water and dents add nothing measurable (each part switched off changes the time within the ±2 ms noise of this machine). Measured back to back, the step-8 scene ran at 15.4 ms and this one at 16–17.5 ms (1080p, 75%).
- [x] **Screen-grid stability and tiny fonts (step 11):**
  - **Hysteresis:** `Style::stability` (on by default). Each cell keeps last frame's choice until a new one wins by `margin`:
    - ramp level (kept within half a level plus the margin);
    - an edge glyph (stays with fewer edge pixels) and its direction (within the margin of its sector);
    - shape glyph and quadrant split (kept while their error is within the margin of the best);
    - braille dots (a dot turns off below the threshold minus the margin, on above it plus the margin).
  - **Motion-aware release:** a cell whose mean inverse depth jumps by more than `release` (a silhouette passes, new content) picks afresh at once, so motion doesn't smear.
  - **CPU and GPU:** `ascii::draw_stable` with an `ascii::History` (CPU); the GPU pass keeps its memory in its cell buffer, so `Gpu3D::render_ascii` just has it. `ascii::draw` and `Gpu3D::ascii_from_raster` still pick afresh every call (`ascii_from_raster_stable` remembers). Memory resets itself when the grid size, mode, ramp or glyph set changes.
  - **Tiny fonts:** `FontSpec::tiny_4x6()` and `tiny_6x8()` (`AE_FONT=4x6` / `6x8`) next to the 8×8: printable ASCII drawn for the engine, box, block and braille glyphs procedural. At zoom 1 on 1080p: 480×180 and 320×135 cells.
  - Tests:
    - a brightness hovering at a ramp threshold flips every frame without memory and never with it, while a real change still comes through;
    - a depth jump releases;
    - the first frame matches `draw` in every mode;
    - the GPU matches the CPU frame by frame over a turning camera in every mode (over 99.5% of cells; a GPU ignoring its memory fails);
    - glyph changes over that sequence fall 40–50%; through `render_ascii` while orbiting slowly, 55 → 13 (ramp) and 87 → 18 (edges);
    - memory is dropped after a mode change or a resize;
    - the tiny fonts cover printable ASCII with no two glyphs alike.
  - Cost: within noise (`bench3d`).
  - `ascii_shader`: `h` toggles hold; `donut3d` and the CPU path use `draw_stable`.
- [x] **Style-test scene (step 12): `night_garden`.** A meadow of stroke grass climbs to a flat hilltop where a ring of mossy stone pillars (two carrying lintels, two broken, one fallen) stands round a fire; far hills, stars and a glyph moon behind. A stand-in figure (body, head and swinging limbs in fine cloth glyphs) carries a lantern up the trail and round the fire, trampling the grass; a follow camera opens on the whole valley and glides in.
  - **`Heightmap`** (`ae_raster::terrain`): heights on a grid; the ground mesh, height and normal anywhere (to stand figures, grass and props on the ground, or keep a camera above it).
  - **Field terrain:** `Gpu3D::set_terrain(Some(&heightmap))`: the ground field takes its light on the slopes, facing their way. On a hilly test ground, field light vs per-pixel light went from 7.5/255 (taken flat) to 0.02/255.
  - **`Follow`** (`ae_raster::camera`): an `Orbit` whose target, distance and turn ease toward a moving subject. Zoom eases in log space, so wide → close moves at an even pace. It can swing behind the subject's heading, and the orbit stays free to turn by hand.
  - **Sky:** `Material::fog` and `SpriteStyle::fog` (on by default). The moon and the stars switch it off, so fog doesn't swallow them.
  - In the example: the camera rises to see over hills between it and the figure (quickly up, slowly down). Arrows/WASD walk relative to the camera, and the figure takes its trail again after a few idle seconds. `1 2 3`: wide / mid / close shot; `c`: cinematic.
  - Cost: about 20–22 ms a frame at 1080p and 75% scale, measured headless with readback, on the dev machine's Intel UHD 620; comparable to the meadow. The grass costs about 3 ms.
  - **Next to the fire it slowed down:** there every pixel on screen is a glyph surface (paving, pillars, ground) or close-up grass. It is limited by pixel count: headless at the fire, 44 / 32 / 19.5 ms at 100 / 75 / 50% scale. No single part is to blame; fewer lights, sparks, bloom or shadow taps changed nothing beyond noise.
  - **`DynamicScale`** (`ae_gpu3d`): dynamic resolution. It steps `render_scale` down by 5% when frames average over 110% of the target time and back up after a few seconds with room, so render targets are remade only now and then. `night_garden` uses it by default (`r`: auto / 100 / 75 / 50%). After a step up that fails at once it waits twice as long before trying again: without that, a steady heavy view changed scale 30 times a minute, each a small hitch; now at most 6. Tests: a scene costing 40 ms at full scale settles at 60–65% with at most one step of bounce, rarely changes after that, climbs back to 100% when light, and stays within its limits.
  - **Frame pacing (the real cause of the choppiness at the fire):** the loop runs on a 60 Hz CPU timer and never waited for the GPU. When the GPU fell behind, work piled up in the driver, which stalled at random. Frames reached the screen unevenly while the fps count and `dt` (CPU loop times) still read about 60, so `DynamicScale` never saw it either. The window backend now waits, after each frame, for the GPU to finish the frame before it (at most about one frame queued ahead, skipped presents included). A slow GPU then slows the loop evenly, and `dt`, fps and dynamic resolution see the true frame time.
  - **Glyphs on stretched objects:** a mesh's glyph cells used one average of the object's scale, so a cylinder stretched tall got glyphs sized wrong. Now each UV direction is measured on its own (`Mesh::uv_axes`), so glyphs keep their world size. The ruin's glyphs are also finer: 0.05 on the pillars, 0.08 on the paving.

Scene rendering plus readback is about 4 ms at 1920×540 px. Drawing cells straight from GPU memory (a device shared with the window backend) would remove the readback wait. That is postponed: the pipeline already fits the frame budget at the target sizes.

**M5: Assets and animation**

Progress:
- [x] **glTF 2.0 import (`ae_asset::Model`).** Meshes (positions, normals, UVs, vertex colors), materials (base color, emissive, alpha cutout, double-sided, unlit; roughness maps to the highlight), textures, the node hierarchy, skins and animation clips (step, linear and cubic-spline keys). Uses the `gltf` crate. Test models: the Khronos Fox and Rigged Figure in `assets/models/` (credits in `CREDITS.md`).
- [x] **Models on the GPU.** `Gpu3D::upload_model`, `draw_model`, `draw_model_with` (restyle each material, e.g. add surface glyphs, keeping its texture), and `update_mesh` (rewrites the vertices in place; glyph sizes stay those of the first upload so surface glyphs don't swim as a mesh bends).
- [x] **Skeletal animation (`ae_asset::Pose`).** Sample clips (looping), blend poses for cross-fades, joint matrices, `skin_mesh` (CPU, the reference). `Gpu3D::draw_model_posed` draws a model in a pose. One pose per `GpuModel` per frame: copy the model per character.
- [x] **`model_viewer` example.** The Fox trots a circle through grass in fur glyphs, cross-fading between clips; ground speed comes from the clip's planted feet so they don't slide. Takes any `.glb` path.
- [x] **Screen glyphs (`GlyphMapping::Screen`), the reference look on objects.** In the reference game, objects (the character, stones, roofs) are drawn as tiny glyphs in level rows on a fixed screen grid: rows stay level on a leaning stone, brightness picks each glyph (letters in the middle of the ramp), the texture colors it, the dark side falls to black. `size` is the glyph height in output pixels (kept under dynamic resolution). Default look in `model_viewer`.
- [x] **GPU skinning.** A compute pass bends each skinned primitive with its joint matrices and writes straight into the vertex buffer the renderer draws, before shadows and the scene pass, so every pass and look sees an ordinary mesh. Bind pose and weights are shared; `Gpu3D::copy_model` gives another character its own vertex buffer and joints (`model_viewer`: n for a pack of 1 / 8 / 32 foxes). Tested against `skin_mesh` (the CPU reference) pixel for pixel. 32 foxes: 0.06 ms of posing on the CPU, where CPU skinning would add 1.4 ms (the Fox is low-poly; the gain grows with vertex count).
- [x] **Grass at scale: sprite fields with a density level of detail.** `Gpu3D::upload_sprite_field` cuts a field into square chunks and sorts each by the blades' stable random rank; `draw_sprite_field` skips chunks out of view and sends each the blades its nearest point keeps. `SpriteLod`: every blade nearer than `full`, then a share falling with the square of the distance (the same number of blades per screen pixel at any distance), none past `far`; kept blades widen to cover for dropped ones. The GPU thins blade by blade with the same rank, an integer hash of the position's bits that is identical on CPU and GPU, so the chunks never lose a blade the GPU keeps (tested pixel for pixel) and there are no seams. `model_viewer`: a million blades, 7.1 ms a frame on the UHD 620 at 1280×720 (61k sent) against 16.5 ms with culling alone (369k); `l` toggles.
- [x] **Our own figure, built in code.** `ae_asset::Rig` builds a skinned `Model` in code: bones as segments, parts skinned to the nearest bone with a smooth blend at joints, clips written as functions (`Model::clip`, sampled into keyframes). `Mesh::lathe` (surfaces of revolution) shapes the parts. `ae_asset::Humanoid`: a robed wanderer in hard-edged stripes, with idle, walk and run; the gaits keep the supporting foot on the ground (the hips drop as the legs spread). `Model::stride` measures any clip's planted-foot speed, so a character can move at any speed with its clip in step. Many of them: the rig merges parts sharing a material into one primitive (colors as vertex colors), so the figure is 2 draws, and every character's joints go up in one buffer per frame (one upload per part was the main cost on GL). 32 figures with shadows: 14.9 → 6.1 ms a frame. In `night_garden` it replaces the box walker (idle blending into walk, the lantern hanging from its right hand); `model_viewer figure` shows it.
  - More folk and beasts from the same rig: `Humanoid` grew proportions (head size, pointed ears, build), eyes, optional hair, a held sword or club, and an Attack clip (wind-up, strike, step in); `Humanoid::goblin()` is a short, stocky, big-headed one with a club. `ae_asset::Quadruped` is a four-legged animal (pelvis, spine, chest, neck, head, a four-bone tail, legs of three bones) with Idle (sniffing, tail sway), Walk (one foot at a time), Run (a bound, the back flexing) and Attack (crouch, lunge, bite), at the same clip indices (`humanoid::clips`); `Quadruped::rat()` and `wolf()`. Paws stay level and the lowest one on the ground.
- [x] **GPU particles.** `Gpu3D::add_particles(&ParticleEmitter)` makes a system of a fixed number of slots; each lives, dies and is born again at its emitter (point, sphere, disc or box; a cone of launch directions). A compute pass moves them (speed, gravity or buoyancy, drag, noise swirl, carried by the same wind as the grass) and writes them straight into a glyph sprite batch, drawn with any `SpriteStyle` by `draw_particles`, so the CPU sends only a uniform per system. Colors and size go from birth through mid-life to death; glyphs step through the set over the life (`*+.` for a cooling spark), and brightness can flicker. Presets: `flame`, `embers`, `fireflies`, `sparks` (a one-off `burst_particles`). `set_particles` moves or changes an emitter. Tested: flames rise, a burst comes and burns out, the wind carries them. `model_viewer` has a campfire in the middle of the circle with its light flickering, embers on the wind and fireflies over the meadow.
- [x] **Clip player, events, root motion (`ae_asset::Player`).** `play` fades to a clip, optionally in step with the one playing (`Play::synced`: a walk turns into a run on the same foot), at any speed, looping or once. Layers go over the base one through a node `Mask` (`Model::mask(node)`: a node and everything under it), e.g. an arm waving over a walk; a one-shot on a layer fades out by itself. Clips carry named events (`AnimEvent`, with an optional node); `Model::mark_footsteps` finds where each foot of `Model::feet` lands (leaf joints near the ground: a fox's four paws, a figure's two feet), and `update` reports the events played past. With `root_motion(node)` the root's movement along the ground is taken out of the pose and returned, for the game to move the character by. `model_viewer` runs each character on a player, and footsteps kick up dust (`ParticleEmitter::dust`); in `night_garden` the figure fades between standing and walking, the walk playing at its ground speed, its steps raising dust, and the fire's flames and embers are GPU particles (the hand-animated ones are gone).

- [x] **Asset manager (`ae_asset::Assets`).** `load::<T>(path)` gives a `Handle<T>` at once (the same for the same path and type) and loads on worker threads; `get` has it once it's there, `state` says loading / ready / failed. `update` (once a frame) reports `AssetEvent`s: loaded, reloaded, failed. Hot reload: files are checked for changes every 0.4 s and loaded again; a reload that fails (half-saved, broken) keeps the last good version. Models, textures, text and bytes out of the box; `Asset` for more; `add` keeps code-made assets under a handle. No new dependencies. `model_viewer` loads its model this way: export again from a modeller and it updates (the old model's GPU memory is freed).
- [x] **ASCII art in the world (`AsciiSprite`).** `Gpu3D::upload_ascii(&[Grid], &Font)` draws each grid (glyphs with foreground and background colors, the same as 2D art) into a texture, one per frame; `draw_ascii` stands it on a quad, lit like any surface (or unlit to glow), two-sided, cut out where cells are transparent so art stands free of its rectangle. `billboard` turns it to the camera (`Facing::Upright` for signs and creatures, `Facing::Camera` for floating marks); `placed` fixes it on a surface; `frame_at` plays the frames. `upload_ascii_weighted` thickens every stroke by a weight in font pixels (fractions blend in), like glyph sets' weight. `bake_ascii` is the CPU bake on its own. Art without a background is only thin strokes, which ordinary mips average under the cutout until it vanishes (0 px at 9 m): its textures are `Texture::cutout`, whose mips keep the strongest alpha, so far art reads bolder instead (also for leaves and fences). `night_garden`: a signpost with a box-drawn board beside the trail, and a cat by the fire flicking its tail and blinking.
- [x] **Shader hot reload.** `Gpu3D::watch_shaders(dir)` reads the `.wgsl` files from a folder (`Gpu3D::SHADER_SOURCE_DIR`: this crate's `src`, while developing) instead of the built-in copies; `poll_shaders` (once a frame) notices a change and `reload_shaders` rebuilds every pipeline (scene, shadows, sprites, sprite light, ground field, skinning, particles, ASCII, layer and bloom) without touching anything else: meshes, textures, particles and the ground field carry on. Each program is checked with naga first, so a typo comes back as `file.wgsl:line: message`; a shader that parses but doesn't fit the bindings is caught by a wgpu error scope; either way the running pipelines are kept. Fresh pipelines are built the usual way and swapped in (wgpu treats identical bind group layouts as one, so every existing bind group works with them). `model_viewer` and `night_garden` watch the shaders and show "shaders reloaded" or the error until it's fixed. Tested: an edit shows, a typo names its file and line, a wrong binding is refused, rendering never stops.
- [x] **Freeing GPU memory.** `free_mesh`, `free_texture`, `free_sprites`, `free_sprite_field`, `free_particles`, `free_ascii`, `free_model` (a copy frees only its own bent vertices; the original frees what its copies share). A freed id draws nothing from then on, and ids aren't reused, so a stale one never draws something else. Freeing a sprite batch also drops its cached lighting bind group (which would keep the buffer alive). `Gpu3D::resources()` counts what's on the GPU, to find what isn't freed. Tested: copies and originals free their own parts, freed ids draw nothing while live ones draw on, reloading a model 20 times leaves the counts flat. `model_viewer` frees the old model on a hot reload.
- [ ] Baked caches.
- [~] **Closing target: 1M blades + several animated characters at 60 fps at 1080p.** Met with automatic resolution, not yet at native 1080p (carried to M12). The benchmark scene (`crates/ae_gpu3d/tests/bench.rs`, run with `cargo test --release -p ae_gpu3d --test bench -- --ignored --nocapture`; `AE_BENCH_MAX_MS` makes it a guard) renders `model_viewer`'s meadow headless at 1080p with the camera circling the walkers, frames pipelined as in the app. On the UHD 620: 8 figures 16.9 ms (59 fps), 32 figures 19.3 ms (52 fps), 8 figures at 80% internal resolution 13.0 ms (77 fps). In the window (which adds showing the frame): 8 figures 48–60 fps, 32 figures 41–52, at 100%. Costs, from switching parts off: grass ~5 ms, figures ~2.5, soil glyphs ~1.5, shadows ~1.5 (four filtered lookups instead of nine nearest ones: same 3×3 footprint, about 1 ms less). Lesson: benchmark pipelined frames from a moving camera; waiting for the GPU after each frame adds the CPU's ~6 ms to the GPU's time, and one fixed view misses the heavy angles.

Plan:
- `ae_asset`: an asset manager with handles, async loading, hot reload of textures, models and shaders, and baked caches.
- glTF 2.0 import: meshes, PBR materials, textures, scene hierarchy, cameras and lights.
- Skeletal animation: skinning on the GPU, clips, blending and cross-fades, events (footsteps), root motion.
- GPU instancing for grass, foliage and rocks: 1M+ stroke blades with flowers, wind sway, LOD and distance fade. Moss and vines on surfaces.
- Particles on the GPU: flames, embers, sparks and fireflies in surface-glyph style.
- 2D ASCII sprites and animations placed in 3D as billboards (bridges to the M10 editor).
- Example: an animated character walking through an instanced grass field at 60 fps.

**M6: World and scene architecture**
- [x] The ECS: `ae_world` uses `bevy_ecs` 0.20 standalone (re-exported, and in the prelude so games derive `Component`/`Resource`/`Message` without a dependency of their own). `Sim` holds the world and runs, each frame: startup once, the fixed-step schedule as often as time says, the frame schedule, then transform propagation and message rotation. Messages (`Sim::add_message`) reach readers in either schedule exactly once.
- [x] Transform hierarchies: `Transform` (local translation, rotation, scale; `looking_at`, local-axis rotation, `lerp`) under bevy's `ChildOf`/`Children`; `GlobalTransform` computed from the roots down once a frame; `world_transform` for an exact value mid-frame. Despawning a parent takes its children.
- [x] Time: `Time` with fixed step (60 Hz default), pause, time scale, step-once while paused, real time alongside game time, and a cap of 8 steps a frame (a long stall slows the game instead of freezing it). `Interpolated` entities are drawn between the last two steps by `Time::alpha`, so a 5 Hz simulation still moves at the screen's rate; `snap` after a teleport.
- [x] Drawing a world: `MeshDraw` (mesh + material) and `LightSource` (a light carried by the entity) components, `Hidden` (hides a whole subtree, lights included), `draw_world` (same mesh and material go in one instanced draw). `examples/caravan.rs`: a cart with turning spoked wheels and a swinging lantern whose light travels with it, round a windmill with turning sails; fixed rate 60/20/5 Hz, interpolation on/off, time scale, pause and single steps, follow camera.
- [x] Everything the renderer draws as components: `ModelDraw` (glTF or built models, an optional glyph look) with `Animator` (a `Player` advanced by `animate`, root motion into the `Transform`, clip events as `AnimationEvent` messages carrying the node's world position: footsteps land where the foot is), `AsciiSpriteDraw` (billboard or placed, frame sequences), `ParticleSource` (an emitter following its entity, bursts), `SpriteFieldDraw` (grass fields), `FieldPusher` (pushes the ground field where the entity goes). `Sim::add_animation` wires the animation. The caravan example became a full scene in these: a walker leading the cart through 120k blades of grass that part under its feet and the wheels, footstep dust, a lantern with flame and flickering light, a campfire with embers, the ASCII cat, fireflies, a tapered windmill with latticed sails, trees and pines, bloom and fog, automatic resolution: 512 entities. Lessons: 300k blades in a 13.5 m circle (4.5× the meadow's density) cost the 60 fps for no visible gain; and brightness picks glyphs, so a fast, deep light flicker swaps the glyphs of every lit surface each frame (big glyphs make it glaring): keep fire flicker gentle and slow, glyphs small near lights.
- [x] `FlyCam` (`ae_raster`, beside `Orbit` and `Follow`): a free-flying camera, input-agnostic (move axes and mouse turns in, eased velocity, speed by the wheel); the caravan switches to it with `v` (W A S D / arrows, E / Z up and down, works while paused).
- [x] Prefabs and scenes saved as RON (`ae_world::scene`): a `Prefab` is a tree of entities (names, transforms, components, children) outside any world; `SceneRegistry` captures one from a world (`capture`, or `capture_world` for every root), saves and loads RON, and copies spawn as is, placed (`spawn_at`) or under a parent. Only registered components are saved (the engine's `MeshDraw`, `LightSource`, `FieldPusher`, `Hidden` come registered; games add theirs with serde derives, `ae_world::serde` re-exported). Registry ids (meshes, glyph sets, textures) are written by name (`ae_raster::names`), since their numbers depend on load order. Optional fields are written bare, defaults left out on both sides, and errors name the line, the field and what's registered. The caravan's waymarkers come from `assets/prefabs/waymarker.ron`; `p` saves what scenes can hold (211 entities, 181 KB: the land, road, trees, rocks, windmill, moonlight) and `l` reloads it and the waymarker prefab, so either file can be edited by hand and seen at once; a file with a mistake changes nothing and shows where it is. A test checks save then reload gives back the same world.
  - [ ] Characters, ASCII sprites, particles and grass fields in scenes: they hold loaded assets (`Arc<Model>`, `Arc<AsciiSprite>`, a particle system), so they need asset names, as meshes have, or a recipe a file can describe.
  - [ ] Reload in place: when a prefab's file changes, update its live copies (hot reload, with M11's editor).
- [x] Terrain: heightmaps, splatting, holes; painting comes in M11.
  - Splatting in glyphs: `Heightmap::splat_mesh` writes up to four layer weights into the vertex colors from any rule (height, slope, noise, a painted map; `smooth_band` helps); a material's `Splat` gives each layer a glyph set, color and gain. Each glyph cell picks one layer by the weights at its center, so soil frays into rock glyph by glyph, while the color between glyphs blends smoothly. The CPU renderer blends the colors.
  - Holes: `Heightmap::dig` leaves the mesh open (wells, pits, cave mouths); `is_hole` for gameplay.
  - Standing on it (`ae_world::ground`): a `Terrain` resource and `OnGround { offset, tilt, span }`, applied by `Sim` before transforms. The height goes into the `Transform`; the lean to the slope only into the world transform, so a game setting its own rotation each step never fights it, and children follow. Saved in scenes.
  - The caravan: rolling hills with the windmill on a rise, the road graded flat across, level clearings, a level platform for the windmill, a well dug into level ground at the rise's foot (shaft, water, stone courses, a swinging bucket), four ground layers (soil, dirt, rock, moss), grass only where it grows, the cart leaning on the slopes, waymarkers standing on the ground from their prefab.
- [x] Large worlds: streaming, culling, a spatial index.
  - Frustum culling (`Gpu3D::cull`, on by default): each mesh instance's bounds are tested against the camera, and what's out of view is skipped unless it may cast a shadow into view (within the shadow map's reach). Skinned meshes are never culled (the GPU moves their vertices away from the bind pose); `update_mesh` refreshes bounds. `Stats::culled` counts the skipped ones.
  - Any ground: `ae_raster::HeightField` (a `Heightmap` or any `Fn(x, z)`, so the land can be endless and procedural); `Terrain` holds one, so `OnGround` works the same on either. `chunk_mesh` builds a square of terrain in world coordinates (glyphs, textures and light run on across seams), with normals sampled the same at every detail and skirts that hide cracks between fine and coarse neighbours.
  - Streaming (`ae_world::stream::TerrainStream`): chunks around a focus, built on worker threads nearest first, detail by distance (`ChunkLod`, with slack so a chunk on a boundary doesn't flip), a cap on uploads a frame, chunks dropped behind. Near chunks are populated by a callback (seeded by the chunk's key, so a chunk always gets the same trees), and that content goes with the chunk.
  - `SpatialIndex` (a grid hash) of `Indexed` entities, kept by `Sim` after transforms (moves, additions, despawns): `within(center, radius)` nearest first, `nearest(center, radius, n)`.
  - `examples/expanse.rs`: an endless land at night streamed around a fly cam with a self-flying tour: rolling hills, ridged mountains, rock on steeps and snow up high in four splat layers, woods with clearings (pines higher up), rocks, lantern posts; the six lanterns nearest the camera lit through the index. 578 chunks out to 400 m, ~8k entities in the 60 near ones; culling skips two thirds of the instances (951k → 408k triangles, 25 → 21 ms at 1080p headless, measured with a browser open).
  - Shadows over big views: they fade out toward the shadow map's edge (`Shadow::fade`, a quarter of the radius by default) instead of stopping at a line, and the map snaps to whole texels as its center moves, so shadow edges don't crawl. The expanse centers its 120 m map ahead of the camera, where it looks.
  - [ ] Occlusion culling (mountains hiding what's behind them): with M12's GPU work (a depth pyramid from last frame's depth).
- [x] The 2D toolkit (M2) runs inside the ECS too, so grid games and 3D games share one architecture (`ae_world::grid`, wired by `Sim::add_grid::<Tile>()`).
  - The map is a `GridMap<T>` resource of the game's own tiles (`Tile`: opaque, walkable, look, interest when zoomed out, fills when zoomed in). Entities have a `GridPos` and a `GridGlyph` (glyph, colors, z); `BlocksMove` and `BlocksSight` mark creatures, doors, boulders.
  - `GridIndex` (kept by `Sim`) says what's in each cell; `passable` checks the map and blockers. A `Viewer` gets symmetric field of view and memory, recomputed only when it moves, the map changes or something blocking sight moves. `GridLight`s (color, radius, flicker) fill `GridLighting` each frame, walls casting shadow, limited to an area (the camera's). `GridParticles` move in real time between turns.
  - Turns: a `turn` schedule run by `Sim::turn()` when the player acts; index, views and light are current right after it, so the next turn's rules see its result. Frames keep running in between (flicker, particles, glides).
  - `draw_grid` draws it through a `Camera2D` as the viewer perceives it (lit in view, dim memory, entities only where seen, zoomed in and out like the M2 demo), `GridStyle` for the memory and entity look.
  - 3D: with a `GridSpace` (cell size, origin, glide), entities with a `GridPos` and a `Transform` stand at their cell in 3D and glide when they step, so one world can be drawn as a grid or in 3D. Grid components save in scenes (colors as `"#rrggbb"`).
  - Drawn as 2D art (`ae_world::grid_art`): a `GridArt` paints each tile as a block of glyphs from a `TileSpot` (the tile, its neighbours, a stable hash, the time), so walls show a brick face where open ground lies below and their top elsewhere, floors get pebbles and shadows under walls, water ripples. Creatures are multi-cell ASCII sprites (`SpriteSheet` of `Clip`s from `art` / `art_bg`: glyph rows, color keys, solid backgrounds) played by `GridSprite` (idle, walk while sliding, `play_once` for attacks, mirrored when facing left) and moved smoothly by `GridSlide`. `draw_grid_art` paints row by row, so the lower figure stands in front, with the same field of view, memory and light (blended across a tile's cells).
  - Legible glyphs in 3D: glyphs under ~10 px stop reading as characters and turn into stripes and noise, and a gain that saturates every cell to the densest glyph hides the light. The crypt's surfaces use 13–15 px glyphs at the 2.5D zoom, a gain that keeps density following the light, and glyph sets of shapes that read (`~ = + %`, not just `.,'`). `GlyphMapping::World`: Box's projection from world space, one glyph grid across every tile, wall block and terrain piece (no seams, no pattern repeated per piece).
  - Made of glyphs, not printed on surfaces: glyphs over a continuously lit "paper", anchored to each object, read as textured surfaces. The crypt's 3D views draw every surface into one fixed screen grid (`GlyphMapping::Screen`, 12 px cells, paper black), so the picture is glyphs on darkness and the shapes slide under the grid; density follows the light, bodies use a ramp with no blank so they stay solid in shadow. Walls and floor must differ in glyph shape, not only shade (light tints both alike): the roguelike meaning, walls of `#`, the floor of `.` and `:`. A glyph set is cropped to its glyphs' ink box, so a set of only thin punctuation stretches into bars; pair it with a taller glyph (`:`). `g` switches to `render_ascii` into the map's own cells (Edges mode: outlines along silhouettes): truer to a terminal but coarse at the HUD's font size (a figure is ~2×6 cells), which is the open problem: a per-region finer cell grid (the 3D view in a smaller font than the HUD) would give the converter's outlines at the fine grid's size.
  - Letters per cell (the reference look: letters on black, free strokes between them). `Gpu3D::render_hybrid` after `fit_hybrid(view, px)`: solids render first and the converter turns them into the grid's cells (`Style::letters()`: Shapes mode, transparent backgrounds, glow, gamma 0.5 so bodies in shadow stay letters); then the sprites (grass, strokes, particles) render over the solids' depth into a layer behind the grid, so they show between the letters and are hidden by the solids. The raster is exactly cols × sx by rows × sy, so cells and strokes line up. Variety in the letters comes from texture: `ae_raster::texgen` makes tileable grey textures (`bricks`, `rock`, `bark`, `mottle`); flat materials give uniform rows (`=====`). `Material::painted`: a surface drawn as a picture behind the letters instead (ground and terrain, which as letters become rows of dots); it still hides what is behind it (depth-only in the letters pass, drawn again over its own depth with `LessEqual`). Applied to crypt (letters walls with brick texture, a dark floor with rubble and moss strokes per seen tile), caravan, night_garden, meadow, expanse and model_viewer (`y`: letters or the painted look). `AE_SNAPSHOT` in a window run saves the window's own picture (with the 3D backdrop). Open: the crypt's walls repeat one brick tile per cell (offset UVs per tile, or world mapping for textures); flat models (the fox) still give rows; painted ground is brighter than the reference's black.
  - Readability pass (things must read as a picture first; letters are only the texture). `Style::shade`: the letter's color follows the lit brightness (lit tops, dark flanks) instead of being evened out. `Style::separation` (meters, CPU and GPU): each cell uses only the surface nearest to the camera, and cells next to a much nearer surface stay dark, so a figure in front of a wall keeps a black outline instead of melting into the wall's letters (test `things_in_front_keep_a_dark_outline`). Objects that carry their own letters (`GlyphMapping::Object`, e.g. crypt's creatures at 8–9 px) are occluders in the letters pass: they write negative depth only, so the wall letters behind them are hidden and they are outlined. `Gpu3D::fit_hybrid_in(view, grid, px)`: the 3D picture is placed in the map area's own rectangle of the layer (beside a sidebar) so strokes and figures line up with their cells. A faint glow on a see-through cell is now a translucent tint, not an opaque black box over the layer. Crypt: a lower 2.5D camera (pitch -0.6), a darker ambient with a side light, creatures in fine shaded letters, name and health labels over creatures you see. `CRYPT_PAINTED=1` shows the plain picture for comparison.
  - Fine letters (`Gpu3D::fine_letters`, set before `fit_hybrid`): the converter works on a grid k times finer than the window's (k across and down each cell) and its cells are drawn as glyphs straight into the 3D layer (`letters.wgsl`: one instanced quad per cell, read from the converter's cell buffer on the GPU, glyphs from the surface-glyph atlas); the window grid's cells are left alone, and there is no CPU readback. Separation, shading, scatter and glow all carry over. At 2 (the default in the examples) walls, terrain and models get four times the letters, about 5×10 px each at the user's window size; 3 reads as texture more than letters. Crypt sizes its creature letters to match. Keys: `f` in crypt (1, 2, 3), `y` in the other examples (fine letters, grid letters, painted).
  - Polish toward the reference: `Material::world_uv` places a texture by world position (projected along the surface's main axis, `uv_scale` repeats per meter), so the crypt's wall blocks continue one brick texture 3 m across instead of each cell repeating a tile. Grass as hairline strokes (eroded `\|/`) in cool teal to sea green, denser and shorter in the crypt, with pale unlit `* o` specks in the meadow. The crypt's moss is built per chunk of 8×8 tiles and kept on the GPU, rebuilt only when more of a chunk has been seen (it was rebuilt on the CPU every frame), so it can be denser. `Style::shoulder` (CPU and GPU; 1 in `Style::letters()`): brightness rolls off as `(1 - e^(-s·l)) / s` instead of clipping, so surfaces lit past full (stones by a fire) keep a gradient of letters instead of all turning to `@`; the examples' exposures went up about 1.5× to keep their mid-tones. `Mesh::rock(radius, seed)`: a lumpy, squashed, flat-bottomed stone with crisp faces, so each facet takes its own light; the fire rings (meadow, night_garden) and caravan's stones use it instead of cubes. The meadow's pillar has a skin of its own: stone courses with dark joints and moss creeping up from the base, so its letters change course by course instead of running in identical columns. The windmill's turning sails had a black aura: the outline cells beside them were left empty, cutting a band out of the tower's letters behind. `Style::outline` (0.3 in `Style::letters()`, CPU and GPU) dims outline cells instead, so they keep sparse letters: a shadowed edge, not a gap. `Style::letters()` also takes cells from 10% coverage (`min_coverage` 0.2), so thin parts (spars, poles) get thin letters instead of black slivers that hide what's behind them. Textures on flat surfaces: in letters mode the converter sees only lit color (surface glyphs are off), so an untextured material is rows of one letter. New generators `texgen::planks` (boards with grain, seams, knots) and `texgen::foliage` (leaf clumps with dark gaps); caravan's wood, plaster, thatch, cloth, canvas and rock, the night garden's ruin (stone courses with moss patches), expanse's bark, crowns, needles, stones and wood, and the crypt's capstones (rock on the wall tops, so tops read apart from brick faces) all use them, placed by world position. Caravan's and the night garden's grass follow the meadow's: brighter teal hairlines. `AE_APP_ID` sets the window's app id (Wayland) / class (X11), so a window manager rule can place test windows (on a hidden workspace).
  - Letters sized per surface: `GlyphMapping::Object`, where a material's glyph `size` is a proportion of each object's height on the screen (0.1: about ten rows top to bottom), kept within `Gpu3D::letter_px` (output pixels), on a grid anchored at the object's center so the letters travel with it. Both the material (its proportion and glyph set) and the object (its size, its distance) change the letters, so each surface gets its own look: the crypt's walls in big brick letters, bodies in finer ones, water in wavy ones. In a hybrid frame these surfaces are drawn as glyph surfaces behind the cells (depth only in the letters pass, like painted ones). Per instance: the glyph height and anchor ride in the instance data. Open: each wall block has its own grid, so letters break at block edges (anchor walls on a shared grid, or one object per wall run); thin limbs cut letters (a figure's glyphs smaller than its limbs read better); the other examples still use grid letters only.
  - Toward the reference (measured from its frames: letters ~11×21 px, the HUD's own cells, every cell of a solid filled; a letter-heavy alphabet `wmdbpq$#@%&QO8` with `|/\` on edges; muted colors; a near-black ground under a carpet of hairline grass strokes with white specks; labels and health bars). So the solids stay grid letters (the per-object sizes above are kept as an option). `Style::letters()`: the ramp and shape set from `ascii::LETTERS`, sorted by measured ink (`GlyphSet::ramp`); `Style::scatter` moves each lit cell's ramp level at random (fixed per screen cell, `ascii::cell_hash`, same on the GPU), so flat surfaces mix neighbouring letters instead of rows of one; `Style::saturation` mutes the letter colors; shape matching only where a cell has real structure (`shape_contrast` 0.45). Glyph sets take a negative weight to erode strokes (hairline blades: a stroke is ~8% of the glyph's height, so widening a set's box doesn't thin it). `Gpu3D::painted_light` (0.35) dims painted surfaces in hybrid frames. Crypt: a dense teal moss carpet (60–220 blades a seen tile, longer in patches) with glowing white `* + o .` specks, a slight draft, names and health bars over creatures in sight (on black, over wall letters too). Open: figure letters are still colored by the torch, not pale; labels use fixed head heights per kind.
  - 2.5D: the same `GridSpace` with a fixed orthographic 3/4 camera; animated humanoids that walk while gliding and face their way; walls between the camera and the hero lowered (cutaway). Fog for an orthographic camera must start past its distance.
  - `examples/crypt.rs`: a cave crawl on entities: rats and goblins wake when they see you (symmetric view) and chase down a Dijkstra map around each other and the water, braziers and your torch light the cave, gold, blood and sparks, a message log. `v` cycles four views of the same world: 2D art (hero, goblins, rats, braziers as sprites, works in a terminal too), the grid (terminal look), 2.5D (the hero with a sword and goblins with clubs are animated humanoids, rats scurry as quadrupeds, braziers are iron bowls on three legs with live flame particles, gold a spill of coins; attacks play in 3D too, facing the target, from the sprite's `GridSprite::play_toward`; `z` / `x` turn the view by quarters and the arrows follow) and free 3D. In 3D the walls, floor and water are grid entities too, revealed as you explore; creatures appear only while in view; braziers and the torch become point lights.

**M7: Physics and gameplay systems**
- [~] Physics through `rapier3d` (and `rapier2d` for 2D): rigid bodies, colliders, triggers, raycasts and shape casts.
  Started 2026-12-10: the `ae_physics` crate (re-exported as `aengine::physics`). Components on `ae_world` entities, stepped in the fixed schedule (`add_physics`): a `Collider` alone is fixed scenery (ball, cuboid, capsule, cylinder, convex hull, triangle mesh, and terrain: `Collider::terrain(&Heightmap)` or `terrain_of` any `HeightField`), with a `Body` (`Dynamic`, `Kinematic`, `Fixed`) it moves; sensors are triggers. Shapes take the entity's scale. `Contact` messages for triggers (and `ReportContacts` bodies). The `Physics` resource: `ray`, `sphere_cast`, `overlapping_ball`, `impulse`, `velocity`, `mass`, and `rapier()` for the rest. rapier 0.36 uses its own glam (0.33 against the engine's 0.34): converted at the boundary. Lessons: new colliders must be put into the query structure at once (`detect_collisions`) or a character spawned on a new floor falls into it on its first step; sensors need every collision type on to notice characters (kinematic) and fixed scenery. Still to do: 2D physics, joints, the rest of this list.
- [~] A kinematic character controller: slopes, steps, ground snapping.
  `CharacterController` (capsule radius and height, steepest slope, step height, snap distance, gravity, jump speed, mass for shoving), driven by `CharacterMove` (velocity over the ground, jump) and reporting `CharacterState` (grounded, sliding, velocity, landed with its speed); its `Transform` is its feet; its capsule floats a 2 cm skin over them, so feet on the ground is a valid start. Tested: stands, walks, jumps to v²/2g, climbs 30° and is stopped by 60°, steps a 0.2 m ledge and not a 0.8 m wall, stays on the ground down a slope, shoves a crate, triggers report entering and leaving.
  Night garden walks with it: the hill (a 481² heightfield), pillars, lintels, the fallen pillar, the paving, the fire and the signpost are solid; the rubble is 14 loose stone blocks (2.3 t/m³) the figure shoves; space jumps (pause moved to `p`); the walk animation follows the speed it really makes (against a pillar it stands). A test walks the whole trail round with the physics in the way.
- [~] Navigation: navmesh generation and pathfinding for 3D, crowd avoidance, and reuse of `ae_rogue` for grids.
  Started 2026-12-11: the `ae_nav` crate (`aengine::nav`). Instead of a polygon navmesh, a layered walkable grid (the first stage of Recast's pipeline, kept as the result): `NavGrid::from_physics` casts a ray down each column (0.25 m) through the fixed scenery and keeps every floor it crosses that faces up within the slope limit and has room above for the tallest walker, so the ground under a lintel and the lintel's top are separate floors. Neighbouring floors are linked within a step, unless a ray at knee height between them meets something (walls thinner than a column). Each floor stores its distance to the nearest edge, so one grid serves walkers of any width (`path(from, to, radius)`). `NavGrid::build` takes any probe instead of physics. A* over the floors (no cutting corners), then pulled straight: open ground is one leg. `Physics::ray_hits` (new) lists every surface a ray crosses, entering and leaving; parry turns the normal of a surface left from inside back toward the ray, so it is turned outward again by checking whether each cast starts inside a solid. `NavAgent` (with `add_navigation`, run before the new `PhysicsStep` set): plans, replans when the goal moves or it is stuck, follows the corners, slows to arrive, and avoids other characters by looking up to 2 s ahead at where each will be closest (head on, it passes on the right). Tests: one leg on open ground, round a wall clear of it, through an arch and not onto it, 30° and 0.2 m steps but not 60° or 0.8 m, a 4 cm wall blocks, an agent walks round a wall, four agents pass in a 3 m corridor, ten cross a circle (8.6 s; 20.4 s jammed without avoidance; never closer than 0.59 m). Night garden: the fox (the Khronos sample Fox, replacing the ASCII art cat at the user's request) waits by the fire, gets up and follows the figure (a small character with a `NavAgent`, aiming just behind it), round the pillars, the fire and the rubble: it walks to keep up and runs when far behind (its Walk and Run clips paced to the speed it really makes, so its paws don't slide; Survey when it stops). In letters it is converted like the other solids (its fur glyphs blurred into a smear behind the letters; a glow of its own washed it to pale `MMMM` by the fire). The user then lost the fox in the meadow: the grid covered only the trail and the ruin (18 × 26 m), so off it there was no way to plan. It now covers the whole land (118 m square at 0.3 m: 154k floors in 0.54 s at startup), and an agent whose goal or self is off the grid heads straight for it. Covering the land found two bugs: a ray straight down a heightfield's grid line slips between its triangles (parry), so with 0.3 m columns every fifth one (on a 0.25 m vertex line) came out empty and the hill fell apart into islands (now cast again a hair aside; test `columns_on_a_heightfields_grid_lines_find_it`: 841 of 900 columns before); and links along a hillside were limited to the step height, cutting walkable 35–45° slopes into pieces (between sloping floors the limit is now what the slope rises over the distance, up to the steepest walkable). Tests: on the trail round it catches up in 4.6 s and stays within 2.6 m; walked by hand out across the meadow and round (`the_fox_follows_into_the_meadow`), within 3.6 m. Then the user saw the figure gone: the fox's drawing code reused the name `place` and shadowed the figure's placement, so the figure was drawn at the fox's spot and scale (0.0065: a speck inside it) while its lantern stayed put; renamed. Found by bisecting with the painted look (`NG_PAINT`) in the headless snapshot. Grid games keep `ae_rogue`'s A* and Dijkstra maps. Still to do: rebuilding a part of the grid when scenery changes, tiles for large worlds, links for jumps and ladders, moving obstacles in the plan (crates are only avoided by the controller).
- [~] AI building blocks: state machines, behavior trees, utility scoring, perception (sight cones use the FOV ideas from M2).
  Started 2026-12-11: the `ae_ai` crate (`aengine::ai`), each part usable alone. Perception (`Senses`, `Perception`, `Noticeable`, `Noise`, `add_perception`, run after `PhysicsStep`): a sight cone (range, field of view across, eye height, a `near` radius noticed all round), seen only with a clear line of sight through the physics world (`can_see`, aimed at the target's middle, so eyes see over a low wall); noises heard within their loudness times the hearer's hearing; memory of where each was last seen or heard, forgotten after `memory` seconds. `Fsm`: state, previous, time in it, entered this tick. Behavior trees (`Bt`, `BehaviorTree`): selectors re-check priorities every tick and reset the running branch a higher one interrupts; sequences resume at the running step; `wait`, `not`, `try_it`, `until_fail`; each node's memory kept by its preorder index. `Utility`: choices score by multiplying considerations (`consider`, `Curve`: linear, smooth, step) and a weight; the current one gets `momentum` (0.1), so noise round a crossover changes the choice once (7 flips without it, test). Night garden: the fox has a mind: low eyes and a 230° view (22 m), hears footsteps within 7 m (from the walk's footstep events), and by utility follows the figure, searches where it last noticed it, rests beside it when it stops, sniffs about once it has stood a while, or goes home to the fire knowing no one; standing, its eyes sweep as its Survey clip looks about; the status line shows what it is doing. Tests: sight (range, cone, near, behind a wall, over a low one), memory and forgetting, hearing, tree interrupts and resumes (fails without the reset), utility momentum, and the fox's choices on a walk (home, follow, search behind a pillar, follow, rest, sniff, follow). Still to do: hearing through walls, perception for many creatures (a spatial query instead of every target), a debug view of what a creature sees and why it chose.
- [~] Input actions: rebindable bindings for keyboard, mouse and gamepad (`gilrs`), with contexts (menu, gameplay).
  Started 2026-12-11. Gamepads: `Event::Pad` (`PadButton` by position, `PadAxis` sticks -1..1 with up positive, triggers 0..1), read through `gilrs` behind the `ae_app` feature `gamepad` (on by default; on Linux it needs libudev; off in headless runs and with `AE_NO_GAMEPAD`). `Ctx` also keeps held mouse buttons, pad buttons and axes (`mouse_down`, `pad_down`, `pad_axis`, …). `ae_app::actions::InputMap<A>` binds a game's own action type to keys, mouse buttons, the wheel, pad buttons and stick directions (`Binding`), in contexts stacked bottom to top; one that `blocks` (a menu) silences those below while it's on. Asked per action: `pressed` (not key repeats), `released`, `down`, `value` 0..1 (sticks past a 0.2 dead zone, rescaled), `axis` and `stick` (four actions as a direction no longer than 1, so keys on a diagonal walk no faster than a stick). Rebinding: `capture` returns the first input of the frame (a stick counts when pushed past halfway), `rebind` puts it in place of a binding and takes it from any other action in that context. `save` / `load` as text lines (`play.jump = key:space, pad:south`); a wrong line changes nothing. Tests: presses, repeats, release, shifted letters, dead zone and thresholds, a menu blocking the game, capture and rebind, save and load. Night garden: walking, jump, look (right stick), zoom, the trail, pause and quit are actions; `k` (or the pad's select) opens a controls screen to pick an action and press its new key or button (in place of its binding of the same kind, keyboard or pad), delete for the defaults; the bindings are kept in `~/.config/aengine/night_garden.keys`. A test drives the screen by frames (open, pick jump, bind the pad's north button, which leaves the trail; that button then jumps). The view toggles (`g b f y r c 1 2 3`) stay plain keys. Not yet tried with a real pad (none here). Still to do: several pads apart (players), mouse movement as an axis (look), showing the bound key in on-screen hints, a shared controls-screen widget for every game.
- [~] Camera rigs: third-person follow with collision, isometric, first-person, cinematic splines, shake (`ae_fx`).
  `Follow::keep_clear(near, wide, dt)` keeps the camera out of walls without cuts (the user found the first version, which jumped in the moment a wall crossed the line of sight, too sudden). Two balls are cast from the looked-at point back toward the camera, out to `clear_reach()` (its distance plus `clear_ramp`, 2.5 m): `near`, the camera's size, is where it must stay in front of; `wide` (`clear_width`, 0.9 m) sees a pillar about to swing into the line from the side and draws the camera two thirds of the way toward it as a warning. What `near` sees bends the distance down smoothly as it comes within the ramp (a polynomial smooth minimum); the camera eases in over `clear_in_lag` (0.4 s) and out over `clear_lag` (0.6 s); a wall that still swings in suddenly is taken with a fast glide inside the cast's margin (`clear_give`, 0.3 m), never into the wall. Measured on the night garden's trail round (a test): the biggest pull-in in one frame went from 3.75 m to 0.24 m, with no frame over 0.25 m (warning a third of the way left 6 jumps; all the way pulled in too eagerly, 22 fast frames). `Physics::sphere_cast` doesn't stop at what the ball starts inside and moves out of (a wide ball from a figure's chest touches the ground it stands on), and casts take a list of entities to skip (the walker, and the hill, which the camera rises over instead). Inside the ring the pillars leave no room for the mid shot, so the camera comes in close behind the walker.
- Example: Lanterns becomes playable, with walking, talking to an NPC and fighting a creature.
- Polish carried from the letters work (left open when M7 started, 2026-12-10):
  - [ ] Creatures as dark silhouettes with pale letters (an experiment): does a figure read better as a dark body with light letters than lit like the walls? Try it on crypt's goblin and the night garden's walker; keep it only if it reads better at the user's window size.
  - [ ] Grid letters (`fine_letters` 1) wait for the CPU readback each frame (expanse ~22 ms vs ~17 for fine letters): read back last frame's cells instead, so the GPU never stalls.
  - [ ] Meadow: 3× denser grass under the 40k budget looked a little fuller up close at the same 60 fps; decide with the user whether to keep it.
  - [ ] The meadow's one-line status bar is cut off at the user's window width (1480 px): two lines, status first, like the night garden.
  - [x] Motion and flicker checked live by the user: no flicker seen (camera turning, windmill turning).
  - [x] ASCII art (`draw_ascii`: the night garden's cat and signpost, `AsciiSpriteDraw`) was converted into letters again like any solid: close up (the camera now comes in close inside the ruin) the cat became rows of `RRRR` and `@@@`. It is now always painted (drawn as it is, behind the converted solids) at its own light: new `Material::painted_full` (painted surfaces are otherwise dimmed to `painted_light` for ground under grass; the shader's painted flag is 1 dimmed, 2 full). A hybrid test draws art filling the view and checks no cell is converted and its glyphs are in the layer. Then the user saw a black box around the cat hiding the fire and the wall behind it: in the letters pass painted surfaces are drawn by the occluder shader (`fs_occluder`, depth only), which didn't cut out transparent texels, so the whole quad hid the letters behind it. It now discards below the material's alpha cutoff like the full shader (also for leaf and grass cards drawn painted). The box stayed: the ASCII pass took the art's pixels as each cell's nearest depth, so every cell its strokes touched dropped what showed through the gaps (`near_cut`), and the cells beside them became dimmed outline cells. Art occluders now write a huge depth (+1e9, `ART_OCCLUDER` in the ASCII pass) and are left out of the nearest depth: art hides only where it is drawn, with no outline around it (painted ground still separates, as a hill in front of the ruin should). Found with a new headless night garden snapshot (`NG_SHOT=dir cargo test --release --example night_garden snapshot -- --ignored`, `NG_YAW`, `NG_DIST`, `NG_SEP`: separation off made the box vanish). Test: thin strokes through most cells in front of a lit wall: 530 of 800 letters at 57% brightness before, all 800 at full after. Then the opposite showed (user report): letters were drawn *over* the fire and over the cat, since the letters pass draws on top of the whole layer. The letters pass now reads the front picture (the sprites target): letters fade where it is bright (fire, sparks) and wherever ASCII art is drawn in front (its occluder marker). The cat's art is outline only, so the paving ran through its body; `with_body` in the night garden fills each row between its first and last stroke with near-black: a black cat with an orange outline. Open: a test for the fire cover; the body fill is stepped per cell (a smoother silhouette would follow the strokes).
- Deep polish pass (at the milestone's end, with gameplay in place, so the look is judged while playing):
  - Every example at the user's window size (1480×900) next to the reference frames, a list of what still reads wrong in each, then fixed one by one.
  - Letters in motion: a walking, fighting character and a moving follow camera (new in M7) against temporal stability; silhouette edges and outlines on moving models; no shimmer on slow pans.
  - One exposure: the examples set their own (2.3 crypt … 8.0 night garden and expanse); an automatic exposure (adapting to the frame's light, slowly) so a scene reads the same from bright fire to dark field, and new scenes need no tuning.
  - Characters readable from every camera: the hero, NPCs and creatures stand out from grass and walls (silhouette experiment above, rim light, outline strength per object).
  - The far field: distant grass as a flat texture (M12 budget item 1), the horizon and sky, fog edges.
  - Fire, embers, sparks and lantern light: shape, color and how they light letters near them.
  - Materials: any surface still drawn as rows of one letter gets a texture (`world_uv`); props seen up close (barrels, crates, carts) get small detail.
  - Interaction feedback in letters: hits, pickups, footsteps in grass, splashes, dust; the HUD and text over the scene readable at the window size.

**M8: Audio**
- `ae_audio` on `kira`: sound effects, music with layers and cross-fades, mixer buses, volume settings.
- Spatial 3D audio with attenuation, simple occlusion and reverb zones. Footstep and impact sounds driven by animation events.

**M9: UI, dialogue and game frameworks**
- `ae_ui`: an ASCII-native UI toolkit with windows, lists, grids, inventories, tooltips, text input and focus/navigation by keyboard and gamepad. It is themeable, and the same widgets work in-game, in tools and in the terminal.
- Dialogue: branching conversations with conditions and variables (Yarn-like scripts), plus quests and journal data.
- Save/load (versioned, through the ECS), settings, a game state stack (title → play → pause), localization.

**M10: Art and animation tools** (the old M4)
- `ae_io`: the native `.aeg` format (layers + frames), REXPaint `.xp` import/export, txt/ANSI/PNG/GIF export.
- An animation player API: play, loop, ping-pong, events.
- `tools/ae_paint`: canvas, glyph picker, palette, pencil/line/rect/fill/text, layers, frame timeline, onion skin, undo/redo. It is built with `ae_ui`.

**M11: Editor and scripting**
- `tools/ae_editor`: a world editor built on the engine with a live ASCII viewport.
  - place and transform entities, paint terrain and foliage
  - set up lights, glyph styles and materials, with an inspector, a hierarchy and gizmos
  - play in the editor, undo/redo, hot reload
- Scripting for gameplay and mods, with Rhai recommended (pure Rust) or Lua through `mlua`. It gets bindings to the ECS, input, audio and UI, and reloads while the game runs.

**M12: Performance, platforms and shipping**
- Profiling: a frame timeline overlay, `tracy` integration, GPU timings, a memory view.
- Optimization backlog, collected during development (each with where it was measured):
  - Native 1080p at 60 fps for the M5 meadow (59 fps headless, 48–60 in the window, 8 figures): the items below.
  - Close-up grass overdraw, the biggest cost (~5 ms of the M5 frame): near blades are large overlapping cut-out quads. Thin or shorten the nearest blades, a cheaper shader for them, or draw near blades front to back so depth rejects hidden ones.
  - The scene shader on full-screen glyph surfaces (measured 2026-12-10 with the caravan benchmark, `cargo test --release --example caravan -- --ignored --nocapture`, `AE_BENCH_ONLY` picks variants): the ground alone at 1080p costs 7.3 ms, 2.2 ms with a trivial shader, so ~5 ms is shading one surface. Bisected: shadow lookups 0.2 ms, fog 0.4, lighting 3.5, the glyph path 4.0 (they overlap: with paper, a glyph surface is lit twice, at the cell center and per pixel for the paper, 1.7 ms of it); the point-light loop 1.5 ms where the ground is outside the ground field (large light ranges cover most of the screen). Done: the paper now takes the cell's light by default (`SurfaceGlyphs::smooth_paper` brings back per-pixel paper), and the caravan's field covers its whole land; the ground went from 7.3 to 5.4 ms and the caravan from 16.5 to 14.3 ms (70 fps headless). Still open: shader variants per material feature (a smaller shader runs more pixels at once on Intel); the ground is 5.4 ms against 2.2 for a trivial shader. This corrects an earlier note that the glyph and field paths weren't the cost: that test differed (no paper, noisy machine).
  - Showing the frame in the window costs ~2 ms over headless: measure the 3D layer's way to the screen (copies, the 2D composite, the compositor) and cut copies.
  - CPU time per frame (~6 ms in the M5 scene, overlapped with the GPU): sprite field chunk selection over a million blades, per-draw encoding; cache what doesn't change, spread across threads.
  - Letters separation (`Style::separation`, GPU converter): each cell reads every texel of itself and of its four neighbours for their nearest depth, five cell scans per cell. Done: each cell's nearest depth is computed once in its own pass (`cell_depth_main`), see the fine letters entry.
  - Fine letters (expanse benchmark, `cargo test --release --example expanse frame_time -- --ignored --nocapture`, `AE_BENCH_RES=2` for 50%, `AE_BENCH_ONLY=letters`; 1080p headless on the UHD 620): at first fine letters forced at least 4×8 render pixels a letter, overriding the render scale, so at 50% they cost 37.9 ms a frame against 23.7 for grid letters (the user saw ~40 fps in the window). Now the minimum is 2×4 and the converter skips its readback copy when the cells are drawn on the GPU: 18.9 ms (53 fps) at 50%, faster than grid letters (24.6 ms, which wait for the CPU readback each frame). Grid letters could also avoid the wait: read back last frame's cells. Later (bench repeated 3×, it varies ±1 ms): each cell's nearest depth for the separation outline is now computed once in its own pass (`cell_depth_main`, into scratch) instead of five times per cell (itself and four neighbours), and a cell whose four quarters are about equally bright goes straight to the ramp without sampling the full glyph grid (most of a surface): fine letters 18.2 → ~16.9 ms at 50%, painted ~14 ms. By switching parts off: shape matching costs ~4 ms over the ramp, glow ~1.5. In the window at the user's size (1480×900, test windows float there on workspace 99) all examples hold 60 fps; meadow had a fixed 75% and ran at 52, so it now has automatic resolution like the others.
  - Many characters: 32 figures cost ~2.4 ms more than 8. Fewer dispatches (skin all characters in one), instanced drawing of copies.
  - Cascaded shadow maps for large views: one 2048 map reaches ~100 m ahead in the expanse, and past it there are no shadows. Two or three cascades (sharp near, coarse far, blended at their seams) would cover the view out to the fog for about the cost of one more pass each.
  - Shadows (~1.5 ms): keep a static shadow map for what doesn't move and redraw only moving casters; smaller maps far from the camera.
  - GPU timings per pass: GL has no timestamp queries in wgpu, so costs are found by switching parts off; a portable timer (a Vulkan path, or query objects through GL) would make every item above measurable.
  - Benchmarks: report the slowest frames as well as the average (a moving camera swings between 48 and 60).
  - World transforms (`ae_world::propagate`) are recomputed for every entity every frame: skip unchanged subtrees with change detection (`Changed<Transform>`, a dirty flag down the tree), and run big hierarchies in parallel. Fine at the caravan's 128 entities; measure at 10k+.
  - The caravan at 1080p (headless, pipelined, camera circling): 16–17 ms, 58–62 fps; the window adds ~2 ms, so auto resolution settles near 70%. Costs: grass 3.6 ms, shadows 1.6–2.3, bloom 1.5–2.1 (already at quarter resolution: look at the passes' fixed cost on GL), surface glyphs 1–2, ground field 0.5–0.9, particles, the walker and fog under 0.5 each.
  - CPU time per frame can't be read on GL: submitting waits for the GPU (the CPU's share shrinks with resolution), so CPU and GPU costs need real timers (the GPU-timings item).
  - `animate` computes a pose for an animator's events and `draw_world` computes it again to draw: compute once a frame and keep it on the entity (also what attaching things to bones will need).
  - `draw_world` looks up each component per entity (`world.get`): use one query per kind over the visible set, and re-send a particle emitter only when its entity moved.
  - `draw_world` walks the hierarchy for `Hidden`, gathers draws by a linear search on (mesh, material) and allocates its lists each frame: keep the lists between frames, key the groups by a hash, and cache the visible set until something is hidden or re-parented. Frustum culling is per instance in `Gpu3D` now; culling here, before the per-entity work, would save the CPU side too.
  - Scenes: RON is for files people edit; the caravan writes ~0.8 KB an entity, mostly indentation (253 KB for 308). Large worlds want a binary form (the same serde types through `bincode` or `postcard`), compact output for machine-written files, and spawning a prefab with one batch spawn per node kind instead of one `insert` per component per entity.
  - Terrain (caravan, ground alone): the hills cost 5.4 → 9.1 ms. Mesh density matters most: 232 quads a side cost 2.1 ms more than 116 (far triangles a pixel or two wide waste the GPU's 2×2 pixel quads), so terrain wants LOD (coarser chunks with distance, with the large-worlds chunking). Splatting adds ~2 ms (four layer colors per pixel, a pick per cell): a variant compiled only for splat materials would keep it off other surfaces. The whole caravan 14.8 → 16.6 ms.
  - Large worlds (expanse, 1080p headless, 21 ms with culling): one draw per chunk (578 terrain draws a frame): pack chunks into shared buffers and draw them with one indirect multi-draw, or merge far chunks. Culling is per instance on the CPU: cull a chunk's content by the chunk's bounds first (a hierarchy: chunk, then content), or cull on the GPU. Far chunks: past ~200 m the fog leaves little; draw distance and the coarsest detail could follow the fog. `TerrainStream::update` scans every key in reach each frame: only rescan when the focus crosses a chunk. Content spawns all at once when a chunk comes near (a hitch with big content): spread it over frames, or build it on the workers as data and spawn in a batch. Occlusion culling (Hi-Z) for mountains. Chunk meshes could share one index buffer per detail (only heights differ) and get positions from a height texture, which also makes them cheap to rebuild.
  - Navigation (`ae_nav`): building a grid costs about 4 µs a column (night garden: 7,519 floors over 18 × 26 m in 30 ms), and the night garden's whole land (154k floors) adds 0.54 s to startup; a 1 km² world at 0.25 m would take a minute: build in tiles (in the background, as terrain streams), rebuild only the tiles scenery changed in, and share columns' ray casts between the floor and link passes. A* allocates its arrays for the whole grid each query: keep them between queries (generation counters), or plan on a coarse grid of tiles first.
  - Grid games (`ae_world::grid`): lighting is recomputed every frame for every light in the camera's area (flicker needs it): cache steady lights' contributions and redo only flickering or moved ones. `draw_grid` gathers entity glyphs into a fresh map each frame: keep it with the index. Chasing builds a Dijkstra map over the whole map each turn: bound it to the awake monsters' area, or share one per target. In 3D the map tiles are one entity each (~2–3k in the crypt): merge seen tiles into chunk meshes instead. `draw_grid_art` repaints every visible tile each frame through the game's painter: cache painted tiles (only animated ones repaint) and blend light per tile corner once instead of per cell.
  - Hybrid frames (`render_hybrid`) run two main passes: painted surfaces are drawn twice (depth only, then shaded), and the converter reads the solids back each frame (measured in the window at ~950×1030 at auto 50%: caravan 47 fps, expanse 30, meadow 37–38, as in the painted look). Strokes look soft at 50% internal resolution: they want full resolution, so the solids' pass may need to be cheaper.
- Budgets: detail spent where it is seen. The letter count for solids is fixed already (columns × rows × fine letters²: the converter works per screen cell, so spreading it between objects saves nothing); what varies with the scene is glyph sprites, conversion effort and geometry. In priority order:
  1. [~] **Glyph sprite budget** (grass, moss, particles, flowers): a fixed total of sprites a frame shared between fields and emitters, each share scored by screen size, distance and an importance weight; smoothing and hysteresis so density never pops (blades fade in and out, shares change slowly); distant grass becomes a flat texture instead of blades. *Done when:* the meadow keeps a constant blade count and holds 60 fps at 100% resolution, with no visible popping while the camera orbits.
     Prototype (2026-12-10): `SpriteBudget` and `Gpu3D::plan_sprite_budget` (`sprite_field.rs`). Each field keeps its own `SpriteLod` shape (share kept falls with the square of the distance, so sprites per screen pixel stay even: that is the screen-size score); one factor on every field's share is found each frame by bisection over the chunks in view so the total sent meets the budget; `weight` multiplies a field's share (importance). Which blades stay is the field's stable rank, so a change only adds or drops blades at the edge of the kept set and the kept ones widen; the factor eases toward its target (0.3 s up, 4× faster down) and holds still for changes under ~3%. The meadow's grass is now a field under a 40k budget (`k`: 40k / 20k / 80k / off; the status shows blades sent). Measured with `cargo test --release --example meadow frame_time -- --ignored --nocapture` (1080p headless, the camera circling in and out; `AE_BENCH_ONLY`, `AE_BENCH_RES`): budgets hold (20k → 14–22k blades a frame, 40k → 32–43k, 80k → 68–83k; off, a 3× denser field swings 40–66k). Frame time doesn't follow the count in this range: the same run varies ±5 ms on the UHD 620 (GPU clocks), grass costs ~4–5 ms in all, and 16k blades cost about what 36k do: the meadow's grass cost is pixels (near blades overlapping), not count, so the budget buys a steady count and room for denser content more than speed here. The headless meadow frame is ~25–30 ms at 1080p at 100% *and* at 50%, so something there doesn't scale with pixels (letters on top of painted add ~7 ms; bloom, fog, small lights ~1–2 ms each): find it before tuning grass further. Still to do: budget the flowers and particles too (one budget, weights), the flat far texture, and a check that density doesn't visibly pop while orbiting in the window.
  2. [ ] **Importance-driven conversion effort:** each object gets an importance value, written per pixel alongside depth. Important cells (hero, enemies, nearby props) get full shape matching; the rest use the cheap brightness ramp. This extends the current shortcut for flat cells. *Done when:* the expanse benchmark drops about 2–4 ms with no visible change on the important objects.
  3. [ ] **Detail ranking inside models (the "order book"):** a model lists its parts by importance (face and weapon before boots). When the budget is tight, low-ranked parts fall back to a silhouette or the ramp first. It uses the same importance value as 2, set per part. *Done when:* a crowd scene keeps faces and weapons readable while far figures simplify.
  4. [ ] **Budget before resolution:** automatic resolution only drops pixels once the budgets above have reached their floor. Lower resolution blurs everything, while the budgets only take detail where nobody is looking.
  5. [ ] **Per-object letter density (an experiment, then a decision):** important objects get a finer letter grid than the background. Try it in one scene and judge the look before building it properly.
- Multithreading: job system / `rayon` for simulation, culling and the CPU raster fallback.
- Builds: Linux, Windows and macOS packaging; a WASM/WebGPU web build; game templates.
- Docs: an API reference, a book-style tutorial that builds a small game, and the Lanterns source as a sample.

**M13: Beyond** (pick by need after the slice ships)
- Rendering: screen-space ambient occlusion, volumetric light and god rays expressed in glyphs, water with reflections, GPU particles (fireflies, rain, embers by the thousand), glyph transitions (dissolve, scramble, typewriter).
- World: procedural 3D generation (terrain, villages, dungeons), day/night and weather.
- Networking: client-server multiplayer with a dedicated server, replication and interest management, client prediction, persistence (`renet` or `quinn`); rollback for fast action games.
- A gameplay-ready terminal mode: a full 3D game playable over SSH through the CPU path at reduced detail.

**Performance targets on the dev machine** (Intel UHD 620, Mesa GL; see the dev-machine notes):
- M4: the style-test scene at 1080p at 60 fps. Surface glyphs from about 2 px to 32 px; the screen-grid ASCII pass at 240×135 cells in under 2 ms.
- M5: a stroke-grass field of 1M+ blades (with level of detail) and several animated characters at 60 fps at 1080p.
- Every milestone checks this with a headless benchmark scene, so regressions show up in tests, not by feel.

**Main risks and how they are handled**
- **The GL backend on Intel.** No Vulkan on the dev machine; compute shaders need GL 4.3, which Mesa provides. Keep shaders within the WebGL2/GL limits wgpu accepts, and test early in M4.
- **Glyph shimmer** in motion breaks the look. It is solved in M4 before content is built on top.
- **Scope.** Each milestone is shippable on its own, and Lanterns keeps the work pointed at a real game rather than features for their own sake.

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

## Part 4: Next step
M4 steps 1–4 are done (GPU renderer and ASCII pass, textures, shadows, fog, glow). Then, in M4, re-ordered after the main inspiration video (all done):
1. ~~**Direct-to-window 3D**~~ (done). Later: the screen-grid ASCII path can also skip the readback by drawing cells from the GPU buffer.
2. ~~**Surface glyphs**~~ (done, with per-glyph color through textures, `Surface` mapping for curved meshes, and bloom). Later: custom fonts for glyph sets.
3. ~~**Stroke grass**~~ (done, as general glyph sprites: grass, flowers, embers, fireflies).
4. ~~**Many point lights**~~ (done: clustered culling, fireflies in the meadow).
5. ~~**Screen-grid stability:**~~ (done: hysteresis with motion-aware release, CPU and GPU; 4×6 and 6×8 fonts).
6. ~~**Style-test scene**~~ (done: `night_garden`, with heightmaps, terrain-aware field light, a follow camera and fog-free sky).

## Verification
- `cargo test --workspace`: grid ops, clipping, box-joining, FOV symmetry, converter outputs on known images (golden tests: small expected `.txt` snapshots)
- `cargo run --example hello` in a terminal and `cargo run --example hello -- --gpu` in a window: same output
- From M2 on, each milestone's example must run at ≥60 FPS at 160×90 cells in the GPU backend (an FPS overlay built into `Ctx`)
- `cargo clippy --workspace -- -D warnings` stays clean
- From M4 on, GPU features are tested against the CPU reference path (glyph-for-glyph within a tolerance), and benchmark scenes guard the performance targets
