//! Clustered point lights: the view frustum is cut into a grid of screen
//! tiles × depth slices, and each cluster lists the point lights whose
//! range reaches into it. Shading then loops over one short list instead of
//! every light, so a scene can hold hundreds of small lights (fireflies,
//! embers, torches, spells) for the price of the few that touch each pixel.
//!
//! The lists are built on the CPU each frame (cheap: a few boxes per light)
//! and read by every shading stage (fragment and vertex) through
//! [`ClusterGrid::cluster_of`]'s WGSL twin `cluster_index` in `scene.wgsl`.

use ae_raster::Camera3D;
use ae_raster::glam::{Mat4, Vec3, Vec4};

/// Screen tiles across and down, depth slices.
pub(crate) const TILES_X: u32 = 32;
pub(crate) const TILES_Y: u32 = 18;
pub(crate) const SLICES: u32 = 48;
pub(crate) const CLUSTERS: usize = (TILES_X * TILES_Y * SLICES) as usize;
/// Entries before the light numbers in [`ClusterGrid::build`]'s lists:
/// where each cluster's list starts, and where the last one ends.
pub(crate) const HEADER: usize = CLUSTERS + 1;
/// The tiles reach this far past the screen edge (in NDC halves), so points
/// shaded just outside the screen (sprite middles) still find their lights.
pub(crate) const GUARD: f32 = 0.1;

/// The grid for one camera and output aspect.
pub(crate) struct ClusterGrid {
    view: Mat4,
    proj: Mat4,
    /// Tile edges in view space: x (columns) and y (rows) = a * depth + b
    /// (a straight line through the eye for perspective, constant for
    /// orthographic), so a cluster's box needs no unprojection.
    cols: [(f32, f32); TILES_X as usize + 1],
    rows: [(f32, f32); TILES_Y as usize + 1],
    // For the CPU twin of the shaders' lookup (tests).
    #[cfg_attr(not(test), allow(dead_code))]
    view_proj: Mat4,
    #[cfg_attr(not(test), allow(dead_code))]
    eye: Vec3,
    #[cfg_attr(not(test), allow(dead_code))]
    forward: Vec3,
    near: f32,
    far: f32,
    /// Slices per unit of ln(depth / near).
    z_scale: f32,
}

impl ClusterGrid {
    pub(crate) fn new(cam: &Camera3D, aspect: f32) -> Self {
        let (near, far) = cam.depth_range();
        let (view, proj) = (cam.view(), cam.projection(aspect));
        let inv = proj.inverse();
        let unproject = |x: f32, y: f32, depth: f32| {
            let p = proj * Vec4::new(0.0, 0.0, -depth, 1.0);
            let v = inv * Vec4::new(x, y, p.z / p.w, 1.0);
            v.truncate() / v.w
        };
        // Two depths inside the frustum fix each edge line.
        let (d0, d1) = (near, near * 2.0);
        let line = |a: f32, b: f32| {
            let slope = (b - a) / (d1 - d0);
            (slope, a - slope * d0)
        };
        let cols = std::array::from_fn(|i| {
            let x = Self::tile_start(i as u32, TILES_X);
            line(unproject(x, 0.0, d0).x, unproject(x, 0.0, d1).x)
        });
        let rows = std::array::from_fn(|i| {
            let y = Self::tile_start(i as u32, TILES_Y);
            line(unproject(0.0, y, d0).y, unproject(0.0, y, d1).y)
        });
        Self {
            view,
            proj,
            cols,
            rows,
            view_proj: proj * view,
            eye: cam.position,
            forward: cam.forward(),
            near,
            far,
            z_scale: SLICES as f32 / (far / near).ln(),
        }
    }

    /// Shader parameters: (tiles x, tiles y, slices, z scale), (near, guard).
    pub(crate) fn params(&self) -> ([f32; 4], [f32; 2]) {
        ([TILES_X as f32, TILES_Y as f32, SLICES as f32, self.z_scale], [self.near, GUARD])
    }

    fn slice(&self, depth: f32) -> u32 {
        ((depth.max(self.near) / self.near).ln() * self.z_scale).floor().clamp(0.0, (SLICES - 1) as f32) as u32
    }

    /// Depth where slice `k` starts.
    fn slice_start(&self, k: u32) -> f32 {
        self.near * (k as f32 / self.z_scale).exp()
    }

    fn tile(ndc: f32, n: u32) -> u32 {
        let u = (ndc * 0.5 + 0.5 + GUARD) / (1.0 + 2.0 * GUARD);
        (u * n as f32).floor().clamp(0.0, (n - 1) as f32) as u32
    }

    /// NDC where tile `i` of `n` starts (the guard band included).
    fn tile_start(i: u32, n: u32) -> f32 {
        ((i as f32 / n as f32) * (1.0 + 2.0 * GUARD) - GUARD) * 2.0 - 1.0
    }

    fn index(x: u32, y: u32, z: u32) -> usize {
        ((z * TILES_Y + y) * TILES_X + x) as usize
    }

    /// The cluster a world point falls in (as the shaders compute it).
    #[cfg(test)]
    pub(crate) fn cluster_of(&self, world: Vec3) -> usize {
        let c = self.view_proj * world.extend(1.0);
        let w = if c.w.abs() < 1e-6 { 1e-6 } else { c.w };
        let (nx, ny) = (c.x / w, c.y / w);
        let depth = (world - self.eye).dot(self.forward);
        Self::index(Self::tile(nx, TILES_X), Self::tile(ny, TILES_Y), self.slice(depth))
    }

    /// Lists for point lights given as (position, range), numbered from
    /// `first`: a header of [`HEADER`] offsets (cluster `c`'s lights are
    /// at `out[out[c]..out[c + 1]]`; 110 KB, sent each frame), counting
    /// from the start of the buffer, then the light numbers.
    pub(crate) fn build(&self, lights: &[(Vec3, f32)], first: u32) -> Vec<u32> {
        let mut counts = vec![0u32; CLUSTERS];
        // A small light reaches some tens of clusters.
        let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(lights.len() * 64);
        for (i, &(pos, range)) in lights.iter().enumerate() {
            let light = first + i as u32;
            self.cover(pos, range, |c| {
                counts[c] += 1;
                pairs.push((c as u32, light));
            });
        }
        let mut out = vec![0u32; HEADER + pairs.len()];
        let mut offset = HEADER as u32;
        for (c, &n) in counts.iter().enumerate() {
            out[c] = offset;
            offset += n;
        }
        out[CLUSTERS] = offset;
        // Fill each list from its start; `counts` becomes the fill so far.
        counts.fill(0);
        for (c, light) in pairs {
            let c = c as usize;
            let at = (out[c] + counts[c]) as usize;
            out[at] = light;
            counts[c] += 1;
        }
        out
    }

    /// Call `f` for every cluster a light sphere may reach (conservative:
    /// a box around the sphere's slab in each slice, projected).
    fn cover(&self, pos: Vec3, range: f32, mut f: impl FnMut(usize)) {
        if range.is_nan() || range <= 0.0 {
            return;
        }
        let c = self.view.transform_point3(pos);
        let d = -c.z;
        if d + range < self.near || d - range > self.far {
            return;
        }
        let (k0, k1) = (self.slice(d - range), self.slice(d + range));
        for k in k0..=k1 {
            let z0 = (d - range).max(self.slice_start(k)).max(self.near);
            let z1 = (d + range).min(if k + 1 == SLICES { self.far } else { self.slice_start(k + 1) });
            if z0 > z1 {
                continue;
            }
            // The sphere's widest cross-section inside this slab.
            let gap = if (z0..=z1).contains(&d) { 0.0 } else { (z0 - d).abs().min((z1 - d).abs()) };
            let r = (range * range - gap * gap).max(0.0).sqrt();
            let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            for z in [z0, z1] {
                for (x, y) in [(c.x - r, c.y - r), (c.x + r, c.y - r), (c.x - r, c.y + r), (c.x + r, c.y + r)] {
                    let p = self.proj * Vec4::new(x, y, -z, 1.0);
                    let (nx, ny) = (p.x / p.w, p.y / p.w);
                    lo = [lo[0].min(nx), lo[1].min(ny)];
                    hi = [hi[0].max(nx), hi[1].max(ny)];
                }
            }
            let (x0, x1) = (Self::tile(lo[0], TILES_X), Self::tile(hi[0], TILES_X));
            let (y0, y1) = (Self::tile(lo[1], TILES_Y), Self::tile(hi[1], TILES_Y));
            if x0 == x1 && y0 == y1 {
                f(Self::index(x0, y0, k));
                continue;
            }
            // Several tiles: keep those whose box the sphere really reaches
            // (a sphere's screen rectangle has empty corners). The distance
            // from the center to a box splits into depth, column and row
            // parts, each shared along the slice.
            let s0 = self.slice_start(k).max(self.near);
            let s1 = if k + 1 == SLICES { self.far } else { self.slice_start(k + 1) };
            let dz = (s0 - d).max(d - s1).max(0.0);
            let room = range * range - dz * dz;
            if room < 0.0 {
                continue;
            }
            // Distance outside the span an edge pair covers over s0..s1.
            let gap = |e0: (f32, f32), e1: (f32, f32), v: f32| {
                let ends = [e0.0 * s0 + e0.1, e0.0 * s1 + e0.1, e1.0 * s0 + e1.1, e1.0 * s1 + e1.1];
                let lo = ends.iter().copied().fold(f32::MAX, f32::min);
                let hi = ends.iter().copied().fold(f32::MIN, f32::max);
                (lo - v).max(v - hi).max(0.0)
            };
            let mut col_d2 = [0.0f32; TILES_X as usize];
            for x in x0..=x1 {
                let g = gap(self.cols[x as usize], self.cols[x as usize + 1], c.x);
                col_d2[x as usize] = g * g;
            }
            for y in y0..=y1 {
                let g = gap(self.rows[y as usize], self.rows[y as usize + 1], c.y);
                let left = room - g * g;
                if left < 0.0 {
                    continue;
                }
                for x in x0..=x1 {
                    if col_d2[x as usize] <= left {
                        f(Self::index(x, y, k));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 40) as f32) / (1u64 << 24) as f32
        }
    }

    fn check(cam: Camera3D) {
        let grid = ClusterGrid::new(&cam, 16.0 / 9.0);
        let mut rng = Rng(3);
        let mut lights = Vec::new();
        for _ in 0..200 {
            let p = Vec3::new(rng.next() * 40.0 - 20.0, rng.next() * 6.0 - 1.0, rng.next() * 40.0 - 20.0);
            lights.push((p, 0.3 + rng.next() * 3.0));
        }
        let lists = grid.build(&lights, 5);
        // Every point a light reaches finds that light in its cluster.
        let (mut checked, mut listed) = (0, 0);
        for _ in 0..20_000 {
            let (li, &(pos, range)) = {
                let i = (rng.next() * lights.len() as f32) as usize % lights.len();
                (i, &lights[i])
            };
            let dir = Vec3::new(rng.next() - 0.5, rng.next() - 0.5, rng.next() - 0.5).normalize_or(Vec3::X);
            let p = pos + dir * range * rng.next() * 0.999;
            let Some(ndc) = cam.project(p, 16.0 / 9.0) else { continue };
            if ndc.x.abs() > 1.0 || ndc.y.abs() > 1.0 || !(0.0..=1.0).contains(&ndc.z) {
                continue;
            }
            let c = grid.cluster_of(p);
            let (off, n) = (lists[c] as usize, (lists[c + 1] - lists[c]) as usize);
            checked += 1;
            assert!(lists[off..off + n].contains(&(5 + li as u32)), "light {li} missing from cluster {c}");
            listed += n;
        }
        assert!(checked > 2000, "too few visible samples: {checked}");
        // And the lists are short: culling does its job.
        let mean = listed as f32 / checked as f32;
        eprintln!("mean lights per cluster sample: {mean:.1} of {}", lights.len());
        assert!(mean < 25.0, "clusters hold {mean} lights on average");
    }

    #[test]
    fn every_lit_point_finds_its_lights() {
        check(Camera3D::looking_at(Vec3::new(0.0, 4.0, 14.0), Vec3::new(0.0, 0.0, 0.0), 60.0));
        check(Camera3D::looking_at(Vec3::new(3.0, 1.0, 2.0), Vec3::new(-4.0, 0.5, -6.0), 90.0));
        let mut ortho = Camera3D::looking_at(Vec3::new(10.0, 12.0, 10.0), Vec3::ZERO, 60.0);
        ortho.projection = ae_raster::Projection::Orthographic { height: 20.0 };
        check(ortho);
    }
}
