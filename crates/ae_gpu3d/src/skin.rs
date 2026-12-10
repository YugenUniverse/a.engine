//! GPU skinning: a compute pass bends skinned meshes with their joint
//! matrices, writing straight into the vertex buffers the renderer draws.
//! Every pass after it (shadows, the scene, surface glyphs) sees an
//! ordinary mesh.

use ae_asset::Primitive;
use ae_raster::glam::Mat4;
use wgpu::util::DeviceExt;

/// Most joints one skin may have.
pub(crate) const MAX_JOINTS: usize = 256;
const JOINT_BYTES: u64 = 64;

/// The pipeline (made on first use), and this frame's work: every drawn
/// character's joint matrices go into one buffer uploaded once (one
/// upload per part was the main cost with many characters), and each
/// skinning job reads its block at an offset.
pub(crate) struct SkinPass {
    pipe: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    joints_layout: wgpu::BindGroupLayout,
    /// Joint blocks start at multiples of this many matrices.
    align: usize,
    joints: Vec<[f32; 16]>,
    joint_buf: wgpu::Buffer,
    joint_bind: wgpu::BindGroup,
    /// Per primitive to bend: its bind group, vertex count, joint offset.
    jobs: Vec<(wgpu::BindGroup, u32, u32)>,
}

impl SkinPass {
    pub(crate) fn take_pipeline(&mut self, fresh: Self) {
        self.pipe = fresh.pipe;
    }

    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae skin"),
            source: wgpu::ShaderSource::Wgsl(crate::shaders::source("skin.wgsl")),
        });
        let entry = |binding, ty, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: dynamic, min_binding_size: None },
            count: None,
        };
        let storage = |read_only| wgpu::BufferBindingType::Storage { read_only };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae skin"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform, false),
                entry(1, storage(true), false),
                entry(2, storage(true), false),
                entry(4, storage(false), false),
            ],
        });
        let joints_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae skin joints"),
            entries: &[entry(0, storage(true), true)],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ae skin"),
            bind_group_layouts: &[Some(&layout), Some(&joints_layout)],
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
        let align =
            (device.limits().min_storage_buffer_offset_alignment as usize).div_ceil(JOINT_BYTES as usize).max(1);
        let (joint_buf, joint_bind) = Self::joint_buffer(device, &joints_layout, 0);
        Self { pipe, layout, joints_layout, align, joints: Vec::new(), joint_buf, joint_bind, jobs: Vec::new() }
    }

    /// A joint buffer for `count` matrices, with room for a whole skin's
    /// window past the last block.
    fn joint_buffer(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        count: usize,
    ) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae skin joints"),
            size: (count + MAX_JOINTS) as u64 * JOINT_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae skin joints"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(MAX_JOINTS as u64 * JOINT_BYTES),
                }),
            }],
        });
        (buf, bind)
    }

    pub(crate) fn clear(&mut self) {
        self.joints.clear();
        self.jobs.clear();
    }

    /// Queue bending `targets` (one character's parts sharing a skin)
    /// with these joints.
    pub(crate) fn queue<'a>(&mut self, joints: &[Mat4], targets: impl Iterator<Item = &'a SkinTarget>) {
        let start = self.joints.len();
        let n = joints.len().min(MAX_JOINTS);
        self.joints.extend(joints[..n].iter().map(|j| j.to_cols_array()));
        let offset = (start as u64 * JOINT_BYTES) as u32;
        // Pad to the next block start.
        let end = (start + n.max(1)).div_ceil(self.align) * self.align;
        self.joints.resize(end, Mat4::IDENTITY.to_cols_array());
        for t in targets {
            self.jobs.push((t.bind.clone(), t.count, offset));
        }
    }

    /// Upload this frame's joints (one write).
    pub(crate) fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.joints.is_empty() {
            return;
        }
        let needed = (self.joints.len() + MAX_JOINTS) as u64 * JOINT_BYTES;
        if needed > self.joint_buf.size() {
            let cap = self.joints.len().next_power_of_two();
            (self.joint_buf, self.joint_bind) = Self::joint_buffer(device, &self.joints_layout, cap);
        }
        queue.write_buffer(&self.joint_buf, 0, bytemuck::cast_slice(&self.joints));
    }

    pub(crate) fn encode(&self, encoder: &mut wgpu::CommandEncoder) {
        if self.jobs.is_empty() {
            return;
        }
        let mut pass =
            encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ae skin"), timestamp_writes: None });
        pass.set_pipeline(&self.pipe);
        for (bind, count, offset) in &self.jobs {
            pass.set_bind_group(0, bind, &[]);
            pass.set_bind_group(1, &self.joint_bind, &[*offset]);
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
                bytemuck::cast_slice(&[n as u32, joints.min(MAX_JOINTS) as u32, 0, 0]),
                wgpu::BufferUsages::UNIFORM,
            ),
            bind_pose: init("ae skin bind pose", bytemuck::cast_slice(&pose), storage),
            weights: init("ae skin weights", bytemuck::cast_slice(&packed), storage),
            count: n as u32,
        })
    }
}

/// One drawn copy of a skinned primitive: where its bent vertices go.
#[derive(Clone, Debug)]
pub(crate) struct SkinTarget {
    pub(crate) bind: wgpu::BindGroup,
    pub(crate) count: u32,
}

impl SkinTarget {
    pub(crate) fn new(device: &wgpu::Device, pass: &SkinPass, src: &SkinSource, out: &wgpu::Buffer) -> Self {
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae skin"),
            layout: &pass.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: src.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: src.bind_pose.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: src.weights.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: out.as_entire_binding() },
            ],
        });
        Self { bind, count: src.count }
    }
}
