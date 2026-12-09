//! a.engine assets.
//!
//! - [`Model`]: glTF 2.0 models (`.gltf` / `.glb`): meshes, materials,
//!   textures, the node hierarchy, skins and animations, in engine types.
//! - [`Pose`]: skeletal animation: sample clips, blend, skin.

pub mod anim;
pub mod model;

pub use anim::{Pose, skin_mesh};

pub use model::{
    Animation, Channel, ChannelValues, Interpolation, Model, ModelMaterial, ModelMesh, Node, Primitive, Skin,
    SkinWeights, Transform,
};
