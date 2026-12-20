# Lanterns: a tour of the source

`night_garden` is the engine's largest sample, a small game called
Lanterns. Wren, the lantern keeper, sits by a fire in a ruin on a hill. A
shade-wolf came with the fog and the meadow's lanterns went dark. You walk
down with your lantern, fight the wolf, and bring the news back.

```sh
cargo run --release --example night_garden
```

It uses nearly every part of the engine. This chapter tells you where to
look for each one.

## The files

| File | Lines | What is in it |
|---|---|---|
| `examples/night_garden/main.rs` | ~960 | the game's state, the camera, the frame loop, `main` |
| `examples/night_garden/land.rs` | ~260 | the land, the trail and the ruin, the world built on it, the sky |
| `examples/night_garden/garden.rs` | ~810 | the rules: moving, the fox and the wolf, blows, deeds, what is heard |
| `examples/night_garden/render.rs` | ~730 | the scene on the GPU and drawing a frame |
| `examples/night_garden/folk.rs` | ~150 | the people: bodies, clothes and hair dressed and dyed |
| `examples/night_garden/fox.rs` | ~380 | the fox, and the bone helpers the wolf shares |
| `examples/night_garden/controls.rs` | ~170 | actions and their keys, buttons and sticks |
| `examples/night_garden/wolf.rs` | ~540 | the shade-wolf and how it fights |
| `examples/night_garden/sound.rs` | ~440 | sound in 3D and music that follows the danger |
| `examples/night_garden/screens.rs` | ~730 | title, pause, settings, journal, saves |
| `examples/night_garden/title.rs` | ~470 | the title screen |
| `examples/night_garden/tests.rs` | ~1100 | the game's tests, and headless snapshots |
| `examples/night_garden/story/wren.story` | | Wren's conversation |
| `examples/night_garden/story/quests.txt` | | the quests and their steps |
| `examples/night_garden/story/lang/` | | the other languages |

## Reading the game

- **The land** (`land.rs`: `land`, `build_world`): a heightmap for the hill, a
  trail worn into it, the ring of pillars and the fire. Everything solid
  is an entity in a `Sim`, with a physics body where the figure should
  stop.
- **The look** (`moss_texture`, `sky_dome`, `art`): moss as a texture,
  the sky as a dome painted dark overhead and blue at the horizon, and
  the moon and the signpost as ASCII art in the world.
- **The people** (`folk.rs`): the hero and Wren are CC0 characters on
  one skeleton, their clothes and hair worn by bone name
  (`Model::wear`), the skin under the clothes dropped (`hide_under`),
  the colors dyed, and the walk and the fight from one animation pack
  (`add_animations_from`).
- **The figure** (`Figure`, `Hero`, `Garden::advance` in `garden.rs`): a physics body
  walking relative to the camera, with steps on grass or stone heard as
  different sounds (`surface_at`).
- **The fox** (`fox.rs`: `Fox`, `FoxBones`, `fox_sit`): a glTF model whose bones
  are turned by hand to sit, look and sniff, on top of its own clips. It
  uses `ae_ai` to decide what to do (follow, search, rest, go home) and
  `ae_nav` to get there.
- **The camera** (`View`, `flyover`, `set_shot`): a follow camera with
  three shots, a cinematic mode that changes shot by itself, and a flyover
  `CameraPath` at the start. It is kept out of the stone
  (`clear_height`).
- **The frame** (`Garden::play`, `draw_all` in `main.rs`, `render` in
  `render.rs`): input, the
  story, the sim step, then `draw_world` and `render_hybrid`, the labels
  and hearts on top, and the screens over everything.

## The other files

- **wolf.rs** fights in a rhythm the player can read: it closes in,
  crouches with its eyes flaring, lunges, then stands winded, which is
  the opening. Read it for a readable enemy in letters.
- **sound.rs** turns what the game says happened (`Cue`s) into sound. It
  mixes recordings with sounds made in code (fire, wind, growls) and
  places them in the world. The music's three layers (calm, tense
  and warm) follow a `Mood` that rises as the wolf comes near.
- **screens.rs** draws its screens with `ae_ui` over the 3D, and keeps
  settings and the save with `Store` (see [saves](../guides/ui.md#saves)).
  The text is in each language through `Strings`.

## The story

`story/wren.story` is a script in the format of `aengine::story`: lines,
choices, variables and commands back to the game (`<<deed hunt>>`).
The game builds it in (`include_str!` in `screens.rs`) and checks it as it
starts: a mistake in a line stops the game with the line's number.
`story/lang/` holds the translations, French beside English.
