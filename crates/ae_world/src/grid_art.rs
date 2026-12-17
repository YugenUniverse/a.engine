//! Grid games drawn as 2D art: each tile a block of glyphs painted by the
//! game (walls with brick faces and tops, floors with pebbles, rippling
//! water), creatures as multi-cell ASCII sprites with clips (idle, walk,
//! attack…) that slide from tile to tile, face the way they go and stand
//! in front of or behind walls by row, as in a 3/4 view 2D game. The same
//! world, rules, field of view and light as [`crate::grid`]; only the
//! drawing differs.
//!
//! - [`GridArt`] says how big a tile is in cells and paints one from a
//!   [`TileSpot`] (the tile, its neighbours, a stable hash, the time).
//! - [`SpriteSheet`] holds a creature's clips (frames are `Grid`s, see
//!   [`art`]); a [`GridSprite`] plays them, [`GridSlide`] moves it
//!   smoothly. `Sim::add_grid` runs both.
//! - [`draw_grid_art`] draws it all around a focus point.

use std::collections::HashMap;
use std::sync::Arc;

use ae_core::{Cell, Grid, Point, Rect, Rgba, pt};
use ae_raster::glam::Vec2;
use bevy_ecs::prelude::*;

use crate::Time;
use crate::grid::{GridLighting, GridMap, GridParticles, GridPos, GridStyle, Tile, Viewer};
use crate::render::Hidden;

/// A tile about to be painted.
pub struct TileSpot<'a, T: Tile> {
    /// Its tile position.
    pub pos: Point,
    /// The tile.
    pub tile: T,
    /// A stable number for this position (pick variants by it, so the
    /// floor doesn't repeat and doesn't change from frame to frame).
    pub hash: u32,
    /// Seconds, for animated tiles (water, fire).
    pub time: f32,
    map: &'a GridMap<T>,
}

impl<T: Tile> TileSpot<'_, T> {
    /// The tile `d` away (`None` outside the map).
    pub fn at(&self, d: Point) -> Option<T> {
        self.map.get(self.pos + d)
    }

    /// A stable number for cell `c` of this tile, for per-cell variety.
    pub fn cell_hash(&self, c: Point) -> u32 {
        hash3(self.pos.x * 16 + c.x, self.pos.y * 16 + c.y, self.hash)
    }
}

/// Paints a tile into a grid of the tile's size.
pub type TilePainter<T> = dyn Fn(&mut Grid, &TileSpot<T>) + Send + Sync;

/// How tiles look: `tile` cells per tile, and a painter filling a grid of
/// that size for a tile (transparent cells stay black).
#[derive(Clone)]
pub struct GridArt<T: Tile> {
    /// Cells per tile (across, down).
    pub tile: Point,
    /// The painter.
    pub paint: Arc<TilePainter<T>>,
}

impl<T: Tile> GridArt<T> {
    /// Tiles of `tile` cells, painted by `paint`.
    pub fn new(tile: Point, paint: impl Fn(&mut Grid, &TileSpot<T>) + Send + Sync + 'static) -> Self {
        Self { tile, paint: Arc::new(paint) }
    }
}

fn hash3(x: i32, y: i32, seed: u32) -> u32 {
    let mut h =
        (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^ (h >> 15)
}

/// ASCII art from text rows and a color key: `rows` are the glyphs
/// (spaces are transparent), `keys` the same shape with one letter per
/// cell naming its color in `palette` (a space or unknown letter: the
/// first color). Backgrounds stay transparent; see [`art_bg`].
pub fn art(rows: &[&str], keys: &[&str], palette: &[(char, Rgba)]) -> Grid {
    art_bg(rows, keys, &[], palette)
}

/// [`art`] with backgrounds: `bg` the same shape again, a letter where a
/// cell has a solid background (a face, a filled body), a space where it
/// stays transparent. A cell with a background is drawn even if its glyph
/// is a space.
pub fn art_bg(rows: &[&str], keys: &[&str], bg: &[&str], palette: &[(char, Rgba)]) -> Grid {
    let lines = |v: &[&str]| -> Vec<Vec<char>> { v.iter().map(|r| r.chars().collect()).collect() };
    let (rows, keys, bg) = (lines(rows), lines(keys), lines(bg));
    let w = rows.iter().chain(&bg).map(|r| r.len()).max().unwrap_or(0) as i32;
    let h = rows.len().max(bg.len()) as i32;
    let mut g = Grid::transparent(w, h);
    let color = |k: char| palette.iter().find(|(c, _)| *c == k).or(palette.first()).map_or(Rgba::WHITE, |p| p.1);
    let at = |v: &Vec<Vec<char>>, x: usize, y: usize| v.get(y).and_then(|r| r.get(x)).copied().unwrap_or(' ');
    for y in 0..h as usize {
        for x in 0..w as usize {
            let (ch, k, b) = (at(&rows, x, y), at(&keys, x, y), at(&bg, x, y));
            if ch == ' ' && b == ' ' {
                continue;
            }
            let back = if b == ' ' { Rgba::TRANSPARENT } else { color(b) };
            g.put(pt(x as i32, y as i32), ch, color(k), back);
        }
    }
    g
}

/// The art turned to face the other way: columns reversed and glyphs that
/// point swapped (`/` `\`, `(` `)`, `<` `>`, `▌` `▐`…).
pub fn mirrored(g: &Grid) -> Grid {
    const PAIRS: [(char, char); 14] = [
        ('/', '\\'),
        ('(', ')'),
        ('<', '>'),
        ('[', ']'),
        ('{', '}'),
        ('▌', '▐'),
        ('╱', '╲'),
        ('╭', '╮'),
        ('╰', '╯'),
        ('┌', '┐'),
        ('└', '┘'),
        ('◄', '►'),
        ('▖', '▗'),
        ('▘', '▝'),
    ];
    let flip = |c: char| {
        PAIRS
            .iter()
            .find_map(|&(a, b)| {
                if c == a {
                    Some(b)
                } else if c == b {
                    Some(a)
                } else {
                    None
                }
            })
            .unwrap_or(c)
    };
    let mut out = Grid::transparent(g.width(), g.height());
    for p in g.rect().points() {
        let mut c = *g.get(p).expect("in the grid");
        c.glyph = flip(c.glyph);
        out.set(pt(g.width() - 1 - p.x, p.y), c);
    }
    out
}

/// A clip: frames played at `fps`, `anchor` the cell standing on the
/// tile's bottom middle (the feet).
#[derive(Clone, Debug)]
pub struct Clip {
    /// The frames.
    pub frames: Vec<Grid>,
    /// Frames a second.
    pub fps: f32,
    /// The cell standing on the tile's bottom middle.
    pub anchor: Point,
    /// Each frame's own time (s), when they differ (empty: `1 / fps` each).
    pub times: Vec<f32>,
    /// Events on frames (`"step"` on the frame a foot lands): a sprite
    /// playing the clip sends a [`SpriteEvent`] as it enters the frame.
    pub events: Vec<(usize, String)>,
    left: Vec<Grid>,
}

impl Clip {
    /// Frames drawn facing right (mirrored for left).
    pub fn new(frames: Vec<Grid>, fps: f32, anchor: Point) -> Self {
        let left = frames.iter().map(mirrored).collect();
        Self { frames, fps, anchor, times: Vec::new(), events: Vec::new(), left }
    }

    /// A tag of an [`Animation`](ae_core::Animation) (from an `.aeg` an
    /// artist drew), each frame its own time; a ping-pong tag's way back
    /// included. None if it has no such tag, or the tag holds no frame
    /// (it starts past the last frame, or ends before it starts); a tag
    /// running past the last frame stops there.
    pub fn from_animation(anim: &ae_core::Animation, tag: &str, anchor: Point) -> Option<Self> {
        let t = anim.tag(tag)?;
        let to = t.to.min(anim.frames.len().checked_sub(1)?);
        let mut order: Vec<usize> = (t.from..=to).collect();
        if order.is_empty() {
            return None;
        }
        if t.playback == ae_core::Playback::PingPong && order.len() > 2 {
            order.extend((t.from + 1..to).rev());
        }
        let frames = order.iter().map(|&i| anim.frames[i].grid.clone()).collect();
        let mut clip = Self::new(frames, 10.0, anchor);
        clip.times = order.iter().map(|&i| anim.frames[i].duration.max(1e-3)).collect();
        for (j, &i) in order.iter().enumerate() {
            clip.events.extend(anim.events_on(i).map(|e| (j, e.to_string())));
        }
        Some(clip)
    }

    /// An event on frame `i` (of this clip's frames).
    pub fn with_event(mut self, i: usize, name: &str) -> Self {
        self.events.push((i, name.into()));
        self
    }

    /// Seconds to play it once.
    pub fn length(&self) -> f32 {
        if self.times.len() == self.frames.len() && !self.times.is_empty() {
            return self.times.iter().sum();
        }
        self.frames.len() as f32 / self.fps.max(1e-3)
    }

    /// The frame showing `t` seconds in (looping).
    pub fn frame_at(&self, t: f32) -> usize {
        let n = self.frames.len().max(1);
        if self.times.len() == self.frames.len() && !self.times.is_empty() {
            let mut t = t.max(0.0) % self.length().max(1e-3);
            for (i, d) in self.times.iter().enumerate() {
                if t < *d {
                    return i;
                }
                t -= d;
            }
            return n - 1;
        }
        ((t * self.fps).max(0.0) as usize) % n
    }

    fn frame(&self, t: f32, left: bool) -> (&Grid, Point) {
        let i = self.frame_at(t);
        let g = if left { &self.left[i] } else { &self.frames[i] };
        let anchor = if left { pt(g.width() - 1 - self.anchor.x, self.anchor.y) } else { self.anchor };
        (g, anchor)
    }
}

/// A creature's clips by name. [`GridSprite`] plays `"idle"`, `"walk"`
/// while sliding to a new tile, and others on demand (`play_once`).
#[derive(Clone, Debug, Default)]
pub struct SpriteSheet {
    /// The clips by name.
    pub clips: HashMap<String, Clip>,
}

impl SpriteSheet {
    /// No clips.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds clip `name`.
    pub fn with(mut self, name: &str, clip: Clip) -> Self {
        self.clips.insert(name.into(), clip);
        self
    }

    /// A clip per tag of an [`Animation`](ae_core::Animation) ("idle",
    /// "walk", "attack"…), all standing on `anchor`.
    pub fn from_animation(anim: &ae_core::Animation, anchor: Point) -> Self {
        let mut sheet = Self::new();
        for t in &anim.tags {
            if let Some(c) = Clip::from_animation(anim, &t.name, anchor) {
                sheet.clips.insert(t.name.clone(), c);
            }
        }
        sheet
    }
}

/// Draws an entity with a [`SpriteSheet`] (instead of its `GridGlyph`) in
/// [`draw_grid_art`].
#[derive(Component, Clone)]
pub struct GridSprite {
    /// Its clips.
    pub sheet: Arc<SpriteSheet>,
    /// Facing left (the frames are mirrored). Set as it moves sideways;
    /// set it yourself to turn it.
    pub left: bool,
    time: f32,
    once: Option<(String, f32)>,
    /// Which way the one-off clip acts (an attack's target), if given.
    aim: Option<Point>,
    walking: bool,
}

impl GridSprite {
    /// Plays `sheet`, facing right, idle.
    pub fn new(sheet: Arc<SpriteSheet>) -> Self {
        Self { sheet, left: false, time: 0.0, once: None, aim: None, walking: false }
    }

    /// Play `clip` once (an attack, a hurt flinch), then go back.
    pub fn play_once(&mut self, clip: &str) {
        self.once = Some((clip.into(), 0.0));
        self.aim = None;
    }

    /// Play `clip` once toward grid direction `dir` (an attack on a
    /// neighbour): turns to face it if it's sideways. Other views of the
    /// same entity (a 3D body) can read the aim from [`Self::playing_once`].
    pub fn play_toward(&mut self, clip: &str, dir: Point) {
        self.play_once(clip);
        self.aim = Some(dir);
        if dir.x != 0 {
            self.left = dir.x < 0;
        }
    }

    /// The one-off clip playing, how far into it (seconds), and its aim.
    pub fn playing_once(&self) -> Option<(&str, f32, Option<Point>)> {
        self.once.as_ref().map(|(n, t)| (n.as_str(), *t, self.aim))
    }

    /// The clip playing now and how far into it.
    fn current(&self) -> Option<(&Clip, f32)> {
        if let Some((name, t)) = &self.once
            && let Some(c) = self.sheet.clips.get(name)
        {
            return Some((c, *t));
        }
        let name = if self.walking { "walk" } else { "idle" };
        self.sheet.clips.get(name).or_else(|| self.sheet.clips.get("idle")).map(|c| (c, self.time))
    }
}

/// Where a sprite is drawn, in tiles, sliding toward its [`GridPos`] at
/// `speed` tiles a second (a 2D game's smooth steps; rules stay on cells).
#[derive(Component, Clone, Copy, Debug)]
pub struct GridSlide {
    /// Tiles a second.
    pub speed: f32,
    pos: Option<Vec2>,
}

impl Default for GridSlide {
    fn default() -> Self {
        Self { speed: 7.0, pos: None }
    }
}

impl GridSlide {
    /// Where it's drawn now (tiles; `None` before its first frame).
    pub fn position(&self) -> Option<Vec2> {
        self.pos
    }
}

/// A [`Clip`] event a [`GridSprite`] played past (a step, a swing), and
/// where the entity stands. `Sim::add_grid` makes it a message.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct SpriteEvent {
    /// Whose sprite.
    pub entity: Entity,
    /// The clip ("walk", "attack") and the event's name.
    pub clip: String,
    /// See `clip`.
    pub name: String,
    /// The tile it stands on.
    pub at: Point,
}

impl GridSprite {
    /// The clip playing, its name and time.
    fn current_named(&self) -> Option<(&str, &Clip, f32)> {
        if let Some((name, t)) = &self.once
            && let Some(c) = self.sheet.clips.get(name)
        {
            return Some((name.as_str(), c, *t));
        }
        let name = if self.walking && self.sheet.clips.contains_key("walk") { "walk" } else { "idle" };
        self.sheet.clips.get(name).map(|c| (name, c, self.time))
    }
}

/// The events of the frames entered going from time `t0` to `t1` in `clip`
/// (once through at most).
fn entered(clip: &Clip, t0: f32, t1: f32, once: bool) -> Vec<&str> {
    if clip.events.is_empty() || t1 <= t0 {
        return Vec::new();
    }
    let n = clip.frames.len().max(1);
    let (a, b) = (clip.frame_at(t0), clip.frame_at(t1));
    // (A one-off ending past its length stays on its last frame.)
    let b = if once && t1 >= clip.length() { n - 1 } else { b };
    let wrapped = !once && t1 - t0 >= clip.length();
    let mut out = Vec::new();
    let mut i = a;
    let mut steps = 0;
    while (i != b || (wrapped && steps == 0)) && steps < n {
        i = (i + 1) % n;
        steps += 1;
        out.extend(clip.events.iter().filter(|e| e.0 == i).map(|e| e.1.as_str()));
    }
    out
}

/// Slides [`GridSlide`]s and plays [`GridSprite`]s (real time, so they
/// move while a turn-based game waits), sending their clips' events as
/// [`SpriteEvent`]s.
pub fn animate_sprites(
    time: Res<Time>,
    mut q: Query<(Entity, &GridPos, Option<&mut GridSlide>, Option<&mut GridSprite>)>,
    mut events: Option<MessageWriter<SpriteEvent>>,
) {
    let dt = time.real_delta();
    for (entity, p, slide, sprite) in &mut q {
        let target = tile_vec(p.0);
        let mut moved = Vec2::ZERO;
        if let Some(mut s) = slide {
            let now = s.pos.unwrap_or(target);
            let off = target - now;
            let step = s.speed * dt;
            let next = if off.length() <= step { target } else { now + off / off.length() * step };
            if s.pos != Some(next) {
                moved = next - now;
                s.pos = Some(next);
            }
        }
        if let Some(mut sp) = sprite {
            let sp = &mut *sp;
            // A one-off starting this frame plays its first frame's events.
            if let Some((name, t)) = &sp.once
                && *t == 0.0
                && let Some(c) = sp.sheet.clips.get(name)
                && let Some(w) = &mut events
            {
                for e in c.events.iter().filter(|e| e.0 == 0) {
                    w.write(SpriteEvent { entity, clip: name.clone(), name: e.1.clone(), at: p.0 });
                }
            }
            let before = sp.current_named().map(|(n, _, t)| (n.to_string(), t));
            sp.time += dt;
            if let Some((_, t)) = &mut sp.once {
                *t += dt;
            }
            if let (Some((name, t0)), Some(w)) = (&before, &mut events)
                && let Some((now, clip, t1)) = sp.current_named()
                && now == name
            {
                let once = sp.once.is_some();
                for e in entered(clip, *t0, t1, once) {
                    w.write(SpriteEvent { entity, clip: name.clone(), name: e.to_string(), at: p.0 });
                }
            }
            if let Some((name, t)) = &mut sp.once
                && sp.sheet.clips.get(name.as_str()).is_none_or(|c| *t >= c.length())
            {
                sp.once = None;
            }
            let walking = moved != Vec2::ZERO;
            if walking != sp.walking {
                sp.walking = walking;
            }
            if moved.x.abs() > 1e-4 {
                let left = moved.x < 0.0;
                if sp.left != left {
                    sp.left = left;
                }
            }
        }
    }
}

fn tile_vec(p: Point) -> Vec2 {
    Vec2::new(p.x as f32, p.y as f32)
}

/// Light at a point between tile centers (tile units), blended from the
/// four tiles around it, so light fades smoothly across a tile's cells.
fn shade_between(l: &GridLighting, x: f32, y: f32, c: Rgba) -> Rgba {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |dx: i32, dy: i32| l.shade(pt(x0 as i32 + dx, y0 as i32 + dy), c);
    let top = at(0, 0).lerp(at(1, 0), fx);
    let bottom = at(0, 1).lerp(at(1, 1), fx);
    top.lerp(bottom, fy)
}

/// Draw the map as art and its sprites into `view`, centered on `focus`
/// (in tiles, e.g. the hero's slide position). With a `viewer`, as it
/// perceives it (see [`crate::grid::draw_grid`]). Entities without a
/// [`GridSprite`] are drawn by their `GridGlyph`, one cell.
pub fn draw_grid_art<T: Tile>(
    world: &mut World,
    s: &mut Grid,
    view: Rect,
    focus: Vec2,
    art: &GridArt<T>,
    viewer: Option<Entity>,
    style: &GridStyle,
) {
    let (tw, th) = (art.tile.x.max(1), art.tile.y.max(1));
    let time = world.resource::<Time>().elapsed() as f32;
    // Screen cell of tile (0, 0)'s top left, the focus tile's center at
    // the view's center.
    let center = Vec2::new(view.x as f32 + view.w as f32 / 2.0, view.y as f32 + view.h as f32 / 2.0);
    let ox = (center.x - (focus.x + 0.5) * tw as f32).round() as i32;
    let oy = (center.y - (focus.y + 0.5) * th as f32).round() as i32;
    let tiles = Rect::from_corners(
        pt((view.x - ox).div_euclid(tw) - 1, (view.y - oy).div_euclid(th) - 1),
        pt((view.right() - ox).div_euclid(tw) + 1, (view.bottom() - oy).div_euclid(th) + 3),
    );

    // Sprites by the row they stand in (the lower row while crossing).
    struct Drawn {
        frame: Grid,
        at: Point,
        tile: Point,
    }
    let mut by_row: HashMap<i32, Vec<Drawn>> = HashMap::new();
    let mut glyphs: Vec<(Point, Vec2, crate::grid::GridGlyph)> = Vec::new();
    {
        let mut q = world.query_filtered::<(&GridPos, Option<&GridSlide>, Option<&GridSprite>, Option<&crate::grid::GridGlyph>), Without<Hidden>>();
        for (p, slide, sprite, glyph) in q.iter(world) {
            let pos = slide.and_then(|s| s.pos).unwrap_or(tile_vec(p.0));
            if !tiles.contains(pt(pos.x as i32, pos.y as i32)) {
                continue;
            }
            // (A clip without frames draws as the glyph.)
            let playing =
                sprite.and_then(|s| s.current().filter(|(c, _)| !c.frames.is_empty()).map(|(c, t)| (c, t, s.left)));
            match playing {
                Some((clip, t, left)) => {
                    let (frame, anchor) = clip.frame(t, left);
                    let feet = pt(
                        ox + (pos.x * tw as f32).round() as i32 + tw / 2,
                        oy + (pos.y * th as f32).round() as i32 + th - 1,
                    );
                    by_row.entry(pos.y.ceil() as i32).or_default().push(Drawn {
                        frame: frame.clone(),
                        at: feet - anchor,
                        tile: p.0,
                    });
                }
                None => {
                    if let Some(g) = glyph {
                        glyphs.push((p.0, pos, *g));
                    }
                }
            }
        }
    }
    let Some(map) = world.get_resource::<GridMap<T>>() else { return };
    let eye = viewer.and_then(|e| world.get::<Viewer>(e));
    let lighting = world.get_resource::<GridLighting>();
    let sees = |q: Point| eye.is_none_or(|v| v.sees(q));
    let lit = |x: f32, y: f32, c: Rgba| lighting.map_or(c, |l| shade_between(l, x, y, c));
    let memory = |c: Rgba| style.memory.lerp(c, style.memory_keep).scale(style.memory_brightness);
    let mut scratch = Grid::transparent(tw, th);

    for ty in tiles.top()..=tiles.bottom() {
        for tx in tiles.left()..=tiles.right() {
            let p = pt(tx, ty);
            let Some(tile) = map.get(p) else { continue };
            if eye.is_some_and(|v| !v.has_seen(p)) {
                continue;
            }
            scratch.fill(scratch.rect(), Cell::TRANSPARENT);
            let spot = TileSpot { pos: p, tile, hash: hash3(p.x, p.y, 0x51ed), time, map };
            (art.paint)(&mut scratch, &spot);
            let visible = sees(p);
            for c in scratch.rect().points() {
                let cell = *scratch.get(c).expect("in the tile");
                if cell.bg.a == 0 && cell.glyph == ' ' {
                    continue;
                }
                let at = pt(ox + tx * tw + c.x, oy + ty * th + c.y);
                if !view.contains(at) {
                    continue;
                }
                let (fg, bg) = if visible {
                    // Light sampled where the cell is inside the tile.
                    let lx = tx as f32 + (c.x as f32 + 0.5) / tw as f32 - 0.5;
                    let ly = ty as f32 + (c.y as f32 + 0.5) / th as f32 - 0.5;
                    (lit(lx, ly, cell.fg), lit(lx, ly, cell.bg))
                } else {
                    (memory(cell.fg), memory(cell.bg).lerp(Rgba::BLACK, 0.6))
                };
                s.put(at, cell.glyph, fg, bg);
            }
        }
        // What stands in this row, over its tiles and the rows behind.
        for d in by_row.remove(&ty).unwrap_or_default() {
            if !sees(d.tile) {
                continue;
            }
            for c in d.frame.rect().points() {
                let cell = *d.frame.get(c).expect("in the frame");
                let at = d.at + c;
                if (cell.glyph == ' ' && cell.bg.a == 0) || !view.contains(at) {
                    continue;
                }
                let (lx, ly) = (d.tile.x as f32, d.tile.y as f32);
                let fg = lit(lx, ly, cell.fg);
                let fg = if fg.luminance() < cell.fg.luminance() * style.entity_floor {
                    cell.fg.scale(style.entity_floor)
                } else {
                    fg
                };
                let bg = if cell.bg.a > 0 { lit(lx, ly, cell.bg) } else { s.get(at).map_or(Rgba::BLACK, |o| o.bg) };
                s.put(at, cell.glyph, fg, bg);
            }
        }
    }
    // One-cell things (no sprite): in the middle of their tile.
    for (tile, pos, g) in glyphs {
        if !sees(tile) {
            continue;
        }
        let at = pt(ox + (pos.x * tw as f32).round() as i32 + tw / 2, oy + (pos.y * th as f32).round() as i32 + th / 2);
        if view.contains(at) {
            let bg = s.get(at).map_or(Rgba::BLACK, |o| o.bg);
            s.put(at, g.glyph, lit(tile.x as f32, tile.y as f32, g.fg), g.bg.unwrap_or(bg));
        }
    }
    if let Some(parts) = world.get_resource::<GridParticles>() {
        parts.particles.draw_mapped(s, |x, y| {
            let at = pt(ox + (x * tw as f32) as i32, oy + (y * th as f32) as i32);
            view.contains(at).then_some(at)
        });
    }
}
