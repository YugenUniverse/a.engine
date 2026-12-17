//! Rigged models made in code: bones, body parts skinned to them, and
//! clips written as functions. The result is an ordinary [`Model`], so it
//! goes through the same pipeline as an imported glTF (GPU skinning,
//! poses, cross-fades, every look).
//!
//! ```
//! use ae_asset::{Rig, Pose};
//! use ae_raster::glam::{Quat, Vec3};
//! use ae_raster::{Material, Mesh};
//!
//! let mut rig = Rig::new();
//! let base = rig.bone("base", None, Vec3::ZERO, Vec3::Y);
//! let top = rig.bone("top", Some(base), Vec3::Y, Vec3::Y * 2.0);
//! let mut stalk = Mesh::cylinder(0.1, 2.0, 12);
//! stalk.transform(ae_raster::glam::Mat4::from_translation(Vec3::Y));
//! rig.part("stalk", stalk, Material::default(), &[base, top], 0.3);
//! let mut model = rig.build();
//! let sway = model.clip("Sway", 2.0, 30.0, |t, pose| {
//!     pose.rotate(top.0, Quat::from_rotation_z((t * std::f32::consts::TAU).sin() * 0.4));
//! });
//! model.animations.push(sway);
//! ```

use ae_raster::glam::{Mat4, Quat, Vec3};
use ae_raster::{Material, Mesh};

use crate::anim::Pose;
use crate::model::{
    Animation, Channel, ChannelValues, Interpolation, Model, ModelMaterial, ModelMesh, Node, Primitive, Skin,
    SkinWeights, Transform,
};

/// A bone of a [`Rig`]: its index is its node in the built model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bone(pub usize);

/// Builds a skinned [`Model`] in code.
#[derive(Clone, Debug, Default)]
pub struct Rig {
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    /// Bone segments in model space at rest.
    heads: Vec<Vec3>,
    tails: Vec<Vec3>,
    parts: Vec<(String, Mesh, Material, Vec<SkinWeights>)>,
}

impl Rig {
    /// No bones, no parts.
    pub fn new() -> Self {
        Self::default()
    }

    /// A bone from `head` (where it turns) to `tail`, in model space at
    /// rest. Bones rest unrotated: clips turn them from there.
    pub fn bone(&mut self, name: &str, parent: Option<Bone>, head: Vec3, tail: Vec3) -> Bone {
        self.names.push(name.to_string());
        self.parents.push(parent.map(|p| p.0));
        self.heads.push(head);
        self.tails.push(tail);
        Bone(self.names.len() - 1)
    }

    /// Bones added.
    pub fn bone_count(&self) -> usize {
        self.names.len()
    }

    /// A part skinned to `bones` by distance: each vertex follows the
    /// bone segment nearest to it, blending with any other within `blend`
    /// (world units) of that, so joints bend smoothly.
    /// With no bones it follows the first bone of the rig.
    pub fn part(&mut self, name: &str, mesh: Mesh, material: Material, bones: &[Bone], blend: f32) {
        let weights = mesh.vertices.iter().map(|v| self.weights_at(v.pos, bones, blend)).collect();
        self.parts.push((name.to_string(), mesh, material, weights));
    }

    /// A part moving rigidly with one bone.
    pub fn part_rigid(&mut self, name: &str, mesh: Mesh, material: Material, bone: Bone) {
        let w = SkinWeights { joints: [bone.0 as u16, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] };
        let weights = vec![w; mesh.vertices.len()];
        self.parts.push((name.to_string(), mesh, material, weights));
    }

    fn weights_at(&self, p: Vec3, bones: &[Bone], blend: f32) -> SkinWeights {
        let dist = |b: &Bone| segment_distance(p, self.heads[b.0], self.tails[b.0]);
        let mut near: Vec<(f32, usize)> = bones.iter().map(|b| (dist(b), b.0)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some(&(closest, _)) = near.first() else {
            // No bones given: rigid on the first (all-zero weights would
            // squash the part to the origin).
            return SkinWeights { joints: [0; 4], weights: [1.0, 0.0, 0.0, 0.0] };
        };
        let blend = blend.max(1e-6);
        let mut out = SkinWeights::default();
        let mut sum = 0.0;
        for (k, &(d, b)) in near.iter().take(4).enumerate() {
            let w = (1.0 - (d - closest) / blend).max(0.0).powi(2);
            out.joints[k] = b as u16;
            out.weights[k] = w;
            sum += w;
        }
        out.weights = out.weights.map(|w| w / sum);
        out
    }

    /// The model: one node per bone (rest transforms relative to the
    /// parent), one skinned mesh, no clips yet (add them with
    /// [`Model::clip`]). Parts with the same material become one primitive
    /// (one draw: color them with vertex colors to share a material), their
    /// UVs rescaled to world units first so surface glyphs come out the
    /// same size on every part.
    pub fn build(self) -> Model {
        let n = self.names.len();
        let mut nodes: Vec<Node> = (0..n)
            .map(|i| Node {
                name: self.names[i].clone(),
                parent: self.parents[i],
                children: Vec::new(),
                transform: Transform {
                    translation: self.heads[i] - self.parents[i].map_or(Vec3::ZERO, |p| self.heads[p]),
                    ..Transform::default()
                },
                mesh: None,
                skin: None,
            })
            .collect();
        for (i, parent) in self.parents.iter().enumerate() {
            if let Some(p) = *parent {
                nodes[p].children.push(i);
            }
        }
        let mut materials: Vec<ModelMaterial> = Vec::new();
        let mut primitives: Vec<Primitive> = Vec::new();
        for (name, mut mesh, material, weights) in self.parts {
            let scale = mesh.uv_world_scale();
            mesh.vertices.iter_mut().for_each(|v| v.uv *= scale);
            match materials.iter().position(|m| m.material == material) {
                Some(i) => {
                    let p = &mut primitives[i];
                    p.mesh.merge(&mesh);
                    p.skin.get_or_insert_with(Vec::new).extend(weights);
                }
                None => {
                    materials.push(ModelMaterial { name, material, texture: None });
                    primitives.push(Primitive { mesh, material: Some(materials.len() - 1), skin: Some(weights) });
                }
            }
        }
        let mesh_node = nodes.len();
        nodes.push(Node { name: "body".into(), mesh: Some(0), skin: Some(0), ..Node::default() });
        let mut roots: Vec<usize> = (0..n).filter(|&i| self.parents[i].is_none()).collect();
        roots.push(mesh_node);
        Model {
            meshes: vec![ModelMesh { name: "body".into(), primitives }],
            materials,
            textures: Vec::new(),
            nodes,
            roots,
            skins: vec![Skin {
                name: "rig".into(),
                joints: (0..n).collect(),
                inverse_bind: self.heads.iter().map(|&h| Mat4::from_translation(-h)).collect(),
            }],
            animations: Vec::new(),
        }
    }
}

/// Distance from `p` to the segment `a`–`b`.
fn segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let t = if ab.length_squared() > 1e-12 { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
    p.distance(a + ab * t)
}

impl Pose {
    /// Turn node `node` by `q` on top of its current rotation (in its
    /// parent's frame, about its own head).
    pub fn rotate(&mut self, node: usize, q: Quat) {
        if let Some(l) = self.locals.get_mut(node) {
            l.rotation = (q * l.rotation).normalize();
        }
    }

    /// Move node `node` by `v` (in its parent's frame).
    pub fn translate(&mut self, node: usize, v: Vec3) {
        if let Some(l) = self.locals.get_mut(node) {
            l.translation += v;
        }
    }
}

impl Model {
    /// A clip written as a function: `pose(t, pose)` moves the rest pose to
    /// time `t` (seconds, 0..`duration`); it is sampled `fps` times a
    /// second into linear keyframes for every node it moves. For a loop,
    /// make the function periodic.
    pub fn clip(&self, name: &str, duration: f32, fps: f32, pose: impl Fn(f32, &mut Pose)) -> Animation {
        let steps = ((duration * fps).ceil() as usize).max(1);
        let times: Vec<f32> = (0..=steps).map(|i| duration * i as f32 / steps as f32).collect();
        let rest = Pose::rest(self);
        let poses: Vec<Pose> = times
            .iter()
            .map(|&t| {
                let mut p = rest.clone();
                pose(t, &mut p);
                p
            })
            .collect();
        let mut channels = Vec::new();
        for node in 0..self.nodes.len() {
            let r = rest.locals[node];
            let moved = |f: &dyn Fn(&Transform) -> bool| poses.iter().any(|p| f(&p.locals[node]));
            let channel = |values| Channel { node, interpolation: Interpolation::Linear, times: times.clone(), values };
            if moved(&|l| !l.rotation.abs_diff_eq(r.rotation, 1e-6)) {
                channels
                    .push(channel(ChannelValues::Rotation(poses.iter().map(|p| p.locals[node].rotation).collect())));
            }
            if moved(&|l| !l.translation.abs_diff_eq(r.translation, 1e-6)) {
                channels.push(channel(ChannelValues::Translation(
                    poses.iter().map(|p| p.locals[node].translation).collect(),
                )));
            }
            if moved(&|l| !l.scale.abs_diff_eq(r.scale, 1e-6)) {
                channels.push(channel(ChannelValues::Scale(poses.iter().map(|p| p.locals[node].scale).collect())));
            }
        }
        Animation { name: name.to_string(), channels, duration, events: Vec::new() }
    }

    /// The node with this name.
    pub fn node(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin_mesh;

    fn stalk() -> (Model, Bone) {
        let mut rig = Rig::new();
        let base = rig.bone("base", None, Vec3::ZERO, Vec3::Y);
        let top = rig.bone("top", Some(base), Vec3::Y, Vec3::Y * 2.0);
        // A tube with rings every 25 cm, so the bend shows.
        let profile: Vec<_> = (0..=8).map(|k| ae_raster::glam::Vec2::new(0.1, k as f32 * 0.25)).collect();
        rig.part("stalk", Mesh::lathe(&profile, 8), Material::default(), &[base, top], 0.2);
        (rig.build(), top)
    }

    /// A part given no bones stays whole (rigid on the first bone), not
    /// squashed to the origin by all-zero weights.
    #[test]
    fn a_part_without_bones_keeps_its_shape() {
        let mut rig = Rig::new();
        rig.bone("only", None, Vec3::ZERO, Vec3::Y);
        let mut cube = Mesh::cube(1.0);
        cube.transform(Mat4::from_translation(Vec3::new(2.0, 1.0, 0.0)));
        rig.part("loose", cube.clone(), Material::default(), &[], 0.1);
        let m = rig.build();
        let prim = &m.meshes[0].primitives[0];
        let rest = skin_mesh(prim, &Pose::rest(&m).skin_matrices(&m, 0));
        for (a, b) in rest.vertices.iter().zip(&cube.vertices) {
            assert!(a.pos.distance(b.pos) < 1e-5, "{} became {}", b.pos, a.pos);
        }
    }

    #[test]
    fn weights_follow_the_nearest_bone_and_blend_at_the_joint() {
        let (m, top) = stalk();
        let prim = &m.meshes[0].primitives[0];
        let w = prim.skin.as_ref().unwrap();
        for (v, w) in prim.mesh.vertices.iter().zip(w) {
            assert!((w.weights.iter().sum::<f32>() - 1.0).abs() < 1e-5);
            let on_top: f32 = (0..4).filter(|&k| w.joints[k] as usize == top.0).map(|k| w.weights[k]).sum();
            if v.pos.y > 1.3 {
                assert!(on_top > 0.99, "{} at {}", on_top, v.pos.y);
            }
            if v.pos.y < 0.7 {
                assert!(on_top < 0.01, "{} at {}", on_top, v.pos.y);
            }
            if (v.pos.y - 1.0).abs() < 1e-4 {
                assert!(on_top > 0.2 && on_top < 0.8, "the joint blends: {on_top}");
            }
        }
    }

    #[test]
    fn rest_pose_keeps_the_mesh_and_clips_bend_it() {
        let (mut m, top) = stalk();
        let prim = m.meshes[0].primitives[0].clone();
        let rest = skin_mesh(&prim, &Pose::rest(&m).skin_matrices(&m, 0));
        for (a, b) in rest.vertices.iter().zip(&prim.mesh.vertices) {
            assert!(a.pos.distance(b.pos) < 1e-5);
        }
        let clip = m.clip("Bend", 1.0, 20.0, |t, p| {
            p.rotate(top.0, Quat::from_rotation_z((t * std::f32::consts::TAU).sin() * std::f32::consts::FRAC_PI_2))
        });
        assert_eq!(clip.channels.len(), 1, "only the top bone moves");
        m.animations.push(clip);
        // A quarter in: the top bent 90° toward -x, so the tip is at (-1, 1).
        let bent = skin_mesh(&prim, &m.animations[0].pose(&m, 0.25).skin_matrices(&m, 0));
        let tip = bent.vertices.iter().map(|v| v.pos).fold(Vec3::ZERO, |a, p| if p.x < a.x { p } else { a });
        assert!((tip.x + 1.0).abs() < 0.15 && (tip.y - 1.0).abs() < 0.15, "{tip}");
        // The base did not move.
        let base = bent.vertices.iter().filter(|v| v.pos.y < 0.3).all(|v| v.pos.x.abs() <= 0.1001);
        assert!(base);
    }
}
