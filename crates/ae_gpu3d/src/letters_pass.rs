//! Runs `letters.wgsl`: draws the converter's cells as glyphs into the 3D
//! layer, for letters finer than the window's grid
//! ([`crate::Gpu3D::fine_letters`]).

use bytemuck::{Pod, Zeroable};

use crate::ascii_pass::CellOut;

/// Most glyphs the pass maps (characters per uniform table).
pub const MAX_LETTERS: usize = 256;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    place: [f32; 4],
    grid: [f32; 4],
    chars: [[u32; 4]; MAX_LETTERS / 4],
    info: [u32; 4],
}

pub struct LettersPass {
    pipeline: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl LettersPass {
    pub fn new(device: &wgpu::Device, glyphs: &wgpu::BindGroupLayout) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae letters"),
            source: wgpu::ShaderSource::Wgsl(crate::shaders::source("letters.wgsl")),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae letters"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // What is drawn in front of the solids (sprites, particles,
                // painted art): letters give way where it is bright.
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ae letters"),
            bind_group_layouts: &[Some(&layout), Some(glyphs)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ae letters"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<CellOut>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    // glyph @0, fg @4, flags @12, tint @16 of a cell.
                    attributes: &[
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 0, shader_location: 0 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 4, shader_location: 1 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 12, shader_location: 2 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 16, shader_location: 3 },
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: ae_render::Layer::FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae letters params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ae letters front"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, params, layout, sampler }
    }

    pub(crate) fn take_pipelines(&mut self, fresh: Self) {
        self.pipeline = fresh.pipeline;
    }

    /// Draw `cells` (`cols` × `rows`, from the ASCII pass) into `target`
    /// (`size` pixels) over the rectangle `place`. `chars` are the
    /// characters of the atlas layers from `first`. `front` is the picture
    /// of what is drawn in front of the solids (the sprites pass, mapped
    /// over `place`): letters fade where it is bright.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
        place: [f32; 4],
        (cols, rows): (u32, u32),
        cells: &wgpu::Buffer,
        glyphs: &wgpu::BindGroup,
        (first, chars): (u32, &[char]),
        front: &wgpu::TextureView,
    ) {
        let n = cols * rows;
        if n == 0 {
            return;
        }
        let mut p = Params {
            place,
            grid: [cols as f32, rows as f32, size.0 as f32, size.1 as f32],
            chars: [[u32::MAX; 4]; MAX_LETTERS / 4],
            info: [first, chars.len().min(MAX_LETTERS) as u32, 0, 0],
        };
        for (i, &c) in chars.iter().take(MAX_LETTERS).enumerate() {
            p.chars[i / 4][i % 4] = c as u32;
        }
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ae letters"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae letters"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(front) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        pass.set_bind_group(0, &bind, &[]);
        pass.set_bind_group(1, glyphs, &[]);
        pass.set_vertex_buffer(0, cells.slice(..(n as u64 * std::mem::size_of::<CellOut>() as u64)));
        pass.draw(0..6, 0..n);
    }
}
