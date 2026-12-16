//! Painted surfaces at a lower resolution ([`crate::Gpu3D::painted_scale`]):
//! in a hybrid frame the ground under the grass strokes is shaded on a
//! smaller target (a quarter of the pixels at half size), then pasted
//! under the strokes at full size.
//!
//! The small pass first writes the solids' depth (kept in the G-buffer
//! color's alpha by the letters pass) into its own depth buffer, so solids
//! still hide what's behind them; the painted surfaces are then drawn with
//! the scene's own pipelines.

use bytemuck::{Pod, Zeroable};

use crate::gbuffer::{COLOR_FORMAT, DEPTH_FORMAT, NORMAL_FORMAT};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    ratio: [f32; 4],
}

/// The small targets, for one G-buffer and size.
struct Sized {
    /// (G-buffer generation, full size, small size).
    key: (u64, (u32, u32), (u32, u32)),
    _color: wgpu::Texture,
    color_view: wgpu::TextureView,
    _normal: wgpu::Texture,
    normal_view: wgpu::TextureView,
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
    depth_bind: wgpu::BindGroup,
    paste_bind: wgpu::BindGroup,
}

pub(crate) struct PaintedPass {
    pipe_depth: wgpu::RenderPipeline,
    pipe_paste: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    sized: Option<Sized>,
}

impl PaintedPass {
    pub(crate) fn take_pipelines(&mut self, fresh: Self) {
        self.pipe_depth = fresh.pipe_depth;
        self.pipe_paste = fresh.pipe_paste;
    }

    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae painted"),
            source: wgpu::ShaderSource::Wgsl(crate::shaders::source("painted.wgsl")),
        });
        let uniform = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae painted"),
            entries: &[
                uniform(0),
                uniform(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ae painted"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        // Both draw into the scene's two targets and its depth: the depth
        // pass writes only depth, the paste only color (over everything,
        // first in the strokes pass).
        let make = |fs: &str, depth_write: bool| {
            let target =
                |format| Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::empty() });
            let color = if depth_write { wgpu::ColorWrites::empty() } else { wgpu::ColorWrites::ALL };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[
                        Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend: None, write_mask: color }),
                        target(NORMAL_FORMAT),
                    ],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae painted params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipe_depth: make("fs_depth", true), pipe_paste: make("fs_paste", false), layout, params, sized: None }
    }

    /// The small size for a G-buffer of `full` pixels at `scale`.
    pub(crate) fn small(full: (u32, u32), scale: f32) -> (u32, u32) {
        let s = scale.clamp(0.1, 1.0);
        (((full.0 as f32 * s).round() as u32).max(1), ((full.1 as f32 * s).round() as u32).max(1))
    }

    /// Makes the small targets for this G-buffer (kept while it lasts).
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        globals: &wgpu::Buffer,
        full_color: &wgpu::TextureView,
        (generation, full): (u64, (u32, u32)),
        scale: f32,
    ) {
        let small = Self::small(full, scale);
        let ratio = [full.0 as f32 / small.0 as f32, full.1 as f32 / small.1 as f32, small.0 as f32, small.1 as f32];
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&Params { ratio }));
        let key = (generation, full, small);
        if self.sized.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        let make = |label, format| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: small.0, height: small.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let v = t.create_view(&Default::default());
            (t, v)
        };
        let (color, color_view) = make("ae painted color", COLOR_FORMAT);
        let (normal, normal_view) = make("ae painted normal", NORMAL_FORMAT);
        let (depth, depth_view) = make("ae painted depth", DEPTH_FORMAT);
        let bind = |tex: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ae painted"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: self.params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(tex) },
                ],
            })
        };
        let depth_bind = bind(full_color);
        let paste_bind = bind(&color_view);
        self.sized = Some(Sized {
            key,
            _color: color,
            color_view,
            _normal: normal,
            normal_view,
            _depth: depth,
            depth_view,
            depth_bind,
            paste_bind,
        });
    }

    /// The small pass, cleared to `clear` and holding the solids' depth:
    /// draw the painted surfaces into it.
    pub(crate) fn begin<'e>(&self, encoder: &'e mut wgpu::CommandEncoder, clear: wgpu::Color) -> wgpu::RenderPass<'e> {
        let s = self.sized.as_ref().expect("prepare before begin");
        let attach = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ae painted"),
            color_attachments: &[attach(&s.color_view), attach(&s.normal_view)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &s.depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipe_depth);
        pass.set_bind_group(0, &s.depth_bind, &[]);
        pass.draw(0..3, 0..1);
        pass
    }

    /// Pastes the small picture into the full-size strokes pass (first in
    /// it: the strokes go over it). The pass's own bind groups are left
    /// for the caller to set again.
    pub(crate) fn paste(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(s) = &self.sized else { return };
        pass.set_pipeline(&self.pipe_paste);
        pass.set_bind_group(0, &s.paste_bind, &[]);
        pass.draw(0..3, 0..1);
    }
}
