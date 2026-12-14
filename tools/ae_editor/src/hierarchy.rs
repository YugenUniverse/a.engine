//! The hierarchy: the scene's entities as a tree.

use std::collections::HashSet;

use aengine::prelude::*;
use aengine::world::Transform;
use aengine::world::bevy_ecs::name::Name;
use aengine::world::bevy_ecs::prelude::{ChildOf, Entity, With, Without, World};
use aengine::world::prelude::{AsciiSpriteDraw, Hidden, LightSource, MeshDraw, ModelDraw, ParticleSource};

use crate::view::{panel, theme};
use crate::{Editor, Layout, Scene, children};

#[derive(Default)]
pub struct State {
    pub scroll: i32,
    pub collapsed: HashSet<Entity>,
}

/// The rows: each entity, how deep, whether it has children.
pub fn rows(ed: &Editor, world: &mut World) -> Vec<(Entity, usize, bool)> {
    let roots = if ed.show_all {
        let mut q = world.query_filtered::<Entity, (With<Transform>, Without<ChildOf>)>();
        let mut v: Vec<Entity> = q.iter(world).collect();
        v.sort_by_key(|e| e.index());
        v
    } else {
        Editor::roots(world)
    };
    let mut out = Vec::new();
    fn walk(ed: &Editor, w: &World, e: Entity, depth: usize, out: &mut Vec<(Entity, usize, bool)>) {
        let kids = children(w, e);
        out.push((e, depth, !kids.is_empty()));
        if !ed.hierarchy.collapsed.contains(&e) {
            for k in kids {
                walk(ed, w, k, depth + 1, out);
            }
        }
    }
    for r in roots {
        walk(ed, world, r, 0, &mut out);
    }
    out
}

/// What an entity is, at a glance.
pub fn icon(w: &World, e: Entity) -> (char, Rgba) {
    if w.get::<aengine::world::CameraTrack>(e).is_some() {
        ('»', rgb(200, 140, 255))
    } else if w.get::<aengine::world::CameraKey>(e).is_some() {
        ('♦', rgb(200, 140, 255))
    } else if w.get::<aengine::world::prelude::Environment>(e).is_some() {
        ('≋', rgb(150, 170, 230))
    } else if w.get::<aengine::world::TerrainPatch>(e).is_some() {
        ('▲', rgb(140, 190, 110))
    } else if w.get::<LightSource>(e).is_some() {
        ('☼', rgb(255, 220, 120))
    } else if w.get::<ModelDraw>(e).is_some() {
        ('☻', rgb(230, 190, 150))
    } else if w.get::<AsciiSpriteDraw>(e).is_some() {
        ('@', rgb(200, 220, 255))
    } else if w.get::<ParticleSource>(e).is_some() {
        ('∴', rgb(255, 170, 90))
    } else if w.get::<MeshDraw>(e).is_some() {
        ('■', rgb(150, 190, 230))
    } else {
        ('○', rgb(140, 150, 175))
    }
}

pub fn label(w: &World, e: Entity) -> String {
    w.get::<Name>(e).map_or(format!("entity {}", e.index()), |n| n.as_str().to_string())
}

pub fn draw(ed: &Editor, s: &mut Scene, l: &Layout, g: &mut Grid) {
    let t = theme();
    let title = if ed.show_all { "everything (a)" } else { "scene" };
    let r = panel(g, l.hierarchy, title);
    let rows = rows(ed, s.world);
    let list = Rect::new(r.x, r.y, r.w, r.h - 1);
    for (i, &(e, depth, kids)) in rows.iter().enumerate().skip(ed.hierarchy.scroll.max(0) as usize) {
        let y = list.y + i as i32 - ed.hierarchy.scroll;
        if y > list.bottom() {
            break;
        }
        let on = ed.selected == Some(e);
        let hidden = s.world.get::<Hidden>(e).is_some();
        let (fg, bg) = if on { (t.focus_fg, t.focus_bg) } else { (if hidden { t.dim } else { t.fg }, t.bg) };
        g.fill(Rect::new(list.x, y, list.w, 1), Cell::new(' ', fg, bg));
        let x = list.x + depth as i32 * 2;
        if kids {
            let open = !ed.hierarchy.collapsed.contains(&e);
            g.put(pt(x, y), if open { '▾' } else { '▸' }, t.dim, bg);
        }
        let (ic, ic_color) = icon(s.world, e);
        g.put(pt(x + 1, y), ic, if hidden { t.dim } else { ic_color }, bg);
        let room = (list.right() - x - 2).max(0) as usize;
        let name: String = label(s.world, e).chars().take(room).collect();
        g.print(pt(x + 3, y), &name, fg, bg);
    }
    if rows.is_empty() {
        g.print(pt(list.x + 1, list.y), "empty: n adds one", t.dim, t.bg);
    }
    let y = r.bottom();
    let at = g.print(pt(r.x, y), "+", t.value, t.bg);
    let at = g.print(at, " new  ", t.fg, t.bg);
    let at = g.print(at, "⎘", t.value, t.bg);
    let at = g.print(at, " copy  ", t.fg, t.bg);
    let at = g.print(at, "✕", t.value, t.bg);
    g.print(at, " delete", t.fg, t.bg);
}

pub fn click(ed: &mut Editor, s: &mut Scene, l: &Layout, m: Point, pressed: [bool; 3], wheel: i32) {
    let r = l.hierarchy.inset(1);
    let rows = rows(ed, s.world);
    if wheel != 0 {
        ed.hierarchy.scroll = (ed.hierarchy.scroll + wheel * 2).clamp(0, (rows.len() as i32 - (r.h - 1)).max(0));
    }
    if !pressed[0] || !r.contains(m) {
        return;
    }
    if m.y == r.bottom() {
        match m.x - r.x {
            0..=4 => {
                ed.add_entity(s, false);
            }
            7..=12 => ed.duplicate(s),
            15..=22 => ed.delete(s),
            _ => {}
        }
        return;
    }
    let i = (m.y - r.y + ed.hierarchy.scroll) as usize;
    if let Some(&(e, depth, kids)) = rows.get(i) {
        if kids && m.x == r.x + depth as i32 * 2 {
            if !ed.hierarchy.collapsed.remove(&e) {
                ed.hierarchy.collapsed.insert(e);
            }
        } else {
            ed.selected = Some(e);
        }
    }
}
