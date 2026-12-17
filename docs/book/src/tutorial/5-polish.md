# 5. Polish

Delve works. This step makes it *feel* alive: the lantern flickers,
blows throw sparks, a panel shows the player's health, and F2 puts the
whole thing on an old CRT screen. None of it changes the rules.

## Time that passes anyway

Turns are for rules; the screen can keep moving between them. `update`
now does a little every frame, whether or not a key was pressed:

<!-- from: examples/tutorial/step5.rs -->
```rust
        // Things that move on their own, turn or no turn.
        self.time += ctx.dt();
        self.sparks.update(ctx.dt());
        self.look();
```

`ctx.dt()` is the time since the last frame in seconds: use it for
anything that moves smoothly, so it looks the same at any frame rate.

## A living flame

`aengine::fx::flicker` gives a value that wanders around 1.0 like a
flame. Multiplying the lantern's reach by it, and computing the light
every frame, makes the walls breathe:

<!-- from: examples/tutorial/step5.rs -->
```rust
        let radius = 9.0 * flicker(self.time, 7, 0.08);
        self.light.add(&Light::new(self.player, rgb(255, 190, 120), radius), opaque);
```

(`7` is a seed, so two torches don't flicker together; `0.08` is how much:
eight percent.)

## Sparks

`Particles` are glyphs that fly, fall and fade. `ParticleSpec` has
presets (`sparks`, `blood`, `smoke`, `embers`, `magic`) and can be built
by hand. A hit throws a burst where it lands:

<!-- from: examples/tutorial/step5.rs -->
```rust
            self.sparks.burst(to, 12, &ParticleSpec::sparks(rgb(255, 200, 80)), &mut self.rng);
```

`sparks.update(dt)` moves them each frame, and `sparks.draw(screen,
offset)` paints them on top of the map.

## A panel

`frame_titled` draws a box with a title in its top edge. Box-drawing
pieces join up by themselves where lines meet.

<!-- from: examples/tutorial/step5.rs -->
```rust
        let panel = Rect::new(W, 0, PANEL, MAP_H);
        screen.frame_titled(panel, "@ Delver", BoxStyle::Rounded, rgb(90, 140, 200), Rgba::TRANSPARENT);
```

The health bar is two runs of `█`, one red and one dark, in one line of
markup. For more than a few labels, `aengine::ui` has lists, grids,
sliders, text fields and themes (see [the interface guide](../guides/ui.md)).

## CRT

The GPU window can bend, darken and scan-line the whole picture.
`ctx.set_post_fx` switches it, and terminals ignore it:

<!-- from: examples/tutorial/step5.rs -->
```rust
        if ctx.pressed(Key::F(2)) {
            let fx = if ctx.post_fx().is_none() { PostFx::CRT } else { PostFx::NONE };
            ctx.set_post_fx(fx);
        }
```

```sh
cargo run --example tutorial5
```

## Where to go from here

Delve is about 200 lines. Some ideas to grow it, each covered elsewhere
in this book:

- stairs to a deeper level: a new `Delve` with the old player's health;
- items and an inventory: [the interface guide](../guides/ui.md);
- saving: [`aengine::game::Store`](../guides/ui.md#saves);
- sound for steps and blows: [the sound guide](../guides/sound.md);
- the same dungeon in 3D: [going 3D](../guides/3d.md), and the `crypt`
  example, which is Delve's big sibling (field of view, light, Dijkstra
  chasing, with 2D, 2.5D and 3D views of the same map);
- shipping it: [`ae pack` and `ae web`](../guides/shipping.md).
