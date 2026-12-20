//! A small software rasterizer: triangles → color, depth and normal buffers.
//!
//! Output is meant to be turned into glyphs (see [`crate::ascii`]), so the
//! buffers are small (a few hundred thousand pixels) and every pixel also
//! keeps its depth and normal for edge detection.

use ae_core::{Point, Rect};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4, Vec4Swizzles};

use crate::lighting::{Fog, Shadow, ShadowMap};
use crate::texture::{Texture, TextureId};

use crate::camera::{Camera3D, Ray};
use crate::mesh::Mesh;

/// Pixel buffers. Colors are 0..1 (display space). An empty pixel has
/// `depth == f32::INFINITY` and keeps the clear color.
#[derive(Clone, Debug)]
pub struct Raster {
    w: usize,
    h: usize,
    /// Colour per pixel, row-major.
    pub color: Vec<Vec3>,
    /// Distance in front of the camera (view-space depth), INFINITY = empty.
    pub depth: Vec<f32>,
    /// World-space normal, zero = empty or unknown (images).
    pub normal: Vec<Vec3>,
    /// Depth-test value (NDC z, 0..1).
    zbuf: Vec<f32>,
    /// Pixel width / height on screen.
    pub pixel_aspect: f32,
}

impl Raster {
    /// `w × h` empty pixels, each `pixel_aspect` wide per unit high.
    pub fn new(w: usize, h: usize, pixel_aspect: f32) -> Self {
        let n = w * h;
        Self {
            w,
            h,
            color: vec![Vec3::ZERO; n],
            depth: vec![f32::INFINITY; n],
            normal: vec![Vec3::ZERO; n],
            zbuf: vec![f32::INFINITY; n],
            pixel_aspect,
        }
    }

    /// Width in pixels.
    pub fn width(&self) -> usize {
        self.w
    }
    /// Height in pixels.
    pub fn height(&self) -> usize {
        self.h
    }

    /// Physical width / height of the whole buffer.
    pub fn aspect(&self) -> f32 {
        self.w as f32 / self.h.max(1) as f32 * self.pixel_aspect
    }

    /// The index of pixel (x, y) in the buffers.
    pub fn index(&self, x: usize, y: usize) -> usize {
        y * self.w + x
    }

    /// Whether pixel `i` was drawn on.
    pub fn is_covered(&self, i: usize) -> bool {
        self.depth[i].is_finite()
    }

    /// Empties every pixel, coloured `color`.
    pub fn clear(&mut self, color: Vec3) {
        // (In bands on threads: a 720p clear writes ~37 MB.)
        let rows = self.h.div_ceil(band_count(self.w, self.h)).max(1);
        let n = rows * self.w.max(1);
        let bands: Vec<_> = self
            .color
            .chunks_mut(n)
            .zip(self.depth.chunks_mut(n))
            .zip(self.normal.chunks_mut(n))
            .zip(self.zbuf.chunks_mut(n))
            .collect();
        for_each_band(bands, |(((c, d), nm), z)| {
            c.fill(color);
            d.fill(f32::INFINITY);
            nm.fill(Vec3::ZERO);
            z.fill(f32::INFINITY);
        });
    }

    /// Resize (contents are cleared to black).
    pub fn resize(&mut self, w: usize, h: usize, pixel_aspect: f32) {
        if (w, h) != (self.w, self.h) {
            *self = Raster::new(w, h, pixel_aspect);
        }
        self.pixel_aspect = pixel_aspect;
    }

    /// Wrap a picture: every opaque pixel is "covered" at depth 1, fully
    /// transparent pixels are empty. `rgba` is row-major, 4 bytes per pixel.
    pub fn from_rgba(w: usize, h: usize, rgba: &[u8], pixel_aspect: f32) -> Self {
        let mut r = Raster::new(w, h, pixel_aspect);
        for (i, px) in rgba.as_chunks::<4>().0.iter().take(w * h).enumerate() {
            let a = px[3] as f32 / 255.0;
            r.color[i] = Vec3::new(px[0] as f32, px[1] as f32, px[2] as f32) / 255.0 * a;
            if px[3] > 0 {
                r.depth[i] = 1.0;
                r.zbuf[i] = 0.5;
            }
        }
        r
    }

    /// Pixel center → normalized device coords (y up).
    pub fn pixel_to_ndc(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(x / self.w as f32 * 2.0 - 1.0, 1.0 - y / self.h as f32 * 2.0)
    }
}

/// A light. Colors may exceed 1 for strong lights.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Light {
    /// Parallel light travelling along `dir` (e.g. sunlight).
    Directional {
        /// The way it travels (unit length).
        dir: Vec3,
        /// Its colour and strength (1 = white at full).
        color: Vec3,
    },
    /// Light from a point, fading to zero at `range`.
    Point {
        /// Where it is.
        pos: Vec3,
        /// Its colour and strength at the centre.
        color: Vec3,
        /// Where it fades to nothing.
        range: f32,
    },
}

/// How a surface reacts to light.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Material {
    #[serde(skip_serializing_if = "unchanged::material_color")]
    /// The surface's colour (0..1 linear).
    pub color: Vec3,
    /// Light added regardless of lights (glow).
    #[serde(skip_serializing_if = "unchanged::material_emissive")]
    pub emissive: Vec3,
    /// Shininess highlight strength (0 = matte) and sharpness.
    #[serde(skip_serializing_if = "unchanged::material_specular")]
    pub specular: f32,
    #[serde(skip_serializing_if = "unchanged::material_shininess")]
    /// How sharp the highlight is (higher is smaller).
    pub shininess: f32,
    /// Ignore lights: draw `color` as is.
    #[serde(skip_serializing_if = "unchanged::material_unlit")]
    pub unlit: bool,
    /// Draw back faces too (thin objects, open meshes).
    #[serde(skip_serializing_if = "unchanged::material_double_sided")]
    pub double_sided: bool,
    /// Texture multiplied into `color` (see `Renderer3D::add_texture`).
    #[serde(skip_serializing_if = "unchanged::material_texture")]
    pub texture: Option<TextureId>,
    /// UV multiplier, to repeat a texture across a surface.
    #[serde(skip_serializing_if = "unchanged::material_uv_scale")]
    pub uv_scale: Vec2,
    /// Pixels whose texture alpha is below this are not drawn (leaves,
    /// grass, fences). 0 = off.
    #[serde(skip_serializing_if = "unchanged::material_alpha_cutoff")]
    pub alpha_cutoff: f32,
    /// Glyphs painted on the surface (world-anchored ASCII). Only the GPU
    /// pixel output draws them (`Gpu3D::render_layer`); the screen-grid
    /// paths and the CPU renderer shade the surface plainly.
    #[serde(skip_serializing_if = "unchanged::material_glyphs")]
    pub glyphs: Option<SurfaceGlyphs>,
    /// GPU (`ae_gpu3d`): take point lights from the ground field's light
    /// map instead of trying each light per pixel: one texture read however
    /// many small lights there are. For ground at the field's height, or
    /// on the terrain given to `Gpu3D::set_terrain`. The CPU renderer lights it as usual.
    #[serde(skip_serializing_if = "unchanged::material_field_lit")]
    pub field_lit: bool,
    /// GPU (`ae_gpu3d`): whether the surface moves with the ground field
    /// (water waves, dents in snow or sand). Use an upward-facing, finely
    /// divided mesh. The CPU renderer draws it flat.
    #[serde(skip_serializing_if = "unchanged::material_field_surface")]
    pub field_surface: FieldSurface,
    /// Fades into the fog with distance. Off for the sky (a moon, stars,
    /// far mountains painted on a dome), which the fog doesn't reach.
    #[serde(skip_serializing_if = "unchanged::material_fog")]
    pub fog: bool,
    /// GPU hybrid render (`Gpu3D::render_hybrid`): painted as a picture
    /// behind the letters instead of turned into letters. For ground under
    /// grass strokes: as letters, a floor or terrain is rows of dots. It
    /// still hides what is behind it.
    #[serde(skip_serializing_if = "unchanged::material_painted")]
    pub painted: bool,
    /// The texture placed by world position instead of the mesh's UVs
    /// (projected along the surface's main axis, `uv_scale` repeats per
    /// meter): neighbouring objects, such as wall blocks, continue one
    /// texture instead of each repeating the same tile. GPU only.
    #[serde(skip_serializing_if = "unchanged::material_world_uv")]
    pub world_uv: bool,
    /// A painted surface keeps its full light in a hybrid frame instead of
    /// the dimmed `Gpu3D::painted_light` meant for ground under grass:
    /// ASCII art, signs, anything that should read as it is drawn.
    #[serde(skip_serializing_if = "unchanged::material_painted_full")]
    pub painted_full: bool,
    /// A character (a hero, a villager, a creature): in letters
    /// (`Gpu3D::render_hybrid`) it reads as a dark silhouette with pale
    /// letters on it, never lost in the dark (`Style::figure_floor`), ringed
    /// in black wherever it stands before the scenery, however close. So
    /// it stands out from walls and ground in the same light. GPU only.
    #[serde(skip_serializing_if = "unchanged::material_figure")]
    pub figure: bool,
    /// Terrain layers ([`Splat`]): the mesh's vertex colors become layer
    /// weights, and each glyph cell takes one layer's glyphs and color.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub splat: Option<Splat>,
}

/// A glyph set registered with a renderer (`Gpu3D::add_glyph_set`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphSetId(pub u32);

crate::named_id!(GlyphSetId, "glyph set");

/// How glyph cells are laid out on a surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum GlyphMapping {
    /// From the object's own position, projected along the axis the
    /// surface faces most (x, y or z), upright on walls. Glyphs move and
    /// turn with the object; scaled objects keep the glyph size.
    #[default]
    Box,
    /// Along the mesh's UV directions, with `size` still in world units:
    /// glyph rows follow the surface, so curved meshes (torus, sphere,
    /// cylinder) wrap smoothly. The glyph count per UV unit is rounded to
    /// a whole number, so rows meet cleanly where UVs wrap around.
    Surface,
    /// From the mesh UVs (after `uv_scale`): `size` is a glyph's height
    /// in UV units. For surfaces that need glyphs to follow a layout.
    Uv,
    /// On a fixed grid on the screen, like a font: `size` is a glyph's
    /// height in output pixels (at full resolution). Rows stay level
    /// whatever the surface does, and the surface slides under the grid as
    /// it moves: the classic "ASCII shader" look on objects.
    Screen,
    /// Like `Box`, but from the world position and normal: one grid
    /// running across every object, so tiles, wall blocks and terrain
    /// pieces placed side by side read as one surface (no seams, no
    /// repeated pattern per piece). For things that don't move.
    World,
    /// Letters on a screen grid sized and anchored by each object: `size`
    /// is a glyph's height as a proportion of the object's height on the
    /// screen (0.1: about ten rows from its top to its bottom), kept
    /// within `Gpu3D::letter_px`; the grid is anchored at the object's
    /// center, so the letters travel with it and stay level. Big things
    /// get big letters and small things small ones, and each material its
    /// own proportion. In `Gpu3D::render_hybrid` such surfaces are drawn
    /// as letters behind the grid's cells (GPU only).
    Object,
}

/// Glyphs on a surface. Each glyph cell is lit at its center; that
/// brightness picks a glyph from the set (sparse for dark, dense for
/// bright), drawn in `ink` over `paper`, both multiplied by the lit color
/// there (so a texture colors glyphs one by one). Far away, glyphs fade
/// into their average tone.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SurfaceGlyphs {
    /// The glyphs painted.
    pub set: GlyphSetId,
    /// Glyph height in world units (`Box`, `Surface`), UV units (`Uv`) or
    /// output pixels (`Screen`); the width
    /// follows the font's cell shape.
    pub size: f32,
    #[serde(skip_serializing_if = "unchanged::glyphs_mapping")]
    /// How glyphs are laid on the surface.
    pub mapping: GlyphMapping,
    /// Brightness to density: higher fills dim areas with denser glyphs.
    #[serde(skip_serializing_if = "unchanged::glyphs_gain")]
    pub gain: f32,
    /// Random spread of the pick, in glyphs. 0 = a strict ramp; 2–6 gives
    /// varied "inscribed text" with the same overall density.
    #[serde(skip_serializing_if = "unchanged::glyphs_jitter")]
    pub jitter: f32,
    /// Glyph color = lit color × `ink` (per channel: tint glyphs).
    #[serde(skip_serializing_if = "unchanged::glyphs_ink")]
    pub ink: Vec3,
    /// Background between glyphs = lit color × `paper` (black = none;
    /// raise it for fuller, less empty surfaces).
    #[serde(skip_serializing_if = "unchanged::glyphs_paper")]
    pub paper: Vec3,
    /// Light the paper at every pixel, so it shades smoothly across each
    /// glyph cell. Off (the default), it takes the cell's light like the
    /// glyph: one tone per cell, faint steps where light falls off fast,
    /// and the surface is lit once instead of twice (much cheaper).
    #[serde(skip_serializing_if = "unchanged::glyphs_smooth_paper")]
    pub smooth_paper: bool,
}

/// For files that leave fields out (the set must be named).
impl Default for SurfaceGlyphs {
    fn default() -> Self {
        Self::new(GlyphSetId(0), 0.1)
    }
}

impl SurfaceGlyphs {
    /// Glyphs of `set`, `size` tall, laid out in a box around the object.
    pub fn new(set: GlyphSetId, size: f32) -> Self {
        Self {
            set,
            size,
            mapping: GlyphMapping::Box,
            gain: 1.0,
            jitter: 0.0,
            ink: Vec3::splat(1.4),
            paper: Vec3::splat(0.15),
            smooth_paper: false,
        }
    }

    /// See [`SurfaceGlyphs::smooth_paper`].
    pub fn smooth_paper(self, on: bool) -> Self {
        Self { smooth_paper: on, ..self }
    }

    /// The same, laid out this way.
    pub fn mapping(self, mapping: GlyphMapping) -> Self {
        Self { mapping, ..self }
    }

    /// The same, glyphs shifted at random this much.
    pub fn jitter(self, jitter: f32) -> Self {
        Self { jitter, ..self }
    }

    /// Glyph and background color multipliers.
    pub fn colors(self, ink: Vec3, paper: Vec3) -> Self {
        Self { ink, paper, ..self }
    }
}

/// One terrain layer of a [`Splat`]: its glyph set, color and gain.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SplatLayer {
    /// Its glyphs.
    pub set: GlyphSetId,
    /// Multiplies the material color (and texture) where this layer shows.
    pub color: Vec3,
    /// Brightness to glyph density, as [`SurfaceGlyphs::gain`] (rock wants
    /// less than grass, so its lit faces don't fill with dense glyphs).
    #[serde(default = "one")]
    pub gain: f32,
}

fn one() -> f32 {
    1.0
}

impl SplatLayer {
    /// A layer of `set` in `color`, gain 1.
    pub fn new(set: GlyphSetId, color: Vec3) -> Self {
        Self { set, color, gain: 1.0 }
    }

    /// The same with this gain.
    pub fn gain(self, gain: f32) -> Self {
        Self { gain, ..self }
    }
}

/// Terrain splatting: up to four surface layers (grass, dirt, rock, sand)
/// on one mesh. The vertex colors hold the weights: red, green and blue
/// are layers 1 to 3, layer 0 takes what's left (see
/// [`crate::Heightmap::splat_mesh`]). Each glyph cell picks one layer by
/// the weights at its center (mixed cells where layers meet, so the
/// boundary frays glyph by glyph) and draws with its glyph set, color and
/// gain; the rest of [`SurfaceGlyphs`] (size, layout, ink, paper) is shared.
/// The color between glyphs blends smoothly.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Splat {
    /// Layers 0 to 3 (`None`: unused).
    pub layers: [Option<SplatLayer>; 4],
}

impl Splat {
    /// Layers 0, 1, ... in order (up to four).
    pub fn new(layers: &[SplatLayer]) -> Self {
        let mut l = [None; 4];
        for (slot, layer) in l.iter_mut().zip(layers) {
            *slot = Some(*layer);
        }
        Self { layers: l }
    }

    /// The four weights from a vertex color (layer 0 takes what's left).
    pub fn weights(color: Vec3) -> [f32; 4] {
        let c = color.max(Vec3::ZERO);
        [(1.0 - c.x - c.y - c.z).max(0.0), c.x, c.y, c.z]
    }

    /// The layers' colors blended by a vertex color's weights (the CPU
    /// renderer's version; missing layers count as white).
    pub fn blend(&self, color: Vec3) -> Vec3 {
        let w = Self::weights(color);
        let sum: f32 = w.iter().sum::<f32>().max(1e-6);
        self.layers.iter().zip(w).map(|(l, w)| l.map_or(Vec3::ONE, |l| l.color) * w).sum::<Vec3>() / sum
    }
}

/// How a surface follows the GPU ground field (see `ae_gpu3d::GroundField`).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FieldSurface {
    /// Stays as modelled.
    #[default]
    Solid,
    /// Rises and falls with the water layer (ripples, splashes, swells
    /// from the winds) and takes its normals from it. `reflect` is the
    /// color mirrored from the sky, strongest at grazing angles (Fresnel),
    /// so every ripple shows as a change of light.
    Water {
        /// The sky colour it mirrors.
        reflect: Vec3,
    },
    /// Sinks where pushed (footprints, tracks): up to `depth` world units
    /// at a full dent, filling back in over time.
    Soft {
        /// The deepest dent (world units).
        depth: f32,
    },
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            emissive: Vec3::ZERO,
            specular: 0.25,
            shininess: 24.0,
            unlit: false,
            double_sided: false,
            texture: None,
            uv_scale: Vec2::ONE,
            alpha_cutoff: 0.0,
            glyphs: None,
            field_lit: false,
            field_surface: FieldSurface::Solid,
            fog: true,
            painted: false,
            world_uv: false,
            painted_full: false,
            figure: false,
            splat: None,
        }
    }
}

impl Material {
    /// A matte surface of `color`.
    pub fn color(color: Vec3) -> Self {
        Self { color, ..Self::default() }
    }

    /// A textured material (white base color).
    pub fn textured(texture: TextureId) -> Self {
        Self { texture: Some(texture), ..Self::default() }
    }
}

/// Counts from the last frame (for overlays and tuning).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Triangles handed to `draw`.
    pub triangles_in: usize,
    /// Triangles left after culling and clipping.
    pub triangles_drawn: usize,
    /// Pixels shaded.
    pub pixels_shaded: usize,
}

#[derive(Clone, Copy, Debug)]
struct ClipVert {
    clip: Vec4,
    world: Vec3,
    normal: Vec3,
    color: Vec3,
    uv: Vec2,
}

impl ClipVert {
    fn lerp(&self, o: &ClipVert, t: f32) -> ClipVert {
        ClipVert {
            clip: self.clip.lerp(o.clip, t),
            world: self.world.lerp(o.world, t),
            normal: self.normal.lerp(o.normal, t),
            color: self.color.lerp(o.color, t),
            uv: self.uv.lerp(o.uv, t),
        }
    }
}

/// Draws meshes into a [`Raster`] through a [`Camera3D`].
///
/// To show 3D in part of the screen, call [`Renderer3D::fit`] each frame with
/// the grid rectangle, the sub-cell resolution and `Ctx::cell_aspect()`, then
/// convert with [`crate::ascii::draw`] into the same rectangle.
///
/// A frame is `begin`, any number of `draw`s (queued), then `end`, which
/// renders the shadow map (if any) and the scene. Read the result with
/// [`Renderer3D::raster`].
///
/// **Frozen** (since 2026-12-20). It stays as the reference the GPU
/// renderer (`ae_gpu3d::Gpu3D`) is tested against, the renderer where
/// there is no GPU, and `donut3d`'s and `ascii_shader`'s CPU mode, but new
/// look features are made on the GPU only. What it draws: meshes with
/// materials (color, texture, emissive, specular, cut-outs, surface glyphs,
/// terrain splat), directional and point lights, a shadow map, fog. What
/// only the GPU draws: glyph sprites and sprite fields (grass, moss),
/// particles, the ground field (water, pushed grass, its light), hybrid
/// frames (painted surfaces, letters of an object's own size, fine
/// letters), bloom and the pixel layer, the characters' rim light and
/// the letters' kept hue, levels of detail and skinning on the GPU. In a
/// terminal, 3D goes through `Gpu3D` too: it makes a headless device of
/// its own.
#[derive(Clone, Debug)]
pub struct Renderer3D {
    raster: Raster,
    /// Where the scene is seen from.
    pub camera: Camera3D,
    /// The lights (the first directional one casts the shadow).
    pub lights: Vec<Light>,
    /// Light that reaches everywhere, unshadowed.
    pub ambient: Vec3,
    /// Counts from the last frame.
    pub stats: Stats,
    view: Rect,
    sub: (u32, u32),
    view_proj: Mat4,
    textures: Vec<Texture>,
    /// Shadow map for the first directional light (`None` = no shadows).
    pub shadow: Option<Shadow>,
    /// Distance fog (`None` = clear air).
    pub fog: Option<Fog>,
    queue: Vec<Queued>,
    shadow_map: Option<ShadowMap>,
}

#[derive(Clone, Debug)]
struct Queued {
    verts: Vec<ClipVert>,
    tris: Vec<[u32; 3]>,
    mat: Material,
}

impl Renderer3D {
    /// A renderer for a `w`×`h` pixel buffer.
    pub fn new(w: usize, h: usize, pixel_aspect: f32) -> Self {
        Self {
            raster: Raster::new(w, h, pixel_aspect),
            camera: Camera3D::default(),
            lights: vec![Light::Directional { dir: Vec3::new(-0.5, -1.0, -0.6).normalize(), color: Vec3::ONE }],
            ambient: Vec3::splat(0.15),
            stats: Stats::default(),
            view: Rect::new(0, 0, w as i32, h as i32),
            sub: (1, 1),
            view_proj: Mat4::IDENTITY,
            textures: Vec::new(),
            shadow: None,
            fog: None,
            queue: Vec::new(),
            shadow_map: None,
        }
    }

    /// A renderer sized for a grid rectangle (see [`Renderer3D::fit`]).
    pub fn for_view(view: Rect, sub: (u32, u32), cell_aspect: f32) -> Self {
        let mut r = Self::new(1, 1, 1.0);
        r.fit(view, sub, cell_aspect);
        r
    }

    /// Size the buffers for `view` (grid cells) at `sub` pixels per cell.
    /// `cell_aspect` = cell width / height. Cheap if nothing changed.
    pub fn fit(&mut self, view: Rect, sub: (u32, u32), cell_aspect: f32) {
        let sub = (sub.0.max(1), sub.1.max(1));
        let (w, h) = ((view.w.max(1) as u32 * sub.0) as usize, (view.h.max(1) as u32 * sub.1) as usize);
        self.raster.resize(w, h, cell_aspect * sub.1 as f32 / sub.0 as f32);
        self.view = view;
        self.sub = sub;
    }

    /// The grid rectangle this renderer was fitted to.
    pub fn view(&self) -> Rect {
        self.view
    }

    /// Pixels per cell (across, down).
    pub fn sub(&self) -> (u32, u32) {
        self.sub
    }

    /// Clear to a background color and start a frame.
    pub fn begin(&mut self, background: Vec3) {
        self.raster.clear(background);
        self.stats = Stats::default();
        self.view_proj = self.camera.view_proj(self.raster.aspect());
        self.queue.clear();
    }

    /// The rendered frame (after [`Renderer3D::end`]).
    pub fn raster(&self) -> &Raster {
        debug_assert!(self.queue.is_empty(), "Renderer3D: call end() before reading the raster");
        &self.raster
    }

    /// The last shadow map rendered (for debugging views).
    pub fn shadow_map(&self) -> Option<&ShadowMap> {
        self.shadow_map.as_ref()
    }

    /// Render everything queued since `begin`: the shadow map, then the scene.
    ///
    /// With threads (`ae_core::jobs`, on through `aengine`'s default
    /// `parallel` feature), large rasters are drawn
    /// by several threads, each a band of rows drawing every triangle in
    /// order: the same pixels as one thread, bit for bit.
    pub fn end(&mut self) {
        let bands = band_count(self.raster.w, self.raster.h);
        self.end_in_bands(bands);
    }

    /// [`Renderer3D::end`] with the raster split into `bands` bands of rows.
    fn end_in_bands(&mut self, bands: usize) {
        let _s = ae_profile::span("raster 3d");
        let queue = std::mem::take(&mut self.queue);
        self.shadow_map = self.render_shadow(&queue, bands);
        // Clip and project once, in order, dropping what no band would
        // draw (back faces, off screen); the bands only test and fill.
        let (w, h) = (self.raster.w, self.raster.h);
        let all: Vec<(u32, [u32; 3])> =
            queue.iter().enumerate().flat_map(|(k, q)| q.tris.iter().map(move |&t| (k as u32, t))).collect();
        self.stats.triangles_in += all.len();
        let prepare = |part: &[(u32, [u32; 3])]| {
            let mut out = Vec::with_capacity(part.len());
            for &(k, t) in part {
                let q = &queue[k as usize];
                clip_near(t.map(|i| q.verts[i as usize]), |v| out.extend(Prepared::new(v, k, &q.mat, w, h)));
            }
            out
        };
        let chunks: Vec<&[(u32, [u32; 3])]> = all.chunks(all.len().div_ceil(bands.max(1)).max(256)).collect();
        let tris: Vec<Prepared> = if chunks.len() > 1 {
            let mut parts: Vec<Vec<Prepared>> = chunks.iter().map(|_| Vec::new()).collect();
            for_each_band(parts.iter_mut().zip(&chunks).collect(), |(out, part)| *out = prepare(part));
            parts.into_iter().flatten().collect()
        } else {
            chunks.first().map_or_else(Vec::new, |c| prepare(c))
        };
        // The raster is lent out to the bands; `self` is shared by them.
        let mut raster = std::mem::replace(&mut self.raster, Raster::new(0, 0, 1.0));
        let drawn: Vec<AtomicBool> = tris.iter().map(|_| AtomicBool::new(false)).collect();
        let shaded = AtomicUsize::new(0);
        let this = &*self;
        let rows = h.div_ceil(bands.max(1)).max(1);
        let n = rows * w.max(1);
        let bands: Vec<Band> = raster
            .zbuf
            .chunks_mut(n)
            .zip(raster.depth.chunks_mut(n))
            .zip(raster.color.chunks_mut(n))
            .zip(raster.normal.chunks_mut(n))
            .enumerate()
            .map(|(k, (((zbuf, depth), color), normal))| Band { y0: k * rows, w, zbuf, depth, color, normal })
            .collect();
        for_each_band(bands, |mut band| {
            let mut n = 0;
            for (t, d) in tris.iter().zip(&drawn) {
                if this.raster_tri(&mut band, &queue, t, &mut n) {
                    d.store(true, Ordering::Relaxed);
                }
            }
            shaded.fetch_add(n, Ordering::Relaxed);
        });
        self.raster = raster;
        self.stats.pixels_shaded += shaded.into_inner();
        self.stats.triangles_drawn += drawn.iter().filter(|d| d.load(Ordering::Relaxed)).count();
    }

    /// The shadowed light: the first directional one.
    fn shadow_light(&self) -> Option<(usize, Vec3)> {
        self.lights.iter().enumerate().find_map(|(i, l)| match *l {
            Light::Directional { dir, .. } => Some((i, dir)),
            _ => None,
        })
    }

    fn render_shadow(&self, queue: &[Queued], bands: usize) -> Option<ShadowMap> {
        let settings = self.shadow?;
        let (_, dir) = self.shadow_light()?;
        let size = settings.resolution() as usize;
        let view_proj = settings.view_proj(dir);
        let mut depth = vec![1.0f32; size * size];
        let n = size as f32;
        // (Triangle corners on the map, light-space positions, its vertex
        // numbers and queue entry.)
        type ShadowTri = ([Vec2; 3], [Vec3; 3], [u32; 3], usize);
        let mut tris: Vec<ShadowTri> = Vec::new();
        for (k, q) in queue.iter().enumerate() {
            let lc: Vec<Vec3> = q.verts.iter().map(|v| (view_proj * v.world.extend(1.0)).truncate()).collect();
            for t in &q.tris {
                let p = t.map(|i| lc[i as usize]);
                let sp = p.map(|c| Vec2::new((c.x + 1.0) * 0.5 * n, (1.0 - c.y) * 0.5 * n));
                tris.push((sp, p, *t, k));
            }
        }
        let rows = size.div_ceil(bands.max(1)).max(1);
        let bands: Vec<(usize, &mut [f32])> =
            depth.chunks_mut(rows * size.max(1)).enumerate().map(|(k, d)| (k * rows, d)).collect();
        for_each_band(bands, |(y0, band)| {
            let y1 = y0 + band.len() / size;
            for &(sp, p, t, k) in &tris {
                let q = &queue[k];
                // Cutout surfaces cast shadows per pixel: test the texture there too.
                let tex =
                    q.mat.texture.and_then(|t| self.textures.get(t.0 as usize)).filter(|_| q.mat.alpha_cutoff > 0.0);
                cover(
                    sp,
                    size,
                    (y0, y1),
                    |_| true,
                    |x, y, b, _| {
                        let z = b[0] * p[0].z + b[1] * p[1].z + b[2] * p[2].z;
                        if !(0.0..=1.0).contains(&z) {
                            return false;
                        }
                        if let Some(tex) = tex {
                            let uv = q.verts[t[0] as usize].uv * b[0]
                                + q.verts[t[1] as usize].uv * b[1]
                                + q.verts[t[2] as usize].uv * b[2];
                            if tex.sample(uv).w < q.mat.alpha_cutoff {
                                return false;
                            }
                        }
                        let d = &mut band[(y - y0) * size + x];
                        if z < *d {
                            *d = z;
                        }
                        true
                    },
                );
            }
        });
        Some(ShadowMap { size, depth, view_proj, settings })
    }

    /// The ray through the center of a grid cell (mouse picking).
    pub fn cell_ray(&self, cell: Point) -> Ray {
        let rel = cell - self.view.pos();
        let ndc = self
            .raster
            .pixel_to_ndc((rel.x as f32 + 0.5) * self.sub.0 as f32, (rel.y as f32 + 0.5) * self.sub.1 as f32);
        self.camera.ray(ndc, self.raster.aspect())
    }

    /// The grid cell showing a world point (labels over 3D), if in front.
    pub fn world_to_cell(&self, world: Vec3) -> Option<Point> {
        let ndc = self.camera.project(world, self.raster.aspect())?;
        let x = (ndc.x + 1.0) / 2.0 * self.view.w as f32;
        let y = (1.0 - ndc.y) / 2.0 * self.view.h as f32;
        Some(self.view.pos() + Point::new(x.floor() as i32, y.floor() as i32))
    }

    /// Register a texture for materials to use.
    pub fn add_texture(&mut self, texture: Texture) -> TextureId {
        self.textures.push(texture);
        TextureId(self.textures.len() as u32 - 1)
    }

    /// The texture `id`.
    pub fn texture(&self, id: TextureId) -> Option<&Texture> {
        self.textures.get(id.0 as usize)
    }

    /// Queue a mesh with a model transform (rendered by `end`).
    pub fn draw(&mut self, mesh: &Mesh, model: Mat4, mat: &Material) {
        let normal_m = Mat3::from_mat4(model).inverse().transpose();
        let vp = self.view_proj;
        let verts: Vec<ClipVert> = mesh
            .vertices
            .iter()
            .map(|v| {
                let world = model.transform_point3(v.pos);
                ClipVert {
                    clip: vp * world.extend(1.0),
                    world,
                    normal: (normal_m * v.normal).normalize_or_zero(),
                    color: match &mat.splat {
                        Some(splat) => splat.blend(v.color) * mat.color,
                        None => v.color * mat.color,
                    },
                    uv: v.uv * mat.uv_scale,
                }
            })
            .collect();
        let n = verts.len() as u32;
        // A mirroring model (negative determinant) turns the winding over:
        // turn it back, so front faces stay front faces.
        let mirrored = Mat3::from_mat4(model).determinant() < 0.0;
        // Bad indices: skip the triangle, don't panic.
        let tris = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| t.iter().all(|&i| i < n))
            .map(|&[a, b, c]| if mirrored { [a, c, b] } else { [a, b, c] })
            .collect();
        self.queue.push(Queued { verts, tris, mat: *mat });
    }

    /// Fill triangle `t` inside `band`; `shaded` counts the pixels.
    /// Returns whether it drew any.
    fn raster_tri(&self, band: &mut Band, queue: &[Queued], t: &Prepared, shaded: &mut usize) -> bool {
        let rows = band.zbuf.len() / band.w.max(1);
        if t.rows.1 <= band.y0 || t.rows.0 >= band.y0 + rows {
            return false;
        }
        let (v, mat, ndc, inv_w) = (&t.v, &queue[t.queued as usize].mat, &t.ndc, &t.inv_w);
        let w = band.w;
        let eye = self.camera.position;
        let shadow = self.shadow_map.as_ref();
        let shadow_light = self.shadow_light().map(|(i, _)| i);
        cover(
            t.sp,
            w,
            (band.y0, band.y0 + rows),
            |front| front || mat.double_sided,
            |x, y, b, front| {
                let z = b[0] * ndc[0].z + b[1] * ndc[1].z + b[2] * ndc[2].z;
                if !(0.0..=1.0).contains(&z) {
                    return false; // beyond the far plane
                }
                let i = (y - band.y0) * w + x;
                if z >= band.zbuf[i] {
                    return false;
                }
                // Perspective-correct weights.
                let pw = [b[0] * inv_w[0], b[1] * inv_w[1], b[2] * inv_w[2]];
                let sum = pw[0] + pw[1] + pw[2];
                let pw = pw.map(|k| k / sum);
                let lerp3 = |f: fn(&ClipVert) -> Vec3| f(&v[0]) * pw[0] + f(&v[1]) * pw[1] + f(&v[2]) * pw[2];
                let world = lerp3(|v| v.world);
                let mut n = lerp3(|v| v.normal).normalize_or_zero();
                if !front {
                    n = -n;
                }
                let mut base = lerp3(|v| v.color);
                if let Some(tex) = mat.texture.and_then(|t| self.textures.get(t.0 as usize)) {
                    let uv = v[0].uv * pw[0] + v[1].uv * pw[1] + v[2].uv * pw[2];
                    let t = tex.sample(uv);
                    if t.w < mat.alpha_cutoff {
                        return false;
                    }
                    base *= t.truncate();
                }
                let lit = match (shadow, shadow_light) {
                    (Some(sm), Some(li)) if !mat.unlit => Some((li, sm.visibility(world, n))),
                    _ => None,
                };
                let mut color = if mat.unlit { base + mat.emissive } else { self.shade(world, n, base, eye, mat, lit) };
                if let Some(fog) = self.fog.as_ref().filter(|_| mat.fog) {
                    color = fog.apply(color, (world - eye).length());
                }
                band.zbuf[i] = z;
                band.depth[i] = self.camera.linear_depth(z);
                band.color[i] = color;
                band.normal[i] = n;
                *shaded += 1;
                true
            },
        )
    }

    /// `shadow` = (light index, visibility) for the shadowed light.
    fn shade(&self, pos: Vec3, n: Vec3, base: Vec3, eye: Vec3, mat: &Material, shadow: Option<(usize, f32)>) -> Vec3 {
        let mut diffuse = self.ambient;
        let mut spec = Vec3::ZERO;
        let view_dir = (eye - pos).normalize_or_zero();
        for (li, l) in self.lights.iter().enumerate() {
            let (to_light, mut color) = match *l {
                Light::Directional { dir, color } => (-dir.normalize_or_zero(), color),
                Light::Point { pos: lp, color, range } => {
                    let d = lp - pos;
                    let dist = d.length();
                    let k = (1.0 - dist / range.max(1e-4)).max(0.0);
                    (d / dist.max(1e-6), color * k * k)
                }
            };
            let ndl = n.dot(to_light);
            if ndl <= 0.0 {
                continue;
            }
            if let Some((si, vis)) = shadow
                && si == li
            {
                color *= vis;
            }
            diffuse += color * ndl;
            if mat.specular > 0.0 {
                let half = (to_light + view_dir).normalize_or_zero();
                spec += color * mat.specular * n.dot(half).max(0.0).powf(mat.shininess);
            }
        }
        base * diffuse + spec + mat.emissive
    }
}

/// Clip against the near plane (z ≥ 0) so geometry crossing the camera
/// never explodes; `out` gets the 0–2 resulting triangles.
fn clip_near(tri: [ClipVert; 3], mut out: impl FnMut([ClipVert; 3])) {
    let inside = |v: &ClipVert| v.clip.z >= 0.0 && v.clip.w > 1e-6;
    let n_in = tri.iter().filter(|v| inside(v)).count();
    if n_in == 3 {
        out(tri);
        return;
    }
    if n_in == 0 {
        return;
    }
    // Sutherland–Hodgman on one plane.
    let mut poly: Vec<ClipVert> = Vec::with_capacity(4);
    for i in 0..3 {
        let (a, b) = (tri[i], tri[(i + 1) % 3]);
        let (da, db) = (a.clip.z, b.clip.z);
        if inside(&a) {
            poly.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            let t = da / (da - db);
            let v = a.lerp(&b, t);
            if v.clip.w > 1e-6 {
                poly.push(v);
            }
        }
    }
    for k in 1..poly.len().saturating_sub(1) {
        out([poly[0], poly[k], poly[k + 1]]);
    }
}

/// A clipped triangle projected to the screen, ready for any band.
struct Prepared {
    v: [ClipVert; 3],
    /// Its draw in the queue (for the material).
    queued: u32,
    inv_w: [f32; 3],
    ndc: [Vec3; 3],
    sp: [Vec2; 3],
    /// The rows it may touch (start, end).
    rows: (usize, usize),
}

impl Prepared {
    /// `None` when [`cover`] would draw none of it anywhere: facing away
    /// (by the same exact area test), flat, or off screen.
    fn new(v: [ClipVert; 3], queued: u32, mat: &Material, w: usize, h: usize) -> Option<Self> {
        let inv_w = v.map(|v| 1.0 / v.clip.w);
        let ndc = [0, 1, 2].map(|i| v[i].clip.xyz() * inv_w[i]);
        let sp = ndc.map(|n| Vec2::new((n.x + 1.0) * 0.5 * w as f32, (1.0 - n.y) * 0.5 * h as f32));
        if sp.iter().all(|p| p.is_finite() && p.abs().max_element() <= 1e9) {
            let area = cover_area(sp);
            if area == 0 || (area > 0 && !mat.double_sided) {
                return None;
            }
            let (lo, hi) = (sp[0].min(sp[1]).min(sp[2]), sp[0].max(sp[1]).max(sp[2]));
            if hi.x < 0.0 || hi.y < 0.0 || lo.x > w as f32 || lo.y > h as f32 {
                return None;
            }
            let rows = (lo.y.floor().clamp(0.0, h as f32) as usize, (hi.y.ceil() + 1.0).clamp(0.0, h as f32) as usize);
            Some(Self { v, queued, inv_w, ndc, sp, rows })
        } else {
            // (`cover` refuses these too.)
            None
        }
    }
}

/// Rows `y0..` of the raster's buffers, lent to one thread.
struct Band<'a> {
    y0: usize,
    w: usize,
    zbuf: &'a mut [f32],
    depth: &'a mut [f32],
    color: &'a mut [Vec3],
    normal: &'a mut [Vec3],
}

/// Bands to split a `w`×`h` raster into: one for small ones (threads cost
/// more than they save), else a few per thread so they even out.
pub(crate) fn band_count(w: usize, h: usize) -> usize {
    if !ae_core::jobs::parallel() || w * h < 128 * 128 {
        return 1;
    }
    (ae_core::jobs::threads() * 3).min(h / 8).max(1)
}

/// Run `f` on each band (on the job threads).
pub(crate) fn for_each_band<B: Send>(bands: Vec<B>, f: impl Fn(B) + Sync + Send) {
    ae_core::jobs::for_each(bands, f);
}

/// Sub-pixel steps of [`cover`]'s integer edge functions.
const SUB: f32 = 256.0;

fn cover_points(sp: [Vec2; 3]) -> [(i64, i64); 3] {
    sp.map(|p| ((p.x * SUB).round() as i64, (p.y * SUB).round() as i64))
}

fn iedge(a: (i64, i64), b: (i64, i64), p: (i64, i64)) -> i128 {
    (b.0 - a.0) as i128 * (p.1 - a.1) as i128 - (b.1 - a.1) as i128 * (p.0 - a.0) as i128
}

/// [`cover`]'s exact doubled area (negative: a front face, screen y down).
fn cover_area(sp: [Vec2; 3]) -> i128 {
    let q = cover_points(sp);
    iedge(q[0], q[1], q[2])
}

/// Exact triangle coverage on a `w`-wide pixel grid, rows `rows.0..rows.1`
/// only (pixel centers, top-left
/// fill rule, 1/256-pixel integer edge functions), so pixels on an edge
/// shared by two triangles are covered exactly once. `accept(front)` decides
/// whether to draw a facing (front = clockwise on screen, y down); `f(x, y,
/// barycentrics, front)` is called per covered pixel and returns whether it
/// drew. Returns whether any pixel was drawn.
fn cover(
    sp: [Vec2; 3],
    w: usize,
    rows: (usize, usize),
    accept: impl Fn(bool) -> bool,
    mut f: impl FnMut(usize, usize, [f32; 3], bool) -> bool,
) -> bool {
    if sp.iter().any(|p| !p.is_finite() || p.abs().max_element() > 1e9) {
        return false;
    }
    let q = cover_points(sp);
    let area = iedge(q[0], q[1], q[2]);
    // Screen y points down, so front faces (CCW in world) have area < 0.
    let front = area < 0;
    if area == 0 || !accept(front) {
        return false;
    }
    let min = sp[0].min(sp[1]).min(sp[2]);
    let max = sp[0].max(sp[1]).max(sp[2]);
    let x0 = min.x.floor().max(0.0) as i64;
    let y0 = min.y.floor().max(rows.0 as f32) as i64;
    let x1 = (max.x.ceil().min(w as f32) as i64) - 1;
    let y1 = (max.y.ceil().min(rows.1 as f32) as i64) - 1;
    if x0 > x1 || y0 > y1 {
        return false;
    }
    // Orient edges so "inside" is ≥ 0 regardless of winding.
    let s: i128 = if area < 0 { -1 } else { 1 };
    let ia = 1.0 / (area * s) as f64;
    // Top-left rule: a pixel exactly on an edge is inside only for top or
    // left edges (so exactly one of two neighbors owns it).
    let bias = |a: (i64, i64), b: (i64, i64)| -> i128 {
        let (dx, dy) = ((b.0 - a.0) as i128 * s, (b.1 - a.1) as i128 * s);
        if (dy == 0 && dx < 0) || dy > 0 { 0 } else { -1 }
    };
    let edges = [(q[1], q[2]), (q[2], q[0]), (q[0], q[1])];
    let biases = edges.map(|(a, b)| bias(a, b));
    let half = (SUB / 2.0) as i64;
    // Edge values change by a constant per pixel step: evaluate each row's
    // start exactly, then step with additions (no per-pixel multiplies).
    let step_x = edges.map(|(a, b)| -((b.1 - a.1) as i128) * SUB as i128 * s);
    let mut drawn = false;
    for y in y0..=y1 {
        let p = (x0 * SUB as i64 + half, y * SUB as i64 + half);
        let mut e = [0, 1, 2].map(|k| iedge(edges[k].0, edges[k].1, p) * s + biases[k]);
        for x in x0..=x1 {
            if e[0] >= 0 && e[1] >= 0 && e[2] >= 0 {
                let b = [0, 1, 2].map(|k| ((e[k] - biases[k]) as f64 * ia) as f32);
                drawn |= f(x as usize, y as usize, b, front);
            }
            for k in 0..3 {
                e[k] += step_x[k];
            }
        }
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Projection;

    fn renderer() -> Renderer3D {
        let mut r = Renderer3D::new(64, 48, 1.0);
        r.camera = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
        r
    }

    fn covered(r: &Raster) -> usize {
        (0..r.width() * r.height()).filter(|&i| r.is_covered(i)).count()
    }

    /// Bands (threads) give the same pixels and stats as one pass, bit for
    /// bit: every band draws every triangle in order.
    #[test]
    fn bands_draw_the_same_pixels_as_one_pass() {
        use crate::texture::Texture;
        let scene = |bands: usize| {
            let mut r = Renderer3D::new(173, 101, 1.0);
            r.camera = Camera3D::looking_at(Vec3::new(0.3, 2.0, 4.0), Vec3::new(0.0, 0.3, 0.0), 70.0);
            r.lights = vec![
                Light::Directional { dir: Vec3::new(-0.4, -1.0, -0.3).normalize(), color: Vec3::ONE },
                Light::Point { pos: Vec3::new(1.0, 1.0, 1.0), color: Vec3::new(1.0, 0.5, 0.2), range: 4.0 },
            ];
            r.shadow = Some(Shadow { radius: 6.0, resolution: 128, ..Shadow::default() });
            r.fog = Some(Fog { color: Vec3::new(0.0, 0.1, 0.2), density: 0.1, start: 1.0 });
            let stripes = r.add_texture(Texture::checker(8, Vec4::ONE, Vec4::ZERO));
            r.begin(Vec3::splat(0.05));
            r.draw(&Mesh::plane(40.0, 30), Mat4::IDENTITY, &Material::default());
            r.draw(&Mesh::sphere(0.8, 24, 16), Mat4::from_translation(Vec3::new(0.0, 0.8, 0.0)), &Material::default());
            let cut = Material { texture: Some(stripes), alpha_cutoff: 0.5, double_sided: true, ..Material::default() };
            r.draw(&Mesh::cube(1.0), Mat4::from_translation(Vec3::new(-1.2, 0.5, 0.5)), &cut);
            // Through the camera: clipped at the near plane.
            r.draw(&Mesh::cube(1.0), Mat4::from_translation(Vec3::new(0.3, 2.0, 4.0)), &cut);
            r.end_in_bands(bands);
            r
        };
        let one = scene(1);
        assert!(one.stats.pixels_shaded > 5000, "{:?}", one.stats);
        for bands in [3, 16] {
            let many = scene(bands);
            let r = (&one.raster, &many.raster);
            assert!(
                r.0.color
                    .iter()
                    .zip(&r.1.color)
                    .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits))
            );
            assert!(r.0.depth.iter().zip(&r.1.depth).all(|(a, b)| a.to_bits() == b.to_bits()));
            assert!(r.0.normal.iter().zip(&r.1.normal).all(|(a, b)| a == b));
            assert_eq!(one.shadow_map().unwrap().depth, many.shadow_map().unwrap().depth);
            assert_eq!(
                (one.stats.triangles_in, one.stats.triangles_drawn, one.stats.pixels_shaded),
                (many.stats.triangles_in, many.stats.triangles_drawn, many.stats.pixels_shaded),
                "{bands} bands"
            );
        }
    }

    #[test]
    fn cube_draws_front_faces_and_centers() {
        let mut r = renderer();
        r.begin(Vec3::ZERO);
        r.draw(&Mesh::cube(1.5), Mat4::from_rotation_y(0.5), &Material::default());
        r.end();
        let c = covered(&r.raster);
        assert!(c > 200 && c < 64 * 48 / 2, "covered {c}");
        let mid = r.raster.index(32, 24);
        assert!(r.raster.is_covered(mid));
        assert!(r.raster.depth[mid] > 3.5 && r.raster.depth[mid] < 5.0, "depth {}", r.raster.depth[mid]);
        assert!(r.stats.triangles_drawn <= 6, "back faces culled: {:?}", r.stats);
        assert!(!r.raster.is_covered(0), "corners empty");
    }

    #[test]
    fn a_mirrored_model_shows_its_near_faces() {
        for model in [Mat4::IDENTITY, Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0))] {
            let mut r = renderer();
            r.begin(Vec3::ZERO);
            r.draw(&Mesh::cube(1.5), model, &Material::default());
            r.end();
            let mid = r.raster.index(32, 24);
            // The near face is 0.75 in front of the centre, 5 away.
            assert!((r.raster.depth[mid] - 4.25).abs() < 0.01, "{model}: depth {}", r.raster.depth[mid]);
            assert!(r.raster.normal[mid].z > 0.99, "{model}: faces the camera");
        }
    }

    #[test]
    fn shared_edges_have_no_gaps_or_overlaps() {
        // A full-screen quad made of two triangles must shade each pixel once.
        let mut r = Renderer3D::new(37, 23, 1.0);
        r.camera.projection = Projection::Orthographic { height: 2.0 };
        r.camera.position = Vec3::new(0.0, 0.0, 1.0);
        r.begin(Vec3::ZERO);
        let mut m = Mesh::plane(2.0 * 37.0 / 23.0, 7);
        m.transform(
            Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2)
                * Mat4::from_scale(Vec3::new(1.0, 1.0, 23.0 / 37.0 * 37.0 / 23.0)),
        );
        r.draw(&m, Mat4::IDENTITY, &Material { double_sided: true, ..Material::default() });
        r.end();
        assert_eq!(covered(&r.raster), 37 * 23);
        assert_eq!(r.stats.pixels_shaded, 37 * 23, "no pixel drawn twice");
    }

    #[test]
    fn depth_test_keeps_nearest() {
        let mut r = renderer();
        r.begin(Vec3::ZERO);
        let red = Material { unlit: true, ..Material::color(Vec3::X) };
        let green = Material { unlit: true, ..Material::color(Vec3::Y) };
        r.draw(&Mesh::cube(1.0), Mat4::from_translation(Vec3::new(0.0, 0.0, 1.0)), &red);
        r.end();
        r.draw(&Mesh::cube(2.0), Mat4::IDENTITY, &green); // farther, drawn later
        r.end();
        assert!((r.raster.color[r.raster.index(32, 24)] - Vec3::X).length() < 1e-4);
    }

    #[test]
    fn geometry_through_the_camera_is_clipped_safely() {
        let mut r = renderer();
        r.camera.position = Vec3::ZERO; // inside the cube
        r.begin(Vec3::ZERO);
        r.draw(&Mesh::cube(4.0), Mat4::IDENTITY, &Material { double_sided: true, ..Material::default() });
        r.end();
        let holes: Vec<(usize, usize)> =
            (0..64 * 48).filter(|&i| !r.raster.is_covered(i)).map(|i| (i % 64, i / 64)).collect();
        assert!(holes.is_empty(), "inside faces fill the view; holes {:?}", &holes[..holes.len().min(12)]);
        assert!(r.raster.color.iter().all(|c| c.is_finite()));
        // A huge plane crossing the near plane.
        r.camera = Camera3D::looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, -10.0), 70.0);
        r.begin(Vec3::ZERO);
        r.draw(&Mesh::plane(1000.0, 1), Mat4::IDENTITY, &Material::default());
        r.end();
        let bottom = r.raster.index(32, 47);
        assert!(r.raster.is_covered(bottom) && !r.raster.is_covered(r.raster.index(32, 0)));
        assert!(r.raster.depth.iter().all(|d| !d.is_nan()));
    }

    #[test]
    fn lighting_faces_light() {
        let mut r = renderer();
        r.lights = vec![Light::Directional { dir: Vec3::NEG_Z, color: Vec3::ONE }];
        r.ambient = Vec3::ZERO;
        r.begin(Vec3::ZERO);
        r.draw(&Mesh::sphere(1.5, 24, 16), Mat4::IDENTITY, &Material { specular: 0.0, ..Material::default() });
        r.end();
        let center = r.raster.color[r.raster.index(32, 24)].x;
        let rim = (0..64).map(|x| r.raster.index(x, 24)).find(|&i| r.raster.is_covered(i)).unwrap();
        assert!(center > 0.95 && r.raster.color[rim].x < center * 0.6, "center {center} rim {}", r.raster.color[rim].x);
    }

    #[test]
    fn fit_and_picking_round_trip() {
        let mut r = Renderer3D::for_view(Rect::new(10, 5, 40, 20), (2, 4), 0.5);
        assert_eq!((r.raster.width(), r.raster.height()), (80, 80));
        assert!((r.raster.aspect() - 1.0).abs() < 1e-6, "40×0.5 by 20 cells is square");
        r.camera = Camera3D::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0);
        r.begin(Vec3::ZERO);
        assert_eq!(r.world_to_cell(Vec3::ZERO), Some(Point::new(30, 15)));
        let ray = r.cell_ray(Point::new(30, 15));
        assert!(ray.hit_sphere(Vec3::ZERO, 0.2).is_some());
        let ray = r.cell_ray(Point::new(12, 6));
        assert!(ray.hit_sphere(Vec3::ZERO, 0.5).is_none());
    }

    #[test]
    fn shadows_darken_ground_under_a_cube() {
        let mut r = Renderer3D::new(80, 60, 1.0);
        r.camera = Camera3D::looking_at(Vec3::new(0.0, 8.0, 0.01), Vec3::ZERO, 60.0); // look down
        r.lights = vec![Light::Directional { dir: Vec3::NEG_Y, color: Vec3::ONE }];
        r.ambient = Vec3::splat(0.1);
        let floor = Material { specular: 0.0, ..Material::default() };
        let draw = |r: &mut Renderer3D| {
            r.begin(Vec3::ZERO);
            r.draw(&Mesh::plane(20.0, 1), Mat4::IDENTITY, &floor);
            r.draw(&Mesh::cube(1.0), Mat4::from_translation(Vec3::new(2.0, 2.0, 0.0)), &floor);
            r.end();
        };
        draw(&mut r);
        assert!(r.shadow_map().is_none(), "no shadows unless asked");
        r.shadow = Some(Shadow { radius: 6.0, resolution: 256, ..Shadow::default() });
        draw(&mut r);
        let sm = r.shadow_map().expect("shadow map");
        assert!(sm.visibility(Vec3::new(2.0, 0.0, 0.0), Vec3::Y) < 0.01, "under the cube is dark");
        assert!(sm.visibility(Vec3::new(-2.0, 0.0, 0.0), Vec3::Y) > 0.99, "open ground is lit");
        assert!(sm.visibility(Vec3::new(2.0, 2.5, 0.0), Vec3::Y) > 0.99, "the cube top is lit");
        // Light comes straight down, so the camera above sees the cube, not
        // its shadow; check that open ground still shades as lit.
        let pick = |w: Vec3| {
            let ndc = r.camera.project(w, r.raster().aspect()).unwrap();
            let x = ((ndc.x + 1.0) / 2.0 * 80.0) as usize;
            let y = ((1.0 - ndc.y) / 2.0 * 60.0) as usize;
            r.raster().color[r.raster().index(x, y)].x
        };
        let lit = pick(Vec3::new(-2.0, 0.0, 0.0));
        assert!(lit > 0.9, "lit ground {lit}");
    }

    #[test]
    fn fog_fades_far_pixels() {
        let mut r = Renderer3D::new(40, 30, 1.0);
        r.camera = Camera3D::looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -1.0), 60.0);
        r.fog = Some(Fog { color: Vec3::new(0.0, 0.0, 1.0), density: 0.3, start: 0.0 });
        r.begin(Vec3::ZERO);
        let m = Material { unlit: true, ..Material::color(Vec3::new(1.0, 0.0, 0.0)) };
        r.draw(&Mesh::plane(200.0, 8), Mat4::IDENTITY, &m);
        r.end();
        let near = r.raster().color[r.raster().index(20, 29)];
        let far = r.raster().color[r.raster().index(20, 16)];
        assert!(near.x > far.x && far.z > near.z, "near {near} far {far}");
    }

    /// The sky (`fog: false`) stays clear however far it is.
    #[test]
    fn sky_ignores_fog() {
        let mut r = Renderer3D::new(40, 30, 1.0);
        r.camera = Camera3D::looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -1.0), 60.0);
        r.fog = Some(Fog { color: Vec3::new(0.0, 0.0, 1.0), density: 0.3, start: 0.0 });
        r.begin(Vec3::ZERO);
        let m = Material { unlit: true, fog: false, ..Material::color(Vec3::new(1.0, 0.0, 0.0)) };
        r.draw(&Mesh::plane(200.0, 8), Mat4::IDENTITY, &m);
        r.end();
        let far = r.raster().color[r.raster().index(20, 16)];
        assert!((far - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-4, "{far}");
    }
}

/// Saved files leave out what's at its default (see `Material` and
/// `SurfaceGlyphs`): a hand-edited material reads as what sets it apart.
mod unchanged {
    use super::*;

    pub fn material_color(v: &Vec3) -> bool {
        *v == Material::default().color
    }

    pub fn material_emissive(v: &Vec3) -> bool {
        *v == Material::default().emissive
    }

    pub fn material_specular(v: &f32) -> bool {
        *v == Material::default().specular
    }

    pub fn material_shininess(v: &f32) -> bool {
        *v == Material::default().shininess
    }

    pub fn material_unlit(v: &bool) -> bool {
        *v == Material::default().unlit
    }

    pub fn material_double_sided(v: &bool) -> bool {
        *v == Material::default().double_sided
    }

    pub fn material_texture(v: &Option<TextureId>) -> bool {
        *v == Material::default().texture
    }

    pub fn material_uv_scale(v: &Vec2) -> bool {
        *v == Material::default().uv_scale
    }

    pub fn material_alpha_cutoff(v: &f32) -> bool {
        *v == Material::default().alpha_cutoff
    }

    pub fn material_painted(v: &bool) -> bool {
        *v == Material::default().painted
    }

    pub fn material_world_uv(v: &bool) -> bool {
        *v == Material::default().world_uv
    }

    pub fn material_painted_full(v: &bool) -> bool {
        *v == Material::default().painted_full
    }

    pub fn material_figure(v: &bool) -> bool {
        *v == Material::default().figure
    }

    pub fn material_glyphs(v: &Option<SurfaceGlyphs>) -> bool {
        *v == Material::default().glyphs
    }

    pub fn material_field_lit(v: &bool) -> bool {
        *v == Material::default().field_lit
    }

    pub fn material_field_surface(v: &FieldSurface) -> bool {
        *v == Material::default().field_surface
    }

    pub fn material_fog(v: &bool) -> bool {
        *v == Material::default().fog
    }

    pub fn glyphs_mapping(v: &GlyphMapping) -> bool {
        *v == SurfaceGlyphs::default().mapping
    }

    pub fn glyphs_gain(v: &f32) -> bool {
        *v == SurfaceGlyphs::default().gain
    }

    pub fn glyphs_jitter(v: &f32) -> bool {
        *v == SurfaceGlyphs::default().jitter
    }

    pub fn glyphs_ink(v: &Vec3) -> bool {
        *v == SurfaceGlyphs::default().ink
    }

    pub fn glyphs_paper(v: &Vec3) -> bool {
        *v == SurfaceGlyphs::default().paper
    }

    pub fn glyphs_smooth_paper(v: &bool) -> bool {
        *v == SurfaceGlyphs::default().smooth_paper
    }
}
