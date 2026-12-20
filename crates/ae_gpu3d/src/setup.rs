//! Making a renderer: the device, every pipeline and bind group, and the
//! textures and buffers they start with.

use super::*;

impl Gpu3D {
    /// Create a renderer with its own GPU device. (With `AE_REQUIRE_GPU`
    /// set, failing to panics: see [`ae_render::gpu::headless_context`].)
    pub fn new() -> Result<Self, String> {
        Self::new_any().map_err(ae_render::gpu::required)
    }

    pub(crate) fn new_any() -> Result<Self, String> {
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

    pub(crate) fn with_device(device: wgpu::Device, queue: wgpu::Queue, adapter_name: String) -> Self {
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
                primitive: wgpu::PrimitiveState { front_face, cull_mode: cull, ..Default::default() },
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

    pub(crate) fn make_bind(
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

    /// Take `fresh`'s pipelines (built from reloaded shaders).
    pub(crate) fn take_pipelines(&mut self, fresh: Gpu3D) {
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
}

pub(crate) fn make_texture(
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
pub(crate) fn make_shadow_target(device: &wgpu::Device, size: u32) -> (u32, wgpu::TextureView) {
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

pub(crate) fn env_texture(binding: u32) -> wgpu::BindGroupLayoutEntry {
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
pub(crate) fn env_bind(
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
pub(crate) fn field_dummy(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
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

pub(crate) fn sprite_pipeline(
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

pub(crate) fn sprite_style_buffer(device: &wgpu::Device, slots: usize, align: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ae sprite styles"),
        size: slots.max(1) as u64 * align,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(crate) fn sprite_bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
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

pub(crate) fn sprite_instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ae sprites"),
        size: count.max(1) as u64 * SPRITE_STRIDE,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

pub(crate) fn sprite_lit_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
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
pub(crate) fn sprite_light_pipeline(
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

pub(crate) fn light_globals_bind(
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
