//! Any registered component as a tree of values, to show and edit without
//! code per type (an editor's inspector), and back again.
//!
//! [`Val`] is what serde sees of a value: numbers, text, lists, structs
//! with their field names, enum variants with their names. Read one with
//! [`SceneRegistry::inspect`](crate::scene::SceneRegistry::inspect),
//! change it, write it back with
//! [`SceneRegistry::apply`](crate::scene::SceneRegistry::apply).

use std::fmt::{self, Write};

use serde::Serialize;
use serde::ser;

/// A value as serde sees it.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    /// `()`.
    Unit,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A number.
    Float(f64),
    /// A character.
    Char(char),
    /// Text.
    Str(String),
    /// `None`, or `Some` of a value.
    Option(Option<Box<Val>>),
    /// A list.
    List(Vec<Val>),
    /// A tuple.
    Tuple(Vec<Val>),
    /// A map, key and value pairs in order.
    Map(Vec<(Val, Val)>),
    /// A struct (fields in order); a tuple struct has fields "0", "1"…
    Struct(Vec<(String, Val)>),
    /// An enum's variant and what it holds (`Unit`, a value, a `Tuple`
    /// or a `Struct`). A variant holding one tuple or struct holds it in
    /// a one-value `Tuple` (path `"Variant.0.x"`).
    Variant(String, Box<Val>),
    /// RON text as typed (an inspector's free edit): written as it is, and
    /// checked when the component is read back.
    Raw(String),
}

impl Val {
    /// The value made by serializing `v`.
    pub fn of<T: Serialize + ?Sized>(v: &T) -> Result<Val, String> {
        v.serialize(ValSer).map_err(|e| e.0)
    }

    /// A field of a struct (or a struct variant).
    pub fn field(&self, name: &str) -> Option<&Val> {
        match self {
            Val::Struct(f) => f.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            Val::Variant(_, inner) => inner.field(name),
            _ => None,
        }
    }

    /// A struct's field `name`, to change.
    pub fn field_mut(&mut self, name: &str) -> Option<&mut Val> {
        match self {
            Val::Struct(f) => f.iter_mut().find(|(n, _)| n == name).map(|(_, v)| v),
            Val::Variant(_, inner) => inner.field_mut(name),
            _ => None,
        }
    }

    /// The value at a path of field names and list indices (`"color.0"`,
    /// `"glyphs.size"`); an enum variant may be named in it or left out
    /// (`"Point.range"` or `"range"`).
    pub fn at(&self, path: &str) -> Option<&Val> {
        let mut v = self;
        for part in path.split('.').filter(|p| !p.is_empty()) {
            v = v.child(part)?;
        }
        Some(v)
    }

    /// The value at `path`, to change (see `at`).
    pub fn at_mut(&mut self, path: &str) -> Option<&mut Val> {
        let mut v = self;
        for part in path.split('.').filter(|p| !p.is_empty()) {
            v = v.child_mut(part)?;
        }
        Some(v)
    }

    fn child(&self, part: &str) -> Option<&Val> {
        let i = part.parse::<usize>().ok();
        match (self, i) {
            (Val::List(v) | Val::Tuple(v), Some(i)) => v.get(i),
            (Val::Option(Some(v)), _) => v.child(part),
            // A variant may be named in a path (`Point.range`) or passed through (`range`).
            (Val::Variant(n, v), _) if n == part => Some(v),
            (Val::Variant(_, v), _) => v.child(part),
            (Val::Struct(_), _) => self.field(part),
            (Val::Map(m), _) => m.iter().find(|(k, _)| k.label() == part).map(|(_, v)| v),
            _ => None,
        }
    }

    fn child_mut(&mut self, part: &str) -> Option<&mut Val> {
        let i = part.parse::<usize>().ok();
        match (self, i) {
            (Val::List(v) | Val::Tuple(v), Some(i)) => v.get_mut(i),
            (Val::Option(Some(v)), _) => v.child_mut(part),
            (Val::Variant(n, v), _) => {
                if n == part {
                    Some(v)
                } else {
                    v.child_mut(part)
                }
            }
            (s @ Val::Struct(_), _) => s.field_mut(part),
            (Val::Map(m), _) => m.iter_mut().find(|(k, _)| k.label() == part).map(|(_, v)| v),
            _ => None,
        }
    }

    /// A number, if it is one.
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Val::Int(i) => Some(i as f64),
            Val::Float(f) => Some(f),
            _ => None,
        }
    }

    /// Sets a number, keeping it whole if it was.
    pub fn set_number(&mut self, x: f64) -> bool {
        match self {
            Val::Int(i) => *i = x.round() as i64,
            Val::Float(f) => *f = x,
            _ => return false,
        }
        true
    }

    /// Short text for the value: a number, a name, `(3 fields)`.
    pub fn label(&self) -> String {
        match self {
            Val::Unit => "()".into(),
            Val::Bool(b) => b.to_string(),
            Val::Int(i) => i.to_string(),
            Val::Float(f) => float(*f),
            Val::Char(c) => format!("{c:?}"),
            Val::Str(s) => s.clone(),
            Val::Option(None) => "none".into(),
            Val::Option(Some(v)) => v.label(),
            Val::List(v) => format!("[{} items]", v.len()),
            Val::Tuple(v) if v.len() <= 4 && v.iter().all(|x| x.as_f64().is_some()) => {
                let parts: Vec<String> = v.iter().map(Val::label).collect();
                format!("({})", parts.join(", "))
            }
            Val::Tuple(v) => format!("({} values)", v.len()),
            Val::Map(m) => format!("{{{} entries}}", m.len()),
            Val::Struct(f) => format!("({} fields)", f.len()),
            Val::Variant(n, inner) if **inner == Val::Unit => n.clone(),
            Val::Variant(n, _) => format!("{n}(…)"),
            Val::Raw(s) => s.clone(),
        }
    }

    /// The value as RON, as the scene files write it.
    pub fn to_ron(&self) -> String {
        let mut s = String::new();
        self.write_ron(&mut s).expect("writing to a string");
        s
    }

    fn write_ron(&self, out: &mut String) -> fmt::Result {
        let list = |out: &mut String, open: &str, close: &str, items: &[Val]| -> fmt::Result {
            out.push_str(open);
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                v.write_ron(out)?;
            }
            out.push_str(close);
            Ok(())
        };
        let fields = |out: &mut String, f: &[(String, Val)]| -> fmt::Result {
            out.push('(');
            for (i, (n, v)) in f.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write!(out, "{n}: ")?;
                v.write_ron(out)?;
            }
            out.push(')');
            Ok(())
        };
        match self {
            Val::Unit => out.push_str("()"),
            Val::Bool(b) => write!(out, "{b}")?,
            Val::Int(i) => write!(out, "{i}")?,
            Val::Float(f) => out.push_str(&float(*f)),
            Val::Char(c) => write!(out, "{c:?}")?,
            Val::Str(s) => write!(out, "{s:?}")?,
            Val::Option(None) => out.push_str("None"),
            Val::Option(Some(v)) => {
                out.push_str("Some(");
                v.write_ron(out)?;
                out.push(')');
            }
            Val::List(v) => list(out, "[", "]", v)?,
            Val::Tuple(v) => list(out, "(", ")", v)?,
            Val::Map(m) => {
                out.push('{');
                for (i, (k, v)) in m.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    k.write_ron(out)?;
                    out.push_str(": ");
                    v.write_ron(out)?;
                }
                out.push('}');
            }
            Val::Struct(f) => fields(out, f)?,
            Val::Raw(s) => out.push_str(s),
            Val::Variant(n, inner) => {
                out.push_str(n);
                match &**inner {
                    Val::Unit => {}
                    Val::Tuple(v) => list(out, "(", ")", v)?,
                    Val::Struct(f) => fields(out, f)?,
                    v => {
                        out.push('(');
                        v.write_ron(out)?;
                        out.push(')');
                    }
                }
            }
        }
        Ok(())
    }
}

/// A float as RON reads it back exactly (always with a point).
fn float(f: f64) -> String {
    if !f.is_finite() {
        return if f.is_nan() {
            "NaN".into()
        } else if f > 0.0 {
            "inf".into()
        } else {
            "-inf".into()
        };
    }
    let s = format!("{f}");
    if s.contains('.') || s.contains('e') { s } else { format!("{s}.0") }
}

// ----- the serializer ------------------------------------------------------------

#[derive(Debug)]
/// A value that doesn't fit the type it is turned into.
pub struct ValError(String);

impl fmt::Display for ValError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ValError {}

impl ser::Error for ValError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        ValError(msg.to_string())
    }
}

struct ValSer;

type R = Result<Val, ValError>;

struct Seq(Vec<Val>, Kind);
enum Kind {
    List,
    Tuple,
    TupleStruct,
    Variant(String),
}

struct Fields(Vec<(String, Val)>, Option<String>);
struct MapSer(Vec<(Val, Val)>, Option<Val>);

impl ser::Serializer for ValSer {
    type Ok = Val;
    type Error = ValError;
    type SerializeSeq = Seq;
    type SerializeTuple = Seq;
    type SerializeTupleStruct = Seq;
    type SerializeTupleVariant = Seq;
    type SerializeMap = MapSer;
    type SerializeStruct = Fields;
    type SerializeStructVariant = Fields;

    fn serialize_bool(self, v: bool) -> R {
        Ok(Val::Bool(v))
    }
    fn serialize_i8(self, v: i8) -> R {
        Ok(Val::Int(v as i64))
    }
    fn serialize_i16(self, v: i16) -> R {
        Ok(Val::Int(v as i64))
    }
    fn serialize_i32(self, v: i32) -> R {
        Ok(Val::Int(v as i64))
    }
    fn serialize_i64(self, v: i64) -> R {
        Ok(Val::Int(v))
    }
    fn serialize_u8(self, v: u8) -> R {
        Ok(Val::Int(v as i64))
    }
    fn serialize_u16(self, v: u16) -> R {
        Ok(Val::Int(v as i64))
    }
    fn serialize_u32(self, v: u32) -> R {
        Ok(Val::Int(v as i64))
    }
    fn serialize_u64(self, v: u64) -> R {
        Ok(Val::Int(v as i64))
    }
    fn serialize_f32(self, v: f32) -> R {
        // (Through its shortest decimal, so 0.1f32 shows as 0.1.)
        Ok(Val::Float(format!("{v}").parse().unwrap_or(v as f64)))
    }
    fn serialize_f64(self, v: f64) -> R {
        Ok(Val::Float(v))
    }
    fn serialize_char(self, v: char) -> R {
        Ok(Val::Char(v))
    }
    fn serialize_str(self, v: &str) -> R {
        Ok(Val::Str(v.into()))
    }
    fn serialize_bytes(self, v: &[u8]) -> R {
        Ok(Val::List(v.iter().map(|&b| Val::Int(b as i64)).collect()))
    }
    fn serialize_none(self) -> R {
        Ok(Val::Option(None))
    }
    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> R {
        Ok(Val::Option(Some(Box::new(v.serialize(ValSer)?))))
    }
    fn serialize_unit(self) -> R {
        Ok(Val::Unit)
    }
    fn serialize_unit_struct(self, _: &'static str) -> R {
        Ok(Val::Unit)
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, variant: &'static str) -> R {
        Ok(Val::Variant(variant.into(), Box::new(Val::Unit)))
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, v: &T) -> R {
        // (Scene files unwrap newtypes: the value alone.)
        v.serialize(ValSer)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        v: &T,
    ) -> R {
        let inner = v.serialize(ValSer)?;
        // One tuple or struct in a variant: kept apart from a variant with
        // several values or named fields (`Pair((1, 2))`, not `Pair(1, 2)`).
        let inner = match inner {
            Val::Tuple(_) | Val::Struct(_) => Val::Tuple(vec![inner]),
            v => v,
        };
        Ok(Val::Variant(variant.into(), Box::new(inner)))
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Seq, ValError> {
        Ok(Seq(Vec::with_capacity(len.unwrap_or(0)), Kind::List))
    }
    fn serialize_tuple(self, len: usize) -> Result<Seq, ValError> {
        Ok(Seq(Vec::with_capacity(len), Kind::Tuple))
    }
    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> Result<Seq, ValError> {
        Ok(Seq(Vec::with_capacity(len), Kind::TupleStruct))
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Seq, ValError> {
        Ok(Seq(Vec::with_capacity(len), Kind::Variant(variant.into())))
    }
    fn serialize_map(self, _: Option<usize>) -> Result<MapSer, ValError> {
        Ok(MapSer(Vec::new(), None))
    }
    fn serialize_struct(self, _: &'static str, len: usize) -> Result<Fields, ValError> {
        Ok(Fields(Vec::with_capacity(len), None))
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Fields, ValError> {
        Ok(Fields(Vec::with_capacity(len), Some(variant.into())))
    }
}

impl Seq {
    fn push<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), ValError> {
        self.0.push(v.serialize(ValSer)?);
        Ok(())
    }

    fn done(self) -> R {
        Ok(match self.1 {
            Kind::List => Val::List(self.0),
            Kind::Tuple | Kind::TupleStruct => Val::Tuple(self.0),
            Kind::Variant(n) => Val::Variant(n, Box::new(Val::Tuple(self.0))),
        })
    }
}

impl ser::SerializeSeq for Seq {
    type Ok = Val;
    type Error = ValError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), ValError> {
        self.push(v)
    }
    fn end(self) -> R {
        self.done()
    }
}

impl ser::SerializeTuple for Seq {
    type Ok = Val;
    type Error = ValError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), ValError> {
        self.push(v)
    }
    fn end(self) -> R {
        self.done()
    }
}

impl ser::SerializeTupleStruct for Seq {
    type Ok = Val;
    type Error = ValError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), ValError> {
        self.push(v)
    }
    fn end(self) -> R {
        self.done()
    }
}

impl ser::SerializeTupleVariant for Seq {
    type Ok = Val;
    type Error = ValError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), ValError> {
        self.push(v)
    }
    fn end(self) -> R {
        self.done()
    }
}

impl ser::SerializeMap for MapSer {
    type Ok = Val;
    type Error = ValError;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, k: &T) -> Result<(), ValError> {
        self.1 = Some(k.serialize(ValSer)?);
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), ValError> {
        let k = self.1.take().ok_or_else(|| ValError("a map value without a key".into()))?;
        self.0.push((k, v.serialize(ValSer)?));
        Ok(())
    }
    fn end(self) -> R {
        Ok(Val::Map(self.0))
    }
}

impl Fields {
    fn push<T: Serialize + ?Sized>(&mut self, name: &'static str, v: &T) -> Result<(), ValError> {
        self.0.push((name.into(), v.serialize(ValSer)?));
        Ok(())
    }

    fn done(self) -> R {
        Ok(match self.1 {
            None => Val::Struct(self.0),
            Some(n) => Val::Variant(n, Box::new(Val::Struct(self.0))),
        })
    }
}

impl ser::SerializeStruct for Fields {
    type Ok = Val;
    type Error = ValError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, name: &'static str, v: &T) -> Result<(), ValError> {
        self.push(name, v)
    }
    fn skip_field(&mut self, _: &'static str) -> Result<(), ValError> {
        Ok(())
    }
    fn end(self) -> R {
        self.done()
    }
}

impl ser::SerializeStructVariant for Fields {
    type Ok = Val;
    type Error = ValError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, name: &'static str, v: &T) -> Result<(), ValError> {
        self.push(name, v)
    }
    fn end(self) -> R {
        self.done()
    }
}
