//! `ae_script`: gameplay in scripts, written in [Rhai](https://rhai.rs)
//! (pure Rust, nothing to install), attached to entities, reloaded while
//! the game runs.
//!
//! An entity with a [`Script`] runs a `.rhai` file's hooks, each only if
//! the file has it:
//!
//! ```rhai
//! fn on_start(me) { this.speed = me.param("speed") ?? 1.0; }
//! fn on_update(me, dt) { me.turn(90.0 * this.speed * dt); }
//! fn on_turn(me) { }                       // a turn-based game's turn
//! fn on_event(me, name, value) { if name == "hit" { me.despawn(); } }
//! fn on_reload(me) { }                     // the file changed (`this` kept)
//! ```
//!
//! `this` is the entity's own state, kept between calls and reloads. The
//! bindings (see `bind.rs`): `me.position`, `x` `y` `z`, `yaw`, `scale`,
//! `forward`, `move_by`, `move_toward`, `turn`, `look_at`, `distance`;
//! `me.get("Comp")` / `me.get("Comp", "a.b")`, `me.set(...)`, `has`, `add`,
//! `remove` for any component the [`SceneRegistry`] knows; `me.param`,
//! `hidden`, `parent`, `children`, `despawn`, `name`; `other.send(name,
//! value)` to another script; `find`, `find_all`, `place(prefab, at)`;
//! `emit(name, value)` to the game (a [`ScriptEvent`]: sounds, UI, story);
//! `time()`, `rand()`, `key_down("w")`, `key_pressed("space")`; `vec3`
//! with arithmetic, `length`, `normalized`, `dot`, `distance`, `lerp`.
//!
//! World scripts (no entity: `on_start()`, `on_update(dt)`, `on_turn()`,
//! `on_event(name, value)`) come from [`Scripts::world_script`] and mods:
//! [`Scripts::load_mods`] reads a folder of mods, each a folder of scripts
//! and `prefabs/*.ron` that scripts can `place`.
//!
//! A script that fails to compile or throws keeps the game running; the
//! error is kept for the game to show ([`Scripts::errors`]), and a file
//! that fails to reload keeps its last good version.

#![warn(missing_docs)]

mod bind;
pub mod convert;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use ae_core::{Event, Key, KeyState, Rng};
use ae_world::bevy_ecs;
use ae_world::bevy_ecs::prelude::*;
use ae_world::{Prefab, SceneRegistry, Sim, Time, Val};
pub use bind::Ent;
pub use rhai;
use rhai::{AST, CallFnOptions, Dynamic, Engine, Map, Scope};

/// Runs a script file's hooks on this entity. Saved in scenes.
#[derive(Component, Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Script {
    /// The `.rhai` file, from the scripts folder ([`Scripts::new`]).
    pub path: String,
    /// Settings for this entity (read with `me.param("name")`).
    pub params: BTreeMap<String, Param>,
}

impl Script {
    /// Runs `path` (relative to the scripts folder), with no params.
    pub fn new(path: impl Into<String>) -> Self {
        Self { path: path.into(), params: BTreeMap::new() }
    }

    /// Adds a param, read in the script with `me.param(name)`.
    pub fn with(mut self, name: &str, value: impl Into<Param>) -> Self {
        self.params.insert(name.into(), value.into());
        self
    }
}

/// A script parameter.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Param {
    /// `true` or `false`.
    Bool(bool),
    /// A number.
    Num(f64),
    /// Text.
    Text(String),
}

impl Param {
    /// The same value as a script sees it.
    pub fn to_val(&self) -> Val {
        match self {
            Param::Bool(b) => Val::Bool(*b),
            Param::Num(x) => Val::Float(*x),
            Param::Text(s) => Val::Str(s.clone()),
        }
    }
}

impl From<f64> for Param {
    fn from(x: f64) -> Self {
        Param::Num(x)
    }
}

impl From<bool> for Param {
    fn from(b: bool) -> Self {
        Param::Bool(b)
    }
}

impl From<&str> for Param {
    fn from(s: &str) -> Self {
        Param::Text(s.into())
    }
}

/// Something a script told the game (`emit(name, value)`).
#[derive(Message, Clone, Debug, PartialEq)]
pub struct ScriptEvent {
    /// Whose script (None: a world script).
    pub entity: Option<Entity>,
    /// The first argument of `emit`.
    pub name: String,
    /// The second argument of `emit`.
    pub value: Val,
}

/// The keys held and pressed this frame, for `key_down` and `key_pressed`.
/// The game feeds it each frame ([`ScriptInput::feed`]).
#[derive(Resource, Clone, Debug, Default)]
pub struct ScriptInput {
    /// Keys down now, by name (`"w"`, `"space"`).
    pub held: HashSet<String>,
    /// Keys that went down this frame, by name.
    pub pressed: HashSet<String>,
}

impl ScriptInput {
    /// A key's name for scripts: its character (lowercase), or `up`,
    /// `down`, `left`, `right`, `enter`, `escape`, `space`, `tab`,
    /// `backspace`, `delete`, `f1`…
    pub fn name(key: Key) -> Option<String> {
        Some(match key {
            Key::Char(' ') => "space".into(),
            Key::Char(c) => c.to_lowercase().to_string(),
            Key::Up => "up".into(),
            Key::Down => "down".into(),
            Key::Left => "left".into(),
            Key::Right => "right".into(),
            Key::Enter => "enter".into(),
            Key::Escape => "escape".into(),
            Key::Tab => "tab".into(),
            Key::Backspace => "backspace".into(),
            Key::Delete => "delete".into(),
            Key::F(n) => format!("f{n}"),
            _ => return None,
        })
    }

    /// This frame's events: presses start holding, releases end it.
    pub fn feed(&mut self, events: &[Event]) {
        self.pressed.clear();
        for e in events {
            if let Event::Key(k) = e
                && let Some(name) = Self::name(k.key)
            {
                match k.state {
                    KeyState::Pressed => {
                        self.pressed.insert(name.clone());
                        self.held.insert(name);
                    }
                    KeyState::Released => {
                        self.held.remove(&name);
                    }
                    _ => {}
                }
            }
        }
    }
}

struct Compiled {
    ast: Option<Arc<AST>>,
    modified: Option<SystemTime>,
    /// Its hooks: name and how many arguments.
    hooks: HashSet<(String, usize)>,
}

struct State {
    path: String,
    started: bool,
    this: Dynamic,
}

struct WorldScript {
    path: String,
    started: bool,
    this: Dynamic,
}

/// The scripts: the Rhai engine, the files compiled, each entity's state.
/// A resource; [`install`] puts it in a [`Sim`] with its systems.
#[derive(Resource)]
pub struct Scripts {
    engine: Engine,
    root: PathBuf,
    compiled: HashMap<String, Compiled>,
    states: HashMap<Entity, State>,
    world: Vec<WorldScript>,
    registry: Arc<SceneRegistry>,
    prefabs: Arc<HashMap<String, Prefab>>,
    log: Arc<Mutex<Vec<String>>>,
    errors: Vec<String>,
    /// Events sent to entities from outside (the game), run next.
    inbox: Vec<(Option<Entity>, String, Val)>,
    rng: Rng,
    /// Check files for changes (every half second).
    pub hot_reload: bool,
    since_check: f32,
}

impl Scripts {
    /// Scripts from the `root` folder, reaching components through
    /// `registry` (the game's, with its own components).
    pub fn new(root: impl Into<PathBuf>, registry: Arc<SceneRegistry>) -> Self {
        let mut engine = Engine::new();
        // A runaway loop in a script stops with an error, not the game.
        engine.set_max_operations(2_000_000);
        engine.set_max_call_levels(64);
        // A single call can ask for a giant string or array (`pad`): sizes
        // are held to what a game needs, so a mod's script can't take the
        // memory.
        engine.set_max_string_size(1 << 22);
        engine.set_max_array_size(1 << 20);
        engine.set_max_map_size(1 << 20);
        bind::register(&mut engine);
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        engine.on_print(move |s| l.lock().expect("log").push(s.to_string()));
        let l = log.clone();
        engine.on_debug(move |s, src, pos| l.lock().expect("log").push(format!("{} {pos}: {s}", src.unwrap_or(""))));
        Self {
            engine,
            root: root.into(),
            compiled: HashMap::new(),
            states: HashMap::new(),
            world: Vec::new(),
            registry,
            prefabs: Arc::new(HashMap::new()),
            log,
            errors: Vec::new(),
            inbox: Vec::new(),
            rng: Rng::new(0x5c41),
            hot_reload: true,
            since_check: 0.0,
        }
    }

    /// Forgets every script's state: each starts again (`on_start`) at
    /// its next run (an editor's play, a level restarted).
    pub fn restart(&mut self) {
        self.states.clear();
        self.inbox.clear();
        for w in &mut self.world {
            w.started = false;
            w.this = Dynamic::from_map(Map::new());
        }
    }

    /// A script that runs without an entity (`on_start()`, `on_update(dt)`…).
    pub fn world_script(&mut self, path: impl Into<String>) -> &mut Self {
        self.world.push(WorldScript { path: path.into(), started: false, this: Dynamic::from_map(Map::new()) });
        self
    }

    /// A prefab scripts can `place(name, at)`.
    pub fn add_prefab(&mut self, name: impl Into<String>, prefab: Prefab) -> &mut Self {
        Arc::make_mut_or_clone(&mut self.prefabs).insert(name.into(), prefab);
        self
    }

    /// Every mod in `dir`: each folder's `*.rhai` run as world scripts and
    /// its `prefabs/*.ron` added (by file name). Mods load in name order.
    /// Returns the mods found.
    pub fn load_mods(&mut self, dir: impl AsRef<Path>) -> Vec<String> {
        // (Through `ae_core::files`: in the browser, the page's files.)
        let sorted = |d: &Path| -> Vec<(PathBuf, bool)> {
            ae_core::files::list(d).into_iter().map(|(n, folder)| (d.join(n), folder)).collect()
        };
        let mut mods = Vec::new();
        for (m, _) in sorted(dir.as_ref()).into_iter().filter(|(_, folder)| *folder) {
            mods.push(m.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string()));
            for (f, _) in sorted(&m) {
                if f.extension().is_some_and(|e| e == "rhai") {
                    self.world_script(f.to_string_lossy());
                }
            }
            for (f, _) in sorted(&m.join("prefabs")) {
                if f.extension().is_some_and(|e| e == "ron") {
                    match self.registry.load_file(&f) {
                        Ok(p) => {
                            let name = f.file_stem().map_or(String::new(), |n| n.to_string_lossy().to_string());
                            self.add_prefab(name, p);
                        }
                        Err(e) => self.error(format!("{}: {e}", f.display())),
                    }
                }
            }
        }
        mods
    }

    /// Errors since last taken: compile errors, and errors thrown by hooks.
    pub fn take_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.errors)
    }

    /// The errors kept so far (compile and run), oldest first.
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// What scripts printed (`print`, `debug`), since last taken.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().expect("log"))
    }

    /// Sends an event to `entity`'s script (`None`: the world scripts),
    /// run with the next update.
    pub fn send(&mut self, entity: Option<Entity>, name: impl Into<String>, value: Val) {
        self.inbox.push((entity, name.into(), value));
    }

    /// Runs `source` once as a world snippet (a console, a test); its
    /// value.
    pub fn eval(&mut self, world: &mut World, source: &str) -> Result<Dynamic, String> {
        let engine = &self.engine;
        let (r, lent) = bind::lend(world, None, self.registry.clone(), self.prefabs.clone(), self.rng.clone(), || {
            engine.eval::<Dynamic>(source).map_err(|e| e.to_string())
        });
        self.rng = lent.rng;
        r
    }

    fn error(&mut self, e: String) {
        eprintln!("ae_script: {e}");
        if !self.errors.contains(&e) {
            self.errors.push(e);
        }
        if self.errors.len() > 50 {
            self.errors.remove(0);
        }
    }

    fn resolve(&self, path: &str) -> PathBuf {
        let p = Path::new(path);
        if p.is_absolute() { p.to_path_buf() } else { self.root.join(p) }
    }

    /// The file compiled (once, then again when it changes).
    fn compile(&mut self, path: &str) -> bool {
        if self.compiled.contains_key(path) {
            return self.compiled[path].ast.is_some();
        }
        let file = self.resolve(path);
        let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        let c = match self.compile_file(&file) {
            Ok((ast, hooks)) => Compiled { ast: Some(Arc::new(ast)), modified, hooks },
            Err(e) => {
                self.error(format!("{path}: {e}"));
                Compiled { ast: None, modified, hooks: HashSet::new() }
            }
        };
        let ok = c.ast.is_some();
        self.compiled.insert(path.to_string(), c);
        ok
    }

    fn compile_file(&self, file: &Path) -> Result<(AST, HashSet<(String, usize)>), String> {
        let src = ae_core::files::read_to_string(file).map_err(|e| e.to_string())?;
        let mut ast = self.engine.compile(&src).map_err(|e| e.to_string())?;
        ast.set_source(file.to_string_lossy().to_string());
        let hooks = ast.iter_functions().map(|f| (f.name.to_string(), f.params.len())).collect();
        Ok((ast, hooks))
    }

    /// Files changed on disk compiled again; the paths that reloaded.
    fn reload_changed(&mut self) -> Vec<String> {
        let mut reloaded = Vec::new();
        let paths: Vec<String> = self.compiled.keys().cloned().collect();
        for path in paths {
            let file = self.resolve(&path);
            let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            if modified == self.compiled[&path].modified {
                continue;
            }
            let result = self.compile_file(&file);
            let c = self.compiled.get_mut(&path).expect("listed");
            c.modified = modified;
            match result {
                Ok((ast, hooks)) => {
                    c.ast = Some(Arc::new(ast));
                    c.hooks = hooks;
                    reloaded.push(path);
                }
                Err(e) => self.error(format!("{path}: {e} (the last good version runs on)")),
            }
        }
        reloaded
    }

    fn has(&self, path: &str, hook: &str, args: usize) -> bool {
        self.compiled.get(path).is_some_and(|c| c.hooks.contains(&(hook.to_string(), args)))
    }

    /// Calls `hook` in `path` if it has it, `this` bound, the world lent.
    fn call(
        &mut self,
        world: &mut World,
        me: Option<Entity>,
        path: &str,
        this: &mut Dynamic,
        hook: &str,
        args: Vec<Dynamic>,
    ) -> Vec<bind::Sent> {
        if !self.has(path, hook, args.len()) {
            return Vec::new();
        }
        let Some(ast) = self.compiled.get(path).and_then(|c| c.ast.clone()) else { return Vec::new() };
        let engine = &self.engine;
        let (result, lent) =
            bind::lend(world, me, self.registry.clone(), self.prefabs.clone(), self.rng.clone(), || {
                let options = CallFnOptions::new().eval_ast(false).rewind_scope(true).bind_this_ptr(this);
                engine.call_fn_with_options::<Dynamic>(options, &mut Scope::new(), &ast, hook, args)
            });
        self.rng = lent.rng;
        if let Err(e) = result {
            self.error(format!("{path}: {hook}: {e}"));
        }
        lent.sent
    }

    /// Runs the events sent (and those they send, a few rounds deep).
    fn deliver(&mut self, world: &mut World, mut sent: Vec<bind::Sent>) {
        for _ in 0..16 {
            if sent.is_empty() {
                return;
            }
            let mut next = Vec::new();
            for s in std::mem::take(&mut sent) {
                let Some(mut st) = self.states.remove(&s.to) else { continue };
                let path = st.path.clone();
                next.extend(self.call(
                    world,
                    Some(s.to),
                    &path,
                    &mut st.this,
                    "on_event",
                    vec![bind::me(s.to), s.name.into(), s.value],
                ));
                self.states.insert(s.to, st);
            }
            sent = next;
        }
        if !sent.is_empty() {
            self.error("events kept sending events: stopped after 16 rounds".into());
        }
    }

    /// One run of every script's `hook` (entity hooks take `me` first).
    fn run(&mut self, world: &mut World, hook: &str, extra: Vec<Dynamic>, dt: f32) {
        self.since_check += dt;
        if self.hot_reload && self.since_check >= 0.5 {
            self.since_check = 0.0;
            for path in self.reload_changed() {
                let es: Vec<Entity> = self.states.iter().filter(|(_, s)| s.path == path).map(|(e, _)| *e).collect();
                for e in es {
                    let mut st = self.states.remove(&e).expect("listed");
                    let sent = self.call(world, Some(e), &path, &mut st.this, "on_reload", vec![bind::me(e)]);
                    self.states.insert(e, st);
                    self.deliver(world, sent);
                }
            }
        }
        // Entities: new ones (or a new file) start, gone ones are forgotten.
        let mut q = world.query::<(Entity, &Script)>();
        let mut scripted: Vec<(Entity, String)> = q.iter(world).map(|(e, s)| (e, s.path.clone())).collect();
        scripted.sort_by_key(|(e, _)| e.index());
        let live: HashSet<Entity> = scripted.iter().map(|(e, _)| *e).collect();
        self.states.retain(|e, _| live.contains(e));
        let mut sent = Vec::new();
        for (e, path) in scripted {
            if path.is_empty() || !self.compile(&path) {
                continue;
            }
            let mut st = match self.states.remove(&e) {
                Some(st) if st.path == path => st,
                _ => State { path: path.clone(), started: false, this: Dynamic::from_map(Map::new()) },
            };
            if !st.started {
                st.started = true;
                sent.extend(self.call(world, Some(e), &path, &mut st.this, "on_start", vec![bind::me(e)]));
            }
            if world.get_entity(e).is_ok() {
                let mut args = vec![bind::me(e)];
                args.extend(extra.iter().cloned());
                sent.extend(self.call(world, Some(e), &path, &mut st.this, hook, args));
            }
            self.states.insert(e, st);
        }
        // World scripts.
        let mut ws = std::mem::take(&mut self.world);
        for w in &mut ws {
            if !self.compile(&w.path) {
                continue;
            }
            if !w.started {
                w.started = true;
                sent.extend(self.call(world, None, &w.path, &mut w.this, "on_start", vec![]));
            }
            sent.extend(self.call(world, None, &w.path, &mut w.this, hook, extra.clone()));
        }
        // Events from the game.
        for (to, name, value) in std::mem::take(&mut self.inbox) {
            match to {
                Some(e) => sent.push(bind::Sent { to: e, name, value: convert::to_dynamic(&value) }),
                None => {
                    for w in &mut ws {
                        let args = vec![name.clone().into(), convert::to_dynamic(&value)];
                        sent.extend(self.call(world, None, &w.path, &mut w.this, "on_event", args));
                    }
                }
            }
        }
        self.world = ws;
        self.deliver(world, sent);
    }
}

/// Small helper: `Arc::make_mut` without needing `Prefab: Clone` (a
/// shared map is rebuilt only while scripts aren't running, so it is never
/// shared then).
trait MakeMut<T> {
    fn make_mut_or_clone(this: &mut Self) -> &mut T;
}

impl MakeMut<HashMap<String, Prefab>> for Arc<HashMap<String, Prefab>> {
    fn make_mut_or_clone(this: &mut Self) -> &mut HashMap<String, Prefab> {
        Arc::get_mut(this).expect("prefabs are added while no script runs")
    }
}

/// Each frame's scripts: `on_update(me, dt)` (and `on_start` first).
pub fn run_scripts(world: &mut World) {
    let dt = world.get_resource::<Time>().map_or(0.0, |t| t.delta());
    let Some(mut scripts) = world.remove_resource::<Scripts>() else { return };
    scripts.run(world, "on_update", vec![(dt as f64).into()], dt);
    world.insert_resource(scripts);
}

/// A turn's scripts: `on_turn(me)`.
pub fn run_script_turns(world: &mut World) {
    let Some(mut scripts) = world.remove_resource::<Scripts>() else { return };
    scripts.run(world, "on_turn", vec![], 0.0);
    world.insert_resource(scripts);
}

/// Saves `Script` in scenes (and lets an editor add it).
pub fn register(registry: &mut SceneRegistry) {
    registry.register_default::<Script>("Script");
}

/// Puts `scripts` in `sim`: the resource, `ScriptInput`, `ScriptEvent`
/// messages, scripts run each frame and each turn.
pub fn install(sim: &mut Sim, scripts: Scripts) {
    sim.add_message::<ScriptEvent>();
    sim.world.insert_resource(scripts);
    sim.world.init_resource::<ScriptInput>();
    sim.add_update(run_scripts);
    sim.add_turn(run_script_turns);
}

#[cfg(test)]
mod tests;
