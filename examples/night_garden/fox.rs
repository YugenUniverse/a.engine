//! The fox that follows the figure about, and the bone helpers the wolf
//! (grown from the fox's body) shares.

use super::*;

/// The fox's body and how it moves: the model, its clips (Survey, Walk,
/// Bones of the fox model (the Khronos sample Fox) its sitting moves.
pub(crate) struct FoxBones {
    pub(crate) root: usize,
    pub(crate) hip: usize,
    pub(crate) neck: usize,
    pub(crate) head: usize,
    /// Front legs: upper arm, forearm, paw (left, right).
    pub(crate) arms: [[usize; 3]; 2],
    /// Hind legs: thigh, shin, hock, toes (left, right).
    pub(crate) legs: [[usize; 4]; 2],
    pub(crate) tail: [usize; 3],
}

impl FoxBones {
    pub(crate) fn find(model: &Model) -> Option<Self> {
        let n = |name: &str| model.nodes.iter().position(|x| x.name == name);
        Some(Self {
            root: n("b_Root_00")?,
            hip: n("b_Hip_01")?,
            neck: n("b_Neck_04")?,
            head: n("b_Head_05")?,
            arms: [
                [n("b_LeftUpperArm_09")?, n("b_LeftForeArm_010")?, n("b_LeftHand_011")?],
                [n("b_RightUpperArm_06")?, n("b_RightForeArm_07")?, n("b_RightHand_08")?],
            ],
            legs: [
                [n("b_LeftLeg01_015")?, n("b_LeftLeg02_016")?, n("b_LeftFoot01_017")?, n("b_LeftFoot02_018")?],
                [n("b_RightLeg01_019")?, n("b_RightLeg02_020")?, n("b_RightFoot01_021")?, n("b_RightFoot02_022")?],
            ],
            tail: [n("b_Tail01_012")?, n("b_Tail02_013")?, n("b_Tail03_014")?],
        })
    }
}

/// Model-space transforms of a pose.
pub(crate) fn pose_world(model: &Model, pose: &Pose) -> Vec<Mat4> {
    model.world_from_local(&pose.locals.iter().map(|t| t.matrix()).collect::<Vec<_>>())
}

pub(crate) fn turn_bone(model: &Model, pose: &mut Pose, i: usize, q: Quat) {
    let world = pose_world(model, pose);
    let parent = model.nodes[i].parent.map_or(Quat::IDENTITY, |p| world[p].to_scale_rotation_translation().1);
    let l = &mut pose.locals[i];
    l.rotation = (parent.inverse() * q * parent * l.rotation).normalize();
}

/// Point bone `i` (its +x runs along it, in this model) toward `dir` in
/// model space, by `k` (0 = as it is, 1 = all the way).
pub(crate) fn aim_bone(model: &Model, pose: &mut Pose, i: usize, dir: Vec3, k: f32) {
    let along = pose_world(model, pose)[i].transform_vector3(Vec3::X).normalize_or_zero();
    let q = Quat::IDENTITY.slerp(Quat::from_rotation_arc(along, dir.normalize()), k);
    turn_bone(model, pose, i, q);
}

/// The fox sitting, by `k` (0 = the pose as it is, 1 = sat): its body
/// tipped back at the hips, which come down to the ground, front legs
/// straight under the chest, hind legs folded beside it (thigh forward,
/// shin back, the hock flat on the ground), the head kept level (it still
/// looks about), the tail laid round its feet. The body is lowered until
/// the lowest paw is on the ground where it stood.
pub(crate) fn fox_sit(model: &Model, b: &FoxBones, pose: &mut Pose, k: f32) {
    if k <= 0.0 {
        return;
    }
    let paws = |pose: &Pose| {
        let w = pose_world(model, pose);
        let y = |i: usize| w[i].transform_point3(Vec3::ZERO).y;
        b.arms.iter().map(|a| y(a[2])).chain(b.legs.iter().map(|l| y(l[3]))).fold(f32::INFINITY, f32::min)
    };
    let ground = paws(pose);
    // (Model space: +z ahead, +y up; a turn about -x lifts the front.)
    turn_bone(model, pose, b.hip, Quat::from_rotation_x(-0.75 * k));
    for (side, a) in b.arms.iter().enumerate() {
        let out = if side == 0 { 0.03 } else { -0.03 };
        aim_bone(model, pose, a[0], Vec3::new(out, -1.0, 0.06), k);
        aim_bone(model, pose, a[1], Vec3::new(0.0, -1.0, 0.02), k);
        aim_bone(model, pose, a[2], Vec3::new(0.0, -0.45, 0.9), k);
    }
    for (side, l) in b.legs.iter().enumerate() {
        let out = if side == 0 { 0.25 } else { -0.25 };
        aim_bone(model, pose, l[0], Vec3::new(out, -0.35, 0.94), k);
        aim_bone(model, pose, l[1], Vec3::new(out * 0.5, -0.6, -0.8), k);
        aim_bone(model, pose, l[2], Vec3::new(0.0, -0.1, 1.0), k);
        aim_bone(model, pose, l[3], Vec3::new(0.0, -0.05, 1.0), k);
    }
    turn_bone(model, pose, b.neck, Quat::from_rotation_x(0.45 * k));
    turn_bone(model, pose, b.head, Quat::from_rotation_x(0.3 * k));
    aim_bone(model, pose, b.tail[0], Vec3::new(0.15, -0.35, -0.92), k);
    aim_bone(model, pose, b.tail[1], Vec3::new(0.6, -0.15, -0.78), k);
    aim_bone(model, pose, b.tail[2], Vec3::new(0.95, -0.05, -0.2), k);
    // Down onto the paws (the root's parent is the model's own space).
    let drop = paws(pose) - ground;
    pose.locals[b.root].translation.y -= drop;
}

/// Run: index and the ground speed each keeps its feet planted at), the
/// player fading between them, and where it faces.
pub(crate) struct Fox {
    pub(crate) entity: Entity,
    pub(crate) model: Model,
    pub(crate) player: Player,
    pub(crate) facing: Vec3,
    /// Raises the model so its paws are on the ground (m).
    pub(crate) lift: f32,
    pub(crate) idle: usize,
    pub(crate) walk: (usize, f32),
    pub(crate) run: (usize, f32),
    /// What it is doing, and what it weighs to choose.
    pub(crate) mind: Fsm<FoxDo>,
    pub(crate) choices: Utility<FoxView, FoxDo>,
    /// Where it sniffs about next (picked near the figure).
    pub(crate) sniff: Vec3,
    pub(crate) sniff_t: f32,
    /// Where its eyes look, and the time it has been looking about.
    pub(crate) look: Vec3,
    pub(crate) glance: f32,
    /// How long the figure has stood still (s).
    pub(crate) still: f32,
    pub(crate) rng: Rng,
    /// How far it has sat down (0 standing, 1 sat), and for how long it
    /// has been resting (it sits after a moment).
    pub(crate) sit: f32,
    pub(crate) resting: f32,
    pub(crate) bones: Option<FoxBones>,
}

/// What the fox can be doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FoxDo {
    /// After the figure, seen walking off.
    Follow,
    /// To where it last saw or heard the figure.
    Search,
    /// About near the figure standing still, nose down.
    Sniff,
    /// Beside the figure, looking about.
    Rest,
    /// Back to its place by the fire (it knows of no one).
    Home,
}

impl FoxDo {
    pub(crate) fn name(self) -> &'static str {
        match self {
            FoxDo::Follow => "following",
            FoxDo::Search => "searching",
            FoxDo::Sniff => "sniffing about",
            FoxDo::Rest => "resting",
            FoxDo::Home => "going home",
        }
    }
}

/// What the fox goes by when it chooses.
pub(crate) struct FoxView {
    /// The figure in sight now; known at all (seen or heard lately).
    pub(crate) seen: bool,
    pub(crate) known: bool,
    /// Distance to where the figure is (or was last noticed).
    pub(crate) dist: f32,
    /// How long the figure has stood still (s).
    pub(crate) still: f32,
    /// Distance to its place by the fire.
    pub(crate) from_home: f32,
    /// The figure is talking (with Wren): the fox sits by, it doesn't
    /// wander about underfoot.
    pub(crate) talking: bool,
}

impl Fox {
    /// What it weighs: each choice scores by multiplying its
    /// considerations (see `ae_ai::Utility`).
    pub(crate) fn choices() -> Utility<FoxView, FoxDo> {
        let seen = |v: &FoxView| v.seen as u8 as f32;
        Utility::new()
            .option(
                FoxDo::Follow,
                1.0,
                [
                    consider(seen),
                    // Far, or the figure on the move.
                    consider(|v: &FoxView| {
                        Curve::smooth(1.6, 3.2).eval(v.dist).max(Curve::below(0.3).eval(v.still) * 0.5)
                    }),
                ],
            )
            .option(
                FoxDo::Search,
                0.9,
                [
                    consider(|v: &FoxView| (v.known && !v.seen) as u8 as f32),
                    consider(|v: &FoxView| Curve::linear(0.4, 1.2).eval(v.dist)),
                ],
            )
            .option(
                FoxDo::Sniff,
                0.7,
                [
                    consider(seen),
                    consider(|v: &FoxView| (!v.talking) as u8 as f32),
                    consider(|v: &FoxView| Curve::below(4.0).eval(v.dist)),
                    consider(|v: &FoxView| Curve::smooth(1.5, 4.0).eval(v.still)),
                ],
            )
            // (Only by a figure standing still: beside one walking on it
            // follows, or it would stop and go.)
            .option(
                FoxDo::Rest,
                0.4,
                [
                    consider(seen),
                    consider(|v: &FoxView| Curve::below(3.0).eval(v.dist)),
                    consider(|v: &FoxView| Curve::smooth(0.3, 0.6).eval(v.still)),
                ],
            )
            .option(FoxDo::Home, 0.2, [consider(|v: &FoxView| (!v.known) as u8 as f32)])
    }

    pub(crate) fn doing(&self) -> FoxDo {
        self.mind.state()
    }

    /// Choose what to do from what it knows of the figure (`known`), and
    /// where to go about it, at what speed.
    pub(crate) fn think(
        &mut self,
        known: Option<aengine::ai::Sighting>,
        at: Vec3,
        figure: &Figure,
        home: Vec3,
        talking: bool,
        dt: f32,
    ) -> (Option<Vec3>, f32) {
        self.still = if figure.speed < 0.1 { self.still + dt } else { 0.0 };
        let target = known.map(|k| k.at);
        let view = FoxView {
            seen: known.is_some_and(|k| k.seen),
            known: known.is_some(),
            dist: target.map_or(f32::INFINITY, |t| t.distance(at)),
            still: self.still,
            from_home: home.distance(at),
            talking,
        };
        let pick = *self.choices.choose(&view).unwrap_or(&FoxDo::Rest);
        self.mind.go(pick);
        let (walk, run) = (self.walk.1, self.run.1);
        // Faster than the figure's walk to keep up; its own run far behind.
        let keep_up = if view.dist > FOX_RUN { run } else { (WALK_SPEED * 1.1).max(walk) };
        let out = match pick {
            FoxDo::Follow => (target.map(|t| t - figure.facing * 0.9), keep_up),
            FoxDo::Search => (target, keep_up),
            FoxDo::Sniff => {
                // A new spot near the figure every few seconds.
                self.sniff_t -= dt;
                if self.mind.entered() || self.sniff_t <= 0.0 || self.sniff.distance(at) < 0.3 {
                    let a = self.rng.range_f32(0.0, TAU);
                    let d = self.rng.range_f32(1.0, 2.5);
                    let t = target.unwrap_or(at);
                    self.sniff = t + Vec3::new(a.cos() * d, 0.0, a.sin() * d);
                    self.sniff_t = 3.5;
                }
                (Some(self.sniff), walk * 0.8)
            }
            FoxDo::Rest => (None, walk),
            FoxDo::Home => ((view.from_home > 0.4).then_some(home), walk),
        };
        // Standing, it looks about (as its Survey clip does); going, ahead.
        self.look = if out.0.is_none() || (pick == FoxDo::Home && view.from_home <= 0.4) {
            self.glance += dt;
            let a = (self.glance * 0.9).sin() * 1.6;
            let (s, c) = a.sin_cos();
            Vec3::new(self.facing.x * c - self.facing.z * s, 0.0, self.facing.x * s + self.facing.z * c)
        } else {
            self.facing
        };
        self.resting = if pick == FoxDo::Rest { self.resting + dt } else { 0.0 };
        self.mind.tick(dt);
        // Sat, it gets up before it goes anywhere.
        if self.sit > 0.2 && out.0.is_some() {
            return (None, out.1);
        }
        out
    }

    /// The pose to draw: its clip, and sitting as far as it has sat.
    pub(crate) fn pose(&self) -> Pose {
        let mut pose = self.player.pose(&self.model);
        if let Some(b) = &self.bones {
            let k = self.sit * self.sit * (3.0 - 2.0 * self.sit);
            fox_sit(&self.model, b, &mut pose, k);
        }
        pose
    }

    pub(crate) fn new(entity: Entity) -> Self {
        let mut model =
            Model::load(aengine::asset_path!("models/fox/fox.glb")).expect("the fox model (assets/models/fox)");
        let clip = |name: &str| model.animations.iter().position(|a| a.name == name).unwrap_or(0);
        let (idle, walk, run) = (clip("Survey"), clip("Walk"), clip("Run"));
        let speed = |c: usize, pace: f32| (model.stride(c).speed * FOX_SCALE * pace).max(0.1);
        let (walk_speed, run_speed) = (speed(walk, 1.0), speed(run, FOX_RUN_PACE));
        model.mark_footsteps(walk);
        model.mark_footsteps(run);
        let lift = -model.bounds().0.y * FOX_SCALE;
        let bones = FoxBones::find(&model);
        let mut player = Player::new();
        player.play(&model, 0, idle, Play::default());
        Self {
            entity,
            model,
            player,
            facing: Vec3::new(-0.6, 0.0, -0.8),
            lift,
            idle,
            walk: (walk, walk_speed),
            run: (run, run_speed),
            mind: Fsm::new(FoxDo::Home),
            choices: Self::choices(),
            sniff: Vec3::ZERO,
            sniff_t: 0.0,
            look: Vec3::NEG_Z,
            glance: 0.0,
            still: 0.0,
            rng: Rng::new(17),
            sit: 0.0,
            resting: 0.0,
            bones,
        }
    }

    /// Animate for its velocity over the ground: looking about when still,
    /// walking or running at the pace that matches its speed, turning to
    /// where it goes.
    /// Returns how many paws landed.
    pub(crate) fn update(&mut self, velocity: Vec3, dt: f32) -> usize {
        let v = Vec2::new(velocity.x, velocity.z);
        let speed = v.length();
        let now = self.player.current(0).map(|(c, _)| c);
        let (walk, run) = (self.walk, self.run);
        // (Apart thresholds both ways, so it doesn't flicker between clips.)
        let clip = match now {
            _ if speed < 0.08 => self.idle,
            Some(c) if c == run.0 && speed > (walk.1 + run.1) * 0.4 => run.0,
            _ if speed > (walk.1 + run.1) * 0.5 => run.0,
            _ => walk.0,
        };
        let play = if clip == run.0 {
            Play::default().fade(0.3).speed(FOX_RUN_PACE * (speed / run.1).clamp(0.6, 1.6))
        } else if clip == walk.0 {
            Play::default().fade(0.3).speed((speed / walk.1).clamp(0.4, 2.0))
        } else {
            Play::default().fade(0.5)
        };
        if now != Some(clip) || clip != self.idle {
            self.player.play(&self.model, 0, clip, play);
        }
        // Resting a moment by the figure, it sits down (slowly), and gets
        // up quicker when it's off again.
        let sit = self.doing() == FoxDo::Rest && self.resting > 0.8 && speed < 0.08;
        self.sit = if sit { (self.sit + dt / 0.7).min(1.0) } else { (self.sit - dt / 0.35).max(0.0) };
        if speed > 0.1 {
            let d = Vec3::new(v.x, 0.0, v.y) / speed;
            let k = 1.0 - (-dt * 7.0).exp();
            self.facing = (self.facing + (d - self.facing) * k).normalize_or(d);
        }
        let step = self.player.update(&self.model, dt);
        step.events.iter().filter(|e| e.name == "footstep" && e.weight > 0.5).count()
    }
}
