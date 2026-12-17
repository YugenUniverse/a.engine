# Menus, UI and saves

## Widgets

`aengine::ui` draws widgets in cells, in the window or a terminal alike.
It works in immediate mode: each frame you open a frame over the grid and
call the widgets, and each one tells you what happened to it.

<!-- from: crates/ae_ui/src/lib.rs -->
```rust
let mut ui = Ui::default();
let mut g = Grid::new(40, 12);
let mut volume = 0.5;
let mut f = ui.frame(UiInput::default(), &mut g);
let inner = f.panel(Rect::new(0, 0, 40, 12), "settings");
f.slider(Rect::new(inner.x, inner.y, inner.w, 1), id("volume"), "volume", &mut volume, 0.0, 1.0, 0.1);
if f.button(Rect::new(inner.x, inner.y + 2, 10, 1), id("done"), "done") { /* close */ }
f.end();
```

In a game, pass `UiInput::from_ctx(ctx)`. Focus moves with the arrows,
Tab, a gamepad or the mouse. The widgets are `panel`, `label`, `hint`,
`text`, `tooltip`, `button`, `checkbox`, `slider`, `list`, `items` and
`text_input`, and `Speech` shows dialogue a line at a time. The
`ui_gallery` example shows them all.

## Game states

`aengine::game::Stack` holds the game's screens: title, play, pause, a
menu over the play. `push`, `pop` and `replace` move between them, and
`under()` is the screen beneath, so a pause menu can draw the game behind
it.

## Saves

`aengine::game::Store` keeps a game's things between runs, in the
system's own folders:

```rust
use aengine::game::Store;

let store = Store::new("delve", 1); // the game's name, the save version
let settings: Settings = store.load_settings("settings"); // or the default
store.save("slot1", "Depth 3, 12 turns", &state)?; // any serde type
let state: State = store.load("slot1")?;
for save in store.list() { /* save.slot, save.summary, save.saved (unix time) */ }
```

Settings go in the config folder and saves in the data folder, both as
RON you can read. The version is saved with the data. When a save's
layout changes, bump it and use `load_with` to read old saves as the type
that version wrote, then bring them up to date.

A world's entities go into a save through its `SceneRegistry`: capture
them as a prefab and keep `registry.save(&prefab)`, RON text, in the save.
See [World and entities](world.md#scenes-and-prefabs).
`night_garden` saves and loads this way.

## Text in several languages

`aengine::game::Strings` looks up text by key in the current language,
falling back to the first language and then to the key itself.
