//! Glyph bitmaps for surface glyphs: one layer per glyph in a 2D array
//! texture with a full mip chain, so far glyphs blur into their average
//! ink instead of flickering. Sets are ranges of layers, sorted from the
//! sparsest glyph to the densest.

use ae_font::{Font, FontSpec, Mask};
use ae_raster::GlyphSetId;

/// Glyphs are rasterized from the bundled font at this size, then cropped
/// per set and scaled into the array's cells.
const GLYPH_PX: f32 = 48.0;
/// Size of every layer of the array (mip level 0).
const CELL: (u32, u32) = (40, 64);
/// Most glyphs over all sets (the downlevel limit for array layers).
pub const MAX_SURFACE_GLYPHS: u32 = 256;

struct Set {
    first: u32,
    count: u32,
    /// Mean ink of each glyph, sparsest first.
    inks: Vec<f32>,
    /// Width / height of the set's cropped glyph box.
    aspect: f32,
}

pub(crate) struct GlyphAtlas {
    tex: wgpu::Texture,
    pub layout: wgpu::BindGroupLayout,
    pub bind: wgpu::BindGroup,
    font: Font,
    /// The band of rows printable ASCII inks (top, height): the smallest
    /// box a set is cropped to is half of it, so small marks stay small.
    band: (u32, u32),
    mips: u32,
    capacity: u32,
    used: u32,
    sets: Vec<Set>,
}

impl GlyphAtlas {
    pub fn new(device: &wgpu::Device) -> Self {
        let font = FontSpec::default_px(GLYPH_PX).load().expect("bundled font loads");
        let band = ink_rows(&font);
        let cell = CELL;
        let mips = 32 - cell.0.max(cell.1).leading_zeros();
        let capacity = MAX_SURFACE_GLYPHS.min(device.limits().max_texture_array_layers);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ae surface glyphs"),
            size: wgpu::Extent3d { width: cell.0, height: cell.1, depth_or_array_layers: capacity },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ae surface glyphs"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default() // clamp to edge
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae surface glyphs"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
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
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ae surface glyphs"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        Self { tex, layout, bind, font, band, mips, capacity, used: 0, sets: Vec::new() }
    }

    /// Register a set: glyphs (sorted by mean ink if `sort`), cropped together to the
    /// box they ink (so they pack tightly) and thickened by `weight`
    /// pixels at 48 px (0 = the font as is).
    pub fn add_set(&mut self, queue: &wgpu::Queue, chars: &str, weight: f32, sort: bool) -> Result<GlyphSetId, String> {
        let mut masks: Vec<(char, Mask)> = Vec::new();
        for ch in chars.chars() {
            if masks.iter().any(|g| g.0 == ch) {
                continue;
            }
            let m = self.font.rasterize(ch).ok_or_else(|| format!("the font has no glyph for {ch:?}"))?;
            masks.push((ch, dilate(&m, weight)));
        }
        if masks.is_empty() {
            return Err("empty glyph set".into());
        }
        let n = masks.len() as u32;
        if self.used + n > self.capacity {
            return Err(format!("surface glyphs full ({} of {} used, {n} more asked)", self.used, self.capacity));
        }
        let (fw, fh) = self.font.cell_size();
        let bx = crop_box(masks.iter().map(|m| &m.1), (fw, fh), (fw / 2, self.band.1 / 2));
        let mut glyphs: Vec<(Mask, f32)> = masks
            .iter()
            .map(|(_, m)| {
                let c = resample(m, bx, CELL);
                let ink = c.data.iter().map(|&v| v as f32).sum::<f32>() / (c.w * c.h) as f32 / 255.0;
                (c, ink)
            })
            .collect();
        if sort {
            glyphs.sort_by(|a, b| a.1.total_cmp(&b.1));
        }
        let first = self.used;
        for (i, (m, _)) in glyphs.iter().enumerate() {
            self.upload(queue, first + i as u32, m);
        }
        self.used += n;
        let aspect = bx.2 as f32 / bx.3 as f32;
        self.sets.push(Set { first, count: n, inks: glyphs.iter().map(|g| g.1).collect(), aspect });
        Ok(GlyphSetId(self.sets.len() as u32 - 1))
    }

    /// (first layer, count, glyph width / height) of a set.
    pub fn range(&self, id: GlyphSetId) -> Option<(u32, u32, f32)> {
        self.sets.get(id.0 as usize).map(|s| (s.first, s.count, s.aspect))
    }

    /// Mean ink (0..1) of each glyph of a set, sparsest first.
    pub fn inks(&self, id: GlyphSetId) -> Option<&[f32]> {
        self.sets.get(id.0 as usize).map(|s| s.inks.as_slice())
    }

    fn upload(&self, queue: &wgpu::Queue, layer: u32, m: &Mask) {
        let (mut w, mut h) = (m.w, m.h);
        let mut px = m.data.clone();
        for level in 0..self.mips {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.tex,
                    mip_level: level,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                    aspect: wgpu::TextureAspect::All,
                },
                &px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            (px, w, h) = downsample(&px, w, h);
        }
    }
}

/// The band of rows that printable ASCII inks, plus one row each side.
fn ink_rows(font: &Font) -> (u32, u32) {
    let h = font.cell_size().1;
    let (mut top, mut bottom) = (h, 0);
    for ch in (0x21u8..0x7f).map(char::from) {
        let Some(m) = font.rasterize(ch) else { continue };
        for y in 0..m.h {
            if (0..m.w).any(|x| m.get(x, y) > 0) {
                top = top.min(y);
                bottom = bottom.max(y + 1);
            }
        }
    }
    if bottom <= top {
        return (0, h);
    }
    let top = top.saturating_sub(1);
    (top, (bottom + 1).min(h) - top)
}

/// Thicken strokes by `r` pixels (max over a disc; soft edge).
fn dilate(m: &Mask, r: f32) -> Mask {
    if r < 0.0 {
        return erode(m, -r);
    }
    if r == 0.0 {
        return m.clone();
    }
    let k = r.ceil() as i32;
    let mut out = Mask::new(m.w, m.h);
    for y in 0..m.h as i32 {
        for x in 0..m.w as i32 {
            let mut v = 0.0f32;
            for dy in -k..=k {
                for dx in -k..=k {
                    let d = ((dx * dx + dy * dy) as f32).sqrt();
                    let w = (r - d + 0.5).clamp(0.0, 1.0);
                    if w > 0.0 && x + dx >= 0 && y + dy >= 0 {
                        v = v.max(m.get((x + dx) as u32, (y + dy) as u32) as f32 * w);
                    }
                }
            }
            out.data[(y as u32 * m.w + x as u32) as usize] = v.round() as u8;
        }
    }
    out
}

/// Thin strokes by `r` pixels (a negative weight): each pixel keeps the
/// least ink around it, so `|` becomes a hairline. A stroke never vanishes:
/// where erosion would empty a glyph, its most central ink is kept.
fn erode(m: &Mask, r: f32) -> Mask {
    let k = r.ceil() as i32;
    let mut out = Mask::new(m.w, m.h);
    for y in 0..m.h as i32 {
        for x in 0..m.w as i32 {
            let mut v = m.get(x as u32, y as u32) as f32;
            for dy in -k..=k {
                for dx in -k..=k {
                    let d = ((dx * dx + dy * dy) as f32).sqrt();
                    let w = (r - d + 0.5).clamp(0.0, 1.0);
                    if w <= 0.0 {
                        continue;
                    }
                    let (sx, sy) = (x + dx, y + dy);
                    let n = if sx >= 0 && sy >= 0 && (sx as u32) < m.w && (sy as u32) < m.h {
                        m.get(sx as u32, sy as u32) as f32
                    } else {
                        0.0
                    };
                    v = v.min(n + (1.0 - w) * 255.0);
                }
            }
            out.data[(y as u32 * m.w + x as u32) as usize] = v.round() as u8;
        }
    }
    if out.data.iter().all(|&v| v < 128) && m.data.iter().any(|&v| v >= 128) {
        return erode(m, r * 0.5);
    }
    out
}

/// The box (x, y, w, h) all `masks` ink, one pixel wider each side, at
/// least `min` big (grown around its center) and inside `size`.
fn crop_box<'a>(masks: impl Iterator<Item = &'a Mask>, size: (u32, u32), min: (u32, u32)) -> (u32, u32, u32, u32) {
    let (mut x0, mut y0, mut x1, mut y1) = (size.0, size.1, 0, 0);
    for m in masks {
        for y in 0..m.h {
            for x in 0..m.w {
                if m.get(x, y) > 0 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                }
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return (0, 0, size.0, size.1);
    }
    let grow = |a: u32, b: u32, min: u32, max: u32| {
        let (a, b) = (a.saturating_sub(1), (b + 1).min(max));
        if b - a >= min {
            return (a, b - a);
        }
        let c = (a + b) / 2;
        let a = c.saturating_sub(min / 2).min(max.saturating_sub(min));
        (a, min.min(max))
    };
    let (x, w) = grow(x0, x1, min.0, size.0);
    let (y, h) = grow(y0, y1, min.1, size.1);
    (x, y, w, h)
}

/// Crop `m` to `bx` and scale it to `size` (bilinear).
fn resample(m: &Mask, bx: (u32, u32, u32, u32), size: (u32, u32)) -> Mask {
    let mut out = Mask::new(size.0, size.1);
    let get = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= bx.2 as i32 || y >= bx.3 as i32 {
            0.0
        } else {
            m.get(bx.0 + x as u32, bx.1 + y as u32) as f32
        }
    };
    for y in 0..size.1 {
        for x in 0..size.0 {
            let fx = (x as f32 + 0.5) * bx.2 as f32 / size.0 as f32 - 0.5;
            let fy = (y as f32 + 0.5) * bx.3 as f32 / size.1 as f32 - 0.5;
            let (ix, iy) = (fx.floor() as i32, fy.floor() as i32);
            let (tx, ty) = (fx - ix as f32, fy - iy as f32);
            let top = get(ix, iy) * (1.0 - tx) + get(ix + 1, iy) * tx;
            let bot = get(ix, iy + 1) * (1.0 - tx) + get(ix + 1, iy + 1) * tx;
            out.data[(y * size.0 + x) as usize] = (top * (1.0 - ty) + bot * ty).round() as u8;
        }
    }
    out
}

/// Half size, averaging (odd edges fold into the last texel), so every
/// level keeps the glyph's mean ink.
fn downsample(px: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut sum = vec![0u32; (nw * nh) as usize];
    let mut cnt = vec![0u32; (nw * nh) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * nh / h) * nw + x * nw / w) as usize;
            sum[i] += px[(y * w + x) as usize] as u32;
            cnt[i] += 1;
        }
    }
    let out = sum.iter().zip(&cnt).map(|(s, c)| ((*s + c / 2) / c.max(&1)) as u8).collect();
    (out, nw, nh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsample_keeps_mean_ink() {
        let (w, h) = (29u32, 66u32);
        let px: Vec<u8> = (0..w * h).map(|i| ((i * 37) % 256) as u8).collect();
        let mean = |p: &[u8]| p.iter().map(|&v| v as f64).sum::<f64>() / p.len() as f64;
        let m0 = mean(&px);
        let (mut p, mut ww, mut hh) = (px, w, h);
        while ww > 1 || hh > 1 {
            (p, ww, hh) = downsample(&p, ww, hh);
            assert!((mean(&p) - m0).abs() < 2.0, "{ww}×{hh}: {} vs {m0}", mean(&p));
        }
    }
}
