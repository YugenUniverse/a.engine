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

/// What a folder holds: each name, and whether it is a folder, sorted by
/// name (nothing if there's no such folder). In the browser, from the
/// paths of the page's files.
pub fn list(dir: impl AsRef<Path>) -> Vec<(String, bool)> {
    #[cfg(not(target_arch = "wasm32"))]
    let mut out: Vec<(String, bool)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path().is_dir())))
        .collect();
    #[cfg(target_arch = "wasm32")]
    let mut out = under(&normalize(dir.as_ref()), web::keys());
    out.sort();
    out
}

/// The names directly under `dir` (a normalized path), given every file's
/// key: a name with more after it is a folder.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn under(dir: &str, keys: Vec<String>) -> Vec<(String, bool)> {
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let mut out: Vec<(String, bool)> = Vec::new();
    for k in &keys {
        let Some(rest) = k.strip_prefix(&prefix) else { continue };
        let entry = match rest.split_once('/') {
            Some((folder, _)) => (folder.to_string(), true),
            None => (rest.to_string(), false),
        };
        if !entry.0.is_empty() && !out.contains(&entry) {
            out.push(entry);
        }
    }
    out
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

    /// Every file's key.
    pub(super) fn keys() -> Vec<String> {
        let Some(files) = files() else { return Vec::new() };
        files.keys().into_iter().flatten().filter_map(|k| k.as_string()).collect()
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
    fn folders_from_the_pages_file_paths() {
        let keys = [
            "assets/mods/b/x.rhai",
            "assets/mods/a/prefabs/p.ron",
            "assets/mods/a/y.rhai",
            "assets/mods/readme.txt",
            "assets/modsx/z",
        ];
        let mut got = under("assets/mods", keys.iter().map(|k| k.to_string()).collect());
        got.sort();
        let want = [("a", true), ("b", true), ("readme.txt", false)].map(|(n, d)| (n.to_string(), d));
        assert_eq!(got, want);
        assert_eq!(under("assets/mods/a", keys.iter().map(|k| k.to_string()).collect()).len(), 2);
        assert!(under("nowhere", keys.iter().map(|k| k.to_string()).collect()).is_empty());
        // And the disk here.
        let here = list(env!("CARGO_MANIFEST_DIR"));
        assert!(here.contains(&("src".to_string(), true)) && here.contains(&("Cargo.toml".to_string(), false)));
        assert!(list("/no/such/folder").is_empty());
    }

    #[test]
    fn reads_the_disk_here() {
        let me = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        assert!(read_to_string(me).unwrap().contains("ae_core"));
        assert!(exists(me) && !exists(concat!(env!("CARGO_MANIFEST_DIR"), "/no-such-file")));
    }
}
