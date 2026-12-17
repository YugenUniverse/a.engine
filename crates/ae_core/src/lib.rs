//! a.engine core: the cell grid and everything you can draw into it.
//!
//! Nothing in this crate knows how the grid is shown; backends live in
//! `ae_render`. That separation is what lets one game run in a GPU window
//! and in a terminal unchanged.

#![warn(missing_docs)]

pub mod anim;
pub mod array2d;
pub mod boxdraw;
pub mod camera;
pub mod cell;
pub mod color;
pub mod cp437;
pub mod export;
pub mod files;
pub mod geom;
pub mod grid;
pub mod input;
pub mod jobs;
pub mod layers;
pub mod markup;
pub mod rng;
pub mod ui;

pub use anim::{AnimFrame, AnimPlayer, Animation, FrameEvent, Playback, Tag};
pub use array2d::Array2D;
pub use boxdraw::BoxStyle;
pub use camera::Camera2D;
pub use cell::{Cell, CellFlags};
pub use color::{Rgba, rgb};
pub use geom::{Point, Rect, pt};
pub use grid::{Blend, Grid};
pub use input::{
    Event, Key, KeyEvent, KeyState, Mods, MouseButton, MouseEvent, MouseKind, PadAxis, PadButton, PadEvent,
};
pub use layers::{Layer, Layers};
pub use rng::Rng;
pub use ui::MessageLog;
