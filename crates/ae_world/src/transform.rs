//! Where things are: a local [`Transform`] relative to the parent (the
//! `ChildOf` relationship), and the [`GlobalTransform`] it adds up to in
//! the world, computed once a frame by [`propagate`].

use ae_raster::glam::{Mat4, Quat, Vec3};
use bevy_ecs::prelude::*;

/// Position, rotation and scale relative to the parent (or the world,
/// for an entity without a `ChildOf`). Adding one adds a
/// [`GlobalTransform`] too.
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[require(GlobalTransform)]
#[serde(default)]
pub struct Transform {
    // Saved files leave out the parts at their defaults.
    #[serde(skip_serializing_if = "is_zero")]
    /// Where, relative to the parent.
    pub translation: Vec3,
    #[serde(skip_serializing_if = "is_identity")]
    /// Turned how.
    pub rotation: Quat,
    #[serde(skip_serializing_if = "is_one")]
    /// Scaled how.
    pub scale: Vec3,
}

fn is_zero(v: &Vec3) -> bool {
    *v == Vec3::ZERO
}

fn is_identity(q: &Quat) -> bool {
    *q == Quat::IDENTITY
}

fn is_one(v: &Vec3) -> bool {
    *v == Vec3::ONE
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    /// At the parent's origin, unturned, unscaled.
    pub const IDENTITY: Self = Self { translation: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE };

    /// At (x, y, z).
    pub fn from_xyz(x: f32, y: f32, z: f32) -> Self {
        Self::from_translation(Vec3::new(x, y, z))
    }

    /// At `translation`.
    pub fn from_translation(translation: Vec3) -> Self {
        Self { translation, ..Self::IDENTITY }
    }

    /// Turned by `rotation`.
    pub fn from_rotation(rotation: Quat) -> Self {
        Self { rotation, ..Self::IDENTITY }
    }

    /// Scaled by `scale`.
    pub fn from_scale(scale: Vec3) -> Self {
        Self { scale, ..Self::IDENTITY }
    }

    /// From a matrix made of translation, rotation and scale (no shear).
    pub fn from_matrix(m: Mat4) -> Self {
        let (scale, rotation, translation) = m.to_scale_rotation_translation();
        Self { translation, rotation, scale }
    }

    /// The same, at `translation`.
    pub fn with_translation(self, translation: Vec3) -> Self {
        Self { translation, ..self }
    }

    /// The same, turned by `rotation`.
    pub fn with_rotation(self, rotation: Quat) -> Self {
        Self { rotation, ..self }
    }

    /// The same, scaled by `scale`.
    pub fn with_scale(self, scale: Vec3) -> Self {
        Self { scale, ..self }
    }

    /// Turned so its forward (-Z) points at `target`, `up` keeping it
    /// upright (the same convention as the camera).
    pub fn looking_at(self, target: Vec3, up: Vec3) -> Self {
        let f = (target - self.translation).normalize_or_zero();
        if f == Vec3::ZERO {
            return self;
        }
        let r = f.cross(up).normalize_or(Vec3::X);
        let u = r.cross(f);
        let rotation = Quat::from_mat3(&ae_raster::glam::Mat3::from_cols(r, u, -f));
        Self { rotation, ..self }
    }

    /// As a matrix: scale, then rotation, then translation.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    /// A point from its space to the parent's.
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.translation + self.rotation * (self.scale * p)
    }

    /// -Z, the way it faces.
    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::NEG_Z
    }

    /// +X, its right.
    pub fn right(&self) -> Vec3 {
        self.rotation * Vec3::X
    }

    /// +Y, its up.
    pub fn up(&self) -> Vec3 {
        self.rotation * Vec3::Y
    }

    /// Moves it by `by`.
    pub fn translate(&mut self, by: Vec3) {
        self.translation += by;
    }

    /// Turn around its own position (`by` applied after the current
    /// rotation, in the parent's frame).
    pub fn rotate(&mut self, by: Quat) {
        self.rotation = (by * self.rotation).normalize();
    }

    /// Turn around one of its own axes (`axis` in its own frame, radians).
    pub fn rotate_local(&mut self, axis: Vec3, angle: f32) {
        self.rotation = (self.rotation * Quat::from_axis_angle(axis, angle)).normalize();
    }

    /// Turns around its own X axis (pitch).
    pub fn rotate_local_x(&mut self, angle: f32) {
        self.rotate_local(Vec3::X, angle);
    }

    /// Turn around its own Y axis (yaw).
    pub fn rotate_local_y(&mut self, angle: f32) {
        self.rotate_local(Vec3::Y, angle);
    }

    /// Turns around its own Z axis (roll).
    pub fn rotate_local_z(&mut self, angle: f32) {
        self.rotate_local(Vec3::Z, angle);
    }

    /// Between `self` (t = 0) and `to` (t = 1): positions and scales
    /// straight, rotations along the shorter arc.
    pub fn lerp(&self, to: &Transform, t: f32) -> Transform {
        Transform {
            translation: self.translation.lerp(to.translation, t),
            rotation: self.rotation.slerp(to.rotation, t),
            scale: self.scale.lerp(to.scale, t),
        }
    }
}

/// The world matrix: the transforms of the entity and all its parents,
/// multiplied. Written by [`propagate`] (in `Sim`, after each frame's
/// systems), so systems see last frame's value; read it to draw.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct GlobalTransform(pub Mat4);

impl Default for GlobalTransform {
    fn default() -> Self {
        Self(Mat4::IDENTITY)
    }
}

impl GlobalTransform {
    /// As a matrix.
    pub fn matrix(&self) -> Mat4 {
        self.0
    }

    /// Where it is in the world.
    pub fn translation(&self) -> Vec3 {
        self.0.w_axis.truncate()
    }

    /// A point from its space to the world.
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.0.transform_point3(p)
    }

    /// A direction from its space to the world (scaled, not moved).
    pub fn transform_vector(&self, v: Vec3) -> Vec3 {
        self.0.transform_vector3(v)
    }

    /// As a translation, rotation and scale (a shear is lost).
    pub fn to_transform(&self) -> Transform {
        Transform::from_matrix(self.0)
    }
}

/// Moved by the fixed-step simulation and drawn smoothly between steps:
/// remembers the transform before the last step, and [`propagate`] draws
/// it between that and the current one by `Time::alpha` (simulation at
/// 30 Hz still moves at the screen's rate). Call [`Interpolated::snap`]
/// after a jump (a teleport) so it doesn't slide there.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Interpolated {
    pub(crate) prev: Option<Transform>,
}

impl Interpolated {
    /// Start drawing from the current transform (no slide from the old).
    pub fn snap(&mut self) {
        self.prev = None;
    }

    /// The transform drawn at `alpha` (0 = before the last step, 1 = now).
    pub fn at(&self, now: &Transform, alpha: f32) -> Transform {
        match &self.prev {
            Some(p) => p.lerp(now, alpha),
            None => *now,
        }
    }
}

/// Remember each interpolated transform before a fixed step moves it.
pub fn remember_previous(mut q: Query<(&Transform, &mut Interpolated)>) {
    for (t, mut i) in &mut q {
        // (Only when it moved: a resting entity stays unchanged, so
        // `propagate` can skip it.)
        if i.prev != Some(*t) {
            i.prev = Some(*t);
        }
    }
}

/// What `propagate` reads per entity.
type Node = (
    &'static Transform,
    Option<&'static Interpolated>,
    Option<&'static Children>,
    Option<&'static crate::ground::OnGround>,
);

/// What makes an entity's subtree need its transforms computed again.
type Moved = Or<(
    Changed<Transform>,
    Changed<ChildOf>,
    Changed<Children>,
    Changed<crate::ground::OnGround>,
    // (Added counts as changed: new entities are in.)
    Changed<Interpolated>,
)>;

/// `propagate`'s memory between frames.
#[derive(Default)]
pub struct PropagateState {
    roots: std::collections::HashSet<Entity>,
    order: Vec<Entity>,
    written: Vec<Vec<(Entity, Mat4)>>,
}

/// Compute every [`GlobalTransform`] from the roots down: a child's is
/// its parent's times its own. Interpolated entities use their drawn
/// transform at `Time::alpha`. A child without a `Transform` cuts its
/// subtree off (left where it was).
///
/// Only trees with something changed in them are computed (a moved,
/// added, re-parented or leaned entity, a changed child list, or one
/// still sliding between steps), and separate trees on several threads
/// (`ae_core::jobs`).
#[allow(clippy::too_many_arguments)]
pub fn propagate(
    time: Option<Res<crate::Time>>,
    roots: Query<(), (With<Transform>, Without<ChildOf>)>,
    nodes: Query<Node>,
    parents: Query<&ChildOf>,
    moved: Query<Entity, Moved>,
    sliding: Query<(Entity, &Transform, &Interpolated)>,
    mut unparented: RemovedComponents<ChildOf>,
    mut unleaned: RemovedComponents<crate::ground::OnGround>,
    mut unsmoothed: RemovedComponents<Interpolated>,
    mut globals: Query<&mut GlobalTransform>,
    mut state: Local<PropagateState>,
) {
    let alpha = time.map_or(1.0, |t| t.alpha());
    let state = &mut *state;
    // The roots of every tree with a change in it.
    state.roots.clear();
    let mut mark = |mut e: Entity| {
        // (Up through the parents; a loop of parents can't hang it.)
        for _ in 0..1024 {
            match parents.get(e) {
                Ok(p) => e = p.parent(),
                Err(_) => break,
            }
        }
        if roots.contains(e) {
            state.roots.insert(e);
        }
    };
    moved.iter().for_each(&mut mark);
    // (Losing a parent, a lean or smoothing moves an entity too.)
    unparented.read().chain(unleaned.read()).chain(unsmoothed.read()).for_each(&mut mark);
    for (e, t, i) in &sliding {
        if i.prev.is_some_and(|p| p != *t) {
            mark(e);
        }
    }
    state.order.clear();
    state.order.extend(state.roots.iter().copied());
    // Each tree from its root down (read only), then written back.
    let tree = |root: &Entity| {
        let mut out = Vec::new();
        let mut stack = vec![(*root, Mat4::IDENTITY)];
        while let Some((e, parent)) = stack.pop() {
            let Ok((t, interp, children, on_ground)) = nodes.get(e) else { continue };
            let mut local = match interp {
                Some(i) => i.at(t, alpha),
                None => *t,
            };
            // Leaned to the slope (world transform only; see `OnGround`).
            if let Some(on) = on_ground {
                local.rotation = on.lean * local.rotation;
            }
            let m = parent * local.matrix();
            out.push((e, m));
            if let Some(children) = children {
                stack.extend(children.iter().map(|c| (c, m)));
            }
        }
        out
    };
    state.written = if state.order.len() >= 64 {
        // Trees in groups, so each job has some work.
        let groups: Vec<&[Entity]> =
            state.order.chunks(state.order.len().div_ceil(ae_core::jobs::threads() * 4)).collect();
        ae_core::jobs::map(&groups, |g| g.iter().flat_map(tree).collect())
    } else {
        state.order.iter().map(tree).collect()
    };
    ae_profile::value("transforms computed", state.written.iter().map(Vec::len).sum::<usize>() as f64);
    for (e, m) in state.written.iter().flatten() {
        if let Ok(mut global) = globals.get_mut(*e)
            && global.0 != *m
        {
            global.0 = *m;
        }
    }
}

/// The world transform of `entity` now, computed through its parents
/// (for gameplay that can't wait for this frame's propagation).
pub fn world_transform(world: &World, entity: Entity) -> Option<Mat4> {
    let local = |e: Entity| {
        let mut t = *world.get::<Transform>(e)?;
        if let Some(on) = world.get::<crate::ground::OnGround>(e) {
            t.rotation = on.lean * t.rotation;
        }
        Some(t.matrix())
    };
    let mut m = local(entity)?;
    let mut at = entity;
    while let Some(parent) = world.get::<ChildOf>(at).map(|c| c.parent()) {
        m = local(parent)? * m;
        at = parent;
    }
    Some(m)
}
