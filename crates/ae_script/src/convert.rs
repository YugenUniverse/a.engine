//! Component values ([`Val`]) to Rhai values and back.
//!
//! Structs become object maps, lists and tuples arrays, a unit enum
//! variant its name (`"Calm"`), a variant holding something a one-key map
//! (`#{ Point: #{ range: 6.0, .. } }`; one holding a single struct or
//! tuple keeps it in a one-value array, as the inspector does: `#{ Ball:
//! [#{ r: 1.0 }] }`, path `"Ball.0.r"`). Going back, the component's current
//! value is the template: numbers keep their kind, fields left out keep
//! their values, a struct written as a map stays a struct.

use ae_world::Val;
use rhai::{Array, Dynamic, Map};

/// A value as scripts see it.
pub fn to_dynamic(v: &Val) -> Dynamic {
    match v {
        Val::Unit => Dynamic::UNIT,
        Val::Bool(b) => (*b).into(),
        Val::Int(i) => (*i).into(),
        Val::Float(x) => (*x).into(),
        Val::Char(c) => (*c).into(),
        Val::Str(s) | Val::Raw(s) => s.clone().into(),
        Val::Option(None) => Dynamic::UNIT,
        Val::Option(Some(v)) => to_dynamic(v),
        Val::List(items) | Val::Tuple(items) => Dynamic::from_array(items.iter().map(to_dynamic).collect()),
        Val::Map(pairs) => {
            Dynamic::from_map(pairs.iter().map(|(k, v)| (k.label().into(), to_dynamic(v))).collect::<Map>())
        }
        Val::Struct(fields) => {
            Dynamic::from_map(fields.iter().map(|(k, v)| (k.as_str().into(), to_dynamic(v))).collect::<Map>())
        }
        Val::Variant(name, inner) if **inner == Val::Unit => name.clone().into(),
        Val::Variant(name, inner) => {
            let mut m = Map::new();
            m.insert(name.as_str().into(), to_dynamic(inner));
            Dynamic::from_map(m)
        }
    }
}

fn number(d: &Dynamic) -> Option<f64> {
    d.as_float().ok().or_else(|| d.as_int().ok().map(|i| i as f64))
}

/// A script's value with no template: what it looks like.
pub fn natural(d: &Dynamic) -> Val {
    if d.is_unit() {
        Val::Unit
    } else if let Ok(b) = d.as_bool() {
        Val::Bool(b)
    } else if let Ok(i) = d.as_int() {
        Val::Int(i)
    } else if let Ok(x) = d.as_float() {
        Val::Float(x)
    } else if let Ok(c) = d.as_char() {
        Val::Char(c)
    } else if d.is_string() {
        Val::Str(d.clone().into_string().unwrap_or_default())
    } else if let Some(a) = d.read_lock::<Array>() {
        Val::List(a.iter().map(natural).collect())
    } else if let Some(m) = d.read_lock::<Map>() {
        Val::Struct(m.iter().map(|(k, v)| (k.to_string(), natural(v))).collect())
    } else if let Some(v) = d.read_lock::<ae_world::glam::Vec3>() {
        Val::Tuple(vec![Val::Float(v.x as f64), Val::Float(v.y as f64), Val::Float(v.z as f64)])
    } else {
        Val::Str(d.to_string())
    }
}

/// A script's value shaped like `template` (the component as it is).
pub fn from_dynamic(d: &Dynamic, template: &Val) -> Val {
    // A Vec3 from the bindings stands for three numbers.
    if let Some(v) = d.read_lock::<ae_world::glam::Vec3>() {
        let a: Array = vec![(v.x as f64).into(), (v.y as f64).into(), (v.z as f64).into()];
        return from_dynamic(&Dynamic::from_array(a), template);
    }
    match template {
        Val::Float(_) => number(d).map_or_else(|| natural(d), Val::Float),
        Val::Int(_) => number(d).map_or_else(|| natural(d), |x| Val::Int(x.round() as i64)),
        Val::Bool(_) => d.as_bool().map_or_else(|_| natural(d), Val::Bool),
        Val::Char(_) => match (d.as_char(), d.clone().into_string()) {
            (Ok(c), _) => Val::Char(c),
            (_, Ok(s)) if s.chars().count() == 1 => Val::Char(s.chars().next().expect("one")),
            _ => natural(d),
        },
        Val::Option(inner) => {
            if d.is_unit() {
                Val::Option(None)
            } else {
                let v = match inner {
                    Some(t) => from_dynamic(d, t),
                    None => natural(d),
                };
                Val::Option(Some(Box::new(v)))
            }
        }
        Val::Struct(fields) => match d.read_lock::<Map>() {
            Some(m) => Val::Struct(
                fields
                    .iter()
                    .map(|(k, t)| (k.clone(), m.get(k.as_str()).map_or_else(|| t.clone(), |v| from_dynamic(v, t))))
                    .chain(
                        m.iter()
                            .filter(|(k, _)| !fields.iter().any(|(f, _)| f == k.as_str()))
                            .map(|(k, v)| (k.to_string(), natural(v))),
                    )
                    .collect(),
            ),
            None => natural(d),
        },
        Val::Tuple(items) => match d.read_lock::<Array>() {
            Some(a) => Val::Tuple(
                a.iter()
                    .enumerate()
                    .map(|(i, v)| items.get(i).map_or_else(|| natural(v), |t| from_dynamic(v, t)))
                    .collect(),
            ),
            None => natural(d),
        },
        Val::List(items) => match d.read_lock::<Array>() {
            Some(a) => Val::List(
                a.iter()
                    .enumerate()
                    .map(|(i, v)| items.get(i).or(items.first()).map_or_else(|| natural(v), |t| from_dynamic(v, t)))
                    .collect(),
            ),
            None => natural(d),
        },
        Val::Map(pairs) => match d.read_lock::<Map>() {
            Some(m) => Val::Map(
                m.iter()
                    .map(|(k, v)| {
                        let t = pairs.iter().find(|(pk, _)| pk.label() == k.as_str());
                        let key = t.map_or_else(|| Val::Str(k.to_string()), |(pk, _)| pk.clone());
                        (key, t.map_or_else(|| natural(v), |(_, tv)| from_dynamic(v, tv)))
                    })
                    .collect(),
            ),
            None => natural(d),
        },
        Val::Variant(name, inner) => {
            if let Ok(s) = d.clone().into_string() {
                return Val::Variant(s, Box::new(Val::Unit));
            }
            match d.read_lock::<Map>() {
                Some(m) if m.len() == 1 => {
                    let (k, v) = m.iter().next().expect("one");
                    let inner = if k.as_str() == name { from_dynamic(v, inner) } else { natural(v) };
                    Val::Variant(k.to_string(), Box::new(inner))
                }
                _ => natural(d),
            }
        }
        Val::Str(_) | Val::Raw(_) | Val::Unit => natural(d),
    }
}
