//! Names for registry ids in saved files.
//!
//! Ids such as [`crate::GlyphSetId`] or [`crate::TextureId`] are numbers
//! handed out in the order things are registered, so a number saved today
//! may mean something else tomorrow. While [`with_names`] runs, ids
//! serialize as the names in its [`NameTable`] (`set: "grain"`) and
//! deserialize from them. An id without a name is written `"#3"` (only
//! good for the same run); outside `with_names`, ids are plain numbers.

use std::cell::RefCell;
use std::collections::HashMap;

/// Names for ids, by kind (`"glyph set"`, `"texture"`, `"mesh"`…).
#[derive(Clone, Debug, Default)]
pub struct NameTable {
    to_name: HashMap<(&'static str, u32), String>,
    to_id: HashMap<(&'static str, String), u32>,
}

impl NameTable {
    /// Names `id` of `kind` (replacing its old name).
    pub fn insert(&mut self, kind: &'static str, id: u32, name: impl Into<String>) {
        let name = name.into();
        if let Some(old) = self.to_name.insert((kind, id), name.clone()) {
            self.to_id.remove(&(kind, old));
        }
        self.to_id.insert((kind, name), id);
    }

    /// The name of `id` of `kind`.
    pub fn name(&self, kind: &'static str, id: u32) -> Option<&str> {
        self.to_name.get(&(kind, id)).map(String::as_str)
    }

    /// The id named `name` of `kind`.
    pub fn id(&self, kind: &'static str, name: &str) -> Option<u32> {
        self.to_id.get(&(kind, name.to_string())).copied()
    }
}

thread_local! {
    static CURRENT: RefCell<Option<NameTable>> = const { RefCell::new(None) };
}

/// Run `f` (saving or loading) with ids named by `table`.
pub fn with_names<R>(table: &NameTable, f: impl FnOnce() -> R) -> R {
    let previous = CURRENT.with(|c| c.replace(Some(table.clone())));
    struct Restore(Option<NameTable>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            CURRENT.with(|c| *c.borrow_mut() = previous);
        }
    }
    let _restore = Restore(previous);
    f()
}

#[doc(hidden)]
pub fn serialize_id<S: serde::Serializer>(kind: &'static str, id: u32, s: S) -> Result<S::Ok, S::Error> {
    let named = CURRENT.with(|c| c.borrow().as_ref().map(|t| t.name(kind, id).map(str::to_string)));
    match named {
        None => s.serialize_u32(id),
        Some(Some(name)) => s.serialize_str(&name),
        Some(None) => s.serialize_str(&format!("#{id}")),
    }
}

#[doc(hidden)]
pub fn deserialize_id<'de, D: serde::Deserializer<'de>>(kind: &'static str, d: D) -> Result<u32, D::Error> {
    struct V(&'static str);
    impl serde::de::Visitor<'_> for V {
        type Value = u32;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "a {} name or number", self.0)
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<u32, E> {
            u32::try_from(v).map_err(E::custom)
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<u32, E> {
            u32::try_from(v).map_err(E::custom)
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<u32, E> {
            if let Some(n) = v.strip_prefix('#') {
                return n.parse().map_err(E::custom);
            }
            let found = CURRENT.with(|c| c.borrow().as_ref().and_then(|t| t.id(self.0, v)));
            found.ok_or_else(|| E::custom(format!("unknown {} \"{v}\"", self.0)))
        }
    }
    d.deserialize_any(V(kind))
}

/// Make a `struct Id(pub u32)` serialize by name (see the module).
#[macro_export]
macro_rules! named_id {
    ($ty:ident, $kind:expr) => {
        impl $crate::serde::Serialize for $ty {
            fn serialize<S: $crate::serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                $crate::names::serialize_id($kind, self.0, s)
            }
        }
        impl<'de> $crate::serde::Deserialize<'de> for $ty {
            fn deserialize<D: $crate::serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                $crate::names::deserialize_id($kind, d).map($ty)
            }
        }
    };
}
