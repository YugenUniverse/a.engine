//! A grid game in the ECS (M6): a cave crawl where the map, the player,
//! rats, goblins, braziers and gold are entities in a `Sim`, the rules run
//! in the `turn` schedule, and the M2 toolkit (field of view, colored
//! light, Dijkstra chasing, particles, the 2D camera) works on them.
//!
//! The same world has three views (`v`): the grid (a terminal look), 2.5D
//! (a fixed 3/4 view from above, as in classic action RPGs: walls with tops
//! and faces, an animated hero who walks from cell to cell and faces where
//! it goes, walls between you and the camera lowered so they never hide
//! you; `z` / `x` turn it by quarters, and the arrows follow), and free 3D.
//! Every entity with a grid position also stands in a `GridSpace`, so
//! walls, creatures and lights take their place in 3D, and the 3D views
//! show only what the player has seen.
//!
//!     cargo run --release --example crypt
//!
//! Move: arrows · WASD · hjkl (bump to attack) · `.` / space: wait ·
//! wheel / `[` `]`: zoom · z / x: turn the 2.5D view · drag: turn the free
//! 3D view · v: 2D / grid / 2.5D / 3D · n: a new
//! cave · r: restart after death · q: quit. In a terminal (`--term`) it's
//! the grid view only.

use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

use aengine::asset::{Held, Humanoid, Model, Play, Quadruped};
use aengine::fx::ParticleSpec;
use aengine::gpu3d::{EmitShape, GlyphSprite, Gpu3D, GpuModel, ParticleEmitter, SpriteBatch, SpriteStyle};
use aengine::prelude::*;
use aengine::raster::ascii::Style;
use aengine::raster::glam::{Quat, Vec3};
use aengine::raster::{Fog, GlyphMapping, GlyphSetId, Light, Material, Mesh, Orbit, Projection, SurfaceGlyphs};
use aengine::rogue::mapgen;
use aengine::rogue::{DijkstraMap, Moves};
use aengine::world::prelude::{
    Animator, Clip, Commands, GridArt, GridSlide, GridSprite, Has, IntoScheduleConfigs, ModelDraw, SpriteEvent,
    SpriteSheet, TileSpot, Time, art, art_bg, draw_grid_art,
};
use aengine::world::prelude::{
    BlocksMove, ChildOf, Component, Entity, GridGlyph, GridIndex, GridLight, GridLighting, GridMap, GridParticles,
    GridPos, GridSpace, GridStyle, Hidden, LightSource, MeshDraw, ParticleSource, Query, Res, ResMut, Resource, Sim,
    Tile, Transform, Viewer, With, Without, World, bevy_ecs, draw_grid, draw_world, passable,
};

const MAP_W: i32 = 72;
const MAP_H: i32 = 44;
const SIDEBAR_W: i32 = 24;
const LOG_H: i32 = 5;

// ----- the map -----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ground {
    Wall,
    Floor,
    /// Shallow water: walkable, slow to wade (monsters avoid it).
    Water,
}

impl Tile for Ground {
    fn opaque(&self) -> bool {
        *self == Ground::Wall
    }
    fn walkable(&self) -> bool {
        *self != Ground::Wall
    }
    fn look(&self) -> Cell {
        match self {
            Ground::Wall => Cell::new('#', rgb(150, 130, 105), rgb(52, 44, 38)),
            Ground::Floor => Cell::new('.', rgb(120, 110, 95), rgb(22, 19, 17)),
            Ground::Water => Cell::new('~', rgb(90, 150, 210), rgb(14, 30, 52)),
        }
    }
    fn interest(&self) -> i32 {
        match self {
            Ground::Wall => 0,
            Ground::Floor => 1,
            Ground::Water => 2,
        }
    }
}

// ----- what lives on it --------------------------------------------------------------

#[derive(Component)]
struct Player;

#[derive(Component, Clone, Copy)]
struct Health {
    hp: i32,
    max: i32,
}

#[derive(Component, Clone, Copy)]
struct Monster {
    name: &'static str,
    attack: i32,
    awake: bool,
}

#[derive(Component)]
struct Gold(i32);

#[derive(Component)]
struct Brazier;

/// A map tile drawn in 3D (walls and floor), shown once the player has
/// seen it.
#[derive(Component)]
struct Unseen;

/// A wall in 3D (lowered in 2.5D when it stands between the camera and
/// the hero).
#[derive(Component)]
struct Wall;

const WALL_HEIGHT: f32 = 1.6;

/// An animated figure under a grid entity: walks while its entity glides
/// to a new cell, stands otherwise, and turns to face where it goes.
#[derive(Component)]
struct Body {
    walking: bool,
    /// The clip it moves with: a walk, or a run for a scurrying rat.
    gait: usize,
    yaw: f32,
    /// Lift that stands the model's feet on the floor.
    lift: f32,
    /// Playing its attack (started when its sprite's attack starts).
    striking: bool,
}

use aengine::asset::humanoid::clips::{ATTACK, IDLE, RUN, WALK};

/// Pose the figures: walk or stand, face the way they move.
fn pose_bodies(
    time: Res<Time>,
    space: Option<Res<GridSpace>>,
    roots: Query<(&GridPos, &Transform, Option<&GridSprite>), Without<Body>>,
    mut bodies: Query<(&ChildOf, &mut Transform, &mut Animator, &mut Body, &ModelDraw)>,
) {
    let Some(space) = space else { return };
    let k = 1.0 - (-time.real_delta() * 14.0).exp();
    for (parent, mut t, mut anim, mut body, draw) in &mut bodies {
        let Ok((cell, root, sprite)) = roots.get(parent.parent()) else { continue };
        let off = space.center(cell.0, root.translation.y) - root.translation;
        let walking = off.length() > 0.06;
        // Its sprite's attack, if one just started: strike that way too
        // (on a layer over the legs, so it can strike while stepping).
        let strike = sprite.and_then(|s| s.playing_once()).filter(|(clip, _, _)| *clip == "attack");
        let mut want = walking.then(|| off.x.atan2(off.z));
        if let Some((_, _, aim)) = strike {
            if !body.striking {
                body.striking = true;
                anim.player.play(&draw.model, 1, ATTACK, Play { fade: 0.05, once: true, ..Play::default() });
            }
            if let Some(d) = aim {
                want = Some((d.x as f32).atan2(d.y as f32));
            }
        } else {
            body.striking = false;
        }
        if let Some(want) = want {
            let mut d = want - body.yaw;
            d = (d + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            body.yaw += d * k;
        }
        if walking != body.walking {
            body.walking = walking;
            let clip = if walking { body.gait } else { IDLE };
            anim.player.play(&draw.model, 0, clip, Play { fade: 0.15, ..Play::default() });
            anim.speed = if walking && body.gait == WALK { 1.6 } else { 1.0 };
        }
        let (yaw, lift) = (body.yaw, body.lift);
        let rotation = Quat::from_rotation_y(yaw);
        if t.rotation != rotation {
            t.rotation = rotation;
        }
        if t.translation.y != lift {
            t.translation.y = lift;
        }
    }
}

/// What the player does this turn.
#[derive(Resource, Default)]
struct Intent(Option<Point>);

#[derive(Resource)]
struct Log(MessageLog);

/// What happened this turn, for the sound (`sound::CryptSound` plays it).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Heard {
    Step {
        at: Point,
        water: bool,
    },
    Hit {
        at: Point,
        dead: bool,
        rat: bool,
    },
    Bite {
        at: Point,
        rat: bool,
    },
    Gold {
        at: Point,
    },
    Died,
    /// A sprite's animation event: a goblin's footfall, its club swung.
    Patter {
        at: Point,
    },
    Swing {
        at: Point,
    },
}

#[derive(Resource, Default)]
struct HeardThisTurn(Vec<Heard>);

/// The sprites' animation events, as heard (in real time, between turns).
fn hear_sprites(
    mut events: aengine::world::bevy_ecs::prelude::MessageReader<SpriteEvent>,
    mut heard: ResMut<HeardThisTurn>,
) {
    for e in events.read() {
        match e.name.as_str() {
            "step" => heard.0.push(Heard::Patter { at: e.at }),
            "swing" => heard.0.push(Heard::Swing { at: e.at }),
            _ => {}
        }
    }
}

#[derive(Resource, Default)]
struct Score {
    gold: i32,
    kills: i32,
    turns: u32,
}

// ----- the rules (the turn schedule) -------------------------------------------------

type Others = (With<Monster>, Without<Player>);

/// Step, or attack what's in the way, or pick up gold.
#[allow(clippy::too_many_arguments)] // a system: each argument is a query or resource
fn player_acts(
    mut commands: Commands,
    intent: Res<Intent>,
    map: Res<GridMap<Ground>>,
    index: Res<GridIndex>,
    mut log: ResMut<Log>,
    mut score: ResMut<Score>,
    mut parts: ResMut<GridParticles>,
    mut me: Query<(&mut GridPos, Option<&mut GridSprite>), With<Player>>,
    mut monsters: Query<(&mut Health, &mut Monster), Others>,
    gold: Query<&Gold>,
    mut heard: ResMut<HeardThisTurn>,
) {
    let Ok((mut pos, sprite)) = me.single_mut() else { return };
    score.turns += 1;
    let Some(d) = intent.0 else { return };
    let to = pos.0 + d;
    let mut sprite = sprite;
    let foe = index.at(to).iter().copied().find(|&e| monsters.contains(e));
    if let Some(e) = foe
        && let Ok((mut h, mut m)) = monsters.get_mut(e)
    {
        let dmg = 2;
        h.hp -= dmg;
        if let Some(sp) = &mut sprite {
            sp.play_toward("attack", d);
        }
        m.awake = true;
        parts.burst(to, 6, &ParticleSpec::blood());
        heard.0.push(Heard::Hit { at: to, dead: h.hp <= 0, rat: m.name == "rat" });
        if h.hp <= 0 {
            log.0.push(format!("You slay the [#f88]{}[/].", m.name));
            commands.entity(e).despawn();
            score.kills += 1;
        } else {
            log.0.push(format!("You hit the [#f88]{}[/].", m.name));
        }
        return;
    }
    if !passable(&map, &index, to) {
        return;
    }
    pos.0 = to;
    heard.0.push(Heard::Step { at: to, water: map.get(to) == Some(Ground::Water) });
    for &e in index.at(to) {
        if let Ok(g) = gold.get(e) {
            heard.0.push(Heard::Gold { at: to });
            score.gold += g.0;
            log.0.push(format!("You pick up [#fd5]{} gold[/].", g.0));
            parts.burst(to, 8, &ParticleSpec::sparks(rgb(255, 210, 80)));
            commands.entity(e).despawn();
        }
    }
}

/// Monsters that see the player wake, then chase it down a Dijkstra map
/// (around each other and the water) and bite when next to it.
fn monsters_act(
    map: Res<GridMap<Ground>>,
    index: Res<GridIndex>,
    mut log: ResMut<Log>,
    mut parts: ResMut<GridParticles>,
    mut player: Query<(&GridPos, &Viewer, &mut Health), With<Player>>,
    mut monsters: Query<(&mut GridPos, &mut Monster, Option<&mut GridSprite>), Others>,
    mut heard: ResMut<HeardThisTurn>,
) {
    let Ok((me, eye, mut hp)) = player.single_mut() else { return };
    if hp.hp <= 0 {
        return;
    }
    let me = me.0;
    let cost = |p: Point| match map.get(p) {
        Some(Ground::Floor) => Some(1.0),
        Some(Ground::Water) => Some(3.0),
        _ => None,
    };
    let chase = DijkstraMap::new(map.size(), &[me], Moves::Four, cost);
    // Cells taken this turn (the index catches up after the turn).
    let mut taken: Vec<Point> = Vec::new();
    for (mut pos, mut m, sprite) in &mut monsters {
        // Field of view is symmetric: it sees me when I see it.
        if eye.sees(pos.0) {
            m.awake = true;
        }
        if !m.awake {
            continue;
        }
        if pos.0.manhattan(me) == 1 {
            hp.hp -= m.attack;
            if let Some(mut sp) = sprite {
                sp.play_toward("attack", me - pos.0);
            }
            parts.burst(me, 4, &ParticleSpec::blood());
            heard.0.push(Heard::Bite { at: pos.0, rat: m.name == "rat" });
            log.0.push(format!("The [#f88]{}[/] bites you.", m.name));
            if hp.hp <= 0 {
                heard.0.push(Heard::Died);
                log.0.push("[#f44]You die.[/] Press [#fff]r[/] to try again.");
                return;
            }
            continue;
        }
        let free = |p: Point| p != me && passable(&map, &index, p) && !taken.contains(&p);
        if let Some(next) = chase.downhill(pos.0, free) {
            taken.retain(|p| *p != pos.0);
            pos.0 = next;
            taken.push(next);
        }
    }
}

// ----- the level ---------------------------------------------------------------------

/// A new cave: the map, the player (kept across caves), creatures, braziers,
/// gold.
fn new_cave(world: &mut World, seed: u64) {
    let sheets = world.resource::<Sheets>().clone();
    let mut rng = Rng::new(seed);
    let floor = mapgen::cave(MAP_W, MAP_H, &mut rng, 0.45, 4);
    let tiles = Array2D::from_fn(MAP_W, MAP_H, |p| {
        if !floor[p] {
            Ground::Wall
        } else if aengine::fx::noise::noise2(p.x as f32 / 6.0, p.y as f32 / 6.0, seed as u32) > 0.45 {
            Ground::Water
        } else {
            Ground::Floor
        }
    });
    // Everything but the player goes.
    let old: Vec<Entity> = world.query_filtered::<Entity, (With<GridPos>, Without<Player>)>().iter(world).collect();
    for e in old {
        world.despawn(e);
    }
    let open: Vec<Point> = tiles.iter().filter(|(_, t)| **t == Ground::Floor).map(|(p, _)| p).collect();
    let spot = |rng: &mut Rng| open[rng.range(0, open.len() as i32 - 1) as usize];
    let start = spot(&mut rng);

    let player = world.query_filtered::<Entity, With<Player>>().iter(world).next();
    match player {
        Some(p) => {
            // A fresh slide: it appears there, it doesn't walk across.
            world.entity_mut(p).insert((GridPos(start), GridSlide::default()));
            world.get_mut::<Viewer>(p).unwrap().forget();
        }
        None => {
            world.spawn((
                Player,
                GridPos(start),
                GridGlyph::new('@', rgb(255, 245, 220)).z(10),
                Viewer::new(10),
                GridLight::new(rgb(255, 205, 150), 9.0).intensity(1.3).flicker(0.07),
                Health { hp: 20, max: 20 },
                BlocksMove,
                GridSprite::new(sheets.hero.clone()),
                GridSlide::default(),
            ));
        }
    }
    let mut used = vec![start];
    let mut place = |rng: &mut Rng, away: i32| loop {
        let p = spot(rng);
        if !used.contains(&p) && p.chebyshev(start) >= away {
            used.push(p);
            return p;
        }
    };
    for i in 0..16 {
        let goblin = i % 3 == 0;
        let (name, glyph, color, hp, attack) =
            if goblin { ("goblin", 'g', rgb(120, 220, 90), 6, 2) } else { ("rat", 'r', rgb(200, 140, 90), 3, 1) };
        let sheet = if goblin { sheets.goblin.clone() } else { sheets.rat.clone() };
        world.spawn((
            GridPos(place(&mut rng, 8)),
            GridGlyph::new(glyph, color).z(5),
            Monster { name, attack, awake: false },
            Health { hp, max: hp },
            BlocksMove,
            GridSprite::new(sheet),
            GridSlide::default(),
        ));
    }
    for _ in 0..9 {
        world.spawn((
            GridPos(place(&mut rng, 3)),
            GridGlyph::new('Ω', rgb(255, 170, 60)).bg(rgb(60, 25, 5)).z(3),
            GridLight::new(rgb(255, 130, 45), 7.0).intensity(1.3).flicker(0.15),
            Brazier,
            BlocksMove,
            GridSprite::new(sheets.brazier.clone()),
        ));
    }
    for _ in 0..14 {
        let amount = rng.range(3, 20);
        world.spawn((GridPos(place(&mut rng, 2)), GridGlyph::new('$', rgb(255, 215, 70)).z(1), Gold(amount)));
    }
    world.insert_resource(GridMap::new(tiles));
    world.resource_mut::<Log>().0.push("You enter a dripping cave.");
}

// ----- the 2D art --------------------------------------------------------------------

/// Cells per tile in the 2D art view: 6 × 3 is about square in most
/// fonts (cells are twice as tall as wide).
const TILE: Point = Point { x: 6, y: 3 };

/// Paint one tile: walls show a brick face where open ground lies below
/// them and their top elsewhere (rimmed where they meet the open), floors
/// have pebbles and a shadow under walls, water ripples.
fn paint_tile(g: &mut Grid, t: &TileSpot<Ground>) {
    let open = |d: Point| t.at(d).is_some_and(|n| n != Ground::Wall);
    let vary = |c: Rgba, h: u32, k: f32| c.scale(1.0 - k + (h % 1000) as f32 / 1000.0 * 2.0 * k);
    // Wall tops cool and dark, so walls read apart from the warm floor.
    let top = rgb(30, 31, 38);
    let rim = rgb(140, 128, 115);
    match t.tile {
        Ground::Floor | Ground::Water => {
            let water = t.tile == Ground::Water;
            for c in g.rect().points() {
                let h = t.cell_hash(c);
                let (glyph, fg, mut bg) = if water {
                    // Ripples drifting east.
                    let gx = t.pos.x * TILE.x + c.x - (t.time * 3.0) as i32 + c.y * 3 + t.pos.y * 2;
                    let glyph = [' ', '~', ' ', ' ', '≈', ' ', '~', ' '][gx.rem_euclid(8) as usize];
                    (glyph, rgb(90, 150, 210), vary(rgb(16, 36, 62), h, 0.15))
                } else {
                    let glyph = match h % 23 {
                        0 => ',',
                        1 => '.',
                        2 => '\'',
                        3 => '`',
                        4 => '·',
                        _ => ' ',
                    };
                    (glyph, rgb(110, 98, 82), vary(rgb(36, 31, 27), h, 0.12))
                };
                // Under a wall face: its shadow on the ground.
                if c.y == 0 && t.at(pt(0, -1)) == Some(Ground::Wall) {
                    bg = bg.scale(0.55);
                }
                g.put(c, glyph, fg, bg);
            }
        }
        Ground::Wall => {
            let face = open(pt(0, 1));
            for c in g.rect().points() {
                let h = t.cell_hash(c);
                // The top surface: the whole tile, or its first row over a face.
                if !face || c.y == 0 {
                    let speck = if h.is_multiple_of(9) {
                        ':'
                    } else if h.is_multiple_of(13) {
                        '.'
                    } else {
                        ' '
                    };
                    g.put(c, speck, top.scale(2.2), vary(top, h, 0.08));
                    continue;
                }
                // Bricks: mortar lines along the bottom of each row, joints
                // staggered row by row, some bricks lighter.
                let gx = t.pos.x * TILE.x + c.x;
                let row = t.pos.y * 2 + c.y;
                let joint = (gx + if row % 2 == 0 { 0 } else { 2 }).rem_euclid(4) == 0;
                let brick = hash3(gx.div_euclid(4), row, 7);
                let base = rgb(104, 70, 50).scale(0.8 + (brick % 5) as f32 * 0.08);
                let base = if c.y == TILE.y - 1 { base.scale(0.8) } else { base };
                g.put(c, if joint { '|' } else { '_' }, rgb(58, 38, 28), base);
            }
            // Rims where the top meets open ground.
            let last = TILE.x - 1;
            for c in g.rect().points() {
                let on_top = !face || c.y == 0;
                if !on_top {
                    continue;
                }
                let bg = g.get(c).map_or(top, |x| x.bg);
                if c.y == 0 && open(pt(0, -1)) {
                    g.put(c, '▔', rim, bg);
                } else if c.x == 0 && open(pt(-1, 0)) {
                    g.put(c, '▏', rim, bg);
                } else if c.x == last && open(pt(1, 0)) {
                    g.put(c, '▕', rim, bg);
                }
            }
        }
    }
}

fn hash3(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ seed;
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^ (h >> 15)
}

/// The creatures' sprite sheets, drawn facing right.
#[derive(Resource, Clone)]
struct Sheets {
    hero: Arc<SpriteSheet>,
    goblin: Arc<SpriteSheet>,
    rat: Arc<SpriteSheet>,
    brazier: Arc<SpriteSheet>,
}

impl Sheets {
    fn new() -> Self {
        // Hero: h hair, s skin, e eyes, b tunic, t trousers, w steel, k hilt.
        let hero_pal = [
            ('s', rgb(230, 185, 150)),
            ('h', rgb(120, 70, 35)),
            ('e', rgb(30, 30, 40)),
            ('b', rgb(70, 110, 200)),
            ('t', rgb(130, 95, 60)),
            ('w', rgb(210, 220, 235)),
            ('k', rgb(150, 110, 50)),
            ('l', rgb(90, 60, 35)),
        ];
        // Rows of glyphs, their colors, and solid backgrounds (the face,
        // the tunic) so the figure reads as a body, not line art.
        let hero = |rows: [&str; 4], keys: [&str; 4], bg: [&str; 4]| art_bg(&rows, &keys, &bg, &hero_pal);
        const HEAD: [&str; 2] = ["  ▄▄▄ ╷", "    •│"];
        const HEAD_K: [&str; 2] = ["  hhh w", "    ew"];
        const HEAD_BG: [&str; 2] = ["       ", "  sss  "];
        let pose = |arms: &str, arms_k: &str, legs: &str, legs_k: &str| {
            hero(
                [HEAD[0], HEAD[1], arms, legs],
                [HEAD_K[0], HEAD_K[1], arms_k, legs_k],
                [HEAD_BG[0], HEAD_BG[1], "  bbb  ", "       "],
            )
        };
        let idle = Clip::new(
            vec![pose(" ▐ ▾ ▌┼", " s b sk", "  ▌ ▐  ", "  t t  "), pose(" ▐ ▾ ▌┼", " s b sk", "  ▌ ▐  ", "  t t  ")],
            1.5,
            pt(3, 3),
        );
        let walk = Clip::new(
            vec![
                pose(" ▐ ▾ ▌┼", " s b sk", " ╱   ╲ ", " t   t "),
                pose(" ▐ ▾ ▌┼", " s b sk", "  ▌▐   ", "  tt   "),
                pose(" ▐ ▾ ▌┼", " s b sk", "  ╲ ╱  ", "  t t  "),
                pose(" ▐ ▾ ▌┼", " s b sk", "   ▌▐  ", "   tt  "),
            ],
            9.0,
            pt(3, 3),
        );
        let attack = Clip::new(
            vec![
                hero(
                    ["  ▄▄▄  ╱", "    •╱ ", " ▐ ▾ ▌  ", "  ▌ ▐  "],
                    ["  hhh  w", "    ew ", " s b s  ", "  t t  "],
                    ["        ", "  sss   ", "  bbb   ", "       "],
                ),
                hero(
                    ["  ▄▄▄   ", "    •   ", " ▐ ▾ ━━━", "  ▌  ╲ "],
                    ["  hhh   ", "    e   ", " s b www", "  t  t "],
                    ["        ", "  sss   ", "  bbbk  ", "       "],
                ),
                hero(
                    ["  ▄▄▄   ", "    •   ", " ▐ ▾ ━━━", "  ▌  ╲ "],
                    ["  hhh   ", "    e   ", " s b www", "  t  t "],
                    ["        ", "  sss   ", "  bbbk  ", "       "],
                ),
            ],
            9.0,
            pt(3, 3),
        );
        let hero = SpriteSheet::new().with("idle", idle).with("walk", walk).with("attack", attack);

        // Goblin: drawn in ae_paint (`assets/art/goblin.aeg`: a body and a
        // club layer, tags idle / walk / attack, "step" and "swing" events
        // the sound hears).
        let goblin = art_file("goblin", pt(2, 2));

        // Rat: f fur, e eye, p pink tail.
        let rat_pal = [('f', rgb(150, 115, 90)), ('e', rgb(255, 80, 60)), ('p', rgb(220, 150, 150))];
        let rat = |rows: [&str; 2], keys: [&str; 2]| art(&rows, &keys, &rat_pal);
        let rat_idle = Clip::new(vec![rat(["  ▄▄▖•", "~▀▀▀▘ "], ["  fffe", "pffff "])], 1.0, pt(3, 1));
        let rat_walk = Clip::new(
            vec![rat(["  ▄▄▖•", "~▀▀▀▘ "], ["  fffe", "pffff "]), rat(["  ▄▄▖•", "‿▀▀▀▝ "], ["  fffe", "pffff "])],
            10.0,
            pt(3, 1),
        );
        let rat_attack = Clip::new(vec![rat(["   ▄▄▖•", " ~▀▀▀▘<"], ["   fffe", " pffffe"])], 4.0, pt(3, 1));
        let rat = SpriteSheet::new().with("idle", rat_idle).with("walk", rat_walk).with("attack", rat_attack);

        // Brazier: f flame shades, i iron.
        let fire_pal =
            [('i', rgb(90, 80, 75)), ('y', rgb(255, 230, 120)), ('o', rgb(255, 150, 40)), ('r', rgb(220, 70, 20))];
        let fire = |top: &str, keys: &str| art(&[top, "▜▓▓▛", " ▐▌ "], &[keys, "iiii", " ii "], &fire_pal);
        let brazier = SpriteSheet::new().with(
            "idle",
            Clip::new(
                vec![fire(" ▲▴ ", " yo "), fire(" ▴▲ ", " oy "), fire("▴▲▲ ", "ryo "), fire(" ▲▲▴", " oyr")],
                7.0,
                pt(2, 2),
            ),
        );
        Self { hero: Arc::new(hero), goblin: Arc::new(goblin), rat: Arc::new(rat), brazier: Arc::new(brazier) }
    }
}

impl Crypt {
    /// Redraws the goblins when their art file changes on disk.
    fn watch_art(&mut self) {
        use aengine::asset::{AssetEventKind, Assets};
        let (assets, art) = self.art_watch.get_or_insert_with(|| {
            let mut assets = Assets::new(&self.art_root).hot_reload(true);
            let art = assets.load("art/goblin.aeg");
            (assets, art)
        });
        for ev in assets.update() {
            match ev.kind {
                AssetEventKind::Reloaded if ev.is(*art) => {
                    let Some(doc) = assets.get(*art) else { continue };
                    let sheet = Arc::new(SpriteSheet::from_animation(&doc.animation(), pt(2, 2)));
                    let w = &mut self.sim.world;
                    let old = std::mem::replace(&mut w.resource_mut::<Sheets>().goblin, sheet.clone());
                    for mut sprite in w.query::<&mut GridSprite>().iter_mut(w) {
                        if Arc::ptr_eq(&sprite.sheet, &old) {
                            sprite.sheet = sheet.clone();
                        }
                    }
                    self.note = Some("goblin.aeg changed: the goblins are redrawn".into());
                }
                AssetEventKind::Failed(e) => self.note = Some(e),
                _ => {}
            }
        }
    }
}

/// A sprite sheet from an `.aeg` in `assets/art`: a clip per tag, each
/// frame its own time, its events sent as `SpriteEvent`s.
fn art_file(name: &str, anchor: Point) -> SpriteSheet {
    let path = aengine::asset_path!(format!("art/{name}.aeg"));
    let doc = aengine::io::load(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    SpriteSheet::from_animation(&doc.animation(), anchor)
}

// ----- the 3D look -------------------------------------------------------------------

/// Meshes and materials for seeing the grid world in 3D.
struct Look3D {
    r: Gpu3D,
    cube: aengine::gpu3d::MeshId,
    tile: aengine::gpu3d::MeshId,
    stone: Material,
    /// Rough capstones on the walls' tops (bricks seen from above read
    /// as a floor).
    cap: Material,
    water: Material,
    /// Fine letters on the creatures.
    body_letters: SurfaceGlyphs,
    orbit: Orbit,
    /// Changing view (2.5D and free) or turning the 2.5D view, the camera
    /// eases from the last one drawn (and when) instead of cutting.
    blend: aengine::raster::CameraBlend,
    drawn: Option<(aengine::raster::Camera3D, f32)>,
    hero: Figure,
    goblin: Figure,
    rat: Figure,
    /// The brazier's bowl on three legs, and its coals.
    bowl: aengine::gpu3d::MeshId,
    coin: aengine::gpu3d::MeshId,
    flames: GlyphSetId,
    /// Solids as letters (the converter's style).
    style: Style,
    /// Strokes of rubble and moss on the seen floor.
    cover: SpriteStyle,
    /// White specks among them (spores, dust): `* + o .`.
    specks: SpriteStyle,
    perspective: Projection,
    /// The floor cover on the GPU, per chunk of `MOSS_CHUNK` tiles: the
    /// seen floor tiles it was built for, the strokes and the specks.
    moss: std::collections::HashMap<Point, (u32, SpriteBatch, SpriteBatch)>,
}

/// An animated model ready to copy onto creatures.
struct Figure {
    gpu: GpuModel,
    model: Arc<Model>,
    /// Feet height in the model (stand it on the floor by minus this).
    ground: f32,
    scale: f32,
    gait: usize,
}

impl Figure {
    /// `model` scaled by `scale`, moving with clip `gait`.
    fn new(r: &mut Gpu3D, model: Model, scale: f32, gait: usize) -> Self {
        let ground = model.stride(gait).ground;
        let gpu = r.upload_model(&model);
        Self { gpu, model: Arc::new(model), ground, scale, gait }
    }
}

/// Which figure a creature gets.
#[derive(Clone, Copy)]
enum Kind {
    Hero,
    Goblin,
    Rat,
}

/// A brazier: an iron bowl on three splayed legs, a rim, coals inside.
fn brazier_mesh() -> Mesh {
    let iron = Vec3::new(0.22, 0.2, 0.2);
    let paint = |mut m: Mesh, c: Vec3| {
        m.vertices.iter_mut().for_each(|v| v.color = c);
        m
    };
    use aengine::raster::glam::{Mat4, Vec2};
    let mut bowl = Mesh::lathe(
        &[Vec2::new(0.0, 0.5), Vec2::new(0.1, 0.52), Vec2::new(0.2, 0.6), Vec2::new(0.26, 0.72), Vec2::new(0.24, 0.73)],
        20,
    );
    bowl = paint(bowl, iron);
    let mut rim = Mesh::torus(0.25, 0.025, 20, 6);
    rim.transform(Mat4::from_translation(Vec3::Y * 0.725));
    bowl.merge(&paint(rim, iron * 1.3));
    // Coals: a glowing mound filling the bowl.
    let mut coals = Mesh::sphere(0.22, 12, 6);
    coals.transform(Mat4::from_translation(Vec3::Y * 0.68) * Mat4::from_scale(Vec3::new(1.0, 0.25, 1.0)));
    bowl.merge(&paint(coals, Vec3::new(1.0, 0.42, 0.1)));
    for i in 0..3 {
        let a = i as f32 * std::f32::consts::TAU / 3.0;
        let mut leg = Mesh::cylinder(0.025, 0.62, 6);
        leg.transform(
            Mat4::from_translation(Vec3::new(0.16 * a.cos(), 0.3, 0.16 * a.sin()))
                * Mat4::from_quat(Quat::from_rotation_arc(
                    Vec3::Y,
                    Vec3::new(0.25 * a.cos(), 1.0, 0.25 * a.sin()).normalize(),
                )),
        );
        bowl.merge(&paint(leg, iron));
        let mut foot = Mesh::sphere(0.04, 6, 4);
        foot.transform(Mat4::from_translation(Vec3::new(0.23 * a.cos(), 0.02, 0.23 * a.sin())));
        bowl.merge(&paint(foot, iron));
    }
    bowl
}

impl Look3D {
    fn new(mut r: Gpu3D) -> Result<Self, String> {
        // Solids become letters (the converter picks them by shape and
        // light): textures give them the grain that varies the letters.
        let textured = |r: &mut Gpu3D, t: &aengine::raster::Texture, color: Vec3, uv: (f32, f32)| Material {
            texture: Some(r.add_texture(t)),
            uv_scale: aengine::raster::glam::Vec2::new(uv.0, uv.1),
            specular: 0.05,
            ..Material::color(color)
        };
        use aengine::raster::texgen;
        // Textures by world position, a tile 3 m across: the bricks run on
        // from block to block instead of each cell repeating one tile.
        let stone = Material {
            world_uv: true,
            ..textured(&mut r, &texgen::bricks(256, 12, 3), Vec3::new(0.62, 0.64, 0.74), (1.0 / 3.0, 1.0 / 3.0))
        };
        let cap = Material {
            world_uv: true,
            ..textured(&mut r, &texgen::rock(128, 13), Vec3::new(0.5, 0.52, 0.6), (0.7, 0.7))
        };
        let water = Material {
            world_uv: true,
            ..textured(&mut r, &texgen::rock(128, 6), Vec3::new(0.12, 0.3, 0.55), (1.0 / 3.0, 1.0 / 3.0))
        };
        // Creatures in fine letters (as the reference's characters and
        // spider): rows of small glyphs whose color carries the shading.
        let body_letters = SurfaceGlyphs {
            gain: 3.0,
            ..SurfaceGlyphs::new(r.add_glyph_set_weighted("-=+icoaesxzwmgb8&%@#", 0.8)?, 0.04)
                .mapping(GlyphMapping::Object)
                .jitter(0.0)
                .colors(Vec3::splat(3.2), Vec3::ZERO)
        };
        Ok(Self {
            body_letters,
            cap,
            cube: r.upload(&Mesh::cube(1.0)),
            tile: r.upload(&Mesh::plane(1.0, 1)),
            stone,
            water,
            orbit: Orbit { distance: 13.0, yaw: 0.3, pitch: -0.95, ..Orbit::default() },
            blend: aengine::raster::CameraBlend::new(0.5),
            drawn: None,
            hero: Figure::new(
                &mut r,
                Humanoid {
                    shirt: Vec3::new(0.25, 0.4, 0.7),
                    robe: None,
                    trousers: Vec3::new(0.45, 0.32, 0.2),
                    hair: Some(Vec3::new(0.35, 0.22, 0.12)),
                    held: Some(Held::Sword { blade: Vec3::new(0.85, 0.88, 0.95), hilt: Vec3::new(0.6, 0.45, 0.15) }),
                    ..Humanoid::default()
                }
                .build(),
                1.05 / 1.7,
                WALK,
            ),
            goblin: Figure::new(&mut r, Humanoid::goblin().build(), 0.75, WALK),
            // A big cave rat: half a metre from rump to nose.
            rat: Figure::new(&mut r, Quadruped::rat().build(), 0.5 / 0.3, RUN),
            bowl: r.upload(&brazier_mesh()),
            coin: r.upload(&Mesh::cylinder(1.0, 1.0, 12)),
            flames: r.add_glyph_set_ordered("*'.^,", 1.2)?,
            style: Style { exposure: 0.5, auto_exposure: Some(Default::default()), ..Style::letters() },
            // Rubble and moss on the floor: free strokes between the cells.
            // Blades by lean (left, upright, right), eroded into hairlines
            // (a negative weight).
            cover: SpriteStyle::grass(r.add_glyph_set_ordered("\\|/", -1.5)?, 3),
            specks: SpriteStyle::glow(r.add_glyph_set_ordered("*+o.", 0.6)?),
            perspective: r.camera.projection,
            moss: Default::default(),
            r,
        })
    }

    /// Give every grid entity a body in 3D (they keep their glyphs): map
    /// tiles, creatures, braziers, gold. Run after each new cave.
    fn dress(&mut self, world: &mut World) {
        for (_, (_, strokes, dots)) in self.moss.drain() {
            self.r.free_sprites(strokes);
            self.r.free_sprites(dots);
        }
        // The map: walls next to open ground, and the ground, as entities
        // with a grid position like everything else.
        let map = world.resource::<GridMap<Ground>>().clone();
        for (p, &tile) in map.tiles.iter() {
            let open_near = [pt(1, 0), pt(-1, 0), pt(0, 1), pt(0, -1), pt(1, 1), pt(-1, -1), pt(1, -1), pt(-1, 1)]
                .iter()
                .any(|d| map.get(p + *d).is_some_and(|n| n != Ground::Wall));
            let (mesh, mat, t) = match tile {
                Ground::Wall if open_near => (
                    self.cube,
                    self.stone,
                    Transform::from_xyz(0.0, WALL_HEIGHT / 2.0, 0.0).with_scale(Vec3::new(1.0, WALL_HEIGHT, 1.0)),
                ),
                Ground::Wall => continue,
                // The floor is darkness with rubble and moss strokes on it
                // (`floor_cover`): a converted floor is rows of dots.
                Ground::Floor => continue,
                Ground::Water => (self.tile, self.water, Transform::from_xyz(0.0, -0.08, 0.0)),
            };
            let e = world.spawn((GridPos(p), t, MeshDraw::new(mesh, mat), Unseen, Hidden)).id();
            if tile == Ground::Wall {
                world.entity_mut(e).insert(Wall);
                // The capstone: a thin slab just over the top, a child so
                // it follows the wall when the cutaway lowers it.
                world.spawn((
                    Transform::from_xyz(0.0, 0.5 + 0.02 / WALL_HEIGHT, 0.0).with_scale(Vec3::new(
                        1.0,
                        0.04 / WALL_HEIGHT,
                        1.0,
                    )),
                    MeshDraw::new(self.cube, self.cap),
                    ChildOf(e),
                ));
            }
        }
        let bodies: Vec<(Entity, bool, Option<&'static str>, bool, bool)> = world
            .query::<(Entity, Has<Player>, Option<&Monster>, Has<Brazier>, Has<Gold>)>()
            .iter(world)
            .map(|(e, p, m, b, g)| (e, p, m.map(|m| m.name), b, g))
            .filter(|b| b.1 || b.2.is_some() || b.3 || b.4)
            .collect();
        for (e, player, monster, brazier, gold) in bodies {
            if world.get::<Transform>(e).is_some() {
                continue; // dressed already (the player, kept across caves)
            }
            world.entity_mut(e).insert(Transform::IDENTITY);
            let part = |world: &mut World, t: Transform, mesh, mat: Material| {
                world.spawn((t, MeshDraw::new(mesh, mat), ChildOf(e)));
            };
            if player {
                self.figure(world, e, Kind::Hero);
                world.entity_mut(e).insert(LightSource(Light::Point {
                    pos: Vec3::Y * 1.3,
                    color: Vec3::new(1.6, 1.15, 0.7),
                    range: 9.0,
                }));
            } else if monster == Some("goblin") {
                self.figure(world, e, Kind::Goblin);
            } else if monster.is_some() {
                self.figure(world, e, Kind::Rat);
            } else if brazier {
                part(world, Transform::IDENTITY, self.bowl, Material { specular: 0.4, ..Material::color(Vec3::ONE) });
                // Live flames over the coals, and sparks.
                let flame = ParticleEmitter {
                    count: 220,
                    shape: EmitShape::Disc(0.12),
                    speed: (0.3, 0.7),
                    life: (0.35, 0.7),
                    gravity: Vec3::Y * 1.8,
                    turbulence: 1.5,
                    size: (0.1, 0.03),
                    ..ParticleEmitter::flame(Vec3::Y * 0.74)
                };
                let src = ParticleSource::add(&mut self.r, flame, SpriteStyle::glow(self.flames));
                world.spawn((Transform::IDENTITY, src, ChildOf(e)));
                world.entity_mut(e).insert(LightSource(Light::Point {
                    pos: Vec3::Y * 0.9,
                    color: Vec3::new(1.8, 0.8, 0.25),
                    range: 7.0,
                }));
            } else if gold {
                // A spill of coins: some flat, some stacked, a few leaning.
                let coin = Material {
                    emissive: Vec3::new(0.35, 0.25, 0.03),
                    specular: 0.9,
                    shininess: 30.0,
                    ..Material::color(Vec3::new(1.0, 0.78, 0.25))
                };
                let h = e.to_bits() as u32;
                for i in 0..9u32 {
                    let r = (h.wrapping_mul(2654435761).wrapping_add(i.wrapping_mul(40503))) >> 8;
                    let a = (r % 628) as f32 / 100.0;
                    let d = if i < 4 { 0.0 } else { 0.06 + (r % 13) as f32 / 100.0 };
                    let y = if i < 4 { 0.01 + 0.02 * i as f32 } else { 0.01 };
                    let tilt = if i % 3 == 2 { 0.5 } else { 0.0 };
                    part(
                        world,
                        Transform::from_xyz(d * a.cos(), y, d * a.sin())
                            .with_rotation(Quat::from_rotation_y(a) * Quat::from_rotation_x(tilt))
                            .with_scale(Vec3::new(0.05, 0.014, 0.05)),
                        self.coin,
                        coin,
                    );
                }
            }
        }
    }
}

impl Look3D {
    /// An animated figure under `e`.
    fn figure(&mut self, world: &mut World, e: Entity, kind: Kind) {
        let f = match kind {
            Kind::Hero => &self.hero,
            Kind::Goblin => &self.goblin,
            Kind::Rat => &self.rat,
        };
        let gpu = self.r.copy_model(&f.gpu, &f.model);
        let mut anim = aengine::asset::Player::new();
        anim.play(&f.model, 0, IDLE, Play::default());
        let lift = -f.ground * f.scale;
        let draw = ModelDraw::new(gpu, f.model.clone()).with_glyphs(self.body_letters).figure();
        world.spawn((
            Transform::from_xyz(0.0, lift, 0.0).with_scale(Vec3::splat(f.scale)),
            draw,
            Animator::new(anim),
            Body { walking: false, gait: f.gait, yaw: 0.0, lift, striking: false },
            ChildOf(e),
        ));
    }
}

/// Lower the walls between the camera and the hero in 2.5D (`toward`: the
/// grid direction the camera sits in), and raise them back elsewhere.
fn cut_walls(world: &mut World, hero: Option<Point>, toward: Option<Point>) {
    let mut q = world.query_filtered::<(&GridPos, &mut Transform), With<Wall>>();
    for (p, mut t) in q.iter_mut(world) {
        let cut = match (hero, toward) {
            (Some(h), Some(c)) => {
                let rel = p.0 - h;
                let along = rel.x * c.x + rel.y * c.y;
                let side = (rel.x * c.y - rel.y * c.x).abs();
                (1..=4).contains(&along) && side <= along / 2 + 1
            }
            _ => false,
        };
        let want = if cut { 0.15 } else { WALL_HEIGHT };
        let h = t.scale.y;
        if (h - want).abs() > 1e-3 {
            let h = h + (want - h) * 0.25;
            t.scale.y = h;
            t.translation.y = h / 2.0;
        }
    }
}

/// In 3D, show the map the player has seen, and creatures only while in
/// view (as the grid view does).
fn reveal(world: &mut World) {
    let Some(eye) = world.query_filtered::<&Viewer, With<Player>>().iter(world).next().cloned() else { return };
    let found: Vec<Entity> = world
        .query_filtered::<(Entity, &GridPos), With<Unseen>>()
        .iter(world)
        .filter(|(_, p)| eye.has_seen(p.0))
        .map(|(e, _)| e)
        .collect();
    for e in found {
        world.entity_mut(e).remove::<(Unseen, Hidden)>();
    }
    let creatures: Vec<(Entity, bool)> = world
        .query_filtered::<(Entity, &GridPos), With<Monster>>()
        .iter(world)
        .map(|(e, p)| (e, eye.sees(p.0)))
        .collect();
    for (e, seen) in creatures {
        if seen {
            world.entity_mut(e).remove::<Hidden>();
        } else {
            world.entity_mut(e).insert(Hidden);
        }
    }
}

// ----- the game ----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Grid,
    /// Hand-drawn ASCII art: tiles of glyphs, sprites.
    Art,
    /// A fixed 3/4 view from above (orthographic).
    Top,
    Free,
}

struct Crypt {
    sim: Sim,
    cam: Camera2D,
    seed: u64,
    view: View,
    /// The 2.5D view's turn, in quarters (0: looking north).
    quarter: i32,
    /// Letters across each map cell in the 3D views (`f`: 1, 2, 3).
    fine: u32,
    /// The 2.5D view's height in world units (its zoom).
    top_height: f32,
    art: GridArt<Ground>,
    look: Option<Look3D>,
    note: Option<String>,
    drag: Option<Point>,
    /// What was heard since the sound last played it (tests read it), and
    /// what plays it (`None`: silent, as in tests).
    heard: Vec<Heard>,
    sound: Option<sound::CryptSound>,
    /// The goblin's art file, watched: saved in ae_paint while the crypt
    /// runs, the goblins change (made on the first update, not in tests).
    art_watch: Option<(aengine::asset::Assets, aengine::asset::Handle<aengine::io::Document>)>,
    /// Where that art lives (`assets`; tests use a copy).
    art_root: std::path::PathBuf,
}

impl Crypt {
    fn new(seed: u64) -> Self {
        let mut sim = Sim::new();
        sim.add_grid::<Ground>();
        sim.add_turn((player_acts, monsters_act).chain());
        sim.add_animation();
        sim.add_update(pose_bodies);
        sim.add_update(hear_sprites);
        sim.world.insert_resource(Intent::default());
        sim.world.insert_resource(Log(MessageLog::new(50)));
        sim.world.insert_resource(Score::default());
        sim.world.insert_resource(HeardThisTurn::default());
        sim.world.insert_resource(GridLighting::new(rgb(38, 40, 58)));
        sim.world.insert_resource(GridParticles::new(seed));
        sim.world.insert_resource(GridSpace::new(1.0));
        sim.world.insert_resource(Sheets::new());
        new_cave(&mut sim.world, seed);
        sim.propagate();
        let mut cam = Camera2D::new(Rect::new(0, 0, 80, 40));
        cam.smoothing = 12.0;
        Self {
            sim,
            cam,
            seed,
            view: View::Art,
            quarter: 0,
            fine: std::env::var("CRYPT_FINE").ok().and_then(|v| v.parse().ok()).unwrap_or(2),
            top_height: 3.4,
            art: GridArt::new(TILE, paint_tile),
            look: None,
            note: None,
            drag: None,
            heard: Vec::new(),
            sound: None,
            art_watch: None,
            art_root: aengine::asset_path!(""),
        }
    }

    /// The sound's places: the braziers crackling where they stand.
    fn place_sounds(&mut self) {
        let w = &mut self.sim.world;
        let braziers: Vec<Point> = w.query_filtered::<&GridPos, With<Brazier>>().iter(w).map(|p| p.0).collect();
        let water: Vec<Point> = {
            let map = w.resource::<GridMap<Ground>>();
            let size = map.size();
            (0..size.y)
                .flat_map(|y| (0..size.x).map(move |x| pt(x, y)))
                .filter(|&p| map.get(p) == Some(Ground::Water))
                .collect()
        };
        if let Some(snd) = &mut self.sound {
            snd.place(&braziers, water);
        }
    }

    /// The frame's sound: what was heard, from the player's cell (ears
    /// along the view's right), the braziers muffled out of sight, the
    /// music tense with monsters awake and near.
    fn hear(&mut self, dt: f32) {
        let between = std::mem::take(&mut self.sim.world.resource_mut::<HeardThisTurn>().0);
        self.heard.extend(between);
        let heard = std::mem::take(&mut self.heard);
        let Some((me, _)) = self.player() else { return };
        let w = &mut self.sim.world;
        let eye = w.query_filtered::<&Viewer, With<Player>>().iter(w).next().cloned();
        let near = w
            .query::<(&GridPos, &Monster)>()
            .iter(w)
            .filter(|(p, m)| m.awake && p.0.manhattan(me) < 10)
            .map(|(p, _)| p.0.manhattan(me))
            .min();
        let tension = near.map_or(0.0, |d| if d <= 4 { 1.0 } else { 0.6 });
        let turn = if self.view == View::Top { self.quarter as f32 * FRAC_PI_2 } else { 0.0 };
        if let Some(snd) = &mut self.sound {
            let sees = |p: Point| eye.as_ref().is_some_and(|v| v.sees(p));
            snd.update(&heard, me, Quat::from_rotation_y(-turn), sees, tension, dt);
        }
    }

    fn player(&mut self) -> Option<(Point, Health)> {
        let w = &mut self.sim.world;
        w.query_filtered::<(&GridPos, &Health), With<Player>>().iter(w).next().map(|(p, h)| (p.0, *h))
    }

    fn turn(&mut self, intent: Option<Point>) {
        self.sim.world.resource_mut::<Intent>().0 = intent;
        self.sim.turn();
        let now = std::mem::take(&mut self.sim.world.resource_mut::<HeardThisTurn>().0);
        self.heard.extend(now);
        if self.look.is_some() {
            reveal(&mut self.sim.world);
        }
    }

    fn new_cave(&mut self) {
        self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        new_cave(&mut self.sim.world, self.seed);
        self.place_sounds();
        if let Some(look) = &mut self.look {
            look.dress(&mut self.sim.world);
        }
        self.sim.propagate();
        if self.look.is_some() {
            reveal(&mut self.sim.world);
        }
    }

    /// Where the 2D art view looks: the hero, as it's drawn (sliding).
    fn art_focus(&mut self) -> aengine::raster::glam::Vec2 {
        let w = &mut self.sim.world;
        let hero = w.query_filtered::<(&GridPos, Option<&GridSlide>), With<Player>>().iter(w).next();
        hero.map_or(aengine::raster::glam::Vec2::ZERO, |(p, s)| {
            s.and_then(|s| s.position()).unwrap_or(aengine::raster::glam::Vec2::new(p.0.x as f32, p.0.y as f32))
        })
    }

    fn layout(size: Point) -> (Rect, Rect, Rect) {
        let map = Rect::new(0, 0, size.x - SIDEBAR_W, size.y - LOG_H);
        let side = Rect::new(size.x - SIDEBAR_W, 0, SIDEBAR_W, size.y - LOG_H);
        let log = Rect::new(1, size.y - LOG_H, size.x - 2, LOG_H);
        (map, side, log)
    }

    /// The 3D view of the same world into a layer over `view`.
    /// Draw the 3D view into `view`: as glyph cells into `s`, or (with
    /// `px`, the layer's pixel size, when not `cells`) as a picture behind
    /// the grid, returned. `None`: no 3D.
    fn render3d(
        &mut self,
        s: &mut Grid,
        view: Rect,
        px: Option<(u32, u32)>,
        cell_aspect: f32,
    ) -> Option<Option<aengine::gpu3d::Layer>> {
        let me = self.player()?.0;
        let look = self.look.as_mut()?;
        let space = *self.sim.world.resource::<GridSpace>();
        // Follow the player's body as it glides.
        let body = self.sim.world.query_filtered::<&Transform, With<Player>>().iter(&self.sim.world).next();
        let at = body.map_or(space.center(me, 0.0), |t| t.translation);
        look.orbit.target = look.orbit.target.lerp(at + Vec3::Y * 0.5, 0.2);
        let r = &mut look.r;
        if self.view == View::Top {
            // Straight 3/4 view from the quarter's side, orthographic: no
            // perspective, like a 2D game drawn at an angle.
            let top = Orbit {
                target: look.orbit.target,
                distance: 40.0,
                yaw: self.quarter as f32 * FRAC_PI_2,
                // Low enough that figures stand tall and wall faces show.
                pitch: -0.6,
                ..Orbit::default()
            };
            top.apply(&mut r.camera);
            r.camera.projection = Projection::Orthographic { height: self.top_height };
        } else {
            look.orbit.apply(&mut r.camera);
            r.camera.projection = look.perspective;
        }
        let now = self.sim.time().elapsed() as f32;
        if look.blend.active() {
            let dt = look.drawn.map_or(0.0, |(_, t)| (now - t).max(0.0));
            r.camera = look.blend.apply(r.camera, look.orbit.target, dt);
        }
        look.drawn = Some((r.camera, now));
        let toward = (self.view == View::Top).then(|| turn_dir(pt(0, 1), self.quarter));
        cut_walls(&mut self.sim.world, Some(me), toward);
        r.fine_letters = self.fine;
        // (Grid letters: last frame's cells, the CPU never waits.)
        r.pipelined_letters = true;
        match px {
            Some(px) => r.fit_hybrid_in(view, (s.width(), s.height()), px),
            None => r.fit(view, look.style.mode.sub(), cell_aspect),
        }
        r.time = self.sim.time().elapsed() as f32;
        r.ambient = Vec3::new(0.07, 0.07, 0.09);
        // Characters: a cool rim, darker bodies (they stand out).
        r.rim = Vec3::new(0.3, 0.34, 0.45);
        r.figure_shade = 0.45;
        // Creature letters: about the size of the fine letters (at least
        // two per grid cell, so the figures keep their detail).
        if let Some(px) = px {
            let h = px.1 as f32 / s.height().max(1) as f32 / self.fine.max(2) as f32 * 0.85;
            r.letter_px = (h, h + 0.5);
        }
        // A draft through the cave: the moss leans a little, each blade
        // its own way.
        r.winds = vec![aengine::gpu3d::Wind { strength: 0.12, flutter: 1.0, ..aengine::gpu3d::Wind::default() }];
        // Fog by distance from the camera: the 2.5D camera stands 40 m back.
        let start = if self.view == View::Top { 40.0 + self.top_height * 0.6 } else { 10.0 };
        r.fog = Some(Fog { color: Vec3::new(0.01, 0.01, 0.02), density: 0.08, start });
        // A cold light from above and one side: wall tops, lit faces and
        // shadowed faces each get their own brightness, so shapes read.
        r.lights = vec![Light::Directional {
            dir: Vec3::new(0.55, -0.75, 0.35).normalize(),
            color: Vec3::new(0.42, 0.44, 0.58),
        }];
        // The torch and the braziers light the 3D view as they light the
        // map: warm pools against the cold, flickering as on the map.
        let t = r.time;
        let seen = self.sim.world.iter_entities().find_map(|e| e.get::<Viewer>().cloned());
        let mut torches = self.sim.world.query::<(&GridPos, Option<&Transform>, &GridLight, Has<Player>)>();
        for (i, (pos, at, light, player)) in torches.iter(&self.sim.world).enumerate() {
            if !player && !seen.as_ref().is_some_and(|v| v.sees(pos.0)) {
                continue;
            }
            let at = at.map_or(space.center(pos.0, 0.0), |t| t.translation);
            let c = light.color;
            let flick = 1.0 + light.flicker * ((t * 13.0 + i as f32 * 1.7).sin() + 0.5 * (t * 29.0 + i as f32).sin());
            r.lights.push(Light::Point {
                pos: at + Vec3::Y * if player { 0.9 } else { 0.7 },
                color: Vec3::new(c.r as f32, c.g as f32, c.b as f32) / 255.0 * light.intensity * flick,
                range: light.radius * space.cell * 0.75,
            });
        }
        r.begin(Vec3::new(0.005, 0.005, 0.01));
        draw_world(&mut self.sim.world, r);
        floor_cover(&self.sim.world, r, &mut look.moss, (&look.cover, &look.specks), me);
        // Solids as letters in the map's cells; the strokes and particles
        // behind them in a layer (in a terminal, the letters alone).
        s.fill(view, Cell::TRANSPARENT);
        // `CRYPT_PAINTED=1`: the plain picture, to check what the letters
        // are made from.
        let layer = if px.is_some() && std::env::var("CRYPT_PAINTED").is_ok() {
            Some(r.render_layer())
        } else if px.is_some() {
            Some(r.render_hybrid(s, &look.style).ok()?)
        } else {
            r.render_ascii(s, &look.style).ok()?;
            None
        };
        labels(&mut self.sim.world, r, s, view);
        Some(layer)
    }
}

/// A name and a health bar floating over each creature in sight, in the
/// grid's own cells over the 3D view.
fn labels(world: &mut World, r: &Gpu3D, s: &mut Grid, view: Rect) {
    let Some(eye) = world.iter_entities().find_map(|e| e.get::<Viewer>().cloned()) else { return };
    let aspect = r.aspect();
    let mut q = world.query::<(&Transform, &GridPos, &Health, Option<&Monster>, Has<Player>)>();
    for (t, pos, hp, monster, player) in q.iter(world) {
        if !player && !eye.sees(pos.0) {
            continue;
        }
        // Just over the head (the figures' heights: hero 1.05 m, goblin
        // 0.75, rat 0.3).
        let (name, head) = match monster {
            Some(m) if m.name == "rat" => (m.name, 0.4),
            Some(m) => (m.name, 0.7),
            None => ("you", 0.95),
        };
        let Some(ndc) = r.camera.project(t.translation + Vec3::Y * head, aspect) else { continue };
        let cx = view.x + ((ndc.x * 0.5 + 0.5) * view.w as f32) as i32;
        let cy = view.y + ((0.5 - ndc.y * 0.5) * view.h as f32) as i32;
        // Only inside the view (out of it, nothing clears them: the panel
        // beside it would keep stale names).
        let half = (name.len() as i32).max(6) / 2 + 1;
        if cy - 2 < view.y || cy >= view.y + view.h || cx - half < view.x || cx + half > view.x + view.w {
            continue;
        }
        let pale = Rgba::rgb(200, 204, 214);
        // On black, so the label reads over wall letters too.
        s.print(pt(cx - name.len() as i32 / 2, cy - 2), name, pale, Rgba::BLACK);
        // Six segments: lit for the health left.
        const W: i32 = 6;
        let full = ((hp.hp.max(0) as f32 / hp.max.max(1) as f32) * W as f32).ceil() as i32;
        let lit = if player { Rgba::rgb(90, 200, 120) } else { Rgba::rgb(220, 70, 60) };
        for i in 0..W {
            let c = if i < full { lit } else { Rgba::rgb(60, 60, 70) };
            s.set(pt(cx - W / 2 + i, cy - 1), Cell { glyph: '━', fg: c, bg: Rgba::BLACK, ..Cell::default() });
        }
    }
}

/// Rubble and moss on the floor around `me`, as free strokes: a few per
/// floor tile the player has seen, the same every frame (hashed by tile).
/// Tiles across a chunk of floor cover.
const MOSS_CHUNK: i32 = 8;

fn floor_cover(
    world: &World,
    r: &mut Gpu3D,
    cache: &mut std::collections::HashMap<Point, (u32, SpriteBatch, SpriteBatch)>,
    (style, specks): (&SpriteStyle, &SpriteStyle),
    me: Point,
) {
    let map = world.resource::<GridMap<Ground>>();
    let space = world.resource::<GridSpace>();
    let Some(viewer) = world.iter_entities().find_map(|e| e.get::<Viewer>()) else { return };
    // Chunks near the hero; each is rebuilt only when more of its floor
    // has been seen, else drawn from the GPU as it is.
    const R: i32 = 16;
    let chunk_of = |p: Point| pt(p.x.div_euclid(MOSS_CHUNK), p.y.div_euclid(MOSS_CHUNK));
    let (c0, c1) = (chunk_of(me - pt(R, R)), chunk_of(me + pt(R, R)));
    for cy in c0.y..=c1.y {
        for cx in c0.x..=c1.x {
            let chunk = pt(cx, cy);
            let tiles = || {
                (0..MOSS_CHUNK * MOSS_CHUNK)
                    .map(move |i| pt(cx * MOSS_CHUNK + i % MOSS_CHUNK, cy * MOSS_CHUNK + i / MOSS_CHUNK))
                    .filter(|&p| map.get(p) == Some(Ground::Floor) && viewer.has_seen(p))
            };
            let seen = tiles().count() as u32;
            if seen == 0 {
                continue;
            }
            if cache.get(&chunk).is_none_or(|c| c.0 != seen) {
                if let Some((_, a, b)) = cache.remove(&chunk) {
                    r.free_sprites(a);
                    r.free_sprites(b);
                }
                let (strokes, dots) = moss_tiles(space, tiles());
                cache.insert(chunk, (seen, r.upload_sprites(&strokes), r.upload_sprites(&dots)));
            }
            let (_, strokes, dots) = cache[&chunk];
            r.draw_sprite_batch(strokes, style);
            r.draw_sprite_batch(dots, specks);
        }
    }
}

/// The floor cover of some tiles: a carpet of thin teal moss strokes,
/// thick in patches and thinner between (as the reference's grass), and
/// white specks (spores, dust: `* + o .`) among them.
fn moss_tiles(space: &GridSpace, tiles: impl Iterator<Item = Point>) -> (Vec<GlyphSprite>, Vec<GlyphSprite>) {
    let hash = |a: i32, b: i32, k: u32| {
        let mut h =
            (a as u32).wrapping_mul(374_761_393) ^ (b as u32).wrapping_mul(668_265_263) ^ k.wrapping_mul(2_246_822_519);
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        (h ^ (h >> 16)) as f32 / u32::MAX as f32
    };
    let (mut strokes, mut dots) = (Vec::new(), Vec::new());
    for p @ Point { x, y } in tiles {
        let c = space.center(p, 0.0);
        let thick = (hash(x / 3, y / 3, 9) * 0.7 + hash(x, y, 8) * 0.3).powi(2);
        let n = 140 + (thick * 260.0) as u32;
        for k in 0..n {
            let (u, v) = (hash(x, y, k * 3) - 0.5, hash(x, y, k * 3 + 1) - 0.5);
            let shade = 0.5 + 0.6 * hash(x, y, k * 3 + 2);
            let at = c + Vec3::new(u * space.cell, 0.0, v * space.cell);
            if hash(x, y, k + 110) < 0.03 {
                dots.push(GlyphSprite {
                    glyph: (hash(x, y, k + 130) * 4.0) as u32,
                    ..GlyphSprite::new(at + Vec3::Y * 0.06, 0.06, Vec3::splat(0.8 + 0.5 * shade))
                });
                continue;
            }
            // Cool greens, from deep teal to sea green.
            let teal = Vec3::new(0.1, 0.42, 0.36).lerp(Vec3::new(0.2, 0.55, 0.4), hash(x, y, k + 150));
            strokes.push(GlyphSprite {
                phase: hash(x, y, k + 50),
                ..GlyphSprite::new(at, 0.1 + 0.16 * hash(x, y, k + 90).powi(2), teal * shade)
            });
        }
    }
    (strokes, dots)
}

/// `d` turned clockwise by `quarters` on the grid (y down).
fn turn_dir(d: Point, quarters: i32) -> Point {
    (0..quarters.rem_euclid(4)).fold(d, |d, _| pt(-d.y, d.x))
}

fn direction(ctx: &Ctx) -> Option<Point> {
    let keys: [(&[Key], Point); 4] = [
        (&[Key::Up, Key::Char('w'), Key::Char('k')], pt(0, -1)),
        (&[Key::Down, Key::Char('s'), Key::Char('j')], pt(0, 1)),
        (&[Key::Left, Key::Char('a'), Key::Char('h')], pt(-1, 0)),
        (&[Key::Right, Key::Char('d'), Key::Char('l')], pt(1, 0)),
    ];
    keys.iter().find(|(k, _)| ctx.pressed_any(k)).map(|(_, d)| *d)
}

impl Game for Crypt {
    fn update(&mut self, ctx: &mut Ctx) {
        let dt = ctx.dt();
        self.watch_art();
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        let (map_rect, _, _) = Self::layout(ctx.size());
        self.cam.set_view(map_rect.inset(1));
        self.sim.world.resource_mut::<GridParticles>().particles.aspect = ctx.cell_aspect() * 2.0;

        // (From the last 3D camera drawn: into the free view, or a turn.)
        let ease = |look: &mut Option<Look3D>| {
            if let Some(l) = look.as_mut()
                && let Some((was, _)) = l.drawn
            {
                l.blend.start(was);
            }
        };
        if ctx.pressed(Key::Char('v')) {
            if self.view == View::Top {
                ease(&mut self.look);
            }
            let next = match self.view {
                View::Art => View::Grid,
                View::Grid => View::Top,
                View::Top => View::Free,
                View::Free => View::Art,
            };
            if matches!(next, View::Top | View::Free) && self.look.is_none() {
                match ctx.gpu().map(Gpu3D::with_context) {
                    Some(Ok(r)) => match Look3D::new(r) {
                        Ok(mut look) => {
                            look.dress(&mut self.sim.world);
                            self.look = Some(look);
                            self.sim.propagate();
                            reveal(&mut self.sim.world);
                        }
                        Err(e) => self.note = Some(e),
                    },
                    Some(Err(e)) => self.note = Some(e),
                    None => self.note = Some("The 3D view needs the GPU window (run without --term).".into()),
                }
            }
            // Without a GPU the 3D views are skipped.
            self.view = if matches!(next, View::Top | View::Free) && self.look.is_none() { View::Art } else { next };
        }
        if self.view == View::Top {
            if ctx.pressed(Key::Char('z')) {
                ease(&mut self.look);
                self.quarter = (self.quarter + 3) % 4;
            }
            if ctx.pressed(Key::Char('x')) {
                ease(&mut self.look);
                self.quarter = (self.quarter + 1) % 4;
            }
        }
        if ctx.pressed(Key::Char('f')) {
            self.fine = self.fine % 3 + 1;
        }
        if ctx.pressed(Key::Char('n')) {
            self.new_cave();
        }
        let zoom = |cam: &mut Camera2D, k: f32, at: Option<Point>| {
            if (k > 1.0 && cam.zoom() < 4.0) || (k < 1.0 && cam.zoom() > 0.25) {
                cam.zoom_by(k, at);
            }
        };
        for e in ctx.events() {
            let Event::Mouse(m) = e else { continue };
            match (m.kind, self.view, self.look.as_mut()) {
                (MouseKind::ScrollUp, View::Grid, _) => zoom(&mut self.cam, 2.0, Some(m.pos)),
                (MouseKind::ScrollDown, View::Grid, _) => zoom(&mut self.cam, 0.5, Some(m.pos)),
                (MouseKind::ScrollUp, View::Top, _) => self.top_height = (self.top_height / 1.12).max(2.0),
                (MouseKind::ScrollDown, View::Top, _) => self.top_height = (self.top_height * 1.12).min(40.0),
                (MouseKind::ScrollUp, View::Free, Some(l)) => l.orbit.zoom_by(1.12),
                (MouseKind::ScrollDown, View::Free, Some(l)) => l.orbit.zoom_by(1.0 / 1.12),
                (MouseKind::Down(MouseButton::Left), _, _) => self.drag = Some(m.pos),
                (MouseKind::Drag(MouseButton::Left), View::Free, Some(l)) => {
                    if let Some(last) = self.drag {
                        let d = m.pos - last;
                        l.orbit.rotate(d.x as f32 * 0.03, -d.y as f32 * 0.05);
                        l.orbit.pitch = l.orbit.pitch.clamp(-1.4, -0.2);
                    }
                    self.drag = Some(m.pos);
                }
                (MouseKind::Up(_), _, _) => self.drag = None,
                _ => {}
            }
        }
        if ctx.pressed(Key::Char(']')) {
            zoom(&mut self.cam, 2.0, None);
        }
        if ctx.pressed(Key::Char('[')) {
            zoom(&mut self.cam, 0.5, None);
        }

        let alive = self.player().is_some_and(|(_, h)| h.hp > 0);
        if alive {
            if let Some(d) = direction(ctx) {
                // In 2.5D, up is away from the camera whichever way it's turned.
                let d = if self.view == View::Top { turn_dir(d, self.quarter) } else { d };
                self.turn(Some(d));
            } else if ctx.pressed_any(&[Key::Char('.'), Key::Char(' ')]) {
                self.turn(None);
            }
        } else if ctx.pressed(Key::Char('r')) {
            let (look, view, quarter) = (self.look.take(), self.view, self.quarter);
            let sound = self.sound.take();
            *self = Crypt::new(self.seed.wrapping_add(17));
            self.sound = sound;
            self.place_sounds();
            if let Some(mut look) = look {
                look.dress(&mut self.sim.world);
                self.look = Some(look);
                (self.view, self.quarter) = (view, quarter);
                self.sim.propagate();
                reveal(&mut self.sim.world);
            }
        }

        // Real time between turns: lights flicker, particles fly, bodies glide.
        self.sim.frame(dt);
        if let Some((me, _)) = self.player() {
            self.cam.follow_tile(me);
        }
        self.cam.update(dt);
        // Light only what can be on screen.
        let near = if self.view == View::Art {
            let f = self.art_focus();
            let v = self.cam.view();
            let (rx, ry) = (v.w / TILE.x / 2 + 2, v.h / TILE.y / 2 + 3);
            Rect::new(f.x as i32 - rx, f.y as i32 - ry, rx * 2 + 1, ry * 2 + 1)
        } else {
            self.cam.visible_tiles()
        };
        self.sim.world.resource_mut::<GridLighting>().area = Some(near);
        self.hear(dt);
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        let none = Rgba::TRANSPARENT;
        s.fill(s.rect(), Cell::BLANK);
        let size = s.size();
        if size.x < 60 || size.y < 20 {
            s.print_wrapped(s.rect().inset(1), "Make the window larger (or Ctrl + - to zoom out).", Rgba::WHITE, none);
            return;
        }
        let (map_rect, side, log_rect) = Self::layout(size);
        let me = self.sim.world.query_filtered::<Entity, With<Player>>().iter(&self.sim.world).next();
        if self.view == View::Art {
            ctx.set_backdrop(None);
            let focus = self.art_focus();
            let view = self.cam.view();
            draw_grid_art::<Ground>(&mut self.sim.world, s, view, focus, &self.art, me, &GridStyle::default());
        } else if self.view != View::Grid {
            let view = self.cam.view();
            match self.render3d(s, view, ctx.layer_px(), ctx.cell_aspect()) {
                Some(layer) => ctx.set_backdrop(layer),
                None => self.view = View::Grid,
            }
        } else {
            ctx.set_backdrop(None);
            draw_grid::<Ground>(&mut self.sim.world, s, &self.cam, me, &GridStyle::default());
        }
        let title = match self.view {
            View::Art => "The cave · 2D",
            View::Grid => "The cave · grid",
            View::Top => "The cave · 2.5D",
            View::Free => "The cave · 3D",
        };
        s.frame_titled(map_rect, title, BoxStyle::Double, rgb(170, 150, 110), none);

        // Sidebar.
        s.frame_titled(side, "@ Delver", BoxStyle::Rounded, rgb(110, 170, 200), none);
        let (x, w) = (side.x + 2, side.w - 4);
        let mut y = side.y + 1;
        if let Some((_, h)) = self.player() {
            let frac = h.hp.max(0) as f32 / h.max as f32;
            s.print(pt(x, y), "HP", Rgba::GRAY, none);
            s.bar(pt(x + 3, y), w - 9, frac, Rgba::RED.lerp(Rgba::GREEN, frac), rgb(40, 20, 20));
            s.print(pt(x + w - 5, y), &format!("{:>2}/{:<2}", h.hp.max(0), h.max), Rgba::WHITE, none);
            y += 1;
        }
        let score = self.sim.world.resource::<Score>();
        s.print_markup(
            pt(x, y),
            &format!("Gold [#fd5]{}[/]  Kills [#f88]{}[/]", score.gold, score.kills),
            Rgba::GRAY,
            none,
        );
        y += 1;
        s.print_markup(pt(x, y), &format!("Turn [#ccc]{}[/]", score.turns), Rgba::GRAY, none);
        y += 2;
        let entities = self.sim.world.entities().len();
        for line in [
            format!("[#888]{entities} entities[/]"),
            String::new(),
            "[#fff]arrows[/] move, attack".into(),
            "[#fff].[/] wait".into(),
            "[#fff]v[/] 2D / grid / 2.5D / 3D".into(),
            "[#fff]wheel[/] zoom".into(),
            "[#fff]z x[/] turn (2.5D)".into(),
            "[#fff]f[/] letter size (3D)".into(),
            "[#fff]drag[/] turn (3D)".into(),
            "[#fff]n[/] new cave".into(),
            "[#fff]q[/] quit".into(),
        ] {
            s.print_markup(pt(x, y), &line, Rgba::GRAY, none);
            y += 1;
        }
        if let Some(n) = &self.note {
            s.print_wrapped(Rect::new(x, y + 1, w, 4), n, rgb(255, 150, 120), none);
        }
        self.sim.world.resource::<Log>().0.draw(s, log_rect, rgb(200, 200, 210));
    }
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let config =
        Config { title: "a.engine · crypt".into(), cols: 120, rows: 45, fit_window: true, ..Default::default() };
    let mut crypt = Crypt::new(Rng::time_seed());
    match sound::CryptSound::open() {
        Ok(s) => crypt.sound = Some(s),
        Err(e) => eprintln!("crypt: silent: {e}"),
    }
    crypt.place_sounds();
    aengine::run(config, crypt)
}

/// The crypt's sound: a dripping cave that rings (one reverb for all of
/// it), braziers crackling where they stand (muffled out of sight), steps
/// on stone and splashing through water, blows, bites, gold, and a dark
/// drone that a pulse joins when monsters are awake and near.
mod sound {
    use super::{Heard, Point};
    use aengine::audio::synth::{self, Pass, Samples};
    use aengine::audio::{Audio, Bus, Emitter, Music, Sfx, Sound, Spatial};
    use aengine::raster::glam::{Quat, Vec3};

    fn load(name: &str) -> Result<Sound, String> {
        Sound::load(aengine::asset_path!(format!("sounds/kenney_rpg/{name}.ogg")))
    }

    /// A cell's place in the world (1 m cells, the map's y along z).
    fn at(p: Point) -> Vec3 {
        Vec3::new(p.x as f32, 0.0, p.y as f32)
    }

    /// A rat's squeak: a quick high chirp, wavering.
    fn squeak(seed: u64) -> Samples {
        let mut rng = synth::Rng::new(seed);
        let (hz, len) = (rng.range(2200.0, 3000.0), rng.range(0.08, 0.14));
        let mut v = synth::sine(len, |t| hz * (1.0 - 0.3 * t / len) * (1.0 + 0.04 * (t * 60.0).sin()));
        synth::shape(&mut v, |t| (t / len * std::f32::consts::PI).sin());
        Samples::mono(v).normalized(0.5)
    }

    pub struct CryptSound {
        audio: Audio,
        step: Sfx,
        splash: Sfx,
        hit: Sfx,
        growl: Sfx,
        squeak: Sfx,
        bite: Sfx,
        gold: Sfx,
        patter: Sfx,
        swing: Sfx,
        knell: Sfx,
        drip: Sfx,
        fire: Sfx,
        braziers: Vec<(Point, Emitter)>,
        water: Vec<Point>,
        rng: synth::Rng,
        next_drip: f32,
        tension: f32,
    }

    impl CryptSound {
        pub fn open() -> Result<Self, String> {
            let mut audio = Audio::open()?;
            // A cave all round: a long, fairly bright ring.
            audio.outside.wet = 0.38;
            audio.outside.size = 0.82;
            audio.outside.damping = 0.3;
            let steps: Vec<Sound> = (0..10).map(|i| load(&format!("footstep0{i}"))).collect::<Result<_, _>>()?;
            let patter = Sfx::new(steps.clone()).vary(3.0, 2.0).gain(0.3);
            let step = Sfx::new(steps).vary(1.0, 2.0).gain(0.7);
            let swing = Sfx::new((1..=4).map(|i| load(&format!("cloth{i}"))).collect::<Result<_, _>>()?)
                .vary(2.0, 3.0)
                .gain(0.8);
            let splash = Sfx::made((0..4).map(synth::splash)).vary(1.5, 2.0).gain(0.7);
            let hit = Sfx::new(vec![load("chop")?, load("knifeSlice")?]).vary(1.5, 1.5);
            let growl = Sfx::made((0..3).map(|i| synth::growl(0.5, 30 + i))).vary(3.0, 1.0).gain(0.7);
            let squeak = Sfx::made((0..3).map(squeak)).vary(1.0, 1.0).gain(0.6);
            let bite = Sfx::made((0..3).map(synth::bite)).vary(1.5, 1.0);
            let gold = Sfx::new(vec![load("handleCoins")?, load("handleCoins2")?]).vary(1.0, 1.0).gain(0.8);
            let knell = Sfx::made([synth::chime(synth::note(45.0), 4.0)]);
            let drip = Sfx::made((0..6).map(synth::drip)).vary(2.0, 4.0).gain(0.5);
            let fire = Sfx::one(Sound::from_samples(&synth::fire(6.0, 21)).looping()).gain(0.6);
            // A dark drone (low fifths behind a closed filter) and a pulse.
            let secs = 60.0 / 70.0 * 16.0;
            let drone =
                synth::pad(&[33.0, 40.0, 45.0, 48.0], secs, 7).filtered(|v| synth::filter(v, Pass::Low, 900.0, 0.7));
            let music = Music::new(vec![
                Sound::from_samples(&drone.normalized(0.5)),
                Sound::from_samples(&synth::pulse(33.0, 69.0, 70.0, 16)),
            ]);
            audio.play_music(&music, &[1.0, 0.0], 3.0);
            Ok(Self {
                audio,
                step,
                splash,
                hit,
                growl,
                squeak,
                bite,
                gold,
                patter,
                swing,
                knell,
                drip,
                fire,
                braziers: Vec::new(),
                water: Vec::new(),
                rng: synth::Rng::new(5),
                next_drip: 1.0,
                tension: 0.0,
            })
        }

        /// A new cave: its braziers (crackling there) and its water (drips).
        pub fn place(&mut self, braziers: &[Point], water: Vec<Point>) {
            self.braziers = braziers
                .iter()
                .map(|&p| {
                    let how = Spatial { near: 1.0, far: 14.0, pan: 0.7, reverb: 0.5 };
                    let mut e = self.audio.emitter(Bus::Ambience, at(p), how);
                    e.play(&self.fire);
                    (p, e)
                })
                .collect();
            self.water = water;
        }

        pub fn update(
            &mut self,
            heard: &[Heard],
            me: Point,
            facing: Quat,
            sees: impl Fn(Point) -> bool,
            tension: f32,
            dt: f32,
        ) {
            self.audio.set_listener(at(me) + Vec3::Y * 0.5, facing);
            let near = Spatial { near: 1.0, far: 20.0, pan: 0.6, reverb: 0.7 };
            let a = &mut self.audio;
            for &h in heard {
                match h {
                    Heard::Step { at: p, water: false } => a.play_at(&self.step, Bus::Effects, at(p), near, 0.0),
                    Heard::Step { at: p, water: true } => a.play_at(&self.splash, Bus::Effects, at(p), near, 0.0),
                    Heard::Hit { at: p, dead, rat } => {
                        a.play_at(&self.hit, Bus::Effects, at(p), near, 0.0);
                        if dead {
                            a.play_at(if rat { &self.squeak } else { &self.growl }, Bus::Effects, at(p), near, 0.0);
                        }
                    }
                    Heard::Bite { at: p, rat } => {
                        a.play_at(&self.bite, Bus::Effects, at(p), near, 0.0);
                        if rat {
                            a.play_at(&self.squeak, Bus::Effects, at(p), near, 0.0);
                        }
                    }
                    Heard::Gold { at: p } => a.play_at(&self.gold, Bus::Effects, at(p), near, 0.0),
                    Heard::Died => {
                        a.play(&self.knell, Bus::Effects, 0.8, 0.0);
                    }
                    Heard::Patter { at: p } => a.play_at(&self.patter, Bus::Effects, at(p), near, 0.0),
                    Heard::Swing { at: p } => a.play_at(&self.swing, Bus::Effects, at(p), near, 0.0),
                }
            }
            // Braziers out of sight are behind rock: muffled.
            for (p, e) in &mut self.braziers {
                e.set_occlusion(if sees(*p) { 0.0 } else { 1.0 });
            }
            // Now and then a drip into a pool near you.
            self.next_drip -= dt;
            if self.next_drip <= 0.0 {
                self.next_drip = self.rng.range(0.6, 3.0);
                let close: Vec<Point> = self.water.iter().copied().filter(|p| p.manhattan(me) < 14).collect();
                if !close.is_empty() {
                    let p = close[(self.rng.unit() * close.len() as f32) as usize % close.len()];
                    self.audio.play_at(&self.drip, Bus::Ambience, at(p) + Vec3::Y, near, 0.0);
                }
            }
            let k = if tension > self.tension { 2.0 } else { 0.3 };
            self.tension += (tension - self.tension) * (1.0 - (-dt * k).exp());
            let mix = [1.0 - 0.3 * self.tension, self.tension];
            if mix.iter().zip(self.audio.layers()).any(|(m, l)| (m - l).abs() > 0.02) {
                self.audio.set_layers(&mix, 0.25);
            }
            self.audio.update();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A few hundred turns of wandering: the rules hold (nobody shares a
    /// cell, the dead are gone, monsters wake and come).
    #[test]
    fn the_cave_plays() {
        let mut c = Crypt::new(7);
        let dirs = [pt(1, 0), pt(0, 1), pt(-1, 0), pt(0, -1)];
        let mut rng = Rng::new(3);
        let start = c.player().unwrap().0;
        for _ in 0..400 {
            if c.player().unwrap().1.hp <= 0 {
                break;
            }
            c.turn(Some(dirs[rng.range(0, 3) as usize]));
            c.sim.frame(1.0 / 60.0);
            let w = &mut c.sim.world;
            let mut cells: Vec<Point> = w
                .query_filtered::<&GridPos, aengine::world::prelude::Or<(With<Monster>, With<Player>)>>()
                .iter(w)
                .map(|p| p.0)
                .collect();
            let n = cells.len();
            cells.sort();
            cells.dedup();
            assert_eq!(cells.len(), n, "two creatures in one cell");
        }
        let w = &mut c.sim.world;
        let awake = w.query::<&Monster>().iter(w).filter(|m| m.awake).count();
        let score = w.resource::<Score>();
        assert!(score.turns > 10);
        assert!(awake > 0 || score.kills > 0, "nothing noticed the player");
        assert_ne!(c.player().unwrap().0, start);
        // And heard: steps, and the fighting.
        let steps = c.heard.iter().filter(|h| matches!(h, Heard::Step { .. })).count();
        let fights = c.heard.iter().filter(|h| matches!(h, Heard::Hit { .. } | Heard::Bite { .. })).count();
        assert!(steps > 20, "{steps} steps heard");
        let kills = c.sim.world.resource::<Score>().kills;
        assert!(fights > 0 || kills == 0, "blows heard");
    }

    /// Pictures of both views after some wandering: `CRYPT_SHOT=dir`.
    #[test]
    #[ignore]
    fn snapshot() {
        use aengine::render::gpu::{headless_context, render_offscreen_on};
        let Ok(dir) = std::env::var("CRYPT_SHOT") else { return };
        let ctx = headless_context().unwrap();
        let mut c = Crypt::new(5);
        let mut look = Look3D::new(Gpu3D::with_context(&ctx).unwrap()).unwrap();
        look.dress(&mut c.sim.world);
        c.look = Some(look);
        c.sim.propagate();
        reveal(&mut c.sim.world);
        let dirs = [pt(1, 0), pt(0, 1), pt(1, 0), pt(0, -1), pt(-1, 0)];
        for i in 0..60 {
            c.turn(Some(dirs[(i / 7) % dirs.len()]));
            for _ in 0..4 {
                c.sim.frame(1.0 / 60.0);
            }
        }
        // `CRYPT_FONT` (as `AE_FONT`): shoot with that font, over a window
        // of about 1480×900 pixels.
        let font =
            std::env::var("CRYPT_FONT").ok().and_then(|f| aengine::font::FontSpec::parse(&f).ok()).unwrap_or_default();
        let one = render_offscreen_on(&ctx, &Grid::new(1, 1), &font, 1, PostFx::NONE, None).unwrap();
        let size = pt(1480 / one.w as i32, 900 / one.h as i32);
        let (map_rect, _, _) = Crypt::layout(size);
        c.cam.set_view(map_rect.inset(1));
        let me_at = c.player().unwrap().0;
        c.cam.look_at_tile(me_at);
        c.cam.snap();
        c.sim.world.resource_mut::<GridLighting>().area = Some(c.cam.visible_tiles());
        c.sim.frame(1.0 / 60.0);
        let me = c.sim.world.query_filtered::<Entity, With<Player>>().iter(&c.sim.world).next();
        let frame = |c: &mut Crypt, view: View, frames: usize| {
            c.view = view;
            let mut s = Grid::new(size.x, size.y);
            let mut layer = None;
            if matches!(view, View::Top | View::Free) {
                let px = render_offscreen_on(&ctx, &s, &font, 1, PostFx::NONE, None).unwrap();
                let aspect = (px.w as f32 / size.x as f32) / (px.h as f32 / size.y as f32);
                for _ in 0..frames {
                    c.sim.frame(1.0 / 60.0);
                    layer = c.render3d(&mut s, c.cam.view(), Some((px.w, px.h)), aspect).unwrap();
                }
            } else if view == View::Art {
                for _ in 0..frames {
                    c.sim.frame(1.0 / 60.0);
                }
                let focus = c.art_focus();
                let art = c.art.clone();
                draw_grid_art::<Ground>(&mut c.sim.world, &mut s, c.cam.view(), focus, &art, me, &GridStyle::default());
            } else {
                draw_grid::<Ground>(&mut c.sim.world, &mut s, &c.cam, me, &GridStyle::default());
            }
            render_offscreen_on(&ctx, &s, &font, 1, PostFx::NONE, layer).unwrap()
        };
        frame(&mut c, View::Grid, 0).save_png(format!("{dir}/crypt_grid.png")).unwrap();
        frame(&mut c, View::Art, 30).save_png(format!("{dir}/crypt_art.png")).unwrap();
        frame(&mut c, View::Free, 30).save_png(format!("{dir}/crypt_3d.png")).unwrap();
        frame(&mut c, View::Top, 40).save_png(format!("{dir}/crypt_top.png")).unwrap();
        // Mid-step: walking.
        let d = [pt(1, 0), pt(-1, 0), pt(0, 1), pt(0, -1)]
            .into_iter()
            .find(|d| {
                let w = &c.sim.world;
                passable(w.resource::<GridMap<Ground>>(), w.resource::<GridIndex>(), me_at + *d)
            })
            .unwrap();
        c.turn(Some(d));
        frame(&mut c, View::Top, 6).save_png(format!("{dir}/crypt_top_step.png")).unwrap();
        c.turn(Some(-d));
        frame(&mut c, View::Art, 4).save_png(format!("{dir}/crypt_art_step.png")).unwrap();

        // The cast up close: a goblin, a rat and gold brought next to the
        // hero, then the goblin strikes.
        frame(&mut c, View::Top, 30);
        let me_at = c.player().unwrap().0;
        let free: Vec<Point> = [pt(1, 0), pt(-1, 0), pt(0, 1), pt(0, -1), pt(1, 1), pt(-1, 1), pt(1, -1), pt(-1, -1)]
            .into_iter()
            .map(|d| me_at + d)
            .filter(|p| {
                let w = &c.sim.world;
                passable(w.resource::<GridMap<Ground>>(), w.resource::<GridIndex>(), *p)
            })
            .collect();
        let pick = |c: &mut Crypt, name: &str| {
            c.sim.world.query::<(Entity, &Monster)>().iter(&c.sim.world).find(|(_, m)| m.name == name).map(|(e, _)| e)
        };
        let goblin = pick(&mut c, "goblin").unwrap();
        let rat = pick(&mut c, "rat").unwrap();
        let gold = c.sim.world.query_filtered::<Entity, With<Gold>>().iter(&c.sim.world).next().unwrap();
        for (e, p) in [goblin, rat, gold].into_iter().zip(free.iter().copied()) {
            c.sim.world.get_mut::<GridPos>(e).unwrap().0 = p;
            c.sim.world.entity_mut(e).remove::<Hidden>();
        }
        reveal(&mut c.sim.world);
        frame(&mut c, View::Top, 60).save_png(format!("{dir}/crypt_cast.png")).unwrap();
        frame(&mut c, View::Free, 2).save_png(format!("{dir}/crypt_cast_3d.png")).unwrap();
        let at = c.sim.world.get::<GridPos>(goblin).unwrap().0;
        c.sim.world.get_mut::<GridSprite>(goblin).unwrap().play_toward("attack", me_at - at);
        c.sim.world.get_mut::<GridSprite>(rat).unwrap().play_toward("attack", me_at - free[1]);
        frame(&mut c, View::Top, 13).save_png(format!("{dir}/crypt_strike.png")).unwrap();
    }

    #[test]
    fn the_goblins_change_when_their_art_file_is_saved() {
        let root = std::env::temp_dir().join(format!("crypt_art_{}", std::process::id()));
        let file = root.join("art/goblin.aeg");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/art/goblin.aeg"), &file).unwrap();
        let mut c = Crypt::new(7);
        c.art_root = root.clone();
        c.watch_art();
        // The first load is on a worker: let it finish before the save, or
        // it may read the saved file itself (no change to see then).
        let start = std::time::Instant::now();
        while c.art_watch.as_ref().is_some_and(|(a, h)| a.get(*h).is_none()) && start.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            c.watch_art();
        }
        let goblin_idle = |c: &mut Crypt| {
            let w = &mut c.sim.world;
            let (_, sprite) = w.query::<(&Monster, &GridSprite)>().iter(w).find(|(m, _)| m.name == "goblin").unwrap();
            sprite.sheet.clips["idle"].frames[0].to_text()
        };
        assert!(goblin_idle(&mut c).contains('ö'));

        // Saved in ae_paint: the head redrawn.
        let mut doc = aengine::io::load(&file).unwrap();
        for g in doc.frames.iter_mut().flat_map(|f| f.layers.iter_mut()) {
            for y in 0..g.size().y {
                for x in 0..g.size().x {
                    if let Some(cell) = g.get_mut(pt(x, y))
                        && cell.glyph == 'ö'
                    {
                        cell.glyph = 'Ö';
                    }
                }
            }
        }
        aengine::io::save(&doc, &file).unwrap();
        let f = std::fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(3)).unwrap();
        let start = std::time::Instant::now();
        while c.note.is_none() && start.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            c.watch_art();
        }
        assert_eq!(c.note.as_deref(), Some("goblin.aeg changed: the goblins are redrawn"));
        assert!(goblin_idle(&mut c).contains('Ö'), "{}", goblin_idle(&mut c));
        std::fs::remove_dir_all(&root).ok();
    }

    /// Grid view: the player, lit floor around it, unseen parts blank.
    #[test]
    fn the_goblin_drawn_in_ae_paint_is_heard() {
        let mut c = Crypt::new(7);
        c.sim.frame(1.0 / 60.0);
        let w = &mut c.sim.world;
        let gob = w
            .query::<(Entity, &Monster)>()
            .iter(w)
            .find(|(_, m)| m.name == "goblin")
            .map(|(e, _)| e)
            .expect("a goblin");
        let sheet = w.get::<GridSprite>(gob).unwrap().sheet.clone();
        assert_eq!(sheet.clips["attack"].frames.len(), 2);
        assert_eq!(sheet.clips["idle"].frames[0].to_text(), " ◣ö◢\n╱▓▓╲\n ╯╰\n");
        w.get_mut::<GridSprite>(gob).unwrap().play_once("attack");
        for _ in 0..30 {
            c.sim.frame(1.0 / 60.0);
        }
        let heard = &c.sim.world.resource::<HeardThisTurn>().0;
        assert!(heard.iter().any(|h| matches!(h, Heard::Swing { .. })), "{heard:?}");
    }

    #[test]
    fn the_grid_view_draws() {
        let mut c = Crypt::new(11);
        c.sim.frame(1.0 / 60.0);
        let me = c.player().unwrap().0;
        c.cam.set_view(Rect::new(0, 0, 60, 30));
        c.cam.look_at_tile(me);
        c.cam.snap();
        let mut s = Grid::new(60, 30);
        let e = c.sim.world.query_filtered::<Entity, With<Player>>().iter(&c.sim.world).next();
        draw_grid::<Ground>(&mut c.sim.world, &mut s, &c.cam, e, &GridStyle::default());
        assert_eq!(s.get(c.cam.tile_to_screen(me)).unwrap().glyph, '@');
        let blank = s.rect().points().filter(|p| s.get(*p).unwrap().glyph == ' ').count();
        assert!(blank > 100, "the unexplored cave is dark");
    }
}
