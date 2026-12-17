//! Perception: sight cones with a line of sight, hearing, and memory.

use ae_physics::{Physics, PhysicsStep};
use ae_world::bevy_ecs::message::{Message, MessageReader};
use ae_world::glam::Vec3;
use ae_world::prelude::*;

/// What a creature can notice. Its eyes are `eye` above its `Transform`
/// (feet), looking along `look` (world space; zero: the way its transform
/// faces, -Z).
#[derive(Component, Clone, Copy, Debug)]
#[require(Perception)]
pub struct Senses {
    /// How far it sees (m).
    pub range: f32,
    /// Its field of view, edge to edge (radians).
    pub fov: f32,
    /// Within this it notices things all round, unseen or not (m): what
    /// brushes past it.
    pub near: f32,
    /// Eye height above its `Transform` (m): where sight starts.
    pub eye: f32,
    /// Where it looks, in the world (zero: where its `Transform` faces).
    pub look: Vec3,
    /// How long it remembers what it no longer sees or hears (s).
    pub memory: f32,
    /// Its hearing: noises are heard within their loudness times this.
    pub hearing: f32,
}

impl Default for Senses {
    fn default() -> Self {
        Self {
            range: 15.0,
            fov: 120f32.to_radians(),
            near: 1.5,
            eye: 1.6,
            look: Vec3::ZERO,
            memory: 10.0,
            hearing: 1.0,
        }
    }
}

/// Something creatures can see: its middle is `height` above its
/// `Transform` (what sight aims at).
#[derive(Component, Clone, Copy, Debug)]
pub struct Noticeable {
    /// Its middle above its `Transform` (m).
    pub height: f32,
}

impl Default for Noticeable {
    fn default() -> Self {
        Self { height: 1.0 }
    }
}

/// A sound: heard by creatures within `loudness` metres (times their
/// hearing). Send it as a message (`Messages<Noise>`).
#[derive(Message, Clone, Copy, Debug)]
pub struct Noise {
    /// Where it was made.
    pub at: Vec3,
    /// How far it carries (m) to a creature of hearing 1.
    pub loudness: f32,
    /// Who made it (heard as them; `None`: a sound with no one behind it).
    pub source: Option<Entity>,
}

/// One thing a creature knows about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sighting {
    /// What it is (`None`: a noise with no source).
    pub entity: Option<Entity>,
    /// Where it was last seen or heard (its feet).
    pub at: Vec3,
    /// In sight now.
    pub seen: bool,
    /// Heard this step.
    pub heard: bool,
    /// Seconds since last seen or heard (0 while in sight).
    pub ago: f32,
}

/// What a creature knows (kept up by [`add_perception`]).
#[derive(Component, Clone, Debug, Default)]
pub struct Perception {
    /// What it has seen or heard and still remembers.
    pub known: Vec<Sighting>,
}

impl Perception {
    /// What it knows of `e`.
    pub fn of(&self, e: Entity) -> Option<&Sighting> {
        self.known.iter().find(|s| s.entity == Some(e))
    }

    /// Whether `e` is in sight now.
    pub fn sees(&self, e: Entity) -> bool {
        self.of(e).is_some_and(|s| s.seen)
    }

    fn note(&mut self, entity: Option<Entity>, at: Vec3, seen: bool) {
        let found = match entity {
            Some(_) => self.known.iter_mut().find(|s| s.entity == entity),
            // Unknown sources: one memory per place (within 2 m).
            None => self.known.iter_mut().find(|s| s.entity.is_none() && s.at.distance(at) < 2.0),
        };
        match found {
            Some(s) => {
                s.at = at;
                s.ago = 0.0;
                s.seen |= seen;
                s.heard |= !seen;
            }
            None => self.known.push(Sighting { entity, at, seen, heard: !seen, ago: 0.0 }),
        }
    }
}

/// Add perception to a sim (after [`ae_physics::add_physics`]): [`Noise`]
/// messages, and senses updated after each physics step.
pub fn add_perception(sim: &mut Sim) {
    sim.add_message::<Noise>();
    sim.add_fixed(perceive.after(PhysicsStep));
}

/// Whether a creature with `senses` standing at `feet` sees a point `to`
/// (its distance, the cone, and nothing solid between, `skip`ped
/// entities aside).
pub fn can_see(phys: &Physics, senses: &Senses, feet: Vec3, facing: Vec3, to: Vec3, skip: &[Entity]) -> bool {
    let eye = feet + Vec3::Y * senses.eye;
    let d = to - eye;
    let dist = d.length();
    if dist > senses.range {
        return false;
    }
    let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z).normalize_or_zero();
    // Within `near` all round; beyond, within the cone (across: the cone
    // is about where it turns its head, not up and down).
    let inside_near = Vec3::new(d.x, 0.0, d.z).length() <= senses.near;
    if !inside_near && flat(d).dot(flat(facing)) < (senses.fov / 2.0).cos() {
        return false;
    }
    if inside_near {
        return true;
    }
    phys.ray(eye, d, dist, skip).is_none()
}

fn perceive(
    time: Res<Time>,
    phys: Res<Physics>,
    mut noises: MessageReader<Noise>,
    targets: Query<(Entity, &Transform, &Noticeable)>,
    mut creatures: Query<(Entity, &Transform, &Senses, &mut Perception)>,
) {
    let dt = time.delta();
    let heard: Vec<Noise> = noises.read().copied().collect();
    let seen: Vec<(Entity, Vec3, f32)> = targets.iter().map(|(e, t, n)| (e, t.translation, n.height)).collect();
    for (me, t, senses, mut p) in &mut creatures {
        for s in &mut p.known {
            s.ago += dt;
            s.seen = false;
            s.heard = false;
        }
        let feet = t.translation;
        let facing = if senses.look.length_squared() > 1e-6 { senses.look } else { t.forward() };
        for &(e, at, height) in &seen {
            if e == me {
                continue;
            }
            if can_see(&phys, senses, feet, facing, at + Vec3::Y * height, &[me, e]) {
                p.note(Some(e), at, true);
            }
        }
        for n in &heard {
            if n.source == Some(me) {
                continue;
            }
            if feet.distance(n.at) <= n.loudness * senses.hearing {
                p.note(n.source, n.at, false);
            }
        }
        let memory = senses.memory;
        p.known.retain(|s| s.ago <= memory);
    }
}
