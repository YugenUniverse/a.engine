//! Marks and gizmos over the view, picking, and dragging the gizmo.

use aengine::prelude::*;
use aengine::raster::Projection;
use aengine::raster::glam::{Quat, Vec2, Vec3};
use aengine::world::bevy_ecs::prelude::{ChildOf, Entity, With, World};
use aengine::world::prelude::{Hidden, LightSource, MeshDraw, ModelDraw};
use aengine::world::{Transform, world_transform};

use crate::{Editor, InScene, Layout, Scene, Tool, parent_inverse, world_pos};

const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
pub const AXIS_COLORS: [Rgba; 3] = [Rgba::rgb(240, 80, 70), Rgba::rgb(110, 220, 90), Rgba::rgb(80, 140, 255)];

/// A gizmo being dragged.
#[derive(Clone, Debug)]
pub struct Grab {
    pub e: Entity,
    pub before: Transform,
    /// The axis held (None: the centre).
    axis: Option<usize>,
    start: Point,
    origin: Vec3,
    /// The handle's screen offset from the centre (height units).
    screen_axis: Vec2,
    /// The centre on screen (cells).
    center: Vec2,
    len: f32,
    /// Centre moves: where the ground ray hit at the start, from the origin.
    offset: Vec3,
}

/// A cell's width over its height, in the view.
fn ratio(l: &Layout, aspect: f32) -> f32 {
    aspect * l.view.h as f32 / l.view.w.max(1) as f32
}

/// A world point on screen, in cells (fractional), if in front.
pub fn to_screen(s: &Scene, l: &Layout, p: Vec3) -> Option<Vec2> {
    let n = s.camera.project(p, s.aspect)?;
    let v = l.view;
    Some(Vec2::new(v.x as f32 + (n.x + 1.0) * 0.5 * v.w as f32, v.y as f32 + (1.0 - n.y) * 0.5 * v.h as f32))
}

fn cell(p: Vec2) -> Point {
    pt(p.x.floor() as i32, p.y.floor() as i32)
}

/// A cell's centre as normalized device coordinates.
pub(crate) fn cell_ndc(l: &Layout, m: Point) -> Vec2 {
    let v = l.view;
    Vec2::new(
        (m.x as f32 + 0.5 - v.x as f32) / v.w as f32 * 2.0 - 1.0,
        1.0 - (m.y as f32 + 0.5 - v.y as f32) / v.h as f32 * 2.0,
    )
}

/// How long the gizmo's arms are in the world (about a fifth of the view).
fn handle_len(s: &Scene, origin: Vec3) -> f32 {
    match s.camera.projection {
        Projection::Perspective { fov_y } => (s.camera.position - origin).length() * (fov_y * 0.5).tan() * 0.4,
        Projection::Orthographic { height } => height * 0.2,
    }
}

/// Whether `e` belongs to the scene (its root is marked).
pub fn in_scene(world: &World, mut e: Entity) -> bool {
    loop {
        if world.get::<InScene>(e).is_some() {
            return true;
        }
        match world.get::<ChildOf>(e) {
            Some(c) => e = c.parent(),
            None => return false,
        }
    }
}

/// The entities shown and pickable.
fn candidates(ed: &Editor, world: &mut World) -> Vec<Entity> {
    let mut q = world.query_filtered::<Entity, With<Transform>>();
    let all: Vec<Entity> = q.iter(world).collect();
    all.into_iter().filter(|&e| ed.show_all || in_scene(world, e)).collect()
}

fn line_glyph(d: Vec2) -> char {
    let a = d.y.atan2(d.x).to_degrees().rem_euclid(180.0);
    match a {
        a if !(22.5..157.5).contains(&a) => '─',
        a if (67.5..112.5).contains(&a) => '│',
        a if a < 67.5 => '╲',
        _ => '╱',
    }
}

/// The marks over the view: empties and lights, the selection, its gizmo.
pub fn draw(ed: &Editor, s: &mut Scene, l: &Layout, g: &mut Grid) {
    let r = ratio(l, s.aspect);
    for e in candidates(ed, s.world) {
        if Some(e) == ed.selected || s.world.get::<Hidden>(e).is_some() {
            continue;
        }
        let w = &*s.world;
        let (glyph, color) = if w.get::<aengine::world::CameraKey>(e).is_some() {
            ('♦', rgb(200, 140, 255))
        } else if w.get::<aengine::world::CameraTrack>(e).is_some() {
            continue;
        } else if w.get::<LightSource>(e).is_some() {
            ('☼', rgb(255, 220, 120))
        } else if w.get::<MeshDraw>(e).is_none() && w.get::<ModelDraw>(e).is_none() {
            ('○', rgb(150, 160, 190))
        } else {
            continue;
        };
        if let Some(p) = world_pos(w, e).and_then(|p| to_screen(s, l, p)) {
            let c = cell(p);
            if l.view.contains(c) {
                put_over(g, c, glyph, color);
            }
        }
    }
    let Some(e) = ed.selected else { return };
    let Some(origin) = world_pos(s.world, e) else { return };
    let Some(o) = to_screen(s, l, origin) else { return };
    let len = handle_len(s, origin);
    if ed.tool.has_gizmo() {
        for (i, axis) in AXES.iter().enumerate() {
            let axis = gizmo_axis(s.world, e, ed.tool, *axis);
            let Some(end) = to_screen(s, l, origin + axis * len) else { continue };
            let d = end - o;
            let glyph = line_glyph(Vec2::new(d.x * r, d.y));
            for p in line(cell(o), cell(end)).into_iter().skip(1) {
                if l.view.contains(p) {
                    put_over(g, p, glyph, AXIS_COLORS[i]);
                }
            }
            let c = cell(end);
            if l.view.contains(c) {
                let mark = match ed.tool {
                    Tool::Move => ['x', 'y', 'z'][i],
                    Tool::Turn => '↻',
                    _ => '■',
                };
                g.set(c, Cell::new(mark, Rgba::BLACK, AXIS_COLORS[i]));
            }
        }
    }
    let c = cell(o);
    if l.view.contains(c) {
        g.set(c, Cell::new('◆', Rgba::BLACK, Rgba::WHITE));
        let name = s
            .world
            .get::<aengine::world::bevy_ecs::name::Name>(e)
            .map_or(format!("entity {}", e.index()), |n| n.as_str().to_string());
        let at = c + pt(2, -1);
        if l.view.contains(at) {
            let room = (l.view.right() - at.x).max(0) as usize;
            let name: String = name.chars().take(room).collect();
            g.print(at, &name, Rgba::WHITE, rgb(30, 34, 50));
        }
    }
}

/// A glyph over the picture: its background stays the picture's.
fn put_over(g: &mut Grid, p: Point, glyph: char, color: Rgba) {
    if let Some(c) = g.get_mut(p) {
        c.glyph = glyph;
        c.fg = color;
    }
}

/// The axis a handle drags along: the world's for move and turn, the
/// entity's own for scale.
fn gizmo_axis(world: &World, e: Entity, tool: Tool, axis: Vec3) -> Vec3 {
    if tool == Tool::Scale
        && let Some(m) = world_transform(world, e)
    {
        return m.transform_vector3(axis).normalize_or(axis);
    }
    axis
}

/// A press on the gizmo: what it grabbed.
pub fn grab(ed: &Editor, s: &mut Scene, l: &Layout, m: Point) -> Option<Grab> {
    let e = ed.selected.filter(|_| ed.tool.has_gizmo())?;
    let origin = world_pos(s.world, e)?;
    let o = to_screen(s, l, origin)?;
    let len = handle_len(s, origin);
    let r = ratio(l, s.aspect);
    let near = |p: Vec2| cell(p) == m || ((m.x as f32 + 0.5 - p.x) * r).hypot(m.y as f32 + 0.5 - p.y) < 0.9;
    let before = *s.world.get::<Transform>(e)?;
    let mut grab =
        Grab { e, before, axis: None, start: m, origin, screen_axis: Vec2::ZERO, center: o, len, offset: Vec3::ZERO };
    for (i, a) in AXES.iter().enumerate() {
        let axis = gizmo_axis(s.world, e, ed.tool, *a);
        if let Some(end) = to_screen(s, l, origin + axis * len)
            && near(end)
        {
            let d = end - o;
            grab.axis = Some(i);
            grab.screen_axis = Vec2::new(d.x * r, d.y);
            return Some(grab);
        }
    }
    if near(o) {
        if let Some(hit) = ground_hit(s, l, m, origin.y) {
            grab.offset = origin - hit;
        }
        return Some(grab);
    }
    None
}

/// Where the ray through cell `m` meets the level plane at height `y`.
fn ground_hit(s: &Scene, l: &Layout, m: Point, y: f32) -> Option<Vec3> {
    let ray = s.camera.ray(cell_ndc(l, m), s.aspect);
    let t = ray.hit_plane(Vec3::Y, y)?;
    Some(ray.at(t))
}

/// The gizmo dragged to `m`: the entity follows (undo is kept at release).
pub fn drag(ed: &Editor, s: &mut Scene, l: &Layout, grab: &Grab, m: Point) {
    let r = ratio(l, s.aspect);
    let d = m - grab.start;
    let dv = Vec2::new(d.x as f32 * r, d.y as f32);
    let to_parent = parent_inverse(s.world, grab.e);
    let mut t = grab.before;
    match (grab.axis, ed.tool) {
        (Some(i), tool) => {
            let sa = grab.screen_axis;
            let f = if sa.length_squared() > 1e-4 { dv.dot(sa) / sa.length_squared() } else { 0.0 };
            let axis = gizmo_axis(s.world, grab.e, tool, AXES[i]);
            match tool {
                Tool::Move => t.translation += to_parent.transform_vector3(axis * f * grab.len),
                Tool::Turn => {
                    // Twisted round the centre like a wheel: the angle the
                    // mouse went round it (seen from the axis's tip).
                    let at = |p: Point| {
                        let d = Vec2::new((p.x as f32 + 0.5 - grab.center.x) * r, p.y as f32 + 0.5 - grab.center.y);
                        d.y.atan2(d.x)
                    };
                    let mut turn = at(grab.start) - at(m);
                    turn = (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                    if axis.dot(s.camera.forward()) > 0.0 {
                        turn = -turn;
                    }
                    let a = to_parent.transform_vector3(AXES[i]).normalize_or(AXES[i]);
                    t.rotation = Quat::from_axis_angle(a, turn) * grab.before.rotation;
                }
                Tool::Scale => t.scale[i] = (grab.before.scale[i] * (1.0 + f)).max(1e-3),
                _ => {}
            }
        }
        (None, Tool::Move) => {
            if let Some(hit) = ground_hit(s, l, m, grab.origin.y) {
                let to = hit + grab.offset;
                t.translation += to_parent.transform_vector3(to - grab.origin);
            }
        }
        (None, Tool::Scale) => t.scale = grab.before.scale * (1.0 + (dv.x - dv.y) * 0.05).max(0.01),
        (None, Tool::Turn) => {
            t.rotation = Quat::from_rotation_y(-dv.x * 0.1) * grab.before.rotation;
        }
        _ => {}
    }
    if let Some(mut now) = s.world.get_mut::<Transform>(grab.e) {
        *now = t;
    }
}

/// The entity under the mouse (its origin), nearest the camera if several.
pub fn pick(ed: &Editor, s: &mut Scene, l: &Layout, m: Point) -> Option<Entity> {
    let r = ratio(l, s.aspect);
    let mut best: Option<(f32, f32, Entity)> = None;
    for e in candidates(ed, s.world) {
        if s.world.get::<Hidden>(e).is_some() {
            continue;
        }
        let Some(p) = world_pos(s.world, e) else { continue };
        let Some(n) = s.camera.project(p, s.aspect) else { continue };
        let Some(sp) = to_screen(s, l, p) else { continue };
        let dist = ((m.x as f32 + 0.5 - sp.x) * r).hypot(m.y as f32 + 0.5 - sp.y);
        if dist > 1.5 {
            continue;
        }
        let key = (dist.round(), n.z);
        if best.is_none_or(|b| (key.0, key.1) < (b.0, b.1)) {
            best = Some((key.0, key.1, e));
        }
    }
    best.map(|b| b.2)
}
