//! Shader sources, and hot reload: edit a `.wgsl` and see it without
//! restarting.
//!
//! The shaders are built into the binary. [`Gpu3D::watch_shaders`] points
//! at a folder with the same files (usually this crate's own `src`,
//! [`Gpu3D::SHADER_SOURCE_DIR`]); from then on they're read from there,
//! and [`Gpu3D::poll_shaders`] (once a frame) rebuilds every pipeline when
//! one changes. A shader that doesn't compile is reported with its line
//! and the running pipelines are kept, so a typo never stops the game.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, SystemTime};

use web_time::Instant;

use crate::Gpu3D;

/// Every shader file, built in.
const EMBEDDED: [(&str, &str); 10] = [
    ("scene.wgsl", include_str!("scene.wgsl")),
    ("sprites.wgsl", include_str!("sprites.wgsl")),
    ("field.wgsl", include_str!("field.wgsl")),
    ("particles.wgsl", include_str!("particles.wgsl")),
    ("skin.wgsl", include_str!("skin.wgsl")),
    ("ascii.wgsl", include_str!("ascii.wgsl")),
    ("layer.wgsl", include_str!("layer.wgsl")),
    ("bloom.wgsl", include_str!("bloom.wgsl")),
    ("letters.wgsl", include_str!("letters.wgsl")),
    ("painted.wgsl", include_str!("painted.wgsl")),
];

/// The shader programs: files put together (later ones see the earlier
/// ones' declarations).
const PROGRAMS: [&[&str]; 10] = [
    &["scene.wgsl"],
    &["scene.wgsl", "sprites.wgsl"],
    &["scene.wgsl", "sprites.wgsl", "field.wgsl"],
    &["scene.wgsl", "sprites.wgsl", "particles.wgsl"],
    &["skin.wgsl"],
    &["ascii.wgsl"],
    &["layer.wgsl"],
    &["bloom.wgsl"],
    &["letters.wgsl"],
    &["painted.wgsl"],
];

/// Where shaders are read from while watched (one folder for the process:
/// every renderer reads the same sources).
static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// A shader file's source: from the watched folder if there is one (and
/// the file is there), otherwise built in.
pub(crate) fn source(name: &str) -> Cow<'static, str> {
    let embedded = EMBEDDED.iter().find(|(n, _)| *n == name).map_or("", |(_, s)| *s);
    if let Ok(dir) = DIR.read()
        && let Some(dir) = dir.as_ref()
        && let Ok(text) = ae_core::files::read_to_string(dir.join(name))
    {
        return Cow::Owned(text);
    }
    Cow::Borrowed(embedded)
}

/// Parse and validate every program, as the GPU will see it: the first
/// error, with the file it's in and its line there.
pub(crate) fn validate() -> Result<(), String> {
    for names in PROGRAMS {
        let parts: Vec<Cow<str>> = names.iter().map(|n| source(n)).collect();
        let src = parts.join("\n");
        let fail = |offset: Option<usize>, message: String| match offset.and_then(|at| locate(names, &parts, at)) {
            Some((name, line)) => format!("{name}:{line}: {message}"),
            None => format!("{}: {message}", names.join(" + ")),
        };
        let module = naga::front::wgsl::parse_str(&src).map_err(|e| {
            let at = e.location(&src).map(|l| l.offset as usize);
            fail(at, e.message().to_string())
        })?;
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .map_err(|e| {
                let at = e.spans().next().map(|(s, _)| s.to_range().map_or(0, |r| r.start));
                fail(at, format!("{}", e.as_inner()))
            })?;
    }
    Ok(())
}

/// Which file of a program (`parts` joined by newlines) byte `at` is in,
/// and its line there (from 1).
fn locate<'a>(names: &[&'a str], parts: &[Cow<str>], at: usize) -> Option<(&'a str, usize)> {
    let mut start = 0;
    for (name, part) in names.iter().zip(parts) {
        let end = start + part.len() + 1;
        if at < end {
            let before = part.get(..(at - start).min(part.len()))?;
            return Some((name, before.matches('\n').count() + 1));
        }
        start = end;
    }
    None
}

/// What's being watched.
pub(crate) struct Watch {
    stamps: Vec<Option<SystemTime>>,
    last: Instant,
}

fn stamps(dir: &Path) -> Vec<Option<SystemTime>> {
    EMBEDDED.iter().map(|(n, _)| std::fs::metadata(dir.join(n)).and_then(|m| m.modified()).ok()).collect()
}

impl Gpu3D {
    /// This crate's shader folder, for [`Gpu3D::watch_shaders`] while
    /// developing (where the `.wgsl` files are on the machine that built it).
    pub const SHADER_SOURCE_DIR: &'static str = concat!(env!("CARGO_MANIFEST_DIR"), "/src");

    /// Read the shaders from `dir` from now on and reload them when they
    /// change (see [`Gpu3D::poll_shaders`]). Files missing there stay the
    /// built-in ones. If they differ from the built-in ones, rebuilds the
    /// pipelines from them now; an error keeps the built-in ones running.
    pub fn watch_shaders(&mut self, dir: impl Into<PathBuf>) -> Result<(), String> {
        let dir = dir.into();
        self.shader_watch = Some(Watch { stamps: stamps(&dir), last: Instant::now() });
        if let Ok(mut d) = DIR.write() {
            *d = Some(dir);
        }
        // Usually the files are what was built in: nothing to rebuild.
        if EMBEDDED.iter().all(|(n, s)| source(n) == *s) {
            return Ok(());
        }
        self.reload_shaders()
    }

    /// Reload the shaders if a file changed since last time (checked at
    /// most every 0.3 s): `None` if nothing changed, else how the reload
    /// went. Call once a frame while watching.
    pub fn poll_shaders(&mut self) -> Option<Result<(), String>> {
        let w = self.shader_watch.as_mut()?;
        if w.last.elapsed() < Duration::from_millis(300) {
            return None;
        }
        w.last = Instant::now();
        let dir = DIR.read().ok()?.clone()?;
        let now = stamps(&dir);
        if now == w.stamps {
            return None;
        }
        w.stamps = now;
        Some(self.reload_shaders())
    }

    /// Rebuild every pipeline from the current shader sources. Nothing
    /// else changes (meshes, textures, particles, the ground field stay).
    /// On an error the running pipelines are kept.
    pub fn reload_shaders(&mut self) -> Result<(), String> {
        validate()?;
        // Build fresh pipelines the usual way (identical bind group
        // layouts are interchangeable in wgpu, so they work with every
        // existing bind group), catching what validation can't see
        // (bindings that don't match the layouts).
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let fresh = Gpu3D::with_device(self.device.clone(), self.queue.clone(), self.adapter_name.clone());
        let skin = self.skin_pass.as_ref().map(|_| crate::skin::SkinPass::new(&self.device));
        let particles =
            self.particle_pass.as_ref().map(|_| crate::particles::ParticlePass::new(&self.device, &self.globals));
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(e.to_string());
        }
        self.take_pipelines(fresh);
        if let (Some(s), Some(fresh)) = (&mut self.skin_pass, skin) {
            s.take_pipeline(fresh);
        }
        if let (Some(p), Some(fresh)) = (&mut self.particle_pass, particles) {
            p.take_pipeline(fresh);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_point_at_their_file_and_line() {
        let parts = [Cow::Borrowed("a\nb\n"), Cow::Borrowed("c\nd")];
        let names = ["one.wgsl", "two.wgsl"];
        // The joined program: "a\nb\n" + "\n" + "c\nd".
        assert_eq!(locate(&names, &parts, 0), Some(("one.wgsl", 1)));
        // At the start of a line (column 0): that line, not the one before.
        assert_eq!(locate(&names, &parts, 2), Some(("one.wgsl", 2)));
        assert_eq!(locate(&names, &parts, 5), Some(("two.wgsl", 1)));
        assert_eq!(locate(&names, &parts, 7), Some(("two.wgsl", 2)));
        assert_eq!(locate(&names, &parts, 50), None);
    }
}
