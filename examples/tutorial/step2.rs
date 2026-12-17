//! Tutorial step 2: a dungeon to walk in.
//! (docs/book/src/tutorial/2-dungeon.md)
//!
//!     cargo run --example tutorial2

use aengine::prelude::*;
use aengine::rogue::mapgen::{self, BspOptions};

const W: i32 = 80;
const H: i32 = 40;

struct Delve {
    /// `true` where there is floor.
    floor: Array2D<bool>,
    player: Point,
}

impl Delve {
    fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let dungeon = mapgen::bsp(W, H, &mut rng, BspOptions::default());
        let player = dungeon.rooms[0].center();
        Self { floor: dungeon.floor, player }
    }

    fn is_floor(&self, p: Point) -> bool {
        self.floor.get(p).copied().unwrap_or(false)
    }

    /// A wall worth drawing: rock next to floor.
    fn is_wall(&self, p: Point) -> bool {
        !self.is_floor(p) && (-1..=1).any(|dy| (-1..=1).any(|dx| self.is_floor(p + pt(dx, dy))))
    }
}

impl Game for Delve {
    fn update(&mut self, ctx: &mut Ctx) {
        let steps = [(Key::Left, pt(-1, 0)), (Key::Right, pt(1, 0)), (Key::Up, pt(0, -1)), (Key::Down, pt(0, 1))];
        for (key, step) in steps {
            if ctx.pressed(key) && self.is_floor(self.player + step) {
                self.player += step;
            }
        }
        if ctx.pressed(Key::Escape) {
            ctx.quit();
        }
    }

    fn draw(&mut self, _ctx: &Ctx, screen: &mut Grid) {
        for p in self.floor.rect().points() {
            if self.is_floor(p) {
                screen.put(p, '.', Rgba::DARK_GRAY, Rgba::TRANSPARENT);
            } else if self.is_wall(p) {
                screen.put(p, '#', rgb(150, 130, 110), rgb(40, 32, 28));
            }
        }
        screen.put(self.player, '@', Rgba::YELLOW, Rgba::TRANSPARENT);
    }
}

fn main() -> std::io::Result<()> {
    let config = Config { title: "delve · 2".into(), cols: W, rows: H, ..Default::default() };
    aengine::run(config, Delve::new(Rng::time_seed()))
}
