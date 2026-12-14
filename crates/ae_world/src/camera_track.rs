//! Camera moves laid out in the world: a [`CameraTrack`] entity with
//! [`CameraKey`] entities under it, each key a pose (its transform: where
//! the camera is and which way it looks) at a time. Saved in scenes, so an
//! editor places and times them like anything else (moved with gizmos,
//! changed in an inspector, undone) and the game plays them with
//! [`CameraTrack::path`] (an intro fly-over, a cutscene, a level's tour).

use ae_raster::glam::{Quat, Vec3};
use ae_raster::{Camera3D, CameraPath, Projection, ShotKey};
use bevy_ecs::prelude::*;

use crate::{Transform, world_transform};

/// A camera move: the [`CameraKey`]s under this entity, in time order.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[require(Transform)]
#[serde(default)]
pub struct CameraTrack {
    /// Round and round: back to the first key this many seconds after the last.
    pub looped: Option<f32>,
}

/// A pose on a [`CameraTrack`]: the camera at the key's position, looking
/// along its forward (-z), `focus` metres to the point it looks at.
#[derive(Component, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[require(Transform)]
#[serde(default)]
pub struct CameraKey {
    /// Seconds from the track's start.
    pub time: f32,
    /// Vertical field of view, degrees.
    pub fov: f32,
    /// Degrees, positive clockwise as seen.
    pub roll: f32,
    /// How far ahead the looked-at point is (the curve eases between
    /// these points, so a far focus turns the view gently).
    pub focus: f32,
}

impl Default for CameraKey {
    fn default() -> Self {
        Self { time: 0.0, fov: 60.0, roll: 0.0, focus: 8.0 }
    }
}

impl CameraKey {
    /// The rotation that looks the way `cam` does (its yaw and pitch).
    pub fn rotation_of(cam: &Camera3D) -> Quat {
        Quat::from_rotation_y(-cam.yaw) * Quat::from_rotation_x(cam.pitch)
    }

    /// A key at `time` taking `cam`'s view, its focus `focus` ahead: the
    /// key and the transform to give its entity (in the world: under a
    /// moved track, turn it into the track's space).
    pub fn from_camera(cam: &Camera3D, time: f32, focus: f32) -> (CameraKey, Transform) {
        let fov = match cam.projection {
            Projection::Perspective { fov_y } => fov_y.to_degrees(),
            Projection::Orthographic { .. } => 60.0,
        };
        let key = CameraKey { time, fov, roll: cam.roll.to_degrees(), focus };
        (key, Transform::from_translation(cam.position).with_rotation(Self::rotation_of(cam)))
    }
}

impl CameraTrack {
    /// The keys under `track`, in time order.
    pub fn keys(world: &World, track: Entity) -> Vec<Entity> {
        let mut keys: Vec<(f32, Entity)> = world
            .get::<Children>(track)
            .into_iter()
            .flat_map(|c| c.iter())
            .filter_map(|e| Some((world.get::<CameraKey>(e)?.time, e)))
            .collect();
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        keys.into_iter().map(|k| k.1).collect()
    }

    /// The move as a [`CameraPath`] (play it with `path.apply(time, cam)`).
    pub fn path(world: &World, track: Entity) -> CameraPath {
        let mut path = CameraPath::new();
        for e in Self::keys(world, track) {
            let (Some(k), Some(m)) = (world.get::<CameraKey>(e), world_transform(world, e)) else { continue };
            let position = m.w_axis.truncate();
            let forward = m.transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
            path = path.with(ShotKey {
                time: k.time,
                position,
                target: position + forward * k.focus.max(0.01),
                fov_y: k.fov.clamp(1.0, 170.0).to_radians(),
                roll: k.roll.to_radians(),
            });
        }
        match world.get::<CameraTrack>(track).and_then(|t| t.looped) {
            Some(gap) => path.looped(gap),
            None => path,
        }
    }
}
