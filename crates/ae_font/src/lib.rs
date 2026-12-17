//! a.engine fonts and glyph rasterization.
//!
//! - [`FontSpec`] / [`Font`]: TTF (bundled Noto Sans Mono by default), CP437
//!   sheets, the built-in 8×8 bitmap font, or the tiny 4×6 and 6×8 fonts
//!   for dense grids ([`tiny`]).
//! - [`procedural`]: seamless box-drawing, block and braille glyphs.
//! - [`Atlas`]: on-demand glyph texture for GPU renderers.
//! - [`software`]: CPU grid → image renderer (snapshots, PNG export).

#![warn(missing_docs)]

pub mod atlas;
pub mod font;
pub mod mask;
pub mod procedural;
pub mod software;
pub mod tiny;

pub use atlas::Atlas;
pub use font::{Font, FontError, FontSource, FontSpec};
pub use mask::Mask;
pub use software::Image;
