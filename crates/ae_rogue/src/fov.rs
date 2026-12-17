//! Field of view: symmetric shadowcasting (Albert Ford's algorithm).
//!
//! Properties: if A sees B then B sees A; walls are lit the way players
//! expect; no gaps or artifacts. Uses exact rational slopes.

use ae_core::{Array2D, Point, pt};

/// A slope `n / d` (d > 0), kept exact.
#[derive(Clone, Copy, Debug)]
struct Slope {
    n: i64,
    d: i64,
}

impl Slope {
    fn new(n: i64, d: i64) -> Self {
        Slope { n, d }
    }
}

/// `floor(depth * s + 0.5)`
fn round_ties_up(depth: i64, s: Slope) -> i64 {
    (2 * depth * s.n + s.d).div_euclid(2 * s.d)
}

/// `ceil(depth * s - 0.5)`
fn round_ties_down(depth: i64, s: Slope) -> i64 {
    -((-(2 * depth * s.n - s.d)).div_euclid(2 * s.d))
}

/// Maps (depth, col) in a quadrant back to the map.
#[derive(Clone, Copy)]
struct Quadrant {
    dir: u8,
    origin: Point,
}

impl Quadrant {
    fn transform(&self, depth: i64, col: i64) -> Point {
        let (r, c) = (depth as i32, col as i32);
        let o = self.origin;
        match self.dir {
            0 => pt(o.x + c, o.y - r), // north
            1 => pt(o.x + r, o.y + c), // east
            2 => pt(o.x + c, o.y + r), // south
            _ => pt(o.x - r, o.y + c), // west
        }
    }
}

struct Ctx<'a, O, V> {
    q: Quadrant,
    radius2: i64,
    max_depth: i64,
    opaque: &'a O,
    visit: &'a mut V,
}

impl<O: Fn(Point) -> bool, V: FnMut(Point)> Ctx<'_, O, V> {
    fn is_wall(&self, depth: i64, col: i64) -> bool {
        (self.opaque)(self.q.transform(depth, col))
    }

    fn reveal(&mut self, depth: i64, col: i64) {
        if depth * depth + col * col <= self.radius2 {
            (self.visit)(self.q.transform(depth, col));
        }
    }

    fn scan(&mut self, depth: i64, mut start: Slope, end: Slope) {
        if depth > self.max_depth {
            return;
        }
        let min_col = round_ties_up(depth, start);
        let max_col = round_ties_down(depth, end);
        let mut prev: Option<bool> = None; // Some(is_wall) of the previous tile
        for col in min_col..=max_col {
            let wall = self.is_wall(depth, col);
            // Symmetric: the tile's center lies within the start..end slopes.
            let symmetric = col * start.d >= depth * start.n && col * end.d <= depth * end.n;
            if wall || symmetric {
                self.reveal(depth, col);
            }
            if prev == Some(true) && !wall {
                start = Slope::new(2 * col - 1, 2 * depth);
            }
            if prev == Some(false) && wall {
                self.scan(depth + 1, start, Slope::new(2 * col - 1, 2 * depth));
            }
            prev = Some(wall);
        }
        if prev == Some(false) {
            self.scan(depth + 1, start, end);
        }
    }
}

/// Compute what `origin` can see within `radius`. `opaque(p)` says whether a
/// cell blocks sight (return `true` outside the map); `visit(p)` is called
/// for every visible cell, including the origin (cells may repeat).
pub fn compute(origin: Point, radius: i32, opaque: impl Fn(Point) -> bool, mut visit: impl FnMut(Point)) {
    visit(origin);
    let r = radius.max(0) as i64;
    for dir in 0..4 {
        let mut ctx =
            Ctx { q: Quadrant { dir, origin }, radius2: r * r + r, max_depth: r, opaque: &opaque, visit: &mut visit };
        ctx.scan(1, Slope::new(-1, 1), Slope::new(1, 1));
    }
}

/// Field of view stored as a map, plus what has ever been seen (fog of war).
#[derive(Clone, Debug)]
pub struct Fov {
    visible: Array2D<bool>,
    seen: Array2D<bool>,
}

impl Fov {
    /// A map of `w`×`h` cells, nothing seen yet.
    pub fn new(w: i32, h: i32) -> Self {
        Self { visible: Array2D::new(w, h, false), seen: Array2D::new(w, h, false) }
    }

    /// Recompute from `origin`. Cells outside the map count as opaque.
    pub fn update(&mut self, origin: Point, radius: i32, opaque: impl Fn(Point) -> bool) {
        self.visible.fill(false);
        let bounds = self.visible.rect();
        let (visible, seen) = (&mut self.visible, &mut self.seen);
        compute(
            origin,
            radius,
            |p| !bounds.contains(p) || opaque(p),
            |p| {
                visible.set(p, true);
                seen.set(p, true);
            },
        );
    }

    /// Whether `p` was seen by the last compute (false off the map).
    pub fn is_visible(&self, p: Point) -> bool {
        self.visible.get(p).copied().unwrap_or(false)
    }

    /// Visible now or at some point before.
    pub fn is_seen(&self, p: Point) -> bool {
        self.seen.get(p).copied().unwrap_or(false)
    }

    /// Forget everything seen (e.g. a new level).
    pub fn reset(&mut self) {
        self.visible.fill(false);
        self.seen.fill(false);
    }

    /// Every cell's visibility from the last compute.
    pub fn visible(&self) -> &Array2D<bool> {
        &self.visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ae_core::Rng;

    fn map(rows: &[&str]) -> Array2D<bool> {
        Array2D::from_fn(rows[0].len() as i32, rows.len() as i32, |p| {
            rows[p.y as usize].as_bytes()[p.x as usize] == b'#'
        })
    }

    fn render(walls: &Array2D<bool>, origin: Point, radius: i32) -> Vec<String> {
        let mut fov = Fov::new(walls.width(), walls.height());
        fov.update(origin, radius, |p| walls[p]);
        (0..walls.height())
            .map(|y| {
                (0..walls.width())
                    .map(|x| {
                        let p = pt(x, y);
                        match (p == origin, fov.is_visible(p), walls[p]) {
                            (true, _, _) => '@',
                            (_, true, true) => '#',
                            (_, true, false) => '.',
                            _ => ' ',
                        }
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn open_room_and_walls() {
        let m = map(&["#######", "#.....#", "#.....#", "#.....#", "#######"]);
        let r = render(&m, pt(3, 2), 10);
        assert_eq!(r, vec!["#######", "#.....#", "#..@..#", "#.....#", "#######"]);
    }

    #[test]
    fn pillar_casts_shadow() {
        let m = map(&["#########", "#.......#", "#..#....#", "#.......#", "#########"]);
        let r = render(&m, pt(1, 2), 10);
        // Cells straight behind the pillar are hidden.
        assert_eq!(&r[2][4..6], "  ", "{r:#?}");
        assert_eq!(&r[2][3..4], "#");
    }

    #[test]
    fn radius_limits_sight() {
        let m = Array2D::new(21, 21, false);
        let mut fov = Fov::new(21, 21);
        fov.update(pt(10, 10), 3, |p| m[p]);
        assert!(fov.is_visible(pt(13, 10)));
        assert!(!fov.is_visible(pt(14, 10)));
        assert!(!fov.is_visible(pt(13, 13)));
    }

    #[test]
    fn symmetric_on_random_maps() {
        let mut rng = Rng::new(3);
        for _ in 0..20 {
            let m = Array2D::from_fn(24, 16, |_| rng.chance(0.3));
            let floors: Vec<Point> = m.iter().filter(|(_, w)| !**w).map(|(p, _)| p).collect();
            let fovs: Vec<Fov> = floors
                .iter()
                .map(|&o| {
                    let mut f = Fov::new(24, 16);
                    f.update(o, 8, |p| m[p]);
                    f
                })
                .collect();
            for (i, a) in floors.iter().enumerate() {
                for (j, b) in floors.iter().enumerate() {
                    assert_eq!(fovs[i].is_visible(*b), fovs[j].is_visible(*a), "asymmetric between {a:?} and {b:?}");
                }
            }
        }
    }
}
