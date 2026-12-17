# 2. A dungeon

An `@` in an empty field isn't a game yet. This step makes a dungeon,
keeps the player inside it and draws it.

## Making a map

`aengine::rogue::mapgen` has three generators. Each gives an
`Array2D<bool>` (a grid of values, `true` where there is floor) with a
wall around the edge and every floor cell reachable from every other:

- `bsp`: rooms in a binary space partition, joined by corridors;
- `cave`: a cellular automaton, for caverns;
- `drunkard`: a random walk, for winding tunnels.

Delve uses rooms. `bsp` also returns the rooms, which is handy for
placing things: the player starts in the first one.

<!-- from: examples/tutorial/step2.rs -->
```rust
impl Delve {
    fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let dungeon = mapgen::bsp(W, H, &mut rng, BspOptions::default());
        let player = dungeon.rooms[0].center();
        Self { floor: dungeon.floor, player }
    }
```

Everything random goes through one `Rng` made from a seed. The same seed
gives the same dungeon, which makes bugs repeatable: `main` passes
`Rng::time_seed()` for a new dungeon each run; pass a number while
debugging.

## Walls stop you

Two questions about the map come up again and again, so they get names:

<!-- from: examples/tutorial/step2.rs -->
```rust
    fn is_floor(&self, p: Point) -> bool {
        self.floor.get(p).copied().unwrap_or(false)
    }

    /// A wall worth drawing: rock next to floor.
    fn is_wall(&self, p: Point) -> bool {
        !self.is_floor(p) && (-1..=1).any(|dy| (-1..=1).any(|dx| self.is_floor(p + pt(dx, dy))))
    }
```

`get` returns `None` outside the map, so asking about any point is safe.
Moving now checks the cell first:

<!-- from: examples/tutorial/step2.rs -->
```rust
            if ctx.pressed(key) && self.is_floor(self.player + step) {
                self.player += step;
            }
```

## Drawing the map

Floor is a dim dot; walls are `#` on a dark brown background. Only rock
next to floor is drawn, so the solid rock between rooms stays black:

<!-- from: examples/tutorial/step2.rs -->
```rust
        for p in self.floor.rect().points() {
            if self.is_floor(p) {
                screen.put(p, '.', Rgba::DARK_GRAY, Rgba::TRANSPARENT);
            } else if self.is_wall(p) {
                screen.put(p, '#', rgb(150, 130, 110), rgb(40, 32, 28));
            }
        }
```

The map and the screen share coordinates here (both 80 × 40). A bigger
map would draw through a camera: `Camera2D` maps between the two, and
`camera.follow_tile(player)` scrolls once the player leaves the middle.

```sh
cargo run --example tutorial2
```

Next: [sight and a lantern](3-sight.md).
