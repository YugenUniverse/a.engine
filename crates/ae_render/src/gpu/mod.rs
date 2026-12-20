//! GPU backend: wgpu renderer + winit window.
//!
//! Two passes per frame:
//! 1. every cell is an instanced quad drawn 1:1 into an offscreen texture
//!    (glyph coverage from the [`Atlas`], mixed between bg and fg);
//! 2. that texture is scaled into the window (integer scale when it fits,
//!    letterboxed), with optional CRT effects ([`PostFx`]).
//!
//! A [`Layer`] can be set as the backdrop: a picture at window resolution
//! (usually a 3D render from `ae_gpu3d` on the shared [`GpuContext`]) that
//! shows through cells with a transparent background. Cells blend over it
//! with their background alpha, and glyphs stay on top.

mod vsync;
mod window;

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};

use ae_core::Grid;
pub use ae_font::Image;
use ae_font::{Atlas, FontSpec};
use bytemuck::Zeroable;
use wgpu::util::DeviceExt;

pub use window::{GpuBackend, MAX_ZOOM, WindowOptions};
#[cfg(target_arch = "wasm32")]
pub use window::{log_error, run_web};

/// The window's GPU device, shared with other renderers (3D) so their
/// output can be drawn into the window without leaving the GPU.
#[derive(Clone, Debug)]
pub struct GpuContext {
    /// The device, for making buffers, textures and pipelines.
    pub device: wgpu::Device,
    /// The queue, for submitting work and writing buffers.
    pub queue: wgpu::Queue,
    /// Adapter name and graphics API, for logs.
    pub adapter: String,
    /// The device was created with compute shaders and storage buffers
    /// (`Limits::downlevel_defaults`); the 3D renderer needs them.
    pub compute: bool,
}

/// A picture drawn under the cell grid, stretched over the grid's area in
/// the window. Make one with [`Layer::create`] at the size
/// `Backend::layer_px` reports for pixel-exact output.
#[derive(Clone, Debug)]
pub struct Layer {
    /// The texture to draw.
    pub view: wgpu::TextureView,
    /// Its size in pixels.
    pub size: (u32, u32),
    /// Unique per texture: lets the window notice a new texture cheaply.
    pub id: u64,
}

impl Layer {
    /// Texture format of layers: 8-bit RGBA, colors stored like cell
    /// colors (no sRGB conversion), so a layer and the grid match.
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    /// A new texture usable as a layer: a render target, or written from the
    /// CPU with `Queue::write_texture`; also sampled and copyable.
    pub fn create(device: &wgpu::Device, size: (u32, u32)) -> (wgpu::Texture, Layer) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let size = (size.0.max(1), size.1.max(1));
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ae layer"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = tex.create_view(&Default::default());
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        (tex, Layer { view, size, id })
    }
}

/// Screen effects applied when the grid is scaled into the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PostFx {
    /// Darken between pixel rows, 0..=1.
    pub scanlines: f32,
    /// Barrel distortion like a curved tube, 0..=1.
    pub curvature: f32,
    /// Darken the corners, 0..=1.
    pub vignette: f32,
    /// Darken everything toward black, 0..=1 (fades in and out: the whole
    /// picture, the backdrop and 3D too).
    pub fade: f32,
}

impl PostFx {
    /// No effect at all.
    pub const NONE: PostFx = PostFx { scanlines: 0.0, curvature: 0.0, vignette: 0.0, fade: 0.0 };
    /// A tasteful CRT look.
    pub const CRT: PostFx = PostFx { scanlines: 0.5, curvature: 0.35, vignette: 0.6, fade: 0.0 };

    /// These effects, faded `fade` of the way to black.
    pub fn faded(self, fade: f32) -> PostFx {
        PostFx { fade: fade.clamp(0.0, 1.0), ..self }
    }

    /// Whether every effect is off (the pass is skipped).
    pub fn is_none(&self) -> bool {
        *self == PostFx::NONE
    }
}

/// Where the grid lands in the target, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Viewport {
    /// Fit `src` into `target`: the largest integer scale if at least 1×
    /// fits, else a fractional shrink. Centered.
    pub fn fit(src: (u32, u32), target: (u32, u32)) -> Viewport {
        let (sw, sh) = (src.0.max(1) as f32, src.1.max(1) as f32);
        let (tw, th) = (target.0 as f32, target.1 as f32);
        let k = (tw / sw).min(th / sh);
        let k = if k >= 1.0 { k.floor() } else { k };
        let (w, h) = (sw * k, sh * k);
        Viewport { x: ((tw - w) / 2.0).floor(), y: ((th - h) / 2.0).floor(), w, h }
    }

    /// The grid cell under a target pixel, given the grid size in cells.
    pub fn cell_at(&self, px: f64, py: f64, cols: i32, rows: i32) -> (i32, i32) {
        let fx = (px as f32 - self.x) / self.w * cols as f32;
        let fy = (py as f32 - self.y) / self.h * rows as f32;
        (fx.floor() as i32, fy.floor() as i32)
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CellInstance {
    pos: [u16; 2],
    slot: u32,
    fg: [u8; 4],
    bg: [u8; 4],
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    grid_px: [f32; 4],
    params: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PostUniform {
    fx: [f32; 4],
    src: [f32; 4],
}

const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Draws grids with wgpu. Independent of any window: give it a target view.
pub struct GpuRenderer {
    atlas: Atlas,
    atlas_tex: wgpu::Texture,
    globals: wgpu::Buffer,
    cell_bind: wgpu::BindGroup,
    cell_pipeline: wgpu::RenderPipeline,
    post_uniform: wgpu::Buffer,
    post_bgl: wgpu::BindGroupLayout,
    post_bind: Option<wgpu::BindGroup>,
    /// What `post_bind` was built for: offscreen size and backdrop id.
    post_key: ((u32, u32), u64),
    post_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    offscreen: Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
    instances: wgpu::Buffer,
    instance_cap: usize,
    scratch: Vec<CellInstance>,
    target_srgb: bool,
    backdrop: Option<Layer>,
    /// 1×1 black, bound when there is no backdrop.
    no_backdrop: wgpu::TextureView,
}

fn uniform_entry(binding: u32, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn pipeline(
    device: &wgpu::Device,
    label: &str,
    src: &str,
    bgl: &wgpu::BindGroupLayout,
    buffers: &[Option<wgpu::VertexBufferLayout>],
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(src)),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(bgl)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl GpuRenderer {
    /// `target_format`: the format of the views passed to [`GpuRenderer::render`].
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat, atlas: Atlas) -> Self {
        let (aw, ah) = atlas.size();
        let atlas_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ae glyph atlas"),
            size: wgpu::Extent3d { width: aw, height: ah, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cell_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae cells"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT), texture_entry(1)],
        });
        let atlas_view = atlas_tex.create_view(&Default::default());
        let cell_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae cells"),
            layout: &cell_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&atlas_view) },
            ],
        });
        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CellInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                0 => Uint16x2, 1 => Uint32, 2 => Unorm8x4, 3 => Unorm8x4, 4 => Uint32
            ],
        };
        let cell_pipeline = pipeline(
            device,
            "ae cells",
            include_str!("cells.wgsl"),
            &cell_bgl,
            &[Some(instance_layout)],
            OFFSCREEN_FORMAT,
        );

        let post_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae post"),
            size: std::mem::size_of::<PostUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae post"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_entry(3),
            ],
        });
        let post_pipeline = pipeline(device, "ae post", include_str!("post.wgsl"), &post_bgl, &[], target_format);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ae nearest"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ae cells"),
            contents: bytemuck::cast_slice(&[CellInstance::zeroed()]),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        let (_, black) = Layer::create(device, (1, 1));
        // A fresh texture's contents are zero (transparent black) in wgpu.
        Self {
            atlas,
            atlas_tex,
            globals,
            cell_bind,
            cell_pipeline,
            post_uniform,
            post_bgl,
            post_bind: None,
            post_key: ((0, 0), 0),
            post_pipeline,
            sampler,
            offscreen: None,
            instances,
            instance_cap: 1,
            scratch: Vec::new(),
            target_srgb: target_format.has_srgb_suffix(),
            backdrop: None,
            no_backdrop: black.view,
        }
    }

    /// Draw `layer` under the grid (`None`: plain black behind the cells).
    pub fn set_backdrop(&mut self, layer: Option<Layer>) {
        self.backdrop = layer;
    }

    /// Cell size in pixels.
    pub fn cell_size(&self) -> (u32, u32) {
        self.atlas.cell_size()
    }

    /// Size in pixels of `grid` drawn 1:1.
    pub fn grid_px(&self, grid: &Grid) -> (u32, u32) {
        let (cw, ch) = self.cell_size();
        (grid.width() as u32 * cw, grid.height() as u32 * ch)
    }

    fn upload_atlas(&mut self, queue: &wgpu::Queue) {
        let (cw, ch) = self.atlas.cell_size();
        for slot in self.atlas.take_dirty() {
            let (x, y) = self.atlas.slot_origin(slot);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atlas_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &self.atlas.slot_pixels(slot),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(cw), rows_per_image: Some(ch) },
                wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 },
            );
        }
    }

    fn ensure_offscreen(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.offscreen.as_ref().is_some_and(|o| o.2 == size) {
            return;
        }
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ae offscreen"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = tex.create_view(&Default::default());
        self.offscreen = Some((tex, view, size));
    }

    fn ensure_post_bind(&mut self, device: &wgpu::Device) {
        let (_, off_view, size) = self.offscreen.as_ref().expect("offscreen before post bind");
        let key = (*size, self.backdrop.as_ref().map_or(0, |l| l.id));
        if self.post_bind.is_some() && self.post_key == key {
            return;
        }
        let back = self.backdrop.as_ref().map_or(&self.no_backdrop, |l| &l.view);
        self.post_bind = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae post"),
            layout: &self.post_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.post_uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(off_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(back) },
            ],
        }));
        self.post_key = key;
    }

    /// Record the draw of `grid` into `target`, placed at `viewport`.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        grid: &Grid,
        target: &wgpu::TextureView,
        viewport: Viewport,
        fx: PostFx,
        time: f32,
    ) {
        let (cw, ch) = self.cell_size();
        let size = self.grid_px(grid);
        if size.0 == 0 || size.1 == 0 {
            return;
        }

        // Instances first: this rasterizes any new glyphs into the atlas.
        self.scratch.clear();
        for y in 0..grid.height() {
            for (x, cell) in grid.row(y).iter().enumerate() {
                let (fg, bg) = cell.display_colors();
                let (fa, ba) = cell_alpha(cell);
                self.scratch.push(CellInstance {
                    pos: [x as u16, y as u16],
                    slot: self.atlas.slot(cell.glyph),
                    fg: [fg.r, fg.g, fg.b, fa],
                    bg: [bg.r, bg.g, bg.b, ba],
                    flags: cell.flags.bits() as u32,
                });
            }
        }
        self.upload_atlas(queue);
        if self.scratch.len() > self.instance_cap {
            self.instance_cap = self.scratch.len().next_power_of_two();
            self.instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ae cells"),
                size: (self.instance_cap * std::mem::size_of::<CellInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.scratch));
        let globals = Globals {
            grid_px: [size.0 as f32, size.1 as f32, cw as f32, ch as f32],
            params: [self.atlas.cols(), ae_font::software::underline_rows(ch), 0, 0],
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        let post = PostUniform {
            fx: [fx.scanlines, fx.curvature, fx.vignette, time],
            src: [size.0 as f32, size.1 as f32, if self.target_srgb { 1.0 } else { 0.0 }, fx.fade],
        };
        queue.write_buffer(&self.post_uniform, 0, bytemuck::bytes_of(&post));
        self.ensure_offscreen(device, size);
        self.ensure_post_bind(device);
        let (_, off_view, _) = self.offscreen.as_ref().unwrap();

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ae cells"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: off_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.cell_pipeline);
            pass.set_bind_group(0, &self.cell_bind, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..));
            pass.draw(0..6, 0..self.scratch.len() as u32);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ae post"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.post_pipeline);
            pass.set_bind_group(0, self.post_bind.as_ref().unwrap(), &[]);
            pass.set_viewport(viewport.x, viewport.y, viewport.w, viewport.h, 0.0, 1.0);
            pass.draw(0..3, 0..1);
        }
    }
}

/// Opacity of a cell over a backdrop, as (glyph pixels, background
/// pixels). `display_colors` already mixed the colors over black, so they
/// are premultiplied by these: the post pass adds the backdrop times
/// (1 - alpha). Over no backdrop (black) the output is unchanged.
fn cell_alpha(cell: &ae_core::Cell) -> (u8, u8) {
    let bg = cell.bg.a as f32 / 255.0;
    let fg = cell.fg.a as f32 / 255.0;
    let fg = fg + bg * (1.0 - fg);
    let (fg, bg) = if cell.flags.contains(ae_core::CellFlags::REVERSE) { (bg, fg) } else { (fg, bg) };
    let q = |a: f32| (a * 255.0).round() as u8;
    (q(fg), q(bg))
}

/// The features a device is asked for when the adapter has them: GPU
/// timestamps between passes, for the profiler (`ae_profile`). Nothing is
/// required: without them GPU times are left out.
pub fn timing_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    let want = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    if adapter.features().contains(want) { want } else { wgpu::Features::empty() }
}

/// Request a device suited to the renderer. With compute shaders available
/// it asks for `downlevel_defaults` limits, so the device can be shared with
/// the 3D renderer ([`GpuContext`]); otherwise WebGL2-level limits.
pub(crate) fn request_device(adapter: &wgpu::Adapter) -> Result<(wgpu::Device, wgpu::Queue, bool), String> {
    pollster::block_on(request_device_async(adapter))
}

/// [`request_device`], waiting without blocking (the browser).
pub(crate) async fn request_device_async(adapter: &wgpu::Adapter) -> Result<(wgpu::Device, wgpu::Queue, bool), String> {
    let compute = adapter.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS);
    let ask = |limits: wgpu::Limits| {
        adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("a.engine"),
            required_features: timing_features(adapter),
            required_limits: limits.using_resolution(adapter.limits()),
            ..Default::default()
        })
    };
    if compute && let Ok((d, q)) = ask(wgpu::Limits::downlevel_defaults()).await {
        return Ok((d, q, true));
    }
    let (d, q) = ask(wgpu::Limits::downlevel_webgl2_defaults()).await.map_err(|e| format!("no GPU device: {e}"))?;
    Ok((d, q, false))
}

/// Render `grid` on the GPU without a window, at `scale`× and with `fx`.
/// Useful for screenshots, and to check the GPU path against the software one.
pub fn render_offscreen(grid: &Grid, font: &FontSpec, scale: u32, fx: PostFx) -> Result<Image, String> {
    let gpu = headless_context()?;
    render_offscreen_on(&gpu, grid, font, scale, fx, None)
}

/// A GPU device without a window (tests, tools, offline renders).
///
/// GPU tests skip themselves when this fails. With `AE_REQUIRE_GPU` set
/// (CI does), it panics instead, so a machine that should have a GPU
/// can't pass by skipping them.
pub fn headless_context() -> Result<GpuContext, String> {
    headless_context_any().map_err(required)
}

/// `e`, unless `AE_REQUIRE_GPU` is set: then a panic with it.
pub fn required(e: String) -> String {
    if std::env::var_os("AE_REQUIRE_GPU").is_some() {
        panic!("AE_REQUIRE_GPU is set, but: {e}");
    }
    e
}

/// A windowless GPU instance, made one thread at a time: the Vulkan
/// loader crashes when threads make instances at once (tests run in
/// parallel: about one run in three segfaulted). Not one shared instance:
/// its GL backend's context can't be used from two threads.
pub fn headless_instance() -> wgpu::Instance {
    static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
}

fn headless_context_any() -> Result<GpuContext, String> {
    let instance = headless_instance();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
    let (device, queue, compute) = request_device(&adapter)?;
    let ai = adapter.get_info();
    Ok(GpuContext { device, queue, adapter: format!("{} ({:?})", ai.name, ai.backend), compute })
}

/// [`render_offscreen`] on a given device, optionally over a backdrop
/// [`Layer`] (stretched over the whole image, as in the window).
pub fn render_offscreen_on(
    gpu: &GpuContext,
    grid: &Grid,
    font: &FontSpec,
    scale: u32,
    fx: PostFx,
    backdrop: Option<Layer>,
) -> Result<Image, String> {
    let atlas = Atlas::new(font.load().map_err(|e| e.to_string())?);
    let (device, queue) = (&gpu.device, &gpu.queue);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut r = GpuRenderer::new(device, format, atlas);
    r.set_backdrop(backdrop);
    let (gw, gh) = r.grid_px(grid);
    let (w, h) = (gw * scale.max(1), gh * scale.max(1));
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ae snapshot"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = target.create_view(&Default::default());
    let mut enc = device.create_command_encoder(&Default::default());
    let vp = Viewport { x: 0.0, y: 0.0, w: w as f32, h: h as f32 };
    r.render(device, queue, &mut enc, grid, &view, vp, fx, 0.0);
    queue.submit([enc.finish()]);
    read_texture(device, queue, &target)
}

/// A grid drawn with a font of its own into a [`Layer`], on the GPU (no
/// read back): text or art finer (or coarser) than the window's cells,
/// shown under the grid (`ae_app`'s `Ctx::set_backdrop`: a title scene, a
/// dense map, small print). The window's cells with a transparent
/// background let it through.
pub struct GridLayer {
    renderer: GpuRenderer,
    target: Option<(wgpu::Texture, Layer)>,
}

impl GridLayer {
    /// A grid layer drawing in `font`.
    pub fn new(gpu: &GpuContext, font: &FontSpec) -> Result<Self, String> {
        let atlas = Atlas::new(font.load().map_err(|e| e.to_string())?);
        Ok(Self { renderer: GpuRenderer::new(&gpu.device, Layer::FORMAT, atlas), target: None })
    }

    /// Its font's cell in pixels.
    pub fn cell_px(&self) -> (u32, u32) {
        self.renderer.cell_size()
    }

    /// Draw `grid` into the layer, one pixel per pixel of its font, and
    /// return it (a backdrop is stretched over the window's grid: give it
    /// a grid of a whole number of cells per window cell for them to line
    /// up). Submits its own commands.
    pub fn draw(&mut self, gpu: &GpuContext, grid: &Grid) -> Layer {
        let px = self.renderer.grid_px(grid);
        let px = (px.0.max(1), px.1.max(1));
        if self.target.as_ref().is_none_or(|(_, l)| l.size != px) {
            self.target = Some(Layer::create(&gpu.device, px));
        }
        let (_, layer) = self.target.as_ref().expect("made above");
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        let vp = Viewport { x: 0.0, y: 0.0, w: px.0 as f32, h: px.1 as f32 };
        self.renderer.render(&gpu.device, &gpu.queue, &mut enc, grid, &layer.view, vp, PostFx::default(), 0.0);
        gpu.queue.submit([enc.finish()]);
        layer.clone()
    }
}

/// Read an RGBA8 texture (made with `COPY_SRC`) back to the CPU. Waits
/// for the GPU: for tests and screenshots, not for every frame.
pub fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Result<Image, String> {
    let (w, h) = (texture.width(), texture.height());
    if texture.format().block_copy_size(None) != Some(4) {
        return Err(format!("can't read {:?} back: 8-bit RGBA or BGRA only", texture.format()));
    }
    let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ae readback"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    // (A failed map shows as an error from `get_mapped_range` below.)
    buf.map_async(wgpu::MapMode::Read, .., |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
    let data = buf.get_mapped_range(..).map_err(|e| e.to_string())?;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let start = (y * row) as usize;
        rgba.extend_from_slice(&data[start..start + (w * 4) as usize]);
    }
    Ok(Image { w, h, rgba })
}
