//! Streaming terrain: an endless (or just large) land in square chunks
//! around a focus point (the camera, the player).
//!
//! Each frame [`TerrainStream::update`] works out which chunks should be
//! loaded and how detailed ([`ChunkLod`]: fine near, coarse far), builds
//! the missing ones on worker threads (nearest first), uploads a few,
//! swaps detail as the focus moves and drops what it left behind. Chunks
//! are entities ([`TerrainChunk`] with a `MeshDraw`) in world coordinates,
//! so glyphs, textures and light run on across their seams; skirts hide
//! the cracks between fine and coarse neighbours.
//!
//! Near chunks can be **populated** (trees, rocks, lanterns): a callback
//! spawns content under the chunk when it comes within
//! [`TerrainStream::populate_within`], and the content goes when the chunk
//! does (or moves out of range). Spawn it from the chunk's key with a
//! seeded hash, and the same chunk always gets the same content.
//!
//! The stream also puts its field in the world as the [`Terrain`]
//! resource, so [`crate::OnGround`] things stand on the streamed land.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use ae_gpu3d::{Gpu3D, MeshId};
use ae_raster::glam::{IVec2, Vec2, Vec3, Vec4};
use ae_raster::{HeightField, Material, Mesh, chunk_mesh};
use bevy_ecs::prelude::*;

use crate::Transform;
use crate::ground::Terrain;
use crate::render::MeshDraw;

/// Detail out to a distance: chunks whose nearest point is within
/// `within` of the focus get `div` quads a side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChunkLod {
    /// Up to this far from the focus.
    pub within: f32,
    /// Quads a side.
    pub div: u32,
}

/// A terrain chunk entity, by its key (chunk coordinates: the chunk covers
/// `key * size` to `(key + 1) * size` in x and z).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainChunk {
    /// Which chunk.
    pub key: IVec2,
    /// Index into the stream's `lods`.
    pub lod: usize,
}

/// Layer weights for splat terrain, called on worker threads.
pub type Weights = Arc<dyn Fn(Vec3, Vec3) -> Vec4 + Send + Sync>;

/// Spawns a chunk's content: `(world, content parent, chunk key)`.
pub type Populate = Box<dyn FnMut(&mut World, Entity, IVec2)>;

struct Job {
    key: IVec2,
    lod: usize,
    div: u32,
    /// The stream's chunk size and skirt when the job was sent (they can
    /// change while it runs).
    size: f32,
    skirt: f32,
}

/// A chunk's job done: its mesh.
fn build(field: &dyn HeightField, weights: Option<&Weights>, job: &Job) -> Built {
    let corner = job.key.as_vec2() * job.size;
    let w = weights.map(|w| w.as_ref() as &dyn Fn(Vec3, Vec3) -> Vec4);
    // A height field that panics (a game's bug) fails its chunk, not the
    // worker: otherwise the chunk stays "building" for ever, and with every
    // worker gone the stream stops. (The panic message is still printed.)
    let mesh = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        chunk_mesh(field, corner, job.size, job.div, job.skirt, w)
    }))
    .ok();
    Built { key: job.key, lod: job.lod, mesh }
}

/// Where the browser builds chunks (no workers there).
#[cfg(target_arch = "wasm32")]
struct Inline {
    rx: Receiver<Job>,
    done: Sender<Built>,
    field: Arc<dyn HeightField>,
    weights: Option<Weights>,
}

struct Built {
    key: IVec2,
    lod: usize,
    /// None: the height field panicked building it.
    mesh: Option<Mesh>,
}

struct Chunk {
    entity: Entity,
    mesh: MeshId,
    lod: usize,
    content: Option<Entity>,
}

/// What the stream did this frame and holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamStats {
    /// Chunks loaded.
    pub loaded: usize,
    /// Being built on the workers.
    pub building: usize,
    /// Uploaded this frame.
    pub uploaded: usize,
    /// Unloaded this frame.
    pub unloaded: usize,
    /// Chunks with their things (trees, rocks) placed.
    pub populated: usize,
    /// Chunks whose height field panicked (left out, not tried again).
    pub failed: usize,
}

/// See the module.
pub struct TerrainStream {
    /// World units a chunk side.
    pub chunk_size: f32,
    /// Fine to coarse; past the last `within`, chunks are unloaded.
    pub lods: Vec<ChunkLod>,
    /// How far skirts hang below chunk edges.
    pub skirt: f32,
    /// How the ground is drawn.
    pub material: Material,
    /// Chunks uploaded per frame at most (each costs a buffer upload).
    pub uploads_per_frame: usize,
    /// Content is spawned in chunks whose nearest point is this close.
    pub populate_within: f32,
    field: Arc<dyn HeightField>,
    weights: Option<Weights>,
    populate: Option<Populate>,
    chunks: HashMap<IVec2, Chunk>,
    building: HashSet<(IVec2, usize)>,
    /// Chunks (and detail) whose build panicked.
    failed: HashSet<(IVec2, usize)>,
    jobs: Option<Sender<Job>>,
    built: Receiver<Built>,
    /// Built but not uploaded yet (over the per-frame budget).
    backlog: Vec<Built>,
    workers: Vec<JoinHandle<()>>,
    /// The browser has no threads: jobs are built here, on the frame.
    #[cfg(target_arch = "wasm32")]
    inline: Inline,
}

impl TerrainStream {
    /// Stream `field` in chunks of `chunk_size`, drawn with `material`.
    /// Default detail: 64 quads a side within 64 m, halving each time the
    /// distance doubles, out to 512 m.
    pub fn new(field: Arc<dyn HeightField>, chunk_size: f32, material: Material) -> Self {
        Self::with_weights(field, chunk_size, material, None)
    }

    /// As [`TerrainStream::new`], with splat layer weights per vertex (for a
    /// material with [`ae_raster::Splat`] layers).
    pub fn with_weights(
        field: Arc<dyn HeightField>,
        chunk_size: f32,
        material: Material,
        weights: Option<Weights>,
    ) -> Self {
        let (jobs, rx) = channel::<Job>();
        let (done, built) = channel::<Built>();
        #[cfg(target_arch = "wasm32")]
        let (workers, inline) = (Vec::new(), Inline { rx, done, field: field.clone(), weights: weights.clone() });
        #[cfg(not(target_arch = "wasm32"))]
        let workers = {
            let rx = Arc::new(Mutex::new(rx));
            let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(1).clamp(1, 4);
            (0..threads)
                .map(|_| {
                    let (rx, done, field, weights) = (rx.clone(), done.clone(), field.clone(), weights.clone());
                    std::thread::spawn(move || {
                        loop {
                            let job = { rx.lock().ok().and_then(|r| r.recv().ok()) };
                            let Some(job) = job else { return };
                            if done.send(build(field.as_ref(), weights.as_ref(), &job)).is_err() {
                                return;
                            }
                        }
                    })
                })
                .collect()
        };
        let lods = (0..4).map(|k| ChunkLod { within: 64.0 * (1 << k) as f32, div: 64 >> k }).collect();
        Self {
            chunk_size,
            lods,
            skirt: chunk_size / 8.0,
            material,
            uploads_per_frame: 6,
            populate_within: 96.0,
            field,
            weights: None,
            populate: None,
            chunks: HashMap::new(),
            building: HashSet::new(),
            failed: HashSet::new(),
            jobs: Some(jobs),
            built,
            backlog: Vec::new(),
            workers,
            #[cfg(target_arch = "wasm32")]
            inline,
        }
        .keep_weights(weights)
    }

    fn keep_weights(mut self, weights: Option<Weights>) -> Self {
        self.weights = weights;
        self
    }

    /// Spawn content in near chunks (see the module).
    pub fn populate(mut self, f: impl FnMut(&mut World, Entity, IVec2) + 'static) -> Self {
        self.populate = Some(Box::new(f));
        self
    }

    /// The heights it builds from.
    pub fn field(&self) -> &Arc<dyn HeightField> {
        &self.field
    }

    /// The chunk key under world `x`, `z`.
    pub fn key_at(&self, x: f32, z: f32) -> IVec2 {
        (Vec2::new(x, z) / self.chunk_size).floor().as_ivec2()
    }

    /// Distance across the ground from `focus` to the chunk's nearest point.
    fn distance(&self, key: IVec2, focus: Vec2) -> f32 {
        let lo = key.as_vec2() * self.chunk_size;
        let hi = lo + Vec2::splat(self.chunk_size);
        (focus.clamp(lo, hi) - focus).length()
    }

    /// The detail a chunk should have at `d`, if loaded at all. `current`
    /// gets 10% slack, so a chunk on a boundary doesn't flip each frame.
    fn wanted(&self, d: f32, current: Option<usize>) -> Option<usize> {
        if let Some(c) = current {
            let outer = self.lods.get(c).map_or(0.0, |l| l.within) * 1.1;
            let inner = if c == 0 { 0.0 } else { self.lods.get(c - 1).map_or(f32::INFINITY, |l| l.within) * 0.9 };
            if d <= outer && d >= inner {
                return Some(c);
            }
        }
        self.lods.iter().position(|l| d <= l.within)
    }

    /// Load, refine and drop chunks around `focus` (see the module).
    pub fn update(&mut self, world: &mut World, gpu: &mut Gpu3D, focus: Vec3) -> StreamStats {
        let mut stats = StreamStats::default();
        if !world.contains_resource::<Terrain>() {
            world.insert_resource(Terrain::shared(self.field.clone()));
        }
        let f = Vec2::new(focus.x, focus.z);

        // Finished chunks: upload a few, the nearest first.
        let mut ready = std::mem::take(&mut self.backlog);
        ready.extend(self.built.try_iter());
        ready.sort_by(|a, b| self.distance(a.key, f).total_cmp(&self.distance(b.key, f)));
        for b in ready {
            if stats.uploaded >= self.uploads_per_frame {
                self.backlog.push(b);
                continue;
            }
            self.building.remove(&(b.key, b.lod));
            let Some(built) = &b.mesh else {
                self.failed.insert((b.key, b.lod));
                continue;
            };
            let current = self.chunks.get(&b.key).map(|c| c.lod);
            if self.wanted(self.distance(b.key, f), current) != Some(b.lod) {
                continue; // the focus moved on
            }
            let mesh = gpu.upload(built);
            let draw = MeshDraw::new(mesh, self.material);
            let chunk = TerrainChunk { key: b.key, lod: b.lod };
            match self.chunks.get_mut(&b.key) {
                Some(c) => {
                    gpu.free_mesh(c.mesh);
                    world.entity_mut(c.entity).insert((draw, chunk));
                    c.mesh = mesh;
                    c.lod = b.lod;
                }
                None => {
                    let entity = world.spawn((Transform::IDENTITY, draw, chunk)).id();
                    self.chunks.insert(b.key, Chunk { entity, mesh, lod: b.lod, content: None });
                }
            }
            stats.uploaded += 1;
        }
        // Drop what's out of range.
        let far: Vec<IVec2> = self
            .chunks
            .iter()
            .filter(|(k, c)| self.wanted(self.distance(**k, f), Some(c.lod)).is_none())
            .map(|(k, _)| *k)
            .collect();
        for k in far {
            if let Some(c) = self.chunks.remove(&k) {
                world.despawn(c.entity); // content goes with it
                gpu.free_mesh(c.mesh);
                stats.unloaded += 1;
            }
        }

        // Build what's missing or at the wrong detail, nearest first.
        let reach = self.lods.last().map_or(0.0, |l| l.within);
        let r = (reach / self.chunk_size).ceil() as i32 + 1;
        let center = self.key_at(focus.x, focus.z);
        let mut wanted: Vec<(f32, IVec2, usize)> = Vec::new();
        for z in -r..=r {
            for x in -r..=r {
                let key = center + IVec2::new(x, z);
                let d = self.distance(key, f);
                let current = self.chunks.get(&key).map(|c| c.lod);
                let Some(lod) = self.wanted(d, current) else { continue };
                if current != Some(lod) && !self.building.contains(&(key, lod)) && !self.failed.contains(&(key, lod)) {
                    wanted.push((d, key, lod));
                }
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        // (The browser builds on the frame, as one worker would.)
        let room = (self.workers.len().max(1) * 3).saturating_sub(self.building.len());
        if let Some(jobs) = &self.jobs {
            for (_, key, lod) in wanted.into_iter().take(room) {
                let job = Job { key, lod, div: self.lods[lod].div, size: self.chunk_size, skirt: self.skirt };
                if jobs.send(job).is_ok() {
                    self.building.insert((key, lod));
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        while let Ok(job) = self.inline.rx.try_recv() {
            let _ = self.inline.done.send(build(self.inline.field.as_ref(), self.inline.weights.as_ref(), &job));
        }

        // Content in near chunks; taken away again as they fall behind.
        if let Some(populate) = &mut self.populate {
            let mut keys: Vec<IVec2> = self.chunks.keys().copied().collect();
            keys.sort_by_key(|k| (k.x, k.y));
            for key in keys {
                let lo = key.as_vec2() * self.chunk_size;
                let d = (f.clamp(lo, lo + Vec2::splat(self.chunk_size)) - f).length();
                let c = self.chunks.get_mut(&key).expect("listed");
                match c.content {
                    None if d <= self.populate_within => {
                        let parent = world.spawn((Transform::IDENTITY, ChildOf(c.entity))).id();
                        populate(world, parent, key);
                        c.content = Some(parent);
                        stats.populated += 1;
                    }
                    Some(e) if d > self.populate_within * 1.15 => {
                        world.despawn(e);
                        c.content = None;
                    }
                    _ => {}
                }
            }
        }

        stats.loaded = self.chunks.len();
        stats.building = self.building.len();
        stats.failed = self.failed.len();
        stats.populated = self.chunks.values().filter(|c| c.content.is_some()).count();
        stats
    }
}

impl Drop for TerrainStream {
    fn drop(&mut self) {
        // Closing the job queue ends the workers.
        self.jobs = None;
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}
