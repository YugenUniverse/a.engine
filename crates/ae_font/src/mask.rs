//! Coverage masks: one byte of glyph coverage per pixel.

/// A `w × h` coverage bitmap (0 = background, 255 = foreground).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    /// Width in pixels.
    pub w: u32,
    /// Height in pixels.
    pub h: u32,
    /// Coverage, row-major.
    pub data: Vec<u8>,
}

impl Mask {
    /// An empty mask.
    pub fn new(w: u32, h: u32) -> Self {
        Self { w, h, data: vec![0; (w * h) as usize] }
    }

    /// Coverage at a pixel (0 outside).
    pub fn get(&self, x: u32, y: u32) -> u8 {
        if x < self.w && y < self.h { self.data[(y * self.w + x) as usize] } else { 0 }
    }

    /// Raise a pixel's coverage to at least `v` (clipped).
    pub fn plot(&mut self, x: i32, y: i32, v: u8) {
        if x >= 0 && y >= 0 && (x as u32) < self.w && (y as u32) < self.h {
            let i = (y as u32 * self.w + x as u32) as usize;
            self.data[i] = self.data[i].max(v);
        }
    }

    /// Fill `[x0, x1) × [y0, y1)` with full coverage (clipped).
    pub fn fill(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let (x0, x1) = (x0.max(0), x1.min(self.w as i32));
        let (y0, y1) = (y0.max(0), y1.min(self.h as i32));
        for y in y0..y1 {
            for x in x0..x1 {
                self.data[(y as u32 * self.w + x as u32) as usize] = 255;
            }
        }
    }

    /// Copy `src` into this mask with its top-left at `(ox, oy)` (clipped).
    pub fn blit(&mut self, src: &Mask, ox: i32, oy: i32) {
        for y in 0..src.h as i32 {
            for x in 0..src.w as i32 {
                self.plot(ox + x, oy + y, src.get(x as u32, y as u32));
            }
        }
    }

    /// No pixel covered.
    pub fn is_empty(&self) -> bool {
        self.data.iter().all(|&v| v == 0)
    }

    /// The mask as text (`#` for coverage ≥ 50%), for tests and debugging.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        for y in 0..self.h {
            for x in 0..self.w {
                s.push(if self.get(x, y) >= 128 { '#' } else { '.' });
            }
            s.push('\n');
        }
        s
    }
}
