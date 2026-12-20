//! Models on the GPU: a glTF [`Model`] uploaded once (meshes, textures,
//! materials), drawn with a placement, a pose and an optional restyle.
//! Skinned meshes bend on the GPU ([`crate::skin`]).

use ae_asset::{Model, Pose};
use ae_raster::glam::Mat4;
use ae_raster::{Material, TextureId};

use crate::skin::{SkinPass, SkinSource, SkinTarget};
use crate::{Gpu3D, MeshId};

/// A model living on the GPU (see [`Gpu3D::upload_model`]). Holds one pose
/// per frame: for several characters, draw copies made with
/// [`Gpu3D::copy_model`] (they share everything but the bent vertices).
#[derive(Clone, Debug)]
pub struct GpuModel {
    parts: Vec<Part>,
    /// The model's textures (shared by its copies).
    textures: Vec<TextureId>,
    /// A copy owns only its bent vertex buffers; the rest is the original's.
    copy: bool,
}

#[derive(Clone, Debug)]
struct Part {
    node: usize,
    mesh: usize,
    /// Model-space transform at rest.
    world: Mat4,
    /// The skin this part bends with, and its joint matrices at rest.
    skin: Option<(usize, Vec<Mat4>)>,
    prims: Vec<Prim>,
}

#[derive(Clone, Debug)]
struct Prim {
    mesh: MeshId,
    material: Material,
    skin: Option<(SkinSource, SkinTarget)>,
}

impl GpuModel {
    /// Number of primitives drawn per [`Gpu3D::draw_model`].
    pub fn primitive_count(&self) -> usize {
        self.parts.iter().map(|p| p.prims.len()).sum()
    }

    /// Number of primitives bent on the GPU when drawn.
    pub fn skinned_count(&self) -> usize {
        self.parts.iter().flat_map(|p| &p.prims).filter(|p| p.skin.is_some()).count()
    }
}

impl Gpu3D {
    /// Upload a model's meshes and textures.
    pub fn upload_model(&mut self, model: &Model) -> GpuModel {
        let textures: Vec<TextureId> = model.textures.iter().map(|t| self.add_texture(t)).collect();
        let materials: Vec<Vec<Material>> = model
            .meshes
            .iter()
            .map(|m| {
                m.primitives
                    .iter()
                    .map(|p| match p.material.and_then(|i| model.materials.get(i)) {
                        Some(mm) => {
                            Material { texture: mm.texture.and_then(|t| textures.get(t).copied()), ..mm.material }
                        }
                        None => Material::default(),
                    })
                    .collect()
            })
            .collect();
        let world = model.world_transforms();
        let mut parts = Vec::new();
        // Meshes used by more than one node get their own GPU meshes per
        // node only when skinned (each bends its own way); static ones share.
        let mut shared: Vec<Option<Vec<MeshId>>> = vec![None; model.meshes.len()];
        for (i, n) in model.nodes.iter().enumerate() {
            let Some(m) = n.mesh.filter(|&m| m < model.meshes.len()) else { continue };
            let skin = n.skin.filter(|&s| s < model.skins.len());
            let ids = match (&shared[m], skin) {
                (Some(ids), None) => ids.clone(),
                _ => {
                    let ids: Vec<MeshId> =
                        model.meshes[m].primitives.iter().map(|p| self.upload_part(&p.mesh)).collect();
                    if skin.is_none() {
                        shared[m] = Some(ids.clone());
                    }
                    ids
                }
            };
            let prims = model.meshes[m]
                .primitives
                .iter()
                .zip(ids)
                .zip(&materials[m])
                .map(|((p, mesh), &material)| {
                    let skin = skin.and_then(|s| {
                        let src = SkinSource::new(&self.device, p, model.skins[s].joints.len())?;
                        let target = self.skin_target(&src, mesh);
                        Some((src, target))
                    });
                    Prim { mesh, material, skin }
                })
                .collect::<Vec<Prim>>();
            // Bent on the GPU into the model's space: their upload bounds
            // say nothing about where they end up.
            for p in prims.iter().filter(|p| p.skin.is_some()) {
                self.never_cull(p.mesh);
            }
            let skin = skin.map(|s| (s, Pose::skin_matrices_from(model, s, &world)));
            parts.push(Part { node: i, mesh: m, world: world[i], skin, prims });
        }
        GpuModel { parts, textures, copy: false }
    }

    /// Free a model's GPU memory. A copy frees only its own bent
    /// vertices; the original frees the meshes and textures its copies
    /// share, so free the copies along with it (or first).
    pub fn free_model(&mut self, gpu: GpuModel) {
        for prim in gpu.parts.iter().flat_map(|p| &p.prims) {
            if !gpu.copy || prim.skin.is_some() {
                self.free_mesh(prim.mesh);
            }
        }
        if !gpu.copy {
            for &t in &gpu.textures {
                self.free_texture(t);
            }
        }
    }

    /// Another copy of an uploaded model to pose on its own (a second
    /// character): skinned meshes get their own vertex buffers, the rest
    /// (static meshes, textures, skin data) is shared. `model` is the one
    /// it was uploaded from.
    pub fn copy_model(&mut self, gpu: &GpuModel, model: &Model) -> GpuModel {
        let mut copy = gpu.clone();
        copy.copy = true;
        for part in &mut copy.parts {
            for (k, prim) in part.prims.iter_mut().enumerate() {
                let Some((src, _)) = &prim.skin else { continue };
                let src = src.clone();
                prim.mesh = self.upload_part(&model.meshes[part.mesh].primitives[k].mesh);
                self.never_cull(prim.mesh);
                prim.skin = Some((src.clone(), self.skin_target(&src, prim.mesh)));
            }
        }
        copy
    }

    /// A model's primitive, with levels of detail when it has enough
    /// triangles to spare: clustered at 1/96, 1/48 and 1/24 of its size
    /// (a character far off is drawn with a few thousand triangles, not
    /// tens of thousands, in its shadow too).
    fn upload_part(&mut self, mesh: &ae_raster::Mesh) -> MeshId {
        if mesh.triangle_count() < 512 {
            return self.upload(mesh);
        }
        let (lo, hi) = mesh.bounds();
        let size = (hi - lo).length();
        let lods = mesh.lods(&[size / 96.0, size / 48.0, size / 24.0]);
        self.upload_with_lods(mesh, &lods)
    }

    fn skin_target(&mut self, src: &SkinSource, mesh: MeshId) -> SkinTarget {
        let pass = self.skin_pass.get_or_insert_with(|| SkinPass::new(&self.device));
        let vertices = &self.meshes[mesh.0 as usize].as_ref().expect("a mesh just uploaded").vertices;
        SkinTarget::new(&self.device, pass, src, vertices)
    }

    /// Draw a model at rest, placed by `placement`, each primitive in its
    /// own material.
    pub fn draw_model(&mut self, model: &GpuModel, placement: Mat4) {
        self.draw_model_with(model, placement, |m| *m);
    }

    /// Draw a model at rest, restyling each primitive's material (add
    /// surface glyphs, tint, make it glow) while keeping its texture.
    pub fn draw_model_with(&mut self, model: &GpuModel, placement: Mat4, restyle: impl Fn(&Material) -> Material) {
        for part in &model.parts {
            let place = match &part.skin {
                Some((_, rest)) => {
                    self.bend(part, rest);
                    placement
                }
                None => placement * part.world,
            };
            for p in &part.prims {
                self.draw(p.mesh, place, &restyle(&p.material));
            }
        }
    }

    /// Draw a model in a pose (from [`ae_asset::Animation::pose`]): nodes
    /// move with it, skinned meshes bend with their joints on the GPU.
    /// `model` is the one it was uploaded from.
    pub fn draw_model_posed(
        &mut self,
        gpu: &GpuModel,
        model: &Model,
        pose: &Pose,
        placement: Mat4,
        restyle: impl Fn(&Material) -> Material,
    ) {
        let world = pose.world(model);
        for part in &gpu.parts {
            let place = match &part.skin {
                // Joint matrices already place the mesh in model space.
                Some((skin, _)) => {
                    self.bend(part, &Pose::skin_matrices_from(model, *skin, &world));
                    placement
                }
                None => placement * world[part.node],
            };
            for p in &part.prims {
                self.draw(p.mesh, place, &restyle(&p.material));
            }
        }
    }

    /// Queue the skinning of a part's primitives with these joints (one
    /// copy of the joints for all of them).
    fn bend(&mut self, part: &Part, joints: &[Mat4]) {
        let Some(pass) = &mut self.skin_pass else { return };
        pass.queue(joints, part.prims.iter().filter_map(|p| p.skin.as_ref().map(|(_, t)| t)));
    }
}
