//! Reading a game's files, the same way everywhere.
//!
//! On a desktop these read the disk. In the browser there is no disk: the
//! page fetches the game's files before it starts (`ae web` writes such a
//! page, with the `assets` folder beside it and a list of its files) and
//! these read them from memory, by the path the game asks for
//! (`assets/...`, as `asset_path!` gives it there).
//!
//! Loaders in the engine (fonts, art, models, sounds, scenes, scripts,
//! saves) read through here, so they work in both.

use std::io;
use std::path::Path;

/// A file's bytes.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    #[cfg(not(target_arch = "wasm32"))]
    return std::fs::read(path);
    #[cfg(target_arch = "wasm32")]
    return web::read(path.as_ref());
}

/// A text file.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    let bytes = read(path)?;
    String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// True if there is such a file.
pub fn exists(path: impl AsRef<Path>) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return path.as_ref().is_file();
    #[cfg(target_arch = "wasm32")]
    return web::has(path.as_ref());
}

/// The key a path has in the page's table: `/` separators, no `./`,
/// `a/../` folded away.
pub fn normalize(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for p in text.split('/') {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

#[cfg(target_arch = "wasm32")]
mod web {
    use std::io;
    use std::path::Path;

    use js_sys::{Map, Reflect, Uint8Array};
    use wasm_bindgen::JsCast;

    /// `globalThis.__ae_files`: a `Map` from path to `Uint8Array`, which
    /// the page fills before the game starts.
    fn files() -> Option<Map> {
        Reflect::get(&js_sys::global(), &"__ae_files".into()).ok()?.dyn_into().ok()
    }

    pub(super) fn read(path: &Path) -> io::Result<Vec<u8>> {
        let key = super::normalize(path);
        let missing = || io::Error::new(io::ErrorKind::NotFound, format!("{key}: not among the page's files"));
        let files = files().ok_or_else(missing)?;
        let bytes = files.get(&key.as_str().into());
        if bytes.is_undefined() {
            return Err(missing());
        }
        Ok(Uint8Array::new(&bytes).to_vec())
    }

    /// Whether the page has the file (without copying it out).
    pub(super) fn has(path: &Path) -> bool {
        files().is_some_and(|f| f.has(&super::normalize(path).as_str().into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_fold_to_one_key() {
        assert_eq!(normalize(Path::new("./assets/models/../art/a.aeg")), "assets/art/a.aeg");
        assert_eq!(normalize(Path::new("assets\\sounds\\x.ogg")), "assets/sounds/x.ogg");
        assert_eq!(normalize(Path::new("../up/x")), "../up/x");
    }

    #[test]
    fn reads_the_disk_here() {
        let me = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        assert!(read_to_string(me).unwrap().contains("ae_core"));
        assert!(exists(me) && !exists(concat!(env!("CARGO_MANIFEST_DIR"), "/no-such-file")));
    }
}
