//! a.engine GPU 3D: draws meshes with wgpu into a G-buffer (lit color,
//! normal + material style, depth) sized for a rectangle of grid cells.
//!
//! Output, three ways:
//! - [`Gpu3D::render_ascii`]: glyphs picked on the GPU, cells into a grid;
//! - [`Gpu3D::render_layer`]: the shaded picture as a window [`Layer`],
//!   never leaving the GPU (made with [`Gpu3D::with_context`] on the
//!   window's device, sized with [`Gpu3D::fit_pixels`]);
//! - [`Gpu3D::render_raster`]: read back to the CPU (tests, screenshots).
//!
//! It mirrors [`ae_raster::Renderer3D`] (same meshes, materials, lights and
//! camera), which stays the reference: tests check the GPU output against it.

#![warn(missing_docs)]

use ae_core::{Grid, Point, Rect};
use ae_raster::ascii::Style;
use ae_raster::glam::{Mat3, Mat4, Vec3};
use ae_raster::{
    Camera3D, FieldSurface, Fog, GlyphMapping, GlyphSetId, Light, Material, Mesh, Raster, Ray, Shadow, Texture,
    TextureId,
};
pub use ae_render::{GpuContext, Layer};
use bytemuck::{Pod, Zeroable};

mod ascii_pass;
mod ascii_sprite;
mod clusters;
mod dynamic_scale;
mod field;
mod gbuffer;
mod glyphs;
mod layer_pass;
mod letters_pass;
mod model;
mod particles;
mod shaders;
mod skin;
mod sprite_field;
mod sprites;
mod painted;
mod timer;
#[cfg(test)]
mod variant_tests;

use ascii_pass::AsciiPass;
pub use ascii_sprite::{AsciiSprite, bake_ascii};
pub use dynamic_scale::DynamicScale;
pub use field::{FieldLayers, FieldPush, GrassLayer, GroundField, MAX_FIELD_PUSHES, SoftLayer, WaterLayer};
use gbuffer::Targets;
use glyphs::GlyphAtlas;
pub use glyphs::MAX_SURFACE_GLYPHS;
pub use layer_pass::Bloom;
use layer_pass::LayerPass;
use letters_pass::LettersPass;
pub use model::GpuModel;
pub use particles::{EmitShape, ParticleEmitter, Particles};
pub use sprite_field::{Budgeted, SpriteBudget, SpriteField, cover_texture};
pub use sprites::{Facing, GlyphSprite, SpriteBatch, SpriteLod, SpriteStyle, Wind, sprite_rank};
use sprites::{SPRITE_LIT_STRIDE, SPRITE_STRIDE, SpriteDraw, SpriteRaw, SpriteSource, SpriteStyleRaw};

/// Most winds blowing at once (see [`Gpu3D::winds`]).
pub const MAX_WINDS: usize = 4;

/// Most lights per frame (directional and point together). Point lights
/// are culled per screen cluster, so hundreds of small ones stay cheap:
/// what costs is how many reach the same pixel.
pub const MAX_LIGHTS: usize = 4096;

/// A mesh living on the GPU (see [`Gpu3D::upload`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MeshId(u32);

ae_raster::named_id!(MeshId, "mesh");

impl MeshId {
    /// The registry number (for name tables in saved files).
    pub fn index(self) -> u32 {
        self.0
    }

    /// The id with this registry number (from a saved file).
    pub fn from_index(i: u32) -> Self {
        Self(i)
    }
}

/// Counts of what's on the GPU (see [`Gpu3D::resources`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resources {
    /// Meshes uploaded.
    pub meshes: usize,
    /// Textures added.
    pub textures: usize,
    /// Sprite batches uploaded.
    pub sprite_batches: usize,
    /// Particle systems made.
    pub particle_systems: usize,
}

/// Counts from the last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Draw calls.
    pub draws: usize,
    /// Mesh instances drawn (after culling).
    pub instances: usize,
    /// Triangles drawn.
    pub triangles: usize,
    /// Glyph sprites drawn.
    pub sprites: usize,
    /// Point lights in view (reaching at least one cluster).
    pub point_lights: usize,
    /// Light entries over all clusters (how much culling left to shade).
    pub light_refs: usize,
    /// Mesh instances skipped: out of view and casting no shadow in view.
    pub culled: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VertexRaw {
    pos: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceRaw {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    material: u32,
    /// `GlyphMapping::Object`: glyph height and the grid's anchor (the
    /// object's center), in G-buffer pixels. 0 otherwise.
    letters: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    ambient: [f32; 4],
    params: [f32; 4],
    forward: [f32; 4],
    light_vp: [[f32; 4]; 4],
    shadow: [f32; 4],
    shadow2: [f32; 4],
    fog: [f32; 4],
    fog2: [f32; 4],
    glyph: [f32; 4],
    time: [f32; 4],
    cluster: [f32; 4],
    cluster2: [f32; 4],
    field: [f32; 4],
    field2: [f32; 4],
    winds: [[f32; 4]; 2 * MAX_WINDS],
    /// Characters' rim light (rgb) and body shade (w).
    rim: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LightRaw {
    a: [f32; 4],
    b: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialRaw {
    color: [f32; 4],
    emissive: [f32; 4],
    extra: [f32; 4],
    uv: [f32; 4],
    /// Surface glyphs: cell width and height (world, `Box`), jitter, gain.
    glyph: [f32; 4],
    /// First layer, count, mapping (0 off, 1 box, 2 along UVs).
    glyph2: [f32; 4],
    /// Glyph cells per (scaled) UV unit, for the UV mappings.
    glyph_uv: [f32; 4],
    ink: [f32; 4],
    paper: [f32; 4],
    /// Field surfaces: rgb = color reflected from the sky (water); w = 1:
    /// no fog.
    surf: [f32; 4],
    /// Terrain layers: rgb = color, w = first glyph layer.
    splat: [[f32; 4]; 4],
    /// Glyph count per terrain layer (all 0: no splat).
    splat_n: [f32; 4],
    /// Gain per terrain layer.
    splat_g: [f32; 4],
}

/// Where a material's glyph set lives and how big UV units are.
struct GlyphFit {
    first: u32,
    count: u32,
    aspect: f32,
    /// World length per raw UV unit of the mesh, times the object's scale.
    uv_world: ae_raster::glam::Vec2,
    /// G-buffer pixels per output pixel (`render_scale`), for `Screen`.
    px_scale: f32,
}

impl MaterialRaw {
    /// Uses what only the rich variant of the scene shader has (`RICH` in
    /// `scene.wgsl`, the same tests): terrain splat, a field surface,
    /// smooth paper, a character's rim.
    fn rich(&self) -> bool {
        self.splat_n.iter().sum::<f32>() > 0.25
            || self.extra[3] > 0.5
            || self.extra[1] > 0.5
            || (self.paper[3] > 0.5 && self.paper[..3].iter().any(|&c| c > 0.0))
    }

    /// `layers`: each splat layer's glyph range (first, count), if its set
    /// is registered.
    fn from(m: &Material, fit: Option<GlyphFit>, layers: [Option<(u32, u32)>; 4]) -> Self {
        let mut raw = Self {
            color: [m.color.x, m.color.y, m.color.z, m.specular],
            emissive: [m.emissive.x, m.emissive.y, m.emissive.z, m.shininess],
            extra: [
                if m.unlit { 1.0 } else { 0.0 },
                // Style id, read by the ASCII pass (1: a character).
                if m.figure { 1.0 } else { 0.0 },
                if m.field_lit { 1.0 } else { 0.0 },
                match m.field_surface {
                    FieldSurface::Solid => 0.0,
                    FieldSurface::Water { .. } => 1.0,
                    FieldSurface::Soft { .. } => 2.0,
                },
            ],
            uv: [
                m.uv_scale.x,
                m.uv_scale.y,
                m.alpha_cutoff,
                if let FieldSurface::Soft { depth } = m.field_surface { depth } else { 0.0 },
            ],
            surf: match m.field_surface {
                FieldSurface::Water { reflect } => [reflect.x, reflect.y, reflect.z, 0.0],
                _ => [0.0; 4],
            },
            glyph: [0.0; 4],
            glyph2: [0.0; 4],
            glyph_uv: [0.0; 4],
            ink: [0.0; 4],
            paper: [0.0; 4],
            splat: [[0.0; 4]; 4],
            splat_n: [0.0; 4],
            splat_g: [0.0; 4],
        };
        raw.surf[3] = if m.fog { 0.0 } else { 1.0 };
        // w: painted (dimmed in a hybrid frame).
        raw.glyph_uv[3] = if !m.painted { 0.0 } else if m.painted_full { 2.0 } else { 1.0 };
        // w: texture by world position.
        raw.ink[3] = if m.world_uv { 1.0 } else { 0.0 };
        if let Some(splat) = &m.splat {
            for (k, layer) in splat.layers.iter().enumerate() {
                let color = layer.map_or(Vec3::ONE, |l| l.color);
                let (first, count) = layers[k].unwrap_or((0, 0));
                raw.splat[k] = [color.x, color.y, color.z, first as f32];
                // A layer always counts (at least 1), so splat is on even
                // without glyphs; 0.5 marks "use the material's own set".
                raw.splat_n[k] = if count > 0 { count as f32 } else { 0.5 };
                raw.splat_g[k] = layer.map_or(1.0, |l| l.gain);
            }
        }
        let (Some(sg), Some(f)) = (m.glyphs, fit) else { return raw };
        let size = sg.size.max(1e-6);
        let cell = (size * f.aspect, size);
        let (mapping, ku, kv) = match sg.mapping {
            GlyphMapping::Box => (1.0, 0.0, 0.0),
            // Box's projection, from world space (flagged in glyph_uv.z).
            GlyphMapping::World => (1.0, 0.0, 0.0),
            // Whole glyphs per raw UV unit, so wrapped UVs meet cleanly.
            GlyphMapping::Surface => {
                let nu = (f.uv_world.x / cell.0).round().max(1.0);
                let nv = (f.uv_world.y / cell.1).round().max(1.0);
                (2.0, nu / m.uv_scale.x.max(1e-6), nv / m.uv_scale.y.max(1e-6))
            }
            GlyphMapping::Uv => (2.0, 1.0 / cell.0, 1.0 / cell.1),
            // Glyph cells in G-buffer pixels.
            GlyphMapping::Screen => (3.0, cell.0 * f.px_scale, cell.1 * f.px_scale),
            // Sized per instance; here the glyph's width per height.
            GlyphMapping::Object => (4.0, f.aspect, 0.0),
        };
        raw.glyph = [cell.0, cell.1, sg.jitter, sg.gain];
        // w: drawn with glyphs in a hybrid frame (letters behind the cells).
        let letters = if sg.mapping == GlyphMapping::Object { 1.0 } else { 0.0 };
        raw.glyph2 = [f.first as f32, f.count as f32, mapping, letters];
        raw.glyph_uv = [ku, kv, if sg.mapping == GlyphMapping::World { 1.0 } else { 0.0 }, raw.glyph_uv[3]];
        raw.ink = [sg.ink.x, sg.ink.y, sg.ink.z, raw.ink[3]];
        raw.paper = [sg.paper.x, sg.paper.y, sg.paper.z, if sg.smooth_paper { 1.0 } else { 0.0 }];
        raw
    }
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    vertex_count: u32,
    indices: wgpu::Buffer,
    index_count: u32,
    /// World length of one UV unit (u, v), for `GlyphMapping::Surface`.
    uv_scale: ae_raster::glam::Vec2,
    /// Which way u and v run in the mesh's own space ([`Mesh::uv_axes`]).
    uv_axes: (Vec3, Vec3),
    /// Bounds in the mesh's own space, for culling.
    bounds: (Vec3, Vec3),
    /// Its bounds as uploaded (meshes bent on the GPU are never culled,
    /// but their size on screen still picks their detail).
    extent: (Vec3, Vec3),
    /// Coarser triangle lists after the full one in the index buffer:
    /// (first index, index count, error in mesh units), finest first.
    lods: Vec<(u32, u32, f32)>,
}

fn vertex_raw(v: &ae_raster::Vertex) -> VertexRaw {
    VertexRaw { pos: v.pos.to_array(), normal: v.normal.to_array(), color: v.color.to_array(), uv: v.uv.to_array() }
}

/// Places one object's letters (`GlyphMapping::Object`) on the screen.
struct LetterSizer {
    view_proj: Mat4,
    /// The projection's vertical scale (clip y per view unit at w = 1).
    y_scale: f32,
    /// G-buffer size in pixels.
    size: (f32, f32),
    proportion: f32,
    /// Glyph height limits, G-buffer pixels.
    range: (f32, f32),
}

impl LetterSizer {
    /// Glyph height and anchor (G-buffer pixels) for an object whose
    /// bounding sphere is `center`, `radius` (world).
    fn place(&self, center: Vec3, radius: f32) -> [f32; 3] {
        let c = self.view_proj * center.extend(1.0);
        if c.w <= 1e-4 {
            return [self.range.1, 0.0, 0.0];
        }
        // The sphere's height on screen, in pixels.
        let height = 2.0 * radius * self.y_scale / c.w * self.size.1 * 0.5;
        let glyph = (height * self.proportion).clamp(self.range.0, self.range.1);
        let x = (c.x / c.w * 0.5 + 0.5) * self.size.0;
        let y = (0.5 - c.y / c.w * 0.5) * self.size.1;
        [glyph, x, y]
    }
}

struct DrawCmd {
    mesh: MeshId,
    /// The index range drawn: the full mesh or one of its levels of detail.
    indices: std::ops::Range<u32>,
    first_instance: u32,
    count: u32,
    double_sided: bool,
    /// The instances mirror (negative determinant): front faces wind clockwise.
    mirrored: bool,
    texture: Option<TextureId>,
    painted: bool,
    /// Needs the rich scene shader ([`MaterialRaw::rich`]).
    rich: bool,
    /// How near the camera its nearest instance comes (its bounding
    /// sphere; seen from inside, its far wall): the main passes draw near
    /// to far.
    near: f32,
}

/// Which draws a main pass issues.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Main {
    All,
    Solids,
    Sprites,
    /// The sprites over the painted surfaces drawn small and pasted
    /// ([`Gpu3D::painted_scale`]).
    Strokes,
}

/// GPU scene renderer. One per view; it owns its own device so it also
/// works without a window (terminal, headless tests).
pub struct Gpu3D {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_name: String,
    /// Where the scene is seen from.
    pub camera: Camera3D,
    /// The lights (the first directional one casts the shadow).
    pub lights: Vec<Light>,
    /// Light that reaches everywhere, unshadowed.
    pub ambient: Vec3,
    /// Shadow map for the first directional light (`None` = no shadows).
    pub shadow: Option<Shadow>,
    /// Skip mesh instances outside the camera's view (on by default). An
    /// instance that may cast a shadow into view (inside the shadow
    /// map's reach) is kept.
    pub cull: bool,
    /// How far, in render pixels, a mesh's corners may move when it is
    /// drawn small (meshes uploaded with levels of detail,
    /// [`Gpu3D::upload_with_lods`]): each draw takes the coarsest level
    /// within it for its nearest instance. 0 = always full detail.
    pub lod_pixels: f32,
    /// `draw_instanced`'s culled list, kept for its memory.
    cull_scratch: Vec<Mat4>,
    /// Distance fog (`None` = clear air).
    pub fog: Option<Fog>,
    /// Glow in the pixel output ([`Gpu3D::render_layer`]).
    pub bloom: Option<Bloom>,
    /// Share of the window's pixels the 3D renders at, for
    /// [`Gpu3D::render_layer`] (1 = full; 0.75 and 0.5 cost about 55% and
    /// 30% as much, smoothly upscaled). Applied by [`Gpu3D::fit_pixels`].
    /// The biggest single lever on a weak GPU; [`DynamicScale`] drives it
    /// from frame times (dynamic resolution).
    pub render_scale: f32,
    /// Share of the G-buffer's size that painted surfaces (the ground
    /// under grass strokes) are shaded at in a hybrid frame
    /// ([`Gpu3D::render_hybrid`]): 1 = full, 0.5 = half (a quarter of the
    /// pixels, pasted back at full size, softer). Solids still hide them.
    /// Surface glyphs with [`GlyphMapping::Screen`] on painted surfaces
    /// come out larger by 1 / this.
    pub painted_scale: f32,
    painted_pass: painted::PaintedPass,
    /// The ground field grass and field-lit ground read (bend and point
    /// light per cell; see [`GroundField`]). `None` = off.
    pub field: Option<GroundField>,
    /// The winds blowing (up to [`MAX_WINDS`]; they add up): grass,
    /// flowers, the ground field and water all follow them. A steady
    /// breeze plus a crossing gusty one, a whirl from a spell… Empty =
    /// calm.
    pub winds: Vec<Wind>,
    /// Seconds, for the wind (set it from the game clock each frame).
    pub time: f32,
    /// Counts from the last frame.
    pub stats: Stats,
    view: Rect,
    sub: (u32, u32),
    size: (u32, u32),
    pixel_aspect: f32,
    clear: Vec3,
    targets: Option<Targets>,
    pipe_cull: wgpu::RenderPipeline,
    pipe_double: wgpu::RenderPipeline,
    /// Depth only: painted surfaces in a hybrid frame's letters pass.
    pipe_depth_cull: wgpu::RenderPipeline,
    pipe_depth_double: wgpu::RenderPipeline,
    /// The four above with clockwise front faces, for mirrored instances
    /// (a model with a negative determinant turns the winding over): cull,
    /// double, depth cull, depth double.
    pipes_mirrored: [wgpu::RenderPipeline; 4],
    /// The color pipelines (cull, double, mirrored cull, mirrored double)
    /// with the plain scene shader, for materials that aren't
    /// [`MaterialRaw::rich`].
    pipes_plain: [wgpu::RenderPipeline; 4],
    bind_layout: wgpu::BindGroupLayout,
    globals: wgpu::Buffer,
    lights_buf: wgpu::Buffer,
    /// Per-cluster point light lists (see `clusters.rs`), in u32s.
    clusters_buf: wgpu::Buffer,
    clusters_cap: usize,
    materials_buf: wgpu::Buffer,
    materials_cap: usize,
    instances_buf: wgpu::Buffer,
    instances_cap: usize,
    bind: wgpu::BindGroup,
    /// Uploaded meshes (`None` once freed; ids aren't reused).
    meshes: Vec<Option<GpuMesh>>,
    instances: Vec<InstanceRaw>,
    materials: Vec<MaterialRaw>,
    draws: Vec<DrawCmd>,
    ascii: AsciiPass,
    tex_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Bind groups for registered textures; `white` stands in for none.
    textures: Vec<Option<wgpu::BindGroup>>,
    white: wgpu::BindGroup,
    pipe_shadow: wgpu::RenderPipeline,
    shadow_layout: wgpu::BindGroupLayout,
    /// The shadow map (size, depth view, bind group for the scene pass).
    shadow_target: (u32, wgpu::TextureView),
    /// Group 2, the environment: shadow map and ground field, one bind group
    /// per field state texture (the simulation ping-pongs between them).
    env: [wgpu::BindGroup; 2],
    shadow_cmp: wgpu::Sampler,
    linear: wgpu::Sampler,
    /// 1×1 stand-ins while there is no ground field.
    field_dummy: wgpu::TextureView,
    field_pass: field::FieldPass,
    /// The pixel output: copy (+ bloom) passes, and the layer texture.
    layer_pass: LayerPass,
    layer: Option<(wgpu::Texture, Layer)>,
    glyph_atlas: GlyphAtlas,
    /// Draw surface glyphs in this frame's scene pass (pixel output only).
    glyph_pass: bool,
    /// Uploading a hybrid frame: `GlyphMapping::Object` surfaces get
    /// their glyphs.
    hybrid_pass: bool,
    /// `GlyphMapping::Object` glyph heights are kept within this range,
    /// in output pixels (legible, and not one glyph over a whole wall).
    pub letter_px: (f32, f32),
    /// Brightness of painted surfaces (`Material::painted`) in a hybrid
    /// frame: low keeps the ground dark under the strokes, as in the
    /// reference look (letters and grass on near-black). 1 = as lit.
    pub painted_light: f32,
    /// Rim light on characters (`Material::figure`): this color at their
    /// edges, where the surface turns away from the eye, and their body
    /// darkened toward the middle by `figure_shade` (0 = as lit). Their
    /// shape reads against walls and ground in the same light, the way a
    /// back light picks out an actor. Zero: off.
    pub rim: Vec3,
    /// See `rim`.
    pub figure_shade: f32,
    /// How much a surface's letters keep its own color under colored
    /// light (hybrid frames; 0 = as lit, 1 = the material's hue at the
    /// lit brightness). Firelight turns stone, wood, ground and cloth all
    /// the same orange; letters are thin strokes on black, so color is
    /// much of what tells one material from another. The light's
    /// brightness is kept either way (the letters and their density don't
    /// change), only the hue moves toward the material's. Half by default:
    /// firelight still warms what it lights.
    pub material_hue: f32,
    /// When the automatic exposure (`Style::auto_exposure`) last adapted
    /// (`time`), to ease it by the time passed since.
    metered_at: Option<f32>,
    /// Letters across each grid cell (and down it) in a hybrid frame
    /// (set before `fit_hybrid`): 1 = the converter writes the grid's own
    /// cells; 2 or more = it works on a finer grid whose letters are drawn
    /// into the layer (the grid's cells are left as they are), so surfaces
    /// and models get more letters. The finer letters keep the grid's
    /// cell shape; the render is at least 2×4 pixels per letter.
    pub fine_letters: u32,
    /// Grid letters (`fine_letters` 1): fill the grid with last frame's
    /// cells, read while this frame renders, so the CPU never waits for
    /// the GPU (one frame later on screen). Off: this frame's, waited for
    /// (tests, stills).
    pub pipelined_letters: bool,
    /// The finer letter grid of this fit (columns, rows), when on.
    fine_grid: Option<(u32, u32)>,
    letters_pass: LettersPass,
    /// The style's glyphs in the atlas: (glyph set pointer, first layer,
    /// characters).
    letter_glyphs: Option<(usize, u32, Vec<char>)>,
    /// The picture's rectangle in the layer (`fit_hybrid_in`); `None` =
    /// the whole layer.
    place: Option<[f32; 4]>,
    /// Bumped whenever the G-buffer is rebuilt; the layer pass's bind
    /// groups follow it.
    targets_gen: u64,
    pipe_sprite: wgpu::RenderPipeline,
    sprite_layout: wgpu::BindGroupLayout,
    /// Styles of this frame's sprite draws, one per aligned slot.
    sprite_styles: Vec<SpriteStyleRaw>,
    sprite_style_buf: wgpu::Buffer,
    sprite_style_cap: usize,
    sprite_style_align: u64,
    sprite_bind: wgpu::BindGroup,
    sprite_batches: Vec<Option<(wgpu::Buffer, u32)>>,
    sprite_frame: Vec<SpriteRaw>,
    sprite_frame_buf: wgpu::Buffer,
    sprite_frame_cap: usize,
    sprite_draws: Vec<SpriteDraw>,
    /// The lighting pass's dispatches: one per draw, or one for a sprite
    /// field's whole span of chunks in view (its draws read inside it).
    sprite_lights: Vec<SpriteDraw>,
    /// Window layer size (the G-buffer is `size`, smaller with `render_scale`).
    out_size: (u32, u32),
    /// Sprite lighting pass: one light per sprite per frame (compute).
    pipe_sprite_light: wgpu::ComputePipeline,
    /// GPU skinning (made when the first skinned model is uploaded),
    /// holding this frame's skinning work.
    skin_pass: Option<skin::SkinPass>,
    /// GPU particles (made with the first system).
    particle_pass: Option<particles::ParticlePass>,
    /// Shader hot reload, when watching (see `Gpu3D::watch_shaders`).
    shader_watch: Option<shaders::Watch>,
    sprite_light_layout: wgpu::BindGroupLayout,
    /// Group 0 for the lighting pass (globals, lights, clusters).
    light_globals_layout: wgpu::BindGroupLayout,
    light_globals_bind: wgpu::BindGroup,
    sprite_lit_buf: wgpu::Buffer,
    /// Bind groups of the sprite lighting pass, per input (a batch, or the
    /// frame's sprites: `None`). Kept until a buffer they use is remade.
    sprite_light_binds: std::collections::HashMap<Option<u32>, wgpu::BindGroup>,
    sprite_lit_cap: usize,
    /// Sprites queued this frame (light slots used).
    sprite_lit_total: u32,
    /// GPU pass times for the profiler (None: the device can't time).
    timer: Option<timer::GpuTimer>,
}

impl Gpu3D {
    /// Create a renderer with its own GPU device. (With `AE_REQUIRE_GPU`
    /// set, failing to panics: see [`ae_render::gpu::headless_context`].)
    pub fn new() -> Result<Self, String> {
        Self::new_any().map_err(ae_render::gpu::required)
    }

    fn new_any() -> Result<Self, String> {
        let instance = ae_render::gpu::headless_instance();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let caps = adapter.get_downlevel_capabilities();
        if !caps.flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS) {
            return Err("GPU has no compute shaders".into());
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("ae gpu3d"),
            required_features: ae_render::gpu::timing_features(&adapter),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU device: {e}"))?;
        let info = adapter.get_info();
        Ok(Self::with_device(device, queue, format!("{} ({:?})", info.name, info.backend)))
    }

    /// Create a renderer on a shared device, usually the window's
    /// (`Ctx::gpu`), so [`Gpu3D::render_layer`] can go straight to the
    /// screen. Fails if that device has no compute shaders.
    pub fn with_context(gpu: &GpuContext) -> Result<Self, String> {
        if !gpu.compute {
            return Err("the shared GPU device has no compute shaders".into());
        }
        Ok(Self::with_device(gpu.device.clone(), gpu.queue.clone(), gpu.adapter.clone()))
    }

    fn with_device(device: wgpu::Device, queue: wgpu::Queue, adapter_name: String) -> Self {
        let timer = timer::GpuTimer::new(&device, &queue);
        let painted_pass = painted::PaintedPass::new(&device);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae scene"),
            source: wgpu::ShaderSource::Wgsl(crate::shaders::source("scene.wgsl")),
        });
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae scene"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(1),
                storage(2),
                storage(3),
            ],
        });
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ae texture"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae shadow map"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                env_texture(2),
                env_texture(3),
                env_texture(4),
                env_texture(6),
                env_texture(7),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let glyph_atlas = GlyphAtlas::new(&device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ae scene"),
            bind_group_layouts: &[
                Some(&bind_layout),
                Some(&tex_layout),
                Some(&shadow_layout),
                Some(&glyph_atlas.layout),
            ],
            immediate_size: 0,
        });
        let shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ae shadow"),
            bind_group_layouts: &[Some(&bind_layout), Some(&tex_layout)],
            immediate_size: 0,
        });
        let vertex_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x2];
        let instance_attrs = wgpu::vertex_attr_array![
            4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4,
            8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Uint32, 12 => Float32x3
        ];
        // `color`: false for the occluder twin (painted surfaces and
        // surfaces with their own letters, in the letters pass of a hybrid
        // frame): it writes only its depth, marked negative, so the letters
        // behind it are hidden and the converter outlines it.
        let make_rich = |cull: Option<wgpu::Face>, color: bool, front_face: wgpu::FrontFace, rich: bool| {
            let constants = [("RICH", if rich { 1.0 } else { 0.0 })];
            let writes = wgpu::ColorWrites::ALL;
            let target =
                |format: wgpu::TextureFormat| Some(wgpu::ColorTargetState { format, blend: None, write_mask: writes });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ae scene"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<VertexRaw>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &vertex_attrs,
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<InstanceRaw>() as u64,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &instance_attrs,
                        }),
                    ],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if color { "fs" } else { "fs_occluder" }),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: if color { &constants } else { &[] },
                        ..Default::default()
                    },
                    targets: &[target(gbuffer::COLOR_FORMAT), target(gbuffer::NORMAL_FORMAT)],
                }),
                primitive: wgpu::PrimitiveState {
                    front_face,
                    cull_mode: cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: gbuffer::DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    // Equal passes: painted surfaces are drawn again over
                    // their own depth.
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let make_with = |cull, color, front_face| make_rich(cull, color, front_face, true);
        let (ccw, cw) = (wgpu::FrontFace::Ccw, wgpu::FrontFace::Cw);
        let pipes_plain = [
            make_rich(Some(wgpu::Face::Back), true, ccw, false),
            make_rich(None, true, ccw, false),
            make_rich(Some(wgpu::Face::Back), true, cw, false),
            make_rich(None, true, cw, false),
        ];
        let pipe_cull = make_with(Some(wgpu::Face::Back), true, ccw);
        let pipe_double = make_with(None, true, ccw);
        let pipe_depth_cull = make_with(Some(wgpu::Face::Back), false, ccw);
        let pipe_depth_double = make_with(None, false, ccw);
        let pipes_mirrored = [
            make_with(Some(wgpu::Face::Back), true, cw),
            make_with(None, true, cw),
            make_with(Some(wgpu::Face::Back), false, cw),
            make_with(None, false, cw),
        ];
        let (pipe_sprite, sprite_layout) = sprite_pipeline(&device, &bind_layout, &shadow_layout, &glyph_atlas.layout);
        let sprite_style_align = (device.limits().min_uniform_buffer_offset_alignment as u64)
            .max(std::mem::size_of::<SpriteStyleRaw>() as u64);
        let sprite_style_buf = sprite_style_buffer(&device, 1, sprite_style_align);
        let sprite_bind = sprite_bind(&device, &sprite_layout, &sprite_style_buf);
        let sprite_frame_buf = sprite_instance_buffer(&device, 1);
        let (pipe_sprite_light, light_globals_layout, sprite_light_layout) =
            sprite_light_pipeline(&device, &shadow_layout);
        let sprite_lit_buf = sprite_lit_buffer(&device, 1);
        // Depth only, from the light; both faces cast shadows.
        let pipe_shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ae shadow"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<VertexRaw>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &vertex_attrs,
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<InstanceRaw>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &instance_attrs,
                    }),
                ],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_shadow"),
                compilation_options: Default::default(),
                targets: &[],
            }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: gbuffer::DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let shadow_target = make_shadow_target(&device, 1);
        let shadow_cmp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ae shadow compare"),
            compare: Some(wgpu::CompareFunction::LessEqual),
            // Linear: each lookup compares a 2×2 block, blended (soft edges).
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default() // clamp to edge
        });
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ae ground field"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let field_dummy = field_dummy(&device, &queue);
        let env = [0, 1]
            .map(|_| env_bind(&device, &shadow_layout, &shadow_target.1, &shadow_cmp, &linear, [&field_dummy; 5]));
        let buf = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let globals = buf(
            "ae globals",
            std::mem::size_of::<Globals>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let storage_usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let lights_buf = buf("ae lights", (MAX_LIGHTS * std::mem::size_of::<LightRaw>()) as u64, storage_usage);
        let materials_cap = 64;
        let materials_buf =
            buf("ae materials", (materials_cap * std::mem::size_of::<MaterialRaw>()) as u64, storage_usage);
        let instances_cap = 256;
        let instances_buf = buf(
            "ae instances",
            (instances_cap * std::mem::size_of::<InstanceRaw>()) as u64,
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        );
        let clusters_cap = clusters::HEADER + 4096;
        let clusters_buf = buf("ae light clusters", (clusters_cap * 4) as u64, storage_usage);
        let bind = Self::make_bind(&device, &bind_layout, &globals, &lights_buf, &materials_buf, &clusters_buf);
        let light_globals_bind =
            light_globals_bind(&device, &light_globals_layout, &globals, &lights_buf, &clusters_buf);
        let field_pass = field::FieldPass::new(&device, &queue, &light_globals_layout);
        let ascii = AsciiPass::new(&device);
        let layer_pass = LayerPass::new(&device);
        let letters_pass = LettersPass::new(&device, &glyph_atlas.layout);
        let white = make_texture(&device, &queue, &tex_layout, &sampler, &Texture::solid(ae_raster::glam::Vec4::ONE));
        Self {
            device,
            queue,
            adapter_name,
            camera: Camera3D::default(),
            lights: vec![Light::Directional { dir: Vec3::new(-0.5, -1.0, -0.6).normalize(), color: Vec3::ONE }],
            ambient: Vec3::splat(0.15),
            shadow: None,
            fog: None,
            stats: Stats::default(),
            cull: true,
            lod_pixels: 2.0,
            cull_scratch: Vec::new(),
            view: Rect::new(0, 0, 1, 1),
            sub: (1, 1),
            size: (1, 1),
            pixel_aspect: 1.0,
            clear: Vec3::ZERO,
            targets: None,
            pipe_cull,
            pipe_double,
            pipe_depth_cull,
            pipe_depth_double,
            pipes_mirrored,
            pipes_plain,
            bind_layout,
            globals,
            lights_buf,
            clusters_buf,
            clusters_cap,
            materials_buf,
            materials_cap,
            instances_buf,
            instances_cap,
            bind,
            meshes: Vec::new(),
            instances: Vec::new(),
            materials: Vec::new(),
            draws: Vec::new(),
            ascii,
            tex_layout,
            sampler,
            textures: Vec::new(),
            white,
            pipe_shadow,
            shadow_layout,
            shadow_target,
            env,
            shadow_cmp,
            linear,
            field_dummy,
            field: None,
            bloom: None,
            winds: vec![Wind::default()],
            time: 0.0,
            layer_pass,
            letters_pass,
            layer: None,
            glyph_atlas,
            glyph_pass: false,
            hybrid_pass: false,
            letter_px: (10.0, 72.0),
            painted_light: 0.35,
            rim: Vec3::ZERO,
            figure_shade: 0.0,
            material_hue: 0.5,
            metered_at: None,
            place: None,
            fine_letters: 1,
            pipelined_letters: false,
            fine_grid: None,
            letter_glyphs: None,
            targets_gen: 0,
            pipe_sprite,
            sprite_layout,
            sprite_styles: Vec::new(),
            sprite_style_buf,
            sprite_style_cap: 1,
            sprite_style_align,
            sprite_bind,
            sprite_batches: Vec::new(),
            sprite_frame: Vec::new(),
            sprite_frame_buf,
            sprite_frame_cap: 1,
            sprite_draws: Vec::new(),
            sprite_lights: Vec::new(),
            render_scale: 1.0,
            painted_scale: 1.0,
            painted_pass,
            out_size: (1, 1),
            pipe_sprite_light,
            skin_pass: None,
            particle_pass: None,
            shader_watch: None,
            field_pass,
            sprite_light_layout,
            light_globals_layout,
            light_globals_bind,
            sprite_lit_buf,
            sprite_light_binds: std::collections::HashMap::new(),
            sprite_lit_cap: 1,
            sprite_lit_total: 0,
            timer,
        }
    }

    fn make_bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        lights: &wgpu::Buffer,
        materials: &wgpu::Buffer,
        clusters: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae scene"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: lights.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: materials.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: clusters.as_entire_binding() },
            ],
        })
    }

    /// The GPU in use, e.g. "Mesa Intel(R) UHD Graphics 620 (Gl)".
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Put a mesh on the GPU. Keep the id; draw it any number of times.
    pub fn upload(&mut self, mesh: &Mesh) -> MeshId {
        let gpu = self.make_mesh(mesh, &[]);
        self.meshes.push(Some(gpu));
        MeshId(self.meshes.len() as u32 - 1)
    }

    /// Upload a mesh with coarser versions of itself
    /// ([`ae_raster::Mesh::lods`]) for when it is drawn small: each draw
    /// picks the coarsest whose error stays within
    /// [`Gpu3D::lod_pixels`] on screen.
    pub fn upload_with_lods(&mut self, mesh: &Mesh, lods: &[ae_raster::MeshLod]) -> MeshId {
        let gpu = self.make_mesh(mesh, lods);
        self.meshes.push(Some(gpu));
        MeshId(self.meshes.len() as u32 - 1)
    }

    /// Move the vertices of an uploaded mesh (an animated, CPU-skinned
    /// mesh). With the same vertex count only the vertices are rewritten,
    /// and glyph sizes on its surface stay those of the first upload, so
    /// surface glyphs don't swim as it bends. Otherwise the mesh is
    /// replaced whole.
    pub fn update_mesh(&mut self, id: MeshId, mesh: &Mesh) {
        let Some(gpu) = self.mesh_ref(id) else { return };
        if gpu.vertex_count == mesh.vertices.len() as u32 && gpu.vertex_count > 0 {
            let verts: Vec<VertexRaw> = mesh.vertices.iter().map(vertex_raw).collect();
            self.queue.write_buffer(&gpu.vertices, 0, bytemuck::cast_slice(&verts));
            let bounds = mesh.bounds();
            if let Some(Some(m)) = self.meshes.get_mut(id.0 as usize)
                && m.bounds.1.x < 1e8
            {
                m.bounds = bounds;
            }
        } else {
            self.meshes[id.0 as usize] = Some(self.make_mesh(mesh, &[]));
        }
    }

    fn make_mesh(&self, mesh: &Mesh, lod_lists: &[ae_raster::MeshLod]) -> GpuMesh {
        use wgpu::util::DeviceExt;
        let verts: Vec<VertexRaw> = mesh.vertices.iter().map(vertex_raw).collect();
        let n = verts.len() as u32;
        // Drop triangles with bad indices instead of letting the GPU read garbage.
        let good = |list: &[u32]| -> Vec<u32> {
            list.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|&i| i < n)).flatten().copied().collect()
        };
        let mut indices = good(&mesh.indices);
        let full = indices.len() as u32;
        let mut lods = Vec::new();
        for l in lod_lists {
            let list = good(&l.indices);
            if !list.is_empty() {
                lods.push((indices.len() as u32, list.len() as u32, l.error));
                indices.extend_from_slice(&list);
            }
        }
        let dummy = [VertexRaw::zeroed()];
        let vertices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ae mesh vertices"),
            contents: bytemuck::cast_slice(if verts.is_empty() { &dummy } else { &verts }),
            // Storage too: GPU skinning writes into it.
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::STORAGE,
        });
        let idx_contents: &[u32] = if indices.is_empty() { &[0, 0, 0] } else { &indices };
        let ibuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ae mesh indices"),
            contents: bytemuck::cast_slice(idx_contents),
            usage: wgpu::BufferUsages::INDEX,
        });
        GpuMesh {
            vertices,
            vertex_count: n,
            indices: ibuf,
            index_count: full,
            uv_scale: mesh.uv_world_scale(),
            uv_axes: mesh.uv_axes(),
            bounds: mesh.bounds(),
            extent: mesh.bounds(),
            lods,
        }
    }

    /// Draw this mesh whatever the camera sees (meshes bent on the GPU).
    pub(crate) fn never_cull(&mut self, id: MeshId) {
        if let Some(Some(m)) = self.meshes.get_mut(id.0 as usize) {
            m.bounds = (Vec3::splat(-1e9), Vec3::splat(1e9));
        }
    }

    fn mesh_ref(&self, id: MeshId) -> Option<&GpuMesh> {
        self.meshes.get(id.0 as usize)?.as_ref()
    }

    fn sprite_batch_ref(&self, batch: SpriteBatch) -> Option<&(wgpu::Buffer, u32)> {
        self.sprite_batches.get(batch.0 as usize)?.as_ref()
    }

    /// Free a mesh's GPU memory. Its id draws nothing from now on (ids
    /// aren't reused, so a stale one never draws something else).
    pub fn free_mesh(&mut self, id: MeshId) {
        if let Some(slot) = self.meshes.get_mut(id.0 as usize) {
            *slot = None;
        }
    }

    /// Free a texture's GPU memory; materials using it draw untextured.
    pub fn free_texture(&mut self, id: TextureId) {
        if let Some(slot) = self.textures.get_mut(id.0 as usize) {
            *slot = None;
        }
    }

    /// Free a sprite batch's GPU memory.
    pub fn free_sprites(&mut self, batch: SpriteBatch) {
        if let Some(slot) = self.sprite_batches.get_mut(batch.0 as usize) {
            *slot = None;
        }
        // (Its lighting bind group would keep the buffer alive.)
        self.sprite_light_binds.remove(&Some(batch.0));
    }

    /// What's on the GPU now: meshes, textures, sprite batches and particle
    /// systems (watch it to find what isn't freed).
    pub fn resources(&self) -> Resources {
        Resources {
            meshes: self.meshes.iter().flatten().count(),
            textures: self.textures.iter().flatten().count(),
            sprite_batches: self.sprite_batches.iter().flatten().count(),
            particle_systems: self.particle_pass.as_ref().map_or(0, |p| p.systems.iter().flatten().count()),
        }
    }

    /// Take `fresh`'s pipelines (built from reloaded shaders).
    fn take_pipelines(&mut self, fresh: Gpu3D) {
        self.pipe_cull = fresh.pipe_cull;
        self.pipe_double = fresh.pipe_double;
        self.pipe_depth_cull = fresh.pipe_depth_cull;
        self.pipe_depth_double = fresh.pipe_depth_double;
        self.pipes_mirrored = fresh.pipes_mirrored;
        self.pipes_plain = fresh.pipes_plain;
        self.painted_pass.take_pipelines(fresh.painted_pass);
        self.pipe_shadow = fresh.pipe_shadow;
        self.pipe_sprite = fresh.pipe_sprite;
        self.pipe_sprite_light = fresh.pipe_sprite_light;
        self.ascii.take_pipelines(fresh.ascii);
        self.layer_pass.take_pipelines(fresh.layer_pass);
        self.letters_pass.take_pipelines(fresh.letters_pass);
        self.field_pass.take_pipelines(fresh.field_pass);
    }

    /// Put a texture on the GPU (with mipmaps) for materials to use. Ids
    /// count up from 0 like `Renderer3D::add_texture`, so registering the
    /// same textures in the same order lets both share materials.
    pub fn add_texture(&mut self, texture: &Texture) -> TextureId {
        let bind = make_texture(&self.device, &self.queue, &self.tex_layout, &self.sampler, texture);
        self.textures.push(Some(bind));
        TextureId(self.textures.len() as u32 - 1)
    }

    /// Size the G-buffer for `view` at `sub` pixels per cell (`cell_aspect`
    /// = cell width / height). Cheap when nothing changed.
    pub fn fit(&mut self, view: Rect, sub: (u32, u32), cell_aspect: f32) {
        let sub = (sub.0.max(1), sub.1.max(1));
        let size = (view.w.max(1) as u32 * sub.0, view.h.max(1) as u32 * sub.1);
        self.view = view;
        self.sub = sub;
        self.pixel_aspect = cell_aspect * sub.1 as f32 / sub.0 as f32;
        self.out_size = size;
        if size != self.size || self.targets.is_none() {
            self.size = size;
            self.targets = Some(Targets::new(&self.device, size));
            self.targets_gen += 1;
        }
    }

    /// Size the G-buffer to `size` screen pixels (square), covering grid
    /// rectangle `view` (used by picking: [`Gpu3D::cell_ray`],
    /// [`Gpu3D::world_to_cell`]). For [`Gpu3D::render_layer`]: pass
    /// `Ctx::layer_px` and the whole screen rectangle.
    pub fn fit_pixels(&mut self, view: Rect, size: (u32, u32)) {
        self.place = None;
        self.fine_grid = None;
        self.out_size = (size.0.max(1), size.1.max(1));
        let scale = if self.render_scale.is_finite() { self.render_scale.clamp(0.25, 1.0) } else { 1.0 };
        let size = (
            ((self.out_size.0 as f32 * scale).round() as u32).max(1),
            ((self.out_size.1 as f32 * scale).round() as u32).max(1),
        );
        self.view = view;
        self.sub = ((size.0 / view.w.max(1) as u32).max(1), (size.1 / view.h.max(1) as u32).max(1));
        self.pixel_aspect = 1.0;
        if size != self.size || self.targets.is_none() {
            self.size = size;
            self.targets = Some(Targets::new(&self.device, size));
            self.targets_gen += 1;
        }
    }

    /// The finer letter grid of the last hybrid fit (columns, rows), when
    /// `fine_letters` > 1 (otherwise the letters are the view's cells).
    pub fn letter_grid(&self) -> Option<(u32, u32)> {
        self.fine_grid
    }

    /// Size for [`Gpu3D::render_hybrid`]: grid rectangle `view` shown over
    /// `size` screen pixels. The render is a whole number of pixels per
    /// cell (so the cells' letters and the strokes line up exactly), about
    /// `render_scale` of the screen's; the layer stretches it back.
    pub fn fit_hybrid(&mut self, view: Rect, size: (u32, u32)) {
        self.place = None;
        self.fit_hybrid_area(view, size);
    }

    /// [`Gpu3D::fit_hybrid`] for a `view` that is only part of a grid of
    /// `grid` cells (a map area beside a sidebar) shown over `size` screen
    /// pixels: the picture goes in the view's own rectangle of the layer,
    /// under its cells, and the rest of the layer stays black.
    pub fn fit_hybrid_in(&mut self, view: Rect, grid: (i32, i32), size: (u32, u32)) {
        let (cw, ch) = (size.0 as f32 / grid.0.max(1) as f32, size.1 as f32 / grid.1.max(1) as f32);
        let r = [view.x as f32 * cw, view.y as f32 * ch, view.w as f32 * cw, view.h as f32 * ch];
        let area = ((r[2].round() as u32).max(1), (r[3].round() as u32).max(1));
        self.fit_hybrid_area(view, area);
        self.out_size = (size.0.max(1), size.1.max(1));
        self.place = Some(r);
    }

    fn fit_hybrid_area(&mut self, view: Rect, size: (u32, u32)) {
        self.out_size = (size.0.max(1), size.1.max(1));
        let scale = if self.render_scale.is_finite() { self.render_scale.clamp(0.25, 1.0) } else { 1.0 };
        let k = self.fine_letters.max(1);
        let (cols, rows) = (view.w.max(1) as u32 * k, view.h.max(1) as u32 * k);
        self.fine_grid = (k > 1).then_some((cols, rows));
        // Fine letters follow the render scale too, down to 2 × 4 pixels
        // a letter (the shape match then reads some pixels twice).
        let least = if k > 1 { (2, 4) } else { (1, 1) };
        let sx = ((self.out_size.0 as f32 * scale / cols as f32).round() as u32).max(least.0);
        let sy = ((self.out_size.1 as f32 * scale / rows as f32).round() as u32).max(least.1);
        let size = (cols * sx, rows * sy);
        self.view = view;
        self.sub = (sx, sy);
        // A render pixel's width over its height on screen.
        self.pixel_aspect = (self.out_size.0 as f32 / size.0 as f32) / (self.out_size.1 as f32 / size.1 as f32);
        if size != self.size || self.targets.is_none() {
            self.size = size;
            self.targets = Some(Targets::new(&self.device, size));
            self.targets_gen += 1;
        }
    }

    /// The grid rectangle the picture is fitted to.
    pub fn view(&self) -> Rect {
        self.view
    }

    /// The glyphs of `style` in the atlas (first layer, characters), added
    /// the first time a style's set is seen. `None` if the atlas is full.
    fn letter_glyphs(&mut self, style: &Style) -> Option<(u32, Vec<char>)> {
        let (key, chars): (usize, Vec<char>) = match &style.glyphs {
            Some(set) if style.mode == ae_raster::ascii::Mode::Shapes => {
                (std::sync::Arc::as_ptr(set) as usize, set.entries().map(|e| e.0).filter(|&c| c != ' ').collect())
            }
            _ => (style.ramp.as_ptr() as usize, style.ramp.iter().copied().filter(|&c| c != ' ').collect()),
        };
        if let Some((k, first, c)) = &self.letter_glyphs
            && *k == key
            && *c == chars
        {
            return Some((*first, c.clone()));
        }
        let text: String = chars.iter().take(letters_pass::MAX_LETTERS).collect();
        let id = self.glyph_atlas.add_set(&self.queue, &text, 0.0, false).ok()?;
        let first = self.glyph_atlas.range(id)?.0;
        let chars: Vec<char> = text.chars().collect();
        self.letter_glyphs = Some((key, first, chars.clone()));
        Some((first, chars))
    }

    /// Where the picture goes in the layer (x, y, w, h pixels).
    fn place_px(&self) -> [f32; 4] {
        self.place.unwrap_or([0.0, 0.0, self.out_size.0 as f32, self.out_size.1 as f32])
    }

    /// The render size in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Physical width / height of the G-buffer.
    pub fn aspect(&self) -> f32 {
        self.size.0 as f32 / self.size.1.max(1) as f32 * self.pixel_aspect
    }

    /// Start a frame.
    pub fn begin(&mut self, background: Vec3) {
        self.clear = background;
        self.instances.clear();
        self.materials.clear();
        self.draws.clear();
        self.sprite_styles.clear();
        self.sprite_frame.clear();
        self.sprite_draws.clear();
        self.sprite_lights.clear();
        self.sprite_lit_total = 0;
        if let Some(skin) = &mut self.skin_pass {
            skin.clear();
        }
        if let Some(p) = &mut self.particle_pass {
            p.begin();
        }
        self.stats = Stats::default();
    }

    /// Upload sprites that stay put (a grass field, flowers): drawn each
    /// frame with [`Gpu3D::draw_sprite_batch`] without sending them again.
    pub fn upload_sprites(&mut self, sprites: &[GlyphSprite]) -> SpriteBatch {
        use wgpu::util::DeviceExt;
        let raw: Vec<SpriteRaw> = sprites.iter().map(SpriteRaw::from).collect();
        let dummy = [SpriteRaw::zeroed()];
        let buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ae sprite batch"),
            contents: bytemuck::cast_slice(if raw.is_empty() { &dummy } else { &raw }),
            // Storage too: the lighting pass reads it.
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
        });
        self.sprite_batches.push(Some((buf, raw.len() as u32)));
        SpriteBatch(self.sprite_batches.len() as u32 - 1)
    }

    /// Queue a static sprite batch with a style.
    pub fn draw_sprite_batch(&mut self, batch: SpriteBatch, style: &SpriteStyle) {
        let Some((_, count)) = self.sprite_batch_ref(batch) else { return };
        let count = *count;
        if count > 0 && self.push_sprite_style(style, 0, count) {
            self.stats.sprites += count as usize;
            self.push_sprite_draw(SpriteSource::Batch { batch, first: 0 }, count);
        }
    }

    /// Queue sprites for this frame only (particles, fireflies).
    pub fn draw_sprites(&mut self, sprites: &[GlyphSprite], style: &SpriteStyle) {
        let (first, count) = (self.sprite_frame.len() as u32, sprites.len() as u32);
        if sprites.is_empty() || !self.push_sprite_style(style, first, count) {
            return;
        }
        self.sprite_frame.extend(sprites.iter().map(SpriteRaw::from));
        self.stats.sprites += sprites.len();
        self.push_sprite_draw(SpriteSource::Frame { first, count }, count);
    }

    fn push_sprite_style(&mut self, style: &SpriteStyle, first: u32, count: u32) -> bool {
        let Some(range) = self.glyph_atlas.range(style.set) else { return false };
        self.sprite_styles.push(SpriteStyleRaw::new(style, range, first, count, self.sprite_lit_total));
        true
    }

    /// Draw `count` sprites from `source` in the last style pushed, lit by
    /// their own dispatch.
    fn push_sprite_draw(&mut self, source: SpriteSource, count: u32) {
        let lit = self.push_sprite_light(source, count);
        self.push_sprite_draw_lit(source, count, lit);
    }

    /// Light `count` sprites from `source` in the last style pushed (its
    /// `first` and `lit` must match): returns their first light slot.
    fn push_sprite_light(&mut self, source: SpriteSource, count: u32) -> u32 {
        let style = self.sprite_styles.len() as u32 - 1;
        let lit = self.sprite_lit_total;
        self.sprite_lights.push(SpriteDraw { source, style, count, lit });
        self.sprite_lit_total += count;
        lit
    }

    /// Draw `count` sprites from `source` in the last style pushed, their
    /// light already at slot `lit` (see [`Gpu3D::push_sprite_light`]).
    fn push_sprite_draw_lit(&mut self, source: SpriteSource, count: u32, lit: u32) {
        let style = self.sprite_styles.len() as u32 - 1;
        self.sprite_draws.push(SpriteDraw { source, style, count, lit });
    }

    /// Sizes letters for `GlyphMapping::Object` this frame (`proportion`:
    /// the material's glyph size).
    fn letter_sizer(&self, proportion: f32) -> LetterSizer {
        let aspect = self.aspect();
        let px_scale = self.size.1 as f32 / self.place_px()[3].max(1.0);
        LetterSizer {
            view_proj: self.camera.view_proj(aspect),
            y_scale: self.camera.projection(aspect).y_axis.y,
            size: (self.size.0 as f32, self.size.1 as f32),
            proportion,
            range: (self.letter_px.0 * px_scale, self.letter_px.1.max(self.letter_px.0) * px_scale),
        }
    }

    /// Queue a mesh with a model transform.
    pub fn draw(&mut self, mesh: MeshId, model: Mat4, material: &Material) {
        self.draw_instanced(mesh, &[model], material);
    }

    /// Queue many copies of a mesh (grass, rocks, crowds) in one draw.
    pub fn draw_instanced(&mut self, mesh: MeshId, models: &[Mat4], material: &Material) {
        let Some(gm) = self.mesh_ref(mesh) else { return };
        if models.is_empty() {
            return;
        }
        // Mirrored copies (negative determinant) wind the other way: they
        // go in a draw of their own, with clockwise front faces.
        let mirrors = |m: &Mat4| Mat3::from_mat4(*m).determinant() < 0.0;
        let mirrored = mirrors(&models[0]);
        if models.iter().any(|m| mirrors(m) != mirrored) {
            let (flipped, plain): (Vec<Mat4>, Vec<Mat4>) = models.iter().partition(|m| mirrors(m));
            self.draw_instanced(mesh, &plain, material);
            self.draw_instanced(mesh, &flipped, material);
            return;
        }
        let (uv_scale, uv_axes, full) = (gm.uv_scale, gm.uv_axes, gm.index_count);
        let mat = self.materials.len() as u32;
        let fit = material.glyphs.and_then(|g| self.glyph_atlas.range(g.set)).map(|(first, count, aspect)| {
            // Object scale from the first instance, along each UV direction
            // (glyph size stays in world units, round on stretched objects).
            let m = Mat3::from_mat4(models[0]);
            let stretch = |axis: Vec3| {
                let len = axis.length();
                if len > 1e-8 {
                    (m * axis).length() / len
                } else {
                    (m.x_axis.length() + m.y_axis.length() + m.z_axis.length()) / 3.0
                }
            };
            let uv_world = uv_scale * ae_raster::glam::Vec2::new(stretch(uv_axes.0), stretch(uv_axes.1));
            let px_scale = self.size.1 as f32 / self.place_px()[3].max(1.0);
            GlyphFit { first, count, aspect, uv_world, px_scale }
        });
        let layers = material.splat.map_or([None; 4], |s| {
            s.layers.map(|l| l.and_then(|l| self.glyph_atlas.range(l.set)).map(|(first, count, _)| (first, count)))
        });
        // Culling: out of view, and too far from the shadow's center to cast
        // into it.
        let bounds = self.mesh_ref(mesh).map(|g| g.bounds).unwrap_or_default();
        // (A list kept between calls: culling allocates nothing.)
        let mut visible = std::mem::take(&mut self.cull_scratch);
        visible.clear();
        let models = if self.cull {
            let vp = self.camera.view_proj(self.aspect());
            let (center, radius) = ((bounds.0 + bounds.1) * 0.5, (bounds.1 - bounds.0).length() * 0.5);
            let shadow = self.shadow;
            let keep = |m: &&Mat4| {
                    if sprite_field::in_view(&(vp * **m), bounds.0, bounds.1) {
                        return true;
                    }
                    let Some(sh) = shadow else { return false };
                    // Shadow casters: by distance across the ground (a caster
                    // high above still shades what's below it).
                    let c = m.transform_point3(center);
                    let scale = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
                    let d = ae_raster::glam::Vec2::new(c.x - sh.center.x, c.z - sh.center.z).length();
                    d < sh.radius * 1.5 + radius * scale
            };
            if models.len() >= 4096 && ae_core::jobs::parallel() {
                // A big group (a forest, a crowd): culled in chunks on the
                // job threads, kept in order.
                let chunks: Vec<&[Mat4]> = models.chunks(1024).collect();
                let kept = ae_core::jobs::map(&chunks, |c| c.iter().filter(keep).copied().collect::<Vec<_>>());
                kept.iter().for_each(|k| visible.extend_from_slice(k));
            } else {
                visible.extend(models.iter().filter(keep));
            }
            self.stats.culled += models.len() - visible.len();
            if visible.is_empty() {
                self.cull_scratch = visible;
                return;
            }
            &visible[..]
        } else {
            models
        };
        let raw = MaterialRaw::from(material, fit, layers);
        let rich = raw.rich();
        self.materials.push(raw);
        let first = self.instances.len() as u32;
        let letters = material.glyphs.filter(|g| g.mapping == GlyphMapping::Object).map(|g| self.letter_sizer(g.size));
        let (lo, hi) = ((bounds.0 + bounds.1) * 0.5, (bounds.1 - bounds.0).length() * 0.5);
        let eye = self.camera.position;
        let mut near = f32::MAX;
        // Levels of detail: the largest any instance stands on screen
        // (world scale over distance), from the mesh's size as uploaded.
        let lod_sphere = self.mesh_ref(mesh).filter(|g| !g.lods.is_empty() && self.lod_pixels > 0.0).map(|g| {
            ((g.extent.0 + g.extent.1) * 0.5, (g.extent.1 - g.extent.0).length() * 0.5)
        });
        let mut lod_scale = 0.0f32;
        let ortho = matches!(self.camera.projection, ae_raster::Projection::Orthographic { .. });
        for m in models {
            let n = Mat3::from_mat4(*m).inverse().transpose();
            let c = |v: Vec3| [v.x, v.y, v.z, 0.0];
            let scale = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
            // From outside, the nearest point of its bounding sphere; from
            // inside (the sky around the camera), the nearest of its far wall.
            near = near.min((m.transform_point3(lo).distance(eye) - hi * scale).abs());
            if let Some(&(lc, lr)) = lod_sphere.as_ref() {
                let s = if ortho {
                    scale
                } else {
                    scale / (m.transform_point3(lc).distance(eye) - lr * scale).max(1e-3)
                };
                lod_scale = lod_scale.max(s);
            }
            self.instances.push(InstanceRaw {
                model: m.to_cols_array_2d(),
                normal: [c(n.x_axis), c(n.y_axis), c(n.z_axis)],
                material: mat,
                letters: letters.as_ref().map_or([0.0; 3], |l| l.place(m.transform_point3(lo), hi * scale)),
            });
        }
        let indices = self.lod_range(mesh, full, lod_sphere.is_some(), lod_scale);
        self.stats.draws += 1;
        self.stats.instances += models.len();
        self.stats.triangles += indices.len() / 3 * models.len();
        self.draws.push(DrawCmd {
            mesh,
            indices,
            first_instance: first,
            count: models.len() as u32,
            double_sided: material.double_sided,
            mirrored,
            texture: material.texture,
            // Behind the cells in a hybrid frame: painted, or letters of
            // their own size.
            painted: material.painted || material.glyphs.is_some_and(|g| g.mapping == GlyphMapping::Object),
            rich,
            near,
        });
        self.cull_scratch = visible;
    }

    /// The index range to draw a mesh with: its coarsest level whose error
    /// stays within [`Gpu3D::lod_pixels`], `scale` being the largest world
    /// scale over distance among the draw's instances.
    fn lod_range(&self, mesh: MeshId, full: u32, has_lods: bool, scale: f32) -> std::ops::Range<u32> {
        let whole = 0..full;
        let Some(g) = self.mesh_ref(mesh).filter(|_| has_lods) else { return whole };
        // Render pixels a mesh unit spans: `scale` is world scale over
        // distance (perspective) or the world scale (orthographic).
        let px = match self.camera.projection {
            ae_raster::Projection::Perspective { fov_y } => self.size.1 as f32 / (2.0 * (fov_y * 0.5).tan()) * scale,
            ae_raster::Projection::Orthographic { height } => self.size.1 as f32 / height.max(1e-6) * scale,
        };
        g.lods.iter().rev().find(|l| l.2 * px <= self.lod_pixels).map_or(whole, |&(first, count, _)| first..first + count)
    }

    fn upload_frame(&mut self) {
        let _s = ae_profile::span("gpu3d upload");
        // Near to far, painted surfaces last (in the letters pass only their
        // depth, and the ground lies behind most else): what is hidden is
        // then mostly refused by the depth test before it is shaded. All
        // opaque, so the order changes no pixel. Lanterns at the fire: the
        // solids 11.6 → 10.1 ms with the ground last alone.
        self.draws.sort_unstable_by(|a, b| a.painted.cmp(&b.painted).then(a.near.total_cmp(&b.near)));
        self.upload_sprites_frame();
        if let Some(skin) = &mut self.skin_pass {
            skin.upload(&self.device, &self.queue);
        }
        if let Some(p) = &mut self.particle_pass {
            p.upload(&self.queue, self.time);
        }
        let (near, far) = self.camera.depth_range();
        // Directional lights first (every pixel loops over them), then the
        // point lights, which the clusters pick from.
        let mut lights: Vec<LightRaw> = Vec::new();
        let mut points: Vec<(Vec3, f32)> = Vec::new();
        for l in self.lights.iter().take(MAX_LIGHTS) {
            if let Light::Directional { dir, color } = *l {
                lights.push(LightRaw { a: [dir.x, dir.y, dir.z, 0.0], b: [color.x, color.y, color.z, 0.0] });
            }
        }
        let directional = lights.len();
        for l in self.lights.iter().take(MAX_LIGHTS) {
            if let Light::Point { pos, color, range } = *l {
                lights.push(LightRaw { a: [pos.x, pos.y, pos.z, 1.0], b: [color.x, color.y, color.z, range] });
                points.push((pos, range));
            }
        }
        let grid = clusters::ClusterGrid::new(&self.camera, self.aspect());
        let lists = grid.build(&points, directional as u32);
        self.stats.light_refs = lists.len() - clusters::HEADER;
        self.stats.point_lights = {
            let mut seen = vec![false; points.len()];
            for &l in &lists[clusters::HEADER..] {
                seen[l as usize - directional] = true;
            }
            seen.iter().filter(|&&s| s).count()
        };
        let (cluster, cluster2) = grid.params();
        let eye = self.camera.position;
        // The shadowed light: the first directional one (same as the CPU).
        let sun = self.lights.iter().find_map(|l| match *l {
            Light::Directional { dir, .. } => Some((0usize, dir)),
            _ => None,
        });
        let (light_vp, shadow, shadow2) = match (self.shadow, sun) {
            (Some(s), Some((i, dir))) => {
                let size = s.resolution();
                if self.shadow_target.0 != size {
                    self.shadow_target = make_shadow_target(&self.device, size);
                    self.rebuild_env();
                }
                let off = s.normal_offset * s.texel_world();
                (
                    s.view_proj(dir),
                    [1.0, s.depth_bias(), off, s.strength],
                    [i as f32, size as f32, s.fade.clamp(0.0, 1.0), 0.0],
                )
            }
            _ => (Mat4::IDENTITY, [0.0; 4], [0.0; 4]),
        };
        let (field, field2) = match self.field {
            Some(f) => {
                if self.field_pass.ensure(&self.device, &f) {
                    self.rebuild_env();
                }
                self.field_pass.prepare(&self.queue, &f, self.time);
                let o = f.origin();
                let cells = f.cells() as f32;
                ([o.x, o.y, f.size.max(1e-3), 1.0], [f.height, cells, f.water.swell, 0.0])
            }
            None => {
                self.field_pass.pushes.clear();
                ([0.0; 4], [0.0; 4])
            }
        };
        let (fog, fog2) = match self.fog {
            Some(f) => ([f.color.x, f.color.y, f.color.z, f.density], [f.start, 1.0, 0.0, 0.0]),
            None => ([0.0; 4], [0.0; 4]),
        };
        let globals = Globals {
            view_proj: self.camera.view_proj(self.aspect()).to_cols_array_2d(),
            eye: [eye.x, eye.y, eye.z, 1.0],
            ambient: [self.ambient.x, self.ambient.y, self.ambient.z, directional as f32],
            params: [near, far, self.aspect(), 0.0],
            forward: self.camera.forward().extend(0.0).to_array(),
            light_vp: light_vp.to_cols_array_2d(),
            shadow,
            shadow2,
            fog,
            fog2,
            glyph: [
                if self.glyph_pass { 1.0 } else { 0.0 },
                if self.hybrid_pass { 1.0 } else { 0.0 },
                if self.hybrid_pass { self.painted_light } else { 1.0 },
                if self.hybrid_pass { self.material_hue } else { 0.0 },
            ],
            time: [self.time, self.winds.len().min(MAX_WINDS) as f32, 0.0, 0.0],
            cluster,
            cluster2: [cluster2[0], cluster2[1], 0.0, 0.0],
            field,
            field2,
            rim: [self.rim.x, self.rim.y, self.rim.z, self.figure_shade],
            winds: {
                let mut w = [[0.0; 4]; 2 * MAX_WINDS];
                for (k, wind) in self.winds.iter().take(MAX_WINDS).enumerate() {
                    let d = wind.dir.normalize_or(ae_raster::glam::Vec2::X);
                    w[2 * k] = [d.x, d.y, wind.strength, wind.gust_scale];
                    w[2 * k + 1] = [wind.speed, wind.flutter, wind.waves, wind.wavelength];
                }
                w
            },
        };
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        if !lights.is_empty() {
            self.queue.write_buffer(&self.lights_buf, 0, bytemuck::cast_slice(&lights));
        }
        let mut rebind = false;
        if lists.len() > self.clusters_cap {
            self.clusters_cap = lists.len().next_power_of_two();
            self.clusters_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ae light clusters"),
                size: (self.clusters_cap * 4) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            rebind = true;
        }
        self.queue.write_buffer(&self.clusters_buf, 0, bytemuck::cast_slice(&lists));
        if self.materials.len() > self.materials_cap {
            self.materials_cap = self.materials.len().next_power_of_two();
            self.materials_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ae materials"),
                size: (self.materials_cap * std::mem::size_of::<MaterialRaw>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            rebind = true;
        }
        if !self.materials.is_empty() {
            self.queue.write_buffer(&self.materials_buf, 0, bytemuck::cast_slice(&self.materials));
        }
        if self.instances.len() > self.instances_cap {
            self.instances_cap = self.instances.len().next_power_of_two();
            self.instances_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ae instances"),
                size: (self.instances_cap * std::mem::size_of::<InstanceRaw>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !self.instances.is_empty() {
            self.queue.write_buffer(&self.instances_buf, 0, bytemuck::cast_slice(&self.instances));
        }
        if ae_profile::enabled() {
            // What the frame sends the GPU (`AE_PROFILE` lists them).
            let bytes = std::mem::size_of_val(&self.instances[..])
                + std::mem::size_of_val(&self.materials[..])
                + std::mem::size_of_val(&self.sprite_frame[..])
                + std::mem::size_of_val(&lights[..])
                + std::mem::size_of_val(&lists[..]);
            ae_profile::value("gpu3d upload KB", bytes as f64 / 1024.0);
            ae_profile::value("gpu3d draws", self.draws.len() as f64);
            ae_profile::value("gpu3d sprite draws", self.sprite_draws.len() as f64);
            ae_profile::value("gpu3d instances", self.instances.len() as f64);
        }
        if rebind {
            self.bind = Self::make_bind(
                &self.device,
                &self.bind_layout,
                &self.globals,
                &self.lights_buf,
                &self.materials_buf,
                &self.clusters_buf,
            );
            self.light_globals_bind = light_globals_bind(
                &self.device,
                &self.light_globals_layout,
                &self.globals,
                &self.lights_buf,
                &self.clusters_buf,
            );
        }
    }

    fn upload_sprites_frame(&mut self) {
        if self.sprite_styles.len() > self.sprite_style_cap {
            self.sprite_style_cap = self.sprite_styles.len().next_power_of_two();
            self.sprite_style_buf = sprite_style_buffer(&self.device, self.sprite_style_cap, self.sprite_style_align);
            self.sprite_light_binds.clear();
            self.sprite_bind = sprite_bind(&self.device, &self.sprite_layout, &self.sprite_style_buf);
        }
        if !self.sprite_styles.is_empty() {
            let align = self.sprite_style_align as usize;
            let mut bytes = vec![0u8; self.sprite_styles.len() * align];
            for (i, st) in self.sprite_styles.iter().enumerate() {
                let b = bytemuck::bytes_of(st);
                bytes[i * align..i * align + b.len()].copy_from_slice(b);
            }
            self.queue.write_buffer(&self.sprite_style_buf, 0, &bytes);
        }
        if self.sprite_frame.len() > self.sprite_frame_cap {
            self.sprite_frame_cap = self.sprite_frame.len().next_power_of_two();
            self.sprite_frame_buf = sprite_instance_buffer(&self.device, self.sprite_frame_cap);
            self.sprite_light_binds.remove(&None);
        }
        if self.sprite_lit_total as usize > self.sprite_lit_cap {
            self.sprite_lit_cap = (self.sprite_lit_total as usize).next_power_of_two();
            self.sprite_lit_buf = sprite_lit_buffer(&self.device, self.sprite_lit_cap);
            self.sprite_light_binds.clear();
        }
        if !self.sprite_frame.is_empty() {
            self.queue.write_buffer(&self.sprite_frame_buf, 0, bytemuck::cast_slice(&self.sprite_frame));
        }
    }

    fn draw_sprites_pass(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.sprite_draws.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipe_sprite);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_bind_group(2, self.env_bind(), &[]);
        pass.set_bind_group(3, &self.glyph_atlas.bind, &[]);
        for d in &self.sprite_draws {
            let offset = (d.style as u64 * self.sprite_style_align) as u32;
            pass.set_bind_group(1, &self.sprite_bind, &[offset]);
            let (buf, start, count) = match d.source {
                SpriteSource::Batch { batch, first } => match self.sprite_batch_ref(batch) {
                    Some((buf, _)) => (buf, first, d.count),
                    None => continue,
                },
                SpriteSource::Frame { first, count } => (&self.sprite_frame_buf, first, count),
            };
            let from = start as u64 * SPRITE_STRIDE;
            pass.set_vertex_buffer(0, buf.slice(from..from + count as u64 * SPRITE_STRIDE));
            let lit = d.lit as u64 * SPRITE_LIT_STRIDE;
            pass.set_vertex_buffer(1, self.sprite_lit_buf.slice(lit..lit + count as u64 * SPRITE_LIT_STRIDE));
            pass.draw(0..6, 0..count);
        }
    }

    /// Record the shadow pass (when shadows are on) and the scene pass.
    fn encode_scene(&mut self, encoder: &mut wgpu::CommandEncoder) {
        self.encode_prep(encoder);
        self.encode_main(encoder, Main::All);
        self.mark(encoder, "scene");
    }

    /// Everything before the main pass: skinning, the field, particles,
    /// shadows, sprite light.
    fn encode_prep(&mut self, encoder: &mut wgpu::CommandEncoder) {
        // Skinned meshes bend first: every pass after draws them.
        if let Some(pass) = &self.skin_pass {
            pass.encode(encoder);
            self.mark(encoder, "skinning");
        }
        // The ground field steps first: everything after reads its state.
        if self.field.is_some() {
            self.field_pass.encode(encoder, &self.light_globals_bind);
            self.mark(encoder, "ground field");
        }
        // Particles move before the sprites are lit and drawn.
        if let Some(p) = &self.particle_pass {
            p.encode(encoder);
            self.mark(encoder, "particles");
        }
        if self.shadow.is_some() && self.shadow_target.0 > 1 {
            self.encode_shadow(encoder);
            self.mark(encoder, "shadows");
        }
        if !self.sprite_draws.is_empty() {
            self.encode_sprite_light(encoder);
            self.mark(encoder, "sprite light");
        }
    }

    /// An encoder for a frame's work, timed for the profiler when it's on
    /// (and last frames' times collected).
    fn encoder(&mut self) -> wgpu::CommandEncoder {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if let Some(t) = &mut self.timer {
            t.collect(&self.device);
            t.begin(&mut encoder);
        }
        encoder
    }

    /// The GPU work recorded since the last mark was `name` (profiler).
    fn mark(&mut self, encoder: &mut wgpu::CommandEncoder, name: &'static str) {
        if let Some(t) = &mut self.timer {
            t.mark(encoder, name);
        }
    }

    /// Submits a frame's encoder (its times on their way back).
    fn submit(&mut self, mut encoder: wgpu::CommandEncoder) {
        if let Some(t) = &mut self.timer {
            t.finish(&mut encoder);
        }
        let _s = ae_profile::span("gpu3d submit");
        self.queue.submit([encoder.finish()]);
        if let Some(t) = &mut self.timer {
            t.submitted();
        }
    }

    /// Waits for the GPU times in flight and hands them to the profiler
    /// (benchmarks and tests; a game's times arrive by themselves).
    pub fn flush_timings(&mut self) {
        if let Some(t) = &mut self.timer {
            t.flush(&self.device);
        }
    }

    /// The device can time GPU passes (profiler GPU times).
    pub fn can_time(&self) -> bool {
        self.timer.is_some()
    }

    /// The automatic exposure now and the log-average brightness it was
    /// metered from (`None` before a frame with `Style::auto_exposure`).
    /// Waits for the GPU: for tests and tools.
    pub fn exposure(&self) -> Option<(f32, f32)> {
        self.ascii.exposure(&self.device, &self.queue)
    }

    /// How far the automatic exposure eases this frame: by the time
    /// passed since it last did (at once the first time, or after a jump).
    fn ease_exposure(&mut self, style: &Style) {
        let Some(a) = style.auto_exposure else { return };
        let dt = self.metered_at.map_or(f32::INFINITY, |t| self.time - t);
        self.ascii.ease = if (0.0..1.0).contains(&dt) { 1.0 - (-dt * a.speed.max(0.0)).exp() } else { 1.0 };
        self.metered_at = Some(self.time);
    }

    /// Render the queued scene in two parts: the solids (meshes and models)
    /// become glyphs in `grid`'s fitted view, one per cell, picked by shape
    /// and light (`style`, as [`Gpu3D::render_ascii`]); the sprites (grass
    /// fields, particles, glyph sprites) stay free strokes in the returned
    /// layer, drawn behind the grid, hidden where a solid stands in front
    /// of them. Fit with [`Gpu3D::fit_hybrid`]. Leave the view's cells
    /// transparent (`Background::Keep`) so the strokes show between
    /// letters; where a solid is, the layer is dark under its letters.
    pub fn render_hybrid(&mut self, grid: &mut Grid, style: &Style) -> Result<Layer, String> {
        let _s = ae_profile::span("gpu3d render");
        self.hybrid_pass = true;
        self.upload_frame();
        self.hybrid_pass = false;
        let mut encoder = self.encoder();
        self.encode_prep(&mut encoder);
        self.encode_main(&mut encoder, Main::Solids);
        self.mark(&mut encoder, "solids");
        let letters_view = match self.fine_grid {
            Some((c, r)) => Rect::new(0, 0, c as i32, r as i32),
            None => self.view,
        };
        let fine = self.fine_grid.is_some().then(|| self.letter_glyphs(style)).flatten();
        self.ascii.read_back = self.fine_grid.is_none();
        self.ease_exposure(style);
        let t = self.targets.as_ref().expect("fit_hybrid before rendering");
        let n = self.ascii.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &t.color_view,
            &t.normal_view,
            self.size,
            self.pixel_aspect,
            letters_view,
            style,
            true,
        );
        self.mark(&mut encoder, "letters convert");
        self.ascii.read_back = true;
        let small = self.painted_scale < 0.999 && self.draws.iter().any(|d| d.painted);
        if small {
            let t = self.targets.as_ref().unwrap();
            let full = (self.targets_gen, self.size);
            self.painted_pass.prepare(&self.device, &self.queue, &self.globals, &t.color_view, full, self.painted_scale);
            self.encode_painted_small(&mut encoder);
            self.mark(&mut encoder, "painted");
        }
        self.encode_main(&mut encoder, if small { Main::Strokes } else { Main::Sprites });
        self.mark(&mut encoder, "sprites");
        if self.layer.as_ref().is_none_or(|l| l.1.size != self.out_size) {
            self.layer = Some(Layer::create(&self.device, self.out_size));
        }
        let (_, layer) = self.layer.as_ref().unwrap();
        let t = self.targets.as_ref().unwrap();
        self.layer_pass.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &t.color_view,
            (self.targets_gen, self.size),
            &layer.view,
            self.out_size,
            self.place_px(),
            self.bloom,
        );
        if let Some(tm) = &mut self.timer {
            tm.mark(&mut encoder, "layer + bloom");
        }
        if let (Some(grid_size), Some((first, chars))) = (self.fine_grid, fine.as_ref()) {
            self.letters_pass.encode(
                &self.device,
                &self.queue,
                &mut encoder,
                &layer.view,
                self.out_size,
                self.place_px(),
                grid_size,
                self.ascii.cells(),
                &self.glyph_atlas.bind,
                (*first, chars),
                &t.color_view,
            );
            if let Some(tm) = &mut self.timer {
                tm.mark(&mut encoder, "fine letters");
            }
        }
        let layer = layer.clone();
        self.submit(encoder);
        if self.fine_grid.is_none() {
            let _s = ae_profile::span("letters readback");
            self.ascii.pipelined = self.pipelined_letters;
            self.ascii.apply(&self.device, n, grid, self.view, style)?;
            self.ascii.pipelined = false;
        }
        Ok(layer)
    }

    /// Light every sprite of the frame once (they need the shadow map).
    fn encode_sprite_light(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.sprite_lights.is_empty() {
            return;
        }
        for d in &self.sprite_lights {
            let (key, input) = match d.source {
                SpriteSource::Batch { batch, .. } => match self.sprite_batches.get(batch.0 as usize) {
                    Some(Some((buf, _))) => (Some(batch.0), buf),
                    _ => continue,
                },
                SpriteSource::Frame { .. } => (None, &self.sprite_frame_buf),
            };
            self.sprite_light_binds.entry(key).or_insert_with(|| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("ae sprite light"),
                    layout: &self.sprite_light_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.sprite_style_buf,
                                offset: 0,
                                size: wgpu::BufferSize::new(std::mem::size_of::<SpriteStyleRaw>() as u64),
                            }),
                        },
                        wgpu::BindGroupEntry { binding: 3, resource: input.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 4, resource: self.sprite_lit_buf.as_entire_binding() },
                    ],
                })
            });
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("ae sprite light"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipe_sprite_light);
        pass.set_bind_group(0, &self.light_globals_bind, &[]);
        pass.set_bind_group(2, self.env_bind(), &[]);
        for d in &self.sprite_lights {
            let key = match d.source {
                SpriteSource::Batch { batch, .. } => Some(batch.0),
                SpriteSource::Frame { .. } => None,
            };
            let offset = (d.style as u64 * self.sprite_style_align) as u32;
            pass.set_bind_group(1, &self.sprite_light_binds[&key], &[offset]);
            pass.dispatch_workgroups(d.count.div_ceil(64), 1, 1);
        }
    }

    /// Group 2 with the latest field state (the step just run wrote it).
    fn env_bind(&self) -> &wgpu::BindGroup {
        &self.env[if self.field.is_some() { self.field_pass.current } else { 0 }]
    }

    fn rebuild_env(&mut self) {
        let make = |k: usize| {
            let views = match &self.field_pass.textures {
                Some(t) => [&t.state[k], &t.light_grass, &t.light_ground, &t.trample[k], &t.water[k]],
                None => [&self.field_dummy; 5],
            };
            env_bind(&self.device, &self.shadow_layout, &self.shadow_target.1, &self.shadow_cmp, &self.linear, views)
        };
        self.env = [make(0), make(1)];
    }

    /// The summed push of all winds at `p` (CPU twin of the shaders): move
    /// particles, leaves or cloth with the same wind as the grass.
    pub fn wind_at(&self, p: Vec3, phase: f32) -> Vec3 {
        self.winds.iter().take(MAX_WINDS).map(|w| w.at(p, self.time, phase)).sum()
    }

    /// The ground's heights under the field (`None` = flat at its
    /// `height`): the field's light is taken on the slopes. Set once, or
    /// again when the ground changes; it stays across fields.
    pub fn set_terrain(&mut self, terrain: Option<&ae_raster::Heightmap>) {
        self.field_pass.set_terrain(&self.device, &self.queue, terrain);
    }

    /// Bend the ground field this frame (see [`FieldPush`]): call every
    /// frame while the push lasts (a foot on the grass, a passing cart).
    /// Up to [`MAX_FIELD_PUSHES`] per frame; ignored with no field.
    pub fn push_field(&mut self, push: FieldPush) {
        if self.field.is_some() && self.field_pass.pushes.len() < MAX_FIELD_PUSHES {
            self.field_pass.pushes.push(push);
        }
    }

    fn encode_shadow(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ae shadow"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow_target.1,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipe_shadow);
        pass.set_bind_group(0, &self.bind, &[]);
        self.draw_all(&mut pass, None);
    }

    /// Issue every queued draw (`main`: pick the cull pipeline per draw).
    /// Every draw, in a main pass (`what`) or the shadow pass (`None`, its
    /// pipeline already set).
    fn draw_all(&self, pass: &mut wgpu::RenderPass<'_>, what: Option<Main>) {
        let stride = std::mem::size_of::<InstanceRaw>() as u64;
        for d in &self.draws {
            let Some(mesh) = self.mesh_ref(d.mesh) else { continue };
            if mesh.index_count == 0 {
                continue;
            }
            if let Some(what) = what {
                // A hybrid frame: painted surfaces only hide in the letters
                // pass, and show in the sprites pass (alone among solids).
                let depth_only = what == Main::Solids && d.painted;
                if what == Main::Sprites && !d.painted {
                    continue;
                }
                pass.set_pipeline(match (depth_only, d.double_sided, d.mirrored) {
                    (false, false, false) if !d.rich => &self.pipes_plain[0],
                    (false, true, false) if !d.rich => &self.pipes_plain[1],
                    (false, false, true) if !d.rich => &self.pipes_plain[2],
                    (false, true, true) if !d.rich => &self.pipes_plain[3],
                    (false, false, false) => &self.pipe_cull,
                    (false, true, false) => &self.pipe_double,
                    (true, false, false) => &self.pipe_depth_cull,
                    (true, true, false) => &self.pipe_depth_double,
                    (false, false, true) => &self.pipes_mirrored[0],
                    (false, true, true) => &self.pipes_mirrored[1],
                    (true, false, true) => &self.pipes_mirrored[2],
                    (true, true, true) => &self.pipes_mirrored[3],
                });
            }
            let tex = d.texture.and_then(|t| self.textures.get(t.0 as usize)?.as_ref()).unwrap_or(&self.white);
            pass.set_bind_group(1, tex, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            let start = d.first_instance as u64 * stride;
            pass.set_vertex_buffer(1, self.instances_buf.slice(start..start + d.count as u64 * stride));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(d.indices.clone(), 0, 0..d.count);
        }
    }

    fn encode_main(&self, encoder: &mut wgpu::CommandEncoder, what: Main) {
        let t = self.targets.as_ref().expect("fit() before rendering");
        let c = self.clear;
        // The sprites of a hybrid frame go over the solids' depth (kept) on
        // a fresh color target (the solids became glyphs).
        let keep = matches!(what, Main::Sprites | Main::Strokes);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ae scene"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: &t.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: c.x as f64, g: c.y as f64, b: c.z as f64, a: 0.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: &t.normal_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) },
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: if keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(1.0) },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if what == Main::Strokes {
            // The painted surfaces, drawn small, under the strokes.
            self.painted_pass.paste(&mut pass);
        }
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_bind_group(2, self.env_bind(), &[]);
        pass.set_bind_group(3, &self.glyph_atlas.bind, &[]);
        // Sprites first: grass is cheap to shade (lit per vertex) and hides
        // much of the ground, which the depth test then skips shading.
        if what != Main::Solids {
            self.draw_sprites_pass(&mut pass);
        }
        if what != Main::Strokes {
            self.draw_all(&mut pass, Some(what));
        }
    }

    /// A hybrid frame's painted surfaces on the small target
    /// ([`Gpu3D::painted_scale`]).
    fn encode_painted_small(&self, encoder: &mut wgpu::CommandEncoder) {
        let c = self.clear;
        let clear = wgpu::Color { r: c.x as f64, g: c.y as f64, b: c.z as f64, a: 0.0 };
        let mut pass = self.painted_pass.begin(encoder, clear);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_bind_group(2, self.env_bind(), &[]);
        pass.set_bind_group(3, &self.glyph_atlas.bind, &[]);
        self.draw_all(&mut pass, Some(Main::Sprites));
    }

    /// Render the queued scene and read the G-buffer back as a [`Raster`]
    /// (for the CPU ASCII converter, tests and screenshots).
    pub fn render_raster(&mut self) -> Result<Raster, String> {
        let _s = ae_profile::span("gpu3d render");
        self.upload_frame();
        let mut encoder = self.encoder();
        self.encode_scene(&mut encoder);
        let t = self.targets.as_ref().unwrap();
        let readback = t.encode_readback(&self.device, &mut encoder);
        self.submit(encoder);
        let _r = ae_profile::span("raster readback");
        readback.read(&self.device, self.pixel_aspect)
    }

    /// Render the queued scene into a [`Layer`] the size of the G-buffer,
    /// entirely on the GPU. Show it with `Ctx::set_backdrop`; the texture
    /// is reused while the size stays the same (the returned id too).
    pub fn render_layer(&mut self) -> Layer {
        let _s = ae_profile::span("gpu3d render");
        self.glyph_pass = true;
        self.upload_frame();
        self.glyph_pass = false;
        let mut encoder = self.encoder();
        self.encode_scene(&mut encoder);
        // A new texture only when the size changes (the window keeps its
        // bind group); the pass itself follows G-buffer rebuilds.
        if self.layer.as_ref().is_none_or(|l| l.1.size != self.out_size) {
            self.layer = Some(Layer::create(&self.device, self.out_size));
        }
        let (_, layer) = self.layer.as_ref().unwrap();
        let t = self.targets.as_ref().expect("fit before rendering");
        self.layer_pass.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &t.color_view,
            (self.targets_gen, self.size),
            &layer.view,
            self.out_size,
            self.place_px(),
            self.bloom,
        );
        let layer = layer.clone();
        self.mark(&mut encoder, "layer + bloom");
        self.submit(encoder);
        layer
    }

    /// Register glyphs for [`ae_raster::SurfaceGlyphs`], in any order: they
    /// are sorted from the sparsest to the densest (by mean ink), so
    /// brightness walks up the set. Include a space for empty dark areas.
    /// The set is cropped to the box its glyphs ink, so they pack tightly
    /// (a set of `+=-` makes short wide cells). All sets share
    /// [`MAX_SURFACE_GLYPHS`] slots.
    pub fn add_glyph_set(&mut self, chars: &str) -> Result<GlyphSetId, String> {
        self.add_glyph_set_weighted(chars, 1.0)
    }

    /// [`Gpu3D::add_glyph_set`] with a stroke weight: pixels added around
    /// each stroke of the 48 px master glyphs (0 = the font as is, 1 is
    /// the default, 2–3 bold and full).
    pub fn add_glyph_set_weighted(&mut self, chars: &str, weight: f32) -> Result<GlyphSetId, String> {
        self.glyph_atlas.add_set(&self.queue, chars, weight, true)
    }

    /// A glyph set kept in the given order (not sorted by ink), for glyph
    /// sprites that pick glyphs by index or by lean (`\|/`).
    pub fn add_glyph_set_ordered(&mut self, chars: &str, weight: f32) -> Result<GlyphSetId, String> {
        self.glyph_atlas.add_set(&self.queue, chars, weight, false)
    }

    /// Mean ink (0..1) of each glyph in a set, sparsest first.
    pub fn glyph_inks(&self, set: GlyphSetId) -> Option<&[f32]> {
        self.glyph_atlas.inks(set)
    }

    /// Glyph cell width / height of a set (its glyphs' cropped box).
    pub fn glyph_aspect(&self, set: GlyphSetId) -> Option<f32> {
        self.glyph_atlas.range(set).map(|r| r.2)
    }

    /// Block until the GPU has finished all submitted work (benchmarks,
    /// timing). A game never needs this: the window waits on its own.
    pub fn wait(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

    /// The texture behind the last [`Gpu3D::render_layer`] (to read it back
    /// with `ae_render::gpu::read_texture`, or copy it).
    pub fn layer_texture(&self) -> Option<&wgpu::Texture> {
        self.layer.as_ref().map(|l| &l.0)
    }

    /// Render the queued scene and convert it to glyphs on the GPU, written
    /// into `grid` at the fitted view. Empty pixels leave the grid as it is.
    /// Cells remember last frame's glyphs as `style.stability` says, so
    /// they don't shimmer while the camera or the scene moves.
    pub fn render_ascii(&mut self, grid: &mut Grid, style: &Style) -> Result<(), String> {
        let _s = ae_profile::span("gpu3d render");
        self.upload_frame();
        let mut encoder = self.encoder();
        self.encode_scene(&mut encoder);
        self.ease_exposure(style);
        let t = self.targets.as_ref().unwrap();
        let n = self.ascii.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &t.color_view,
            &t.normal_view,
            self.size,
            self.pixel_aspect,
            self.view,
            style,
            true,
        );
        self.mark(&mut encoder, "letters convert");
        self.submit(encoder);
        let _r = ae_profile::span("letters readback");
        self.ascii.apply(&self.device, n, grid, self.view, style)
    }

    /// Convert any [`Raster`] (a picture, a CPU render) to glyphs on the GPU,
    /// into `view` of `grid`. Same result as `ae_raster::ascii::draw`
    /// (every call picks afresh).
    pub fn ascii_from_raster(
        &mut self,
        raster: &Raster,
        grid: &mut Grid,
        view: Rect,
        style: &Style,
    ) -> Result<(), String> {
        self.raster_to_ascii(raster, grid, view, style, false)
    }

    /// [`Self::ascii_from_raster`] for animation: cells remember last
    /// frame's glyphs as `style.stability` says. Same result as
    /// `ae_raster::ascii::draw_stable`.
    pub fn ascii_from_raster_stable(
        &mut self,
        raster: &Raster,
        grid: &mut Grid,
        view: Rect,
        style: &Style,
    ) -> Result<(), String> {
        self.raster_to_ascii(raster, grid, view, style, true)
    }

    fn raster_to_ascii(
        &mut self,
        raster: &Raster,
        grid: &mut Grid,
        view: Rect,
        style: &Style,
        remember: bool,
    ) -> Result<(), String> {
        let size = (raster.width() as u32, raster.height() as u32);
        if size.0 == 0 || size.1 == 0 {
            return Ok(());
        }
        let staging = Targets::new(&self.device, size);
        staging.upload(&self.queue, raster);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        // (A picture of its own: metered on its own.)
        self.ascii.ease = 1.0;
        let n = self.ascii.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &staging.color_view,
            &staging.normal_view,
            size,
            raster.pixel_aspect,
            view,
            style,
            remember,
        );
        self.queue.submit([encoder.finish()]);
        self.ascii.apply(&self.device, n, grid, view, style)
    }

    /// The ray through the center of a grid cell (mouse picking).
    pub fn cell_ray(&self, cell: Point) -> Ray {
        let rel = cell - self.view.pos();
        let x = (rel.x as f32 + 0.5) / self.view.w.max(1) as f32 * 2.0 - 1.0;
        let y = 1.0 - (rel.y as f32 + 0.5) / self.view.h.max(1) as f32 * 2.0;
        self.camera.ray(ae_raster::glam::Vec2::new(x, y), self.aspect())
    }

    /// The grid cell showing a world point, if in front of the camera.
    pub fn world_to_cell(&self, world: Vec3) -> Option<Point> {
        let ndc = self.camera.project(world, self.aspect())?;
        let x = (ndc.x + 1.0) / 2.0 * self.view.w as f32;
        let y = (1.0 - ndc.y) / 2.0 * self.view.h as f32;
        Some(self.view.pos() + Point::new(x.floor() as i32, y.floor() as i32))
    }
}

fn make_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    texture: &Texture,
) -> wgpu::BindGroup {
    let mips = texture.mips();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ae texture"),
        size: wgpu::Extent3d {
            width: texture.width() as u32,
            height: texture.height() as u32,
            depth_or_array_layers: 1,
        },
        mip_level_count: mips.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (level, m) in mips.iter().enumerate() {
        let (w, h) = (m.width() as u32, m.height() as u32);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            m.rgba(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }
    let view = tex.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ae texture"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

/// A square depth texture for the shadow map and its bind group.
fn make_shadow_target(device: &wgpu::Device, size: u32) -> (u32, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ae shadow map"),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: gbuffer::DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    (size, tex.create_view(&Default::default()))
}

fn env_texture(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Group 2: shadow map + compare sampler, ground field state, light maps,
/// sampler, dents and water.
fn env_bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    shadow: &wgpu::TextureView,
    cmp: &wgpu::Sampler,
    linear: &wgpu::Sampler,
    field: [&wgpu::TextureView; 5],
) -> wgpu::BindGroup {
    let view = |v| wgpu::BindingResource::TextureView(v);
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ae environment"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: view(shadow) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(cmp) },
            wgpu::BindGroupEntry { binding: 2, resource: view(field[0]) },
            wgpu::BindGroupEntry { binding: 3, resource: view(field[1]) },
            wgpu::BindGroupEntry { binding: 4, resource: view(field[2]) },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(linear) },
            wgpu::BindGroupEntry { binding: 6, resource: view(field[3]) },
            wgpu::BindGroupEntry { binding: 7, resource: view(field[4]) },
        ],
    })
}

/// A 1×1 zero texture standing in for the field maps when there is none.
fn field_dummy(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("ae no field"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[0u8; 8],
        )
        .create_view(&Default::default())
}

fn sprite_pipeline(
    device: &wgpu::Device,
    globals: &wgpu::BindGroupLayout,
    shadow: &wgpu::BindGroupLayout,
    glyphs: &wgpu::BindGroupLayout,
) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let src = format!("{}\n{}", crate::shaders::source("scene.wgsl"), crate::shaders::source("sprites.wgsl"));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ae sprites"),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("ae sprite style"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<SpriteStyleRaw>() as u64),
            },
            count: None,
        }],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ae sprites"),
        bind_group_layouts: &[Some(globals), Some(&layout), Some(shadow), Some(glyphs)],
        immediate_size: 0,
    });
    let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x3, 3 => Float32, 4 => Uint32];
    let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ae sprites"),
        layout: Some(&pl),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_sprite"),
            compilation_options: Default::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: SPRITE_STRIDE,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: SPRITE_LIT_STRIDE,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![5 => Float32x4],
                }),
            ],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_sprite"),
            compilation_options: Default::default(),
            targets: &[Some(gbuffer::COLOR_FORMAT.into()), Some(gbuffer::NORMAL_FORMAT.into())],
        }),
        primitive: wgpu::PrimitiveState::default(), // no culling: quads are seen from both sides
        depth_stencil: Some(wgpu::DepthStencilState {
            format: gbuffer::DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    (pipe, layout)
}

fn sprite_style_buffer(device: &wgpu::Device, slots: usize, align: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ae sprite styles"),
        size: slots.max(1) as u64 * align,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn sprite_bind(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, buf: &wgpu::Buffer) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ae sprite style"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: buf,
                offset: 0,
                size: wgpu::BufferSize::new(std::mem::size_of::<SpriteStyleRaw>() as u64),
            }),
        }],
    })
}

fn sprite_instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ae sprites"),
        size: count.max(1) as u64 * SPRITE_STRIDE,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

fn sprite_lit_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ae sprite light"),
        size: count.max(1) as u64 * SPRITE_LIT_STRIDE,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

/// The sprite lighting pass: pipeline, its group 0 layout (globals, lights,
/// clusters: no materials, to stay within 4 storage buffers per stage) and
/// its group 1 layout (style, input sprites, output lights).
fn sprite_light_pipeline(
    device: &wgpu::Device,
    shadow: &wgpu::BindGroupLayout,
) -> (wgpu::ComputePipeline, wgpu::BindGroupLayout, wgpu::BindGroupLayout) {
    let src = format!("{}\n{}", crate::shaders::source("scene.wgsl"), crate::shaders::source("sprites.wgsl"));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ae sprite light"),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let buffer = |binding, ty, dynamic: bool, min: Option<wgpu::BufferSize>| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: dynamic, min_binding_size: min },
        count: None,
    };
    let storage = |read_only| wgpu::BufferBindingType::Storage { read_only };
    let globals = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("ae sprite light globals"),
        entries: &[
            buffer(0, wgpu::BufferBindingType::Uniform, false, None),
            buffer(1, storage(true), false, None),
            buffer(3, storage(true), false, None),
        ],
    });
    let sprites = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("ae sprite light io"),
        entries: &[
            buffer(
                2,
                wgpu::BufferBindingType::Uniform,
                true,
                wgpu::BufferSize::new(std::mem::size_of::<SpriteStyleRaw>() as u64),
            ),
            buffer(3, storage(true), false, None),
            buffer(4, storage(false), false, None),
        ],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ae sprite light"),
        bind_group_layouts: &[Some(&globals), Some(&sprites), Some(shadow)],
        immediate_size: 0,
    });
    let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("ae sprite light"),
        layout: Some(&pl),
        module: &module,
        entry_point: Some("cs_sprite_light"),
        compilation_options: Default::default(),
        cache: None,
    });
    (pipe, globals, sprites)
}

fn light_globals_bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    globals: &wgpu::Buffer,
    lights: &wgpu::Buffer,
    clusters: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ae sprite light globals"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: lights.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: clusters.as_entire_binding() },
        ],
    })
}
