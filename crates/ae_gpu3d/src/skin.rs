//! GPU skinning: a compute pass bends skinned meshes with their joint
//! matrices, writing straight into the vertex buffers the renderer draws.
//! Every pass after it (shadows, the scene, surface glyphs) sees an
//! ordinary mesh.

use ae_asset::Primitive;
use ae_raster::glam::Mat4;
use wgpu::util::DeviceExt;

/// The pipeline (made on first use).
pub(crate) struct SkinPass {
    pipe: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl SkinPass {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae skin"),
            source: wgpu::ShaderSource::Wgsl(include_str!("skin.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let storage = |read_only| wgpu::BufferBindingType::Storage { read_only };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae skin"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform),
                entry(1, storage(true)),
                entry(2, storage(true)),
                entry(3, storage(true)),
                entry(4, storage(false)),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ae skin"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("ae skin"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("cs_skin"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipe, layout }
    }

    pub(crate) fn encode(&self, encoder: &mut wgpu::CommandEncoder, jobs: &[(wgpu::BindGroup, u32)]) {
        if jobs.is_empty() {
            return;
        }
        let mut pass =
            encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ae skin"), timestamp_writes: None });
        pass.set_pipeline(&self.pipe);
        for (bind, count) in jobs {
            pass.set_bind_group(0, bind, &[]);
            pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
        }
    }
}

/// What a skinned primitive bends from, shared by every copy of a model.
#[derive(Clone, Debug)]
pub(crate) struct SkinSource {
    params: wgpu::Buffer,
    bind_pose: wgpu::Buffer,
    weights: wgpu::Buffer,
    pub(crate) count: u32,
    joints: u32,
}

impl SkinSource {
    /// `None` for primitives without skin weights.
    pub(crate) fn new(device: &wgpu::Device, prim: &Primitive, joints: usize) -> Option<Self> {
        let weights = prim.skin.as_ref()?;
        let n = prim.mesh.vertices.len();
        if n == 0 || weights.len() != n || joints == 0 {
            return None;
        }
        let pose: Vec<f32> =
            prim.mesh.vertices.iter().flat_map(|v| [v.pos.to_array(), v.normal.to_array()]).flatten().collect();
        let packed: Vec<u32> = weights
            .iter()
            .flat_map(|w| {
                let j = w.joints.map(u32::from);
                let f = w.weights.map(f32::to_bits);
                [j[0], j[1], j[2], j[3], f[0], f[1], f[2], f[3]]
            })
            .collect();
        let init = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        Some(Self {
            params: init(
                "ae skin params",
                bytemuck::cast_slice(&[n as u32, joints as u32, 0, 0]),
                wgpu::BufferUsages::UNIFORM,
            ),
            bind_pose: init("ae skin bind pose", bytemuck::cast_slice(&pose), storage),
            weights: init("ae skin weights", bytemuck::cast_slice(&packed), storage),
            count: n as u32,
            joints: joints as u32,
        })
    }
}

/// One drawn copy of a skinned primitive: its joint matrices and where
/// its bent vertices go.
#[derive(Clone, Debug)]
pub(crate) struct SkinTarget {
    pub(crate) joints: wgpu::Buffer,
    pub(crate) bind: wgpu::BindGroup,
    pub(crate) count: u32,
    pub(crate) joint_count: u32,
}

impl SkinTarget {
    pub(crate) fn new(device: &wgpu::Device, pass: &SkinPass, src: &SkinSource, out: &wgpu::Buffer) -> Self {
        let joints = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae skin joints"),
            size: src.joints as u64 * 64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae skin"),
            layout: &pass.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: src.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: src.bind_pose.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: src.weights.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: joints.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: out.as_entire_binding() },
            ],
        });
        Self { joints, bind, count: src.count, joint_count: src.joints }
    }

    /// Queue the joint matrices for this frame.
    pub(crate) fn write(&self, queue: &wgpu::Queue, joints: &[Mat4]) {
        let mut m: Vec<[f32; 16]> = joints.iter().take(self.joint_count as usize).map(|j| j.to_cols_array()).collect();
        m.resize(self.joint_count as usize, Mat4::IDENTITY.to_cols_array());
        queue.write_buffer(&self.joints, 0, bytemuck::cast_slice(&m));
    }
}
