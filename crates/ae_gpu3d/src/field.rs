//! Ground field: a grid laid over the ground holding fluid-like layers
//! that grass, water and soft ground read, instead of each blade, vertex
//! and pixel working everything out alone. All layers share the grid, the
//! winds and the pushes ([`Gpu3D::push_field`]: a walking figure, a horse,
//! a blast, a thrown stone).
//!
//! - **Grass** (bend): each cell springs toward the winds' gusts plus any
//!   trampling and is coupled to its neighbours, so a push sends a ripple
//!   out across the field; trampled grass recovers. Read by sprites with
//!   [`SpriteStyle::field`].
//! - **Water** (height): the wave equation. Pushes splash rings that
//!   spread and bounce, the winds stir chop, and each wind adds swells
//!   rolling along it. Surfaces with [`FieldSurface::Water`] rise and fall
//!   with it and take their normals from it.
//! - **Soft ground** (dents: snow, sand, mud): pushes press dents that
//!   slowly fill and slump. [`FieldSurface::Soft`] surfaces sink there.
//! - **Light**: all point lights summed per cell once a frame. Grass and
//!   materials with [`ae_raster::Material::field_lit`] read one texel,
//!   however many fireflies, embers or torches there are.
//!
//! The field is a square of `size` world units at `height`, centred on
//! `center` (snapped to whole cells). Move `center` with the camera or the
//! player: the simulation scrolls along and keeps its state. On hills, give
//! it the ground's [`Heightmap`] ([`Gpu3D::set_terrain`]): light is then
//! taken on the slopes, facing the way they face.
//!
//! [`Gpu3D::push_field`]: crate::Gpu3D::push_field
//! [`Gpu3D::set_terrain`]: crate::Gpu3D::set_terrain
//! [`Heightmap`]: ae_raster::Heightmap
//! [`SpriteStyle::field`]: crate::SpriteStyle::field
//! [`FieldSurface::Water`]: ae_raster::FieldSurface::Water
//! [`FieldSurface::Soft`]: ae_raster::FieldSurface::Soft

use ae_raster::Heightmap;
use ae_raster::glam::Vec2;
use bytemuck::{Pod, Zeroable};

/// Most pushes per frame (more are dropped).
pub const MAX_FIELD_PUSHES: usize = 32;

/// The ground field's placement and its layers' behaviour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundField {
    /// World xz the field is centred on (snapped to whole cells).
    pub center: Vec2,
    /// Side length in world units.
    pub size: f32,
    /// Cells per side (the grid's detail: 256 over 28 units ≈ 11 cm).
    pub resolution: u32,
    /// Ground height (world y) the field lies at (where its light is taken).
    pub height: f32,
    /// Height above the ground where grass takes its light.
    pub grass_light_height: f32,
    /// How grass moves.
    pub grass: GrassLayer,
    /// How water moves.
    pub water: WaterLayer,
    /// How soft ground (snow, sand) takes prints.
    pub soft: SoftLayer,
}

/// How grass bends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassLayer {
    /// Spring pull back toward the wind (higher = stiffer grass).
    pub stiffness: f32,
    /// Damping of the sway (higher = settles sooner, fewer overshoots).
    pub damping: f32,
    /// How strongly cells pull their neighbours along (ripples).
    pub spread: f32,
    /// How fast trampled grass stands back up (per second; 0.35 ≈ 3 s).
    pub recovery: f32,
    /// How much the winds' gusts lean the grass.
    pub wind_gain: f32,
    /// Most lean (horizontal offset per unit of height).
    pub max_lean: f32,
}

impl Default for GrassLayer {
    fn default() -> Self {
        Self { stiffness: 30.0, damping: 4.0, spread: 40.0, recovery: 0.35, wind_gain: 1.0, max_lean: 0.9 }
    }
}

/// How water moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterLayer {
    /// Speed of ripples (world units per second; kept below what the
    /// grid can carry at the frame rate).
    pub wave_speed: f32,
    /// How fast ripples die out (per second).
    pub damping: f32,
    /// Depth a push presses per second of strength (splashes, wakes).
    pub splash: f32,
    /// Swell height per unit of wind strength (each wind rolls its own
    /// swells along it, a wavelength apart).
    pub swell: f32,
    /// Choppiness the gusts stir into the surface.
    pub chop: f32,
    /// Highest crest and deepest trough (world units): a hard limit, so no
    /// push, however strong, tears the surface apart (crests that reach it
    /// stop dead, like water breaking).
    pub max_height: f32,
}

impl Default for WaterLayer {
    fn default() -> Self {
        Self { wave_speed: 1.6, damping: 0.5, splash: 0.25, swell: 0.08, chop: 0.08, max_height: 0.25 }
    }
}

/// How soft ground (snow, sand, mud) takes and loses dents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftLayer {
    /// Dent (0..1 of the surface's depth) pressed per second of strength.
    pub press: f32,
    /// How fast dents fill back in (per second; 0 = they stay).
    pub fill: f32,
    /// How fast dents slump into their neighbours (softens edges).
    pub slump: f32,
}

impl Default for SoftLayer {
    fn default() -> Self {
        Self { press: 1.0, fill: 0.03, slump: 0.6 }
    }
}

impl Default for GroundField {
    fn default() -> Self {
        Self {
            center: Vec2::ZERO,
            size: 32.0,
            resolution: 256,
            height: 0.0,
            grass_light_height: 0.15,
            grass: GrassLayer::default(),
            water: WaterLayer::default(),
            soft: SoftLayer::default(),
        }
    }
}

impl GroundField {
    /// Cells per side as simulated: `resolution` kept within 8..=2048.
    pub fn cells(&self) -> u32 {
        self.resolution.clamp(8, 2048)
    }

    /// World size of one cell.
    pub fn cell(&self) -> f32 {
        self.size.max(1e-3) / self.cells() as f32
    }

    /// The corner (min x, min z) with the center snapped to whole cells.
    pub(crate) fn origin(&self) -> Vec2 {
        let cell = self.cell();
        (self.center / cell).round() * cell - Vec2::splat(self.size.max(1e-3) / 2.0)
    }
}

/// Which field layers a push acts on (combine with `|`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FieldLayers(pub u32);

impl FieldLayers {
    /// The grass layer.
    pub const GRASS: Self = Self(1);
    /// The water layer.
    pub const WATER: Self = Self(2);
    /// The soft ground layer.
    pub const SOFT: Self = Self(4);
    /// Every layer.
    pub const ALL: Self = Self(7);
}

impl std::ops::BitOr for FieldLayers {
    type Output = Self;
    fn bitor(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
}

/// A push on the ground field for one frame.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FieldPush {
    /// World xz of the push.
    pub at: Vec2,
    /// How far it reaches (world units).
    pub radius: f32,
    /// Lean added per second at the centre (fades to 0 at the radius).
    pub strength: f32,
    /// `None`: outward from `at` (a foot, a blast); `Some(dir)`: along `dir`
    /// (a gust from a spell, a passing cart).
    pub dir: Option<Vec2>,
    /// The layers it acts on.
    pub layers: FieldLayers,
}

impl FieldPush {
    /// Outward from `at`, on every layer.
    pub fn radial(at: Vec2, radius: f32, strength: f32) -> Self {
        Self { at, radius, strength, dir: None, layers: FieldLayers::ALL }
    }

    /// The same push on these layers only.
    pub fn on(self, layers: FieldLayers) -> Self {
        Self { layers, ..self }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct PushRaw {
    p: [f32; 4],
    d: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct FieldParamsRaw {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
    t: [f32; 4],
    pushes: [PushRaw; MAX_FIELD_PUSHES],
}

const STATE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

fn texture(device: &wgpu::Device, label: &str, n: u32, storage: bool) -> wgpu::TextureView {
    let mut usage = wgpu::TextureUsages::TEXTURE_BINDING;
    if storage {
        usage |= wgpu::TextureUsages::STORAGE_BINDING;
    }
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: STATE_FORMAT,
            usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

/// The field's textures: bend state (ping-pong), trample (ping-pong) and the
/// two light maps.
pub(crate) struct FieldTextures {
    pub resolution: u32,
    pub state: [wgpu::TextureView; 2],
    /// Trample (xy) and soft-ground dents (z).
    pub trample: [wgpu::TextureView; 2],
    /// Water height (x) and its velocity (y).
    pub water: [wgpu::TextureView; 2],
    pub light_grass: wgpu::TextureView,
    pub light_ground: wgpu::TextureView,
    /// Bind groups for the simulation reading state `k`, writing `1 - k`.
    pub io: [wgpu::BindGroup; 2],
    /// Bind group for the light maps.
    pub light_io: wgpu::BindGroup,
}

/// Pipelines and per-frame state of the ground field.
pub(crate) struct FieldPass {
    pub sim: wgpu::ComputePipeline,
    pub light: wgpu::ComputePipeline,
    pub io_layout: wgpu::BindGroupLayout,
    pub light_layout: wgpu::BindGroupLayout,
    pub params: wgpu::Buffer,
    pub textures: Option<FieldTextures>,
    /// Which state texture holds the latest bend.
    pub current: usize,
    /// Origin used last frame (for scrolling) and the time of last frame.
    pub origin: Option<Vec2>,
    pub last_time: Option<f32>,
    pub pushes: Vec<FieldPush>,
    /// Set by `prepare` when a step runs this frame.
    pub step: bool,
    /// Ground heights (R32Float; 1×1 when flat) and their placement:
    /// origin x, z, sample step, samples per side (0 = flat).
    terrain: wgpu::TextureView,
    terrain_info: [f32; 4],
}

fn terrain_texture(device: &wgpu::Device, queue: &wgpu::Queue, n: u32, heights: &[f32]) -> wgpu::TextureView {
    let size = wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ae field terrain"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        tex.as_image_copy(),
        bytemuck::cast_slice(heights),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n * 4), rows_per_image: Some(n) },
        size,
    );
    tex.create_view(&Default::default())
}

impl FieldPass {
    pub(crate) fn take_pipelines(&mut self, fresh: Self) {
        self.sim = fresh.sim;
        self.light = fresh.light;
    }

    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, light_globals: &wgpu::BindGroupLayout) -> Self {
        let src = format!(
            "{}\n{}\n{}",
            crate::shaders::source("scene.wgsl"),
            crate::shaders::source("sprites.wgsl"),
            crate::shaders::source("field.wgsl")
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae ground field"),
            source: wgpu::ShaderSource::Wgsl(src.into()),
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
        let out = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: STATE_FORMAT,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        };
        let params = wgpu::BindGroupLayoutEntry {
            binding: 5,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        // Split in two so each pass stays within 4 storage textures.
        let io_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae ground field sim"),
            entries: &[params, tex(6), tex(7), tex(12), out(8), out(9), out(13)],
        });
        let light_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae ground field light"),
            entries: &[params, out(10), out(11), tex(14)],
        });
        let layout = |io: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ae ground field"),
                bind_group_layouts: &[Some(light_globals), Some(io)],
                immediate_size: 0,
            })
        };
        let pipe = |entry: &str, io: &wgpu::BindGroupLayout| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("ae ground field"),
                layout: Some(&layout(io)),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            sim: pipe("cs_field_sim", &io_layout),
            light: pipe("cs_field_light", &light_layout),
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ae ground field params"),
                size: std::mem::size_of::<FieldParamsRaw>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            io_layout,
            light_layout,
            textures: None,
            current: 0,
            origin: None,
            last_time: None,
            pushes: Vec::new(),
            step: false,
            terrain: terrain_texture(device, queue, 1, &[0.0]),
            terrain_info: [0.0; 4],
        }
    }

    fn light_group(
        &self,
        device: &wgpu::Device,
        grass: &wgpu::TextureView,
        ground: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae ground field light"),
            layout: &self.light_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 5, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(grass) },
                wgpu::BindGroupEntry { binding: 11, resource: wgpu::BindingResource::TextureView(ground) },
                wgpu::BindGroupEntry { binding: 14, resource: wgpu::BindingResource::TextureView(&self.terrain) },
            ],
        })
    }

    /// Take the ground's heights (`None` = flat at the field's `height`).
    pub fn set_terrain(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, terrain: Option<&Heightmap>) {
        match terrain {
            Some(h) => {
                let n = h.resolution.max(2);
                assert_eq!(h.heights.len(), (n * n) as usize, "heightmap: resolution² heights");
                self.terrain = terrain_texture(device, queue, n, &h.heights);
                self.terrain_info = [h.origin.x, h.origin.y, h.step(), n as f32];
            }
            None => {
                self.terrain = terrain_texture(device, queue, 1, &[0.0]);
                self.terrain_info = [0.0; 4];
            }
        }
        if let Some(t) = &self.textures {
            let group = self.light_group(device, &t.light_grass, &t.light_ground);
            self.textures.as_mut().unwrap().light_io = group;
        }
    }

    /// Make sure textures match the field (new ones start calm). Returns
    /// true when they were (re)made: the scene's group 2 must follow.
    pub fn ensure(&mut self, device: &wgpu::Device, field: &GroundField) -> bool {
        let n = field.cells();
        if self.textures.as_ref().is_some_and(|t| t.resolution == n) {
            return false;
        }
        let state = [texture(device, "ae field state", n, true), texture(device, "ae field state", n, true)];
        let trample = [texture(device, "ae field trample", n, true), texture(device, "ae field trample", n, true)];
        let water = [texture(device, "ae field water", n, true), texture(device, "ae field water", n, true)];
        let light_grass = texture(device, "ae field light", n, true);
        let light_ground = texture(device, "ae field light", n, true);
        let io = |k: usize| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ae ground field io"),
                layout: &self.io_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 5, resource: self.params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&state[k]) },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&trample[k]) },
                    wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&state[1 - k]) },
                    wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(&trample[1 - k]) },
                    wgpu::BindGroupEntry { binding: 12, resource: wgpu::BindingResource::TextureView(&water[k]) },
                    wgpu::BindGroupEntry { binding: 13, resource: wgpu::BindingResource::TextureView(&water[1 - k]) },
                ],
            })
        };
        let io = [io(0), io(1)];
        let light_io = self.light_group(device, &light_grass, &light_ground);
        self.textures =
            Some(FieldTextures { resolution: n, state, trample, water, light_grass, light_ground, io, light_io });
        self.current = 0;
        self.origin = None;
        self.last_time = None;
        true
    }

    /// Write this frame's parameters (time step, scroll, pushes).
    pub fn prepare(&mut self, queue: &wgpu::Queue, field: &GroundField, time: f32) {
        let n = self.textures.as_ref().map_or(1, |t| t.resolution);
        let dt = self.last_time.map_or(0.0, |last| (time - last).clamp(0.0, 1.0 / 30.0));
        self.last_time = Some(time);
        let origin = field.origin();
        let shift = self.origin.map_or(Vec2::ZERO, |old| ((origin - old) / field.cell()).round());
        self.origin = Some(origin);
        let mut pushes = [PushRaw::zeroed(); MAX_FIELD_PUSHES];
        let count = self.pushes.len().min(MAX_FIELD_PUSHES);
        for (raw, p) in pushes.iter_mut().zip(&self.pushes) {
            let dir = p.dir.map_or(Vec2::ZERO, |d| d.normalize_or_zero());
            raw.p = [p.at.x, p.at.y, p.radius.max(1e-3), p.strength];
            raw.d = [dir.x, dir.y, if p.dir.is_none() { 1.0 } else { 0.0 }, p.layers.0 as f32];
        }
        self.pushes.clear();
        let (gr, wa, so) = (field.grass, field.water, field.soft);
        // Ripples may not outrun the grid: at most half a cell per step.
        let c = wa.wave_speed.max(0.0).min(if dt > 0.0 { 0.5 * field.cell() / dt } else { f32::MAX });
        let params = FieldParamsRaw {
            a: [dt, shift.x, shift.y, count as f32],
            b: [gr.stiffness, gr.damping, gr.spread, gr.recovery],
            c: [gr.wind_gain, gr.max_lean, n as f32, field.grass_light_height],
            d: [c * c / (field.cell() * field.cell()), wa.damping, wa.splash, wa.chop],
            e: [so.press, so.fill, so.slump, wa.max_height.max(0.0)],
            t: self.terrain_info,
            pushes,
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        self.step = true;
    }

    /// Record the simulation step and the light maps.
    pub fn encode(&mut self, encoder: &mut wgpu::CommandEncoder, light_globals: &wgpu::BindGroup) {
        let Some(t) = &self.textures else { return };
        if !self.step {
            return;
        }
        self.step = false;
        let groups = t.resolution.div_ceil(8);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("ae ground field"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, light_globals, &[]);
        pass.set_bind_group(1, &t.io[self.current], &[]);
        pass.set_pipeline(&self.sim);
        pass.dispatch_workgroups(groups, groups, 1);
        pass.set_bind_group(1, &t.light_io, &[]);
        pass.set_pipeline(&self.light);
        pass.dispatch_workgroups(groups, groups, 1);
        self.current = 1 - self.current;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cells are sized as simulated: a resolution outside 8..=2048 is
    /// clamped for the textures, and the cell size and snapping follow.
    #[test]
    fn cell_size_matches_the_simulated_grid() {
        let f = GroundField { size: 16.0, resolution: 4, ..GroundField::default() };
        assert_eq!(f.cells(), 8);
        assert_eq!(f.cell(), 2.0);
        let f = GroundField { size: 16.0, resolution: 64, ..GroundField::default() };
        assert_eq!((f.cells(), f.cell()), (64, 0.25));
    }
}
