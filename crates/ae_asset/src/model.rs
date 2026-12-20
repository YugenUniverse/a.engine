//! glTF 2.0 models: everything a `.gltf` / `.glb` file holds, in engine
//! types, ready to upload to a renderer.
//!
//! - **Meshes** made of primitives: an [`ae_raster::Mesh`] each (positions,
//!   normals, UVs, vertex colors), a material, and for skinned meshes the
//!   joints and weights of each vertex.
//! - **Materials** as [`ae_raster::Material`]s (base color, emissive,
//!   alpha cutout, double-sided; roughness becomes the highlight), with
//!   the index of their base color texture.
//! - **Textures** decoded to [`ae_raster::Texture`]s.
//! - **Nodes**: the hierarchy, each with its local transform, mesh and
//!   skin. [`Model::world_transforms`] walks it.
//! - **Skins** (joints and inverse bind matrices) and **animations**
//!   (keyframe channels per node), for skeletal animation.

use std::path::Path;

use ae_raster::glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use ae_raster::{Material, Mesh, Texture, Vertex};

/// A loaded glTF model.
#[derive(Clone, Debug, Default)]
pub struct Model {
    /// The meshes, each in parts by material.
    pub meshes: Vec<ModelMesh>,
    /// The materials.
    pub materials: Vec<ModelMaterial>,
    /// The textures the materials read.
    pub textures: Vec<Texture>,
    /// Every node (a mesh, a joint, a group).
    pub nodes: Vec<Node>,
    /// Nodes without a parent, in the default scene's order.
    pub roots: Vec<usize>,
    /// The skins (joints a mesh bends with).
    pub skins: Vec<Skin>,
    /// The animation clips.
    pub animations: Vec<Animation>,
}

/// A glTF mesh: one or more primitives drawn together.
#[derive(Clone, Debug, Default)]
pub struct ModelMesh {
    /// Its name in the file.
    pub name: String,
    /// Its parts, one per material.
    pub primitives: Vec<Primitive>,
}

/// One part of a mesh with a single material.
#[derive(Clone, Debug, Default)]
pub struct Primitive {
    /// The triangles.
    pub mesh: Mesh,
    /// Index into [`Model::materials`] (`None`: the default material).
    pub material: Option<usize>,
    /// Per vertex, for skinned meshes: up to four joints (indices into the
    /// skin's joint list) and their weights (summing to 1).
    pub skin: Option<Vec<SkinWeights>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
/// A vertex's joints and how much each moves it.
pub struct SkinWeights {
    /// Up to four joints (indices into the skin's joint list).
    pub joints: [u16; 4],
    /// How much each joint moves the vertex (summing to 1).
    pub weights: [f32; 4],
}

/// A material, and the texture its base color reads.
#[derive(Clone, Debug)]
pub struct ModelMaterial {
    /// Its name in the file.
    pub name: String,
    /// Everything but the texture (which a renderer assigns on upload).
    pub material: Material,
    /// Index into [`Model::textures`].
    pub texture: Option<usize>,
}

/// A node of the hierarchy.
#[derive(Clone, Debug, Default)]
pub struct Node {
    /// Its name in the file (bones are found by name).
    pub name: String,
    /// Its parent node (`None`: a root).
    pub parent: Option<usize>,
    /// Its child nodes.
    pub children: Vec<usize>,
    /// Local transform (relative to the parent).
    pub transform: Transform,
    /// The mesh it shows, if any.
    pub mesh: Option<usize>,
    /// The skin its mesh bends with, if any.
    pub skin: Option<usize>,
}

/// Translation, rotation, scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Where, relative to the parent.
    pub translation: Vec3,
    /// Turned how.
    pub rotation: Quat,
    /// Scaled how.
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self { translation: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE }
    }
}

impl Transform {
    /// As a matrix: scale, then rotation, then translation.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

/// The joints a skinned mesh bends with.
#[derive(Clone, Debug, Default)]
pub struct Skin {
    /// Its name in the file.
    pub name: String,
    /// Joint nodes (indices into [`Model::nodes`]).
    pub joints: Vec<usize>,
    /// Per joint: from the mesh's space to the joint's, in the bind pose.
    pub inverse_bind: Vec<Mat4>,
}

/// A named animation clip: keyframe channels moving nodes.
#[derive(Clone, Debug, Default)]
pub struct Animation {
    /// Its name ("Walk", "Run"), to play it by.
    pub name: String,
    /// What it moves.
    pub channels: Vec<Channel>,
    /// Length in seconds (the last keyframe of any channel).
    pub duration: f32,
    /// Named moments (footsteps, a sword's hit), in time order; glTF has
    /// none: add them with [`Animation::add_event`] or
    /// [`Model::mark_footsteps`]. A [`crate::Player`] reports them as it
    /// plays past them.
    pub events: Vec<AnimEvent>,
}

/// A named moment in a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimEvent {
    /// Seconds from the clip's start.
    pub time: f32,
    /// Its name ("step").
    pub name: String,
    /// Where it happens, if somewhere (the foot of a footstep).
    pub node: Option<usize>,
}

/// Keyframes for one property of one node.
#[derive(Clone, Debug)]
pub struct Channel {
    /// The node moved.
    pub node: usize,
    /// How values between keyframes are found.
    pub interpolation: Interpolation,
    /// Keyframe times (seconds, increasing).
    pub times: Vec<f32>,
    /// One value per keyframe.
    pub values: ChannelValues,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// How a channel goes from one keyframe to the next.
pub enum Interpolation {
    /// Holds each value until the next.
    Step,
    /// Straight between them (rotations along the shortest arc).
    Linear,
    /// Hermite spline: values hold (in-tangent, value, out-tangent) per key.
    CubicSpline,
}

#[derive(Clone, Debug)]
/// A channel's keyframe values, for the property it moves.
pub enum ChannelValues {
    /// Positions.
    Translation(Vec<Vec3>),
    /// Rotations.
    Rotation(Vec<Quat>),
    /// Scales.
    Scale(Vec<Vec3>),
}

impl Model {
    /// Load a `.gltf` (with its files beside it) or `.glb`.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        // (The browser has no files to find a `.gltf`'s neighbours in: there
        // a model is a `.glb`, or a `.gltf` with its data inside.)
        #[cfg(target_arch = "wasm32")]
        return ae_core::files::read(path)
            .map_err(|e| e.to_string())
            .and_then(|b| Self::from_slice(&b).map_err(|e| format!("{}: {e}", path.display())));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (doc, buffers, images) = gltf::import(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Self::from_gltf(&doc, &buffers, &images)
        }
    }

    /// Load from the bytes of a `.glb` (or a `.gltf` with embedded data).
    pub fn from_slice(bytes: &[u8]) -> Result<Self, String> {
        let (doc, buffers, images) = gltf::import_slice(bytes).map_err(|e| e.to_string())?;
        Self::from_gltf(&doc, &buffers, &images)
    }

    fn from_gltf(
        doc: &gltf::Document,
        buffers: &[gltf::buffer::Data],
        images: &[gltf::image::Data],
    ) -> Result<Self, String> {
        let textures = doc
            .textures()
            .map(|t| images.get(t.source().index()).map(to_texture).unwrap_or_else(|| Texture::solid(Vec4::ONE)))
            .collect();
        let materials = doc.materials().map(material).collect();
        let meshes = doc.meshes().map(|m| mesh(&m, buffers)).collect::<Result<_, _>>()?;

        let mut nodes: Vec<Node> = doc
            .nodes()
            .map(|n| {
                let (t, r, s) = n.transform().decomposed();
                Node {
                    name: n.name().unwrap_or_default().to_string(),
                    parent: None,
                    children: n.children().map(|c| c.index()).collect(),
                    transform: Transform {
                        translation: Vec3::from(t),
                        rotation: Quat::from_array(r).normalize(),
                        scale: Vec3::from(s),
                    },
                    mesh: n.mesh().map(|m| m.index()),
                    skin: n.skin().map(|s| s.index()),
                }
            })
            .collect();
        for i in 0..nodes.len() {
            for c in nodes[i].children.clone() {
                if let Some(child) = nodes.get_mut(c) {
                    child.parent = Some(i);
                }
            }
        }
        let roots = match doc.default_scene().or_else(|| doc.scenes().next()) {
            Some(scene) => scene.nodes().map(|n| n.index()).collect(),
            None => (0..nodes.len()).filter(|&i| nodes[i].parent.is_none()).collect(),
        };

        let skins = doc
            .skins()
            .map(|s| {
                let joints: Vec<usize> = s.joints().map(|j| j.index()).collect();
                let reader = s.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
                let inverse_bind = match reader.read_inverse_bind_matrices() {
                    Some(m) => m.map(|m| Mat4::from_cols_array_2d(&m)).collect(),
                    None => vec![Mat4::IDENTITY; joints.len()],
                };
                Skin { name: s.name().unwrap_or_default().to_string(), joints, inverse_bind }
            })
            .collect();

        let animations = doc.animations().map(|a| animation(&a, buffers)).collect();
        Ok(Self { meshes, materials, textures, nodes, roots, skins, animations })
    }

    /// Every node's transform in model space (parents applied), at rest.
    pub fn world_transforms(&self) -> Vec<Mat4> {
        let local: Vec<Mat4> = self.nodes.iter().map(|n| n.transform.matrix()).collect();
        self.world_from_local(&local)
    }

    /// Model-space transforms from per-node local ones (a pose).
    pub fn world_from_local(&self, local: &[Mat4]) -> Vec<Mat4> {
        let mut world = vec![Mat4::IDENTITY; self.nodes.len()];
        let mut stack: Vec<(usize, Mat4)> = self.roots.iter().rev().map(|&r| (r, Mat4::IDENTITY)).collect();
        // Nodes reachable from no root (outside the scene) still get one.
        let mut seen = vec![false; self.nodes.len()];
        while let Some((i, parent)) = stack.pop() {
            if i >= self.nodes.len() || seen[i] {
                continue;
            }
            seen[i] = true;
            world[i] = parent * local.get(i).copied().unwrap_or(Mat4::IDENTITY);
            for &c in self.nodes[i].children.iter().rev() {
                stack.push((c, world[i]));
            }
        }
        world
    }

    /// Each primitive's mesh where it stands at rest, in model space
    /// (skinned ones bent by the first skin at rest), by mesh and
    /// primitive.
    pub fn rest_meshes(&self) -> Vec<Vec<ae_raster::Mesh>> {
        self.posed_meshes(&crate::Pose::rest(self))
    }

    /// Each primitive's mesh as `pose` bends it (see [`Model::rest_meshes`]).
    pub fn posed_meshes(&self, pose: &crate::Pose) -> Vec<Vec<ae_raster::Mesh>> {
        let world = self.world_transforms();
        let posed = pose.world(self);
        self.meshes
            .iter()
            .enumerate()
            .map(|(mi, mesh)| {
                let node = self.nodes.iter().position(|n| n.mesh == Some(mi));
                // The skin its node bends it with (the first if none says).
                let skin = node.and_then(|n| self.nodes[n].skin).or((!self.skins.is_empty()).then_some(0));
                let joints = skin.map_or(Vec::new(), |s| crate::Pose::skin_matrices_from(self, s, &posed));
                mesh.primitives
                    .iter()
                    .map(|p| {
                        if p.skin.is_some() && !joints.is_empty() {
                            crate::skin_mesh(p, &joints)
                        } else {
                            let mut m = p.mesh.clone();
                            if let Some(n) = node {
                                m.transform(world[n]);
                            }
                            m
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// Hides what `cover` covers: drops each triangle whose corners all
    /// have `cover` close over them (within `reach` out along the surface,
    /// or twice that in: clothes made for a slimmer body). For a body
    /// under clothes on the same skeleton: skin that can't be seen can't
    /// poke through either (stand the clothes on the body's bones first,
    /// [`Model::stand_on`], if they were made on another body). They are compared at rest, or at the
    /// start of the clip named `pose` if both have it (clothes made on a
    /// body with other bone lengths line up only when a clip sets the bones
    /// for both). Unused vertices go too. Returns how many triangles went.
    pub fn hide_under(&mut self, cover: &Model, reach: f32, pose: Option<&str>) -> usize {
        let cloth = Surface::new(&cover.posed_meshes(&pose_in(cover, pose)), reach);
        let at = self.posed_meshes(&pose_in(self, pose));
        let mut gone = 0;
        for (mesh, at) in self.meshes.iter_mut().zip(at) {
            for (prim, at) in mesh.primitives.iter_mut().zip(at) {
                // Covered: the cover over it (within `reach` out), or just
                // under it (within twice that in).
                let covered: Vec<bool> = at
                    .vertices
                    .iter()
                    .map(|v| {
                        let n = v.normal.normalize_or_zero();
                        n != Vec3::ZERO
                            && (cloth.hit(v.pos, n * reach).is_some() || cloth.hit(v.pos, -n * reach * 2.0).is_some())
                    })
                    .collect();
                let before = prim.mesh.indices.len();
                let kept: Vec<u32> = prim
                    .mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|t| !t.iter().all(|&i| covered[i as usize]))
                    .flatten()
                    .copied()
                    .collect();
                gone += (before - kept.len()) / 3;
                prim.mesh.indices = kept;
                // Vertices no triangle uses go too (they'd still be bent
                // every frame).
                let mut to = vec![u32::MAX; prim.mesh.vertices.len()];
                let mut next = 0;
                for i in &mut prim.mesh.indices {
                    if to[*i as usize] == u32::MAX {
                        to[*i as usize] = next;
                        next += 1;
                    }
                    *i = to[*i as usize];
                }
                let mut order = vec![0; next as usize];
                for (old, &new) in to.iter().enumerate().filter(|(_, n)| **n != u32::MAX) {
                    order[new as usize] = old;
                }
                prim.mesh.vertices = order.iter().map(|&o| prim.mesh.vertices[o]).collect();
                if let Some(w) = &mut prim.skin {
                    *w = order.iter().map(|&o| w[o]).collect();
                }
            }
        }
        gone
    }

    /// Takes `body`'s bones where they stand: each node named like one of
    /// `body`'s takes that node's local transform. Clothes made on another
    /// body then stand as they will once worn ([`Model::wear`] bends them
    /// by the wearer's bones), to compare them with it
    /// ([`Model::hide_under`]). Returns how many nodes matched.
    pub fn stand_on(&mut self, body: &Model) -> usize {
        let by_name: std::collections::HashMap<&str, &Node> = body.nodes.iter().map(|n| (n.name.as_str(), n)).collect();
        let mut matched = 0;
        for n in &mut self.nodes {
            if let Some(b) = by_name.get(n.name.as_str()) {
                n.transform = b.transform;
                matched += 1;
            }
        }
        matched
    }

    /// Puts on `piece` (clothes, hair: a model skinned to a skeleton with
    /// the same bone names): its meshes, materials and textures join this
    /// model's, bending with this model's bones of the same names, so one
    /// pose moves both. Bones the piece has and this model lacks hold it
    /// to the first node. A rigid (unskinned) part of the piece, a helmet
    /// on the head bone, rides on this model's node named like its parent,
    /// where it sat on it; with no such node it stays where it stood in
    /// the piece. Returns how many meshes came over.
    pub fn wear(&mut self, piece: &Model) -> usize {
        let by_name: std::collections::HashMap<String, usize> =
            self.nodes.iter().enumerate().map(|(i, n)| (n.name.clone(), i)).collect();
        let (tex0, mat0, mesh0, skin0) =
            (self.textures.len(), self.materials.len(), self.meshes.len(), self.skins.len());
        self.textures.extend(piece.textures.iter().cloned());
        self.materials.extend(
            piece.materials.iter().map(|m| ModelMaterial { texture: m.texture.map(|t| t + tex0), ..m.clone() }),
        );
        self.meshes.extend(
            piece.meshes.iter().map(|m| ModelMesh {
                primitives: m
                    .primitives
                    .iter()
                    .map(|p| Primitive { material: p.material.map(|i| i + mat0), ..p.clone() })
                    .collect(),
                ..m.clone()
            }),
        );
        let skins: Vec<Skin> = piece
            .skins
            .iter()
            .map(|s| Skin {
                joints: s
                    .joints
                    .iter()
                    .map(|&j| piece.nodes.get(j).and_then(|n| by_name.get(n.name.as_str()).copied()).unwrap_or(0))
                    .collect(),
                ..s.clone()
            })
            .collect();
        self.skins.extend(skins);
        let piece_world = piece.world_transforms();
        let mut added = 0;
        for (i, n) in piece.nodes.iter().enumerate().filter(|(_, n)| n.mesh.is_some()) {
            // A skinned mesh goes where its joints put it: its node's place
            // doesn't count. A rigid one keeps its place on its parent.
            let on = match n.skin {
                Some(_) => None,
                None => n.parent.and_then(|p| by_name.get(piece.nodes.get(p)?.name.as_str()).copied()),
            };
            let transform = match (n.skin, on) {
                (Some(_), _) => Transform::default(),
                (None, Some(_)) => n.transform,
                (None, None) => {
                    let (scale, rotation, translation) =
                        piece_world.get(i).copied().unwrap_or(Mat4::IDENTITY).to_scale_rotation_translation();
                    Transform { translation, rotation, scale }
                }
            };
            let at = self.nodes.len();
            match on {
                Some(p) => self.nodes[p].children.push(at),
                None => self.roots.push(at),
            }
            self.nodes.push(Node {
                name: n.name.clone(),
                parent: on,
                children: Vec::new(),
                transform,
                mesh: n.mesh.map(|m| m + mesh0),
                skin: n.skin.map(|s| s + skin0),
            });
            added += 1;
        }
        added
    }

    /// Takes the clips of `library`, a model on the same skeleton (an
    /// animation pack for a character pack, say), matching its nodes to
    /// this model's by name; what moves nodes this model lacks is left
    /// out, and a clip with nothing left is skipped. Returns how many
    /// clips came over.
    ///
    /// The clips turn this model's bones; their lengths stay this model's
    /// (the library's body has its own proportions: taken as they are, a
    /// longer neck would be squashed to the library's). So a channel that
    /// holds a bone at one place, or keeps its scale, is left out; one
    /// that moves it (the hips bobbing, a root travelling) comes over
    /// scaled by how this bone's rest offset compares to the library's.
    pub fn add_animations_from(&mut self, library: &Model) -> usize {
        let by_name: std::collections::HashMap<&str, usize> =
            self.nodes.iter().enumerate().map(|(i, n)| (n.name.as_str(), i)).collect();
        let mut added = 0;
        for clip in &library.animations {
            let channels: Vec<_> = clip
                .channels
                .iter()
                .filter_map(|c| {
                    let to = *by_name.get(library.nodes.get(c.node)?.name.as_str())?;
                    let values = match &c.values {
                        ChannelValues::Translation(v) => {
                            let (lo, hi) = v.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), &p| (lo.min(p), hi.max(p)));
                            if (hi - lo).max_element() < 1e-3 {
                                return None; // a bone length: this model's own
                            }
                            let (mine, theirs) = (
                                self.nodes[to].transform.translation.length(),
                                library.nodes[c.node].transform.translation.length(),
                            );
                            let k = if theirs > 1e-6 && mine > 1e-6 { mine / theirs } else { 1.0 };
                            ChannelValues::Translation(v.iter().map(|&p| p * k).collect())
                        }
                        ChannelValues::Scale(v) if v.iter().all(|s| s.abs_diff_eq(Vec3::ONE, 1e-4)) => return None,
                        other => other.clone(),
                    };
                    Some(Channel { node: to, values, ..c.clone() })
                })
                .collect();
            if channels.is_empty() {
                continue;
            }
            let events = clip
                .events
                .iter()
                .map(|e| AnimEvent {
                    node: e.node.and_then(|n| by_name.get(library.nodes.get(n)?.name.as_str()).copied()),
                    ..e.clone()
                })
                .collect();
            self.animations.push(Animation { channels, events, ..clip.clone() });
            added += 1;
        }
        added
    }

    /// The animation with this name.
    pub fn animation(&self, name: &str) -> Option<&Animation> {
        self.animations.iter().find(|a| a.name == name)
    }

    /// Model-space bounds of every mesh at rest (skins in their bind pose).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let world = self.world_transforms();
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for (i, node) in self.nodes.iter().enumerate() {
            let Some(mesh) = node.mesh.and_then(|m| self.meshes.get(m)) else { continue };
            // Skinned meshes are placed by their joints, not their node.
            let m = if node.skin.is_some() { Mat4::IDENTITY } else { world[i] };
            for p in &mesh.primitives {
                for v in &p.mesh.vertices {
                    let w = m.transform_point3(v.pos);
                    lo = lo.min(w);
                    hi = hi.max(w);
                }
            }
        }
        if lo.x > hi.x { (Vec3::ZERO, Vec3::ZERO) } else { (lo, hi) }
    }
}

fn to_texture(img: &gltf::image::Data) -> Texture {
    use gltf::image::Format;
    let (w, h) = (img.width as usize, img.height as usize);
    let px = &img.pixels;
    let rgba: Vec<u8> = match img.format {
        Format::R8G8B8A8 => px.clone(),
        Format::R8G8B8 => px.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
        Format::R8G8 => px.as_chunks::<2>().0.iter().flat_map(|&[v, a]| [v, v, v, a]).collect(),
        Format::R8 => px.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        // 16-bit images: keep the high byte (little-endian).
        Format::R16G16B16A16 => px.as_chunks::<8>().0.iter().flat_map(|p| [p[1], p[3], p[5], p[7]]).collect(),
        Format::R16G16B16 => px.as_chunks::<6>().0.iter().flat_map(|p| [p[1], p[3], p[5], 255]).collect(),
        Format::R16G16 => px.as_chunks::<4>().0.iter().flat_map(|p| [p[1], p[1], p[1], p[3]]).collect(),
        Format::R16 => px.as_chunks::<2>().0.iter().flat_map(|p| [p[1], p[1], p[1], 255]).collect(),
        Format::R32G32B32FLOAT | Format::R32G32B32A32FLOAT => {
            let n = if img.format == Format::R32G32B32FLOAT { 3 } else { 4 };
            px.chunks_exact(4 * n)
                .flat_map(|p| {
                    let c = |k: usize| {
                        let v = f32::from_le_bytes([p[4 * k], p[4 * k + 1], p[4 * k + 2], p[4 * k + 3]]);
                        (v.clamp(0.0, 1.0) * 255.0).round() as u8
                    };
                    [c(0), c(1), c(2), if n == 4 { c(3) } else { 255 }]
                })
                .collect()
        }
    };
    Texture::new(w, h, rgba)
}

fn material(m: gltf::Material) -> ModelMaterial {
    let pbr = m.pbr_metallic_roughness();
    let [r, g, b, _a] = pbr.base_color_factor();
    let e = m.emissive_factor();
    let rough = pbr.roughness_factor().clamp(0.0, 1.0);
    let material = Material {
        color: Vec3::new(r, g, b),
        emissive: Vec3::from(e),
        // Smooth surfaces glint, rough ones don't (a Blinn-Phong stand-in
        // for metallic-roughness).
        specular: (1.0 - rough) * 0.6,
        shininess: 4.0 + (1.0 - rough) * (1.0 - rough) * 60.0,
        alpha_cutoff: match m.alpha_mode() {
            gltf::material::AlphaMode::Mask => m.alpha_cutoff().unwrap_or(0.5),
            _ => 0.0,
        },
        double_sided: m.double_sided(),
        unlit: m.unlit(),
        ..Material::default()
    };
    ModelMaterial {
        name: m.name().unwrap_or_default().to_string(),
        material,
        texture: pbr.base_color_texture().map(|t| t.texture().index()),
    }
}

fn mesh(m: &gltf::Mesh, buffers: &[gltf::buffer::Data]) -> Result<ModelMesh, String> {
    let name = m.name().unwrap_or_default().to_string();
    let mut primitives = Vec::new();
    for p in m.primitives() {
        if p.mode() != gltf::mesh::Mode::Triangles {
            continue; // points and lines: not drawn
        }
        let reader = p.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
        let Some(positions) = reader.read_positions() else { continue };
        let positions: Vec<Vec3> = positions.map(Vec3::from).collect();
        let n = positions.len();
        let normals: Option<Vec<Vec3>> = reader.read_normals().map(|it| it.map(Vec3::from).collect());
        let uvs: Option<Vec<Vec2>> = reader.read_tex_coords(0).map(|t| t.into_f32().map(Vec2::from).collect());
        let colors: Option<Vec<Vec3>> = reader.read_colors(0).map(|c| c.into_rgb_f32().map(Vec3::from).collect());
        let indices: Vec<u32> = match reader.read_indices() {
            Some(i) => i.into_u32().collect(),
            None => (0..n as u32).collect(),
        };
        if indices.iter().any(|&i| i as usize >= n) {
            return Err(format!("mesh {name:?}: index out of range"));
        }
        let short = |len: Option<usize>| len.is_some_and(|l| l < n);
        if short(normals.as_ref().map(Vec::len))
            || short(uvs.as_ref().map(Vec::len))
            || short(colors.as_ref().map(Vec::len))
        {
            return Err(format!("mesh {name:?}: fewer normals, UVs or colours than positions"));
        }
        let vertices = (0..n)
            .map(|i| Vertex {
                pos: positions[i],
                normal: normals.as_ref().map_or(Vec3::Y, |v| v[i]),
                color: colors.as_ref().map_or(Vec3::ONE, |c| c[i]),
                uv: uvs.as_ref().map_or(Vec2::ZERO, |u| u[i]),
            })
            .collect();
        let mut mesh = Mesh { vertices, indices };
        if normals.is_none() {
            mesh.compute_normals(false);
        }
        let skin = match (reader.read_joints(0), reader.read_weights(0)) {
            (Some(j), Some(w)) => Some(
                j.into_u16()
                    .zip(w.into_f32())
                    .map(|(joints, weights)| {
                        let sum: f32 = weights.iter().sum();
                        let weights = if sum > 0.0 { weights.map(|w| w / sum) } else { [1.0, 0.0, 0.0, 0.0] };
                        SkinWeights { joints, weights }
                    })
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        };
        primitives.push(Primitive { mesh, material: p.material().index(), skin });
    }
    Ok(ModelMesh { name, primitives })
}

/// `pose` (a clip's name: its start) if `m` has it, else rest.
fn pose_in(m: &Model, pose: Option<&str>) -> crate::Pose {
    match pose.and_then(|c| m.animation(c)) {
        Some(a) => a.pose(m, 0.0),
        None => crate::Pose::rest(m),
    }
}

/// Triangles in a grid, to cast short segments against.
struct Surface {
    tris: Vec<[Vec3; 3]>,
    /// Each triangle's outward side (its corners' normals).
    facing: Vec<Vec3>,
    grid: std::collections::HashMap<ae_raster::glam::IVec3, Vec<u32>>,
    cell: f32,
}

impl Surface {
    fn new(meshes: &[Vec<Mesh>], reach: f32) -> Self {
        let mut s =
            Surface { tris: Vec::new(), facing: Vec::new(), grid: Default::default(), cell: (reach * 2.0).max(1e-3) };
        for m in meshes.iter().flatten() {
            for t in m.indices.as_chunks::<3>().0 {
                let v = t.map(|i| m.vertices[i as usize]);
                let tri = v.map(|v| v.pos);
                let (lo, hi) = (s.key(tri[0].min(tri[1]).min(tri[2])), s.key(tri[0].max(tri[1]).max(tri[2])));
                for x in lo.x..=hi.x {
                    for y in lo.y..=hi.y {
                        for z in lo.z..=hi.z {
                            s.grid.entry(ae_raster::glam::IVec3::new(x, y, z)).or_default().push(s.tris.len() as u32);
                        }
                    }
                }
                s.tris.push(tri);
                s.facing.push((v[0].normal + v[1].normal + v[2].normal).normalize_or_zero());
            }
        }
        s
    }

    fn key(&self, p: Vec3) -> ae_raster::glam::IVec3 {
        (p / self.cell).floor().as_ivec3()
    }

    /// Where along the segment from `o` along `d` (0 to 1) it first crosses
    /// a triangle, and which way that triangle faces.
    fn hit(&self, o: Vec3, d: Vec3) -> Option<(f32, Vec3)> {
        let mut first: Option<(f32, Vec3)> = None;
        let (lo, hi) = (self.key(o.min(o + d)), self.key(o.max(o + d)));
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    for &i in self.grid.get(&ae_raster::glam::IVec3::new(x, y, z)).map_or(&[][..], |v| v) {
                        let [a, b, c] = self.tris[i as usize];
                        let (e1, e2) = (b - a, c - a);
                        let pv = d.cross(e2);
                        let det = e1.dot(pv);
                        if det.abs() < 1e-12 {
                            continue;
                        }
                        let tv = o - a;
                        let u = tv.dot(pv) / det;
                        let qv = tv.cross(e1);
                        let v = d.dot(qv) / det;
                        let t = e2.dot(qv) / det;
                        if u >= 0.0
                            && v >= 0.0
                            && u + v <= 1.0
                            && (0.0..=1.0).contains(&t)
                            && first.is_none_or(|f| t < f.0)
                        {
                            first = Some((t, self.facing[i as usize]));
                        }
                    }
                }
            }
        }
        first
    }
}

fn animation(a: &gltf::Animation, buffers: &[gltf::buffer::Data]) -> Animation {
    use gltf::animation::util::ReadOutputs;
    let mut channels = Vec::new();
    let mut duration = 0.0f32;
    for c in a.channels() {
        let reader = c.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
        let (Some(times), Some(outputs)) = (reader.read_inputs(), reader.read_outputs()) else { continue };
        let times: Vec<f32> = times.collect();
        let values = match outputs {
            ReadOutputs::Translations(t) => ChannelValues::Translation(t.map(Vec3::from).collect()),
            ReadOutputs::Rotations(r) => ChannelValues::Rotation(r.into_f32().map(Quat::from_array).collect()),
            ReadOutputs::Scales(s) => ChannelValues::Scale(s.map(Vec3::from).collect()),
            ReadOutputs::MorphTargetWeights(_) => continue, // morph targets: not yet
        };
        let interpolation = match c.sampler().interpolation() {
            gltf::animation::Interpolation::Step => Interpolation::Step,
            gltf::animation::Interpolation::Linear => Interpolation::Linear,
            gltf::animation::Interpolation::CubicSpline => Interpolation::CubicSpline,
        };
        duration = duration.max(times.last().copied().unwrap_or(0.0));
        channels.push(Channel { node: c.target().node().index(), interpolation, times, values });
    }
    Animation { name: a.name().unwrap_or_default().to_string(), channels, duration, events: Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(path: &str) -> String {
        format!("{}/../../assets/models/{path}", env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn loads_the_fox() {
        let fox = Model::load(asset("fox/fox.glb")).unwrap();
        // One skinned, textured mesh with three clips on one skeleton.
        assert_eq!(fox.meshes.len(), 1);
        let prim = &fox.meshes[0].primitives[0];
        assert!(prim.mesh.triangle_count() > 500, "{}", prim.mesh.triangle_count());
        let skin = prim.skin.as_ref().expect("skinned");
        assert_eq!(skin.len(), prim.mesh.vertices.len());
        assert!(skin.iter().all(|s| (s.weights.iter().sum::<f32>() - 1.0).abs() < 1e-4));
        let mat = &fox.materials[prim.material.unwrap()];
        let tex = &fox.textures[mat.texture.expect("textured")];
        assert!(tex.width() >= 64 && tex.height() >= 64);
        assert_eq!(fox.skins.len(), 1);
        let s = &fox.skins[0];
        assert_eq!(s.joints.len(), s.inverse_bind.len());
        assert!(s.joints.len() > 10);
        let names: Vec<&str> = fox.animations.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Survey", "Walk", "Run"]);
        let walk = fox.animation("Walk").unwrap();
        assert!(walk.duration > 0.3 && walk.duration < 3.0, "{}", walk.duration);
        assert!(walk.channels.iter().all(|c| c.node < fox.nodes.len() && !c.times.is_empty()));
        // Joint weights reference real joints.
        let max = skin.iter().flat_map(|s| s.joints).max().unwrap() as usize;
        assert!(max < s.joints.len());
        // About 1 m tall when scaled by 1/100 (it's in centimetres).
        let (lo, hi) = fox.bounds();
        assert!(hi.y - lo.y > 50.0 && hi.y - lo.y < 200.0, "{lo} {hi}");
    }

    #[test]
    fn hierarchy_and_world_transforms() {
        let fig = Model::load(asset("rigged_figure/rigged_figure.glb")).unwrap();
        assert!(!fig.roots.is_empty());
        let world = fig.world_transforms();
        for (i, n) in fig.nodes.iter().enumerate() {
            for &c in &n.children {
                assert_eq!(fig.nodes[c].parent, Some(i));
                // A child's world transform is its parent's times its own.
                let expect = world[i] * fig.nodes[c].transform.matrix();
                assert!(world[c].abs_diff_eq(expect, 1e-4), "node {c}");
            }
        }
        // In the bind pose, each joint's world transform undoes its inverse
        // bind matrix (up to the skinned node's own placement).
        let skin = &fig.skins[0];
        let skinned = fig.nodes.iter().position(|n| n.skin == Some(0)).unwrap();
        let mesh_world = world[skinned];
        for (j, &node) in skin.joints.iter().enumerate() {
            let m = mesh_world.inverse() * world[node] * skin.inverse_bind[j];
            assert!(m.abs_diff_eq(Mat4::IDENTITY, 1e-3), "joint {j}: {m}");
        }
        assert!(!fig.animations.is_empty());
    }

    /// Attributes with fewer values than positions (a broken exporter):
    /// an error, not an index out of bounds.
    #[test]
    fn short_attributes_are_an_error() {
        let gltf = r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":48,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/"}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":12}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5126,"count":1,"type":"VEC3"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1}}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0}"#;
        assert!(Model::from_slice(gltf.as_bytes()).is_err());
    }

    /// A body from one file dressed from another and animated from a
    /// third, all on one skeleton by bone names.
    #[test]
    fn dressing_and_animating_by_bone_names() {
        let library = Model::load(asset("folk/animations.glb")).unwrap();
        let mut body = Model::load(asset("folk/man.glb")).unwrap();
        let mut clothes = Model::load(asset("folk/ranger_man.glb")).unwrap();
        assert!(body.animations.is_empty());
        let clips = body.add_animations_from(&library);
        assert_eq!(clips, library.animations.len());
        clothes.add_animations_from(&library);
        // Each clip moves this body's own bones.
        let walk = body.animation("Walk_Loop").unwrap();
        let foot = body.node("foot_l").unwrap();
        assert!(walk.channels.iter().any(|c| c.node == foot));
        assert!(walk.channels.iter().all(|c| c.node < body.nodes.len()));

        // Hiding: the skin under the clothes goes, the face and hands stay.
        let count =
            |m: &Model| m.meshes.iter().flat_map(|m| &m.primitives).map(|p| p.mesh.triangle_count()).sum::<usize>();
        let before = count(&body);
        let gone = body.hide_under(&clothes, 0.03, Some("Idle_Loop"));
        assert!(gone > before / 5 && gone < before * 9 / 10, "{gone} of {before}");
        assert_eq!(count(&body), before - gone);
        // Only what's left is kept, vertices too, still matched to their weights.
        for p in body.meshes.iter().flat_map(|m| &m.primitives) {
            let n = p.mesh.vertices.len();
            assert!(p.mesh.indices.iter().all(|&i| (i as usize) < n));
            let mut used = vec![false; n];
            p.mesh.indices.iter().for_each(|&i| used[i as usize] = true);
            assert!(used.iter().all(|&u| u));
            assert_eq!(p.skin.as_ref().map_or(n, Vec::len), n);
        }

        // Wearing: one model, its pose bends the clothes with the body.
        let (meshes, skins) = (body.meshes.len(), body.skins.len());
        assert_eq!(body.wear(&clothes), clothes.nodes.iter().filter(|n| n.mesh.is_some()).count());
        assert_eq!(body.meshes.len(), meshes + clothes.meshes.len());
        assert_eq!(body.skins.len(), skins + clothes.skins.len());
        let hand = body.node("hand_r").unwrap();
        assert!(body.skins[skins..].iter().all(|s| s.joints.contains(&hand)));
        let walk = body.animation("Walk_Loop").unwrap();
        let (a, b) = (walk.pose(&body, 0.0), walk.pose(&body, walk.duration / 2.0));
        let low = |pose: &crate::Pose| {
            let ms = body.posed_meshes(pose);
            let clothes = &ms[meshes..];
            clothes.iter().flatten().flat_map(|m| &m.vertices).map(|v| v.pos.z).sum::<f32>()
        };
        // Its stride is measured on every skinned mesh: the first is the
        // brows, the feet are the boots (it read 0 m/s from the brows).
        let walk_clip = body.animations.iter().position(|a| a.name == "Walk_Loop").unwrap();
        let st = body.stride(walk_clip);
        assert!(st.speed > 0.8 && st.speed < 1.3, "{st:?}");
        assert!(st.ground.abs() < 0.03, "{st:?}");
        // (The clothes' legs swing with the body's walk.)
        assert!((low(&a) - low(&b)).abs() > 1.0, "{} {}", low(&a), low(&b));
    }

    /// A rigid piece rides on the bone named like its parent; one on no
    /// bone stays where it stood.
    #[test]
    fn rigid_parts_are_worn_on_their_bones() {
        let node = |name: &str, parent: Option<usize>, children: Vec<usize>, y: f32, mesh: Option<usize>| Node {
            name: name.into(),
            parent,
            children,
            transform: Transform { translation: Vec3::new(0.0, y, 0.0), ..Default::default() },
            mesh,
            skin: None,
        };
        let mut body = Model {
            nodes: vec![node("hips", None, vec![1], 1.0, None), node("head", Some(0), vec![], 0.6, None)],
            roots: vec![0],
            ..Default::default()
        };
        let piece = Model {
            meshes: vec![ModelMesh::default(), ModelMesh::default()],
            nodes: vec![
                // The piece's own head stands lower (another body): the
                // helmet keeps its place on it, 0.1 over the joint.
                node("head", None, vec![1], 1.2, None),
                node("helmet", Some(0), vec![], 0.1, Some(0)),
                node("crate", None, vec![], 0.3, Some(1)),
            ],
            roots: vec![0, 2],
            ..Default::default()
        };
        assert_eq!(body.wear(&piece), 2);
        let world = body.world_transforms();
        let at = |name: &str| world[body.node(name).unwrap()].transform_point3(Vec3::ZERO);
        assert!(at("helmet").abs_diff_eq(Vec3::new(0.0, 1.7, 0.0), 1e-5), "{}", at("helmet"));
        assert!(at("crate").abs_diff_eq(Vec3::new(0.0, 0.3, 0.0), 1e-5), "{}", at("crate"));
        // Posed, the helmet follows the head.
        let mut pose = crate::Pose::rest(&body);
        pose.locals[body.node("head").unwrap()].translation.x = 0.5;
        let posed = pose.world(&body)[body.node("helmet").unwrap()].transform_point3(Vec3::ZERO);
        assert!(posed.abs_diff_eq(Vec3::new(0.5, 1.7, 0.0), 1e-5), "{posed}");
    }

    #[test]
    fn bad_bytes_are_an_error() {
        assert!(Model::from_slice(b"not a gltf").is_err());
    }
}
