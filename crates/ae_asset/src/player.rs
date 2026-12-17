//! Playing clips: cross-fades, layers with node masks, events and root
//! motion.
//!
//! A [`Player`] keeps a character's clips going: [`Player::play`] fades to
//! a clip (optionally in step with the one playing, so a walk turns into a
//! run on the same foot), [`Player::update`] moves time on and reports the
//! [events](AnimEvent) played past (footsteps found by
//! [`Model::mark_footsteps`], or your own), and [`Player::pose`] gives the
//! pose to draw. Layers go on top of the base one, limited to part of the
//! body by a [`Mask`] (arms waving over a walk). With root motion on, the
//! movement a clip gives its root node is taken out of the pose and handed
//! back by `update`, for the game to move the character by.
//!
//! ```
//! use ae_asset::{Humanoid, Play, Player};
//! let mut model = Humanoid::default().build();
//! let walk = model.animations.iter().position(|a| a.name == "Walk").unwrap();
//! model.mark_footsteps(walk);
//! let mut player = Player::new();
//! player.play(&model, 0, walk, Play::default());
//! let mut steps = 0;
//! for _ in 0..120 {
//!     let step = player.update(&model, 1.0 / 60.0);
//!     steps += step.events.iter().filter(|e| e.name == "footstep").count();
//! }
//! let _pose = player.pose(&model);
//! assert!(steps >= 3); // two seconds of walking, a step every half cycle
//! ```

use ae_raster::glam::Vec3;

use crate::anim::Pose;
use crate::model::{AnimEvent, Animation, Model};

impl Animation {
    /// Add a named moment (kept in time order).
    pub fn add_event(&mut self, time: f32, name: &str, node: Option<usize>) {
        let i = self.events.partition_point(|e| e.time <= time);
        self.events.insert(i, AnimEvent { time, name: name.to_string(), node });
    }

    /// Events after `from` up to and including `to` (seconds; `to` may run
    /// past the end, `from` is in the clip). Looping: as many laps as `to`
    /// reaches; once: the ends hold.
    pub fn events_between(&self, from: f32, to: f32, looping: bool) -> Vec<&AnimEvent> {
        let mut out = Vec::new();
        if to <= from {
            return out;
        }
        if !looping || self.duration <= 0.0 {
            out.extend(self.events.iter().filter(|e| e.time > from && e.time <= to));
            return out;
        }
        for lap in 0..64 {
            let base = lap as f32 * self.duration;
            if base > to {
                break;
            }
            out.extend(self.events.iter().filter(|e| e.time + base > from && e.time + base <= to));
        }
        out
    }
}

impl Model {
    /// The feet: skin joints with no child joints whose rest height is in
    /// the lowest 15% of the model (a fox's four paws, a figure's two feet).
    pub fn feet(&self) -> Vec<usize> {
        let Some(skin) = self.skins.first() else { return Vec::new() };
        let world = Pose::rest(self).world(self);
        let ys: Vec<f32> = skin.joints.iter().map(|&j| world[j].w_axis.y).collect();
        let lo = ys.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        skin.joints
            .iter()
            .zip(&ys)
            .filter(|&(&j, &y)| {
                let leaf = !self.nodes[j].children.iter().any(|c| skin.joints.contains(c));
                leaf && y <= lo + 0.15 * (hi - lo)
            })
            .map(|(&j, _)| j)
            .collect()
    }

    /// Add a "footstep" event (its node the foot) at each moment a foot of
    /// [`Model::feet`] lands in the clip, replacing earlier ones; returns
    /// how many. A foot lands when it comes down through a fifth of its
    /// height range; feet that hardly lift (an idle) make none.
    pub fn mark_footsteps(&mut self, clip: usize) -> usize {
        const SAMPLES: usize = 120;
        let feet = self.feet();
        let Some(anim) = self.animations.get(clip) else { return 0 };
        let (lo, hi) = self.bounds();
        let tall = (hi.y - lo.y).max(1e-6);
        let mut heights = vec![Vec::with_capacity(SAMPLES); feet.len()];
        for i in 0..SAMPLES {
            let world = anim.pose(self, anim.duration * i as f32 / SAMPLES as f32).world(self);
            for (h, &f) in heights.iter_mut().zip(&feet) {
                h.push(world[f].w_axis.y);
            }
        }
        let mut steps = Vec::new();
        for (h, &f) in heights.iter().zip(&feet) {
            let lo = h.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = h.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if hi - lo < 0.02 * tall {
                continue;
            }
            let line = lo + 0.2 * (hi - lo);
            for i in 0..SAMPLES {
                let (a, b) = (h[(i + SAMPLES - 1) % SAMPLES], h[i]);
                if a > line && b <= line {
                    let k = (a - line) / (a - b);
                    let t = (i as f32 - 1.0 + k).rem_euclid(SAMPLES as f32) / SAMPLES as f32 * anim.duration;
                    steps.push((t, f));
                }
            }
        }
        let anim = &mut self.animations[clip];
        anim.events.retain(|e| e.name != "footstep");
        for &(t, f) in &steps {
            anim.add_event(t, "footstep", Some(f));
        }
        steps.len()
    }

    /// A mask of node `node` and everything under it.
    pub fn mask(&self, node: usize) -> Mask {
        let mut m = vec![0.0; self.nodes.len()];
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            if let Some(slot) = m.get_mut(n) {
                *slot = 1.0;
                stack.extend(&self.nodes[n].children);
            }
        }
        Mask(m)
    }
}

/// How much a layer moves each node (0..1, one per node of the model).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mask(pub Vec<f32>);

impl Mask {
    /// The nodes of both.
    pub fn union(mut self, other: &Mask) -> Self {
        self.0.resize(self.0.len().max(other.0.len()), 0.0);
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a = a.max(*b);
        }
        self
    }

    /// Every node but these.
    pub fn invert(mut self) -> Self {
        self.0.iter_mut().for_each(|a| *a = 1.0 - *a);
        self
    }
}

/// How to start a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Play {
    /// Seconds to fade in (and to fade the layer's other clips out).
    pub fade: f32,
    /// Playback rate.
    pub speed: f32,
    /// Start at the playing clip's phase (the same point of its cycle), so
    /// gaits change on the same foot.
    pub sync: bool,
    /// Play once and hold the last frame; on layers above the base the
    /// clip fades out by itself as it ends.
    pub once: bool,
    /// Start from the beginning even if the clip is already playing (a
    /// second blow, a second swing); otherwise playing the clip that's
    /// playing changes only its speed.
    pub restart: bool,
}

impl Default for Play {
    fn default() -> Self {
        Self { fade: 0.25, speed: 1.0, sync: false, once: false, restart: false }
    }
}

impl Play {
    /// Fading in over `fade` seconds.
    pub fn fade(self, fade: f32) -> Self {
        Self { fade, ..self }
    }
    /// At this playback rate.
    pub fn speed(self, speed: f32) -> Self {
        Self { speed, ..self }
    }
    /// At the playing clip's phase.
    pub fn synced(self) -> Self {
        Self { sync: true, ..self }
    }
    /// Once, holding the last frame.
    pub fn once(self) -> Self {
        Self { once: true, ..self }
    }
    /// From the start, even if already playing.
    pub fn restart(self) -> Self {
        Self { restart: true, ..self }
    }
}

#[derive(Clone, Debug)]
struct Track {
    clip: usize,
    time: f32,
    speed: f32,
    once: bool,
    weight: f32,
    target: f32,
    /// Weight change per second.
    rate: f32,
}

/// A stack of clips over the base pose (see [`Player::add_layer`]).
#[derive(Clone, Debug, Default)]
struct Layer {
    tracks: Vec<Track>,
    weight: f32,
    mask: Option<Mask>,
}

/// An event a [`Player`] played past.
#[derive(Clone, Debug, PartialEq)]
pub struct FiredEvent {
    /// The layer its clip plays on.
    pub layer: usize,
    /// The clip.
    pub clip: usize,
    /// The event's name.
    pub name: String,
    /// Where it happens, if somewhere.
    pub node: Option<usize>,
    /// How much its clip shows (layer weight times fade).
    pub weight: f32,
}

/// What a [`Player::update`] brought.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// Events played past, in the current clip of each layer.
    pub events: Vec<FiredEvent>,
    /// With root motion: how far the root moved (in its parent's frame,
    /// the model's own for a top-level root). Move the character by it.
    pub motion: Vec3,
}

/// Plays a character's clips (see the [module](self)).
#[derive(Clone, Debug)]
pub struct Player {
    layers: Vec<Layer>,
    root: Option<usize>,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    /// One base layer, nothing playing (the rest pose).
    pub fn new() -> Self {
        Self { layers: vec![Layer { weight: 1.0, ..Layer::default() }], root: None }
    }

    /// Take the base layer's movement of node `root` along x and z out of
    /// the pose (it stays where the clip starts it; its height still
    /// moves) and report it in [`Step::motion`].
    pub fn root_motion(mut self, root: usize) -> Self {
        self.root = Some(root);
        self
    }

    /// Add a layer over the others, moving the nodes of `mask` (all with
    /// `None`) at full weight; returns its index.
    pub fn add_layer(&mut self, mask: Option<Mask>) -> usize {
        self.layers.push(Layer { weight: 1.0, mask, ..Layer::default() });
        self.layers.len() - 1
    }

    /// How much a layer shows (0..1).
    pub fn set_layer_weight(&mut self, layer: usize, weight: f32) {
        if let Some(l) = self.layers.get_mut(layer) {
            l.weight = weight.clamp(0.0, 1.0);
        }
    }

    /// Fade to `clip` on `layer` (the layer's other clips fade out).
    /// Playing the clip already playing changes only its speed (unless
    /// [`Play::restart`]).
    pub fn play(&mut self, model: &Model, layer: usize, clip: usize, play: Play) {
        let Some(l) = self.layers.get_mut(layer) else { return };
        let rate = if play.fade > 0.0 { 1.0 / play.fade } else { f32::INFINITY };
        if let Some(cur) = l.tracks.last_mut()
            && cur.clip == clip
            && cur.target > 0.0
        {
            cur.speed = play.speed;
            if play.restart {
                cur.time = 0.0;
                cur.once = play.once;
            }
            return;
        }
        let duration = |c: usize| model.animations.get(c).map_or(0.0, |a| a.duration);
        // Where the playing clip is in its cycle.
        let phase = l.tracks.last().filter(|t| t.target > 0.0).map(|t| {
            let d = duration(t.clip);
            if d > 0.0 { (t.time / d).fract() } else { 0.0 }
        });
        // Nothing showing on the base layer: no rest pose to fade from.
        let instant = layer == 0 && !l.tracks.iter().any(|t| t.weight > 0.0);
        for t in &mut l.tracks {
            t.target = 0.0;
            t.rate = rate;
        }
        // Take over a fading-out copy of the clip (no jump back to 0).
        let mut track = match l.tracks.iter().position(|t| t.clip == clip) {
            Some(i) => l.tracks.remove(i),
            None => Track { clip, time: 0.0, speed: 1.0, once: false, weight: 0.0, target: 1.0, rate },
        };
        track.speed = play.speed;
        track.once = play.once;
        track.target = 1.0;
        track.rate = rate;
        if instant {
            track.weight = 1.0;
        }
        if play.sync
            && let Some(phase) = phase
        {
            track.time = phase * duration(clip);
        } else if play.once {
            track.time = 0.0;
        }
        l.tracks.push(track);
    }

    /// Move time on by `dt`: fades, then the events played past, and the
    /// root's movement.
    pub fn update(&mut self, model: &Model, dt: f32) -> Step {
        let mut step = Step::default();
        let root = self.root;
        for (li, l) in self.layers.iter_mut().enumerate() {
            let n = l.tracks.len();
            let mut moved = Vec3::ZERO;
            let mut total = 0.0;
            for (i, t) in l.tracks.iter_mut().enumerate() {
                let Some(anim) = model.animations.get(t.clip) else { continue };
                let d = anim.duration;
                let from = t.time;
                let mut to = from + dt * t.speed;
                if t.once {
                    to = to.min(d);
                    // A one-shot over the base fades out by itself.
                    if li > 0 && t.target > 0.0 && to >= d - 1.0 / t.rate.max(1e-3) {
                        t.target = 0.0;
                    }
                }
                let change = t.rate * dt;
                t.weight = if t.weight < t.target {
                    (t.weight + change).min(t.target)
                } else {
                    (t.weight - change).max(t.target)
                };
                if i + 1 == n && t.target > 0.0 {
                    let w = l.weight * smooth(t.weight);
                    for e in anim.events_between(from, to, !t.once) {
                        step.events.push(FiredEvent {
                            layer: li,
                            clip: t.clip,
                            name: e.name.clone(),
                            node: e.node,
                            weight: w,
                        });
                    }
                }
                if li == 0
                    && let Some(r) = root
                {
                    let w = smooth(t.weight);
                    moved += (offset(anim, r, to, !t.once) - offset(anim, r, from, !t.once)) * w;
                    total += w;
                }
                t.time = if !t.once && d > 0.0 { to.rem_euclid(d) } else { to };
            }
            l.tracks.retain(|t| t.weight > 0.0 || t.target > 0.0);
            if total > 0.0 {
                step.motion += moved / total;
            }
        }
        step
    }

    /// The pose to draw: the base layer's clips blended by their fades,
    /// then each layer over it through its mask.
    pub fn pose(&self, model: &Model) -> Pose {
        let rest = Pose::rest(model);
        let mut pose = rest.clone();
        for (li, l) in self.layers.iter().enumerate() {
            let mut mixed: Option<Pose> = None;
            let mut total = 0.0;
            for t in &l.tracks {
                let w = smooth(t.weight);
                let Some(anim) = model.animations.get(t.clip) else { continue };
                if w <= 0.0 {
                    continue;
                }
                let mut p = rest.clone();
                if t.once {
                    anim.sample_once_into(t.time, &mut p);
                } else {
                    anim.sample_into(t.time, &mut p);
                }
                if li == 0
                    && let Some(r) = self.root
                    && let (Some(start), Some(local)) = (anim.translation_at(r, 0.0), p.locals.get_mut(r))
                {
                    local.translation.x = start.x;
                    local.translation.z = start.z;
                }
                total += w;
                match &mut mixed {
                    None => mixed = Some(p),
                    Some(m) => m.blend(&p, w / total),
                }
            }
            let Some(mixed) = mixed else { continue };
            // The base layer is all clips; one over it ramps in with them.
            let strength = if li == 0 { 1.0 } else { l.weight * total.min(1.0) };
            pose.blend_masked(&mixed, strength, l.mask.as_ref().map(|m| m.0.as_slice()));
        }
        pose
    }

    /// Fade a layer's clips out.
    pub fn stop(&mut self, layer: usize, fade: f32) {
        let Some(l) = self.layers.get_mut(layer) else { return };
        for t in &mut l.tracks {
            t.target = 0.0;
            t.rate = if fade > 0.0 { 1.0 / fade } else { f32::INFINITY };
        }
    }

    /// The clip a layer is playing (fading in or full) and its time.
    pub fn current(&self, layer: usize) -> Option<(usize, f32)> {
        let t = self.layers.get(layer)?.tracks.last()?;
        (t.target > 0.0).then_some((t.clip, t.time))
    }

    /// Whether a layer's clip played once has reached its end (or the
    /// layer plays nothing).
    pub fn finished(&self, layer: usize, model: &Model) -> bool {
        match self.layers.get(layer).and_then(|l| l.tracks.last()) {
            Some(t) if t.target > 0.0 => t.once && t.time >= model.animations.get(t.clip).map_or(0.0, |a| a.duration),
            _ => true,
        }
    }
}

/// Where a clip has carried node `node` by time `t` (laps add up when
/// looping), relative to its start.
fn offset(anim: &Animation, node: usize, t: f32, looping: bool) -> Vec3 {
    let at = |t| anim.translation_at(node, t).unwrap_or(Vec3::ZERO);
    let d = anim.duration;
    if !looping || d <= 0.0 {
        return at(t) - at(0.0);
    }
    let laps = (t / d).floor();
    at(t - laps * d) - at(0.0) + (at(d) - at(0.0)) * laps
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Humanoid;
    use ae_raster::glam::Quat;

    fn fox() -> Model {
        Model::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/models/fox/fox.glb")).unwrap()
    }

    fn clip(m: &Model, name: &str) -> usize {
        m.animations.iter().position(|a| a.name == name).unwrap()
    }

    fn close(a: &Pose, b: &Pose) -> bool {
        a.locals
            .iter()
            .zip(&b.locals)
            .all(|(x, y)| x.translation.distance(y.translation) < 1e-3 && x.rotation.dot(y.rotation).abs() > 0.9999)
    }

    #[test]
    fn events_wrap_around_the_loop() {
        let mut a = Animation { duration: 1.0, ..Animation::default() };
        a.add_event(0.8, "b", None);
        a.add_event(0.2, "a", None);
        let names = |v: Vec<&AnimEvent>| v.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(a.events_between(0.1, 0.3, true)), ["a"]);
        assert_eq!(names(a.events_between(0.7, 1.25, true)), ["b", "a"]);
        assert_eq!(names(a.events_between(0.5, 2.9, true)), ["b", "a", "b", "a", "b"]);
        assert_eq!(names(a.events_between(0.5, 2.9, false)), ["b"]);
    }

    #[test]
    fn footsteps_land_once_per_foot_per_cycle() {
        let mut f = fox();
        assert_eq!(f.feet().len(), 4, "a fox has four paws");
        let walk = clip(&f, "Walk");
        assert_eq!(f.mark_footsteps(walk), 4);
        assert_eq!(f.mark_footsteps(clip(&f, "Survey")), 0, "standing still makes no steps");

        let mut h = Humanoid::default().build();
        assert_eq!(h.feet().len(), 2);
        let walk = clip(&h, "Walk");
        assert_eq!(h.mark_footsteps(walk), 2);
        // Left and right half a cycle apart.
        let a = &h.animations[walk];
        let gap = (a.events[1].time - a.events[0].time) / a.duration;
        assert!((gap - 0.5).abs() < 0.08, "steps {gap} of a cycle apart");
        assert_ne!(a.events[0].node, a.events[1].node);
        assert_eq!(h.mark_footsteps(clip(&h, "Idle")), 0);
    }

    #[test]
    fn player_fires_footsteps_as_it_walks() {
        let mut h = Humanoid::default().build();
        let walk = clip(&h, "Walk");
        h.mark_footsteps(walk);
        let mut p = Player::new();
        p.play(&h, 0, walk, Play::default());
        let cycles = 3.0;
        let frames = (h.animations[walk].duration * cycles * 60.0).round() as usize;
        let steps: usize = (0..frames).map(|_| p.update(&h, 1.0 / 60.0).events.len()).sum();
        assert_eq!(steps, 6);
    }

    #[test]
    fn a_second_blow_flinches_again() {
        let h = Humanoid::default().build();
        let hit = crate::humanoid::clips::HIT;
        let mut p = Player::new();
        p.play(&h, 0, hit, Play::default().once());
        p.update(&h, 0.3);
        // Played again as it is: it goes on.
        p.play(&h, 0, hit, Play::default().once());
        assert!(close(&p.pose(&h), &h.animations[hit].pose(&h, 0.3)));
        // Restarted: from the top.
        p.play(&h, 0, hit, Play::default().once().restart());
        assert!(close(&p.pose(&h), &h.animations[hit].pose(&h, 0.0)));
    }

    #[test]
    fn crossfades_end_on_the_new_clip() {
        let h = Humanoid::default().build();
        let (idle, walk) = (clip(&h, "Idle"), clip(&h, "Walk"));
        let mut p = Player::new();
        p.play(&h, 0, idle, Play::default());
        // The first clip shows at once.
        assert!(close(&p.pose(&h), &h.animations[idle].pose(&h, 0.0)));
        p.update(&h, 0.5);
        p.play(&h, 0, walk, Play::default().fade(0.4));
        p.update(&h, 0.2);
        let mid = p.pose(&h);
        assert!(!close(&mid, &h.animations[idle].pose(&h, 0.7)));
        assert!(!close(&mid, &h.animations[walk].pose(&h, 0.2)));
        p.update(&h, 0.3);
        assert!(close(&p.pose(&h), &h.animations[walk].pose(&h, 0.5)));
        assert_eq!(p.current(0).map(|c| c.0), Some(walk));
    }

    #[test]
    fn synced_play_keeps_the_phase() {
        let h = Humanoid::default().build();
        let (walk, run) = (clip(&h, "Walk"), clip(&h, "Run"));
        let mut p = Player::new();
        p.play(&h, 0, walk, Play::default());
        let dw = h.animations[walk].duration;
        p.update(&h, dw * 0.3);
        p.play(&h, 0, run, Play::default().synced());
        let (_, t) = p.current(0).unwrap();
        assert!((t / h.animations[run].duration - 0.3).abs() < 1e-3);
    }

    #[test]
    fn masked_layers_move_only_their_nodes() {
        let mut h = Humanoid::default().build();
        let arm = h.node("upper_arm.r").unwrap();
        // A wave: the right arm up.
        let wave = h.clip("Wave", 1.0, 30.0, |_, pose| pose.rotate(arm, Quat::from_rotation_z(2.5)));
        h.animations.push(wave);
        let (walk, wave) = (clip(&h, "Walk"), h.animations.len() - 1);
        let mut p = Player::new();
        p.play(&h, 0, walk, Play::default());
        let top = p.add_layer(Some(h.mask(arm)));
        p.play(&h, top, wave, Play::default().fade(0.0));
        p.update(&h, 0.3);
        let pose = p.pose(&h);
        let base = h.animations[walk].pose(&h, 0.3);
        let under = h.mask(arm);
        for (i, (a, b)) in pose.locals.iter().zip(&base.locals).enumerate() {
            if under.0[i] == 0.0 {
                assert!(a.rotation.dot(b.rotation).abs() > 0.9999, "{} kept the walk", h.nodes[i].name);
            }
        }
        assert!(pose.locals[arm].rotation.dot(base.locals[arm].rotation).abs() < 0.99, "the arm waves");
        // Played once, the wave fades out by itself.
        let mut p2 = p.clone();
        p2.play(&h, top, wave, Play::default());
        p2.stop(top, 0.1);
        p2.update(&h, 0.2);
        assert!(close(&p2.pose(&h), &h.animations[walk].pose(&h, 0.5)));
        let mut p3 = Player::new();
        p3.play(&h, 0, walk, Play::default());
        let top = p3.add_layer(Some(h.mask(arm)));
        p3.play(&h, top, wave, Play::default().once().fade(0.1));
        for _ in 0..90 {
            p3.update(&h, 1.0 / 60.0);
        }
        assert!(p3.finished(top, &h));
        assert!(close(&p3.pose(&h), &h.animations[walk].pose(&h, 1.5)), "the one-shot faded out");
    }

    #[test]
    fn root_motion_moves_the_character_not_the_pose() {
        let mut h = Humanoid::default().build();
        let root = h.node("root").unwrap();
        // A clip sliding forward 1 m a second.
        let slide = h.clip("Slide", 1.0, 30.0, |t, pose| pose.translate(root, Vec3::Z * t));
        h.animations.push(slide);
        let slide = h.animations.len() - 1;
        let mut p = Player::new().root_motion(root);
        p.play(&h, 0, slide, Play::default().speed(2.0));
        let mut moved = Vec3::ZERO;
        for _ in 0..75 {
            moved += p.update(&h, 1.0 / 30.0).motion;
            let z = p.pose(&h).locals[root].translation.z;
            assert!((z - h.nodes[root].transform.translation.z).abs() < 1e-4, "the pose stays put");
        }
        // 2.5 s at double speed: 5 m, over 5 laps of the clip.
        assert!((moved.z - 5.0).abs() < 0.05, "moved {moved}");
    }
}
