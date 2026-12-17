//! a.engine assets.
//!
//! - [`Model`]: glTF 2.0 models (`.gltf` / `.glb`): meshes, materials,
//!   textures, the node hierarchy, skins and animations, in engine types.
//! - [`Pose`]: skeletal animation: sample clips, blend, skin.
//! - [`Rig`]: rigged models made in code, with clips written as functions.
//! - [`Humanoid`]: a ready robed figure made with it (idle, walk, run).

#![warn(missing_docs)]

pub mod anim;
pub mod assets;
pub mod humanoid;
pub mod model;
pub mod paths;
pub mod player;
pub mod quadruped;
pub mod rig;

pub use anim::{Pose, Stride, skin_mesh};
pub use assets::{Asset, AssetEvent, AssetEventKind, AssetId, Assets, Handle, LoadState};
pub use humanoid::{Held, Humanoid};
pub use player::{FiredEvent, Mask, Play, Player};
pub use quadruped::{Ears, Quadruped};
pub use rig::{Bone, Rig};

pub use model::{
    AnimEvent, Animation, Channel, ChannelValues, Interpolation, Model, ModelMaterial, ModelMesh, Node, Primitive,
    Skin, SkinWeights, Transform,
};
