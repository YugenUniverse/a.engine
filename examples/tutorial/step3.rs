//! Tutorial step 3: what the player sees, and a lantern.
//! (docs/book/src/tutorial/3-sight.md)
//!
//!     cargo run --example tutorial3

use aengine::prelude::*;
use aengine::rogue::mapgen::{self, BspOptions};
use aengine::rogue::{Fov, Light, LightMap};

const W: i32 = 80;
const H: i32 = 40;

struct Delve {
    floor: Array2D<bool>,
    player: Point,
    /// What is in sight now, and what has been seen before.
    fov: Fov,
    light: LightMap,
}

impl Delve {
    fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let dungeon = mapgen::bsp(W, H, &mut rng, BspOptions::default());
        let player = dungeon.rooms[0].center();
        let mut game = Self { floor: dungeon.floor, player, fov: Fov::new(W, H), light: LightMap::new(W, H) };
        game.look();
        game
    }

    fn is_floor(&self, p: Point) -> bool {
        self.floor.get(p).copied().unwrap_or(false)
    }

    fn is_wall(&self, p: Point) -> bool {
        !self.is_floor(p) && (-1..=1).any(|dy| (-1..=1).any(|dx| self.is_floor(p + pt(dx, dy))))
    }

    /// After every move: what the player sees, lit by the lantern.
    fn look(&mut self) {
        let floor = &self.floor;
        let opaque = |p: Point| !floor.get(p).copied().unwrap_or(false);
        self.fov.update(self.player, 12, opaque);
        self.light.clear(rgb(40, 40, 60));
        self.light.add(&Light::new(self.player, rgb(255, 190, 120), 9.0), opaque);
    }
}

impl Game for Delve {
    fn update(&mut self, ctx: &mut Ctx) {
        let steps = [(Key::Left, pt(-1, 0)), (Key::Right, pt(1, 0)), (Key::Up, pt(0, -1)), (Key::Down, pt(0, 1))];
        for (key, step) in steps {
            if ctx.pressed(key) && self.is_floor(self.player + step) {
                self.player += step;
                self.look();
            }
        }
        if ctx.pressed(Key::Escape) {
            ctx.quit();
        }
    }

    fn draw(&mut self, _ctx: &Ctx, screen: &mut Grid) {
        for p in self.floor.rect().points() {
            let (glyph, fg, bg) = if self.is_floor(p) {
                ('.', rgb(120, 110, 100), Rgba::TRANSPARENT)
            } else if self.is_wall(p) {
                ('#', rgb(150, 130, 110), rgb(40, 32, 28))
            } else {
                continue;
            };
            if self.fov.is_visible(p) {
                // In sight: lit by the lantern.
                screen.put(p, glyph, self.light.shade(p, fg), self.light.shade(p, bg));
            } else if self.fov.is_seen(p) {
                // Remembered: dim and cold.
                screen.put(p, glyph, rgb(50, 55, 75), Rgba::TRANSPARENT);
            }
        }
        screen.put(self.player, '@', Rgba::YELLOW, Rgba::TRANSPARENT);
    }
}

fn main() -> std::io::Result<()> {
    let config = Config { title: "delve · 3".into(), cols: W, rows: H, ..Default::default() };
    aengine::run(config, Delve::new(Rng::time_seed()))
}
