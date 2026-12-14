//! The hollow's rules, apart from the window (tests play it headless).
//!
//! The area is `assets/scenes/hollow.ron`, a scene file `ae_editor` opens
//! and saves. Its behaviour is in scripts (`assets/scripts`): the
//! lanterns light when the player comes near and tell the gate, which
//! sinks once all three are lit; the sentry paces and calls out when it
//! sees the player; the way out says when it's reached; the fireflies
//! wander. The game moves the player, keeps it out of `Solid` things and
//! off steep ground, and answers what the scripts `emit`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use ae_editor::parts::{Parts, Solid, mat};
use ae_editor::{Editor, Scene};
use aengine::raster::glam::{Quat, Vec2, Vec3};
use aengine::raster::{Camera3D, Light, Material};
use aengine::script::{Script, ScriptEvent, Scripts, install, run_scripts};
use aengine::world::bevy_ecs;
use aengine::world::bevy_ecs::name::Name;
use aengine::world::bevy_ecs::prelude::{ChildOf, Entity, IntoScheduleConfigs, MessageReader, ResMut, Resource};
use aengine::world::prelude::{LightSource, MeshDraw, OnGround, Terrain};
use aengine::world::{GlobalTransform, SceneRegistry, Sim, TerrainPatch, Transform};

/// The area, as the editor saves it.
pub const AREA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/scenes/hollow.ron");
/// Where its scripts are.
pub const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/scripts");

const SPEED: f32 = 3.2;
const RADIUS: f32 = 0.3;
/// Steeper than this (rise over run) can't be walked up.
const STEEPEST: f32 = 1.1;

/// What the scripts told the game this frame.
#[derive(Resource, Default)]
struct Heard(Vec<ScriptEvent>);

fn hear(mut r: MessageReader<ScriptEvent>, mut heard: ResMut<Heard>) {
    heard.0.extend(r.read().cloned());
}

/// Something to hear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cue {
    Lit(Vec3),
    Opening,
    Spotted,
    Escaped,
    Turned(Vec3),
}

pub struct Hollow {
    pub sim: Sim,
    pub registry: Arc<SceneRegistry>,
    /// Loads the area (and, in the window, edits it in place: F1).
    pub ed: Editor,
    pub area: PathBuf,
    pub player: Entity,
    /// Where the player starts (the area's `start`).
    pub start: Vec3,
    pub lanterns: usize,
    pub lit: Vec<String>,
    pub open: bool,
    pub escaped: bool,
    /// Lines to show, newest last, and how long they've shown.
    pub said: Vec<(String, f32)>,
    pub cues: Vec<Cue>,
    stamp: Option<SystemTime>,
    watch: f32,
}

fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Hollow {
    pub fn new(parts: &Parts, area: impl Into<PathBuf>) -> Result<Self, String> {
        let registry = Arc::new(parts.registry());
        let mut sim = Sim::new();
        ae_editor::parts::add_systems(&mut sim);
        install(&mut sim, Scripts::new(SCRIPTS, registry.clone()));
        sim.world.init_resource::<Heard>();
        sim.add_update(hear.after(run_scripts));
        let player = spawn_player(&mut sim.world, parts);
        let mut h = Self {
            sim,
            registry,
            ed: Editor::new(),
            area: area.into(),
            player,
            start: Vec3::ZERO,
            lanterns: 0,
            lit: Vec::new(),
            open: false,
            escaped: false,
            said: Vec::new(),
            cues: Vec::new(),
            stamp: None,
            watch: 0.0,
        };
        h.load()?;
        Ok(h)
    }

    /// The area (again): everything back as the file has it, the player at
    /// the start.
    pub fn load(&mut self) -> Result<(), String> {
        let mut cam = Camera3D::default();
        let mut sc = Scene { world: &mut self.sim.world, registry: &self.registry, camera: &mut cam, aspect: 1.0 };
        if !self.ed.open(&mut sc, self.area.clone()) {
            return Err(self.ed.message().unwrap_or("the area didn't load").to_string());
        }
        self.stamp = modified(&self.area);
        self.sim.world.resource_mut::<Scripts>().restart();
        self.lit.clear();
        (self.open, self.escaped) = (false, false);
        let mut q = self.sim.world.query::<&Script>();
        self.lanterns = q.iter(&self.sim.world).filter(|s| s.path == "lantern.rhai").count();
        self.start = self.named("start").map_or(Vec3::ZERO, |e| self.position(e));
        self.sim.propagate();
        self.ground();
        self.place_player(self.start);
        Ok(())
    }

    /// The area's ground, for walking on (the renderer does the same when
    /// it draws).
    fn ground(&mut self) {
        let mut q = self.sim.world.query::<(&TerrainPatch, &GlobalTransform)>();
        let found = q.iter(&self.sim.world).find(|(p, _)| p.ground).map(|(p, g)| p.heightmap(g.translation()));
        if let Some(h) = found {
            self.sim.world.insert_resource(Terrain::new(h));
        }
    }

    pub fn height(&self, x: f32, z: f32) -> f32 {
        self.sim.world.get_resource::<Terrain>().map_or(0.0, |t| t.height_at(x, z))
    }

    pub fn named(&mut self, name: &str) -> Option<Entity> {
        let mut q = self.sim.world.query::<(Entity, &Name)>();
        q.iter(&self.sim.world).find(|(_, n)| n.as_str() == name).map(|(e, _)| e)
    }

    pub fn position(&self, e: Entity) -> Vec3 {
        aengine::world::world_transform(&self.sim.world, e).map_or(Vec3::ZERO, |m| m.w_axis.truncate())
    }

    pub fn player_at(&self) -> Vec3 {
        self.sim.world.get::<Transform>(self.player).map_or(Vec3::ZERO, |t| t.translation)
    }

    pub fn place_player(&mut self, at: Vec3) {
        let y = self.height(at.x, at.z);
        if let Some(mut t) = self.sim.world.get_mut::<Transform>(self.player) {
            t.translation = Vec3::new(at.x, y, at.z);
        }
        self.sim.propagate();
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.said.push((text.into(), 0.0));
        if self.said.len() > 4 {
            self.said.remove(0);
        }
    }

    /// A step: the player walks `wish` (x right, y ahead, as the camera
    /// sees the ground: `ahead`), the world runs, the scripts are answered.
    pub fn step(&mut self, wish: Vec2, ahead: Vec3, dt: f32) {
        if !self.escaped && wish.length_squared() > 1e-6 {
            let ahead = Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::NEG_Z);
            let right = Vec3::new(-ahead.z, 0.0, ahead.x);
            let dir = (right * wish.x + ahead * wish.y).normalize();
            self.walk(dir * SPEED * dt);
            if let Some(mut t) = self.sim.world.get_mut::<Transform>(self.player) {
                let want = Quat::from_rotation_y((-dir.x).atan2(-dir.z));
                t.rotation = t.rotation.slerp(want, (dt * 12.0).min(1.0));
            }
        }
        self.sim.frame(dt);
        self.answer();
        for s in &mut self.said {
            s.1 += dt;
        }
        self.said.retain(|s| s.1 < 8.0);
        self.watch_area(dt);
    }

    /// Moves the player by `d` on the ground: not up steep ground (sliding
    /// along it), not into solid things.
    fn walk(&mut self, d: Vec3) {
        let from = self.player_at();
        let steep = |h: &Self, to: Vec3| {
            let run = Vec2::new(to.x - from.x, to.z - from.z).length().max(1e-4);
            (h.height(to.x, to.z) - h.height(from.x, from.z)) / run > STEEPEST
        };
        let mut to = from + d;
        if steep(self, to) {
            let (along_x, along_z) = (from + Vec3::new(d.x, 0.0, 0.0), from + Vec3::new(0.0, 0.0, d.z));
            to = if !steep(self, along_x) {
                along_x
            } else if !steep(self, along_z) {
                along_z
            } else {
                from
            };
        }
        let to = Solid::push_out(&mut self.sim.world, to, RADIUS);
        if let Some(mut t) = self.sim.world.get_mut::<Transform>(self.player) {
            t.translation = Vec3::new(to.x, t.translation.y, to.z);
        }
    }

    /// What the scripts said, answered.
    fn answer(&mut self) {
        let heard = std::mem::take(&mut self.sim.world.resource_mut::<Heard>().0);
        for ev in heard {
            let at = ev.entity.map_or(Vec3::ZERO, |e| self.position(e));
            match ev.name.as_str() {
                "lit" => {
                    self.lit.push(ev.value.label());
                    self.cues.push(Cue::Lit(at));
                    let (n, of) = (self.lit.len(), self.lanterns);
                    self.say(if n < of {
                        format!("A lantern is lit ({n} of {of}).")
                    } else {
                        "All the lanterns are lit.".into()
                    });
                }
                "opening" => {
                    self.cues.push(Cue::Opening);
                    self.say("Far off, the gate grinds down into the earth.");
                }
                "open" => self.open = true,
                "spotted" if !self.escaped => {
                    self.cues.push(Cue::Spotted);
                    self.say("The sentry saw you! Back to the start.");
                    self.place_player(self.start);
                }
                "turned" => self.cues.push(Cue::Turned(at)),
                "escaped" => {
                    self.escaped = true;
                    self.cues.push(Cue::Escaped);
                    self.say("You're out of the hollow. (r: again)");
                }
                _ => {}
            }
        }
        let mut scripts = self.sim.world.resource_mut::<Scripts>();
        let problems: Vec<String> = scripts.take_errors().into_iter().chain(scripts.take_log()).collect();
        for p in problems {
            self.say(p);
        }
    }

    /// The area file changed (saved in ae_editor): load it again.
    fn watch_area(&mut self, dt: f32) {
        self.watch += dt;
        if self.watch < 0.5 {
            return;
        }
        self.watch = 0.0;
        let now = modified(&self.area);
        if now.is_some() && now != self.stamp {
            match self.load() {
                Ok(()) => self.say("The area changed on disk: loaded again."),
                Err(e) => {
                    self.stamp = now;
                    self.say(format!("The area changed but didn't load: {e}"));
                }
            }
        }
    }

    /// The file as it is now counts as seen (after saving it here).
    pub fn seen_area(&mut self) {
        self.stamp = modified(&self.area);
    }
}

/// A small cloaked figure with a lantern (the game's own: not in the area).
fn spawn_player(w: &mut aengine::world::bevy_ecs::world::World, p: &Parts) -> Entity {
    let root = w.spawn((Transform::default(), Name::new("player"), OnGround::default())).id();
    w.spawn((
        Transform::from_xyz(0.0, 0.5, 0.0).with_scale(Vec3::new(0.75, 0.5, 0.75)),
        Name::new("cloak"),
        MeshDraw::new(p.pillar, mat(Vec3::new(0.25, 0.35, 0.8), p.letters, 0.07)),
        ChildOf(root),
    ));
    w.spawn((
        Transform::from_xyz(0.0, 1.22, 0.0).with_scale(Vec3::splat(0.42)),
        Name::new("head"),
        MeshDraw::new(p.ball, mat(Vec3::new(0.95, 0.85, 0.7), p.letters, 0.05)),
        ChildOf(root),
    ));
    w.spawn((
        Transform::from_xyz(0.32, 0.75, -0.18).with_scale(Vec3::splat(0.16)),
        Name::new("lantern"),
        MeshDraw::new(
            p.ball,
            Material { emissive: Vec3::new(1.0, 0.75, 0.4), ..mat(Vec3::new(1.0, 0.85, 0.5), p.letters, 0.04) },
        ),
        LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(0.9, 0.7, 0.45), range: 5.0 }),
        ChildOf(root),
    ));
    root
}

#[cfg(test)]
#[path = "area.rs"]
mod area;

#[cfg(test)]
mod tests {
    use super::*;

    fn hollow(area: &Path) -> Hollow {
        Hollow::new(&Parts::unloaded(), area).expect("the area loads")
    }

    fn run(h: &mut Hollow, wish: Vec2, secs: f32) {
        for _ in 0..(secs * 30.0) as usize {
            h.step(wish, Vec3::NEG_Z, 1.0 / 30.0);
        }
    }

    fn of_script(h: &mut Hollow, path: &str) -> Vec<Entity> {
        let mut q = h.sim.world.query::<(Entity, &Script)>();
        q.iter(&h.sim.world).filter(|(_, s)| s.path == path).map(|(e, _)| e).collect()
    }

    #[test]
    fn the_hollow_plays_through() {
        let mut h = hollow(Path::new(AREA));
        assert_eq!(h.lanterns, 3);
        assert!(h.said.iter().all(|s| !s.0.contains("rhai")), "{:?}", h.said);
        let gate = h.named("gate").expect("a gate");
        let gate_z = h.position(gate).z;

        // Shut: walking at the gate goes nowhere past it.
        h.place_player(Vec3::new(0.0, 0.0, gate_z + 2.0));
        run(&mut h, Vec2::Y, 3.0);
        assert!(h.player_at().z > gate_z + RADIUS * 0.9, "the gate holds: {}", h.player_at());
        // Nor round it, over the rim.
        h.place_player(Vec3::new(-4.0, 0.0, gate_z + 2.0));
        run(&mut h, Vec2::Y, 3.0);
        assert!(h.player_at().z > gate_z, "the rim holds: {}", h.player_at());

        // Light the lanterns.
        for l in of_script(&mut h, "lantern.rhai") {
            let at = h.position(l);
            h.place_player(at + Vec3::new(0.0, 0.0, 1.2));
            run(&mut h, Vec2::ZERO, 0.2);
        }
        assert_eq!(h.lit.len(), 3, "{:?}", h.said);
        assert!(h.cues.iter().filter(|c| matches!(c, Cue::Lit(_))).count() == 3);
        let flame = h.named("flame").unwrap();
        let light = h.sim.world.get::<LightSource>(flame).unwrap().0;
        assert!(matches!(light, Light::Point { range, .. } if range == 7.0), "{light:?}");

        // The gate sinks, then lets you by, and the way out is reached.
        run(&mut h, Vec2::ZERO, 4.0);
        assert!(h.open, "{:?}", h.said);
        assert!(h.sim.world.get::<Solid>(gate).is_none());
        h.place_player(Vec3::new(0.0, 0.0, gate_z + 2.0));
        run(&mut h, Vec2::Y, 4.0);
        assert!(h.escaped, "at {}: {:?}", h.player_at(), h.said);
        assert_eq!(h.cues.last(), Some(&Cue::Escaped));

        // And again from the start.
        h.load().unwrap();
        assert!(!h.open && h.lit.is_empty() && !h.escaped);
        let gate = h.named("gate").unwrap();
        assert!(h.sim.world.get::<Solid>(gate).is_some());
        assert_eq!(h.player_at().x, h.start.x);
    }

    #[test]
    fn the_sentry_sends_you_back_to_the_start() {
        let mut h = hollow(Path::new(AREA));
        let sentry = of_script(&mut h, "sentry.rhai")[0];
        run(&mut h, Vec2::ZERO, 0.1);
        let t = *h.sim.world.get::<GlobalTransform>(sentry).unwrap();
        let ahead = t.0.transform_vector3(Vec3::NEG_Z);
        let ahead = Vec3::new(ahead.x, 0.0, ahead.z).normalize();
        h.place_player(t.translation() + ahead * 2.0);
        run(&mut h, Vec2::ZERO, 0.2);
        assert!(h.cues.contains(&Cue::Spotted), "{:?}", h.said);
        let p = h.player_at();
        assert!(Vec2::new(p.x - h.start.x, p.z - h.start.z).length() < 1e-3, "back at the start: {p}");
    }

    #[test]
    fn the_area_reloads_when_saved_in_the_editor() {
        let dir = std::env::temp_dir().join(format!("hollow_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("hollow.ron");
        std::fs::copy(AREA, &file).unwrap();
        let mut h = hollow(&file);
        run(&mut h, Vec2::ZERO, 0.6);

        // In the editor (as ae_editor does): open, move the start, save.
        let parts = Parts::unloaded();
        let reg = parts.registry();
        let mut w = aengine::world::bevy_ecs::world::World::new();
        let mut cam = Camera3D::default();
        let mut ed = Editor::new();
        let mut sc = Scene { world: &mut w, registry: &reg, camera: &mut cam, aspect: 1.0 };
        assert!(ed.open(&mut sc, file.clone()));
        let start = {
            let mut q = sc.world.query::<(Entity, &Name)>();
            q.iter(sc.world).find(|(_, n)| n.as_str() == "start").unwrap().0
        };
        let mut t = *sc.world.get::<Transform>(start).unwrap();
        t.translation.x += 3.0;
        ed.set_transform(&mut sc, start, t);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(ed.save_to(&mut sc, file.clone()));
        let f = std::fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();

        let before = h.start;
        run(&mut h, Vec2::ZERO, 0.6);
        assert!((h.start.x - before.x - 3.0).abs() < 1e-4, "{} {}", before, h.start);
        assert!(h.said.iter().any(|s| s.0.contains("loaded again")), "{:?}", h.said);
        std::fs::remove_dir_all(&dir).ok();
    }
}
