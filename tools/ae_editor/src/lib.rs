//! `ae_editor`: a world editor made with the engine.
//!
//! A game embeds an [`Editor`] and hands it, each frame, its world, its
//! [`SceneRegistry`] (the components it saves, and names for its meshes
//! and glyph sets) and its camera ([`Scene`]). The editor draws its
//! panels into the grid around the 3D view ([`Editor::viewport`] says
//! where the game should draw it) and its marks and gizmos over it:
//!
//! - a hierarchy of the scene's entities (pick, add, copy, delete, hide);
//! - an inspector showing every registered component as fields to change
//!   (numbers dragged or typed, switches clicked, anything else typed as
//!   RON), adding and removing components;
//! - picking in the view, and gizmos to move, turn and scale;
//! - undo and redo of all of it; the scene saved as a prefab file.
//!
//! The entities it saves are those marked [`InScene`] (what it loaded or
//! made), so a running game's own entities can stand around them.

#![warn(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;

use aengine::prelude::*;
use aengine::raster::glam::{EulerRot, Quat, Vec3};
use aengine::raster::{Camera3D, Orbit};
use aengine::ui::Ui;
use aengine::world::bevy_ecs;
use aengine::world::bevy_ecs::name::Name;
use aengine::world::bevy_ecs::prelude::{ChildOf, Children, Component, Entity, With, Without, World};
use aengine::world::{Prefab, SceneRegistry, Transform, Val, world_transform};

mod build;
mod gizmo;
mod hierarchy;
mod inspector;
mod play;
mod view;

pub mod parts;
pub use build::{Brush, PaletteItem, Sculpt, ground_height, ground_hit};
pub use view::Layout;

/// Marks the entities that belong to the scene being edited (saved with
/// it). The editor adds it to what it loads and makes.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InScene;

/// What the editor edits this frame: the game's world, the components it
/// can save, and the camera looking at it.
pub struct Scene<'a> {
    /// The game's world.
    pub world: &'a mut World,
    /// The components the editor can show, edit and save.
    pub registry: &'a SceneRegistry,
    /// The camera of the 3D view.
    pub camera: &'a mut Camera3D,
    /// The 3D view's width over its height, in pixels.
    pub aspect: f32,
}

/// A frame's input: its events, where the mouse is, the buttons held.
#[derive(Clone, Debug, Default)]
pub struct EditInput {
    /// This frame's events.
    pub events: Vec<Event>,
    /// The cell under the mouse, if it is over the screen.
    pub mouse: Option<Point>,
    /// Left, right, middle.
    pub buttons: [bool; 3],
}

impl EditInput {
    /// This frame's input from the app's `Ctx`.
    pub fn from_ctx(ctx: &Ctx) -> Self {
        Self {
            events: ctx.events().to_vec(),
            mouse: ctx.mouse(),
            buttons: [MouseButton::Left, MouseButton::Right, MouseButton::Middle].map(|b| ctx.mouse_down(b)),
        }
    }

    /// The keys pressed (or repeating) this frame, with their modifiers.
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

/// What a click or drag in the view does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    /// The gizmo moves the selection.
    Move,
    /// The gizmo turns the selection.
    Turn,
    /// The gizmo scales the selection.
    Scale,
    /// A click puts the palette's chosen thing on the ground.
    Place,
    /// A drag strews it about (shift: clears).
    Scatter,
    /// A drag shapes a terrain patch.
    Sculpt,
    /// A drag paints a terrain patch's ground layers.
    Paint,
}

impl Tool {
    /// Move, turn and scale work with the gizmo; the rest are brushes.
    pub fn has_gizmo(self) -> bool {
        matches!(self, Tool::Move | Tool::Turn | Tool::Scale)
    }
}

/// An edit, kept to undo: what was there before.
enum Edit {
    Transform {
        e: Entity,
        before: Transform,
    },
    Component {
        e: Entity,
        name: String,
        before: Option<Val>,
    },
    Name {
        e: Entity,
        before: Option<String>,
    },
    /// Made (undo removes it).
    Spawn {
        e: Entity,
    },
    /// Removed (undo puts it back, under its parent).
    Despawn {
        prefab: Prefab,
        parent: Option<Entity>,
        was: Entity,
        root: bool,
    },
    /// Several, undone together (a brush stroke).
    Group(Vec<Edit>),
}

/// A question in a box.
#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    /// Open a scene file.
    Open {
        /// The path typed so far.
        path: String,
    },
    /// Save the scene under a new path.
    SaveAs {
        /// The path typed so far.
        path: String,
    },
    /// Rename the selection.
    Rename {
        /// The name typed so far.
        name: String,
    },
    /// Add a component: the names offered and the one chosen.
    Add {
        /// The component names offered.
        names: Vec<String>,
        /// The one highlighted.
        chosen: usize,
    },
}

/// A drag in progress.
enum Drag {
    Orbit { last: Point },
    Pan { last: Point },
    Gizmo(gizmo::Grab),
    Scrub(inspector::Scrub),
    Stroke(build::Stroke),
}

/// The editor: what's selected, how it's being edited, what's been done.
pub struct Editor {
    /// The entity being edited.
    pub selected: Option<Entity>,
    /// What a click or drag in the view does.
    pub tool: Tool,
    /// The camera's orbit; the editor places the camera by it when
    /// `drive_camera` is on.
    pub orbit: Orbit,
    /// The editor moves the camera (orbit, pan, zoom); off while a game drives it.
    pub drive_camera: bool,
    /// The scene file.
    pub path: Option<PathBuf>,
    /// Changed since saved.
    pub dirty: bool,
    /// The hierarchy lists every entity, not only the scene's.
    pub show_all: bool,
    /// The question asked in a box, if one is open.
    pub dialog: Option<Dialog>,
    /// The panels' widgets (focus, their state).
    pub ui: Ui,
    /// What can be placed and scattered, and which is chosen.
    pub palette: Vec<PaletteItem>,
    /// The palette item placed or scattered.
    pub chosen: Option<usize>,
    /// The terrain and scatter brushes' settings.
    pub brush: Brush,
    rng: Rng,
    dt: f32,
    play: Option<play::Snapshot>,
    /// A camera track playing in the view, and where on it.
    preview: Option<(Entity, f32)>,
    /// The scene file and its time when last read or written.
    watched: Option<(PathBuf, Option<std::time::SystemTime>)>,
    watch_timer: f32,
    palette_state: build::PaletteState,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// Entities put back by undo get new ids: old → new.
    remap: HashMap<Entity, Entity>,
    held: [bool; 3],
    mods: Mods,
    mouse: Option<Point>,
    drag: Option<Drag>,
    inspector: inspector::State,
    hierarchy: hierarchy::State,
    message: Option<(String, f32)>,
    dialog_focused: bool,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}

impl Editor {
    /// An editor with nothing selected and nothing to undo.
    pub fn new() -> Self {
        Self {
            selected: None,
            tool: Tool::Move,
            orbit: Orbit { distance: 8.0, pitch: -0.5, yaw: 0.6, ..Orbit::default() },
            drive_camera: true,
            path: None,
            dirty: false,
            show_all: false,
            dialog: None,
            ui: Ui::default(),
            palette: Vec::new(),
            chosen: None,
            brush: Brush::default(),
            rng: Rng::new(0xed17),
            dt: 1.0 / 60.0,
            play: None,
            preview: None,
            watched: None,
            watch_timer: 0.0,
            palette_state: build::PaletteState::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            remap: HashMap::new(),
            held: [false; 3],
            mods: Mods::empty(),
            mouse: None,
            drag: None,
            inspector: inspector::State::default(),
            hierarchy: hierarchy::State::default(),
            message: None,
            dialog_focused: false,
        }
    }

    /// Where the 3D view goes on a screen of `size` cells (between the
    /// panels): render the scene there.
    pub fn viewport(&self, size: Point) -> Rect {
        // (Clipped to the screen: below 40 × 12 the panels run past it.)
        let v = Layout::new(size).view;
        let (x, y) = (v.x.min(size.x.max(0)), v.y.min(size.y.max(0)));
        Rect::new(x, y, v.w.min(size.x - x).max(0), v.h.min(size.y - y).max(0))
    }

    /// A line in the status bar for a few seconds.
    pub fn say(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), 4.0));
    }

    /// The status bar's message, while it shows.
    pub fn message(&self) -> Option<&str> {
        self.message.as_ref().map(|m| m.0.as_str())
    }

    /// The selection, if it's still in the world (the game may have
    /// despawned it since: a script, a level change). A stale one is let go.
    fn selection(&mut self, s: &Scene) -> Option<Entity> {
        let e = self.selected?;
        if s.world.get_entity(e).is_err() {
            self.selected = None;
        }
        self.selected
    }

    /// `e`, or what it became after an undo put it back.
    fn live(&self, mut e: Entity) -> Entity {
        while let Some(&n) = self.remap.get(&e) {
            e = n;
        }
        e
    }

    // ----- edits -----------------------------------------------------------------------

    fn push(&mut self, edit: Edit) {
        self.undo.push(edit);
        self.redo.clear();
        self.dirty = true;
        if self.undo.len() > 1000 {
            self.undo.remove(0);
        }
    }

    /// Does `edit`'s undo; returns the edit that redoes it.
    fn invert(&mut self, s: &mut Scene, edit: Edit) -> Option<Edit> {
        match edit {
            Edit::Transform { e, before } => {
                let e = self.live(e);
                let mut t = s.world.get_mut::<Transform>(e)?;
                let now = *t;
                *t = before;
                self.selected = Some(e);
                Some(Edit::Transform { e, before: now })
            }
            Edit::Component { e, name, before } => {
                let e = self.live(e);
                let now = s.registry.inspect_one(s.world, e, &name);
                match &before {
                    Some(v) => {
                        if let Err(err) = s.registry.apply(s.world, e, &name, v) {
                            self.say(err.0);
                        }
                    }
                    None => s.registry.remove(s.world, e, &name),
                }
                self.selected = Some(e);
                Some(Edit::Component { e, name, before: now })
            }
            Edit::Name { e, before } => {
                let e = self.live(e);
                let now = s.world.get::<Name>(e).map(|n| n.as_str().to_string());
                set_name(s.world, e, before);
                self.selected = Some(e);
                Some(Edit::Name { e, before: now })
            }
            Edit::Spawn { e } => {
                let e = self.live(e);
                let parent = s.world.get::<ChildOf>(e).map(|c| c.parent());
                let root = s.world.get::<InScene>(e).is_some();
                let prefab = s.registry.capture(s.world, &[e]);
                s.world.despawn(e);
                if self.selected == Some(e) {
                    self.selected = parent;
                }
                Some(Edit::Despawn { prefab, parent, was: e, root })
            }
            Edit::Group(edits) => {
                let mut back = Vec::new();
                for edit in edits.into_iter().rev() {
                    if let Some(b) = self.invert(s, edit) {
                        back.push(b);
                    }
                }
                Some(Edit::Group(back))
            }
            Edit::Despawn { prefab, parent, was, root } => {
                let parent = parent.map(|p| self.live(p));
                let e = match parent {
                    Some(p) if s.world.get_entity(p).is_ok() => prefab.spawn_under(s.world, p),
                    _ => prefab.spawn(s.world),
                }
                .first()
                .copied()?;
                if root {
                    s.world.entity_mut(e).insert(InScene);
                }
                self.remap.insert(was, e);
                self.selected = Some(e);
                Some(Edit::Spawn { e })
            }
        }
    }

    /// Undo the last edit (says so if there is none).
    pub fn undo(&mut self, s: &mut Scene) {
        match self.undo.pop() {
            Some(edit) => {
                if let Some(r) = self.invert(s, edit) {
                    self.redo.push(r);
                }
                self.dirty = true;
            }
            None => self.say("nothing to undo"),
        }
    }

    /// Redo the last undone edit.
    pub fn redo(&mut self, s: &mut Scene) {
        match self.redo.pop() {
            Some(edit) => {
                if let Some(u) = self.invert(s, edit) {
                    self.undo.push(u);
                }
                self.dirty = true;
            }
            None => self.say("nothing to redo"),
        }
    }

    /// Sets component `name` of the selected entity (one undo step).
    pub fn set_component(&mut self, s: &mut Scene, e: Entity, name: &str, val: &Val) -> bool {
        let before = s.registry.inspect_one(s.world, e, name);
        match s.registry.apply(s.world, e, name, val) {
            Ok(()) => {
                if before.as_ref() != Some(val) {
                    self.push(Edit::Component { e, name: name.into(), before });
                }
                true
            }
            Err(err) => {
                self.say(err.0);
                false
            }
        }
    }

    /// Remove the component `name` from `e`, undoably.
    pub fn remove_component(&mut self, s: &mut Scene, e: Entity, name: &str) {
        let before = s.registry.inspect_one(s.world, e, name);
        if before.is_some() {
            s.registry.remove(s.world, e, name);
            self.push(Edit::Component { e, name: name.into(), before });
        }
    }

    /// Sets `e`'s transform, `before` kept to undo to.
    fn transformed(&mut self, s: &mut Scene, e: Entity, before: Transform) {
        if s.world.get::<Transform>(e).is_some_and(|t| *t != before) {
            self.push(Edit::Transform { e, before });
        }
    }

    /// Set `e`'s transform, undoably.
    pub fn set_transform(&mut self, s: &mut Scene, e: Entity, t: Transform) {
        if let Some(mut now) = s.world.get_mut::<Transform>(e) {
            let before = *now;
            *now = t;
            self.transformed(s, e, before);
        }
    }

    /// Rename `e` (trimmed; empty removes the name), undoably.
    pub fn rename(&mut self, s: &mut Scene, e: Entity, name: &str) {
        let before = s.world.get::<Name>(e).map(|n| n.as_str().to_string());
        let name = name.trim();
        set_name(s.world, e, (!name.is_empty()).then(|| name.to_string()));
        self.push(Edit::Name { e, before });
    }

    /// A new empty entity in the scene: under the selected one (`child`),
    /// or at the orbit's target.
    pub fn add_entity(&mut self, s: &mut Scene, child: bool) -> Entity {
        let parent = self.selection(s).filter(|_| child);
        let mut ent = match parent {
            Some(p) => s.world.spawn((Transform::default(), ChildOf(p))),
            None => s.world.spawn((Transform::from_translation(self.orbit.target), InScene)),
        };
        ent.insert(Name::new("entity"));
        let e = ent.id();
        self.push(Edit::Spawn { e });
        self.selected = Some(e);
        e
    }

    /// A copy of the selected entity (and what's under it) beside it.
    pub fn duplicate(&mut self, s: &mut Scene) {
        let Some(sel) = self.selection(s) else { return };
        let prefab = s.registry.capture(s.world, &[sel]);
        let parent = s.world.get::<ChildOf>(sel).map(|c| c.parent());
        let e = match parent {
            Some(p) => prefab.spawn_under(s.world, p),
            None => prefab.spawn(s.world),
        }[0];
        if parent.is_none() {
            s.world.entity_mut(e).insert(InScene);
        }
        if let Some(mut t) = s.world.get_mut::<Transform>(e) {
            t.translation.x += 1.0;
        }
        self.push(Edit::Spawn { e });
        self.selected = Some(e);
    }

    /// Deletes the selected entity and what's under it.
    pub fn delete(&mut self, s: &mut Scene) {
        let Some(sel) = self.selection(s) else { return };
        if let Some(d) = self.invert(s, Edit::Spawn { e: sel }) {
            self.push(d);
        }
    }

    /// Shows or hides the selected entity (`Hidden`).
    pub fn toggle_hidden(&mut self, s: &mut Scene) {
        let Some(e) = self.selection(s) else { return };
        let before = s.registry.inspect_one(s.world, e, "Hidden");
        if before.is_some() {
            s.world.entity_mut(e).remove::<aengine::world::prelude::Hidden>();
        } else {
            s.world.entity_mut(e).insert(aengine::world::prelude::Hidden);
        }
        self.push(Edit::Component { e, name: "Hidden".into(), before });
    }

    // ----- files -------------------------------------------------------------------------

    /// The scene's roots (marked [`InScene`]), in the order made.
    pub fn roots(world: &mut World) -> Vec<Entity> {
        let mut q = world.query_filtered::<Entity, (With<InScene>, Without<ChildOf>)>();
        let mut v: Vec<Entity> = q.iter(world).collect();
        v.sort_by_key(|e| e.index());
        v
    }

    /// Saves the scene (its [`InScene`] roots and all under them).
    pub fn save_to(&mut self, s: &mut Scene, path: PathBuf) -> bool {
        let roots = Self::roots(s.world);
        let prefab = s.registry.capture(s.world, &roots);
        match s.registry.save_file(&prefab, &path) {
            Ok(()) => {
                self.say(format!("saved {} ({} entities)", path.display(), prefab.len()));
                self.path = Some(path);
                self.dirty = false;
                self.remember_file();
                true
            }
            Err(e) => {
                self.say(e.0);
                false
            }
        }
    }

    /// Save to the scene's file, or ask for a path if it has none.
    pub fn save(&mut self, s: &mut Scene) {
        match self.path.clone() {
            Some(p) => {
                self.save_to(s, p);
            }
            None => self.dialog = Some(Dialog::SaveAs { path: "scene.ron".into() }),
        }
    }

    /// Opens a scene file in place of the scene (the game's own entities
    /// stay). Undo starts afresh.
    pub fn open(&mut self, s: &mut Scene, path: PathBuf) -> bool {
        let prefab = match s.registry.load_file(&path) {
            Ok(p) => p,
            Err(e) => {
                self.say(e.0);
                return false;
            }
        };
        for e in Self::roots(s.world) {
            s.world.despawn(e);
        }
        for e in prefab.spawn(s.world) {
            s.world.entity_mut(e).insert(InScene);
        }
        self.undo.clear();
        self.redo.clear();
        self.remap.clear();
        self.selected = None;
        self.dirty = false;
        self.say(format!("opened {} ({} entities)", path.display(), prefab.len()));
        self.path = Some(path);
        self.remember_file();
        true
    }

    // ----- a frame -----------------------------------------------------------------------

    /// Takes a frame's input, edits, and draws the panels and the marks
    /// over the view into `screen` (the view's own cells are left alone,
    /// for the game's picture).
    pub fn frame(&mut self, s: &mut Scene, input: &EditInput, screen: &mut Grid, dt: f32) {
        self.dt = dt;
        if let Some(m) = &mut self.message {
            m.1 -= dt;
            if m.1 <= 0.0 {
                self.message = None;
            }
        }
        for e in &input.events {
            match e {
                Event::Key(k) => self.mods = k.mods,
                Event::Mouse(m) => self.mods = m.mods,
                _ => {}
            }
        }
        if let Some(e) = self.selected
            && s.world.get_entity(e).is_err()
        {
            self.selected = None;
        }
        let layout = Layout::new(screen.size());
        if self.dialog.is_some() {
            self.held = input.buttons;
            view::draw(self, s, &layout, screen);
            view::dialog(self, s, input, screen);
            return;
        }
        let typing = self.inspector.typing();
        if !typing {
            self.keys(s, input);
        } else {
            inspector::typed(self, s, input);
        }
        self.mouse_input(s, input, &layout);
        self.watch_file(s, dt);
        if !self.preview_step(s, dt) && self.drive_camera {
            self.orbit.apply(s.camera);
        }
        view::draw(self, s, &layout, screen);
    }

    fn keys(&mut self, s: &mut Scene, input: &EditInput) {
        // Playing, the keys are the game's (but F5, which stops).
        if self.playing() {
            if input.keys().any(|(k, _)| k == Key::F(5)) {
                self.stop(s);
            }
            return;
        }
        for (key, mods) in input.keys() {
            let ctrl = mods.contains(Mods::CTRL);
            let shift = mods.contains(Mods::SHIFT);
            match key {
                Key::Char(c) if ctrl => match c.to_ascii_lowercase() {
                    'z' if shift => self.redo(s),
                    'z' => self.undo(s),
                    'y' => self.redo(s),
                    's' if shift => {
                        let path = self.path.as_ref().map_or("scene.ron".into(), |p| p.display().to_string());
                        self.dialog = Some(Dialog::SaveAs { path });
                    }
                    's' => self.save(s),
                    'o' => self.dialog = Some(Dialog::Open { path: String::new() }),
                    'r' => self.reload(s),
                    'd' => self.duplicate(s),
                    _ => {}
                },
                Key::Char(c) => match c {
                    'w' => self.tool = Tool::Move,
                    'e' => self.tool = Tool::Turn,
                    'r' => self.tool = Tool::Scale,
                    'p' => self.tool = Tool::Place,
                    's' => self.tool = Tool::Scatter,
                    't' => self.tool = Tool::Sculpt,
                    'g' => self.tool = Tool::Paint,
                    '1'..='4' => {
                        let k = c as usize - '1' as usize;
                        match self.tool {
                            Tool::Sculpt => self.brush.sculpt = Sculpt::ALL[k],
                            Tool::Paint => self.brush.layer = k,
                            _ => {}
                        }
                    }
                    '[' => self.brush.radius = (self.brush.radius / 1.25).max(0.2),
                    ']' => self.brush.radius = (self.brush.radius * 1.25).min(50.0),
                    '{' => self.brush.strength = (self.brush.strength - 0.1).max(0.05),
                    '}' => self.brush.strength = (self.brush.strength + 0.1).min(1.0),
                    'n' => {
                        self.add_entity(s, false);
                    }
                    'N' => {
                        self.add_entity(s, true);
                    }
                    'h' => self.toggle_hidden(s),
                    'a' => self.show_all = !self.show_all,
                    'f' => self.frame_selected(s),
                    '+' => self.open_add(s),
                    'c' => {
                        self.add_camera_key(s);
                    }
                    'C' => self.retake_camera_key(s),
                    'l' => self.look_through_key(s),
                    'v' => self.toggle_preview(s),
                    _ => {}
                },
                Key::F(2) => {
                    if let Some(e) = self.selected {
                        let name = s.world.get::<Name>(e).map_or(String::new(), |n| n.as_str().to_string());
                        self.dialog = Some(Dialog::Rename { name });
                    }
                }
                Key::Delete => self.delete(s),
                Key::F(5) if self.playing() => self.stop(s),
                Key::F(5) => self.play(s),
                Key::Escape if self.preview.is_some() => self.preview = None,
                Key::Escape => self.selected = None,
                Key::Left | Key::Right | Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                    let step = if shift { 1.0 } else { 0.1 };
                    // Along the ground, as the camera sees it.
                    let (fwd, right) = (ground(s.camera.forward()), ground(s.camera.right()));
                    let d = match key {
                        Key::Left => -right,
                        Key::Right => right,
                        Key::Up => fwd,
                        Key::Down => -fwd,
                        Key::PageUp => Vec3::Y,
                        _ => -Vec3::Y,
                    } * step;
                    if let Some(e) = self.selected {
                        self.move_by(s, e, d);
                    }
                }
                _ => {}
            }
        }
    }

    /// Opens the box to add a component the selected entity lacks.
    pub fn open_add(&mut self, s: &mut Scene) {
        let Some(e) = self.selection(s) else { return };
        let has: Vec<String> = s.registry.inspect(s.world, e).into_iter().map(|(n, _)| n).collect();
        let names: Vec<String> = s
            .registry
            .component_names()
            .filter(|n| s.registry.has_default(n) && !has.iter().any(|h| h == n))
            .map(String::from)
            .collect();
        if names.is_empty() {
            self.say("nothing more to add (components need a default to be added here)");
        } else {
            self.dialog = Some(Dialog::Add { names, chosen: 0 });
        }
    }

    /// Moves `e` by `d` in the world (one undo step).
    pub fn move_by(&mut self, s: &mut Scene, e: Entity, d: Vec3) {
        let local = parent_inverse(s.world, e).transform_vector3(d);
        if let Some(mut t) = s.world.get_mut::<Transform>(e) {
            let before = *t;
            t.translation += local;
            self.transformed(s, e, before);
        }
    }

    /// The camera turns to look at the selected entity.
    pub fn frame_selected(&mut self, s: &mut Scene) {
        if let Some(p) = self.selected.and_then(|e| world_pos(s.world, e)) {
            self.orbit.target = p;
        }
    }

    fn mouse_input(&mut self, s: &mut Scene, input: &EditInput, l: &Layout) {
        let was = self.held;
        self.held = input.buttons;
        let pressed = [0, 1, 2].map(|i| input.buttons[i] && !was[i]);
        self.mouse = input.mouse;
        let Some(m) = input.mouse else { return };
        let wheel = input.scroll();
        // A drag goes on while its button is held, wherever the mouse is.
        if let Some(drag) = self.drag.take() {
            self.drag = self.dragging(s, drag, m, input, l);
            return;
        }
        if l.hierarchy.contains(m) {
            hierarchy::click(self, s, l, m, pressed, wheel);
            return;
        }
        if l.inspector.contains(m) {
            inspector::click(self, s, l, m, pressed, wheel);
            return;
        }
        if l.palette.contains(m) {
            build::click_palette(self, l, m, pressed, wheel);
            return;
        }
        if !l.view.contains(m) {
            return;
        }
        if wheel != 0 {
            self.orbit.zoom_by(1.15f32.powi(-wheel));
        }
        let alt = self.mods.contains(Mods::ALT);
        if pressed[1] || (pressed[0] && alt) {
            self.drag = Some(Drag::Orbit { last: m });
        } else if pressed[2] {
            self.drag = Some(Drag::Pan { last: m });
        } else if pressed[0] && self.tool == Tool::Place {
            if let Some(at) = build::hit_at(s, l, m) {
                build::place(self, s, at);
            }
        } else if pressed[0] && matches!(self.tool, Tool::Scatter | Tool::Sculpt | Tool::Paint) {
            let mut stroke = build::stroke_start(self.mods.contains(Mods::SHIFT));
            if let Some(at) = build::hit_at(s, l, m) {
                build::stroke_step(self, s, &mut stroke, at, self.dt);
            }
            self.drag = Some(Drag::Stroke(stroke));
        } else if pressed[0] {
            if let Some(grab) = gizmo::grab(self, s, l, m) {
                self.drag = Some(Drag::Gizmo(grab));
            } else {
                self.selected = gizmo::pick(self, s, l, m);
            }
        }
    }

    /// Goes on with a drag; None when it's done.
    fn dragging(&mut self, s: &mut Scene, drag: Drag, m: Point, input: &EditInput, l: &Layout) -> Option<Drag> {
        match drag {
            Drag::Orbit { last } => {
                if !(input.buttons[1] || input.buttons[0]) {
                    return None;
                }
                let d = m - last;
                self.orbit.rotate(-d.x as f32 * 0.05, -d.y as f32 * 0.08);
                Some(Drag::Orbit { last: m })
            }
            Drag::Pan { last } => {
                if !input.buttons[2] {
                    return None;
                }
                let d = m - last;
                let k = self.orbit.distance * 0.03;
                self.orbit.pan(s.camera, -d.x as f32 * k * 0.5, d.y as f32 * k);
                Some(Drag::Pan { last: m })
            }
            Drag::Gizmo(grab) => {
                gizmo::drag(self, s, l, &grab, m);
                if input.buttons[0] {
                    Some(Drag::Gizmo(grab))
                } else {
                    let e = grab.e;
                    self.transformed(s, e, grab.before);
                    None
                }
            }
            Drag::Stroke(mut stroke) => {
                if !input.buttons[0] {
                    build::stroke_end(self, s, stroke);
                    return None;
                }
                if let Some(at) = build::hit_at(s, l, m) {
                    build::stroke_step(self, s, &mut stroke, at, self.dt);
                }
                Some(Drag::Stroke(stroke))
            }
            Drag::Scrub(mut scrub) => {
                scrub.moved |= inspector::scrub(self, s, &scrub, m);
                if input.buttons[0] {
                    Some(Drag::Scrub(scrub))
                } else {
                    inspector::scrub_done(self, s, scrub, m);
                    None
                }
            }
        }
    }
}

fn set_name(world: &mut World, e: Entity, name: Option<String>) {
    let Ok(mut ent) = world.get_entity_mut(e) else { return };
    match name {
        Some(n) => {
            ent.insert(Name::new(n));
        }
        None => {
            ent.remove::<Name>();
        }
    }
}

/// `v` along the ground (no height), normalized.
fn ground(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z).normalize_or(Vec3::X)
}

/// Where `e` is in the world.
pub fn world_pos(world: &World, e: Entity) -> Option<Vec3> {
    world_transform(world, e).map(|m| m.w_axis.truncate())
}

/// World → `e`'s parent's space.
fn parent_inverse(world: &World, e: Entity) -> aengine::raster::glam::Mat4 {
    world
        .get::<ChildOf>(e)
        .and_then(|c| world_transform(world, c.parent()))
        .map_or(aengine::raster::glam::Mat4::IDENTITY, |m| m.inverse())
}

/// A transform as the inspector shows it: rotation as yaw, pitch, roll in
/// degrees.
fn transform_val(t: &Transform) -> Val {
    let (y, x, z) = t.rotation.to_euler(EulerRot::YXZ);
    let v3 = |v: Vec3| Val::Tuple(vec![Val::Float(round(v.x)), Val::Float(round(v.y)), Val::Float(round(v.z))]);
    Val::Struct(vec![
        ("translation".into(), v3(t.translation)),
        ("rotation".into(), v3(Vec3::new(y.to_degrees(), x.to_degrees(), z.to_degrees()))),
        ("scale".into(), v3(t.scale)),
    ])
}

fn round(x: f32) -> f64 {
    (x as f64 * 1e5).round() / 1e5
}

fn val_transform(v: &Val) -> Option<Transform> {
    let v3 = |name: &str| -> Option<Vec3> {
        let t = v.field(name)?;
        let n = |i: usize| t.at(&i.to_string()).and_then(Val::as_f64).map(|x| x as f32);
        Some(Vec3::new(n(0)?, n(1)?, n(2)?))
    };
    let r = v3("rotation")?;
    Some(Transform {
        translation: v3("translation")?,
        rotation: Quat::from_euler(EulerRot::YXZ, r.x.to_radians(), r.y.to_radians(), r.z.to_radians()),
        scale: v3("scale")?,
    })
}

/// The children of `e` in order.
fn children(world: &World, e: Entity) -> Vec<Entity> {
    world.get::<Children>(e).map(|c| c.iter().copied().collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests;
