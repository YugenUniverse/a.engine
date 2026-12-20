//! Triangle meshes: primitives, OBJ loading, normals, transforms.
//!
//! Triangles are counter-clockwise when seen from the front.

use std::f32::consts::{PI, TAU};
use std::path::Path;

use glam::{Mat3, Mat4, Vec2, Vec3};

/// A coarser triangle list over a mesh's own vertices ([`Mesh::lods`]).
#[derive(Clone, Debug, PartialEq)]
pub struct MeshLod {
    /// Three indices per triangle, into the mesh's vertices.
    pub indices: Vec<u32>,
    /// How far (in the mesh's units) a corner may stand from where it was.
    pub error: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// A corner of a triangle.
pub struct Vertex {
    /// Where it is.
    pub pos: Vec3,
    /// Which way the surface faces there (unit length).
    pub normal: Vec3,
    /// Per-vertex color, multiplied with the material color (white = none).
    pub color: Vec3,
    /// Texture coordinates (0..1 across a texture, repeating beyond).
    pub uv: Vec2,
}

impl Vertex {
    /// A white vertex at UV (0, 0).
    pub fn new(pos: Vec3, normal: Vec3) -> Self {
        Self { pos, normal, color: Vec3::ONE, uv: Vec2::ZERO }
    }

    /// The same with these texture coordinates.
    pub fn with_uv(mut self, uv: Vec2) -> Self {
        self.uv = uv;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
/// Triangles: vertices and three indices into them per triangle. Make them with `cube`, `plane`, `sphere`, `torus`, `rock`, `lathe`..., or load OBJ.
pub struct Mesh {
    /// The corners.
    pub vertices: Vec<Vertex>,
    /// Three indices per triangle.
    pub indices: Vec<u32>,
}

impl Mesh {
    /// How many triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Append another mesh.
    pub fn merge(&mut self, other: &Mesh) {
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&other.vertices);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }

    /// Paint every vertex one color.
    pub fn with_color(mut self, color: Vec3) -> Self {
        for v in &mut self.vertices {
            v.color = color;
        }
        self
    }

    /// Transform positions and normals in place. A mirroring transform
    /// (negative determinant) also reverses the winding, so the faces stay
    /// counter-clockwise from the front.
    pub fn transform(&mut self, m: Mat4) {
        let n = Mat3::from_mat4(m).inverse().transpose();
        for v in &mut self.vertices {
            v.pos = m.transform_point3(v.pos);
            v.normal = (n * v.normal).normalize_or_zero();
        }
        if Mat3::from_mat4(m).determinant() < 0.0 {
            for t in self.indices.as_chunks_mut::<3>().0 {
                t.swap(1, 2);
            }
        }
    }

    /// Average world length of one UV unit along u and along v
    /// (area-weighted over the triangles). Zero for meshes without UVs.
    /// Used to size things given in world units along the UVs.
    pub fn uv_world_scale(&self) -> Vec2 {
        let (mut su, mut sv, mut area) = (0.0f32, 0.0f32, 0.0f32);
        for t in self.indices.as_chunks::<3>().0 {
            let v = |k: usize| self.vertices.get(t[k] as usize);
            let (Some(a), Some(b), Some(c)) = (v(0), v(1), v(2)) else { continue };
            let (e1, e2) = (b.pos - a.pos, c.pos - a.pos);
            let (d1, d2) = (b.uv - a.uv, c.uv - a.uv);
            let det = d1.x * d2.y - d2.x * d1.y;
            let w = e1.cross(e2).length() * 0.5;
            if det.abs() < 1e-12 || w <= 0.0 {
                continue;
            }
            let du = (e1 * d2.y - e2 * d1.y) / det;
            let dv = (e2 * d1.x - e1 * d2.x) / det;
            su += du.length() * w;
            sv += dv.length() * w;
            area += w;
        }
        if area <= 0.0 { Vec2::ZERO } else { Vec2::new(su, sv) / area }
    }

    /// Which way the UV directions run in the mesh's own space: the mean
    /// absolute world step per UV unit along u and along v (area-weighted,
    /// per axis). A model transform that stretches the mesh stretches its
    /// UV units by `|M · axis| / |axis|` (see [`Mesh::uv_world_scale`]),
    /// so a cylinder made tall keeps its glyphs round.
    pub fn uv_axes(&self) -> (Vec3, Vec3) {
        let (mut au, mut av, mut area) = (Vec3::ZERO, Vec3::ZERO, 0.0f32);
        for t in self.indices.as_chunks::<3>().0 {
            let v = |k: usize| self.vertices.get(t[k] as usize);
            let (Some(a), Some(b), Some(c)) = (v(0), v(1), v(2)) else { continue };
            let (e1, e2) = (b.pos - a.pos, c.pos - a.pos);
            let (d1, d2) = (b.uv - a.uv, c.uv - a.uv);
            let det = d1.x * d2.y - d2.x * d1.y;
            let w = e1.cross(e2).length() * 0.5;
            if det.abs() < 1e-12 || w <= 0.0 {
                continue;
            }
            au += ((e1 * d2.y - e2 * d1.y) / det).abs() * w;
            av += ((e2 * d1.x - e1 * d2.x) / det).abs() * w;
            area += w;
        }
        if area <= 0.0 { (Vec3::ZERO, Vec3::ZERO) } else { (au / area, av / area) }
    }

    /// Coarser versions of this mesh for drawing it small (levels of
    /// detail): each is a triangle list over the *same* vertices (so a
    /// skinned mesh still bends with its weights), made by clustering
    /// corners on a grid of `cell` world units and keeping one corner per
    /// cluster. `cells` are the grid sizes, finest first; a level that
    /// saves less than a quarter of the triangles of the one before it is
    /// left out. Corners facing apart (more than ~90°) never merge, so thin
    /// parts keep both sides. Each level's `error` is how far a corner may
    /// have moved, for choosing it by size on screen.
    pub fn lods(&self, cells: &[f32]) -> Vec<MeshLod> {
        let mut out: Vec<MeshLod> = Vec::new();
        let mut last = self.triangle_count();
        for &cell in cells {
            if cell <= 0.0 || last < 64 {
                continue;
            }
            let indices = self.clustered(cell);
            let tris = indices.len() / 3;
            if tris * 4 > last * 3 {
                continue;
            }
            last = tris;
            out.push(MeshLod { indices, error: cell * 3f32.sqrt() });
        }
        out
    }

    fn clustered(&self, cell: f32) -> Vec<u32> {
        use std::collections::HashMap;
        // The cluster of each corner: its grid cell and the axis its
        // normal leans along most (so a sheet's two sides stay apart).
        let key = |v: &Vertex| {
            let c = (v.pos / cell).floor().as_ivec3();
            let n = v.normal;
            let a = n.abs();
            let side = if a.x >= a.y && a.x >= a.z {
                if n.x >= 0.0 { 0 } else { 1 }
            } else if a.y >= a.z {
                if n.y >= 0.0 { 2 } else { 3 }
            } else if n.z >= 0.0 {
                4
            } else {
                5
            };
            (c, side as u8)
        };
        let mut clusters: HashMap<(glam::IVec3, u8), (Vec3, u32, u32)> = HashMap::new();
        let keys: Vec<_> = self.vertices.iter().map(key).collect();
        for (v, k) in self.vertices.iter().zip(&keys) {
            let e = clusters.entry(*k).or_insert((Vec3::ZERO, 0, u32::MAX));
            e.0 += v.pos;
            e.1 += 1;
        }
        // One corner stands for each cluster: the one nearest its middle.
        let mut best: HashMap<(glam::IVec3, u8), f32> = HashMap::new();
        for (i, (v, k)) in self.vertices.iter().zip(&keys).enumerate() {
            let e = clusters.get_mut(k).expect("every key was counted");
            let d = v.pos.distance_squared(e.0 / e.1 as f32);
            let b = best.entry(*k).or_insert(f32::MAX);
            if d < *b {
                *b = d;
                e.2 = i as u32;
            }
        }
        let n = self.vertices.len() as u32;
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for t in self.indices.as_chunks::<3>().0 {
            if t.iter().any(|&i| i >= n) {
                continue;
            }
            let r = t.map(|i| clusters[&keys[i as usize]].2);
            if r[0] == r[1] || r[1] == r[2] || r[0] == r[2] {
                continue;
            }
            // Folded over (facing away from where it was, or from its
            // corners' normals): left out rather than shown from behind.
            let v = |i: u32| &self.vertices[i as usize];
            let p = |i: u32| v(i).pos;
            let was = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
            let now = (p(r[1]) - p(r[0])).cross(p(r[2]) - p(r[0]));
            if now.dot(was) <= 0.0 || now.dot(v(r[0]).normal + v(r[1]).normal + v(r[2]).normal) <= 0.0 {
                continue;
            }
            // The same triangle twice (as clusters fold): once is enough.
            let m = r.iter().position(|x| x == r.iter().min().expect("three")).expect("found");
            if seen.insert([r[m], r[(m + 1) % 3], r[(m + 2) % 3]]) {
                out.extend_from_slice(&r);
            }
        }
        out
    }

    /// Axis-aligned bounds (min, max); zero for an empty mesh.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        if self.vertices.is_empty() {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        self.vertices.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), v| (lo.min(v.pos), hi.max(v.pos)))
    }

    /// Center at the origin and scale so the largest side is `size`.
    pub fn normalized(mut self, size: f32) -> Self {
        let (lo, hi) = self.bounds();
        let extent = (hi - lo).max_element();
        if extent > 0.0 {
            let m = Mat4::from_scale(Vec3::splat(size / extent)) * Mat4::from_translation(-(lo + hi) / 2.0);
            self.transform(m);
        }
        self
    }

    /// Recompute normals. `smooth`: average over shared vertices (positions
    /// that are equal count as shared); otherwise every triangle gets its own
    /// vertices with the face normal (crisp edges).
    pub fn compute_normals(&mut self, smooth: bool) {
        if !smooth {
            let mut out = Mesh::default();
            for t in self.indices.as_chunks::<3>().0 {
                let v: [Vertex; 3] = [0, 1, 2].map(|k| self.vertices[t[k] as usize]);
                let n = (v[1].pos - v[0].pos).cross(v[2].pos - v[0].pos).normalize_or_zero();
                for mut x in v {
                    x.normal = n;
                    out.indices.push(out.vertices.len() as u32);
                    out.vertices.push(x);
                }
            }
            *self = out;
            return;
        }
        // Weld equal positions so seams (e.g. a sphere's wrap) are smooth too.
        let mut key_of = std::collections::HashMap::new();
        let keys: Vec<usize> = self
            .vertices
            .iter()
            .map(|v| {
                let k = [v.pos.x, v.pos.y, v.pos.z].map(|c| (c * 1e4).round() as i64);
                let next = key_of.len();
                *key_of.entry(k).or_insert(next)
            })
            .collect();
        let mut acc = vec![Vec3::ZERO; key_of.len()];
        for t in self.indices.as_chunks::<3>().0 {
            let p = [0, 1, 2].map(|k| self.vertices[t[k] as usize].pos);
            let n = (p[1] - p[0]).cross(p[2] - p[0]); // area-weighted
            for &i in t {
                acc[keys[i as usize]] += n;
            }
        }
        for (v, k) in self.vertices.iter_mut().zip(&keys) {
            v.normal = acc[*k].normalize_or_zero();
        }
    }

    // ----- primitives --------------------------------------------------------------

    /// A cube centered at the origin with crisp faces.
    pub fn cube(size: f32) -> Self {
        let h = size / 2.0;
        let mut m = Mesh::default();
        let faces = [
            (Vec3::X, Vec3::Y, Vec3::NEG_Z),
            (Vec3::NEG_X, Vec3::Y, Vec3::Z),
            (Vec3::Y, Vec3::NEG_Z, Vec3::X),
            (Vec3::NEG_Y, Vec3::Z, Vec3::X),
            (Vec3::Z, Vec3::Y, Vec3::X),
            (Vec3::NEG_Z, Vec3::Y, Vec3::NEG_X),
        ];
        for (n, up, right) in faces {
            let base = m.vertices.len() as u32;
            for (u, v) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                m.vertices.push(
                    Vertex::new((n + right * u + up * v) * h, n).with_uv(Vec2::new((u + 1.0) / 2.0, (1.0 - v) / 2.0)),
                );
            }
            m.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        m
    }

    /// A flat square on the XZ plane facing +Y, split into `div`×`div` quads.
    pub fn plane(size: f32, div: u32) -> Self {
        let div = div.max(1);
        let mut m = Mesh::default();
        for j in 0..=div {
            for i in 0..=div {
                let (u, v) = (i as f32 / div as f32 - 0.5, j as f32 / div as f32 - 0.5);
                m.vertices.push(
                    Vertex::new(Vec3::new(u * size, 0.0, v * size), Vec3::Y).with_uv(Vec2::new(u + 0.5, v + 0.5)),
                );
            }
        }
        grid_indices(&mut m.indices, div, div);
        m
    }

    /// A flat grid facing up through the given x and z lines (each in
    /// increasing order), UVs 0..1 across it: a plane with detail only
    /// where it needs it (around a dip or a crater), since far triangles a
    /// pixel or two across cost the GPU a whole 2×2 block of pixels each
    /// (a uniform 200 × 200 ground cost the meadow ~3 ms at 1080p). See
    /// [`Mesh::lines`] for spacing them.
    pub fn plane_lines(xs: &[f32], zs: &[f32]) -> Self {
        let mut m = Mesh::default();
        let (Some(&x0), Some(&x1), Some(&z0), Some(&z1)) = (xs.first(), xs.last(), zs.first(), zs.last()) else {
            return m;
        };
        let (w, d) = ((x1 - x0).max(1e-6), (z1 - z0).max(1e-6));
        for &z in zs {
            for &x in xs {
                let uv = Vec2::new((x - x0) / w, (z - z0) / d);
                m.vertices.push(Vertex::new(Vec3::new(x, 0.0, z), Vec3::Y).with_uv(uv));
            }
        }
        if xs.len() > 1 && zs.len() > 1 {
            grid_indices(&mut m.indices, xs.len() as u32 - 1, zs.len() as u32 - 1);
        }
        m
    }

    /// Lines from `from` to `to` (for [`Mesh::plane_lines`]), `coarse`
    /// apart, and `fine` apart between `detail.0` and `detail.1`.
    pub fn lines(from: f32, to: f32, coarse: f32, detail: (f32, f32), fine: f32) -> Vec<f32> {
        let (coarse, fine) = (coarse.max(1e-3), fine.max(1e-3));
        let mut out = vec![from];
        let mut x = from;
        while x < to {
            let step = if x + 1e-4 >= detail.0 && x < detail.1 { fine } else { coarse };
            // Land on the detail's edges, and on the end.
            let mut next = x + step;
            if x < detail.0 && next > detail.0 {
                next = detail.0;
            }
            next = next.min(to);
            out.push(next);
            x = next;
        }
        out
    }

    /// A UV sphere.
    pub fn sphere(radius: f32, segments: u32, rings: u32) -> Self {
        let (seg, rings) = (segments.max(3), rings.max(2));
        let mut m = Mesh::default();
        for j in 0..=rings {
            let phi = PI * j as f32 / rings as f32;
            for i in 0..=seg {
                let th = TAU * i as f32 / seg as f32;
                let n = Vec3::new(phi.sin() * th.cos(), phi.cos(), -phi.sin() * th.sin());
                m.vertices.push(
                    Vertex::new(n * radius, n).with_uv(Vec2::new(i as f32 / seg as f32, j as f32 / rings as f32)),
                );
            }
        }
        grid_indices(&mut m.indices, seg, rings);
        m
    }

    /// A stone about `radius` across: a sphere pushed out and in by a few
    /// broad bumps (different for each `seed`), squashed and flat at the
    /// bottom so it sits on the ground, with crisp faces so each facet
    /// takes the light its own way.
    pub fn rock(radius: f32, seed: u32) -> Self {
        let rand = |k: u32| {
            let mut h = seed.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B);
            h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
            h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
            (h ^ (h >> 15)) as f32 / u32::MAX as f32
        };
        // Broad bumps: (direction, height).
        let bumps: Vec<(Vec3, f32)> = (0..7)
            .map(|k| {
                let (a, b) = (rand(k * 3) * TAU, rand(k * 3 + 1) * 2.0 - 1.0);
                let d = Vec3::new((1.0 - b * b).sqrt() * a.cos(), b, (1.0 - b * b).sqrt() * a.sin());
                (d, (rand(k * 3 + 2) - 0.35) * 0.55)
            })
            .collect();
        let mut m = Mesh::sphere(1.0, 11, 7);
        for v in &mut m.vertices {
            let n = v.pos.normalize_or_zero();
            let r = 1.0 + bumps.iter().map(|(d, h)| h * n.dot(*d).max(0.0).powi(3)).sum::<f32>();
            let p = n * r * radius;
            v.pos = Vec3::new(p.x, (p.y * 0.65).max(-0.3 * radius), p.z);
        }
        m.compute_normals(false);
        m
    }

    /// A torus around the Y axis: `major` ring radius, `minor` tube radius.
    pub fn torus(major: f32, minor: f32, segments: u32, sides: u32) -> Self {
        let (seg, sides) = (segments.max(3), sides.max(3));
        let mut m = Mesh::default();
        for j in 0..=sides {
            let a = TAU * j as f32 / sides as f32;
            for i in 0..=seg {
                let th = TAU * i as f32 / seg as f32;
                let dir = Vec3::new(th.cos(), 0.0, -th.sin());
                let n = dir * a.cos() - Vec3::Y * a.sin();
                m.vertices.push(
                    Vertex::new(dir * major + n * minor, n)
                        .with_uv(Vec2::new(i as f32 / seg as f32, j as f32 / sides as f32)),
                );
            }
        }
        grid_indices(&mut m.indices, seg, sides);
        m
    }

    /// A closed cylinder along Y, centered at the origin.
    pub fn cylinder(radius: f32, height: f32, segments: u32) -> Self {
        let seg = segments.max(3);
        let h = height / 2.0;
        let mut m = Mesh::default();
        for j in 0..=1 {
            let y = if j == 0 { h } else { -h };
            for i in 0..=seg {
                let th = TAU * i as f32 / seg as f32;
                let n = Vec3::new(th.cos(), 0.0, -th.sin());
                m.vertices
                    .push(Vertex::new(n * radius + Vec3::Y * y, n).with_uv(Vec2::new(i as f32 / seg as f32, j as f32)));
            }
        }
        grid_indices(&mut m.indices, seg, 1);
        for (y, n) in [(h, Vec3::Y), (-h, Vec3::NEG_Y)] {
            let c = m.vertices.len() as u32;
            m.vertices.push(Vertex::new(Vec3::Y * y, n).with_uv(Vec2::splat(0.5)));
            for i in 0..=seg {
                let th = TAU * i as f32 / seg as f32;
                let (c, sn) = (th.cos(), th.sin());
                m.vertices.push(
                    Vertex::new(Vec3::new(c * radius, y, -sn * radius), n)
                        .with_uv(Vec2::new(0.5 + c / 2.0, 0.5 + sn / 2.0)),
                );
            }
            for i in 0..seg {
                let (a, b) = (c + 1 + i, c + 2 + i);
                if n.y > 0.0 { m.indices.extend([c, a, b]) } else { m.indices.extend([c, b, a]) }
            }
        }
        m
    }

    /// A surface of revolution around Y: `profile` points are (radius,
    /// height), bottom to top; a radius of 0 at an end closes it there.
    /// UVs: u around, v along the profile (0 at the top), so surface
    /// glyphs wrap and rows follow the length. Smooth normals.
    pub fn lathe(profile: &[Vec2], segments: u32) -> Self {
        let seg = segments.max(3);
        let mut m = Mesh::default();
        if profile.len() < 2 {
            return m;
        }
        // Rows from the top, like the sphere (and its winding).
        let rows: Vec<Vec2> = profile.iter().rev().copied().collect();
        let mut length = vec![0.0f32; rows.len()];
        for j in 1..rows.len() {
            length[j] = length[j - 1] + rows[j].distance(rows[j - 1]);
        }
        let total = length[rows.len() - 1].max(1e-6);
        for (j, p) in rows.iter().enumerate() {
            // Slope from the neighbours: outward normal in (radius, height).
            let prev = rows[j.saturating_sub(1)];
            let next = rows[(j + 1).min(rows.len() - 1)];
            let t = next - prev; // top to bottom
            let mut n2 = Vec2::new(-t.y, t.x).normalize_or(Vec2::X);
            // A closed end points along the axis.
            if p.x <= 1e-6 && (j == 0 || j == rows.len() - 1) {
                n2 = if j == 0 { Vec2::Y } else { Vec2::NEG_Y };
            }
            for i in 0..=seg {
                let th = TAU * i as f32 / seg as f32;
                let dir = Vec3::new(th.cos(), 0.0, -th.sin());
                let n = (dir * n2.x + Vec3::Y * n2.y).normalize_or(Vec3::Y);
                m.vertices.push(
                    Vertex::new(dir * p.x.max(0.0) + Vec3::Y * p.y, n)
                        .with_uv(Vec2::new(i as f32 / seg as f32, length[j] / total)),
                );
            }
        }
        grid_indices(&mut m.indices, seg, rows.len() as u32 - 1);
        m
    }

    // ----- OBJ ---------------------------------------------------------------------

    /// Parse Wavefront OBJ text: `v`, `vt`, `vn`, `f` (any polygon, `v`, `v/t`,
    /// `v//n`, `v/t/n`, negative indices). Other lines are ignored. Missing
    /// normals are computed smooth.
    pub fn from_obj(text: &str) -> Result<Self, String> {
        let mut pos: Vec<Vec3> = Vec::new();
        let mut nor: Vec<Vec3> = Vec::new();
        let mut tex: Vec<Vec2> = Vec::new();
        let mut m = Mesh::default();
        let mut missing_normals = false;
        let mut cache = std::collections::HashMap::new();
        for (ln, line) in text.lines().enumerate() {
            let err = |what: &str| format!("obj line {}: {what}", ln + 1);
            let mut it = line.split_whitespace();
            match it.next() {
                Some("v") | Some("vn") => {
                    let tag = line.split_whitespace().next().unwrap();
                    let c: Vec<f32> =
                        it.take(3).map(|s| s.parse().map_err(|_| err("bad number"))).collect::<Result<_, _>>()?;
                    if c.len() < 3 {
                        return Err(err("need 3 numbers"));
                    }
                    let v = Vec3::new(c[0], c[1], c[2]);
                    if tag == "v" { pos.push(v) } else { nor.push(v.normalize_or_zero()) }
                }
                Some("vt") => {
                    let c: Vec<f32> =
                        it.take(2).map(|s| s.parse().map_err(|_| err("bad number"))).collect::<Result<_, _>>()?;
                    tex.push(Vec2::new(c.first().copied().unwrap_or(0.0), 1.0 - c.get(1).copied().unwrap_or(0.0)));
                }
                Some("f") => {
                    let mut poly = Vec::new();
                    for item in it {
                        let mut parts = item.split('/');
                        let resolve = |s: Option<&str>, len: usize| -> Result<Option<usize>, String> {
                            match s.filter(|s| !s.is_empty()) {
                                None => Ok(None),
                                Some(s) => {
                                    let i: i64 = s.parse().map_err(|_| err("bad index"))?;
                                    let idx = if i < 0 { len as i64 + i } else { i - 1 };
                                    if idx < 0 || idx as usize >= len {
                                        return Err(err("index out of range"));
                                    }
                                    Ok(Some(idx as usize))
                                }
                            }
                        };
                        let vi = resolve(parts.next(), pos.len())?.ok_or_else(|| err("face without vertex"))?;
                        let ti = resolve(parts.next(), tex.len())?;
                        let ni = resolve(parts.next(), nor.len())?;
                        missing_normals |= ni.is_none();
                        let key = (vi, ti, ni);
                        let id = *cache.entry(key).or_insert_with(|| {
                            let n = ni.map(|n| nor[n]).unwrap_or(Vec3::ZERO);
                            let uv = ti.map(|t| tex[t]).unwrap_or(Vec2::ZERO);
                            m.vertices.push(Vertex::new(pos[vi], n).with_uv(uv));
                            m.vertices.len() as u32 - 1
                        });
                        poly.push(id);
                    }
                    if poly.len() < 3 {
                        return Err(err("face needs 3 vertices"));
                    }
                    for k in 1..poly.len() - 1 {
                        m.indices.extend([poly[0], poly[k], poly[k + 1]]);
                    }
                }
                _ => {}
            }
        }
        if m.indices.is_empty() {
            return Err("obj has no faces".into());
        }
        if missing_normals {
            m.compute_normals(true);
        }
        Ok(m)
    }

    /// Reads a Wavefront OBJ file (faces fanned into triangles; smooth normals made where it has none).
    pub fn load_obj(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let text = ae_core::files::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_obj(&text)
    }
}

/// Indices for a (cols+1)×(rows+1) vertex grid (u along columns, v along rows).
fn grid_indices(out: &mut Vec<u32>, cols: u32, rows: u32) {
    let w = cols + 1;
    for j in 0..rows {
        for i in 0..cols {
            let (a, b, c, d) = (j * w + i, j * w + i + 1, (j + 1) * w + i + 1, (j + 1) * w + i);
            out.extend([a, d, c, a, c, b]);
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn levels_of_detail_cluster_over_the_same_vertices() {
        use super::*;
        let m = Mesh::sphere(1.0, 64, 32);
        let lods = m.lods(&[0.05, 0.1, 0.2, 0.2]);
        assert!(lods.len() >= 2, "{} levels", lods.len());
        let mut last = m.triangle_count();
        for l in &lods {
            let tris = l.indices.len() / 3;
            assert!(tris * 4 <= last * 3, "each level saves a quarter: {tris} after {last}");
            assert!(tris > 0);
            last = tris;
            assert!(l.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
            // Still a closed ball round the middle: every corner kept is
            // on the sphere, and the triangles face out.
            for t in l.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|i| m.vertices[i as usize].pos);
                assert!(t[0] != t[1] && t[1] != t[2] && t[0] != t[2]);
                let f = (b - a).cross(c - a).dot(a + b + c);
                assert!(f >= -1e-6, "a triangle turned inside out: {f} {a} {b} {c} level err {}", l.error);
            }
        }
        assert!(lods.windows(2).all(|w| w[0].error < w[1].error));
        // A sheet's two sides never fold into one.
        let mut sheet = Mesh::plane(2.0, 32);
        let back = Mesh {
            vertices: sheet.vertices.iter().map(|v| Vertex { normal: -v.normal, ..*v }).collect(),
            indices: sheet.indices.clone(),
        };
        sheet.merge(&back);
        for l in sheet.lods(&[0.3]) {
            for t in l.indices.as_chunks::<3>().0 {
                let n = t.map(|i| sheet.vertices[i as usize].normal.y.signum());
                assert!(n[0] == n[1] && n[1] == n[2], "a triangle across both sides");
            }
        }
        assert!(Mesh::default().lods(&[0.1]).is_empty());
    }

    #[test]
    fn planes_through_lines_are_fine_only_where_asked() {
        let xs = Mesh::lines(-10.0, 10.0, 2.0, (-1.0, 1.0), 0.25);
        assert_eq!((xs[0], *xs.last().unwrap()), (-10.0, 10.0));
        assert!(xs.windows(2).all(|w| w[1] > w[0]));
        assert!(xs.contains(&-1.0) && xs.contains(&1.0), "{xs:?}");
        let fine = xs.windows(2).filter(|w| (w[1] - w[0] - 0.25).abs() < 1e-4).count();
        assert_eq!(fine, 8);
        assert!(xs.len() < 30, "{}", xs.len());
        let m = Mesh::plane_lines(&xs, &[0.0, 1.0, 3.0]);
        assert_eq!(m.vertices.len(), xs.len() * 3);
        assert_eq!(m.indices.len(), (xs.len() - 1) * 2 * 6);
        let last = m.vertices.last().unwrap();
        assert_eq!((last.pos, last.uv, last.normal), (Vec3::new(10.0, 0.0, 3.0), Vec2::ONE, Vec3::Y));
        // Faces up, like `plane`.
        let p = |k: usize| m.vertices[m.indices[k] as usize].pos;
        let n = (p(1) - p(0)).cross(p(2) - p(0)).normalize();
        assert!(n.y > 0.99, "{n}");
        assert!(Mesh::plane_lines(&[], &[1.0]).vertices.is_empty());
    }

    #[test]
    fn rocks_are_lumpy_flat_bottomed_and_differ_by_seed() {
        let a = Mesh::rock(1.0, 1);
        let (lo, hi) = a.bounds();
        // Flat bottom at -0.3, squashed: lower than wide.
        assert!((lo.y + 0.3).abs() < 1e-4, "{lo}");
        assert!(hi.y < hi.x.max(hi.z), "{hi}");
        // Crisp faces: every normal is its triangle's.
        for t in a.indices.as_chunks::<3>().0 {
            let v = t.map(|k| a.vertices[k as usize]);
            assert!(v[0].normal == v[1].normal && v[1].normal == v[2].normal);
        }
        assert_ne!(a.bounds(), Mesh::rock(1.0, 2).bounds(), "another seed, another stone");
    }

    #[test]
    fn lathe_turns_a_profile_into_a_closed_solid() {
        // A spindle: closed at both ends, widest in the middle.
        let m = Mesh::lathe(&[Vec2::new(0.0, 0.0), Vec2::new(0.5, 1.0), Vec2::new(0.0, 2.0)], 16);
        let (lo, hi) = m.bounds();
        assert!((lo - Vec3::new(-0.5, 0.0, -0.5)).abs().max_element() < 1e-5, "{lo}");
        assert!((hi - Vec3::new(0.5, 2.0, 0.5)).abs().max_element() < 1e-5, "{hi}");
        // Normals point out of the middle ring, and up at the top.
        for v in &m.vertices {
            if (v.pos.y - 1.0).abs() < 1e-5 {
                assert!(v.normal.dot(Vec3::new(v.pos.x, 0.0, v.pos.z).normalize()) > 0.99);
            }
            if v.pos.y > 1.999 {
                assert!(v.normal.y > 0.99, "{}", v.normal);
            }
        }
        // Triangles face outward: from outside, counter-clockwise.
        for t in m.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| m.vertices[t[k] as usize].pos);
            let n = (b - a).cross(c - a);
            if n.length() > 1e-6 {
                let mid = (a + b + c) / 3.0 - Vec3::Y * 1.0;
                assert!(n.dot(mid) > 0.0, "triangle facing in");
            }
        }
    }

    #[test]
    fn uv_world_scale_measures_uv_units() {
        let p = Mesh::plane(3.0, 4).uv_world_scale();
        assert!((p - Vec2::splat(3.0)).abs().max_element() < 1e-3, "{p}");
        // Torus: u goes around the ring (2πR, a bit more as the outer side
        // has more area), v around the tube (2πr).
        let t = Mesh::torus(1.0, 0.25, 64, 32).uv_world_scale();
        assert!(t.x > TAU && t.x < TAU * 1.06 && (t.y - TAU * 0.25).abs() < 0.02, "{t}");
        assert_eq!(Mesh::default().uv_world_scale(), Vec2::ZERO);
    }

    #[test]
    fn uv_axes_follow_the_surface() {
        // A cylinder: u runs round (x and z), v runs up (y).
        let (u, v) = Mesh::cylinder(0.5, 2.0, 32).uv_axes();
        assert!(u.y.abs() < 1e-4 && u.x > 0.1 && u.z > 0.1, "{u}");
        // (The end caps add a little sideways.)
        assert!(v.y > 4.0 * (v.x + v.z), "{v}");
    }

    use super::*;

    /// Every triangle's winding must agree with its vertex normals (front = CCW).
    fn assert_outward(m: &Mesh, name: &str) {
        for t in m.indices.as_chunks::<3>().0 {
            let v = [0, 1, 2].map(|k| m.vertices[t[k] as usize]);
            let face = (v[1].pos - v[0].pos).cross(v[2].pos - v[0].pos);
            if face.length() < 1e-5 {
                continue; // degenerate at poles
            }
            let avg = v[0].normal + v[1].normal + v[2].normal;
            assert!(face.dot(avg) > 0.0, "{name}: triangle {t:?} winds against its normals");
        }
    }

    #[test]
    fn primitives_wind_outward_with_unit_normals() {
        let meshes = [
            ("cube", Mesh::cube(2.0)),
            ("plane", Mesh::plane(2.0, 3)),
            ("sphere", Mesh::sphere(1.0, 12, 8)),
            ("torus", Mesh::torus(1.0, 0.3, 16, 8)),
            ("cylinder", Mesh::cylinder(1.0, 2.0, 10)),
        ];
        for (name, m) in &meshes {
            assert!(m.triangle_count() > 0, "{name}");
            assert!(m.vertices.iter().all(|v| (v.normal.length() - 1.0).abs() < 1e-4), "{name}");
            assert_outward(m, name);
        }
        let (lo, hi) = Mesh::cube(2.0).bounds();
        assert_eq!((lo, hi), (Vec3::splat(-1.0), Vec3::splat(1.0)));
    }

    #[test]
    fn obj_quads_negative_indices_and_normals() {
        let text = "# a quad and a triangle\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvn 0 0 1\n\
                    f 1//1 2//1 3//1 4//1\nf -4 -3 -2\n";
        let m = Mesh::from_obj(text).unwrap();
        assert_eq!(m.triangle_count(), 3);
        assert_outward(&m, "obj");
        assert!(Mesh::from_obj("v 0 0 0\nf 1 2 3\n").unwrap_err().contains("line 2"));
        assert!(Mesh::from_obj("v 1 2\n").is_err());
        assert!(Mesh::from_obj("").is_err());
    }

    #[test]
    fn flat_and_smooth_normals() {
        let mut s = Mesh::sphere(1.0, 16, 8);
        s.compute_normals(true);
        for v in &s.vertices {
            assert!(v.normal.dot(v.pos.normalize()) > 0.97, "smooth normal ≈ radial, also at the seam");
        }
        let mut c = Mesh::cube(1.0);
        c.compute_normals(false);
        assert_eq!(c.vertices.len(), 36);
        assert_outward(&c, "flat cube");
    }

    #[test]
    fn mirroring_keeps_faces_outward() {
        let mut m = Mesh::torus(1.0, 0.3, 16, 8);
        m.transform(Mat4::from_scale(Vec3::new(-1.0, 1.0, 2.0)));
        assert_outward(&m, "mirrored torus");
        // Mirrored twice is the original winding again.
        let mut c = Mesh::cube(1.0);
        let before = c.indices.clone();
        c.transform(Mat4::from_scale(Vec3::new(-1.0, -1.0, 1.0)));
        assert_eq!(c.indices, before, "two mirrors are a turn");
        assert_outward(&c, "turned cube");
    }

    #[test]
    fn normalized_fits_size() {
        let m = Mesh::cube(7.0).normalized(2.0);
        let (lo, hi) = m.bounds();
        assert!((hi - lo - Vec3::splat(2.0)).length() < 1e-4 && (lo + hi).length() < 1e-4);
    }
}
