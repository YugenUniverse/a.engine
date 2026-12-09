//! A small software rasterizer: triangles → color, depth and normal buffers.
//!
//! Output is meant to be turned into glyphs (see [`crate::ascii`]), so the
//! buffers are small (a few hundred thousand pixels) and every pixel also
//! keeps its depth and normal for edge detection.

use ae_core::{Point, Rect};
use glam::{Mat3, Mat4, Vec2, Vec3, Vec4, Vec4Swizzles};

use crate::texture::{Texture, TextureId};

use crate::camera::{Camera3D, Ray};
use crate::mesh::Mesh;

/// Pixel buffers. Colors are 0..1 (display space). An empty pixel has
/// `depth == f32::INFINITY` and keeps the clear color.
#[derive(Clone, Debug)]
pub struct Raster {
    w: usize,
    h: usize,
    pub color: Vec<Vec3>,
    /// Distance in front of the camera (view-space depth), INFINITY = empty.
    pub depth: Vec<f32>,
    /// World-space normal, zero = empty or unknown (images).
    pub normal: Vec<Vec3>,
    /// Depth-test value (NDC z, 0..1).
    zbuf: Vec<f32>,
    /// Pixel width / height on screen.
    pub pixel_aspect: f32,
}

impl Raster {
    pub fn new(w: usize, h: usize, pixel_aspect: f32) -> Self {
        let n = w * h;
        Self {
            w,
            h,
            color: vec![Vec3::ZERO; n],
            depth: vec![f32::INFINITY; n],
            normal: vec![Vec3::ZERO; n],
            zbuf: vec![f32::INFINITY; n],
            pixel_aspect,
        }
    }

    pub fn width(&self) -> usize {
        self.w
    }
    pub fn height(&self) -> usize {
        self.h
    }

    /// Physical width / height of the whole buffer.
    pub fn aspect(&self) -> f32 {
        self.w as f32 / self.h.max(1) as f32 * self.pixel_aspect
    }

    pub fn index(&self, x: usize, y: usize) -> usize {
        y * self.w + x
    }

    pub fn is_covered(&self, i: usize) -> bool {
        self.depth[i].is_finite()
    }

    pub fn clear(&mut self, color: Vec3) {
        self.color.fill(color);
        self.depth.fill(f32::INFINITY);
        self.normal.fill(Vec3::ZERO);
        self.zbuf.fill(f32::INFINITY);
    }

    /// Resize (contents are cleared to black).
    pub fn resize(&mut self, w: usize, h: usize, pixel_aspect: f32) {
        if (w, h) != (self.w, self.h) {
            *self = Raster::new(w, h, pixel_aspect);
        }
        self.pixel_aspect = pixel_aspect;
    }

    /// Wrap a picture: every opaque pixel is "covered" at depth 1, fully
    /// transparent pixels are empty. `rgba` is row-major, 4 bytes per pixel.
    pub fn from_rgba(w: usize, h: usize, rgba: &[u8], pixel_aspect: f32) -> Self {
        let mut r = Raster::new(w, h, pixel_aspect);
        for (i, px) in rgba.as_chunks::<4>().0.iter().take(w * h).enumerate() {
            let a = px[3] as f32 / 255.0;
            r.color[i] = Vec3::new(px[0] as f32, px[1] as f32, px[2] as f32) / 255.0 * a;
            if px[3] > 0 {
                r.depth[i] = 1.0;
                r.zbuf[i] = 0.5;
            }
        }
        r
    }

    /// Pixel center → normalized device coords (y up).
    pub fn pixel_to_ndc(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(x / self.w as f32 * 2.0 - 1.0, 1.0 - y / self.h as f32 * 2.0)
    }
}

/// A light. Colors may exceed 1 for strong lights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    /// Parallel light travelling along `dir` (e.g. sunlight).
    Directional { dir: Vec3, color: Vec3 },
    /// Light from a point, fading to zero at `range`.
    Point { pos: Vec3, color: Vec3, range: f32 },
}

/// How a surface reacts to light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub color: Vec3,
    /// Light added regardless of lights (glow).
    pub emissive: Vec3,
    /// Shininess highlight strength (0 = matte) and sharpness.
    pub specular: f32,
    pub shininess: f32,
    /// Ignore lights: draw `color` as is.
    pub unlit: bool,
    /// Draw back faces too (thin objects, open meshes).
    pub double_sided: bool,
    /// Texture multiplied into `color` (see `Renderer3D::add_texture`).
    pub texture: Option<TextureId>,
    /// UV multiplier, to repeat a texture across a surface.
    pub uv_scale: Vec2,
    /// Pixels whose texture alpha is below this are not drawn (leaves,
    /// grass, fences). 0 = off.
    pub alpha_cutoff: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            emissive: Vec3::ZERO,
            specular: 0.25,
            shininess: 24.0,
            unlit: false,
            double_sided: false,
            texture: None,
            uv_scale: Vec2::ONE,
            alpha_cutoff: 0.0,
        }
    }
}

impl Material {
    pub fn color(color: Vec3) -> Self {
        Self { color, ..Self::default() }
    }

    /// A textured material (white base color).
    pub fn textured(texture: TextureId) -> Self {
        Self { texture: Some(texture), ..Self::default() }
    }
}

/// Counts from the last frame (for overlays and tuning).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub triangles_in: usize,
    pub triangles_drawn: usize,
    pub pixels_shaded: usize,
}

#[derive(Clone, Copy)]
struct ClipVert {
    clip: Vec4,
    world: Vec3,
    normal: Vec3,
    color: Vec3,
    uv: Vec2,
}

impl ClipVert {
    fn lerp(&self, o: &ClipVert, t: f32) -> ClipVert {
        ClipVert {
            clip: self.clip.lerp(o.clip, t),
            world: self.world.lerp(o.world, t),
            normal: self.normal.lerp(o.normal, t),
            color: self.color.lerp(o.color, t),
            uv: self.uv.lerp(o.uv, t),
        }
    }
}

/// Draws meshes into a [`Raster`] through a [`Camera3D`].
///
/// To show 3D in part of the screen, call [`Renderer3D::fit`] each frame with
/// the grid rectangle, the sub-cell resolution and `Ctx::cell_aspect()`, then
/// convert with [`crate::ascii::draw`] into the same rectangle.
#[derive(Clone, Debug)]
pub struct Renderer3D {
    pub raster: Raster,
    pub camera: Camera3D,
    pub lights: Vec<Light>,
    pub ambient: Vec3,
    pub stats: Stats,
    view: Rect,
    sub: (u32, u32),
    view_proj: Mat4,
    textures: Vec<Texture>,
}

impl Renderer3D {
    /// A renderer for a `w`×`h` pixel buffer.
    pub fn new(w: usize, h: usize, pixel_aspect: f32) -> Self {
        Self {
            raster: Raster::new(w, h, pixel_aspect),
            camera: Camera3D::default(),
            lights: vec![Light::Directional { dir: Vec3::new(-0.5, -1.0, -0.6).normalize(), color: Vec3::ONE }],
            ambient: Vec3::splat(0.15),
            stats: Stats::default(),
            view: Rect::new(0, 0, w as i32, h as i32),
            sub: (1, 1),
            view_proj: Mat4::IDENTITY,
            textures: Vec::new(),
        }
    }

    /// A renderer sized for a grid rectangle (see [`Renderer3D::fit`]).
    pub fn for_view(view: Rect, sub: (u32, u32), cell_aspect: f32) -> Self {
        let mut r = Self::new(1, 1, 1.0);
        r.fit(view, sub, cell_aspect);
        r
    }

    /// Size the buffers for `view` (grid cells) at `sub` pixels per cell.
    /// `cell_aspect` = cell width / height. Cheap if nothing changed.
    pub fn fit(&mut self, view: Rect, sub: (u32, u32), cell_aspect: f32) {
        let sub = (sub.0.max(1), sub.1.max(1));
        let (w, h) = ((view.w.max(1) as u32 * sub.0) as usize, (view.h.max(1) as u32 * sub.1) as usize);
        self.raster.resize(w, h, cell_aspect * sub.1 as f32 / sub.0 as f32);
        self.view = view;
        self.sub = sub;
    }

    /// The grid rectangle this renderer was fitted to.
    pub fn view(&self) -> Rect {
        self.view
    }

    pub fn sub(&self) -> (u32, u32) {
        self.sub
    }

    /// Clear to a background color and start a frame.
    pub fn begin(&mut self, background: Vec3) {
        self.raster.clear(background);
        self.stats = Stats::default();
        self.view_proj = self.camera.view_proj(self.raster.aspect());
    }

    /// The ray through the center of a grid cell (mouse picking).
    pub fn cell_ray(&self, cell: Point) -> Ray {
        let rel = cell - self.view.pos();
        let ndc = self
            .raster
            .pixel_to_ndc((rel.x as f32 + 0.5) * self.sub.0 as f32, (rel.y as f32 + 0.5) * self.sub.1 as f32);
        self.camera.ray(ndc, self.raster.aspect())
    }

    /// The grid cell showing a world point (labels over 3D), if in front.
    pub fn world_to_cell(&self, world: Vec3) -> Option<Point> {
        let ndc = self.camera.project(world, self.raster.aspect())?;
        let x = (ndc.x + 1.0) / 2.0 * self.view.w as f32;
        let y = (1.0 - ndc.y) / 2.0 * self.view.h as f32;
        Some(self.view.pos() + Point::new(x.floor() as i32, y.floor() as i32))
    }

    /// Register a texture for materials to use.
    pub fn add_texture(&mut self, texture: Texture) -> TextureId {
        self.textures.push(texture);
        TextureId(self.textures.len() as u32 - 1)
    }

    pub fn texture(&self, id: TextureId) -> Option<&Texture> {
        self.textures.get(id.0 as usize)
    }

    /// Draw a mesh with a model transform.
    pub fn draw(&mut self, mesh: &Mesh, model: Mat4, mat: &Material) {
        let normal_m = Mat3::from_mat4(model).inverse().transpose();
        let vp = self.view_proj;
        let verts: Vec<ClipVert> = mesh
            .vertices
            .iter()
            .map(|v| {
                let world = model.transform_point3(v.pos);
                ClipVert {
                    clip: vp * world.extend(1.0),
                    world,
                    normal: (normal_m * v.normal).normalize_or_zero(),
                    color: v.color * mat.color,
                    uv: v.uv * mat.uv_scale,
                }
            })
            .collect();
        for t in mesh.indices.as_chunks::<3>().0 {
            let Some(tri) = t.iter().map(|&i| verts.get(i as usize).copied()).collect::<Option<Vec<_>>>() else {
                continue; // bad index: skip, don't panic
            };
            self.stats.triangles_in += 1;
            self.clip_and_raster([tri[0], tri[1], tri[2]], mat);
        }
    }

    /// Clip against the near plane (z ≥ 0) so geometry crossing the camera
    /// never explodes, then rasterize the 0–2 resulting triangles.
    fn clip_and_raster(&mut self, tri: [ClipVert; 3], mat: &Material) {
        let inside = |v: &ClipVert| v.clip.z >= 0.0 && v.clip.w > 1e-6;
        let n_in = tri.iter().filter(|v| inside(v)).count();
        if n_in == 3 {
            self.raster_tri(tri, mat);
            return;
        }
        if n_in == 0 {
            return;
        }
        // Sutherland–Hodgman on one plane.
        let mut poly: Vec<ClipVert> = Vec::with_capacity(4);
        for i in 0..3 {
            let (a, b) = (tri[i], tri[(i + 1) % 3]);
            let (da, db) = (a.clip.z, b.clip.z);
            if inside(&a) {
                poly.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                let v = a.lerp(&b, t);
                if v.clip.w > 1e-6 {
                    poly.push(v);
                }
            }
        }
        for k in 1..poly.len().saturating_sub(1) {
            self.raster_tri([poly[0], poly[k], poly[k + 1]], mat);
        }
    }

    fn raster_tri(&mut self, v: [ClipVert; 3], mat: &Material) {
        let (w, h) = (self.raster.w as f32, self.raster.h as f32);
        let inv_w = v.map(|v| 1.0 / v.clip.w);
        let ndc = [0, 1, 2].map(|i| v[i].clip.xyz() * inv_w[i]);
        let sp = ndc.map(|n| Vec2::new((n.x + 1.0) * 0.5 * w, (1.0 - n.y) * 0.5 * h));
        // Snap to a 1/256-pixel grid and test edges in exact integer math, so
        // pixels on an edge shared by two triangles are drawn exactly once.
        const SUB: f32 = 256.0;
        if sp.iter().any(|p| !p.is_finite() || p.abs().max_element() > 1e9) {
            return;
        }
        let q = sp.map(|p| ((p.x * SUB).round() as i64, (p.y * SUB).round() as i64));
        let iedge = |a: (i64, i64), b: (i64, i64), p: (i64, i64)| -> i128 {
            (b.0 - a.0) as i128 * (p.1 - a.1) as i128 - (b.1 - a.1) as i128 * (p.0 - a.0) as i128
        };
        let area = iedge(q[0], q[1], q[2]);
        // Screen y points down, so front faces (CCW in world) have area < 0.
        let front = area < 0;
        if area == 0 || (!front && !mat.double_sided) {
            return;
        }
        // Bounding box, clipped to the buffer (x/y clipping happens here).
        let min = sp[0].min(sp[1]).min(sp[2]);
        let max = sp[0].max(sp[1]).max(sp[2]);
        let x0 = min.x.floor().max(0.0) as i32;
        let y0 = min.y.floor().max(0.0) as i32;
        let x1 = (max.x.ceil().min(w) as i32) - 1;
        let y1 = (max.y.ceil().min(h) as i32) - 1;
        if x0 > x1 || y0 > y1 {
            return;
        }
        self.stats.triangles_drawn += 1;
        // Orient edges so "inside" is ≥ 0 regardless of winding.
        let s: i128 = if area < 0 { -1 } else { 1 };
        let ia = 1.0 / (area * s) as f64;
        // Top-left rule: a pixel exactly on an edge is inside only for top or
        // left edges (so exactly one of two neighbors owns it).
        let bias = |a: (i64, i64), b: (i64, i64)| -> i128 {
            let (dx, dy) = ((b.0 - a.0) as i128 * s, (b.1 - a.1) as i128 * s);
            if (dy == 0 && dx < 0) || dy > 0 { 0 } else { -1 }
        };
        let edges = [(q[1], q[2]), (q[2], q[0]), (q[0], q[1])];
        let biases = edges.map(|(a, b)| bias(a, b));
        let eye = self.camera.position;
        let half = (SUB / 2.0) as i64;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let p = (x as i64 * SUB as i64 + half, y as i64 * SUB as i64 + half);
                let e = edges.map(|(a, b)| iedge(a, b, p) * s);
                if e[0] + biases[0] < 0 || e[1] + biases[1] < 0 || e[2] + biases[2] < 0 {
                    continue;
                }
                let e = e.map(|v| v as f64);
                let b = [(e[0] * ia) as f32, (e[1] * ia) as f32, (e[2] * ia) as f32];
                let z = b[0] * ndc[0].z + b[1] * ndc[1].z + b[2] * ndc[2].z;
                if !(0.0..=1.0).contains(&z) {
                    continue; // beyond the far plane
                }
                let i = y as usize * self.raster.w + x as usize;
                if z >= self.raster.zbuf[i] {
                    continue;
                }
                // Perspective-correct weights.
                let pw = [b[0] * inv_w[0], b[1] * inv_w[1], b[2] * inv_w[2]];
                let sum = pw[0] + pw[1] + pw[2];
                let pw = pw.map(|k| k / sum);
                let lerp3 = |f: fn(&ClipVert) -> Vec3| f(&v[0]) * pw[0] + f(&v[1]) * pw[1] + f(&v[2]) * pw[2];
                let world = lerp3(|v| v.world);
                let mut n = lerp3(|v| v.normal).normalize_or_zero();
                if !front {
                    n = -n;
                }
                let mut base = lerp3(|v| v.color);
                if let Some(tex) = mat.texture.and_then(|t| self.textures.get(t.0 as usize)) {
                    let uv = v[0].uv * pw[0] + v[1].uv * pw[1] + v[2].uv * pw[2];
                    let t = tex.sample(uv);
                    if t.w < mat.alpha_cutoff {
                        continue;
                    }
                    base *= t.truncate();
                }
                let color = if mat.unlit { base + mat.emissive } else { self.shade(world, n, base, eye, mat) };
                self.raster.zbuf[i] = z;
                self.raster.depth[i] = self.camera.linear_depth(z);
                self.raster.color[i] = color;
                self.raster.normal[i] = n;
                self.stats.pixels_shaded += 1;
            }
        }
    }

    fn shade(&self, pos: Vec3, n: Vec3, base: Vec3, eye: Vec3, mat: &Material) -> Vec3 {
        let mut diffuse = self.ambient;
        let mut spec = Vec3::ZERO;
        let view_dir = (eye - pos).normalize_or_zero();
        for l in &self.lights {
            let (to_light, color) = match *l {
                Light::Directional { dir, color } => (-dir.normalize_or_zero(), color),
                Light::Point { pos: lp, color, range } => {
                    let d = lp - pos;
                    let dist = d.length();
                    let k = (1.0 - dist / range.max(1e-4)).max(0.0);
                    (d / dist.max(1e-6), color * k * k)
                }
            };
            let ndl = n.dot(to_light);
            if ndl <= 0.0 {
                continue;
            }
            diffuse += color * ndl;
            if mat.specular > 0.0 {
                let half = (to_light + view_dir).normalize_or_zero();
                spec += color * mat.specular * n.dot(half).max(0.0).powf(mat.shininess);
            }
        }
        base * diffuse + spec + mat.emissive
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Projection;

    fn renderer() -> Renderer3D {
        let mut r = Renderer3D::new(64, 48, 1.0);
        r.camera = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
        r
    }

    fn covered(r: &Raster) -> usize {
        (0..r.width() * r.height()).filter(|&i| r.is_covered(i)).count()
    }

    #[test]
    fn cube_draws_front_faces_and_centers() {
        let mut r = renderer();
        r.begin(Vec3::ZERO);
        r.draw(&Mesh::cube(1.5), Mat4::from_rotation_y(0.5), &Material::default());
        let c = covered(&r.raster);
        assert!(c > 200 && c < 64 * 48 / 2, "covered {c}");
        let mid = r.raster.index(32, 24);
        assert!(r.raster.is_covered(mid));
        assert!(r.raster.depth[mid] > 3.5 && r.raster.depth[mid] < 5.0, "depth {}", r.raster.depth[mid]);
        assert!(r.stats.triangles_drawn <= 6, "back faces culled: {:?}", r.stats);
        assert!(!r.raster.is_covered(0), "corners empty");
    }

    #[test]
    fn shared_edges_have_no_gaps_or_overlaps() {
        // A full-screen quad made of two triangles must shade each pixel once.
        let mut r = Renderer3D::new(37, 23, 1.0);
        r.camera.projection = Projection::Orthographic { height: 2.0 };
        r.camera.position = Vec3::new(0.0, 0.0, 1.0);
        r.begin(Vec3::ZERO);
        let mut m = Mesh::plane(2.0 * 37.0 / 23.0, 7);
        m.transform(
            Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2)
                * Mat4::from_scale(Vec3::new(1.0, 1.0, 23.0 / 37.0 * 37.0 / 23.0)),
        );
        r.draw(&m, Mat4::IDENTITY, &Material { double_sided: true, ..Material::default() });
        assert_eq!(covered(&r.raster), 37 * 23);
        assert_eq!(r.stats.pixels_shaded, 37 * 23, "no pixel drawn twice");
    }

    #[test]
    fn depth_test_keeps_nearest() {
        let mut r = renderer();
        r.begin(Vec3::ZERO);
        let red = Material { unlit: true, ..Material::color(Vec3::X) };
        let green = Material { unlit: true, ..Material::color(Vec3::Y) };
        r.draw(&Mesh::cube(1.0), Mat4::from_translation(Vec3::new(0.0, 0.0, 1.0)), &red);
        r.draw(&Mesh::cube(2.0), Mat4::IDENTITY, &green); // farther, drawn later
        assert!((r.raster.color[r.raster.index(32, 24)] - Vec3::X).length() < 1e-4);
    }

    #[test]
    fn geometry_through_the_camera_is_clipped_safely() {
        let mut r = renderer();
        r.camera.position = Vec3::ZERO; // inside the cube
        r.begin(Vec3::ZERO);
        r.draw(&Mesh::cube(4.0), Mat4::IDENTITY, &Material { double_sided: true, ..Material::default() });
        let holes: Vec<(usize, usize)> =
            (0..64 * 48).filter(|&i| !r.raster.is_covered(i)).map(|i| (i % 64, i / 64)).collect();
        assert!(holes.is_empty(), "inside faces fill the view; holes {:?}", &holes[..holes.len().min(12)]);
        assert!(r.raster.color.iter().all(|c| c.is_finite()));
        // A huge plane crossing the near plane.
        r.camera = Camera3D::looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, -10.0), 70.0);
        r.begin(Vec3::ZERO);
        r.draw(&Mesh::plane(1000.0, 1), Mat4::IDENTITY, &Material::default());
        let bottom = r.raster.index(32, 47);
        assert!(r.raster.is_covered(bottom) && !r.raster.is_covered(r.raster.index(32, 0)));
        assert!(r.raster.depth.iter().all(|d| !d.is_nan()));
    }

    #[test]
    fn lighting_faces_light() {
        let mut r = renderer();
        r.lights = vec![Light::Directional { dir: Vec3::NEG_Z, color: Vec3::ONE }];
        r.ambient = Vec3::ZERO;
        r.begin(Vec3::ZERO);
        r.draw(&Mesh::sphere(1.5, 24, 16), Mat4::IDENTITY, &Material { specular: 0.0, ..Material::default() });
        let center = r.raster.color[r.raster.index(32, 24)].x;
        let rim = (0..64).map(|x| r.raster.index(x, 24)).find(|&i| r.raster.is_covered(i)).unwrap();
        assert!(center > 0.95 && r.raster.color[rim].x < center * 0.6, "center {center} rim {}", r.raster.color[rim].x);
    }

    #[test]
    fn fit_and_picking_round_trip() {
        let mut r = Renderer3D::for_view(Rect::new(10, 5, 40, 20), (2, 4), 0.5);
        assert_eq!((r.raster.width(), r.raster.height()), (80, 80));
        assert!((r.raster.aspect() - 1.0).abs() < 1e-6, "40×0.5 by 20 cells is square");
        r.camera = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
        r.begin(Vec3::ZERO);
        assert_eq!(r.world_to_cell(Vec3::ZERO), Some(Point::new(30, 15)));
        let ray = r.cell_ray(Point::new(30, 15));
        assert!(ray.hit_sphere(Vec3::ZERO, 0.2).is_some());
        let ray = r.cell_ray(Point::new(12, 6));
        assert!(ray.hit_sphere(Vec3::ZERO, 0.5).is_none());
    }
}
