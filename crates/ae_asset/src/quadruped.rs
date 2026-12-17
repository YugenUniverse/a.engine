//! A four-legged animal made in code: a rigged body (pelvis, spine, chest,
//! neck, head, a tail of four bones, four legs of three), with idle, walk,
//! run, attack, hit and fall clips written as functions, at the same clip indices as
//! the [`Humanoid`](crate::Humanoid)'s ([`clips`](crate::humanoid::clips)).
//! Its proportions make a rat, a wolf or a boar from the same rig.
//!
//! It faces +z, stands on y = 0, and is `length` long from rump to nose.

use std::f32::consts::{PI, TAU};

use ae_raster::glam::{Mat4, Quat, Vec2, Vec3};
use ae_raster::{Material, Mesh};

use crate::anim::Pose;
use crate::humanoid::{FALL_TIME, HIT_TIME, ease, flinch, limb};
use crate::model::Model;
use crate::rig::{Bone, Rig};

/// Ear shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ears {
    /// Round, thin, upright discs (a rat, a mouse, a bear), this wide (in
    /// lengths).
    Round(f32),
    /// Pointed cones (a wolf, a fox, a cat), this tall.
    Pointed(f32),
}

/// How the animal looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quadruped {
    /// Rump to nose, in world units (metres).
    pub length: f32,
    /// Leg length, in lengths (0.25: a rat low to the ground, 0.6: a wolf).
    pub legs: f32,
    /// Body thickness, in lengths.
    pub girth: f32,
    /// Snout length, in lengths.
    pub snout: f32,
    /// Ear shape.
    pub ears: Ears,
    /// Tail length, in lengths, and its thickness at the root.
    pub tail: f32,
    /// See `tail`.
    pub tail_girth: f32,
    /// Back and sides; the underside; bare skin (nose, ears, paws, and the
    /// tail when `bare_tail`); eyes.
    pub fur: Vec3,
    /// See `fur`.
    pub belly: Vec3,
    /// See `fur`.
    pub skin: Vec3,
    /// See `fur`.
    pub eyes: Vec3,
    /// A tail of bare skin (a rat's).
    pub bare_tail: bool,
}

impl Quadruped {
    /// A cave rat: plump, low, a long bare tail and round pink ears.
    pub fn rat() -> Self {
        Self {
            length: 0.3,
            legs: 0.26,
            girth: 0.36,
            snout: 0.2,
            ears: Ears::Round(0.09),
            tail: 1.05,
            tail_girth: 0.05,
            fur: Vec3::new(0.42, 0.34, 0.28),
            belly: Vec3::new(0.7, 0.62, 0.52),
            skin: Vec3::new(0.85, 0.55, 0.55),
            eyes: Vec3::new(0.9, 0.15, 0.1),
            bare_tail: true,
        }
    }

    /// A grey wolf: long legs, pointed ears, a bushy tail.
    pub fn wolf() -> Self {
        Self {
            length: 1.3,
            legs: 0.55,
            girth: 0.26,
            snout: 0.22,
            ears: Ears::Pointed(0.1),
            tail: 0.42,
            tail_girth: 0.07,
            fur: Vec3::new(0.48, 0.47, 0.45),
            belly: Vec3::new(0.78, 0.75, 0.7),
            skin: Vec3::new(0.15, 0.13, 0.12),
            eyes: Vec3::new(0.95, 0.75, 0.2),
            bare_tail: false,
        }
    }
}

impl Default for Quadruped {
    fn default() -> Self {
        Self::wolf()
    }
}

#[derive(Clone, Copy, Debug)]
struct Skeleton {
    root: Bone,
    pelvis: Bone,
    spine: Bone,
    chest: Bone,
    neck: Bone,
    head: Bone,
    tail: [Bone; 4],
    /// Front left, front right, hind left, hind right.
    upper: [Bone; 4],
    lower: [Bone; 4],
    paw: [Bone; 4],
}

/// A gait: each leg's phase offset, how far and how fast it swings.
struct Gait {
    cycle: f32,
    stance: f32,
    /// Phase of front left, front right, hind left, hind right.
    phase: [f32; 4],
    swing: f32,
    knee: f32,
    /// The back flexing (a bound), radians.
    flex: f32,
    bounce: f32,
}

/// A walk: one foot at a time, hind then front on each side.
const WALK: Gait =
    Gait { cycle: 0.8, stance: 0.7, phase: [0.25, 0.75, 0.0, 0.5], swing: 0.32, knee: 0.9, flex: 0.0, bounce: 0.0 };

/// A bounding run: the hind legs push off together, then the front.
const RUN: Gait =
    Gait { cycle: 0.42, stance: 0.4, phase: [0.5, 0.58, 0.0, 0.08], swing: 0.55, knee: 1.3, flex: 0.18, bounce: 0.03 };

impl Quadruped {
    /// The rigged animal with its clips: "Idle", "Walk", "Run", "Attack" (a
    /// lunge and a bite), "Hit" (a recoil), "Fall" (onto its side).
    pub fn build(&self) -> Model {
        let l = self.length.max(1e-3);
        let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z) * l;
        let h = self.legs; // the back's height, in lengths
        let g = self.girth;
        let mut rig = Rig::new();
        let root = rig.bone("root", None, Vec3::ZERO, p(0.0, 0.05, 0.0));
        let back = h + g * 0.35;
        let pelvis = rig.bone("pelvis", Some(root), p(0.0, back, -0.32), p(0.0, back, -0.1));
        let spine = rig.bone("spine", Some(pelvis), p(0.0, back, -0.1), p(0.0, back, 0.1));
        let chest = rig.bone("chest", Some(spine), p(0.0, back, 0.1), p(0.0, back, 0.3));
        let head_y = back + g * 0.2;
        let neck = rig.bone("neck", Some(chest), p(0.0, back, 0.28), p(0.0, head_y, 0.42));
        let head = rig.bone("head", Some(neck), p(0.0, head_y, 0.42), p(0.0, head_y, 0.5 + self.snout));
        // The tail: from the rump, back and drooping.
        let mut tail = [root; 4];
        let mut at = p(0.0, back - g * 0.1, -0.4);
        let mut parent = pelvis;
        for (i, t) in tail.iter_mut().enumerate() {
            let next = at + p(0.0, -0.06 * self.tail, -0.24 * self.tail);
            *t = rig.bone(&format!("tail.{i}"), Some(parent), at, next);
            (parent, at) = (*t, next);
        }
        // Legs: the front ones under the chest with the elbow back, the
        // hind ones under the pelvis with the knee forward and the hock
        // back.
        let names = ["front.l", "front.r", "hind.l", "hind.r"];
        let mut upper = [root; 4];
        let mut lower = [root; 4];
        let mut paw = [root; 4];
        let mut joints = [[Vec3::ZERO; 4]; 4];
        for i in 0..4 {
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let x = side * g * 0.36;
            let front = i < 2;
            let (z, bend) = if front { (0.24, -0.04) } else { (-0.26, 0.06) };
            let top = p(x, back - g * 0.15, z);
            let knee = p(x, h * 0.55, z + bend);
            let ankle = p(x, h * 0.18, z - bend * 0.6);
            let foot = p(x, 0.0, z + 0.04);
            let parent = if front { chest } else { pelvis };
            upper[i] = rig.bone(&format!("upper.{}", names[i]), Some(parent), top, knee);
            lower[i] = rig.bone(&format!("lower.{}", names[i]), Some(upper[i]), knee, ankle);
            paw[i] = rig.bone(&format!("paw.{}", names[i]), Some(lower[i]), ankle, foot);
            joints[i] = [top, knee, ankle, foot];
        }
        let k = Skeleton { root, pelvis, spine, chest, neck, head, tail, upper, lower, paw };

        let coat = Material { specular: 0.08, shininess: 10.0, ..Material::color(Vec3::ONE) };
        let paint = |mut m: Mesh, c: Vec3| {
            m.vertices.iter_mut().for_each(|v| v.color = c);
            m
        };
        // The body: a lathe along z, fuller at the chest and the haunch,
        // the underside in the belly color.
        let r = g * 0.5;
        let mut body = Mesh::lathe(
            &[
                Vec2::new(0.0, -0.46),
                Vec2::new(r * 0.55, -0.44),
                Vec2::new(r * 0.92, -0.36),
                Vec2::new(r, -0.24),
                Vec2::new(r * 0.9, -0.08),
                Vec2::new(r * 0.94, 0.08),
                Vec2::new(r * 1.0, 0.2),
                Vec2::new(r * 0.85, 0.3),
                Vec2::new(r * 0.5, 0.37),
                Vec2::new(0.0, 0.39),
            ]
            .map(|v| v * l),
            20,
        );
        body.transform(
            Mat4::from_translation(p(0.0, back, 0.0))
                * Mat4::from_scale(Vec3::new(0.9, 1.0, 1.0))
                * Mat4::from_rotation_x(PI / 2.0),
        );
        for v in &mut body.vertices {
            v.color = if v.normal.y < -0.35 { self.belly } else { self.fur };
        }
        rig.part("body", body, coat, &[pelvis, spine, chest, tail[0]], 0.12 * l);
        // Neck and head: a rounded skull tapering to the snout.
        let neck_mesh = limb(p(0.0, back, 0.26), p(0.0, head_y, 0.44), &[r * 0.8, r * 0.62], l);
        rig.part("neck", paint(neck_mesh, self.fur), coat, &[chest, neck, head], 0.06 * l);
        let snout_end = p(0.0, head_y - g * 0.08, 0.5 + self.snout);
        let mut skull = limb(p(0.0, head_y + g * 0.02, 0.4), snout_end, &[r * 0.68, r * 0.62, r * 0.4, r * 0.16], l);
        for v in &mut skull.vertices {
            v.color = if v.normal.y < -0.4 { self.belly } else { self.fur };
        }
        rig.part_rigid("head", skull, coat, head);
        let mut nose = Mesh::sphere(r * 0.2 * l, 8, 6);
        nose.transform(Mat4::from_translation(snout_end + p(0.0, 0.0, r * 0.12)));
        rig.part_rigid("nose", paint(nose, self.skin), coat, head);
        let eye_mat = Material { specular: 0.9, shininess: 50.0, ..coat };
        for s in [1.0, -1.0] {
            let mut eye = Mesh::sphere(r * 0.12 * l, 8, 6);
            eye.transform(Mat4::from_translation(p(s * r * 0.42, head_y + r * 0.26, 0.52)));
            rig.part_rigid("eye", paint(eye, self.eyes), eye_mat, head);
            let base = p(s * r * 0.35, head_y + r * 0.52, 0.42);
            let ear = match self.ears {
                Ears::Round(w) => {
                    let mut e = Mesh::sphere(w * 0.5 * l, 10, 8);
                    e.transform(
                        Mat4::from_translation(base + p(s * w * 0.3, w * 0.4, 0.0))
                            * Mat4::from_rotation_z(-s * 0.5)
                            * Mat4::from_scale(Vec3::new(1.0, 1.0, 0.25)),
                    );
                    paint(e, self.skin)
                }
                Ears::Pointed(t) => {
                    let mut e =
                        Mesh::lathe(&[Vec2::new(0.0, 0.0), Vec2::new(t * 0.4 * l, 0.0), Vec2::new(0.0, t * l)], 8);
                    e.transform(
                        Mat4::from_translation(base)
                            * Mat4::from_rotation_z(-s * 0.25)
                            * Mat4::from_scale(Vec3::new(1.0, 1.0, 0.45)),
                    );
                    paint(e, self.fur)
                }
            };
            rig.part_rigid("ear", ear, coat, head);
        }
        // Tail: a tapering tube along its bones.
        let tail_start = p(0.0, back - g * 0.1, -0.38);
        let tail_end = at;
        let tg = self.tail_girth;
        let mut tail_mesh = limb(tail_start, tail_end, &[tg, tg * 0.8, tg * 0.55, tg * 0.3], l);
        if !self.bare_tail {
            // Bushy: fuller in the middle.
            tail_mesh = limb(tail_start, tail_end, &[tg, tg * 1.6, tg * 1.5, tg * 0.4], l);
        }
        let tail_color = if self.bare_tail { self.skin } else { self.fur };
        rig.part("tail", paint(tail_mesh, tail_color), coat, &[pelvis, tail[0], tail[1], tail[2], tail[3]], 0.06 * l);
        // Legs: a tube per segment, a paw at the foot.
        for i in 0..4 {
            let [top, knee, ankle, foot] = joints[i];
            let parent = if i < 2 { chest } else { pelvis };
            let thick = g * if i < 2 { 0.16 } else { 0.2 };
            let up = limb(top, knee, &[thick, thick * 0.7], l);
            rig.part("leg", paint(up, self.fur), coat, &[parent, k.upper[i], k.lower[i]], 0.04 * l);
            let low = limb(knee, ankle, &[thick * 0.6, thick * 0.45], l);
            rig.part("leg", paint(low, self.fur), coat, &[k.upper[i], k.lower[i], k.paw[i]], 0.03 * l);
            let shin = limb(ankle, foot + p(0.0, thick * 0.3, 0.0), &[thick * 0.42, thick * 0.38], l);
            rig.part("leg", paint(shin, self.fur), coat, &[k.lower[i], k.paw[i]], 0.02 * l);
            let mut pad = Mesh::sphere(thick * 0.45 * l, 8, 6);
            pad.transform(
                Mat4::from_translation(foot + p(0.0, thick * 0.3, thick * 0.25))
                    * Mat4::from_scale(Vec3::new(1.0, 0.7, 1.4)),
            );
            rig.part_rigid("paw", paint(pad, if self.bare_tail { self.skin } else { self.fur }), coat, k.paw[i]);
        }

        let mut model = rig.build();
        let soles: Vec<Vec3> = joints.iter().map(|j| j[3] - j[2]).collect();
        let idle = model.clip("Idle", 3.0, 20.0, |t, pose| idle(pose, &k, t / 3.0));
        let walk =
            model.clip("Walk", WALK.cycle, 30.0, |t, pose| gait(pose, &model, &k, &WALK, t / WALK.cycle, &soles, l));
        let run = model.clip("Run", RUN.cycle, 40.0, |t, pose| gait(pose, &model, &k, &RUN, t / RUN.cycle, &soles, l));
        let attack = model.clip("Attack", 0.5, 40.0, |t, pose| attack(pose, &k, t / 0.5, l));
        let hit = model.clip("Hit", HIT_TIME, 40.0, |t, pose| hit(pose, &k, t / HIT_TIME, l));
        let girth = self.girth;
        let fall = model.clip("Fall", FALL_TIME, 40.0, |t, pose| fall(pose, &k, t / FALL_TIME, l, girth));
        model.animations = vec![idle, walk, run, attack, hit, fall];
        model
    }
}

fn x(a: f32) -> Quat {
    Quat::from_rotation_x(a)
}

fn y(a: f32) -> Quat {
    Quat::from_rotation_y(a)
}

/// The tail swaying, each bone a little later than the one before.
fn sway(pose: &mut Pose, k: &Skeleton, w: f32, amount: f32) {
    for (i, b) in k.tail.iter().enumerate() {
        pose.rotate(b.0, y(amount * (w - i as f32 * 0.7).sin()) * x(0.05 * (w * 0.5 + i as f32).sin()));
    }
}

/// Standing: breathing, sniffing, looking around, the tail swaying.
fn idle(pose: &mut Pose, k: &Skeleton, u: f32) {
    let w = u * TAU;
    pose.rotate(k.chest.0, x(0.015 * (2.0 * w).sin()));
    pose.rotate(k.neck.0, x(-0.08 + 0.06 * w.sin()) * y(0.35 * (w + 0.5).sin()));
    // Quick sniffs: a small nod six times a loop.
    pose.rotate(k.head.0, x(0.05 * (12.0 * w).sin().max(0.0)) * y(0.15 * (2.0 * w).sin()));
    sway(pose, k, w * 2.0, 0.25);
}

/// One leg at phase `p`: (swing forward, joint bend, planted).
fn leg(g: &Gait, p: f32) -> (f32, f32, bool) {
    let p = p.rem_euclid(1.0);
    if p < g.stance {
        let u = p / g.stance;
        (g.swing * (1.0 - 2.0 * u), 0.0, true)
    } else {
        let u = (p - g.stance) / (1.0 - g.stance);
        (-g.swing + 2.0 * g.swing * (0.5 - 0.5 * (PI * u).cos()), g.knee * (PI * u).sin(), false)
    }
}

/// `soles`: each paw's sole from its ankle; `reach`: the body's length.
fn gait(pose: &mut Pose, model: &Model, k: &Skeleton, g: &Gait, u: f32, soles: &[Vec3], reach: f32) {
    for i in 0..4 {
        let (swing, bend, _) = leg(g, u + g.phase[i]);
        pose.rotate(k.upper[i].0, x(-swing));
        // Front legs fold the wrist back; hind legs lift the hock forward;
        // the paw stays level, tipped toes-up a little while it swings.
        let front = i < 2;
        if front {
            pose.rotate(k.lower[i].0, x(bend));
            pose.rotate(k.paw[i].0, x(swing - bend * 1.2));
        } else {
            pose.rotate(k.lower[i].0, x(-bend * 0.6));
            pose.rotate(k.paw[i].0, x(swing + bend * 0.4));
        }
    }
    let w = u * TAU;
    // The back flexes with a bound; the head steadies against it.
    pose.rotate(k.pelvis.0, x(g.flex * w.sin()) * y(0.06 * w.sin()));
    pose.rotate(k.chest.0, x(-g.flex * w.sin()) * y(-0.06 * w.sin()));
    pose.rotate(k.spine.0, y(0.05 * (w + 0.8).sin()));
    pose.rotate(k.neck.0, x(0.05 * (2.0 * w).sin()));
    sway(pose, k, w, 0.3);
    // Keep the lowest paw on the ground (at rest the soles are at y = 0;
    // bone frames are unrotated at rest, so a sole is its paw bone's tail
    // offset).
    let world = pose.world(model);
    let low = (0..4).map(|i| world[k.paw[i].0].transform_point3(soles[i]).y).fold(f32::MAX, f32::min);
    let bounce = g.bounce * 0.5 * (1.0 - (2.0 * w).cos()) * reach;
    pose.translate(k.root.0, Vec3::Y * (bounce - low));
}

/// A lunge and a bite: crouch, spring forward with the head low, snap,
/// settle back.
fn attack(pose: &mut Pose, k: &Skeleton, u: f32, l: f32) {
    let ease = |v: f32| v * v * (3.0 - 2.0 * v);
    let (crouch, lunge) = if u < 0.3 {
        (ease(u / 0.3), 0.0)
    } else if u < 0.5 {
        let v = ease((u - 0.3) / 0.2);
        (1.0 - v, v)
    } else {
        (0.0, 1.0 - ease((u - 0.5) / 0.5))
    };
    pose.translate(k.root.0, Vec3::new(0.0, -0.05 * crouch * l, (0.22 * lunge - 0.05 * crouch) * l));
    pose.rotate(k.pelvis.0, x(-0.15 * crouch + 0.08 * lunge));
    pose.rotate(k.neck.0, x(0.25 * crouch - 0.1 * lunge));
    // The snap: the head jerks up at the end of the lunge.
    pose.rotate(k.head.0, x(0.3 * crouch - 0.35 * lunge * (1.0 - lunge) * 4.0));
    for i in 0..4 {
        let front = i < 2;
        let reach = if front { 0.5 * lunge } else { -0.35 * lunge };
        pose.rotate(k.upper[i].0, x(-reach + 0.2 * crouch));
        pose.rotate(k.lower[i].0, x(if front { 0.3 * crouch } else { -0.3 * crouch }));
    }
    sway(pose, k, u * TAU * 2.0, 0.4 * (crouch + lunge));
}

/// Struck: it recoils, rump down and head up and away, then squares up.
fn hit(pose: &mut Pose, k: &Skeleton, u: f32, l: f32) {
    let e = flinch(u);
    pose.translate(k.root.0, Vec3::new(0.0, -0.03 * l, -0.09 * l) * e);
    pose.rotate(k.pelvis.0, x(0.12 * e));
    pose.rotate(k.chest.0, x(-0.1 * e));
    pose.rotate(k.neck.0, x(-0.35 * e));
    pose.rotate(k.head.0, x(-0.3 * e) * Quat::from_rotation_y(0.25 * e));
    for i in 0..4 {
        let front = i < 2;
        pose.rotate(k.upper[i].0, x(if front { -0.3 * e } else { 0.25 * e }));
        pose.rotate(k.lower[i].0, x(if front { 0.2 * e } else { -0.3 * e }));
    }
}

/// Down: the legs give, it rolls onto its side (gathering speed), the
/// legs and head go slack, and it lies still.
fn fall(pose: &mut Pose, k: &Skeleton, u: f32, l: f32, girth: f32) {
    let buckle = ease(u / 0.3);
    let v = ((u - 0.2) / 0.5).clamp(0.0, 1.0);
    let roll = v * v;
    let landed = ((u - 0.7) / 0.3).clamp(0.0, 1.0);
    let bounce = (landed * PI).sin() * (1.0 - landed) * 0.1;
    pose.rotate(k.root.0, Quat::from_rotation_z(PI / 2.0 * roll - bounce));
    // Lying on its side, not in the ground.
    pose.translate(k.root.0, Vec3::new(0.0, 0.5 * girth * roll * l, 0.0));
    pose.rotate(k.neck.0, x(0.3 * buckle - 0.2 * roll));
    pose.rotate(k.head.0, x(0.2 * buckle) * Quat::from_rotation_z(0.3 * landed));
    for i in 0..4 {
        let front = i < 2;
        let give = buckle * (1.0 - 0.5 * roll);
        pose.rotate(k.upper[i].0, x(if front { 0.5 * give } else { -0.4 * give }) * Quat::from_rotation_z(0.2 * roll));
        pose.rotate(k.lower[i].0, x(if front { -0.7 * give } else { 0.7 * give }));
    }
    for (j, t) in k.tail.iter().enumerate() {
        pose.rotate(t.0, x(0.15 * landed * (j as f32 + 1.0) / 4.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin_mesh;

    fn posed(m: &Model, clip: usize, t: f32) -> Mesh {
        let joints = m.animations[clip].pose(m, t).skin_matrices(m, 0);
        let mut out = Mesh::default();
        for p in &m.meshes[0].primitives {
            out.merge(&skin_mesh(p, &joints));
        }
        out
    }

    #[test]
    fn stands_on_its_paws_facing_forward() {
        for q in [Quadruped::rat(), Quadruped::wolf()] {
            let m = q.build();
            let names: Vec<&str> = m.animations.iter().map(|a| a.name.as_str()).collect();
            assert_eq!(names, ["Idle", "Walk", "Run", "Attack", "Hit", "Fall"]);
            let rest = posed(&m, 0, 0.0);
            let (lo, hi) = rest.bounds();
            assert!(lo.y.abs() < 0.03 * q.length, "paws on the ground: {}", lo.y);
            // Longer than tall; the nose (front) further out than the rump.
            assert!(hi.z > 0.55 * q.length && lo.z < -0.4 * q.length, "{lo} {hi}");
            assert!(hi.y < 1.2 * q.length, "{hi}");
        }
    }

    #[test]
    fn walks_on_the_ground_and_loops() {
        for q in [Quadruped::rat(), Quadruped::wolf()] {
            let m = q.build();
            let walk = &m.animations[1];
            let ground = m.stride(1).ground;
            for i in 0..16 {
                let t = walk.duration * i as f32 / 16.0;
                let low = posed(&m, 1, t).bounds().0.y;
                assert!((low - ground).abs() < 0.04 * q.length, "at {t:.2}s the lowest point is {low:.3}");
            }
            let (a, b) = (posed(&m, 1, 0.0), posed(&m, 1, walk.duration));
            let gap = a.vertices.iter().zip(&b.vertices).map(|(p, q)| p.pos.distance(q.pos)).fold(0.0, f32::max);
            assert!(gap < 1e-3 * q.length.max(1.0), "loops: {gap}");
            assert!(m.stride(1).speed > 0.0, "the planted paws push it forward");
            // The bite reaches forward.
            let bite = posed(&m, 3, 0.25).bounds().1.z;
            assert!(bite > posed(&m, 0, 0.0).bounds().1.z + 0.05 * q.length, "{bite}");
        }
    }

    /// Struck, it recoils and squares up again; down, it lies on its side
    /// on the ground, lower than it stood.
    #[test]
    fn it_recoils_and_falls_on_its_side() {
        let q = Quadruped::wolf();
        let m = q.build();
        // (At its very end a clip would wrap to its start: just before.)
        let end = |t: f32, d: f32| t.min(d - 1e-3);
        let head = |clip: usize, t: f32| {
            let a = &m.animations[clip];
            a.pose(&m, end(t, a.duration)).world(&m)[m.node("head").unwrap()].w_axis.truncate()
        };
        let snap = head(4, HIT_TIME * 0.18);
        assert!(snap.z < head(0, 0.0).z - 0.05, "recoils: {snap}");
        assert!(head(4, HIT_TIME).distance(head(4, 0.0)) < 0.01, "and squares up");
        let (_, stood) = posed(&m, 0, 0.0).bounds();
        for i in 0..=20 {
            let t = FALL_TIME * i as f32 / 20.0;
            let (lo, _) = posed(&m, 5, end(t, FALL_TIME)).bounds();
            assert!(lo.y > -0.05 * q.length, "at {t:.2}s the lowest point is {:.3}", lo.y);
        }
        let (lo, hi) = posed(&m, 5, end(FALL_TIME, FALL_TIME)).bounds();
        assert!(hi.y < stood.y * 0.75, "lying lower than it stood: {} vs {}", hi.y, stood.y);
        assert!(hi.x - lo.x > 0.5 * q.legs * q.length, "its legs out to the side: {lo} {hi}");
    }
}
