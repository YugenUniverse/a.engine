//! A humanoid made in code: a rigged figure (hips, spine, chest, neck,
//! head, arms, legs, feet) in a long striped robe, with idle, walk, run, attack,
//! hit, fall, talk, turn and look clips written as functions. Proportions (head, ears, build) and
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
    /// Face and hands.
    pub skin: Vec3,
    /// Hair (`None`: bald): a cap over the crown and a fall down the back
    /// of the head.
    pub hair: Option<Vec3>,
    /// A hood up over the head, framing the face, with a mantle over the
    /// shoulders (`None`: bare-headed). It changes the silhouette, which
    /// is what tells characters apart at a distance and in letters.
    pub hood: Option<Vec3>,
    /// The eyes.
    pub eyes: Vec3,
    /// Body and arms.
    pub shirt: Vec3,
    /// The robe's two stripe colors (`None`: no robe).
    pub robe: Option<(Vec3, Vec3)>,
    /// Legs.
    pub trousers: Vec3,
    /// Feet.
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
    /// A sword.
    Sword {
        /// The blade's colour.
        blade: Vec3,
        /// The hilt's colour.
        hilt: Vec3,
    },
    /// A club of this colour.
    Club(Vec3),
    /// A walking staff, held upright, taller than its bearer's head.
    Staff(Vec3),
}

/// Clip indices of a built [`Humanoid`].
pub mod clips {
    /// Standing, breathing.
    pub const IDLE: usize = 0;
    /// Walking (a loop).
    pub const WALK: usize = 1;
    /// Running (a loop).
    pub const RUN: usize = 2;
    /// A swing of the right arm (and what it holds), played once.
    pub const ATTACK: usize = 3;
    /// Struck: a flinch and back to standing, played once.
    pub const HIT: usize = 4;
    /// Down: the knees go and it falls (a Humanoid on its back, a
    /// Quadruped on its side), played once; it ends lying still.
    pub const FALL: usize = 5;
    /// Talking (a Humanoid's): the hands open and turn with the words,
    /// the head nods, the weight shifts. A loop.
    pub const TALK: usize = 6;
    /// Turning on the spot (a Humanoid's): small steps in place, a loop;
    /// play it while the facing turns and the body doesn't move.
    pub const TURN: usize = 7;
    /// A fidget to break a long idle (a Humanoid's): the weight onto one
    /// leg, a look back over the shoulder, a roll of the shoulders, played
    /// once.
    pub const LOOK: usize = 8;
}

impl Humanoid {
    /// A goblin: short, stocky, big-headed, long-eared, green, with a club.
    pub fn goblin() -> Self {
        Self {
            height: 1.0,
            skin: Vec3::new(0.38, 0.58, 0.25),
            hair: None,
            hood: None,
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
            hood: None,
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

/// Steps on the spot (turning): the feet lift and set down, hardly
/// apart.
const STEP: Gait = Gait {
    cycle: 0.8,
    stance: 0.6,
    swing: 0.03,
    knee: 0.8,
    stance_knee: 0.05,
    arms: 0.4,
    elbow: 0.25,
    lean: 0.0,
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
    /// The rigged figure with its clips: "Idle", "Walk", "Run", "Attack",
    /// "Hit", "Fall", "Talk", "Turn", "Look" (see [`clips`]).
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
            // Falling to the nape at the back.
            let mut fall = Mesh::sphere(0.05 * h * hs, 12, 10);
            fall.transform(
                Mat4::from_translation(head_at(0.905, -0.038)) * Mat4::from_scale(Vec3::new(1.12, 1.25, 0.72)),
            );
            rig.part_rigid("hair", paint(fall, color), cloth, head);
        }
        if let Some(color) = self.hood {
            let robe = Material { double_sided: true, ..cloth };
            // The hood: a shell set back over the head (the face shows in
            // front), peaked at the back of the crown.
            let mut hood = Mesh::sphere(0.075 * h * hs, 16, 12);
            hood.transform(Mat4::from_translation(head_at(0.945, -0.02)) * Mat4::from_scale(Vec3::new(1.0, 1.1, 1.05)));
            rig.part_rigid("hood", paint(hood, color), robe, head);
            let mut peak =
                Mesh::lathe(&[Vec2::new(0.0, 0.0), Vec2::new(0.045 * h * hs, 0.0), Vec2::new(0.0, 0.07 * h * hs)], 10);
            peak.transform(
                Mat4::from_translation(head_at(0.985, -0.045))
                    * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, Vec3::new(0.0, 0.55, -1.0).normalize())),
            );
            rig.part_rigid("hood", paint(peak, color), robe, head);
            // The mantle: a short cape from the neck over the shoulders.
            let mut mantle = Mesh::lathe(
                &[
                    Vec2::new(0.05, 0.875),
                    Vec2::new(0.085, 0.845),
                    Vec2::new(0.125, 0.81),
                    Vec2::new(0.148, 0.77),
                    Vec2::new(0.155, 0.72),
                ]
                .map(|v| v * h),
                24,
            );
            mantle.transform(Mat4::from_scale(Vec3::new(g, 1.0, 0.72 * g)));
            rig.part("mantle", paint(mantle, color), robe, &[chest, neck], 0.05 * h);
        }
        // The face, small but all there (it is a few letters across even
        // close up, so each feature is a shape of its own that takes its
        // own light): glossy eyes, whites and dark irises, brows, a nose,
        // lips, and ears unless pointed ones are asked for.
        let glossy = Material { specular: 0.9, shininess: 50.0, ..cloth };
        let face = |x: f32, y: f32, z: f32| head_at(y, 0.0) + Vec3::new(x, 0.0, z) * h * hs;
        let blob = |r: f32, at: Vec3, scale: Vec3, color: Vec3| {
            let mut m = Mesh::sphere(r * h * hs, 10, 8);
            m.transform(Mat4::from_translation(at) * Mat4::from_scale(scale));
            paint(m, color)
        };
        let shade = self.skin * 0.55;
        let brow = self.hair.map_or(shade, |c| c * 0.8);
        for s in [1.0, -1.0] {
            let white =
                blob(0.0125, face(0.022 * s, 0.945, 0.051), Vec3::new(1.0, 0.8, 0.7), Vec3::new(0.9, 0.88, 0.84));
            rig.part_rigid("eye", white, glossy, head);
            rig.part_rigid("eye", blob(0.0075, face(0.022 * s, 0.945, 0.0595), Vec3::ONE, self.eyes), glossy, head);
            let b = limb(face(0.011 * s, 0.962, 0.06), face(0.034 * s, 0.965, 0.052), &[0.0045, 0.004], h * hs);
            rig.part_rigid("brow", paint(b, brow), cloth, head);
            if self.ears <= 0.0 {
                let ear = blob(0.017, face(0.058 * s, 0.937, -0.004), Vec3::new(0.38, 1.0, 0.7), self.skin * 0.92);
                rig.part_rigid("ear", ear, cloth, head);
            }
        }
        let nose = limb(face(0.0, 0.948, 0.062), face(0.0, 0.92, 0.074), &[0.006, 0.009, 0.01], h * hs);
        rig.part_rigid("nose", paint(nose, self.skin * 0.97), cloth, head);
        let lips = blob(0.012, face(0.0, 0.902, 0.061), Vec3::new(1.5, 0.38, 0.6), shade * 1.15);
        rig.part_rigid("mouth", lips, cloth, head);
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
            // The shoulder: rounds the arm into the chest (no gap between
            // them).
            let mut shoulder = Mesh::sphere(0.045 * h * g, 12, 10);
            shoulder.transform(
                Mat4::from_translation(p(0.112 * s, 0.792, 0.0)) * Mat4::from_scale(Vec3::new(1.0, 0.8, 0.8)),
            );
            rig.part("arm", paint(shoulder, self.shirt), cloth, &[chest, k.upper_arm[side]], 0.04 * h);
            // A hand: the palm, the fingers together (curled a little
            // in), and a thumb off the front.
            let mut palm = Mesh::sphere(0.022 * h, 10, 8);
            palm.transform(
                Mat4::from_translation(p(0.163 * s, 0.432, 0.0)) * Mat4::from_scale(Vec3::new(0.6, 1.0, 1.1)),
            );
            rig.part_rigid("hand", paint(palm, self.skin), cloth, k.hand[side]);
            let mut fingers = limb(p(0.164 * s, 0.418, 0.002), p(0.16 * s, 0.384, 0.01), &[0.017, 0.014, 0.011], h);
            let c = p(0.162 * s, 0.4, 0.006);
            fingers.transform(
                Mat4::from_translation(c) * Mat4::from_scale(Vec3::new(0.5, 1.0, 1.0)) * Mat4::from_translation(-c),
            );
            rig.part_rigid("hand", paint(fingers, self.skin), cloth, k.hand[side]);
            let thumb = limb(p(0.158 * s, 0.433, 0.014), p(0.153 * s, 0.408, 0.03), &[0.0085, 0.0065], h);
            rig.part_rigid("hand", paint(thumb, self.skin), cloth, k.hand[side]);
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
            // Closed in to the waist at the top (no open rim showing).
            profile.push(Vec2::new(0.07, top + 0.015) * h);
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
            Some(Held::Staff(wood)) => {
                let up = fist + p(0.0, 0.62, 0.03);
                let staff = limb(fist + p(0.0, -0.4, 0.03), up, &[0.011, 0.012, 0.013, 0.015], h);
                rig.part_rigid("staff", paint(staff, wood), cloth, k.hand[1]);
                // A gnarled knob at the top.
                let mut knob = Mesh::sphere(0.024 * h, 10, 8);
                knob.transform(Mat4::from_translation(up) * Mat4::from_scale(Vec3::new(1.0, 1.2, 0.9)));
                rig.part_rigid("staff", paint(knob, wood), cloth, k.hand[1]);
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
        let hit = model.clip("Hit", HIT_TIME, 40.0, |t, pose| hit(pose, &k, t / HIT_TIME, h));
        let fall = model.clip("Fall", FALL_TIME, 40.0, |t, pose| fall(pose, &k, t / FALL_TIME, h));
        // Something held in the right hand: the left one talks.
        let lead = if self.held.is_some() { 0 } else { 1 };
        let talk = model.clip("Talk", 3.2, 30.0, |t, pose| talk(pose, &k, t / 3.2, lead));
        let turn = model.clip("Turn", STEP.cycle, 30.0, |t, pose| gait(pose, &model, &k, &STEP, t / STEP.cycle, h));
        let look = model.clip("Look", 3.0, 30.0, |t, pose| look(pose, &k, t / 3.0, h));
        model.animations = vec![idle, walk, run, attack, hit, fall, talk, turn, look];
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

/// How long a flinch and a fall take (s).
pub(crate) const HIT_TIME: f32 = 0.4;
pub(crate) const FALL_TIME: f32 = 1.2;

pub(crate) fn ease(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

/// A blow's shape over a flinch: snapped in fast, eased back out.
pub(crate) fn flinch(u: f32) -> f32 {
    if u < 0.18 { ease(u / 0.18) } else { 1.0 - ease((u - 0.18) / 0.82) }
}

/// Talking: the idle's breathing and weight shift, the right hand up and
/// open, turning out and back with the phrases, the left joining it now and
/// then; the head nods on the stresses and tilts.
fn talk(pose: &mut Pose, k: &Skeleton, u: f32, lead: usize) {
    idle(pose, k, u);
    let w = u * TAU;
    let (a, b) = (lead, 1 - lead);
    // Mirrored for a left-handed talker.
    let m = if lead == 1 { 1.0 } else { -1.0 };
    // Phrases: the hand rises and falls twice a loop, with a beat inside.
    let phrase = 0.5 - 0.5 * (2.0 * w).cos();
    let beat = (6.0 * w).sin();
    pose.rotate(k.upper_arm[a].0, x(-0.35 * phrase - 0.05) * Quat::from_rotation_z(-0.12 * m * phrase));
    pose.rotate(k.forearm[a].0, x(-0.9 * phrase - 0.1 * beat * phrase));
    pose.rotate(k.hand[a].0, Quat::from_rotation_y(0.6 * m * phrase * (0.5 + 0.5 * beat)) * x(0.2 * phrase));
    // The other hand comes in on the second phrase (if it is free).
    if b == 0 {
        let second = (0.5 - 0.5 * (w + 0.6).cos()) * phrase;
        pose.rotate(k.upper_arm[b].0, x(-0.25 * second) * Quat::from_rotation_z(0.1 * m * second));
        pose.rotate(k.forearm[b].0, x(-0.7 * second));
        pose.rotate(k.hand[b].0, Quat::from_rotation_y(-0.5 * m * second));
    }
    pose.rotate(k.chest.0, Quat::from_rotation_y(-0.08 * m * phrase));
    pose.rotate(k.head.0, x(0.07 * beat * phrase) * Quat::from_rotation_z(0.06 * (w + 1.0).sin()));
}

/// A fidget: the weight goes onto the left leg, the head turns to look
/// back over the right shoulder, the shoulders roll, and all comes back
/// (it starts and ends at the rest pose, to fade from and to the idle).
fn look(pose: &mut Pose, k: &Skeleton, u: f32, h: f32) {
    let on = ease(u / 0.25) * (1.0 - ease((u - 0.75) / 0.25));
    let turn = ease((u - 0.15) / 0.25) * (1.0 - ease((u - 0.6) / 0.25));
    let roll = ((u - 0.45) / 0.2).clamp(0.0, 1.0);
    let roll = (roll * PI).sin();
    pose.translate(k.hips.0, Vec3::new(0.025 * h * on, -0.006 * h * on, 0.0));
    pose.rotate(k.hips.0, Quat::from_rotation_z(-0.05 * on));
    pose.rotate(k.spine.0, Quat::from_rotation_z(0.06 * on) * Quat::from_rotation_y(-0.15 * turn));
    pose.rotate(k.chest.0, Quat::from_rotation_y(-0.2 * turn) * x(-0.06 * roll));
    pose.rotate(k.neck.0, Quat::from_rotation_y(-0.3 * turn));
    pose.rotate(k.head.0, Quat::from_rotation_y(-0.55 * turn) * x(0.08 * turn));
    // The free (right) knee bends a little.
    pose.rotate(k.thigh[1].0, x(-0.1 * on));
    pose.rotate(k.shin[1].0, x(0.2 * on));
    pose.rotate(k.foot[1].0, x(-0.1 * on));
    for side in 0..2 {
        let s = if side == 0 { 1.0 } else { -1.0 };
        pose.rotate(k.upper_arm[side].0, Quat::from_rotation_z(0.04 * s) * x(0.15 * roll - 0.04));
        pose.rotate(k.forearm[side].0, x(-0.2));
    }
}

/// How far the hips sink (in heights) with the thighs `thigh` forward and
/// the knees bent `knee`, so the feet stay on the ground (thigh 0.235,
/// shin 0.24 heights long).
fn crouch_drop(thigh: f32, knee: f32) -> f32 {
    0.235 * (1.0 - thigh.cos()) + 0.24 * (1.0 - (thigh - knee).cos())
}

/// Struck: the head and chest snap back, the hips give a little, the arms
/// come up, then it gathers itself.
fn hit(pose: &mut Pose, k: &Skeleton, u: f32, h: f32) {
    let e = flinch(u);
    pose.translate(k.hips.0, Vec3::new(0.0, -crouch_drop(0.15 * e, 0.28 * e) * h, -0.04 * h * e));
    pose.rotate(k.spine.0, x(-0.22 * e));
    pose.rotate(k.chest.0, x(-0.18 * e));
    pose.rotate(k.head.0, x(-0.35 * e));
    for side in 0..2 {
        let s = if side == 0 { 1.0 } else { -1.0 };
        pose.rotate(k.upper_arm[side].0, x(-0.55 * e) * Quat::from_rotation_z(0.25 * s * e));
        pose.rotate(k.forearm[side].0, x(-0.6 * e));
        // (Forward is negative for a leg: the knees bend forward.)
        pose.rotate(k.thigh[side].0, x(-0.15 * e));
        pose.rotate(k.shin[side].0, x(0.28 * e));
        pose.rotate(k.foot[side].0, x(-0.13 * e)); // (kept level)
    }
}

/// Down: the knees buckle, it tips over backward (gathering speed as it
/// goes, the arms flung up), lands on its back with a small bounce and
/// lies still.
fn fall(pose: &mut Pose, k: &Skeleton, u: f32, h: f32) {
    let buckle = ease(u / 0.3);
    // Falling: accelerating, as under gravity.
    let v = ((u - 0.22) / 0.5).clamp(0.0, 1.0);
    let tip = v * v;
    let landed = ((u - 0.72) / 0.28).clamp(0.0, 1.0);
    let bounce = (landed * PI).sin() * (1.0 - landed) * 0.12;
    // The knees give, then straighten some as it goes over.
    let knee = buckle * (1.0 - 0.6 * tip);
    pose.rotate(k.root.0, x(-PI / 2.0 * tip + bounce));
    // Lying on its back, not in the ground.
    pose.translate(k.root.0, Vec3::new(0.0, 0.085 * h * tip, 0.0));
    pose.translate(k.hips.0, Vec3::new(0.0, -crouch_drop(0.55 * knee, 1.0 * knee) * h, 0.0));
    pose.rotate(k.spine.0, x(0.12 * buckle * (1.0 - tip)));
    pose.rotate(k.head.0, x(0.25 * buckle - 0.45 * tip + 0.3 * landed));
    for side in 0..2 {
        let s = if side == 0 { 1.0 } else { -1.0 };
        pose.rotate(k.thigh[side].0, x(-0.55 * knee) * Quat::from_rotation_z(0.08 * s * tip));
        pose.rotate(k.shin[side].0, x(1.0 * knee));
        pose.rotate(k.foot[side].0, x(-0.45 * knee)); // (kept level)
        // The arms fly up as it goes, then fall out to the sides.
        pose.rotate(
            k.upper_arm[side].0,
            x(-1.3 * tip * (1.0 - landed) - 0.2 * landed) * Quat::from_rotation_z(s * (0.2 * tip + 0.5 * landed)),
        );
        pose.rotate(k.forearm[side].0, x(-0.5 * tip));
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
        assert_eq!(names, ["Idle", "Walk", "Run", "Attack", "Hit", "Fall", "Talk", "Turn", "Look"]);
    }

    /// Talking moves the hands and loops; turning steps in place (feet
    /// on the ground, going nowhere); the fidget starts and ends at rest.
    #[test]
    fn talks_turns_and_fidgets() {
        let m = Humanoid::default().build();
        let hand = |clip: &str, t: f32| {
            let a = m.animation(clip).unwrap();
            a.pose(&m, t).world(&m)[m.node("hand.r").unwrap()].w_axis.truncate()
        };
        let talk = m.animation("Talk").unwrap().duration;
        let rise = hand("Talk", talk * 0.25).y - hand("Idle", 0.0).y;
        assert!(rise > 0.08, "the hand comes up as it talks: {rise}");
        let (a, b) = (bent(&m, "Talk", 0.0), bent(&m, "Talk", talk - 1e-4));
        let gap = a.vertices.iter().zip(&b.vertices).map(|(p, q)| p.pos.distance(q.pos)).fold(0.0, f32::max);
        assert!(gap < 0.01, "talk loops: {gap}");
        let (step, walk) = (m.stride(clips::TURN).speed, m.stride(clips::WALK).speed);
        assert!(step < 0.3 * walk, "turning goes nowhere: {step} vs {walk}");
        let turn = m.animation("Turn").unwrap().duration;
        for i in 0..12 {
            let low = bent(&m, "Turn", turn * i as f32 / 12.0).bounds().0.y;
            assert!(low.abs() < 0.03, "a foot down: {low}");
        }
        let look = m.animation("Look").unwrap().duration;
        let rest = bent(&m, "Idle", 0.0);
        for t in [0.0, look - 1e-3] {
            let p = bent(&m, "Look", t);
            let gap = rest.vertices.iter().zip(&p.vertices).map(|(a, b)| a.pos.distance(b.pos)).fold(0.0, f32::max);
            assert!(gap < 0.03, "the fidget starts and ends near the idle: {gap} at {t}");
        }
        let head = |t: f32| m.animation("Look").unwrap().pose(&m, t).world(&m)[m.node("head").unwrap()];
        let back = head(look * 0.45).transform_vector3(Vec3::Z);
        assert!(back.x < -0.4, "it looks over its shoulder: {back}");
    }

    /// Struck, it flinches back and comes back to standing; down, it ends
    /// on its back on the ground (not in it), head behind its feet.
    #[test]
    fn it_flinches_and_falls() {
        let f = Humanoid::default();
        let m = f.build();
        // (At its very end a clip would wrap to its start: just before.)
        let end = |t: f32, d: f32| t.min(d - 1e-3);
        let head = |clip: &str, t: f32| {
            let a = m.animation(clip).unwrap();
            let pose = a.pose(&m, end(t, a.duration));
            pose.world(&m)[m.node("head").unwrap()].w_axis.truncate()
        };
        let rest = head("Idle", 0.0);
        let snap = head("Hit", HIT_TIME * 0.18);
        assert!(snap.z < rest.z - 0.03, "the head snaps back: {snap} from {rest}");
        let back = head("Hit", HIT_TIME);
        assert!(back.distance(head("Hit", 0.0)) < 0.01, "and comes back: {back}");
        let down = bent(&m, "Fall", end(FALL_TIME, FALL_TIME));
        let (lo, hi) = down.bounds();
        assert!(lo.y > -0.04, "on the ground, not in it: {lo}");
        assert!(hi.y < 0.4 * f.height, "lying down: top at {}", hi.y);
        let h = head("Fall", FALL_TIME);
        assert!(h.z < -0.6 * f.height && h.y < 0.3, "on its back, head behind: {h}");
        // Going down, never through the ground.
        for i in 0..24 {
            let t = FALL_TIME * i as f32 / 24.0;
            let low = bent(&m, "Fall", t).bounds().0.y;
            assert!(low > -0.05, "at {t:.2}s the lowest point is {low:.3}");
        }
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
