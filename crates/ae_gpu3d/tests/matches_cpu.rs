//! The GPU renderer must match the CPU reference (ae_raster::Renderer3D).

use ae_core::{Grid, Rect};
use ae_gpu3d::Gpu3D;
use ae_raster::glam::{Mat4, Vec3};
use ae_raster::{Camera3D, Light, Material, Mesh, Mode, Raster, Renderer3D, Style, ascii};

struct Obj {
    mesh: Mesh,
    model: Mat4,
    mat: Material,
}

fn scene() -> (Vec<Obj>, Camera3D, Vec<Light>) {
    let objs = vec![
        Obj {
            mesh: Mesh::plane(12.0, 6),
            model: Mat4::IDENTITY,
            mat: Material { specular: 0.0, ..Material::color(Vec3::splat(0.4)) },
        },
        Obj {
            mesh: Mesh::torus(0.8, 0.32, 40, 20),
            model: Mat4::from_translation(Vec3::new(0.0, 1.1, 0.0)) * Mat4::from_rotation_x(0.7),
            mat: Material::color(Vec3::new(1.0, 0.55, 0.2)),
        },
        Obj {
            mesh: Mesh::cube(1.2),
            model: Mat4::from_translation(Vec3::new(-2.4, 0.6, 0.5)) * Mat4::from_rotation_y(0.6),
            mat: Material::color(Vec3::new(0.3, 0.75, 1.0)),
        },
        Obj {
            mesh: Mesh::sphere(0.75, 32, 20),
            model: Mat4::from_translation(Vec3::new(2.3, 0.75, 0.3)),
            mat: Material { specular: 0.8, shininess: 48.0, ..Material::color(Vec3::new(0.6, 1.0, 0.45)) },
        },
        Obj {
            mesh: Mesh::plane(1.5, 1),
            model: Mat4::from_translation(Vec3::new(0.0, 1.0, -2.0)) * Mat4::from_rotation_x(1.2),
            mat: Material { double_sided: true, emissive: Vec3::new(0.3, 0.1, 0.0), ..Material::default() },
        },
    ];
    let cam = Camera3D::looking_at(Vec3::new(3.0, 3.5, 7.0), Vec3::new(0.0, 0.6, 0.0), 60.0);
    let lights = vec![
        Light::Directional { dir: Vec3::new(-0.4, -1.0, -0.5).normalize(), color: Vec3::splat(0.85) },
        Light::Point { pos: Vec3::new(2.0, 2.2, 2.0), color: Vec3::new(1.0, 0.3, 0.9) * 1.4, range: 7.0 },
    ];
    (objs, cam, lights)
}

const VIEW: Rect = Rect { x: 0, y: 0, w: 100, h: 40 };
const SUB: (u32, u32) = (4, 4);

fn cpu() -> Raster {
    let (objs, cam, lights) = scene();
    let mut r = Renderer3D::for_view(VIEW, SUB, 0.5);
    r.camera = cam;
    r.lights = lights;
    r.ambient = Vec3::splat(0.12);
    r.begin(Vec3::ZERO);
    for o in &objs {
        r.draw(&o.mesh, o.model, &o.mat);
    }
    r.raster
}

fn gpu() -> Option<Raster> {
    let mut g = match Gpu3D::new() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return None;
        }
    };
    let (objs, cam, lights) = scene();
    g.camera = cam;
    g.lights = lights;
    g.ambient = Vec3::splat(0.12);
    g.fit(VIEW, SUB, 0.5);
    let ids: Vec<_> = objs.iter().map(|o| g.upload(&o.mesh)).collect();
    g.begin(Vec3::ZERO);
    for (o, id) in objs.iter().zip(&ids) {
        g.draw(*id, o.model, &o.mat);
    }
    Some(g.render_raster().expect("render"))
}

#[test]
fn gpu_raster_matches_cpu_reference() {
    let Some(g) = gpu() else { return };
    let c = cpu();
    assert_eq!((g.width(), g.height()), (c.width(), c.height()));
    let n = c.width() * c.height();
    let (mut cover_diff, mut both, mut color_err, mut depth_err, mut normal_dot) = (0, 0, 0.0f64, 0.0f64, 0.0f64);
    for i in 0..n {
        match (c.is_covered(i), g.is_covered(i)) {
            (true, true) => {
                both += 1;
                color_err += (c.color[i] - g.color[i]).abs().max_element() as f64;
                depth_err += ((c.depth[i] - g.depth[i]).abs() / c.depth[i]) as f64;
                normal_dot += c.normal[i].dot(g.normal[i]) as f64;
            }
            (false, false) => {}
            _ => cover_diff += 1,
        }
    }
    let both_f = both.max(1) as f64;
    let (cover, color, depth, normal) =
        (cover_diff as f64 / n as f64, color_err / both_f, depth_err / both_f, normal_dot / both_f);
    eprintln!(
        "coverage mismatch {:.3}%  color err {color:.4}  depth err {:.4}%  normal dot {normal:.5}",
        cover * 100.0,
        depth * 100.0
    );
    assert!(cover < 0.01, "coverage differs on {:.2}% of pixels", cover * 100.0);
    assert!(color < 0.01, "mean color error {color}");
    assert!(depth < 0.002, "mean depth error {depth}");
    assert!(normal > 0.999, "normals {normal}");

    // And the ASCII built from both agrees.
    let style = Style::new(Mode::Edges);
    let (mut gc, mut gg) = (Grid::new(VIEW.w, VIEW.h), Grid::new(VIEW.w, VIEW.h));
    ascii::draw(&c, &mut gc, VIEW, &style);
    ascii::draw(&g, &mut gg, VIEW, &style);
    let same = gc.cells().iter().zip(gg.cells()).filter(|(a, b)| a.glyph == b.glyph).count();
    let share = same as f64 / gc.cells().len() as f64;
    eprintln!("same glyph in {:.1}% of cells", share * 100.0);
    assert!(share > 0.97, "glyphs agree in only {:.1}% of cells", share * 100.0);
}

/// The GPU ASCII pass gives the same cells as the CPU converter, every mode.
#[test]
fn gpu_ascii_matches_cpu_ascii() {
    let Ok(mut g) = Gpu3D::new() else { return };
    let c = cpu();
    let glyphs = std::sync::Arc::new(ae_raster::GlyphSet::ascii(4, 4));
    for mode in Mode::ALL {
        for (color, bg) in [
            (ae_raster::ColorStyle::Full, ae_raster::Background::Keep),
            (ae_raster::ColorStyle::Gray, ae_raster::Background::Shade(0.3)),
        ] {
            let mut style = Style::new(mode);
            style.color = color;
            style.background = bg;
            style.glyphs = Some(glyphs.clone());
            let (mut gc, mut gg) = (Grid::new(VIEW.w, VIEW.h), Grid::new(VIEW.w, VIEW.h));
            ascii::draw(&c, &mut gc, VIEW, &style);
            g.ascii_from_raster(&c, &mut gg, VIEW, &style).expect("gpu ascii");
            let n = gc.cells().len();
            let glyph_same = gc.cells().iter().zip(gg.cells()).filter(|(a, b)| a.glyph == b.glyph).count();
            let color_close = gc
                .cells()
                .iter()
                .zip(gg.cells())
                .filter(|(a, b)| {
                    let d = |x: u8, y: u8| (x as i32 - y as i32).abs() <= 2;
                    d(a.fg.r, b.fg.r)
                        && d(a.fg.g, b.fg.g)
                        && d(a.fg.b, b.fg.b)
                        && d(a.bg.r, b.bg.r)
                        && d(a.bg.a, b.bg.a)
                })
                .count();
            let (gs, cs) = (glyph_same as f64 / n as f64, color_close as f64 / n as f64);
            eprintln!("{:8} {color:?}: glyphs {:.2}%  colors {:.2}%", mode.name(), gs * 100.0, cs * 100.0);
            assert!(gs > 0.995, "{} glyphs agree in {:.2}%", mode.name(), gs * 100.0);
            assert!(cs > 0.99, "{} colors agree in {:.2}%", mode.name(), cs * 100.0);
        }
    }
}
