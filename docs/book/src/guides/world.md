# World and entities

The 3D games keep their things in a world: entities with components, run
by systems. a.engine uses `bevy_ecs` for this and adds what a game needs
around it: transforms with parents, fixed-step time, scenes saved as text,
and drawing.

## A sim

`Sim` holds the world and runs its systems. Fixed systems run at a steady
rate (60 a second by default) however fast frames come, so the game plays
the same on every machine. `Interpolated` smooths what is drawn between
steps.

<!-- from: crates/ae_world/src/lib.rs -->
```rust
let mut sim = Sim::new();
sim.add_fixed(movement);
let cart = sim.world.spawn((Transform::default(), Velocity(Vec3::X), Interpolated::default())).id();
let lamp = sim.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), ChildOf(cart))).id();
for _ in 0..30 {
    sim.frame(1.0 / 60.0); // half a second of 60 fps frames
}
```

`ChildOf` makes a hierarchy: the lamp moves with the cart.
`GlobalTransform` is where an entity ends up.

A turn-based game calls `sim.turn()` when the player acts, and systems
added with `add_turn` run then.

## Drawing it

`draw_world(&mut sim.world, gpu)` draws, in one call, each entity with:

- `MeshDraw`: a mesh in a material;
- `ModelDraw`: a glTF model, posed by an `Animator`;
- `AsciiSpriteDraw`: ASCII art in the world, facing the camera or placed;
- `ParticleSource`: GPU particles;
- `SpriteFieldDraw`: a field of glyph strokes, such as grass;
- `LightSource`: a light;
- `FieldPusher`: pushes the grass or water where it goes.

`Hidden` hides an entity and its children. `Environment` (background,
fog, sunlight) comes from the area's file, and `env.apply(gpu)` uses it.

## Scenes and prefabs

A `Prefab` is a tree of entities kept outside any world, saved as RON:

<!-- from: crates/ae_world/src/scene.rs -->
```rust
//! (entities: [
//!     (
//!         name: "lamp post",
//!         transform: (translation: (2.0, 0.0, -1.0)),
//!         components: {
//!             "MeshDraw": (mesh: "rod", material: (color: (0.3, 0.3, 0.3))),
//!             "Spin": (rate: 1.5),
//!         },
```

Only components the `SceneRegistry` knows are saved. Register your own
with `registry.register::<Spin>("Spin")`. The editor (`ae_editor`) opens
these files, and the hollow's area (`assets/scenes/hollow.ron`)
is one: press F1 in `hollow` to edit it while it runs.

`registry.capture_world(&mut world)` makes a prefab of a whole world and
`registry.save(&prefab)` makes the RON text, which is how a save keeps
entities.

## Streaming

For a big world, `aengine::world::stream` loads the cells near the
camera on worker threads and drops the far ones. See `examples/expanse.rs`.
