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

// `Gpu3D` is one struct, its methods by role: `setup` (the device, every
// pipeline), `meshes` (what stays on the GPU between frames), `queue` (a
// frame's draws), `frame` (sending and rendering it), `raw` (the data
// layouts the shaders read); sizing and glyph sets stay here.
mod ascii_pass;
mod frame;
mod meshes;
mod queue;
mod raw;
mod setup;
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
use raw::vertex_raw;
use setup::{
    env_bind, light_globals_bind, make_shadow_target, make_texture, sprite_bind, sprite_instance_buffer,
    sprite_lit_buffer, sprite_style_buffer,
};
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
    /// The GPU in use, e.g. "Mesa Intel(R) UHD Graphics 620 (Gl)".
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Draw this mesh whatever the camera sees (meshes bent on the GPU).
    pub(crate) fn never_cull(&mut self, id: MeshId) {
        if let Some(Some(m)) = self.meshes.get_mut(id.0 as usize) {
            m.bounds = (Vec3::splat(-1e9), Vec3::splat(1e9));
        }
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
