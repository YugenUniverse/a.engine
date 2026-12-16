//! A mirrored model (negative determinant: a flipped character or prop)
//! shows its near faces, lit from the right side, as on the CPU.

use ae_core::Rect;
use ae_gpu3d::Gpu3D;
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Light, Material, Mesh};

#[test]
fn a_mirrored_model_shows_its_near_faces() {
    let mut g = match Gpu3D::new() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return;
        }
    };
    g.fit(Rect::new(0, 0, 32, 24), (2, 2), 1.0);
    g.camera = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
    g.lights = vec![Light::Directional { dir: Vec3::NEG_Z, color: Vec3::ONE }];
    g.ambient = Vec3::ZERO;
    let cube = g.upload(&Mesh::cube(1.5));
    let mat = Material { specular: 0.0, ..Material::default() };
    let mirror = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
    for (name, models) in [
        ("plain", vec![Mat4::IDENTITY]),
        ("mirrored", vec![mirror]),
        // Mixed in one call: each copy must still show its near face.
        (
            "mixed",
            vec![
                Mat4::from_translation(Vec3::new(-1.2, 0.0, 0.0)) * mirror,
                Mat4::from_translation(Vec3::new(1.2, 0.0, 0.0)),
            ],
        ),
    ] {
        g.begin(Vec3::ZERO);
        g.draw_instanced(cube, &models, &mat);
        let r = g.render_raster().unwrap();
        let xs: Vec<usize> = if models.len() == 1 { vec![32] } else { vec![32 - 14, 32 + 14] };
        for x in xs {
            let i = r.index(x, 24);
            assert!(r.is_covered(i), "{name}: covered at {x}");
            // The near face, 0.75 in front of the centre, faces the light.
            assert!((r.depth[i] - 4.25).abs() < 0.05, "{name} at {x}: depth {}", r.depth[i]);
            assert!(r.color[i].x > 0.9, "{name} at {x}: lit {}", r.color[i]);
        }
    }
}
