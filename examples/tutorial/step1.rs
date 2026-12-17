//! Tutorial step 1: a window, an `@`, the arrow keys.
//! (docs/book/src/tutorial/1-hello.md)
//!
//!     cargo run --example tutorial1

use aengine::prelude::*;

/// The whole game: where the player stands.
struct Delve {
    player: Point,
}

impl Game for Delve {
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

    fn draw(&mut self, _ctx: &Ctx, screen: &mut Grid) {
        screen.put(self.player, '@', Rgba::YELLOW, Rgba::TRANSPARENT);
        screen.print(pt(1, 0), "arrows: move · esc: quit", Rgba::GRAY, Rgba::TRANSPARENT);
    }
}

fn main() -> std::io::Result<()> {
    let config = Config { title: "delve · 1".into(), cols: 80, rows: 40, ..Default::default() };
    aengine::run(config, Delve { player: pt(40, 20) })
}
