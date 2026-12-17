//! Pathfinding: A* for one route, Dijkstra maps for "everyone walks toward /
//! away from this" (chasing, fleeing, auto-explore).

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use ae_core::{Array2D, Point, pt};

/// Which neighbors a step may go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moves {
    /// Orthogonal only.
    Four,
    /// Orthogonal and diagonal; a diagonal step costs the same as a straight one.
    Eight,
}

const DIRS8: [Point; 8] = [pt(0, -1), pt(1, 0), pt(0, 1), pt(-1, 0), pt(1, -1), pt(1, 1), pt(-1, 1), pt(-1, -1)];

impl Moves {
    /// The steps allowed: four orthogonal, then (for `Eight`) four diagonal.
    pub fn dirs(self) -> &'static [Point] {
        match self {
            Moves::Four => &DIRS8[..4],
            Moves::Eight => &DIRS8,
        }
    }

    fn heuristic(self, a: Point, b: Point) -> f32 {
        match self {
            Moves::Four => a.manhattan(b) as f32,
            Moves::Eight => a.chebyshev(b) as f32,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Node {
    f: f32,
    p: Point,
}
impl Eq for Node {}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.total_cmp(&self.f).then_with(|| (o.p.y, o.p.x).cmp(&(self.p.y, self.p.x)))
    }
}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Shortest path from `start` to `goal` on a `size` map.
///
/// `cost(p)` is the cost to enter `p` (at least 1.0), or `None` if it cannot
/// be entered. Returns the steps after `start`, ending at `goal`.
pub fn astar(
    start: Point,
    goal: Point,
    size: Point,
    moves: Moves,
    cost: impl Fn(Point) -> Option<f32>,
) -> Option<Vec<Point>> {
    let inside = |p: Point| p.x >= 0 && p.y >= 0 && p.x < size.x && p.y < size.y;
    if !inside(start) || !inside(goal) {
        return None;
    }
    if start == goal {
        return Some(Vec::new());
    }
    let mut g = Array2D::new(size.x, size.y, f32::INFINITY);
    let mut came: Array2D<Option<Point>> = Array2D::new(size.x, size.y, None);
    let mut open = BinaryHeap::new();
    g[start] = 0.0;
    open.push(Node { f: moves.heuristic(start, goal), p: start });
    while let Some(Node { p, .. }) = open.pop() {
        if p == goal {
            let mut path = vec![goal];
            let mut cur = goal;
            while let Some(prev) = came[cur] {
                if prev == start {
                    break;
                }
                path.push(prev);
                cur = prev;
            }
            path.reverse();
            return Some(path);
        }
        for &d in moves.dirs() {
            let n = p + d;
            if !inside(n) {
                continue;
            }
            let Some(c) = cost(n) else { continue };
            let ng = g[p] + c;
            if ng < g[n] {
                g[n] = ng;
                came[n] = Some(p);
                open.push(Node { f: ng + moves.heuristic(n, goal), p: n });
            }
        }
    }
    None
}

/// Distance from every cell to the nearest goal ("Dijkstra map").
#[derive(Clone, Debug)]
pub struct DijkstraMap {
    dist: Array2D<f32>,
    moves: Moves,
}

impl DijkstraMap {
    /// Distances to the nearest of `goals`. `cost` as for [`astar`].
    pub fn new(size: Point, goals: &[Point], moves: Moves, cost: impl Fn(Point) -> Option<f32>) -> Self {
        let seeds: Vec<(Point, f32)> = goals.iter().map(|&p| (p, 0.0)).collect();
        Self::from_seeds(size, &seeds, moves, cost)
    }

    /// Like [`DijkstraMap::new`] but each seed starts at its own value
    /// (lower = more attractive).
    pub fn from_seeds(size: Point, seeds: &[(Point, f32)], moves: Moves, cost: impl Fn(Point) -> Option<f32>) -> Self {
        let mut dist = Array2D::new(size.x, size.y, f32::INFINITY);
        let mut open = BinaryHeap::new();
        for &(p, v) in seeds {
            if dist.in_bounds(p) && v < dist[p] {
                dist[p] = v;
                open.push(Node { f: v, p });
            }
        }
        while let Some(Node { f, p }) = open.pop() {
            if f > dist[p] {
                continue;
            }
            for &d in moves.dirs() {
                let n = p + d;
                if !dist.in_bounds(n) {
                    continue;
                }
                let Some(c) = cost(n) else { continue };
                let nd = f + c;
                if nd < dist[n] {
                    dist[n] = nd;
                    open.push(Node { f: nd, p: n });
                }
            }
        }
        Self { dist, moves }
    }

    /// Distance at `p` (`f32::INFINITY` if unreachable or outside).
    pub fn get(&self, p: Point) -> f32 {
        self.dist.get(p).copied().unwrap_or(f32::INFINITY)
    }

    /// The neighbor that is strictly closer to a goal, if any.
    /// `free(p)` can exclude occupied cells.
    pub fn downhill(&self, p: Point, free: impl Fn(Point) -> bool) -> Option<Point> {
        let here = self.get(p);
        self.moves
            .dirs()
            .iter()
            .map(|&d| p + d)
            .filter(|&n| free(n) && self.get(n) < here)
            .min_by(|a, b| self.get(*a).total_cmp(&self.get(*b)))
    }

    /// A map for running away: walking downhill on it moves away from the
    /// goals, preferring escapes over dead ends. `bravery` around 1.2–1.6.
    pub fn flee(&self, bravery: f32, cost: impl Fn(Point) -> Option<f32>) -> DijkstraMap {
        let seeds: Vec<(Point, f32)> =
            self.dist.iter().filter(|(_, d)| d.is_finite()).map(|(p, d)| (p, -bravery * d)).collect();
        DijkstraMap::from_seeds(self.dist.size(), &seeds, self.moves, cost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walls(rows: &[&str]) -> Array2D<bool> {
        Array2D::from_fn(rows[0].len() as i32, rows.len() as i32, |p| {
            rows[p.y as usize].as_bytes()[p.x as usize] == b'#'
        })
    }

    #[test]
    fn astar_goes_around_walls() {
        let m = walls(&[".....", ".###.", ".#...", ".#.#.", "...#."]);
        let cost = |p: Point| (!m[p]).then_some(1.0);
        let path = astar(pt(0, 0), pt(2, 2), m.size(), Moves::Four, cost).unwrap();
        assert_eq!(path.last(), Some(&pt(2, 2)));
        assert_eq!(path.len(), 8); // around the top-right
        assert!(path.iter().all(|&p| !m[p]));
        let diag = astar(pt(0, 0), pt(4, 4), m.size(), Moves::Eight, cost).unwrap();
        assert!(diag.len() < 8 + 1);
        assert_eq!(astar(pt(0, 0), pt(0, 0), m.size(), Moves::Four, cost), Some(vec![]));
    }

    #[test]
    fn astar_unreachable() {
        let m = walls(&["..#..", "..#..", "..#.."]);
        assert!(astar(pt(0, 0), pt(4, 0), m.size(), Moves::Eight, |p| (!m[p]).then_some(1.0)).is_none());
    }

    #[test]
    fn dijkstra_and_flee() {
        let m = walls(&["......", "......"]);
        let cost = |p: Point| (!m[p]).then_some(1.0);
        let d = DijkstraMap::new(m.size(), &[pt(0, 0)], Moves::Eight, cost);
        assert_eq!(d.get(pt(5, 1)), 5.0);
        assert_eq!(d.downhill(pt(3, 0), |_| true), Some(pt(2, 0)));
        assert_eq!(d.downhill(pt(0, 0), |_| true), None);
        let f = d.flee(1.2, cost);
        let next = f.downhill(pt(3, 0), |_| true).unwrap();
        assert!(next.x > 3, "fleeing moves away: {next:?}");
    }
}
