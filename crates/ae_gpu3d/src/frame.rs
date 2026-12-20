//! Rendering a frame: its data sent to the GPU, then its passes (skinning,
//! the ground field, shadows, sprite light, solids, letters, sprites,
//! layer and bloom, fine letters) encoded and submitted, for each way out:
//! a hybrid frame, a layer, a raster or a grid of cells.

use super::*;

impl Gpu3D {
    pub(crate) fn upload_frame(&mut self) {
        let _s = ae_profile::span("gpu3d upload");
        // Near to far, painted surfaces last (in the letters pass only their
        // depth, and the ground lies behind most else): what is hidden is
        // then mostly refused by the depth test before it is shaded. All
        // opaque, so the order changes no pixel. Lanterns at the fire: the
        // solids 11.6 → 10.1 ms with the ground last alone.
        self.draws.sort_unstable_by(|a, b| a.painted.cmp(&b.painted).then(a.near.total_cmp(&b.near)));
        self.upload_sprites_frame();
        if let Some(skin) = &mut self.skin_pass {
            skin.upload(&self.device, &self.queue);
        }
        if let Some(p) = &mut self.particle_pass {
            p.upload(&self.queue, self.time);
        }
        let (near, far) = self.camera.depth_range();
        // Directional lights first (every pixel loops over them), then the
        // point lights, which the clusters pick from.
        let mut lights: Vec<LightRaw> = Vec::new();
        let mut points: Vec<(Vec3, f32)> = Vec::new();
        for l in self.lights.iter().take(MAX_LIGHTS) {
            if let Light::Directional { dir, color } = *l {
                lights.push(LightRaw { a: [dir.x, dir.y, dir.z, 0.0], b: [color.x, color.y, color.z, 0.0] });
            }
        }
        let directional = lights.len();
        for l in self.lights.iter().take(MAX_LIGHTS) {
            if let Light::Point { pos, color, range } = *l {
                lights.push(LightRaw { a: [pos.x, pos.y, pos.z, 1.0], b: [color.x, color.y, color.z, range] });
                points.push((pos, range));
            }
        }
        let grid = clusters::ClusterGrid::new(&self.camera, self.aspect());
        let lists = grid.build(&points, directional as u32);
        self.stats.light_refs = lists.len() - clusters::HEADER;
        self.stats.point_lights = {
            let mut seen = vec![false; points.len()];
            for &l in &lists[clusters::HEADER..] {
                seen[l as usize - directional] = true;
            }
            seen.iter().filter(|&&s| s).count()
        };
        let (cluster, cluster2) = grid.params();
        let eye = self.camera.position;
        // The shadowed light: the first directional one (same as the CPU).
        let sun = self.lights.iter().find_map(|l| match *l {
            Light::Directional { dir, .. } => Some((0usize, dir)),
            _ => None,
        });
        let (light_vp, shadow, shadow2) = match (self.shadow, sun) {
            (Some(s), Some((i, dir))) => {
                let size = s.resolution();
                if self.shadow_target.0 != size {
                    self.shadow_target = make_shadow_target(&self.device, size);
                    self.rebuild_env();
                }
                let off = s.normal_offset * s.texel_world();
                (
                    s.view_proj(dir),
                    [1.0, s.depth_bias(), off, s.strength],
                    [i as f32, size as f32, s.fade.clamp(0.0, 1.0), 0.0],
                )
            }
            _ => (Mat4::IDENTITY, [0.0; 4], [0.0; 4]),
        };
        let (field, field2) = match self.field {
            Some(f) => {
                if self.field_pass.ensure(&self.device, &f) {
                    self.rebuild_env();
                }
                self.field_pass.prepare(&self.queue, &f, self.time);
                let o = f.origin();
                let cells = f.cells() as f32;
                ([o.x, o.y, f.size.max(1e-3), 1.0], [f.height, cells, f.water.swell, 0.0])
            }
            None => {
                self.field_pass.pushes.clear();
                ([0.0; 4], [0.0; 4])
            }
        };
        let (fog, fog2) = match self.fog {
            Some(f) => ([f.color.x, f.color.y, f.color.z, f.density], [f.start, 1.0, 0.0, 0.0]),
            None => ([0.0; 4], [0.0; 4]),
        };
        let globals = Globals {
            view_proj: self.camera.view_proj(self.aspect()).to_cols_array_2d(),
            eye: [eye.x, eye.y, eye.z, 1.0],
            ambient: [self.ambient.x, self.ambient.y, self.ambient.z, directional as f32],
            params: [near, far, self.aspect(), 0.0],
            forward: self.camera.forward().extend(0.0).to_array(),
            light_vp: light_vp.to_cols_array_2d(),
            shadow,
            shadow2,
            fog,
            fog2,
            glyph: [
                if self.glyph_pass { 1.0 } else { 0.0 },
                if self.hybrid_pass { 1.0 } else { 0.0 },
                if self.hybrid_pass { self.painted_light } else { 1.0 },
                if self.hybrid_pass { self.material_hue } else { 0.0 },
            ],
            time: [self.time, self.winds.len().min(MAX_WINDS) as f32, 0.0, 0.0],
            cluster,
            cluster2: [cluster2[0], cluster2[1], 0.0, 0.0],
            field,
            field2,
            rim: [self.rim.x, self.rim.y, self.rim.z, self.figure_shade],
            winds: {
                let mut w = [[0.0; 4]; 2 * MAX_WINDS];
                for (k, wind) in self.winds.iter().take(MAX_WINDS).enumerate() {
                    let d = wind.dir.normalize_or(ae_raster::glam::Vec2::X);
                    w[2 * k] = [d.x, d.y, wind.strength, wind.gust_scale];
                    w[2 * k + 1] = [wind.speed, wind.flutter, wind.waves, wind.wavelength];
                }
                w
            },
        };
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        if !lights.is_empty() {
            self.queue.write_buffer(&self.lights_buf, 0, bytemuck::cast_slice(&lights));
        }
        let mut rebind = false;
        if lists.len() > self.clusters_cap {
            self.clusters_cap = lists.len().next_power_of_two();
            self.clusters_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ae light clusters"),
                size: (self.clusters_cap * 4) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            rebind = true;
        }
        self.queue.write_buffer(&self.clusters_buf, 0, bytemuck::cast_slice(&lists));
        if self.materials.len() > self.materials_cap {
            self.materials_cap = self.materials.len().next_power_of_two();
            self.materials_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ae materials"),
                size: (self.materials_cap * std::mem::size_of::<MaterialRaw>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            rebind = true;
        }
        if !self.materials.is_empty() {
            self.queue.write_buffer(&self.materials_buf, 0, bytemuck::cast_slice(&self.materials));
        }
        if self.instances.len() > self.instances_cap {
            self.instances_cap = self.instances.len().next_power_of_two();
            self.instances_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ae instances"),
                size: (self.instances_cap * std::mem::size_of::<InstanceRaw>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !self.instances.is_empty() {
            self.queue.write_buffer(&self.instances_buf, 0, bytemuck::cast_slice(&self.instances));
        }
        if ae_profile::enabled() {
            // What the frame sends the GPU (`AE_PROFILE` lists them).
            let bytes = std::mem::size_of_val(&self.instances[..])
                + std::mem::size_of_val(&self.materials[..])
                + std::mem::size_of_val(&self.sprite_frame[..])
                + std::mem::size_of_val(&lights[..])
                + std::mem::size_of_val(&lists[..]);
            ae_profile::value("gpu3d upload KB", bytes as f64 / 1024.0);
            ae_profile::value("gpu3d draws", self.draws.len() as f64);
            ae_profile::value("gpu3d sprite draws", self.sprite_draws.len() as f64);
            ae_profile::value("gpu3d instances", self.instances.len() as f64);
        }
        if rebind {
            self.bind = Self::make_bind(
                &self.device,
                &self.bind_layout,
                &self.globals,
                &self.lights_buf,
                &self.materials_buf,
                &self.clusters_buf,
            );
            self.light_globals_bind = light_globals_bind(
                &self.device,
                &self.light_globals_layout,
                &self.globals,
                &self.lights_buf,
                &self.clusters_buf,
            );
        }
    }

    pub(crate) fn upload_sprites_frame(&mut self) {
        if self.sprite_styles.len() > self.sprite_style_cap {
            self.sprite_style_cap = self.sprite_styles.len().next_power_of_two();
            self.sprite_style_buf = sprite_style_buffer(&self.device, self.sprite_style_cap, self.sprite_style_align);
            self.sprite_light_binds.clear();
            self.sprite_bind = sprite_bind(&self.device, &self.sprite_layout, &self.sprite_style_buf);
        }
        if !self.sprite_styles.is_empty() {
            let align = self.sprite_style_align as usize;
            let mut bytes = vec![0u8; self.sprite_styles.len() * align];
            for (i, st) in self.sprite_styles.iter().enumerate() {
                let b = bytemuck::bytes_of(st);
                bytes[i * align..i * align + b.len()].copy_from_slice(b);
            }
            self.queue.write_buffer(&self.sprite_style_buf, 0, &bytes);
        }
        if self.sprite_frame.len() > self.sprite_frame_cap {
            self.sprite_frame_cap = self.sprite_frame.len().next_power_of_two();
            self.sprite_frame_buf = sprite_instance_buffer(&self.device, self.sprite_frame_cap);
            self.sprite_light_binds.remove(&None);
        }
        if self.sprite_lit_total as usize > self.sprite_lit_cap {
            self.sprite_lit_cap = (self.sprite_lit_total as usize).next_power_of_two();
            self.sprite_lit_buf = sprite_lit_buffer(&self.device, self.sprite_lit_cap);
            self.sprite_light_binds.clear();
        }
        if !self.sprite_frame.is_empty() {
            self.queue.write_buffer(&self.sprite_frame_buf, 0, bytemuck::cast_slice(&self.sprite_frame));
        }
    }

    pub(crate) fn draw_sprites_pass(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.sprite_draws.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipe_sprite);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_bind_group(2, self.env_bind(), &[]);
        pass.set_bind_group(3, &self.glyph_atlas.bind, &[]);
        for d in &self.sprite_draws {
            let offset = (d.style as u64 * self.sprite_style_align) as u32;
            pass.set_bind_group(1, &self.sprite_bind, &[offset]);
            let (buf, start, count) = match d.source {
                SpriteSource::Batch { batch, first } => match self.sprite_batch_ref(batch) {
                    Some((buf, _)) => (buf, first, d.count),
                    None => continue,
                },
                SpriteSource::Frame { first, count } => (&self.sprite_frame_buf, first, count),
            };
            let from = start as u64 * SPRITE_STRIDE;
            pass.set_vertex_buffer(0, buf.slice(from..from + count as u64 * SPRITE_STRIDE));
            let lit = d.lit as u64 * SPRITE_LIT_STRIDE;
            pass.set_vertex_buffer(1, self.sprite_lit_buf.slice(lit..lit + count as u64 * SPRITE_LIT_STRIDE));
            pass.draw(0..6, 0..count);
        }
    }

    /// Record the shadow pass (when shadows are on) and the scene pass.
    pub(crate) fn encode_scene(&mut self, encoder: &mut wgpu::CommandEncoder) {
        self.encode_prep(encoder);
        self.encode_main(encoder, Main::All);
        self.mark(encoder, "scene");
    }

    /// Everything before the main pass: skinning, the field, particles,
    /// shadows, sprite light.
    pub(crate) fn encode_prep(&mut self, encoder: &mut wgpu::CommandEncoder) {
        // Skinned meshes bend first: every pass after draws them.
        if let Some(pass) = &self.skin_pass {
            pass.encode(encoder);
            self.mark(encoder, "skinning");
        }
        // The ground field steps first: everything after reads its state.
        if self.field.is_some() {
            self.field_pass.encode(encoder, &self.light_globals_bind);
            self.mark(encoder, "ground field");
        }
        // Particles move before the sprites are lit and drawn.
        if let Some(p) = &self.particle_pass {
            p.encode(encoder);
            self.mark(encoder, "particles");
        }
        if self.shadow.is_some() && self.shadow_target.0 > 1 {
            self.encode_shadow(encoder);
            self.mark(encoder, "shadows");
        }
        if !self.sprite_draws.is_empty() {
            self.encode_sprite_light(encoder);
            self.mark(encoder, "sprite light");
        }
    }

    /// An encoder for a frame's work, timed for the profiler when it's on
    /// (and last frames' times collected).
    pub(crate) fn encoder(&mut self) -> wgpu::CommandEncoder {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if let Some(t) = &mut self.timer {
            t.collect(&self.device);
            t.begin(&mut encoder);
        }
        encoder
    }

    /// The GPU work recorded since the last mark was `name` (profiler).
    pub(crate) fn mark(&mut self, encoder: &mut wgpu::CommandEncoder, name: &'static str) {
        if let Some(t) = &mut self.timer {
            t.mark(encoder, name);
        }
    }

    /// Submits a frame's encoder (its times on their way back).
    pub(crate) fn submit(&mut self, mut encoder: wgpu::CommandEncoder) {
        if let Some(t) = &mut self.timer {
            t.finish(&mut encoder);
        }
        let _s = ae_profile::span("gpu3d submit");
        self.queue.submit([encoder.finish()]);
        if let Some(t) = &mut self.timer {
            t.submitted();
        }
    }

    /// Waits for the GPU times in flight and hands them to the profiler
    /// (benchmarks and tests; a game's times arrive by themselves).
    pub fn flush_timings(&mut self) {
        if let Some(t) = &mut self.timer {
            t.flush(&self.device);
        }
    }

    /// The device can time GPU passes (profiler GPU times).
    pub fn can_time(&self) -> bool {
        self.timer.is_some()
    }

    /// The automatic exposure now and the log-average brightness it was
    /// metered from (`None` before a frame with `Style::auto_exposure`).
    /// Waits for the GPU: for tests and tools.
    pub fn exposure(&self) -> Option<(f32, f32)> {
        self.ascii.exposure(&self.device, &self.queue)
    }

    /// How far the automatic exposure eases this frame: by the time
    /// passed since it last did (at once the first time, or after a jump).
    pub(crate) fn ease_exposure(&mut self, style: &Style) {
        let Some(a) = style.auto_exposure else { return };
        let dt = self.metered_at.map_or(f32::INFINITY, |t| self.time - t);
        self.ascii.ease = if (0.0..1.0).contains(&dt) { 1.0 - (-dt * a.speed.max(0.0)).exp() } else { 1.0 };
        self.metered_at = Some(self.time);
    }

    /// Render the queued scene in two parts: the solids (meshes and models)
    /// become glyphs in `grid`'s fitted view, one per cell, picked by shape
    /// and light (`style`, as [`Gpu3D::render_ascii`]); the sprites (grass
    /// fields, particles, glyph sprites) stay free strokes in the returned
    /// layer, drawn behind the grid, hidden where a solid stands in front
    /// of them. Fit with [`Gpu3D::fit_hybrid`]. Leave the view's cells
    /// transparent (`Background::Keep`) so the strokes show between
    /// letters; where a solid is, the layer is dark under its letters.
    pub fn render_hybrid(&mut self, grid: &mut Grid, style: &Style) -> Result<Layer, String> {
        let _s = ae_profile::span("gpu3d render");
        self.hybrid_pass = true;
        self.upload_frame();
        self.hybrid_pass = false;
        let mut encoder = self.encoder();
        self.encode_prep(&mut encoder);
        self.encode_main(&mut encoder, Main::Solids);
        self.mark(&mut encoder, "solids");
        let letters_view = match self.fine_grid {
            Some((c, r)) => Rect::new(0, 0, c as i32, r as i32),
            None => self.view,
        };
        let fine = self.fine_grid.is_some().then(|| self.letter_glyphs(style)).flatten();
        self.ascii.read_back = self.fine_grid.is_none();
        self.ease_exposure(style);
        let t = self.targets.as_ref().expect("fit_hybrid before rendering");
        let n = self.ascii.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &t.color_view,
            &t.normal_view,
            self.size,
            self.pixel_aspect,
            letters_view,
            style,
            true,
        );
        self.mark(&mut encoder, "letters convert");
        self.ascii.read_back = true;
        let small = self.painted_scale < 0.999 && self.draws.iter().any(|d| d.painted);
        if small {
            let t = self.targets.as_ref().unwrap();
            let full = (self.targets_gen, self.size);
            self.painted_pass.prepare(
                &self.device,
                &self.queue,
                &self.globals,
                &t.color_view,
                full,
                self.painted_scale,
            );
            self.encode_painted_small(&mut encoder);
            self.mark(&mut encoder, "painted");
        }
        self.encode_main(&mut encoder, if small { Main::Strokes } else { Main::Sprites });
        self.mark(&mut encoder, "sprites");
        if self.layer.as_ref().is_none_or(|l| l.1.size != self.out_size) {
            self.layer = Some(Layer::create(&self.device, self.out_size));
        }
        let (_, layer) = self.layer.as_ref().unwrap();
        let t = self.targets.as_ref().unwrap();
        self.layer_pass.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &t.color_view,
            (self.targets_gen, self.size),
            &layer.view,
            self.out_size,
            self.place_px(),
            self.bloom,
        );
        if let Some(tm) = &mut self.timer {
            tm.mark(&mut encoder, "layer + bloom");
        }
        if let (Some(grid_size), Some((first, chars))) = (self.fine_grid, fine.as_ref()) {
            self.letters_pass.encode(
                &self.device,
                &self.queue,
                &mut encoder,
                &layer.view,
                self.out_size,
                self.place_px(),
                grid_size,
                self.ascii.cells(),
                &self.glyph_atlas.bind,
                (*first, chars),
                &t.color_view,
            );
            if let Some(tm) = &mut self.timer {
                tm.mark(&mut encoder, "fine letters");
            }
        }
        let layer = layer.clone();
        self.submit(encoder);
        if self.fine_grid.is_none() {
            let _s = ae_profile::span("letters readback");
            self.ascii.pipelined = self.pipelined_letters;
            self.ascii.apply(&self.device, n, grid, self.view, style)?;
            self.ascii.pipelined = false;
        }
        Ok(layer)
    }

    /// Light every sprite of the frame once (they need the shadow map).
    pub(crate) fn encode_sprite_light(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.sprite_lights.is_empty() {
            return;
        }
        for d in &self.sprite_lights {
            let (key, input) = match d.source {
                SpriteSource::Batch { batch, .. } => match self.sprite_batches.get(batch.0 as usize) {
                    Some(Some((buf, _))) => (Some(batch.0), buf),
                    _ => continue,
                },
                SpriteSource::Frame { .. } => (None, &self.sprite_frame_buf),
            };
            self.sprite_light_binds.entry(key).or_insert_with(|| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("ae sprite light"),
                    layout: &self.sprite_light_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.sprite_style_buf,
                                offset: 0,
                                size: wgpu::BufferSize::new(std::mem::size_of::<SpriteStyleRaw>() as u64),
                            }),
                        },
                        wgpu::BindGroupEntry { binding: 3, resource: input.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 4, resource: self.sprite_lit_buf.as_entire_binding() },
                    ],
                })
            });
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("ae sprite light"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipe_sprite_light);
        pass.set_bind_group(0, &self.light_globals_bind, &[]);
        pass.set_bind_group(2, self.env_bind(), &[]);
        for d in &self.sprite_lights {
            let key = match d.source {
                SpriteSource::Batch { batch, .. } => Some(batch.0),
                SpriteSource::Frame { .. } => None,
            };
            let offset = (d.style as u64 * self.sprite_style_align) as u32;
            pass.set_bind_group(1, &self.sprite_light_binds[&key], &[offset]);
            pass.dispatch_workgroups(d.count.div_ceil(64), 1, 1);
        }
    }

    /// Group 2 with the latest field state (the step just run wrote it).
    pub(crate) fn env_bind(&self) -> &wgpu::BindGroup {
        &self.env[if self.field.is_some() { self.field_pass.current } else { 0 }]
    }

    pub(crate) fn rebuild_env(&mut self) {
        let make = |k: usize| {
            let views = match &self.field_pass.textures {
                Some(t) => [&t.state[k], &t.light_grass, &t.light_ground, &t.trample[k], &t.water[k]],
                None => [&self.field_dummy; 5],
            };
            env_bind(&self.device, &self.shadow_layout, &self.shadow_target.1, &self.shadow_cmp, &self.linear, views)
        };
        self.env = [make(0), make(1)];
    }

    /// The summed push of all winds at `p` (CPU twin of the shaders): move
    /// particles, leaves or cloth with the same wind as the grass.
    pub fn wind_at(&self, p: Vec3, phase: f32) -> Vec3 {
        self.winds.iter().take(MAX_WINDS).map(|w| w.at(p, self.time, phase)).sum()
    }

    /// The ground's heights under the field (`None` = flat at its
    /// `height`): the field's light is taken on the slopes. Set once, or
    /// again when the ground changes; it stays across fields.
    pub fn set_terrain(&mut self, terrain: Option<&ae_raster::Heightmap>) {
        self.field_pass.set_terrain(&self.device, &self.queue, terrain);
    }

    /// Bend the ground field this frame (see [`FieldPush`]): call every
    /// frame while the push lasts (a foot on the grass, a passing cart).
    /// Up to [`MAX_FIELD_PUSHES`] per frame; ignored with no field.
    pub fn push_field(&mut self, push: FieldPush) {
        if self.field.is_some() && self.field_pass.pushes.len() < MAX_FIELD_PUSHES {
            self.field_pass.pushes.push(push);
        }
    }

    pub(crate) fn encode_shadow(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ae shadow"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow_target.1,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipe_shadow);
        pass.set_bind_group(0, &self.bind, &[]);
        self.draw_all(&mut pass, None);
    }

    /// Issue every queued draw (`main`: pick the cull pipeline per draw).
    /// Every draw, in a main pass (`what`) or the shadow pass (`None`, its
    /// pipeline already set).
    pub(crate) fn draw_all(&self, pass: &mut wgpu::RenderPass<'_>, what: Option<Main>) {
        let stride = std::mem::size_of::<InstanceRaw>() as u64;
        for d in &self.draws {
            let Some(mesh) = self.mesh_ref(d.mesh) else { continue };
            if mesh.index_count == 0 {
                continue;
            }
            if let Some(what) = what {
                // A hybrid frame: painted surfaces only hide in the letters
                // pass, and show in the sprites pass (alone among solids).
                let depth_only = what == Main::Solids && d.painted;
                if what == Main::Sprites && !d.painted {
                    continue;
                }
                pass.set_pipeline(match (depth_only, d.double_sided, d.mirrored) {
                    (false, false, false) if !d.rich => &self.pipes_plain[0],
                    (false, true, false) if !d.rich => &self.pipes_plain[1],
                    (false, false, true) if !d.rich => &self.pipes_plain[2],
                    (false, true, true) if !d.rich => &self.pipes_plain[3],
                    (false, false, false) => &self.pipe_cull,
                    (false, true, false) => &self.pipe_double,
                    (true, false, false) => &self.pipe_depth_cull,
                    (true, true, false) => &self.pipe_depth_double,
                    (false, false, true) => &self.pipes_mirrored[0],
                    (false, true, true) => &self.pipes_mirrored[1],
                    (true, false, true) => &self.pipes_mirrored[2],
                    (true, true, true) => &self.pipes_mirrored[3],
                });
            }
            let tex = d.texture.and_then(|t| self.textures.get(t.0 as usize)?.as_ref()).unwrap_or(&self.white);
            pass.set_bind_group(1, tex, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            let start = d.first_instance as u64 * stride;
            pass.set_vertex_buffer(1, self.instances_buf.slice(start..start + d.count as u64 * stride));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(d.indices.clone(), 0, 0..d.count);
        }
    }

    pub(crate) fn encode_main(&self, encoder: &mut wgpu::CommandEncoder, what: Main) {
        let t = self.targets.as_ref().expect("fit() before rendering");
        let c = self.clear;
        // The sprites of a hybrid frame go over the solids' depth (kept) on
        // a fresh color target (the solids became glyphs).
        let keep = matches!(what, Main::Sprites | Main::Strokes);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ae scene"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: &t.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: c.x as f64, g: c.y as f64, b: c.z as f64, a: 0.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(wgpu::RenderPassColorAttachment {
                    view: &t.normal_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) },
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: if keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(1.0) },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if what == Main::Strokes {
            // The painted surfaces, drawn small, under the strokes.
            self.painted_pass.paste(&mut pass);
        }
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_bind_group(2, self.env_bind(), &[]);
        pass.set_bind_group(3, &self.glyph_atlas.bind, &[]);
        // Sprites first: grass is cheap to shade (lit per vertex) and hides
        // much of the ground, which the depth test then skips shading.
        if what != Main::Solids {
            self.draw_sprites_pass(&mut pass);
        }
        if what != Main::Strokes {
            self.draw_all(&mut pass, Some(what));
        }
    }

    /// A hybrid frame's painted surfaces on the small target
    /// ([`Gpu3D::painted_scale`]).
    pub(crate) fn encode_painted_small(&self, encoder: &mut wgpu::CommandEncoder) {
        let c = self.clear;
        let clear = wgpu::Color { r: c.x as f64, g: c.y as f64, b: c.z as f64, a: 0.0 };
        let mut pass = self.painted_pass.begin(encoder, clear);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_bind_group(2, self.env_bind(), &[]);
        pass.set_bind_group(3, &self.glyph_atlas.bind, &[]);
        self.draw_all(&mut pass, Some(Main::Sprites));
    }

    /// Render the queued scene and read the G-buffer back as a [`Raster`]
    /// (for the CPU ASCII converter, tests and screenshots).
    pub fn render_raster(&mut self) -> Result<Raster, String> {
        let _s = ae_profile::span("gpu3d render");
        self.upload_frame();
        let mut encoder = self.encoder();
        self.encode_scene(&mut encoder);
        let t = self.targets.as_ref().unwrap();
        let readback = t.encode_readback(&self.device, &mut encoder);
        self.submit(encoder);
        let _r = ae_profile::span("raster readback");
        readback.read(&self.device, self.pixel_aspect)
    }

    /// Render the queued scene into a [`Layer`] the size of the G-buffer,
    /// entirely on the GPU. Show it with `Ctx::set_backdrop`; the texture
    /// is reused while the size stays the same (the returned id too).
    pub fn render_layer(&mut self) -> Layer {
        let _s = ae_profile::span("gpu3d render");
        self.glyph_pass = true;
        self.upload_frame();
        self.glyph_pass = false;
        let mut encoder = self.encoder();
        self.encode_scene(&mut encoder);
        // A new texture only when the size changes (the window keeps its
        // bind group); the pass itself follows G-buffer rebuilds.
        if self.layer.as_ref().is_none_or(|l| l.1.size != self.out_size) {
            self.layer = Some(Layer::create(&self.device, self.out_size));
        }
        let (_, layer) = self.layer.as_ref().unwrap();
        let t = self.targets.as_ref().expect("fit before rendering");
        self.layer_pass.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &t.color_view,
            (self.targets_gen, self.size),
            &layer.view,
            self.out_size,
            self.place_px(),
            self.bloom,
        );
        let layer = layer.clone();
        self.mark(&mut encoder, "layer + bloom");
        self.submit(encoder);
        layer
    }

    /// Render the queued scene and convert it to glyphs on the GPU, written
    /// into `grid` at the fitted view. Empty pixels leave the grid as it is.
    /// Cells remember last frame's glyphs as `style.stability` says, so
    /// they don't shimmer while the camera or the scene moves.
    pub fn render_ascii(&mut self, grid: &mut Grid, style: &Style) -> Result<(), String> {
        let _s = ae_profile::span("gpu3d render");
        self.upload_frame();
        let mut encoder = self.encoder();
        self.encode_scene(&mut encoder);
        self.ease_exposure(style);
        let t = self.targets.as_ref().unwrap();
        let n = self.ascii.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &t.color_view,
            &t.normal_view,
            self.size,
            self.pixel_aspect,
            self.view,
            style,
            true,
        );
        self.mark(&mut encoder, "letters convert");
        self.submit(encoder);
        let _r = ae_profile::span("letters readback");
        self.ascii.apply(&self.device, n, grid, self.view, style)
    }

    /// Convert any [`Raster`] (a picture, a CPU render) to glyphs on the GPU,
    /// into `view` of `grid`. Same result as `ae_raster::ascii::draw`
    /// (every call picks afresh).
    pub fn ascii_from_raster(
        &mut self,
        raster: &Raster,
        grid: &mut Grid,
        view: Rect,
        style: &Style,
    ) -> Result<(), String> {
        self.raster_to_ascii(raster, grid, view, style, false)
    }

    /// [`Self::ascii_from_raster`] for animation: cells remember last
    /// frame's glyphs as `style.stability` says. Same result as
    /// `ae_raster::ascii::draw_stable`.
    pub fn ascii_from_raster_stable(
        &mut self,
        raster: &Raster,
        grid: &mut Grid,
        view: Rect,
        style: &Style,
    ) -> Result<(), String> {
        self.raster_to_ascii(raster, grid, view, style, true)
    }

    pub(crate) fn raster_to_ascii(
        &mut self,
        raster: &Raster,
        grid: &mut Grid,
        view: Rect,
        style: &Style,
        remember: bool,
    ) -> Result<(), String> {
        let size = (raster.width() as u32, raster.height() as u32);
        if size.0 == 0 || size.1 == 0 {
            return Ok(());
        }
        let staging = Targets::new(&self.device, size);
        staging.upload(&self.queue, raster);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        // (A picture of its own: metered on its own.)
        self.ascii.ease = 1.0;
        let n = self.ascii.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            &staging.color_view,
            &staging.normal_view,
            size,
            raster.pixel_aspect,
            view,
            style,
            remember,
        );
        self.queue.submit([encoder.finish()]);
        self.ascii.apply(&self.device, n, grid, view, style)
    }
}
