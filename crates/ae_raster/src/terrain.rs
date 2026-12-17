//! Height fields: hills and high ground as a square grid of heights.
//!
//! One [`Heightmap`] gives the ground mesh ([`Heightmap::mesh`]), the
//! height and normal anywhere on it (to stand figures, grass and props on
//! the ground, or keep a camera above it), and the GPU ground field takes
//! it so its light follows the hills.
//!
//! Terrain surfaces: [`Heightmap::splat_mesh`] writes up to four layer
//! weights (grass, dirt, rock, sand…) into the mesh's vertex colors, from
//! any rule (height, slope, noise, a painted map); a material with
//! [`crate::Splat`] layers then gives each glyph cell one layer's glyphs and
//! color, so the boundary between grass and rock reads in the glyphs.
//! Holes ([`Heightmap::dig`]) leave the mesh open for wells, pits and cave
//! mouths.

use glam::{Vec2, Vec3, Vec4};

use crate::mesh::Mesh;

/// Heights on a square grid of `resolution × resolution` samples spanning
/// `size` world units from `origin` (min x, min z). Outside, the nearest
/// edge sample holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Heightmap {
    /// The minimum corner (x, z).
    pub origin: Vec2,
    /// The width it spans (world units).
    pub size: f32,
    /// Samples a side.
    pub resolution: u32,
    /// Row-major heights, z rows of x samples.
    pub heights: Vec<f32>,
    /// Holes, one per sample like `heights` (empty = none): the mesh leaves
    /// out every quad touching one ([`Heightmap::dig`]).
    pub holes: Vec<bool>,
}

impl Heightmap {
    /// A square of `size` centred on `center`, sampled from `f(x, z)`.
    pub fn from_fn(center: Vec2, size: f32, resolution: u32, f: impl Fn(f32, f32) -> f32) -> Self {
        let n = resolution.max(2);
        let origin = center - Vec2::splat(size / 2.0);
        let step = size / (n - 1) as f32;
        let heights =
            (0..n * n).map(|i| f(origin.x + (i % n) as f32 * step, origin.y + (i / n) as f32 * step)).collect();
        Self { origin, size, resolution: n, heights, holes: Vec::new() }
    }

    /// Open a round hole of `radius` around world `x`, `z` (a well, a pit,
    /// a cave mouth). The heights stay, so the rim keeps its shape.
    pub fn dig(&mut self, x: f32, z: f32, radius: f32) {
        let n = self.resolution as usize;
        if self.holes.len() != n * n {
            self.holes = vec![false; n * n];
        }
        let step = self.step();
        let origin = self.origin;
        for (i, hole) in self.holes.iter_mut().enumerate() {
            let p = origin + Vec2::new((i % n) as f32, (i / n) as f32) * step;
            if p.distance(Vec2::new(x, z)) <= radius {
                *hole = true;
            }
        }
    }

    /// Is there a hole at world `x`, `z` (the nearest sample)?
    pub fn is_hole(&self, x: f32, z: f32) -> bool {
        if self.holes.is_empty() {
            return false;
        }
        let n = self.resolution as i64;
        let g = ((Vec2::new(x, z) - self.origin) / self.step()).round();
        let (i, j) = (g.x as i64, g.y as i64);
        (0..n).contains(&i) && (0..n).contains(&j) && self.holes[(j * n + i) as usize]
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
        if !self.holes.is_empty() {
            let open: Vec<bool> = m.vertices.iter().map(|v| self.is_hole(v.pos.x, v.pos.z)).collect();
            let kept: Vec<u32> = m
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|t| !t.iter().any(|&i| open[i as usize]))
                .flatten()
                .copied()
                .collect();
            m.indices = kept;
        }
        m.compute_normals(true);
        m
    }

    /// The ground mesh with terrain layer weights in its vertex colors, for
    /// a material with [`crate::Splat`] layers. `weights(position, normal)`
    /// gives the four layers' weights (normalized here; all zero means the
    /// first layer): rules by height (`position.y`), slope (`normal.y`,
    /// 1 flat, 0 a cliff), noise or a painted map.
    pub fn splat_mesh(&self, div: u32, weights: impl Fn(Vec3, Vec3) -> Vec4) -> Mesh {
        let mut m = self.mesh(div);
        for v in &mut m.vertices {
            v.color = splat_color(weights(v.pos, v.normal));
        }
        m
    }
}

/// Ground heights anywhere: a [`Heightmap`], or any function of `x`, `z`
/// (an endless procedural land). Terrain chunks, things standing on the
/// ground and the ground field all read one.
pub trait HeightField: Send + Sync {
    /// The ground's height at (x, z).
    fn height_at(&self, x: f32, z: f32) -> f32;

    /// Is there a hole at `x`, `z`? (No, unless the field says so.)
    fn is_hole(&self, _x: f32, _z: f32) -> bool {
        false
    }

    /// Upward normal from the heights `e` apart around `x`, `z`.
    fn normal_at(&self, x: f32, z: f32, e: f32) -> Vec3 {
        let dx = self.height_at(x + e, z) - self.height_at(x - e, z);
        let dz = self.height_at(x, z + e) - self.height_at(x, z - e);
        Vec3::new(-dx, 2.0 * e, -dz).normalize()
    }
}

impl HeightField for Heightmap {
    fn height_at(&self, x: f32, z: f32) -> f32 {
        Heightmap::height_at(self, x, z)
    }

    fn is_hole(&self, x: f32, z: f32) -> bool {
        Heightmap::is_hole(self, x, z)
    }
}

impl<F: Fn(f32, f32) -> f32 + Send + Sync> HeightField for F {
    fn height_at(&self, x: f32, z: f32) -> f32 {
        self(x, z)
    }
}

/// One square of terrain from `corner` (min x, min z), `size` across with
/// `div` quads a side, in world coordinates (draw it with an identity
/// transform: glyphs, textures and light then run on across chunks).
/// Normals come from the field, so neighbours shade alike at their seam
/// whatever their detail. A `skirt` hangs that far down from the edges,
/// hiding the cracks where a fine chunk meets a coarse one. UVs are world
/// metres. With `weights`, the vertex colors hold splat weights as in
/// [`Heightmap::splat_mesh`].
pub fn chunk_mesh(
    field: &dyn HeightField,
    corner: Vec2,
    size: f32,
    div: u32,
    skirt: f32,
    weights: Option<&dyn Fn(Vec3, Vec3) -> Vec4>,
) -> Mesh {
    let n = div.max(1);
    let step = size / n as f32;
    // Normals sampled the same way at every detail (neighbours of
    // different detail shade alike along their seam).
    let e = (size / 64.0).max(0.05);
    let mut m = Mesh::default();
    let vertex = |x: f32, z: f32, drop: f32| {
        let p = Vec3::new(x, field.height_at(x, z) - drop, z);
        let normal = field.normal_at(x, z, e);
        let color = weights.map_or(Vec3::ONE, |w| splat_color(w(p + Vec3::Y * drop, normal)));
        crate::Vertex { color, ..crate::Vertex::new(p, normal).with_uv(Vec2::new(x, z)) }
    };
    let row = n + 1;
    for j in 0..=n {
        for i in 0..=n {
            m.vertices.push(vertex(corner.x + i as f32 * step, corner.y + j as f32 * step, 0.0));
        }
    }
    let at = |i: u32, j: u32| j * row + i;
    for j in 0..n {
        for i in 0..n {
            let c = Vec2::new(corner.x + (i as f32 + 0.5) * step, corner.y + (j as f32 + 0.5) * step);
            if field.is_hole(c.x, c.y) {
                continue;
            }
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
            m.indices.extend([a, c, b, b, c, d]);
        }
    }
    if skirt > 0.0 {
        // Each edge, walked so the skirt faces out: top vertex, then one
        // dropped below it.
        let edges: [Vec<(u32, u32)>; 4] = [
            (0..=n).map(|i| (i, 0)).collect(),
            (0..=n).map(|j| (n, j)).collect(),
            (0..=n).rev().map(|i| (i, n)).collect(),
            (0..=n).rev().map(|j| (0, j)).collect(),
        ];
        for edge in edges {
            let base = m.vertices.len() as u32;
            for &(i, j) in &edge {
                let top = m.vertices[at(i, j) as usize];
                let x = top.pos.x;
                let z = top.pos.z;
                m.vertices.push(top);
                m.vertices.push(crate::Vertex { pos: Vec3::new(x, top.pos.y - skirt, z), ..top });
            }
            for k in 0..edge.len() as u32 - 1 {
                let (t0, b0, t1, b1) = (base + 2 * k, base + 2 * k + 1, base + 2 * k + 2, base + 2 * k + 3);
                m.indices.extend([t0, t1, b0, b0, t1, b1]);
            }
        }
    }
    m
}

/// Four layer weights as a vertex color for [`crate::Splat`]: normalized,
/// the first layer implied (`1 - r - g - b`).
pub fn splat_color(w: Vec4) -> Vec3 {
    let w = w.max(Vec4::ZERO);
    let sum = w.x + w.y + w.z + w.w;
    if sum <= 1e-6 {
        return Vec3::ZERO;
    }
    Vec3::new(w.y, w.z, w.w) / sum
}

/// 0 below `lo`, 1 above `hi`, smooth between: for splat rules
/// (`smooth_band(n.y, 0.6, 0.8)` = flat enough for grass).
pub fn smooth_band(x: f32, lo: f32, hi: f32) -> f32 {
    let t = ((x - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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

    #[test]
    fn chunks_meet_at_their_seams() {
        let hills = |x: f32, z: f32| (x * 0.3).sin() * 2.0 + (z * 0.2).cos();
        let fine = chunk_mesh(&hills, Vec2::new(0.0, 0.0), 16.0, 32, 0.0, None);
        let coarse = chunk_mesh(&hills, Vec2::new(16.0, 0.0), 16.0, 4, 2.0, None);
        assert_eq!(fine.triangle_count(), 32 * 32 * 2);
        // The shared edge x = 16: both lie on the field there, with the
        // same normal.
        for m in [&fine, &coarse] {
            for v in m.vertices.iter().filter(|v| (v.pos.x - 16.0).abs() < 1e-4 && v.pos.y > -5.0) {
                let on = hills(v.pos.x, v.pos.z);
                assert!((v.pos.y - on).abs() < 1e-4 || (v.pos.y - (on - 2.0)).abs() < 1e-4, "{}", v.pos);
            }
        }
        let n = |m: &Mesh| m.vertices.iter().find(|v| (v.pos.x - 16.0).abs() < 1e-4 && v.pos.z == 0.0).unwrap().normal;
        assert!((n(&fine) - n(&coarse)).length() < 1e-5);
        // The skirt hangs below the edge, facing out.
        let (lo, _) = coarse.bounds();
        assert!(lo.y < hills(16.0, 0.0).min(hills(32.0, 16.0)) - 1.0);
        // World UVs.
        assert_eq!(coarse.vertices[0].uv, Vec2::new(16.0, 0.0));
    }

    #[test]
    fn holes_leave_the_mesh_open() {
        let mut h = Heightmap::from_fn(Vec2::ZERO, 10.0, 41, |_, _| 0.0);
        let whole = h.mesh(20).triangle_count();
        h.dig(1.0, -2.0, 1.0);
        assert!(h.is_hole(1.0, -2.0) && h.is_hole(1.5, -2.0) && !h.is_hole(3.0, -2.0));
        let m = h.mesh(20);
        assert!(m.triangle_count() < whole);
        // No triangle reaches into the hole.
        for t in m.indices.as_chunks::<3>().0 {
            for &i in t {
                let p = m.vertices[i as usize].pos;
                assert!(Vec2::new(p.x - 1.0, p.z + 2.0).length() > 0.5);
            }
        }
    }

    #[test]
    fn splat_weights_go_in_vertex_colors() {
        // Rock where it is steep, grass where flat.
        let h = Heightmap::from_fn(Vec2::ZERO, 10.0, 41, |x, _| if x > 0.0 { x * 2.0 } else { 0.0 });
        let m = h.splat_mesh(20, |_, n| {
            let flat = smooth_band(n.y, 0.6, 0.9);
            Vec4::new(flat, 0.0, 1.0 - flat, 0.0)
        });
        let at = |x: f32| m.vertices.iter().find(|v| (v.pos.x - x).abs() < 0.01 && v.pos.z.abs() < 0.01).unwrap().color;
        assert_eq!(at(-3.0), Vec3::ZERO, "flat: all first layer");
        assert!((at(3.0) - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-4, "steep: the third layer");
        assert_eq!(splat_color(Vec4::new(1.0, 1.0, 0.0, 2.0)), Vec3::new(0.25, 0.0, 0.5));
    }
}
