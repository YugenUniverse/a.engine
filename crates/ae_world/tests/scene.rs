use ae_gpu3d::MeshId;
use ae_raster::{GlyphSetId, Light, Material, SurfaceGlyphs, TextureId};
use ae_world::Val;
use ae_world::bevy_ecs::name::Name;
use ae_world::glam::{Quat, Vec3};
use ae_world::prelude::*;

#[derive(Component, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Spin {
    rate: f32,
}

#[derive(Component, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Cargo {
    Sacks(u32),
    Empty,
}

fn registry() -> SceneRegistry {
    let mut r = SceneRegistry::new();
    r.register::<Spin>("Spin").register::<Cargo>("Cargo");
    r.name_mesh(MeshId::from_index(0), "cube").name_mesh(MeshId::from_index(1), "rod");
    r.name_glyph_set(GlyphSetId(3), "grain").name_texture(TextureId(1), "soil");
    r
}

fn find(world: &mut World, name: &str) -> Entity {
    let mut q = world.query::<(Entity, &Name)>();
    q.iter(world).find(|(_, n)| n.as_str() == name).map(|(e, _)| e).unwrap_or_else(|| panic!("no {name}"))
}

#[test]
fn a_tree_saves_and_loads_back_the_same() {
    let reg = registry();
    let mut w = World::new();
    let wood = Material {
        color: Vec3::new(0.4, 0.3, 0.2),
        texture: Some(TextureId(1)),
        glyphs: Some(SurfaceGlyphs::new(GlyphSetId(3), 0.035)),
        ..Material::default()
    };
    let cart = w
        .spawn((
            Name::new("cart"),
            Transform::from_xyz(1.0, 0.0, 2.0).with_rotation(Quat::from_rotation_y(0.5)),
            MeshDraw::new(MeshId::from_index(0), wood),
            Cargo::Sacks(3),
        ))
        .id();
    w.spawn((Name::new("wheel"), Transform::from_xyz(0.5, 0.3, 0.0), Spin { rate: 2.0 }, ChildOf(cart)));
    let lamp = w.spawn((Name::new("lamp"), Transform::from_xyz(0.0, 1.5, 0.0), ChildOf(cart), Hidden)).id();
    w.spawn((
        Transform::default(),
        LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(1.0, 0.8, 0.5), range: 6.0 }),
        ChildOf(lamp),
    ));

    let prefab = reg.capture(&w, &[cart]);
    assert_eq!(prefab.len(), 4);
    let text = reg.save(&prefab).unwrap();
    // Ids are written by name, not number.
    assert!(text.contains("\"cube\"") && text.contains("\"grain\"") && text.contains("\"soil\""), "{text}");
    assert!(text.contains("\"Spin\"") && text.contains("Sacks(3)"), "{text}");

    let back = reg.load(&text).unwrap();
    assert_eq!(reg.save(&back).unwrap(), text, "saving what was loaded gives the same file");

    let mut w2 = World::new();
    let roots = back.spawn(&mut w2);
    assert_eq!(roots.len(), 1);
    let cart2 = find(&mut w2, "cart");
    assert_eq!(w2.get::<MeshDraw>(cart2), w.get::<MeshDraw>(cart));
    assert_eq!(w2.get::<Transform>(cart2), w.get::<Transform>(cart));
    assert_eq!(w2.get::<Cargo>(cart2), Some(&Cargo::Sacks(3)));
    let wheel = find(&mut w2, "wheel");
    assert_eq!(w2.get::<ChildOf>(wheel).map(|c| c.parent()), Some(cart2));
    assert_eq!(w2.get::<Spin>(wheel), Some(&Spin { rate: 2.0 }));
    let lamp2 = find(&mut w2, "lamp");
    assert!(w2.get::<Hidden>(lamp2).is_some());
    assert_eq!(w2.get::<Children>(lamp2).map(|c| c.len()), Some(1));
}

#[test]
fn a_hand_written_file_leaves_out_what_it_does_not_need() {
    let reg = registry();
    let text = r#"
        // A lamp post: a rod with a light on top.
        (entities: [
            (
                name: "post",
                transform: (translation: (2.0, 0.0, -1.0)),
                components: {
                    "MeshDraw": (mesh: "rod", material: (color: (0.3, 0.3, 0.3), texture: "soil")),
                    "Spin": (rate: 1.5),
                    "Cargo": Empty,
                },
                children: [
                    (transform: (translation: (0.0, 2.0, 0.0)),
                     components: { "LightSource": Point(pos: (0.0, 0.0, 0.0), color: (1.0, 0.8, 0.5), range: 6.0) }),
                ],
            ),
        ])
    "#;
    let prefab = reg.load(text).unwrap();
    let mut w = World::new();
    prefab.spawn(&mut w);
    let post = find(&mut w, "post");
    let m = w.get::<MeshDraw>(post).unwrap();
    assert_eq!(m.mesh, MeshId::from_index(1));
    assert_eq!(m.material.texture, Some(TextureId(1)));
    assert_eq!(m.material.specular, Material::default().specular, "fields left out take defaults");
    assert_eq!(w.get::<Transform>(post).unwrap().scale, Vec3::ONE);
    assert_eq!(w.get::<Cargo>(post), Some(&Cargo::Empty));
}

#[test]
fn copies_spawn_where_they_are_placed() {
    let reg = registry();
    let text = r#"(entities: [(name: "crate", transform: (translation: (0.0, 0.5, 0.0)), children: [(name: "lid", transform: (translation: (0.0, 0.5, 0.0)))])])"#;
    let prefab = reg.load(text).unwrap();
    let mut sim = Sim::new();
    let a = prefab.spawn_at(&mut sim.world, Transform::from_xyz(10.0, 0.0, 0.0))[0];
    let b = prefab
        .spawn_at(&mut sim.world, Transform::from_xyz(0.0, 0.0, 5.0).with_rotation(Quat::from_rotation_y(1.0)))[0];
    sim.propagate();
    fn at_of(sim: &Sim, e: Entity) -> Vec3 {
        sim.world.get::<GlobalTransform>(e).unwrap().translation()
    }
    let at = |e: Entity| at_of(&sim, e);
    assert!((at(a) - Vec3::new(10.0, 0.5, 0.0)).length() < 1e-5);
    assert!((at(b) - Vec3::new(0.0, 0.5, 5.0)).length() < 1e-5);
    let lid = sim.world.get::<Children>(a).unwrap()[0];
    assert!((at(lid) - Vec3::new(10.0, 1.0, 0.0)).length() < 1e-5);
    // Under a parent.
    let cart = sim.world.spawn(Transform::from_xyz(0.0, 2.0, 0.0)).id();
    let c = prefab.spawn_under(&mut sim.world, cart)[0];
    sim.propagate();
    assert!((at_of(&sim, c) - Vec3::new(0.0, 2.5, 0.0)).length() < 1e-5);
}

#[test]
fn the_whole_world_saves_as_a_scene() {
    let reg = registry();
    let mut w = World::new();
    let a = w.spawn((Name::new("a"), Transform::default())).id();
    w.spawn((Name::new("b"), Transform::default(), ChildOf(a)));
    w.spawn((Name::new("c"), Transform::from_xyz(1.0, 0.0, 0.0)));
    w.spawn(Spin { rate: 1.0 }); // no transform: not part of the scene
    let scene = reg.capture_world(&mut w);
    assert_eq!(scene.len(), 3);
    let text = reg.save(&scene).unwrap();
    assert!(text.find("\"a\"").unwrap() < text.find("\"c\"").unwrap(), "roots in spawn order");
}

#[test]
fn mistakes_say_what_and_where() {
    let reg = registry();
    let e = reg.load(r#"(entities: [(components: { "Wobble": () })])"#).unwrap_err();
    assert!(e.0.contains("Wobble") && e.0.contains("Spin"), "{e}");
    let e = reg.load(r#"(entities: [(components: { "MeshDraw": (mesh: "barrel") })])"#).unwrap_err();
    assert!(e.0.contains("barrel"), "{e}");
    let e = reg.load("(entities: [(\n  nmae: \"x\")])").unwrap_err();
    assert!(e.0.contains("nmae") && e.0.contains('2'), "{e}");
}

#[test]
fn components_are_inspected_and_edited_as_values() {
    let mut reg = registry();
    reg.register_default::<Hidden>("Hidden");
    let mut w = World::new();
    let wood = Material {
        color: Vec3::new(0.4, 0.3, 0.2),
        glyphs: Some(SurfaceGlyphs::new(GlyphSetId(3), 0.035)),
        ..Material::default()
    };
    let cart = w
        .spawn((
            Transform::default(),
            MeshDraw::new(MeshId::from_index(0), wood),
            Cargo::Sacks(3),
            Spin { rate: 2.0 },
            LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(1.0, 0.8, 0.5), range: 6.0 }),
        ))
        .id();
    let all = reg.inspect(&w, cart);
    let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["MeshDraw", "LightSource", "Spin", "Cargo"]);
    // Fields by name, ids by their names, enum variants by theirs.
    let mesh = &all[0].1;
    assert_eq!(mesh.at("mesh"), Some(&Val::Str("cube".into())));
    assert_eq!(mesh.at("material.glyphs.set"), Some(&Val::Str("grain".into())));
    assert_eq!(mesh.at("material.color.1").and_then(Val::as_f64), Some(0.3));
    let light = &all[1].1;
    assert!(matches!(light, Val::Variant(n, _) if n == "Point"), "{light:?}");
    assert_eq!(light.at("range").and_then(Val::as_f64), Some(6.0));
    assert_eq!(all[3].1, Val::Variant("Sacks".into(), Box::new(Val::Int(3))));
    // Edit and write back.
    let mut mesh = mesh.clone();
    mesh.at_mut("material.color.0").unwrap().set_number(0.9);
    *mesh.at_mut("mesh").unwrap() = Val::Str("rod".into());
    reg.apply(&mut w, cart, "MeshDraw", &mesh).unwrap();
    let m = w.get::<MeshDraw>(cart).unwrap();
    assert_eq!((m.mesh, m.material.color.x), (MeshId::from_index(1), 0.9));
    let mut light = light.clone();
    light.at_mut("range").unwrap().set_number(9.0);
    reg.apply(&mut w, cart, "LightSource", &light).unwrap();
    assert!(matches!(w.get::<LightSource>(cart).unwrap().0, Light::Point { range: 9.0, .. }));
    reg.apply(&mut w, cart, "Cargo", &Val::Variant("Empty".into(), Box::new(Val::Unit))).unwrap();
    assert_eq!(w.get::<Cargo>(cart), Some(&Cargo::Empty));
    // A wrong value says what and where.
    let err = reg.apply(&mut w, cart, "Spin", &Val::Struct(vec![("rate".into(), Val::Str("fast".into()))]));
    assert!(err.unwrap_err().0.contains("Spin"));
    // Added from its default, removed.
    assert!(reg.has_default("Hidden") && !reg.has_default("Spin"));
    let hidden = reg.default_val("Hidden").unwrap();
    reg.apply(&mut w, cart, "Hidden", &hidden).unwrap();
    assert!(w.get::<Hidden>(cart).is_some());
    reg.remove(&mut w, cart, "Spin");
    assert!(w.get::<Spin>(cart).is_none());
    // The RON a value writes reads back the same.
    for (name, v) in reg.inspect(&w, cart) {
        let again = reg.inspect_one(&w, cart, &name).unwrap();
        assert_eq!(v, again);
        reg.apply(&mut w, cart, &name, &v).unwrap();
        assert_eq!(reg.inspect_one(&w, cart, &name).unwrap(), v, "{name}: {}", v.to_ron());
    }
}

/// Enum variants holding one value of any shape (a tuple, a struct, a
/// list, an option) write RON that reads back: an inspector can edit them.
#[test]
fn variants_of_every_shape_go_through_the_inspector() {
    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Spot {
        x: f32,
        y: f32,
    }
    #[derive(Component, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    enum Shape {
        Pair((f32, f32)),
        At(Spot),
        Path(Vec<u8>),
        Maybe(Option<u8>),
        Two(u8, u8),
    }
    let mut reg = SceneRegistry::new();
    reg.register::<Shape>("Shape");
    let mut w = World::new();
    for shape in [
        Shape::Pair((1.0, 2.0)),
        Shape::At(Spot { x: 3.0, y: 4.0 }),
        Shape::Path(vec![1, 2]),
        Shape::Maybe(Some(5)),
        Shape::Two(6, 7),
    ] {
        let e = w.spawn((Transform::default(), shape.clone())).id();
        let v = reg.inspect_one(&w, e, "Shape").unwrap();
        w.entity_mut(e).remove::<Shape>();
        reg.apply(&mut w, e, "Shape", &v).unwrap_or_else(|err| panic!("{shape:?} as {}: {err}", v.to_ron()));
        assert_eq!(w.get::<Shape>(e), Some(&shape));
        // And through a saved scene.
        let text = reg.save(&reg.capture(&w, &[e])).unwrap();
        let mut back = World::new();
        let e2 = reg.load(&text).unwrap().spawn(&mut back)[0];
        assert_eq!(back.get::<Shape>(e2), Some(&shape), "{text}");
    }
}
