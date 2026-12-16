use super::*;
use ae_world::Transform;
use ae_world::bevy_ecs::name::Name;
use ae_world::glam::Vec3;
use ae_world::prelude::{LightSource, MessageReader};

#[derive(Component, Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Counter {
    n: i64,
    note: String,
}

/// A folder of scripts for one test.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("ae_script_{name}_{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    /// Writes a file, its time moved on (file times can be coarse).
    fn write(&self, name: &str, text: &str, later: u64) {
        let p = self.0.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        let f = std::fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(SystemTime::now() + std::time::Duration::from_secs(later)).unwrap();
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn registry() -> Arc<SceneRegistry> {
    let mut r = SceneRegistry::new();
    r.register_default::<Counter>("Counter");
    register(&mut r);
    Arc::new(r)
}

fn sim(dir: &Dir) -> Sim {
    let mut sim = Sim::new();
    install(&mut sim, Scripts::new(&dir.0, registry()));
    sim
}

fn errors(sim: &mut Sim) -> Vec<String> {
    sim.world.resource_mut::<Scripts>().take_errors()
}

#[test]
fn hooks_run_on_entities_with_their_own_state_and_params() {
    let dir = Dir::new("hooks");
    dir.write(
        "spin.rhai",
        r#"
        fn on_start(me) { this.n = 0; this.speed = me.param("speed") ?? 10.0; }
        fn on_update(me, dt) {
            this.n += 1;
            me.turn(this.speed * dt);
            me.set("Counter", "n", this.n);
            me.set("Counter", "note", `${me.name} ${this.n}`);
        }
        "#,
        0,
    );
    let mut sim = sim(&dir);
    let fast = sim
        .world
        .spawn((
            Transform::default(),
            Name::new("fast"),
            Counter::default(),
            Script::new("spin.rhai").with("speed", 90.0),
        ))
        .id();
    let slow =
        sim.world.spawn((Transform::default(), Name::new("slow"), Counter::default(), Script::new("spin.rhai"))).id();
    for _ in 0..3 {
        sim.frame(0.1);
    }
    assert_eq!(errors(&mut sim), Vec::<String>::new());
    let c = sim.world.get::<Counter>(fast).unwrap().clone();
    assert_eq!(c.n, sim.world.get::<Counter>(slow).unwrap().n, "each its own count");
    assert!(c.n >= 3, "{c:?}");
    assert_eq!(c.note, format!("fast {}", c.n));
    let yaw = |e| bind_yaw(sim.world.get::<Transform>(e).unwrap());
    let (f, s) = (yaw(fast), yaw(slow));
    assert!((f / s - 9.0).abs() < 0.01, "a parameter each: {f} {s}");
    // Removing the script forgets its state; adding it again starts afresh.
    sim.world.entity_mut(slow).remove::<Script>();
    sim.frame(0.1);
    assert_eq!(sim.world.resource::<Scripts>().states.len(), 1);
}

fn bind_yaw(t: &Transform) -> f32 {
    let f = t.rotation * Vec3::NEG_Z;
    (-f.x).atan2(-f.z).to_degrees()
}

#[test]
fn scripts_read_and_write_any_registered_component() {
    let dir = Dir::new("components");
    dir.write(
        "lamp.rhai",
        r#"
        fn on_start(me) {
            let light = me.get("LightSource");     // #{ Point: #{ pos, color, range } }
            light.Point.range = 3;                  // an int, taken as the float it is
            light.Point.color = vec3(1.0, 0.2, 0.1);
            me.set("LightSource", light);
            me.set("LightSource", "Point.pos.1", 0.5);
            me.position = vec3(1, 2, 3);
            me.y += 1;
            if !me.has("Counter") { me.add("Counter"); }
            me.set("MeshDraw", "material.emissive", vec3(1, 0.5, 0)); // not saved at its default: added
            me.set("Counter", #{ n: 7 });           // a field left out keeps its value
            me.set("Nope", 1);                      // throws: no such component
        }
        "#,
        0,
    );
    let mut sim = sim(&dir);
    let lamp = sim
        .world
        .spawn((
            Transform::default(),
            LightSource::default(),
            ae_world::prelude::MeshDraw::new(ae_gpu3d::MeshId::from_index(0), ae_raster::Material::color(Vec3::ONE)),
            Script::new("lamp.rhai"),
        ))
        .id();
    sim.frame(0.1);
    match sim.world.get::<LightSource>(lamp).unwrap().0 {
        ae_raster::Light::Point { pos, color, range } => {
            assert_eq!(range, 3.0);
            assert_eq!(color, Vec3::new(1.0, 0.2, 0.1));
            assert_eq!(pos.y, 0.5);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(sim.world.get::<Transform>(lamp).unwrap().translation, Vec3::new(1.0, 3.0, 3.0));
    let draw = sim.world.get::<ae_world::prelude::MeshDraw>(lamp).unwrap();
    assert_eq!(draw.material.emissive, Vec3::new(1.0, 0.5, 0.0));
    assert_eq!(sim.world.get::<Counter>(lamp).unwrap(), &Counter { n: 7, note: String::new() });
    let e = errors(&mut sim);
    assert!(e.len() == 1 && e[0].contains("Nope") && e[0].contains("lamp.rhai"), "{e:?}");
}

#[test]
fn scripts_send_events_to_each_other_and_to_the_game() {
    let dir = Dir::new("events");
    dir.write(
        "bell.rhai",
        r#"
        fn on_event(me, name, value) {
            if name == "ring" { emit("rang", value * 2); }
            if name == "hush" { me.hidden = true; }
        }
        "#,
        0,
    );
    dir.write("ringer.rhai", r#"fn on_start(me) { find("bell").send("ring", 21); }"#, 0);
    let mut sim = sim(&dir);
    let bell = sim.world.spawn((Transform::default(), Name::new("bell"), Script::new("bell.rhai"))).id();
    sim.world.spawn((Transform::default(), Script::new("ringer.rhai")));

    #[derive(Resource, Default)]
    struct Heard(Vec<ScriptEvent>);
    fn hear(mut r: MessageReader<ScriptEvent>, mut heard: ResMut<Heard>) {
        heard.0.extend(r.read().cloned());
    }
    sim.world.init_resource::<Heard>();
    sim.add_update(hear.after(run_scripts));
    sim.frame(0.1);
    let heard = &sim.world.resource::<Heard>().0;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!((heard[0].entity, heard[0].name.as_str(), &heard[0].value), (Some(bell), "rang", &Val::Int(42)));

    // From the game.
    sim.world.resource_mut::<Scripts>().send(Some(bell), "hush", Val::Unit);
    sim.frame(0.1);
    assert!(sim.world.get::<ae_world::prelude::Hidden>(bell).is_some());
    assert_eq!(errors(&mut sim), Vec::<String>::new());
}

#[test]
fn scripts_reload_when_their_file_changes_keeping_their_state() {
    let dir = Dir::new("reload");
    dir.write("mover.rhai", "fn on_update(me, dt) { this.n = (this.n ?? 0) + 1; me.x = 1; }", 0);
    let mut sim = sim(&dir);
    let e = sim.world.spawn((Transform::default(), Counter::default(), Script::new("mover.rhai"))).id();
    sim.frame(0.1);
    assert_eq!(sim.world.get::<Transform>(e).unwrap().translation.x, 1.0);

    dir.write(
        "mover.rhai",
        r#"
        fn on_update(me, dt) { this.n = (this.n ?? 0) + 1; me.x = 2; me.set("Counter", "n", this.n); }
        fn on_reload(me) { me.set("Counter", "note", "reloaded"); }
        "#,
        5,
    );
    for _ in 0..8 {
        sim.frame(0.1);
    }
    assert_eq!(sim.world.get::<Transform>(e).unwrap().translation.x, 2.0, "the new version runs");
    let c = sim.world.get::<Counter>(e).unwrap().clone();
    assert_eq!(c.note, "reloaded");
    assert!(c.n >= 9, "`this` kept across the reload: {}", c.n);

    // A mistake: the last good version runs on, and the error says where.
    dir.write("mover.rhai", "fn on_update(me, dt) { me.x = ; }", 10);
    for _ in 0..8 {
        sim.frame(0.1);
    }
    let e2 = errors(&mut sim);
    assert!(e2.iter().any(|m| m.contains("mover.rhai") && m.contains("last good")), "{e2:?}");
    assert!(sim.world.get::<Counter>(e).unwrap().n > c.n, "still running");
}

#[test]
fn mods_bring_world_scripts_and_prefabs() {
    let dir = Dir::new("mods");
    // A prefab file for the mod, as an editor saves one.
    let reg = registry();
    let mut w = World::new();
    let lamp = w.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Name::new("lamp"), LightSource::default())).id();
    dir.write("mods/b_lamps/prefabs/lamp.ron", &reg.save(&reg.capture(&w, &[lamp])).unwrap(), 0);
    dir.write(
        "mods/b_lamps/place.rhai",
        r#"
        fn on_start() { this.made = place("lamp", vec3(4, 0, 0)); }
        fn on_turn() { this.made.x += 1; }
        "#,
        0,
    );
    dir.write("mods/a_first/hello.rhai", r#"fn on_start() { print("hello from a mod"); }"#, 0);
    let mut scripts = Scripts::new(&dir.0, reg);
    assert_eq!(scripts.load_mods(dir.0.join("mods")), ["a_first", "b_lamps"]);
    let mut sim = Sim::new();
    install(&mut sim, scripts);
    sim.frame(0.1);
    assert_eq!(errors(&mut sim), Vec::<String>::new());
    let mut q = sim.world.query::<(&Name, &Transform)>();
    let (_, t) = q.iter(&sim.world).find(|(n, _)| n.as_str() == "lamp").expect("spawned");
    assert_eq!(t.translation, Vec3::new(4.0, 0.5, 0.0));
    sim.turn();
    let (_, t) = q.iter(&sim.world).find(|(n, _)| n.as_str() == "lamp").unwrap();
    assert_eq!(t.translation.x, 5.0, "on_turn ran");
    assert_eq!(sim.world.resource_mut::<Scripts>().take_log(), ["hello from a mod"]);
}

#[test]
fn a_runaway_script_stops_with_an_error_and_the_rest_run_on() {
    let dir = Dir::new("runaway");
    dir.write("stuck.rhai", "fn on_update(me, dt) { loop { } }", 0);
    dir.write("fine.rhai", "fn on_update(me, dt) { me.x += 1; }", 0);
    dir.write("broken.rhai", "fn on_update(me, dt) { me.x += ; }", 0);
    let mut sim = sim(&dir);
    sim.world.spawn((Transform::default(), Script::new("stuck.rhai")));
    sim.world.spawn((Transform::default(), Script::new("broken.rhai")));
    let fine = sim.world.spawn((Transform::default(), Script::new("fine.rhai"))).id();
    sim.frame(0.1);
    sim.frame(0.1);
    assert!(sim.world.get::<Transform>(fine).unwrap().translation.x >= 2.0);
    let e = errors(&mut sim);
    assert!(e.iter().any(|m| m.contains("stuck.rhai") && m.to_lowercase().contains("operations")), "{e:?}");
    assert!(e.iter().any(|m| m.contains("broken.rhai")), "{e:?}");
}

#[test]
fn input_and_a_console() {
    let dir = Dir::new("input");
    dir.write(
        "walk.rhai",
        r#"fn on_update(me, dt) { if key_down("w") { me.z -= 1; } if key_pressed("space") { me.y += 1; } }"#,
        0,
    );
    let mut sim = sim(&dir);
    let e = sim.world.spawn((Transform::default(), Script::new("walk.rhai"))).id();
    let key = |key, state| Event::Key(ae_core::KeyEvent { key, mods: ae_core::Mods::empty(), state });
    sim.world
        .resource_mut::<ScriptInput>()
        .feed(&[key(Key::Char('W'), KeyState::Pressed), key(Key::Char(' '), KeyState::Pressed)]);
    sim.frame(0.1);
    sim.world.resource_mut::<ScriptInput>().feed(&[]);
    sim.frame(0.1);
    sim.world.resource_mut::<ScriptInput>().feed(&[key(Key::Char('w'), KeyState::Released)]);
    sim.frame(0.1);
    let t = sim.world.get::<Transform>(e).unwrap().translation;
    assert_eq!((t.y, t.z), (1.0, -2.0), "pressed once; held two frames");

    // A snippet against the world (a console).
    sim.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Name::new("door")));
    let mut scripts = sim.world.remove_resource::<Scripts>().unwrap();
    let r = scripts.eval(&mut sim.world, r#"let d = find("door"); d.x = 5; d.x * 2"#).unwrap();
    assert_eq!(r.as_float().unwrap(), 10.0);
    assert!(scripts.eval(&mut sim.world, "nope(").is_err());
}

#[test]
fn the_example_scripts_run() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/scripts");
    let mut sim = Sim::new();
    install(&mut sim, Scripts::new(root, registry()));
    let fly =
        sim.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), LightSource::default(), Script::new("firefly.rhai"))).id();
    let sentry = sim
        .world
        .spawn((
            Transform::default(),
            Name::new("sentry"),
            Script::new("sentry.rhai").with("reach", 2.0).with("speed", 4.0),
        ))
        .id();
    let (mut far, mut deepest) = (0.0f32, 0.0f32);
    for _ in 0..120 {
        sim.frame(1.0 / 30.0);
        deepest = deepest.min(sim.world.get::<Transform>(sentry).unwrap().translation.z);
        let p = sim.world.get::<Transform>(fly).unwrap().translation;
        far = far.max(p.distance(Vec3::new(0.0, 1.0, 0.0)));
        assert!(p.x.abs() <= 2.01 && p.z.abs() <= 2.01 && p.y >= 0.99 && p.y <= 1.81, "roams near home: {p:?}");
    }
    assert_eq!(errors(&mut sim), Vec::<String>::new());
    assert!(far > 0.3, "the firefly flew");
    // The sentry paced out 2 m (toward -z, where it faced) and came back.
    let z = sim.world.get::<Transform>(sentry).unwrap().translation.z;
    assert!((deepest + 2.0).abs() < 1e-3, "reached the far end: {deepest}");
    assert!(z > deepest + 0.5 && z <= 0.0, "turned back: {z}");
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Desc {
    r: f32,
    tag: String,
}

#[derive(Component, Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
enum Body {
    #[default]
    None,
    Ball(Desc),
    Pair((f32, f32)),
    Box {
        w: f32,
        h: f32,
    },
}

/// Variants of every shape go through a script and back: a newtype
/// variant holding a struct or a tuple (one value, as the inspector keeps
/// it: `Ball[0].r`), a struct variant, and a unit variant.
#[test]
fn scripts_edit_variants_of_every_shape() {
    let dir = Dir::new("variants");
    let mut r = SceneRegistry::new();
    r.register_default::<Body>("Body");
    register(&mut r);
    let mut sim = Sim::new();
    install(&mut sim, Scripts::new(&dir.0, Arc::new(r)));
    let e = sim.world.spawn(Body::Ball(Desc { r: 1.0, tag: "a".into() })).id();
    let run = |sim: &mut Sim, src: &str| {
        let mut s = sim.world.remove_resource::<Scripts>().unwrap();
        let r = s.eval(&mut sim.world, &src.replace("E", "find_all(\"x\")[0]"));
        sim.world.insert_resource(s);
        let _ = r.expect("the snippet runs");
    };
    sim.world.entity_mut(e).insert(Name::new("x"));
    run(&mut sim, r#"let b = E.get("Body"); b.Ball[0].r = 2; E.set("Body", b);"#);
    assert_eq!(sim.world.get::<Body>(e), Some(&Body::Ball(Desc { r: 2.0, tag: "a".into() })));
    run(&mut sim, r#"E.set("Body", "Ball.0.tag", "b");"#);
    assert_eq!(sim.world.get::<Body>(e), Some(&Body::Ball(Desc { r: 2.0, tag: "b".into() })));
    *sim.world.get_mut::<Body>(e).unwrap() = Body::Pair((1.0, 2.0));
    run(&mut sim, r#"let b = E.get("Body"); b.Pair[0][1] = 5; E.set("Body", b);"#);
    assert_eq!(sim.world.get::<Body>(e), Some(&Body::Pair((1.0, 5.0))));
    *sim.world.get_mut::<Body>(e).unwrap() = Body::Box { w: 1.0, h: 1.0 };
    run(&mut sim, r#"let b = E.get("Body"); b.Box.h = 3; E.set("Body", b);"#);
    assert_eq!(sim.world.get::<Body>(e), Some(&Body::Box { w: 1.0, h: 3.0 }));
    run(&mut sim, r#"E.set("Body", "None");"#);
    assert_eq!(sim.world.get::<Body>(e), Some(&Body::None));
    assert!(errors(&mut sim).is_empty());
}

/// A script asking for a giant string or array (one operation, so the
/// operation limit doesn't stop it) gets an error, not the memory.
#[test]
fn giant_values_are_refused() {
    let dir = Dir::new("giant");
    let mut sim = sim(&dir);
    let mut s = sim.world.remove_resource::<Scripts>().unwrap();
    assert!(s.eval(&mut sim.world, r#"let t = "x"; t.pad(100_000_000, 'x'); t.len"#).is_err());
    assert!(s.eval(&mut sim.world, "let a = []; a.pad(50_000_000, 0); a.len").is_err());
    assert_eq!(s.eval(&mut sim.world, r#"let t = "x"; t.pad(1000, 'x'); t.len"#).unwrap().as_int().unwrap(), 1000);
}
