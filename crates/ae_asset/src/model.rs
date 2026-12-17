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

    #[test]
    fn bad_bytes_are_an_error() {
        assert!(Model::from_slice(b"not a gltf").is_err());
    }
}
