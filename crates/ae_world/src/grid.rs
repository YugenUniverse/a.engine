//! Grid games in the ECS: the M2 roguelike toolkit (field of view, colored
//! light, pathfinding over a tile map, particles, the 2D camera) on
//! entities, in the same [`Sim`](crate::Sim) as 3D worlds.
//!
//! - The map is a [`GridMap<T>`] resource of the game's own tiles (any
//!   type implementing [`Tile`]: what blocks sight and movement, how it
//!   looks).
//! - Things on it have a [`GridPos`] and a [`GridGlyph`]; [`BlocksMove`]
//!   and [`BlocksSight`] mark creatures, doors, boulders.
//! - [`GridIndex`] says what's in a cell (kept by `Sim`, like the spatial
//!   index), so movement checks and "who's there" don't scan entities.
//! - A [`Viewer`] (the player, a guard) gets field of view and remembers
//!   what it saw; [`GridLight`]s light the map in color, walls casting
//!   shadow ([`GridLighting`]); [`GridParticles`] are sparks and blood.
//! - Turn-based games put their rules in the `turn` schedule and call
//!   [`Sim::turn`](crate::Sim::turn) when the player acts; vision, lights and
//!   the index are up to date after it.
//! - [`draw_grid`] draws it all through a [`Camera2D`] (zoom, follow) as
//!   the viewer perceives it.
//! - With a [`GridSpace`], entities that also have a `Transform` are placed
//!   in 3D at their cell: the same world drawn as a grid or in 3D.
//!
//! `Sim::add_grid::<MyTile>()` wires it up.

use std::collections::HashMap;

use ae_core::{Array2D, Camera2D, Cell, Grid, Point, Rgba, Rng, pt};
use ae_fx::Particles;
use ae_raster::glam::Vec3;
use ae_rogue::{Fov, Light, LightMap};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::render::Hidden;
use crate::{Time, Transform};

/// A tile of a [`GridMap`]: the game's own type (usually an enum).
pub trait Tile: Copy + Send + Sync + 'static {
    /// Blocks sight and light.
    fn opaque(&self) -> bool;
    /// Can be walked on.
    fn walkable(&self) -> bool;
    /// How it looks in full light.
    fn look(&self) -> Cell;
    /// Zoomed out, a screen cell covers several tiles and shows the most
    /// interesting one (things on them come first).
    fn interest(&self) -> i32 {
        0
    }
    /// Zoomed in, a tile spans several cells: its glyph fills them all
    /// (walls) or sits in the middle one (the rest).
    fn fills(&self) -> bool {
        self.opaque()
    }
}

/// The map: tiles in rows, `(0, 0)` top left. Change tiles through
/// `ResMut` and vision and light follow.
#[derive(Resource, Clone, Debug)]
pub struct GridMap<T: Tile> {
    /// The tiles, row by row.
    pub tiles: Array2D<T>,
}

impl<T: Tile> GridMap<T> {
    /// A map of these tiles.
    pub fn new(tiles: Array2D<T>) -> Self {
        Self { tiles }
    }

    /// Width and height in tiles.
    pub fn size(&self) -> Point {
        self.tiles.size()
    }

    /// The tile at `p` (`None` outside).
    pub fn get(&self, p: Point) -> Option<T> {
        self.tiles.get(p).copied()
    }

    /// Changes the tile at `p` (nothing outside).
    pub fn set(&mut self, p: Point, t: T) {
        self.tiles.set(p, t);
    }

    /// Outside the map counts as opaque.
    pub fn opaque(&self, p: Point) -> bool {
        self.tiles.get(p).is_none_or(|t| t.opaque())
    }

    /// Whether one can stand at `p` (outside: no).
    pub fn walkable(&self, p: Point) -> bool {
        self.tiles.get(p).is_some_and(|t| t.walkable())
    }
}

/// A position on the grid, in cells.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "(i32, i32)", into = "(i32, i32)")]
pub struct GridPos(pub Point);

impl From<(i32, i32)> for GridPos {
    fn from((x, y): (i32, i32)) -> Self {
        Self(pt(x, y))
    }
}

impl From<GridPos> for (i32, i32) {
    fn from(p: GridPos) -> Self {
        (p.0.x, p.0.y)
    }
}

/// How an entity looks on the grid: drawn over its tile, the highest `z`
/// on top. `bg` keeps the tile's background when `None`.
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "GlyphFile", into = "GlyphFile")]
pub struct GridGlyph {
    /// The character.
    pub glyph: char,
    /// Its colour.
    pub fg: Rgba,
    /// Its background (`None`: the tile's).
    pub bg: Option<Rgba>,
    /// Drawn over lower `z` in the same cell.
    pub z: i32,
}

impl GridGlyph {
    /// A glyph over the tile's background, at z 0.
    pub fn new(glyph: char, fg: Rgba) -> Self {
        Self { glyph, fg, bg: None, z: 0 }
    }

    /// The same, with its own background.
    pub fn bg(mut self, bg: Rgba) -> Self {
        self.bg = Some(bg);
        self
    }

    /// The same, at this `z`.
    pub fn z(mut self, z: i32) -> Self {
        self.z = z;
        self
    }
}

/// [`GridGlyph`] in files: colors as `"#rrggbb"`.
#[derive(Serialize, Deserialize)]
struct GlyphFile {
    glyph: char,
    fg: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bg: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    z: i32,
}

fn is_zero(z: &i32) -> bool {
    *z == 0
}

fn hex(c: Rgba) -> String {
    if c.a == 255 {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
    }
}

fn parse_hex(s: &str) -> Rgba {
    let h = s.trim_start_matches('#');
    let b = |i: usize| h.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok());
    match (b(0), b(2), b(4)) {
        (Some(r), Some(g), Some(bl)) => Rgba::new(r, g, bl, b(6).unwrap_or(255)),
        _ => Rgba::WHITE,
    }
}

impl From<GlyphFile> for GridGlyph {
    fn from(f: GlyphFile) -> Self {
        Self { glyph: f.glyph, fg: parse_hex(&f.fg), bg: f.bg.as_deref().map(parse_hex), z: f.z }
    }
}

impl From<GridGlyph> for GlyphFile {
    fn from(g: GridGlyph) -> Self {
        Self { glyph: g.glyph, fg: hex(g.fg), bg: g.bg.map(hex), z: g.z }
    }
}

/// Nothing else can step into its cell (creatures, closed doors).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlocksMove;

/// Blocks sight and light like a wall (closed doors, boulders).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlocksSight;

/// Sees: field of view out to `radius` cells, and memory of what was
/// seen (fog of war). Recomputed when it moves or the map changes.
#[derive(Component, Clone, Debug, Serialize, Deserialize)]
pub struct Viewer {
    /// How far it sees (cells).
    pub radius: i32,
    #[serde(skip)]
    fov: Option<Fov>,
    #[serde(skip)]
    stale: bool,
}

impl Viewer {
    /// Sees `radius` cells, nothing yet.
    pub fn new(radius: i32) -> Self {
        Self { radius, fov: None, stale: true }
    }

    /// In view now.
    pub fn sees(&self, p: Point) -> bool {
        self.fov.as_ref().is_some_and(|f| f.is_visible(p))
    }

    /// In view now or seen before.
    pub fn has_seen(&self, p: Point) -> bool {
        self.fov.as_ref().is_some_and(|f| f.is_seen(p))
    }

    /// Forget what was seen (a new level).
    pub fn forget(&mut self) {
        self.fov = None;
        self.stale = true;
    }

    /// Look again at the next update (after changing `radius`).
    pub fn refresh(&mut self) {
        self.stale = true;
    }
}

/// A colored light at the entity's cell; walls and [`BlocksSight`] cast
/// shadow. `flicker` (0 = steady) wobbles the radius like a flame.
#[derive(Component, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "LightFile", into = "LightFile")]
pub struct GridLight {
    /// Its colour at the centre.
    pub color: Rgba,
    /// Its reach (cells).
    pub radius: f32,
    /// Brightness (1 = its colour at the centre).
    pub intensity: f32,
    /// How much the radius wobbles (0 = steady).
    pub flicker: f32,
}

impl GridLight {
    /// A steady light at full intensity.
    pub fn new(color: Rgba, radius: f32) -> Self {
        Self { color, radius, intensity: 1.0, flicker: 0.0 }
    }

    /// The same, this bright.
    pub fn intensity(mut self, i: f32) -> Self {
        self.intensity = i;
        self
    }

    /// The same, flickering this much.
    pub fn flicker(mut self, f: f32) -> Self {
        self.flicker = f;
        self
    }
}

#[derive(Serialize, Deserialize)]
struct LightFile {
    color: String,
    radius: f32,
    #[serde(default = "one")]
    intensity: f32,
    #[serde(default)]
    flicker: f32,
}

fn one() -> f32 {
    1.0
}

impl From<LightFile> for GridLight {
    fn from(f: LightFile) -> Self {
        Self { color: parse_hex(&f.color), radius: f.radius, intensity: f.intensity, flicker: f.flicker }
    }
}

impl From<GridLight> for LightFile {
    fn from(l: GridLight) -> Self {
        Self { color: hex(l.color), radius: l.radius, intensity: l.intensity, flicker: l.flicker }
    }
}

/// The light over the map, from every [`GridLight`] (recomputed each
/// frame: lights flicker and move). Insert it to light the map; without
/// it, everything is drawn in full light.
#[derive(Resource, Clone, Debug)]
pub struct GridLighting {
    /// Light everywhere, even far from any light.
    pub ambient: Rgba,
    /// Only lights whose reach touches this area are computed (set it to
    /// the camera's view to skip the rest of a big map).
    pub area: Option<ae_core::Rect>,
    map: LightMap,
    size: Point,
}

impl GridLighting {
    /// Lighting with `ambient` everywhere, over the whole map.
    pub fn new(ambient: Rgba) -> Self {
        Self { ambient, area: None, map: LightMap::new(0, 0), size: Point::default() }
    }

    /// `c` lit as it is at `p`.
    pub fn shade(&self, p: Point, c: Rgba) -> Rgba {
        self.map.shade(p, c)
    }

    /// How bright `p` is (0 = dark, about 1 = full light).
    pub fn brightness(&self, p: Point) -> f32 {
        self.map.brightness(p)
    }
}

/// What's in each cell, kept by `Sim` from [`GridPos`] (and
/// [`BlocksMove`], [`BlocksSight`]).
#[derive(Resource, Clone, Debug, Default)]
pub struct GridIndex {
    cells: HashMap<Point, Vec<Entity>>,
    at: HashMap<Entity, (Point, bool, bool)>,
    /// Something blocking sight moved, came or went: views are stale.
    sight_changed: bool,
}

impl GridIndex {
    /// Everything at `p`.
    pub fn at(&self, p: Point) -> &[Entity] {
        self.cells.get(&p).map_or(&[], |v| v.as_slice())
    }

    /// Where `e` is.
    pub fn position(&self, e: Entity) -> Option<Point> {
        self.at.get(&e).map(|a| a.0)
    }

    /// Something at `p` blocks movement.
    pub fn blocks_move(&self, p: Point) -> bool {
        self.at(p).iter().any(|e| self.at[e].1)
    }

    /// Something at `p` blocks sight.
    pub fn blocks_sight(&self, p: Point) -> bool {
        self.at(p).iter().any(|e| self.at[e].2)
    }

    /// Entities indexed.
    pub fn len(&self) -> usize {
        self.at.len()
    }

    /// No entities indexed.
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    fn insert(&mut self, e: Entity, p: Point, moves: bool, sight: bool) {
        if let Some((old, _, was_sight)) = self.at.get(&e).copied() {
            self.sight_changed |= was_sight;
            if old != p {
                self.unlist(e, old);
                self.cells.entry(p).or_default().push(e);
            }
        } else {
            self.cells.entry(p).or_default().push(e);
        }
        self.sight_changed |= sight;
        self.at.insert(e, (p, moves, sight));
    }

    fn remove(&mut self, e: Entity) {
        if let Some((p, _, sight)) = self.at.remove(&e) {
            self.sight_changed |= sight;
            self.unlist(e, p);
        }
    }

    fn unlist(&mut self, e: Entity, p: Point) {
        if let Some(v) = self.cells.get_mut(&p) {
            v.retain(|x| *x != e);
            if v.is_empty() {
                self.cells.remove(&p);
            }
        }
    }
}

/// Can something step into `p`: walkable, nothing blocking there.
pub fn passable<T: Tile>(map: &GridMap<T>, index: &GridIndex, p: Point) -> bool {
    map.walkable(p) && !index.blocks_move(p)
}

/// Sparks, blood, smoke over the map (in tile coordinates), drawn by
/// [`draw_grid`] and advanced by `Sim`.
#[derive(Resource)]
pub struct GridParticles {
    /// The particles.
    pub particles: Particles,
    /// Where their randomness comes from.
    pub rng: Rng,
}

impl GridParticles {
    /// No particles; randomness from `seed`.
    pub fn new(seed: u64) -> Self {
        Self { particles: Particles::new(), rng: Rng::new(seed) }
    }

    /// `count` particles of `spec` at tile `at`.
    pub fn burst(&mut self, at: Point, count: usize, spec: &ae_fx::ParticleSpec) {
        self.particles.burst(at, count, spec, &mut self.rng);
    }
}

/// Where the grid lies in 3D: cell `(x, y)` is centered at `origin +
/// ((x + 0.5) * cell, 0, (y + 0.5) * cell)` (rows run along +z). Entities
/// with a [`GridPos`] and a `Transform` are moved there (their height is
/// left alone): at once when they appear, gliding when they step (a grid
/// game seen in 3D moves smoothly while its rules stay on cells).
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct GridSpace {
    /// World units a cell.
    pub cell: f32,
    /// The world position of cell (0, 0)'s corner.
    pub origin: Vec3,
    /// How fast a step glides to the new cell (per second; 0 = jump).
    pub glide: f32,
}

impl GridSpace {
    /// Cells of `cell` units from the origin, steps gliding.
    pub fn new(cell: f32) -> Self {
        Self { cell, origin: Vec3::ZERO, glide: 14.0 }
    }

    /// The center of cell `p` at height `y`.
    pub fn center(&self, p: Point, y: f32) -> Vec3 {
        self.origin + Vec3::new((p.x as f32 + 0.5) * self.cell, y, (p.y as f32 + 0.5) * self.cell)
    }

    /// The cell under `world`.
    pub fn cell_at(&self, world: Vec3) -> Point {
        let d = (world - self.origin) / self.cell;
        pt(d.x.floor() as i32, d.z.floor() as i32)
    }
}

// ----- systems (wired by Sim::add_grid) ----------------------------------------------

type Placed = (Entity, &'static GridPos, Has<BlocksMove>, Has<BlocksSight>);
type Touched = Or<(Changed<GridPos>, Added<BlocksMove>, Added<BlocksSight>)>;

/// Keeps the [`GridIndex`].
pub fn index_grid(
    mut index: ResMut<GridIndex>,
    touched: Query<Placed, Touched>,
    all: Query<Placed>,
    mut gone: RemovedComponents<GridPos>,
    mut unblocked: RemovedComponents<BlocksMove>,
    mut unsighted: RemovedComponents<BlocksSight>,
) {
    for e in gone.read() {
        index.remove(e);
    }
    for e in unblocked.read().chain(unsighted.read()) {
        if let Ok((e, p, m, s)) = all.get(e) {
            index.insert(e, p.0, m, s);
        }
    }
    for (e, p, m, s) in &touched {
        index.insert(e, p.0, m, s);
    }
}

/// Recomputes field of view where something changed.
pub fn see<T: Tile>(
    map: Option<Res<GridMap<T>>>,
    mut index: ResMut<GridIndex>,
    mut viewers: Query<(Ref<GridPos>, &mut Viewer)>,
) {
    let Some(map) = map else { return };
    let all = map.is_changed() || index.sight_changed;
    let size = map.size();
    for (pos, mut v) in &mut viewers {
        let fits = v.fov.as_ref().is_some_and(|f| f.visible().size() == size);
        if !(all || pos.is_changed() || v.stale || !fits) {
            continue;
        }
        let v = &mut *v;
        let fov = v.fov.get_or_insert_with(|| Fov::new(size.x, size.y));
        if !fits {
            *fov = Fov::new(size.x, size.y);
        }
        fov.update(pos.0, v.radius, |p| map.opaque(p) || index.blocks_sight(p));
        v.stale = false;
    }
    index.sight_changed = false;
}

/// Recomputes [`GridLighting`] from the lights.
pub fn light<T: Tile>(
    map: Option<Res<GridMap<T>>>,
    lighting: Option<ResMut<GridLighting>>,
    index: Res<GridIndex>,
    time: Res<Time>,
    lights: Query<(Entity, &GridPos, &GridLight), Without<Hidden>>,
) {
    let (Some(map), Some(mut lighting)) = (map, lighting) else { return };
    let size = map.size();
    if lighting.size != size {
        lighting.map = LightMap::new(size.x, size.y);
        lighting.size = size;
    }
    let ambient = lighting.ambient;
    let area = lighting.area;
    let t = time.elapsed() as f32;
    let lighting = &mut *lighting;
    lighting.map.clear(ambient);
    for (e, p, l) in &lights {
        let reach = l.radius.ceil() as i32 + 1;
        if area.is_some_and(|a| !a.inset(-reach).contains(p.0)) {
            continue;
        }
        let radius =
            if l.flicker > 0.0 { l.radius * ae_fx::flicker(t, e.to_bits() as u32, l.flicker) } else { l.radius };
        let light = Light { pos: p.0, color: l.color, radius, intensity: l.intensity };
        // A light inside a wall (a torch in a sconce) still lights the room.
        lighting.map.add(&light, |q| q != p.0 && (map.opaque(q) || index.blocks_sight(q)));
    }
}

/// Moves entities with a `Transform` to their cell in a [`GridSpace`].
pub fn place_in_space(space: Option<Res<GridSpace>>, time: Res<Time>, mut q: Query<(Ref<GridPos>, &mut Transform)>) {
    let Some(space) = space else { return };
    let jump = space.is_changed() || space.glide <= 0.0;
    let k = 1.0 - (-time.real_delta() * space.glide.max(0.0)).exp();
    for (p, mut t) in &mut q {
        let target = space.center(p.0, t.translation.y);
        let off = target - t.translation;
        if off.x == 0.0 && off.z == 0.0 {
            continue;
        }
        t.translation =
            if jump || p.is_added() || off.length() < 1e-3 * space.cell { target } else { t.translation + off * k };
    }
}

/// Advances [`GridParticles`] by real time (they move while a turn-based
/// game waits).
pub fn advance_particles(time: Res<Time>, particles: Option<ResMut<GridParticles>>) {
    if let Some(mut p) = particles {
        p.particles.update(time.real_delta());
    }
}

// ----- drawing ------------------------------------------------------------------------

/// How [`draw_grid`] shows memory and entities.
#[derive(Clone, Copy, Debug)]
pub struct GridStyle {
    /// Remembered tiles (seen before, not now) fade toward this color...
    pub memory: Rgba,
    /// ...keeping this much of their own color, and this bright.
    pub memory_keep: f32,
    /// See `memory_keep`.
    pub memory_brightness: f32,
    /// Entities in dim light keep at least this much of their color, so
    /// they stay readable.
    pub entity_floor: f32,
}

impl Default for GridStyle {
    fn default() -> Self {
        Self { memory: Rgba::new(40, 46, 70, 255), memory_keep: 0.25, memory_brightness: 0.6, entity_floor: 0.6 }
    }
}

/// Draw the map and what's on it into `s` through `cam` (its view rect is
/// where it goes on `s`). With a `viewer`, as it perceives it: what it
/// sees lit, what it remembers dim, entities only where it sees; without,
/// everything.
pub fn draw_grid<T: Tile>(world: &mut World, s: &mut Grid, cam: &Camera2D, viewer: Option<Entity>, style: &GridStyle) {
    let visible_tiles = cam.visible_tiles();
    // The top entity on each tile in view.
    let mut things: HashMap<Point, GridGlyph> = HashMap::new();
    let mut q = world.query_filtered::<(&GridPos, &GridGlyph), Without<Hidden>>();
    for (p, g) in q.iter(world) {
        if visible_tiles.contains(p.0) && things.get(&p.0).is_none_or(|o| g.z >= o.z) {
            things.insert(p.0, *g);
        }
    }
    let Some(map) = world.get_resource::<GridMap<T>>() else { return };
    let eye = viewer.and_then(|e| world.get::<Viewer>(e));
    let lighting = world.get_resource::<GridLighting>();
    let view = cam.view();
    let zoom = cam.zoom();
    let mid = (zoom.round() as i32 - 1) / 2;
    let shade = |p: Point, c: Rgba| lighting.map_or(c, |l| l.shade(p, c));
    for p in view.points() {
        let covered = cam.cell_tiles(p);
        let sees = |q: Point| eye.is_none_or(|v| v.sees(q));
        let tile_p = if covered.w * covered.h == 1 {
            covered.pos()
        } else {
            let score = |q: Point| match (things.get(&q), map.get(q)) {
                (Some(g), _) if sees(q) => 1000 + g.z,
                (_, Some(t)) => t.interest(),
                _ => i32::MIN,
            };
            covered.points().max_by_key(|&q| score(q)).unwrap_or(covered.pos())
        };
        let Some(tile) = map.get(tile_p) else { continue };
        if eye.is_some_and(|v| !v.has_seen(tile_p)) {
            continue;
        }
        let look = tile.look();
        let anchor = cam.tile_to_screen(tile_p);
        let main = zoom < 1.5 || p == anchor + pt(mid, mid);
        let mut glyph = if main || tile.fills() { look.glyph } else { ' ' };
        let (mut fg, mut bg);
        if !sees(tile_p) {
            let mem = |c: Rgba| style.memory.lerp(c, style.memory_keep).scale(style.memory_brightness);
            s.put(p, glyph, mem(look.fg), mem(look.bg).lerp(Rgba::BLACK, 0.6));
            continue;
        }
        fg = shade(tile_p, look.fg);
        bg = shade(tile_p, look.bg);
        if main && let Some(g) = things.get(&tile_p) {
            glyph = g.glyph;
            let lit = shade(tile_p, g.fg);
            fg = if lit.luminance() < g.fg.luminance() * style.entity_floor {
                g.fg.scale(style.entity_floor)
            } else {
                lit
            };
            if let Some(b) = g.bg {
                bg = shade(tile_p, b);
            }
        }
        s.put(p, glyph, fg, bg);
    }
    if let Some(parts) = world.get_resource::<GridParticles>() {
        parts.particles.draw_mapped(s, |x, y| {
            let p = cam.world_to_screen((x, y)) + pt(mid, mid);
            view.contains(p).then_some(p)
        });
    }
}
