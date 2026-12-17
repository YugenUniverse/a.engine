//! A generic 2D array addressed by [`Point`]: maps, visibility, light, costs.

use std::ops::{Index, IndexMut};

use crate::geom::{Point, Rect, pt};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
/// A `w × h` grid of values, row-major: a map's walls, a light map, a field of view. Out-of-bounds reads give `None`.
pub struct Array2D<T> {
    w: i32,
    h: i32,
    data: Vec<T>,
}

impl<T: Clone> Array2D<T> {
    /// `w × h` copies of `fill` (negative sizes count as 0).
    pub fn new(w: i32, h: i32, fill: T) -> Self {
        let (w, h) = (w.max(0), h.max(0));
        Self { w, h, data: vec![fill; (w * h) as usize] }
    }

    /// Sets every value to `v`.
    pub fn fill(&mut self, v: T) {
        self.data.fill(v);
    }
}

impl<T> Array2D<T> {
    /// `w × h` values made by `f` from each point.
    pub fn from_fn(w: i32, h: i32, mut f: impl FnMut(Point) -> T) -> Self {
        let (w, h) = (w.max(0), h.max(0));
        let data = Rect::new(0, 0, w, h).points().map(&mut f).collect();
        Self { w, h, data }
    }

    /// Width.
    pub fn width(&self) -> i32 {
        self.w
    }
    /// Height.
    pub fn height(&self) -> i32 {
        self.h
    }
    /// Width and height.
    pub fn size(&self) -> Point {
        pt(self.w, self.h)
    }
    /// Its area, at the origin.
    pub fn rect(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }
    /// Whether `p` is inside.
    pub fn in_bounds(&self, p: Point) -> bool {
        p.x >= 0 && p.y >= 0 && p.x < self.w && p.y < self.h
    }
    /// Every value, row-major.
    pub fn as_slice(&self) -> &[T] {
        &self.data
    }

    fn idx(&self, p: Point) -> Option<usize> {
        self.in_bounds(p).then(|| (p.y * self.w + p.x) as usize)
    }

    /// The value at `p` (`None` outside).
    pub fn get(&self, p: Point) -> Option<&T> {
        self.idx(p).map(|i| &self.data[i])
    }

    /// The value at `p`, to change (`None` outside).
    pub fn get_mut(&mut self, p: Point) -> Option<&mut T> {
        self.idx(p).map(move |i| &mut self.data[i])
    }

    /// Set a cell; out-of-bounds writes are ignored.
    pub fn set(&mut self, p: Point, v: T) {
        if let Some(c) = self.get_mut(p) {
            *c = v;
        }
    }

    /// Every cell with its position, row by row.
    pub fn iter(&self) -> impl Iterator<Item = (Point, &T)> {
        let w = self.w;
        self.data.iter().enumerate().map(move |(i, v)| (pt(i as i32 % w, i as i32 / w), v))
    }

    /// A new grid, of `f` applied to each point and value.
    pub fn map<U>(&self, mut f: impl FnMut(Point, &T) -> U) -> Array2D<U> {
        Array2D { w: self.w, h: self.h, data: self.iter().map(|(p, v)| f(p, v)).collect() }
    }
}

impl<T> Index<Point> for Array2D<T> {
    type Output = T;
    fn index(&self, p: Point) -> &T {
        self.get(p).unwrap_or_else(|| panic!("{p:?} outside {}×{}", self.w, self.h))
    }
}

impl<T> IndexMut<Point> for Array2D<T> {
    fn index_mut(&mut self, p: Point) -> &mut T {
        let (w, h) = (self.w, self.h);
        self.get_mut(p).unwrap_or_else(|| panic!("{p:?} outside {w}×{h}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let mut a = Array2D::new(3, 2, 0);
        a[pt(2, 1)] = 5;
        a.set(pt(9, 9), 1);
        assert_eq!(a.get(pt(2, 1)), Some(&5));
        assert_eq!(a.iter().filter(|(_, v)| **v == 5).map(|(p, _)| p).next(), Some(pt(2, 1)));
        let b = Array2D::from_fn(2, 2, |p| p.x + p.y * 10);
        assert_eq!(b.as_slice(), &[0, 1, 10, 11]);
        assert_eq!(b.map(|_, v| v * 2)[pt(1, 1)], 22);
    }
}
