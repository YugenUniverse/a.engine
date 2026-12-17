# 1. A window and an @

The whole tutorial builds one game, *Delve*: an `@` with a lantern goes
down into a dungeon full of goblins. Each chapter adds one idea and ends
with a program that runs. The complete code of each step is in
`examples/tutorial/`, and runs with `cargo run --example tutorial1` (and
2, 3, 4, 5).

## The game

A game is a value that implements `Game`: `update` changes it,
`draw` paints it. Delve starts with nothing but the player's position:

<!-- from: examples/tutorial/step1.rs -->
```rust
use aengine::prelude::*;

/// The whole game: where the player stands.
struct Delve {
    player: Point,
}
```

`aengine::prelude` brings in what nearly every game uses: `Grid`,
`Point` and `pt`, `Rgba` and `rgb`, `Key`, `Ctx`, `Config` and more.

## Input: `update`

`update` runs once a frame (60 times a second by default). `Ctx`
holds that frame's input and time. `ctx.pressed(key)` is true on the
frame a key goes down, and again as it repeats while held: right for
moving one cell per press.

<!-- from: examples/tutorial/step1.rs -->
```rust
    fn update(&mut self, ctx: &mut Ctx) {
        let steps = [(Key::Left, pt(-1, 0)), (Key::Right, pt(1, 0)), (Key::Up, pt(0, -1)), (Key::Down, pt(0, 1))];
        for (key, step) in steps {
            if ctx.pressed(key) {
                self.player += step;
            }
        }
        if ctx.pressed(Key::Escape) {
            ctx.quit();
        }
    }
```

`ctx.down(key)` tells whether a key is held, `ctx.mouse()` which cell the
mouse is over, `ctx.dt()` the seconds since the last frame.

## Output: `draw`

The engine clears the screen grid before each frame, so `draw` only
paints what is there now. `put` sets one cell: a glyph, its colour, and a
background (transparent here: the clear colour shows through).

<!-- from: examples/tutorial/step1.rs -->
```rust
    fn draw(&mut self, _ctx: &Ctx, screen: &mut Grid) {
        screen.put(self.player, '@', Rgba::YELLOW, Rgba::TRANSPARENT);
        screen.print(pt(1, 0), "arrows: move · esc: quit", Rgba::GRAY, Rgba::TRANSPARENT);
    }
```

Cells outside the grid are ignored, so walking off the edge is harmless.

## Running it

`aengine::run` opens the window (or the terminal), and runs the loop
until the game quits:

<!-- from: examples/tutorial/step1.rs -->
```rust
fn main() -> std::io::Result<()> {
    let config = Config { title: "delve · 1".into(), cols: 80, rows: 40, ..Default::default() };
    aengine::run(config, Delve { player: pt(40, 20) })
}
```

`cols` and `rows` are the grid's size in cells. The window picks the
largest zoom that fits the screen; Ctrl + wheel changes it.

```sh
cargo run --example tutorial1
cargo run --example tutorial1 -- --term   # the same game in the terminal
```

Next: [a dungeon to walk in](2-dungeon.md).

