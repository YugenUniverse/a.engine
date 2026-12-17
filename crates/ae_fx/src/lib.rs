//! a.engine effects: the "juice" that makes a grid feel alive.
//!
//! - [`particles`]: bursts of glyphs (sparks, blood, smoke, embers, magic).
//! - [`ease`]: easing curves and [`ease::Tween`].
//! - [`shake`]: trauma-based screen shake (pair with `Layer::offset`).
//! - [`noise`]: smooth noise and a torch `flicker`.

#![warn(missing_docs)]

pub mod ease;
pub mod noise;
pub mod particles;
pub mod shake;

pub use ease::Tween;
pub use noise::flicker;
pub use particles::{ParticleSpec, Particles};
pub use shake::Shake;
