//! Skeletal animation: sample clips into poses, blend poses, and skin
//! meshes with them.
//!
//! A [`Pose`] is one local [`Transform`] per node of a [`Model`]. Clips
//! write into it ([`Animation::sample_into`]), poses blend
//! ([`Pose::blend`]) for cross-fades, and [`Pose::skin_matrices`] turns it
//! into the per-joint matrices a skinned mesh bends with (on the GPU, or on
//! the CPU through [`skin_mesh`]).

use ae_raster::Mesh;
use ae_raster::glam::{Mat4, Quat, Vec3};

use crate::model::{Animation, Channel, ChannelValues, Interpolation, Model, Primitive, Transform};

/// Local transforms for every node of a model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    /// One transform per node, relative to its parent (as `Model::nodes`).
    pub locals: Vec<Transform>,
}

impl Pose {
    /// The model at rest (its nodes' own transforms).
    pub fn rest(model: &Model) -> Self {
        Self { locals: model.nodes.iter().map(|n| n.transform).collect() }
    }

    /// Mix toward `other` by `t` (0 = this pose, 1 = the other).
    pub fn blend(&mut self, other: &Pose, t: f32) {
        let t = t.clamp(0.0, 1.0);
        // Exactly itself at 0 (the rotation's renormalizing could move
        // its last bits), as `blend_masked` is.
        if t <= 0.0 {
            return;
        }
        for (a, b) in self.locals.iter_mut().zip(&other.locals) {
            a.translation = a.translation.lerp(b.translation, t);
            a.rotation = nlerp(a.rotation, b.rotation, t);
            a.scale = a.scale.lerp(b.scale, t);
        }
    }

    /// Mix toward `other` by `t`, per node scaled by `mask` (missing
    /// nodes count as 1).
    pub fn blend_masked(&mut self, other: &Pose, t: f32, mask: Option<&[f32]>) {
        let t = t.clamp(0.0, 1.0);
        for (i, (a, b)) in self.locals.iter_mut().zip(&other.locals).enumerate() {
            let t = t * mask.and_then(|m| m.get(i)).copied().unwrap_or(1.0);
            if t <= 0.0 {
                continue;
            }
            a.translation = a.translation.lerp(b.translation, t);
            a.rotation = nlerp(a.rotation, b.rotation, t);
            a.scale = a.scale.lerp(b.scale, t);
        }
    }

    /// Model-space transform of every node.
    pub fn world(&self, model: &Model) -> Vec<Mat4> {
        let local: Vec<Mat4> = self.locals.iter().map(Transform::matrix).collect();
        model.world_from_local(&local)
    }

    /// Per joint of `skin`: the matrix moving a bind-pose vertex (in the
    /// skinned mesh's space) to where the pose puts it, in model space.
    pub fn skin_matrices(&self, model: &Model, skin: usize) -> Vec<Mat4> {
        let world = self.world(model);
        Self::skin_matrices_from(model, skin, &world)
    }

    /// Same as [`Pose::skin_matrices`], from already computed world transforms.
    pub fn skin_matrices_from(model: &Model, skin: usize, world: &[Mat4]) -> Vec<Mat4> {
        let Some(s) = model.skins.get(skin) else { return Vec::new() };
        s.joints
            .iter()
            .zip(&s.inverse_bind)
            .map(|(&j, ib)| world.get(j).copied().unwrap_or(Mat4::IDENTITY) * *ib)
            .collect()
    }
}

impl Animation {
    /// Write this clip at time `t` (seconds, looping) into `pose`. Nodes
    /// the clip does not move keep their transform.
    pub fn sample_into(&self, t: f32, pose: &mut Pose) {
        let t = if self.duration > 0.0 { t.rem_euclid(self.duration) } else { 0.0 };
        self.write_at(t, pose);
    }

    /// Write this clip at `t`, held at its ends (for clips played once).
    pub fn sample_once_into(&self, t: f32, pose: &mut Pose) {
        self.write_at(t.clamp(0.0, self.duration.max(0.0)), pose);
    }

    fn write_at(&self, t: f32, pose: &mut Pose) {
        for c in &self.channels {
            let Some(local) = pose.locals.get_mut(c.node) else { continue };
            match &c.values {
                ChannelValues::Translation(v) => {
                    if let Some(x) = sample(c, v, t, Vec3::lerp) {
                        local.translation = x;
                    }
                }
                ChannelValues::Rotation(v) => {
                    if let Some(x) = sample(c, v, t, nlerp) {
                        local.rotation = x.normalize();
                    }
                }
                ChannelValues::Scale(v) => {
                    if let Some(x) = sample(c, v, t, Vec3::lerp) {
                        local.scale = x;
                    }
                }
            }
        }
    }

    /// Node `node`'s translation at `t` (held at the ends), or `None` if
    /// the clip doesn't move it.
    pub fn translation_at(&self, node: usize, t: f32) -> Option<Vec3> {
        let t = t.clamp(0.0, self.duration.max(0.0));
        self.channels.iter().find_map(|c| match &c.values {
            ChannelValues::Translation(v) if c.node == node => sample(c, v, t, Vec3::lerp),
            _ => None,
        })
    }

    /// This clip at time `t` over the model's rest pose.
    pub fn pose(&self, model: &Model, t: f32) -> Pose {
        let mut pose = Pose::rest(model);
        self.sample_into(t, &mut pose);
        pose
    }
}

/// How a clip meets the ground (see [`Model::stride`]), in model units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stride {
    /// Speed the ground passes under the planted feet: move the model at
    /// this speed (times the playback rate) and its feet don't slide.
    pub speed: f32,
    /// Height of the planted feet: lift the model by minus this to stand
    /// it on the ground.
    pub ground: f32,
}

impl Model {
    /// How a clip meets the ground, in model units: the speed the ground
    /// passes under its planted feet (moving the model at that speed keeps the
    /// feet from sliding), and the height its planted feet are at (to stand
    /// it on the ground: a gallop sinks lower than the rest pose).
    ///
    /// In each sampled moment the feet on the ground are the vertices within a
    /// little of that moment's lowest point; moments with every foot in the
    /// air (the gallop's flight) don't count. The speed is their backward
    /// motion along the model's forward axis (+z), median over the loop.
    /// Every skinned mesh counts (a body's face, its clothes and boots:
    /// the feet are whichever is lowest), each bent by its own skin.
    pub fn stride(&self, clip: usize) -> Stride {
        let model = self;
        let skinned: Vec<(usize, usize)> = model
            .nodes
            .iter()
            .filter_map(|n| Some((n.skin?, n.mesh?)))
            .filter(|&(s, m)| s < model.skins.len() && m < model.meshes.len())
            .collect();
        if skinned.is_empty() {
            return Stride::default();
        }
        let Some(anim) = model.animations.get(clip) else { return Stride::default() };
        let (lo, hi) = model.bounds();
        let height = (hi.y - lo.y).max(1e-6);
        if anim.duration <= 0.0 {
            return Stride { speed: 0.0, ground: lo.y };
        }
        const STEPS: usize = 64;
        let dt = anim.duration / STEPS as f32;
        // Every part of the body (the feet are usually not the first).
        let at = |t: f32| {
            let world = anim.pose(model, t).world(model);
            let mut all = Mesh::default();
            for &(skin, mesh) in &skinned {
                let joints = Pose::skin_matrices_from(model, skin, &world);
                for p in &model.meshes[mesh].primitives {
                    all.merge(&skin_mesh(p, &joints));
                }
            }
            all
        };
        let frames: Vec<Mesh> = (0..STEPS).map(|i| at(i as f32 * dt)).collect();
        let low = |m: &Mesh| m.vertices.iter().map(|v| v.pos.y).fold(f32::MAX, f32::min);
        let lows: Vec<f32> = frames.iter().map(low).collect();
        let lowest = lows.iter().copied().fold(f32::MAX, f32::min);
        let (mut speeds, mut grounds) = (Vec::new(), Vec::new());
        for (i, f) in frames.iter().enumerate() {
            if lows[i] > lowest + height * 0.04 {
                continue; // in the air
            }
            grounds.push(lows[i]);
            // A short step ahead, for the velocity at this moment.
            let ahead = at(i as f32 * dt + dt * 0.25);
            for (a, b) in f.vertices.iter().zip(&ahead.vertices) {
                if a.pos.y < lows[i] + height * 0.015 {
                    speeds.push(-(b.pos.z - a.pos.z) / (dt * 0.25));
                }
            }
        }
        let median = |v: &mut Vec<f32>| {
            v.sort_by(f32::total_cmp);
            v.get(v.len() / 2).copied().unwrap_or(0.0)
        };
        let ground = if grounds.is_empty() { lo.y } else { median(&mut grounds) };
        let s = median(&mut speeds);
        // Standing clips shuffle a little: that's zero.
        Stride { speed: if s < height * 0.05 { 0.0 } else { s }, ground }
    }
}

/// Shortest-path normalized lerp (good enough between close keyframes).
fn nlerp(a: Quat, b: Quat, t: f32) -> Quat {
    let b = if a.dot(b) < 0.0 { -b } else { b };
    (a * (1.0 - t) + b * t).normalize()
}

/// The channel's value at `t`; `None` if it has no keys. A NaN time, or
/// one before the first key, is the first key; keys out of order don't
/// panic (they just interpolate oddly).
fn sample<T>(c: &Channel, values: &[T], t: f32, lerp: fn(T, T, f32) -> T) -> Option<T>
where
    T: Copy + std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
{
    let times = &c.times;
    let cubic = c.interpolation == Interpolation::CubicSpline;
    // Cubic splines store (in-tangent, value, out-tangent) per key.
    let value = |k: usize| if cubic { values[3 * k + 1] } else { values[k] };
    let n = times.len().min(if cubic { values.len() / 3 } else { values.len() });
    if n == 0 {
        return None;
    }
    if n == 1 || t.is_nan() || t <= times[0] {
        return Some(value(0));
    }
    if t >= times[n - 1] {
        return Some(value(n - 1));
    }
    let k = times[..n].partition_point(|&x| x <= t).saturating_sub(1).min(n - 2);
    let (t0, t1) = (times[k], times[k + 1]);
    let dt = t1 - t0;
    let u = if dt > 0.0 { (t - t0) / dt } else { 0.0 };
    Some(match c.interpolation {
        Interpolation::Step => value(k),
        Interpolation::Linear => lerp(value(k), value(k + 1), u),
        Interpolation::CubicSpline => {
            let (p0, m0) = (values[3 * k + 1], values[3 * k + 2] * dt);
            let (p1, m1) = (values[3 * k + 4], values[3 * k + 3] * dt);
            let (u2, u3) = (u * u, u * u * u);
            p0 * (2.0 * u3 - 3.0 * u2 + 1.0) + m0 * (u3 - 2.0 * u2 + u) + p1 * (-2.0 * u3 + 3.0 * u2) + m1 * (u3 - u2)
        }
    })
}

/// A skinned primitive bent by joint matrices (from [`Pose::skin_matrices`]),
/// on the CPU. Primitives without skin weights come back unchanged.
pub fn skin_mesh(prim: &Primitive, joints: &[Mat4]) -> Mesh {
    let mut mesh = prim.mesh.clone();
    let Some(weights) = &prim.skin else { return mesh };
    for (v, w) in mesh.vertices.iter_mut().zip(weights) {
        let mut m = Mat4::ZERO;
        for k in 0..4 {
            if w.weights[k] > 0.0 {
                m += joints.get(w.joints[k] as usize).copied().unwrap_or(Mat4::IDENTITY) * w.weights[k];
            }
        }
        v.pos = m.transform_point3(v.pos);
        v.normal = m.transform_vector3(v.normal).normalize_or(Vec3::Y);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fox() -> Model {
        Model::load(format!("{}/../../assets/models/fox/fox.glb", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn skinned(model: &Model) -> (usize, &Primitive) {
        let node = model.nodes.iter().find(|n| n.skin.is_some()).unwrap();
        (node.skin.unwrap(), &model.meshes[node.mesh.unwrap()].primitives[0])
    }

    #[test]
    fn rest_pose_skins_to_the_bind_mesh() {
        let fox = fox();
        let (skin, prim) = skinned(&fox);
        let m = Pose::rest(&fox).skin_matrices(&fox, skin);
        let bent = skin_mesh(prim, &m);
        let worst =
            bent.vertices.iter().zip(&prim.mesh.vertices).map(|(a, b)| a.pos.distance(b.pos)).fold(0.0, f32::max);
        // Centimetre model: within a millimetre.
        assert!(worst < 0.1, "rest pose moved a vertex by {worst}");
    }

    #[test]
    fn walk_moves_the_legs_and_loops() {
        let fox = fox();
        let (skin, prim) = skinned(&fox);
        let walk = fox.animation("Walk").unwrap();
        let at = |t: f32| skin_mesh(prim, &walk.pose(&fox, t).skin_matrices(&fox, skin));
        let a = at(0.0);
        let b = at(walk.duration * 0.5);
        let moved = a.vertices.iter().zip(&b.vertices).map(|(p, q)| p.pos.distance(q.pos)).fold(0.0, f32::max);
        assert!(moved > 5.0, "half a stride apart, a leg should move (max {moved} cm)");
        // One loop later: the same pose.
        let c = at(walk.duration);
        let back = a.vertices.iter().zip(&c.vertices).map(|(p, q)| p.pos.distance(q.pos)).fold(0.0, f32::max);
        assert!(back < 0.05, "looping: {back}");
        // Sampling in between is continuous (no jumps between frames).
        // Moving 4x shorter time moves about 4x less: no jumps anywhere
        // in the loop.
        let step = |t: f32, dt: f32| {
            let (p, q) = (at(t), at(t + dt));
            p.vertices.iter().zip(&q.vertices).map(|(p, q)| p.pos.distance(q.pos)).fold(0.0, f32::max)
        };
        for i in 0..40 {
            let t = walk.duration * i as f32 / 40.0;
            let (long, short) = (step(t, 0.004), step(t, 0.001));
            assert!(short < long * 0.5 + 0.01, "jump at {t}: {short} in 1 ms vs {long} in 4 ms");
        }
    }

    #[test]
    fn blend_goes_between_poses() {
        let fox = fox();
        let walk = fox.animation("Walk").unwrap().pose(&fox, 0.2);
        let run = fox.animation("Run").unwrap().pose(&fox, 0.2);
        let mut zero = walk.clone();
        zero.blend(&run, 0.0);
        assert_eq!(zero, walk);
        let mut one = walk.clone();
        one.blend(&run, 1.0);
        for (a, b) in one.locals.iter().zip(&run.locals) {
            assert!(a.translation.abs_diff_eq(b.translation, 1e-4));
            assert!(a.rotation.abs_diff_eq(b.rotation, 1e-4) || a.rotation.abs_diff_eq(-b.rotation, 1e-4));
        }
    }

    #[test]
    fn stride_measures_planted_feet() {
        let fox = fox();
        let speed = |m: &Model, name: &str| m.stride(m.animations.iter().position(|a| a.name == name).unwrap()).speed;
        // Centimetres per second.
        assert!((speed(&fox, "Walk") - 107.0).abs() < 8.0, "{}", speed(&fox, "Walk"));
        assert!((speed(&fox, "Run") - 238.0).abs() < 15.0, "{}", speed(&fox, "Run"));
        assert_eq!(speed(&fox, "Survey"), 0.0);
        let fig = crate::Humanoid::default().build();
        let walk = speed(&fig, "Walk");
        assert!(walk > 0.7 && walk < 1.4, "{walk}");
        assert!(speed(&fig, "Run") > walk * 2.0);
        assert_eq!(speed(&fig, "Idle"), 0.0);
        assert!(fig.stride(1).ground.abs() < 0.03);
    }

    /// Bad times or empty channels (a broken file, a NaN from a game's
    /// clock) sample as the first key or leave the node alone: no panic.
    #[test]
    fn odd_channels_and_times_dont_panic() {
        let key = |times: Vec<f32>, v: Vec<Vec3>| Channel {
            node: 0,
            interpolation: Interpolation::Linear,
            times,
            values: ChannelValues::Translation(v),
        };
        let anim = Animation {
            name: "odd".into(),
            channels: vec![key(vec![0.0, 1.0], vec![Vec3::X, Vec3::Y])],
            duration: 1.0,
            events: Vec::new(),
        };
        let mut pose = Pose { locals: vec![Transform::default()] };
        anim.sample_into(f32::NAN, &mut pose);
        assert_eq!(pose.locals[0].translation, Vec3::X);
        assert_eq!(anim.translation_at(0, f32::NAN), Some(Vec3::X));
        // Keys out of order.
        let unsorted = Animation { channels: vec![key(vec![0.5, 0.2, 0.9], vec![Vec3::X; 3])], ..anim.clone() };
        unsorted.sample_into(0.6, &mut pose);
        // No values at all: the node keeps its transform.
        let empty = Animation { channels: vec![key(vec![0.0, 1.0], vec![])], ..anim };
        let mut pose = Pose { locals: vec![Transform::default()] };
        empty.sample_into(0.5, &mut pose);
        assert_eq!(pose.locals[0], Transform::default());
    }

    #[test]
    fn cubic_spline_hits_its_keys() {
        let c = Channel {
            node: 0,
            interpolation: Interpolation::CubicSpline,
            times: vec![0.0, 1.0],
            values: ChannelValues::Translation(vec![]),
        };
        // (in, value, out) per key: 0 → 10 with flat tangents.
        let v = [Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::splat(10.0), Vec3::ZERO];
        assert_eq!(sample(&c, &v, 0.0, Vec3::lerp).unwrap(), Vec3::ZERO);
        assert_eq!(sample(&c, &v, 1.0, Vec3::lerp).unwrap(), Vec3::splat(10.0));
        let mid = sample(&c, &v, 0.5, Vec3::lerp).unwrap();
        assert!(mid.abs_diff_eq(Vec3::splat(5.0), 1e-4), "{mid}");
    }
}
