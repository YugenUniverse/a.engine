//! What scripts can call: entities (`me`, `find`, `spawn`), their
//! transforms and any registered component, events, input, time, random.
//!
//! While a hook runs, the world is lent to the bindings through a
//! thread-local (set by [`lend`] for exactly the length of the call; the
//! [`crate::Scripts`] resource is out of the world meanwhile, so nothing
//! else holds it).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use ae_core::Rng;
use ae_world::bevy_ecs::name::Name;
use ae_world::bevy_ecs::prelude::*;
use ae_world::glam::{Quat, Vec3};
use ae_world::prelude::Hidden;
use ae_world::{Prefab, SceneRegistry, Time, Transform, Val, world_transform};
use rhai::{Array, Dynamic, Engine, EvalAltResult, Position};

use crate::convert::{from_dynamic, natural, to_dynamic};
use crate::{Script, ScriptEvent, ScriptInput};

/// An entity as scripts hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ent(pub Entity);

/// An event sent to an entity's `on_event`, run after the hook that sent it.
pub(crate) struct Sent {
    pub to: Entity,
    pub name: String,
    pub value: Dynamic,
}

/// What a call borrows.
pub(crate) struct Lent {
    world: *mut World,
    pub me: Option<Entity>,
    pub registry: Arc<SceneRegistry>,
    pub prefabs: Arc<HashMap<String, Prefab>>,
    pub sent: Vec<Sent>,
    pub rng: Rng,
}

thread_local! {
    static LENT: RefCell<Option<Lent>> = const { RefCell::new(None) };
}

/// Runs `f` with `world` lent to the bindings; gives back what was lent
/// (its sent events, its random state).
pub(crate) fn lend<R>(
    world: &mut World,
    me: Option<Entity>,
    registry: Arc<SceneRegistry>,
    prefabs: Arc<HashMap<String, Prefab>>,
    rng: Rng,
    f: impl FnOnce() -> R,
) -> (R, Lent) {
    /// Ends the lend however the call ends: a panic caught further up
    /// must not leave the world's pointer behind for a later call.
    struct End;
    impl Drop for End {
        fn drop(&mut self) {
            LENT.with(|l| l.borrow_mut().take());
        }
    }
    let lent = Lent { world: world as *mut World, me, registry, prefabs, sent: Vec::new(), rng };
    LENT.with(|l| *l.borrow_mut() = Some(lent));
    let _end = End;
    let r = f();
    let lent = LENT.with(|l| l.borrow_mut().take()).expect("lent for the call");
    (r, lent)
}

/// The world and the lend, if a call is running.
fn with<R>(f: impl FnOnce(&mut World, &mut Lent) -> R) -> Option<R> {
    LENT.with(|l| {
        let mut l = l.borrow_mut();
        let lent = l.as_mut()?;
        // SAFETY: `lend` holds the only `&mut World` for the length of the
        // call and gives it to nobody else; the bindings run inside it, one
        // at a time, and never keep the reference.
        let world = unsafe { &mut *lent.world };
        Some(f(world, lent))
    })
}

fn num(d: &Dynamic) -> f64 {
    d.as_float().ok().or_else(|| d.as_int().ok().map(|i| i as f64)).unwrap_or(0.0)
}

fn err(msg: String) -> Box<EvalAltResult> {
    Box::new(EvalAltResult::ErrorRuntime(msg.into(), Position::NONE))
}

fn alive(world: &World, e: Entity) -> bool {
    world.get_entity(e).is_ok()
}

fn transform<R>(e: Ent, f: impl FnOnce(&mut Transform) -> R) -> Option<R> {
    with(|w, _| w.get_mut::<Transform>(e.0).map(|mut t| f(&mut t))).flatten()
}

/// A component (or a field of it, `path` dotted) on `e`, as scripts see it.
fn get_component(e: Ent, name: &str, path: &str) -> Dynamic {
    with(|w, l| {
        let v = l.registry.inspect_one(w, e.0, name)?;
        let v = if path.is_empty() { v } else { v.at(path)?.clone() };
        Some(to_dynamic(&v))
    })
    .flatten()
    .unwrap_or(Dynamic::UNIT)
}

/// Sets a component (or a field of it) on `e` from a script's value.
fn set_component(e: Ent, name: &str, path: &str, value: Dynamic) -> Result<(), Box<EvalAltResult>> {
    with(|w, l| {
        if !alive(w, e.0) {
            return Ok(());
        }
        let current = l.registry.inspect_one(w, e.0, name).or_else(|| l.registry.default_val(name));
        let Some(mut whole) = current else {
            return Err(err(format!("no component called {name} (is it registered?)")));
        };
        if path.is_empty() {
            whole = from_dynamic(&value, &whole);
        } else {
            match whole.at_mut(path) {
                Some(slot) => *slot = from_dynamic(&value, slot),
                // A field left out (at its default, so not saved) is added.
                None => {
                    let (parent, last) = path.rsplit_once('.').unwrap_or(("", path));
                    match whole.at_mut(parent) {
                        Some(Val::Struct(fields)) => fields.push((last.to_string(), natural(&value))),
                        _ => return Err(err(format!("{name} has no {path}"))),
                    }
                }
            }
        }
        l.registry.apply(w, e.0, name, &whole).map_err(|e| err(e.0))
    })
    .unwrap_or(Ok(()))
}

fn find(name: &str) -> Vec<Entity> {
    with(|w, _| {
        let mut q = w.query::<(Entity, &Name)>();
        let mut v: Vec<Entity> = q.iter(w).filter(|(_, n)| n.as_str() == name).map(|(e, _)| e).collect();
        v.sort_by_key(|e| e.index());
        v
    })
    .unwrap_or_default()
}

fn ent_or_unit(e: Option<Entity>) -> Dynamic {
    e.map_or(Dynamic::UNIT, |e| Dynamic::from(Ent(e)))
}

fn vec3(x: &Dynamic, y: &Dynamic, z: &Dynamic) -> Vec3 {
    Vec3::new(num(x) as f32, num(y) as f32, num(z) as f32)
}

/// Rotation about y, degrees (0: looking down -z; positive turns left).
fn yaw_of(q: Quat) -> f32 {
    let f = q * Vec3::NEG_Z;
    (-f.x).atan2(-f.z).to_degrees()
}

/// Registers everything scripts can call.
pub(crate) fn register(engine: &mut Engine) {
    // ----- Vec3 --------------------------------------------------------------------------
    engine
        .register_type_with_name::<Vec3>("Vec3")
        .register_fn("vec3", |x: Dynamic, y: Dynamic, z: Dynamic| vec3(&x, &y, &z))
        .register_get_set(
            "x",
            |v: &mut Vec3| Dynamic::from(v.x as f64),
            |v: &mut Vec3, x: Dynamic| v.x = num(&x) as f32,
        )
        .register_get_set(
            "y",
            |v: &mut Vec3| Dynamic::from(v.y as f64),
            |v: &mut Vec3, x: Dynamic| v.y = num(&x) as f32,
        )
        .register_get_set(
            "z",
            |v: &mut Vec3| Dynamic::from(v.z as f64),
            |v: &mut Vec3, x: Dynamic| v.z = num(&x) as f32,
        )
        .register_fn("+", |a: Vec3, b: Vec3| a + b)
        .register_fn("-", |a: Vec3, b: Vec3| a - b)
        .register_fn("-", |a: Vec3| -a)
        .register_fn("*", |a: Vec3, k: Dynamic| a * num(&k) as f32)
        .register_fn("*", |k: Dynamic, a: Vec3| a * num(&k) as f32)
        .register_fn("/", |a: Vec3, k: Dynamic| a / num(&k) as f32)
        .register_fn("==", |a: Vec3, b: Vec3| a == b)
        .register_get("length", |v: &mut Vec3| v.length() as f64)
        .register_fn("normalized", |v: Vec3| v.normalize_or_zero())
        .register_fn("dot", |a: Vec3, b: Vec3| a.dot(b) as f64)
        .register_fn("cross", |a: Vec3, b: Vec3| a.cross(b))
        .register_fn("distance", |a: Vec3, b: Vec3| a.distance(b) as f64)
        .register_fn("lerp", |a: Vec3, b: Vec3, t: Dynamic| a.lerp(b, num(&t) as f32))
        .register_fn("to_string", |v: &mut Vec3| format!("({}, {}, {})", v.x, v.y, v.z))
        .register_fn("to_debug", |v: &mut Vec3| format!("vec3({}, {}, {})", v.x, v.y, v.z));

    // ----- entities ------------------------------------------------------------------------
    engine
        .register_type_with_name::<Ent>("Entity")
        .register_fn("==", |a: Ent, b: Ent| a == b)
        .register_fn("!=", |a: Ent, b: Ent| a != b)
        .register_fn("to_string", |e: &mut Ent| format!("entity {}", e.0.index()))
        .register_fn("to_debug", |e: &mut Ent| format!("entity {}", e.0.index()))
        .register_get("alive", |e: &mut Ent| with(|w, _| alive(w, e.0)).unwrap_or(false))
        .register_get_set(
            "name",
            |e: &mut Ent| with(|w, _| w.get::<Name>(e.0).map(|n| n.as_str().to_string())).flatten().unwrap_or_default(),
            |e: &mut Ent, n: String| {
                with(|w, _| {
                    if let Ok(mut ent) = w.get_entity_mut(e.0) {
                        ent.insert(Name::new(n));
                    }
                });
            },
        )
        // Where it is (in its parent's space), and in the world.
        .register_get_set(
            "position",
            |e: &mut Ent| transform(*e, |t| t.translation).unwrap_or_default(),
            |e: &mut Ent, v: Vec3| {
                transform(*e, |t| t.translation = v);
            },
        )
        .register_get("world_position", |e: &mut Ent| {
            with(|w, _| world_transform(w, e.0)).flatten().map_or(Vec3::ZERO, |m| m.w_axis.truncate())
        })
        .register_get_set(
            "x",
            |e: &mut Ent| Dynamic::from(transform(*e, |t| t.translation.x as f64).unwrap_or(0.0)),
            |e: &mut Ent, v: Dynamic| {
                transform(*e, |t| t.translation.x = num(&v) as f32);
            },
        )
        .register_get_set(
            "y",
            |e: &mut Ent| Dynamic::from(transform(*e, |t| t.translation.y as f64).unwrap_or(0.0)),
            |e: &mut Ent, v: Dynamic| {
                transform(*e, |t| t.translation.y = num(&v) as f32);
            },
        )
        .register_get_set(
            "z",
            |e: &mut Ent| Dynamic::from(transform(*e, |t| t.translation.z as f64).unwrap_or(0.0)),
            |e: &mut Ent, v: Dynamic| {
                transform(*e, |t| t.translation.z = num(&v) as f32);
            },
        )
        .register_get_set(
            "yaw",
            |e: &mut Ent| Dynamic::from(transform(*e, |t| yaw_of(t.rotation) as f64).unwrap_or(0.0)),
            |e: &mut Ent, deg: Dynamic| {
                transform(*e, |t| t.rotation = Quat::from_rotation_y((num(&deg) as f32).to_radians()));
            },
        )
        .register_get_set(
            "scale",
            |e: &mut Ent| Dynamic::from(transform(*e, |t| t.scale).unwrap_or(Vec3::ONE)),
            |e: &mut Ent, s: Dynamic| {
                let s = s.clone().try_cast::<Vec3>().unwrap_or_else(|| Vec3::splat(num(&s) as f32));
                transform(*e, |t| t.scale = s);
            },
        )
        .register_get("forward", |e: &mut Ent| transform(*e, |t| t.rotation * Vec3::NEG_Z).unwrap_or(Vec3::NEG_Z))
        .register_fn("move_by", |e: Ent, x: Dynamic, y: Dynamic, z: Dynamic| {
            transform(e, |t| t.translation += vec3(&x, &y, &z));
        })
        .register_fn("move_by", |e: Ent, v: Vec3| {
            transform(e, |t| t.translation += v);
        })
        .register_fn("move_toward", |e: Ent, to: Vec3, step: Dynamic| {
            transform(e, |t| {
                let d = to - t.translation;
                let s = num(&step) as f32;
                t.translation = if d.length() <= s { to } else { t.translation + d.normalize() * s };
            });
        })
        .register_fn("turn", |e: Ent, deg: Dynamic| {
            transform(e, |t| t.rotate_local_y((num(&deg) as f32).to_radians()));
        })
        .register_fn("look_at", |e: Ent, at: Vec3| {
            transform(e, |t| {
                let d = Vec3::new(at.x - t.translation.x, 0.0, at.z - t.translation.z);
                if d.length_squared() > 1e-8 {
                    t.rotation = Quat::from_rotation_y((-d.x).atan2(-d.z));
                }
            });
        })
        .register_fn("distance", |a: Ent, b: Ent| {
            with(|w, _| {
                let p = |e: Entity| world_transform(w, e).map_or(Vec3::ZERO, |m| m.w_axis.truncate());
                p(a.0).distance(p(b.0)) as f64
            })
            .unwrap_or(0.0)
        })
        // Any registered component, whole or by a dotted path.
        .register_fn("get", |e: Ent, name: &str| get_component(e, name, ""))
        .register_fn("get", |e: Ent, name: &str, path: &str| get_component(e, name, path))
        .register_fn("set", |e: Ent, name: &str, v: Dynamic| set_component(e, name, "", v))
        .register_fn("set", |e: Ent, name: &str, path: &str, v: Dynamic| set_component(e, name, path, v))
        .register_fn("has", |e: Ent, name: &str| {
            with(|w, l| l.registry.inspect_one(w, e.0, name).is_some()).unwrap_or(false)
        })
        .register_fn("add", |e: Ent, name: &str| -> Result<(), Box<EvalAltResult>> {
            with(|w, l| match l.registry.default_val(name) {
                Some(v) if alive(w, e.0) => l.registry.apply(w, e.0, name, &v).map_err(|e| err(e.0)),
                Some(_) => Ok(()),
                None => Err(err(format!("{name} can't be added from nothing (register it with a default)"))),
            })
            .unwrap_or(Ok(()))
        })
        .register_fn("remove", |e: Ent, name: &str| {
            with(|w, l| l.registry.remove(w, e.0, name));
        })
        // A parameter from the entity's `Script` (set in an editor).
        .register_fn("param", |e: Ent, name: &str| {
            with(|w, _| w.get::<Script>(e.0).and_then(|s| s.params.get(name).map(|p| to_dynamic(&p.to_val()))))
                .flatten()
                .unwrap_or(Dynamic::UNIT)
        })
        .register_get_set(
            "hidden",
            |e: &mut Ent| with(|w, _| w.get::<Hidden>(e.0).is_some()).unwrap_or(false),
            |e: &mut Ent, on: bool| {
                with(|w, _| {
                    if let Ok(mut ent) = w.get_entity_mut(e.0) {
                        if on {
                            ent.insert(Hidden);
                        } else {
                            ent.remove::<Hidden>();
                        }
                    }
                });
            },
        )
        .register_get("parent", |e: &mut Ent| {
            ent_or_unit(with(|w, _| w.get::<ChildOf>(e.0).map(|c| c.parent())).flatten())
        })
        .register_get("children", |e: &mut Ent| -> Array {
            with(|w, _| w.get::<Children>(e.0).map(|c| c.iter().map(|k| Dynamic::from(Ent(k))).collect()))
                .flatten()
                .unwrap_or_default()
        })
        .register_fn("despawn", |e: Ent| {
            with(|w, _| {
                if alive(w, e.0) {
                    w.despawn(e.0);
                }
            });
        })
        // To another entity's `on_event(me, name, value)`.
        .register_fn("send", |e: Ent, name: &str, value: Dynamic| {
            with(|_, l| l.sent.push(Sent { to: e.0, name: name.into(), value }));
        })
        .register_fn("send", |e: Ent, name: &str| {
            with(|_, l| l.sent.push(Sent { to: e.0, name: name.into(), value: Dynamic::UNIT }));
        });

    // ----- the world -----------------------------------------------------------------------
    engine
        .register_fn("find", |name: &str| ent_or_unit(find(name).first().copied()))
        .register_fn("find_all", |name: &str| -> Array {
            find(name).into_iter().map(|e| Dynamic::from(Ent(e))).collect()
        })
        .register_fn("place", |prefab: &str, at: Vec3| -> Result<Dynamic, Box<EvalAltResult>> {
            with(|w, l| {
                let Some(p) = l.prefabs.get(prefab) else {
                    return Err(err(format!("no prefab called {prefab}")));
                };
                let made = p.spawn_at(w, Transform::from_translation(at));
                Ok(ent_or_unit(made.first().copied()))
            })
            .unwrap_or(Ok(Dynamic::UNIT))
        })
        // To the game: a `ScriptEvent` message (play a sound, show a line,
        // set a story variable…).
        .register_fn("emit", |name: &str, value: Dynamic| emit(name, &value))
        .register_fn("emit", |name: &str| emit(name, &Dynamic::UNIT))
        .register_fn("time", || {
            with(|w, _| w.get_resource::<Time>().map(|t| t.elapsed()).unwrap_or(0.0)).unwrap_or(0.0)
        })
        .register_fn("rand", || with(|_, l| l.rng.f32() as f64).unwrap_or(0.0))
        .register_fn("rand", |lo: Dynamic, hi: Dynamic| {
            let (lo, hi) = (num(&lo), num(&hi));
            with(|_, l| lo + (hi - lo) * l.rng.f32() as f64).unwrap_or(lo)
        })
        .register_fn("key_down", |k: &str| input(|i| i.held.contains(k)))
        .register_fn("key_pressed", |k: &str| input(|i| i.pressed.contains(k)));
}

fn input(f: impl FnOnce(&ScriptInput) -> bool) -> bool {
    with(|w, _| w.get_resource::<ScriptInput>().is_some_and(f)).unwrap_or(false)
}

fn emit(name: &str, value: &Dynamic) {
    with(|w, l| {
        let event = ScriptEvent { entity: l.me, name: name.to_string(), value: natural(value) };
        if let Some(mut m) = w.get_resource_mut::<Messages<ScriptEvent>>() {
            m.write(event);
        }
    });
}

/// `me` for a hook.
pub(crate) fn me(e: Entity) -> Dynamic {
    Dynamic::from(Ent(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call that panics, caught further up, leaves nothing lent: a later
    /// binding outside a lend finds no world (instead of a pointer to one
    /// that may be gone).
    #[test]
    fn a_panicking_call_leaves_nothing_lent() {
        let mut world = World::new();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            lend(&mut world, None, Arc::new(SceneRegistry::new()), Arc::default(), Rng::new(1), || {
                panic!("a script binding failed")
            })
        }));
        assert!(caught.is_err());
        assert!(with(|_, _| ()).is_none(), "the world is still lent after the panic");
        // And a normal call lends and gives back as before.
        let (inside, _) =
            lend(&mut world, None, Arc::new(SceneRegistry::new()), Arc::default(), Rng::new(1), || with(|_, _| 7));
        assert_eq!(inside, Some(7));
        assert!(with(|_, _| ()).is_none());
    }
}
