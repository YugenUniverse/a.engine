//! Integer grid geometry: points, rectangles and line rasterization.

use std::ops::{Add, AddAssign, Mul, Neg, Sub, SubAssign};

/// A position (or offset) on the cell grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Point {
    /// Column (right is +).
    pub x: i32,
    /// Row (down is +).
    pub y: i32,
}

/// Shorthand for [`Point::new`].
pub const fn pt(x: i32, y: i32) -> Point {
    Point::new(x, y)
}

impl Point {
    /// (0, 0).
    pub const ZERO: Point = Point::new(0, 0);
    /// One row up.
    pub const UP: Point = Point::new(0, -1);
    /// One row down.
    pub const DOWN: Point = Point::new(0, 1);
    /// One column left.
    pub const LEFT: Point = Point::new(-1, 0);
    /// One column right.
    pub const RIGHT: Point = Point::new(1, 0);

    /// The point (x, y); `pt(x, y)` is shorter.
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// |dx| + |dy|
    pub fn manhattan(self, o: Point) -> i32 {
        (self.x - o.x).abs() + (self.y - o.y).abs()
    }

    /// max(|dx|, |dy|): the number of king moves between two cells.
    pub fn chebyshev(self, o: Point) -> i32 {
        (self.x - o.x).abs().max((self.y - o.y).abs())
    }

    /// Euclidean distance.
    pub fn distance(self, o: Point) -> f32 {
        let (dx, dy) = ((self.x - o.x) as f32, (self.y - o.y) as f32);
        (dx * dx + dy * dy).sqrt()
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, o: Point) -> Point {
        pt(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Point {
    type Output = Point;
    fn sub(self, o: Point) -> Point {
        pt(self.x - o.x, self.y - o.y)
    }
}
impl AddAssign for Point {
    fn add_assign(&mut self, o: Point) {
        *self = *self + o;
    }
}
impl SubAssign for Point {
    fn sub_assign(&mut self, o: Point) {
        *self = *self - o;
    }
}
impl Neg for Point {
    type Output = Point;
    fn neg(self) -> Point {
        pt(-self.x, -self.y)
    }
}
impl Mul<i32> for Point {
    type Output = Point;
    fn mul(self, k: i32) -> Point {
        pt(self.x * k, self.y * k)
    }
}
impl From<(i32, i32)> for Point {
    fn from((x, y): (i32, i32)) -> Self {
        pt(x, y)
    }
}

/// An axis-aligned rectangle of cells. `right()`/`bottom()` are inclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Left column.
    pub x: i32,
    /// Top row.
    pub y: i32,
    /// Width in cells.
    pub w: i32,
    /// Height in cells.
    pub h: i32,
}

impl Rect {
    /// The rectangle at (x, y), `w × h`.
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// The smallest rect containing both corner points (inclusive).
    pub fn from_corners(a: Point, b: Point) -> Self {
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        Self::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1)
    }

    /// The leftmost column.
    pub fn left(&self) -> i32 {
        self.x
    }
    /// The top row.
    pub fn top(&self) -> i32 {
        self.y
    }
    /// The rightmost column inside it.
    pub fn right(&self) -> i32 {
        self.x + self.w - 1
    }
    /// The bottom row inside it.
    pub fn bottom(&self) -> i32 {
        self.y + self.h - 1
    }
    /// Its top-left corner.
    pub fn pos(&self) -> Point {
        pt(self.x, self.y)
    }
    /// Its middle cell (rounded toward the top left).
    pub fn center(&self) -> Point {
        pt(self.x + self.w / 2, self.y + self.h / 2)
    }
    /// No cells in it.
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    /// Whether `p` is inside.
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.x + self.w && p.y < self.y + self.h
    }

    /// Overlap of two rects (may be empty).
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }

    /// Shrink by `n` cells on every side (grow with negative `n`).
    pub fn inset(&self, n: i32) -> Rect {
        Rect::new(self.x + n, self.y + n, (self.w - 2 * n).max(0), (self.h - 2 * n).max(0))
    }

    /// Every cell in the rect, row by row.
    pub fn points(&self) -> impl Iterator<Item = Point> + use<> {
        let r = *self;
        (r.y..r.y + r.h.max(0)).flat_map(move |y| (r.x..r.x + r.w.max(0)).map(move |x| pt(x, y)))
    }
}

/// Bresenham line from `a` to `b`, both ends included.
pub fn line(a: Point, b: Point) -> Vec<Point> {
    let mut out = Vec::with_capacity(a.chebyshev(b) as usize + 1);
    let (dx, dy) = ((b.x - a.x).abs(), -(b.y - a.y).abs());
    let (sx, sy) = ((b.x - a.x).signum(), (b.y - a.y).signum());
    let (mut x, mut y, mut err) = (a.x, a.y, dx + dy);
    loop {
        out.push(pt(x, y));
        if x == b.x && y == b.y {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_edges_and_contains() {
        let r = Rect::new(2, 3, 4, 5);
        assert_eq!((r.right(), r.bottom()), (5, 7));
        assert!(r.contains(pt(2, 3)) && r.contains(pt(5, 7)));
        assert!(!r.contains(pt(6, 7)) && !r.contains(pt(1, 3)));
        assert_eq!(r.points().count(), 20);
    }

    #[test]
    fn rect_intersect() {
        let a = Rect::new(0, 0, 10, 10);
        assert_eq!(a.intersect(&Rect::new(5, 5, 10, 10)), Rect::new(5, 5, 5, 5));
        assert!(a.intersect(&Rect::new(20, 20, 2, 2)).is_empty());
    }

    #[test]
    fn line_endpoints_and_length() {
        let l = line(pt(0, 0), pt(5, 2));
        assert_eq!(l.first(), Some(&pt(0, 0)));
        assert_eq!(l.last(), Some(&pt(5, 2)));
        assert_eq!(l.len(), 6);
        assert_eq!(line(pt(3, 3), pt(3, 3)), vec![pt(3, 3)]);
        assert_eq!(line(pt(0, 4), pt(0, 0)).len(), 5);
    }
}
