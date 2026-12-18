//! GPU particles: flames, embers, sparks, smoke, fireflies, snow, in
//! glyphs. Each of `count` slots lives, dies and is born again at its
//! emitter; a compute pass moves them (speed, gravity or buoyancy, drag,
//! swirl, the same wind as the grass) and writes them straight into a
//! glyph sprite batch, drawn with any [`SpriteStyle`]. Thousands cost
//! next to nothing on the CPU.
//!
//! ```ignore
//! let fire = gpu.add_particles(&ParticleEmitter::flame(Vec3::ZERO));
//! // each frame (move the emitter with `set_particles` if it moves):
//! gpu.draw_particles(fire, &SpriteStyle::glow(spark_set));
//! ```

use std::f32::consts::PI;

use ae_raster::glam::Vec3;
use bytemuck::{Pod, Zeroable};

use crate::sprites::SpriteSource;
use crate::{GlyphSprite, Gpu3D, SpriteBatch, SpriteLod, SpriteStyle};

/// Where particles are born.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum EmitShape {
    /// At the emitter's position.
    Point,
    /// Anywhere in a ball of this radius.
    Sphere(f32),
    /// On a flat (horizontal) disc of this radius.
    Disc(f32),
    /// In a box of these half sizes.
    Box(Vec3),
}

/// How a particle system emits and moves. Ranges are (min, max), picked
/// per particle; colors and sizes go from birth to death.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ParticleEmitter {
    /// Particles alive at once (fixed when the system is made). With
    /// `looping`, each slot is reborn as it dies: about `count / life`
    /// are born a second.
    pub count: u32,
    /// Where it emits from (world).
    pub pos: Vec3,
    /// The space around `pos` they are born in.
    pub shape: EmitShape,
    /// Launch direction, and the cone around it (half angle in radians:
    /// 0 = straight, PI = every way).
    pub dir: Vec3,
    /// See `dir`.
    pub spread: f32,
    /// Launch speed (units a second).
    pub speed: (f32, f32),
    /// Lifetime (seconds).
    pub life: (f32, f32),
    /// Acceleration: down for falling sparks, up for rising flames.
    pub gravity: Vec3,
    /// Slowing down, per second.
    pub drag: f32,
    /// How much the wind carries them (as it bends the grass: 1 = alike).
    pub wind: f32,
    /// Random swirling.
    pub turbulence: f32,
    /// Size (glyph height) at birth and at death.
    pub size: (f32, f32),
    /// Color at birth, mid-life and death (above 1 glows with bloom).
    pub colors: [Vec3; 3],
    /// Glyphs over the life: the set's first `glyphs` glyphs in order
    /// (e.g. `*+.` for a cooling spark); 0 = a random glyph each.
    pub glyphs: u32,
    /// Brightness flicker (0 = steady).
    pub flicker: f32,
    /// Keep emitting; otherwise particles are born only by
    /// [`Gpu3D::burst_particles`].
    pub looping: bool,
}

impl Default for ParticleEmitter {
    fn default() -> Self {
        Self {
            count: 256,
            pos: Vec3::ZERO,
            shape: EmitShape::Point,
            dir: Vec3::Y,
            spread: 0.3,
            speed: (0.5, 1.0),
            life: (1.0, 2.0),
            gravity: Vec3::ZERO,
            drag: 0.5,
            wind: 0.0,
            turbulence: 0.0,
            size: (0.1, 0.05),
            colors: [Vec3::ONE; 3],
            glyphs: 0,
            flicker: 0.0,
            looping: true,
        }
    }
}

impl ParticleEmitter {
    /// A campfire's flames: rising, swirling, yellow cooling to deep red.
    pub fn flame(pos: Vec3) -> Self {
        Self {
            // Few enough, small enough and not so bright that where they
            // overlap the core stays yellow and orange, not a white blob
            // that hides what stands behind the fire; tongues narrowing to
            // tips as they rise.
            count: 380,
            pos,
            shape: EmitShape::Disc(0.16),
            spread: 0.15,
            speed: (0.6, 1.3),
            life: (0.45, 0.9),
            gravity: Vec3::Y * 2.6,
            drag: 1.2,
            wind: 0.6,
            turbulence: 2.5,
            size: (0.15, 0.035),
            colors: [Vec3::new(1.9, 1.35, 0.45), Vec3::new(1.6, 0.55, 0.12), Vec3::new(0.45, 0.06, 0.02)],
            glyphs: 3,
            flicker: 0.25,
            ..Self::default()
        }
    }

    /// Embers drifting up from a fire, carried by the wind, cooling.
    pub fn embers(pos: Vec3) -> Self {
        Self {
            count: 160,
            pos,
            shape: EmitShape::Disc(0.3),
            spread: 0.5,
            speed: (0.6, 1.6),
            life: (1.5, 3.5),
            gravity: Vec3::Y * 0.4,
            drag: 0.6,
            wind: 1.2,
            turbulence: 1.5,
            size: (0.07, 0.03),
            colors: [Vec3::new(2.8, 1.6, 0.5), Vec3::new(1.8, 0.5, 0.1), Vec3::new(0.4, 0.05, 0.02)],
            glyphs: 3,
            flicker: 0.4,
            ..Self::default()
        }
    }

    /// Fireflies wandering over a patch of ground, blinking.
    pub fn fireflies(center: Vec3, half: Vec3) -> Self {
        Self {
            count: 120,
            pos: center,
            shape: EmitShape::Box(half),
            spread: PI,
            speed: (0.05, 0.25),
            life: (4.0, 9.0),
            drag: 0.2,
            wind: 0.3,
            turbulence: 0.8,
            size: (0.06, 0.06),
            colors: [Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.6, 2.2, 0.6), Vec3::new(0.0, 0.0, 0.0)],
            flicker: 0.6,
            ..Self::default()
        }
    }

    /// A small puff of dust where a foot lands (one-off: fire it with
    /// [`Gpu3D::burst_particles`]); low, spreading, settling.
    pub fn dust(pos: Vec3) -> Self {
        Self {
            count: 20,
            pos: pos + Vec3::Y * 0.02,
            shape: EmitShape::Disc(0.06),
            spread: 1.3,
            speed: (0.2, 0.6),
            life: (0.35, 0.8),
            gravity: Vec3::Y * -0.6,
            drag: 4.0,
            wind: 0.5,
            size: (0.05, 0.09),
            colors: [Vec3::new(0.42, 0.38, 0.3), Vec3::new(0.3, 0.27, 0.22), Vec3::new(0.0, 0.0, 0.0)],
            glyphs: 3,
            looping: false,
            ..Self::default()
        }
    }

    /// A one-off spray of sparks (fire it with [`Gpu3D::burst_particles`]).
    pub fn sparks(pos: Vec3) -> Self {
        Self {
            count: 200,
            pos,
            spread: 0.9,
            speed: (1.5, 4.0),
            life: (0.4, 1.0),
            gravity: Vec3::Y * -9.0,
            drag: 1.2,
            size: (0.08, 0.03),
            colors: [Vec3::new(3.0, 2.6, 1.4), Vec3::new(2.5, 1.0, 0.25), Vec3::new(0.5, 0.1, 0.02)],
            glyphs: 3,
            flicker: 0.2,
            looping: false,
            ..Self::default()
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EmitterRaw {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
    f: [f32; 4],
    c0: [f32; 4],
    c1: [f32; 4],
    c2: [f32; 4],
    h: [f32; 4],
}

impl EmitterRaw {
    fn new(e: &ParticleEmitter, count: u32, dt: f32, burst: bool, seed: u32) -> Self {
        let (kind, s) = match e.shape {
            EmitShape::Point => (0.0, Vec3::ZERO),
            EmitShape::Sphere(r) => (1.0, Vec3::splat(r)),
            EmitShape::Disc(r) => (2.0, Vec3::splat(r)),
            EmitShape::Box(h) => (3.0, h),
        };
        let col = |c: Vec3, w: f32| [c.x, c.y, c.z, w];
        Self {
            a: [e.pos.x, e.pos.y, e.pos.z, count as f32],
            b: [e.dir.x, e.dir.y, e.dir.z, e.spread],
            c: [kind, s.x, s.y, s.z],
            d: [e.speed.0, e.speed.1, e.life.0, e.life.1],
            e: [e.gravity.x, e.gravity.y, e.gravity.z, e.drag],
            f: [e.wind, e.turbulence, e.size.0, e.size.1],
            c0: col(e.colors[0], e.glyphs as f32),
            c1: col(e.colors[1], e.flicker),
            c2: col(e.colors[2], if e.looping { 1.0 } else { 0.0 }),
            h: [dt, if burst { 1.0 } else { 0.0 }, (seed % 65536) as f32, 0.0],
        }
    }
}

/// A particle system on the GPU (see [`Gpu3D::add_particles`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Particles(pub(crate) u32);

pub(crate) struct ParticleSystem {
    emitter: ParticleEmitter,
    count: u32,
    batch: SpriteBatch,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    /// Last stepped at (scene time), whether stepped this frame, and a
    /// burst waiting for the next step.
    last: Option<f32>,
    stepped: bool,
    burst: bool,
}

pub(crate) struct ParticlePass {
    pipe: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    globals: wgpu::BindGroup,
    /// (`None` once freed; ids aren't reused.)
    pub(crate) systems: Vec<Option<ParticleSystem>>,
    frame: u32,
}

impl ParticlePass {
    pub(crate) fn take_pipeline(&mut self, fresh: Self) {
        self.pipe = fresh.pipe;
    }

    pub(crate) fn new(device: &wgpu::Device, globals: &wgpu::Buffer) -> Self {
        let src = format!(
            "{}\n{}\n{}",
            crate::shaders::source("scene.wgsl"),
            crate::shaders::source("sprites.wgsl"),
            crate::shaders::source("particles.wgsl")
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ae particles"),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let storage = wgpu::BufferBindingType::Storage { read_only: false };
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae particle globals"),
            entries: &[entry(0, wgpu::BufferBindingType::Uniform)],
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae particles"),
            entries: &[entry(10, wgpu::BufferBindingType::Uniform), entry(11, storage), entry(12, storage)],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ae particles"),
            bind_group_layouts: &[Some(&globals_layout), Some(&layout)],
            immediate_size: 0,
        });
        let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("ae particles"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("cs_particles"),
            compilation_options: Default::default(),
            cache: None,
        });
        let globals = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae particle globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
        });
        Self { pipe, layout, globals, systems: Vec::new(), frame: 0 }
    }

    pub(crate) fn begin(&mut self) {
        self.systems.iter_mut().flatten().for_each(|s| s.stepped = false);
    }

    /// Write the uniforms of the systems stepped this frame.
    pub(crate) fn upload(&mut self, queue: &wgpu::Queue, time: f32) {
        self.frame = self.frame.wrapping_add(1);
        for s in self.systems.iter_mut().flatten().filter(|s| s.stepped) {
            let dt = s.last.map_or(0.0, |l| (time - l).clamp(0.0, 0.1));
            s.last = Some(time);
            let raw = EmitterRaw::new(&s.emitter, s.count, dt, s.burst, self.frame);
            s.burst = false;
            queue.write_buffer(&s.uniform, 0, bytemuck::bytes_of(&raw));
        }
    }

    pub(crate) fn encode(&self, encoder: &mut wgpu::CommandEncoder) {
        if !self.systems.iter().flatten().any(|s| s.stepped) {
            return;
        }
        let mut pass = encoder
            .begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ae particles"), timestamp_writes: None });
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, &self.globals, &[]);
        for s in self.systems.iter().flatten().filter(|s| s.stepped) {
            pass.set_bind_group(1, &s.bind, &[]);
            pass.dispatch_workgroups(s.count.div_ceil(64), 1, 1);
        }
    }
}

impl Gpu3D {
    /// Make a particle system. Looping ones start staggered (they fill in
    /// over one lifetime); others wait for [`Gpu3D::burst_particles`].
    pub fn add_particles(&mut self, emitter: &ParticleEmitter) -> Particles {
        use wgpu::util::DeviceExt;
        let count = emitter.count.max(1);
        // Every slot starts unborn, its birth spread over one lifetime.
        let mut seed = 0x9E37_79B9u32;
        let mut rand = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / 16_777_216.0
        };
        let state: Vec<[f32; 4]> = (0..count)
            .flat_map(|_| {
                let age = if emitter.looping { -rand() * emitter.life.1.max(1e-3) } else { f32::MAX };
                [[0.0, 0.0, 0.0, age], [0.0, 0.0, 0.0, 1.0], [0.0, rand(), 0.0, 0.0]]
            })
            .collect();
        let state_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ae particle state"),
            contents: bytemuck::cast_slice(&state),
            usage: wgpu::BufferUsages::STORAGE,
        });
        // Unborn sprites draw nothing (size 0) until the first step.
        let batch = self.upload_sprites(&vec![GlyphSprite::new(Vec3::ZERO, 0.0, Vec3::ZERO); count as usize]);
        let pass = self.particle_pass.get_or_insert_with(|| ParticlePass::new(&self.device, &self.globals));
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ae particle emitter"),
            size: std::mem::size_of::<EmitterRaw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae particles"),
            layout: &pass.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 10, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 11, resource: state_buf.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: self.sprite_batches[batch.0 as usize]
                        .as_ref()
                        .expect("a batch just uploaded")
                        .0
                        .as_entire_binding(),
                },
            ],
        });
        pass.systems.push(Some(ParticleSystem {
            emitter: *emitter,
            count,
            batch,
            uniform,
            bind,
            last: None,
            stepped: false,
            burst: false,
        }));
        Particles(pass.systems.len() as u32 - 1)
    }

    /// Free a particle system's GPU memory (its id draws nothing after).
    pub fn free_particles(&mut self, id: Particles) {
        let freed = self.particle_pass.as_mut().and_then(|p| p.systems.get_mut(id.0 as usize)?.take());
        if let Some(s) = freed {
            self.free_sprites(s.batch);
        }
    }

    /// Change a system's emitter (move it, change its colors or rate of
    /// fire); its `count` stays the one it was made with.
    pub fn set_particles(&mut self, id: Particles, emitter: &ParticleEmitter) {
        if let Some(s) = self.particle_pass.as_mut().and_then(|p| p.systems.get_mut(id.0 as usize)?.as_mut()) {
            s.emitter = *emitter;
        }
    }

    /// Every particle of the system is born at its next step.
    pub fn burst_particles(&mut self, id: Particles) {
        if let Some(s) = self.particle_pass.as_mut().and_then(|p| p.systems.get_mut(id.0 as usize)?.as_mut()) {
            s.burst = true;
        }
    }

    /// Step a system (by the time since it was last drawn: `Gpu3D::time`)
    /// and draw it. Systems not drawn are frozen. With a
    /// [`SpriteStyle::lod`], only the share it keeps at the emitter's
    /// distance is drawn (all are still stepped), the same particles each
    /// frame: how a [`crate::SpriteBudget`] thins particles.
    pub fn draw_particles(&mut self, id: Particles, style: &SpriteStyle) {
        let Some(s) = self.particle_pass.as_mut().and_then(|p| p.systems.get_mut(id.0 as usize)?.as_mut()) else {
            return;
        };
        s.stepped = true;
        let (batch, count, at) = (s.batch, s.count, s.emitter.pos);
        // A level of detail draws the first of the particles (their slots
        // stay put, so the same ones stay drawn), not a thinning by place:
        // particles move, and a share by place would flicker.
        let count = match style.lod {
            Some(lod) => particles_kept(count, &lod, at.distance(self.camera.position)),
            None => count,
        };
        let style = SpriteStyle { lod: None, ..*style };
        if count > 0 && self.push_sprite_style(&style, 0, count) {
            self.stats.sprites += count as usize;
            self.push_sprite_draw(SpriteSource::Batch { batch, first: 0 }, count);
        }
    }

    /// A particle system's emitter position and particle count.
    pub(crate) fn particle_source(&self, id: Particles) -> Option<(Vec3, u32)> {
        let s = self.particle_pass.as_ref()?.systems.get(id.0 as usize)?.as_ref()?;
        Some((s.emitter.pos, s.count))
    }
}

/// How many of `count` particles `lod` keeps with the emitter `d` away.
pub(crate) fn particles_kept(count: u32, lod: &SpriteLod, d: f32) -> u32 {
    ((count as f32 * lod.keep(d)).ceil() as u32).min(count)
}
