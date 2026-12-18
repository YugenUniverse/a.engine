//! Large worlds: the spatial index and streamed terrain.

use std::sync::Arc;

use ae_gpu3d::Gpu3D;
use ae_raster::glam::{IVec2, Vec3};
use ae_raster::{HeightField, Material};
use ae_world::prelude::*;
use ae_world::{ChunkLod, TerrainChunk, TerrainStream};

#[test]
fn the_index_finds_what_is_near_and_follows_it() {
    let mut sim = Sim::new();
    sim.world.insert_resource(SpatialIndex::new(10.0));
    let a = sim.world.spawn((Transform::from_xyz(1.0, 0.0, 1.0), Indexed)).id();
    let b = sim.world.spawn((Transform::from_xyz(25.0, 0.0, 0.0), Indexed)).id();
    let c = sim.world.spawn((Transform::from_xyz(-4.0, 0.0, 3.0), Indexed)).id();
    sim.world.spawn(Transform::from_xyz(0.5, 0.0, 0.0)); // not indexed
    // A child: indexed where it is in the world.
    let parent = sim.world.spawn(Transform::from_xyz(100.0, 0.0, 0.0)).id();
    let d = sim.world.spawn((Transform::from_xyz(2.0, 0.0, 0.0), Indexed, ChildOf(parent))).id();
    sim.frame(1.0 / 60.0);
    let index = sim.world.resource::<SpatialIndex>();
    assert_eq!(index.len(), 4);
    let near: Vec<Entity> = index.within(Vec3::ZERO, 6.0).into_iter().map(|(e, _)| e).collect();
    assert_eq!(near, vec![a, c], "nearest first");
    assert_eq!(index.nearest(Vec3::new(100.0, 0.0, 0.0), 5.0, 1)[0].0, d);

    // Moves are followed; despawns leave.
    sim.world.get_mut::<Transform>(b).unwrap().translation = Vec3::new(2.0, 0.0, -1.0);
    sim.world.despawn(a);
    sim.frame(1.0 / 60.0);
    let index = sim.world.resource::<SpatialIndex>();
    let near: Vec<Entity> = index.within(Vec3::ZERO, 6.0).into_iter().map(|(e, _)| e).collect();
    assert_eq!(near, vec![b, c]);
    assert_eq!(index.len(), 3);

    // Indexed added later, without moving: found too.
    let e = sim.world.spawn(Transform::from_xyz(0.0, 0.0, 0.5)).id();
    sim.frame(1.0 / 60.0);
    sim.world.entity_mut(e).insert(Indexed);
    sim.frame(1.0 / 60.0);
    assert_eq!(sim.world.resource::<SpatialIndex>().within(Vec3::ZERO, 1.0)[0].0, e);
}

fn chunks(w: &mut World) -> Vec<TerrainChunk> {
    w.query::<&TerrainChunk>().iter(w).copied().collect()
}

/// Run the stream until the workers have built everything it wants.
fn settle(stream: &mut TerrainStream, w: &mut World, g: &mut Gpu3D, focus: Vec3) {
    for _ in 0..2000 {
        let s = stream.update(w, g, focus);
        if s.building == 0 && s.uploaded == 0 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("the stream never settled");
}

#[test]
fn terrain_streams_around_the_focus() {
    let ctx = match ae_render::gpu::headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping stream test: {e}");
            return;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let hills: Arc<dyn HeightField> = Arc::new(|x: f32, z: f32| (x * 0.05).sin() * 4.0 + (z * 0.07).cos() * 3.0);
    let mut stream = TerrainStream::new(hills, 16.0, Material::default()).populate(|w, parent, key| {
        w.spawn((Transform::from_xyz(key.x as f32 * 16.0 + 8.0, 0.0, key.y as f32 * 16.0 + 8.0), ChildOf(parent)));
    });
    stream.lods = vec![ChunkLod { within: 20.0, div: 16 }, ChunkLod { within: 60.0, div: 4 }];
    stream.populate_within = 10.0;
    stream.uploads_per_frame = 100;
    let mut w = World::new();

    settle(&mut stream, &mut w, &mut g, Vec3::ZERO);
    let loaded = chunks(&mut w);
    // Every chunk within 60 m, each at the detail for its distance.
    let expect = |key: IVec2| {
        let lo = key.as_vec2() * 16.0;
        let d = (ae_raster::glam::Vec2::ZERO.clamp(lo, lo + 16.0) - ae_raster::glam::Vec2::ZERO).length();
        (d <= 60.0).then_some(if d <= 20.0 { 0 } else { 1 })
    };
    for c in &loaded {
        assert_eq!(Some(c.lod), expect(c.key), "{c:?}");
    }
    let n = (-5..5).flat_map(|z| (-5..5).map(move |x| IVec2::new(x, z))).filter(|k| expect(*k).is_some()).count();
    assert_eq!(loaded.len(), n);
    // The ground is the stream's field, for things standing on it.
    assert!(
        (w.resource::<Terrain>().height_at(3.0, 4.0) - ((0.15f32).sin() * 4.0 + (0.28f32).cos() * 3.0)).abs() < 1e-5
    );
    // Content in the four chunks round the focus.
    let content =
        w.query_filtered::<Entity, (With<Transform>, Without<TerrainChunk>, With<ChildOf>)>().iter(&w).count();
    assert!(content >= 4, "{content}");

    // Move far: what's behind goes (and its content), the new ground comes.
    let away = Vec3::new(500.0, 0.0, 0.0);
    settle(&mut stream, &mut w, &mut g, away);
    let loaded = chunks(&mut w);
    assert!(loaded.iter().all(|c| (c.key.as_vec2() * 16.0 - ae_raster::glam::Vec2::new(500.0, 0.0)).length() < 100.0));
    assert_eq!(loaded.len(), n);
    // (Content parents sit at the origin; the content itself in its chunk.)
    let stray = w
        .query_filtered::<&Transform, Without<TerrainChunk>>()
        .iter(&w)
        .filter(|t| t.translation != Vec3::ZERO && t.translation.x < 100.0)
        .count();
    assert_eq!(stray, 0, "content left behind");

    // Drawn: chunks near the camera, culled behind it.
    g.fit_pixels(ae_core::Rect::new(0, 0, 80, 25), (320, 200));
    g.camera = ae_raster::Camera3D::looking_at(away + Vec3::Y * 20.0, away + Vec3::new(30.0, 0.0, 0.0), 60.0);
    g.begin(Vec3::ZERO);
    draw_world(&mut w, &mut g);
    g.render_layer();
    assert!(g.stats.instances > 0 && g.stats.culled > 0, "{:?}", g.stats);
}

/// Settings changed after the stream starts take effect: chunks are built
/// at the new size (the workers sample only inside them), and fewer
/// detail levels don't panic on chunks loaded at a level now gone.
#[test]
fn stream_settings_can_change_while_it_runs() {
    let ctx = match ae_render::gpu::headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping stream test: {e}");
            return;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let widest = Arc::new(std::sync::Mutex::new(0.0f32));
    let seen = widest.clone();
    let field: Arc<dyn HeightField> = Arc::new(move |x: f32, _z: f32| {
        let mut w = seen.lock().unwrap();
        *w = w.max(x.abs());
        0.0
    });
    let mut stream = TerrainStream::new(field, 16.0, Material::default());
    stream.lods =
        vec![ChunkLod { within: 20.0, div: 4 }, ChunkLod { within: 40.0, div: 2 }, ChunkLod { within: 60.0, div: 1 }];
    stream.uploads_per_frame = 100;
    let mut w = World::new();
    settle(&mut stream, &mut w, &mut g, Vec3::ZERO);
    assert!(chunks(&mut w).iter().any(|c| c.lod == 2));

    // One level only, and smaller chunks, far from the old ones.
    stream.lods = vec![ChunkLod { within: 10.0, div: 4 }];
    stream.chunk_size = 4.0;
    let focus = Vec3::new(1000.0, 0.0, 0.0);
    *widest.lock().unwrap() = 0.0;
    settle(&mut stream, &mut w, &mut g, focus);
    // Chunks within 10 m of x = 1000, 4 m wide: x from 988 to 1012.
    let max = *widest.lock().unwrap();
    // (A little past the edge for normals.)
    assert!(max > 1000.0 && max <= 1012.5, "sampled out to x = {max}");
    assert!(chunks(&mut w).iter().all(|c| c.lod == 0));
}

/// A height field that panics in places (a game's bug) costs those chunks,
/// not the stream: the workers live on, the rest loads, it settles, and
/// the failed chunks are counted and not built again and again.
#[test]
fn a_panicking_height_field_costs_its_chunks_not_the_stream() {
    let ctx = match ae_render::gpu::headless_context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipping stream test: {e}");
            return;
        }
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let field: Arc<dyn HeightField> = Arc::new(|x: f32, _z: f32| {
        if x > 20.0 {
            panic!("no ground out here");
        }
        0.0
    });
    let mut stream = TerrainStream::new(field, 16.0, Material::default());
    stream.lods = vec![ChunkLod { within: 60.0, div: 2 }];
    stream.uploads_per_frame = 100;
    let mut w = World::new();
    settle(&mut stream, &mut w, &mut g, Vec3::ZERO);
    let s = stream.update(&mut w, &mut g, Vec3::ZERO);
    assert!(s.failed > 0, "{s:?}");
    assert!(s.loaded > 0 && s.building == 0, "{s:?}");
    // Every chunk west of the bad ground loaded.
    assert!(chunks(&mut w).iter().filter(|c| c.key.x < 0).count() >= 8);
    // Not tried again: still the same failures a while later.
    for _ in 0..20 {
        stream.update(&mut w, &mut g, Vec3::ZERO);
    }
    assert_eq!(stream.update(&mut w, &mut g, Vec3::ZERO).failed, s.failed);
}
