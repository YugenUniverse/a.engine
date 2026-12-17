# Introduction

a.engine is an engine for games and art made of letters, written in Rust.

Everything it shows is a **grid of cells**. A cell holds one glyph (a
letter, a box-drawing piece, a block, a braille dot pattern) with a
foreground and a background colour. A game draws into the grid each frame;
a *backend* shows it: a GPU window, a real terminal, a web page, or nothing
at all (for tests).

On top of the grid sit three ways of making things:

- **Grid games.** Roguelikes, tactics, puzzles: field of view, coloured
  light, pathfinding, map generators, particles, user interface widgets.
- **3D in letters.** A scene rendered on the GPU and turned into letters
  per cell: lit, shadowed, with a million blades of grass, animated
  characters, fire and fog, and the letters chosen to follow the shapes.
- **Art.** An editor for letter art and animation (`ae_paint`), file
  formats, and `ae convert` to turn images into letters.

Games are ordinary Rust programs that use the engine as a library. There
is no editor you must use and no scripting language you must learn,
though both exist when you want them (`ae_editor`, Rhai scripts).

## How this book is organised

- **[Getting started](getting-started.md)** installs what you need and
  runs the examples.
- **The tutorial** builds *Delve*, a small roguelike, in five steps. Each
  step is a complete program in `examples/tutorial/`; you can run any of
  them.
- **The guides** go through the rest of the engine one subject at a time:
  3D, worlds and entities, interface, sound, art, scripting, performance
  and shipping.
- **The reference** lists the examples, walks through *Lanterns* (the
  flagship sample) and the switches every game understands.

The API reference, generated from the code, is one command away:

```sh
cargo doc --open -p aengine
```

## The crates

`aengine` is the one crate a game depends on. It re-exports the others
under short names (`aengine::rogue`, `aengine::gpu3d`, …) and gathers the
everyday types in `aengine::prelude`.

| crate | for |
|---|---|
| `core` | cells, colours, grids, layers, box drawing, geometry, input types, `Rng`, `jobs` (threads), `files` |
| `font` | fonts and the glyph atlas |
| `render` | the backends: GPU window, terminal, headless, web |
| `app` | `Game`, `Ctx`, `Config`, `run`: the game loop |
| `rogue` | field of view, light, A* and Dijkstra maps, map generators |
| `fx` | particles, easing, screen shake, noise |
| `raster` | the CPU 3D rasterizer and the image → letters converters |
| `gpu3d` | the GPU 3D renderer, grass and sprite fields, particles |
| `world` | entities (bevy_ecs), transforms, scenes and prefabs, rendering them |
| `physics`, `nav`, `ai` | 2D/3D physics, navigation meshes, behaviour |
| `audio` | sounds, music, 3D sound |
| `ui`, `story`, `game` | widgets, dialogue and quests, saves and settings |
| `io`, `asset` | art files, models, loading and hot reload, `asset_path!` |
| `script` | Rhai scripts on entities |
| `profile` | the profiler (F3 in any game) |
