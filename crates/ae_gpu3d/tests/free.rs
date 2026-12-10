//! Freeing GPU memory: what's freed goes, what's shared stays, freed ids
//! draw nothing, reloading doesn't pile up.

use ae_asset::Model;
use ae_core::{Grid, Rect};
use ae_font::FontSpec;
use ae_gpu3d::{GlyphSprite, Gpu3D, ParticleEmitter, Resources, SpriteStyle};
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Material, Mesh, Texture};
use ae_render::gpu::{headless_context, read_texture};

fn fox() -> Model {
    Model::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/models/fox/fox.glb")).unwrap()
}

#[test]
fn freed_resources_go_and_shared_ones_stay() {
    let ctx = match headless_context() {
        Ok(c) => c,
        Err(e) => return eprintln!("skipping free test: {e}"),
    };
    let mut g = Gpu3D::with_context(&ctx).unwrap();
    let base = g.resources();
    let model = fox();
    let fox = g.upload_model(&model);
    let after_fox = g.resources();
    let meshes = fox.primitive_count();
    assert_eq!(after_fox.meshes - base.meshes, meshes);
    assert_eq!(after_fox.textures - base.textures, model.textures.len());

    // A copy has its own bent vertices only.
    let copy = g.copy_model(&fox, &model);
    assert_eq!(g.resources().meshes, after_fox.meshes + copy.skinned_count());
    g.free_model(copy);
    assert_eq!(g.resources(), after_fox, "the copy took only its own");
    g.free_model(fox);
    assert_eq!(g.resources(), base, "the original took the rest");

    // Sprites, particles, ASCII art.
    let batch = g.upload_sprites(&[GlyphSprite::new(Vec3::ZERO, 1.0, Vec3::ONE)]);
    let field = g.upload_sprite_field(&[GlyphSprite::new(Vec3::ZERO, 1.0, Vec3::ONE)], 4.0);
    let sparks = g.add_particles(&ParticleEmitter::sparks(Vec3::ZERO));
    let font = FontSpec::default_px(16.0).load().unwrap();
    let art = g.upload_ascii(&[Grid::new(2, 1), Grid::new(2, 1)], &font);
    let full = g.resources();
    assert_eq!(full.sprite_batches, base.sprite_batches + 3);
    assert_eq!(full.particle_systems, 1);
    g.free_sprites(batch);
    g.free_sprite_field(field);
    g.free_particles(sparks);
    g.free_ascii(art);
    assert_eq!(g.resources(), Resources { particle_systems: 0, ..base });

    // Freed ids draw nothing (no panic); live ones still draw.
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, 50.0);
    g.fit_pixels(Rect::new(0, 0, 40, 20), (120, 80));
    let ball = g.upload(&Mesh::sphere(1.0, 16, 12));
    let gone = g.upload(&Mesh::cube(3.0));
    let tex = g.add_texture(&Texture::solid(ae_raster::glam::Vec4::new(1.0, 0.0, 0.0, 1.0)));
    g.free_mesh(gone);
    g.free_texture(tex);
    g.begin(Vec3::ZERO);
    g.draw(gone, Mat4::IDENTITY, &Material::default());
    g.draw(
        ball,
        Mat4::IDENTITY,
        &Material { unlit: true, texture: Some(tex), ..Material::color(Vec3::new(0.0, 1.0, 0.0)) },
    );
    g.draw_sprite_batch(batch, &SpriteStyle::new(ae_raster::GlyphSetId(0)));
    g.draw_particles(sparks, &SpriteStyle::new(ae_raster::GlyphSetId(0)));
    g.render_layer();
    let img = read_texture(&ctx.device, &ctx.queue, g.layer_texture().unwrap()).unwrap();
    let green = img.rgba.chunks(4).filter(|p| p[1] > 200 && p[0] < 50).count();
    assert!(green > 1000, "the ball draws, untextured once its texture is freed ({green} px)");

    // Reloading a model again and again, freeing the old one: no pile-up.
    let before = g.resources();
    let mut current = g.upload_model(&model);
    for _ in 0..20 {
        let next = g.upload_model(&model);
        g.free_model(std::mem::replace(&mut current, next));
    }
    g.free_model(current);
    assert_eq!(g.resources(), before);
}
