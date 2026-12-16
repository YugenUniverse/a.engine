//! `ae_paint`: an ASCII art and animation editor, made with the engine.
//!
//! The art is an [`aengine::io::Document`]: layers over frames, saved as `.aeg`
//! (everything), REXPaint `.xp`, ANSI `.ans`, `.txt`, `.png` or `.gif`.
//!
//! [`Editor`] holds the art and everything about editing it; it takes a
//! frame's input ([`PaintInput`]) and draws itself into a grid, so it runs
//! in a window, in a terminal, or in a test with no screen at all.

use std::collections::VecDeque;
use std::path::PathBuf;

use aengine::io::{self, Document};
use aengine::prelude::*;
use aengine::ui::Ui;

pub mod glyphs;
mod layers;
mod view;

pub use view::Layout;

/// What the left button does on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Pencil,
    Line,
    /// Shift: filled.
    Rect,
    /// Box-drawing lines that join what they meet.
    Box,
    Fill,
    Text,
    Pick,
    Select,
}

impl Tool {
    /// The tools, their keys and names.
    pub const ALL: [(Tool, char, &'static str); 8] = [
        (Tool::Pencil, 'p', "pencil"),
        (Tool::Line, 'l', "line"),
        (Tool::Rect, 'r', "rect"),
        (Tool::Box, 'b', "box"),
        (Tool::Fill, 'f', "fill"),
        (Tool::Text, 't', "text"),
        (Tool::Pick, 'i', "pick"),
        (Tool::Select, 's', "select"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|t| t.0 == self).map_or("", |t| t.2)
    }
}

/// What a stroke paints: a glyph in two colours, each part on or off (off:
/// the cell keeps its own, as in REXPaint).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub glyph: char,
    pub fg: Rgba,
    pub bg: Rgba,
    pub flags: CellFlags,
    pub glyph_on: bool,
    pub fg_on: bool,
    pub bg_on: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            glyph: '█',
            fg: rgb(230, 230, 220),
            bg: rgb(0, 0, 0),
            flags: CellFlags::empty(),
            glyph_on: true,
            fg_on: true,
            bg_on: false,
        }
    }
}

impl Brush {
    /// `old` painted over.
    pub fn apply(&self, old: Cell) -> Cell {
        self.apply_glyph(old, self.glyph_on.then_some(self.glyph))
    }

    /// `old` painted over with `glyph` (None: the cell's own).
    pub fn apply_glyph(&self, old: Cell, glyph: Option<char>) -> Cell {
        let mut c = old;
        if let Some(g) = glyph {
            c.glyph = g;
            c.flags = self.flags;
        }
        if self.fg_on || old.fg.a == 0 {
            c.fg = self.fg;
        }
        if self.bg_on {
            c.bg = self.bg;
        }
        // (A transparent cell given only colour stays a blank.)
        if c.glyph == '\0' {
            c.glyph = ' ';
        }
        c
    }
}

/// The 32 colours a new palette starts with: the 16 of VGA text, and 16
/// for drawing things (earth, leaves, water, skin, fire, stone).
pub fn default_palette() -> Vec<Rgba> {
    let mut p = io::ansi::VGA.to_vec();
    p.extend([
        rgb(40, 30, 22),
        rgb(92, 64, 40),
        rgb(150, 110, 70),
        rgb(214, 180, 130),
        rgb(28, 60, 34),
        rgb(60, 120, 50),
        rgb(140, 190, 80),
        rgb(24, 40, 80),
        rgb(50, 110, 170),
        rgb(130, 200, 230),
        rgb(230, 170, 140),
        rgb(150, 40, 30),
        rgb(240, 120, 40),
        rgb(255, 210, 90),
        rgb(70, 70, 80),
        rgb(150, 150, 160),
    ]);
    p
}

/// A frame's input: its events, where the mouse is, the buttons held.
#[derive(Clone, Debug, Default)]
pub struct PaintInput {
    pub events: Vec<Event>,
    pub mouse: Option<Point>,
    /// Left, right, middle.
    pub buttons: [bool; 3],
}

impl PaintInput {
    pub fn from_ctx(ctx: &Ctx) -> Self {
        Self {
            events: ctx.events().to_vec(),
            mouse: ctx.mouse(),
            buttons: [MouseButton::Left, MouseButton::Right, MouseButton::Middle].map(|b| ctx.mouse_down(b)),
        }
    }

    /// Keys pressed (or repeated), with the modifiers held.
    pub fn keys(&self) -> impl Iterator<Item = (Key, Mods)> + '_ {
        self.events.iter().filter_map(|e| match e {
            Event::Key(k) if k.state != KeyState::Released => Some((k.key, k.mods)),
            _ => None,
        })
    }

    /// Wheel steps (down positive).
    pub fn scroll(&self) -> i32 {
        self.events
            .iter()
            .map(|e| match e {
                Event::Mouse(m) if m.kind == MouseKind::ScrollDown => 1,
                Event::Mouse(m) if m.kind == MouseKind::ScrollUp => -1,
                _ => 0,
            })
            .sum()
    }
}

/// Something to undo: one layer of one frame as it was, or all of it.
#[derive(Clone, Debug)]
enum Undo {
    Layer { frame: usize, layer: usize, grid: Grid },
    All { doc: Box<Document>, frame: usize, layer: usize },
}

/// A drag on the canvas, from where it started.
#[derive(Clone, Debug)]
struct Stroke {
    /// 0 left, 1 right.
    button: usize,
    start: Point,
    last: Point,
    /// The layer before it (shapes redraw from it as they're dragged).
    before: Grid,
}

/// A box for a question: a path, a size, a colour.
#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    Open {
        path: String,
    },
    SaveAs {
        path: String,
    },
    /// A blank canvas (`fresh`), or this one resized.
    New {
        w: String,
        h: String,
        fresh: bool,
    },
    Color {
        target: ColorTarget,
        rgb: [f32; 3],
        hex: String,
    },
    /// The current layer's name.
    Rename {
        name: String,
    },
    /// A tag (frames counted from 1 here); `index` None adds one.
    Tag {
        index: Option<usize>,
        name: String,
        from: String,
        to: String,
        playback: aengine::core::Playback,
    },
    /// The current frame's event.
    Event {
        name: String,
    },
}

/// Which colour the colour box edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorTarget {
    Fg,
    Bg,
    Slot(usize),
}

/// The editor: the art, the tools, what's been done.
pub struct Editor {
    pub doc: Document,
    /// Where it's saved (`.aeg`); None until it is.
    pub path: Option<PathBuf>,
    pub layer: usize,
    pub frame: usize,
    pub tool: Tool,
    pub brush: Brush,
    pub box_style: BoxStyle,
    pub palette: Vec<Rgba>,
    /// The glyph page shown and how far it's scrolled.
    pub page: usize,
    pub page_scroll: i32,
    /// The doc cell at the canvas's top left (None: centre it).
    pub view: Option<Point>,
    pub selection: Option<Rect>,
    /// What was copied (a paste floats with the mouse until clicked).
    pub clip: Option<Grid>,
    pub pasting: bool,
    pub dialog: Option<Dialog>,
    /// The frames either side shown faintly.
    pub onion: bool,
    pub playing: bool,
    /// Changed since saved.
    pub dirty: bool,
    pub ui: Ui,
    undo: Vec<Undo>,
    redo: Vec<Undo>,
    stroke: Option<Stroke>,
    /// Text being typed: where its lines start, the caret, the layer before.
    text: Option<(Point, Point, Grid)>,
    held: [bool; 3],
    mods: Mods,
    pan: Option<(Point, Point)>,
    mouse: Option<Point>,
    message: VecDeque<(String, f32)>,
    quit_asked: bool,
    dialog_focused: bool,
    player: Option<(aengine::core::Animation, aengine::core::AnimPlayer)>,
    /// Asked to quit (and it may).
    pub quit: bool,
}

impl Editor {
    /// A blank `w × h` canvas.
    pub fn new(w: i32, h: i32) -> Self {
        Self::with(Document::new(w, h), None)
    }

    /// Opens `doc` (from `path`, if it came from a file).
    pub fn with(doc: Document, path: Option<PathBuf>) -> Self {
        let palette = if doc.palette.is_empty() { default_palette() } else { doc.palette.clone() };
        Self {
            doc,
            path,
            layer: 0,
            frame: 0,
            tool: Tool::Pencil,
            brush: Brush::default(),
            box_style: BoxStyle::Light,
            palette,
            page: 0,
            page_scroll: 0,
            view: None,
            selection: None,
            clip: None,
            pasting: false,
            dialog: None,
            onion: false,
            playing: false,
            dirty: false,
            ui: Ui::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            stroke: None,
            text: None,
            held: [false; 3],
            mods: Mods::empty(),
            pan: None,
            mouse: None,
            message: VecDeque::new(),
            quit_asked: false,
            dialog_focused: false,
            player: None,
            quit: false,
        }
    }

    /// Opens a file (any format `ae_io` reads); only `.aeg` keeps its path
    /// for saving (others are saved anew as `.aeg`).
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, io::IoError> {
        let path = path.into();
        let doc = io::load(&path)?;
        let aeg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("aeg"));
        let mut ed = Self::with(doc, if aeg { Some(path.clone()) } else { Some(path.with_extension("aeg")) });
        ed.say(format!("opened {}", path.display()));
        Ok(ed)
    }

    /// A line in the status bar for a few seconds.
    pub fn say(&mut self, text: impl Into<String>) {
        self.message.push_back((text.into(), 4.0));
        while self.message.len() > 1 {
            self.message.pop_front();
        }
    }

    /// The status message showing.
    pub fn message(&self) -> Option<&str> {
        self.message.back().map(|m| m.0.as_str())
    }

    /// The layer being drawn on, in the frame shown.
    pub fn layer_grid(&self) -> &Grid {
        &self.doc.frames[self.frame].layers[self.layer]
    }

    fn layer_mut(&mut self) -> &mut Grid {
        &mut self.doc.frames[self.frame].layers[self.layer]
    }

    fn locked(&self) -> bool {
        self.doc.layers[self.layer].locked
    }

    // ----- undo ----------------------------------------------------------------------

    /// Keeps the layer as it was, to undo to (if it changed).
    fn keep(&mut self, before: Grid) {
        if before != *self.layer_grid() {
            self.undo.push(Undo::Layer { frame: self.frame, layer: self.layer, grid: before });
            self.redo.clear();
            self.dirty = true;
            if self.undo.len() > 500 {
                self.undo.remove(0);
            }
        }
    }

    /// Ends a drag in progress where it is (one undo step): before the
    /// frame or layer changes under it, or an undo.
    pub(crate) fn end_stroke(&mut self) {
        if let Some(s) = self.stroke.take() {
            self.keep(s.before);
        }
    }

    /// Keeps all of it, before a change to layers, frames or size.
    pub fn keep_all(&mut self) {
        self.end_stroke();
        self.end_text();
        self.undo.push(Undo::All { doc: Box::new(self.doc.clone()), frame: self.frame, layer: self.layer });
        self.redo.clear();
        self.dirty = true;
    }

    fn swap(&mut self, u: Undo) -> Undo {
        match u {
            Undo::Layer { frame, layer, grid } => {
                let frame = frame.min(self.doc.frames.len() - 1);
                let layer = layer.min(self.doc.layers.len() - 1);
                let now = std::mem::replace(&mut self.doc.frames[frame].layers[layer], grid);
                self.frame = frame;
                self.layer = layer;
                Undo::Layer { frame, layer, grid: now }
            }
            Undo::All { doc, frame, layer } => {
                let now = std::mem::replace(&mut self.doc, *doc);
                let back = Undo::All { doc: Box::new(now), frame: self.frame, layer: self.layer };
                self.frame = frame.min(self.doc.frames.len() - 1);
                self.layer = layer.min(self.doc.layers.len() - 1);
                back
            }
        }
    }

    pub fn undo(&mut self) {
        self.end_stroke();
        self.end_text();
        if let Some(u) = self.undo.pop() {
            let r = self.swap(u);
            self.redo.push(r);
            self.dirty = true;
        } else {
            self.say("nothing to undo");
        }
    }

    pub fn redo(&mut self) {
        self.end_stroke();
        if let Some(u) = self.redo.pop() {
            let r = self.swap(u);
            self.undo.push(r);
            self.dirty = true;
        } else {
            self.say("nothing to redo");
        }
    }

    // ----- drawing on the art --------------------------------------------------------

    fn paint(&mut self, p: Point, erase: bool) {
        let brush = self.brush;
        let g = self.layer_mut();
        if let Some(c) = g.get(p).copied() {
            g.set(p, if erase { Cell::TRANSPARENT } else { brush.apply(c) });
        }
    }

    fn paint_line(&mut self, a: Point, b: Point, erase: bool) {
        for p in line(a, b) {
            self.paint(p, erase);
        }
    }

    fn paint_rect(&mut self, r: Rect, filled: bool, erase: bool) {
        for p in r.points() {
            if filled || p.x == r.left() || p.x == r.right() || p.y == r.top() || p.y == r.bottom() {
                self.paint(p, erase);
            }
        }
    }

    /// A box of box-drawing lines joined with the lines already there.
    fn paint_box(&mut self, r: Rect, erase: bool) {
        if erase {
            return self.paint_rect(r, false, true);
        }
        let mut joined = self.layer_grid().clone();
        joined.frame(r, self.box_style, Rgba::WHITE, Rgba::TRANSPARENT);
        let brush = self.brush;
        let g = self.layer_mut();
        for p in r.points() {
            let edge = p.x == r.left() || p.x == r.right() || p.y == r.top() || p.y == r.bottom();
            if edge && let (Some(old), Some(j)) = (g.get(p).copied(), joined.get(p)) {
                g.set(p, brush.apply_glyph(old, Some(j.glyph)));
            }
        }
    }

    /// Fills the cells like `p` joined to it (sides, not corners).
    pub fn flood(&mut self, p: Point, erase: bool) {
        let Some(&target) = self.layer_grid().get(p) else { return };
        let to = if erase { Cell::TRANSPARENT } else { self.brush.apply(target) };
        if to == target {
            return;
        }
        let g = self.layer_mut();
        let mut todo = vec![p];
        while let Some(q) = todo.pop() {
            if g.get(q) != Some(&target) {
                continue;
            }
            g.set(q, to);
            for d in [pt(1, 0), pt(-1, 0), pt(0, 1), pt(0, -1)] {
                todo.push(q + d);
            }
        }
    }

    /// The cell showing at `p` (every visible layer).
    pub fn seen(&self, p: Point) -> Option<Cell> {
        let mut c = Cell::TRANSPARENT;
        for (info, g) in self.doc.layers.iter().zip(&self.doc.frames[self.frame].layers) {
            if info.visible
                && let Some(&k) = g.get(p)
                && k != Cell::TRANSPARENT
            {
                if k.bg.a == 0 {
                    c = Cell { bg: c.bg, ..k };
                } else {
                    c = k;
                }
            }
        }
        self.doc.frames[self.frame].layers[0].in_bounds(p).then_some(c)
    }

    /// The brush takes the cell showing at `p`.
    pub fn pick(&mut self, p: Point) {
        if let Some(c) = self.seen(p) {
            if c == Cell::TRANSPARENT {
                return;
            }
            self.brush.glyph = if c.glyph == '\0' { ' ' } else { c.glyph };
            self.brush.fg = c.fg;
            if c.bg.a > 0 {
                self.brush.bg = c.bg;
            }
            self.brush.flags = c.flags;
        }
    }

    // ----- text ----------------------------------------------------------------------

    fn start_text(&mut self, p: Point) {
        self.end_text();
        let before = self.layer_grid().clone();
        self.text = Some((p, p, before));
    }

    /// Ends the text being typed (one undo for all of it).
    pub fn end_text(&mut self) {
        if let Some((_, _, before)) = self.text.take() {
            self.keep(before);
        }
    }

    /// The caret, while typing.
    pub fn caret(&self) -> Option<Point> {
        self.text.as_ref().map(|t| t.1)
    }

    fn type_char(&mut self, c: char) {
        let Some((start, caret, _)) = self.text.as_ref().map(|t| (t.0, t.1, ())) else { return };
        let brush = self.brush;
        let g = self.layer_mut();
        if let Some(old) = g.get(caret).copied() {
            g.set(caret, brush.apply_glyph(old, Some(c)));
        }
        let next = if caret.x + 1 < g.width() { caret + pt(1, 0) } else { pt(start.x, caret.y + 1) };
        if let Some(t) = &mut self.text {
            t.1 = next;
        }
    }

    // ----- selection -----------------------------------------------------------------

    /// Copies the selection (of the layer) to the clip.
    pub fn copy(&mut self) {
        if let Some(r) = self.selection {
            let mut g = Grid::transparent(r.w, r.h);
            g.blit(self.layer_grid(), pt(-r.x, -r.y), Blend::Replace);
            self.clip = Some(g);
            self.say(format!("copied {}×{}", r.w, r.h));
        }
    }

    /// Clears the selection on the layer.
    pub fn delete(&mut self) {
        if let Some(r) = self.selection
            && !self.locked()
        {
            let before = self.layer_grid().clone();
            self.layer_mut().fill(r, Cell::TRANSPARENT);
            self.keep(before);
        }
    }

    /// Stamps the clip with its top left at `p` (its transparent cells
    /// leave what's under them).
    pub fn paste_at(&mut self, p: Point) {
        if let Some(clip) = self.clip.clone()
            && !self.locked()
        {
            let before = self.layer_grid().clone();
            self.layer_mut().blit(&clip, p, Blend::Over);
            self.keep(before);
            self.selection = Some(Rect::new(p.x, p.y, clip.width(), clip.height()));
        }
    }

    // ----- files ---------------------------------------------------------------------

    /// Saves to `path`: an `.aeg` keeps everything and becomes the file
    /// saved to; other formats are exports.
    pub fn save_to(&mut self, path: PathBuf) -> bool {
        self.end_text();
        self.doc.palette = self.palette.clone();
        match io::save(&self.doc, &path) {
            Ok(()) => {
                let aeg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("aeg"));
                let what = path.display().to_string();
                if aeg {
                    self.path = Some(path);
                    self.dirty = false;
                    self.say(format!("saved {what}"));
                } else {
                    let lost = match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
                        "gif" | "aeg" => "",
                        "xp" if self.doc.frames.len() > 1 => " (frame 1 only)",
                        "xp" => "",
                        _ if self.doc.frames.len() > 1 || self.doc.layers.len() > 1 => " (frame 1, flattened)",
                        _ => "",
                    };
                    self.say(format!("exported {what}{lost}"));
                }
                true
            }
            Err(e) => {
                self.say(format!("can't save {}: {e}", path.display()));
                false
            }
        }
    }

    /// Saves to its file, or asks where.
    pub fn save(&mut self) {
        match self.path.clone() {
            Some(p) => {
                self.save_to(p);
            }
            None => self.dialog = Some(Dialog::SaveAs { path: "art.aeg".into() }),
        }
    }

    /// Changes the canvas size of every layer of every frame (kept at the
    /// top left).
    pub fn resize(&mut self, w: i32, h: i32) {
        self.keep_all();
        self.doc.width = w;
        self.doc.height = h;
        for f in &mut self.doc.frames {
            for g in &mut f.layers {
                g.resize(w, h, Cell::TRANSPARENT);
            }
        }
        self.view = None;
        self.selection = None;
    }

    // ----- a frame -------------------------------------------------------------------

    /// Takes a frame's input and draws the editor into `screen`.
    pub fn frame(&mut self, input: &PaintInput, screen: &mut Grid, dt: f32) {
        for m in &mut self.message {
            m.1 -= dt;
        }
        self.message.retain(|m| m.1 > 0.0);
        for e in &input.events {
            match e {
                Event::Key(k) => self.mods = k.mods,
                Event::Mouse(m) => self.mods = m.mods,
                _ => {}
            }
        }
        self.play(dt);
        let layout = Layout::new(screen.size());
        // The art centred in the canvas until it's moved.
        let canvas = layout.canvas;
        let (w, h) = (self.doc.width, self.doc.height);
        self.view.get_or_insert_with(|| pt(-(canvas.w - w).max(0) / 2, -(canvas.h - h).max(0) / 2));
        if self.dialog.is_some() {
            self.held = input.buttons;
            view::draw(self, &layout, screen);
            view::dialog(self, input, screen);
            return;
        }
        self.keys(input);
        self.mouse_input(input, &layout);
        view::draw(self, &layout, screen);
    }

    fn keys(&mut self, input: &PaintInput) {
        for (key, mods) in input.keys() {
            let ctrl = mods.contains(Mods::CTRL);
            let shift = mods.contains(Mods::SHIFT);
            if key != Key::Char('q') || !ctrl {
                self.quit_asked = false;
            }
            // Typing text takes the plain keys.
            if self.text.is_some() && !ctrl {
                match key {
                    Key::Char(c) => self.type_char(c),
                    Key::Enter => {
                        if let Some(t) = &mut self.text {
                            t.1 = pt(t.0.x, t.1.y + 1);
                        }
                    }
                    Key::Backspace => {
                        if let Some((start, caret, _)) = &mut self.text
                            && caret.x > start.x
                        {
                            caret.x -= 1;
                            let at = *caret;
                            self.layer_mut().set(at, Cell::TRANSPARENT);
                        }
                    }
                    Key::Left | Key::Right | Key::Up | Key::Down => {
                        if let Some(t) = &mut self.text {
                            t.1 += match key {
                                Key::Left => pt(-1, 0),
                                Key::Right => pt(1, 0),
                                Key::Up => pt(0, -1),
                                _ => pt(0, 1),
                            };
                        }
                    }
                    Key::Escape => self.end_text(),
                    _ => {}
                }
                continue;
            }
            match key {
                Key::Char(c) if ctrl => match c.to_ascii_lowercase() {
                    'z' if shift => self.redo(),
                    'z' => self.undo(),
                    'y' => self.redo(),
                    's' if shift => {
                        let path = self.path.as_ref().map_or("art.aeg".into(), |p| p.display().to_string());
                        self.dialog = Some(Dialog::SaveAs { path });
                    }
                    's' => self.save(),
                    'o' => self.dialog = Some(Dialog::Open { path: String::new() }),
                    'n' | 'r' => {
                        let (w, h) = (self.doc.width.to_string(), self.doc.height.to_string());
                        self.dialog = Some(Dialog::New { w, h, fresh: c.eq_ignore_ascii_case(&'n') });
                    }
                    'c' => self.copy(),
                    'x' => {
                        self.copy();
                        self.delete();
                    }
                    'v' => {
                        if self.clip.is_some() {
                            self.pasting = true;
                            self.say("click to stamp · esc: done");
                        }
                    }
                    'a' => {
                        self.tool = Tool::Select;
                        self.selection = Some(Rect::new(0, 0, self.doc.width, self.doc.height));
                    }
                    'q' => {
                        if !self.dirty || self.quit_asked {
                            self.quit = true;
                        } else {
                            self.quit_asked = true;
                            self.say("not saved: ctrl+q again to quit");
                        }
                    }
                    _ => {}
                },
                Key::Char(c) => match c {
                    'x' => std::mem::swap(&mut self.brush.fg, &mut self.brush.bg),
                    ' ' => self.toggle_play(),
                    ',' | '<' => self.go_frame(self.frame as i32 - 1),
                    '.' | '>' => self.go_frame(self.frame as i32 + 1),
                    'n' => self.add_frame(true),
                    'o' => self.onion = !self.onion,
                    'T' => self.edit_tag(),
                    'E' => self.edit_event(),
                    '1' => self.brush.glyph_on = !self.brush.glyph_on,
                    '2' => self.brush.fg_on = !self.brush.fg_on,
                    '3' => self.brush.bg_on = !self.brush.bg_on,
                    '[' | ']' => self.next_glyph(if c == '[' { -1 } else { 1 }),
                    '{' | '}' => {
                        let n = glyphs::PAGES.len();
                        self.page = (self.page + if c == '{' { n - 1 } else { 1 }) % n;
                        self.page_scroll = 0;
                    }
                    c => {
                        if let Some(&(t, _, _)) = Tool::ALL.iter().find(|t| t.1 == c) {
                            if t == Tool::Box && self.tool == Tool::Box {
                                self.box_style = match self.box_style {
                                    BoxStyle::Light => BoxStyle::Rounded,
                                    BoxStyle::Rounded => BoxStyle::Heavy,
                                    BoxStyle::Heavy => BoxStyle::Double,
                                    BoxStyle::Double => BoxStyle::Ascii,
                                    BoxStyle::Ascii => BoxStyle::Light,
                                };
                            }
                            self.set_tool(t);
                        }
                    }
                },
                Key::Escape => {
                    if self.pasting {
                        self.pasting = false;
                    } else {
                        self.selection = None;
                    }
                }
                Key::Delete | Key::Backspace => self.delete(),
                Key::PageUp | Key::PageDown => {
                    self.end_stroke();
                    self.end_text();
                    let by = if key == Key::PageUp { 1 } else { -1 };
                    self.layer = (self.layer as i32 + by).clamp(0, self.doc.layers.len() as i32 - 1) as usize;
                }
                Key::Left | Key::Right | Key::Up | Key::Down => {
                    let n = if shift { 8 } else { 1 };
                    let d = match key {
                        Key::Left => pt(-n, 0),
                        Key::Right => pt(n, 0),
                        Key::Up => pt(0, -n),
                        _ => pt(0, n),
                    };
                    if let Some(v) = &mut self.view {
                        *v += d;
                    }
                }
                _ => {}
            }
        }
    }

    pub fn set_tool(&mut self, t: Tool) {
        if self.tool != t {
            self.end_text();
            self.pasting = false;
        }
        self.tool = t;
    }

    /// The brush to the next glyph on its page (or the page's first).
    fn next_glyph(&mut self, by: i32) {
        let page = glyphs::page(self.page);
        let n = page.len() as i32;
        let i = page.iter().position(|&g| g == self.brush.glyph).map_or(0, |i| (i as i32 + by).rem_euclid(n));
        self.brush.glyph = page[i as usize];
    }

    fn mouse_input(&mut self, input: &PaintInput, layout: &Layout) {
        let was = self.held;
        self.held = input.buttons;
        let pressed = [0, 1, 2].map(|i| input.buttons[i] && !was[i]);
        self.mouse = input.mouse;
        let Some(m) = input.mouse else { return };
        let canvas = layout.canvas;
        let view = self.view.unwrap_or_default();
        // Middle drag pans; the wheel scrolls (shift: sideways).
        if pressed[2] && canvas.contains(m) {
            self.pan = Some((m, view));
        }
        if let Some((from, v0)) = self.pan {
            if input.buttons[2] {
                self.view = Some(v0 - (m - from));
            } else {
                self.pan = None;
            }
        }
        let wheel = input.scroll();
        if wheel != 0 && canvas.contains(m) {
            let d = if self.mods.contains(Mods::SHIFT) { pt(wheel * 4, 0) } else { pt(0, wheel * 2) };
            self.view = Some(self.view.unwrap_or(view) + d);
        }
        if self.stroke.is_none() && view::panels(self, layout, m, pressed, wheel) {
            return;
        }
        let p = m - canvas.pos() + self.view.unwrap_or(view);
        let inside = canvas.contains(m);
        // A stroke goes on until its button is let go (even off the canvas).
        if let Some(s) = self.stroke.as_ref().map(|s| (s.button, s.start, s.last)) {
            let (button, start, last) = s;
            let erase = button == 1;
            if input.buttons[button] {
                if p != last {
                    self.drag(start, last, p, erase);
                    if let Some(s) = &mut self.stroke {
                        s.last = p;
                    }
                }
            } else {
                let s = self.stroke.take().expect("a stroke");
                if self.tool == Tool::Select {
                    let r = Rect::from_corners(s.start, p).intersect(&self.doc.frames[0].layers[0].rect());
                    self.selection = (!r.is_empty()).then_some(r);
                }
                self.keep(s.before);
            }
            return;
        }
        if !inside {
            return;
        }
        let Some(button) = (0..2).find(|&b| pressed[b]) else { return };
        if self.pasting {
            if button == 0 {
                self.paste_at(p);
            } else {
                self.pasting = false;
            }
            return;
        }
        if self.mods.contains(Mods::ALT) || self.tool == Tool::Pick {
            self.pick(p);
            return;
        }
        if self.tool == Tool::Text {
            if self.locked() {
                self.say("the layer is locked");
            } else {
                self.start_text(p);
            }
            return;
        }
        if self.tool != Tool::Select && self.locked() {
            self.say("the layer is locked");
            return;
        }
        if self.playing {
            self.toggle_play();
        }
        let before = self.layer_grid().clone();
        self.stroke = Some(Stroke { button, start: p, last: p, before });
        match self.tool {
            Tool::Fill => self.flood(p, button == 1),
            Tool::Select => self.selection = Some(Rect::new(p.x, p.y, 1, 1)),
            _ => self.drag(p, p, p, button == 1),
        }
    }

    /// The stroke from `start` went from `last` to `p`.
    fn drag(&mut self, start: Point, last: Point, p: Point, erase: bool) {
        let shape = |ed: &mut Self| {
            if let Some(s) = &ed.stroke {
                let b = s.before.clone();
                *ed.layer_mut() = b;
            }
        };
        match self.tool {
            Tool::Pencil => self.paint_line(last, p, erase),
            Tool::Line => {
                shape(self);
                self.paint_line(start, p, erase);
            }
            Tool::Rect => {
                shape(self);
                let filled = self.mods.contains(Mods::SHIFT);
                self.paint_rect(Rect::from_corners(start, p), filled, erase);
            }
            Tool::Box => {
                shape(self);
                self.paint_box(Rect::from_corners(start, p), erase);
            }
            Tool::Select => self.selection = Some(Rect::from_corners(start, p)),
            Tool::Fill | Tool::Text | Tool::Pick => {}
        }
    }

    /// The doc cell under the mouse, if it's over the canvas.
    pub fn hovered(&self, layout: &Layout) -> Option<Point> {
        let m = self.mouse?;
        let v = self.view?;
        layout.canvas.contains(m).then(|| m - layout.canvas.pos() + v)
    }
}

#[cfg(test)]
mod tests;
