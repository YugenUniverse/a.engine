//! Where a game's files are, in development and when shipped.
//!
//! [`asset_path!`](crate::asset_path) gives the path of a file under the
//! game's `assets` folder. The folder is looked for, in order:
//!
//! 1. `AE_ASSETS` (an environment variable naming the folder);
//! 2. `assets` next to the executable (a packaged game, see `ae pack`);
//! 3. `../Resources/assets` from the executable (inside a macOS `.app`);
//! 4. the `assets` folder of the crate that names the file, where it was
//!    built (development: `cargo run`).
//!
//! In the browser it is `assets`, beside the page (`ae web` puts it
//! there and the page loads its files; see `ae_core::files`).
//!
//! ```
//! let fox = ae_asset::asset_path!("models/fox/fox.glb");
//! assert!(fox.ends_with("assets/models/fox/fox.glb"));
//! ```

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The path of `file` under the game's `assets` folder (see the module
/// docs for where that is).
#[macro_export]
macro_rules! asset_path {
    ($file:expr) => {
        $crate::paths::resolve(concat!(env!("CARGO_MANIFEST_DIR"), "/assets"), $file)
    };
}

/// The shipped assets folder, if the game runs from a package.
fn shipped() -> Option<&'static Path> {
    if cfg!(target_arch = "wasm32") {
        return Some(Path::new("assets"));
    }
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        if let Some(dir) = std::env::var_os("AE_ASSETS") {
            return Some(PathBuf::from(dir));
        }
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        [dir.join("assets"), dir.join("../Resources/assets")].into_iter().find(|d| d.is_dir())
    })
    .as_deref()
}

/// The assets folder: the shipped one, else `dev` (where it was built).
pub fn assets_dir(dev: &str) -> PathBuf {
    shipped().map_or_else(|| PathBuf::from(dev), Path::to_path_buf)
}

/// `file` under [`assets_dir`]`(dev)`. Use [`asset_path!`](crate::asset_path),
/// which fills in `dev`.
pub fn resolve(dev: &str, file: impl AsRef<Path>) -> PathBuf {
    assets_dir(dev).join(file)
}

#[cfg(test)]
mod tests {
    #[test]
    fn development_paths_point_into_the_crate() {
        // (No package around the test binary: the crate's own folder.)
        let p = crate::asset_path!("x/y.txt");
        assert_eq!(p, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/x/y.txt")));
    }
}
