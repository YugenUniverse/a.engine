//! The hollow's first draft, made once with the editor's parts, palette
//! and ground brushes and saved as `assets/scenes/hollow.ron`. From then
//! on the file is the area: open it in ae_editor, change it, save; the
//! game picks it up (even while running).
//!
//!     cargo test --release --example hollow make_the_area -- --ignored
//!
//! (This overwrites the file: edits made in the editor would be lost.)

use super::*;
use aengine::raster::{Fog, glam::Vec3};
use aengine::world::bevy_ecs::world::World;
use aengine::world::prelude::Environment;
use aengine::world::{CameraKey, CameraTrack};

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The ground's shape: a bowl walled by a steep rim, with a narrow cut
/// north through it (where the gate stands).
fn land(x: f32, z: f32) -> f32 {
    let floor = (x * 0.31).sin() * (z * 0.27).cos() * 0.35 + ((x - z) * 0.13).sin() * 0.25;
    let r = (x * x + z * z).sqrt();
    let rim = smoothstep(12.8, 15.0, r) * (4.6 + (x * 0.7).sin() * 0.5 + (z * 0.9).cos() * 0.4);
    // The cut: a floor 3.2 m wide, walls rising 5 m in 0.6 m.
    let cut = smoothstep(1.6, 2.2, x.abs());
    let into = smoothstep(-9.0, -10.5, z);
    floor + rim * (1.0 - into + into * cut)
}

pub fn build(parts: &Parts, reg: &SceneRegistry) -> World {
    let p = *parts;
    let mut w = World::new();
    let palette = p.palette(reg);
    let item = |name: &str| &palette.iter().find(|i| i.name == name).expect("in the palette").prefab;

    // The ground, shaped and painted with the editor's brushes.
    let mut ground = TerrainPatch::flat(40.0, 81, p.ground());
    let n = ground.resolution as usize;
    let step = ground.step();
    for j in 0..n {
        for i in 0..n {
            ground.heights[j * n + i] = land(i as f32 * step - 20.0, j as f32 * step - 20.0);
        }
    }
    ground.smooth(0.0, -14.0, 1.2, 0.3);
    // Rock on the rim and in the cut, a dirt path from the start to the
    // gate, sand round the lanterns.
    for j in 0..n {
        for i in 0..n {
            let (x, z) = (i as f32 * step - 20.0, j as f32 * step - 20.0);
            let h = ground.heights[j * n + i];
            if h > 1.6 {
                ground.paint(x, z, step * 0.8, 2, ((h - 1.6) / 1.5).min(1.0));
            }
        }
    }
    for k in 0..60 {
        let t = k as f32 / 59.0;
        let z = 10.5 - t * 28.0;
        let x = (t * 7.0).sin() * 1.4 * (1.0 - smoothstep(0.5, 0.75, t));
        ground.paint(x, z, 1.1, 1, 0.9);
    }
    let lanterns = [(-9.0, 3.0), (9.5, -0.5), (-6.0, -9.0)];
    for (x, z) in lanterns {
        ground.paint(x, z, 1.8, 3, 1.0);
    }
    let on = |x: f32, z: f32| Vec3::new(x, ground.height_at(x, z), z);
    w.spawn((Transform::default(), Name::new("ground"), ground.clone()));

    // Night: dim blue, a low cold moon, fog in the hollow.
    w.spawn((
        Transform::default(),
        Name::new("night"),
        Environment {
            ambient: Vec3::new(0.07, 0.08, 0.13),
            background: Vec3::new(0.008, 0.01, 0.025),
            fog: Some(Fog { color: Vec3::new(0.02, 0.025, 0.05), density: 0.035, start: 12.0 }),
        },
    ));
    w.spawn((
        Transform::default(),
        Name::new("moon"),
        LightSource(Light::Directional { dir: Vec3::new(0.35, -0.8, 0.45), color: Vec3::new(0.35, 0.4, 0.6) }),
    ));
    w.spawn((Transform::from_translation(on(0.0, 10.5)), Name::new("start")));

    // The shrine lanterns: a stone base, a cold flame that lights.
    for (i, (x, z)) in lanterns.into_iter().enumerate() {
        let root = w
            .spawn((
                Transform::from_translation(on(x, z)),
                Name::new(format!("lantern {}", i + 1)),
                Script::new("lantern.rhai"),
            ))
            .id();
        w.spawn((
            Transform::from_xyz(0.0, 0.5, 0.0).with_scale(Vec3::new(0.8, 0.5, 0.8)),
            Name::new("base"),
            MeshDraw::new(p.pillar, mat(Vec3::new(0.72, 0.7, 0.66), p.stones, 0.08)),
            Solid::default(),
            ChildOf(root),
        ));
        w.spawn((
            Transform::from_xyz(0.0, 1.25, 0.0).with_scale(Vec3::splat(0.3)),
            Name::new("flame"),
            MeshDraw::new(
                p.ball,
                Material { emissive: Vec3::new(0.05, 0.07, 0.12), ..mat(Vec3::new(0.4, 0.45, 0.6), p.letters, 0.05) },
            ),
            LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(0.1, 0.12, 0.2), range: 1.5 }),
            ChildOf(root),
        ));
    }

    // The gate in the cut, between two pillars.
    let gz = -14.5;
    for x in [-1.9, 1.9] {
        w.spawn((
            Transform::from_translation(on(x, gz) + Vec3::Y * 1.4).with_scale(Vec3::new(1.0, 1.4, 1.0)),
            Name::new("gate pillar"),
            MeshDraw::new(p.pillar, mat(Vec3::new(0.78, 0.76, 0.7), p.stones, 0.1)),
            Solid::default(),
        ));
    }
    w.spawn((
        Transform::from_translation(on(0.0, gz) + Vec3::Y * 1.2).with_scale(Vec3::new(3.6, 2.4, 0.3)),
        Name::new("gate"),
        MeshDraw::new(p.cube, mat(Vec3::new(0.55, 0.36, 0.2), p.letters, 0.09)),
        Solid::default(),
        Script::new("gate.rhai").with("needs", 3.0),
    ));
    // The way out: a slow ring past the gate.
    let out = w
        .spawn((
            Transform::from_translation(on(0.0, -17.5) + Vec3::Y * 1.1),
            Name::new("way out"),
            MeshDraw::new(
                p.ring,
                Material { emissive: Vec3::new(0.25, 0.5, 0.45), ..mat(Vec3::new(0.5, 0.95, 0.85), p.letters, 0.07) },
            ),
            ae_editor::parts::Spin { speed: 40.0 },
            Script::new("exit.rhai"),
        ))
        .id();
    w.spawn((
        Transform::default(),
        Name::new("glow"),
        LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(0.3, 0.7, 0.6), range: 4.0 }),
        ChildOf(out),
    ));

    // The sentry, pacing across the way to the gate.
    w.spawn((
        Transform::from_translation(on(-7.0, -4.0) + Vec3::Y * 0.6)
            .with_rotation(Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2))
            .with_scale(Vec3::new(0.5, 1.2, 0.5)),
        Name::new("sentry"),
        MeshDraw::new(p.cube, mat(Vec3::new(0.8, 0.28, 0.25), p.letters, 0.08)),
        Script::new("sentry.rhai").with("reach", 10.0).with("speed", 1.3).with("sight", 4.5),
    ));
    // A light on the sentry, so it's seen coming.
    let sentry = {
        let mut q = w.query::<(Entity, &Name)>();
        q.iter(&w).find(|(_, n)| n.as_str() == "sentry").unwrap().0
    };
    w.spawn((
        Transform::from_xyz(0.0, 0.6, -0.6),
        Name::new("eye"),
        LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::new(0.9, 0.3, 0.2), range: 4.5 }),
        ChildOf(sentry),
    ));

    // Trees round the bowl's edge, bushes, boulders and stones (placed as
    // the editor's place and scatter tools do), fireflies.
    let mut rng = aengine::core::Rng::new(11);
    let clear = |x: f32, z: f32| {
        let path = x.abs() < 2.6 && z < 11.0;
        let near_lantern = lanterns.iter().any(|&(lx, lz)| (x - lx).hypot(z - lz) < 2.4);
        !path && !near_lantern && (x - 0.0).hypot(z - 10.5) > 2.0
    };
    let mut placed = 0;
    while placed < 16 {
        let a = rng.range_f32(0.0, std::f32::consts::TAU);
        let r = rng.range_f32(10.0, 12.3);
        let (x, z) = (a.cos() * r, a.sin() * r);
        if !clear(x, z) || (z < -8.0 && x.abs() < 4.0) {
            continue;
        }
        let s = rng.range_f32(0.8, 1.3);
        let t = Transform::from_translation(on(x, z))
            .with_rotation(Quat::from_rotation_y(rng.range_f32(0.0, 6.28)))
            .with_scale(Vec3::splat(s));
        item("tree").spawn_at(&mut w, t);
        placed += 1;
    }
    for (name, count, lo, hi) in [("bush", 14, 3.0, 12.0), ("boulder", 8, 4.0, 12.5), ("stone", 22, 2.0, 12.5)] {
        let mut placed = 0;
        while placed < count {
            let a = rng.range_f32(0.0, std::f32::consts::TAU);
            let r = rng.range_f32(lo, hi);
            let (x, z) = (a.cos() * r, a.sin() * r);
            if !clear(x, z) {
                continue;
            }
            let s = rng.range_f32(0.7, 1.4);
            let t = Transform::from_translation(on(x, z))
                .with_rotation(Quat::from_rotation_y(rng.range_f32(0.0, 6.28)))
                .with_scale(Vec3::splat(s));
            item(name).spawn_at(&mut w, t);
            placed += 1;
        }
    }
    for (x, z) in [(-8.0, 5.0), (-10.0, 1.5), (8.0, 1.0), (10.5, -2.0), (-4.5, -8.0), (3.0, 6.0)] {
        item("firefly").spawn_at(&mut w, Transform::from_translation(on(x, z)));
    }

    // The intro: from high over the rim down behind the start.
    let track = w.spawn((Transform::default(), Name::new("intro"), CameraTrack { looped: None })).id();
    let shots = [
        (0.0, Vec3::new(0.0, 14.0, -26.0), Vec3::new(0.0, 0.0, -6.0)),
        (4.0, Vec3::new(-15.0, 9.0, -6.0), Vec3::new(-3.0, 0.5, -2.0)),
        (8.0, Vec3::new(-9.0, 6.0, 15.0), Vec3::new(0.0, 0.5, 2.0)),
        (11.0, Vec3::new(0.0, 4.2, 17.0), Vec3::new(0.0, 1.0, 9.0)),
    ];
    for (i, (time, at, look)) in shots.into_iter().enumerate() {
        let cam = Camera3D::looking_at(at, look, 55.0);
        let (key, t) = CameraKey::from_camera(&cam, time, (look - at).length());
        w.spawn((t, key, Name::new(format!("shot {}", i + 1)), ChildOf(track)));
    }
    w
}

#[test]
#[ignore]
fn make_the_area() {
    let parts = Parts::unloaded();
    let reg = parts.registry();
    let mut w = build(&parts, &reg);
    let prefab = reg.capture_world(&mut w);
    reg.save_file(&prefab, area()).expect("saved");
    println!("{}: {} entities", area().display(), prefab.len());
}
