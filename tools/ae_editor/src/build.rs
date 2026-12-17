//! Building worlds: the palette, placing and scattering things, and the
//! terrain brushes (sculpt and paint) on [`TerrainPatch`]es.

use std::collections::HashMap;

use aengine::prelude::*;
use aengine::raster::Ray;
use aengine::raster::glam::{Quat, Vec3};
use aengine::world::bevy_ecs::name::Name;
use aengine::world::bevy_ecs::prelude::{Entity, World};
use aengine::world::{Prefab, Terrain, TerrainPatch, Transform, Val};

use crate::view::{panel, theme};
use crate::{Edit, Editor, InScene, Layout, Scene, Tool, children, gizmo, parent_inverse, world_pos};

/// Something the palette offers: placed with a click, or scattered.
pub struct PaletteItem {
    /// The name shown in the palette.
    pub name: String,
    /// What gets placed.
    pub prefab: Prefab,
}

impl PaletteItem {
    /// A palette item: `prefab`, shown as `name`.
    pub fn new(name: impl Into<String>, prefab: Prefab) -> Self {
        Self { name: name.into(), prefab }
    }
}

/// What the sculpt brush does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sculpt {
    /// Raise the ground.
    Raise,
    /// Lower the ground.
    Lower,
    /// Even out bumps.
    Smooth,
    /// Bring the ground to the height where the stroke began.
    Flatten,
}

impl Sculpt {
    /// Every sculpt, in the order the editor cycles them.
    pub const ALL: [Sculpt; 4] = [Sculpt::Raise, Sculpt::Lower, Sculpt::Smooth, Sculpt::Flatten];

    /// Its name in the editor.
    pub fn name(self) -> &'static str {
        match self {
            Sculpt::Raise => "raise",
            Sculpt::Lower => "lower",
            Sculpt::Smooth => "smooth",
            Sculpt::Flatten => "flatten",
        }
    }
}

/// The brushes' settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    /// Metres.
    pub radius: f32,
    /// 0–1: how fast it works.
    pub strength: f32,
    /// What the sculpt brush does.
    pub sculpt: Sculpt,
    /// The ground layer painted (0–3).
    pub layer: usize,
    /// Scattered things keep this far apart (metres).
    pub spacing: f32,
}

impl Default for Brush {
    fn default() -> Self {
        Self { radius: 2.0, strength: 0.5, sculpt: Sculpt::Raise, layer: 1, spacing: 1.2 }
    }
}

/// A brush stroke in progress: what it did so far (one undo step at the end).
pub(crate) struct Stroke {
    edits: Vec<Edit>,
    /// Terrain patches before the stroke.
    patches: HashMap<Entity, Option<Val>>,
    /// Flatten: the height under the stroke's start (per patch, local).
    level: HashMap<Entity, f32>,
    /// Scatter: things owed (fractions carry to the next frame).
    owed: f32,
    erase: bool,
}

#[derive(Default)]
pub(crate) struct PaletteState {
    pub scroll: i32,
}

/// The brush's settings as a line for the status bar.
pub fn brush_hint(ed: &Editor) -> Option<String> {
    let b = &ed.brush;
    let size = format!("radius {:.1} m · strength {:.2} · [ ] size · {{ }} strength", b.radius, b.strength);
    let item = || {
        ed.chosen
            .and_then(|i| ed.palette.get(i))
            .map_or("nothing chosen (the palette, lower left)", |p| p.name.as_str())
    };
    Some(match ed.tool {
        Tool::Sculpt => {
            let kinds: Vec<String> =
                Sculpt::ALL
                    .iter()
                    .enumerate()
                    .map(|(i, k)| {
                        if *k == b.sculpt {
                            format!("[{}]{}", i + 1, k.name())
                        } else {
                            format!("{}{}", i + 1, k.name())
                        }
                    })
                    .collect();
            format!("sculpt {} · {size}", kinds.join(" "))
        }
        Tool::Paint => format!("paint layer {} (1–4) · {size}", b.layer + 1),
        Tool::Place => format!("place {} · click on the ground", item()),
        Tool::Scatter => format!("scatter {} · drag to strew, shift+drag to clear · {size}", item()),
        _ => return None,
    })
}

// ----- the ground under the mouse ----------------------------------------------------------

/// Patches with their world positions.
fn patches(world: &mut World) -> Vec<(Entity, Vec3)> {
    let mut q = world.query::<(Entity, &TerrainPatch)>();
    let es: Vec<Entity> = q.iter(world).map(|(e, _)| e).collect();
    es.into_iter().filter_map(|e| Some((e, world_pos(world, e)?))).collect()
}

/// The patch under world `x`, `z`, and the point in its own space.
fn patch_at(world: &mut World, x: f32, z: f32) -> Option<(Entity, f32, f32)> {
    patches(world).into_iter().find_map(|(e, at)| {
        let p = world.get::<TerrainPatch>(e)?;
        p.covers(x - at.x, z - at.z).then_some((e, x - at.x, z - at.z))
    })
}

/// The ground's height at `x`, `z`: a patch, else the world's [`Terrain`],
/// else 0.
pub fn ground_height(world: &mut World, x: f32, z: f32) -> f32 {
    if let Some((e, lx, lz)) = patch_at(world, x, z) {
        let at = world_pos(world, e).unwrap_or(Vec3::ZERO);
        return at.y + world.get::<TerrainPatch>(e).expect("found").height_at(lx, lz);
    }
    world.get_resource::<Terrain>().map_or(0.0, |t| t.height_at(x, z))
}

/// Where `ray` meets the ground.
pub fn ground_hit(world: &mut World, ray: Ray) -> Option<Vec3> {
    let shaped = !patches(world).is_empty() || world.contains_resource::<Terrain>();
    if !shaped {
        return ray.hit_plane(Vec3::Y, 0.0).map(|t| ray.at(t));
    }
    let above = |world: &mut World, t: f32| {
        let p = ray.at(t);
        p.y - ground_height(world, p.x, p.z)
    };
    let (mut lo, step) = (0.0f32, 0.25f32);
    if above(world, lo) < 0.0 {
        return None;
    }
    while lo < 400.0 {
        let hi = lo + step * (1.0 + lo * 0.02);
        if above(world, hi) <= 0.0 {
            let (mut a, mut b) = (lo, hi);
            for _ in 0..12 {
                let mid = (a + b) / 2.0;
                if above(world, mid) > 0.0 { a = mid } else { b = mid }
            }
            return Some(ray.at(b));
        }
        lo = hi;
    }
    None
}

/// The ground under cell `m` of the view.
pub fn hit_at(s: &mut Scene, l: &Layout, m: Point) -> Option<Vec3> {
    let ray = s.camera.ray(gizmo::cell_ndc(l, m), s.aspect);
    ground_hit(s.world, ray)
}

// ----- placing and scattering --------------------------------------------------------------

/// Places the chosen palette item on the ground at `at` (one undo step).
pub fn place(ed: &mut Editor, s: &mut Scene, at: Vec3) {
    let Some(item) = ed.chosen.and_then(|i| ed.palette.get(i)) else {
        ed.say("choose something to place in the palette (lower left)");
        return;
    };
    let made = item.prefab.spawn_at(s.world, Transform::from_translation(at));
    let edits: Vec<Edit> = made
        .iter()
        .map(|&e| {
            s.world.entity_mut(e).insert(InScene);
            Edit::Spawn { e }
        })
        .collect();
    ed.selected = made.first().copied();
    ed.push(Edit::Group(edits));
}

/// The group scattered things of `name` go under (made if missing).
fn scatter_group(ed: &mut Editor, s: &mut Scene, name: &str, edits: &mut Vec<Edit>) -> Entity {
    let label = format!("scattered {name}");
    if let Some(e) =
        Editor::roots(s.world).into_iter().find(|&e| s.world.get::<Name>(e).is_some_and(|n| n.as_str() == label))
    {
        return e;
    }
    let e = s.world.spawn((Transform::default(), Name::new(label), InScene)).id();
    ed.hierarchy.collapsed.insert(e);
    edits.push(Edit::Spawn { e });
    e
}

/// The scatter groups' members within `radius` of `at` (on the ground plane).
fn scattered_near(world: &mut World, at: Vec3, radius: f32) -> Vec<Entity> {
    let groups: Vec<Entity> = Editor::roots(world)
        .into_iter()
        .filter(|&e| world.get::<Name>(e).is_some_and(|n| n.as_str().starts_with("scattered ")))
        .collect();
    let mut out = Vec::new();
    for g in groups {
        for c in children(world, g) {
            if let Some(p) = world_pos(world, c)
                && (p.x - at.x).hypot(p.z - at.z) <= radius
            {
                out.push(c);
            }
        }
    }
    out
}

pub(crate) fn stroke_start(erase: bool) -> Stroke {
    Stroke { edits: Vec::new(), patches: HashMap::new(), level: HashMap::new(), owed: 0.0, erase }
}

/// A frame of a brush stroke at `at` on the ground.
pub(crate) fn stroke_step(ed: &mut Editor, s: &mut Scene, st: &mut Stroke, at: Vec3, dt: f32) {
    let b = ed.brush;
    match ed.tool {
        Tool::Scatter if st.erase => {
            for e in scattered_near(s.world, at, b.radius) {
                if let Some(d) = ed.invert(s, Edit::Spawn { e }) {
                    st.edits.push(d);
                }
            }
        }
        Tool::Scatter => {
            // (An empty prefab scatters nothing.)
            let Some(i) = ed.chosen.filter(|&i| ed.palette.get(i).is_some_and(|p| !p.prefab.is_empty())) else {
                return;
            };
            st.owed += b.strength * 24.0 * dt;
            let name = ed.palette[i].name.clone();
            while st.owed >= 1.0 {
                st.owed -= 1.0;
                let a = ed.rng.f32() * std::f32::consts::TAU;
                let r = b.radius * ed.rng.f32().sqrt();
                let (x, z) = (at.x + a.cos() * r, at.z + a.sin() * r);
                if !scattered_near(s.world, Vec3::new(x, 0.0, z), b.spacing).is_empty() {
                    continue;
                }
                let y = ground_height(s.world, x, z);
                let group = scatter_group(ed, s, &name, &mut st.edits);
                let made = ed.palette[i].prefab.spawn_under(s.world, group);
                let to_group = parent_inverse(s.world, made[0]);
                let (yaw, k) = (ed.rng.f32() * std::f32::consts::TAU, ed.rng.range_f32(0.8, 1.2));
                for e in made {
                    if let Some(mut t) = s.world.get_mut::<Transform>(e) {
                        t.translation = to_group.transform_point3(Vec3::new(x, y, z)) + t.translation * k;
                        t.rotation = Quat::from_rotation_y(yaw) * t.rotation;
                        t.scale *= k;
                    }
                    st.edits.push(Edit::Spawn { e });
                }
            }
        }
        Tool::Sculpt | Tool::Paint => {
            let Some((e, x, z)) = patch_at(s.world, at.x, at.z) else { return };
            if let std::collections::hash_map::Entry::Vacant(slot) = st.patches.entry(e) {
                slot.insert(s.registry.inspect_one(s.world, e, "TerrainPatch"));
                let h = s.world.get::<TerrainPatch>(e).expect("found").height_at(x, z);
                st.level.insert(e, h);
            }
            let level = st.level[&e];
            let mut p = s.world.get_mut::<TerrainPatch>(e).expect("found");
            let k = b.strength * dt;
            match (ed.tool, b.sculpt) {
                (Tool::Paint, _) => p.paint(x, z, b.radius, b.layer, k * 10.0),
                (_, Sculpt::Raise) => p.raise(x, z, b.radius, k * 2.0),
                (_, Sculpt::Lower) => p.raise(x, z, b.radius, -k * 2.0),
                (_, Sculpt::Smooth) => p.smooth(x, z, b.radius, k * 10.0),
                (_, Sculpt::Flatten) => p.flatten(x, z, b.radius, level, k * 6.0),
            }
        }
        _ => {}
    }
}

/// The stroke's end: what it did, one undo step.
pub(crate) fn stroke_end(ed: &mut Editor, s: &mut Scene, mut st: Stroke) {
    for (e, before) in st.patches {
        if s.registry.inspect_one(s.world, e, "TerrainPatch") != before {
            st.edits.push(Edit::Component { e, name: "TerrainPatch".into(), before });
        }
    }
    if !st.edits.is_empty() {
        ed.push(Edit::Group(st.edits));
    }
}

// ----- drawing -----------------------------------------------------------------------------

/// The brush's ring on the ground under the mouse (or a mark where a click
/// places).
pub fn draw_brush(ed: &Editor, s: &mut Scene, l: &Layout, g: &mut Grid) {
    if !matches!(ed.tool, Tool::Place | Tool::Scatter | Tool::Sculpt | Tool::Paint) {
        return;
    }
    let Some(m) = ed.mouse.filter(|&m| l.view.contains(m)) else { return };
    let Some(at) = hit_at(s, l, m) else { return };
    let color = match ed.tool {
        Tool::Paint => rgb(255, 190, 90),
        Tool::Scatter if ed.mods.contains(Mods::SHIFT) => rgb(255, 110, 100),
        Tool::Scatter | Tool::Place => rgb(140, 230, 140),
        _ => rgb(120, 200, 255),
    };
    let mut ring = vec![(at, '+')];
    if ed.tool != Tool::Place {
        let r = ed.brush.radius;
        for i in 0..64 {
            let a = i as f32 / 64.0 * std::f32::consts::TAU;
            let (x, z) = (at.x + a.cos() * r, at.z + a.sin() * r);
            ring.push((Vec3::new(x, ground_height(s.world, x, z) + 0.02, z), '·'));
        }
    }
    let mut put = |p: Vec3, glyph: char| {
        if let Some(c) = gizmo::to_screen(s, l, p) {
            let c = pt(c.x.floor() as i32, c.y.floor() as i32);
            if l.view.contains(c)
                && let Some(cell) = g.get_mut(c)
            {
                cell.glyph = glyph;
                cell.fg = color;
            }
        }
    };
    for (p, glyph) in ring {
        put(p, glyph);
    }
}

/// The palette panel.
pub fn draw_palette(ed: &Editor, l: &Layout, g: &mut Grid) {
    let t = theme();
    let r = panel(g, l.palette, "palette");
    if ed.palette.is_empty() {
        g.print(pt(r.x + 1, r.y), "nothing to place", t.dim, t.bg);
        return;
    }
    for (i, item) in ed.palette.iter().enumerate().skip(ed.palette_state.scroll.max(0) as usize) {
        let y = r.y + i as i32 - ed.palette_state.scroll;
        if y > r.bottom() {
            break;
        }
        let on = ed.chosen == Some(i);
        let (fg, bg) = if on { (t.focus_fg, t.focus_bg) } else { (t.fg, t.bg) };
        g.fill(Rect::new(r.x, y, r.w, 1), Cell::new(' ', fg, bg));
        g.put(pt(r.x + 1, y), '•', if on { t.value } else { t.dim }, bg);
        let name: String = item.name.chars().take((r.w - 3).max(0) as usize).collect();
        g.print(pt(r.x + 3, y), &name, fg, bg);
    }
}

pub fn click_palette(ed: &mut Editor, l: &Layout, m: Point, pressed: [bool; 3], wheel: i32) {
    let r = l.palette.inset(1);
    if wheel != 0 {
        ed.palette_state.scroll = (ed.palette_state.scroll + wheel).clamp(0, (ed.palette.len() as i32 - r.h).max(0));
    }
    if !pressed[0] || !r.contains(m) {
        return;
    }
    let i = (m.y - r.y + ed.palette_state.scroll) as usize;
    if i < ed.palette.len() {
        ed.chosen = Some(i);
        if !matches!(ed.tool, Tool::Place | Tool::Scatter) {
            ed.tool = Tool::Place;
        }
    }
}
