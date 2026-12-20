# a.engine: full code review

M12 opens with a full read of the project, from the foundations up, and
closes with a second one (see the ROADMAP's M12). Each crate is read
whole, against the checklist below. Every finding has a file and line, a
severity and a concrete case.

**Severities.**
- **bug:** wrong behaviour that can happen; fixed, with a test that fails without the fix.
- **risk:** wrong only with unusual input or use, or a decision to make.
- **cleanup:** names, docs, duplication, dead code.
- **perf:** moved to M12's backlog in the ROADMAP.

**Checklist.**
- correctness and edge cases (empty, zero, huge, negative, NaN);
- panics a game or a file can cause;
- `unsafe`, threads and shared state;
- errors reported, not swallowed;
- API consistency and units;
- dead code and duplication;
- tests: missing ones, and ones that don't check what they say;
- shaders against their CPU versions;
- docs against the code;
- dependencies and build.

## Progress

| crate | first pass | findings | fixed | second pass |
|---|---|---|---|---|
| ae_core | ✅ 2026-12-14 | 4 bugs, 3 risks, 3 cleanups | 4 bugs, 1 cleanup | ✅ 2026-12-17: 1 bug fixed (NaN zoom), 1 cleanup |
| ae_font | ✅ 2026-12-14 | 1 risk fixed, 2 risks open, 2 test gaps | 1 risk, 2 test gaps | ✅ 2026-12-17: 1 bug fixed (sheet fonts on the web) |
| ae_render | ✅ 2026-12-14 | 2 bugs, 3 risks, 1 cleanup, 1 perf | 2 bugs, 1 cleanup | ✅ 2026-12-17: 2 cleanups (readback error, web errors on the page) |
| ae_app | ✅ 2026-12-14 | 3 bugs, 4 risks | 3 bugs | ✅ 2026-12-17 |
| ae_raster | ✅ 2026-12-14 | 3 bugs, 2 risks, 3 cleanups | 3 bugs, 3 cleanups | ✅ 2026-12-17: 1 bug fixed (image loaders on the web) |
| ae_gpu3d (+ shaders) | ✅ 2026-12-14 | 4 bugs, 5 risks, 3 cleanups, 1 perf | 4 bugs, 3 cleanups | ✅ 2026-12-17: 2 bugs fixed |
| ae_fx | ✅ 2026-12-14 | 1 bug, 2 risks | 1 bug | ✅ 2026-12-17 |
| ae_rogue | ✅ 2026-12-14 | 1 bug, 2 risks, 1 perf | 1 bug | ✅ 2026-12-17: 1 bug fixed (tiny drunkard maps) |
| ae_io | ✅ 2026-12-16 | 2 bugs, 3 risks | 2 bugs | ✅ 2026-12-17 |
| ae_asset | ✅ 2026-12-16 | 4 bugs, 4 risks, 2 cleanups, 1 perf | 4 bugs, 2 cleanups | ✅ 2026-12-17 |
| ae_world | ✅ 2026-12-16 | 6 bugs, 5 risks, 2 perf | 6 bugs | ✅ 2026-12-17 |
| ae_physics | ✅ 2026-12-16 | 5 bugs, 4 risks, 1 perf | 5 bugs | ✅ 2026-12-17 |
| ae_nav | ✅ 2026-12-16 | 1 bug, 3 risks, 1 perf | 1 bug | ✅ 2026-12-17 |
| ae_ai | ✅ 2026-12-16 | 0 bugs, 3 risks, 2 perf | — | ✅ 2026-12-17 |
| ae_audio | ✅ 2026-12-16 | 2 bugs, 3 risks | 2 bugs | ✅ 2026-12-17 |
| ae_ui | ✅ 2026-12-16 | 2 bugs, 3 risks | 2 bugs | ✅ 2026-12-17 |
| ae_story | ✅ 2026-12-16 | 1 bug, 3 risks | 1 bug | ✅ 2026-12-17 |
| ae_game | ✅ 2026-12-16 | 1 bug, 3 risks | 1 bug | ✅ 2026-12-17: saves not in the browser (docs) |
| ae_script | ✅ 2026-12-16 | 1 bug, 4 risks, 2 perf | 1 bug | ✅ 2026-12-17: 1 risk fixed, 1 risk open (mods on the web) |
| ae_editor | ✅ 2026-12-16 | 4 bugs, 4 risks, 1 cleanup, 2 perf | 4 bugs, 1 cleanup | ✅ 2026-12-17: 66 items documented |
| ae_paint | ✅ 2026-12-16 | 1 bug, 3 risks | 1 bug | ✅ 2026-12-17 |
| ae_cli | ✅ 2026-12-16 | 1 bug, 2 risks | 1 bug | ✅ 2026-12-17 |
| examples | ✅ 2026-12-16 | 0 bugs (all 15 run) | — | ✅ 2026-12-17: all 21 run on Linux, 20 on Windows (Wine), 6 in the browser |
| facade, docs, build | ✅ 2026-12-16 | 4 broken doc links, README missing 6 examples | all | ✅ 2026-12-17: `tests/edges.rs`, `tests/web_files.rs` |

## Notes for crates not reached yet

Found while reading others; to check when their turn comes. (All
settled in the first pass: ae_render's mouse note in ae_ui, ae_editor and
ae_paint; ae_world's variant note in ae_script and the editor.)


## ae_core (first pass, 2026-12-14)

All 16 files read: grid, geom, color, cell, markup, boxdraw, camera, anim, ui, input, array2d, rng, layers, cp437, export, lib. About 2.5k lines. 38 tests before, 42 after.

### Bugs (fixed)

1. **An animation's first frame never told its events.** `anim.rs` `AnimPlayer::update` reported the events of frames *entered*. The frame a tag starts on is never entered, so its events were never reported.
   - Case: a "swing" tag with a "whoosh" on its first frame played silently. A "walk" loop's event on frame 0 was missed on the first lap only.
   - Fix: the first frame's events come with the first update after a tag starts or restarts. Playing on (`play` with the same tag) doesn't repeat them.
   - Test: `the_first_frames_events_are_told_too`.
2. **`Rng::range` overflowed on wide ranges.** `rng.rs` added an offset up to the span to `lo` in i32. For spans wider than `i32::MAX`, such as `range(i32::MIN, i32::MAX)`, the cast wrapped: a debug build panicked and a release build gave values outside the range.
   - Fix: the sum is done in i64.
   - Test: `the_widest_ranges_dont_overflow`.
3. **`Grid::to_ansi` mixed up transparent and black backgrounds.** `export.rs` only re-sent colours when the shown colours changed. A transparent background (the terminal's own) and an opaque black one both show as black, so whichever cell came second inherited the first one's state.
   - Case: a black cell after a transparent one lost its background; a transparent cell after a black one turned black.
   - Fix: whether the background is opaque is part of the state compared.
   - Test: `transparent_and_black_backgrounds_stay_apart`.
4. **`Rgba::hex` accepted signs.** `color.rs` used `u8::from_str_radix`, which takes a leading `+`, so `"+f+f+f"` parsed as a colour. Markup tags such as `[#+fff]` would too.
   - Fix: only hex digits are accepted.
   - Test: in `parse_hex`.

### Risks (open)

5. **`Grid::put` keeps a cell's old flags** (`grid.rs:120`). It sets the glyph and foreground and blends the background, but leaves `BOLD`, `REVERSE` and the other flags as they were. `blit` with `Blend::Over` replaces them.
   - Case: text printed over a row once drawn with `REVERSE` stays reversed.
   - Whether `put` should clear the flags is a decision: code may rely on setting flags first and printing after. To decide with `ae_ui` and `ae_render` in view.
6. **NaN zoom in `Camera2D`** (`camera.rs:80`, `88`). `set_zoom(f32::NAN)` or `zoom_by(NAN, …)` passes through `clamp` (NaN stays NaN) and turns every transform into NaN, which shows as cell 0 or garbage. Only reachable with bad input, such as a division by zero in a game's zoom code. Cheap to guard if it ever shows up.
7. **Huge grids** (`grid.rs:43`, `array2d.rs:17`). `Grid::filled` and `Array2D::new` compute `w * h` in i32. Past about 46k × 46k it overflows: a panic in debug, a wrong size in release. A grid that size couldn't be allocated anyway (16 bytes a cell), so this is left as is.

### Cleanups

8. `Grid::row` now says it panics outside the grid, and asserts with a message instead of a bare slice index panic.
9. `Grid::print_centered` doesn't clip to its rect, only to the grid; now documented. A `print_clipped(r, …)` may be wanted by `ae_ui` (check there).
10. `Rng::roll(n, sides)` with `sides < 1` returns `n` (each die rolls 1). A nonsense input with a harmless answer; left as is.

### Checked and fine

- **Porter-Duff `over`:** no division by zero, since the source alpha is above 0 in that path.
- **HSV conversion:** the wrap at 360° and NaN both land on a valid branch.
- **Box joining:** the masks and the stubs of each style are correct, and mixed styles join into the style drawn.
- **Markup:** byte slicing only happens at ASCII brackets; unclosed and unknown tags print as text.
- **Word wrap:** colours carry across lines; long words split; blank lines are kept.
- **`Camera2D`:** round trips, dead zone, bounds and anchored zoom are covered by tests.
- **`AnimPlayer`:** once, loop and ping-pong (including 1 and 2 frame tags); tags past the last frame are clamped; a long pause plays at most a lap.
- **PCG32:** matches the reference construction.
- **CP437:** the table round-trips, and look-alikes map to one code.
- **`Array2D`:** indexing panics name the point and size.
- **Docs:** the crate doc matches what the crate holds.
- **Tests:** `input.rs` and `layers.rs` have little or nothing to test beyond data; every other module has tests that check what they claim.

## ae_font (first pass, 2026-12-14)

All 7 files read: font, procedural, tiny, atlas, software, mask, lib. About 1.5k lines. 17 tests before, 20 after.

### Risks

1. **Font sizes weren't checked (fixed).** `font.rs` `FontSpec::parse` takes any number after `:`, and Rust parses `nan`, `inf` and negative numbers. So did code passing a size.
   - Case: `"default:0"`, `"default:-5"` and `"default:nan"` loaded a font whose cells came out 1×1 and whose glyphs were garbage, with no error. A size or forced cell over 2048 px made cells larger than the glyph atlas, which fails later, on the GPU.
   - Fix: `load` refuses sizes that aren't finite and in (0, 1024] (`MAX_PX`), and cells larger than the atlas side, saying why.
   - Test: `bad_sizes_are_refused_with_a_reason`.
2. **A full atlas gives tofu silently** (`atlas.rs:86`, open). Glyphs are added on first use and never evicted. Once all slots are used, every new character is the missing-glyph box, with no warning.
   - A 2048² atlas holds ~32k glyphs at 8×16 cells, but only ~1.4k at a 64 px font.
   - Options: a warning the first time it fills, eviction of glyphs unused for a while, or growing to a second page. To decide in `ae_render` (which owns the texture).
3. **A font path containing `@`** (`font.rs:129`, open). `FontSpec::parse` takes the last `@` as the start of a cell size, so `fonts/me@home.ttf` is refused as a bad spec. Rare; a quoted form or `@@` could escape it. Left as is.

### Test gaps (filled)

4. **CP437 sheets had no test.** This is the classic roguelike font format; loading, magenta keying, alpha sheets and wrong sizes were untested.
   - Test: `cp437_sheets_load_keyed_or_with_alpha` makes a keyed sheet and an alpha sheet and checks a glyph's rows, the keyed background, a full block and a character outside CP437, then a 100×100 image refused with a reason.
5. **Bold and underline in the CPU renderer had no test.** This renderer is the reference the GPU one must match.
   - Test: `bold_thickens_and_underline_fills_the_bottom`.
   - While writing it: the 8×8 font's `|` has a gap on its fourth row. That's how `font8x8` draws it, not a renderer bug.

### Checked and fine

- **The box-drawing arm table:** all 128 entries were checked against the Unicode names (light, heavy, double and mixed corners, tees, crosses, half lines).
- **The rest of the procedural glyphs:** dashes, arcs, diagonals, the block eighths, the quadrant bit table, the shades and the braille dot order (1-2-3-4-5-6 then 7-8). The cells join edge to edge.
- **TTF placement:** on the baseline, centred by advance width. The fallback fonts are scaled to the cell and shrunk when a symbol is too big. A glyph larger than a forced cell is centred and clipped.
- **Sheets:** wrong sizes are refused; alpha is used when present, else a magenta key with the top-left pixel as the test, else luminance.
- **Tiny fonts:** the tests check every printable ASCII character for shape, order, the spacing column and that no two glyphs are the same.
- **Atlas:** slot 0 is blank and slot 1 tofu; each glyph is rasterized and marked dirty once; missing characters are cached as tofu.
- **Docs:** the crate doc matches the crate.

## ae_render (first pass, 2026-12-14)

All files read:
- `lib.rs`, `terminal.rs`, `headless.rs`;
- `gpu/mod.rs`, `gpu/window.rs`, `gpu/cells.wgsl`, `gpu/post.wgsl`;
- `tests/gpu_matches_software.rs`.

About 2.1k lines. 4 unit tests before, 6 after. The 4 GPU tests ran on the real GPU (GL, UHD 620) and pass.

### Bugs

1. **Bold, underline, italic and blink leaked into the next frame (fixed).** `terminal.rs` `TermRenderer::render` began each frame assuming the terminal had no attributes on. If the last cell written in a frame was bold, the first changed cell of the next frame came out bold too, unless it was itself styled.
   - This was common: a bold status line at the bottom, then a plain cell changing at the top.
   - Fix: the current attributes are unknown at the start of a frame, so the first cell always resets them.
   - Test: `attributes_dont_leak_into_the_next_frame`.
2. **Wide and zero-width characters shifted the rest of the row (fixed).** A terminal draws 漢 or most emoji two columns wide and a combining accent zero wide. The renderer counted one column each, so every later cell in the row landed in the wrong column. The diff then wrote changes at the wrong places from that point on.
   - Fix: they show as `?` in the terminal. The GPU window still draws them scaled into one cell. This uses `unicode-width`, already in the build through wgpu.
   - Test: `wide_and_zero_width_characters_keep_the_row_in_place`.

### Risks (open)

3. **Mouse positions can be outside the grid.** In the letterbox around a scaled grid, or above or left of a centred terminal grid, both backends report cells with negative or too-large positions. That's on purpose (a drag can leave the grid), but every consumer must clip.
   - Check in `ae_app` and `ae_ui` that they do.
4. **The cell position on the GPU is `u16`.** A grid wider or taller than 65,535 cells would wrap silently. It can't happen in practice; an assert would make the limit explicit.
5. **The event loop is pumped once more after it exits.** `GpuBackend::poll` calls `pump_app_events` before checking `exited`. winit 0.30 tolerates it; it's worth a look in the winit update.

### Cleanups

6. The crate description still said "GPU comes in M1" (fixed).

### Performance (to the M12 backlog)

7. Every frame rebuilds and uploads an instance for every cell, with a `HashMap` lookup per cell for its glyph. Cheap at 160×90; at 86k cells (4×6 font at 1080p) it may show. Not measured yet.

### Checked and fine

- **The terminal diff:** a size change or resize forces a full redraw, the grid is centred and clipped, the cursor only moves when needed, and colors are re-sent after an attribute reset.
- **Terminal restore:** on drop and on panic, through a once-installed hook. Kitty key release is used only when the terminal supports it.
- **GPU passes:**
  - cells into an offscreen texture 1:1, then scaled with integer zoom when it fits;
  - bold and underline match the software renderer (the parity tests check it);
  - backdrop compositing with premultiplied cell alpha, and an sRGB target converted in the post shader;
  - the post bind group is rebuilt only when the size or the backdrop changes;
  - atlas slots are uploaded only when dirty.
- **The window:**
  - it presents only after `RedrawRequested` (the Wayland hidden-window freeze), and the frame pacing waits on the previous submission;
  - the surface is reconfigured when lost or outdated, and zero-size resizes are ignored;
  - BGRA screenshots are swizzled;
  - `AE_APP_ID` sets the Wayland app id and the X11 class.
- **`Headless`:** scripted events by frame, and the last grid kept.
- **`Grid::put` keeping flags (ae_core risk 5):** the renderers draw whatever flags a cell has, so the decision stays with `ae_ui` and the drawing code.

## ae_app (first pass, 2026-12-14)

All 3 files read: `lib.rs` (loop, `Ctx`, backend choice), `actions.rs` (`InputMap`), `gamepad.rs`. About 1.4k lines. 7 tests before, 8 after; several grew.

### Bugs

1. **An action's release was missed with Shift held (fixed).** `actions.rs` `InputMap::released`: `pressed`, `down` and `capture` treat `a` and `A` as one key, but `released` compared them exactly.
   - Case: hold Shift to sprint, let go of `a` (bound to "left"). The window reports `A` released, so `released(Left)` never fired. Anything waiting for the release (a charged jump, a held aim) stayed stuck.
   - Fix: it ignores case like the others. `Ctx::pressed` and `Ctx::released` stay exact, since roguelikes tell `d` from `D`.
   - Test: extended `keys_and_pads_press_hold_and_release`.
2. **Bindings to `,` and `#` didn't load back (fixed).** `InputMap::save` wrote `key:,` and `key:#`, but `load` splits bindings at commas and starts comments at `#`. Loading saved controls then failed, or dropped the key.
   - These keys are common in roguelikes (pick up, open/close).
   - Fix: they're named `key:comma` and `key:hash`.
   - Test: extended `bindings_save_and_load_as_text`.
3. **A resize was reported twice (fixed).** With `fit_window` in a terminal, crossterm's `Resize` and the loop's own `Resize` both reached the game in the same frame.
   - Fix: with `fit_window` the loop drops the backend's and reports the grid's size once, on the frame it changes.
   - Test: `a_resize_is_reported_once`, which uses a backend that grows like a terminal.

### Risks (open)

4. **`Ctx::mouse()` can be outside the grid** (see ae_render risk 3). Its doc says "position in grid cells"; it should say it may be outside, so games check. To confirm `ae_ui` clips.
5. **`Ctx::pressed` is case-sensitive but `Ctx::down` isn't.** That's on purpose (exact keys for commands, folded held state so Shift can't leave a key stuck), but surprising; both are documented on `down` only.
6. **`Binding::Key(Key::Other)` saves as `key:other`, which `load` refuses,** failing the whole file. `capture` never makes one, but `bind` can. Either refuse it in `bind` or let `load` skip it.
7. **A bad `AE_HEADLESS=abc` is ignored** and the game opens a window. A warning would help in CI.

### Checked and fine

- **Frame pacing:** a steady `next_frame`, no catching up after a stall, `dt` capped at 0.25 s and fixed under `Headless`.
- **Held state:** key, mouse and pad sets; cleared on focus loss and when the last pad disconnects; folded letters.
- **Zoom keys:** they step back to the start zoom; backends without zoom keep 1.
- **Post FX:** re-sent only when changed. The backdrop is set from `draw` through a `RefCell`.
- **`AE_FONT`, `AE_EXIT_AFTER`, `AE_SNAPSHOT`:** a window's screenshot is taken before it closes, the software render is used otherwise, and the terminal is restored before printing.
- **`InputMap`:**
  - contexts block those below them while active;
  - sticks have a dead zone, and crossing the press threshold counts as a press or release;
  - `stick` is normalised on diagonals;
  - `rebind` takes the binding from other actions and never duplicates;
  - `load` is all or nothing, with line numbers in errors.
- **Gamepads:** pads already plugged in are announced on the first poll; triggers come both as buttons and as 0..1 axes; there are none under `AE_HEADLESS` or `AE_NO_GAMEPAD`, so tests stay deterministic.

## ae_raster (first pass, 2026-12-14)

All 12 files read:
- `ascii.rs`, `render.rs`, `camera.rs`, `camera_rigs.rs`, `mesh.rs`, `terrain.rs`;
- `texture.rs`, `lighting.rs`, `texgen.rs`, `names.rs`, `picture.rs`, `lib.rs`.

About 5.9k lines. 57 tests before, 60 after.

### Bugs

1. **Mirrored meshes showed their inside (fixed).** A mirroring transform (negative determinant, such as `scale(-1, 1, 1)` to flip a character or a prop) reverses the triangles' winding on screen. Back-face culling then dropped the near faces and drew the far inside ones.
   - Both paths had it: `Mesh::transform`, which bakes the transform in, and `Renderer3D::draw`'s model matrix.
   - Fix: both reverse the winding when the determinant is negative.
   - Tests: `mirroring_keeps_faces_outward` (mesh: a mirrored torus winds outward; mirrored twice is unchanged) and `a_mirrored_model_shows_its_near_faces` (render: depth and normal at a mirrored cube's centre are the near face's).
   - The GPU renderer had it too: ae_gpu3d bug 1.
2. **Tiny procedural textures panicked (fixed).** `texgen::bricks` with more rows than pixels underflowed `course - 1 - iy`. `planks` under 6 pixels made `fbm` divide by a size of 0, and the noise lattice overflowed.
   - Fix: at least one pixel a course; `fbm` treats a size of 0 as 1.
   - Test: `tiny_sizes_dont_panic`.

### Risks (open)

3. **`Renderer3D::world_to_cell` can return a cell outside the view.** It returns `Some` for a point in front of the camera but outside the picture. Labels drawn there land outside the 3D view (the grid clips them, but they may cover UI). Callers should check `view().contains(p)`; or it could return `None`, which is an API change.
4. **`NameTable::insert` keeps a stale reverse entry.** Giving a second id a name already in use leaves the first id still named that when saving, so two ids save under one name. Rare (names come from one registry); a `debug_assert` or removing the first id's name would close it.

### Cleanups (done)

5. `add_glow_bg`'s doc comment had ended up on the helper above it (`soft`); it's back on `add_glow_bg`.
6. The crate doc linked the `picture` module as "image".
7. An empty `impl Heightmap {}` in `terrain.rs` was removed.

### Checked and fine

- **The rasterizer:**
  - exact integer edge functions with the top-left rule (the shared-edge test checks each pixel is drawn once);
  - near-plane clipping, perspective-correct interpolation, and depth stored both as NDC and as linear depth;
  - bad indices are skipped, not a panic.
- **Shadows:** the map snaps to texels, uses a 3×3 PCF, fades at its edge, and cutout materials cast per-pixel shadows. Fog skips `fog: false` (the sky).
- **The converters:**
  - every mode's cell function, and the edge field (inverse-depth Laplacian, so slanted floors give no edges);
  - quadrant splits with a margin, braille bit order, and shape matching with early-out;
  - glow kernel and field, auto exposure metering, separation and outlines;
  - stability: every mode with a history starts exactly like `draw`, and it releases when depth jumps.
- **Cameras:** the axes stay orthonormal with roll; rays and projection round-trip in both projections.
  - Rigs: orbit, fly cam, follow (log-space zoom, the wall ramp), isometric (grid-snapped panning), first person (critically damped landing dip), camera paths (Hermite through keys, flat ends, even pace, loops) and blends (to orthographic through a narrow perspective).
- **Meshes:** primitives wind outward with unit normals. OBJ handles negative indices, polygons and missing normals. Smooth normals weld across seams. Lathe and rock work.
- **Terrain:** bilinear heights clamp at the edges; holes open the mesh; chunk seams share heights and normals; skirts face out; splat weights normalise.
- **Textures:** bilinear sampling with repeat matches GPU texel centres; mips go down to 1×1, cutout mips keep the strongest alpha.


## ae_gpu3d (first pass, 2026-12-14)

All 16 Rust files and 9 shaders read:
- `lib.rs`, `ascii_pass.rs`, `letters_pass.rs`, `layer_pass.rs`, `gbuffer.rs`, `glyphs.rs`, `clusters.rs`, `shaders.rs`, `dynamic_scale.rs`;
- `sprites.rs`, `sprite_field.rs`, `particles.rs`, `field.rs`, `skin.rs`, `model.rs`, `ascii_sprite.rs`;
- `scene.wgsl`, `sprites.wgsl`, `particles.wgsl`, `field.wgsl`, `skin.wgsl`, `ascii.wgsl`, `letters.wgsl`, `layer.wgsl`, `bloom.wgsl`.

About 12k lines with tests; the integration tests run on the real GPU. 4 new tests.

### Bugs (fixed)

1. **Mirrored models showed their inside (the ae_raster bug, on the GPU).** Every scene pipeline culled with `FrontFace::Ccw`, so a draw or instance with a negative-determinant model (a flipped character or prop) lost its near faces and showed the far inside ones.
   - Fix: four more pipelines with `FrontFace::Cw` (cull and double-sided, colour and depth-only); each draw records whether it mirrors and picks its pipeline. `draw_instanced` with mirrored and plain copies mixed splits them into two draws. Shadows were already two-sided.
   - Test: `tests/mirrored.rs`: a plain, a mirrored and a mixed instanced cube each show their near face (depth 4.25, lit). Before the fix the mirrored cube read depth 5.75.
2. **Pipelined grid letters wrote a stale frame into a resized view.** With `pipelined_letters`, `apply` writes last frame's cells at this frame's view. After the view shrank (the buffers aren't remade then), last frame's 40-wide rows were laid out 30 wide: one frame of garbled letters.
   - Fix: each readback remembers the view it was made for; one made for another view is dropped (one frame without letters after a resize, as on the first frame).
   - Test: `pipelined_letters_skip_a_frame_made_for_another_view` in `tests/hybrid.rs`.
3. **A ground field with a resolution outside 8..=2048 was misplaced.** The textures clamp the resolution, but `GroundField::cell` (cell size, snapping, scrolling, the wave speed limit) used the raw one: at `resolution: 4` the shaders simulated 8 cells while the CPU snapped and scrolled by quarters.
   - Fix: `GroundField::cells()` is the clamped count, used everywhere (textures, cell size, the shaders' globals).
   - Test: `cell_size_matches_the_simulated_grid`.
4. **Shader errors at the start of a line pointed at the line before.** The hot-reload message counted lines with `str::lines`, which drops the last newline: an error at column 0 of line 2 said line 1.
   - Fix: count the newlines before the offset, plus one, in a function of its own (`locate`).
   - Test: `errors_point_at_their_file_and_line`.

### Risks (open)

5. **`set_terrain` panics on a malformed heightmap.** It asserts `heights.len() == resolution²`. Hand-edited data in a file takes the game down; ignoring it with a warning (flat ground) would be kinder.
6. **A skinned part whose primitive has no usable weights** (`SkinSource::new` returns `None`: weights missing or the wrong length) is drawn at the placement without its node's transform. Only bad files; fall back to `placement * world` for those primitives.
7. **Shader hot reload is process-wide**: `watch_shaders` on one renderer points every renderer at that folder (documented). `reload_shaders` builds a whole `Gpu3D` (buffers, glyph atlas, field pass) to take its pipelines: fine while developing, wasteful if it ever runs in a game.
8. **`AsciiSprite::placed` with `right` parallel to `normal`** gives a NaN transform (nothing drawn). Fall back to another axis, as `billboard` does.
9. **`draw_instanced` sizes surface glyphs from the first instance's scale** (`GlyphFit`): copies scaled very differently in one call get glyphs sized for the first. Commented in the code; worth a line in the method's doc.

### Cleanups (done)

10. The docs of `fit_hybrid` and `render_hybrid` had slipped onto `letter_grid` and `exposure` above them; both are back in place. A comment about the glyph array sat above the field textures in `scene.wgsl`; moved.
11. `encode_scene` repeated `encode_prep` line for line; it now calls it.
12. `letters.wgsl` sampled the front texture twice, for its colour and its alpha; once now.

### Performance (to the M12 backlog)

- Bind groups made every frame in `AsciiPass::encode` and `LettersPass::encode`, and one material entry per draw even for the same material. Not measured; noted with what to do.

### Checked and fine

- **The GPU twins of the CPU:** the ASCII pass is a line-by-line port of `ae_raster::ascii` (ramp with dither and scatter, edges with the structure tensor, half blocks, quadrants with margin, braille, shapes with early-out, glow, separation and figure rings, stability memory, metering), and `tests/matches_cpu.rs` compares whole frames. Rust's `round` (half away from zero) is reproduced with `rnd`.
- **Shading:** directional lights first, point lights from clusters; the cluster cover is conservative (tested with 20k samples, perspective and orthographic). Shadow PCF with the CPU's edge fade. Fog skips `fog: false`.
- **Buffers:** instance, material, cluster, sprite and joint buffers grow by powers of two and rebind when remade; readbacks pad rows to 256 bytes; half floats round to nearest even (tested).
- **Freeing:** meshes, textures, sprite batches, particle systems and models free their GPU memory, and ids are never reused (`tests/free.rs`); a model copy frees only its own bent vertices.
- **Skinning:** joint blocks aligned to the storage offset alignment, room for a whole skin past the last block, joint indices clamped in the shader.
- **Particles:** slots start staggered over a lifetime; burst and looping births; `dt` clamped to 0.1 s; unborn and dead slots draw nothing.
- **Sprite fields and budget:** ranks are bit-identical on CPU and GPU (an integer hash of the position bits); chunks send only what their nearest point keeps; the budget's bisection and easing are tested from three views.
- **Ground field:** ping-pong textures, scrolling by whole cells, the wave speed capped below the grid's limit, splashes that add up to zero water.
- **Glyph atlas:** sets cropped to their shared ink box and sorted by ink; mips keep the mean ink (tested); a full atlas or a missing glyph is an error, not a panic.
- **Dynamic scale:** steps down fast and up slowly with backoff (tested to settle and to stay within its limits).

## ae_fx (first pass, 2026-12-14)

All 5 files read: `particles.rs`, `ease.rs`, `shake.rs`, `noise.rs`, `lib.rs`. About 540 lines; 7 tests before, 8 after.

### Bugs (fixed)

1. **Particle drag depended on the frame rate.** `update` scaled velocity by `1 − drag·dt` each step: after one second at drag 2.5 a spark kept 8% of its speed at 240 fps but 2% at 4 fps, and any frame longer than `1/drag` stopped particles dead. A hitch changed how far sparks and blood flew.
   - Fix: `exp(−drag·dt)`, the same as the GPU particles; the doc now says what the number means.
   - Test: `drag_does_not_depend_on_the_frame_rate` (one second at 240 and at 4 steps).

### Risks (open)

2. **`Shake` keeps counting time forever.** `time` grows even at rest; after a day of play (~86 400 s) an f32 step of 1/60 s rounds to a visibly coarser one and the noise it samples gets steppy. Resetting `time` when trauma reaches 0 would cost nothing.
3. **`Tween::update` with a negative `dt`** walks `elapsed` below 0, and `progress` goes negative (an ease like `back_out` then extrapolates). Clamping `elapsed` at 0 would close it.

### Checked and fine

- Every ease is 0 at 0 and 1 at 1 (tested); `elastic_out` and `bounce_out` stay within their known overshoot.
- Tweens with zero or negative duration are done at once at their target.
- Noise stays in −1..=1 and is continuous (tested); `flicker` stays around 1.
- Shake grows with trauma², decays to exactly zero, and the camera turn is smooth (tested).
- Particle glyphs and colour gradients sample safely with empty or one-entry lists; drawing goes through `Grid::put`, which clips.

## ae_rogue (first pass, 2026-12-14)

All 5 files read: `fov.rs`, `light.rs`, `path.rs`, `mapgen.rs`, `lib.rs`. About 840 lines; 11 tests before, 12 after.

### Bugs (fixed)

1. **`bsp` with `min_leaf` 0 (or below) overflowed the stack.** A cut could make a partition 0 cells wide, which still counted as wide enough to cut again (`0 >= 0`), forever.
   - Fix: `bsp` treats `min_leaf` below 1 as 1 (documented on the field).
   - Test: `odd_options_still_make_a_dungeon`: zero, negative and crossed sizes all make a connected dungeon inside its border. It aborted the test run before the fix.

### Risks (open)

2. **Costs below 1 break A\*'s promise.** `astar`'s heuristic assumes every step costs at least 1 (documented). Cheaper cells (a road at 0.5) make it return paths that aren't the shortest; a zero or negative cost in `DijkstraMap` can loop through the same cells for a long time. A `debug_assert` on the cost, or scaling the heuristic by the least cost, would catch it.
3. **Tiny maps in the generators.** `bsp`, `cave` and `drunkard` below about 3×3 make rooms or walks on the border cells (the inner rectangle is empty or negative). No panic; the "wall border" promise just doesn't hold. Return an all-wall map below 3×3.

### Performance (to the M12 backlog)

- `astar` allocates two map-sized arrays per call and expands stale heap entries again (no closed check). Fine for a few monsters; with hundreds pathing on a large map, skip entries whose `g` has improved since they were pushed, and reuse the arrays.

### Checked and fine

- **FOV:** symmetric shadowcasting with exact rational slopes (tested symmetric on random maps), walls lit, radius as `r² + r` (round circles), out-of-map cells opaque.
- **Light:** each light lights a cell once (the FOV may visit twice), smooth falloff, colours add, walls cast shadows (tested); `apply` maps between map and screen.
- **Paths:** A\* with an admissible heuristic for 4 and 8 moves, the path excludes the start and ends at the goal, unreachable gives `None` (tested); Dijkstra maps skip stale entries, `flee` rescales and reruns, `downhill` only moves strictly closer.
- **Generators:** BSP rooms keep a gap to the next partition and the closest pair across each cut is joined; caves keep the largest region; the drunkard's walk is guarded against never reaching its coverage; all connected with a wall border (tested over many seeds).

## ae_io (first pass, 2026-12-16)

All 6 files read: `lib.rs`, `aeg.rs`, `xp.rs`, `ansi.rs`, `image.rs`, `tests.rs`. About 1.4k lines; 10 tests before, 11 after.

### Bugs (fixed)

1. **A corrupt `.aeg` run count aborted the program.** `fg: "0*99999999999999"` was expanded before the count was checked: an 800 TB allocation, and the process died (no error to show).
   - Fix: `unruns` refuses a run longer than the cells left, before growing.
2. **ANSI cursor moves sized the grid.** `ESC[999999999C` (or `B`, or `H` with big numbers) followed by a glyph grew a row or the row list to a billion cells.
   - Fix: `ansi::MAX_SIDE` (4096 columns and rows, the same limit as `.aeg` and `.xp`); cells drawn past it are dropped.
   - Test for both: `huge_counts_in_files_are_refused`. It aborted the test run before the fix.

### Risks (open)

3. **`.xp` decompresses without a limit.** `GzDecoder::read_to_end` takes whatever the gzip stream expands to; a small crafted file (a gzip bomb) can still exhaust memory before the size checks run. Read through `take(limit)`, with the limit from the largest legal file (64 layers of 4096² cells).
4. **Wide characters in `.txt` and modern ANSI** count as one column (`from_text`, `ansi::read`). CJK or emoji art lines up one cell short per wide glyph compared to a terminal. The terminal backend shows them as `?` anyway (ae_render bug 1); worth saying in the docs.
5. **Events aren't checked by `Document::check`.** An event on a frame past the last is kept and never fires (no panic). Dropping it on load, with the tags' check beside it, would tell the artist.

### Checked and fine

- **`.aeg`:** colours listed once and named by index; run-length counts and glyph rows checked against the size; a newer version is refused with a message; tags out of range refused on read and write (so ae_world's ping-pong note can't come from an `.aeg`). Round-trips everything (tested).
- **`.xp`:** version and layer count, column-major cells, magenta as transparent (and a magenta background nudged to 254 so it doesn't vanish), see-through glyphs given the colour under them, layer sizes checked against the data (tested against the spec).
- **ANSI:** CP437 versus UTF-8 detection, SAUCE width, ^Z ends the art, SGR with 256 and 24-bit colours, bold brightens in classic art, cursor save and restore, erase; classic writing keeps control bytes out of the art and writes a SAUCE record (round-trip tested).
- **Pictures:** PNG and GIF drawn through the software renderer; GIF delays clamp to what browsers honour, and sizes past 65535 are refused.

## ae_asset (first pass, 2026-12-16)

All 8 files read: `lib.rs`, `model.rs`, `anim.rs`, `assets.rs`, `player.rs`, `rig.rs`, `humanoid.rs`, `quadruped.rs`. About 3.7k lines; 30 tests before, 34 after.

### Bugs (fixed)

1. **Keyframe sampling panicked on odd input.**
   - A NaN time, which a game clock can produce, reached `partition_point(..) - 1` with 0 and overflowed.
   - A channel with times but no values indexed `values[0]` of an empty list.
   - Fix: `sample` returns `None` for a channel without keys, and the node keeps its transform. A NaN time or one before the first key gives the first key, and the key index is clamped, so keys out of order interpolate oddly but don't panic.
   - Test: `odd_channels_and_times_dont_panic`. It panicked with "attempt to subtract with overflow" before the fix.
2. **A glTF with fewer normals, UVs or colours than positions panicked the loader.** The `gltf` crate doesn't check that the attribute counts match, and `mesh` indexed `normals[i]` for every position.
   - Fix: the loader refuses such a mesh with an error, like an index out of range.
   - Test: `short_attributes_are_an_error`. It failed with "index out of bounds" before the fix.
3. **A loader that panicked left its asset loading for ever.** The worker thread died with the job, no `Done` came back, and `Assets::wait` spun for ever. Each panic also lost a worker.
   - Fix: the worker catches the panic and reports it as that asset's error, with the panic message, then goes on to the next job.
   - Test: `a_panicking_loader_fails_its_asset`. It hung past the 60 s timeout before the fix.
4. **A rig part given no bones collapsed to the origin.** Its weights were all zero, so `skin_mesh` multiplied every vertex by a zero matrix.
   - Fix: the part follows the rig's first bone, rigidly (as the glTF loader already does for zero weights).
   - Test: `a_part_without_bones_keeps_its_shape`.

### Risks (open)

5. **Skin joint indices aren't checked against the skin on load.** `skin_mesh` and `skin_matrices_from` fall back to the identity for an index past the joint list, so a bad file draws oddly but doesn't panic. A load-time check would tell the artist.
6. **`events_between` stops after 64 laps.** An update spanning more than 64 loops of a short clip (a long pause, a huge `dt`) drops the later events. It is harmless for footsteps, but a gameplay event could be missed. The cap could be the number of laps `to` actually reaches, with at most one event of each name per lap.
7. **Hot reload compares modification times only.** A file replaced by another with the same modification time (some copy and sync tools keep it) isn't reloaded. Comparing the size as well would catch most of these.
8. **Figure settings aren't clamped everywhere.** `Quadruped` takes zero or negative legs, girth and tail as they are. Zero builds a degenerate but drawable model (checked), but negative values turn the meshes inside out. `Humanoid` clamps its height, build and head size.

### Cleanups

- The `Humanoid::build` and module docs now list all nine clips (they listed four and six).
- `Rig::part` documents what a part with no bones does.

### Performance

- `Player::pose` clones the rest pose for every track each frame, and `Pose::world` allocates a matrix list each call. A character with a cross-fade and a layer makes about 4 allocations of a node list per frame. `skin_mesh` clones the whole mesh. This is fine for a few characters; see the M12 backlog.

### Checked and fine

- **glTF:**
  - textures in every pixel format, 16-bit images keeping the high byte, floats clamped;
  - materials mapped to the raster material (alpha mask cutoff, double-sided, unlit);
  - non-triangle primitives skipped, indices checked, normals computed when missing;
  - weights normalised, with zero sums made rigid;
  - parents set from children, roots from the default scene, and nodes outside every scene still reached by `world_from_local`.
- **Animation:**
  - cubic splines use (in, value, out) with tangents scaled by the key gap;
  - rotations are interpolated on the shortest path and normalised;
  - looping uses `rem_euclid`, so negative times work;
  - one-shots hold their ends;
  - `stride` ignores moments with every foot in the air.
- **Player:**
  - cross-fades take over a fading copy, with no jump;
  - synced play keeps the phase;
  - one-shot layers fade out by themselves;
  - root motion adds up over laps, and the pose keeps the root's start on x and z (tested over 5 laps).
- **Assets:**
  - one handle per path and type;
  - code-made assets have no path, so hot reload skips them;
  - a failed reload keeps the last good version;
  - the modification time is read before loading, so a save during a load loads again;
  - workers stop when the job channel closes in `Drop`.
- **Rig, Humanoid and Quadruped:** bones rest unrotated, with inverse binds at the bone heads, so the rest pose skins to the bind mesh (tested). Builds with zero settings, including a zero height, length or girth, don't panic.

## ae_world (first pass, 2026-12-16)

All 13 source files read (`lib.rs`, `time.rs`, `transform.rs`, `sim.rs`, `spatial.rs`, `camera_track.rs`, `grid.rs`, `grid_art.rs`, `ground.rs`, `stream.rs`, `render.rs`, `scene.rs`, `inspect.rs`) and the 7 test files. About 5.5k lines; 34 tests before, 40 after. All three notes from earlier crates are settled here: bug 1 is the ping-pong note; the first-frame events and heightmap notes are under "Checked and fine".

### Bugs (fixed)

1. **Clips from tags past the frames panicked.** `Clip::from_animation` clamped a tag's end for the way out, but a ping-pong tag's way back used the unclamped end, indexing past the frames. A tag that starts past the last frame gave a clip with no frames, and drawing it indexed `frames[0]`.
   - This happens with a hand-edited `.aeg`, or frames deleted in ae_paint after tagging.
   - Fix: the way back uses the clamped end; a tag holding no frame gives `None`; a clip with no frames, even one made in code, draws as the entity's glyph.
   - Test: `clips_from_tags_past_the_frames_dont_panic`. It failed with "index out of bounds" before the fix.
2. **`SpatialIndex::within` hung on a big radius.** It walked every cell of the square around the query, empty or not: radius 1e7 with 1 m cells is about 10¹⁴ cells. An "everything in range" query, or an infinite radius, froze the game.
   - Fix: when the square holds more cells than the index has occupied ones, it looks at the indexed entities instead. A NaN radius finds nothing.
   - Test: `a_huge_radius_answers_at_once`. It hung past the 60 s timeout with the fallback disabled.
3. **`TerrainStream` ignored `chunk_size` and `skirt` set after it started.** Both are public fields, but the worker threads copied their values when the stream was made. A new skirt did nothing, and a new chunk size built chunks at the old size in the new places (holes and overlaps).
   - Fix: each job carries the size and skirt the stream has when it sends the job.
4. **`TerrainStream` panicked when given fewer detail levels.** `wanted` indexed `lods[c - 1]` for a chunk loaded at level `c`, which panicked once `lods` was shorter.
   - Fix: a level now gone counts as out of range, and the chunk is rebuilt at a level that exists.
   - Test for 3 and 4: `stream_settings_can_change_while_it_runs`. Before the fix it panicked with "index out of bounds", and with three levels sampled out to x = 4048 (old size) for chunks wanted at x ≤ 1012.
5. **A big `TerrainPatch` resolution overflowed or exhausted memory.** `flat` computed `n * n` in `u32` (it overflows past 65535). A scene file with `resolution: 100000` and no heights asked `heightmap` for 10¹⁰ samples.
   - Fix: `TerrainPatch::MAX_RESOLUTION` (2049 samples a side) holds every use of the resolution.
   - Test: `huge_patch_resolutions_are_held_down`. It failed with "attempt to multiply with overflow" before the fix.
6. **The inspector couldn't write back an enum variant holding one tuple or struct.** `Pair((1.0, 2.0))` became the same `Val` as a two-value variant and was written `Pair(1.0, 2.0)`, which RON refuses for a newtype variant. A variant holding a struct was written `At(x: 3.0, y: 4.0)` and refused the same way.
   - RON's `UNWRAP_VARIANT_NEWTYPES` extension would accept these, but it also changes how `Some((…))` is read, and broke materials. It was tried and reverted.
   - Fix: such a variant holds its value in a one-value `Tuple`, written `Pair((1.0, 2.0))`. The path to a field gains a `.0` (`"At.0.x"`). Scalars, lists, options, struct variants and tuple variants are unchanged.
   - Test: `variants_of_every_shape_go_through_the_inspector` (and through a saved scene). It failed with "Expected opening `(`" before the fix.

### Risks (open)

7. **A `TerrainPatch` as the ground uses only its entity's position.** The mesh is drawn with the full world transform, but the `Terrain` it gives ignores rotation and scale, so a turned or scaled patch is walked on where it isn't drawn. Its `Terrain` also stays after the patch is despawned. With several ground patches, the last one changed wins, not "the first drawn" as the docs say.
8. **A panicking `HeightField` loses a stream worker,** and its chunk stays "building" for ever, as with ae_asset bug 3. Catching the panic on the worker would fix it the same way. A `chunk_size` of 0 makes `update` loop over 2³² keys; it should be clamped.
9. **`AsciiSpriteDraw::playing` panics on an animation with no frames** (`anim.frames[0]`).
10. **`SceneRegistry::capture_node` recurses** once per level of the hierarchy, so a very deep chain (thousands of levels) could overflow the stack. Loading is protected by RON's own depth limit.
11. **Sprite clips fire frame 0's events only on a loop's wrap,** not when a looping clip is first entered. The walk shares its time with the idle, so it usually starts mid-cycle anyway. One-offs fire frame 0 as they start, matching `ae_core::AnimPlayer` since its fix.

### Performance

- `draw_world` hashes every height and paint weight of every `TerrainPatch` each frame to notice changes: 4 M samples a frame for one full-size patch. A change counter on the component (or bevy's `Changed`) would skip it.
- `TerrainPatch::height_at` clones all the heights (through `heightmap`) for one height. Gameplay calling it per entity per frame should use the patch's `Terrain` instead; the method could sample directly.

### Checked and fine

- **Time:**
  - fixed steps accumulate scaled time, capped at `max_steps` with the rest dropped;
  - `alpha` is clamped;
  - a non-finite frame time counts as 0;
  - paused with `step_once`, one step runs;
  - inside fixed systems, `delta` and `elapsed` are the step's.
- **Transforms:**
  - `propagate` goes from the roots down with interpolation and the ground lean;
  - `world_transform` walks the parents on demand;
  - `looking_at` handles a target at the eye.
- **Sim:**
  - startup runs once and its spawns get world transforms before the first step;
  - messages last two frames;
  - trackers are cleared after each frame.
- **Grid:**
  - the index tracks moves, removals and blocker changes, and marks sight stale;
  - FOV is rebuilt when the map size changes;
  - light skips lights out of the area, and a light inside a wall still lights its room;
  - placement in 3D jumps on spawn and glides otherwise;
  - zoomed-out drawing picks the most interesting tile;
  - the colours in files round-trip as hex.
- **Grid art:**
  - mirrored frames swap pointing glyphs;
  - tiles are painted into a scratch grid and lit between tile centres;
  - sprites are drawn by row, so the lower one stands in front;
  - events between frames are counted once through, and wrap when looping.
- **Ground:** brushes clamp to the patch and do nothing off its edge; `heightmap` resizes the heights to `n²`, so a short list can't reach ae_gpu3d risk 5 from here.
- **Stream:**
  - chunks are built nearest first with 10% slack at level boundaries;
  - built chunks the focus has left are dropped;
  - content comes and goes with its chunk;
  - workers end when the job channel closes.
- **Scenes:**
  - unknown components name the registered ones;
  - errors carry their line;
  - ids are saved by name;
  - `spawn_at` places roots only;
  - a save is stable (roots in spawn order).

## ae_physics (first pass, 2026-12-16)

All 3 files read: `lib.rs`, `joints.rs`, `tests.rs`. About 1.8k lines; 17 tests before, 21 after (plus 2 doctests).

### Bugs (fixed)

1. **A dynamic body moved by the game didn't go there.** `sync_bodies` applied `Transform` changes only to kinematic and fixed bodies. A respawned or teleported crate kept its old place in the physics. If it was asleep, the write-back skipped it, so its `Transform` showed the new place while it collided at the old one.
   - Fix: a dynamic body whose `Transform` differs from its own place is moved there and woken. The write-back keeps the two equal otherwise, so this doesn't fight the simulation.
   - Test: `a_dynamic_body_moved_by_the_game_goes_there`. Before the fix the ball stayed at (8, 3, −2) and never fell.
2. **Something spawned inside a trigger never reported entering.** When anything new is added, `sync_bodies` runs collision detection at once (so rays and characters see it before the step), but it passed no event handler, and the "started" event was dropped there. Players spawned on a pressure plate, or crates dropped into a zone, were missed.
   - Fix: that detection collects its events with the step's.
3. **Something despawned inside a trigger never reported leaving.** rapier sends the "stopped" event after the collider is removed; the step looked up the collider to name its entity, found none, and dropped the event. A zone kept counting a creature killed inside it.
   - Fix: `Physics::remove` remembers removed colliders' owners until the next step has sent their last contacts.
   - Test for 2 and 3: `despawned_things_leave_their_triggers`. Before the fix it saw no "started", and once that was fixed, no "stopped".
4. **A triangle mesh indexing past its vertices panicked inside parry.** This comes from a scene file or a mesh with stray indices.
   - Fix: `Collider::build` checks the indices and makes no collider for a bad mesh, as it already did for a hull of too few points.
5. **A NaN in a shape panicked rapier,** with an assertion in its island manager, once other bodies were around. The NaN could be a size, an offset, a scale or a spawn position. Each was harmless alone; together they broke the whole physics world.
   - Fix: shapes with a non-finite size, point, offset or scale make no collider. A body placed at a non-finite position waits until it has a real one, and a non-finite `Transform` edit is ignored.
   - Test for 4 and 5: `broken_shapes_are_left_out`. It covers ten broken shapes, a zero scale, a NaN spawn, a body sent to NaN, a kinematic body given a NaN rotation, and a character asked to walk at NaN, and checks the rest of the world still works. Before the fixes it panicked in parry (indices) and in rapier (NaN).

### Risks (open)

6. **Changes to `Collider` and `Body` after creation are ignored.** An inspector edit to a radius or friction, making a body dynamic, or turning a collider into a sensor does nothing until the entity is respawned. Removing `Body` but keeping `Collider` leaves a dynamic body. The editor will need this; rebuilding on `Changed<Collider>` / `Changed<Body>` would cover it.
7. **`Physics::rapier` hands out the rapier world.** Removing bodies or colliders through it leaves the entity maps pointing at stale handles. The lookups tolerate that (no panic), but the entity is never rebuilt.
8. **`ray_hits` stops after 64 surfaces,** which is enough for any real scene, and **`overlapping_ball` dedups only neighbours.** That is fine while each entity has one collider, which this API ensures.
9. **Characters' capsules don't follow `CharacterController` changes either,** so a crouch that halves `height` keeps the old capsule. The same rebuild as risk 6 would cover it.

### Performance

- `sync_bodies` looks at every entity of the world each fixed step to find new physics entities (its query has only optional components), and checks every known body is still alive. With thousands of entities that is a full scan 60 times a second. `Added<Collider>`, `Added<Body>` and `RemovedComponents` would touch only what changed.

### Checked and fine

- **Shapes:**
  - scaled by the entity's scale (balls by the largest axis, capsules and cylinders by their own);
  - heightfields transposed to rapier's column order and placed where the heightmap is (tested against rays);
  - 2D shapes are `PLANAR_DEPTH` thick.
- **Characters:**
  - skin gap, autostep, snap only when not rising, slope limits;
  - jumps only when grounded;
  - shoves decay exponentially;
  - hitting a ceiling stops the rise;
  - landing speed reported;
  - planar characters keep z.
- **Queries:**
  - rays and casts skip sensors and the given entities;
  - `ray_hits` flips normals when leaving a solid;
  - `sphere_cast` doesn't stop at a starting overlap.
- **Joints:**
  - frames are measured once, so a motor or limits change doesn't re-measure;
  - planar joints lock only what the plane leaves free;
  - scenery counts as the world;
  - joints wait for their bodies;
  - a joint from a body to itself is harmless (`a_joint_to_itself_is_ignored`).
- **Events:** sensors see kinematic bodies and characters, and `ReportContacts` adds solid contacts.

## ae_nav (first pass, 2026-12-16)

Both files read: `lib.rs`, `tests.rs`. About 1k lines; 10 tests before, 11 after.

### Bugs (fixed)

1. **A cell size of zero or less broke the grid.** `build` clamped the cell to 1 mm when sizing the grid but kept the settings as given. Every other use read the raw cell: column centres, the column under a point, clearance. With `cell: 0.0`, every floor sat at the origin and finding a column divided by zero.
   - Fix: the grid keeps the clamped cell in its settings.
   - Test: `a_zero_cell_is_the_smallest_cell`. It failed with "left: 0.0" (the stored cell) before the fix.

### Risks (open)

2. **A NaN goal walks at NaN.** No floor matches a NaN goal, so the agent treats it as off the grid and heads straight for it. Its `CharacterMove` becomes NaN; the physics copes (ae_physics bug 5's test), but the agent goes nowhere and reports `Moving`. Treating a non-finite goal as `NoPath` would say what happened.
3. **A very large area at a fine cell** (1 km at 0.25 m is 16 M columns) is built in one go on the calling thread, and `cols * rows` is an `i32`. Big worlds need the grid in tiles, streamed like the terrain. This is planned work, not a bug.
4. **Agents replan every half second while their goal moves,** each a full A* (see Performance). That is fine for a few followers; a crowd chasing the player will show.

### Performance

- `route` allocates its cost and parent lists over every floor of the grid for each plan (160 k floors for a 100 m square: about 1.3 MB per plan). Reusable scratch lists in `Navigation` (with a generation counter, instead of clearing) would make planning allocation-free.

### Checked and fine

- **Floors:** layered per column (under an arch and on it); steep floors and floors with little headroom left out; heightfield grid lines found with a nudged ray.
- **Links:**
  - each neighbour pair is checked once, at knee height;
  - between sloping floors, the rise allowed follows the slope rather than the step;
  - diagonals need both straight neighbours open (no corner cutting).
- **Clearance:** a Dijkstra from the edges, so one grid serves agents of every width.
- **A\*:** octile heuristic plus the climb; stale heap entries skipped.
- **Paths:**
  - string-pulled by walking the columns the line crosses;
  - they end on the goal itself when it's on the goal's floor;
  - off the grid, an agent goes straight to its goal.
- **Steering:**
  - looks ahead at the closest approach and passes on the right head on;
  - never walks further into someone it touches, and never turns straight back;
  - stops beside someone standing on its goal;
  - replans when stuck.

## ae_ai (first pass, 2026-12-16)

All 6 files read: `lib.rs`, `fsm.rs`, `bt.rs`, `utility.rs`, `perception.rs`, `tests.rs`. About 800 lines; 6 tests and 3 doctests, unchanged. No bugs found.

### Risks (open)

1. **`Bt::wait` with a NaN time runs for ever.** `time >= NaN` is never true. A negative or zero wait succeeds at once, which is fine.
2. **Perception remembers despawned entities** until their memory runs out (`Senses::memory`, 10 s by default). A creature chasing a remembered enemy that's gone walks to where it last was. That suits a search, but a game must check the entity still exists before acting on it, and the docs don't say so.
3. **Sequences don't re-check finished steps while a later one runs** (a "memory" sequence: a guard keeps walking to the door though the check before it would now fail). This is the documented design. Priorities that must interrupt belong in a `Select` above, as the test does; worth a line in the docs for whoever writes trees.

### Performance

- `count` (a subtree's size) is recomputed recursively on every tick by every select and sequence for each child: O(nodes × depth) a tick. Sizes stored once in `BehaviorTree::new` would make it O(nodes).
- `perceive` casts a ray from every creature to every noticeable thing in range and cone each fixed step (n × m). Fine for tens; hundreds of creatures want the spatial index (`SpatialIndex::within(range)`) first, and checks spread over a few steps.

### Checked and fine

- **State machine:** `go` to the same state changes nothing; `entered` holds until the next tick.
- **Behavior trees:**
  - each node's memory is at its preorder index;
  - a select resets the child it interrupts;
  - a sequence resumes from its running step and restarts after it finishes;
  - `Wait` restarts on success;
  - `Not`, `Try` and `UntilFail` pass `Running` through.
- **Utility:**
  - considerations multiply, and a zero (or a NaN, which counts as 0) rules an option out;
  - a NaN weight never wins;
  - momentum goes only to the current choice.
- **Perception:**
  - the cone is measured across, not up and down;
  - everything within `near` is noticed;
  - sight needs a clear ray, skipping the looker and the target;
  - unknown noises are merged within 2 m;
  - memory ages each step and forgets past `memory`.

## ae_audio (first pass, 2026-12-16)

All 3 files read: `lib.rs`, `synth.rs`, `tests.rs`. About 1.9k lines; 16 tests before, 18 after (1 more ignored: a cost measurement), plus 2 doctests.

### Bugs (fixed)

1. **Too many sounds at once crashed the game.** `Audio::emitter` `expect`ed room in kira's mixer, which holds a fixed number of tracks. Every `play_at` one-shot also takes a track until its sound ends. A battle's worth of one-shots, or a level with many torches, panicked with `ResourceLimitReached`.
   - Fix: an emitter made without room is silent (`Emitter::is_silent`), and everything it does is nothing. The game goes on with the sounds it has. `play_at` already dropped what didn't fit.
   - Test: `running_out_of_tracks_goes_quiet_not_down`, with 400 one-shots and 400 emitters. It panicked before the fix.
2. **NaN volumes reached the mixer.** `Volumes::from_line("master=NaN")` kept the NaN (`clamp` passes it through), and `decibels(NaN)` returned NaN. A corrupt settings file could put NaN into the master volume.
   - Fix: `from_line` keeps the default for a NaN, and `decibels` gives silence for anything not above 0.001, NaN included.
   - Test: `nan_volumes_are_refused`. It failed with "left: NaN" before the fix.

### Risks (open)

3. **Some synth calls with nonsense arguments allocate without bound.** `synth::pulse` with `bpm` 0 makes an infinite beat: `Samples::silence(inf)` asks for `usize::MAX` frames and aborts. Code calls these with constants today; a tempo from data should be clamped.
4. **`Samples::mix` ignores the other buffer's sample rate.** A file loaded at 44.1 kHz (`Sound::samples`) mixed into synth buffers at `RATE` plays at the wrong pitch. Resampling, or refusing the mix, would fix it.
5. **`Sfx::new` and `Samples::stereo` assert** that they have a sound, and that both sides have the same length. Both are programmer errors with clear messages; fine, but they are panics on public paths.

### Checked and fine

- **Takes:** never the same take twice running; pitch and gain spread around the set gain; the seed is kept through clones.
- **Spatial sound:**
  - distance fade and pan through kira's spatial tracks;
  - occlusion is a low-pass in even pitch steps plus a few dB, eased;
  - a one-shot track persists until its sound ends.
- **Reverb:** zones blend smoothly at their edges, and the open air fills what they leave. Changes are eased and sent only when they change.
- **Music:** layers start on the same clock tick, so they stay in time; a layer missing from the mix is silent; only changed layers are re-faded.
- **Synth:**
  - seamless loops by an equal-power cross-fade;
  - the state-variable filter is stable while its cutoff moves, and recomputes its coefficient only on a 0.2% change;
  - PolyBLEP saw;
  - vowel indices wrap.
- **Volume settings:** the line format round-trips, and unknown keys are ignored.

## ae_ui (first pass, 2026-12-16)

All 4 files read: `lib.rs`, `controls.rs`, `speech.rs`, `tests.rs`. About 1.8k lines; 12 tests before, 14 after, plus 1 doctest. The note from ae_render (mouse cells outside the grid) is settled here: every mouse use checks the widget's rect first.

### Bugs (fixed)

1. **Sliders over a high-to-low range panicked; a zero step made NaN.**
   - Every frame ended with `value.clamp(min, max)`, which panics in Rust when `min > max`. A setting whose range runs downward (less is more) crashed the frame it was drawn.
   - A click on a slider with `step` 0 divided by zero, and the value became NaN.
   - The bar's fill divided by `(max - min).max(1e-9)`, which is wrong for a downward range.
   - Fix: the value clamps to the range whichever way round it's given, and snaps only for a positive step. A NaN keeps the value it had. The bar fills from `min` toward `max`, and right moves toward `max`.
   - Test: `odd_slider_ranges_hold`, covering 1→0, a zero step and an empty range, with keys and a click. It panicked with "min > max" before the fix.
2. **A line said again with fewer choices could pick one that's gone.** `Speech::say` with the same key kept the highlighted pick. With choices dropped (a condition no longer met), Enter returned `Chose(2)` of one choice, and a game indexing its list with it panics.
   - Fix: `say` keeps the pick within the new choices.
   - Test: `fewer_choices_keep_the_pick_in_range`. It failed with pick 2 of 1 before the fix.

### Risks (open)

3. **The dialogue box wraps the letters spelled so far,** so a long word starts at the end of a row and jumps to the next as it grows. Wrapping the whole line once and showing a prefix of those rows would keep words still.
4. **`Controls::selected` is public and not checked while listening:** a game setting it past the actions, then a key arriving, indexes out of range. The list clamps it only when drawn, which comes after.
5. **Ids are FNV hashes of names,** so two different names can share one; that is unlikely, but focus would then jump between the two widgets. `id_n` mixes in a number for rows built in a loop.

### Checked and fine

- **Focus:**
  - the first widget is focused when nothing is;
  - the mouse focuses only when it moves or clicks;
  - what input is left at the end moves the focus round, and back is left for the window.
- **Lists:**
  - the selection is clamped to the items;
  - they scroll to keep it in view, and with the wheel within range;
  - a click below the last row does nothing;
  - arrows show when there's more.
- **Item grids:** moves stay within the slots, and the name tooltip goes under the whole grid.
- **Text fields:**
  - they work in chars, not bytes, so UTF-8 is safe;
  - max length and allowed letters are applied;
  - the cursor is kept per field and clamped when the text changes outside;
  - they scroll to show the cursor, and secret fields show the mask.
- **Tooltips:** kept inside the grid.
- **Controls screen:**
  - escape cancels a rebind;
  - one binding of each kind (keyboard and mouse, or pad) per action;
  - a key taken from another action is reported.

## ae_story (first pass, 2026-12-16)

All 4 files read: `lib.rs`, `expr.rs`, `quest.rs`, `tests.rs`. About 1.55k lines; 10 tests before, 11 after.

### Bugs (fixed)

1. **A dialogue that jumps round without saying anything hung the game.** Examples are `<<jump A>>` in node A, or two nodes jumping to each other while an `<<if>>` that would speak is false. `Dialogue::next` looped forever inside one frame. Parsing checks only that jump targets exist, and a loop can be silent or not depending on variables, so it can't be refused when read.
   - Fix: past 100,000 statements without a line, choices or command, the conversation ends.
   - Test: `a_silent_jump_loop_ends`, covering a self-jump and a two-node loop past a false `if`. It timed out before the fix.

### Risks (open)

2. **Expressions and blocks parse recursively,** so thousands of nested `(` or `not`, or very deep indentation, overflow the stack. Scripts are the game's own today; scripts from mods should be held to a depth.
3. **A line's speaker is guessed from `Who: text`** (32 bytes or less before `: `). A narrated line like `Note: the door is locked` gets "Note" as its speaker. This is documented and works as Yarn does; an escape (`\:`) would help.
4. **`Value::num` reads strings with Rust's float parser,** so `"inf"` and `"NaN"` are numbers, and NaN compares unequal to itself (`$x == $x` is false for one). This is harmless for game-written values.

### Checked and fine

- **Expressions:**
  - precedence and left association;
  - `=` read as `==`, as in Yarn;
  - an unterminated string or bad number is an error, not a panic;
  - divide by 0 gives 0;
  - unset variables are false, 0 and "" alike.
- **Parsing:**
  - comments are kept inside strings (`http://`);
  - `elseif` / `else` / `endif` nesting, and nothing after `else`;
  - choice groups with bodies and conditions;
  - jumps to missing nodes and duplicate nodes are refused.
- **Running:**
  - choices whose conditions fail are skipped, and a group with none open is passed over;
  - visits are counted on entry and on jump;
  - `Conversation` shows a line with the choices after it, and commands come as they're reached;
  - an out-of-range pick does nothing.
- **Translation:** `#line:` ids are kept, and speakers translate through `who:`.
- **Quests:**
  - the stage before `quest:` is an error;
  - fields are kept in order, with indented fields going to the stage;
  - in the journal, reaching a stage again changes nothing, entries are newest first with the open ones before the finished, and unknown stages are skipped.

## ae_game (first pass, 2026-12-16)

All 2 files read: `lib.rs`, `tests.rs`. About 590 lines; 4 tests before, 5 after, plus 1 ignored doctest.

### Bugs (fixed)

1. **A save slot could be a path.** `Store::save("../settings", …)` wrote `settings.ron` over the game's settings. With `Store::at`, and on Windows and macOS where the saves folder sits under the config folder, `..` is the config folder. A slot the player names (a save list with typed names) could overwrite any `.ron` the game can reach. `load`, `info` and `delete` had the same issue.
   - Fix: a slot is a name. One that is empty, contains `/`, `\` or NUL, or starts with `.` is refused with `StoreError::Format`.
   - Test: `slots_stay_in_the_saves_folder`. "../settings" saved, over the settings, before the fix.

### Risks (open)

2. **`write_safely` doesn't sync** the temp file before the rename. After a power loss, some filesystems (ext4 without `auto_da_alloc`, others) can leave an empty save. `File::sync_all` before the rename would cost a few milliseconds per save.
3. **`Strings::fmt` fills arguments one after another,** so an argument whose value contains `{other}` (a player's name) is filled again by a later one. It should be a single pass over the template.
4. **`Store::list` reads and parses every save in full** to get its header, because `IgnoredAny` still parses the data. With large saves, a save screen opening takes that long. A summary file beside each save, or a header line first, would keep the list cheap.

### Checked and fine

- **The state stack:** never empty, and `pop` keeps the last state.
- **Settings:** missing or unreadable settings give the default.
- **Saves:**
  - saves are versioned, and newer versions are refused with `TooNew`;
  - `load_with` hands the version to the reader to migrate;
  - writes go to a temp file then rename;
  - the list is newest first, with ties by slot name;
  - a save that doesn't read is left out of the list.
- **Strings:**
  - fall back to the first language, then to the key;
  - `missing` lists a translation's to-do keys;
  - `\n` in tables becomes a new line.

## ae_script (first pass, 2026-12-16)

All 4 files read: `lib.rs`, `bind.rs`, `convert.rs`, `tests.rs`. About 1.5k lines; 8 tests before, 10 after.

### Bugs (fixed)

1. **One script call could take the game's memory.** The operation limit (2M) stops runaway loops, but a single built-in call can be huge: `"x".pad(100_000_000, 'x')` built a 100 MB string (27 s in a debug build), and `[].pad(…)` an array of any size. A mod's script, or a typo in a count, could exhaust memory in one line.
   - Fix: strings are held to 4 MiB, and arrays and maps to 1M items, past which the call is an error and the game runs on.
   - Test: `giant_values_are_refused`, which builds the giant string, the giant array, and a normal 1000-letter string. The first assertion failed before the fix.

### The note from ae_world (variants)

Since ae_world bug 6, a newtype variant holding a struct or tuple is `Variant(name, Tuple([inner]))`. Scripts see this as `#{ Ball: [#{ r: … }] }`, with dotted path `"Ball.0.r"`, the same as the inspector. `from_dynamic` follows the template, so a script's map goes back into the same shape. This is documented in `convert.rs`.
- Test: `scripts_edit_variants_of_every_shape`, covering newtype-of-struct and newtype-of-tuple (whole and by path), a struct variant, and a unit variant.

### Risks (open)

2. **The world is lent to bindings through a raw pointer in a thread-local.** If a binding panics inside a call, the thread-local keeps the dangling pointer. Nothing reads it outside a lend today, because every engine call goes through `lend`. A drop guard that clears it would make that hold by construction.
3. **`move_toward` with a NaN step, or `vec3` from NaN,** writes NaN into a `Transform`. Physics skips non-finite bodies (ae_physics bug 4), but the renderer and spatial queries see NaN. Bindings could refuse non-finite positions.
4. **`deliver` drops events sent to entities without a started script,** for example one placed this frame whose `on_start` hasn't run. That is silent; the sender may expect it to arrive next frame.
5. **The Rhai engine has no module resolver limits.** `import` reads files relative to the working folder, so a mod can import any `.rhai` file it can name. That is harmless for code-only scripts, but worth a sandboxed resolver once mods are shared.

### Performance

- **Each hook call:**
  - builds a fresh `Scope`;
  - clones the registry and prefab `Arc`s;
  - copies the RNG in and out;
  - `has()` allocates a `String` for the hook name to look it up.
- `run` collects and sorts every scripted entity each frame. Hundreds of scripted entities are fine; thousands would want the list cached.

### Checked and fine

- **Compiling and reloading:**
  - compile errors keep the game running;
  - a failed reload keeps the last good version;
  - files are recompiled when their time changes, including one missing at first then created.
- **Hooks and `this`:**
  - a hook is called only if the file has it with that number of arguments;
  - `this` is kept across calls and reloads;
  - a changed `Script.path` starts a fresh state, and despawned entities' state is forgotten.
- **Events:** event chains stop after 16 rounds with an error.
- **Errors:** deduplicated and capped at 50.
- **Mods:** load in name order, and a broken prefab is an error, not a stop.
- **Input:** held and pressed keys follow presses and releases, and letter case is ignored.

## ae_editor (first pass, 2026-12-16)

All 10 files read: `lib.rs`, `inspector.rs`, `build.rs`, `gizmo.rs`, `hierarchy.rs`, `play.rs`, `view.rs`, `parts.rs`, `main.rs`, `tests.rs`. About 4.2k lines; 12 tests before, 16 after. The note from ae_render (mouse cells outside the grid) is settled here: every panel checks its rect, the view checks `l.view.contains`, and drawing goes through clipping grid calls. The new test `entities_gone_behind_the_editors_back_are_let_go` also clicks past every edge.

### Bugs (fixed)

1. **Commands on a selection the game had despawned panicked.** A script or a level change can despawn the selected entity between the editor's checks; it checks the selection only at the start of `frame`, and the commands are public. `duplicate` then indexed `[0]` of an empty spawn, and `toggle_hidden` used `entity_mut` on a dead entity. `add_entity(child)` and `open_add` had the same issue.
   - Fix: these commands go through `selection()`, which lets go of a stale selection first.
   - Test: `entities_gone_behind_the_editors_back_are_let_go`, which also undoes and redoes the edits of an entity despawned behind the editor's back. That part was already fine. Before the fix the test panicked at `lib.rs:460`.
2. **`inf` and `NaN` typed into a number field went in.** The inspector parsed with Rust's `f64` parser, which reads `inf`, `-infinity` and `NaN`, so typing `inf` into a scale made the entity infinite.
   - Fix: only finite numbers are taken; anything else says "not a number".
   - Test: `typed_numbers_must_be_finite`, covering a transform's scale and translation and a component's field. It failed with `scale: Vec3(inf, …)` before the fix.
3. **Scattering an empty palette item panicked.** A palette item made from an empty prefab file indexed `made[0]` of nothing.
   - Fix: an empty prefab scatters nothing. Placing it was already fine.
   - Test: `an_empty_palette_item_does_nothing`. It panicked at `build.rs:264` before the fix.
4. **Narrow windows gave the view a negative width.**
   - From 40 to 43 cells wide, the side panels (18 + 26) left the view 0 to −4 cells.
   - Below 40 × 12, the layout runs past the screen, so `viewport()`, which a game renders into, was partly off-screen.
   - Fix: on narrow screens the panels give way, the inspector first, so the view keeps 8 cells, and `viewport()` is clipped to the screen.
   - Test: `small_screens_keep_a_view`, covering 1 to 80 cells wide and 1 to 20 tall, with clicks and drags at the corners. At 40 × 12 the view was `w: 0` before the fix.

### Cleanups

- In the inspector, a variant holding one struct or tuple (ae_world bug 6) shows its fields directly, without an extra "0" group row. The path still goes through `.0`.

### Risks (open)

5. **Undo holds up to 1000 edits.** A terrain stroke keeps the whole `TerrainPatch` `Val`, which for a 257² patch is tens of MB per stroke; a long sculpting session can use gigabytes. The fix would be to store only the touched region, or to cap undo by memory.
6. **`Solid::push_out` with a solid scaled to 0** inverts a singular matrix, and walkers come out at NaN.
7. **Typing a RON value replaces the whole component** (a group's summary clicked). A typo in a long value is refused (apply checks it), but nothing shows where the error is beyond the message.
8. **`watch_file` reloads when the file's time changes and nothing is unsaved.** An editor on a network drive with a clock skew could reload in a loop if times keep changing. A content hash beside the time would make this robust.

### Performance

- **Rows rebuilt more than once per frame:**
  - `inspector::rows` builds every row each frame, cloning each value; for a terrain patch that means the heights list, which is closed by default but still cloned;
  - `hierarchy::rows` walks the whole tree each frame and again on every click.

  With big patches or thousands of entities, the panels cost more than the view.
- `ground_hit` marches up to 400 m in 0.25 m-and-growing steps, each a `patch_at` scan over all patches. Each brush ring calls it 64 times, plus once per frame under the mouse.

### Checked and fine

- **Undo and redo:**
  - of transforms, components, names, spawn and despawn, and groups;
  - entities put back get new ids, followed through `remap`;
  - redo is cleared on a new edit.
- **Play and stop:**
  - snapshot and restore, keeping undo from before;
  - the selection is followed through `remap`.
- **Camera tracks:** keys come from the view, retake and look-through work, and preview stops at the end unless looped.
- **The scene file:** save and open keep the game's own entities, and reload keeps the selection by name.
- **Gizmo:**
  - axes are in world space for move and turn and local space for scale;
  - scale is clamped at 0.001;
  - picking goes by the nearest origin.
- **Inspector:**
  - long lists start closed;
  - scrubbing records one undo step at the end, and a click without a drag types instead;
  - char fields take one letter.

## ae_paint (first pass, 2026-12-16)

All 7 files read: `lib.rs`, `layers.rs`, `view.rs`, `glyphs.rs`, `main.rs`, `tests.rs`, plus `ae_io`'s `Document::check` for what a file can hold. About 2.4k lines; 11 tests before, 12 after. The note from ae_render (mouse cells outside the grid) is settled here: panels check their rects, the canvas checks `contains`, and paint goes through `Grid::get` and `set`, which clip. `it_draws_at_any_size` covers screens down to 10 × 5.

### Bugs (fixed)

1. **Changing frame or layer mid-drag copied one frame onto another.**
   - A drag keeps its layer as it was when it began (`Stroke::before`), and the shape tools (line, rect, box) redraw from it at every step.
   - The keys that change the frame or layer didn't end the drag: `,` `.` `n`, PageUp/PageDown, space (play) and ctrl+z.
   - So the next step wrote the first frame's layer over the frame gone to. Pressing `.` while dragging a line put frame 1's art on frame 2.
   - The drag's undo step was then filed under the new frame with the old one's grid.
   - Fix: these changes end the drag first (`end_stroke`: one undo step, on the frame and layer it was drawn on). That covers `go_frame`, `keep_all` (every frame and layer change), the layer keys, `toggle_play`, `undo` and `redo`.
   - Test: `a_drag_ends_when_the_frame_or_layer_changes`, covering `.`, `n`, PageUp and space mid-drag. It checks:
     - the line so far stays on frame 1;
     - the frame gone to isn't painted;
     - undo takes the line off frame 1 and goes no further.

     With `end_stroke` disabled, it fails with "frame 1 copied onto (1, 0)".

### Risks (open)

2. **`keep_all` has no cap.** Every frame or layer change keeps a clone of the whole document, and `keep` caps only at 500. A 1000 × 1000 canvas with a few layers and frames is hundreds of MB per step; frame-heavy work can run out of memory. It should be capped by size, or store only what the change touched.
3. **Text typed past the canvas's right edge wraps to the next row,** but the arrow keys can move the caret anywhere, including off the canvas. Typing there does nothing visibly, and Backspace sets cells off the canvas, which are clipped. That is harmless, but the caret should be clamped to the canvas.
4. **Exports flatten frame 1 only** (txt, ans, png) and say so. `.xp` keeps layers but not frames. A user saving with ctrl+s after opening a `.xp` gets the `.aeg` path, which is documented.

### Checked and fine

- **Undo:** per-layer undo is capped at 500, redo is cleared on a new change, and indexes are clamped when the frame or layer count changed.
- **Fill:** flood fill stops at the canvas, and its stack is bounded.
- **Layers:**
  - the last layer and the last frame stay;
  - layer and frame insert, delete and move keep tags and events in step;
  - tag edits clamp to the frames.
- **Sizes:** new and resize sizes are 1 to 1000, and `.aeg` sizes up to 4096.
- **Files:** the document is checked on open (frames and layers present and matching, tags in range), so `layer_grid()` indexing holds.
- **The brush:** glyph, fg and bg toggles work as in REXPaint, and a transparent cell given only colour becomes a blank.
- **Selection:** clipped to the canvas, and a paste floats until clicked.
- **Playback:** ends at the end of a "once" tag, and events show in the status bar.

## ae_cli (first pass, 2026-12-16)

All of `main.rs` read (about 310 lines), and the binary run with edge-case arguments on a small generated PNG and `assets/art/goblin.aeg`. 0 tests before, 1 after.

### Bugs (fixed)

1. **Out-of-range sizes crashed the tool or the machine.**
   - `--cols 99999999` asked for 53 PB and aborted with a core dump.
   - `export --scale 100000` was killed for running out of memory (exit 137).
   - `--cols -5` and `--cols nan` were cast to 0 and quietly gave a 1 × 1 picture.
   - Fix: `--cols` and `--rows` are whole numbers from 1 to 4096, `--scale` from 1 to 32, and anything else is an error naming the option and its range. `$COLUMNS` is clamped the same way. The help text gives the ranges.
   - Test: `sizes_out_of_range_are_refused`, which runs the argument parsers with no image. It failed with "missing.png: No such file" before the fix: the bad size went unnoticed until the image load.

### Risks (open)

2. **The height has no limit by default** (`rows = u32::MAX / 4`). It follows the image's shape, so a 1 × 100000-pixel image at 4096 columns asks for some 200 million rows. Capping the default at 4096 rows, as `--rows` is, would close it.
3. **`ae show` plays until Ctrl-C without restoring the cursor or colours,** so the terminal can be left in the last frame's colours. A Ctrl-C handler, or `ae_render`'s terminal guard, would reset them.

### Checked and fine

- **Other edge cases:**
  - `--aspect 0`, NaN or −1, `--exposure nan`, `--gamma 0`, `--rows 0`;
  - one-cell shapes and braille output.

  These gave pictures, not crashes; the converter clamps them, as recorded in the ae_raster review.
- **Commands:**
  - unknown commands and options are errors that show the help;
  - `export` checks the frame against the document;
  - `.xp` export warns about glyphs outside CP437.

## examples (first pass, 2026-12-16)

These 15 programs (about 15.4k lines) are demos, so they were checked by running them and scanning them, not by reading every line:

- **Run:** each ran for 90 frames from a release build, in a window (workspace 99), with a snapshot. All exited cleanly with no panics. `bench3d` prints timings and has no window. The snapshots of `night_garden`, `hollow` and `ui_gallery`, the ones using code changed in this review (audio emitters, the dialogue box, save slots, sliders, scripts), look as before.
- **Scanned:**
  - every `unwrap` and `expect` (188), outside tests and setup that should fail loudly;
  - `rogue_demo.rs:714` unwraps the best tile under a zoomed cell, which is safe because `Camera2D::cell_tiles` is never empty.
- **The APIs changed in this review** (`Emitter`, `Speech`, `Store` slots, sliders, `Val` variants) are used compatibly. The night garden's slot `"garden"` is a valid name.

## facade, docs, build (first pass, 2026-12-16)

- **Facade:** `src/lib.rs` re-exports every crate and a prelude; nothing is missing.
- **Docs:** `cargo doc --workspace --no-deps` had 4 warnings, all broken links:
  - `ae_io::ansi` `[write]`, which is ambiguous with the macro;
  - `ae_gpu3d` `Gpu3D::wind`, now `winds`;
  - `ae_world::ground` `crate::draw_world`;
  - `ae_paint` `ae_io::Document`.

  All are fixed, and the docs now build clean.
- **README:** it lacked 6 examples (`caravan`, `crypt`, `expanse`, `rope_bridge`, `ui_gallery`, `hollow`); each now has a line.
- **Build:**
  - `cargo test --workspace`: 465 passed, 0 failed;
  - `cargo clippy --workspace --all-targets`: clean.

## The opening review, in sum

The whole project has been read, from `ae_core` to the tools.

- **Bugs:** 49 found and fixed (plus 1 risk fixed in ae_font), each with a test that fails without its fix.
- **Risks:** 71 recorded as open, in each crate's section.
- **Performance:** findings were moved to M12's backlog in the ROADMAP.

The second pass, at M12's end, reads it all again against this record.


## The second pass (2026-12-17)

**How it was read.** Code M12 added or changed was read whole: the job system and its users, `ae_core::files`, ae_profile and the profiler overlay, the loop split into `Runner`, the web paths (ae_render's window, ae_app's `run`, ae_asset, ae_world's stream), the band renderer and band converter, the GPU timer, the shader variants, `DynamicScale`, the pipelined letters, the draw groups kept between frames, the parallel transforms and culling, `ae pack`, `ae web` and `ae new`. Code unchanged since the first pass was re-checked against this record and the checklist rather than line by line again:
- every panicking call outside tests (`unwrap`, `expect`, `panic!`), each still an invariant;
- every `unsafe` block, lock, atomic and thread;
- every disk read (`tests/web_files.rs`, below);
- degenerate input across the crates: a new test file, `tests/edges.rs` (9 tests).

The first pass's 44 named tests all still exist and pass.

### Bugs (fixed, each with a test that fails without its fix)

1. **Three image loaders couldn't load in the browser** (ae_font, ae_raster). Sheet fonts (`FontSpec::Sheet`), `picture::load` and `Texture::load` opened the disk themselves (`image::open`), so in the browser they never found their file. They now read through `ae_core::files` and decode from memory.
   - Test: `tests/web_files.rs` fails on any engine loader that reads the disk itself. It finds these three in the old code.
2. **`DynamicScale` ignored `min` and `max` set after it started** (ae_gpu3d). It starts at 0.75 and only steps down when frames run long, so `max: 0.6` left it at 0.75 for good. Now the scale is clamped on the next `update`.
   - Test: `limits_set_after_it_starts_hold_at_once` (0.75 for 0.6 before).
3. **Pipelined letters switched off and on again drew stale cells** (ae_gpu3d; expanse has a key for it). The last pipelined frame's read stayed pending in the other slot through the plain frames, and was shown when pipelining came back. The plain path now drops pending reads.
   - Test: `pipelined_letters_switched_back_on_show_nothing_stale` (frame 0's cells were shown at frame 4).
4. **A NaN zoom panicked** (ae_core). With bounds set, `Camera2D::set_zoom(NaN)` or `zoom_by(NaN, ..)` panicked in the clamp ("min > max, or either was NaN"), so a zoom computed from a zero distance crashed the game. NaN is now ignored.
   - Test: `cameras_with_no_view_and_odd_zooms`.
5. **`mapgen::drunkard` indexed outside maps under 3 cells wide or high** (ae_rogue). The inside's negative width and height multiplied to a positive area.
   - Test: `roguelike_tools_on_empty_maps` (0×0 panicked).

### Risks and cleanups (fixed)

- **ae_script:** `lend` left the world's pointer behind if a call panicked and something up the stack caught it (an editor, a test harness). A later binding outside a lend would then have used a world that might be gone. Nothing catches script panics today, so this couldn't happen yet; a guard now ends the lend however the call ends.
  - Test: `a_panicking_call_leaves_nothing_lent`.
- **The web:**
  - Errors after the page loaded (no GPU, a panic, device lost) went only to the console, so a player saw a black page. `log_error` now also shows them at the bottom of the page. Checked in headless Chrome with WebGL off: the page says it couldn't make a WebGL2 context.
  - The shipping guide now says what isn't in the browser yet: saves and settings, and mods.
- **ae_render:** `read_texture` panicked inside the map callback if the map failed. The error now comes back as the function's `Err`, as in every other readback.
- **ae_core:** `files::exists` in the browser copied the whole file to answer yes or no; it now uses `Map::has`.
- **ae_editor:** its 66 undocumented public items now have docs, and it has `#![warn(missing_docs)]` like the engine crates.

### Risks (open at first; all six fixed on 2026-12-17, below)

- **Mods aren't in the browser.** `Scripts::load_mods` lists folders, and a page has none. Mods there need a file list in the page.
- **Saves aren't in the browser.** A `Store` there has no folder, the same as `Store::nowhere`. Saves report an error; the guide says so. Browser storage would be the way.
- **Windows packages open a console window** beside the game, since the executable is a console program. The fix is the `windows` subsystem plus attaching to the parent console for `--term`, but that can't be tried here.
- **`ae pack --archive` for Windows runs `zip`,** which Windows itself doesn't have. It works from Linux and macOS, or from Windows with `zip` installed; `tar -a` is built in on Windows 10 and later.
- **First pass risk 8 (ae_world) is still open:** a panicking `HeightField` loses a stream worker.
- **A hidden window under X11 runs the loop at about 1 frame a second** (found running the Windows builds; native Linux does the same through Xwayland). Xwayland throttles a hidden window's buffer swaps, and with vsync the present waits for them, so the game slows instead of skipping frames as it does on Wayland. A game minimized under X11 nearly pauses (`dt` is capped at 0.25 s). Not seen on Wayland, and not tried on Windows itself.

### Checked and fine

- **The job system:** serial and pool give the same results, in order; zero sizes are fine.
  - Users: band rendering and band converting (both compared with one pass bit for bit by their tests), culling big groups (order kept), transform propagation (each entity is in one tree and written once; a cycle can't be reached from a root).
- **Shader variants:** each of the 4 `RICH` branches in `scene.wgsl` tests exactly what `MaterialRaw::rich` tests, so a plain material takes the same path in both variants.
- **GPU letters vs CPU:** `matches_cpu` covers glow and separation together.
- **The GPU timer:**
  - a ring of 8 readbacks; slot states move one way;
  - `finish` and `submit` are paired;
  - Mesa's mixed clocks are dropped, not reported.
- **ae_profile:**
  - span depth stays balanced when profiling turns on or off mid-span;
  - the lock is never taken twice: the overlay's `with_frames` calls only lock-free functions;
  - the counting allocator only touches atomics, and can't underflow (one atomic's changes are ordered).
- **The loop:** native and web share `Runner::step`; on the web a panic hook and errors end the loop visibly.
- **Draw groups kept between frames:** index lists are cleared each frame; the cached query lives in the world it queries.
- **Desktop packaging paths:**
  - `asset_path!` finds `AE_ASSETS`, then beside the executable, then a `.app`'s `Resources`;
  - save folders use `APPDATA` on Windows and `Library/Application Support` on macOS;
  - Windows' rename replaces an existing save.
- **File readers:** `.aeg`, `.xp`, ANSI, OBJ and glTF take noise, and real files cut at every length, without a panic.
- **The UI:** `state::<T>` with one id used for two kinds of state resets the slot instead of panicking.

### Runs

- **Linux, in a window** (workspace 99, release, 90 frames, snapshots): all 21 examples exit cleanly with no panic, including the five tutorial steps and `tutorial3d`. The 3D examples' snapshots look as before. `bench3d` also runs (headless).
- **The browser** (headless Chrome, WebGL2 through SwiftShader): `hello`, `colors`, `rogue_demo`, `ui_gallery`, the crypt in 2D and `tutorial5` all draw. These are the six that ship for the web; 3D there waits for WebGPU (the ROADMAP).
- **Windows, under Wine 11** (built with MinGW for `x86_64-pc-windows-gnu`, its own Wine prefix, windows on workspace 99):
  - all 20 windowed examples run (10 frames each, snapshots) and exit cleanly with no panic. They draw as on Linux, 3D included: wgpu's GL backend, compute shaders through Wine's OpenGL;
  - `hello`, `rogue_demo` and `tutorial5` also run headless;
  - `ae pack crypt --target x86_64-pc-windows-gnu --archive` makes the folder and the `.zip`, and the packaged `crypt.exe`, started from another folder, runs from its own `assets`.
- **macOS:** type-checks for `aarch64-apple-darwin` and `x86_64-apple-darwin`; not linked or run (that needs a Mac or its SDK).
- **Build:**
  - `cargo test --workspace`: 514 passed, 0 failed (8 ignored: benchmarks and the slow template build);
  - `cargo clippy --workspace --all-targets` and the wasm build's clippy: clean;
  - `cargo doc --workspace --no-deps`: no warnings;
  - `mdbook build docs/book`: builds.

### The open risks, fixed (2026-12-17)

1. **A panicking `HeightField` lost a stream worker** (first pass risk 8), and its chunk stayed "building" for ever.
   - Fix: the worker catches the panic. The chunk is counted as failed (`StreamStats::failed`), left out and not built again; the rest loads.
   - Test: `a_panicking_height_field_costs_its_chunks_not_the_stream` (the stream settles, the failures stay counted, not retried).
2. **A hidden window under X11 slowed the loop to about 1 frame a second.**
   - Xwayland doesn't say the window is hidden: `Occluded` only ever came as `false`.
   - Fix: when a vsynced present blocks over 250 ms, vsync goes off (a present then never waits; under a compositor nothing tears). It comes back when the window gets focus, or on a retry 5 s later, the wait doubling up to 60 s while it is still throttled (`ae_render::gpu::vsync`).
   - Tests: `steps_aside_while_throttled_and_comes_back`, `leaves_a_window_without_vsync_alone`.
   - Run hidden through Xwayland: 120 frames at about 7 ms a frame, where each present took 1000 ms. Under Wine: about 2 ms. Wayland unchanged.
3. **A packaged Windows game opened a console window.**
   - Fix: `ae pack` marks the executable a windowed program (the PE header's subsystem, 3 to 2: `windowed`); `--console` keeps the console. Development builds keep theirs.
   - On Windows, `run` attaches to the console of the terminal it was started from (errors, a headless run's text, the profile go there), and opens one for `--term` when there's none.
   - Test: `windows_executables_become_windowed_programs` (a made header, and the real `hello.exe`: one byte changes, 3 to 2).
   - The packaged crypt runs under Wine, windowed and headless. The console attach itself needs real Windows to try (Wine hands a terminal to every program).
4. **`--archive` for Windows needed `zip`.**
   - Fix: `ae pack` writes the `.zip` itself (deflated, UTF-8 names, `zip_dir`).
   - Test: `zips_open_elsewhere` (Python's `zipfile` and `unzip -t` read every file back whole). The crypt's package zip tests clean too.
5. **Saves and settings weren't in the browser.**
   - Fix: `Store` keeps its files through one small layer: the disk natively (as before), the browser's local storage on the web, keyed by the same paths (`aengine/<game>/...`). Loads no longer read through the page's asset files.
   - ui_gallery now keeps its settings and theme (test: `settings_are_kept_between_runs`).
   - In headless Chrome, driven over the debugging protocol: the volume raised by keys was kept in local storage and showed 70% after a reload (the default is 50%).
6. **Mods weren't in the browser.**
   - Fix: `ae_core::files::list` lists a folder: the disk, or in the browser the page's file paths. `load_mods` uses it.
   - Tests: `folders_from_the_pages_file_paths`, and the mods test as before. No 2D example uses mods, so this has no browser run of its own.

`tests/web_files.rs` now passes code built only off the web (a `cfg(not(target_arch = "wasm32"))` just above): `Store`'s disk backend has a browser twin. The old loaders it caught had no such twin.

After these: 520 tests pass, 0 fail. Clippy is clean natively, for the web build, for Windows and for both macOS targets. The docs build clean, and all 20 windowed examples run again on Linux.

### In sum

The second pass is complete for every crate, the tools, the examples and the build, with no open bug.
- **New:** 5 bugs found and fixed, plus 6 risks and cleanups.
- **Open:** none. The 6 risks found here were fixed after the pass, above.
- **Platforms:** the examples run on Linux, on Windows (under Wine) and the 2D ones in the browser. The one condition not met here is macOS, which is only type-checked.

## The third pass (2026-12-20)

**What was read.** Everything changed after the second pass (`27dbc4c`), about 8.7k lines added and 5.5k removed across 48 files. Read whole:
- CI and its failure reporter;
- `ae_render`: `PostFx::fade`, `GridLayer`, the surface format, `headless_instance`;
- `ae_app`: scripted input (`Script`) and `AE_FIXED_STEP`;
- `ae_asset`: the folk APIs (`posed_meshes`, `hide_under`, `stand_on`, `wear`, `add_animations_from`) and `stride` over every skinned mesh;
- `ae_raster`: `Mesh::lods`;
- `ae_gpu3d`:
  - the sprite budget with particles in it;
  - one lighting dispatch per field;
  - `cover_texture`;
  - `DynamicScale`'s detail stage;
  - the fine letters' direct glyph table;
  - levels of detail in the draws;
- `ae_world`: `SpriteBudgetRes`;
- `ae_cli`: `toml_path`, `pack --name`.

The splits (`ae_gpu3d`, Lanterns) were checked for moved code: each item's doc before and after the split, and Lanterns' snapshots, compared.

### Bugs (fixed)

1. **`Model::wear` dropped a piece's rigid parts at the model's feet** (ae_asset). Every mesh node of the piece became a root with no transform. That is right for a skinned mesh, which its joints place. A rigid one, though (a helmet on the head bone, a buckle), lost both its bone and its place. It now hangs on the model's node named like its parent, where it sat on it; with no such node, it stays where it stood in the piece.
   - Test: `rigid_parts_are_worn_on_their_bones`. Before the fix it would fail: the helmet was at the origin, not on the head, and didn't follow the head when posed.
   - Lanterns' folk are all skinned, so the game looks the same.

### Cleanups (fixed)

- **ae_gpu3d:** the fine letters' "ASCII art in front covers the letters" check (`front.a < -1e8` in `letters.wgsl`) could never be true. Its `front` is the sprites pass: sprites and painted surfaces, all at positive depths. Occluder depths are written only in the letters' own solid pass, and art in front is in the grid, drawn over this layer anyway. Removed. A Lanterns frame is pixel-identical before and after.
- **Docs on the wrong item:** five doc comments were left above another item when earlier edits moved or removed theirs, so one item had two subjects:
  - the trail, the physics world and the hero (Lanterns);
  - a removed node-turning helper (`folk.rs`);
  - an older line on `model_viewer`'s `placement`.

  Each is back on its item, or gone with it. They predate the split.

### Checked and fine

- **Indices from files:** `hide_under`, `Surface`, `posed_meshes` and `lods` index vertices by a mesh's indices; the glTF loader rejects out-of-range indices.
- **Clip order:** `folk` lays the clips out in `humanoid::clips`' order. TURN and LOOK, which the pack lacks, play walking and idle.
- **Scripted input:**
  - taps release a frame later only where the backend reports releases;
  - `-` alone is the minus key;
  - shots are numbered per frame;
  - a headless backend plays the script itself, so nothing is pressed twice.
- **`PostFx::fade`:** with every other effect off, a fade still keeps the post pass running (`is_none` compares the whole struct).
- **The direct glyph table:** it gives what the search gave, for every character under 256 and for one above (`the_direct_table_finds_what_the_search_did`).
- **The sprite budget:** the draws send what the plan counted, fields and particles together (`particles_share_the_budget_and_draw_what_was_planned`).
- **Panicking calls:** each new `unwrap` and `expect` outside tests is an invariant (targets made by `fit`, a layer made just above).

### Runs

- `cargo test --workspace`: 535 passed, 0 failed (8 ignored). Lanterns: 23 passed (3 ignored: benchmarks and snapshots).
- Clippy, native and for the web build: clean. `cargo doc` with `-D warnings`: clean. Format: clean, `ae_gpu3d/src/lib.rs` aside (laid out by hand).
- Lanterns played through by script in the window for the new GIF and trailer.

### In sum

1 bug and 2 cleanups found, all fixed. No open bug or risk.
