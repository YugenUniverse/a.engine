//! Prefabs and scenes saved as RON.
//!
//! A [`Prefab`] is a tree of entities (names, transforms, components and
//! children) kept outside any world: capture it from a world, save it as
//! RON, load it back, spawn it as many times as you like. A whole scene is
//! just a prefab of all the roots.
//!
//! Only registered components are saved ([`SceneRegistry::register`]);
//! the engine's own (`MeshDraw`, `LightSource`, `FieldPusher`, `Hidden`,
//! `OnGround`)
//! come registered. Registry ids (meshes, glyph sets, textures) are saved
//! by the names given in [`SceneRegistry::names`], since their numbers
//! depend on load order.
//!
//! ```ron
//! (entities: [
//!     (
//!         name: "lamp post",
//!         transform: (translation: (2.0, 0.0, -1.0)),
//!         components: {
//!             "MeshDraw": (mesh: "rod", material: (color: (0.3, 0.3, 0.3))),
//!             "Spin": (rate: 1.5),
//!         },
//!         children: [
//!             (transform: (translation: (0.0, 2.0, 0.0)),
//!              components: { "LightSource": Point(pos: (0.0, 0.0, 0.0), color: (1.0, 0.8, 0.5), range: 6.0) }),
//!         ],
//!     ),
//! ])
//! ```
//!
//! Optional fields can be written bare (`texture: "soil"`, no `Some`);
//! anything left out takes its default.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;

use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::world::{EntityRef, EntityWorldMut};
use serde::de::{self, DeserializeOwned, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeStruct};
use serde::{Deserializer, Serialize, Serializer};

use ae_gpu3d::MeshId;
use ae_raster::names::{NameTable, with_names};
use ae_raster::{GlyphSetId, TextureId};

use crate::Transform;
pub use crate::inspect::Val;
use crate::render::{FieldPusher, Hidden, LightSource, MeshDraw};

/// A component value held by a prefab, ready to insert (a copy each spawn).
trait Stored: Send + Sync {
    fn insert(&self, e: &mut EntityWorldMut);
    fn as_serialize(&self) -> &dyn erased_serde::Serialize;
}

impl<T: Component + Clone + Serialize + Send + Sync> Stored for T {
    fn insert(&self, e: &mut EntityWorldMut) {
        e.insert(self.clone());
    }

    fn as_serialize(&self) -> &dyn erased_serde::Serialize {
        self
    }
}

type Load = for<'de> fn(&mut dyn erased_serde::Deserializer<'de>) -> Result<Box<dyn Stored>, erased_serde::Error>;
type Capture = fn(&EntityRef) -> Option<Box<dyn Stored>>;

struct Entry {
    name: String,
    load: Load,
    capture: Capture,
    remove: fn(&mut EntityWorldMut),
    default: Option<fn() -> Box<dyn Stored>>,
}

/// The components a prefab may hold, by the name they're saved under, and
/// names for registry ids.
pub struct SceneRegistry {
    entries: Vec<Entry>,
    by_name: HashMap<String, usize>,
    /// Names for meshes, glyph sets and textures in saved files; fill it
    /// with [`name_mesh`](Self::name_mesh) and friends.
    pub names: NameTable,
}

impl Default for SceneRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneRegistry {
    /// A registry with the engine's components.
    pub fn new() -> Self {
        let mut r = Self { entries: Vec::new(), by_name: HashMap::new(), names: NameTable::default() };
        r.register_default::<MeshDraw>("MeshDraw");
        r.register_default::<LightSource>("LightSource");
        r.register::<FieldPusher>("FieldPusher");
        r.register_default::<Hidden>("Hidden");
        r.register_default::<crate::ground::OnGround>("OnGround");
        r.register_default::<crate::ground::TerrainPatch>("TerrainPatch");
        r.register_default::<crate::render::Environment>("Environment");
        r.register_default::<crate::camera_track::CameraTrack>("CameraTrack");
        r.register_default::<crate::camera_track::CameraKey>("CameraKey");
        r.register_default::<crate::grid::GridPos>("GridPos");
        r.register::<crate::grid::GridGlyph>("GridGlyph");
        r.register_default::<crate::grid::BlocksMove>("BlocksMove");
        r.register_default::<crate::grid::BlocksSight>("BlocksSight");
        r.register::<crate::grid::GridLight>("GridLight");
        r.register::<crate::grid::Viewer>("Viewer");
        r
    }

    /// Save and load `T` under `name`. Registering a name again replaces it.
    pub fn register<T>(&mut self, name: &str) -> &mut Self
    where
        T: Component + Clone + Serialize + DeserializeOwned + Send + Sync,
    {
        let entry = Entry {
            name: name.to_string(),
            load: |d| erased_serde::deserialize::<T>(d).map(|t| Box::new(t) as Box<dyn Stored>),
            capture: |e| e.get::<T>().map(|t| Box::new(t.clone()) as Box<dyn Stored>),
            remove: |e| {
                e.remove::<T>();
            },
            default: None,
        };
        match self.by_name.get(name) {
            Some(&i) => self.entries[i] = entry,
            None => {
                self.by_name.insert(name.to_string(), self.entries.len());
                self.entries.push(entry);
            }
        }
        self
    }

    /// Register `T` with its default, so an editor can add it to an
    /// entity from nothing.
    pub fn register_default<T>(&mut self, name: &str) -> &mut Self
    where
        T: Component + Clone + Serialize + DeserializeOwned + Default + Send + Sync,
    {
        self.register::<T>(name);
        let i = self.by_name[name];
        self.entries[i].default = Some(|| Box::new(T::default()) as Box<dyn Stored>);
        self
    }

    /// The registered components' names, in the order registered.
    pub fn component_names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// Whether `name` can be added from nothing (registered with a default).
    pub fn has_default(&self, name: &str) -> bool {
        self.by_name.get(name).is_some_and(|&i| self.entries[i].default.is_some())
    }

    /// The registered components `e` has, each as a [`Val`] tree (ids by
    /// their names, as in files).
    pub fn inspect(&self, world: &World, e: Entity) -> Vec<(String, Val)> {
        let Ok(r) = world.get_entity(e) else { return Vec::new() };
        with_names(&self.names, || {
            self.entries
                .iter()
                .filter_map(|en| {
                    let c = (en.capture)(&r)?;
                    Val::of(c.as_serialize()).ok().map(|v| (en.name.clone(), v))
                })
                .collect()
        })
    }

    /// Component `name` of `e` as a [`Val`], if it has it.
    pub fn inspect_one(&self, world: &World, e: Entity, name: &str) -> Option<Val> {
        let en = &self.entries[*self.by_name.get(name)?];
        let r = world.get_entity(e).ok()?;
        let c = (en.capture)(&r)?;
        with_names(&self.names, || Val::of(c.as_serialize()).ok())
    }

    /// The default of component `name` as a [`Val`] (registered with
    /// [`register_default`](Self::register_default)).
    pub fn default_val(&self, name: &str) -> Option<Val> {
        let make = self.entries[*self.by_name.get(name)?].default?;
        let c = make();
        with_names(&self.names, || Val::of(c.as_serialize()).ok())
    }

    /// Sets component `name` on `e` from a [`Val`] (adding it if it has
    /// none): an inspector's edit.
    pub fn apply(&self, world: &mut World, e: Entity, name: &str, val: &Val) -> Result<(), SceneError> {
        let en = &self.entries[*self.by_name.get(name).ok_or_else(|| SceneError(format!("no component {name}")))?];
        let ron = val.to_ron();
        let c = with_names(&self.names, || {
            let mut d = ron::Deserializer::from_str_with_options(&ron, &ron_options())
                .map_err(|err| SceneError(err.to_string()))?;
            let mut erased = <dyn erased_serde::Deserializer>::erase(&mut d);
            (en.load)(&mut erased).map_err(|err| SceneError(format!("{name}: {err} in {ron}")))
        })?;
        let mut ent = world.get_entity_mut(e).map_err(|err| SceneError(err.to_string()))?;
        c.insert(&mut ent);
        Ok(())
    }

    /// Removes component `name` from `e`.
    pub fn remove(&self, world: &mut World, e: Entity, name: &str) {
        if let (Some(&i), Ok(mut ent)) = (self.by_name.get(name), world.get_entity_mut(e)) {
            (self.entries[i].remove)(&mut ent);
        }
    }

    /// Names a mesh, for saved files.
    pub fn name_mesh(&mut self, id: MeshId, name: &str) -> &mut Self {
        self.names.insert("mesh", id.index(), name);
        self
    }

    /// Names a glyph set, for saved files.
    pub fn name_glyph_set(&mut self, id: GlyphSetId, name: &str) -> &mut Self {
        self.names.insert("glyph set", id.0, name);
        self
    }

    /// Names a texture, for saved files.
    pub fn name_texture(&mut self, id: TextureId, name: &str) -> &mut Self {
        self.names.insert("texture", id.0, name);
        self
    }

    /// Capture `roots` and everything under them from `world`.
    pub fn capture(&self, world: &World, roots: &[Entity]) -> Prefab {
        Prefab { roots: roots.iter().filter_map(|&e| self.capture_node(world, e)).collect() }
    }

    /// Capture every root entity (those without a parent) that has a
    /// `Transform`: the whole scene.
    pub fn capture_world(&self, world: &mut World) -> Prefab {
        let mut q = world.query_filtered::<Entity, (With<Transform>, Without<ChildOf>)>();
        let mut roots: Vec<Entity> = q.iter(world).collect();
        roots.sort_by_key(|e| e.index()); // spawn order, so a save is stable
        self.capture(world, &roots)
    }

    fn capture_node(&self, world: &World, e: Entity) -> Option<Node> {
        let r = world.get_entity(e).ok()?;
        let components = self.entries.iter().filter_map(|en| (en.capture)(&r).map(|c| (en.name.clone(), c))).collect();
        let children = r
            .get::<Children>()
            .map(|c| c.iter().filter_map(|child| self.capture_node(world, child)).collect())
            .unwrap_or_default();
        Some(Node {
            name: r.get::<Name>().map(|n| n.as_str().to_string()),
            transform: r.get::<Transform>().copied().unwrap_or_default(),
            components,
            children,
        })
    }

    /// Read a prefab from RON.
    pub fn load(&self, ron: &str) -> Result<Prefab, SceneError> {
        with_names(&self.names, || {
            let mut d =
                ron::Deserializer::from_str_with_options(ron, &ron_options()).map_err(|e| SceneError(e.to_string()))?;
            // Errors carry the line and column where reading stopped.
            let prefab = PrefabSeed(self).deserialize(&mut d).map_err(|e| SceneError(d.span_error(e).to_string()))?;
            d.end().map_err(|e| SceneError(d.span_error(e).to_string()))?;
            Ok(prefab)
        })
    }

    /// Write a prefab as RON.
    pub fn save(&self, prefab: &Prefab) -> Result<String, SceneError> {
        with_names(&self.names, || {
            let pretty = ron::ser::PrettyConfig::new().struct_names(false).indentor("    ".to_string());
            ron_options().to_string_pretty(prefab, pretty).map_err(|e| SceneError(e.to_string()))
        })
    }

    /// Reads a prefab from a RON file.
    pub fn load_file(&self, path: impl AsRef<Path>) -> Result<Prefab, SceneError> {
        let path = path.as_ref();
        let text = ae_core::files::read_to_string(path).map_err(|e| SceneError(format!("{}: {e}", path.display())))?;
        self.load(&text).map_err(|e| SceneError(format!("{}: {}", path.display(), e.0)))
    }

    /// Writes a prefab as a RON file.
    pub fn save_file(&self, prefab: &Prefab, path: impl AsRef<Path>) -> Result<(), SceneError> {
        let path = path.as_ref();
        std::fs::write(path, self.save(prefab)?).map_err(|e| SceneError(format!("{}: {e}", path.display())))
    }
}

fn ron_options() -> ron::Options {
    ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .with_default_extension(ron::extensions::Extensions::UNWRAP_NEWTYPES)
}

/// Why a scene didn't load or save (the RON error, with its line).
#[derive(Clone, Debug, PartialEq)]
pub struct SceneError(pub String);

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SceneError {}

struct Node {
    name: Option<String>,
    transform: Transform,
    components: Vec<(String, Box<dyn Stored>)>,
    children: Vec<Node>,
}

/// A tree of entities outside any world (see the module).
#[derive(Default)]
pub struct Prefab {
    roots: Vec<Node>,
}

impl fmt::Debug for Prefab {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Prefab").field("roots", &self.roots.len()).field("entities", &self.len()).finish()
    }
}

impl Prefab {
    /// How many entities it holds, children included.
    pub fn len(&self) -> usize {
        fn count(n: &[Node]) -> usize {
            n.iter().map(|n| 1 + count(&n.children)).sum()
        }
        count(&self.roots)
    }

    /// No entities.
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// Spawn a copy; returns the roots.
    pub fn spawn(&self, world: &mut World) -> Vec<Entity> {
        self.roots.iter().map(|n| spawn_node(world, n, None, None)).collect()
    }

    /// Spawn a copy placed by `at` (applied on top of each root's own
    /// transform: a cart prefab spawned at a crossroads, turned to face
    /// the road).
    pub fn spawn_at(&self, world: &mut World, at: Transform) -> Vec<Entity> {
        self.roots.iter().map(|n| spawn_node(world, n, None, Some(at))).collect()
    }

    /// Spawn a copy under `parent`.
    pub fn spawn_under(&self, world: &mut World, parent: Entity) -> Vec<Entity> {
        self.roots.iter().map(|n| spawn_node(world, n, Some(parent), None)).collect()
    }
}

fn spawn_node(world: &mut World, n: &Node, parent: Option<Entity>, at: Option<Transform>) -> Entity {
    let transform = match at {
        Some(at) => Transform::from_matrix(at.matrix() * n.transform.matrix()),
        None => n.transform,
    };
    let mut e = world.spawn(transform);
    if let Some(name) = &n.name {
        e.insert(Name::new(name.clone()));
    }
    if let Some(p) = parent {
        e.insert(ChildOf(p));
    }
    for (_, c) in &n.components {
        c.insert(&mut e);
    }
    let id = e.id();
    for child in &n.children {
        spawn_node(world, child, Some(id), None);
    }
    id
}

// Saving.

impl Serialize for Prefab {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut st = s.serialize_struct("Prefab", 1)?;
        st.serialize_field("entities", &self.roots)?;
        st.end()
    }
}

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut st = s.serialize_struct("Entity", 4)?;
        if let Some(name) = &self.name {
            st.serialize_field("name", name)?;
        } else {
            st.skip_field("name")?;
        }
        if self.transform != Transform::IDENTITY {
            st.serialize_field("transform", &self.transform)?;
        } else {
            st.skip_field("transform")?;
        }
        if !self.components.is_empty() {
            st.serialize_field("components", &Components(&self.components))?;
        } else {
            st.skip_field("components")?;
        }
        if !self.children.is_empty() {
            st.serialize_field("children", &self.children)?;
        } else {
            st.skip_field("children")?;
        }
        st.end()
    }
}

struct Components<'a>(&'a [(String, Box<dyn Stored>)]);

impl Serialize for Components<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (name, c) in self.0 {
            m.serialize_entry(name, c.as_serialize())?;
        }
        m.end()
    }
}

// Loading: seeds carry the registry down the tree.

struct PrefabSeed<'a>(&'a SceneRegistry);

impl<'de> DeserializeSeed<'de> for PrefabSeed<'_> {
    type Value = Prefab;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Prefab, D::Error> {
        d.deserialize_struct("Prefab", &["entities"], self)
    }
}

impl<'de> Visitor<'de> for PrefabSeed<'_> {
    type Value = Prefab;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("(entities: [...])")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Prefab, A::Error> {
        let mut roots = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "entities" => roots = map.next_value_seed(NodesSeed(self.0))?,
                other => return Err(de::Error::unknown_field(other, &["entities"])),
            }
        }
        Ok(Prefab { roots })
    }
}

struct NodesSeed<'a>(&'a SceneRegistry);

impl<'de> DeserializeSeed<'de> for NodesSeed<'_> {
    type Value = Vec<Node>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Vec<Node>, D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for NodesSeed<'_> {
    type Value = Vec<Node>;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a list of entities")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<Node>, A::Error> {
        let mut out = Vec::new();
        while let Some(n) = seq.next_element_seed(NodeSeed(self.0))? {
            out.push(n);
        }
        Ok(out)
    }
}

const NODE_FIELDS: &[&str] = &["name", "transform", "components", "children"];

struct NodeSeed<'a>(&'a SceneRegistry);

impl<'de> DeserializeSeed<'de> for NodeSeed<'_> {
    type Value = Node;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Node, D::Error> {
        d.deserialize_struct("Entity", NODE_FIELDS, self)
    }
}

impl<'de> Visitor<'de> for NodeSeed<'_> {
    type Value = Node;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an entity (name, transform, components, children)")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let mut n = Node { name: None, transform: Transform::IDENTITY, components: Vec::new(), children: Vec::new() };
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "name" => n.name = Some(map.next_value()?),
                "transform" => n.transform = map.next_value()?,
                "components" => n.components = map.next_value_seed(ComponentsSeed(self.0))?,
                "children" => n.children = map.next_value_seed(NodesSeed(self.0))?,
                other => return Err(de::Error::unknown_field(other, NODE_FIELDS)),
            }
        }
        Ok(n)
    }
}

struct ComponentsSeed<'a>(&'a SceneRegistry);

impl<'de> DeserializeSeed<'de> for ComponentsSeed<'_> {
    type Value = Vec<(String, Box<dyn Stored>)>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for ComponentsSeed<'_> {
    type Value = Vec<(String, Box<dyn Stored>)>;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a map of component name to value")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut out = Vec::new();
        while let Some(name) = map.next_key::<String>()? {
            let Some(&i) = self.0.by_name.get(&name) else {
                let known: Vec<&str> = self.0.entries.iter().map(|e| e.name.as_str()).collect();
                return Err(de::Error::custom(format!(
                    "unknown component \"{name}\" (registered: {})",
                    known.join(", ")
                )));
            };
            let c = map.next_value_seed(ComponentSeed(&self.0.entries[i]))?;
            out.push((name, c));
        }
        Ok(out)
    }
}

struct ComponentSeed<'a>(&'a Entry);

impl<'de> DeserializeSeed<'de> for ComponentSeed<'_> {
    type Value = Box<dyn Stored>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        let mut erased = <dyn erased_serde::Deserializer>::erase(d);
        (self.0.load)(&mut erased).map_err(de::Error::custom)
    }
}
