//! The data the GPU reads, laid out as its shaders expect: materials
//! from [`Material`]s, vertices, and where an object's own letters go.

use super::*;

impl MaterialRaw {
    /// Uses what only the rich variant of the scene shader has (`RICH` in
    /// `scene.wgsl`, the same tests): terrain splat, a field surface,
    /// smooth paper, a character's rim.
    pub(crate) fn rich(&self) -> bool {
        self.splat_n.iter().sum::<f32>() > 0.25
            || self.extra[3] > 0.5
            || self.extra[1] > 0.5
            || (self.paper[3] > 0.5 && self.paper[..3].iter().any(|&c| c > 0.0))
    }

    /// `layers`: each splat layer's glyph range (first, count), if its set
    /// is registered.
    pub(crate) fn from(m: &Material, fit: Option<GlyphFit>, layers: [Option<(u32, u32)>; 4]) -> Self {
        let mut raw = Self {
            color: [m.color.x, m.color.y, m.color.z, m.specular],
            emissive: [m.emissive.x, m.emissive.y, m.emissive.z, m.shininess],
            extra: [
                if m.unlit { 1.0 } else { 0.0 },
                // Style id, read by the ASCII pass (1: a character).
                if m.figure { 1.0 } else { 0.0 },
                if m.field_lit { 1.0 } else { 0.0 },
                match m.field_surface {
                    FieldSurface::Solid => 0.0,
                    FieldSurface::Water { .. } => 1.0,
                    FieldSurface::Soft { .. } => 2.0,
                },
            ],
            uv: [
                m.uv_scale.x,
                m.uv_scale.y,
                m.alpha_cutoff,
                if let FieldSurface::Soft { depth } = m.field_surface { depth } else { 0.0 },
            ],
            surf: match m.field_surface {
                FieldSurface::Water { reflect } => [reflect.x, reflect.y, reflect.z, 0.0],
                _ => [0.0; 4],
            },
            glyph: [0.0; 4],
            glyph2: [0.0; 4],
            glyph_uv: [0.0; 4],
            ink: [0.0; 4],
            paper: [0.0; 4],
            splat: [[0.0; 4]; 4],
            splat_n: [0.0; 4],
            splat_g: [0.0; 4],
        };
        raw.surf[3] = if m.fog { 0.0 } else { 1.0 };
        // w: painted (dimmed in a hybrid frame).
        raw.glyph_uv[3] = if !m.painted {
            0.0
        } else if m.painted_full {
            2.0
        } else {
            1.0
        };
        // w: texture by world position.
        raw.ink[3] = if m.world_uv { 1.0 } else { 0.0 };
        if let Some(splat) = &m.splat {
            for (k, layer) in splat.layers.iter().enumerate() {
                let color = layer.map_or(Vec3::ONE, |l| l.color);
                let (first, count) = layers[k].unwrap_or((0, 0));
                raw.splat[k] = [color.x, color.y, color.z, first as f32];
                // A layer always counts (at least 1), so splat is on even
                // without glyphs; 0.5 marks "use the material's own set".
                raw.splat_n[k] = if count > 0 { count as f32 } else { 0.5 };
                raw.splat_g[k] = layer.map_or(1.0, |l| l.gain);
            }
        }
        let (Some(sg), Some(f)) = (m.glyphs, fit) else { return raw };
        let size = sg.size.max(1e-6);
        let cell = (size * f.aspect, size);
        let (mapping, ku, kv) = match sg.mapping {
            GlyphMapping::Box => (1.0, 0.0, 0.0),
            // Box's projection, from world space (flagged in glyph_uv.z).
            GlyphMapping::World => (1.0, 0.0, 0.0),
            // Whole glyphs per raw UV unit, so wrapped UVs meet cleanly.
            GlyphMapping::Surface => {
                let nu = (f.uv_world.x / cell.0).round().max(1.0);
                let nv = (f.uv_world.y / cell.1).round().max(1.0);
                (2.0, nu / m.uv_scale.x.max(1e-6), nv / m.uv_scale.y.max(1e-6))
            }
            GlyphMapping::Uv => (2.0, 1.0 / cell.0, 1.0 / cell.1),
            // Glyph cells in G-buffer pixels.
            GlyphMapping::Screen => (3.0, cell.0 * f.px_scale, cell.1 * f.px_scale),
            // Sized per instance; here the glyph's width per height.
            GlyphMapping::Object => (4.0, f.aspect, 0.0),
        };
        raw.glyph = [cell.0, cell.1, sg.jitter, sg.gain];
        // w: drawn with glyphs in a hybrid frame (letters behind the cells).
        let letters = if sg.mapping == GlyphMapping::Object { 1.0 } else { 0.0 };
        raw.glyph2 = [f.first as f32, f.count as f32, mapping, letters];
        raw.glyph_uv = [ku, kv, if sg.mapping == GlyphMapping::World { 1.0 } else { 0.0 }, raw.glyph_uv[3]];
        raw.ink = [sg.ink.x, sg.ink.y, sg.ink.z, raw.ink[3]];
        raw.paper = [sg.paper.x, sg.paper.y, sg.paper.z, if sg.smooth_paper { 1.0 } else { 0.0 }];
        raw
    }
}

impl LetterSizer {
    /// Glyph height and anchor (G-buffer pixels) for an object whose
    /// bounding sphere is `center`, `radius` (world).
    pub(crate) fn place(&self, center: Vec3, radius: f32) -> [f32; 3] {
        let c = self.view_proj * center.extend(1.0);
        if c.w <= 1e-4 {
            return [self.range.1, 0.0, 0.0];
        }
        // The sphere's height on screen, in pixels.
        let height = 2.0 * radius * self.y_scale / c.w * self.size.1 * 0.5;
        let glyph = (height * self.proportion).clamp(self.range.0, self.range.1);
        let x = (c.x / c.w * 0.5 + 0.5) * self.size.0;
        let y = (0.5 - c.y / c.w * 0.5) * self.size.1;
        [glyph, x, y]
    }
}

pub(crate) fn vertex_raw(v: &ae_raster::Vertex) -> VertexRaw {
    VertexRaw { pos: v.pos.to_array(), normal: v.normal.to_array(), color: v.color.to_array(), uv: v.uv.to_array() }
}
