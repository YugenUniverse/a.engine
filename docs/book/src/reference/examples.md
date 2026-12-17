# The examples

Run any of them with `cargo run --release --example <name>`. Each file's
top comment lists its keys. In all of them, F2 is the CRT effect, F3 the
profiler, and q or Esc quits.

## Start here

| Example | What it shows |
|---|---|
| `tutorial1` … `tutorial5` | Delve, the game this book builds, one chapter a step |
| `tutorial3d` | a lit 3D scene in letters, the start of [Going 3D](../guides/3d.md) |
| `hello` | the smallest game: a box, text, an `@` to move |
| `colors` | colours, box styles, blocks and braille |

## Grid games

| Example | What it shows |
|---|---|
| `rogue_demo` | a whole roguelike: field of view, coloured light, monsters, particles |
| `crypt` | a cave crawl in the ECS, shown as a grid, in 2.5D or in 3D (`v`) |
| `rope_bridge` | 2D physics and joints in letters |
| `ui_gallery` | every UI widget, with themes |

These also run in a terminal (`-- --term`).

## 3D in letters

| Example | What it shows |
|---|---|
| `donut3d` | the classic spinning donut, on the CPU |
| `ascii_shader` | one scene through each converter (keys 1–6), CPU or GPU |
| `model_viewer` | a glTF model with skeletal animation in a million-blade meadow |
| `meadow` | grass and water on one fluid field, wind, fire and fireflies |
| `caravan` | a walker, a cart, a windmill and animals, all entities |
| `expanse` | an endless land streamed round the camera, out to 400 m |
| `hollow` | an area made in the editor and run by scripts (F1 edits it) |
| `night_garden` | the flagship: Lanterns, a small story game (see [the next chapter](lanterns.md)) |
| `bench3d` | CPU against GPU timings |

The 3D examples need the GPU window.
