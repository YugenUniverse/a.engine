//! Joints between bodies (hinges, sliders, ropes, springs…) and planar
//! (2D) bodies.
//!
//! A joint is an entity of its own with a [`Joint`]: it names a body and
//! what it is joined to (another body, or the world), so a body can have
//! any number (a plank tied to both neighbours). Despawn it to let go.
//! Where it joins is a point in the world when it's made ([`Joint::pivot`],
//! by default the body's origin) or points on each ([`Joint::at`]); a
//! hinge's or slider's axis is a world direction when it's made. Angles
//! and offsets count from how the bodies were then.
//!
//! ```
//! use ae_physics::*;
//! use ae_world::glam::Vec3;
//! use ae_world::prelude::*;
//!
//! let mut sim = Sim::new();
//! add_physics(&mut sim);
//! // A lantern on a 1 m chain from a beam: a ball joint at the beam.
//! let lantern = sim
//!     .world
//!     .spawn((Transform::from_xyz(0.0, 2.0, 0.0), Body::Dynamic, Collider::ball(0.1)))
//!     .id();
//! sim.world.spawn(Joint::ball(lantern).pivot(Vec3::new(0.0, 3.0, 0.0)));
//! for _ in 0..120 {
//!     sim.frame(1.0 / 60.0);
//! }
//! let y = sim.world.get::<Transform>(lantern).unwrap().translation.y;
//! assert!((y - 2.0).abs() < 0.02, "hangs from the beam: {y}");
//! ```

use ae_raster::glam::{Quat, Vec3};
use ae_world::prelude::*;
use rapier3d::prelude as rp;

use crate::{Physics, from_r, from_rq, placement, pose, to_r};

/// How two bodies are joined.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointKind {
    /// Welded: they move as one.
    Fixed,
    /// Turn every way about the pivot (a chain link, a ragdoll's shoulder).
    Ball,
    /// Turn about `axis` only (a door, a wheel, a seesaw), within `limits`
    /// (radians) if given, driven by a motor if given.
    Hinge {
        /// The axis, in the body's space.
        axis: Vec3,
        /// Lowest and highest angle (radians).
        limits: Option<(f32, f32)>,
        /// What drives it.
        motor: Option<Motor>,
    },
    /// Slide along `axis` only (a drawer, a piston, a lift), within
    /// `limits` (metres) if given, driven by a motor if given.
    Slider {
        /// The axis, in the body's space.
        axis: Vec3,
        /// Lowest and highest offset (m).
        limits: Option<(f32, f32)>,
        /// What drives it.
        motor: Option<Motor>,
    },
    /// At most `length` apart, slack when nearer (a rope, a leash).
    Rope {
        /// The longest it lets them be apart (m).
        length: f32,
    },
    /// Pulled toward `rest` apart (stiffness in newtons per metre,
    /// damping in newtons per metre per second).
    Spring {
        /// The distance it pulls toward (m).
        rest: f32,
        /// Pull per metre off `rest` (N/m).
        stiffness: f32,
        /// Pull against the speed apart (N per m/s).
        damping: f32,
    },
}

/// What drives a hinge or a slider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motor {
    /// Turn (radians per second) or slide (metres per second) at `speed`,
    /// with at most `max_force` (newton metres, or newtons). Speed 0 with
    /// a small force is friction in the joint (a creaky hinge, a stiff
    /// drawer).
    Speed {
        /// Radians or metres a second.
        speed: f32,
        /// The most it pushes (N·m or N).
        max_force: f32,
    },
    /// Hold an angle or offset, as a spring (stiffness and damping per
    /// unit mass: the same for heavy and light parts).
    Hold {
        /// The angle (radians) or offset (m) held.
        target: f32,
        /// Pull toward it, per unit mass.
        stiffness: f32,
        /// Pull against the speed, per unit mass.
        damping: f32,
    },
}

/// Where a joint joins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// One point in the world when the joint is made (`None`: the body's
    /// origin).
    Pivot(Option<Vec3>),
    /// A point on the body and a point on the other (in their own spaces;
    /// in the world when joined to the world).
    Points {
        /// On the body, in its space.
        here: Vec3,
        /// On the other, in its space (or in the world).
        there: Vec3,
    },
}

/// A joint (on an entity of its own; see the module docs).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    /// The body it holds.
    pub body: Entity,
    /// The other body, or `None`: the world. (Fixed scenery, a collider
    /// without a body, counts as the world.)
    pub to: Option<Entity>,
    /// How it holds.
    pub kind: JointKind,
    /// Where.
    pub anchor: Anchor,
    /// The joined bodies still collide with each other.
    pub collide: bool,
}

impl Joint {
    /// A joint holding `body` to the world, at its origin.
    pub fn new(body: Entity, kind: JointKind) -> Self {
        Self { body, to: None, kind, anchor: Anchor::Pivot(None), collide: false }
    }

    /// `body` welded to the world (`to` for another body).
    pub fn fixed(body: Entity) -> Self {
        Self::new(body, JointKind::Fixed)
    }

    /// `body` turning every way about its origin.
    pub fn ball(body: Entity) -> Self {
        Self::new(body, JointKind::Ball)
    }

    /// `body` turning about `axis`.
    pub fn hinge(body: Entity, axis: Vec3) -> Self {
        Self::new(body, JointKind::Hinge { axis, limits: None, motor: None })
    }

    /// `body` sliding along `axis`.
    pub fn slider(body: Entity, axis: Vec3) -> Self {
        Self::new(body, JointKind::Slider { axis, limits: None, motor: None })
    }

    /// `body` at most `length` away.
    pub fn rope(body: Entity, length: f32) -> Self {
        Self::new(body, JointKind::Rope { length })
    }

    /// `body` pulled toward `rest` away.
    pub fn spring(body: Entity, rest: f32, stiffness: f32, damping: f32) -> Self {
        Self::new(body, JointKind::Spring { rest, stiffness, damping })
    }

    /// Joined to another body (not the world).
    pub fn to(self, other: Entity) -> Self {
        Self { to: Some(other), ..self }
    }

    /// Joined at this point in the world.
    pub fn pivot(self, at: Vec3) -> Self {
        Self { anchor: Anchor::Pivot(Some(at)), ..self }
    }

    /// Joined at a point on the body and one on the other (world point if
    /// joined to the world).
    pub fn at(self, here: Vec3, there: Vec3) -> Self {
        Self { anchor: Anchor::Points { here, there }, ..self }
    }

    /// Limits of a hinge (radians) or slider (metres); nothing for others.
    pub fn limits(mut self, lo: f32, hi: f32) -> Self {
        if let JointKind::Hinge { limits, .. } | JointKind::Slider { limits, .. } = &mut self.kind {
            *limits = Some((lo.min(hi), hi.max(lo)));
        }
        self
    }

    /// A motor on a hinge or slider; nothing for others.
    pub fn motor(mut self, m: Motor) -> Self {
        if let JointKind::Hinge { motor, .. } | JointKind::Slider { motor, .. } = &mut self.kind {
            *motor = Some(m);
        }
        self
    }

    /// The joined bodies still collide with each other.
    pub fn colliding(self) -> Self {
        Self { collide: true, ..self }
    }
}

/// A body kept to its plane (z stays put) turning only about z: 2D
/// physics in the same world, with the same colliders, queries and
/// characters. (Put it on bodies and characters; give them flat shapes,
/// [`Collider::rect`](crate::Collider::rect) and friends, or any shape.)
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Planar;

/// A joint as it was made: its handle, bodies and frames (kept, so a
/// change of motor or limits doesn't re-measure angles from the pose now).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Made {
    handle: rp::ImpulseJointHandle,
    joint: Joint,
    b1: rp::RigidBodyHandle,
    b2: rp::RigidBodyHandle,
    frame1: rp::Pose,
    frame2: rp::Pose,
    planar: bool,
}

/// The rapier joint for `kind` between local frames `f1` and `f2`.
/// `planar`: between planar bodies (or one and the world), with frames from
/// [`world_frame`]'s planar layout.
fn generic(kind: &JointKind, f1: rp::Pose, f2: rp::Pose, collide: bool, planar: bool) -> rp::GenericJoint {
    let motorize = |j: &mut rp::GenericJoint, axis: rp::JointAxis, m: &Motor| match *m {
        Motor::Speed { speed, max_force } => {
            // A stiff damper toward the speed: the force cap is what limits
            // it (a soft one sags under load: gravity held a lift a third
            // of a metre per second slow).
            j.set_motor_velocity(axis, speed, 1000.0);
            j.set_motor_max_force(axis, max_force);
        }
        Motor::Hold { target, stiffness, damping } => {
            j.set_motor_position(axis, target, stiffness, damping);
        }
    };
    let mut j: rp::GenericJoint = match kind {
        JointKind::Fixed => rp::FixedJointBuilder::new().build().into(),
        JointKind::Ball => rp::SphericalJointBuilder::new().build().into(),
        JointKind::Hinge { limits, motor, .. } => {
            let mut j: rp::GenericJoint = rp::RevoluteJointBuilder::new(rp::Vector::X).build().into();
            if let Some((lo, hi)) = limits {
                j.set_limits(rp::JointAxis::AngX, [*lo, *hi]);
            }
            if let Some(m) = motor {
                motorize(&mut j, rp::JointAxis::AngX, m);
            }
            j
        }
        JointKind::Slider { limits, motor, .. } => {
            let mut j: rp::GenericJoint = rp::PrismaticJointBuilder::new(rp::Vector::X).build().into();
            if let Some((lo, hi)) = limits {
                j.set_limits(rp::JointAxis::LinX, [*lo, *hi]);
            }
            if let Some(m) = motor {
                motorize(&mut j, rp::JointAxis::LinX, m);
            }
            j
        }
        JointKind::Rope { length } => rp::RopeJointBuilder::new(length.max(1e-4)).build().into(),
        JointKind::Spring { rest, stiffness, damping } => {
            rp::SpringJointBuilder::new(*rest, *stiffness, *damping).build().into()
        }
    };
    // Between planar bodies the joint locks only what the plane leaves
    // free: locking what both bodies already can't do (z, turns about x
    // and y) leaves the solver no mass to work with, and the joint
    // explodes. (Planar frames: x along world z for hinges and welds, so
    // turning about z is about x; along the axis for sliders, z along
    // world z.)
    if planar {
        use rp::JointAxesMask as M;
        match kind {
            JointKind::Fixed => j.locked_axes = M::LIN_Y | M::LIN_Z | M::ANG_X,
            JointKind::Ball | JointKind::Hinge { .. } => j.locked_axes = M::LIN_Y | M::LIN_Z,
            JointKind::Slider { .. } => j.locked_axes = M::LIN_Y | M::ANG_Z,
            JointKind::Rope { .. } | JointKind::Spring { .. } => {}
        }
    }
    j.set_local_frame1(f1);
    j.set_local_frame2(f2);
    j.set_contacts_enabled(collide);
    j
}

/// The joint's frame in the world: at `at`, its x along the axis. Planar:
/// x along world z (y, z along world x, y), or for a slider x along its
/// axis in the plane and z along world z.
fn world_frame(kind: &JointKind, at: Vec3, planar: bool) -> rp::Pose {
    use ae_raster::glam::Mat3;
    if planar {
        let rot = match kind {
            JointKind::Slider { axis, .. } => {
                let x = Vec3::new(axis.x, axis.y, 0.0).normalize_or(Vec3::X);
                Quat::from_mat3(&Mat3::from_cols(x, Vec3::Z.cross(x), Vec3::Z))
            }
            _ => Quat::from_mat3(&Mat3::from_cols(Vec3::Z, Vec3::X, Vec3::Y)),
        };
        return pose(at, rot);
    }
    let axis = match kind {
        JointKind::Hinge { axis, .. } | JointKind::Slider { axis, .. } => axis.normalize_or(Vec3::X),
        _ => Vec3::X,
    };
    let rot = from_rq(rp::GenericJoint::complete_ang_frame(to_r(axis)));
    pose(at, rot)
}

impl Physics {
    /// The body for `e` and its pose: its own, or the shared fixed one
    /// (the world, at the origin) for `None` or scenery.
    fn joint_body(&mut self, world: &World, e: Option<Entity>) -> (rp::RigidBodyHandle, rp::Pose) {
        if let Some(e) = e
            && let Some(&h) = self.bodies.get(&e)
        {
            let p =
                self.world.bodies.get(h).map_or_else(|| pose(placement(world, e).0, Quat::IDENTITY), |b| *b.position());
            return (h, p);
        }
        let h = *self.ground.get_or_insert_with(|| self.world.insert_body(rp::RigidBodyBuilder::fixed().build()));
        (h, rp::Pose::IDENTITY)
    }

    /// Make, change and drop the rapier joints for `Joint` entities.
    pub(crate) fn sync_joints(&mut self, world: &mut World) {
        let mut q = world.query::<(Entity, &Joint)>();
        let now: Vec<(Entity, Joint)> = q.iter(world).map(|(e, j)| (e, *j)).collect();
        // Gone: the entity or its Joint, or rapier dropped it with a body.
        let alive: std::collections::HashSet<Entity> = now.iter().map(|(e, _)| *e).collect();
        let stale: Vec<Entity> = self
            .joints
            .iter()
            .filter(|(e, m)| !alive.contains(e) || self.world.impulse_joints.get(m.handle).is_none())
            .map(|(e, _)| *e)
            .collect();
        for e in stale {
            if let Some(m) = self.joints.remove(&e) {
                self.world.remove_impulse_joint(m.handle);
            }
        }
        for (e, j) in now {
            if let Some(m) = self.joints.get_mut(&e) {
                if m.joint == j {
                    continue;
                }
                if (m.joint.body, m.joint.to, m.joint.anchor) == (j.body, j.to, j.anchor) {
                    // A new motor, limits or collide: same frames.
                    let data = generic(&j.kind, m.frame1, m.frame2, j.collide, m.planar);
                    if let Some(ij) = self.world.impulse_joints.get_mut(m.handle, true) {
                        ij.data = data;
                    }
                    m.joint = j;
                    continue;
                }
                let m = self.joints.remove(&e).expect("just found");
                self.world.remove_impulse_joint(m.handle);
            }
            // (Bodies not made yet: tried again next step.)
            if !self.bodies.contains_key(&j.body) {
                continue;
            }
            // rapier measures the second body from the first: the base (the
            // other body, or the world) first, so offsets and limits are the
            // body's.
            let (b1, p1) = self.joint_body(world, j.to);
            let (b2, p2) = self.joint_body(world, Some(j.body));
            // Scenery (a collider alone) counts as the world: its points
            // are where it is placed.
            let scenery = j.to.filter(|t| !self.bodies.contains_key(t)).map(|t| placement(world, t));
            // World points on the base (1) and the body (2).
            let (w1, w2) = match j.anchor {
                Anchor::Pivot(at) => {
                    let p = at.unwrap_or_else(|| from_r(p2.translation));
                    (p, p)
                }
                Anchor::Points { here, there } => {
                    let there = match scenery {
                        Some((t, r, s)) => t + r * (there * s),
                        None => from_r(p1.transform_point(to_r(there))),
                    };
                    (there, from_r(p2.transform_point(to_r(here))))
                }
            };
            // Planar: the body is, and so is the other (or it's the world or
            // scenery).
            let flat = |e: Entity| world.get::<Planar>(e).is_some();
            let planar = flat(j.body) && j.to.is_none_or(|t| flat(t) || !self.bodies.contains_key(&t));
            let frame1 = p1.inverse() * world_frame(&j.kind, w1, planar);
            let frame2 = p2.inverse() * world_frame(&j.kind, w2, planar);
            let handle = self.world.insert_impulse_joint(b1, b2, generic(&j.kind, frame1, frame2, j.collide, planar));
            self.joints.insert(e, Made { handle, joint: j, b1, b2, frame1, frame2, planar });
        }
    }

    /// Where a joint is: a hinge's angle (radians), a slider's offset
    /// (metres) from where they were joined; for the others the distance
    /// between their points.
    pub fn joint_position(&self, joint: Entity) -> Option<f32> {
        let m = self.joints.get(&joint)?;
        let pose_of = |h| self.world.bodies.get(h).map_or(rp::Pose::IDENTITY, |b| *b.position());
        let (f1, f2) = (pose_of(m.b1) * m.frame1, pose_of(m.b2) * m.frame2);
        Some(match m.joint.kind {
            JointKind::Hinge { .. } => {
                // The turn of frame 2 from frame 1, about the frames' x (the
                // hinge axis).
                let q = from_rq(f1.rotation).inverse() * from_rq(f2.rotation);
                let a = 2.0 * q.x.atan2(q.w);
                (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
            }
            JointKind::Slider { .. } => {
                let axis = from_rq(f1.rotation) * Vec3::X;
                (from_r(f2.translation) - from_r(f1.translation)).dot(axis)
            }
            _ => from_r(f2.translation).distance(from_r(f1.translation)),
        })
    }
}
