//! A frame's draws, queued: meshes (culled, sorted, at a level of
//! detail) and sprites, between [`Gpu3D::begin`] and a render.

use super::*;

impl Gpu3D {
    /// Start a frame.
    pub fn begin(&mut self, background: Vec3) {
        self.clear = background;
        self.instances.clear();
        self.materials.clear();
        self.draws.clear();
        self.sprite_styles.clear();
        self.sprite_frame.clear();
        self.sprite_draws.clear();
        self.sprite_lights.clear();
        self.sprite_lit_total = 0;
        if let Some(skin) = &mut self.skin_pass {
            skin.clear();
        }
        if let Some(p) = &mut self.particle_pass {
            p.begin();
        }
        self.stats = Stats::default();
    }

    /// Upload sprites that stay put (a grass field, flowers): drawn each
    /// frame with [`Gpu3D::draw_sprite_batch`] without sending them again.
    pub fn upload_sprites(&mut self, sprites: &[GlyphSprite]) -> SpriteBatch {
        use wgpu::util::DeviceExt;
        let raw: Vec<SpriteRaw> = sprites.iter().map(SpriteRaw::from).collect();
        let dummy = [SpriteRaw::zeroed()];
        let buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ae sprite batch"),
            contents: bytemuck::cast_slice(if raw.is_empty() { &dummy } else { &raw }),
            // Storage too: the lighting pass reads it.
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
        });
        self.sprite_batches.push(Some((buf, raw.len() as u32)));
        SpriteBatch(self.sprite_batches.len() as u32 - 1)
    }

    /// Queue a static sprite batch with a style.
    pub fn draw_sprite_batch(&mut self, batch: SpriteBatch, style: &SpriteStyle) {
        let Some((_, count)) = self.sprite_batch_ref(batch) else { return };
        let count = *count;
        if count > 0 && self.push_sprite_style(style, 0, count) {
            self.stats.sprites += count as usize;
            self.push_sprite_draw(SpriteSource::Batch { batch, first: 0 }, count);
        }
    }

    /// Queue sprites for this frame only (particles, fireflies).
    pub fn draw_sprites(&mut self, sprites: &[GlyphSprite], style: &SpriteStyle) {
        let (first, count) = (self.sprite_frame.len() as u32, sprites.len() as u32);
        if sprites.is_empty() || !self.push_sprite_style(style, first, count) {
            return;
        }
        self.sprite_frame.extend(sprites.iter().map(SpriteRaw::from));
        self.stats.sprites += sprites.len();
        self.push_sprite_draw(SpriteSource::Frame { first, count }, count);
    }

    pub(crate) fn push_sprite_style(&mut self, style: &SpriteStyle, first: u32, count: u32) -> bool {
        let Some(range) = self.glyph_atlas.range(style.set) else { return false };
        self.sprite_styles.push(SpriteStyleRaw::new(style, range, first, count, self.sprite_lit_total));
        true
    }

    /// Draw `count` sprites from `source` in the last style pushed, lit by
    /// their own dispatch.
    pub(crate) fn push_sprite_draw(&mut self, source: SpriteSource, count: u32) {
        let lit = self.push_sprite_light(source, count);
        self.push_sprite_draw_lit(source, count, lit);
    }

    /// Light `count` sprites from `source` in the last style pushed (its
    /// `first` and `lit` must match): returns their first light slot.
    pub(crate) fn push_sprite_light(&mut self, source: SpriteSource, count: u32) -> u32 {
        let style = self.sprite_styles.len() as u32 - 1;
        let lit = self.sprite_lit_total;
        self.sprite_lights.push(SpriteDraw { source, style, count, lit });
        self.sprite_lit_total += count;
        lit
    }

    /// Draw `count` sprites from `source` in the last style pushed, their
    /// light already at slot `lit` (see [`Gpu3D::push_sprite_light`]).
    pub(crate) fn push_sprite_draw_lit(&mut self, source: SpriteSource, count: u32, lit: u32) {
        let style = self.sprite_styles.len() as u32 - 1;
        self.sprite_draws.push(SpriteDraw { source, style, count, lit });
    }

    /// Sizes letters for `GlyphMapping::Object` this frame (`proportion`:
    /// the material's glyph size).
    pub(crate) fn letter_sizer(&self, proportion: f32) -> LetterSizer {
        let aspect = self.aspect();
        let px_scale = self.size.1 as f32 / self.place_px()[3].max(1.0);
        LetterSizer {
            view_proj: self.camera.view_proj(aspect),
            y_scale: self.camera.projection(aspect).y_axis.y,
            size: (self.size.0 as f32, self.size.1 as f32),
            proportion,
            range: (self.letter_px.0 * px_scale, self.letter_px.1.max(self.letter_px.0) * px_scale),
        }
    }

    /// Queue a mesh with a model transform.
    pub fn draw(&mut self, mesh: MeshId, model: Mat4, material: &Material) {
        self.draw_instanced(mesh, &[model], material);
    }

    /// Queue many copies of a mesh (grass, rocks, crowds) in one draw.
    pub fn draw_instanced(&mut self, mesh: MeshId, models: &[Mat4], material: &Material) {
        let Some(gm) = self.mesh_ref(mesh) else { return };
        if models.is_empty() {
            return;
        }
        // Mirrored copies (negative determinant) wind the other way: they
        // go in a draw of their own, with clockwise front faces.
        let mirrors = |m: &Mat4| Mat3::from_mat4(*m).determinant() < 0.0;
        let mirrored = mirrors(&models[0]);
        if models.iter().any(|m| mirrors(m) != mirrored) {
            let (flipped, plain): (Vec<Mat4>, Vec<Mat4>) = models.iter().partition(|m| mirrors(m));
            self.draw_instanced(mesh, &plain, material);
            self.draw_instanced(mesh, &flipped, material);
            return;
        }
        let (uv_scale, uv_axes, full) = (gm.uv_scale, gm.uv_axes, gm.index_count);
        let mat = self.materials.len() as u32;
        let fit = material.glyphs.and_then(|g| self.glyph_atlas.range(g.set)).map(|(first, count, aspect)| {
            // Object scale from the first instance, along each UV direction
            // (glyph size stays in world units, round on stretched objects).
            let m = Mat3::from_mat4(models[0]);
            let stretch = |axis: Vec3| {
                let len = axis.length();
                if len > 1e-8 {
                    (m * axis).length() / len
                } else {
                    (m.x_axis.length() + m.y_axis.length() + m.z_axis.length()) / 3.0
                }
            };
            let uv_world = uv_scale * ae_raster::glam::Vec2::new(stretch(uv_axes.0), stretch(uv_axes.1));
            let px_scale = self.size.1 as f32 / self.place_px()[3].max(1.0);
            GlyphFit { first, count, aspect, uv_world, px_scale }
        });
        let layers = material.splat.map_or([None; 4], |s| {
            s.layers.map(|l| l.and_then(|l| self.glyph_atlas.range(l.set)).map(|(first, count, _)| (first, count)))
        });
        // Culling: out of view, and too far from the shadow's center to cast
        // into it.
        let bounds = self.mesh_ref(mesh).map(|g| g.bounds).unwrap_or_default();
        // (A list kept between calls: culling allocates nothing.)
        let mut visible = std::mem::take(&mut self.cull_scratch);
        visible.clear();
        let models = if self.cull {
            let vp = self.camera.view_proj(self.aspect());
            let (center, radius) = ((bounds.0 + bounds.1) * 0.5, (bounds.1 - bounds.0).length() * 0.5);
            let shadow = self.shadow;
            let keep = |m: &&Mat4| {
                if sprite_field::in_view(&(vp * **m), bounds.0, bounds.1) {
                    return true;
                }
                let Some(sh) = shadow else { return false };
                // Shadow casters: by distance across the ground (a caster
                // high above still shades what's below it).
                let c = m.transform_point3(center);
                let scale = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
                let d = ae_raster::glam::Vec2::new(c.x - sh.center.x, c.z - sh.center.z).length();
                d < sh.radius * 1.5 + radius * scale
            };
            if models.len() >= 4096 && ae_core::jobs::parallel() {
                // A big group (a forest, a crowd): culled in chunks on the
                // job threads, kept in order.
                let chunks: Vec<&[Mat4]> = models.chunks(1024).collect();
                let kept = ae_core::jobs::map(&chunks, |c| c.iter().filter(keep).copied().collect::<Vec<_>>());
                kept.iter().for_each(|k| visible.extend_from_slice(k));
            } else {
                visible.extend(models.iter().filter(keep));
            }
            self.stats.culled += models.len() - visible.len();
            if visible.is_empty() {
                self.cull_scratch = visible;
                return;
            }
            &visible[..]
        } else {
            models
        };
        let raw = MaterialRaw::from(material, fit, layers);
        let rich = raw.rich();
        self.materials.push(raw);
        let first = self.instances.len() as u32;
        let letters = material.glyphs.filter(|g| g.mapping == GlyphMapping::Object).map(|g| self.letter_sizer(g.size));
        let (lo, hi) = ((bounds.0 + bounds.1) * 0.5, (bounds.1 - bounds.0).length() * 0.5);
        let eye = self.camera.position;
        let mut near = f32::MAX;
        // Levels of detail: the largest any instance stands on screen
        // (world scale over distance), from the mesh's size as uploaded.
        let lod_sphere = self
            .mesh_ref(mesh)
            .filter(|g| !g.lods.is_empty() && self.lod_pixels > 0.0)
            .map(|g| ((g.extent.0 + g.extent.1) * 0.5, (g.extent.1 - g.extent.0).length() * 0.5));
        let mut lod_scale = 0.0f32;
        let ortho = matches!(self.camera.projection, ae_raster::Projection::Orthographic { .. });
        for m in models {
            let n = Mat3::from_mat4(*m).inverse().transpose();
            let c = |v: Vec3| [v.x, v.y, v.z, 0.0];
            let scale = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
            // From outside, the nearest point of its bounding sphere; from
            // inside (the sky around the camera), the nearest of its far wall.
            near = near.min((m.transform_point3(lo).distance(eye) - hi * scale).abs());
            if let Some(&(lc, lr)) = lod_sphere.as_ref() {
                let s =
                    if ortho { scale } else { scale / (m.transform_point3(lc).distance(eye) - lr * scale).max(1e-3) };
                lod_scale = lod_scale.max(s);
            }
            self.instances.push(InstanceRaw {
                model: m.to_cols_array_2d(),
                normal: [c(n.x_axis), c(n.y_axis), c(n.z_axis)],
                material: mat,
                letters: letters.as_ref().map_or([0.0; 3], |l| l.place(m.transform_point3(lo), hi * scale)),
            });
        }
        let indices = self.lod_range(mesh, full, lod_sphere.is_some(), lod_scale);
        self.stats.draws += 1;
        self.stats.instances += models.len();
        self.stats.triangles += indices.len() / 3 * models.len();
        self.draws.push(DrawCmd {
            mesh,
            indices,
            first_instance: first,
            count: models.len() as u32,
            double_sided: material.double_sided,
            mirrored,
            texture: material.texture,
            // Behind the cells in a hybrid frame: painted, or letters of
            // their own size.
            painted: material.painted || material.glyphs.is_some_and(|g| g.mapping == GlyphMapping::Object),
            rich,
            near,
        });
        self.cull_scratch = visible;
    }

    /// The index range to draw a mesh with: its coarsest level whose error
    /// stays within [`Gpu3D::lod_pixels`], `scale` being the largest world
    /// scale over distance among the draw's instances.
    pub(crate) fn lod_range(&self, mesh: MeshId, full: u32, has_lods: bool, scale: f32) -> std::ops::Range<u32> {
        let whole = 0..full;
        let Some(g) = self.mesh_ref(mesh).filter(|_| has_lods) else { return whole };
        // Render pixels a mesh unit spans: `scale` is world scale over
        // distance (perspective) or the world scale (orthographic).
        let px = match self.camera.projection {
            ae_raster::Projection::Perspective { fov_y } => self.size.1 as f32 / (2.0 * (fov_y * 0.5).tan()) * scale,
            ae_raster::Projection::Orthographic { height } => self.size.1 as f32 / height.max(1e-6) * scale,
        };
        g.lods
            .iter()
            .rev()
            .find(|l| l.2 * px <= self.lod_pixels)
            .map_or(whole, |&(first, count, _)| first..first + count)
    }
}
