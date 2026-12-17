//! Colored lighting: point lights that respect walls, summed into a light map.

use ae_core::{Array2D, Cell, Grid, Point, Rgba};

use crate::fov;

/// A point light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Where the light is.
    pub pos: Point,
    /// Its colour at the centre (alpha is ignored).
    pub color: Rgba,
    /// Reach in cells.
    pub radius: f32,
    /// Brightness multiplier (1.0 = full color at the center).
    pub intensity: f32,
}

impl Light {
    /// A light at full intensity.
    pub fn new(pos: Point, color: Rgba, radius: f32) -> Self {
        Self { pos, color, radius, intensity: 1.0 }
    }
}

/// Light per cell, as linear RGB multipliers (1.0 = unchanged color).
#[derive(Clone, Debug)]
pub struct LightMap {
    light: Array2D<[f32; 3]>,
    ambient: [f32; 3],
}

impl LightMap {
    /// A dark map of `w`×`h` cells.
    pub fn new(w: i32, h: i32) -> Self {
        Self { light: Array2D::new(w, h, [0.0; 3]), ambient: [0.0; 3] }
    }

    /// Reset every cell to the ambient light.
    pub fn clear(&mut self, ambient: Rgba) {
        self.ambient = [ambient.r as f32 / 255.0, ambient.g as f32 / 255.0, ambient.b as f32 / 255.0];
        self.light.fill(self.ambient);
    }

    /// Add a light. `opaque` says which cells block it.
    pub fn add(&mut self, l: &Light, opaque: impl Fn(Point) -> bool) {
        let bounds = self.light.rect();
        let c = [
            l.color.r as f32 / 255.0 * l.intensity,
            l.color.g as f32 / 255.0 * l.intensity,
            l.color.b as f32 / 255.0 * l.intensity,
        ];
        let r = l.radius.max(0.0);
        let map = &mut self.light;
        let mut done = Array2D::new(map.width(), map.height(), false);
        fov::compute(
            l.pos,
            r.ceil() as i32,
            |p| !bounds.contains(p) || opaque(p),
            |p| {
                if done.get(p) != Some(&false) {
                    return;
                }
                done.set(p, true);
                let t = (p.distance(l.pos) / r.max(0.001)).min(1.0);
                let k = (1.0 - t) * (1.0 - t); // smooth falloff
                if let Some(v) = map.get_mut(p) {
                    for i in 0..3 {
                        v[i] += c[i] * k;
                    }
                }
            },
        );
    }

    /// The light at `p` as linear RGB (0 off the map); can exceed 1 where lights overlap.
    pub fn get(&self, p: Point) -> [f32; 3] {
        self.light.get(p).copied().unwrap_or(self.ambient)
    }

    /// Total brightness at a cell (0 = dark).
    pub fn brightness(&self, p: Point) -> f32 {
        let [r, g, b] = self.get(p);
        (r + g + b) / 3.0
    }

    /// Multiply a color by the light at `p` (light above 1.0 brightens).
    pub fn shade(&self, p: Point, c: Rgba) -> Rgba {
        let [r, g, b] = self.get(p);
        let f = |v: u8, k: f32| (v as f32 * k).round().clamp(0.0, 255.0) as u8;
        Rgba::new(f(c.r, r), f(c.g, g), f(c.b, b), c.a)
    }

    /// Light a whole grid region: every cell's fg and bg are shaded by the
    /// light at `map_origin + (cell position - screen_origin)`.
    pub fn apply(&self, grid: &mut Grid, screen_origin: Point, map_origin: Point) {
        for p in self.light.rect().points() {
            let s = p - map_origin + screen_origin;
            if let Some(cell) = grid.get_mut(s) {
                let Cell { fg, bg, .. } = *cell;
                cell.fg = self.shade(p, fg);
                cell.bg = self.shade(p, bg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ae_core::pt;

    #[test]
    fn falloff_and_walls() {
        let walls = Array2D::from_fn(11, 3, |p| p.x == 6);
        let mut lm = LightMap::new(11, 3);
        lm.clear(Rgba::BLACK);
        lm.add(&Light::new(pt(2, 1), Rgba::WHITE, 5.0), |p| walls[p]);
        assert!((lm.brightness(pt(2, 1)) - 1.0).abs() < 1e-4);
        assert!(lm.brightness(pt(3, 1)) > lm.brightness(pt(4, 1)));
        assert!(lm.brightness(pt(6, 1)) > 0.0, "the wall face is lit");
        assert_eq!(lm.brightness(pt(8, 1)), 0.0, "behind the wall stays dark");
    }

    #[test]
    fn colored_lights_add() {
        let walls = Array2D::new(5, 5, false);
        let mut lm = LightMap::new(5, 5);
        lm.clear(Rgba::rgb(10, 10, 10));
        lm.add(&Light::new(pt(2, 2), Rgba::rgb(255, 0, 0), 3.0), |p| walls[p]);
        lm.add(&Light::new(pt(2, 2), Rgba::rgb(0, 0, 255), 3.0), |p| walls[p]);
        let c = lm.shade(pt(2, 2), Rgba::WHITE);
        assert!(c.r > 250 && c.b > 250 && c.g < 20, "{c:?}");
    }
}
