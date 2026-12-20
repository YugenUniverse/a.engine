//! a.engine backends: how a [`Grid`] reaches the screen and how input comes back.
//!
//! - [`terminal::TermBackend`]: a real terminal via crossterm (ANSI, truecolor).
//! - [`headless::Headless`]: no output; scripted input. For tests and CI.
//! - [`gpu::GpuBackend`]: a native window drawn with wgpu (glyph atlas + post FX);
//!   in the browser, a canvas (`gpu::run_web`, in builds for the browser).

#![warn(missing_docs)]

use std::io;
use std::time::Duration;

use ae_core::{Event, Grid};

pub mod gpu;
pub mod headless;
#[cfg(not(target_arch = "wasm32"))]
pub mod terminal;

pub use gpu::{GpuContext, GridLayer, Layer, PostFx};

/// Anything that can show a grid and report input.
pub trait Backend {
    /// Show `grid`. Called once per frame.
    fn present(&mut self, grid: &Grid) -> io::Result<()>;

    /// Wait up to `timeout`, appending every input event that arrives to `out`.
    fn poll(&mut self, timeout: Duration, out: &mut Vec<Event>) -> io::Result<()>;

    /// True if key-release events are reported (so "is key held" works).
    fn supports_key_release(&self) -> bool;

    /// True when the backend has nothing more to do (a headless run is over).
    fn finished(&self) -> bool {
        false
    }

    /// Screen effects; backends that cannot do them ignore this.
    fn set_post_fx(&mut self, _fx: PostFx) {}

    /// How many cells fit the output right now (window at the current zoom,
    /// or the terminal size). `None` if the output has no natural size.
    fn output_cells(&self) -> Option<ae_core::Point> {
        None
    }

    /// Pixel zoom (1 = one font pixel per screen pixel). Only the GPU
    /// window zooms; a terminal's font size is the terminal's business.
    fn zoom(&self) -> u32 {
        1
    }

    /// Set the pixel zoom (ignored where there is none).
    fn set_zoom(&mut self, _zoom: u32) {}

    /// Simulated time: the loop advances exactly one frame per step instead
    /// of waiting for real time (headless runs are deterministic and fast).
    fn fixed_step(&self) -> bool {
        false
    }

    /// The window as it shows `grid` now (backdrop and screen effects
    /// included), for screenshots. `None` where there is no window.
    fn screenshot(&mut self, _grid: &Grid) -> Option<Result<ae_font::software::Image, String>> {
        None
    }

    /// Cell width divided by cell height (≈0.5 for terminals).
    fn cell_aspect(&self) -> f32 {
        0.5
    }

    /// The GPU device behind the output, to share with other renderers
    /// (3D). `None` for terminals and headless runs.
    fn gpu(&self) -> Option<GpuContext> {
        None
    }

    /// Size in output pixels that a grid of `cells` covers: the size to
    /// render a [`Layer`] at so it maps 1:1 onto screen pixels.
    fn layer_px(&self, _cells: ae_core::Point) -> Option<(u32, u32)> {
        None
    }

    /// Draw `layer` under the grid; cells with a transparent background
    /// show it. Backends without a GPU ignore it.
    fn set_backdrop(&mut self, _layer: Option<Layer>) {}

    /// Short name, for logs and the debug overlay.
    fn name(&self) -> &'static str;

    /// Longer description (e.g. GPU adapter and graphics API).
    fn info(&self) -> String {
        self.name().to_string()
    }
}
