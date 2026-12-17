//! The editor's look: its layout, panels, status, dialogs.

use aengine::prelude::*;
use aengine::ui::{Theme, UiInput, id};

use crate::{Dialog, EditInput, Editor, Scene, Tool, gizmo, hierarchy, inspector};

/// Where everything goes on a screen of a given size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The toolbar along the top.
    pub top: Rect,
    /// The list of entities, on the left.
    pub hierarchy: Rect,
    /// Under the hierarchy: what can be placed.
    pub palette: Rect,
    /// The selection's components, on the right.
    pub inspector: Rect,
    /// The 3D view between the panels.
    pub view: Rect,
    /// The status line along the bottom.
    pub status: Rect,
}

impl Layout {
    /// The layout of a screen `size` cells big (at least 40×12).
    pub fn new(size: Point) -> Self {
        let (w, h) = (size.x.max(40), size.y.max(12));
        let mut left = (w / 5).clamp(18, 30);
        let mut right = (w * 2 / 7).clamp(26, 46);
        // (Narrow: the panels give way so the view keeps 8 cells, the
        // inspector first.)
        let short = (8 - (w - left - right)).max(0);
        right -= short.min(right - 16);
        left -= (8 - (w - left - right)).max(0);
        Self {
            top: Rect::new(0, 0, w, 1),
            hierarchy: Rect::new(0, 1, left, h - 2 - (h - 2) * 2 / 5),
            palette: Rect::new(0, 1 + (h - 2) - (h - 2) * 2 / 5, left, (h - 2) * 2 / 5),
            inspector: Rect::new(w - right, 1, right, h - 2),
            view: Rect::new(left, 1, w - left - right, h - 2),
            status: Rect::new(0, h - 1, w, 1),
        }
    }
}

pub fn theme() -> Theme {
    Theme::default()
}

/// A framed panel; its inside.
pub fn panel(g: &mut Grid, r: Rect, title: &str) -> Rect {
    let t = theme();
    g.fill(r, Cell::new(' ', t.fg, t.bg));
    g.frame_titled(r, title, t.style, t.border, t.bg);
    r.inset(1)
}

pub fn draw(ed: &Editor, s: &mut Scene, l: &Layout, g: &mut Grid) {
    let t = theme();
    // Top bar.
    g.fill(l.top, Cell::new(' ', t.fg, t.focus_bg));
    let name =
        ed.path.as_ref().and_then(|p| p.file_name()).map_or("untitled".into(), |n| n.to_string_lossy().to_string());
    let at = g.print(pt(1, 0), "ae_editor", t.title, t.focus_bg);
    let dirty = if ed.dirty { " ●" } else { "" };
    let at = g.print(at + pt(2, 0), &format!("{name}{dirty}"), t.fg, t.focus_bg);
    let mut x = at.x + 3;
    for (tool, key, label) in [
        (Tool::Move, 'w', "move"),
        (Tool::Turn, 'e', "turn"),
        (Tool::Scale, 'r', "scale"),
        (Tool::Place, 'p', "place"),
        (Tool::Scatter, 's', "scatter"),
        (Tool::Sculpt, 't', "sculpt"),
        (Tool::Paint, 'g', "paint"),
    ] {
        let on = ed.tool == tool;
        let (fg, bg) = if on { (t.bg, t.value) } else { (t.fg, t.focus_bg) };
        let p = g.print(pt(x, 0), &format!(" {key} {label} "), fg, bg);
        x = p.x + 1;
    }
    if ed.playing() {
        x = g.print(pt(x, 0), " ▶ playing · F5 stops ", t.bg, rgb(120, 220, 120)).x + 1;
    } else if let Some(time) = ed.preview_time() {
        x = g.print(pt(x, 0), &format!(" ▶ track {time:.1} s · v stops "), t.bg, rgb(200, 140, 255)).x + 1;
    }
    let keys = "F5 play · ctrl+s save · ctrl+z undo ";
    let kx = l.top.right() - keys.chars().count() as i32;
    if kx > x + 2 {
        g.print(pt(kx, 0), keys, t.dim, t.focus_bg);
    }
    hierarchy::draw(ed, s, l, g);
    crate::build::draw_palette(ed, l, g);
    inspector::draw(ed, s, l, g);
    crate::play::draw_tracks(ed, s, l, g);
    gizmo::draw(ed, s, l, g);
    crate::build::draw_brush(ed, s, l, g);
    // Status.
    g.fill(l.status, Cell::new(' ', t.dim, t.focus_bg));
    let hint = match ed.message() {
        Some(m) => m.to_string(),
        None => {
            let tool = match ed.tool {
                Tool::Move => "drag an arrow: along it · the centre: over the ground · arrows / pgup pgdn nudge".into(),
                Tool::Turn => "drag a handle: twist round the centre to turn around its axis".into(),
                Tool::Scale => "drag a handle: stretch along it · the centre: all of it".into(),
                _ => crate::build::brush_hint(ed).unwrap_or_default(),
            };
            tool + " · right drag orbit · middle pan · wheel zoom · f look at"
        }
    };
    let color = if ed.message().is_some() { t.value } else { t.dim };
    g.print(pt(1, l.status.y), &hint, color, t.focus_bg);
}

/// The open dialog, over the editor.
pub fn dialog(ed: &mut Editor, s: &mut Scene, input: &EditInput, g: &mut Grid) {
    let Some(mut d) = ed.dialog.take() else { return };
    let mut ui_in = UiInput::from_events(&input.events);
    ui_in.mouse = ui_in.mouse.or(input.mouse);
    let escape = input.keys().any(|(k, _)| k == Key::Escape);
    if !ed.dialog_focused {
        ed.ui.set_focus(id("field"));
        ed.dialog_focused = true;
    }
    let size = g.size();
    let h = match &d {
        Dialog::Add { names, .. } => (names.len() as i32 + 5).min(size.y - 2),
        _ => 6,
    };
    let w = 52.min(size.x - 2);
    let r = Rect::new((size.x - w) / 2, (size.y - h) / 2, w, h);
    let mut done = escape;
    let mut ok = false;
    let mut f = ed.ui.frame(ui_in, g);
    let title = match &d {
        Dialog::Open { .. } => "open a scene",
        Dialog::SaveAs { .. } => "save the scene as",
        Dialog::Rename { .. } => "name",
        Dialog::Add { .. } => "add a component",
    };
    let inner = f.panel(r, title);
    match &mut d {
        Dialog::Open { path } | Dialog::SaveAs { path } | Dialog::Rename { name: path } => {
            f.label(pt(inner.x + 1, inner.y + 1), if title == "name" { "name" } else { "file" });
            let field = Rect::new(inner.x + 7, inner.y + 1, inner.w - 8, 1);
            ok |= f.text_input(field, id("field"), path).submitted;
        }
        Dialog::Add { names, chosen } => {
            let list = Rect::new(inner.x + 1, inner.y, inner.w - 2, inner.h - 1);
            ok |= f.list(list, id("field"), names, chosen).chosen;
        }
    }
    let by = inner.bottom();
    if f.button(Rect::new(inner.x + 1, by, 8, 1), id("ok"), "ok") {
        ok = true;
    }
    if f.button(Rect::new(inner.x + 11, by, 10, 1), id("cancel"), "cancel") {
        done = true;
    }
    f.end();
    if ok {
        done = apply(ed, s, &d);
    }
    if done {
        ed.dialog_focused = false;
    } else {
        ed.dialog = Some(d);
    }
}

fn apply(ed: &mut Editor, s: &mut Scene, d: &Dialog) -> bool {
    match d {
        Dialog::Open { path } => ed.open(s, path.trim().into()),
        Dialog::SaveAs { path } => {
            let p = std::path::PathBuf::from(path.trim());
            let p = if p.extension().is_none() { p.with_extension("ron") } else { p };
            ed.save_to(s, p)
        }
        Dialog::Rename { name } => {
            if let Some(e) = ed.selected {
                ed.rename(s, e, name);
            }
            true
        }
        Dialog::Add { names, chosen } => {
            let (Some(e), Some(name)) = (ed.selected, names.get(*chosen)) else { return true };
            if let Some(v) = s.registry.default_val(name) {
                ed.set_component(s, e, name, &v);
            }
            true
        }
    }
}
