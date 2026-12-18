//! a.engine game frameworks: what most games need around their play.
//!
//! - [`Stack`]: the game's states (title, play, pause, a menu over it),
//!   pushed and popped.
//! - [`Store`]: where a game keeps things between runs: its settings
//!   ([`Store::load_settings`], any serde type, as RON in the config
//!   folder) and its saves ([`Store::save`] / [`Store::load`] in the data
//!   folder, versioned: [`Store::load_with`] reads an older save as the
//!   type that version wrote, for the game to bring up to date).
//! - [`Strings`]: text by key in each language, from `key = text` files,
//!   falling back to the first language, then to the key.
//!
//! A world's entities go into a save through `ae_world`'s scene registry
//! (`SceneRegistry::save` gives RON text: keep it in the save's data).

#![warn(missing_docs)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

// ----- states -------------------------------------------------------------------

/// The game's states, the one on top running (a pause menu over play,
/// settings over the pause menu). Never empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack<S> {
    states: Vec<S>,
}

impl<S: PartialEq> Stack<S> {
    /// A stack holding only `first`.
    pub fn new(first: S) -> Self {
        Self { states: vec![first] }
    }

    /// The state running.
    pub fn top(&self) -> &S {
        self.states.last().unwrap()
    }

    /// The state on top, to change.
    pub fn top_mut(&mut self) -> &mut S {
        self.states.last_mut().unwrap()
    }

    /// The state under the top (drawn behind a menu), if any.
    pub fn under(&self) -> Option<&S> {
        self.states.len().checked_sub(2).map(|i| &self.states[i])
    }

    /// Whether `s` is on top.
    pub fn is(&self, s: &S) -> bool {
        self.top() == s
    }

    /// Anywhere on the stack (play goes on drawing under its menus).
    pub fn has(&self, s: &S) -> bool {
        self.states.contains(s)
    }

    /// Puts `s` on top (a menu over the play).
    pub fn push(&mut self, s: S) {
        self.states.push(s);
    }

    /// Back to the state under the top; the last one stays.
    pub fn pop(&mut self) -> Option<S> {
        if self.states.len() > 1 { self.states.pop() } else { None }
    }

    /// In place of the top.
    pub fn replace(&mut self, s: S) {
        *self.top_mut() = s;
    }

    /// Only `s` (back to the title; into play from it).
    pub fn reset(&mut self, s: S) {
        self.states.clear();
        self.states.push(s);
    }

    /// How many states are stacked.
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Always false: the last state is never popped.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The states, bottom first.
    pub fn iter(&self) -> impl Iterator<Item = &S> {
        self.states.iter()
    }
}

// ----- on disk ------------------------------------------------------------------

/// Something kept on disk that didn't read or write.
#[derive(Debug)]
pub enum StoreError {
    /// The disk said no.
    Io(std::io::Error),
    /// Not what was expected inside.
    Format(String),
    /// From a newer version of the game than this one.
    TooNew {
        /// The version in the file.
        found: u32,
        /// The newest this game reads.
        max: u32,
    },
    /// No folder to keep things in (no home), or a store made not to keep.
    Nowhere,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io(e) => write!(f, "{e}"),
            StoreError::Format(e) => write!(f, "{e}"),
            StoreError::TooNew { found, max } => {
                write!(f, "saved by a newer version ({found}; this one reads up to {max})")
            }
            StoreError::Nowhere => write!(f, "nowhere to keep it"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e)
    }
}

/// A save as written: its version, when, a line to show in a list, and the
/// game's data.
#[derive(Serialize, serde::Deserialize)]
struct SaveFile<T> {
    version: u32,
    /// Seconds since 1970.
    saved: u64,
    summary: String,
    data: T,
}

/// What a save slot holds, without reading its data.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveInfo {
    /// The slot it was saved in.
    pub slot: String,
    /// The save version it was written with.
    pub version: u32,
    /// Seconds since 1970.
    pub saved: u64,
    /// The text given when saving ("Depth 3, 12 turns").
    pub summary: String,
}

/// Where a game keeps its settings and saves: `<config>/aengine/<game>/`
/// and `<data>/aengine/<game>/saves/` (XDG folders: `~/.config`,
/// `~/.local/share`; on Windows %APPDATA%; on a Mac Application Support).
#[derive(Clone, Debug)]
pub struct Store {
    config: Option<PathBuf>,
    saves: Option<PathBuf>,
    /// The version saves are written at.
    pub version: u32,
}

#[cfg(not(target_arch = "wasm32"))]
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

#[cfg(not(target_arch = "wasm32"))]
fn config_base() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(d.into());
    }
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(PathBuf::from);
    }
    if cfg!(target_os = "macos") {
        return home().map(|h| h.join("Library/Application Support"));
    }
    home().map(|h| h.join(".config"))
}

#[cfg(not(target_arch = "wasm32"))]
fn data_base() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_DATA_HOME") {
        return Some(d.into());
    }
    if cfg!(windows) || cfg!(target_os = "macos") {
        return config_base();
    }
    home().map(|h| h.join(".local/share"))
}

/// Where a `Store` keeps its files: the disk, or in the browser its local
/// storage (one entry per file, keyed by the same path). `Store` reads and
/// writes only through here, so saves and settings work in both.
mod kept {
    use std::io;
    use std::path::Path;

    /// Writes through a file beside it, so a crash midway leaves the old one.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn write(path: &Path, text: &str) -> io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn read(path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    /// The names of the files in `dir`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn list(dir: &Path) -> Vec<String> {
        let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
        rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn remove(path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    #[cfg(target_arch = "wasm32")]
    fn storage() -> io::Result<web_sys::Storage> {
        web_sys::window()
            .and_then(|w| w.local_storage().ok().flatten())
            .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "the browser keeps no local storage here"))
    }

    #[cfg(target_arch = "wasm32")]
    fn key(path: &Path) -> String {
        ae_core::files::normalize(path)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn write(path: &Path, text: &str) -> io::Result<()> {
        // (Full storage, or the player said no: the browser refuses.)
        storage()?.set_item(&key(path), text).map_err(|_| io::Error::other("the browser's storage refused it (full?)"))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn read(path: &Path) -> io::Result<String> {
        let k = key(path);
        storage()?
            .get_item(&k)
            .ok()
            .flatten()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{k}: nothing kept")))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn list(dir: &Path) -> Vec<String> {
        let Ok(s) = storage() else { return Vec::new() };
        let prefix = format!("{}/", key(dir));
        let n = s.length().unwrap_or(0);
        (0..n)
            .filter_map(|i| s.key(i).ok().flatten())
            .filter_map(|k| k.strip_prefix(&prefix).filter(|rest| !rest.contains('/')).map(str::to_string))
            .collect()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn remove(path: &Path) -> io::Result<()> {
        let s = storage()?;
        let k = key(path);
        if s.get_item(&k).ok().flatten().is_none() {
            return Err(io::Error::new(io::ErrorKind::NotFound, format!("{k}: nothing kept")));
        }
        s.remove_item(&k).map_err(|_| io::Error::other("the browser's storage refused it"))
    }
}

fn pretty() -> ron::ser::PrettyConfig {
    ron::ser::PrettyConfig::default().struct_names(false)
}

impl Store {
    /// The game's folders (`game`: a short name, as a folder). In the
    /// browser, the page's local storage, under `aengine/<game>/`: kept
    /// per site, as long as the player keeps the site's data.
    pub fn new(game: &str, version: u32) -> Self {
        #[cfg(target_arch = "wasm32")]
        return Self::at(Path::new("aengine").join(game), version);
        #[cfg(not(target_arch = "wasm32"))]
        Self {
            config: config_base().map(|b| b.join("aengine").join(game)),
            saves: data_base().map(|b| b.join("aengine").join(game).join("saves")),
            version,
        }
    }

    /// In a folder of your own (tests, a portable game beside its files).
    pub fn at(dir: impl Into<PathBuf>, version: u32) -> Self {
        let dir = dir.into();
        Self { config: Some(dir.clone()), saves: Some(dir.join("saves")), version }
    }

    /// Keeps nothing: loads find nothing, saves go nowhere (tests).
    pub fn nowhere(version: u32) -> Self {
        Self { config: None, saves: None, version }
    }

    /// The settings folder, if there is one.
    pub fn config_dir(&self) -> Option<&Path> {
        self.config.as_deref()
    }

    /// The saves folder, if there is one.
    pub fn saves_dir(&self) -> Option<&Path> {
        self.saves.as_deref()
    }

    /// A file in the config folder (`name`, as given: `controls.keys`).
    pub fn config_file(&self, name: &str) -> Option<PathBuf> {
        self.config.as_ref().map(|d| d.join(name))
    }

    /// Settings as kept, or `T::default()` when there are none or they
    /// don't read (a field the game has since added takes its default,
    /// with `#[serde(default)]` on the type).
    pub fn load_settings<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        self.try_load_settings(name).unwrap_or_default()
    }

    /// Like `load_settings`, but says why it failed instead of giving the default.
    pub fn try_load_settings<T: DeserializeOwned>(&self, name: &str) -> Result<T, StoreError> {
        let path = self.config_file(&format!("{name}.ron")).ok_or(StoreError::Nowhere)?;
        let text = kept::read(&path)?;
        ron::from_str(&text).map_err(|e| StoreError::Format(e.to_string()))
    }

    /// Writes settings as `<name>.ron` in the config folder.
    pub fn save_settings<T: Serialize>(&self, name: &str, settings: &T) -> Result<(), StoreError> {
        let path = self.config_file(&format!("{name}.ron")).ok_or(StoreError::Nowhere)?;
        let text = ron::ser::to_string_pretty(settings, pretty()).map_err(|e| StoreError::Format(e.to_string()))?;
        Ok(kept::write(&path, &text)?)
    }

    /// A slot's file. A slot is a name (the player may type it), not a
    /// path: empty, with `/` or `\`, or starting with `.` (`..`, a hidden
    /// file) it's refused, so no slot lands outside the saves folder.
    fn slot_file(&self, slot: &str) -> Result<PathBuf, StoreError> {
        if slot.is_empty() || slot.starts_with('.') || slot.contains(['/', '\\', '\0']) {
            return Err(StoreError::Format(format!("`{slot}` isn't a slot name")));
        }
        self.saves.as_ref().map(|d| d.join(format!("{slot}.ron"))).ok_or(StoreError::Nowhere)
    }

    /// Saves `data` in `slot` at this store's version, with a line to show
    /// in a list of saves.
    pub fn save<T: Serialize>(&self, slot: &str, summary: &str, data: &T) -> Result<(), StoreError> {
        let path = self.slot_file(slot)?;
        let saved = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let file = SaveFile { version: self.version, saved, summary: summary.to_string(), data };
        let text = ron::ser::to_string_pretty(&file, pretty()).map_err(|e| StoreError::Format(e.to_string()))?;
        Ok(kept::write(&path, &text)?)
    }

    /// Reads `slot` as `T` (saves from any version up to this one whose
    /// data still reads as `T`: fields added since with `#[serde(default)]`).
    pub fn load<T: DeserializeOwned>(&self, slot: &str) -> Result<T, StoreError> {
        self.load_with(slot, |_, data| data.read())
    }

    /// Reads `slot` the way its version wrote it: `read` gets the version
    /// and the [`SaveData`], reads it as that version's type and brings it
    /// up to date:
    ///
    /// ```ignore
    /// store.load_with("slot1", |version, data| match version {
    ///     1 => data.read::<SaveV1>().map(SaveV2::from),
    ///     _ => data.read::<SaveV2>(),
    /// })
    /// ```
    pub fn load_with<T>(
        &self,
        slot: &str,
        read: impl FnOnce(u32, SaveData) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let path = self.slot_file(slot)?;
        let text = kept::read(&path)?;
        let head: SaveFile<serde::de::IgnoredAny> =
            ron::from_str(&text).map_err(|e| StoreError::Format(e.to_string()))?;
        if head.version > self.version {
            return Err(StoreError::TooNew { found: head.version, max: self.version });
        }
        read(head.version, SaveData { text })
    }

    /// What a slot holds (none: nothing saved there, or it doesn't read).
    pub fn info(&self, slot: &str) -> Option<SaveInfo> {
        let text = kept::read(&self.slot_file(slot).ok()?).ok()?;
        let f: SaveFile<serde::de::IgnoredAny> = ron::from_str(&text).ok()?;
        Some(SaveInfo { slot: slot.to_string(), version: f.version, saved: f.saved, summary: f.summary })
    }

    /// Every save, the newest first.
    pub fn list(&self) -> Vec<SaveInfo> {
        let Some(dir) = &self.saves else { return Vec::new() };
        let mut out: Vec<SaveInfo> =
            kept::list(dir).iter().filter_map(|name| self.info(name.strip_suffix(".ron")?)).collect();
        out.sort_by(|a, b| b.saved.cmp(&a.saved).then_with(|| a.slot.cmp(&b.slot)));
        out
    }

    /// Removes a save (an error if there is none).
    pub fn delete(&self, slot: &str) -> Result<(), StoreError> {
        Ok(kept::remove(&self.slot_file(slot)?)?)
    }
}

/// A save's data, to read as the type its version wrote
/// ([`Store::load_with`]).
pub struct SaveData {
    text: String,
}

impl SaveData {
    /// The save's data, as the type that version wrote.
    pub fn read<T: DeserializeOwned>(&self) -> Result<T, StoreError> {
        let f: SaveFile<T> = ron::from_str(&self.text).map_err(|e| StoreError::Format(e.to_string()))?;
        Ok(f.data)
    }
}

// ----- languages ----------------------------------------------------------------

/// Text by key, in languages. Each language is a table read from lines
/// of `key = text` (`#` comments; `\n` in text is a new line). The first
/// language added is the fallback for keys another lacks.
#[derive(Clone, Debug, Default)]
pub struct Strings {
    langs: Vec<(String, String, HashMap<String, String>)>,
    current: usize,
}

impl Strings {
    /// No languages yet: `get` gives keys back.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a language: its code (`en`), its own name (`English`), its table.
    pub fn add(&mut self, code: &str, name: &str, table: &str) -> Result<(), String> {
        let mut map = HashMap::new();
        for (n, l) in table.lines().enumerate() {
            let t = l.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let (k, v) = t.split_once('=').ok_or_else(|| format!("{code} line {}: `key = text`", n + 1))?;
            map.insert(k.trim().to_string(), v.trim().replace("\\n", "\n"));
        }
        self.langs.push((code.to_string(), name.to_string(), map));
        Ok(())
    }

    /// The languages: code and name.
    pub fn languages(&self) -> impl Iterator<Item = (&str, &str)> {
        self.langs.iter().map(|(c, n, _)| (c.as_str(), n.as_str()))
    }

    /// Speak `code` (unknown codes change nothing). Returns whether it did.
    pub fn set(&mut self, code: &str) -> bool {
        match self.langs.iter().position(|(c, ..)| c == code) {
            Some(i) => {
                self.current = i;
                true
            }
            None => false,
        }
    }

    /// The language spoken.
    pub fn code(&self) -> &str {
        self.langs.get(self.current).map_or("", |(c, ..)| c)
    }

    /// The next language round (a settings toggle).
    pub fn cycle(&mut self) {
        if !self.langs.is_empty() {
            self.current = (self.current + 1) % self.langs.len();
        }
    }

    /// The text for `key`, if this language or the first has it.
    pub fn find(&self, key: &str) -> Option<&str> {
        self.langs
            .get(self.current)
            .and_then(|(.., m)| m.get(key))
            .or_else(|| self.langs.first().and_then(|(.., m)| m.get(key)))
            .map(String::as_str)
    }

    /// The text for `key` (the key itself when no language has it, so a
    /// missing string shows, rather than nothing).
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.find(key).unwrap_or(key)
    }

    /// The text for `key` with `{name}` filled in from `args`.
    pub fn fmt(&self, key: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
        let mut s = self.get(key).to_string();
        for (k, v) in args {
            s = s.replace(&format!("{{{k}}}"), &v.to_string());
        }
        s
    }

    /// Keys the first language has that `code` lacks (a translation's
    /// to-do list).
    pub fn missing(&self, code: &str) -> Vec<&str> {
        let Some((.., base)) = self.langs.first() else { return Vec::new() };
        let Some((.., m)) = self.langs.iter().find(|(c, ..)| c == code) else { return Vec::new() };
        let mut out: Vec<&str> = base.keys().filter(|k| !m.contains_key(*k)).map(String::as_str).collect();
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests;
