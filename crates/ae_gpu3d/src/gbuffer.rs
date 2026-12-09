//! G-buffer textures and reading them back.

use ae_raster::Raster;
use ae_raster::glam::Vec3;

pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

pub struct Targets {
    pub size: (u32, u32),
    pub color: wgpu::Texture,
    pub color_view: wgpu::TextureView,
    pub normal: wgpu::Texture,
    pub normal_view: wgpu::TextureView,
    _depth: wgpu::Texture,
    pub depth_view: wgpu::TextureView,
}

impl Targets {
    pub fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let make = |label, format| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let v = t.create_view(&Default::default());
            (t, v)
        };
        let (color, color_view) = make("ae gbuffer color", COLOR_FORMAT);
        let (normal, normal_view) = make("ae gbuffer normal", NORMAL_FORMAT);
        let (depth, depth_view) = make("ae gbuffer depth", DEPTH_FORMAT);
        Self { size, color, color_view, normal, normal_view, _depth: depth, depth_view }
    }

    /// Fill color and normal from a CPU raster (depth goes into color alpha).
    pub fn upload(&self, queue: &wgpu::Queue, r: &Raster) {
        let (w, h) = self.size;
        let mut color = Vec::with_capacity((w * h * 4) as usize);
        let mut normal = Vec::with_capacity((w * h * 4) as usize);
        for i in 0..(w * h) as usize {
            let c = r.color[i];
            let d = if r.depth[i].is_finite() { r.depth[i] } else { 0.0 };
            color.extend([c.x, c.y, c.z, d].map(f32_to_f16));
            let n = r.normal[i];
            normal.extend([n.x, n.y, n.z, 0.0].map(f32_to_f16));
        }
        let write = |tex: &wgpu::Texture, data: &[u16]| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(data),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 8), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        };
        write(&self.color, &color);
        write(&self.normal, &normal);
    }

    pub fn encode_readback(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) -> Readback {
        let (w, h) = self.size;
        let row = |bpp: u32| (w * bpp).div_ceil(256) * 256;
        let buf = |label, bytes: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        };
        let crow = row(8);
        let color = buf("ae readback color", (crow * h) as u64);
        let normal = buf("ae readback normal", (crow * h) as u64);
        let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let copy = |encoder: &mut wgpu::CommandEncoder, tex: &wgpu::Texture, dst: &wgpu::Buffer, bpr: u32, aspect| {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect },
                wgpu::TexelCopyBufferInfo {
                    buffer: dst,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bpr),
                        rows_per_image: Some(h),
                    },
                },
                extent,
            );
        };
        copy(encoder, &self.color, &color, crow, wgpu::TextureAspect::All);
        copy(encoder, &self.normal, &normal, crow, wgpu::TextureAspect::All);
        Readback { size: self.size, color, normal, crow }
    }
}

pub struct Readback {
    size: (u32, u32),
    color: wgpu::Buffer,
    normal: wgpu::Buffer,
    crow: u32,
}

impl Readback {
    pub fn read(self, device: &wgpu::Device, pixel_aspect: f32) -> Result<Raster, String> {
        for b in [&self.color, &self.normal] {
            b.map_async(wgpu::MapMode::Read, .., |_| {});
        }
        device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let mut r = Raster::new(w, h, pixel_aspect);
        {
            let c = self.color.get_mapped_range(..).map_err(|e| e.to_string())?;
            let n = self.normal.get_mapped_range(..).map_err(|e| e.to_string())?;
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let co = y * self.crow as usize + x * 8;
                    let px =
                        |b: &[u8], o: usize, k: usize| f16_to_f32(u16::from_le_bytes([b[o + k * 2], b[o + k * 2 + 1]]));
                    r.color[i] = Vec3::new(px(&c, co, 0), px(&c, co, 1), px(&c, co, 2));
                    let depth = px(&c, co, 3);
                    if depth > 0.0 {
                        r.depth[i] = depth;
                        r.normal[i] = Vec3::new(px(&n, co, 0), px(&n, co, 1), px(&n, co, 2));
                    }
                }
            }
        }
        Ok(r)
    }
}

/// f32 → IEEE half (round to nearest even), enough for G-buffer values.
pub fn f32_to_f16(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32;
    let mant = b & 0x7f_ffff;
    if exp == 255 {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 31 {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mant | 0x80_0000) >> (1 - e);
        let round = (m >> 13) + (((m >> 12) & 1) & (((m & 0xfff) != 0) as u32 | ((m >> 13) & 1)));
        return sign | round as u16;
    }
    let mut h = ((e as u32) << 10) | (mant >> 13);
    let rest = mant & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && (h & 1) == 1) {
        h += 1;
    }
    sign | h as u16
}

/// IEEE half → f32.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = ((h >> 10) & 0x1f) as i32;
    let frac = (h & 0x3ff) as f32;
    sign * match exp {
        0 => frac * 2f32.powi(-24),
        31 => {
            if frac == 0.0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        e => (1.0 + frac / 1024.0) * 2f32.powi(e - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::f16_to_f32;

    #[test]
    fn half_floats() {
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert_eq!(f16_to_f32(0x3800), 0.5);
        assert_eq!(f16_to_f32(0), 0.0);
        assert!((f16_to_f32(0x2e66) - 0.1).abs() < 1e-3);
        for v in [0.0f32, 1.0, -2.5, 0.1, 123.4, 1e-5, 65504.0] {
            let back = f16_to_f32(super::f32_to_f16(v));
            assert!((back - v).abs() <= v.abs() * 1e-3 + 1e-6, "{v} -> {back}");
        }
    }
}
