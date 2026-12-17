//! A backend with no output, for tests, CI and golden snapshots.

use std::io;
use std::time::Duration;

use ae_core::{Event, Grid};

use crate::Backend;

/// Runs a fixed number of frames, feeding scripted events, and keeps the
/// last presented grid.
pub struct Headless {
    frames: u32,
    frame: u32,
    script: Vec<(u32, Event)>,
    last: Option<Grid>,
}

impl Headless {
    /// Run `frames` frames with no input.
    pub fn new(frames: u32) -> Self {
        Self { frames, frame: 0, script: Vec::new(), last: None }
    }

    /// Deliver `event` at the start of frame `frame` (0-based).
    pub fn with_event(mut self, frame: u32, event: Event) -> Self {
        self.script.push((frame, event));
        self
    }

    /// The last grid presented.
    pub fn last_frame(&self) -> Option<&Grid> {
        self.last.as_ref()
    }

    /// The last frame presented, if any.
    pub fn into_last_frame(self) -> Option<Grid> {
        self.last
    }
}

impl Backend for Headless {
    fn present(&mut self, grid: &Grid) -> io::Result<()> {
        match &mut self.last {
            Some(g) if g.size() == grid.size() => g.clone_from(grid),
            last => *last = Some(grid.clone()),
        }
        self.frame += 1;
        Ok(())
    }

    fn poll(&mut self, _timeout: Duration, out: &mut Vec<Event>) -> io::Result<()> {
        let f = self.frame;
        out.extend(self.script.iter().filter(|(at, _)| *at == f).map(|(_, e)| e.clone()));
        Ok(())
    }

    fn supports_key_release(&self) -> bool {
        false
    }

    fn fixed_step(&self) -> bool {
        true
    }

    fn finished(&self) -> bool {
        self.frame >= self.frames
    }

    fn name(&self) -> &'static str {
        "headless"
    }
}
