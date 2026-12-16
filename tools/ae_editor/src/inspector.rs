//! The inspector: the selected entity's name, transform and every
//! registered component, as rows of fields to change.

use std::collections::HashSet;

use aengine::prelude::*;
use aengine::world::bevy_ecs::name::Name;
use aengine::world::bevy_ecs::prelude::Entity;
use aengine::world::{Transform, Val};

use crate::view::{panel, theme};
use crate::{Drag, Edit, EditInput, Editor, Layout, Scene, transform_val, val_transform};

/// The name row and the transform's rows go by these component names.
pub const NAME: &str = "#name";
pub const TRANSFORM: &str = "#transform";

/// Where values start on a row, and how wide each number of a vector is.
pub(crate) const VALUE_X: i32 = 14;

/// How wide each of `n` numbers on a row is, in `inner` cells of panel.
fn number_w(inner: i32, n: usize) -> i32 {
    ((inner - VALUE_X) / n.max(1) as i32).clamp(5, 10)
}

#[derive(Default)]
pub struct State {
    pub scroll: i32,
    /// Groups opened or closed against their default (open near the top).
    pub toggled: HashSet<String>,
    /// A value being typed.
    pub edit: Option<Typing>,
}

impl State {
    pub fn typing(&self) -> bool {
        self.edit.is_some()
    }
}

/// A value being typed: which, and the text so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Typing {
    pub comp: String,
    pub path: String,
    pub kind: Kind,
    pub text: String,
}

/// A number being dragged.
#[derive(Clone, Debug)]
pub struct Scrub {
    e: Entity,
    comp: String,
    path: String,
    start_x: i32,
    start: f64,
    step: f64,
    /// The component (or transform) before, for undo.
    before: Before,
    pub moved: bool,
}

#[derive(Clone, Debug)]
enum Before {
    Component(Option<Val>),
    Transform(Transform),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A component's title (removable or not).
    Header {
        removable: bool,
    },
    Group,
    Number,
    /// 2 to 4 numbers on one row.
    Vector(usize),
    Bool,
    Text,
    /// Anything else, typed as RON.
    Other,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub depth: i32,
    pub label: String,
    pub comp: String,
    pub path: String,
    pub kind: Kind,
    pub value: Val,
}

fn join(path: &str, part: &str) -> String {
    if path.is_empty() { part.to_string() } else { format!("{path}.{part}") }
}

/// The rows for the selected entity.
pub fn rows(ed: &Editor, s: &mut Scene, e: Entity) -> Vec<Row> {
    let mut out = Vec::new();
    let name = s.world.get::<Name>(e).map_or(String::new(), |n| n.as_str().to_string());
    out.push(Row {
        depth: 0,
        label: "name".into(),
        comp: NAME.into(),
        path: String::new(),
        kind: Kind::Text,
        value: Val::Str(name),
    });
    let mut comps = Vec::new();
    if let Some(t) = s.world.get::<Transform>(e) {
        comps.push((TRANSFORM.to_string(), transform_val(t)));
    }
    comps.extend(s.registry.inspect(s.world, e));
    for (comp, val) in comps {
        let label = if comp == TRANSFORM { "Transform".to_string() } else { comp.clone() };
        let open = is_open(ed, &comp, "", 0, &Val::Unit);
        out.push(Row {
            depth: 0,
            label,
            comp: comp.clone(),
            path: String::new(),
            kind: Kind::Header { removable: comp != TRANSFORM },
            value: val.clone(),
        });
        if open {
            children(ed, &comp, "", &val, 1, &mut out);
        }
    }
    out
}

/// Whether a group shows its rows: near the top, and not long lists (a
/// terrain's heights), unless toggled.
fn is_open(ed: &Editor, comp: &str, path: &str, depth: i32, v: &Val) -> bool {
    let long = matches!(v, Val::List(items) | Val::Tuple(items) if items.len() > 16)
        || matches!(v, Val::Map(m) if m.len() > 16);
    let default = depth < 3 && !long;
    default != ed.inspector.toggled.contains(&format!("{comp}/{path}"))
}

/// The rows under a value (a struct's fields, a list's items…).
fn children(ed: &Editor, comp: &str, path: &str, v: &Val, depth: i32, out: &mut Vec<Row>) {
    match v {
        Val::Struct(fields) => {
            for (n, f) in fields {
                walk(ed, comp, &join(path, n), n, f, depth, out);
            }
        }
        Val::List(items) | Val::Tuple(items) => {
            for (i, f) in items.iter().enumerate() {
                walk(ed, comp, &join(path, &i.to_string()), &i.to_string(), f, depth, out);
            }
        }
        Val::Map(m) => {
            for (k, f) in m {
                let label = k.label();
                walk(ed, comp, &join(path, &label), &label, f, depth, out);
            }
        }
        Val::Variant(_, inner) => match &**inner {
            // (A variant holding one struct or tuple keeps it in a
            // one-value tuple: its rows show without that step.)
            Val::Tuple(one) if matches!(one.as_slice(), [Val::Struct(_) | Val::Tuple(_)]) => {
                children(ed, comp, &join(path, "0"), &one[0], depth, out)
            }
            Val::Struct(_) | Val::Tuple(_) => children(ed, comp, path, inner, depth, out),
            Val::Unit => {}
            other => walk(ed, comp, path, "value", other, depth, out),
        },
        Val::Option(Some(inner)) => children(ed, comp, path, inner, depth, out),
        _ => {}
    }
}

fn walk(ed: &Editor, comp: &str, path: &str, label: &str, v: &Val, depth: i32, out: &mut Vec<Row>) {
    let row =
        |kind| Row { depth, label: label.to_string(), comp: comp.into(), path: path.into(), kind, value: v.clone() };
    match v {
        Val::Bool(_) => out.push(row(Kind::Bool)),
        Val::Int(_) | Val::Float(_) => out.push(row(Kind::Number)),
        Val::Tuple(items) if (2..=4).contains(&items.len()) && items.iter().all(|i| i.as_f64().is_some()) => {
            out.push(row(Kind::Vector(items.len())))
        }
        Val::Str(_) | Val::Char(_) => out.push(row(Kind::Text)),
        Val::Option(Some(inner)) => walk(ed, comp, path, label, inner, depth, out),
        Val::Variant(_, inner) if **inner == Val::Unit => out.push(row(Kind::Other)),
        Val::Struct(_) | Val::List(_) | Val::Tuple(_) | Val::Map(_) | Val::Variant(..) => {
            let open = is_open(ed, comp, path, depth, v);
            out.push(row(if matches!(v, Val::Variant(..)) { Kind::Other } else { Kind::Group }));
            if open {
                children(ed, comp, path, v, depth + 1, out);
            }
        }
        _ => out.push(row(Kind::Other)),
    }
}

/// A number for showing: short, no trailing zeros.
fn num(x: f64) -> String {
    if x == 0.0 {
        return "0".into(); // not -0
    }
    if x.fract() == 0.0 && x.abs() < 1e9 {
        return format!("{x:.0}");
    }
    let s = format!("{x:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn draw(ed: &Editor, s: &mut Scene, l: &Layout, g: &mut Grid) {
    let t = theme();
    let r = panel(g, l.inspector, "inspector");
    let Some(e) = ed.selected else {
        g.print(pt(r.x + 1, r.y), "nothing selected", t.dim, t.bg);
        g.print(pt(r.x + 1, r.y + 2), "click an entity in the view", t.dim, t.bg);
        g.print(pt(r.x + 1, r.y + 3), "or the list on the left", t.dim, t.bg);
        return;
    };
    let rows = rows(ed, s, e);
    let list = Rect::new(r.x, r.y, r.w, r.h - 1);
    for (i, row) in rows.iter().enumerate().skip(ed.inspector.scroll.max(0) as usize) {
        let y = list.y + i as i32 - ed.inspector.scroll;
        if y > list.bottom() {
            break;
        }
        let x = list.x + row.depth;
        let editing = ed.inspector.edit.as_ref().filter(|ed| ed.comp == row.comp && ed.path == row.path);
        match row.kind {
            Kind::Header { removable } => {
                g.fill(Rect::new(list.x, y, list.w, 1), Cell::new(' ', t.title, t.focus_bg));
                let open = is_open(ed, &row.comp, "", 0, &Val::Unit);
                g.put(pt(x, y), if open { '▾' } else { '▸' }, t.dim, t.focus_bg);
                g.print(pt(x + 2, y), &row.label, t.title, t.focus_bg);
                if removable {
                    g.put(pt(list.right(), y), '✕', t.dim, t.focus_bg);
                }
                continue;
            }
            Kind::Group => {
                let open = is_open(ed, &row.comp, &row.path, row.depth, &row.value);
                g.put(pt(x, y), if open { '▾' } else { '▸' }, t.dim, t.bg);
                g.print(pt(x + 2, y), &row.label, t.fg, t.bg);
                g.print(pt(list.x + VALUE_X, y), &row.value.label(), t.dim, t.bg);
                continue;
            }
            _ => {}
        }
        let label: String = row.label.chars().take((VALUE_X - 1 - row.depth).max(1) as usize).collect();
        g.print(pt(x + 1, y), &label, t.dim, t.bg);
        let vx = list.x + VALUE_X;
        let room = (list.right() - vx + 1).max(0) as usize;
        if let Some(typing) = editing {
            let shown: String =
                typing.text.chars().rev().take(room.saturating_sub(1)).collect::<Vec<_>>().into_iter().rev().collect();
            g.fill(Rect::new(vx, y, room as i32, 1), Cell::new(' ', t.focus_fg, t.focus_bg));
            let end = g.print(pt(vx, y), &shown, t.focus_fg, t.focus_bg);
            g.put(end, '▏', t.value, t.focus_bg);
            continue;
        }
        match row.kind {
            Kind::Number => {
                g.print(pt(vx, y), &num(row.value.as_f64().unwrap_or(0.0)), t.value, t.bg);
            }
            Kind::Vector(n) => {
                let names = if n == 3 && row.comp == TRANSFORM && row.path == "rotation" {
                    ['y', 'p', 'r', ' ']
                } else {
                    ['x', 'y', 'z', 'w']
                };
                for (i, &axis) in names.iter().enumerate().take(n) {
                    let v = row.value.at(&i.to_string()).and_then(Val::as_f64).unwrap_or(0.0);
                    let w = number_w(list.w, n);
                    let at = pt(vx + i as i32 * w, y);
                    g.put(at, axis, crate::gizmo::AXIS_COLORS.get(i).copied().unwrap_or(t.dim), t.bg);
                    let text: String = num(v).chars().take(w as usize - 2).collect();
                    g.print(at + pt(1, 0), &text, t.value, t.bg);
                }
                // Colours: a swatch at the row's end.
                let colorish = ["color", "colour", "ink", "paper", "emissive", "ambient", "background"];
                if n == 3 && colorish.iter().any(|c| row.label.contains(c)) {
                    let c = |i: usize| {
                        let v = row.value.at(&i.to_string()).and_then(Val::as_f64).unwrap_or(0.0);
                        (v.clamp(0.0, 1.0) * 255.0).round() as u8
                    };
                    g.put(pt(list.right(), y), '█', rgb(c(0), c(1), c(2)), t.bg);
                }
            }
            Kind::Bool => {
                let on = row.value == Val::Bool(true);
                g.print(pt(vx, y), if on { "■ on" } else { "□ off" }, if on { t.value } else { t.dim }, t.bg);
            }
            _ => {
                let text = match &row.value {
                    Val::Str(s) => s.clone(),
                    v => v.label(),
                };
                let text: String = text.chars().take(room).collect();
                g.print(pt(vx, y), &text, t.fg, t.bg);
            }
        }
    }
    let y = r.bottom();
    g.print(pt(r.x, y), "+ add component", t.value, t.bg);
}

/// Sets the value at `path` of `comp` on `e`; with `record`, one undo
/// step (a scrub records once, at its end).
fn set(ed: &mut Editor, s: &mut Scene, e: Entity, comp: &str, path: &str, new: Val, record: bool) -> bool {
    if comp == NAME {
        if let Val::Str(n) = new {
            ed.rename(s, e, &n);
        }
        return true;
    }
    if comp == TRANSFORM {
        let Some(&before) = s.world.get::<Transform>(e) else { return false };
        let mut v = transform_val(&before);
        let Some(slot) = v.at_mut(path) else { return false };
        *slot = new;
        let Some(t) = val_transform(&v) else { return false };
        *s.world.get_mut::<Transform>(e).expect("it has one") = t;
        if record {
            ed.transformed(s, e, before);
        }
        return true;
    }
    let Some(mut whole) = s.registry.inspect_one(s.world, e, comp) else { return false };
    let Some(slot) = whole.at_mut(path) else { return false };
    *slot = new;
    if record {
        ed.set_component(s, e, comp, &whole)
    } else {
        match s.registry.apply(s.world, e, comp, &whole) {
            Ok(()) => true,
            Err(err) => {
                ed.say(err.0);
                false
            }
        }
    }
}

/// A row and, for a vector, which of its numbers, at a point.
fn hit(rows: &[Row], l: &Layout, scroll: i32, m: Point) -> Option<(usize, Option<usize>)> {
    let r = l.inspector.inset(1);
    let i = (m.y - r.y + scroll) as usize;
    let row = rows.get(i)?;
    let part = match row.kind {
        Kind::Vector(n) => {
            let k = (m.x - r.x - VALUE_X).div_euclid(number_w(r.w, n));
            (0..n as i32).contains(&k).then_some(k as usize)
        }
        _ => None,
    };
    Some((i, part))
}

pub fn click(ed: &mut Editor, s: &mut Scene, l: &Layout, m: Point, pressed: [bool; 3], wheel: i32) {
    let r = l.inspector.inset(1);
    let Some(e) = ed.selected else { return };
    let rows = rows(ed, s, e);
    if wheel != 0 {
        ed.inspector.scroll = (ed.inspector.scroll + wheel * 2).clamp(0, (rows.len() as i32 - (r.h - 1)).max(0));
    }
    if !pressed[0] || !r.contains(m) {
        return;
    }
    if m.y == r.bottom() {
        ed.open_add(s);
        return;
    }
    // A click elsewhere ends typing (what was typed is kept).
    commit(ed, s);
    let Some((i, part)) = hit(&rows, l, ed.inspector.scroll, m) else { return };
    let row = rows[i].clone();
    let in_value = m.x >= r.x + VALUE_X;
    match row.kind {
        Kind::Header { removable } => {
            if removable && m.x == r.right() {
                ed.remove_component(s, e, &row.comp);
            } else {
                toggle(ed, &row.comp, "");
            }
        }
        // A group's summary clicked: the whole of it typed as RON (fields
        // at their defaults aren't shown, but can be typed here).
        Kind::Group if in_value => {
            let text = row.value.to_ron();
            ed.inspector.edit = Some(Typing { comp: row.comp, path: row.path, kind: Kind::Other, text });
        }
        Kind::Group => toggle(ed, &row.comp, &row.path),
        Kind::Bool => {
            let on = row.value == Val::Bool(true);
            set(ed, s, e, &row.comp, &row.path, Val::Bool(!on), true);
        }
        Kind::Number | Kind::Vector(_) if in_value => {
            let path = match part {
                Some(k) => join(&row.path, &k.to_string()),
                None if matches!(row.kind, Kind::Vector(_)) => return,
                None => row.path.clone(),
            };
            let v = row.value.at(&part.map_or(String::new(), |k| k.to_string())).cloned().unwrap_or(row.value.clone());
            let start = v.as_f64().unwrap_or(0.0);
            let step = match v {
                Val::Int(_) => 1.0,
                _ if row.comp == TRANSFORM && row.path == "rotation" => 5.0,
                _ => 0.05,
            };
            let before = if row.comp == TRANSFORM {
                Before::Transform(*s.world.get::<Transform>(e).expect("shown"))
            } else {
                Before::Component(s.registry.inspect_one(s.world, e, &row.comp))
            };
            ed.drag = Some(Drag::Scrub(Scrub {
                e,
                comp: row.comp.clone(),
                path,
                start_x: m.x,
                start,
                step,
                before,
                moved: false,
            }));
        }
        Kind::Text | Kind::Other if in_value || row.comp == NAME => {
            let text = match &row.value {
                Val::Str(s) => s.clone(),
                v => v.to_ron(),
            };
            ed.inspector.edit = Some(Typing { comp: row.comp, path: row.path, kind: row.kind, text });
        }
        _ => {}
    }
}

fn toggle(ed: &mut Editor, comp: &str, path: &str) {
    let key = format!("{comp}/{path}");
    if !ed.inspector.toggled.remove(&key) {
        ed.inspector.toggled.insert(key);
    }
}

/// A number dragged sideways: a step a cell (shift: a tenth, ctrl: ten).
/// Whether it moved.
pub fn scrub(ed: &mut Editor, s: &mut Scene, sc: &Scrub, m: Point) -> bool {
    let dx = m.x - sc.start_x;
    if dx == 0 {
        return false;
    }
    let k = if ed.mods.contains(Mods::SHIFT) {
        0.1
    } else if ed.mods.contains(Mods::CTRL) {
        10.0
    } else {
        1.0
    };
    let x = sc.start + dx as f64 * sc.step * k;
    let mut v = current(s, sc).unwrap_or(Val::Float(0.0));
    v.set_number(x);
    set(ed, s, sc.e, &sc.comp, &sc.path, v, false);
    true
}

fn current(s: &mut Scene, sc: &Scrub) -> Option<Val> {
    if sc.comp == TRANSFORM {
        let t = s.world.get::<Transform>(sc.e)?;
        return transform_val(t).at(&sc.path).cloned();
    }
    s.registry.inspect_one(s.world, sc.e, &sc.comp)?.at(&sc.path).cloned()
}

/// The drag let go: one undo step; a click without moving types instead.
pub fn scrub_done(ed: &mut Editor, s: &mut Scene, sc: Scrub, m: Point) {
    if m.x == sc.start_x && !sc.moved {
        let kind = Kind::Number;
        let text = num(sc.start);
        ed.inspector.edit = Some(Typing { comp: sc.comp, path: sc.path, kind, text });
        return;
    }
    match sc.before {
        Before::Transform(t) => ed.transformed(s, sc.e, t),
        Before::Component(before) => {
            if s.registry.inspect_one(s.world, sc.e, &sc.comp) != before {
                ed.push(Edit::Component { e: sc.e, name: sc.comp, before });
            }
        }
    }
}

/// Keys while typing a value.
pub fn typed(ed: &mut Editor, s: &mut Scene, input: &EditInput) {
    for (key, mods) in input.keys() {
        let Some(t) = &mut ed.inspector.edit else { return };
        match key {
            Key::Char(c) if !mods.contains(Mods::CTRL) => t.text.push(c),
            Key::Backspace => {
                t.text.pop();
            }
            Key::Enter => commit(ed, s),
            Key::Escape => ed.inspector.edit = None,
            _ => {}
        }
    }
}

/// Writes what was typed.
pub fn commit(ed: &mut Editor, s: &mut Scene) {
    let Some(t) = ed.inspector.edit.take() else { return };
    let Some(e) = ed.selected else { return };
    let new = match t.kind {
        Kind::Number => {
            // (Rust reads `inf` and `NaN` as floats: not numbers here.)
            let Some(x) = t.text.trim().parse::<f64>().ok().filter(|x| x.is_finite()) else {
                ed.say(format!("not a number: {}", t.text));
                return;
            };
            let sc_val = if t.comp == TRANSFORM {
                s.world.get::<Transform>(e).and_then(|tr| transform_val(tr).at(&t.path).cloned())
            } else {
                s.registry.inspect_one(s.world, e, &t.comp).and_then(|v| v.at(&t.path).cloned())
            };
            let mut v = sc_val.unwrap_or(Val::Float(0.0));
            v.set_number(x);
            v
        }
        Kind::Text => {
            let old = if t.comp == NAME {
                None
            } else {
                s.registry.inspect_one(s.world, e, &t.comp).and_then(|v| v.at(&t.path).cloned())
            };
            match old {
                Some(Val::Char(_)) => match t.text.chars().next() {
                    Some(c) => Val::Char(c),
                    None => return,
                },
                _ => Val::Str(t.text),
            }
        }
        _ => Val::Raw(t.text),
    };
    set(ed, s, e, &t.comp, &t.path, new, true);
}
