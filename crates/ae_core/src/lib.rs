//! a.engine core: the cell grid and everything you can draw into it.
//!
//! Nothing in this crate knows how the grid is shown; backends live in
//! `ae_render`. That separation is what lets one game run in a GPU window
//! and in a terminal unchanged.

pub mod boxdraw;
pub mod cell;
pub mod color;
pub mod cp437;
pub mod geom;
pub mod grid;
pub mod input;
pub mod layers;
pub mod markup;

pub use boxdraw::BoxStyle;
pub use cell::{Cell, CellFlags};
pub use color::{Rgba, rgb};
pub use geom::{Point, Rect, pt};
pub use grid::{Blend, Grid};
pub use input::{Event, Key, KeyEvent, KeyState, Mods, MouseButton, MouseEvent, MouseKind};
pub use layers::{Layer, Layers};
