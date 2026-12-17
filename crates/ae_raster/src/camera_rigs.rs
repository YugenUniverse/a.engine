//! Camera rigs beside [`Orbit`](crate::Orbit), [`Follow`](crate::Follow)
//! and [`FlyCam`](crate::FlyCam): an isometric view, a first-person eye and
//! cinematic paths. Like those, each is input-agnostic: give it what moved,
//! `update` it with the frame time, then `apply` it to a [`Camera3D`].
//! Shake on top of any of them: `cam = cam.turned(shake.rotation())` with
//! `ae_fx::Shake`.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use glam::Vec3;

use crate::{Camera3D, Projection};

fn ease(dt: f32, lag: f32) -> f32 {
    if lag <= 0.0 { 1.0 } else { 1.0 - (-dt.max(0.0) / lag).exp() }
}

/// An isometric (orthographic, from above at an angle) view that follows a
/// point, turns by quarters and zooms, gliding between them.
///
/// For letters: [`apply_on_grid`](Isometric::apply_on_grid) moves the view
/// only by whole cells, so scenery keeps its place within its cells while
/// the view pans (no shimmer of letters along edges as it slides). That
/// suits a view that moves a tile at a time; following a walker it jumps a
/// cell every few frames, which reads as a shake: use
/// [`apply`](Isometric::apply) there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Isometric {
    /// The looked-at point now, and where it glides to (see `track`).
    pub target: Vec3,
    /// See `target`.
    pub goal: Vec3,
    /// Seconds to close most (63%) of the gap to the goal.
    pub lag: f32,
    /// World units shown top to bottom, now and the goal (see `zoom_by`).
    pub height: f32,
    /// See `height`.
    pub goal_height: f32,
    /// Seconds to close most of the gap to `goal_height`.
    pub zoom_lag: f32,
    /// The least `height` zooms to.
    pub min_height: f32,
    /// The most `height` zooms to.
    pub max_height: f32,
    /// Looking down (negative radians): true isometric is -35.26°, the
    /// 2:1 pixel-art look -26.57°, a steeper 3/4 view about -50°.
    pub pitch: f32,
    /// Which of the four diagonal views (any integer; see `turn`).
    pub quarter: i32,
    /// The turn now (radians), gliding to the quarter's.
    pub yaw: f32,
    /// Seconds to close most of a turn.
    pub turn_lag: f32,
    /// How far back from the target the camera sits, beyond its height
    /// (see [`back`](Isometric::back)). Orthographic: the picture is the
    /// same from any distance, but what picks detail by distance from the
    /// eye (grass, glyph sizes, fog) sees this: just enough to clear what
    /// stands in view keeps it as near as a perspective shot would.
    pub distance: f32,
}

impl Default for Isometric {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            goal: Vec3::ZERO,
            lag: 0.2,
            height: 20.0,
            goal_height: 20.0,
            zoom_lag: 0.3,
            min_height: 2.0,
            max_height: 400.0,
            pitch: -(0.5f32.sqrt()).atan(),
            quarter: 0,
            yaw: FRAC_PI_4,
            turn_lag: 0.15,
            distance: 10.0,
        }
    }
}

impl Isometric {
    /// Looking at `target`, `height` world units top to bottom.
    pub fn new(target: Vec3, height: f32) -> Self {
        Self { target, goal: target, height, goal_height: height, ..Self::default() }
    }

    /// The yaw of a quarter view (the first looks along +x -z).
    pub fn quarter_yaw(quarter: i32) -> f32 {
        FRAC_PI_4 + quarter as f32 * FRAC_PI_2
    }

    /// Turn the view by quarters (+1 = the world turns left).
    pub fn turn(&mut self, quarters: i32) {
        self.quarter += quarters;
    }

    /// Which way the view faces, 0..4 (for sprites drawn per direction).
    pub fn facing(&self) -> usize {
        self.quarter.rem_euclid(4) as usize
    }

    /// Glides toward looking at `at`.
    pub fn track(&mut self, at: Vec3) {
        self.goal = at;
    }

    /// Show `factor` times less (> 1 = closer).
    pub fn zoom_by(&mut self, factor: f32) {
        self.goal_height = (self.goal_height / factor.max(1e-3)).clamp(self.min_height, self.max_height);
    }

    /// Jump to the goals (a cut).
    pub fn snap(&mut self) {
        self.target = self.goal;
        self.height = self.goal_height;
        self.yaw = Self::quarter_yaw(self.quarter);
    }

    /// Moves the glides on by `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        self.target += (self.goal - self.target) * ease(dt, self.lag);
        let (h, g) = (self.height.max(1e-4).ln(), self.goal_height.max(1e-4).ln());
        self.height = (h + (g - h) * ease(dt, self.zoom_lag)).exp();
        self.yaw += (Self::quarter_yaw(self.quarter) - self.yaw) * ease(dt, self.turn_lag);
    }

    /// The ground's right and ahead for the quarter turned to (not the
    /// turn in between, so walking keys don't wander during a turn).
    pub fn ground_axes(&self) -> (Vec3, Vec3) {
        let c = Camera3D { yaw: Self::quarter_yaw(self.quarter), ..Camera3D::default() };
        (c.ground_right(), c.ground_forward())
    }

    /// How far back from the target the camera is: the shown height (as
    /// far as a perspective camera framing the same would be) plus
    /// `distance`.
    pub fn back(&self) -> f32 {
        self.height + self.distance
    }

    fn place(&self, cam: &mut Camera3D, target: Vec3) {
        cam.projection = Projection::Orthographic { height: self.height };
        cam.yaw = self.yaw;
        cam.pitch = self.pitch;
        cam.roll = 0.0;
        cam.position = target - cam.forward() * self.back();
        cam.near = 0.1;
        cam.far = self.back() * 2.0 + self.height * 4.0;
    }

    /// Places `cam` (orthographic, from above at `pitch`).
    pub fn apply(&self, cam: &mut Camera3D) {
        self.place(cam, self.target);
    }

    /// Like [`apply`](Isometric::apply), with the view moved only by whole
    /// cells of a `cols` × `rows` grid (`aspect` = its width / height), so
    /// letters don't crawl along edges while it pans.
    pub fn apply_on_grid(&self, cam: &mut Camera3D, cols: u32, rows: u32, aspect: f32) {
        self.place(cam, self.target);
        let (cw, ch) = (self.height * aspect / cols.max(1) as f32, self.height / rows.max(1) as f32);
        let (r, u, f) = (cam.right(), cam.up(), cam.forward());
        let t = self.target;
        let snapped = r * ((t.dot(r) / cw).round() * cw) + u * ((t.dot(u) / ch).round() * ch) + f * t.dot(f);
        self.place(cam, snapped);
    }
}

/// How fast a landing dip springs back (ω, per second: deepest after 1/ω).
const DIP_SPRING: f32 = 12.0;

/// A first-person eye on a walking character: looks about, bobs with its
/// steps, dips on landing, lowers when crouching.
///
/// Each frame: [`look`](FirstPerson::look) by the mouse or stick,
/// [`update`](FirstPerson::update) with where the feet are and how they
/// move (it says when a foot comes down, for footstep sounds), then
/// [`apply`](FirstPerson::apply). Walk along
/// [`ground_axes`](FirstPerson::ground_axes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FirstPerson {
    /// Where the feet are.
    pub feet: Vec3,
    /// Turned around +Y (radians).
    pub yaw: f32,
    /// Looking up (+) or down (radians).
    pub pitch: f32,
    /// Looking up and down at most (radians).
    pub max_pitch: f32,
    /// Eye height standing and crouching (metres above the feet).
    pub eye: f32,
    /// See `eye`.
    pub crouch_eye: f32,
    /// Crouching now (the eye glides down).
    pub crouching: bool,
    /// Seconds to most of the way between standing and crouching.
    pub crouch_lag: f32,
    /// Head bob: up and down (metres) and side to side.
    pub bob: f32,
    /// See `bob`.
    pub sway: f32,
    /// Metres walked per step.
    pub step: f32,
    /// The speed at which the bob is full (metres per second).
    pub full_bob_speed: f32,
    /// Landing: metres of dip per metre per second of fall, and the most.
    pub landing: f32,
    /// See `landing`.
    pub max_dip: f32,
    eye_now: f32,
    /// Steps walked (whole steps are feet coming down).
    phase: f32,
    amount: f32,
    dip: f32,
    dip_speed: f32,
}

impl Default for FirstPerson {
    fn default() -> Self {
        Self {
            feet: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            max_pitch: 1.45,
            eye: 1.62,
            crouch_eye: 1.0,
            crouching: false,
            crouch_lag: 0.12,
            bob: 0.035,
            sway: 0.025,
            step: 0.75,
            full_bob_speed: 2.0,
            landing: 0.025,
            max_dip: 0.22,
            eye_now: 1.62,
            phase: 0.0,
            amount: 0.0,
            dip: 0.0,
            dip_speed: 0.0,
        }
    }
}

impl FirstPerson {
    /// Standing at `feet`, facing `yaw`.
    pub fn new(feet: Vec3, yaw: f32) -> Self {
        Self { feet, yaw, ..Self::default() }
    }

    /// Turn the head (radians; positive turns right and up).
    pub fn look(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw = (self.yaw + dyaw).rem_euclid(TAU);
        self.pitch = (self.pitch + dpitch).clamp(-self.max_pitch, self.max_pitch);
    }

    /// The ground's right and ahead as the head faces.
    pub fn ground_axes(&self) -> (Vec3, Vec3) {
        let c = Camera3D { yaw: self.yaw, ..Camera3D::default() };
        (c.ground_right(), c.ground_forward())
    }

    /// The feet came down at `speed` (metres per second, falling): the eye
    /// dips and springs back.
    pub fn land(&mut self, speed: f32) {
        // The spring's deepest point is its starting speed / (ω e).
        self.dip_speed -= (speed.abs() * self.landing).min(self.max_dip) * DIP_SPRING * std::f32::consts::E;
    }

    /// Where the feet are now, their velocity, whether they're on the
    /// ground; true when a foot came down this frame.
    pub fn update(&mut self, feet: Vec3, velocity: Vec3, grounded: bool, dt: f32) -> bool {
        let dt = dt.max(0.0);
        self.feet = feet;
        let target_eye = if self.crouching { self.crouch_eye } else { self.eye };
        self.eye_now += (target_eye - self.eye_now) * ease(dt, self.crouch_lag);
        let speed = Vec3::new(velocity.x, 0.0, velocity.z).length();
        let want = if grounded { (speed / self.full_bob_speed.max(1e-3)).min(1.0) } else { 0.0 };
        self.amount += (want - self.amount) * ease(dt, 0.15);
        let before = self.phase;
        if grounded {
            self.phase += speed * dt / self.step.max(1e-3);
        }
        // A critically damped spring brings a landing dip back (stepped
        // exactly: a stiff spring stepped by frames loses its kick).
        let (w, x0, v0) = (DIP_SPRING, self.dip, self.dip_speed);
        let decay = (-w * dt).exp();
        self.dip = (x0 + (v0 + w * x0) * dt) * decay;
        self.dip_speed = (v0 - w * (v0 + w * x0) * dt) * decay;
        grounded && self.amount > 0.3 && before.floor() != self.phase.floor()
    }

    /// The eye's place: the feet, the eye height, the bob and any dip.
    pub fn eye_position(&self) -> Vec3 {
        let p = self.phase * PI;
        // Lowest as a foot comes down (whole steps), swaying a side a step.
        let down = -self.bob * self.amount * (0.5 + 0.5 * (2.0 * p).cos());
        let side = self.sway * self.amount * p.sin();
        self.feet + Vec3::Y * (self.eye_now + down + self.dip) + self.ground_axes().0 * side
    }

    /// Places `cam` at the eye.
    pub fn apply(&self, cam: &mut Camera3D) {
        cam.position = self.eye_position();
        cam.yaw = self.yaw;
        cam.pitch = self.pitch;
        // A hint of roll with the sway.
        cam.roll = self.sway * self.amount * (self.phase * PI).sin() * 0.3;
    }
}

/// A camera's pose at one time on a [`CameraPath`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotKey {
    /// Seconds from the path's start.
    pub time: f32,
    /// Where the camera is.
    pub position: Vec3,
    /// The point looked at.
    pub target: Vec3,
    /// Vertical field of view (radians).
    pub fov_y: f32,
    /// Tilt (radians).
    pub roll: f32,
}

/// A cinematic camera move through keyed poses: position, looked-at point,
/// field of view and roll follow smooth curves through the keys (each
/// reached exactly at its time), easing out of the first and into the last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CameraPath {
    keys: Vec<ShotKey>,
    /// Back to the first key after this many seconds, and round again.
    loop_gap: Option<f32>,
}

impl CameraPath {
    /// No keys.
    pub fn new() -> Self {
        Self::default()
    }

    /// A key at `time`: the camera at `position` looking at `target`, with
    /// the previous key's field of view and roll (60° and level at first).
    pub fn key(self, time: f32, position: Vec3, target: Vec3) -> Self {
        let (fov_y, roll) = self.keys.last().map_or((60f32.to_radians(), 0.0), |k| (k.fov_y, k.roll));
        self.with(ShotKey { time, position, target, fov_y, roll })
    }

    /// A key with every value given. Keys are kept in time order.
    pub fn with(mut self, k: ShotKey) -> Self {
        let i = self.keys.partition_point(|x| x.time <= k.time);
        self.keys.insert(i, k);
        self
    }

    /// Change the field of view and roll of the last key added.
    pub fn lens(mut self, fov_y_degrees: f32, roll: f32) -> Self {
        if let Some(k) = self.keys.last_mut() {
            k.fov_y = fov_y_degrees.to_radians();
            k.roll = roll;
        }
        self
    }

    /// Round and round: from the last key back to the first in `gap`
    /// seconds, without easing at the ends.
    pub fn looped(mut self, gap: f32) -> Self {
        self.loop_gap = Some(gap.max(1e-3));
        self
    }

    /// Spread the keys over `seconds` by the distance between them, so the
    /// camera moves at an even pace (but for easing in and out).
    pub fn even_pace(mut self, seconds: f32) -> Self {
        let n = self.keys.len();
        if n < 2 {
            return self;
        }
        let mut lengths: Vec<f32> = self.keys.windows(2).map(|w| w[0].position.distance(w[1].position)).collect();
        if self.loop_gap.is_some() {
            lengths.push(self.keys[n - 1].position.distance(self.keys[0].position));
        }
        let total: f32 = lengths.iter().sum::<f32>().max(1e-6);
        let mut t = 0.0;
        for (i, k) in self.keys.iter_mut().enumerate() {
            k.time = t;
            t += lengths.get(i).copied().unwrap_or(0.0) / total * seconds;
        }
        if self.loop_gap.is_some() {
            self.loop_gap = Some((lengths[n - 1] / total * seconds).max(1e-3));
        }
        self
    }

    /// The keys, in time order.
    pub fn keys(&self) -> &[ShotKey] {
        &self.keys
    }

    /// Seconds from the first key to the last (to the first again if looped).
    pub fn duration(&self) -> f32 {
        match (self.keys.first(), self.keys.last()) {
            (Some(a), Some(b)) => b.time - a.time + self.loop_gap.unwrap_or(0.0),
            _ => 0.0,
        }
    }

    /// Key `i`, any integer when looped (shifted by whole rounds).
    fn at(&self, i: isize) -> ShotKey {
        let n = self.keys.len() as isize;
        match self.loop_gap {
            Some(_) => {
                let mut k = self.keys[i.rem_euclid(n) as usize];
                k.time += i.div_euclid(n) as f32 * self.duration();
                k
            }
            None => self.keys[i.clamp(0, n - 1) as usize],
        }
    }

    /// The pose at `time` (clamped to the path, or wrapped if looped).
    pub fn sample(&self, time: f32) -> Option<ShotKey> {
        let first = *self.keys.first()?;
        let n = self.keys.len() as isize;
        if n == 1 {
            return Some(ShotKey { time, ..first });
        }
        let t = match self.loop_gap {
            Some(_) => first.time + (time - first.time).rem_euclid(self.duration()),
            None => time.clamp(first.time, self.keys[n as usize - 1].time),
        };
        let mut i = self.keys.partition_point(|k| k.time <= t) as isize - 1;
        if self.loop_gap.is_none() {
            i = i.clamp(0, n - 2);
        }
        let (k0, k1) = (self.at(i), self.at(i + 1));
        let h = (k1.time - k0.time).max(1e-6);
        let u = ((t - k0.time) / h).clamp(0.0, 1.0);
        // Tangents (per second): through the neighbours, flat at the ends
        // of an open path (easing out and in).
        let tangent = |j: isize, f: &dyn Fn(&ShotKey) -> Vec3| -> Vec3 {
            if self.loop_gap.is_none() && (j <= 0 || j >= n - 1) {
                return Vec3::ZERO;
            }
            let (a, b) = (self.at(j - 1), self.at(j + 1));
            (f(&b) - f(&a)) / (b.time - a.time).max(1e-6)
        };
        let (u2, u3) = (u * u, u * u * u);
        let (h00, h10, h01, h11) = (2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u, -2.0 * u3 + 3.0 * u2, u3 - u2);
        let curve = |f: &dyn Fn(&ShotKey) -> Vec3| {
            f(&k0) * h00 + tangent(i, f) * (h10 * h) + f(&k1) * h01 + tangent(i + 1, f) * (h11 * h)
        };
        let lens = curve(&|k| Vec3::new(k.fov_y, k.roll, 0.0));
        Some(ShotKey {
            time: t,
            position: curve(&|k| k.position),
            target: curve(&|k| k.target),
            fov_y: lens.x.clamp(1f32.to_radians(), 170f32.to_radians()),
            roll: lens.y,
        })
    }

    /// Place `cam` where the path is at `time` (perspective).
    pub fn apply(&self, time: f32, cam: &mut Camera3D) {
        let Some(k) = self.sample(time) else { return };
        cam.position = k.position;
        cam.look_at(k.target);
        cam.roll = k.roll;
        cam.projection = Projection::Perspective { fov_y: k.fov_y };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    /// A blend starts at the old camera, ends exactly at the new one, and
    /// keeps the focus in view on the way (perspective to isometric too:
    /// the focus stays in the middle, and things around it come out about
    /// where the isometric view puts them just before it takes over).
    #[test]
    fn a_blend_eases_from_one_rig_to_the_next() {
        let focus = Vec3::new(1.0, 0.0, -2.0);
        let follow = Camera3D::looking_at(focus + Vec3::new(0.0, 1.5, 4.0), focus, 60.0);
        let mut iso = Isometric::default();
        iso.track(focus);
        iso.snap();
        let mut ortho = Camera3D::default();
        iso.apply(&mut ortho);
        let mut blend = CameraBlend::default();
        blend.start(follow);
        let first = blend.apply(ortho, focus, 0.0);
        assert!(first.position.distance(follow.position) < 1e-4, "starts where it was");
        let mut last = first;
        for _ in 0..30 {
            last = blend.apply(ortho, focus, 1.0 / 60.0);
            let p = last.project(focus, 1.0).expect("the focus stays in front");
            assert!(p.x.abs() < 0.05 && p.y.abs() < 0.05, "and in the middle: {p}");
        }
        assert!(blend.active());
        // Nearly there: a point beside the focus lands about where the
        // isometric view puts it.
        let side = focus + Vec3::new(1.0, 0.5, 0.0);
        let near = blend_cameras(&follow, &ortho, 0.999, focus).project(side, 1.0).unwrap();
        let end = ortho.project(side, 1.0).unwrap();
        assert!(near.truncate().distance(end.truncate()) < 0.03, "{near} vs {end}");
        for _ in 0..60 {
            last = blend.apply(ortho, focus, 1.0 / 60.0);
        }
        assert!(!blend.active());
        assert_eq!(last, ortho, "ends exactly at the new camera");
    }

    #[test]
    fn roll_tilts_the_picture_and_nothing_else() {
        let mut cam = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
        let level = cam.project(Vec3::new(1.0, 0.0, 0.0), 1.0).unwrap();
        cam.roll = 0.3;
        let tilted = cam.project(Vec3::new(1.0, 0.0, 0.0), 1.0).unwrap();
        // Positive roll: the picture turns clockwise (a point on the right
        // goes down), the same distance from the middle.
        assert!(tilted.y < -0.05, "{tilted}");
        assert!((tilted.truncate().length() - level.truncate().length()).abs() < 1e-4);
        let a = tilted.y.atan2(tilted.x);
        assert!((a + 0.3).abs() < 1e-3, "{a}");
        // Forward, and the ground axes, don't change.
        assert!((cam.forward() + Vec3::Z).length() < 1e-5);
        assert!((cam.ground_right() - Vec3::X).length() < 1e-5);
        // A ray through the middle still goes forward; turned() adds.
        assert!((cam.ray(Vec2::ZERO, 1.0).dir + Vec3::Z).length() < 1e-4);
        let t = cam.turned([0.1, 0.2, 0.05]);
        assert!((t.yaw - 0.1).abs() < 1e-6 && (t.pitch - 0.2).abs() < 1e-6 && (t.roll - 0.35).abs() < 1e-6);
    }

    #[test]
    fn isometric_turns_by_quarters_and_pans_by_whole_cells() {
        let mut iso = Isometric::new(Vec3::ZERO, 20.0);
        let mut cam = Camera3D::default();
        iso.apply(&mut cam);
        assert!(matches!(cam.projection, Projection::Orthographic { height } if height == 20.0));
        // The ground's centre is in the middle, the view looks down at the
        // isometric angle along a diagonal.
        let p = cam.project(Vec3::ZERO, 1.6).unwrap();
        assert!(p.x.abs() < 1e-4 && p.y.abs() < 1e-4);
        assert!((cam.forward().y + 0.57735).abs() < 1e-3, "{}", cam.forward());
        assert!((cam.forward().x - cam.forward().z.abs()).abs() < 1e-4);
        // A quarter turn glides there, then the axes are a quarter round.
        let (r0, _) = iso.ground_axes();
        iso.turn(1);
        iso.update(1.0 / 60.0);
        assert!(iso.yaw > FRAC_PI_4 && iso.yaw < FRAC_PI_4 + 0.3, "glides: {}", iso.yaw);
        for _ in 0..120 {
            iso.update(1.0 / 60.0);
        }
        assert!((iso.yaw - 3.0 * FRAC_PI_4).abs() < 1e-3);
        let (r1, _) = iso.ground_axes();
        assert!(r0.dot(r1).abs() < 1e-5);
        assert_eq!(iso.facing(), 1);
        iso.turn(-2);
        assert_eq!(iso.facing(), 3);
        // Panning on a 80×40 grid: a fixed point moves on screen only by
        // whole cells while the view slides by small steps.
        let (cols, rows, aspect) = (80, 40, 1.6);
        iso.snap();
        let stone = Vec3::new(1.234, 0.5, -2.71);
        let mut moved = 0;
        let mut last = None;
        for i in 0..200 {
            iso.target = Vec3::new(i as f32 * 0.013, 0.0, i as f32 * -0.007);
            iso.apply_on_grid(&mut cam, cols, rows, aspect);
            let p = cam.project(stone, aspect).unwrap();
            let cell = Vec2::new((p.x + 1.0) * 0.5 * cols as f32, (p.y + 1.0) * 0.5 * rows as f32);
            if let Some(l) = last {
                let d: Vec2 = cell - l;
                assert!((d.x - d.x.round()).abs() < 2e-3 && (d.y - d.y.round()).abs() < 2e-3, "{d}");
                moved += (d.length() > 0.5) as i32;
            }
            last = Some(cell);
        }
        assert!(moved > 5, "it did pan: {moved}");
    }

    #[test]
    fn first_person_bobs_with_steps_dips_on_landing_and_crouches() {
        let mut fp = FirstPerson::new(Vec3::ZERO, 0.0);
        let dt = 1.0 / 60.0;
        // Standing still: no bob, eye at its height.
        for _ in 0..30 {
            assert!(!fp.update(Vec3::ZERO, Vec3::ZERO, true, dt));
        }
        assert!((fp.eye_position().y - 1.62).abs() < 1e-4);
        // Walking 1.5 m/s for 6 s: a step every 0.5 s (0.75 m), the eye
        // moving up and down by about the bob.
        let (mut steps, mut lo, mut hi) = (0, f32::MAX, f32::MIN);
        let mut feet = Vec3::ZERO;
        for i in 0..360 {
            let v = Vec3::new(0.0, 0.0, -1.5);
            feet += v * dt;
            steps += fp.update(feet, v, true, dt) as i32;
            if i > 60 {
                let y = fp.eye_position().y;
                (lo, hi) = (lo.min(y), hi.max(y));
            }
        }
        assert!((10..=13).contains(&steps), "{steps}");
        assert!(hi - lo > 0.02 && hi - lo < 0.04, "{}", hi - lo);
        // Landing from a jump at 5 m/s: down, then back within half a second.
        for _ in 0..60 {
            fp.update(feet, Vec3::ZERO, true, dt);
        }
        let rest = fp.eye_position().y;
        fp.land(5.0);
        let mut lowest = rest;
        for _ in 0..30 {
            fp.update(feet, Vec3::ZERO, true, dt);
            lowest = lowest.min(fp.eye_position().y);
        }
        assert!(rest - lowest > 0.05 && rest - lowest <= fp.max_dip, "{}", rest - lowest);
        assert!((fp.eye_position().y - rest).abs() < 0.01, "back up");
        // Crouching lowers the eye smoothly.
        fp.crouching = true;
        fp.update(feet, Vec3::ZERO, true, dt);
        let y = fp.eye_position().y;
        assert!(y < rest && y > 1.0 + 0.3, "{y}");
        for _ in 0..60 {
            fp.update(feet, Vec3::ZERO, true, dt);
        }
        assert!((fp.eye_position().y - 1.0).abs() < 0.01);
        // Looking is clamped short of straight up.
        fp.look(0.0, 5.0);
        assert_eq!(fp.pitch, fp.max_pitch);
    }

    #[test]
    fn a_camera_path_goes_through_its_keys_smoothly() {
        let path = CameraPath::new()
            .key(0.0, Vec3::new(0.0, 2.0, 10.0), Vec3::ZERO)
            .key(2.0, Vec3::new(8.0, 3.0, 4.0), Vec3::ZERO)
            .lens(40.0, 0.1)
            .key(5.0, Vec3::new(6.0, 1.0, -6.0), Vec3::new(0.0, 1.0, 0.0))
            .key(6.0, Vec3::new(-2.0, 1.5, -8.0), Vec3::ZERO);
        assert_eq!(path.duration(), 6.0);
        for k in path.keys() {
            let s = path.sample(k.time).unwrap();
            assert!(s.position.distance(k.position) < 1e-4 && s.target.distance(k.target) < 1e-4);
            assert!((s.fov_y - k.fov_y).abs() < 1e-5);
        }
        let pos = |t: f32| path.sample(t).unwrap().position;
        let vel = |t: f32| (pos(t + 1e-3) - pos(t - 1e-3)) / 2e-3;
        // Eases out of the first key and into the last.
        assert!(vel(1e-3).length() < 0.05 && vel(6.0 - 1e-3).length() < 0.05);
        // No kink at the keys between: the speed on either side matches.
        for t in [2.0, 5.0] {
            let (a, b) = ((pos(t) - pos(t - 1e-3)) / 1e-3, (pos(t + 1e-3) - pos(t)) / 1e-3);
            assert!(a.distance(b) < 0.05, "{t}: {a} {b}");
        }
        // Clamped before and after.
        assert_eq!(pos(-1.0), pos(0.0));
        assert_eq!(pos(9.0), pos(6.0));
        let mut cam = Camera3D::default();
        path.apply(2.0, &mut cam);
        assert!(cam.project(Vec3::ZERO, 1.0).unwrap().truncate().length() < 1e-3, "looks at the target");
        assert!(matches!(cam.projection, Projection::Perspective { fov_y } if (fov_y - 0.6981).abs() < 1e-3));
        assert_eq!(cam.roll, 0.1);
    }

    #[test]
    fn an_even_paced_loop_round_a_ruin() {
        // Eight points on a circle, unevenly keyed: even_pace spreads them,
        // and the loop closes without a stop or a kink.
        let ring: Vec<Vec3> = (0..8)
            .map(|i| {
                let a = i as f32 / 8.0 * TAU;
                Vec3::new(a.cos() * 10.0, 3.0, a.sin() * 10.0)
            })
            .collect();
        let mut path = CameraPath::new();
        for (i, p) in ring.iter().enumerate() {
            path = path.key((i * i) as f32, *p, Vec3::ZERO);
        }
        let path = path.looped(1.0).even_pace(16.0);
        assert!((path.duration() - 16.0).abs() < 1e-3);
        let speed = |t: f32| {
            let s = |t| path.sample(t).unwrap().position;
            (s(t + 1e-3) - s(t - 1e-3)).length() / 2e-3
        };
        let speeds: Vec<f32> = (0..160).map(|i| speed(i as f32 * 0.1 + 0.05)).collect();
        let (lo, hi) = speeds.iter().fold((f32::MAX, 0.0f32), |(a, b), &s| (a.min(s), b.max(s)));
        // 2π·10 m in 16 s: about 3.9 m/s all round, the seam included.
        assert!(lo > 3.5 && hi < 4.3, "{lo} {hi}");
        let wrap = path.sample(16.0).unwrap().position;
        assert!(wrap.distance(ring[0]) < 1e-3, "{wrap}");
        assert!(path.sample(33.0).unwrap().position.distance(path.sample(1.0).unwrap().position) < 1e-3);
    }
}

/// A cross-fade between two cameras (a change of rig: follow to first
/// person, to isometric, to a cinematic path), instead of a cut. Call
/// [`start`](CameraBlend::start) with the camera as it was when the rig
/// changes, then pass every frame's camera from the new rig through
/// [`apply`](CameraBlend::apply): it eases from the old view to the new
/// one over `duration` (the new rig keeps moving meanwhile).
///
/// Perspective to perspective blends position, turn and field of view.
/// An orthographic end is stood in for by a narrow perspective camera far
/// back along its view, framing the same height at the focus (what both
/// look at), and swapped for the real one when the blend ends: the
/// picture flattens into the isometric view, with no visible step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraBlend {
    /// Seconds from one camera to the other.
    pub duration: f32,
    from: Option<Camera3D>,
    t: f32,
}

impl Default for CameraBlend {
    fn default() -> Self {
        Self { duration: 0.8, from: None, t: 0.0 }
    }
}

impl CameraBlend {
    /// One that takes `duration` seconds (0.8 by default).
    pub fn new(duration: f32) -> Self {
        Self { duration, ..Self::default() }
    }

    /// Begin a blend away from `was` (the camera last drawn).
    pub fn start(&mut self, was: Camera3D) {
        self.from = Some(was);
        self.t = 0.0;
    }

    /// Blending now.
    pub fn active(&self) -> bool {
        self.from.is_some()
    }

    /// This frame's camera: `to` (the new rig's), eased in from the old
    /// view; `focus` is the point both look at (for an orthographic end).
    pub fn apply(&mut self, to: Camera3D, focus: Vec3, dt: f32) -> Camera3D {
        let Some(from) = self.from else { return to };
        self.t += dt.max(0.0);
        let k = (self.t / self.duration.max(1e-3)).min(1.0);
        if k >= 1.0 {
            self.from = None;
            return to;
        }
        blend_cameras(&from, &to, k * k * (3.0 - 2.0 * k), focus)
    }
}

/// `a` to `b` by `k` (0..1), both looking at about `focus`. See
/// [`CameraBlend`].
pub fn blend_cameras(a: &Camera3D, b: &Camera3D, k: f32, focus: Vec3) -> Camera3D {
    // An orthographic camera as a narrow perspective one far back.
    const NARROW: f32 = 0.12;
    let as_perspective = |c: &Camera3D| match c.projection {
        Projection::Perspective { .. } => *c,
        Projection::Orthographic { height } => {
            let back = height / (2.0 * (NARROW / 2.0).tan());
            let d = (focus - c.position).dot(c.forward()).max(0.0);
            Camera3D {
                position: c.position + c.forward() * (d - back),
                projection: Projection::Perspective { fov_y: NARROW },
                far: c.far + back,
                ..*c
            }
        }
    };
    let (a, b) = (as_perspective(a), as_perspective(b));
    let fov = |c: &Camera3D| match c.projection {
        Projection::Perspective { fov_y } => fov_y,
        Projection::Orthographic { .. } => NARROW,
    };
    let mut yaw = (b.yaw - a.yaw).rem_euclid(TAU);
    if yaw > PI {
        yaw -= TAU;
    }
    let lerp = |x: f32, y: f32| x + (y - x) * k;
    // Round the focus: each camera as a distance along its view and where
    // that lands beside the focus (its aim), so the focus stays in the
    // picture all the way (blending positions alone swings it out).
    let frame = |c: &Camera3D| {
        let d = (focus - c.position).dot(c.forward()).max(0.05);
        (d, c.position + c.forward() * d - focus)
    };
    let ((da, aim_a), (db, aim_b)) = (frame(&a), frame(&b));
    let mut cam = Camera3D {
        position: Vec3::ZERO,
        yaw: a.yaw + yaw * k,
        pitch: lerp(a.pitch, b.pitch),
        roll: lerp(a.roll, b.roll),
        projection: Projection::Perspective { fov_y: lerp(fov(&a), fov(&b)) },
        near: lerp(a.near, b.near),
        far: lerp(a.far, b.far),
    };
    let d = (da.ln() + (db.ln() - da.ln()) * k).exp();
    cam.position = focus + aim_a.lerp(aim_b, k) - cam.forward() * d;
    cam
}
