//! A lit 3D scene through every raster → ASCII mode (milestone M3).
//!
//!     cargo run --release --example ascii_shader [model.obj]
//!
//! Mouse: drag to orbit, wheel to zoom, hover to pick an object.
//! 1–6: mode (ramp, edges, half blocks, quadrants, braille, shapes)
//! c: color style · b: background · d: dither · h: hold glyphs between
//! frames (screen-grid stability, so glyphs don't shimmer in motion; on by
//! default) · [ ]: edge sensitivity
//! e / E: exposure · o: orthographic · space: pause · F2: CRT · q: quit.
//! g: CPU / GPU · p: ASCII / pixels (the 3D picture straight to the window,
//! drawn on the window's own GPU device under the grid) · t s f l: textures,
//! shadows, fog, glow · u: surface glyphs in pixels mode (glyphs painted on
//! the surfaces, anchored to them at any zoom).
//!
//! A 2D panel shares the screen with the 3D view: each draws into its own
//! rectangle of the same grid. For a dense grid try a tiny font:
//! `AE_FONT=6x8` or `AE_FONT=4x6` (Ctrl + `=`/`-` zooms).

use std::sync::Arc;

use aengine::gpu3d::{Bloom, Gpu3D, MeshId};
use aengine::prelude::*;
use aengine::raster::glam::{Mat4, Vec2, Vec3, Vec4};
use aengine::raster::{
    Background, Camera3D, ColorStyle, Fog, Glow, GlyphMapping, GlyphSet, GlyphSetId, Light, Material, Mesh, Mode,
    Orbit, Projection, Renderer3D, Shadow, Style, SurfaceGlyphs, Texture, TextureId, ascii,
};

struct Object {
    name: String,
    mesh: Mesh,
    material: Material,
    pos: Vec3,
    spin: f32,
    radius: f32,
}

/// The GPU renderer with the scene's meshes uploaded (floor first).
struct Gpu {
    r: Gpu3D,
    meshes: Vec<MeshId>,
    /// Surface glyph sets: a brightness ramp, and dense "inscribed" text.
    ramp: GlyphSetId,
    text: GlyphSetId,
}

struct Shader {
    r3d: Renderer3D,
    gpu: Option<Gpu>,
    /// Textures, kept until the GPU renderer is made on the first frame.
    textures: Vec<Texture>,
    gpu_ready: bool,
    /// The GPU renderer runs on the window's device: `pixels` is possible.
    shared: bool,
    use_gpu: bool,
    /// Show the 3D picture as pixels under the grid instead of glyphs.
    pixels: bool,
    /// In pixels mode, paint glyphs on the surfaces.
    surface: bool,
    textured: bool,
    shadows: bool,
    fog: bool,
    glow: bool,
    /// The orb that shows where the purple light is.
    orb: Mesh,
    orbit: Orbit,
    objects: Vec<Object>,
    floor: Mesh,
    style: Style,
    /// Last frame's glyphs (CPU path), so they don't shimmer in motion.
    history: ascii::History,
    color_mode: usize,
    bg_mode: usize,
    paused: bool,
    angle: f32,
    drag: Option<Point>,
    hover: Option<usize>,
    frame_ms: f32,
    /// The 3D view's glyphs over the last two frames, how many cells
    /// changed glyph per frame, and how many flickered (went back to the
    /// glyph of two frames ago): flicker is what `h` (hold) stops.
    last_glyphs: Vec<char>,
    before_glyphs: Vec<char>,
    changes: f32,
    flicker: f32,
}

const PANEL_W: i32 = 30;
const TILES: TextureId = TextureId(0);
const CRATE: TextureId = TextureId(1);

/// Cheap hash noise in 0..1 for procedural textures.
fn hash(x: usize, y: usize) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

/// Stone floor tiles with dark grout.
fn tile_texture() -> Texture {
    Texture::from_fn(32, 32, |x, y| {
        let grout = x % 16 < 1 || y % 16 < 1;
        let shade = if grout { 0.25 } else { 0.75 + 0.25 * hash(x / 16 + (y / 16) * 7, 1) - 0.1 * hash(x, y) };
        Vec4::new(shade, shade * 0.97, shade * 0.92, 1.0)
    })
}

/// A wooden crate: planks with a frame.
fn crate_texture() -> Texture {
    Texture::from_fn(32, 32, |x, y| {
        let frame = !(4..28).contains(&x) || !(4..28).contains(&y);
        let diagonal = (x as i32 - y as i32).abs() <= 2; // the brace across the face
        let seam = (y % 8) < 2;
        let grain = 0.6 + 0.15 * hash(x / 3, y);
        let k = if frame || diagonal {
            1.0
        } else if seam {
            0.15
        } else {
            grain
        };
        Vec4::new(k, 0.72 * k, 0.42 * k, 1.0)
    })
}

impl Shader {
    fn new(obj_path: Option<String>) -> Self {
        let mut objects = vec![
            Object {
                name: "torus".into(),
                mesh: Mesh::torus(0.8, 0.32, 48, 24),
                material: Material::color(Vec3::new(1.0, 0.55, 0.2)),
                pos: Vec3::new(0.0, 1.1, 0.0),
                spin: 0.7,
                radius: 1.15,
            },
            Object {
                name: "cube".into(),
                mesh: Mesh::cube(1.2),
                material: Material::color(Vec3::new(0.3, 0.75, 1.0)),
                pos: Vec3::new(-2.6, 0.6, 0.6),
                spin: -0.4,
                radius: 1.05,
            },
            Object {
                name: "sphere".into(),
                mesh: Mesh::sphere(0.75, 32, 20),
                material: Material { specular: 0.8, shininess: 48.0, ..Material::color(Vec3::new(0.6, 1.0, 0.45)) },
                pos: Vec3::new(2.5, 0.75, 0.3),
                spin: 0.0,
                radius: 0.8,
            },
            Object {
                name: "pillar".into(),
                mesh: Mesh::cylinder(0.35, 2.4, 24),
                material: Material::color(Vec3::new(0.85, 0.8, 0.95)),
                pos: Vec3::new(0.4, 1.2, -2.6),
                spin: 0.0,
                radius: 1.25,
            },
        ];
        if let Some(path) = obj_path {
            match Mesh::load_obj(&path) {
                Ok(m) => {
                    let mesh = m.normalized(2.2);
                    objects.insert(
                        0,
                        Object {
                            name: path.rsplit('/').next().unwrap_or(&path).to_string(),
                            mesh,
                            material: Material::color(Vec3::new(1.0, 0.85, 0.6)),
                            pos: Vec3::new(0.0, 1.1, 0.0),
                            spin: 0.5,
                            radius: 1.6,
                        },
                    );
                    objects.remove(1); // replaces the torus
                }
                Err(e) => eprintln!("ascii_shader: {e}"),
            }
        }
        let mut r3d = Renderer3D::new(1, 1, 1.0);
        r3d.ambient = Vec3::splat(0.12);
        r3d.camera = Camera3D::default();
        // Textures go to both renderers in the same order, so ids match.
        let textures = [tile_texture(), crate_texture()];
        for t in &textures {
            r3d.add_texture(t.clone());
        }
        let style = Style {
            mode: Mode::Edges,
            glyphs: Some(Arc::new(GlyphSet::ascii(Mode::Shapes.sub().0 as usize, Mode::Shapes.sub().1 as usize))),
            ..Style::default()
        };
        let floor = Mesh::plane(12.0, 12);
        let orb = Mesh::sphere(0.2, 12, 8);
        Self {
            r3d,
            gpu: None,
            textures: textures.to_vec(),
            gpu_ready: false,
            shared: false,
            use_gpu: false,
            pixels: false,
            surface: true,
            textured: true,
            shadows: true,
            fog: false,
            glow: true,
            orb,
            orbit: Orbit {
                distance: 6.8,
                pitch: -0.42,
                yaw: 0.5,
                target: Vec3::new(0.0, 0.5, 0.0),
                ..Orbit::default()
            },
            objects,
            floor,
            style,
            history: ascii::History::new(),
            color_mode: 0,
            bg_mode: 0,
            paused: false,
            angle: 0.0,
            drag: None,
            hover: None,
            frame_ms: 0.0,
            last_glyphs: Vec::new(),
            before_glyphs: Vec::new(),
            changes: 0.0,
            flicker: 0.0,
        }
    }

    /// The GPU renderer: on the window's device when there is one (so the
    /// picture can go straight to the screen), else on its own.
    fn init_gpu(&mut self, ctx: &Ctx) {
        self.gpu_ready = true;
        let shared = ctx.gpu().map(Gpu3D::with_context);
        self.shared = matches!(shared, Some(Ok(_)));
        let made = match shared {
            Some(Ok(r)) => Ok(r),
            _ => Gpu3D::new(),
        };
        let mut r = match made {
            Ok(r) => r,
            Err(e) => {
                eprintln!("ascii_shader: GPU 3D off ({e}), using the CPU renderer");
                return;
            }
        };
        for t in &self.textures {
            r.add_texture(t);
        }
        // Floor, the objects, then the orb.
        let meshes = std::iter::once(&self.floor)
            .chain(self.objects.iter().map(|o| &o.mesh))
            .chain([&self.orb])
            .map(|m| r.upload(m))
            .collect();
        let (Ok(ramp), Ok(text)) =
            (r.add_glyph_set_weighted(" .:-=+*#%@", 1.5), r.add_glyph_set_weighted(" .,:;-=+*%#&$@WMQB8bdpqNDO0", 1.5))
        else {
            return;
        };
        self.gpu = Some(Gpu { r, meshes, ramp, text });
        self.use_gpu = true;
    }

    fn model(&self, o: &Object) -> Mat4 {
        let rot = Mat4::from_rotation_y(self.angle * o.spin) * Mat4::from_rotation_x(self.angle * o.spin * 0.6);
        // Keep the tumbling object above the floor (y = 0): lift it by
        // however far its lowest rotated vertex would sink.
        let low = o.mesh.vertices.iter().map(|v| rot.transform_point3(v.pos).y).fold(f32::INFINITY, f32::min);
        let lift = (-(o.pos.y + low)).max(0.0);
        Mat4::from_translation(o.pos + Vec3::Y * lift) * rot
    }
}

impl Game for Shader {
    fn update(&mut self, ctx: &mut Ctx) {
        if !self.gpu_ready {
            self.init_gpu(ctx);
        }
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        if ctx.pressed(Key::F(2)) {
            ctx.set_post_fx(if ctx.post_fx().is_none() { PostFx::CRT } else { PostFx::NONE });
        }
        for (i, m) in Mode::ALL.iter().enumerate() {
            if ctx.pressed(Key::Char(char::from(b'1' + i as u8))) {
                self.style.mode = *m;
            }
        }
        if ctx.pressed(Key::Char('c')) {
            self.color_mode = (self.color_mode + 1) % 3;
            self.style.color =
                [ColorStyle::Full, ColorStyle::Mono(rgb(120, 255, 140)), ColorStyle::Gray][self.color_mode];
        }
        if ctx.pressed(Key::Char('b')) {
            self.bg_mode = (self.bg_mode + 1) % 3;
            self.style.background =
                [Background::Keep, Background::Shade(0.25), Background::Solid(rgb(10, 12, 20))][self.bg_mode];
        }
        if ctx.pressed(Key::Char('d')) {
            self.style.dither = !self.style.dither;
        }
        if ctx.pressed(Key::Char('h')) {
            self.style.stability = match self.style.stability {
                Some(_) => None,
                None => Some(ascii::Stability::default()),
            };
        }
        if ctx.pressed(Key::Char('[')) {
            self.style.edge_threshold = (self.style.edge_threshold * 0.8).max(0.1);
        }
        if ctx.pressed(Key::Char(']')) {
            self.style.edge_threshold = (self.style.edge_threshold * 1.25).min(10.0);
        }
        if ctx.pressed(Key::Char('e')) {
            self.style.exposure = (self.style.exposure * 1.2).min(8.0);
        }
        if ctx.pressed(Key::Char('E')) {
            self.style.exposure = (self.style.exposure / 1.2).max(0.1);
        }
        if ctx.pressed(Key::Char('s')) {
            self.shadows = !self.shadows;
        }
        if ctx.pressed(Key::Char('l')) {
            self.glow = !self.glow;
        }
        if ctx.pressed(Key::Char('f')) {
            self.fog = !self.fog;
        }
        if ctx.pressed(Key::Char('t')) {
            self.textured = !self.textured;
        }
        if ctx.pressed(Key::Char('g')) && self.gpu.is_some() {
            self.use_gpu = !self.use_gpu;
        }
        if ctx.pressed(Key::Char('p')) && self.shared {
            self.pixels = !self.pixels;
        }
        if ctx.pressed(Key::Char('u')) {
            self.surface = !self.surface;
        }
        if ctx.pressed(Key::Char('o')) {
            self.r3d.camera.projection = match self.r3d.camera.projection {
                Projection::Perspective { .. } => Projection::Orthographic { height: self.orbit.distance * 0.9 },
                Projection::Orthographic { .. } => Projection::Perspective { fov_y: 60f32.to_radians() },
            };
        }
        if ctx.pressed(Key::Char(' ')) {
            self.paused = !self.paused;
        }

        // Orbit with the mouse (positions are in cells).
        for e in ctx.events() {
            let Event::Mouse(m) = e else { continue };
            match m.kind {
                MouseKind::Down(MouseButton::Left) => self.drag = Some(m.pos),
                MouseKind::Drag(MouseButton::Left) => {
                    if let Some(last) = self.drag {
                        let d = m.pos - last;
                        self.orbit.rotate(d.x as f32 * 0.06, -d.y as f32 * 0.1);
                    }
                    self.drag = Some(m.pos);
                }
                MouseKind::Up(_) => self.drag = None,
                MouseKind::ScrollUp => self.orbit.zoom_by(1.15),
                MouseKind::ScrollDown => self.orbit.zoom_by(1.0 / 1.15),
                _ => {}
            }
        }
        if !self.paused {
            self.angle += ctx.dt();
            if self.drag.is_none() {
                self.orbit.rotate(ctx.dt() * 0.12, 0.0);
            }
        }
        self.orbit.apply(&mut self.r3d.camera);
        if let Projection::Orthographic { .. } = self.r3d.camera.projection {
            self.r3d.camera.projection = Projection::Orthographic { height: self.orbit.distance * 0.9 };
        }

        // Pick: nearest bounding sphere under the mouse.
        self.hover = ctx.mouse().filter(|m| self.r3d.view().contains(*m)).and_then(|m| {
            let ray = self.r3d.cell_ray(m);
            self.objects
                .iter()
                .enumerate()
                .filter_map(|(i, o)| ray.hit_sphere(o.pos, o.radius).map(|t| (i, t)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        });
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        let size = s.size();
        let panel = Rect::new(0, 0, PANEL_W.min(size.x / 3), size.y);
        let mut view = Rect::new(panel.w, 0, size.x - panel.w, size.y);
        // Pixels: the picture covers the whole window under the grid; the
        // panel's opaque cells sit on top of it.
        let pixels = self.pixels && self.use_gpu && self.shared && ctx.layer_px().is_some();
        if pixels {
            view = s.rect();
        }

        let start = std::time::Instant::now();
        self.r3d.fit(view, self.style.mode.sub(), ctx.cell_aspect());
        self.r3d.shadow = self.shadows.then(|| Shadow {
            center: self.orbit.target,
            radius: 7.0,
            resolution: 512,
            ..Shadow::default()
        });
        self.r3d.fog = self.fog.then_some(Fog { color: Vec3::new(0.04, 0.05, 0.1), density: 0.15, start: 5.0 });
        self.style.glow = self.glow.then(Glow::default);
        // The orb circles with the scene's clock, so pause freezes it too.
        let a = self.angle;
        let light_pos = Vec3::new(3.5 * (a * 0.7).cos(), 2.2, 3.5 * (a * 0.7).sin());
        // Brighter than white, so it glows.
        let orb_mat = Material { unlit: true, ..Material::color(Vec3::new(3.0, 1.2, 2.8)) };
        let orb_model = Mat4::from_translation(light_pos);
        self.r3d.lights = vec![
            Light::Directional { dir: Vec3::new(-0.4, -1.0, -0.5).normalize(), color: Vec3::splat(0.85) },
            Light::Point { pos: light_pos, color: Vec3::new(1.0, 0.3, 0.9) * 1.4, range: 7.0 },
        ];
        let mut floor_mat = Material { specular: 0.0, ..Material::color(Vec3::splat(0.22)) };
        if self.textured {
            floor_mat = Material { texture: Some(TILES), uv_scale: Vec2::splat(6.0), ..floor_mat };
            floor_mat.color = Vec3::splat(0.45);
        }
        let mats: Vec<(Mat4, Material)> = self
            .objects
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let mut mat = o.material;
                if self.textured && o.name == "cube" {
                    mat.texture = Some(CRATE);
                    mat.color = Vec3::ONE;
                }
                if self.hover == Some(i) {
                    mat.emissive = Vec3::splat(0.25);
                }
                (self.model(o), mat)
            })
            .collect();
        match self.gpu.as_mut().filter(|_| self.use_gpu) {
            Some(g) => {
                // Same camera, lights and view as the CPU renderer (which still does picking).
                g.r.camera = self.r3d.camera;
                g.r.lights = self.r3d.lights.clone();
                g.r.ambient = self.r3d.ambient;
                g.r.shadow = self.r3d.shadow;
                g.r.fog = self.r3d.fog;
                g.r.bloom = self.glow.then(Bloom::default);
                match ctx.layer_px().filter(|_| pixels) {
                    Some(px) => g.r.fit_pixels(view, px),
                    None => g.r.fit(view, self.style.mode.sub(), ctx.cell_aspect()),
                }
                g.r.begin(Vec3::ZERO);
                // Surface glyphs: a ramp on the floor and round things,
                // varied dense text on the crate.
                let glyphs = |set, size, jitter, mapping| {
                    self.surface.then_some(SurfaceGlyphs::new(set, size).jitter(jitter).mapping(mapping))
                };
                let floor_mat = Material { glyphs: glyphs(g.ramp, 0.14, 0.0, GlyphMapping::Box), ..floor_mat };
                g.r.draw(g.meshes[0], Mat4::IDENTITY, &floor_mat);
                for (((model, mat), id), o) in mats.iter().zip(&g.meshes[1..]).zip(&self.objects) {
                    // Flat faces: Box. Curved meshes: rows follow the surface.
                    let g_mat = match o.name.as_str() {
                        "cube" => glyphs(g.text, 0.09, 4.0, GlyphMapping::Box),
                        _ => glyphs(g.ramp, 0.08, 0.0, GlyphMapping::Surface),
                    };
                    g.r.draw(*id, *model, &Material { glyphs: g_mat, ..*mat });
                }
                g.r.draw(*g.meshes.last().unwrap(), orb_model, &orb_mat);
                if pixels {
                    ctx.set_backdrop(Some(g.r.render_layer()));
                    s.fill(view, Cell::TRANSPARENT);
                } else if let Err(e) = g.r.render_ascii(s, &self.style) {
                    eprintln!("ascii_shader: GPU error ({e}), using the CPU renderer");
                    self.use_gpu = false;
                }
            }
            None => {
                self.r3d.begin(Vec3::ZERO);
                self.r3d.draw(&self.floor, Mat4::IDENTITY, &floor_mat);
                for (o, (model, mat)) in self.objects.iter().zip(&mats) {
                    self.r3d.draw(&o.mesh, *model, mat);
                }
                self.r3d.draw(&self.orb, orb_model, &orb_mat);
                self.r3d.end();
                ascii::draw_stable(self.r3d.raster(), s, view, &self.style, &mut self.history);
            }
        }
        if !pixels {
            ctx.set_backdrop(None);
            // Count cells whose glyph changed since last frame.
            let glyphs: Vec<char> = (view.y..view.y + view.h)
                .flat_map(|y| (view.x..view.x + view.w).map(move |x| (x, y)))
                .map(|(x, y)| s.get(pt(x, y)).map_or(' ', |c| c.glyph))
                .collect();
            if glyphs.len() == self.last_glyphs.len() {
                let n = glyphs.iter().zip(&self.last_glyphs).filter(|(a, b)| a != b).count();
                self.changes = self.changes * 0.9 + n as f32 * 0.1;
                if glyphs.len() == self.before_glyphs.len() {
                    let back = (0..glyphs.len())
                        .filter(|&i| glyphs[i] == self.before_glyphs[i] && glyphs[i] != self.last_glyphs[i])
                        .count();
                    self.flicker = self.flicker * 0.9 + back as f32 * 0.1;
                }
            }
            self.before_glyphs = std::mem::replace(&mut self.last_glyphs, glyphs);
        }
        self.frame_ms = self.frame_ms * 0.9 + start.elapsed().as_secs_f32() * 1000.0 * 0.1;

        // Label the hovered object, placed with world_to_cell.
        if let Some(o) = self.hover.map(|i| &self.objects[i])
            && let Some(c) = self.r3d.world_to_cell(o.pos + Vec3::Y * (o.radius + 0.3))
        {
            let text = format!(" {} ", o.name);
            let at = c - pt(text.chars().count() as i32 / 2, 0);
            if view.contains(at) {
                s.print(at, &text, Rgba::BLACK, rgb(255, 230, 120));
            }
        }

        // 2D panel.
        let none = Rgba::TRANSPARENT;
        s.fill(panel, Cell::new(' ', Rgba::WHITE, rgb(14, 16, 24)));
        s.frame_titled(panel, "ascii shader", BoxStyle::Rounded, rgb(110, 170, 220), none);
        let mut lines: Vec<String> = Vec::new();
        for (i, m) in Mode::ALL.iter().enumerate() {
            let mark = if *m == self.style.mode { "[#ff8]▶" } else { " [#888]" };
            lines.push(format!("{mark} {} {}[/]", i + 1, m.name()));
        }
        let color = ["full", "mono", "gray"][self.color_mode];
        let bg = ["keep", "shade", "solid"][self.bg_mode];
        let proj = match self.r3d.camera.projection {
            Projection::Perspective { .. } => "persp",
            Projection::Orthographic { .. } => "ortho",
        };
        let (w, h) = (self.r3d.raster().width(), self.r3d.raster().height());
        lines.extend([
            String::new(),
            format!("[#fff]c[/] color   [#8cf]{color}[/]"),
            format!("[#fff]b[/] bg      [#8cf]{bg}[/]"),
            format!("[#fff]d[/] dither  [#8cf]{}[/]", if self.style.dither { "on" } else { "off" }),
            format!("[#fff]h[/] hold    [#8cf]{}[/]", if self.style.stability.is_some() { "on" } else { "off" }),
            format!("[#888]  changes {:.0}/f[/]", self.changes),
            format!("[#888]  flicker {:.0}/f[/]", self.flicker),
            format!("[#fff][[ ][/] edges  [#8cf]{:.2}[/]", self.style.edge_threshold),
            format!("[#fff]e E[/] expo   [#8cf]{:.2}[/]", self.style.exposure),
            format!("[#fff]o[/] proj    [#8cf]{proj}[/]"),
            format!("[#fff]g[/] render  [#8cf]{}[/]", if self.use_gpu { "gpu" } else { "cpu" }),
            format!(
                "[#fff]p[/] output  [#8cf]{}[/]",
                if pixels {
                    "pixels"
                } else if self.shared {
                    "ascii"
                } else {
                    "ascii only"
                }
            ),
            format!(
                "[#fff]u[/] glyphs  [#8cf]{}[/]",
                match (self.surface, pixels) {
                    (false, _) => "off",
                    (true, true) => "on",
                    (true, false) => "on (p)",
                }
            ),
            format!("[#fff]t[/] texture [#8cf]{}[/]", if self.textured { "on" } else { "off" }),
            format!("[#fff]s[/] shadows [#8cf]{}[/]", if self.shadows { "on" } else { "off" }),
            format!("[#fff]f[/] fog     [#8cf]{}[/]", if self.fog { "on" } else { "off" }),
            format!("[#fff]l[/] glow    [#8cf]{}[/]", if self.glow { "on" } else { "off" }),
            String::new(),
            "[#fff]drag[/] orbit".into(),
            "[#fff]wheel[/] zoom".into(),
            "[#fff]space[/] pause  [#fff]q[/] quit".into(),
            String::new(),
            format!("[#888]{} fps · 3D {:.1} ms[/]", ctx.fps().round(), self.frame_ms),
            match self.gpu.as_ref().filter(|_| self.use_gpu) {
                Some(g) => format!("[#888]{}×{} px · {} tris[/]", g.r.size().0, g.r.size().1, g.r.stats.triangles),
                None => format!("[#888]{}×{} px · {} tris[/]", w, h, self.r3d.stats.triangles_drawn),
            },
            format!("[#888]view {}×{} cells[/]", view.w, view.h),
        ]);
        for (i, text) in lines.iter().enumerate() {
            let y = 2 + i as i32;
            if y < panel.bottom() {
                s.print_markup(pt(panel.x + 2, y), text, Rgba::GRAY, none);
            }
        }
    }
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let obj = std::env::args().skip(1).find(|a| !a.starts_with("--"));
    let config =
        Config {
            title: "a.engine · ascii shader".into(), cols: 140, rows: 48, fit_window: true, ..Default::default()
        };
    aengine::run(config, Shader::new(obj))
}
