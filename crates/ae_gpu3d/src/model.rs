//! Models on the GPU: a glTF [`Model`] uploaded once (meshes, textures,
//! materials), drawn with a placement and an optional restyle.

use ae_asset::{Model, Pose, skin_mesh};
use ae_raster::glam::Mat4;
use ae_raster::{Material, TextureId};

use crate::{Gpu3D, MeshId};

/// A model living on the GPU (see [`Gpu3D::upload_model`]).
#[derive(Clone, Debug)]
pub struct GpuModel {
    /// Per node with a mesh: its model-space transform at rest and its
    /// primitives (mesh and material, texture assigned).
    parts: Vec<(Mat4, Vec<(MeshId, Material)>)>,
    /// Per part: the node and its skin (if skinned) and mesh.
    nodes: Vec<(usize, Option<usize>, usize)>,
}

impl GpuModel {
    /// Number of primitives drawn per [`Gpu3D::draw_model`].
    pub fn primitive_count(&self) -> usize {
        self.parts.iter().map(|(_, p)| p.len()).sum()
    }
}

impl Gpu3D {
    /// Upload a model's meshes and textures. Skinned meshes are drawn in
    /// their bind pose (as modelled).
    pub fn upload_model(&mut self, model: &Model) -> GpuModel {
        let textures: Vec<TextureId> = model.textures.iter().map(|t| self.add_texture(t)).collect();
        let meshes: Vec<Vec<(MeshId, Material)>> = model
            .meshes
            .iter()
            .map(|m| {
                m.primitives
                    .iter()
                    .map(|p| {
                        let material = match p.material.and_then(|i| model.materials.get(i)) {
                            Some(mm) => {
                                Material { texture: mm.texture.and_then(|t| textures.get(t).copied()), ..mm.material }
                            }
                            None => Material::default(),
                        };
                        (self.upload(&p.mesh), material)
                    })
                    .collect()
            })
            .collect();
        let world = model.world_transforms();
        let mut parts = Vec::new();
        let mut nodes = Vec::new();
        for (i, n) in model.nodes.iter().enumerate() {
            let Some(m) = n.mesh.filter(|&m| m < meshes.len()) else { continue };
            // Every node gets its own GPU meshes: posing one bends only it.
            let prims = if nodes.iter().any(|&(_, _, used)| used == m) {
                model.meshes[m]
                    .primitives
                    .iter()
                    .zip(&meshes[m])
                    .map(|(p, &(_, mat))| (self.upload(&p.mesh), mat))
                    .collect()
            } else {
                meshes[m].clone()
            };
            parts.push((world[i], prims));
            nodes.push((i, n.skin, m));
        }
        GpuModel { parts, nodes }
    }

    /// Draw a model placed by `placement`, each primitive in its own
    /// material.
    pub fn draw_model(&mut self, model: &GpuModel, placement: Mat4) {
        self.draw_model_with(model, placement, |m| *m);
    }

    /// Draw a model in a pose (from [`ae_asset::Animation::pose`]): nodes
    /// move with it, skinned meshes bend with their joints (on the CPU, so
    /// meant for a few characters). `model` is the one this was uploaded
    /// from. A GpuModel holds one pose per frame: upload the model once per
    /// character drawn.
    pub fn draw_model_posed(
        &mut self,
        gpu: &GpuModel,
        model: &Model,
        pose: &Pose,
        placement: Mat4,
        restyle: impl Fn(&Material) -> Material,
    ) {
        let world = pose.world(model);
        for ((_, prims), &(node, skin, mesh)) in gpu.parts.iter().zip(&gpu.nodes) {
            let place = match skin {
                // Joint matrices already place the mesh in model space.
                Some(skin) => {
                    let joints = Pose::skin_matrices_from(model, skin, &world);
                    for ((id, _), p) in prims.iter().zip(&model.meshes[mesh].primitives) {
                        self.update_mesh(*id, &skin_mesh(p, &joints));
                    }
                    placement
                }
                None => placement * world[node],
            };
            for (id, material) in prims {
                self.draw(*id, place, &restyle(material));
            }
        }
    }

    /// Draw a model, restyling each primitive's material (add surface
    /// glyphs, tint, make it glow) while keeping its texture.
    pub fn draw_model_with(&mut self, model: &GpuModel, placement: Mat4, restyle: impl Fn(&Material) -> Material) {
        for (world, prims) in &model.parts {
            for (mesh, material) in prims {
                self.draw(*mesh, placement * *world, &restyle(material));
            }
        }
    }
}
