//! The land: its height, the trail and the ruin, the world built on it
//! (ECS entities: ground, stones, posts, lanterns, the wolf), the sky.

use super::*;

/// The land: a meadow rolling gently, rising to a flat hilltop, with a
/// higher ridge behind and far hills all round for a skyline.
pub(crate) fn land(x: f32, z: f32) -> f32 {
    let p = Vec2::new(x, z);
    let hill = HILL * (1.0 - smoothstep(TOP, FOOT, p.distance(RUIN)));
    let ridge = 7.5 * (-(Vec2::new((x + 10.0) * 0.6, z + 25.0)).length_squared() / 90.0).exp();
    // Far hills: a broken ring rising beyond the valley.
    let a = (z + 6.0).atan2(x);
    let far = smoothstep(36.0, 58.0, p.distance(Vec2::new(0.0, -6.0)))
        * (9.0 + 4.0 * (a * 3.0).sin() + 2.5 * (a * 7.0 + 1.0).sin() + 1.2 * (a * 13.0).cos());
    let flat = smoothstep(TOP, TOP + 3.0, p.distance(RUIN));
    let roll = 0.35 * (x * 0.4 + 1.0).sin() * (z * 0.33).cos() + 0.12 * (x * 1.1).cos() * (z * 0.9 + 2.0).sin();
    // The hilltop stays flat; the rest rolls.
    hill + (ridge + roll) * flat + far
}

/// How high a camera at `eye` must be to see `target` over the ground
/// (`margin` above every point between).
pub(crate) fn clear_height(land: &Heightmap, target: Vec3, eye: Vec3, margin: f32) -> f32 {
    let mut need = land.height_at(eye.x, eye.z) + margin;
    for k in 1..=24 {
        let f = k as f32 / 24.0;
        let p = target.lerp(eye, f);
        let ground = land.height_at(p.x, p.z) + margin;
        // The line from the target through this point must pass above it.
        need = need.max(target.y + (ground - target.y) / f);
    }
    need
}

/// Distance from `p` to the trail.
/// What's underfoot at `at` (for `who`, passed through): a tagged
/// collider's surface (the ruin's stone, the posts' wood), else the land:
/// the trail's dirt, or grass.
pub(crate) fn surface_of(world: &aengine::world::bevy_ecs::world::World, at: Vec3, who: Entity) -> &'static str {
    match surface_under(world, at, &[who]) {
        Some((_, Some(s))) => s.0,
        _ if trail_distance(Vec2::new(at.x, at.z)) < 0.45 => Surface::DIRT.0,
        _ => Surface::GRASS.0,
    }
}

pub(crate) fn trail_distance(p: Vec2) -> f32 {
    (0..TRAIL.len())
        .map(|i| {
            let (a, b) = (TRAIL[i], TRAIL[(i + 1) % TRAIL.len()]);
            let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            p.distance(a + (b - a) * t)
        })
        .fold(f32::MAX, f32::min)
}

pub(crate) fn pillar_at(i: usize) -> Vec2 {
    let a = i as f32 / PILLARS.len() as f32 * TAU;
    RUIN + Vec2::new(a.cos(), a.sin()) * RING
}

/// The ruin's stone, 2 m across (placed by world position): courses of
/// blocks, each its own shade with dark joints, and patches of moss.
pub(crate) fn moss_texture() -> Texture {
    let blocks = aengine::raster::texgen::bricks(256, 8, 4);
    Texture::from_fn(256, 256, |x, y| {
        let stone = blocks.sample(Vec2::new((x as f32 + 0.5) / 256.0, (y as f32 + 0.5) / 256.0)).truncate()
            * Vec3::new(0.62, 0.6, 0.56);
        let (fx, fy) = (x as f32 * std::f32::consts::TAU / 256.0, y as f32 * std::f32::consts::TAU / 256.0);
        // Tileable patches: sums of whole waves across the tile.
        let n = ((fx * 2.0).sin() * (fy * 3.0).cos() + (fx * 3.0 + fy * 2.0).sin() + (fx * 5.0 - fy).cos() * 0.5) / 2.5;
        let m = ((n - 0.2) * 4.0).clamp(0.0, 1.0);
        let moss = Vec3::new(0.2, 0.48, 0.24) * (0.6 + 0.8 * stone.x);
        stone.lerp(moss, m).extend(1.0)
    })
}

/// The flyover: round the ruin, low between the far pillars' gaps and high
/// over the hill, banking a little; a loop of about 50 s.
pub(crate) fn flyover(land: &Heightmap) -> CameraPath {
    let centre = land.ground(RUIN.x, RUIN.y);
    let mut path = CameraPath::new();
    for i in 0..10 {
        let a = i as f32 / 10.0 * std::f32::consts::TAU + 0.4;
        let (r, h, fov, roll) = match i % 3 {
            0 => (8.5, 1.6, 50.0, 0.03),
            1 => (12.0, 4.5, 40.0, -0.02),
            _ => (16.0, 2.6, 34.0, 0.0),
        };
        let xz = RUIN + Vec2::new(a.cos(), a.sin()) * r;
        let at = Vec3::new(xz.x, land.ground(xz.x, xz.y).y.max(centre.y - 2.0) + h, xz.y);
        // Looking at the fire, a little ahead along the way round.
        let ahead = Vec2::new(-a.sin(), a.cos()) * 1.5;
        let target = centre + Vec3::new(ahead.x, 0.9, ahead.y);
        path = path.key(i as f32, at, target).lens(fov, roll);
    }
    path.looped(1.0).even_pace(50.0)
}

/// The world the figure walks in.
pub(crate) struct World3 {
    pub(crate) sim: Sim,
    pub(crate) walker: Entity,
    pub(crate) keeper: Entity,
    pub(crate) ground: Entity,
    pub(crate) rubble: Vec<(Entity, f32)>,
    pub(crate) fox: Entity,
    pub(crate) posts: Vec<Entity>,
}

/// The physics world: the hill, the ruin's solid stones (pillars,
/// lintels, the fallen pillar, the paving), the fire and the signpost as
/// fixed scenery, the rubble as loose blocks, and the walker.
pub(crate) fn build_world(land: &Heightmap, start: Vec3) -> World3 {
    let mut sim = Sim::new();
    add_physics(&mut sim);
    add_navigation(&mut sim);
    add_perception(&mut sim);
    let w = &mut sim.world;
    let ground = w.spawn((Transform::IDENTITY, Collider::terrain(land))).id();
    let top = land.height_at(RUIN.x, RUIN.y);
    w.spawn((Transform::from_xyz(RUIN.x, top - 0.05, RUIN.y), Collider::cylinder(0.08, RING + 0.5), Surface::STONE));
    for (i, &h) in PILLARS.iter().enumerate() {
        if h > 0.0 {
            let at = pillar_at(i);
            w.spawn((
                Transform::from_xyz(at.x, top + h / 2.0, at.y),
                Collider::cylinder(h / 2.0, 0.42),
                Surface::STONE,
            ));
        }
    }
    for &i in &LINTELS {
        let (a, b) = (pillar_at(i), pillar_at((i + 1) % PILLARS.len()));
        let h = PILLARS[i].min(PILLARS[(i + 1) % PILLARS.len()]);
        let (mid, along) = ((a + b) / 2.0, b - a);
        w.spawn((
            Transform::from_xyz(mid.x, top + h + 0.22, mid.y)
                .with_rotation(Quat::from_rotation_y(-along.y.atan2(along.x))),
            Collider::cuboid(Vec3::new((along.length() + 0.9) / 2.0, 0.22, 0.31)),
            Surface::STONE,
        ));
    }
    let fallen = pillar_at(1) + Vec2::new(1.0, 0.9);
    w.spawn((
        Transform::from_translation(land.ground(fallen.x, fallen.y) + Vec3::Y * 0.3)
            .with_rotation(Quat::from_rotation_y(0.7) * Quat::from_rotation_z(PI / 2.0)),
        Collider::cylinder(0.85, 0.42),
        Surface::STONE,
    ));
    // The fire and its ring of stones: walked around, not through.
    let fire = land.ground(RUIN.x, RUIN.y);
    w.spawn((Transform::from_translation(fire + Vec3::Y * 0.2), Collider::cylinder(0.25, 0.6), Surface::STONE));
    let post = land.ground(SIGN.x, SIGN.y);
    w.spawn((Transform::from_translation(post + Vec3::Y * 0.6), Collider::cylinder(0.6, 0.08), Surface::WOOD));
    let posts = POSTS
        .iter()
        .map(|p| {
            w.spawn((
                Transform::from_translation(land.ground(p.x, p.y) + Vec3::Y * 0.8),
                Collider::cylinder(0.8, 0.07),
                Surface::WOOD,
            ))
            .id()
        })
        .collect();
    // Wren, sitting it out by the fire (a character: walked round).
    let spot = RUIN + KEEPER_SPOT;
    let keeper = w
        .spawn((
            Transform::from_translation(land.ground(spot.x, spot.y)),
            CharacterController { radius: 0.25, height: 1.55, ..CharacterController::default() },
            Interpolated::default(),
        ))
        .id();
    // Rubble around the ring: loose stone blocks (about 2.3 t a cubic
    // metre) the figure can shove.
    let mut rng = Rng::new(3);
    let mut rubble = Vec::new();
    for _ in 0..14 {
        let a = rng.range_f32(0.0, TAU);
        let d = RING + rng.range_f32(-0.6, 1.6);
        let p = RUIN + Vec2::new(a.cos(), a.sin()) * d;
        let size = rng.range_f32(0.15, 0.45);
        let (turn, tilt) = (rng.range_f32(0.0, TAU), rng.range_f32(-0.3, 0.3));
        if trail_distance(p) < 0.6 {
            continue;
        }
        let e = w
            .spawn((
                Transform::from_translation(land.ground(p.x, p.y) + Vec3::Y * size * 0.6)
                    .with_rotation(Quat::from_rotation_y(turn) * Quat::from_rotation_x(tilt)),
                Body::Dynamic,
                Collider::cuboid(Vec3::new(0.7, 0.5, 0.5) * size).density(2300.0).friction(0.9),
                Surface::STONE,
                ReportContacts,
                Interpolated::default(),
            ))
            .id();
        rubble.push((e, size));
    }
    let walker = w
        .spawn((
            Transform::from_translation(start),
            CharacterController { radius: 0.22, height: 1.6, mass: 80.0, ..CharacterController::default() },
            Noticeable { height: 1.0 },
            Interpolated::default(),
        ))
        .id();
    // The fox: a small character that walks itself (navigation) after the
    // figure, round the pillars, the fire and the rubble.
    let fox = w
        .spawn((
            Transform::from_translation(fire + FOX_SPOT),
            CharacterController { radius: 0.2, height: 0.5, step: 0.3, mass: 6.0, ..CharacterController::default() },
            NavAgent::new(1.8).arriving(0.25, 0.6),
            // Low eyes and a wide view (a fox sees most of the way round);
            // what it saw it remembers a while.
            Senses { range: 22.0, fov: 230f32.to_radians(), near: 1.5, eye: 0.35, memory: 15.0, ..Senses::default() },
            Interpolated::default(),
        ))
        .id();
    // The walkable ground over the trail and the ruin, sampled from the
    // scenery once it is in the physics world.
    sim.frame(1.0 / 60.0);
    // (All the land, so the fox follows anywhere in the meadow.)
    let settings = NavSettings { cell: 0.3, height: 0.5, step: 0.3, top: 30.0, depth: 60.0, ..NavSettings::default() };
    let (lo, hi) = (land.origin + Vec2::ONE, land.origin + Vec2::splat(land.size - 1.0));
    let grid = NavGrid::from_physics(sim.world.resource::<Physics>(), lo, hi, settings);
    sim.world.insert_resource(Navigation(grid));
    World3 { sim, walker, keeper, ground, rubble, fox, posts }
}

/// The wolf's body in the world: a character the size of a big wolf that
/// walks itself, sees well in the dark and hears footsteps.
pub(crate) fn spawn_wolf(sim: &mut Sim, at: Vec3) -> Entity {
    sim.world
        .spawn((
            Transform::from_translation(at),
            CharacterController { radius: 0.3, height: 0.85, step: 0.3, mass: 45.0, ..CharacterController::default() },
            NavAgent::new(2.6).arriving(0.3, 0.8),
            Senses { range: 13.0, fov: 220f32.to_radians(), near: 3.0, eye: 0.6, memory: 6.0, ..Senses::default() },
            Interpolated::default(),
        ))
        .id()
}

/// The sky dome (unit radius, seen from inside): near black overhead, a
/// deep blue glow down at the horizon, warmer and brighter toward the moon
/// (behind the ruin, opposite the moonlight's direction), and dark again
/// below it (under the hills).
pub(crate) fn sky_dome() -> Mesh {
    let mut m = Mesh::sphere(1.0, 48, 24);
    let toward = Vec3::new(-0.12, 0.0, -1.0).normalize();
    for v in &mut m.vertices {
        let d = v.pos.normalize_or_zero();
        let up = d.y;
        // The glow: strongest just above the horizon, gone by 35° up.
        let band = (1.0 - (up.max(0.0) / 0.6)).clamp(0.0, 1.0).powf(2.5) * (up + 0.08).clamp(0.0, 0.08) / 0.08;
        let moon = d.dot(toward).max(0.0).powf(6.0);
        let horizon = Vec3::new(0.035, 0.05, 0.11) + Vec3::new(0.05, 0.055, 0.07) * moon;
        v.color = Vec3::new(0.004, 0.005, 0.012) + horizon * band;
    }
    m
}
