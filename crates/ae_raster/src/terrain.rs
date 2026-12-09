//! Height fields: hills and high ground as a square grid of heights.
//!
//! One [`Heightmap`] gives the ground mesh ([`Heightmap::mesh`]), the
//! height and normal anywhere on it (to stand figures, grass and props on
//! the ground, or keep a camera above it), and the GPU ground field takes
//! it so its light follows the hills.

use glam::{Vec2, Vec3};

use crate::mesh::Mesh;

/// Heights on a square grid of `resolution × resolution` samples spanning
/// `size` world units from `origin` (min x, min z). Outside, the nearest
/// edge sample holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Heightmap {
    pub origin: Vec2,
    pub size: f32,
    pub resolution: u32,
    /// Row-major heights, z rows of x samples.
    pub heights: Vec<f32>,
}

impl Heightmap {
    /// A square of `size` centred on `center`, sampled from `f(x, z)`.
    pub fn from_fn(center: Vec2, size: f32, resolution: u32, f: impl Fn(f32, f32) -> f32) -> Self {
        let n = resolution.max(2);
        let origin = center - Vec2::splat(size / 2.0);
        let step = size / (n - 1) as f32;
        let heights =
            (0..n * n).map(|i| f(origin.x + (i % n) as f32 * step, origin.y + (i / n) as f32 * step)).collect();
        Self { origin, size, resolution: n, heights }
    }

    /// World distance between neighbouring samples.
    pub fn step(&self) -> f32 {
        self.size / (self.resolution.max(2) - 1) as f32
    }

    fn sample(&self, x: i64, z: i64) -> f32 {
        let n = self.resolution as i64;
        self.heights[(z.clamp(0, n - 1) * n + x.clamp(0, n - 1)) as usize]
    }

    /// Ground height at world `x`, `z` (bilinear between samples).
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let g = (Vec2::new(x, z) - self.origin) / self.step();
        let (i, j) = (g.x.floor(), g.y.floor());
        let (fx, fz) = (g.x - i, g.y - j);
        let (i, j) = (i as i64, j as i64);
        let a = self.sample(i, j) + (self.sample(i + 1, j) - self.sample(i, j)) * fx;
        let b = self.sample(i, j + 1) + (self.sample(i + 1, j + 1) - self.sample(i, j + 1)) * fx;
        a + (b - a) * fz
    }

    /// A point on the ground under world `x`, `z`.
    pub fn ground(&self, x: f32, z: f32) -> Vec3 {
        Vec3::new(x, self.height_at(x, z), z)
    }

    /// Upward surface normal at world `x`, `z`.
    pub fn normal_at(&self, x: f32, z: f32) -> Vec3 {
        let e = self.step();
        let dx = self.height_at(x + e, z) - self.height_at(x - e, z);
        let dz = self.height_at(x, z + e) - self.height_at(x, z - e);
        Vec3::new(-dx, 2.0 * e, -dz).normalize()
    }

    /// The ground as a smooth-shaded mesh, `div` quads per side (UVs 0..1
    /// over the whole map).
    pub fn mesh(&self, div: u32) -> Mesh {
        let mut m = Mesh::plane(self.size, div.max(1));
        let center = self.origin + Vec2::splat(self.size / 2.0);
        for v in &mut m.vertices {
            v.pos.x += center.x;
            v.pos.z += center.y;
            v.pos.y = self.height_at(v.pos.x, v.pos.z);
        }
        m.compute_normals(true);
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_interpolate_and_clamp() {
        // A plane rising 0.5 per unit along x.
        let h = Heightmap::from_fn(Vec2::ZERO, 10.0, 11, |x, _| x * 0.5);
        assert!((h.height_at(1.25, 3.0) - 0.625).abs() < 1e-5);
        assert!((h.height_at(-5.0, 0.0) + 2.5).abs() < 1e-5);
        // Past the edge: the edge height holds.
        assert!((h.height_at(9.0, 0.0) - 2.5).abs() < 1e-5);
        let n = h.normal_at(0.0, 0.0);
        assert!((n - Vec3::new(-0.5, 1.0, 0.0).normalize()).length() < 1e-4, "{n}");
    }

    #[test]
    fn mesh_lies_on_the_heights() {
        let h = Heightmap::from_fn(Vec2::new(3.0, -2.0), 8.0, 33, |x, z| (x * 0.7).sin() + (z * 0.4).cos());
        let m = h.mesh(16);
        let (lo, hi) = m.bounds();
        assert!((lo.x + 1.0).abs() < 1e-4 && (hi.x - 7.0).abs() < 1e-4 && (lo.z + 6.0).abs() < 1e-4);
        for v in &m.vertices {
            assert!((v.pos.y - h.height_at(v.pos.x, v.pos.z)).abs() < 1e-5);
            assert!(v.normal.y > 0.0);
        }
    }
}
