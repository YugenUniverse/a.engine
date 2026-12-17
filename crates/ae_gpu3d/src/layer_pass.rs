//! The pixel output: G-buffer color (+ bloom) into a window [`Layer`].

use bytemuck::{Pod, Zeroable};

/// Glow for the pixel output (`Gpu3D::render_layer`): light brighter than
/// `threshold` (emissive orbs, fire, hot highlights) spreads a soft halo.
/// The screen-grid ASCII path has its own, per cell (`Style::glow`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    /// Brightness (largest channel) where glow starts; 1 = white.
    pub threshold: f32,
    /// Halo size as a fraction of the picture height.
    pub radius: f32,
    /// How bright the halo is.
    pub strength: f32,
}

impl Default for Bloom {
    fn default() -> Self {
        Self { threshold: 0.9, radius: 0.025, strength: 1.2 }
    }
}

/// Bloom works at 1/4 resolution.
const DOWN: u32 = 4;
const BLOOM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    p: [f32; 4],
    /// The layer pass: where the picture goes in the layer (x, y, w, h
    /// pixels); the rest of the layer is black.
    place: [f32; 4],
}

struct Sized {
    /// (G-buffer generation, size) these were made for.
    key: (u64, (u32, u32)),
    /// Extract → a, blur x → b, blur y → a.
    _a: wgpu::Texture,
    _b: wgpu::Texture,
    extract: wgpu::BindGroup,
    blur_x: wgpu::BindGroup,
    blur_y: wgpu::BindGroup,
    a_view: wgpu::TextureView,
    b_view: wgpu::TextureView,
    layer: wgpu::BindGroup,
}

pub(crate) struct LayerPass {
    pipe_layer: wgpu::RenderPipeline,
    layer_layout: wgpu::BindGroupLayout,
    pipe_extract: wgpu::RenderPipeline,
    pipe_blur_x: wgpu::RenderPipeline,
    pipe_blur_y: wgpu::RenderPipeline,
    bloom_layout: wgpu::BindGroupLayout,
    bloom_params: wgpu::Buffer,
    layer_params: wgpu::Buffer,
    sampler: wgpu::Sampler,
    sized: Option<Sized>,
}

fn tex_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn fullscreen(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::BindGroupLayout,
    fs: &str,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(fs),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fs),
        layout: Some(&pl),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn pass(
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    pipe: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
) {
    let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("ae layer pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    p.set_pipeline(pipe);
    p.set_bind_group(0, bind, &[]);
    p.draw(0..3, 0..1);
}

impl LayerPass {
    pub(crate) fn take_pipelines(&mut self, fresh: Self) {
        self.pipe_layer = fresh.pipe_layer;
        self.pipe_extract = fresh.pipe_extract;
        self.pipe_blur_x = fresh.pipe_blur_x;
        self.pipe_blur_y = fresh.pipe_blur_y;
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let layer_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae layer"),
            source: wgpu::ShaderSource::Wgsl(crate::shaders::source("layer.wgsl")),
        });
        let bloom_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae bloom"),
            source: wgpu::ShaderSource::Wgsl(crate::shaders::source("bloom.wgsl")),
        });
        let layer_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae layer"),
            entries: &[
                tex_entry(0, true),
                tex_entry(1, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                uniform_entry(3),
            ],
        });
        let bloom_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae bloom"),
            entries: &[
                uniform_entry(0),
                tex_entry(1, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let buf = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            pipe_layer: fullscreen(device, &layer_module, &layer_layout, "fs", ae_render::Layer::FORMAT),
            pipe_extract: fullscreen(device, &bloom_module, &bloom_layout, "fs_extract", BLOOM_FORMAT),
            pipe_blur_x: fullscreen(device, &bloom_module, &bloom_layout, "fs_blur_x", BLOOM_FORMAT),
            pipe_blur_y: fullscreen(device, &bloom_module, &bloom_layout, "fs_blur_y", BLOOM_FORMAT),
            layer_layout,
            bloom_layout,
            bloom_params: buf("ae bloom params"),
            layer_params: buf("ae layer params"),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("ae bloom"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            sized: None,
        }
    }

    fn ensure(&mut self, device: &wgpu::Device, color: &wgpu::TextureView, key: (u64, (u32, u32))) {
        if self.sized.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        let size = key.1;
        let small = ((size.0 / DOWN).max(1), (size.1 / DOWN).max(1));
        let make = || {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ae bloom"),
                size: wgpu::Extent3d { width: small.0, height: small.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: BLOOM_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let v = t.create_view(&Default::default());
            (t, v)
        };
        let (a, a_view) = make();
        let (b, b_view) = make();
        let bloom_bind = |src: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ae bloom"),
                layout: &self.bloom_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.bloom_params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            })
        };
        let layer = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae layer"),
            layout: &self.layer_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(color) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&a_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: self.layer_params.as_entire_binding() },
            ],
        });
        self.sized = Some(Sized {
            key,
            extract: bloom_bind(color),
            blur_x: bloom_bind(&a_view),
            blur_y: bloom_bind(&b_view),
            _a: a,
            _b: b,
            a_view,
            b_view,
            layer,
        });
    }

    /// Record: bloom (if any), then G-buffer color + bloom into `target`
    /// (`out` pixels; the G-buffer may be smaller and is then upscaled).
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        key: (u64, (u32, u32)),
        target: &wgpu::TextureView,
        out: (u32, u32),
        place: [f32; 4],
        bloom: Option<Bloom>,
    ) {
        self.ensure(device, color, key);
        let s = self.sized.as_ref().unwrap();
        let strength = bloom.map_or(0.0, |b| b.strength.max(0.0));
        queue.write_buffer(
            &self.layer_params,
            0,
            bytemuck::bytes_of(&Params { p: [strength, out.0 as f32, out.1 as f32, 0.0], place }),
        );
        if let Some(b) = bloom.filter(|_| strength > 0.0) {
            let sigma = (b.radius * key.1.1 as f32 / DOWN as f32 / 2.0).max(0.5);
            let taps = (sigma * 2.5).ceil().min(48.0);
            let p = Params { p: [b.threshold, sigma, taps, DOWN as f32], place: [0.0; 4] };
            queue.write_buffer(&self.bloom_params, 0, bytemuck::bytes_of(&p));
            pass(encoder, &s.a_view, &self.pipe_extract, &s.extract);
            pass(encoder, &s.b_view, &self.pipe_blur_x, &s.blur_x);
            pass(encoder, &s.a_view, &self.pipe_blur_y, &s.blur_y);
        }
        pass(encoder, target, &self.pipe_layer, &s.layer);
    }
}
