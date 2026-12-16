//! A small playable roguelike built on a.engine (milestone M2).
//!
//!     cargo run --example rogue_demo
//!
//! Move (4 directions, no diagonals): arrows · WASD · hjkl · numpad 8462.  `.` wait · `>` descend.
//! Mouse: hover to look, click to travel, wheel (or `[` `]`) to zoom the map.
//! Ctrl + wheel / Ctrl + `=` `-` `0`: font zoom (more or fewer cells).
//! F2: CRT effect · r: restart after death · q / Esc: quit.
//!
//! It shows: BSP and cave levels, symmetric FOV with fog of war, flickering
//! colored lights, Dijkstra-map chasing and fleeing, A* click-to-travel,
//! a smooth camera with world zoom, particles, screen shake, a message log
//! and a sidebar with bars. The grid follows the window size.

use aengine::fx::{ParticleSpec, Particles, Shake, flicker};
use aengine::prelude::*;
use aengine::rogue::mapgen::{self, BspOptions};
use aengine::rogue::{DijkstraMap, Fov, Light, LightMap, Moves, astar};

const MAP_W: i32 = 110;
const MAP_H: i32 = 64;
const SIDEBAR_W: i32 = 26;
const LOG_H: i32 = 5;
const FOV_RADIUS: i32 = 9;

// ----- world -------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tile {
    Wall,
    Floor,
    Stairs,
    Brazier,
    Crystal,
}

impl Tile {
    fn walkable(self) -> bool {
        matches!(self, Tile::Floor | Tile::Stairs)
    }
    fn opaque(self) -> bool {
        self == Tile::Wall
    }
    fn name(self) -> &'static str {
        match self {
            Tile::Wall => "a rough stone wall",
            Tile::Floor => "the dungeon floor",
            Tile::Stairs => "stairs leading down",
            Tile::Brazier => "a burning brazier",
            Tile::Crystal => "a glowing crystal",
        }
    }
    /// (glyph, fg, bg) under white light.
    fn look(self) -> (char, Rgba, Rgba) {
        match self {
            Tile::Wall => ('#', rgb(200, 172, 140), rgb(78, 64, 52)),
            Tile::Floor => ('·', rgb(150, 140, 125), rgb(40, 36, 32)),
            Tile::Stairs => ('>', rgb(255, 240, 160), rgb(40, 34, 20)),
            Tile::Brazier => ('Ω', rgb(255, 170, 60), rgb(60, 26, 8)),
            Tile::Crystal => ('¤', rgb(140, 220, 255), rgb(10, 40, 60)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Rat,
    Goblin,
    Orc,
    Troll,
}

struct Stats {
    name: &'static str,
    glyph: char,
    color: Rgba,
    hp: i32,
    dmg: (i32, i32),
    acc: f32,
    min_depth: i32,
}

const KINDS: [Kind; 4] = [Kind::Rat, Kind::Goblin, Kind::Orc, Kind::Troll];

fn stats(k: Kind) -> Stats {
    match k {
        Kind::Rat => {
            Stats { name: "rat", glyph: 'r', color: rgb(190, 140, 95), hp: 4, dmg: (1, 2), acc: 0.7, min_depth: 1 }
        }
        Kind::Goblin => {
            Stats { name: "goblin", glyph: 'g', color: rgb(110, 210, 90), hp: 7, dmg: (1, 4), acc: 0.75, min_depth: 1 }
        }
        Kind::Orc => {
            Stats { name: "orc", glyph: 'o', color: rgb(200, 190, 70), hp: 13, dmg: (2, 6), acc: 0.7, min_depth: 2 }
        }
        Kind::Troll => {
            Stats { name: "troll", glyph: 'T', color: rgb(120, 200, 170), hp: 24, dmg: (3, 9), acc: 0.65, min_depth: 4 }
        }
    }
}

struct Mob {
    kind: Kind,
    pos: Point,
    hp: i32,
    awake: bool,
    flash: f32,
}

#[derive(Clone, Copy)]
enum Item {
    Potion,
    Gold(i32),
}

impl Item {
    fn look(self) -> (char, Rgba, &'static str) {
        match self {
            Item::Potion => ('!', rgb(240, 90, 220), "a healing potion"),
            Item::Gold(_) => ('$', rgb(255, 215, 70), "a pile of gold"),
        }
    }
}

enum Action {
    Move(Point),
    Wait,
    Descend,
}

// ----- game state --------------------------------------------------------------------

struct Rogue {
    rng: Rng,
    seed: u64,
    depth: i32,
    tiles: Array2D<Tile>,
    stains: Array2D<f32>,
    fov: Fov,
    lights: LightMap,
    sources: Vec<(Point, Tile)>,
    player: Point,
    hp: i32,
    max_hp: i32,
    gold: i32,
    kills: i32,
    turn: u32,
    mobs: Vec<Mob>,
    items: Vec<(Point, Item)>,
    log: MessageLog,
    particles: Particles,
    shake: Shake,
    hurt: f32,
    cam: Camera2D,
    travel: Vec<Point>,
    travel_timer: f32,
    hover: Option<Point>,
    dead: bool,
}

impl Rogue {
    fn new(seed: u64) -> Self {
        let mut cam = Camera2D::new(Rect::new(1, 1, 60, 30));
        cam.bounds = Some(Rect::new(0, 0, MAP_W, MAP_H));
        cam.deadzone = (6.0, 3.0);
        let mut g = Self {
            rng: Rng::new(seed),
            seed,
            depth: 1,
            tiles: Array2D::new(MAP_W, MAP_H, Tile::Wall),
            stains: Array2D::new(MAP_W, MAP_H, 0.0),
            fov: Fov::new(MAP_W, MAP_H),
            lights: LightMap::new(MAP_W, MAP_H),
            sources: Vec::new(),
            player: Point::ZERO,
            hp: 30,
            max_hp: 30,
            gold: 0,
            kills: 0,
            turn: 0,
            mobs: Vec::new(),
            items: Vec::new(),
            log: MessageLog::new(100),
            particles: Particles::new(),
            shake: Shake::default(),
            hurt: 0.0,
            cam,
            travel: Vec::new(),
            travel_timer: 0.0,
            hover: None,
            dead: false,
        };
        g.new_level();
        g.log.push("Welcome, adventurer. Find the [#ff8]>[/] stairs and go [#f84]deeper[/].");
        g
    }

    fn walkable(&self, p: Point) -> bool {
        self.tiles.get(p).is_some_and(|t| t.walkable())
    }

    fn mob_at(&self, p: Point) -> Option<usize> {
        self.mobs.iter().position(|m| m.pos == p)
    }

    /// A random floor cell whose 8 neighbors are all floor (safe for obstacles),
    /// or any floor cell if `open` is false.
    fn random_floor(&mut self, open: bool, away_from: Option<(Point, i32)>) -> Option<Point> {
        for _ in 0..2000 {
            let p = pt(self.rng.range(1, MAP_W - 1), self.rng.range(1, MAP_H - 1));
            if self.tiles[p] != Tile::Floor || self.mob_at(p).is_some() || p == self.player {
                continue;
            }
            if open && !Moves::Eight.dirs().iter().all(|&d| self.tiles.get(p + d) == Some(&Tile::Floor)) {
                continue;
            }
            if let Some((c, r)) = away_from
                && p.chebyshev(c) < r
            {
                continue;
            }
            return Some(p);
        }
        None
    }

    fn new_level(&mut self) {
        let cave = self.depth % 3 == 0;
        let floor = if cave {
            mapgen::cave(MAP_W, MAP_H, &mut self.rng, 0.45, 4)
        } else {
            let opts = BspOptions { min_leaf: 10, min_room: 4, max_room: 16 };
            mapgen::bsp(MAP_W, MAP_H, &mut self.rng, opts).floor
        };
        self.tiles = floor.map(|_, &f| if f { Tile::Floor } else { Tile::Wall });
        self.stains.fill(0.0);
        self.mobs.clear();
        self.items.clear();
        self.sources.clear();
        self.travel.clear();
        self.particles.clear();

        self.player = self.random_floor(true, None).unwrap_or(pt(MAP_W / 2, MAP_H / 2));

        // Stairs at the far end of the level.
        let walk = |p: Point| floor.get(p).copied().unwrap_or(false).then_some(1.0);
        let dist = DijkstraMap::new(floor.size(), &[self.player], Moves::Four, walk);
        let stairs = floor
            .iter()
            .filter(|(_, f)| **f)
            .max_by(|a, b| dist.get(a.0).total_cmp(&dist.get(b.0)))
            .map(|(p, _)| p)
            .unwrap();
        self.tiles[stairs] = Tile::Stairs;

        // Light sources: obstacles placed only where they cannot block a path.
        for _ in 0..(10 + self.rng.range(0, 6)) {
            if let Some(p) = self.random_floor(true, Some((self.player, 3))) {
                self.tiles[p] = Tile::Brazier;
                self.sources.push((p, Tile::Brazier));
            }
        }
        for _ in 0..(3 + self.rng.range(0, 4)) {
            if let Some(p) = self.random_floor(true, Some((self.player, 3))) {
                self.tiles[p] = Tile::Crystal;
                self.sources.push((p, Tile::Crystal));
            }
        }

        // Monsters, tougher kinds deeper down.
        let count = 10 + self.depth * 3;
        for _ in 0..count {
            let options: Vec<Kind> = KINDS.iter().copied().filter(|&k| stats(k).min_depth <= self.depth).collect();
            let kind = options[self.rng.range(0, options.len() as i32) as usize];
            if let Some(pos) = self.random_floor(false, Some((self.player, 10))) {
                self.mobs.push(Mob { kind, pos, hp: stats(kind).hp, awake: false, flash: 0.0 });
            }
        }
        for i in 0..10 {
            let item = if i < 3 { Item::Potion } else { Item::Gold(self.rng.range(5, 15) * self.depth) };
            if let Some(p) = self.random_floor(false, None) {
                self.items.push((p, item));
            }
        }

        self.fov.reset();
        self.update_fov();
        self.cam.look_at_tile(self.player);
        self.cam.snap();
        let kind = if cave { "a damp [#8cf]cave[/]" } else { "a maze of [#db8]rooms[/]" };
        self.log.push(format!("Depth [#ff8]{}[/]: {kind}.", self.depth));
    }

    fn update_fov(&mut self) {
        let tiles = &self.tiles;
        self.fov.update(self.player, FOV_RADIUS, |p| tiles.get(p).is_none_or(|t| t.opaque()));
    }

    fn compute_lights(&mut self, t: f32) {
        let tiles = &self.tiles;
        let opaque = |p: Point| tiles.get(p).is_none_or(|t| t.opaque());
        self.lights.clear(rgb(45, 48, 70));
        let near = self.cam.visible_tiles().inset(-8);
        let torch =
            Light { pos: self.player, color: rgb(255, 195, 130), radius: 9.5 * flicker(t, 1, 0.07), intensity: 1.7 };
        self.lights.add(&torch, opaque);
        for (i, &(p, kind)) in self.sources.iter().enumerate() {
            if !near.contains(p) {
                continue;
            }
            let light = match kind {
                Tile::Brazier => Light {
                    pos: p,
                    color: rgb(255, 130, 45),
                    radius: 6.5 * flicker(t, 7 + i as u32, 0.15),
                    intensity: 1.3,
                },
                _ => Light {
                    pos: p,
                    color: rgb(70, 180, 255),
                    radius: 5.5,
                    intensity: 0.85 + 0.2 * (t * 2.0 + i as f32).sin(),
                },
            };
            self.lights.add(&light, opaque);
        }
    }

    // ----- turns ---------------------------------------------------------------------

    fn act(&mut self, action: Action) {
        match action {
            Action::Wait => {}
            Action::Descend => {
                if self.tiles[self.player] != Tile::Stairs {
                    self.log.push("There are no stairs here.");
                    return;
                }
                self.depth += 1;
                self.max_hp += 3;
                self.hp = (self.hp + 8).min(self.max_hp);
                self.log.push("You descend the stairs...");
                self.new_level();
                return;
            }
            Action::Move(d) => {
                let to = self.player + d;
                if let Some(i) = self.mob_at(to) {
                    self.player_attacks(i);
                } else if self.walkable(to) {
                    self.player = to;
                    self.pick_up();
                } else {
                    return; // bumping a wall takes no time
                }
            }
        }
        self.monsters_act();
        self.turn += 1;
        self.update_fov();
    }

    fn pick_up(&mut self) {
        let Some(i) = self.items.iter().position(|(p, _)| *p == self.player) else {
            return;
        };
        let (p, item) = self.items.remove(i);
        match item {
            Item::Potion => {
                let healed = 10.min(self.max_hp - self.hp);
                self.hp += healed;
                self.log.push(format!("You drink a potion. [#8f8]+{healed} HP[/]"));
                self.particles.burst(p, 18, &ParticleSpec::magic(rgb(120, 255, 140)), &mut self.rng);
            }
            Item::Gold(n) => {
                self.gold += n;
                self.log.push(format!("You pick up [#fd5]{n} gold[/]."));
                self.particles.burst(p, 10, &ParticleSpec::sparks(rgb(255, 215, 70)), &mut self.rng);
            }
        }
    }

    fn player_attacks(&mut self, i: usize) {
        let s = stats(self.mobs[i].kind);
        let name = format!("[#{:02x}{:02x}{:02x}]{}[/]", s.color.r, s.color.g, s.color.b, s.name);
        let pos = self.mobs[i].pos;
        self.mobs[i].awake = true;
        if !self.rng.chance(0.85) {
            self.log.push(format!("You miss the {name}."));
            self.particles.burst(pos, 4, &ParticleSpec::sparks(Rgba::GRAY), &mut self.rng);
            return;
        }
        let dmg = self.rng.range(2, 7);
        self.mobs[i].hp -= dmg;
        self.mobs[i].flash = 0.15;
        self.bleed(pos, 6);
        if self.mobs[i].hp <= 0 {
            self.mobs.remove(i);
            self.kills += 1;
            self.log.push(format!("You slay the {name}!"));
            self.bleed(pos, 14);
            self.stains[pos] = 1.0;
            if self.rng.chance(0.3) {
                self.items.push((pos, Item::Gold(self.rng.range(3, 10) * self.depth)));
            }
        } else {
            self.log.push(format!("You hit the {name} for [#f66]{dmg}[/]."));
        }
    }

    fn bleed(&mut self, p: Point, n: usize) {
        self.particles.burst(p, n, &ParticleSpec::blood(), &mut self.rng);
        for d in Moves::Eight.dirs().iter().chain([&Point::ZERO]) {
            if self.rng.chance(0.3) && self.walkable(p + *d) {
                let s = &mut self.stains[p + *d];
                *s = (*s + 0.25).min(0.8);
            }
        }
    }

    fn monsters_act(&mut self) {
        let size = self.tiles.size();
        let open = self.tiles.map(|_, t| t.walkable());
        let walk = |p: Point| open.get(p).copied().unwrap_or(false).then_some(1.0);
        let chase = DijkstraMap::new(size, &[self.player], Moves::Four, walk);
        let mut flee: Option<DijkstraMap> = None;

        for i in 0..self.mobs.len() {
            let (kind, pos) = (self.mobs[i].kind, self.mobs[i].pos);
            if self.fov.is_visible(pos) {
                self.mobs[i].awake = true;
            }
            if !self.mobs[i].awake || self.dead {
                continue;
            }
            let s = stats(kind);
            let scared = kind == Kind::Goblin && self.mobs[i].hp * 3 < s.hp;
            if pos.manhattan(self.player) == 1 && !scared {
                self.monster_attacks(i);
                continue;
            }
            let occupied: Vec<Point> = self.mobs.iter().map(|m| m.pos).collect();
            let player = self.player;
            let free = |p: Point| walk(p).is_some() && p != player && !occupied.contains(&p);
            let next = if scared {
                flee.get_or_insert_with(|| chase.flee(1.4, walk)).downhill(pos, free)
            } else if kind == Kind::Rat && self.rng.chance(0.3) {
                let d = Moves::Four.dirs()[self.rng.range(0, 4) as usize];
                free(pos + d).then_some(pos + d)
            } else {
                chase.downhill(pos, free)
            };
            if let Some(n) = next {
                self.mobs[i].pos = n;
            }
            if kind == Kind::Troll && self.turn.is_multiple_of(3) {
                self.mobs[i].hp = (self.mobs[i].hp + 1).min(s.hp);
            }
        }
    }

    fn monster_attacks(&mut self, i: usize) {
        let s = stats(self.mobs[i].kind);
        let name = format!("[#{:02x}{:02x}{:02x}]{}[/]", s.color.r, s.color.g, s.color.b, s.name);
        if !self.rng.chance(s.acc) {
            self.log.push(format!("The {name} misses you."));
            return;
        }
        let dmg = self.rng.range(s.dmg.0, s.dmg.1 + 1);
        self.hp -= dmg;
        self.hurt = 1.0;
        self.shake.add(0.25 + dmg as f32 * 0.05);
        self.bleed(self.player, 5);
        self.travel.clear();
        if self.hp <= 0 {
            self.hp = 0;
            self.dead = true;
            self.log.push(format!("The {name} kills you! [#888](r to restart)[/]"));
        } else {
            self.log.push(format!("The {name} hits you for [#f44]{dmg}[/]."));
        }
    }

    // ----- drawing helpers -----------------------------------------------------------

    /// How interesting a tile is, for choosing what a zoomed-out cell shows.
    fn interest(&self, p: Point) -> i32 {
        if p == self.player {
            return 100;
        }
        if self.fov.is_visible(p) && self.mob_at(p).is_some() {
            return 90;
        }
        if !self.fov.is_seen(p) {
            return 0;
        }
        if self.items.iter().any(|(q, _)| *q == p) && self.fov.is_visible(p) {
            return 70;
        }
        match self.tiles.get(p) {
            Some(Tile::Stairs) => 80,
            Some(Tile::Brazier | Tile::Crystal) => 60,
            Some(Tile::Floor) => 20,
            Some(Tile::Wall) => 10,
            None => 0,
        }
    }

    /// (glyph, fg, bg) of a tile as the player perceives it right now.
    fn appearance(&self, p: Point, t: f32) -> Option<(char, Rgba, Rgba)> {
        let tile = *self.tiles.get(p)?;
        if !self.fov.is_seen(p) {
            return None;
        }
        let (mut glyph, mut fg, mut bg) = tile.look();
        if tile == Tile::Floor {
            bg = bg.lerp(rgb(110, 0, 0), self.stains[p]);
        }
        if !self.fov.is_visible(p) {
            // Remembered: dim and cold.
            let k = if tile == Tile::Wall { 0.32 } else { 0.22 };
            let mem = |c: Rgba| rgb(40, 46, 70).lerp(c, 0.25).scale(k * 2.2);
            return Some((glyph, mem(fg), Rgba::BLACK));
        }
        fg = self.lights.shade(p, fg);
        bg = self.lights.shade(p, bg);
        if let Some(&(_, item)) = self.items.iter().find(|(q, _)| *q == p) {
            let (g, c, _) = item.look();
            glyph = g;
            fg = self.lit_entity(p, c);
        }
        if let Some(i) = self.mob_at(p) {
            let m = &self.mobs[i];
            let s = stats(m.kind);
            glyph = s.glyph;
            fg = self.lit_entity(p, s.color);
            if m.flash > 0.0 {
                bg = Rgba::WHITE.lerp(bg, 1.0 - m.flash / 0.15);
            }
        }
        if p == self.player {
            glyph = '@';
            fg = if self.dead { rgb(255, 80, 80) } else { rgb(255, 245, 220) };
        }
        if tile == Tile::Brazier {
            fg = fg.lerp(Rgba::WHITE, 0.3 * (0.5 + 0.5 * (t * 9.0).sin()));
        }
        Some((glyph, fg, bg))
    }

    /// Entities stay readable in dim light.
    fn lit_entity(&self, p: Point, c: Rgba) -> Rgba {
        let lit = self.lights.shade(p, c);
        if lit.luminance() < c.luminance() * 0.6 { c.scale(0.6) } else { lit }
    }

    fn describe(&self, p: Point) -> String {
        if !self.fov.is_seen(p) {
            return "You don't know what is there.".into();
        }
        if p == self.player {
            return "That's you.".into();
        }
        if self.fov.is_visible(p) {
            if let Some(i) = self.mob_at(p) {
                let m = &self.mobs[i];
                let s = stats(m.kind);
                let mood = if m.awake { "hunting you" } else { "asleep" };
                return format!("A {} ({mood}), {}/{} HP.", s.name, m.hp, s.hp);
            }
            if let Some(&(_, item)) = self.items.iter().find(|(q, _)| *q == p) {
                return format!("You see {}.", item.look().2);
            }
        }
        let t = self.tiles[p];
        let when = if self.fov.is_visible(p) { "You see" } else { "You remember" };
        format!("{when} {}.", t.name())
    }

    fn layout(size: Point) -> (Rect, Rect, Rect) {
        let map = Rect::new(0, 0, size.x - SIDEBAR_W, size.y - LOG_H);
        let side = Rect::new(size.x - SIDEBAR_W, 0, SIDEBAR_W, size.y - LOG_H);
        let log = Rect::new(1, size.y - LOG_H, size.x - 2, LOG_H);
        (map, side, log)
    }
}

// ----- the game loop -----------------------------------------------------------------

fn direction(ctx: &Ctx) -> Option<Point> {
    let keys: [(&[Key], Point); 4] = [
        (&[Key::Up, Key::Char('w'), Key::Char('k'), Key::Char('8')], pt(0, -1)),
        (&[Key::Down, Key::Char('s'), Key::Char('j'), Key::Char('2')], pt(0, 1)),
        (&[Key::Left, Key::Char('a'), Key::Char('h'), Key::Char('4')], pt(-1, 0)),
        (&[Key::Right, Key::Char('d'), Key::Char('l'), Key::Char('6')], pt(1, 0)),
    ];
    keys.iter().find(|(k, _)| ctx.pressed_any(k)).map(|(_, d)| *d)
}

impl Game for Rogue {
    fn update(&mut self, ctx: &mut Ctx) {
        let dt = ctx.dt();
        let t = ctx.time() as f32;
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        if ctx.pressed(Key::F(2)) {
            ctx.set_post_fx(if ctx.post_fx().is_none() { PostFx::CRT } else { PostFx::NONE });
        }

        let (map_rect, _, _) = Self::layout(ctx.size());
        self.cam.set_view(map_rect.inset(1));
        self.particles.aspect = ctx.cell_aspect() * 2.0;

        // Mouse: look, travel, zoom.
        let mouse = ctx.mouse().filter(|m| self.cam.view().contains(*m));
        self.hover = mouse.map(|m| self.cam.screen_to_tile(m));
        for e in ctx.events() {
            if let Event::Mouse(m) = e {
                if !self.cam.view().contains(m.pos) || m.mods.contains(Mods::CTRL) {
                    continue;
                }
                match m.kind {
                    MouseKind::ScrollUp if self.cam.zoom() < 4.0 => self.cam.zoom_by(2.0, Some(m.pos)),
                    MouseKind::ScrollDown if self.cam.zoom() > 0.25 => self.cam.zoom_by(0.5, Some(m.pos)),
                    MouseKind::Down(MouseButton::Left) if !self.dead => {
                        let goal = self.cam.screen_to_tile(m.pos);
                        let (tiles, fov) = (&self.tiles, &self.fov);
                        let cost =
                            |p: Point| (fov.is_seen(p) && tiles.get(p).is_some_and(|t| t.walkable())).then_some(1.0);
                        self.travel = astar(self.player, goal, tiles.size(), Moves::Four, cost).unwrap_or_default();
                        self.travel_timer = 0.0;
                    }
                    _ => {}
                }
            }
        }
        if ctx.pressed(Key::Char(']')) && self.cam.zoom() < 4.0 {
            self.cam.zoom_by(2.0, None);
        }
        if ctx.pressed(Key::Char('[')) && self.cam.zoom() > 0.25 {
            self.cam.zoom_by(0.5, None);
        }

        if self.dead {
            if ctx.pressed(Key::Char('r')) {
                *self = Rogue::new(Rng::time_seed());
            }
        } else {
            let mut action = None;
            if let Some(d) = direction(ctx) {
                action = Some(Action::Move(d));
            } else if ctx.pressed_any(&[Key::Char('.'), Key::Char('5'), Key::Char(' ')]) {
                action = Some(Action::Wait);
            } else if ctx.pressed(Key::Char('>'))
                || (ctx.pressed(Key::Enter) && self.tiles[self.player] == Tile::Stairs)
            {
                action = Some(Action::Descend);
            }
            if action.is_some() {
                self.travel.clear();
            } else if !self.travel.is_empty() {
                self.travel_timer += dt;
                let threat = self.mobs.iter().any(|m| m.awake && self.fov.is_visible(m.pos));
                if threat {
                    self.travel.clear();
                    self.log.push("You stop: something is nearby.");
                } else if self.travel_timer >= 0.05 {
                    self.travel_timer = 0.0;
                    let next = self.travel.remove(0);
                    action = Some(Action::Move(next - self.player));
                }
            }
            if let Some(a) = action {
                self.act(a);
            }
        }

        // Real-time effects run between turns.
        self.particles.update(dt);
        self.shake.update(dt);
        self.hurt = (self.hurt - dt * 2.5).max(0.0);
        for m in &mut self.mobs {
            m.flash = (m.flash - dt).max(0.0);
        }
        self.cam.smoothing = 12.0;
        self.cam.follow_tile(self.player);
        self.cam.update(dt);
        self.cam.offset = self.shake.offset();
        self.compute_lights(t);
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        let t = ctx.time() as f32;
        let none = Rgba::TRANSPARENT;
        let size = s.size();
        if size.x < 60 || size.y < 20 {
            s.print_wrapped(s.rect().inset(1), "Make the window larger (or Ctrl + - to zoom out).", Rgba::WHITE, none);
            return;
        }
        let (map_rect, side, log_rect) = Self::layout(size);
        let view = self.cam.view();

        // Map through the camera. Zoomed out, a cell shows the most
        // interesting of the tiles it covers; zoomed in, a tile spans
        // several cells and its glyph sits in the middle one.
        let zoom = self.cam.zoom();
        let mid = (zoom.round() as i32 - 1) / 2;
        for p in view.points() {
            let covered = self.cam.cell_tiles(p);
            let tile = if covered.w * covered.h == 1 {
                covered.pos()
            } else {
                covered.points().max_by_key(|&q| self.interest(q)).unwrap()
            };
            let Some((glyph, fg, bg)) = self.appearance(tile, t) else {
                continue;
            };
            let anchor = self.cam.tile_to_screen(tile);
            let main = zoom < 1.5 || p == anchor + pt(mid, mid);
            let glyph = if main || self.tiles.get(tile) == Some(&Tile::Wall) { glyph } else { ' ' };
            s.put(p, glyph, fg, bg);
        }
        // Path preview.
        let path = if self.travel.is_empty() {
            self.hover.filter(|h| self.fov.is_seen(*h)).map(|h| {
                let (tiles, fov) = (&self.tiles, &self.fov);
                let cost = |p: Point| (fov.is_seen(p) && tiles.get(p).is_some_and(|t| t.walkable())).then_some(1.0);
                astar(self.player, h, tiles.size(), Moves::Four, cost).unwrap_or_default()
            })
        } else {
            Some(self.travel.clone())
        };
        for p in path.unwrap_or_default() {
            let sp = self.cam.tile_to_screen(p) + pt(mid, mid);
            if view.contains(sp) {
                s.tint_bg(Rect::new(sp.x, sp.y, 1, 1), rgb(90, 200, 255).with_alpha(55));
            }
        }
        if let Some(h) = self.hover {
            let sp = self.cam.tile_to_screen(h) + pt(mid, mid);
            if view.contains(sp) {
                s.tint_bg(Rect::new(sp.x, sp.y, 1, 1), rgb(120, 220, 255).with_alpha(110));
            }
        }
        let cam = &self.cam;
        self.particles.draw_mapped(s, |x, y| {
            let p = cam.world_to_screen((x, y)) + pt(mid, mid);
            view.contains(p).then_some(p)
        });
        if self.hurt > 0.0 {
            s.tint_bg(view, rgb(200, 0, 0).with_alpha((self.hurt * 70.0) as u8));
        }

        // Frames (drawn after the map so shake never smears them).
        let title = format!("Depth {} · zoom {}", self.depth, zoom_label(zoom));
        s.frame_titled(map_rect, &title, BoxStyle::Double, rgb(170, 150, 110), none);
        s.fill(side, Cell::BLANK);
        s.frame_titled(side, "@ Adventurer", BoxStyle::Rounded, rgb(110, 170, 200), none);

        // Sidebar.
        let x = side.x + 2;
        let w = side.w - 4;
        let mut y = side.y + 1;
        let frac = self.hp as f32 / self.max_hp as f32;
        let hp_color = Rgba::RED.lerp(Rgba::GREEN, frac);
        s.print(pt(x, y), "HP", Rgba::GRAY, none);
        s.bar(pt(x + 3, y), w - 9, frac, hp_color, rgb(40, 20, 20));
        s.print(pt(x + w - 5, y), &format!("{:>2}/{:<2}", self.hp, self.max_hp), Rgba::WHITE, none);
        y += 1;
        s.print_markup(
            pt(x, y),
            &format!("Depth [#ff8]{}[/]  Turn [#ccc]{}[/]", self.depth, self.turn),
            Rgba::GRAY,
            none,
        );
        y += 1;
        s.print_markup(
            pt(x, y),
            &format!("Gold [#fd5]{}[/]  Kills [#f88]{}[/]", self.gold, self.kills),
            Rgba::GRAY,
            none,
        );
        y += 1;
        s.print_markup(pt(x, y), &format!("Seed [#888]{}[/]", self.seed % 1_000_000), Rgba::DARK_GRAY.scale(1.6), none);
        y += 1;
        s.hline(side.left(), side.right(), y, BoxStyle::Light, rgb(110, 170, 200), none);
        y += 1;

        // Visible monsters with health bars, nearest first.
        let mut seen: Vec<&Mob> = self.mobs.iter().filter(|m| self.fov.is_visible(m.pos)).collect();
        seen.sort_by_key(|m| m.pos.chebyshev(self.player));
        // Legend: every symbol in its in-game color, two columns, above the look box.
        let mut legend: Vec<(char, Rgba, &str)> = vec![('@', rgb(255, 245, 220), "you")];
        for (t, name) in [
            (Tile::Wall, "wall"),
            (Tile::Floor, "floor"),
            (Tile::Stairs, "stairs"),
            (Tile::Brazier, "brazier"),
            (Tile::Crystal, "crystal"),
        ] {
            let (g, fg, _) = t.look();
            legend.push((g, fg, name));
        }
        for (item, name) in [(Item::Potion, "potion"), (Item::Gold(0), "gold")] {
            let (g, c, _) = item.look();
            legend.push((g, c, name));
        }
        for k in KINDS {
            let st = stats(k);
            legend.push((st.glyph, st.color, st.name));
        }
        let legend_rows = (legend.len() as i32 + 1) / 2;
        let legend_top = side.bottom() - 10 - legend_rows - 1;
        let show_legend = legend_top - y >= 4;
        if show_legend {
            s.hline(side.left(), side.right(), legend_top, BoxStyle::Light, rgb(110, 170, 200), none);
            s.print(pt(side.x + 2, legend_top), " Legend ", rgb(110, 170, 200), none);
            for (i, (g, c, name)) in legend.iter().enumerate() {
                let (col, row) = (i as i32 / legend_rows, i as i32 % legend_rows);
                let p = pt(x + col * (w / 2 + 1), legend_top + 1 + row);
                s.put(p, *g, *c, none);
                s.print(p + pt(2, 0), name, Rgba::GRAY, none);
            }
        }
        let list_end = if show_legend { legend_top - 1 } else { side.bottom() - 11 };
        if seen.is_empty() {
            s.print(pt(x, y), "Nothing in sight.", Rgba::DARK_GRAY.scale(1.6), none);
            y += 1;
        }
        for m in seen {
            if y > list_end {
                break;
            }
            let st = stats(m.kind);
            s.put(pt(x, y), st.glyph, st.color, none);
            s.print(pt(x + 2, y), st.name, Rgba::LIGHT_GRAY, none);
            let len = w - 10;
            let full = ((m.hp as f32 / st.hp as f32) * len as f32).ceil() as i32;
            for i in 0..len {
                let c = if i < full { st.color.scale(0.85) } else { rgb(50, 50, 50) };
                s.put(pt(x + 10 + i, y), '━', c, none);
            }
            y += 1;
        }

        // Look and help, anchored to the bottom of the sidebar.
        let mut y = side.bottom() - 10;
        s.hline(side.left(), side.right(), y, BoxStyle::Light, rgb(110, 170, 200), none);
        y += 1;
        let look = self.hover.map(|h| self.describe(h)).unwrap_or_else(|| "Hover the map to look.".into());
        s.print_wrapped(Rect::new(x, y, w, 2), &look, Rgba::LIGHT_GRAY, none);
        y += 2;
        s.hline(side.left(), side.right(), y, BoxStyle::Light, rgb(110, 170, 200), none);
        y += 1;
        let help = [
            "[#fff]wasd hjkl ←↑→↓[/] move",
            "[#fff].[/] wait  [#fff]>[/] descend",
            "[#fff]click[/] travel",
            "[#fff]wheel [ ][/] map zoom",
            "[#fff]ctrl+wheel[/] font zoom",
            "[#fff]F2[/] crt  [#fff]q[/] quit",
        ];
        for line in help {
            if y >= side.bottom() {
                break;
            }
            s.print_markup(pt(x, y), line, Rgba::GRAY, none);
            y += 1;
        }

        self.log.draw(s, log_rect, Rgba::LIGHT_GRAY);

        if self.dead {
            let r = Rect::new(view.x + view.w / 2 - 17, view.y + view.h / 2 - 3, 34, 7);
            s.tint_bg(view, rgb(0, 0, 0).with_alpha(120));
            s.fill(r, Cell::new(' ', Rgba::WHITE, rgb(30, 8, 8)));
            s.frame(r, BoxStyle::Heavy, rgb(200, 60, 60), none);
            s.print_centered(Rect::new(r.x, r.y + 2, r.w, 1), "You died.", rgb(255, 120, 120), none);
            let line = format!("Depth {} · {} gold · {} kills", self.depth, self.gold, self.kills);
            s.print_centered(Rect::new(r.x, r.y + 3, r.w, 1), &line, Rgba::LIGHT_GRAY, none);
            s.print_centered(Rect::new(r.x, r.y + 4, r.w, 1), "r: try again   q: quit", Rgba::GRAY, none);
        }
    }
}

fn zoom_label(z: f32) -> String {
    if z >= 1.0 { format!("{}×", z.round()) } else { format!("1/{}", (1.0 / z).round()) }
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let seed = std::env::var("AE_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or_else(Rng::time_seed);
    let config =
        Config { title: "a.engine · rogue".into(), cols: 100, rows: 38, fit_window: true, ..Default::default() };
    aengine::run(config, Rogue::new(seed))
}
