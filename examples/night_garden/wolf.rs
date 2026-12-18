//! The shade-wolf: a creature of the fog (the fox's sculpted body grown to
//! a wolf's size, coat dark as the night, eyes like coals) that prowls the meadow below the ruin,
//! hunts the figure once it sees or hears it, and fights in a rhythm the
//! player can read: it closes in, crouches (its eyes flare), lunges and
//! bites, stands a moment winded (the opening), backs off and comes again.
//! A blow knocks it back; it comes apart in sparks when it falls.

use std::f32::consts::TAU;

use aengine::ai::Fsm;
use aengine::asset::humanoid::clips;
use aengine::asset::{Animation, Channel, ChannelValues, Interpolation, Model, Play, Player, Pose};
use aengine::prelude::*;
use aengine::raster::glam::{Quat, Vec2, Vec3};

use crate::{FoxBones, aim_bone, pose_world, turn_bone};
use aengine::world::bevy_ecs::entity::Entity;

/// Blows it takes.
pub const WOLF_HP: i32 = 4;
/// Hunting speed: a lope the figure can't outrun but can see coming (m/s).
const HUNT: f32 = 2.6;
/// It crouches to spring from this far off (m).
const SPRING: f32 = 2.0;
/// Its bite reaches this far from its middle (m), in front of it.
pub const BITE: f32 = 1.35;
/// And this far to either side of the line it springs along (m).
const LINE: f32 = 0.45;
/// How long it crouches (the warning), lunges, stands winded (s).
const CROUCH: f32 = 0.55;
const STRIKE: f32 = 0.62;
const WINDED: f32 = 0.9;
const BACK: f32 = 0.8;
const HURT: f32 = 0.4;
/// The lunge: how hard it throws itself forward, and when in the strike
/// (the clip's lunge, played at 0.8x).
const LUNGE: f32 = 9.5;
const LUNGE_AT: f32 = 0.3;
const BITE_AT: f32 = 0.34;
const BITE_UNTIL: f32 = 0.52;
/// How far it wanders from its den while prowling (m).
const ROAM: f32 = 3.5;
/// It falls, then lies this long before coming apart (s).
pub const FADE: f32 = 2.2;

/// The fox's model units to the wolf's metres: about 1.7 m nose to tail
/// and 0.85 m to the ear tips (the fox is drawn at 0.0065).
pub const WOLF_SCALE: f32 = 0.011;
/// Its legs against the fox's (whole legs, so a little thicker too), and
/// its tail.
const LEGS: f32 = 1.15;
const TAIL: f32 = 0.72;

/// The wolf's body: the fox's (assets/models/fox), drawn at
/// [`WOLF_SCALE`], its coat tinted dark at the draw. Its clips in the order
/// `humanoid::clips` names them: the fox's Survey (idle), Walk and Run,
/// then its own, posed on the fox's bones: the lunge and bite, the flinch
/// from a blow, the fall onto its side. Its head bone is named `head`.
pub fn shade_wolf() -> Model {
    let mut m = Model::load(aengine::asset_path!("models/fox/fox.glb")).expect("the fox model (assets/models/fox)");
    let b = FoxBones::find(&m).expect("the fox's bones");
    let clip = |m: &Model, name: &str| m.animations.iter().find(|a| a.name == name).cloned().unwrap_or_default();
    let (idle, walk, run) = (clip(&m, "Survey"), clip(&m, "Walk"), clip(&m, "Run"));
    let attack = bake(&m, "Attack", 0.75, |m, t| {
        // Gathered low (from the crouch), the spring (the run's reach,
        // front up), the snap of the jaws at the top, the landing.
        let mut pose = run.pose(m, (t / 0.75 * 0.55 + 0.25) * run.duration);
        let up = bump(t, 0.12, 0.3, 0.45) - 0.6 * bump(t, 0.0, 0.05, 0.15) - 0.5 * bump(t, 0.4, 0.55, 0.75);
        turn_bone(m, &mut pose, b.hip, Quat::from_rotation_x(-0.35 * up));
        let snap = bump(t, 0.3, 0.36, 0.48);
        turn_bone(m, &mut pose, b.neck, Quat::from_rotation_x(0.5 * snap - 0.25 * up));
        turn_bone(m, &mut pose, b.head, Quat::from_rotation_x(0.35 * snap));
        tail(m, &b, &mut pose, 0.6);
        pose
    });
    let hit = bake(&m, "Hit", 0.45, |m, t| {
        // Head thrown up and back, the front lifted off the blow.
        let mut pose = idle.pose(m, 0.0);
        let k = bump(t, 0.0, 0.08, 0.45);
        turn_bone(m, &mut pose, b.hip, Quat::from_rotation_x(-0.3 * k));
        turn_bone(m, &mut pose, b.neck, Quat::from_rotation_x(-0.6 * k));
        turn_bone(m, &mut pose, b.head, Quat::from_rotation_x(-0.3 * k));
        tail(m, &b, &mut pose, 1.0);
        pose
    });
    let fall = bake(&m, "Fall", 0.9, |m, t| {
        // Over onto its side, legs gone slack, the head down.
        let mut pose = idle.pose(m, 0.0);
        let k = ease((t / 0.7).min(1.0));
        let ground = paws_low(m, &b, &pose);
        turn_bone(m, &mut pose, b.root, Quat::from_rotation_z(1.45 * k));
        for a in &b.arms {
            aim_bone(m, &mut pose, a[0], Vec3::new(-0.9, -0.1, 0.45), 0.6 * k);
        }
        for l in &b.legs {
            aim_bone(m, &mut pose, l[1], Vec3::new(-0.9, 0.0, -0.4), 0.5 * k);
        }
        turn_bone(m, &mut pose, b.neck, Quat::from_rotation_x(0.35 * k));
        tail(m, &b, &mut pose, 1.0);
        // Down onto the ground: its lowest part where the paws stood.
        let low = lowest(m, &pose);
        pose.locals[b.root].translation.y -= (low - ground) * k.max(0.0);
        pose
    });
    m.animations = vec![idle, walk, run, attack, hit, fall];
    // A wolf, not a fox: longer legs, a shorter, leaner brush. Then up so
    // its paws stand where the fox's did.
    let ground = paws_low(&m, &b, &m.animations[0].pose(&m, 0.0));
    for i in [b.arms[0][0], b.arms[1][0], b.legs[0][0], b.legs[1][0]] {
        m.nodes[i].transform.scale *= LEGS;
    }
    m.nodes[b.tail[0]].transform.scale *= TAIL;
    let lifted = paws_low(&m, &b, &m.animations[0].pose(&m, 0.0));
    if let Some(top) = m.nodes.iter().position(|n| n.name == "_rootJoint") {
        m.nodes[top].transform.translation.y += ground - lifted;
    }
    let head = b.head;
    m.nodes[head].name = "head".into();
    // (Its paws land on the walk and run: heard.)
    m.mark_footsteps(clips::WALK);
    m.mark_footsteps(clips::RUN);
    m
}

/// The wolf crouching to spring, by `k` (0..1): chest and head low, the
/// front legs folded under it, the tail down. Drawn on top of its clip.
pub fn crouch_pose(model: &Model, pose: &mut Pose, k: f32) {
    let Some(b) = FoxBones::find(model) else { return };
    if k <= 0.0 {
        return;
    }
    let ground = paws_low(model, &b, pose);
    turn_bone(model, pose, b.hip, Quat::from_rotation_x(0.22 * k));
    for a in &b.arms {
        aim_bone(model, pose, a[0], Vec3::new(0.0, -0.55, 0.85), 0.7 * k);
        aim_bone(model, pose, a[1], Vec3::new(0.0, -0.95, -0.3), 0.7 * k);
    }
    for l in &b.legs {
        aim_bone(model, pose, l[1], Vec3::new(0.0, -0.75, -0.65), 0.5 * k);
    }
    turn_bone(model, pose, b.neck, Quat::from_rotation_x(0.35 * k));
    turn_bone(model, pose, b.head, Quat::from_rotation_x(-0.25 * k));
    tail(model, &b, pose, k);
    let drop = paws_low(model, &b, pose) - ground;
    pose.locals[b.root].translation.y -= drop;
}

/// Where its eyes are on its head (the head bone's own space): just above
/// and behind the middle of the muzzle, either side. Read from the skin:
/// the part of the mesh the head bone carries.
pub fn eye_spots(model: &Model) -> [Vec3; 2] {
    let fallback = [Vec3::new(0.0, 8.0, -6.0), Vec3::new(0.0, 8.0, 6.0)];
    let Some(node) = model.nodes.iter().find(|n| n.skin.is_some() && n.mesh.is_some()) else { return fallback };
    let skin = &model.skins[node.skin.unwrap()];
    let Some(head) = model.node("head") else { return fallback };
    let Some(j) = skin.joints.iter().position(|&n| n == head) else { return fallback };
    let bind = skin.inverse_bind[j];
    let mut pts = Vec::new();
    for p in &model.meshes[node.mesh.unwrap()].primitives {
        let Some(w) = &p.skin else { continue };
        for (v, w) in p.mesh.vertices.iter().zip(w) {
            let k: f32 = (0..4).filter(|&i| w.joints[i] as usize == j).map(|i| w.weights[i]).sum();
            if k > 0.8 {
                pts.push(v.pos);
            }
        }
    }
    if pts.is_empty() {
        return fallback;
    }
    // (Bind space: +z ahead, +y up, as the model faces.)
    let (lo, hi) = pts.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), p| (a.min(*p), b.max(*p)));
    let (mid, size) = ((lo + hi) * 0.5, hi - lo);
    // Aim at the eye's place, then take the nearest point of the skin
    // there, a little out from it (so the glow sits on the face).
    let eye = |side: f32| {
        let aim = Vec3::new(mid.x + side * size.x * 0.3, lo.y + size.y * 0.62, hi.z - size.z * 0.36);
        let on = pts.iter().copied().min_by(|a, b| a.distance(aim).total_cmp(&b.distance(aim))).unwrap_or(aim);
        let out = Vec3::new(side * 0.6, 0.3, 0.75).normalize() * size.x * 0.06;
        bind.transform_point3(on + out)
    };
    [eye(-1.0), eye(1.0)]
}

/// The tail let down and back by `k`.
fn tail(model: &Model, b: &FoxBones, pose: &mut Pose, k: f32) {
    aim_bone(model, pose, b.tail[0], Vec3::new(0.0, -0.55, -0.83), 0.6 * k);
    aim_bone(model, pose, b.tail[1], Vec3::new(0.0, -0.75, -0.66), 0.5 * k);
}

/// The lowest paw's height (model space).
fn paws_low(model: &Model, b: &FoxBones, pose: &Pose) -> f32 {
    let w = pose_world(model, pose);
    let y = |i: usize| w[i].transform_point3(Vec3::ZERO).y;
    b.arms.iter().map(|a| y(a[2])).chain(b.legs.iter().map(|l| y(l[3]))).fold(f32::INFINITY, f32::min)
}

/// The lowest point of the skinned body (model space).
fn lowest(model: &Model, pose: &Pose) -> f32 {
    let Some(node) = model.nodes.iter().find(|n| n.skin.is_some() && n.mesh.is_some()) else { return 0.0 };
    let joints = pose.skin_matrices(model, node.skin.unwrap());
    let mut low = f32::MAX;
    for p in &model.meshes[node.mesh.unwrap()].primitives {
        low = low.min(aengine::asset::skin_mesh(p, &joints).vertices.iter().map(|v| v.pos.y).fold(f32::MAX, f32::min));
    }
    low
}

/// 0 before `a`, up to 1 at `b`, back to 0 at `c` (smooth).
fn bump(t: f32, a: f32, b: f32, c: f32) -> f32 {
    if t <= a || t >= c {
        0.0
    } else if t < b {
        ease((t - a) / (b - a))
    } else {
        ease((c - t) / (c - b))
    }
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A clip `duration` long from poses (`pose_at(model, t)`), keyed every
/// 1/30 s: every node's rotation and translation.
fn bake(model: &Model, name: &str, duration: f32, pose_at: impl Fn(&Model, f32) -> Pose) -> Animation {
    let keys = (duration * 30.0).ceil() as usize + 1;
    let times: Vec<f32> = (0..keys).map(|i| (i as f32 / (keys - 1) as f32) * duration).collect();
    let poses: Vec<Pose> = times.iter().map(|&t| pose_at(model, t)).collect();
    let mut channels = Vec::new();
    for node in 0..model.nodes.len() {
        let channel = |values| Channel { node, interpolation: Interpolation::Linear, times: times.clone(), values };
        channels.push(channel(ChannelValues::Rotation(poses.iter().map(|p| p.locals[node].rotation).collect())));
        channels.push(channel(ChannelValues::Translation(poses.iter().map(|p| p.locals[node].translation).collect())));
    }
    Animation { name: name.into(), channels, duration, events: Vec::new() }
}

/// What it's doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WolfDo {
    /// About its den, nose down.
    Prowl,
    /// After the figure.
    Hunt,
    /// Low, eyes flaring: about to spring.
    Crouch,
    /// The lunge and bite.
    Strike,
    /// Standing after a strike (the opening).
    Winded,
    /// Backing off to come again.
    Back,
    /// Knocked back by a blow.
    Hurt,
    Dead,
}

impl WolfDo {
    pub fn name(self) -> &'static str {
        match self {
            WolfDo::Prowl => "prowling",
            WolfDo::Hunt => "hunting you",
            WolfDo::Crouch => "crouching",
            WolfDo::Strike => "lunging",
            WolfDo::Winded => "winded",
            WolfDo::Back => "circling",
            WolfDo::Hurt => "hurt",
            WolfDo::Dead => "fallen",
        }
    }
}

/// What it should do this frame, for the game to carry out.
#[derive(Clone, Copy, Debug, Default)]
pub struct WolfOut {
    /// Where to go (navigation), at what speed.
    pub goal: Option<Vec3>,
    pub speed: f32,
    /// A throw of itself (m/s) on top.
    pub shove: Vec3,
    /// It bit the figure: from where (to knock it away).
    pub bite: Option<Vec3>,
}

pub struct Wolf {
    pub entity: Entity,
    pub hp: i32,
    mind: Fsm<WolfDo>,
    pub facing: Vec3,
    pub player: Player,
    /// Clip index and its ground speed.
    walk: (usize, f32),
    run: (usize, f32),
    pub den: Vec3,
    roam: Vec3,
    roam_t: f32,
    /// Bitten this strike already.
    bit: bool,
    /// A blow's white flash (s left).
    pub flash: f32,
    /// Struck since it last animated: flinch (or fall) from the top.
    flinch: bool,
    rng: Rng,
}

impl Wolf {
    pub fn new(entity: Entity, model: &Model, den: Vec3) -> Self {
        let speed = |c: usize| (model.stride(c).speed * WOLF_SCALE).max(0.1);
        let mut player = Player::new();
        player.play(model, 0, clips::IDLE, Play::default());
        Self {
            entity,
            hp: WOLF_HP,
            mind: Fsm::new(WolfDo::Prowl),
            facing: Vec3::X,
            player,
            walk: (clips::WALK, speed(clips::WALK)),
            run: (clips::RUN, speed(clips::RUN)),
            den,
            roam: den,
            roam_t: 0.0,
            bit: false,
            flash: 0.0,
            flinch: false,
            rng: Rng::new(5),
        }
    }

    pub fn doing(&self) -> WolfDo {
        self.mind.state()
    }

    /// How far along the current state is (s).
    pub fn time(&self) -> f32 {
        self.mind.time()
    }

    pub fn alive(&self) -> bool {
        self.doing() != WolfDo::Dead
    }

    /// Lying long enough: it comes apart.
    pub fn gone(&self) -> bool {
        self.doing() == WolfDo::Dead && self.time() > FADE
    }

    /// How low it crouches (0..1), for its eyes and its drawing.
    pub fn crouch(&self) -> f32 {
        match self.doing() {
            WolfDo::Crouch => (self.time() / 0.2).min(1.0),
            _ => 0.0,
        }
    }

    /// Decide, from where it is (`at`), what it knows of the figure
    /// (`known`: where it last saw or heard it) and where the figure really
    /// is (`hero`, `None` when it's down: nothing left to hunt).
    pub fn think(&mut self, at: Vec3, known: Option<Vec3>, hero: Option<Vec3>, dt: f32) -> WolfOut {
        let mut out = WolfOut::default();
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let to_hero = hero.map(|h| flat(h - at));
        let dist = to_hero.map_or(f32::INFINITY, |d| d.length());
        let t = self.mind.time();
        let go = match self.doing() {
            WolfDo::Prowl => {
                self.roam_t -= dt;
                if self.mind.entered() || self.roam_t <= 0.0 || flat(self.roam - at).length() < 0.4 {
                    let a = self.rng.range_f32(0.0, TAU);
                    let d = self.rng.range_f32(0.5, ROAM);
                    self.roam = self.den + Vec3::new(a.cos() * d, 0.0, a.sin() * d);
                    self.roam_t = self.rng.range_f32(3.0, 6.0);
                }
                out.goal = Some(self.roam);
                out.speed = self.walk.1 * 0.8;
                (hero.is_some() && known.is_some()).then_some(WolfDo::Hunt)
            }
            WolfDo::Hunt => {
                out.goal = known.or(hero);
                out.speed = HUNT;
                match hero {
                    None => Some(WolfDo::Prowl),
                    Some(_) if dist < SPRING => Some(WolfDo::Crouch),
                    Some(_) if known.is_none() => Some(WolfDo::Prowl),
                    _ => None,
                }
            }
            WolfDo::Crouch => {
                self.face(to_hero, dt * 3.0);
                match hero {
                    None => Some(WolfDo::Prowl),
                    _ if t >= CROUCH => Some(WolfDo::Strike),
                    _ => None,
                }
            }
            WolfDo::Strike => {
                // (Committed: it springs along the line it crouched on,
                // so a step aside as it springs is a dodge.)
                if t >= LUNGE_AT && t - dt < LUNGE_AT {
                    out.shove = self.facing * LUNGE;
                }
                // The bite: the first moment of the lunge the figure is in
                // reach, in front (the lunge carries it in).
                if !self.bit
                    && (BITE_AT..BITE_UNTIL).contains(&t)
                    && let Some(d) = to_hero
                    && let along = d.dot(self.facing)
                    && (0.0..BITE).contains(&along)
                    && (d - self.facing * along).length() < LINE
                {
                    self.bit = true;
                    out.bite = Some(at);
                }
                (t >= STRIKE).then_some(WolfDo::Winded)
            }
            WolfDo::Winded => (t >= WINDED).then_some(WolfDo::Back),
            WolfDo::Back => {
                // Off to one side and away, to come again.
                if let Some(d) = to_hero {
                    let away = -d.normalize_or_zero();
                    let side = Vec3::new(-away.z, 0.0, away.x);
                    out.goal = Some(at + (away + side * 0.6).normalize_or_zero() * 2.0);
                    out.speed = self.walk.1 * 1.3;
                }
                match hero {
                    None => Some(WolfDo::Prowl),
                    _ if t >= BACK => Some(WolfDo::Hunt),
                    _ => None,
                }
            }
            WolfDo::Hurt => (t >= HURT).then_some(WolfDo::Back),
            WolfDo::Dead => None,
        };
        if let Some(s) = go {
            self.mind.go(s);
            self.bit = false;
        }
        self.mind.tick(dt);
        self.flash = (self.flash - dt).max(0.0);
        out
    }

    /// Struck from `from` (the figure): knocked back, or down. Returns the
    /// shove (m/s) to throw it with.
    pub fn struck(&mut self, at: Vec3, from: Vec3) -> Vec3 {
        let away = Vec3::new(at.x - from.x, 0.0, at.z - from.z).normalize_or(-self.facing);
        self.hp -= 1;
        self.flash = 0.15;
        self.facing = -away;
        self.flinch = true;
        self.mind.go(if self.hp <= 0 { WolfDo::Dead } else { WolfDo::Hurt });
        away * 5.5 + Vec3::Y * 2.0
    }

    /// Turn toward `d` (horizontal), `k` of the way.
    fn face(&mut self, d: Option<Vec3>, k: f32) {
        if let Some(d) = d.and_then(|d| d.try_normalize()) {
            let k = (k * 8.0).min(1.0);
            self.facing = (self.facing + (d - self.facing) * k).normalize_or(d);
        }
    }

    /// Animate for its velocity over the ground and what it's doing.
    /// Returns how many paws landed.
    pub fn animate(&mut self, model: &Model, velocity: Vec3, dt: f32) -> usize {
        let v = Vec2::new(velocity.x, velocity.z);
        let speed = v.length();
        let now = self.player.current(0).map(|(c, _)| c);
        let (walk, run) = (self.walk, self.run);
        if std::mem::take(&mut self.flinch) {
            let clip = if self.alive() { clips::HIT } else { clips::FALL };
            self.player.play(model, 0, clip, Play::default().fade(0.05).once().restart());
        }
        let (clip, play) = match self.doing() {
            WolfDo::Strike => (clips::ATTACK, Play::default().fade(0.08).speed(0.8).once()),
            WolfDo::Hurt => (clips::HIT, Play::default().fade(0.05).once()),
            WolfDo::Dead => (clips::FALL, Play::default().fade(0.05).once()),
            WolfDo::Crouch | WolfDo::Winded => (clips::IDLE, Play::default().fade(0.2)),
            _ if speed < 0.15 => (clips::IDLE, Play::default().fade(0.3)),
            _ if speed > (walk.1 + run.1) * 0.5 => {
                (run.0, Play::default().fade(0.25).speed((speed / run.1).clamp(0.5, 1.6)))
            }
            _ => (walk.0, Play::default().fade(0.3).speed((speed / walk.1).clamp(0.4, 2.0))),
        };
        let once = [clips::IDLE, clips::ATTACK, clips::HIT, clips::FALL];
        if now != Some(clip) || !once.contains(&clip) {
            self.player.play(model, 0, clip, play);
        }
        // Facing where it goes, except when squaring up or lying.
        let squaring = matches!(self.doing(), WolfDo::Crouch | WolfDo::Strike | WolfDo::Hurt | WolfDo::Dead);
        if speed > 0.2 && !squaring {
            let d = Vec3::new(v.x, 0.0, v.y) / speed;
            // Backing off it keeps its eyes on the figure.
            let d = if self.doing() == WolfDo::Back { -d } else { d };
            let k = 1.0 - (-dt * 7.0).exp();
            self.facing = (self.facing + (d - self.facing) * k).normalize_or(d);
        }
        let step = self.player.update(model, dt);
        step.events.iter().filter(|e| e.name == "footstep" && e.weight > 0.5).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its rhythm against a figure standing in front of it: crouch, a
    /// lunge that bites once, winded, back off, and again.
    #[test]
    fn the_wolf_crouches_lunges_bites_and_backs_off() {
        let model = shade_wolf();
        let mut w = Wolf::new(Entity::PLACEHOLDER, &model, Vec3::ZERO);
        let at = Vec3::ZERO;
        let hero = Vec3::new(1.2, 0.0, 0.0);
        let mut seen = vec![w.doing()];
        let (mut bites, mut shoves) = (0, 0);
        for _ in 0..(6.0 * 60.0) as usize {
            let out = w.think(at, Some(hero), Some(hero), 1.0 / 60.0);
            bites += out.bite.is_some() as usize;
            shoves += (out.shove.length() > 1.0) as usize;
            if *seen.last().unwrap() != w.doing() {
                seen.push(w.doing());
            }
        }
        use WolfDo::*;
        assert_eq!(&seen[..7], &[Prowl, Hunt, Crouch, Strike, Winded, Back, Hunt], "{seen:?}");
        assert!(w.facing.x > 0.9, "squared up to the figure: {:?}", w.facing);
        assert!(bites >= 2 && bites == shoves, "one lunge and one bite a strike: {bites} bites, {shoves} lunges");
        // Struck: hurt, then down after its last blow.
        for k in 1..=WOLF_HP {
            let s = w.struck(at, hero);
            assert!(s.x < -3.0, "knocked away from the blow");
            assert_eq!(w.doing(), if k < WOLF_HP { Hurt } else { Dead });
        }
        for _ in 0..(FADE * 60.0) as usize + 5 {
            w.think(at, Some(hero), Some(hero), 1.0 / 60.0);
        }
        assert!(w.gone() && !w.alive());
    }
}
