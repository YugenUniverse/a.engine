//! Drawing a world with `ae_gpu3d`: entities with a [`MeshDraw`] are
//! drawn where their [`GlobalTransform`] puts them, entities with a
//! [`LightSource`] light the scene from there.

use ae_gpu3d::{Gpu3D, MeshId};
use ae_raster::glam::Mat4;
use ae_raster::{Light, Material};
use bevy_ecs::prelude::*;

use crate::{GlobalTransform, Transform};

/// A mesh drawn at the entity, in a material.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(Transform)]
pub struct MeshDraw {
    pub mesh: MeshId,
    pub material: Material,
}

impl MeshDraw {
    pub fn new(mesh: MeshId, material: Material) -> Self {
        Self { mesh, material }
    }
}

/// A light carried by the entity: a point light sits at the entity
/// (its `pos` is an offset in the entity's frame), a directional one
/// turns with it (its `dir` is in the entity's frame).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(Transform)]
pub struct LightSource(pub Light);

/// Not drawn, nor anything under it (its children, theirs…); its lights
/// are off.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hidden;

/// What [`draw_world`] queued.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldDraws {
    pub meshes: usize,
    pub lights: usize,
}

/// Queue every visible [`MeshDraw`] into `g`, and add every visible
/// [`LightSource`] to `g.lights` (after what's there: set the scene's
/// own lights first). Meshes with the same mesh and material go in one
/// instanced draw. Call between `g.begin` and rendering, after the
/// world's transforms are propagated (`Sim::frame` does it).
pub fn draw_world(world: &mut World, g: &mut Gpu3D) -> WorldDraws {
    let mut visible = Vec::new();
    let mut roots = world.query_filtered::<Entity, (With<Transform>, Without<ChildOf>, Without<Hidden>)>();
    let mut stack: Vec<Entity> = roots.iter(world).collect();
    let mut nodes = world.query_filtered::<(Entity, Option<&Children>), Without<Hidden>>();
    while let Some(e) = stack.pop() {
        let Ok((e, children)) = nodes.get(world, e) else { continue };
        visible.push(e);
        if let Some(children) = children {
            stack.extend(children.iter());
        }
    }

    let mut out = WorldDraws::default();
    let mut groups: Vec<(MeshId, Material, Vec<Mat4>)> = Vec::new();
    for &e in &visible {
        let Some(global) = world.get::<GlobalTransform>(e) else { continue };
        if let Some(d) = world.get::<MeshDraw>(e) {
            match groups.iter_mut().find(|(m, mat, _)| *m == d.mesh && *mat == d.material) {
                Some(group) => group.2.push(global.0),
                None => groups.push((d.mesh, d.material, vec![global.0])),
            }
            out.meshes += 1;
        }
        if let Some(LightSource(light)) = world.get::<LightSource>(e) {
            g.lights.push(match *light {
                Light::Point { pos, color, range } => Light::Point { pos: global.transform_point(pos), color, range },
                Light::Directional { dir, color } => {
                    Light::Directional { dir: global.transform_vector(dir).normalize_or(dir), color }
                }
            });
            out.lights += 1;
        }
    }
    for (mesh, material, at) in &groups {
        g.draw_instanced(*mesh, at, material);
    }
    out
}
