use ae_core::Rect;
use ae_gpu3d::Gpu3D;
use ae_raster::glam::{Quat, Vec3};
use ae_raster::{Camera3D, Light, Material, Mesh};
use ae_render::gpu::{headless_context, read_texture};
use ae_world::prelude::*;

const SIZE: (u32, u32) = (160, 120);

/// Brightness of the rendered picture, summed per screen half (left, right).
fn halves(g: &mut Gpu3D, ctx: &ae_render::gpu::GpuContext) -> (f32, f32) {
    let img = read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    img.save_png(std::env::temp_dir().join("ae_world.png")).ok();
    let (mut l, mut r) = (0.0, 0.0);
    for (i, p) in img.rgba.chunks(4).enumerate() {
        let b = (p[0] as f32 + p[1] as f32 + p[2] as f32) / 765.0;
        if (i % img.w as usize) < img.w as usize / 2 { l += b } else { r += b }
    }
    (l, r)
}

#[test]
fn a_world_draws_hides_and_carries_its_lights() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => return eprintln!("skipping world draw test: {e}"),
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let cube = g.upload(&Mesh::cube(1.0));
    let floor = g.upload(&Mesh::plane(10.0, 1));
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 6.0, 6.0), Vec3::ZERO, 50.0);
    g.ambient = Vec3::splat(0.02);
    g.fit_pixels(Rect::new(0, 0, 80, 30), SIZE);

    let mut sim = Sim::new();
    let w = &mut sim.world;
    w.spawn(MeshDraw::new(floor, Material::color(Vec3::splat(0.8))));
    // A carrier with a lamp on a pole: the lamp's light goes where the carrier goes.
    let carrier =
        w.spawn((Transform::from_xyz(-3.0, 0.5, 0.0), MeshDraw::new(cube, Material::color(Vec3::splat(0.5))))).id();
    let lamp = w
        .spawn((
            Transform::from_xyz(0.0, 1.0, 0.0),
            LightSource(Light::Point { pos: Vec3::ZERO, color: Vec3::splat(3.0), range: 4.0 }),
            ChildOf(carrier),
        ))
        .id();
    // A row of five same-material cubes: one instanced draw.
    for k in 0..5 {
        w.spawn((
            Transform::from_xyz(-2.0 + k as f32, 0.2, -3.5).with_scale(Vec3::splat(0.3)),
            MeshDraw::new(cube, Material::color(Vec3::ONE)),
            ChildOf(carrier),
        ));
    }
    let frame = |sim: &mut Sim, g: &mut Gpu3D| {
        sim.frame(1.0 / 60.0);
        g.lights.clear();
        g.begin(Vec3::ZERO);
        let d = draw_world(&mut sim.world, g);
        g.render_layer();
        d
    };

    let d = frame(&mut sim, &mut g);
    assert_eq!((d.meshes, d.lights), (7, 1));
    assert_eq!(g.lights.len(), 1);
    match g.lights[0] {
        Light::Point { pos, .. } => assert!((pos - Vec3::new(-3.0, 1.5, 0.0)).length() < 1e-4, "{pos}"),
        _ => panic!("a point light"),
    }
    let (l, r) = halves(&mut g, &ctx);
    assert!(l > r * 2.0, "lit on the left: {l} vs {r}");

    // Carried to the right, the light lights the right.
    sim.world.get_mut::<Transform>(carrier).unwrap().translation.x = 3.0;
    sim.world.get_mut::<Transform>(carrier).unwrap().rotation = Quat::from_rotation_y(0.3);
    frame(&mut sim, &mut g);
    let (l, r) = halves(&mut g, &ctx);
    assert!(r > l * 2.0, "lit on the right: {l} vs {r}");

    // Hiding the carrier hides everything under it, its light too.
    sim.world.entity_mut(carrier).insert(Hidden);
    let d = frame(&mut sim, &mut g);
    assert_eq!((d.meshes, d.lights), (1, 0));
    sim.world.entity_mut(carrier).remove::<Hidden>();
    sim.world.entity_mut(lamp).insert(Hidden);
    let d = frame(&mut sim, &mut g);
    assert_eq!((d.meshes, d.lights), (7, 0));
}

#[derive(bevy_ecs::prelude::Resource, Default)]
struct Steps(Vec<(Entity, Vec3)>);

#[test]
fn characters_sprites_particles_and_fields_as_components() {
    use ae_asset::{Humanoid, Play, Player};
    use ae_core::{Cell, Grid, Rgba, pt};
    use ae_gpu3d::{GlyphSprite, ParticleEmitter, SpriteStyle};
    use std::sync::Arc;

    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => return eprintln!("skipping world draw test: {e}"),
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 3.0, 6.0), Vec3::ZERO, 50.0);
    g.fit_pixels(Rect::new(0, 0, 80, 30), SIZE);
    let mut model = Humanoid::default().build();
    let walk = 1;
    assert!(model.mark_footsteps(walk) > 0);
    let model = Arc::new(model);
    let gpu = g.upload_model(&model);
    let sparks = g.add_glyph_set_ordered("*+.", 1.0).unwrap();
    let grass = g.add_glyph_set_ordered("\\|/", 0.4).unwrap();
    let font = ae_font::FontSpec::default_px(24.0).load().unwrap();
    let mut art = Grid::new(3, 1);
    art.fill(art.rect(), Cell::TRANSPARENT);
    art.print(pt(0, 0), "=^=", Rgba::WHITE, Rgba::TRANSPARENT);
    let sprite = Arc::new(g.upload_ascii(&[art], &font));
    let blades: Vec<GlyphSprite> = (0..400)
        .map(|k| {
            GlyphSprite::new(Vec3::new((k % 20) as f32 * 0.2 - 2.0, 0.0, (k / 20) as f32 * 0.2 - 2.0), 0.2, Vec3::Y)
        })
        .collect();
    let field = Arc::new(g.upload_sprite_field(&blades, 2.0));

    let mut sim = Sim::new();
    sim.add_animation();
    sim.world.init_resource::<Steps>();
    sim.add_update(|mut r: MessageReader<AnimationEvent>, mut steps: ResMut<Steps>| {
        steps.0.extend(r.read().filter(|e| e.event.name == "footstep").filter_map(|e| Some((e.entity, e.at?))));
    });
    let mut player = Player::new();
    player.play(&model, 0, walk, Play::default());
    let walker = sim
        .world
        .spawn((Transform::from_xyz(3.0, 0.0, -1.0), ModelDraw::new(gpu, model.clone()), Animator::new(player)))
        .id();
    let src = ParticleSource::add(&mut g, ParticleEmitter::embers(Vec3::Y * 0.5), SpriteStyle::glow(sparks));
    let torch = sim.world.spawn((Transform::from_xyz(-1.0, 0.0, 0.0), src)).id();
    sim.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), AsciiSpriteDraw::new(sprite, 0.4), ChildOf(torch)));
    sim.world.spawn(SpriteFieldDraw { field, style: SpriteStyle::grass(grass, 3) });

    let mut last = Default::default();
    for _ in 0..120 {
        sim.frame(1.0 / 60.0);
        g.time = sim.time().elapsed() as f32;
        g.begin(Vec3::ZERO);
        last = draw_world(&mut sim.world, &mut g);
        g.render_layer();
    }
    assert_eq!((last.models, last.particles, last.ascii, last.fields), (1, 1, 1, 1));
    // Two seconds of walking: several footsteps, each at a foot on the ground near the walker.
    let steps = &sim.world.resource::<Steps>().0;
    assert!(steps.len() >= 3, "{steps:?}");
    for (e, at) in steps {
        assert_eq!(*e, walker);
        assert!(at.y < 0.25 && glam_xz(at.x - 3.0, at.z + 1.0).length() < 1.0, "{at}");
    }
    let (l, r) = halves(&mut g, &ctx);
    assert!(l > 0.0 && r > 0.0);
}

fn glam_xz(x: f32, z: f32) -> ae_raster::glam::Vec2 {
    ae_raster::glam::Vec2::new(x, z)
}
