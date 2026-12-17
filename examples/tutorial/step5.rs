//! Tutorial step 5: polish. Sparks, a flickering lantern, a panel, CRT.
//! (docs/book/src/tutorial/5-polish.md)
//!
//!     cargo run --example tutorial5

use aengine::fx::{ParticleSpec, Particles, flicker};
use aengine::prelude::*;
use aengine::rogue::mapgen::{self, BspOptions};
use aengine::rogue::{DijkstraMap, Fov, Light, LightMap, Moves};

const W: i32 = 80;
const MAP_H: i32 = 34;
const PANEL: i32 = 24;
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
    sparks: Particles,
    /// Seconds since the start, for the lantern's flicker.
    time: f32,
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
            sparks: Particles::new(),
            time: 0.0,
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
        let radius = 9.0 * flicker(self.time, 7, 0.08);
        self.light.add(&Light::new(self.player, rgb(255, 190, 120), radius), opaque);
    }

    /// The player's turn: step, or attack what stands there.
    fn act(&mut self, step: Point) {
        let to = self.player + step;
        if let Some(i) = self.monster_at(to) {
            let damage = self.rng.range(1, 3);
            self.monsters[i].hp -= damage;
            self.sparks.burst(to, 12, &ParticleSpec::sparks(rgb(255, 200, 80)), &mut self.rng);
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
                self.sparks.burst(self.player, 10, &ParticleSpec::blood(), &mut self.rng);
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
        // Things that move on their own, turn or no turn.
        self.time += ctx.dt();
        self.sparks.update(ctx.dt());
        self.look();
        if ctx.pressed(Key::F(2)) {
            let fx = if ctx.post_fx().is_none() { PostFx::CRT } else { PostFx::NONE };
            ctx.set_post_fx(fx);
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
        self.sparks.draw(screen, pt(0, 0));

        // The panel on the right.
        let panel = Rect::new(W, 0, PANEL, MAP_H);
        screen.frame_titled(panel, "@ Delver", BoxStyle::Rounded, rgb(90, 140, 200), Rgba::TRANSPARENT);
        let full = (self.hp.max(0) * (PANEL - 4) / 10) as usize;
        let bar = format!("[#e55]{}[/][#422]{}[/]", "█".repeat(full), "█".repeat((PANEL - 4) as usize - full));
        screen.print_markup(pt(W + 2, 2), &format!("HP {}/10", self.hp.max(0)), Rgba::LIGHT_GRAY, Rgba::TRANSPARENT);
        screen.print_markup(pt(W + 2, 3), &bar, Rgba::WHITE, Rgba::TRANSPARENT);
        let goblins = format!("Goblins left: {}", self.monsters.len());
        screen.print(pt(W + 2, 5), &goblins, Rgba::GRAY, Rgba::TRANSPARENT);
        for (k, help) in ["arrows y u b n  move", ".  wait", "F2  CRT", "esc  quit"].iter().enumerate() {
            screen.print(pt(W + 2, MAP_H - 6 + k as i32), help, Rgba::DARK_GRAY, Rgba::TRANSPARENT);
        }
        self.log.draw(screen, Rect::new(1, MAP_H + 1, W + PANEL - 2, 5), Rgba::GRAY);
    }
}

fn main() -> std::io::Result<()> {
    let config = Config { title: "delve · 5".into(), cols: W + PANEL, rows: H, ..Default::default() };
    aengine::run(config, Delve::new(Rng::time_seed()))
}
