//! 2D camera: which part of a world is shown in which part of the screen.
//!
//! World coordinates are floats in tile units: tile `(i, j)` covers
//! `[i, i+1) × [j, j+1)`. The camera draws into `view`, a rectangle of grid
//! cells, so several cameras can share one screen (split screen, minimap).
//!
//! Zoom is *cells per world unit*: 1 = one tile per cell, 2 = each tile
//! spans 2×2 cells, 0.5 = each cell covers 2×2 tiles (use [`Camera2D::cell_tiles`]
//! to pick what to show). This is world zoom; the engine's output zoom
//! (font pixel scale, `Ctx::set_zoom`) is separate and applies on top.
//! The 3D camera (milestone M3) follows the same view-rectangle model.

use crate::geom::{Point, Rect, pt};

/// Smallest and largest world zoom.
pub const MIN_ZOOM: f32 = 1.0 / 16.0;
/// See `MIN_ZOOM`.
pub const MAX_ZOOM: f32 = 16.0;

#[derive(Clone, Debug)]
/// A camera over a grid world: where the screen's `view` looks, how near (zoom), following a point smoothly within a dead zone and kept inside `bounds`. `world_to_screen`, `screen_to_tile` and the like convert between them. Its shape matches the 3D cameras, so a game can move between them.
pub struct Camera2D {
    view: Rect,
    center: (f32, f32),
    target: (f32, f32),
    zoom: f32,
    target_zoom: f32,
    /// World area the camera may show; `None` = unbounded. If the world is
    /// smaller than the view along an axis, it is centered on that axis.
    pub bounds: Option<Rect>,
    /// Half-size of the dead zone in screen cells: a followed point can move
    /// this far from the view center before the camera scrolls.
    pub deadzone: (f32, f32),
    /// Position glide: 0 = instant; higher = glide (8–15 feels good).
    pub smoothing: f32,
    /// Zoom glide, same scale. Default 0: on a cell grid, in-between zooms
    /// make tiles land in uneven cell counts; smooth zoom suits pixel views.
    pub zoom_smoothing: f32,
    /// Extra offset in screen cells (screen shake). Not affected by zoom.
    pub offset: Point,
}

impl Camera2D {
    /// A camera showing `view` (screen cells), at the world origin, zoom 1.
    pub fn new(view: Rect) -> Self {
        Self {
            view,
            center: (0.0, 0.0),
            target: (0.0, 0.0),
            zoom: 1.0,
            target_zoom: 1.0,
            bounds: None,
            deadzone: (4.0, 2.0),
            smoothing: 0.0,
            zoom_smoothing: 0.0,
            offset: Point::ZERO,
        }
    }

    /// Where on the screen the camera draws.
    pub fn view(&self) -> Rect {
        self.view
    }

    /// Change the screen area (window resized, layout changed).
    pub fn set_view(&mut self, view: Rect) {
        self.view = view;
        self.target = self.clamped(self.target, self.target_zoom);
        self.center = self.clamped(self.center, self.zoom);
    }

    /// Current world point at the view center.
    pub fn center(&self) -> (f32, f32) {
        self.center
    }

    /// The zoom now (2 = each world cell drawn 2×2).
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Set the zoom target (cells per world unit), keeping the view center.
    /// (Clamped to [`MIN_ZOOM`]..=[`MAX_ZOOM`]; NaN is ignored.)
    pub fn set_zoom(&mut self, zoom: f32) {
        if zoom.is_nan() {
            return;
        }
        self.target_zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.target = self.clamped(self.target, self.target_zoom);
        self.settle();
    }

    /// Multiply the zoom by `factor`, keeping the world point under
    /// `anchor` (a screen cell, e.g. the mouse) in place. (NaN is ignored.)
    pub fn zoom_by(&mut self, factor: f32, anchor: Option<Point>) {
        if factor.is_nan() {
            return;
        }
        let new_zoom = (self.target_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        if let Some(a) = anchor {
            let world = self.screen_to_world_at(a, self.target, self.target_zoom);
            let (lx, ly) = self.lead();
            let rel = a - self.offset - self.view.pos();
            let (ox, oy) = (rel.x as f32 + 0.5 - lx, rel.y as f32 + 0.5 - ly);
            self.target = (world.0 - ox / new_zoom, world.1 - oy / new_zoom);
        }
        self.target_zoom = new_zoom;
        self.target = self.clamped(self.target, new_zoom);
        self.settle();
    }

    /// Aim the view center at a world point.
    pub fn look_at(&mut self, world: (f32, f32)) {
        self.target = self.clamped(world, self.target_zoom);
        self.settle();
    }

    /// Aim at the center of a tile.
    pub fn look_at_tile(&mut self, tile: Point) {
        self.look_at((tile.x as f32 + 0.5, tile.y as f32 + 0.5));
    }

    /// Scroll only when `world` leaves the dead zone around the view center.
    pub fn follow(&mut self, world: (f32, f32)) {
        let (dx, dy) = (self.deadzone.0 / self.target_zoom, self.deadzone.1 / self.target_zoom);
        let mut t = self.target;
        if world.0 > t.0 + dx {
            t.0 = world.0 - dx;
        } else if world.0 < t.0 - dx {
            t.0 = world.0 + dx;
        }
        if world.1 > t.1 + dy {
            t.1 = world.1 - dy;
        } else if world.1 < t.1 - dy {
            t.1 = world.1 + dy;
        }
        self.target = self.clamped(t, self.target_zoom);
        self.settle();
    }

    /// Follow a tile's center.
    pub fn follow_tile(&mut self, tile: Point) {
        self.follow((tile.x as f32 + 0.5, tile.y as f32 + 0.5));
    }

    /// Advance smoothing by `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        let step = |cur: &mut f32, target: f32, rate: f32, eps: f32| {
            if rate <= 0.0 || (*cur - target).abs() < eps {
                *cur = target;
            } else {
                *cur += (target - *cur) * (1.0 - (-rate * dt).exp());
            }
        };
        step(&mut self.zoom, self.target_zoom, self.zoom_smoothing, 0.001);
        step(&mut self.center.0, self.target.0, self.smoothing, 0.01);
        step(&mut self.center.1, self.target.1, self.smoothing, 0.01);
    }

    /// Apply instant (non-smoothed) parts right away.
    fn settle(&mut self) {
        if self.zoom_smoothing <= 0.0 {
            self.zoom = self.target_zoom;
        }
        if self.smoothing <= 0.0 {
            self.center = self.target;
        }
    }

    /// Jump straight to the targets.
    pub fn snap(&mut self) {
        self.center = self.target;
        self.zoom = self.target_zoom;
    }

    // ----- transforms ---------------------------------------------------------
    //
    // The view center sits on the middle of cell `w/2` (so centering on a tile
    // puts that tile in one cell). The world point at the view's left/top edge
    // is snapped to a multiple of 1/zoom, so cell edges fall on tile edges at
    // integer zooms and each cell covers exactly 2, 4, … tiles at 1/2, 1/4, ….

    /// Cells from the view's top-left corner to its center point.
    fn lead(&self) -> (f32, f32) {
        ((self.view.w / 2) as f32 + 0.5, (self.view.h / 2) as f32 + 0.5)
    }

    /// World point at the view's top-left corner, for a center and zoom.
    fn origin_at(&self, center: (f32, f32), zoom: f32) -> (f32, f32) {
        let (lx, ly) = self.lead();
        let snap = |v: f32| (v * zoom).round() / zoom;
        (snap(center.0 - lx / zoom), snap(center.1 - ly / zoom))
    }

    fn origin(&self) -> (f32, f32) {
        self.origin_at(self.center, self.zoom)
    }

    fn screen_to_world_at(&self, p: Point, center: (f32, f32), zoom: f32) -> (f32, f32) {
        let o = self.origin_at(center, zoom);
        let p = p - self.offset - self.view.pos();
        (o.0 + (p.x as f32 + 0.5) / zoom, o.1 + (p.y as f32 + 0.5) / zoom)
    }

    /// The screen cell showing a world point.
    pub fn world_to_screen(&self, world: (f32, f32)) -> Point {
        let o = self.origin();
        let x = ((world.0 - o.0) * self.zoom + 1e-4).floor() as i32;
        let y = ((world.1 - o.1) * self.zoom + 1e-4).floor() as i32;
        self.view.pos() + pt(x, y) + self.offset
    }

    /// The screen cell at a tile's top-left corner (where to draw it).
    pub fn tile_to_screen(&self, tile: Point) -> Point {
        self.world_to_screen((tile.x as f32, tile.y as f32))
    }

    /// The world point at the center of a screen cell.
    pub fn screen_to_world(&self, p: Point) -> (f32, f32) {
        self.screen_to_world_at(p, self.center, self.zoom)
    }

    /// The tile under a screen cell (mouse picking).
    pub fn screen_to_tile(&self, p: Point) -> Point {
        let (x, y) = self.screen_to_world(p);
        pt(x.floor() as i32, y.floor() as i32)
    }

    /// The tiles a screen cell covers: one tile when zoom ≥ 1, several when
    /// zoomed out (pick the most interesting one to draw).
    pub fn cell_tiles(&self, p: Point) -> Rect {
        let o = self.origin();
        let p = p - self.offset - self.view.pos();
        let x0 = o.0 + p.x as f32 / self.zoom;
        let y0 = o.1 + p.y as f32 / self.zoom;
        let (x1, y1) = (x0 + 1.0 / self.zoom, y0 + 1.0 / self.zoom);
        let (tx0, ty0) = ((x0 + 1e-4).floor() as i32, (y0 + 1e-4).floor() as i32);
        let (tx1, ty1) = (((x1 - 1e-4).floor() as i32).max(tx0), ((y1 - 1e-4).floor() as i32).max(ty0));
        Rect::new(tx0, ty0, tx1 - tx0 + 1, ty1 - ty0 + 1)
    }

    /// Every tile that is at least partly visible.
    pub fn visible_tiles(&self) -> Rect {
        let a = self.cell_tiles(self.view.pos() + self.offset);
        let b = self.cell_tiles(pt(self.view.right(), self.view.bottom()) + self.offset);
        Rect::from_corners(a.pos(), pt(b.right(), b.bottom()))
    }

    /// Is any part of the tile on screen?
    pub fn is_tile_visible(&self, tile: Point) -> bool {
        self.visible_tiles().contains(tile)
    }

    fn clamped(&self, c: (f32, f32), zoom: f32) -> (f32, f32) {
        let Some(b) = self.bounds else { return c };
        let (lx, ly) = self.lead();
        let axis = |c: f32, cells: i32, lead: f32, lo: i32, len: i32| {
            let (before, after) = (lead / zoom, (cells as f32 - lead) / zoom);
            let (lo, hi) = (lo as f32, (lo + len) as f32);
            if hi - lo <= before + after {
                (lo + hi) / 2.0 + (before - after) / 2.0
            } else {
                c.clamp(lo + before, hi - after)
            }
        };
        (axis(c.0, self.view.w, lx, b.x, b.w), axis(c.1, self.view.h, ly, b.y, b.h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Camera2D {
        let mut c = Camera2D::new(Rect::new(0, 0, 20, 10));
        c.bounds = Some(Rect::new(0, 0, 100, 50));
        c
    }

    #[test]
    fn round_trip_at_any_zoom() {
        let mut c = cam();
        c.look_at_tile(pt(50, 25));
        for z in [0.25, 0.5, 1.0, 2.0, 3.0] {
            c.set_zoom(z);
            for sp in [pt(0, 0), pt(7, 3), pt(19, 9)] {
                let tile = c.screen_to_tile(sp);
                assert!(c.cell_tiles(sp).contains(tile), "zoom {z} {sp:?}");
                if z >= 1.0 {
                    // The tile's top-left lands in or before this cell.
                    let back = c.tile_to_screen(tile);
                    assert!(back.x <= sp.x && back.y <= sp.y && sp.x - back.x < z.ceil() as i32 + 1);
                }
            }
        }
    }

    #[test]
    fn zoom_one_maps_tiles_to_cells() {
        let mut c = cam();
        c.look_at_tile(pt(50, 25));
        assert_eq!(c.tile_to_screen(pt(50, 25)), pt(10, 5));
        assert_eq!(c.screen_to_tile(pt(10, 5)), pt(50, 25));
        assert_eq!(c.visible_tiles(), Rect::new(40, 20, 20, 10));
        assert_eq!(c.cell_tiles(pt(3, 3)).w, 1);
    }

    #[test]
    fn zoomed_out_cells_cover_several_tiles() {
        let mut c = cam();
        c.look_at_tile(pt(50, 25));
        c.set_zoom(0.5);
        let t = c.cell_tiles(pt(4, 4));
        assert_eq!((t.w, t.h), (2, 2));
        assert_eq!(c.visible_tiles().w, 40);
    }

    #[test]
    fn deadzone_and_bounds() {
        let mut c = cam();
        c.look_at_tile(pt(50, 25));
        let before = c.center();
        c.follow_tile(pt(52, 25));
        assert_eq!(c.center(), before, "inside the dead zone");
        c.follow_tile(pt(60, 25));
        assert!(c.center().0 > before.0);
        c.look_at_tile(pt(0, 0));
        assert_eq!(c.visible_tiles().pos(), pt(0, 0), "clamped to the world");
        c.look_at_tile(pt(99, 49));
        assert_eq!(c.visible_tiles(), Rect::new(80, 40, 20, 10));
    }

    #[test]
    fn small_world_is_centered() {
        let mut c = Camera2D::new(Rect::new(0, 0, 20, 10));
        c.bounds = Some(Rect::new(0, 0, 10, 6));
        c.look_at_tile(pt(1, 1));
        assert_eq!(c.visible_tiles().pos(), pt(-5, -2), "world centered in the view");
    }

    #[test]
    fn zoom_around_anchor_keeps_point_under_cursor() {
        let mut c = cam();
        c.look_at_tile(pt(50, 25));
        let mouse = pt(15, 7);
        let before = c.screen_to_tile(mouse);
        c.zoom_by(2.0, Some(mouse));
        assert_eq!(c.screen_to_tile(mouse), before);
        c.zoom_by(0.25, Some(mouse));
        assert!(c.cell_tiles(mouse).contains(before));
    }

    #[test]
    fn view_offset_on_screen_and_shake() {
        let mut c = Camera2D::new(Rect::new(30, 5, 20, 10));
        c.look_at_tile(pt(10, 10));
        assert_eq!(c.tile_to_screen(pt(10, 10)), pt(40, 10));
        c.offset = pt(1, 0);
        assert_eq!(c.tile_to_screen(pt(10, 10)), pt(41, 10));
        assert_eq!(c.screen_to_tile(pt(41, 10)), pt(10, 10));
    }

    #[test]
    fn smoothing_glides() {
        let mut c = cam();
        c.look_at_tile(pt(20, 20));
        c.smoothing = 10.0;
        c.look_at_tile(pt(60, 25));
        c.update(0.016);
        assert!(c.center().0 > 20.5 && c.center().0 < 60.0);
        for _ in 0..300 {
            c.update(0.016);
        }
        assert_eq!(c.center(), (60.5, 25.5));
    }
}
