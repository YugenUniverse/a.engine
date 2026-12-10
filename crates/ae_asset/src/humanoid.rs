//! A humanoid made in code: a rigged figure (hips, spine, chest, neck,
//! head, arms, legs, feet) in a long striped robe, with idle, walk, run and
//! attack clips written as functions. Proportions (head, ears, build) and
//! a held weapon make other folk from the same rig: a goblin is a short,
//! stocky one with a big head, long pointed ears and a club. A ready character for prototypes and
//! examples, and a test of the rig pipeline on our own data.
//!
//! It faces +z, stands on y = 0, and is `height` tall. Walking keeps the
//! supporting foot on the ground (the hips drop as the legs spread), so it
//! can move at the speed its planted foot slides back without skating.

use std::f32::consts::{PI, TAU};

use ae_raster::glam::{Mat4, Quat, Vec2, Vec3};
use ae_raster::{Material, Mesh};

use crate::anim::Pose;
use crate::model::Model;
use crate::rig::{Bone, Rig};

/// How the figure looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Humanoid {
    /// Height in world units (metres).
    pub height: f32,
    pub skin: Vec3,
    /// Hair (`None`: bald).
    pub hair: Option<Vec3>,
    pub eyes: Vec3,
    pub shirt: Vec3,
    /// The robe's two stripe colors (`None`: no robe).
    pub robe: Option<(Vec3, Vec3)>,
    pub trousers: Vec3,
    pub shoes: Vec3,
    /// Head size (1 = human).
    pub head: f32,
    /// Pointed ears this long (in heights; 0 = none showing).
    pub ears: f32,
    /// Girth of body and limbs (1 = slim human, 1.3 = stocky).
    pub build: f32,
    /// In the right hand.
    pub held: Option<Held>,
}

/// Something a [`Humanoid`] holds in its right hand, pointing forward.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Held {
    Sword { blade: Vec3, hilt: Vec3 },
    Club(Vec3),
}

/// Clip indices of a built [`Humanoid`].
pub mod clips {
    pub const IDLE: usize = 0;
    pub const WALK: usize = 1;
    pub const RUN: usize = 2;
    /// A swing of the right arm (and what it holds), played once.
    pub const ATTACK: usize = 3;
}

impl Humanoid {
    /// A goblin: short, stocky, big-headed, long-eared, green, with a club.
    pub fn goblin() -> Self {
        Self {
            height: 1.0,
            skin: Vec3::new(0.38, 0.58, 0.25),
            hair: None,
            eyes: Vec3::new(0.95, 0.85, 0.2),
            shirt: Vec3::new(0.42, 0.3, 0.18),
            robe: None,
            trousers: Vec3::new(0.3, 0.24, 0.16),
            shoes: Vec3::new(0.2, 0.15, 0.1),
            head: 1.45,
            ears: 0.17,
            build: 1.3,
            held: Some(Held::Club(Vec3::new(0.45, 0.32, 0.2))),
        }
    }
}

impl Default for Humanoid {
    fn default() -> Self {
        Self {
            height: 1.7,
            skin: Vec3::new(0.85, 0.68, 0.56),
            hair: Some(Vec3::new(0.85, 0.85, 0.82)),
            eyes: Vec3::new(0.12, 0.1, 0.1),
            shirt: Vec3::new(0.62, 0.58, 0.66),
            robe: Some((Vec3::new(0.75, 0.42, 0.38), Vec3::new(0.86, 0.8, 0.72))),
            trousers: Vec3::new(0.3, 0.28, 0.34),
            shoes: Vec3::new(0.25, 0.18, 0.14),
            head: 1.0,
            ears: 0.0,
            build: 1.0,
            held: None,
        }
    }
}

/// The figure's bones, by name in the built model too.
pub const BONES: [&str; 18] = [
    "hips",
    "spine",
    "chest",
    "neck",
    "head",
    "upper_arm.l",
    "forearm.l",
    "hand.l",
    "upper_arm.r",
    "forearm.r",
    "hand.r",
    "thigh.l",
    "shin.l",
    "foot.l",
    "thigh.r",
    "shin.r",
    "foot.r",
    "root",
];

/// Bone indices (nodes of the built model).
#[derive(Clone, Copy, Debug)]
struct Skeleton {
    root: Bone,
    hips: Bone,
    spine: Bone,
    chest: Bone,
    neck: Bone,
    head: Bone,
    /// Left then right.
    upper_arm: [Bone; 2],
    forearm: [Bone; 2],
    hand: [Bone; 2],
    thigh: [Bone; 2],
    shin: [Bone; 2],
    foot: [Bone; 2],
}

/// A gait: how far and how fast the legs swing.
struct Gait {
    /// One full cycle (two steps), seconds.
    cycle: f32,
    /// Share of the cycle a foot is on the ground.
    stance: f32,
    /// Thigh swing either way (radians).
    swing: f32,
    /// Knee bend at the top of the swing, and while standing on it.
    knee: f32,
    stance_knee: f32,
    /// Arm swing per radian of thigh swing; elbow bend.
    arms: f32,
    elbow: f32,
    /// Forward lean of the body.
    lean: f32,
    /// Extra up-and-down of the body, in heights.
    bounce: f32,
}

const WALK: Gait = Gait {
    cycle: 1.1,
    stance: 0.6,
    swing: 0.4,
    knee: 1.0,
    stance_knee: 0.1,
    arms: 0.55,
    elbow: 0.3,
    lean: 0.05,
    bounce: 0.0,
};

const RUN: Gait = Gait {
    cycle: 0.72,
    stance: 0.45,
    swing: 0.62,
    knee: 1.9,
    stance_knee: 0.3,
    arms: 0.9,
    elbow: 1.4,
    lean: 0.2,
    bounce: 0.012,
};

impl Humanoid {
    /// The rigged figure with its clips: "Idle", "Walk", "Run", "Attack"
    /// (see [`clips`]).
    pub fn build(&self) -> Model {
        let g = self.build.max(0.3);
        let h = self.height.max(1e-3);
        let mut rig = Rig::new();
        let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z) * h;
        let root = rig.bone("root", None, Vec3::ZERO, p(0.0, 0.05, 0.0));
        let hips = rig.bone("hips", Some(root), p(0.0, 0.53, 0.0), p(0.0, 0.62, 0.0));
        let spine = rig.bone("spine", Some(hips), p(0.0, 0.62, 0.0), p(0.0, 0.72, 0.0));
        let chest = rig.bone("chest", Some(spine), p(0.0, 0.72, 0.0), p(0.0, 0.82, 0.0));
        let neck = rig.bone("neck", Some(chest), p(0.0, 0.83, 0.0), p(0.0, 0.87, 0.0));
        let head = rig.bone("head", Some(neck), p(0.0, 0.87, 0.0), p(0.0, 1.0, 0.0));
        let mut arm = |side: f32, s: &str| {
            let shoulder = p(0.125 * side, 0.81, 0.0);
            let elbow = p(0.145 * side, 0.635, 0.0);
            let wrist = p(0.16 * side, 0.465, 0.0);
            let upper = rig.bone(&format!("upper_arm.{s}"), Some(chest), shoulder, elbow);
            let fore = rig.bone(&format!("forearm.{s}"), Some(upper), elbow, wrist);
            let hand = rig.bone(&format!("hand.{s}"), Some(fore), wrist, p(0.165 * side, 0.4, 0.0));
            (upper, fore, hand)
        };
        let (ual, fal, hal) = arm(1.0, "l");
        let (uar, far, har) = arm(-1.0, "r");
        let mut leg = |side: f32, s: &str| {
            let hip = p(0.055 * side, 0.52, 0.0);
            let knee = p(0.06 * side, 0.285, 0.0);
            let ankle = p(0.06 * side, 0.045, 0.0);
            let thigh = rig.bone(&format!("thigh.{s}"), Some(hips), hip, knee);
            let shin = rig.bone(&format!("shin.{s}"), Some(thigh), knee, ankle);
            let foot = rig.bone(&format!("foot.{s}"), Some(shin), ankle, p(0.06 * side, 0.015, 0.1));
            (thigh, shin, foot)
        };
        let (tl, sl, fl) = leg(1.0, "l");
        let (tr, sr, fr) = leg(-1.0, "r");
        let k = Skeleton {
            root,
            hips,
            spine,
            chest,
            neck,
            head,
            upper_arm: [ual, uar],
            forearm: [fal, far],
            hand: [hal, har],
            thigh: [tl, tr],
            shin: [sl, sr],
            foot: [fl, fr],
        };

        // One material for the whole body, colored per part with vertex
        // colors: the rig merges it into one draw.
        let cloth = Material { specular: 0.1, shininess: 12.0, ..Material::color(Vec3::ONE) };
        let paint = |mut m: Mesh, c: Vec3| {
            m.vertices.iter_mut().for_each(|v| v.color = c);
            m
        };
        // Torso: wide at the chest, narrower at the waist, flattened front
        // to back.
        let mut torso = Mesh::lathe(
            &[
                Vec2::new(0.0, 0.49),
                Vec2::new(0.075, 0.5),
                Vec2::new(0.08, 0.56),
                Vec2::new(0.072, 0.62),
                Vec2::new(0.082, 0.68),
                Vec2::new(0.095, 0.74),
                Vec2::new(0.1, 0.79),
                Vec2::new(0.085, 0.825),
                Vec2::new(0.035, 0.845),
                Vec2::new(0.0, 0.85),
            ]
            .map(|v| v * h),
            20,
        );
        torso.transform(Mat4::from_scale(Vec3::new(g, 1.0, 0.62 * g)));
        rig.part("torso", paint(torso, self.shirt), cloth, &[hips, spine, chest, neck], 0.07 * h);
        rig.part(
            "neck",
            paint(limb(p(0.0, 0.81, 0.0), p(0.0, 0.9, 0.0), &[0.028, 0.026], h), self.skin),
            cloth,
            &[chest, neck, head],
            0.03 * h,
        );
        // A bigger head grows up from the neck, not into it.
        let hs = self.head.max(0.3);
        let head_at = |y: f32, z: f32| p(0.0, 0.88 + (y - 0.88) * hs, z * hs);
        let mut skull = Mesh::sphere(0.062 * h * hs, 16, 12);
        skull.transform(Mat4::from_translation(head_at(0.935, 0.006)) * Mat4::from_scale(Vec3::new(0.92, 1.12, 1.0)));
        rig.part_rigid("head", paint(skull, self.skin), cloth, head);
        // Hair: a cap set back over the crown, the face left bare.
        if let Some(color) = self.hair {
            let mut hair = Mesh::sphere(0.066 * h * hs, 16, 12);
            hair.transform(
                Mat4::from_translation(head_at(0.952, -0.012)) * Mat4::from_scale(Vec3::new(0.97, 1.05, 1.0)),
            );
            rig.part_rigid("hair", paint(hair, color), cloth, head);
        }
        // Eyes: two glossy beads on the face.
        let glossy = Material { specular: 0.9, shininess: 50.0, ..cloth };
        for s in [1.0, -1.0] {
            let mut eye = Mesh::sphere(0.011 * h * hs, 8, 6);
            eye.transform(Mat4::from_translation(head_at(0.945, 0.0) + Vec3::new(0.022 * s, 0.0, 0.056) * h * hs));
            rig.part_rigid("eye", paint(eye, self.eyes), glossy, head);
        }
        if self.ears > 0.0 {
            // Pointed ears: cones out to the sides, tipped up and back.
            for s in [1.0, -1.0] {
                let len = self.ears * h;
                let mut ear =
                    Mesh::lathe(&[Vec2::new(0.0, 0.0), Vec2::new(0.028 * h * hs, 0.0), Vec2::new(0.0, len)], 8);
                ear.transform(Mat4::from_scale(Vec3::new(1.0, 1.0, 0.45)));
                let out = Quat::from_rotation_arc(Vec3::Y, Vec3::new(s, 0.45, -0.35).normalize());
                let at = head_at(0.94, -0.005) + Vec3::X * s * 0.052 * h * hs;
                ear.transform(Mat4::from_translation(at) * Mat4::from_quat(out));
                rig.part_rigid("ear", paint(ear, self.skin), cloth, head);
            }
        }
        for side in 0..2 {
            let s = if side == 0 { 1.0 } else { -1.0 };
            let arm =
                limb(p(0.125 * s, 0.83, 0.0), p(0.16 * s, 0.455, 0.0), &[0.036, 0.03, 0.026, 0.022].map(|r| r * g), h);
            rig.part("arm", paint(arm, self.shirt), cloth, &[chest, k.upper_arm[side], k.forearm[side]], 0.035 * h);
            let mut hand = Mesh::sphere(0.024 * h, 10, 8);
            hand.transform(
                Mat4::from_translation(p(0.163 * s, 0.425, 0.0)) * Mat4::from_scale(Vec3::new(0.7, 1.35, 1.0)),
            );
            rig.part_rigid("hand", paint(hand, self.skin), cloth, k.hand[side]);
            let leg = limb(
                p(0.05 * s, 0.5, 0.0),
                p(0.06 * s, 0.04, 0.0),
                &[0.052, 0.047, 0.04, 0.035, 0.03].map(|r| r * g),
                h,
            );
            rig.part("leg", paint(leg, self.trousers), cloth, &[hips, k.thigh[side], k.shin[side]], 0.05 * h);
            let foot = limb(p(0.06 * s, 0.03, -0.025), p(0.06 * s, 0.02, 0.11), &[0.03, 0.034, 0.028], h);
            rig.part("foot", paint(foot, self.shoes), cloth, &[k.shin[side], k.foot[side]], 0.02 * h);
        }
        if let Some((a, b)) = self.robe {
            // A long robe from the waist to the shins, in hard-edged
            // stripes (each band its own rows, so colors don't blend); it
            // sways with the hips and the thighs.
            const BANDS: usize = 7;
            let (top, bottom) = (0.63, 0.2);
            let radius = |y: f32| {
                let u = (top - y) / (top - bottom); // 0 at the waist
                0.092 + 0.085 * u * u.sqrt()
            };
            let mut profile = Vec::new();
            for band in (0..BANDS).rev() {
                for edge in [band + 1, band] {
                    let y = top - (top - bottom) * edge as f32 / BANDS as f32;
                    profile.push(Vec2::new(radius(y), y) * h);
                }
            }
            const SEGMENTS: u32 = 28;
            let mut robe = Mesh::lathe(&profile, SEGMENTS);
            robe.transform(Mat4::from_scale(Vec3::new(1.0, 1.0, 0.88)));
            // Rows run from the top: two per band.
            for (i, v) in robe.vertices.iter_mut().enumerate() {
                let band = i / (SEGMENTS as usize + 1) / 2;
                v.color = if band.is_multiple_of(2) { a } else { b };
            }
            let robe_mat = Material { double_sided: true, ..cloth };
            rig.part("robe", robe, robe_mat, &[hips, k.thigh[0], k.thigh[1]], 0.09 * h);
        }

        // What the right hand holds, pointing forward from the fist.
        let fist = p(-0.163, 0.425, 0.0);
        match self.held {
            Some(Held::Sword { blade, hilt }) => {
                let mut b = Mesh::cube(1.0);
                b.transform(Mat4::from_translation(fist + p(0.0, 0.0, 0.27)) * Mat4::from_scale(p(0.008, 0.035, 0.42)));
                let metal = Material { specular: 0.8, shininess: 40.0, ..cloth };
                rig.part_rigid("blade", paint(b, blade), metal, k.hand[1]);
                let mut guard = Mesh::cube(1.0);
                guard.transform(
                    Mat4::from_translation(fist + p(0.0, 0.0, 0.05)) * Mat4::from_scale(p(0.02, 0.1, 0.018)),
                );
                rig.part_rigid("guard", paint(guard, hilt), cloth, k.hand[1]);
            }
            Some(Held::Club(wood)) => {
                let club = limb(fist + p(0.0, -0.01, 0.0), fist + p(0.0, 0.05, 0.36), &[0.016, 0.024, 0.04, 0.045], h);
                rig.part_rigid("club", paint(club, wood), cloth, k.hand[1]);
            }
            None => {}
        }

        let mut model = rig.build();
        let idle = model.clip("Idle", 4.0, 20.0, |t, pose| idle(pose, &k, t / 4.0));
        let walk = model.clip("Walk", WALK.cycle, 30.0, |t, pose| gait(pose, &model, &k, &WALK, t / WALK.cycle, h));
        let run = model.clip("Run", RUN.cycle, 40.0, |t, pose| gait(pose, &model, &k, &RUN, t / RUN.cycle, h));
        let attack = model.clip("Attack", 0.55, 40.0, |t, pose| attack(pose, &k, t / 0.55));
        model.animations = vec![idle, walk, run, attack];
        model
    }
}

/// A rounded tube from `a` to `b`, its radius (in heights) going through
/// `radii` along the way, with rings every few centimetres so it bends
/// smoothly.
pub(crate) fn limb(a: Vec3, b: Vec3, radii: &[f32], h: f32) -> Mesh {
    let len = a.distance(b);
    let rings = ((len / (0.02 * h)).ceil() as usize).max(2);
    let radius = |t: f32| {
        let x = t * (radii.len() - 1) as f32;
        let i = (x.floor() as usize).min(radii.len() - 2);
        let f = x - i as f32;
        (radii[i] + (radii[i + 1] - radii[i]) * f) * h
    };
    // Round caps: a quarter circle at each end.
    let (r0, r1) = (radius(0.0), radius(1.0));
    let mut profile = Vec::new();
    for k in 0..=4 {
        let a = PI / 2.0 * k as f32 / 4.0;
        profile.push(Vec2::new(r0 * a.sin(), r0 * (1.0 - a.cos()) - r0));
    }
    for k in 1..rings {
        let t = k as f32 / rings as f32;
        profile.push(Vec2::new(radius(t), t * len));
    }
    for k in 0..=4 {
        let a = PI / 2.0 * k as f32 / 4.0;
        profile.push(Vec2::new(r1 * a.cos(), len + r1 * a.sin()));
    }
    let mut m = Mesh::lathe(&profile, 12);
    let dir = (b - a).normalize_or(Vec3::Y);
    m.transform(Mat4::from_translation(a) * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, dir)));
    m
}

fn x(a: f32) -> Quat {
    Quat::from_rotation_x(a)
}

/// Standing: breathing, a slow weight shift and a look around.
fn idle(pose: &mut Pose, k: &Skeleton, u: f32) {
    let w = u * TAU;
    pose.translate(k.hips.0, Vec3::new(0.012 * w.sin(), -0.004 * (2.0 * w).cos().abs(), 0.0));
    pose.rotate(k.hips.0, Quat::from_rotation_z(-0.02 * w.sin()));
    pose.rotate(k.spine.0, Quat::from_rotation_z(0.03 * w.sin()));
    pose.rotate(k.chest.0, x(0.025 * (3.0 * w).sin()));
    pose.rotate(k.neck.0, x(0.04 * (2.0 * w).sin()));
    pose.rotate(
        k.head.0,
        Quat::from_rotation_y(0.45 * w.sin() * (0.5 + 0.5 * (2.0 * w).cos())) * x(0.06 * (2.0 * w).sin()),
    );
    for side in 0..2 {
        let s = if side == 0 { 1.0 } else { -1.0 };
        pose.rotate(
            k.upper_arm[side].0,
            Quat::from_rotation_z(0.04 * s) * x(-0.05 + 0.03 * (3.0 * w + side as f32).sin()),
        );
        pose.rotate(k.forearm[side].0, x(-0.2));
    }
}

/// A swing of the right arm: wind up over the shoulder, strike down and
/// forward, the chest turning into it, then back.
fn attack(pose: &mut Pose, k: &Skeleton, u: f32) {
    let ease = |x: f32| x * x * (3.0 - 2.0 * x);
    // How far up the arm is (1 = raised high), and how far into the strike.
    let (raise, strike) = if u < 0.35 {
        (ease(u / 0.35), 0.0)
    } else if u < 0.55 {
        let v = ease((u - 0.35) / 0.2);
        (1.0 - v, v)
    } else {
        (0.0, 1.0 - ease((u - 0.55) / 0.45))
    };
    let r = 1;
    pose.rotate(k.upper_arm[r].0, x(-2.5 * raise - 1.0 * strike) * Quat::from_rotation_z(-0.25 * raise));
    pose.rotate(k.forearm[r].0, x(-0.9 * raise - 0.2 * strike));
    pose.rotate(k.chest.0, Quat::from_rotation_y(0.35 * raise - 0.3 * strike));
    pose.rotate(k.spine.0, x(-0.06 * raise + 0.18 * strike));
    pose.rotate(k.head.0, x(0.1 * strike));
    // The left arm balances.
    pose.rotate(k.upper_arm[0].0, x(0.3 * strike - 0.2 * raise) * Quat::from_rotation_z(0.2 * (raise + strike)));
    // Step into it.
    pose.rotate(k.thigh[1].0, x(-0.3 * strike));
    pose.rotate(k.shin[1].0, x(0.2 * strike));
}

/// One leg at phase `p` (0..1) of the cycle: (thigh swing forward, knee
/// bend, whether it carries the body).
fn leg(g: &Gait, p: f32) -> (f32, f32, bool) {
    let p = p.rem_euclid(1.0);
    if p < g.stance {
        // Planted: the thigh sweeps back at an even pace (the foot slides
        // back under the body at a steady speed).
        let u = p / g.stance;
        (g.swing * (1.0 - 2.0 * u), g.stance_knee * (PI * u).sin(), true)
    } else {
        // Swinging through, knee lifting.
        let u = (p - g.stance) / (1.0 - g.stance);
        (-g.swing + 2.0 * g.swing * (0.5 - 0.5 * (PI * u).cos()), g.knee * (PI * u).sin(), false)
    }
}

/// Walking or running at phase `u` of the cycle.
fn gait(pose: &mut Pose, model: &Model, k: &Skeleton, g: &Gait, u: f32, h: f32) {
    let phases = [u, u + 0.5];
    let legs = phases.map(|p| leg(g, p));
    for side in 0..2 {
        let (swing, knee, planted) = legs[side];
        pose.rotate(k.thigh[side].0, x(-swing));
        pose.rotate(k.shin[side].0, x(knee));
        // The foot stays level on the ground; it tips toes-up a little as
        // it swings through.
        let toe = if planted { 0.0 } else { -0.25 * (knee / g.knee.max(1e-3)) };
        pose.rotate(k.foot[side].0, x(swing - knee + toe));
        // Arms swing against the opposite leg.
        let other = legs[1 - side].0;
        let s = if side == 0 { 1.0 } else { -1.0 };
        pose.rotate(k.upper_arm[side].0, Quat::from_rotation_z(0.05 * s) * x(-other * g.arms));
        pose.rotate(k.forearm[side].0, x(-g.elbow - 0.25 * (other * g.arms).max(0.0)));
    }
    let w = u * TAU;
    pose.rotate(k.hips.0, Quat::from_rotation_y(0.1 * w.sin()) * Quat::from_rotation_z(0.035 * w.sin()));
    pose.rotate(k.spine.0, x(g.lean) * Quat::from_rotation_y(-0.08 * w.sin()));
    pose.rotate(k.chest.0, Quat::from_rotation_y(-0.08 * w.sin()));
    pose.rotate(k.head.0, x(-g.lean * 0.8));
    // Keep the lower foot on the ground: drop the body by as much as the
    // spread legs lift it, and bounce a little when running.
    let world = pose.world(model);
    let sole = |side: usize| {
        let ankle = world[k.foot[side].0].transform_point3(Vec3::ZERO);
        let toe = world[k.foot[side].0].transform_point3(Vec3::new(0.0, -0.03, 0.1) * h);
        ankle.y.min(toe.y + 0.03 * h)
    };
    let rest = 0.045 * h;
    let low = sole(0).min(sole(1));
    let bounce = g.bounce * h * 0.5 * (1.0 - (2.0 * TAU * (u - g.stance * 0.5)).cos());
    pose.translate(k.root.0, Vec3::Y * (rest - low + bounce));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin_mesh;

    fn bent(m: &Model, clip: &str, t: f32) -> Mesh {
        let a = m.animation(clip).unwrap();
        skin_mesh_all(m, &a.pose(m, t))
    }

    fn skin_mesh_all(m: &Model, pose: &Pose) -> Mesh {
        let joints = pose.skin_matrices(m, 0);
        let mut out = Mesh::default();
        for p in &m.meshes[0].primitives {
            out.merge(&skin_mesh(p, &joints));
        }
        out
    }

    #[test]
    fn stands_on_the_ground_at_its_height() {
        let f = Humanoid::default();
        let m = f.build();
        assert_eq!(m.nodes.len(), BONES.len() + 1);
        // Parts sharing a material are one primitive (one draw): the body,
        // the glossy eyes and the two-sided robe.
        assert_eq!(m.meshes[0].primitives.len(), 3);
        for b in BONES {
            assert!(m.node(b).is_some(), "{b}");
        }
        let rest = skin_mesh_all(&m, &Pose::rest(&m));
        let (lo, hi) = rest.bounds();
        assert!(lo.y.abs() < 0.03, "feet on the ground: {}", lo.y);
        assert!((hi.y - f.height).abs() < 0.06, "height {}", hi.y);
        // Facing +z: the toes are in front.
        let feet: Vec<f32> = rest.vertices.iter().filter(|v| v.pos.y < 0.03).map(|v| v.pos.z).collect();
        let (back, front) = feet.iter().fold((f32::MAX, f32::MIN), |(l, h), &z| (l.min(z), h.max(z)));
        assert!(front > 0.15 && back > -0.12, "feet from z {back} to {front}");
        let names: Vec<&str> = m.animations.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Idle", "Walk", "Run", "Attack"]);
    }

    #[test]
    fn walking_keeps_a_foot_on_the_ground_and_loops() {
        let m = Humanoid::default().build();
        let walk = m.animation("Walk").unwrap();
        for i in 0..24 {
            let t = walk.duration * i as f32 / 24.0;
            let low = bent(&m, "Walk", t).bounds().0.y;
            assert!(low.abs() < 0.03, "at {t:.2}s the lowest point is {low:.3} m");
        }
        let (a, b) = (bent(&m, "Walk", 0.0), bent(&m, "Walk", walk.duration));
        let gap = a.vertices.iter().zip(&b.vertices).map(|(p, q)| p.pos.distance(q.pos)).fold(0.0, f32::max);
        assert!(gap < 1e-3, "loops: {gap}");
        // Legs do move: half a cycle apart, the feet trade places.
        let half = bent(&m, "Walk", walk.duration * 0.5);
        let moved = a.vertices.iter().zip(&half.vertices).map(|(p, q)| p.pos.distance(q.pos)).fold(0.0, f32::max);
        assert!(moved > 0.2, "{moved}");
    }

    #[test]
    fn parts_bend_without_tearing() {
        // Mid-run, the most bent pose: neighbouring vertices of each part
        // stay close (a vertex pulled to the wrong bone would fly off).
        let m = Humanoid::default().build();
        let run = m.animation("Run").unwrap();
        let joints = run.pose(&m, run.duration * 0.3).skin_matrices(&m, 0);
        for p in &m.meshes[0].primitives {
            let mesh = skin_mesh(p, &joints);
            let rest = &p.mesh;
            for t in mesh.indices.chunks(3) {
                for (i, j) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let (i, j) = (i as usize, j as usize);
                    let before = rest.vertices[i].pos.distance(rest.vertices[j].pos);
                    let after = mesh.vertices[i].pos.distance(mesh.vertices[j].pos);
                    assert!(after < before * 3.0 + 0.03, "an edge stretched from {before:.3} to {after:.3}");
                }
            }
        }
    }
}
