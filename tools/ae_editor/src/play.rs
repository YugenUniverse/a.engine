//! Playing the scene and stopping back, camera tracks (keys taken from
//! the view, previewed), and the scene file reloaded when it changes.

use std::path::PathBuf;
use std::time::SystemTime;

use aengine::prelude::*;
use aengine::raster::glam::Vec3;
use aengine::world::bevy_ecs::name::Name;
use aengine::world::bevy_ecs::prelude::{ChildOf, Entity, World};
use aengine::world::{CameraKey, CameraTrack, Prefab, Transform, world_transform};

use crate::{Edit, Editor, InScene, Layout, Scene, children, gizmo, parent_inverse};

/// The scene as it was when play began.
pub(crate) struct Snapshot {
    prefab: Prefab,
    /// Its entities, depth first (as the prefab spawns them again).
    order: Vec<Entity>,
    undo_len: usize,
    dirty: bool,
    selected: Option<Entity>,
}

/// `roots` and all under them, depth first, children in order.
fn tree(world: &World, roots: &[Entity]) -> Vec<Entity> {
    fn walk(world: &World, e: Entity, out: &mut Vec<Entity>) {
        out.push(e);
        for c in children(world, e) {
            walk(world, c, out);
        }
    }
    let mut out = Vec::new();
    for &r in roots {
        walk(world, r, &mut out);
    }
    out
}

impl Editor {
    /// The game is playing in the editor (the scene is restored at stop).
    pub fn playing(&self) -> bool {
        self.play.is_some()
    }

    /// Plays: the game's systems run on the scene (the host runs them
    /// while [`Editor::playing`]); [`Editor::stop`] brings it back.
    pub fn play(&mut self, s: &mut Scene) {
        if self.play.is_some() {
            return;
        }
        let roots = Editor::roots(s.world);
        let order = tree(s.world, &roots);
        let prefab = s.registry.capture(s.world, &roots);
        self.play =
            Some(Snapshot { prefab, order, undo_len: self.undo.len(), dirty: self.dirty, selected: self.selected });
        self.say("playing: F5 stops, and the scene comes back as it was");
    }

    /// Stops playing: the scene as it was when play began (what changed
    /// while playing, edits too, is gone; undo goes on from before).
    pub fn stop(&mut self, s: &mut Scene) {
        let Some(snap) = self.play.take() else { return };
        for e in Editor::roots(s.world) {
            s.world.despawn(e);
        }
        let roots = snap.prefab.spawn(s.world);
        for &e in &roots {
            s.world.entity_mut(e).insert(InScene);
        }
        for (old, new) in snap.order.into_iter().zip(tree(s.world, &roots)) {
            self.remap.insert(old, new);
        }
        self.undo.truncate(snap.undo_len);
        self.redo.clear();
        self.dirty = snap.dirty;
        self.selected = snap.selected.map(|e| self.live(e));
        self.say("stopped: the scene as it was");
    }

    // ----- camera tracks ---------------------------------------------------------------

    /// The track the selection belongs to (it, or its parent).
    fn selected_track(&self, world: &World) -> Option<Entity> {
        let e = self.selected?;
        if world.get::<CameraTrack>(e).is_some() {
            return Some(e);
        }
        let parent = world.get::<ChildOf>(e)?.parent();
        world.get::<CameraTrack>(parent).is_some().then_some(parent)
    }

    /// A camera key from the view: on the selected track (after its last
    /// key, two seconds on), or a new track. One undo step.
    pub fn add_camera_key(&mut self, s: &mut Scene) -> Entity {
        let mut edits = Vec::new();
        let track = match self.selected_track(s.world) {
            Some(t) => t,
            None => {
                let t = s
                    .world
                    .spawn((Transform::default(), CameraTrack::default(), Name::new("camera track"), InScene))
                    .id();
                edits.push(Edit::Spawn { e: t });
                t
            }
        };
        let keys = CameraTrack::keys(s.world, track);
        let time = keys.last().and_then(|&k| s.world.get::<CameraKey>(k)).map_or(0.0, |k| k.time + 2.0);
        let (key, t) = CameraKey::from_camera(s.camera, time, self.orbit.distance);
        let local = Transform::from_matrix(world_transform(s.world, track).unwrap_or_default().inverse() * t.matrix());
        let e = s.world.spawn((local, key, Name::new(format!("key {}", keys.len() + 1)), ChildOf(track))).id();
        edits.push(Edit::Spawn { e });
        self.push(Edit::Group(edits));
        self.selected = Some(e);
        e
    }

    /// The selected key takes the view (its time stays). One undo step.
    pub fn retake_camera_key(&mut self, s: &mut Scene) {
        let Some(e) = self.selected else { return };
        let Some(&old) = s.world.get::<CameraKey>(e) else {
            self.say("select a camera key to set it from the view");
            return;
        };
        let (key, t) = CameraKey::from_camera(s.camera, old.time, self.orbit.distance);
        let before_t = *s.world.get::<Transform>(e).expect("keys have one");
        let before_k = s.registry.inspect_one(s.world, e, "CameraKey");
        *s.world.get_mut::<Transform>(e).expect("keys have one") =
            Transform::from_matrix(parent_inverse(s.world, e) * t.matrix());
        *s.world.get_mut::<CameraKey>(e).expect("a key") = key;
        self.push(Edit::Group(vec![
            Edit::Transform { e, before: before_t },
            Edit::Component { e, name: "CameraKey".into(), before: before_k },
        ]));
    }

    /// The view jumps to the selected key's (its lens too).
    pub fn look_through_key(&mut self, s: &mut Scene) {
        let Some(e) = self.selected else { return };
        let (Some(&key), Some(m)) = (s.world.get::<CameraKey>(e), world_transform(s.world, e)) else {
            self.say("select a camera key to look through it");
            return;
        };
        let at = m.w_axis.truncate();
        let fwd = m.transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
        self.orbit.distance = key.focus.max(0.5);
        self.orbit.target = at + fwd * self.orbit.distance;
        self.orbit.yaw = fwd.x.atan2(-fwd.z);
        self.orbit.pitch = fwd.y.clamp(-1.0, 1.0).asin();
        s.camera.projection = aengine::raster::Projection::Perspective { fov_y: key.fov.to_radians() };
    }

    /// Plays the selected track in the view (again: stops).
    pub fn toggle_preview(&mut self, s: &mut Scene) {
        if self.preview.take().is_some() {
            return;
        }
        let Some(track) = self.selected_track(s.world) else {
            self.say("select a camera track (or one of its keys) to preview it");
            return;
        };
        let path = CameraTrack::path(s.world, track);
        match path.keys().first() {
            Some(k) => self.preview = Some((track, k.time)),
            None => self.say("the track has no keys: c adds one from the view"),
        }
    }

    /// A frame of the preview: the camera on the track.
    pub(crate) fn preview_step(&mut self, s: &mut Scene, dt: f32) -> bool {
        let Some((track, t)) = self.preview else { return false };
        if s.world.get_entity(track).is_err() {
            self.preview = None;
            return false;
        }
        let path = CameraTrack::path(s.world, track);
        let Some(first) = path.keys().first() else {
            self.preview = None;
            return false;
        };
        let end = first.time + path.duration();
        let looped = s.world.get::<CameraTrack>(track).is_some_and(|t| t.looped.is_some());
        path.apply(t, s.camera);
        let t = t + dt;
        self.preview = if t > end && !looped { None } else { Some((track, t)) };
        true
    }

    /// How far into the previewed camera track the view is (seconds), while one plays.
    pub fn preview_time(&self) -> Option<f32> {
        self.preview.map(|p| p.1)
    }

    // ----- the scene file ------------------------------------------------------------------

    pub(crate) fn remember_file(&mut self) {
        self.watched = self.path.as_ref().map(|p| (p.clone(), modified(p)));
    }

    /// Every half second: has the scene file changed on disk? Unchanged
    /// here: it opens again; changed here too: ctrl+r opens it.
    pub(crate) fn watch_file(&mut self, s: &mut Scene, dt: f32) {
        self.watch_timer += dt;
        if self.watch_timer < 0.5 {
            return;
        }
        self.watch_timer = 0.0;
        let Some((path, when)) = self.watched.clone() else { return };
        let now = modified(&path);
        if now == when || now.is_none() {
            return;
        }
        if self.dirty || self.playing() {
            self.watched = Some((path.clone(), now));
            self.say(format!("{} changed on disk: ctrl+r opens it (your changes here would go)", path.display()));
        } else {
            self.reload(s);
        }
    }

    /// Opens the scene file again, the view where it is.
    pub fn reload(&mut self, s: &mut Scene) {
        let Some(path) = self.path.clone() else { return };
        if self.playing() {
            self.stop(s);
        }
        let selected = self.selected.and_then(|e| s.world.get::<Name>(e).map(|n| n.as_str().to_string()));
        if self.open(s, path.clone()) {
            self.say(format!("{} reloaded", path.display()));
            // The same name selected again, if it's there.
            if let Some(name) = selected {
                let mut q = s.world.query::<(Entity, &Name)>();
                self.selected = q.iter(s.world).find(|(_, n)| n.as_str() == name).map(|(e, _)| e);
            }
        }
    }
}

fn modified(p: &PathBuf) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// The camera tracks: their curves, and each key's look.
pub fn draw_tracks(ed: &Editor, s: &mut Scene, l: &Layout, g: &mut Grid) {
    let mut q = s.world.query::<(Entity, &CameraTrack)>();
    let tracks: Vec<Entity> =
        q.iter(s.world).map(|(e, _)| e).filter(|&e| ed.show_all || gizmo::in_scene(s.world, e)).collect();
    let color = rgb(200, 140, 255);
    for track in tracks {
        let path = CameraTrack::path(s.world, track);
        let Some(first) = path.keys().first() else { continue };
        let n = (path.duration() * 20.0).clamp(2.0, 400.0) as usize;
        let mut points = Vec::new();
        for i in 0..=n {
            if let Some(k) = path.sample(first.time + path.duration() * i as f32 / n as f32) {
                points.push(k.position);
            }
        }
        // Each key: where it looks.
        for k in path.keys() {
            points.push(k.target);
        }
        for (i, p) in points.into_iter().enumerate() {
            let Some(c) = gizmo::to_screen(s, l, p) else { continue };
            let c = pt(c.x.floor() as i32, c.y.floor() as i32);
            if let Some(cell) = g.get_mut(c).filter(|_| l.view.contains(c)) {
                cell.glyph = if i > n { '×' } else { '·' };
                cell.fg = color;
            }
        }
    }
}
