# Scripting

`aengine::script` runs gameplay written in [Rhai](https://rhai.rs)
scripts attached to entities. The scripts reload while the game runs:
save the file and the change is in.

<!-- from: crates/ae_script/src/lib.rs -->
```rust
//! fn on_start(me) { this.speed = me.param("speed") ?? 1.0; }
//! fn on_update(me, dt) { me.turn(90.0 * this.speed * dt); }
//! fn on_turn(me) { }                       // a turn-based game's turn
//! fn on_event(me, name, value) { if name == "hit" { me.despawn(); } }
//! fn on_reload(me) { }                     // the file changed (`this` kept)
```

`this` is the entity's own state, kept between calls and reloads. `me`
moves and turns the entity, reads and sets its components (any the scene
registry knows), and sends events to other scripts or to the game
(`emit`). The game hears these as `ScriptEvent` messages, for sounds, UI
or story.

## Putting it in a game

```rust
let mut sim = Sim::new();
aengine::script::install(&mut sim, Scripts::new(scripts_dir, registry.clone()));
// an entity with a Script component runs its file
```

`Scripts::load_mods` reads a folder of mods, each one scripts and
prefabs. A script that fails keeps the game running: its error is kept for
the game to show (`Scripts::errors`), and a file that fails to reload
keeps its last good version.

The hollow's lanterns, gates, fireflies and sentries are scripts in
`assets/scripts`.

## Conversations

`aengine::story` runs dialogue written in files much like Yarn Spinner's,
with nodes, choices, variables and commands to the game, plus the quests
they move along. `night_garden` is written this way.
