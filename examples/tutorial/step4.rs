//! Tutorial step 4: turns, monsters that hunt, a fight, a message log.
//! (docs/book/src/tutorial/4-monsters.md)
//!
//!     cargo run --example tutorial4

use aengine::prelude::*;
use aengine::rogue::mapgen::{self, BspOptions};
use aengine::rogue::{DijkstraMap, Fov, Light, LightMap, Moves};

const W: i32 = 80;
const MAP_H: i32 = 34;
const H: i32 = MAP_H + 6;

struct Monster {
    pos: Point,
    hp: i32,
}

struct Delve {
    floor: Array2D<bool>,
    player: Point,
    hp: i32,
    monsters: Vec<Monster>,
    fov: Fov,
    light: LightMap,
    log: MessageLog,
    rng: Rng,
}

impl Delve {
    fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let dungeon = mapgen::bsp(W, MAP_H, &mut rng, BspOptions::default());
        let player = dungeon.rooms[0].center();
        // A goblin in every other room.
        let monsters = dungeon.rooms[1..].iter().step_by(2).map(|r| Monster { pos: r.center(), hp: 3 }).collect();
        let mut log = MessageLog::new(50);
        log.push("You climb down into the dark. Goblins are near.");
        let mut game = Self {
            floor: dungeon.floor,
            player,
            hp: 10,
            monsters,
            fov: Fov::new(W, MAP_H),
            light: LightMap::new(W, MAP_H),
            log,
            rng,
        };
        game.look();
        game
    }

    fn is_floor(&self, p: Point) -> bool {
        self.floor.get(p).copied().unwrap_or(false)
    }

    fn is_wall(&self, p: Point) -> bool {
        !self.is_floor(p) && (-1..=1).any(|dy| (-1..=1).any(|dx| self.is_floor(p + pt(dx, dy))))
    }

    fn monster_at(&self, p: Point) -> Option<usize> {
        self.monsters.iter().position(|m| m.pos == p)
    }

    fn look(&mut self) {
        let floor = &self.floor;
        let opaque = |p: Point| !floor.get(p).copied().unwrap_or(false);
        self.fov.update(self.player, 12, opaque);
        self.light.clear(rgb(40, 40, 60));
        self.light.add(&Light::new(self.player, rgb(255, 190, 120), 9.0), opaque);
    }

    /// The player's turn: step, or attack what stands there.
    fn act(&mut self, step: Point) {
        let to = self.player + step;
        if let Some(i) = self.monster_at(to) {
            let damage = self.rng.range(1, 3);
            self.monsters[i].hp -= damage;
            if self.monsters[i].hp <= 0 {
                self.monsters.remove(i);
                self.log.push("[#8f8]You slay the goblin.[/]");
            } else {
                self.log.push(format!("You hit the goblin for {damage}."));
            }
        } else if self.is_floor(to) {
            self.player = to;
        } else {
            return; // a wall: no turn spent
        }
        self.monsters_act();
        self.look();
    }

    /// The monsters' turn: those that see the player walk toward them.
    fn monsters_act(&mut self) {
        let floor = &self.floor;
        let cost = |p: Point| floor.get(p).copied().unwrap_or(false).then_some(1.0);
        // Every cell's distance to the player: walking downhill reaches them.
        let to_player = DijkstraMap::new(floor.size(), &[self.player], Moves::Eight, cost);
        for i in 0..self.monsters.len() {
            let pos = self.monsters[i].pos;
            if !self.fov.is_visible(pos) {
                continue; // can't see the player either (sight goes both ways)
            }
            if pos.chebyshev(self.player) == 1 {
                let damage = self.rng.range(1, 3);
                self.hp -= damage;
                self.log.push(format!("[#f66]The goblin hits you for {damage}.[/]"));
                continue;
            }
            let player = self.player;
            let taken: Vec<Point> = self.monsters.iter().map(|m| m.pos).collect();
            if let Some(next) = to_player.downhill(pos, |p| p != player && !taken.contains(&p)) {
                self.monsters[i].pos = next;
            }
        }
        if self.hp <= 0 {
            self.log.push("[#f44]You die. Press R to try again.[/]");
        }
    }
}

impl Game for Delve {
    fn update(&mut self, ctx: &mut Ctx) {
        if ctx.pressed(Key::Escape) {
            ctx.quit();
        }
        if self.hp <= 0 {
            if ctx.pressed(Key::Char('r')) {
                *self = Delve::new(Rng::time_seed());
            }
            return;
        }
        let steps = [
            (Key::Left, pt(-1, 0)),
            (Key::Right, pt(1, 0)),
            (Key::Up, pt(0, -1)),
            (Key::Down, pt(0, 1)),
            (Key::Char('y'), pt(-1, -1)),
            (Key::Char('u'), pt(1, -1)),
            (Key::Char('b'), pt(-1, 1)),
            (Key::Char('n'), pt(1, 1)),
        ];
        for (key, step) in steps {
            if ctx.pressed(key) {
                self.act(step);
            }
        }
        if ctx.pressed(Key::Char('.')) {
            self.monsters_act(); // wait a turn
            self.look();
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
                screen.put(p, glyph, self.light.shade(p, fg), self.light.shade(p, bg));
            } else if self.fov.is_seen(p) {
                screen.put(p, glyph, rgb(50, 55, 75), Rgba::TRANSPARENT);
            }
        }
        for m in &self.monsters {
            if self.fov.is_visible(m.pos) {
                screen.put(m.pos, 'g', rgb(120, 220, 90), Rgba::TRANSPARENT);
            }
        }
        screen.put(self.player, '@', Rgba::YELLOW, Rgba::TRANSPARENT);

        let status =
            format!("HP [#f66]{}[/]/10 · arrows + y u b n: move, attack · .: wait · esc: quit", self.hp.max(0));
        screen.print_markup(pt(1, MAP_H), &status, Rgba::LIGHT_GRAY, Rgba::TRANSPARENT);
        self.log.draw(screen, Rect::new(1, MAP_H + 1, W - 2, 5), Rgba::GRAY);
    }
}

fn main() -> std::io::Result<()> {
    let config = Config { title: "delve · 4".into(), cols: W, rows: H, ..Default::default() };
    aengine::run(config, Delve::new(Rng::time_seed()))
}
