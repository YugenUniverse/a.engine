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
    Perspective {
        /// Edge to edge, top to bottom (radians).
        fov_y: f32,
    },
    /// Visible height in world units.
    Orthographic {
        /// World units, top to bottom.
        height: f32,
    },
}

/// A ray in world space (`dir` is normalized).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    /// Where it starts.
    pub origin: Vec3,
    /// Where it goes (unit length).
    pub dir: Vec3,
}

impl Ray {
    /// The point `t` along it.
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
/// A 3D camera: where it is, how it is turned, and its lens. Rigs (`Orbit`, `Follow`, `FlyCam`, `FirstPerson`, `Isometric`, `CameraPath`) set one each frame.
pub struct Camera3D {
    /// Where it is.
    pub position: Vec3,
    /// Turn around +Y in radians; positive turns right.
    pub yaw: f32,
    /// Look up (+) or down (-) in radians, kept within ±89°.
    pub pitch: f32,
    /// Tilt around the view direction in radians: positive leans the
    /// camera's top to the left, so the picture turns clockwise (shake, a
    /// banking flight, a dutch angle). Camera-facing glyph sprites stay
    /// upright in the world (they lean with the picture).
    pub roll: f32,
    /// Its lens.
    pub projection: Projection,
    /// Nothing nearer than this is drawn.
    pub near: f32,
    /// Nothing farther than this is drawn.
    pub far: f32,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 0.0, 5.0),
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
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

    /// Where it looks (unit length).
    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.clamp(-MAX_PITCH, MAX_PITCH).sin_cos();
        Vec3::new(sy * cp, sp, -cy * cp)
    }

    /// The picture's right, in the world (tilted by `roll`).
    pub fn right(&self) -> Vec3 {
        let (r, u) = self.level_axes();
        if self.roll == 0.0 {
            return r;
        }
        let (s, c) = self.roll.sin_cos();
        r * c + u * s
    }

    /// The picture's up, in the world (tilted by `roll`).
    pub fn up(&self) -> Vec3 {
        let (r, u) = self.level_axes();
        if self.roll == 0.0 {
            return u;
        }
        let (s, c) = self.roll.sin_cos();
        u * c - r * s
    }

    /// Right and up without roll.
    fn level_axes(&self) -> (Vec3, Vec3) {
        let f = self.forward();
        let r = f.cross(Vec3::Y).normalize();
        (r, r.cross(f))
    }

    /// Where "ahead" is on the ground: the view direction flattened (for
    /// walking relative to the camera, whatever its pitch and roll).
    pub fn ground_forward(&self) -> Vec3 {
        let (s, c) = self.yaw.sin_cos();
        Vec3::new(s, 0.0, -c)
    }

    /// The ground's right as seen from the camera (flat).
    pub fn ground_right(&self) -> Vec3 {
        let (s, c) = self.yaw.sin_cos();
        Vec3::new(c, 0.0, s)
    }

    /// This camera turned by `[yaw, pitch, roll]` (radians): for shake
    /// (`ae_fx::Shake::rotation` gives them) or a look about that doesn't
    /// change the rig.
    pub fn turned(mut self, [yaw, pitch, roll]: [f32; 3]) -> Self {
        self.yaw += yaw;
        self.pitch = (self.pitch + pitch).clamp(-MAX_PITCH, MAX_PITCH);
        self.roll += roll;
        self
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

    /// Move relative to where the camera looks: x right (level), y up, z
    /// forward.
    pub fn move_local(&mut self, d: Vec3) {
        self.position += self.level_axes().0 * d.x + Vec3::Y * d.y + self.forward() * d.z;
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

    /// The world-to-camera matrix.
    pub fn view(&self) -> Mat4 {
        glam::camera::rh::view::look_to_mat4(self.position, self.forward(), self.up())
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

    /// Projection times view, for a picture `aspect` wide per unit high.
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
    /// The point it circles.
    pub target: Vec3,
    /// How far from it.
    pub distance: f32,
    /// Turned around it (radians).
    pub yaw: f32,
    /// The camera's pitch (radians; below 0 looks down from above).
    pub pitch: f32,
    /// The nearest `zoom` brings it.
    pub min_distance: f32,
    /// The farthest `zoom` takes it.
    pub max_distance: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self { target: Vec3::ZERO, distance: 5.0, yaw: 0.0, pitch: -0.3, min_distance: 0.5, max_distance: 200.0 }
    }
}

impl Orbit {
    /// Turns it (radians), the pitch kept short of straight up or down.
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

    /// Places `cam` on the orbit, looking at the target.
    pub fn apply(&self, cam: &mut Camera3D) {
        cam.yaw = self.yaw;
        cam.pitch = self.pitch;
        cam.position = self.target - cam.forward() * self.distance;
    }
}

/// A free-flying camera (editors, inspecting a scene, spectating): moves
/// along where it looks, turns by mouse. Input-agnostic: give
/// [`FlyCam::update`] the move axes each frame, [`FlyCam::rotate`] the
/// mouse motion, then [`FlyCam::apply`] to place a camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlyCam {
    /// Where it is.
    pub position: Vec3,
    /// Turned around +Y (radians).
    pub yaw: f32,
    /// Looking up (+) or down (radians).
    pub pitch: f32,
    /// Metres per second.
    pub speed: f32,
    /// The slowest `speed` goes.
    pub min_speed: f32,
    /// The fastest `speed` goes.
    pub max_speed: f32,
    /// Current velocity (eases toward the input, so starts and stops glide).
    pub velocity: Vec3,
    /// How fast the velocity follows the input (per second; higher = snappier).
    pub response: f32,
}

impl Default for FlyCam {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 1.0, 5.0),
            yaw: 0.0,
            pitch: 0.0,
            speed: 3.0,
            min_speed: 0.1,
            max_speed: 100.0,
            velocity: Vec3::ZERO,
            response: 12.0,
        }
    }
}

impl FlyCam {
    /// Start where `cam` is, looking where it looks.
    pub fn from_camera(cam: &Camera3D) -> Self {
        Self { position: cam.position, yaw: cam.yaw, pitch: cam.pitch, ..Self::default() }
    }

    /// Turns it (radians).
    pub fn rotate(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw += dyaw;
        self.pitch = (self.pitch + dpitch).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Faster by `factor` (> 1) or slower (< 1).
    pub fn speed_by(&mut self, factor: f32) {
        self.speed = (self.speed * factor.max(1e-3)).clamp(self.min_speed, self.max_speed);
    }

    /// Move for `dt` seconds: `forward` along the view (pitch included),
    /// `right` sideways, `up` straight up (world Y); each -1..1.
    pub fn update(&mut self, forward: f32, right: f32, up: f32, dt: f32) {
        let cam = Camera3D { yaw: self.yaw, pitch: self.pitch, ..Camera3D::default() };
        let mut wish = cam.forward() * forward + cam.right() * right + Vec3::Y * up;
        if wish.length_squared() > 1.0 {
            wish = wish.normalize();
        }
        let ease = 1.0 - (-self.response.max(0.0) * dt.max(0.0)).exp();
        self.velocity += (wish * self.speed - self.velocity) * ease;
        self.position += self.velocity * dt.max(0.0);
    }

    /// Places `cam` where it is, looking where it looks.
    pub fn apply(&self, cam: &mut Camera3D) {
        cam.position = self.position;
        cam.yaw = self.yaw;
        cam.pitch = self.pitch;
    }
}

/// A camera that follows something moving (a player, a cart, a bird):
/// an [`Orbit`] whose target, distance and turn ease toward goals, so the
/// view glides after it instead of being bolted on.
///
/// Each frame: [`track`](Follow::track) the subject, [`update`](Follow::update)
/// with the frame time, then [`apply`](Follow::apply). Zooming eases in
/// log space ([`zoom_to`](Follow::zoom_to)), so a shot from a whole valley
/// down to a face moves at an even pace. The orbit stays free to turn by
/// hand (`follow.orbit.rotate`); with `turn` > 0 it swings back behind the
/// subject's heading while it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    /// The orbit around the subject (turn it by hand freely).
    pub orbit: Orbit,
    /// Where the subject is (set by `track`): the orbit's target eases here.
    pub goal: Vec3,
    /// The distance the camera eases toward.
    pub goal_distance: f32,
    /// Looked-at point above the subject's feet (the chest, not the toes).
    pub offset: Vec3,
    /// Seconds to close most (63%) of the gap to the subject.
    pub lag: f32,
    /// Seconds to close most of the gap in zoom.
    pub zoom_lag: f32,
    /// How fast it swings behind the heading (per second; 0 = never).
    pub turn: f32,
    /// The subject's heading (set by `track`), if it moves.
    pub heading: Option<Vec3>,
    /// How far back the camera may be before something is in the way
    /// (see [`keep_clear`](Follow::keep_clear); infinite when clear).
    pub clear: f32,
    /// Seconds to ease back out once the way is clear again.
    pub clear_lag: f32,
    /// Seconds to ease in toward something in the way (it starts early:
    /// see `clear_ramp`; it never goes through what it sees).
    pub clear_in_lag: f32,
    /// How far behind the camera an obstacle starts drawing it in
    /// (metres): it ramps in as a wall comes near, instead of jumping
    /// when the wall crosses the line of sight.
    pub clear_ramp: f32,
    /// Radius of the wide cast that sees obstacles coming from the side
    /// (a pillar swinging into view as the camera orbits), so the camera
    /// ramps in before the wall is in the line of sight (metres).
    pub clear_width: f32,
    /// How far past `near` the camera may be for a moment while it eases
    /// in fast (`near` keeps a margin from the wall: the cast ball's
    /// radius and more), so a wall that swings in suddenly is a quick
    /// glide, not a cut (metres).
    pub clear_give: f32,
}

impl Follow {
    /// Following from `orbit`.
    pub fn new(orbit: Orbit) -> Self {
        Self {
            goal: orbit.target,
            goal_distance: orbit.distance,
            orbit,
            offset: Vec3::ZERO,
            lag: 0.25,
            zoom_lag: 0.6,
            turn: 0.0,
            heading: None,
            clear: f32::INFINITY,
            clear_lag: 0.6,
            clear_in_lag: 0.4,
            clear_ramp: 2.5,
            clear_width: 0.9,
            clear_give: 0.3,
        }
    }

    /// The subject's position this frame (feet), and its heading if it
    /// moves (`None` standing still: the camera doesn't swing).
    pub fn track(&mut self, at: Vec3, heading: Option<Vec3>) {
        self.goal = at;
        self.heading = heading.map(|h| Vec3::new(h.x, 0.0, h.z)).filter(|h| h.length_squared() > 1e-8);
    }

    /// Ease toward this distance (clamped to the orbit's limits).
    pub fn zoom_to(&mut self, distance: f32) {
        self.goal_distance = distance.clamp(self.orbit.min_distance, self.orbit.max_distance);
    }

    /// Ease toward a distance `factor` times closer (> 1 = closer).
    pub fn zoom_by(&mut self, factor: f32) {
        self.zoom_to(self.goal_distance / factor.max(1e-3));
    }

    /// Jump straight to the goals (a cut, not a glide).
    pub fn snap(&mut self) {
        self.orbit.target = self.goal + self.offset;
        self.orbit.distance = self.goal_distance;
    }

    /// Advance the easing by `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        let ease = |lag: f32| if lag <= 0.0 { 1.0 } else { 1.0 - (-dt.max(0.0) / lag).exp() };
        let goal = self.goal + self.offset;
        self.orbit.target += (goal - self.orbit.target) * ease(self.lag);
        let (d, g) = (self.orbit.distance.max(1e-4).ln(), self.goal_distance.max(1e-4).ln());
        self.orbit.distance = (d + (g - d) * ease(self.zoom_lag)).exp();
        if let Some(h) = self.heading.filter(|_| self.turn > 0.0) {
            // Yaw that looks along the heading (forward = heading).
            let want = h.x.atan2(-h.z);
            let gap =
                (want - self.orbit.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            self.orbit.yaw += gap * (1.0 - (-dt.max(0.0) * self.turn).exp());
        }
    }

    /// How far back from the looked-at point to look for obstacles: the
    /// camera's distance plus [`clear_ramp`](Follow::clear_ramp).
    pub fn clear_reach(&self) -> f32 {
        self.orbit.distance + self.clear_ramp.max(0.0)
    }

    /// Keep the camera out of walls. Cast two balls from the looked-at
    /// point back toward the camera, out to
    /// [`clear_reach`](Follow::clear_reach): `near`, the camera's own size,
    /// gives how far back it can be before it would be inside something
    /// (minus a margin), and `wide`, [`clear_width`](Follow::clear_width)
    /// across, sees obstacles about to come between from the side. `None`:
    /// nothing in the way.
    ///
    /// It ramps: what the near cast sees up to `clear_ramp` behind the
    /// camera already draws it in a little, more as it nears (a smooth
    /// minimum of the orbit distance and the free distance); what only the
    /// wide cast sees draws it two thirds of the way (a warning, so it is
    /// already moving when a pillar swings into the line). It eases over
    /// `clear_in_lag`; only if that would put it inside what the near cast
    /// sees does it jump to `near`. Out again it eases over `clear_lag` (no
    /// jolt when a pillar passes).
    pub fn keep_clear(&mut self, near: Option<f32>, wide: Option<f32>, dt: f32) {
        let d = self.orbit.distance;
        let floor = self.orbit.min_distance.min(0.3);
        let hard = near.map_or(f32::INFINITY, |f| f.max(floor));
        // Smooth minimum (polynomial): equal to `d` while the obstacle is
        // more than `ramp` beyond it, bending down to it as it nears.
        let ramp = self.clear_ramp.max(1e-3);
        let soft = |f: f32| {
            let f = f.max(floor);
            let h = (ramp - (d - f).abs()).max(0.0) / ramp;
            let s = d.min(f) - h * h * ramp / 4.0;
            if s >= d - 1e-4 { f32::INFINITY } else { s.max(floor) }
        };
        // The near cast is where the camera must be; the wide one only
        // warns (something beside the line may never come into it): it
        // draws the camera two thirds of the way in.
        let warn = wide.map(soft).filter(|w| w.is_finite()).map_or(f32::INFINITY, |w| d + (w - d) * (2.0 / 3.0));
        let want = near.map_or(f32::INFINITY, soft).min(warn);
        let ease = |lag: f32| if lag <= 0.0 { 1.0 } else { 1.0 - (-dt.max(0.0) / lag).exp() };
        let now = self.clear.min(d * 1.01);
        if want < now.min(d) {
            // In, from where the camera is.
            let at = now.min(d);
            self.clear = at + (want - at) * ease(self.clear_in_lag);
        } else if want.is_infinite() && now >= d {
            self.clear = f32::INFINITY;
        } else {
            self.clear = now + (want.min(d * 1.01) - now) * ease(self.clear_lag);
        }
        // Past `near` (a wall swung in): in fast, a few frames, never past
        // the margin into the wall.
        if self.clear > hard {
            self.clear = (hard + (self.clear - hard) * (1.0 - ease(0.07))).min(hard + self.clear_give.max(0.0));
        }
    }

    /// The distance the camera is placed at: the orbit's, or nearer if
    /// something is in the way.
    pub fn distance(&self) -> f32 {
        self.orbit.distance.min(self.clear)
    }

    /// Places `cam` (see `Orbit::apply`).
    pub fn apply(&self, cam: &mut Camera3D) {
        Orbit { distance: self.distance(), ..self.orbit }.apply(cam);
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
    fn follow_ramps_in_ahead_of_walls_and_eases_out() {
        let step = 1.0 / 60.0;
        let mut f = Follow::new(Orbit { distance: 8.0, ..Orbit::default() });
        // A wall well beyond the ramp: nothing happens.
        f.keep_clear(Some(11.0), None, step);
        assert_eq!(f.distance(), 8.0);
        // A wall coming nearer behind the camera, 1 m a second: the camera
        // starts in before the wall reaches it, and moves smoothly.
        let mut last = f.distance();
        let mut first_move = None;
        for i in 0..330 {
            let wall = 11.0 - i as f32 / 60.0;
            f.keep_clear(Some(wall), None, step);
            let d = f.distance();
            assert!(d <= wall + f.clear_give + 1e-4, "never inside the wall");
            assert!(last - d < 0.06, "no jump: {last} -> {d}");
            if d < 8.0 && first_move.is_none() {
                first_move = Some(wall);
            }
            last = d;
        }
        assert!(first_move.unwrap() > 8.5, "began before the wall got there: {first_move:?}");
        // A wall suddenly right in front (it swung in): within the give at
        // once, then there in a few frames.
        f.keep_clear(Some(2.0), None, step);
        assert!((f.distance() - 2.3).abs() < 1e-4, "{}", f.distance());
        for _ in 0..12 {
            f.keep_clear(Some(2.0), None, step);
        }
        assert!(f.distance() < 2.02, "{}", f.distance());
        f.keep_clear(None, None, step);
        assert!(f.distance() > 2.0 && f.distance() < 2.5, "eases back: {}", f.distance());
        for _ in 0..240 {
            f.keep_clear(None, None, 1.0 / 60.0);
        }
        assert_eq!(f.distance(), 8.0, "back out");
        assert!(f.clear.is_infinite());
        // Something beside the line of sight (only the wide cast sees it):
        // a gentle start in, not a jump.
        f.keep_clear(None, Some(7.0), step);
        assert!(f.distance() < 8.0 && f.distance() > 7.9, "{}", f.distance());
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
    fn follow_glides_after_its_subject() {
        let mut f = Follow::new(Orbit { distance: 40.0, ..Default::default() });
        f.offset = Vec3::Y;
        f.turn = 2.0;
        f.track(Vec3::new(10.0, 0.0, 0.0), Some(Vec3::X));
        f.zoom_to(2.0);
        f.update(1.0 / 60.0);
        // One frame in: on its way, not there.
        let t = f.orbit.target;
        assert!(t.x > 0.0 && t.x < 5.0, "{t}");
        assert!(f.orbit.distance < 40.0 && f.orbit.distance > 20.0);
        for _ in 0..600 {
            f.update(1.0 / 60.0);
        }
        assert!(close(f.orbit.target, Vec3::new(10.0, 1.0, 0.0)));
        assert!((f.orbit.distance - 2.0).abs() < 1e-3);
        // Swung round behind the heading: looking along +X.
        let mut cam = Camera3D::default();
        f.apply(&mut cam);
        let ahead = Vec3::new(cam.forward().x, 0.0, cam.forward().z).normalize();
        assert!(ahead.x > 0.99, "{ahead}");
        // Log-space zoom: halfway in time is halfway in ratio.
        let mut z = Follow::new(Orbit { distance: 100.0, ..Default::default() });
        z.zoom_lag = 1.0;
        z.zoom_to(1.0);
        z.update(std::f32::consts::LN_2);
        assert!((z.orbit.distance - 10.0).abs() < 0.01, "{}", z.orbit.distance);
        // Standing still: no swing.
        let yaw = f.orbit.yaw;
        f.track(Vec3::new(10.0, 0.0, 0.0), None);
        f.orbit.yaw += 1.0;
        f.update(1.0);
        assert!((f.orbit.yaw - yaw - 1.0).abs() < 1e-6);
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

#[cfg(test)]
mod fly_tests {
    use super::*;

    #[test]
    fn flies_where_it_looks_and_glides_to_a_stop() {
        let mut f = FlyCam { position: Vec3::ZERO, ..FlyCam::default() };
        // Looking down -Z (yaw 0): forward moves along -Z.
        for _ in 0..120 {
            f.update(1.0, 0.0, 0.0, 1.0 / 60.0);
        }
        assert!(f.position.z < -5.0 && f.position.x.abs() < 1e-4, "{}", f.position);
        // Turned a quarter right, right-strafe moves along +Z... and up is world up.
        f.rotate(std::f32::consts::FRAC_PI_2, 0.0);
        let before = f.position;
        for _ in 0..120 {
            f.update(0.0, 0.0, 1.0, 1.0 / 60.0);
        }
        assert!(f.position.y - before.y > 4.0);
        // No input: it slows to a stop.
        for _ in 0..120 {
            f.update(0.0, 0.0, 0.0, 1.0 / 60.0);
        }
        assert!(f.velocity.length() < 1e-3);
        let mut cam = Camera3D::default();
        f.apply(&mut cam);
        assert_eq!(cam.position, f.position);
    }
}
