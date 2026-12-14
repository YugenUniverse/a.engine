//! What the editor looks like, and clicks on its panels.

use aengine::prelude::*;
use aengine::ui::{Theme, UiInput, id};

use crate::{ColorTarget, Dialog, Editor, Tool, glyphs};

/// Where everything goes on a screen of a given size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub screen: Point,
    pub top: Rect,
    pub tools: Rect,
    pub glyphs: Rect,
    pub colors: Rect,
    /// The canvas's frame, and the canvas inside it.
    pub canvas_frame: Rect,
    pub canvas: Rect,
    /// Layers (on the right) and the frames' timeline (at the bottom).
    pub side: Rect,
    pub timeline: Rect,
    pub status: Rect,
}

/// The left panels' width.
pub const LEFT: i32 = 20;
/// The layers panel's width.
pub const SIDE: i32 = 22;
/// The timeline's height.
pub const TIMELINE: i32 = 4;

impl Layout {
    pub fn new(size: Point) -> Self {
        let (w, h) = (size.x.max(40), size.y.max(16));
        let tools = Rect::new(0, 1, LEFT, 6);
        let colors = Rect::new(0, h - 7, LEFT, 6);
        let glyphs = Rect::new(0, 7, LEFT, colors.y - 7);
        let side = Rect::new(w - SIDE, 1, SIDE, h - 2 - TIMELINE);
        let timeline = Rect::new(LEFT, h - 1 - TIMELINE, w - LEFT, TIMELINE);
        let canvas_frame = Rect::new(LEFT, 1, w - LEFT - SIDE, h - 2 - TIMELINE);
        Self {
            screen: pt(w, h),
            top: Rect::new(0, 0, w, 1),
            tools,
            glyphs,
            colors,
            canvas: canvas_frame.inset(1),
            canvas_frame,
            side,
            timeline,
            status: Rect::new(0, h - 1, w, 1),
        }
    }
}

/// How the editor looks: the UI theme, and a canvas backdrop.
pub fn theme() -> Theme {
    Theme::default()
}

const OUTSIDE: Rgba = Rgba::rgb(14, 14, 18);
const CHECK: [Rgba; 2] = [Rgba::rgb(30, 30, 36), Rgba::rgb(38, 38, 46)];

fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgba::rgb(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

fn hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

/// Text that reads on `bg`.
fn ink_on(bg: Rgba) -> Rgba {
    if bg.r as u32 * 3 + bg.g as u32 * 6 + bg.b as u32 > 1100 { Rgba::BLACK } else { Rgba::WHITE }
}

/// Draws the editor.
pub fn draw(ed: &Editor, l: &Layout, s: &mut Grid) {
    let t = theme();
    s.clear(Cell::new(' ', t.fg, t.bg));
    let panel = |s: &mut Grid, r: Rect, title: &str| {
        s.fill(r, Cell::new(' ', t.fg, t.bg));
        s.frame_titled(r, title, t.style, t.border, t.bg);
    };
    // Top bar.
    s.fill(l.top, Cell::new(' ', t.fg, t.focus_bg));
    let name =
        ed.path.as_ref().and_then(|p| p.file_name()).map_or("untitled".into(), |n| n.to_string_lossy().to_string());
    let dirty = if ed.dirty { " ●" } else { "" };
    let at = s.print(pt(1, 0), "ae_paint", t.title, t.focus_bg);
    s.print(at + pt(2, 0), &format!("{name}{dirty}  {}×{}", ed.doc.width, ed.doc.height), t.fg, t.focus_bg);
    let keys = "ctrl+n new · ctrl+o open · ctrl+s save · ctrl+z undo · ctrl+q quit ";
    let kx = l.top.right() - keys.chars().count() as i32;
    if kx > 40 {
        s.print(pt(kx, 0), keys, t.dim, t.focus_bg);
    }
    // Tools.
    panel(s, l.tools, "tools");
    for (i, &(tool, key, name)) in Tool::ALL.iter().enumerate() {
        let p = pt(l.tools.x + 1 + (i as i32 / 4) * 9, l.tools.y + 1 + i as i32 % 4);
        let on = ed.tool == tool;
        let (fg, bg) = if on { (t.focus_fg, t.focus_bg) } else { (t.fg, t.bg) };
        s.fill(Rect::new(p.x, p.y, 9, 1), Cell::new(' ', fg, bg));
        s.put(p, key, t.value, bg);
        let label = if tool == Tool::Box { format!("box {}", ed.box_style.glyph(0b1010)) } else { name.into() };
        s.print(p + pt(2, 0), &label, fg, bg);
    }
    // Glyphs.
    panel(s, l.glyphs, "glyphs");
    let gi = l.glyphs.inset(1);
    for (i, &(_, tab)) in glyphs::PAGES.iter().enumerate() {
        let on = i == ed.page;
        let bg = if on { t.focus_bg } else { t.bg };
        let p = pt(gi.x + i as i32 * 2, gi.y);
        s.put(p, tab, if on { t.focus_fg } else { t.dim }, bg);
    }
    s.print(pt(gi.x + 11, gi.y), glyphs::PAGES[ed.page].0, t.dim, t.bg);
    let page = glyphs::page(ed.page);
    let rows = gi.h - 1;
    for (i, &g) in page.iter().enumerate() {
        let (x, y) = (i as i32 % 16, i as i32 / 16 - ed.page_scroll);
        if y < 0 || y >= rows {
            continue;
        }
        let p = pt(gi.x + 1 + x, gi.y + 1 + y);
        if g == ed.brush.glyph {
            s.put(p, g, t.bg, t.value);
        } else {
            s.put(p, g, t.fg, t.bg);
        }
    }
    // Colours.
    panel(s, l.colors, "colours");
    let ci = l.colors.inset(1);
    for (i, &c) in ed.palette.iter().take(32).enumerate() {
        let p = pt(ci.x + 1 + i as i32 % 16, ci.y + i as i32 / 16);
        let mark = if c == ed.brush.fg {
            'f'
        } else if c == ed.brush.bg {
            'b'
        } else {
            ' '
        };
        s.put(p, mark, ink_on(c), c);
    }
    let row = ci.y + 2;
    s.print(pt(ci.x + 1, row), "f", t.dim, t.bg);
    s.print(pt(ci.x + 2, row), "  ", t.fg, ed.brush.fg);
    s.print(pt(ci.x + 5, row), "b", t.dim, t.bg);
    s.print(pt(ci.x + 6, row), "  ", t.fg, ed.brush.bg);
    s.put(pt(ci.x + 9, row), '⇄', t.value, t.bg);
    s.print(pt(ci.x + 11, row), "brush", t.dim, t.bg);
    let preview = ed.brush.apply(Cell::new(' ', t.fg, Rgba::BLACK));
    s.set(pt(ci.x + 17, row), preview);
    let row = ci.y + 3;
    for (i, (on, name)) in
        [(ed.brush.glyph_on, "glyph"), (ed.brush.fg_on, "fg"), (ed.brush.bg_on, "bg")].into_iter().enumerate()
    {
        let x = ci.x + [1, 8, 12][i];
        s.put(pt(x, row), if on { '■' } else { '□' }, if on { t.value } else { t.dim }, t.bg);
        s.print(pt(x + 1, row), name, if on { t.fg } else { t.dim }, t.bg);
    }
    // The canvas.
    let title = format!("frame {}/{} · {}", ed.frame + 1, ed.doc.frames.len(), ed.doc.layers[ed.layer].name);
    panel(s, l.canvas_frame, &title);
    draw_canvas(ed, l, s);
    // Layers and frames.
    draw_layers(ed, l, s, &panel);
    draw_timeline(ed, l, s, &panel);
    // Status.
    s.fill(l.status, Cell::new(' ', t.dim, t.focus_bg));
    let mut x = 1;
    if let Some(p) = ed.hovered(l) {
        let c = ed.seen(p).unwrap_or(Cell::TRANSPARENT);
        let g = if c.glyph == '\0' { ' ' } else { c.glyph };
        let code = aengine::core::cp437::from_char(g).map_or("--".into(), |b| b.to_string());
        let what = if c == Cell::TRANSPARENT || !ed.doc.frames[0].layers[0].in_bounds(p) {
            format!("{},{}", p.x, p.y)
        } else {
            format!("{},{}  {g} {code} U+{:04X}  {} {}", p.x, p.y, g as u32, hex(c.fg), hex(c.bg))
        };
        x = s.print(pt(x, l.status.y), &what, t.fg, t.focus_bg).x + 2;
    }
    let hint = match ed.message() {
        Some(m) => m.to_string(),
        None => match ed.tool {
            _ if ed.pasting => "click: stamp · right / esc: stop".into(),
            Tool::Pencil => "left: draw · right: erase · alt: pick · 1 2 3: glyph fg bg on/off".into(),
            Tool::Line => "drag: a line · right: erase".into(),
            Tool::Rect => "drag: a rect · shift: filled · right: erase".into(),
            Tool::Box => "drag: a box joining lines · b again: style".into(),
            Tool::Fill => "click: fill alike · right: clear alike".into(),
            Tool::Text if ed.caret().is_some() => "type · enter: next line · esc: done".into(),
            Tool::Text => "click, then type".into(),
            Tool::Pick => "click: the brush takes the cell".into(),
            Tool::Select => "drag: select · ctrl+c / x / v · del: clear · ctrl+a: all".into(),
        },
    };
    s.print(pt(x, l.status.y), &hint, if ed.message().is_some() { t.value } else { t.dim }, t.focus_bg);
}

fn draw_canvas(ed: &Editor, l: &Layout, s: &mut Grid) {
    let c = l.canvas;
    let Some(view) = ed.view else { return };
    let doc = Rect::new(0, 0, ed.doc.width, ed.doc.height);
    let mut v = Grid::filled(c.w, c.h, Cell::new(' ', Rgba::WHITE, OUTSIDE));
    for p in v.rect().points() {
        let d = p + view;
        if doc.contains(d) {
            v.set(p, Cell::new(' ', Rgba::WHITE, CHECK[((d.x / 2 + d.y) & 1) as usize]));
        }
    }
    // Onion skin: the frames either side, faint (before red, after green).
    if ed.onion && ed.doc.frames.len() > 1 {
        // (The frame before drawn last: it wins where both have something.)
        for (i, tint) in
            [(Some(ed.frame + 1), Rgba::rgb(90, 200, 120)), (ed.frame.checked_sub(1), Rgba::rgb(220, 90, 90))]
        {
            if let Some(i) = i.filter(|&i| i < ed.doc.frames.len()) {
                let ghost = ed.doc.flatten(i);
                for p in v.rect().points() {
                    if let Some(g) = ghost.get(p + view)
                        && *g != Cell::TRANSPARENT
                        && g.glyph != ' '
                        && let Some(under) = v.get(p).copied()
                    {
                        v.set(p, Cell::new(g.glyph, mix(under.bg, tint, 0.45), under.bg));
                    }
                }
            }
        }
    }
    let flat = ed.doc.flatten(ed.frame);
    v.blit(&flat, pt(-view.x, -view.y), Blend::Over);
    // Selection, paste, the cursor.
    if let Some(r) = ed.selection {
        for p in r.points() {
            if let Some(cell) = v.get_mut(p - view) {
                cell.bg = mix(cell.bg, Rgba::rgb(70, 110, 200), 0.45);
            }
        }
    }
    let hovered = ed.hovered(l);
    if let Some(h) = hovered {
        if ed.pasting
            && let Some(clip) = &ed.clip
        {
            v.blit(clip, h - view, Blend::Over);
            for p in Rect::new(h.x, h.y, clip.width(), clip.height()).points() {
                if let Some(cell) = v.get_mut(p - view) {
                    cell.bg = mix(cell.bg, Rgba::rgb(70, 200, 110), 0.3);
                }
            }
        } else if matches!(ed.tool, Tool::Pencil | Tool::Line | Tool::Rect | Tool::Box | Tool::Fill)
            && let Some(cell) = v.get_mut(h - view)
        {
            let shown = ed.brush.apply(*cell);
            *cell = Cell { bg: mix(shown.bg, Rgba::WHITE, 0.15), ..shown };
        } else if let Some(cell) = v.get_mut(h - view) {
            cell.bg = mix(cell.bg, Rgba::WHITE, 0.25);
        }
    }
    if let Some(caret) = ed.caret()
        && let Some(cell) = v.get_mut(caret - view)
    {
        cell.bg = mix(cell.bg, Rgba::WHITE, 0.6);
        cell.fg = Rgba::BLACK;
    }
    s.blit(&v, c.pos(), Blend::Replace);
}

/// The layers panel: one row each, top layer first.
pub fn draw_layers(ed: &Editor, l: &Layout, s: &mut Grid, panel: &dyn Fn(&mut Grid, Rect, &str)) {
    let t = theme();
    panel(s, l.side, "layers");
    let r = l.side.inset(1);
    for (row, i) in (0..ed.doc.layers.len()).rev().enumerate() {
        let y = r.y + row as i32;
        if y > r.bottom() - 2 {
            break;
        }
        let info = &ed.doc.layers[i];
        let on = i == ed.layer;
        let (fg, bg) = if on { (t.focus_fg, t.focus_bg) } else { (t.fg, t.bg) };
        s.fill(Rect::new(r.x, y, r.w, 1), Cell::new(' ', fg, bg));
        s.put(pt(r.x, y), if info.visible { '◉' } else { '○' }, if info.visible { t.value } else { t.dim }, bg);
        s.put(pt(r.x + 1, y), if info.locked { '⚿' } else { ' ' }, t.value, bg);
        let name: String = info.name.chars().take(r.w as usize - 3).collect();
        s.print(pt(r.x + 3, y), &name, fg, bg);
    }
    let y = r.bottom();
    s.print(pt(r.x, y), "+ ", t.value, t.bg);
    s.print(pt(r.x + 2, y), "new  ", t.fg, t.bg);
    s.print(pt(r.x + 7, y), "▲▼ ", t.value, t.bg);
    s.print(pt(r.x + 10, y), "⎘ ", t.value, t.bg);
    s.print(pt(r.x + 13, y), "✕", t.value, t.bg);
}

/// The timeline: a cell per frame, tags under them, the play button.
pub fn draw_timeline(ed: &Editor, l: &Layout, s: &mut Grid, panel: &dyn Fn(&mut Grid, Rect, &str)) {
    let t = theme();
    let time: f32 = ed.doc.frames.iter().map(|f| f.duration).sum();
    panel(s, l.timeline, &format!("frames · {:.2} s", time));
    let r = l.timeline.inset(1);
    let play = if ed.playing { "■ stop" } else { "▶ play" };
    s.print(pt(r.x, r.y), play, t.value, t.bg);
    let onion = if ed.onion { "◐ onion" } else { "○ onion" };
    s.print(pt(r.x, r.y + 1), onion, if ed.onion { t.value } else { t.dim }, t.bg);
    let x0 = r.x + 9;
    let per = 4;
    let fits = ((r.right() - 14 - x0) / per).max(1) as usize;
    let first = ed.frame.saturating_sub(fits - 1).min(ed.doc.frames.len().saturating_sub(fits));
    for i in first..ed.doc.frames.len().min(first + fits) {
        let x = x0 + (i - first) as i32 * per;
        let on = i == ed.frame;
        let (fg, bg) = if on { (t.focus_fg, t.focus_bg) } else { (t.fg, t.bg) };
        s.print(pt(x, r.y), &format!("{:>3}", i + 1), fg, bg);
        let tag = ed.doc.tags.iter().find(|tg| (tg.from..=tg.to).contains(&i));
        if let Some(tg) = tag {
            let end = if tg.to == i { "┤" } else { "─" };
            s.print(pt(x, r.y + 1), &format!("───{end}"), t.value, t.bg);
        }
        // A tag's name over its frames (as much as fits).
        if let Some(tg) = tag.filter(|tg| tg.from == i || i == first) {
            let room = ((tg.to.min(first + fits - 1) - i + 1) as i32 * per - 1).max(1) as usize;
            let mode = match tg.playback {
                aengine::core::Playback::Loop => '↻',
                aengine::core::Playback::Once => '→',
                aengine::core::Playback::PingPong => '⇄',
            };
            let name: String = format!("{mode}{}", tg.name).chars().take(room).collect();
            s.print(pt(x, r.y + 1), &name, t.title, t.bg);
        }
        if ed.doc.events.iter().any(|e| e.frame == i) {
            s.put(pt(x + 3, r.y), '•', t.value, bg);
        }
    }
    let x = r.right() - 13;
    s.print(pt(x, r.y), "+ ⎘ ✕ ◂ ▸", t.value, t.bg);
    let ms = (ed.doc.frames[ed.frame].duration * 1000.0).round() as i32;
    s.print(pt(x, r.y + 1), &format!("- {ms:>4}ms +"), t.fg, t.bg);
}

/// A click (or wheel) on a panel; true if the mouse is over one.
pub fn panels(ed: &mut Editor, l: &Layout, m: Point, pressed: [bool; 3], wheel: i32) -> bool {
    let click = pressed[0];
    let right = pressed[1];
    if l.tools.contains(m) {
        let r = l.tools.inset(1);
        if click && r.contains(m) {
            let i = ((m.x - r.x) / 9 * 4 + (m.y - r.y)) as usize;
            if let Some(&(t, _, _)) = Tool::ALL.get(i) {
                ed.set_tool(t);
            }
        }
        return true;
    }
    if l.glyphs.contains(m) {
        let gi = l.glyphs.inset(1);
        let rows = (glyphs::page(ed.page).len() as i32 + 15) / 16;
        if wheel != 0 {
            ed.page_scroll = (ed.page_scroll + wheel).clamp(0, (rows - (gi.h - 1)).max(0));
        }
        if (click || right) && m.y == gi.y && m.x < gi.x + glyphs::PAGES.len() as i32 * 2 {
            ed.page = ((m.x - gi.x) / 2) as usize;
            ed.page_scroll = 0;
        } else if (click || right) && m.y > gi.y && (gi.x + 1..gi.x + 17).contains(&m.x) {
            let i = ((m.y - gi.y - 1 + ed.page_scroll) * 16 + m.x - gi.x - 1) as usize;
            if let Some(&g) = glyphs::page(ed.page).get(i) {
                ed.brush.glyph = g;
                ed.brush.glyph_on = true;
            }
        }
        return true;
    }
    if l.colors.contains(m) {
        let ci = l.colors.inset(1);
        let (x, y) = (m.x - ci.x, m.y - ci.y);
        let ctrl = ed.mods.contains(Mods::CTRL);
        if (click || right) && (0..2).contains(&y) && (1..17).contains(&x) {
            let i = (y * 16 + x - 1) as usize;
            if ctrl && click {
                ed.dialog = Some(color_dialog(ColorTarget::Slot(i), ed.palette.get(i).copied().unwrap_or(Rgba::BLACK)));
            } else if let Some(&c) = ed.palette.get(i) {
                if click {
                    ed.brush.fg = c;
                } else {
                    ed.brush.bg = c;
                }
            }
        } else if click && y == 2 {
            match x {
                1..=3 => ed.dialog = Some(color_dialog(ColorTarget::Fg, ed.brush.fg)),
                5..=7 => ed.dialog = Some(color_dialog(ColorTarget::Bg, ed.brush.bg)),
                9 => std::mem::swap(&mut ed.brush.fg, &mut ed.brush.bg),
                _ => {}
            }
        } else if click && y == 3 {
            match x {
                1..=6 => ed.brush.glyph_on = !ed.brush.glyph_on,
                8..=10 => ed.brush.fg_on = !ed.brush.fg_on,
                12..=14 => ed.brush.bg_on = !ed.brush.bg_on,
                _ => {}
            }
        }
        return true;
    }
    if l.side.contains(m) {
        crate::layers::click_layers(ed, l, m, pressed);
        return true;
    }
    if l.timeline.contains(m) {
        crate::layers::click_timeline(ed, l, m, pressed, wheel);
        return true;
    }
    !l.canvas.contains(m)
}

fn color_dialog(target: ColorTarget, c: Rgba) -> Dialog {
    Dialog::Color { target, rgb: [c.r as f32, c.g as f32, c.b as f32], hex: hex(c) }
}

fn parse_hex(s: &str) -> Option<Rgba> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some(Rgba::rgb(b(0)?, b(2)?, b(4)?))
}

/// The open dialog: drawn over the editor, given the keys.
pub fn dialog(ed: &mut Editor, input: &crate::PaintInput, s: &mut Grid) {
    let Some(mut d) = ed.dialog.take() else { return };
    let mut ui_in = UiInput::from_events(&input.events);
    ui_in.mouse = ui_in.mouse.or(input.mouse);
    let escape = input.keys().any(|(k, _)| k == Key::Escape);
    if !ed.dialog_focused {
        ed.ui.set_focus(id("field"));
        ed.dialog_focused = true;
    }
    let size = s.size();
    let (w, h) = (48.min(size.x - 2), if matches!(d, Dialog::Color { .. } | Dialog::Tag { .. }) { 8 } else { 6 });
    let r = Rect::new((size.x - w) / 2, (size.y - h) / 2, w, h);
    let mut done = escape;
    let mut ok = false;
    let mut f = ed.ui.frame(ui_in, s);
    let title = match &d {
        Dialog::Open { .. } => "open",
        Dialog::SaveAs { .. } => "save as (.aeg .xp .ans .txt .png .gif)",
        Dialog::New { fresh: true, .. } => "new canvas",
        Dialog::New { .. } => "canvas size (art stays at the top left)",
        Dialog::Color { .. } => "colour",
        Dialog::Rename { .. } => "layer name",
        Dialog::Tag { .. } => "tag (an empty name removes it)",
        Dialog::Event { .. } => "event on this frame (empty: none)",
    };
    let inner = f.panel(r, title);
    let field = Rect::new(inner.x + 7, inner.y + 1, inner.w - 8, 1);
    match &mut d {
        Dialog::Open { path } | Dialog::SaveAs { path } => {
            f.label(pt(inner.x + 1, inner.y + 1), "file");
            ok |= f.text_input(field, id("field"), path).submitted;
        }
        Dialog::Rename { name } | Dialog::Event { name } => {
            f.label(pt(inner.x + 1, inner.y + 1), "name");
            ok |= f.text_input(field, id("field"), name).submitted;
        }
        Dialog::Tag { name, from, to, playback, .. } => {
            f.label(pt(inner.x + 1, inner.y), "name");
            ok |= f.text_input(Rect::new(field.x, inner.y, field.w, 1), id("field"), name).submitted;
            f.label(pt(inner.x + 1, inner.y + 1), "frames");
            ok |= f.text_input(Rect::new(field.x + 1, inner.y + 1, 5, 1), id("from"), from).submitted;
            f.label(pt(field.x + 7, inner.y + 1), "to");
            ok |= f.text_input(Rect::new(field.x + 10, inner.y + 1, 5, 1), id("to"), to).submitted;
            let mode = match playback {
                aengine::core::Playback::Loop => "loops",
                aengine::core::Playback::Once => "once",
                aengine::core::Playback::PingPong => "ping-pong",
            };
            if f.button(Rect::new(inner.x + 1, inner.y + 2, 20, 1), id("mode"), &format!("plays: {mode}")) {
                *playback = match playback {
                    aengine::core::Playback::Loop => aengine::core::Playback::Once,
                    aengine::core::Playback::Once => aengine::core::Playback::PingPong,
                    aengine::core::Playback::PingPong => aengine::core::Playback::Loop,
                };
            }
        }
        Dialog::New { w, h, .. } => {
            f.label(pt(inner.x + 1, inner.y + 1), "width");
            ok |= f.text_input(Rect::new(field.x, field.y, 8, 1), id("field"), w).submitted;
            f.label(pt(inner.x + 18, inner.y + 1), "height");
            ok |= f.text_input(Rect::new(field.x + 18, field.y, 8, 1), id("h"), h).submitted;
        }
        Dialog::Color { rgb, hex: hx, .. } => {
            for (i, name) in ["red", "green", "blue"].iter().enumerate() {
                let row = Rect::new(inner.x + 1, inner.y + i as i32, inner.w - 2, 1);
                let ids = [id("field"), id("green"), id("blue")];
                if f.slider(row, ids[i], name, &mut rgb[i], 0.0, 255.0, 5.0) {
                    *hx = hex(Rgba::rgb(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8));
                }
            }
            f.label(pt(inner.x + 1, inner.y + 4), "hex");
            let typed = f.text_input(Rect::new(inner.x + 7, inner.y + 4, 9, 1), id("hex"), hx);
            if typed.changed
                && let Some(c) = parse_hex(hx)
            {
                *rgb = [c.r as f32, c.g as f32, c.b as f32];
            }
            ok |= typed.submitted;
            let c = Rgba::rgb(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8);
            f.grid().fill(Rect::new(inner.x + 20, inner.y + 4, 8, 1), Cell::new(' ', c, c));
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
        done = apply_dialog(ed, &d);
    }
    if !done {
        ed.dialog = Some(d);
    } else {
        ed.dialog_focused = false;
    }
}

/// Does what the dialog asked; false if it can't (it stays open).
fn apply_dialog(ed: &mut Editor, d: &Dialog) -> bool {
    match d {
        Dialog::Open { path } => match Editor::open(path.trim()) {
            Ok(mut opened) => {
                std::mem::swap(&mut opened.ui, &mut ed.ui);
                *ed = opened;
                true
            }
            Err(e) => {
                ed.say(format!("can't open {path}: {e}"));
                false
            }
        },
        Dialog::SaveAs { path } => {
            let p = std::path::PathBuf::from(path.trim());
            let p = if p.extension().is_none() { p.with_extension("aeg") } else { p };
            ed.save_to(p)
        }
        Dialog::New { w, h, fresh } => match (w.trim().parse::<i32>(), h.trim().parse::<i32>()) {
            (Ok(w), Ok(h)) if (1..=1000).contains(&w) && (1..=1000).contains(&h) => {
                if *fresh {
                    ed.keep_all();
                    ed.doc = aengine::io::Document::new(w, h);
                    ed.frame = 0;
                    ed.layer = 0;
                    ed.path = None;
                    ed.view = None;
                    ed.selection = None;
                } else {
                    ed.resize(w, h);
                }
                true
            }
            _ => {
                ed.say("a size is 1 to 1000 cells");
                false
            }
        },
        Dialog::Rename { name } => {
            if !name.trim().is_empty() {
                ed.doc.layers[ed.layer].name = name.trim().into();
                ed.dirty = true;
            }
            true
        }
        Dialog::Event { name } => {
            ed.set_event(name);
            true
        }
        Dialog::Tag { index, name, from, to, playback } => {
            match (from.trim().parse::<usize>(), to.trim().parse::<usize>()) {
                (Ok(a), Ok(b)) if a >= 1 && b >= a => {
                    ed.set_tag(*index, name, a - 1, b - 1, *playback);
                    true
                }
                _ => {
                    ed.say("frames: from 1 to the last, from ≤ to");
                    false
                }
            }
        }
        Dialog::Color { target, rgb, .. } => {
            let c = Rgba::rgb(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8);
            match *target {
                ColorTarget::Fg => ed.brush.fg = c,
                ColorTarget::Bg => ed.brush.bg = c,
                ColorTarget::Slot(i) => {
                    if let Some(s) = ed.palette.get_mut(i) {
                        *s = c;
                    }
                    ed.brush.fg = c;
                }
            }
            true
        }
    }
}
