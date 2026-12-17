//! a.engine navigation: where characters can walk in a 3D world, the way
//! from here to there, and agents that follow it around each other.
//!
//! - A [`NavGrid`] is the walkable ground of an area, sampled on a grid of
//!   columns (a quarter metre by default). Each column keeps every floor
//!   in it, so the ground under an arch and the arch's top are both there,
//!   on separate layers. Floors are linked to their neighbours where a
//!   character can step between them (up to the step height, nothing in
//!   the way at knee height). Each floor knows how far it is from the
//!   nearest edge (a wall, a drop), so one grid serves agents of every
//!   width. Build it from the physics scenery ([`NavGrid::from_physics`])
//!   or from any probe ([`NavGrid::build`]).
//! - [`NavGrid::path`]: A* over the floors, then pulled straight, so a way
//!   across open ground is one leg, and one round a pillar a few.
//! - A [`NavAgent`] on a character ([`ae_physics::CharacterController`])
//!   walks to its goal: it plans, follows the path, slows to arrive, and
//!   steps aside for the other characters it would meet (it looks ahead
//!   at where each is going and passes on the right). [`add_navigation`]
//!   runs it before the physics step, with the grid as the [`Navigation`]
//!   resource.
//!
//! Grid games (a roguelike's tiles) use `ae_rogue`'s A* and Dijkstra maps
//! straight on their map instead.

#![warn(missing_docs)]

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use ae_physics::{CharacterController, CharacterMove, CharacterState, Physics, PhysicsStep};
use ae_world::glam::{Vec2, Vec3, Vec3Swizzles};
use ae_world::prelude::*;

#[cfg(test)]
mod tests;

/// A floor in a [`NavGrid`] (an index).
pub type NodeId = u32;

const NONE: u32 = u32::MAX;

/// The eight neighbours of a column: four straight, then four diagonal
/// (diagonal `k` lies between straight `k - 4` and `(k - 3) % 4`).
const DIRS: [(i32, i32); 8] = [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)];

/// How a [`NavGrid`] is sampled, and what a walker can do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavSettings {
    /// Column size (m).
    pub cell: f32,
    /// The tallest walker (m): floors with less room above are left out.
    pub height: f32,
    /// The steepest walkable slope (radians).
    pub max_slope: f32,
    /// The highest step up or down between neighbouring floors (m).
    pub step: f32,
    /// Probes start this high (m, world y) and go down `depth`.
    pub top: f32,
    /// How far down probes reach (m).
    pub depth: f32,
}

impl Default for NavSettings {
    fn default() -> Self {
        Self { cell: 0.25, height: 1.7, max_slope: 45f32.to_radians(), step: 0.3, top: 50.0, depth: 100.0 }
    }
}

impl NavSettings {
    /// Matching a character controller's limits.
    pub fn for_character(c: &CharacterController) -> Self {
        Self { height: c.height, max_slope: c.max_slope, step: c.step, ..Self::default() }
    }
}

/// A floor found by a probe: its height, how much it faces up (its
/// normal's y) and the room above it (to the next solid).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Floor {
    /// The floor's height (world y).
    pub y: f32,
    /// Its normal's y: 1 is flat.
    pub up: f32,
    /// Room above it to the next solid (m).
    pub headroom: f32,
}

/// The walkable floors of an area, linked where a walker can step.
#[derive(Clone, Debug, Default)]
pub struct NavGrid {
    origin: Vec2,
    cols: i32,
    rows: i32,
    settings: NavSettings,
    /// Floors of column `c` are `start[c]..start[c + 1]`.
    start: Vec<u32>,
    column: Vec<u32>,
    y: Vec<f32>,
    /// Distance to the nearest edge (m).
    clear: Vec<f32>,
    links: Vec<[u32; 8]>,
}

impl NavGrid {
    /// Sample the fixed physics scenery over `min..max` (world xz): rays
    /// down each column find its floors, rays at knee height between
    /// neighbours find thin walls. Moving bodies (crates, characters) are
    /// left out: agents walk round them as they go.
    pub fn from_physics(phys: &Physics, min: Vec2, max: Vec2, settings: NavSettings) -> Self {
        let floors = |xz: Vec2| {
            let mut out = Vec::new();
            let mut ceiling = f32::INFINITY;
            let down = |xz: Vec2| phys.ray_hits(Vec3::new(xz.x, settings.top, xz.y), Vec3::NEG_Y, settings.depth, true);
            let mut hits = down(xz);
            if hits.is_empty() {
                // A ray straight down a heightfield's grid line can slip
                // between its triangles (parry): try a hair beside it.
                hits = down(xz + Vec2::new(1.7e-3, 1.1e-3));
            }
            for h in hits {
                if h.normal.y > 0.0 {
                    // Coming down onto a surface: a floor (if it faces up).
                    out.push(Floor { y: h.point.y, up: h.normal.y, headroom: ceiling - h.point.y });
                    ceiling = f32::INFINITY;
                } else {
                    // Leaving a solid by its underside: a ceiling for what's below.
                    ceiling = h.point.y;
                }
            }
            out
        };
        let blocked = |a: Vec3, b: Vec3| {
            let d = b - a;
            !phys.ray_hits(a, d, d.length(), true).is_empty()
        };
        Self::build(min, max, settings, floors, blocked)
    }

    /// Build from probes: `floors(xz)` lists a column's floors (any order),
    /// `blocked(a, b)` says whether something stands between two points
    /// (knee height over neighbouring floors).
    pub fn build(
        min: Vec2,
        max: Vec2,
        settings: NavSettings,
        mut floors: impl FnMut(Vec2) -> Vec<Floor>,
        mut blocked: impl FnMut(Vec3, Vec3) -> bool,
    ) -> Self {
        // (The cell everything else uses: a zero or negative one would put
        // every column at the origin.)
        let cell = settings.cell.max(1e-3);
        let settings = NavSettings { cell, ..settings };
        let size = ((max - min) / cell).ceil().max(Vec2::ONE);
        let (cols, rows) = (size.x as i32, size.y as i32);
        let mut g = NavGrid { origin: min, cols, rows, settings, ..Default::default() };
        let min_up = settings.max_slope.cos() - 1e-4;
        g.start.reserve(cols as usize * rows as usize + 1);
        // How much each floor faces up (for links along slopes).
        let mut up = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                g.start.push(g.y.len() as u32);
                let mut f = floors(g.center(c, r));
                f.retain(|f| f.up >= min_up && f.headroom >= settings.height);
                f.sort_by(|a, b| a.y.total_cmp(&b.y));
                for f in f {
                    g.y.push(f.y);
                    up.push(f.up);
                    g.column.push((r * cols + c) as u32);
                }
            }
        }
        g.start.push(g.y.len() as u32);
        // Links: to the nearest floor of each neighbour within a step (or,
        // between sloping floors, as much as the slope rises over the
        // distance: a walkable hillside isn't a staircase), with nothing in
        // the way at knee height (each pair checked once).
        let n = g.y.len();
        g.links = vec![[NONE; 8]; n];
        let knee = settings.step + 0.05;
        let max_tan = settings.max_slope.tan();
        let rise = |a: usize, b: usize, dist: f32| {
            let tilt = up[a].min(up[b]).clamp(1e-3, 1.0);
            let tan = ((1.0 - tilt * tilt).sqrt() / tilt).min(max_tan);
            settings.step.max(dist * tan * 1.25)
        };
        for a in 0..n as u32 {
            let (c, r) = g.col_row(a);
            for k in [0usize, 1, 4, 5] {
                let (nc, nr) = (c + DIRS[k].0, r + DIRS[k].1);
                if !g.inside(nc, nr) {
                    continue;
                }
                let ya = g.y[a as usize];
                let dist = if k >= 4 { cell * std::f32::consts::SQRT_2 } else { cell };
                let best = g
                    .floors(nc, nr)
                    .filter(|&b| (g.y[b as usize] - ya).abs() <= rise(a as usize, b as usize, dist))
                    .min_by(|&p, &q| (g.y[p as usize] - ya).abs().total_cmp(&(g.y[q as usize] - ya).abs()));
                let Some(b) = best else { continue };
                if blocked(g.pos(a) + Vec3::Y * knee, g.pos(b) + Vec3::Y * knee) {
                    continue;
                }
                g.links[a as usize][k] = b;
                g.links[b as usize][(k + 2) % 4 + if k >= 4 { 4 } else { 0 }] = a;
            }
        }
        g.measure_clearance();
        g
    }

    /// Each floor's distance to the nearest edge: from floors missing a
    /// neighbour, outward over the links.
    fn measure_clearance(&mut self) {
        let cell = self.settings.cell;
        let n = self.y.len();
        self.clear = vec![f32::INFINITY; n];
        let mut open = BinaryHeap::new();
        for i in 0..n {
            if self.links[i].contains(&NONE) {
                self.clear[i] = cell * 0.5;
                open.push(Open { f: cell * 0.5, n: i as u32 });
            }
        }
        while let Some(Open { f, n }) = open.pop() {
            if f > self.clear[n as usize] {
                continue;
            }
            for (k, &m) in self.links[n as usize].iter().enumerate() {
                if m == NONE {
                    continue;
                }
                let d = f + if k >= 4 { cell * std::f32::consts::SQRT_2 } else { cell };
                if d < self.clear[m as usize] {
                    self.clear[m as usize] = d;
                    open.push(Open { f: d, n: m });
                }
            }
        }
    }

    /// What the grid was built with.
    pub fn settings(&self) -> &NavSettings {
        &self.settings
    }

    /// Floors in the grid.
    pub fn len(&self) -> usize {
        self.y.len()
    }

    /// No walkable floor at all.
    pub fn is_empty(&self) -> bool {
        self.y.is_empty()
    }

    fn inside(&self, c: i32, r: i32) -> bool {
        c >= 0 && r >= 0 && c < self.cols && r < self.rows
    }

    fn center(&self, c: i32, r: i32) -> Vec2 {
        self.origin + (Vec2::new(c as f32, r as f32) + 0.5) * self.settings.cell
    }

    fn col_row(&self, n: NodeId) -> (i32, i32) {
        let i = self.column[n as usize] as i32;
        (i % self.cols, i / self.cols)
    }

    fn column_of(&self, xz: Vec2) -> (i32, i32) {
        let q = ((xz - self.origin) / self.settings.cell).floor();
        (q.x as i32, q.y as i32)
    }

    fn floors(&self, c: i32, r: i32) -> impl Iterator<Item = NodeId> + '_ {
        let (a, b) = if self.inside(c, r) {
            let i = (r * self.cols + c) as usize;
            (self.start[i], self.start[i + 1])
        } else {
            (0, 0)
        };
        a..b
    }

    /// Where a floor is: its column's centre, at its height.
    pub fn pos(&self, n: NodeId) -> Vec3 {
        let (c, r) = self.col_row(n);
        let xz = self.center(c, r);
        Vec3::new(xz.x, self.y[n as usize], xz.y)
    }

    /// How far a floor is from the nearest edge (m).
    pub fn clearance(&self, n: NodeId) -> f32 {
        self.clear[n as usize]
    }

    /// Whether a walker of `radius` fits on a floor.
    pub fn fits(&self, n: NodeId, radius: f32) -> bool {
        self.clear[n as usize] >= radius
    }

    /// The floor under `p` (feet): the one in its column nearest below it
    /// (within a step above it, for feet sunk a little).
    pub fn floor_at(&self, p: Vec3) -> Option<NodeId> {
        let (c, r) = self.column_of(p.xz());
        self.floors(c, r).filter(|&n| self.y[n as usize] <= p.y + self.settings.step).last()
    }

    /// The nearest floor to `p` a walker of `radius` fits on, within
    /// `search` metres across (its own column first).
    pub fn nearest(&self, p: Vec3, radius: f32, search: f32) -> Option<NodeId> {
        if let Some(n) = self.floor_at(p).filter(|&n| self.fits(n, radius)) {
            return Some(n);
        }
        let (c, r) = self.column_of(p.xz());
        let reach = (search / self.settings.cell).ceil() as i32;
        let mut best: Option<(f32, NodeId)> = None;
        for dr in -reach..=reach {
            for dc in -reach..=reach {
                for n in self.floors(c + dc, r + dr) {
                    if !self.fits(n, radius) {
                        continue;
                    }
                    let q = self.pos(n);
                    // Height counts double: rather the same floor than the
                    // one above or below.
                    let d = (q.xz() - p.xz()).length() + 2.0 * (q.y - p.y).abs();
                    if d <= search * 3.0 && best.is_none_or(|(b, _)| d < b) {
                        best = Some((d, n));
                    }
                }
            }
        }
        best.map(|(_, n)| n)
    }

    /// The step from `n` toward neighbour `k`, if a walker of `radius`
    /// can take it (diagonals only where both straight steps beside them
    /// are open: no cutting corners).
    fn step(&self, n: NodeId, k: usize, radius: f32) -> Option<NodeId> {
        let m = self.links[n as usize][k];
        if m == NONE || !self.fits(m, radius) {
            return None;
        }
        if k >= 4 {
            let (a, b) = (k - 4, (k - 3) % 4);
            let side = |s: usize| {
                let o = self.links[n as usize][s];
                o != NONE && self.fits(o, radius)
            };
            if !side(a) || !side(b) {
                return None;
            }
        }
        Some(m)
    }

    /// The floors from `from` to `to` (both included) a walker of `radius`
    /// can walk, by A*.
    pub fn route(&self, from: NodeId, to: NodeId, radius: f32) -> Option<Vec<NodeId>> {
        if from == to {
            return Some(vec![from]);
        }
        let n = self.y.len();
        let mut g = vec![f32::INFINITY; n];
        let mut came = vec![NONE; n];
        let goal = self.pos(to);
        let h = |m: NodeId| {
            // Octile distance across, plus the climb.
            let d = (self.pos(m) - goal).abs();
            let (a, b) = (d.x.max(d.z), d.x.min(d.z));
            a + (std::f32::consts::SQRT_2 - 1.0) * b + d.y
        };
        let mut open = BinaryHeap::new();
        g[from as usize] = 0.0;
        open.push(Open { f: h(from), n: from });
        while let Some(Open { n: m, f }) = open.pop() {
            if m == to {
                let mut out = vec![to];
                let mut cur = to;
                while came[cur as usize] != NONE {
                    cur = came[cur as usize];
                    out.push(cur);
                }
                out.reverse();
                return Some(out);
            }
            if f > g[m as usize] + h(m) + 1e-4 {
                continue; // stale entry
            }
            let pm = self.pos(m);
            for k in 0..8 {
                let Some(o) = self.step(m, k, radius) else { continue };
                let cost = g[m as usize] + pm.distance(self.pos(o));
                if cost < g[o as usize] {
                    g[o as usize] = cost;
                    came[o as usize] = m;
                    open.push(Open { f: cost + h(o), n: o });
                }
            }
        }
        None
    }

    /// Whether a walker of `radius` can go straight from floor `a` to floor
    /// `b`: every column the line crosses has a floor linked to the last.
    pub fn straight(&self, a: NodeId, b: NodeId, radius: f32) -> bool {
        let (pa, pb) = (self.pos(a).xz(), self.pos(b).xz());
        let len = pa.distance(pb);
        let steps = (len / (self.settings.cell * 0.25)).ceil().max(1.0) as i32;
        let mut cur = a;
        let mut at = self.col_row(a);
        for i in 1..=steps {
            let q = self.column_of(pa + (pb - pa) * (i as f32 / steps as f32));
            if q == at {
                continue;
            }
            let d = (q.0 - at.0, q.1 - at.1);
            let Some(k) = DIRS.iter().position(|&x| x == d) else { return false };
            let Some(next) = self.step(cur, k, radius) else { return false };
            cur = next;
            at = q;
        }
        cur == b
    }

    /// The way from `from` to `to` for a walker of `radius`: the points to
    /// walk through, after `from`, ending at `to` (or the nearest place to
    /// it a walker fits). `None`: no way there.
    pub fn path(&self, from: Vec3, to: Vec3, radius: f32) -> Option<Vec<Vec3>> {
        let search = 1.0 + radius * 2.0;
        let s = self.nearest(from, radius, search)?;
        let g = self.nearest(to, radius, search)?;
        let route = self.route(s, g, radius)?;
        // Pull it straight: from each corner, go as far down the route as a
        // straight line allows.
        let mut corners = vec![];
        let mut i = 0;
        while i + 1 < route.len() {
            let mut j = i + 1;
            while j + 1 < route.len() && self.straight(route[i], route[j + 1], radius) {
                j += 1;
            }
            corners.push(route[j]);
            i = j;
        }
        let mut out: Vec<Vec3> = corners.iter().map(|&n| self.pos(n)).collect();
        // End on `to` itself when it is on the goal's floor.
        let end = if self.floor_at(to) == Some(g) { Vec3::new(to.x, self.y[g as usize], to.z) } else { self.pos(g) };
        match out.last_mut() {
            Some(last) => *last = end,
            None => out.push(end),
        }
        Some(out)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Open {
    f: f32,
    n: u32,
}
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.total_cmp(&self.f).then_with(|| o.n.cmp(&self.n))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// The world's walkable ground, for [`NavAgent`]s.
#[derive(Resource, Clone, Debug, Default)]
pub struct Navigation(pub NavGrid);

/// Where a [`NavAgent`] is at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavStatus {
    /// No goal.
    #[default]
    Idle,
    /// Walking toward the goal.
    Moving,
    /// Within `arrive` of the goal.
    Arrived,
    /// The goal can't be reached from here.
    NoPath,
}

/// A character that walks itself to a goal along the [`Navigation`]
/// grid, stepping aside for other characters. Set `goal`; it sets the
/// character's [`CharacterMove`].
#[derive(Component, Clone, Debug)]
#[require(CharacterMove)]
pub struct NavAgent {
    /// Where to go; `None` stands still.
    pub goal: Option<Vec3>,
    /// Walking speed (m/s).
    pub speed: f32,
    /// Close enough to the goal (m).
    pub arrive: f32,
    /// Slow down within this distance of the goal (m).
    pub slow: f32,
    /// Step aside for other characters.
    pub avoid: bool,
    /// Where it is in reaching the goal (set by the navigation system).
    pub status: NavStatus,
    path: Vec<Vec3>,
    at: usize,
    planned: Option<Vec3>,
    stuck: f32,
    replan: f32,
}

impl Default for NavAgent {
    fn default() -> Self {
        Self {
            goal: None,
            speed: 1.6,
            arrive: 0.3,
            slow: 1.0,
            avoid: true,
            status: NavStatus::Idle,
            path: Vec::new(),
            at: 0,
            planned: None,
            stuck: 0.0,
            replan: 0.0,
        }
    }
}

impl NavAgent {
    /// An agent walking at `speed` m/s, with no goal.
    pub fn new(speed: f32) -> Self {
        Self { speed, ..Self::default() }
    }

    /// Arrived within `within` of the goal, slowing from `slow` away.
    pub fn arriving(mut self, within: f32, slow: f32) -> Self {
        (self.arrive, self.slow) = (within, slow);
        self
    }

    /// The same, heading for `goal`.
    pub fn going_to(mut self, goal: Vec3) -> Self {
        self.goal = Some(goal);
        self
    }

    /// The points still to walk through.
    pub fn path(&self) -> &[Vec3] {
        self.path.get(self.at..).unwrap_or(&[])
    }
}

/// Add navigation to a sim (after [`ae_physics::add_physics`]): the
/// [`Navigation`] resource (empty: put a built grid in it) and agents
/// steered before each physics step.
pub fn add_navigation(sim: &mut Sim) {
    sim.world.init_resource::<Navigation>();
    sim.add_fixed(steer_agents.before(PhysicsStep));
}

/// How far ahead (s) agents look for others they would meet.
const LOOKAHEAD: f32 = 2.0;
/// Room kept between characters beyond their radii (m).
const MARGIN: f32 = 0.2;

#[allow(clippy::type_complexity)]
fn steer_agents(
    time: Res<Time>,
    nav: Res<Navigation>,
    others: Query<(Entity, &Transform, &CharacterController, &CharacterState)>,
    mut agents: Query<(Entity, &Transform, &CharacterController, &CharacterState, &mut NavAgent, &mut CharacterMove)>,
) {
    let dt = time.delta();
    let grid = &nav.0;
    let crowd: Vec<(Entity, Vec2, f32, Vec2)> =
        others.iter().map(|(e, t, c, s)| (e, t.translation.xz(), c.radius, s.velocity.xz())).collect();
    for (me, t, ch, state, mut agent, mut mv) in &mut agents {
        let p = t.translation;
        let Some(goal) = agent.goal else {
            agent.status = NavStatus::Idle;
            agent.path.clear();
            agent.planned = None;
            mv.velocity = Vec3::ZERO;
            continue;
        };
        // Plan when the goal moved (more than a little: a goal following
        // something is replanned now and then, not every step), when
        // stuck, or every few seconds when it was out of reach.
        agent.replan -= dt;
        let moved =
            agent.planned.is_none_or(|q| q.distance(goal) > 0.5 || (q.distance(goal) > 0.05 && agent.replan <= 0.0));
        let retry = agent.status == NavStatus::NoPath && agent.replan <= 0.0;
        if moved || retry || agent.stuck > 1.0 {
            agent.planned = Some(goal);
            agent.replan = 0.5;
            agent.stuck = 0.0;
            agent.at = 0;
            let off_grid = grid.nearest(p, ch.radius, 1.0).is_none() || grid.nearest(goal, ch.radius, 1.0).is_none();
            match grid.path(p, goal, ch.radius) {
                Some(path) => {
                    agent.path = path;
                    agent.status = NavStatus::Moving;
                }
                // Off the grid (beyond the area it covers): straight there.
                None if off_grid => {
                    agent.path = vec![goal];
                    agent.status = NavStatus::Moving;
                }
                None => {
                    agent.path.clear();
                    agent.status = NavStatus::NoPath;
                    agent.replan = 2.0;
                }
            }
        }
        if agent.status != NavStatus::Moving || agent.path.is_empty() {
            mv.velocity = Vec3::ZERO;
            continue;
        }
        // On to the next corner once close to this one.
        let here = p.xz();
        while agent.at + 1 < agent.path.len() && here.distance(agent.path[agent.at].xz()) < 0.35 {
            agent.at += 1;
        }
        let target = agent.path[agent.at].xz();
        let last = agent.at + 1 == agent.path.len();
        let to = target - here;
        let dist = to.length();
        // (Someone else standing on the goal: beside them is there; it
        // doesn't push them off it.)
        let taken = last
            && crowd.iter().any(|&(e, q, r, _)| {
                e != me && q.distance(target) < r + MARGIN && q.distance(here) < ch.radius + r + MARGIN
            });
        if last && (dist < agent.arrive || taken) {
            agent.status = NavStatus::Arrived;
            mv.velocity = Vec3::ZERO;
            continue;
        }
        let speed = if last { agent.speed * (dist / agent.slow.max(1e-3)).clamp(0.25, 1.0) } else { agent.speed };
        let want = to / dist.max(1e-6) * speed;
        let v = if agent.avoid { avoid(me, here, ch.radius, want, &crowd) } else { want };
        mv.velocity = Vec3::new(v.x, 0.0, v.y);
        // Not getting anywhere (pushed against something): plan again.
        let made = state.velocity.xz().length();
        if made < speed * 0.2 && v.length() > 0.1 {
            agent.stuck += dt;
        } else {
            agent.stuck = 0.0;
        }
    }
}

/// `want` (velocity) bent around the other characters in `crowd` that a
/// walker at `p` of `radius` would meet within [`LOOKAHEAD`]: it steps
/// away from where each will be closest, passing on its right when they
/// meet head on, and keeps apart from those already close. Against one it
/// touches it never walks further in, only along or away: characters
/// don't push each other in the physics, but one that keeps walking into
/// another standing still moves it out of the way bit by bit (a fox
/// sniffing about shoved a figure metres while it talked).
fn avoid(me: Entity, p: Vec2, radius: f32, want: Vec2, crowd: &[(Entity, Vec2, f32, Vec2)]) -> Vec2 {
    let speed = want.length();
    if speed < 1e-4 {
        return want;
    }
    let ahead = want / speed;
    let right = Vec2::new(-ahead.y, ahead.x);
    let mut push = Vec2::ZERO;
    let mut touching: Vec<Vec2> = Vec::new();
    for &(e, q, r, v) in crowd {
        if e == me {
            continue;
        }
        let rel = q - p;
        let reach = radius + r + MARGIN;
        let d = rel.length();
        if d > 4.0 + reach {
            continue;
        }
        if d < radius + r + MARGIN * 0.5 && d > 1e-4 {
            touching.push(rel / d);
        }
        // Too close already: apart.
        if d < reach {
            push -= rel / d.max(1e-4) * (reach - d) / reach * speed * 2.0;
        }
        // Where it will be closest, from how we both move.
        let rv = want - v;
        let rv2 = rv.length_squared();
        if rv2 < 1e-6 {
            continue;
        }
        let t = (rel.dot(rv) / rv2).clamp(0.0, LOOKAHEAD);
        if t <= 0.0 {
            continue; // moving apart
        }
        let close = rel - rv * t;
        let miss = close.length();
        if miss >= reach {
            continue;
        }
        // Step away from the closest point; head on, to the right.
        let away = if miss > 0.05 * reach { -close / miss } else { right };
        let away = if away.dot(right) < -0.2 && miss < 0.5 * reach { right } else { away };
        let urgency = (1.0 - miss / reach) * (1.0 - t / LOOKAHEAD);
        push += away * urgency * speed * 1.5;
    }
    let v = want + push;
    // Never faster than wanted, and never straight back.
    let v = if v.length() > speed { v / v.length() * speed } else { v };
    let mut v = if v.dot(ahead) < -0.3 * speed { v - ahead * (v.dot(ahead) + 0.3 * speed) } else { v };
    for n in touching {
        let into = v.dot(n);
        if into > 0.0 {
            v -= n * into;
        }
    }
    v
}
