//! 3D camera and an orbit controller.
//!
//! Right-handed, +Y up; yaw 0 / pitch 0 looks down -Z. Depth is 0..1
//! (near..far). A camera knows nothing about pixels: the renderer gives it
//! the aspect ratio of the area it draws into, so the same camera works for
//! any view rectangle, sub-cell resolution and font.

use glam::{Mat4, Vec2, Vec3, Vec4Swizzles};

/// How the scene is flattened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// Vertical field of view in radians.
    Perspective { fov_y: f32 },
    /// Visible height in world units.
    Orthographic { height: f32 },
}

/// A ray in world space (`dir` is normalized).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

impl Ray {
    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.dir * t
    }

    /// Distance along the ray to the plane `dot(p, normal) = d`, if ahead.
    pub fn hit_plane(&self, normal: Vec3, d: f32) -> Option<f32> {
        let den = self.dir.dot(normal);
        if den.abs() < 1e-6 {
            return None;
        }
        let t = (d - self.origin.dot(normal)) / den;
        (t >= 0.0).then_some(t)
    }

    /// Distance to a sphere's surface, if hit.
    pub fn hit_sphere(&self, center: Vec3, radius: f32) -> Option<f32> {
        let oc = self.origin - center;
        let b = oc.dot(self.dir);
        let c = oc.length_squared() - radius * radius;
        let disc = b * b - c;
        if disc < 0.0 {
            return None;
        }
        let s = disc.sqrt();
        [-b - s, -b + s].into_iter().find(|&t| t >= 0.0)
    }
}

const MAX_PITCH: f32 = 89.0 * std::f32::consts::PI / 180.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera3D {
    pub position: Vec3,
    /// Turn around +Y in radians; positive turns right.
    pub yaw: f32,
    /// Look up (+) or down (-) in radians, kept within ±89°.
    pub pitch: f32,
    pub projection: Projection,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 0.0, 5.0),
            yaw: 0.0,
            pitch: 0.0,
            projection: Projection::Perspective { fov_y: 60f32.to_radians() },
            near: 0.05,
            far: 500.0,
        }
    }
}

impl Camera3D {
    /// A perspective camera at `position` looking at `target`.
    pub fn looking_at(position: Vec3, target: Vec3, fov_y_degrees: f32) -> Self {
        let mut c = Self {
            position,
            projection: Projection::Perspective { fov_y: fov_y_degrees.to_radians() },
            ..Self::default()
        };
        c.look_at(target);
        c
    }

    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.clamp(-MAX_PITCH, MAX_PITCH).sin_cos();
        Vec3::new(sy * cp, sp, -cy * cp)
    }

    pub fn right(&self) -> Vec3 {
        self.forward().cross(Vec3::Y).normalize()
    }

    pub fn up(&self) -> Vec3 {
        self.right().cross(self.forward())
    }

    /// Turn to face a point.
    pub fn look_at(&mut self, target: Vec3) {
        let d = target - self.position;
        if d.length_squared() < 1e-12 {
            return;
        }
        let d = d.normalize();
        self.yaw = d.x.atan2(-d.z);
        self.pitch = d.y.clamp(-1.0, 1.0).asin().clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Turn by the given angles (radians).
    pub fn rotate(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw += dyaw;
        self.pitch = (self.pitch + dpitch).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Move relative to where the camera looks: x right, y up, z forward.
    pub fn move_local(&mut self, d: Vec3) {
        self.position += self.right() * d.x + Vec3::Y * d.y + self.forward() * d.z;
    }

    /// Zoom in by `factor` (> 1 = closer view): narrows the fov
    /// (5°–150°) or shrinks the orthographic height.
    pub fn zoom_by(&mut self, factor: f32) {
        let f = factor.max(1e-3);
        self.projection = match self.projection {
            Projection::Perspective { fov_y } => {
                Projection::Perspective { fov_y: (fov_y / f).clamp(5f32.to_radians(), 150f32.to_radians()) }
            }
            Projection::Orthographic { height } => Projection::Orthographic { height: (height / f).max(1e-3) },
        };
    }

    pub fn view(&self) -> Mat4 {
        glam::camera::rh::view::look_to_mat4(self.position, self.forward(), Vec3::Y)
    }

    /// The near and far planes actually used (kept valid).
    pub fn depth_range(&self) -> (f32, f32) {
        let near = self.near.max(1e-4);
        (near, self.far.max(near * 2.0))
    }

    /// View-space depth (distance in front of the camera) for a depth-buffer
    /// value (NDC z, 0..1).
    pub fn linear_depth(&self, z_ndc: f32) -> f32 {
        let (n, f) = self.depth_range();
        match self.projection {
            Projection::Perspective { .. } => f * n / (f - z_ndc * (f - n)),
            Projection::Orthographic { .. } => n + z_ndc * (f - n),
        }
    }

    /// Projection for an output `aspect` = physical width / height.
    pub fn projection(&self, aspect: f32) -> Mat4 {
        let aspect = aspect.max(1e-6);
        let (near, far) = self.depth_range();
        match self.projection {
            Projection::Perspective { fov_y } => glam::camera::rh::proj::directx::perspective(fov_y, aspect, near, far),
            Projection::Orthographic { height } => {
                let (hh, hw) = (height / 2.0, height / 2.0 * aspect);
                glam::camera::rh::proj::directx::orthographic(-hw, hw, -hh, hh, near, far)
            }
        }
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
    }

    /// World point → normalized device coords (x, y in -1..1, y up; z depth
    /// 0..1). `None` if behind the camera.
    pub fn project(&self, world: Vec3, aspect: f32) -> Option<Vec3> {
        let c = self.view_proj(aspect) * world.extend(1.0);
        (c.w > 1e-6 && c.z >= 0.0).then(|| c.xyz() / c.w)
    }

    /// The ray through a point in normalized device coords (y up).
    pub fn ray(&self, ndc: Vec2, aspect: f32) -> Ray {
        let inv = self.view_proj(aspect).inverse();
        let a = inv.project_point3(ndc.extend(0.0));
        let b = inv.project_point3(ndc.extend(1.0));
        Ray { origin: a, dir: (b - a).normalize_or(self.forward()) }
    }
}

/// Orbit a target: drag to rotate, wheel to change distance. Call
/// [`Orbit::apply`] to place a camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub min_distance: f32,
    pub max_distance: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self { target: Vec3::ZERO, distance: 5.0, yaw: 0.0, pitch: -0.3, min_distance: 0.5, max_distance: 200.0 }
    }
}

impl Orbit {
    pub fn rotate(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw += dyaw;
        self.pitch = (self.pitch + dpitch).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Move closer by `factor` (> 1 = closer).
    pub fn zoom_by(&mut self, factor: f32) {
        self.distance = (self.distance / factor.max(1e-3)).clamp(self.min_distance, self.max_distance);
    }

    /// Slide the target sideways/up in the camera's plane.
    pub fn pan(&mut self, cam: &Camera3D, dx: f32, dy: f32) {
        self.target += cam.right() * dx + cam.up() * dy;
    }

    pub fn apply(&self, cam: &mut Camera3D) {
        cam.yaw = self.yaw;
        cam.pitch = self.pitch;
        cam.position = self.target - cam.forward() * self.distance;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-3
    }

    #[test]
    fn looking_at_projects_target_to_center() {
        let cam = Camera3D::looking_at(Vec3::new(3.0, 2.0, 4.0), Vec3::new(0.5, 0.0, -1.0), 60.0);
        let p = cam.project(Vec3::new(0.5, 0.0, -1.0), 1.6).unwrap();
        assert!(p.x.abs() < 1e-3 && p.y.abs() < 1e-3 && (0.0..1.0).contains(&p.z));
        assert!(cam.project(Vec3::new(6.0, 4.0, 9.0), 1.6).is_none(), "behind");
    }

    #[test]
    fn axes_are_orthonormal() {
        let mut cam = Camera3D::default();
        cam.rotate(0.7, -0.4);
        let (f, r, u) = (cam.forward(), cam.right(), cam.up());
        assert!(f.dot(r).abs() < 1e-5 && f.dot(u).abs() < 1e-5 && r.dot(u).abs() < 1e-5);
        assert!((f.length() - 1.0).abs() < 1e-5 && u.y > 0.0);
        assert!(close(Camera3D::default().forward(), -Vec3::Z));
        cam.rotate(0.0, 10.0);
        assert!(cam.pitch <= MAX_PITCH, "pitch clamped");
    }

    #[test]
    fn center_ray_goes_forward_and_hits() {
        for proj in [Projection::Perspective { fov_y: 1.0 }, Projection::Orthographic { height: 4.0 }] {
            let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
            cam.projection = proj;
            let r = cam.ray(Vec2::ZERO, 2.0);
            assert!(close(r.dir, -Vec3::Z), "{proj:?} {r:?}");
            assert!((r.hit_sphere(Vec3::ZERO, 1.0).unwrap() - (r.origin.z - 1.0)).abs() < 1e-3);
            // Off-center rays project back to the same spot.
            let ndc = Vec2::new(0.4, -0.3);
            let r = cam.ray(ndc, 2.0);
            let p = cam.project(r.at(3.0), 2.0).unwrap();
            assert!((p.truncate() - ndc).length() < 1e-3, "{proj:?}");
        }
    }

    #[test]
    fn orbit_places_camera_at_distance_facing_target() {
        let mut o = Orbit { target: Vec3::new(1.0, 2.0, 3.0), distance: 4.0, ..Default::default() };
        o.rotate(1.0, 0.2);
        let mut cam = Camera3D::default();
        o.apply(&mut cam);
        assert!(((cam.position - o.target).length() - 4.0).abs() < 1e-4);
        assert!(close((o.target - cam.position).normalize(), cam.forward()));
        o.zoom_by(100.0);
        assert_eq!(o.distance, o.min_distance);
    }

    #[test]
    fn zoom_changes_fov_within_limits() {
        let mut cam = Camera3D::default();
        cam.zoom_by(1000.0);
        assert_eq!(cam.projection, Projection::Perspective { fov_y: 5f32.to_radians() });
        cam.projection = Projection::Orthographic { height: 10.0 };
        cam.zoom_by(2.0);
        assert_eq!(cam.projection, Projection::Orthographic { height: 5.0 });
    }
}
