# 3. Sight and a lantern

A dungeon you can see all of at once has no secrets. This step limits
the view to what the `@` can see, remembers where it has been, and lights
what it sees with a warm lantern.

## Field of view

`Fov` keeps two maps: what is **visible** now, and what has been **seen**
at some time. `update` recomputes the first from the player's position
(symmetric shadowcasting: if you can see a goblin, it can see you) and
adds it to the second. It asks only one thing about the map: which cells
block sight.

<!-- from: examples/tutorial/step3.rs -->
```rust
    /// After every move: what the player sees, lit by the lantern.
    fn look(&mut self) {
        let floor = &self.floor;
        let opaque = |p: Point| !floor.get(p).copied().unwrap_or(false);
        self.fov.update(self.player, 12, opaque);
        self.light.clear(rgb(40, 40, 60));
        self.light.add(&Light::new(self.player, rgb(255, 190, 120), 9.0), opaque);
    }
```

The toolkit works through closures like `opaque` everywhere, so it
doesn't care how a game stores its map: a `Vec`, an `Array2D`, entities.

## Light

`LightMap` holds a colour multiplier per cell. `clear` fills it with the
ambient light (a dim blue here: the dark); each `Light` adds a colour that
fades with distance and stops at walls. A torch, a glowing mushroom or a
spell is one more `add`.

`look` runs at the start and after every move.

## Drawing what is known

Each cell is now drawn three ways: lit if it is in sight, dim and cold if
it is only remembered, not at all if it has never been seen.

<!-- from: examples/tutorial/step3.rs -->
```rust
            if self.fov.is_visible(p) {
                // In sight: lit by the lantern.
                screen.put(p, glyph, self.light.shade(p, fg), self.light.shade(p, bg));
            } else if self.fov.is_seen(p) {
                // Remembered: dim and cold.
                screen.put(p, glyph, rgb(50, 55, 75), Rgba::TRANSPARENT);
            }
```

`light.shade(p, colour)` multiplies a colour by the light at `p`, so the
same wall glows orange by the lantern and fades into the dark around it.

```sh
cargo run --example tutorial3
```

Next: [monsters, turns and a fight](4-monsters.md).
