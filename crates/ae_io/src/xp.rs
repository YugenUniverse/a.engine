//! REXPaint's `.xp`: gzip over little-endian numbers. A version (negative;
//! files from before versions start with the layer count), the layer
//! count, then each layer's width, height and cells, column by column:
//! the glyph's code (CP437 for codes under 256), the foreground's and the
//! background's red, green and blue. A background of magenta (255, 0, 255)
//! marks a transparent cell.
//!
//! An `.xp` is one image: reading gives one frame; writing takes one
//! frame's layers. Colours lose their alpha; glyphs outside CP437 can't
//! be written (they become `?`: see [`unmapped`]).

use std::io::{Read, Write};

use ae_core::{Blend, Cell, Grid, Rgba, cp437, pt};

use crate::{Document, Frame, IoError, LayerInfo, bad};

/// The transparent background.
pub const KEY: Rgba = Rgba::rgb(255, 0, 255);

fn glyph_of(code: u32) -> char {
    match code {
        0 => ' ',
        1..=255 => cp437::to_char(code as u8),
        _ => char::from_u32(code).unwrap_or('?'),
    }
}

struct Reader<'a> {
    raw: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], IoError> {
        let b = self.raw.get(self.at..self.at + n).ok_or_else(|| IoError::Format("an .xp cut short".into()))?;
        self.at += n;
        Ok(b)
    }

    fn int(&mut self) -> Result<i32, IoError> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// A document from `.xp` bytes.
pub fn read(bytes: &[u8]) -> Result<Document, IoError> {
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut raw)
        .map_err(|e| IoError::Format(format!("not .xp (gzip): {e}")))?;
    let mut r = Reader { raw: &raw, at: 0 };
    let first = r.int()?;
    let count = if first < 0 { r.int()? } else { first };
    if !(1..=64).contains(&count) {
        return bad(format!("{count} layers"));
    }
    let mut grids = Vec::new();
    for _ in 0..count {
        let (w, h) = (r.int()?, r.int()?);
        if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
            return bad(format!("a layer {w}×{h}"));
        }
        let need = (w * h) as usize * 10;
        let cells = r.take(need)?;
        let mut g = Grid::transparent(w, h);
        for x in 0..w {
            for y in 0..h {
                let c = &cells[((x * h + y) * 10) as usize..][..10];
                let code = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                let fg = Rgba::rgb(c[4], c[5], c[6]);
                let bg = Rgba::rgb(c[7], c[8], c[9]);
                if bg != KEY {
                    g.set(pt(x, y), Cell::new(glyph_of(code), fg, bg));
                }
            }
        }
        grids.push(g);
    }
    // (Layers may differ in size: all take the first's.)
    let (w, h) = (grids[0].width(), grids[0].height());
    let layers = grids
        .into_iter()
        .map(|g| {
            let mut out = Grid::transparent(w, h);
            out.blit(&g, pt(0, 0), Blend::Replace);
            out
        })
        .collect::<Vec<_>>();
    let mut doc = Document::new(w, h);
    doc.layers = (0..layers.len()).map(|i| LayerInfo::new(&format!("layer {}", i + 1))).collect();
    doc.frames = vec![Frame { layers, duration: 0.1 }];
    Ok(doc)
}

/// Frame `frame`'s layers as `.xp` bytes. A cell with a glyph over a
/// transparent background takes the colour under it (REXPaint has no
/// see-through glyphs); hidden layers are written too.
pub fn write(doc: &Document, frame: usize) -> Result<Vec<u8>, IoError> {
    doc.check()?;
    let f = doc.frames.get(frame).ok_or_else(|| IoError::Format(format!("no frame {frame}")))?;
    let (w, h) = (doc.width, doc.height);
    let mut raw = Vec::with_capacity(8 + f.layers.len() * (8 + (w * h) as usize * 10));
    raw.extend((-1i32).to_le_bytes());
    raw.extend((f.layers.len() as i32).to_le_bytes());
    let mut below = Grid::new(w, h);
    for (li, g) in f.layers.iter().enumerate() {
        raw.extend(w.to_le_bytes());
        raw.extend(h.to_le_bytes());
        for x in 0..w {
            for y in 0..h {
                let c = g.get(pt(x, y)).copied().unwrap_or(Cell::TRANSPARENT);
                let blank = c.glyph == ' ' || c.glyph == '\0';
                let (code, fg, bg) = if c.bg.a == 0 && blank {
                    (32u32, Rgba::BLACK, KEY)
                } else {
                    let bg = if c.bg.a == 0 { below.get(pt(x, y)).map_or(Rgba::BLACK, |b| b.bg) } else { c.bg };
                    let code = if blank { 32 } else { cp437::from_char(c.glyph).map_or(b'?' as u32, |b| b as u32) };
                    // (Pure magenta would read back as transparent.)
                    let bg = if bg.r == 255 && bg.g == 0 && bg.b == 255 { Rgba::rgb(254, 0, 254) } else { bg };
                    (code, c.fg, bg)
                };
                raw.extend(code.to_le_bytes());
                raw.extend([fg.r, fg.g, fg.b, bg.r, bg.g, bg.b]);
            }
        }
        if doc.layers.get(li).is_none_or(|l| l.visible) {
            below.blit(g, pt(0, 0), Blend::Over);
        }
    }
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw)?;
    Ok(z.finish()?)
}

/// Glyphs in frame `frame` that `.xp` can't hold (outside CP437), each once.
pub fn unmapped(doc: &Document, frame: usize) -> Vec<char> {
    let mut out = Vec::new();
    for g in doc.frames.get(frame).map_or(&[][..], |f| &f.layers[..]) {
        for y in 0..g.height() {
            for c in g.row(y) {
                if c.glyph != '\0' && cp437::from_char(c.glyph).is_none() && !out.contains(&c.glyph) {
                    out.push(c.glyph);
                }
            }
        }
    }
    out
}
