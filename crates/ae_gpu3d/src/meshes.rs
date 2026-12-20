//! What lives on the GPU between frames: meshes (with their levels of
//! detail), textures and sprite batches, uploaded, replaced and freed.

use super::*;

impl Gpu3D {
    /// Put a mesh on the GPU. Keep the id; draw it any number of times.
    pub fn upload(&mut self, mesh: &Mesh) -> MeshId {
        let gpu = self.make_mesh(mesh, &[]);
        self.meshes.push(Some(gpu));
        MeshId(self.meshes.len() as u32 - 1)
    }

    /// Upload a mesh with coarser versions of itself
    /// ([`ae_raster::Mesh::lods`]) for when it is drawn small: each draw
    /// picks the coarsest whose error stays within
    /// [`Gpu3D::lod_pixels`] on screen.
    pub fn upload_with_lods(&mut self, mesh: &Mesh, lods: &[ae_raster::MeshLod]) -> MeshId {
        let gpu = self.make_mesh(mesh, lods);
        self.meshes.push(Some(gpu));
        MeshId(self.meshes.len() as u32 - 1)
    }

    /// Move the vertices of an uploaded mesh (an animated, CPU-skinned
    /// mesh). With the same vertex count only the vertices are rewritten,
    /// and glyph sizes on its surface stay those of the first upload, so
    /// surface glyphs don't swim as it bends. Otherwise the mesh is
    /// replaced whole.
    pub fn update_mesh(&mut self, id: MeshId, mesh: &Mesh) {
        let Some(gpu) = self.mesh_ref(id) else { return };
        if gpu.vertex_count == mesh.vertices.len() as u32 && gpu.vertex_count > 0 {
            let verts: Vec<VertexRaw> = mesh.vertices.iter().map(vertex_raw).collect();
            self.queue.write_buffer(&gpu.vertices, 0, bytemuck::cast_slice(&verts));
            let bounds = mesh.bounds();
            if let Some(Some(m)) = self.meshes.get_mut(id.0 as usize)
                && m.bounds.1.x < 1e8
            {
                m.bounds = bounds;
            }
        } else {
            self.meshes[id.0 as usize] = Some(self.make_mesh(mesh, &[]));
        }
    }

    pub(crate) fn make_mesh(&self, mesh: &Mesh, lod_lists: &[ae_raster::MeshLod]) -> GpuMesh {
        use wgpu::util::DeviceExt;
        let verts: Vec<VertexRaw> = mesh.vertices.iter().map(vertex_raw).collect();
        let n = verts.len() as u32;
        // Drop triangles with bad indices instead of letting the GPU read garbage.
        let good = |list: &[u32]| -> Vec<u32> {
            list.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|&i| i < n)).flatten().copied().collect()
        };
        let mut indices = good(&mesh.indices);
        let full = indices.len() as u32;
        let mut lods = Vec::new();
        for l in lod_lists {
            let list = good(&l.indices);
            if !list.is_empty() {
                lods.push((indices.len() as u32, list.len() as u32, l.error));
                indices.extend_from_slice(&list);
            }
        }
        let dummy = [VertexRaw::zeroed()];
        let vertices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ae mesh vertices"),
            contents: bytemuck::cast_slice(if verts.is_empty() { &dummy } else { &verts }),
            // Storage too: GPU skinning writes into it.
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::STORAGE,
        });
        let idx_contents: &[u32] = if indices.is_empty() { &[0, 0, 0] } else { &indices };
        let ibuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ae mesh indices"),
            contents: bytemuck::cast_slice(idx_contents),
            usage: wgpu::BufferUsages::INDEX,
        });
        GpuMesh {
            vertices,
            vertex_count: n,
            indices: ibuf,
            index_count: full,
            uv_scale: mesh.uv_world_scale(),
            uv_axes: mesh.uv_axes(),
            bounds: mesh.bounds(),
            extent: mesh.bounds(),
            lods,
        }
    }

    pub(crate) fn mesh_ref(&self, id: MeshId) -> Option<&GpuMesh> {
        self.meshes.get(id.0 as usize)?.as_ref()
    }

    pub(crate) fn sprite_batch_ref(&self, batch: SpriteBatch) -> Option<&(wgpu::Buffer, u32)> {
        self.sprite_batches.get(batch.0 as usize)?.as_ref()
    }

    /// Free a mesh's GPU memory. Its id draws nothing from now on (ids
    /// aren't reused, so a stale one never draws something else).
    pub fn free_mesh(&mut self, id: MeshId) {
        if let Some(slot) = self.meshes.get_mut(id.0 as usize) {
            *slot = None;
        }
    }

    /// Free a texture's GPU memory; materials using it draw untextured.
    pub fn free_texture(&mut self, id: TextureId) {
        if let Some(slot) = self.textures.get_mut(id.0 as usize) {
            *slot = None;
        }
    }

    /// Free a sprite batch's GPU memory.
    pub fn free_sprites(&mut self, batch: SpriteBatch) {
        if let Some(slot) = self.sprite_batches.get_mut(batch.0 as usize) {
            *slot = None;
        }
        // (Its lighting bind group would keep the buffer alive.)
        self.sprite_light_binds.remove(&Some(batch.0));
    }

    /// What's on the GPU now: meshes, textures, sprite batches and particle
    /// systems (watch it to find what isn't freed).
    pub fn resources(&self) -> Resources {
        Resources {
            meshes: self.meshes.iter().flatten().count(),
            textures: self.textures.iter().flatten().count(),
            sprite_batches: self.sprite_batches.iter().flatten().count(),
            particle_systems: self.particle_pass.as_ref().map_or(0, |p| p.systems.iter().flatten().count()),
        }
    }

    /// Put a texture on the GPU (with mipmaps) for materials to use. Ids
    /// count up from 0 like `Renderer3D::add_texture`, so registering the
    /// same textures in the same order lets both share materials.
    pub fn add_texture(&mut self, texture: &Texture) -> TextureId {
        let bind = make_texture(&self.device, &self.queue, &self.tex_layout, &self.sampler, texture);
        self.textures.push(Some(bind));
        TextureId(self.textures.len() as u32 - 1)
    }
}
