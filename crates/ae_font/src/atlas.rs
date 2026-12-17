//! The glyph atlas: one big coverage texture holding every glyph used so far.
//!
//! Glyphs are rasterized the first time they are drawn, so any Unicode
//! character works without preloading. Renderers upload the dirty slots.

use std::collections::HashMap;

use crate::font::Font;
use crate::mask::Mask;

/// Largest atlas side in pixels (safe for every wgpu backend, incl. GL ES).
pub const MAX_ATLAS_SIDE: u32 = 2048;

/// Slot 0 is always blank (space).
pub const SLOT_BLANK: u32 = 0;
/// Slot 1 holds the "missing glyph" box.
pub const SLOT_TOFU: u32 = 1;

/// The glyphs drawn so far, packed in one coverage texture: each char gets a slot the first time it is asked for, and changed slots are listed for upload.
pub struct Atlas {
    font: Font,
    cell: (u32, u32),
    cols: u32,
    rows: u32,
    pixels: Vec<u8>,
    map: HashMap<char, u32>,
    next: u32,
    dirty: Vec<u32>,
}

impl Atlas {
    /// An atlas for `font`, holding only the blank and missing-glyph slots.
    pub fn new(font: Font) -> Self {
        let cell = font.cell_size();
        let cols = (MAX_ATLAS_SIDE / cell.0).max(1);
        let rows = (MAX_ATLAS_SIDE / cell.1).max(1);
        let (w, h) = (cols * cell.0, rows * cell.1);
        let mut atlas = Self {
            font,
            cell,
            cols,
            rows,
            pixels: vec![0; (w * h) as usize],
            map: HashMap::new(),
            next: 2,
            dirty: vec![SLOT_BLANK],
        };
        let tofu = atlas.font.tofu();
        atlas.write(SLOT_TOFU, &tofu);
        atlas.map.insert(' ', SLOT_BLANK);
        atlas
    }

    /// The font the glyphs are drawn from.
    pub fn font(&self) -> &Font {
        &self.font
    }
    /// Cell size in pixels.
    pub fn cell_size(&self) -> (u32, u32) {
        self.cell
    }
    /// Slots per atlas row.
    pub fn cols(&self) -> u32 {
        self.cols
    }
    /// Atlas size in pixels.
    pub fn size(&self) -> (u32, u32) {
        (self.cols * self.cell.0, self.rows * self.cell.1)
    }
    /// The coverage texture (one byte per pixel, row-major).
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
    /// How many slots fit.
    pub fn capacity(&self) -> u32 {
        self.cols * self.rows
    }

    /// Top-left pixel of a slot.
    pub fn slot_origin(&self, slot: u32) -> (u32, u32) {
        ((slot % self.cols) * self.cell.0, (slot / self.cols) * self.cell.1)
    }

    /// The slot for `ch`, rasterizing it on first use. Missing glyphs (or a
    /// full atlas) give [`SLOT_TOFU`].
    pub fn slot(&mut self, ch: char) -> u32 {
        if let Some(&s) = self.map.get(&ch) {
            return s;
        }
        let slot = match self.font.rasterize(ch) {
            Some(mask) if self.next < self.capacity() => {
                let s = self.next;
                self.next += 1;
                self.write(s, &mask);
                s
            }
            _ => SLOT_TOFU,
        };
        self.map.insert(ch, slot);
        slot
    }

    /// Coverage of pixel `(x, y)` inside a slot.
    pub fn coverage(&self, slot: u32, x: u32, y: u32) -> u8 {
        let (ox, oy) = self.slot_origin(slot);
        let w = self.cols * self.cell.0;
        self.pixels[((oy + y) * w + ox + x) as usize]
    }

    /// Slots written since the last call; upload these to the GPU.
    pub fn take_dirty(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.dirty)
    }

    /// The pixels of one slot, row-major (for uploads).
    pub fn slot_pixels(&self, slot: u32) -> Vec<u8> {
        let (ox, oy) = self.slot_origin(slot);
        let w = self.cols * self.cell.0;
        let mut out = Vec::with_capacity((self.cell.0 * self.cell.1) as usize);
        for y in 0..self.cell.1 {
            let start = ((oy + y) * w + ox) as usize;
            out.extend_from_slice(&self.pixels[start..start + self.cell.0 as usize]);
        }
        out
    }

    fn write(&mut self, slot: u32, mask: &Mask) {
        let (ox, oy) = self.slot_origin(slot);
        let w = self.cols * self.cell.0;
        for y in 0..self.cell.1.min(mask.h) {
            for x in 0..self.cell.0.min(mask.w) {
                self.pixels[((oy + y) * w + ox + x) as usize] = mask.get(x, y);
            }
        }
        self.dirty.push(slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::FontSpec;

    #[test]
    fn slots_are_cached_and_dirty_once() {
        let mut a = Atlas::new(FontSpec::builtin_8x8().load().unwrap());
        a.take_dirty();
        let s = a.slot('A');
        assert!(s >= 2);
        assert_eq!(a.slot('A'), s);
        assert_eq!(a.take_dirty(), vec![s]);
        assert!(a.take_dirty().is_empty());
        assert_eq!(a.slot(' '), SLOT_BLANK);
        assert_eq!(a.slot('\u{10FFFD}'), SLOT_TOFU);
        assert_eq!(a.slot_pixels(s).len(), 64);
    }
}
