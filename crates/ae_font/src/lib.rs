//! a.engine fonts and glyph rasterization.
//!
//! - [`FontSpec`] / [`Font`]: TTF (bundled Noto Sans Mono by default), CP437
//!   sheets, or the built-in 8×8 bitmap font.
//! - [`procedural`]: seamless box-drawing, block and braille glyphs.
//! - [`Atlas`]: on-demand glyph texture for GPU renderers.
//! - [`software`]: CPU grid → image renderer (snapshots, PNG export).

pub mod atlas;
pub mod font;
pub mod mask;
pub mod procedural;
pub mod software;

pub use atlas::Atlas;
pub use font::{Font, FontError, FontSource, FontSpec};
pub use mask::Mask;
pub use software::Image;
