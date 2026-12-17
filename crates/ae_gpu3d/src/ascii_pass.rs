//! Runs `ascii.wgsl`: G-buffer → one glyph per cell, read back as cells.

use std::sync::Arc;

use ae_core::{Cell, Grid, Point, Rect, Rgba};
use ae_raster::ascii::{self, Background, ColorStyle, GlyphSet, Mode, Style};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    view: [i32; 4],
    sub: [u32; 4],
    f0: [f32; 4],
    f1: [f32; 4],
    mono: [f32; 4],
    edge: [f32; 4],
    counts: [u32; 4],
    edge_glyphs: [u32; 4],
    glow: [f32; 4],
    glow_k: [u32; 4],
    offs: [u32; 4],
    stab: [f32; 4],
    look: [f32; 4],
    look2: [f32; 4],
    auto: [f32; 4],
    auto2: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct CellOut {
    pub glyph: u32,
    pub fg: u32,
    pub bg: u32,
    pub flags: u32,
    pub tint: u32,
    /// Stability memory (the choice made, the cell's mean inverse depth);
    /// it stays in the cell buffer for the next frame.
    pub hold: u32,
    pub inv: f32,
}

/// Largest glyph sample grid the shader holds (sx × sy).
const MAX_SAMPLES: usize = 64;

pub struct AsciiPass {
    pipeline: wgpu::ComputePipeline,
    edge_pipeline: wgpu::ComputePipeline,
    glow_pipelines: [wgpu::ComputePipeline; 3],
    /// Each cell's nearest depth (`Style::separation`).
    depth_pipeline: wgpu::ComputePipeline,
    /// Glow's extract and the cell depths in one pass (both on).
    pre_pipeline: wgpu::ComputePipeline,
    /// The automatic exposure's metering (`Style::auto_exposure`).
    meter_pipeline: wgpu::ComputePipeline,
    /// The automatic exposure, kept from frame to frame (exposure, metered,
    /// last average).
    meter: wgpu::Buffer,
    /// How far the automatic exposure eases toward the metered one in the
    /// next `encode` (0..1: set from the frame's time step).
    pub ease: f32,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    /// Read-only tables: ramp, glow weights, glyph shapes.
    tables: wgpu::Buffer,
    tables_cap: usize,
    /// Scratch: per-pixel edge data, then two per-cell glow buffers.
    scratch: wgpu::Buffer,
    scratch_cap: usize,
    /// Glyph shape data for the last glyph set (by pointer and size).
    glyph_cache: Option<((usize, usize), Vec<f32>)>,
    cells: wgpu::Buffer,
    /// Two readback buffers, taken in turn (`slot` is this frame's), and
    /// how many cells each holds still to be read, for which view.
    readback: [wgpu::Buffer; 2],
    slot: usize,
    pending: [Option<(usize, Rect)>; 2],
    /// Set when each one's map has completed.
    mapped: [std::sync::Arc<std::sync::atomic::AtomicBool>; 2],
    cells_cap: usize,
    /// Copy the cells for `apply` (off when they are drawn on the GPU).
    pub read_back: bool,
    /// `apply` writes last frame's cells, read while this frame renders,
    /// instead of waiting for this frame's: the CPU never stalls on the
    /// GPU, for one frame of delay in the grid (and nothing on the first).
    pub pipelined: bool,
    /// What the cell buffer's memory was made under (grid size, mode, ramp
    /// and glyph count); `None` = no usable memory.
    memory: Option<(u32, u32, usize, usize, u32)>,
}

fn storage_buf(device: &wgpu::Device, label: &str, bytes: usize, extra: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(16) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | extra,
        mapped_at_creation: false,
    })
}

impl AsciiPass {
    pub(crate) fn take_pipelines(&mut self, fresh: Self) {
        self.pipeline = fresh.pipeline;
        self.edge_pipeline = fresh.edge_pipeline;
        self.glow_pipelines = fresh.glow_pipelines;
        self.depth_pipeline = fresh.depth_pipeline;
        self.pre_pipeline = fresh.pre_pipeline;
        self.meter_pipeline = fresh.meter_pipeline;
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae ascii"),
            source: wgpu::ShaderSource::Wgsl(crate::shaders::source("ascii.wgsl")),
        });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let buf = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae ascii"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex(1),
                tex(2),
                buf(3, true),
                buf(4, false),
                buf(5, false),
                buf(6, false),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ae ascii"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae ascii params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline: make("main"),
            edge_pipeline: make("edges_main"),
            glow_pipelines: [make("glow_extract"), make("glow_blur_x"), make("glow_blur_y")],
            depth_pipeline: make("cell_depth_main"),
            pre_pipeline: make("cell_pre_main"),
            meter_pipeline: make("meter_main"),
            meter: storage_buf(device, "ae ascii meter", 16, wgpu::BufferUsages::COPY_SRC),
            ease: 1.0,
            layout,
            params,
            tables: storage_buf(device, "ae ascii tables", 1024 * 4, wgpu::BufferUsages::empty()),
            tables_cap: 1024,
            scratch: storage_buf(device, "ae ascii scratch", 16, wgpu::BufferUsages::empty()),
            scratch_cap: 1,
            glyph_cache: None,
            read_back: true,
            cells: storage_buf(device, "ae ascii cells", 16, wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::VERTEX),
            readback: [readback_buf(device, 16), readback_buf(device, 16)],
            slot: 0,
            pending: [None; 2],
            mapped: Default::default(),
            pipelined: false,
            cells_cap: 1,
            memory: None,
        }
    }

    /// Glyph shape data for the shader (cached per glyph set); `None` if
    /// the set's sample grid is too big for the shader.
    fn glyph_data(&mut self, set: &Arc<GlyphSet>) -> Option<&[f32]> {
        if set.sx * set.sy > MAX_SAMPLES {
            return None;
        }
        let key = (Arc::as_ptr(set) as usize, set.len());
        if self.glyph_cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let mut data: Vec<f32> = vec![set.sx as f32, set.sy as f32, set.max_mean(), 0.0];
            for (ch, cov, mean) in set.entries() {
                data.push(f32::from_bits(ch as u32));
                data.push(mean);
                data.extend_from_slice(cov);
            }
            self.glyph_cache = Some((key, data));
        }
        self.glyph_cache.as_ref().map(|(_, d)| d.as_slice())
    }

    /// Record the pass; returns the number of cells it will produce. With
    /// `remember`, cells keep last frame's choices as `style.stability`
    /// says (when the last frame was made under the same conditions).
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        normal: &wgpu::TextureView,
        raster_size: (u32, u32),
        pixel_aspect: f32,
        view: Rect,
        style: &Style,
        remember: bool,
    ) -> usize {
        let (cols, rows) = (view.w.max(0) as u32, view.h.max(0) as u32);
        let n = (cols * rows) as usize;
        if n == 0 {
            return 0;
        }
        let sx = (raster_size.0 / cols).max(1);
        let sy = (raster_size.1 / rows).max(1);
        // Tables: ramp | glow weights | glyph shapes.
        let mut tables: Vec<f32> = style.ramp.iter().map(|&c| f32::from_bits(c as u32)).collect();
        let ramp_len = tables.len() as u32;
        let cell_aspect = pixel_aspect * sx as f32 / sy as f32;
        let glow_off = tables.len() as u32;
        let (glow, glow_k) = match style.glow {
            // Same kernels as the CPU: round on screen, so wider in columns.
            Some(g) => {
                let kx = ascii::glow_kernel(g.radius / cell_aspect.max(1e-3));
                let ky = ascii::glow_kernel(g.radius);
                let k = [(kx.len() / 2) as u32, (ky.len() / 2) as u32, 0, 0];
                tables.extend(kx);
                tables.extend(ky);
                ([g.threshold, g.strength, g.background, 1.0], k)
            }
            None => ([0.0; 4], [0; 4]),
        };
        let glyph_off = tables.len() as u32;
        let mut mode = style.mode;
        let mut glyph_count = 0;
        if mode == Mode::Shapes {
            match style.glyphs.as_ref().and_then(|g| self.glyph_data(g).map(|d| (g.len(), d.to_vec()))) {
                Some((count, data)) => {
                    glyph_count = count as u32;
                    tables.extend(data);
                }
                None => mode = Mode::Ramp,
            }
        }
        if tables.is_empty() {
            tables.push(0.0);
        }
        if tables.len() > self.tables_cap {
            self.tables_cap = tables.len().next_power_of_two();
            self.tables = storage_buf(device, "ae ascii tables", self.tables_cap * 4, wgpu::BufferUsages::empty());
        }
        queue.write_buffer(&self.tables, 0, bytemuck::cast_slice(&tables));
        // Scratch: edge data (edges mode) | glow a | glow b (glow on).
        let pixels = (raster_size.0 * raster_size.1) as usize;
        let edge_len = if mode == Mode::Edges { pixels } else { 0 };
        let glow_len = if style.glow.is_some() { n } else { 0 };
        let (glow_a, glow_b) = (edge_len as u32, (edge_len + glow_len) as u32);
        // Then each cell's nearest depth (separation on).
        let depth_off = edge_len + 2 * glow_len;
        let depth_len = if style.separation > 0.0 { n } else { 0 };
        let scratch_len = (depth_off + depth_len).max(1);
        if scratch_len > self.scratch_cap {
            self.scratch_cap = scratch_len.next_power_of_two();
            self.scratch = storage_buf(device, "ae ascii scratch", self.scratch_cap * 16, wgpu::BufferUsages::empty());
        }
        let (color_style, mono) = match style.color {
            ColorStyle::Full => (0u32, Rgba::WHITE),
            ColorStyle::Mono(c) => (1, c),
            ColorStyle::Gray => (2, Rgba::WHITE),
        };
        let (bg_kind, shade) = match style.background {
            Background::Keep => (0u32, 0.0),
            Background::Solid(_) => (1, 0.0),
            Background::Shade(k) => (2, k),
        };
        let flags = (style.dither as u32) | (color_style << 1) | (bg_kind << 3);
        // Memory is usable only if last frame was made the same way and the
        // cell buffer survived (it is reallocated below when it grows).
        let key = (cols, rows, mode.index(), style.ramp.len(), glyph_count);
        let stability = style.stability.filter(|_| remember);
        let valid = stability.is_some() && self.memory == Some(key) && n <= self.cells_cap;
        self.memory = Some(key);
        let stab = match stability {
            Some(st) => [st.margin.clamp(0.0, 0.9), st.release, if valid { 1.0 } else { 0.0 }, style.shoulder],
            None => [0.0, 0.0, 0.0, style.shoulder],
        };
        let edge = style.edge_color.map_or([0.0; 4], |c| [c.r as f32, c.g as f32, c.b as f32, 1.0]);
        let params = Params {
            view: [view.x, view.y, cols as i32, rows as i32],
            sub: [sx, sy, mode.index() as u32, flags],
            f0: [style.exposure, style.gamma, style.edge_threshold, style.edge_fill],
            f1: [style.min_coverage, style.dot_threshold, style.shape_contrast, pixel_aspect],
            mono: [mono.r as f32, mono.g as f32, mono.b as f32, shade],
            edge,
            counts: [ramp_len, raster_size.0, raster_size.1, glyph_count],
            edge_glyphs: style.edge_glyphs.map(|c| c as u32),
            glow,
            glow_k,
            offs: [glow_off, glyph_off, glow_a, glow_b],
            stab,
            look: [style.scatter, style.saturation, style.shade, style.separation],
            look2: [style.outline, depth_off as f32, style.figure_pale, style.figure_floor],
            auto: style.auto_exposure.map_or([0.0; 4], |a| [1.0, a.key, a.min, a.max]),
            auto2: [self.ease.clamp(0.0, 1.0), 0.0, 0.0, 0.0],
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        if n > self.cells_cap {
            self.cells_cap = n.next_power_of_two();
            let bytes = self.cells_cap * std::mem::size_of::<CellOut>();
            self.cells =
                storage_buf(device, "ae ascii cells", bytes, wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::VERTEX);
            self.readback = [readback_buf(device, bytes as u64), readback_buf(device, bytes as u64)];
            self.pending = [None; 2];
        }
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae ascii"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(color) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(normal) },
                wgpu::BindGroupEntry { binding: 3, resource: self.tables.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: self.cells.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: self.scratch.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: self.meter.as_entire_binding() },
            ],
        });
        {
            let mut pass = encoder
                .begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ae ascii"), timestamp_writes: None });
            pass.set_bind_group(0, &bind, &[]);
            if style.auto_exposure.is_some() {
                pass.set_pipeline(&self.meter_pipeline);
                pass.dispatch_workgroups(1, 1, 1);
            }
            if mode == Mode::Edges {
                pass.set_pipeline(&self.edge_pipeline);
                pass.dispatch_workgroups(raster_size.0.div_ceil(8), raster_size.1.div_ceil(8), 1);
            }
            let (glow, depth) = (style.glow.is_some(), style.separation > 0.0);
            if glow && depth {
                // One read of the frame for both.
                for p in [&self.pre_pipeline, &self.glow_pipelines[1], &self.glow_pipelines[2]] {
                    pass.set_pipeline(p);
                    pass.dispatch_workgroups(cols.div_ceil(8), rows.div_ceil(8), 1);
                }
            } else if glow {
                for p in &self.glow_pipelines {
                    pass.set_pipeline(p);
                    pass.dispatch_workgroups(cols.div_ceil(8), rows.div_ceil(8), 1);
                }
            }
            if depth && !glow {
                pass.set_pipeline(&self.depth_pipeline);
                pass.dispatch_workgroups(cols.div_ceil(8), rows.div_ceil(8), 1);
            }
            pass.set_pipeline(&self.pipeline);
            pass.dispatch_workgroups(cols.div_ceil(8), rows.div_ceil(8), 1);
        }
        if self.read_back {
            let bytes = (n * std::mem::size_of::<CellOut>()) as u64;
            // (Still mapped from a pipelined frame never read: let it go.)
            if self.pending[self.slot].take().is_some() {
                self.readback[self.slot].unmap();
            }
            encoder.copy_buffer_to_buffer(&self.cells, 0, &self.readback[self.slot], 0, bytes);
        }
        n
    }

    /// The automatic exposure now and the log-average brightness it was
    /// metered from (`None` before any metering). Waits for the GPU: for
    /// tests and tools, not every frame.
    pub fn exposure(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<(f32, f32)> {
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae ascii meter readback"),
            size: 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_buffer_to_buffer(&self.meter, 0, &read, 0, 16);
        queue.submit([encoder.finish()]);
        read.map_async(wgpu::MapMode::Read, .., |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let v: [f32; 4] = bytemuck::cast_slice(&read.get_mapped_range(..).ok()?)[..4].try_into().ok()?;
        (v[1] > 0.5).then_some((v[0], v[2]))
    }

    /// The cells the last `encode` writes (also a vertex buffer).
    pub fn cells(&self) -> &wgpu::Buffer {
        &self.cells
    }

    /// After submit: read the cells and write them into `grid` at `view`
    /// (with `pipelined`, last frame's).
    pub fn apply(
        &mut self,
        device: &wgpu::Device,
        n: usize,
        grid: &mut Grid,
        view: Rect,
        style: &Style,
    ) -> Result<(), String> {
        if let Background::Solid(bg) = style.background {
            grid.fill(view, Cell::new(' ', Rgba::WHITE, bg));
        }
        let this = self.slot;
        let (read, n) = if self.pipelined {
            // This frame's copy is mapped when the GPU gets to it; last
            // frame's was asked for then and is ready (or nearly) now.
            if n > 0 {
                let bytes = (n * std::mem::size_of::<CellOut>()) as u64;
                let done = self.mapped[this].clone();
                done.store(false, std::sync::atomic::Ordering::Release);
                self.readback[this].map_async(wgpu::MapMode::Read, ..bytes, move |_| {
                    done.store(true, std::sync::atomic::Ordering::Release)
                });
                self.pending[this] = Some((n, view));
            }
            self.slot = 1 - this;
            let last = 1 - this;
            let Some((m, made_for)) = self.pending[last].take() else { return Ok(()) };
            // Wait only for last frame's copy (normally done): not for the
            // frame just submitted, as a full wait would.
            while !self.mapped[last].load(std::sync::atomic::Ordering::Acquire) {
                device.poll(wgpu::PollType::Poll).map_err(|e| e.to_string())?;
                if !self.mapped[last].load(std::sync::atomic::Ordering::Acquire) {
                    std::thread::yield_now();
                }
            }
            // Made for another view (a resize): its rows don't fit this one.
            if made_for != view {
                self.readback[last].unmap();
                return Ok(());
            }
            (last, m)
        } else {
            // Reads left from pipelined frames are for frames gone by: drop
            // them, or pipelining switched back on would show one.
            for k in 0..2 {
                if self.pending[k].take().is_some() {
                    self.readback[k].unmap();
                }
            }
            if n == 0 {
                return Ok(());
            }
            let bytes = (n * std::mem::size_of::<CellOut>()) as u64;
            self.readback[this].map_async(wgpu::MapMode::Read, ..bytes, |_| {});
            device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
            (this, n)
        };
        let bytes = (n * std::mem::size_of::<CellOut>()) as u64;
        {
            let data = self.readback[read].get_mapped_range(..bytes).map_err(|e| e.to_string())?;
            let cells: &[CellOut] = bytemuck::cast_slice(&data);
            let cols = view.w.max(1) as usize;
            let unpack = |v: u32| Rgba::new(v as u8, (v >> 8) as u8, (v >> 16) as u8, (v >> 24) as u8);
            for (i, c) in cells.iter().enumerate() {
                let p = view.pos() + Point::new((i % cols) as i32, (i / cols) as i32);
                if c.flags & 1 != 0 {
                    grid.put(p, char::from_u32(c.glyph).unwrap_or(' '), unpack(c.fg), unpack(c.bg));
                }
                if style.glow.is_some() {
                    ascii::add_glow_bg(grid, p, unpack(c.tint));
                }
            }
        }
        self.readback[read].unmap();
        Ok(())
    }
}

fn readback_buf(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ae ascii readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    })
}
