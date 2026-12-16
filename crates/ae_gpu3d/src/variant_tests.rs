//! Which materials need the rich scene shader (`RICH` in `scene.wgsl`).

use super::{GlyphFit, MaterialRaw};
use ae_raster::glam::{Vec2, Vec3};
use ae_raster::{FieldSurface, GlyphSetId, Material, Splat, SplatLayer, SurfaceGlyphs};

fn raw(m: &Material) -> MaterialRaw {
    let fit = m.glyphs.map(|_| GlyphFit { first: 0, count: 4, aspect: 0.5, uv_world: Vec2::ONE, px_scale: 1.0 });
    MaterialRaw::from(m, fit, [Some((0, 4)), None, None, None])
}

#[test]
fn only_materials_using_rich_features_take_the_rich_shader() {
    let set = GlyphSetId(0);
    let glyphs = Some(SurfaceGlyphs::new(set, 0.1).colors(Vec3::splat(1.3), Vec3::splat(0.35)));
    // Plain: the meadow's ground and everyday props.
    for m in [
        Material::default(),
        Material { painted: true, field_lit: true, glyphs, specular: 0.0, ..Material::default() },
        Material { unlit: true, double_sided: true, alpha_cutoff: 0.5, ..Material::default() },
        Material {
            glyphs: Some(SurfaceGlyphs::new(set, 0.1).smooth_paper(true).colors(Vec3::ONE, Vec3::ZERO)),
            ..Material::default()
        },
    ] {
        assert!(!raw(&m).rich(), "plain: {m:?}");
    }
    // Rich: each feature the plain shader leaves out.
    let layer = SplatLayer { set, color: Vec3::ONE, gain: 1.0 };
    for m in [
        Material { splat: Some(Splat { layers: [Some(layer), None, None, None] }), ..Material::default() },
        Material { field_surface: FieldSurface::Water { reflect: Vec3::ONE }, ..Material::default() },
        Material { field_surface: FieldSurface::Soft { depth: 0.1 }, ..Material::default() },
        Material { figure: true, ..Material::default() },
        Material { glyphs: Some(SurfaceGlyphs::new(set, 0.1).smooth_paper(true)), ..Material::default() },
    ] {
        assert!(raw(&m).rich(), "rich: {m:?}");
    }
}
