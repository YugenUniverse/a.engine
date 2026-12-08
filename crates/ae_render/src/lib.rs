//! a.engine backends: how a [`Grid`] reaches the screen and how input comes back.
//!
//! - [`terminal::TermBackend`]: a real terminal via crossterm (ANSI, truecolor).
//! - [`headless::Headless`]: no output; scripted input. For tests and CI.
//! - [`gpu::GpuBackend`]: a native window drawn with wgpu (glyph atlas + post FX).

use std::io;
use std::time::Duration;

use ae_core::{Event, Grid};

pub mod gpu;
pub mod headless;
pub mod terminal;

pub use gpu::PostFx;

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

    /// Short name, for logs and the debug overlay.
    fn name(&self) -> &'static str;

    /// Longer description (e.g. GPU adapter and graphics API).
    fn info(&self) -> String {
        self.name().to_string()
    }
}
