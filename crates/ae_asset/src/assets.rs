//! An asset manager: handles, loading in the background, hot reload.
//!
//! [`Assets::load`] gives a [`Handle`] at once (the same one for the same
//! path) and loads the file on a worker thread; [`Assets::get`] has it
//! once it's there. Call [`Assets::update`] each frame: it collects
//! finished loads and, with hot reload on, notices files changed on disk
//! and loads them again, reporting each as an [`AssetEvent`] (re-upload a
//! reloaded model or texture to the GPU when you see one). A reload that
//! fails (a file caught half-saved, a typo) keeps the last good version.
//!
//! Models (`.glb`, `.gltf`), textures (PNG, JPEG, GIF, BMP), ASCII art
//! (`ae_io::Document`), text and raw bytes load out of the box; implement [`Asset`] for more.
//!
//! ```no_run
//! use ae_asset::{Assets, Model};
//! let mut assets = Assets::new("assets").hot_reload(true);
//! let fox = assets.load::<Model>("models/fox/fox.glb");
//! // each frame:
//! for e in assets.update() {
//!     if e.is(fox) {
//!         // (re)upload assets.get(fox) to the GPU
//!     }
//! }
//! ```

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime};

use web_time::Instant;

use ae_raster::Texture;

use crate::model::Model;

/// Something [`Assets`] can load from a file.
pub trait Asset: Sized + Send + Sync + 'static {
    /// Reads it from `path` (on a loader thread), or says why not.
    fn load(path: &Path) -> Result<Self, String>;
}

impl Asset for Model {
    fn load(path: &Path) -> Result<Self, String> {
        Model::load(path)
    }
}

impl Asset for Texture {
    fn load(path: &Path) -> Result<Self, String> {
        Texture::load(&path.to_string_lossy())
    }
}

/// ASCII art in any format `ae_io` reads (`.aeg`, `.xp`, `.ans`, `.txt`):
/// edit it in ae_paint while the game runs and see it change.
impl Asset for ae_io::Document {
    fn load(path: &Path) -> Result<Self, String> {
        ae_io::load(path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// A text file (ASCII art, a level, settings).
impl Asset for String {
    fn load(path: &Path) -> Result<Self, String> {
        ae_core::files::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// A file's bytes.
impl Asset for Vec<u8> {
    fn load(path: &Path) -> Result<Self, String> {
        ae_core::files::read(path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// An asset's identity, whatever its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AssetId(pub u32);

/// A typed reference to an asset (cheap to copy).
pub struct Handle<T> {
    id: AssetId,
    _type: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    /// Its id, the same for every handle to the same file.
    pub fn id(self) -> AssetId {
        self.id
    }
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Handle<T> {}
impl<T> PartialEq for Handle<T> {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
    }
}
impl<T> Eq for Handle<T> {}
impl<T> std::hash::Hash for Handle<T> {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h)
    }
}
impl<T> std::fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Handle({})", self.id.0)
    }
}

/// Where an asset is.
#[derive(Clone, Debug, PartialEq)]
pub enum LoadState {
    /// Still loading.
    Loading,
    /// Loaded, ready to use.
    Ready,
    /// The first load failed (a failed reload keeps the asset ready).
    Failed(String),
}

/// What [`Assets::update`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetEvent {
    /// Which asset.
    pub id: AssetId,
    /// Its file.
    pub path: PathBuf,
    /// What happened.
    pub kind: AssetEventKind,
}

#[derive(Clone, Debug, PartialEq)]
/// What happened to an asset.
pub enum AssetEventKind {
    /// Loaded for the first time.
    Loaded,
    /// Changed on disk and loaded again.
    Reloaded,
    /// Loading failed (a reload: the last good version stays).
    Failed(String),
}

impl AssetEvent {
    /// Whether this is about `handle`'s asset.
    pub fn is<T>(&self, handle: Handle<T>) -> bool {
        self.id == handle.id
    }

    /// Whether `handle`'s asset has a new version (loaded or reloaded).
    pub fn updated<T>(&self, handle: Handle<T>) -> bool {
        self.is(handle) && !matches!(self.kind, AssetEventKind::Failed(_))
    }
}

type Value = Arc<dyn Any + Send + Sync>;
type Loader = fn(&Path) -> Result<Value, String>;

fn load_any<T: Asset>(path: &Path) -> Result<Value, String> {
    T::load(path).map(|v| Arc::new(v) as Value)
}

struct Slot {
    path: PathBuf,
    loader: Loader,
    value: Option<Value>,
    error: Option<String>,
    version: u32,
    loading: bool,
    /// The file's modification time when last loaded.
    modified: Option<SystemTime>,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // (no workers there)
struct Job {
    id: AssetId,
    path: PathBuf,
    loader: Loader,
}

struct Done {
    id: AssetId,
    result: Result<Value, String>,
    modified: Option<SystemTime>,
}

/// Loads and keeps assets (see the [module](self)).
pub struct Assets {
    root: PathBuf,
    slots: Vec<Slot>,
    by_path: HashMap<(PathBuf, TypeId), AssetId>,
    jobs: Option<Sender<Job>>,
    done: Receiver<Done>,
    done_tx: Sender<Done>,
    workers: Vec<std::thread::JoinHandle<()>>,
    hot: bool,
    /// How often to look for changed files.
    pub scan_every: Duration,
    last_scan: Instant,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Assets {
    /// Paths load relative to `root` (absolute paths as they are).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let (done_tx, done) = channel();
        Self {
            root: root.into(),
            slots: Vec::new(),
            by_path: HashMap::new(),
            jobs: None,
            done,
            done_tx,
            workers: Vec::new(),
            hot: false,
            scan_every: Duration::from_millis(400),
            last_scan: Instant::now(),
        }
    }

    /// Watch loaded files and load them again when they change.
    pub fn hot_reload(mut self, on: bool) -> Self {
        self.hot = on;
        self
    }

    /// Start loading `path` (or give the handle it already has).
    pub fn load<T: Asset>(&mut self, path: impl AsRef<Path>) -> Handle<T> {
        let full = self.root.join(path);
        let key = (full.clone(), TypeId::of::<T>());
        if let Some(&id) = self.by_path.get(&key) {
            return Handle { id, _type: PhantomData };
        }
        let id = AssetId(self.slots.len() as u32);
        self.slots.push(Slot {
            path: full,
            loader: load_any::<T>,
            value: None,
            error: None,
            version: 0,
            loading: false,
            modified: None,
        });
        self.by_path.insert(key, id);
        self.queue(id);
        Handle { id, _type: PhantomData }
    }

    /// Keep an asset made in code under a handle (no file behind it).
    pub fn add<T: Asset>(&mut self, value: T) -> Handle<T> {
        let id = AssetId(self.slots.len() as u32);
        self.slots.push(Slot {
            path: PathBuf::new(),
            loader: load_any::<T>,
            value: Some(Arc::new(value)),
            error: None,
            version: 1,
            loading: false,
            modified: None,
        });
        Handle { id, _type: PhantomData }
    }

    fn queue(&mut self, id: AssetId) {
        // The browser has no threads: load now (it reads from memory there).
        #[cfg(target_arch = "wasm32")]
        {
            let slot = &mut self.slots[id.0 as usize];
            slot.loading = true;
            let result = (slot.loader)(&slot.path);
            let _ = self.done_tx.send(Done { id, result, modified: modified(&slot.path) });
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.jobs.is_none() {
            let (tx, rx) = channel::<Job>();
            let rx = Arc::new(Mutex::new(rx));
            let n = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 4);
            for _ in 0..n {
                let (rx, tx) = (rx.clone(), self.done_tx.clone());
                self.workers.push(std::thread::spawn(move || {
                    loop {
                        let job = { rx.lock().map(|r| r.recv()) };
                        let Ok(Ok(job)) = job else { return };
                        // The time before reading: a save during the load
                        // shows as a newer one and loads again.
                        let modified = modified(&job.path);
                        // A panicking loader fails its asset, not the worker
                        // (or the asset would be loading for ever).
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (job.loader)(&job.path)))
                            .unwrap_or_else(|p| {
                                let why = p
                                    .downcast_ref::<&str>()
                                    .map(|s| s.to_string())
                                    .or_else(|| p.downcast_ref::<String>().cloned())
                                    .unwrap_or_default();
                                Err(format!("{}: the loader panicked: {why}", job.path.display()))
                            });
                        if tx.send(Done { id: job.id, result, modified }).is_err() {
                            return;
                        }
                    }
                }));
            }
            self.jobs = Some(tx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let slot = &mut self.slots[id.0 as usize];
            slot.loading = true;
            let job = Job { id, path: slot.path.clone(), loader: slot.loader };
            if let Some(tx) = &self.jobs {
                let _ = tx.send(job);
            }
        }
    }

    /// Collect finished loads and (with hot reload) start reloading files
    /// changed on disk. Call once a frame.
    pub fn update(&mut self) -> Vec<AssetEvent> {
        let mut events = Vec::new();
        while let Ok(done) = self.done.try_recv() {
            let slot = &mut self.slots[done.id.0 as usize];
            slot.loading = false;
            slot.modified = done.modified;
            let kind = match done.result {
                Ok(v) => {
                    let first = slot.value.is_none();
                    slot.value = Some(v);
                    slot.error = None;
                    slot.version += 1;
                    if first { AssetEventKind::Loaded } else { AssetEventKind::Reloaded }
                }
                Err(e) => {
                    slot.error = Some(e.clone());
                    AssetEventKind::Failed(e)
                }
            };
            events.push(AssetEvent { id: done.id, path: slot.path.clone(), kind });
        }
        if self.hot && self.last_scan.elapsed() >= self.scan_every {
            self.last_scan = Instant::now();
            let stale: Vec<AssetId> = self
                .slots
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.loading && !s.path.as_os_str().is_empty())
                .filter(|(_, s)| {
                    let now = modified(&s.path);
                    now.is_some() && now != s.modified
                })
                .map(|(i, _)| AssetId(i as u32))
                .collect();
            for id in stale {
                self.queue(id);
            }
        }
        events
    }

    /// Wait until nothing is loading (startup, tests); returns the events.
    pub fn wait(&mut self) -> Vec<AssetEvent> {
        let mut events = Vec::new();
        loop {
            events.extend(self.update());
            if !self.slots.iter().any(|s| s.loading) {
                return events;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The asset, once loaded.
    pub fn get<T: Asset>(&self, handle: Handle<T>) -> Option<&T> {
        self.slots.get(handle.id.0 as usize)?.value.as_ref()?.downcast_ref()
    }

    /// A shared reference to the asset, to keep past the next reload.
    pub fn get_arc<T: Asset>(&self, handle: Handle<T>) -> Option<Arc<T>> {
        self.slots.get(handle.id.0 as usize)?.value.clone()?.downcast().ok()
    }

    /// Where the asset is: loading, ready or failed.
    pub fn state<T>(&self, handle: Handle<T>) -> LoadState {
        match self.slots.get(handle.id.0 as usize) {
            Some(s) if s.value.is_some() => LoadState::Ready,
            Some(s) if s.loading => LoadState::Loading,
            Some(s) => LoadState::Failed(s.error.clone().unwrap_or_default()),
            None => LoadState::Failed("no such asset".into()),
        }
    }

    /// Counts the versions loaded (0 before the first): compare with one
    /// you kept to know an asset changed.
    pub fn version<T>(&self, handle: Handle<T>) -> u32 {
        self.slots.get(handle.id.0 as usize).map_or(0, |s| s.version)
    }

    /// The file it comes from.
    pub fn path<T>(&self, handle: Handle<T>) -> Option<&Path> {
        self.slots.get(handle.id.0 as usize).map(|s| s.path.as_path())
    }
}

impl Drop for Assets {
    fn drop(&mut self) {
        // Workers stop when the job channel closes.
        self.jobs = None;
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ae_assets_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Write a file and move its time on (file times can be coarse).
    fn write(path: &Path, text: &str, later: u64) {
        std::fs::write(path, text).unwrap();
        let f = std::fs::File::options().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() + Duration::from_secs(later)).unwrap();
    }

    #[test]
    fn loads_in_the_background_once_per_path() {
        let d = dir("once");
        write(&d.join("a.txt"), "hello", 0);
        let mut assets = Assets::new(&d);
        let a = assets.load::<String>("a.txt");
        assert_eq!(assets.load::<String>("a.txt"), a, "the same path, the same handle");
        let events = assets.wait();
        assert_eq!(events.len(), 1);
        assert!(events[0].updated(a));
        assert_eq!(assets.get(a).map(String::as_str), Some("hello"));
        assert_eq!(assets.state(a), LoadState::Ready);
        assert_eq!(assets.version(a), 1);
    }

    #[test]
    fn missing_files_fail_without_panicking() {
        let mut assets = Assets::new(dir("missing"));
        let a = assets.load::<String>("nope.txt");
        assets.wait();
        assert!(matches!(assets.state(a), LoadState::Failed(_)));
        assert!(assets.get(a).is_none());
    }

    #[test]
    fn changed_files_reload_and_bad_reloads_keep_the_last_good() {
        let d = dir("hot");
        let path = d.join("fox.glb");
        let fox = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/models/fox/fox.glb")).unwrap();
        std::fs::write(&path, &fox).unwrap();
        let mut assets = Assets::new(&d).hot_reload(true);
        assets.scan_every = Duration::ZERO;
        let m = assets.load::<Model>("fox.glb");
        assets.wait();
        assert_eq!(assets.get(m).map(|m| m.animations.len()), Some(3));

        // Broken on disk: an error, the old model stays.
        write(&path, "not a model", 2);
        assets.update();
        let events = assets.wait();
        assert!(events.iter().any(|e| e.is(m) && matches!(e.kind, AssetEventKind::Failed(_))));
        assert_eq!(assets.state(m), LoadState::Ready);
        assert_eq!(assets.get(m).map(|m| m.animations.len()), Some(3));

        // Fixed: reloaded.
        std::fs::write(&path, &fox).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(4))
            .unwrap();
        assets.update();
        let events = assets.wait();
        assert!(events.iter().any(|e| e.updated(m) && e.kind == AssetEventKind::Reloaded));
        assert_eq!(assets.version(m), 2);

        // Unchanged: nothing more.
        assets.update();
        assert!(assets.wait().is_empty());
    }

    /// A loader that panics (a decoder bug on an odd file) fails that
    /// asset; the worker lives on and nothing waits for ever.
    #[test]
    fn a_panicking_loader_fails_its_asset() {
        struct Fragile;
        impl Asset for Fragile {
            fn load(_: &Path) -> Result<Self, String> {
                panic!("the decoder fell over");
            }
        }
        let d = dir("panic");
        write(&d.join("a.txt"), "hi", 0);
        let mut assets = Assets::new(&d);
        let bad = assets.load::<Fragile>("a.txt");
        assets.wait();
        assert!(matches!(assets.state(bad), LoadState::Failed(e) if e.contains("fell over")));
        // The workers still load.
        let good = assets.load::<String>("a.txt");
        assets.wait();
        assert_eq!(assets.get(good).map(String::as_str), Some("hi"));
    }

    #[test]
    fn types_keep_apart_and_code_made_assets_fit_in() {
        let d = dir("types");
        write(&d.join("a.txt"), "hi", 0);
        let mut assets = Assets::new(&d);
        let text = assets.load::<String>("a.txt");
        let bytes = assets.load::<Vec<u8>>("a.txt");
        assert_ne!(text.id(), bytes.id());
        let made = assets.add(String::from("made in code"));
        assets.wait();
        assert_eq!(assets.get(bytes).map(Vec::as_slice), Some(&b"hi"[..]));
        assert_eq!(assets.get(made).map(String::as_str), Some("made in code"));
        let kept = assets.get_arc(text).unwrap();
        assert_eq!(*kept, "hi");
    }
}
