//! a.engine art files.
//!
//! A [`Document`] is a piece of ASCII art as drawn: layers (named, shown or
//! hidden, locked, blended) over frames (each its own time on screen), tags
//! (named ranges: "walk", "attack") and events on frames. It flattens to a
//! [`Grid`] per frame, or to an [`Animation`] for a game to play.
//!
//! Formats, in and out:
//! - `.aeg`: the engine's own; everything above, versioned, as readable
//!   text ([`aeg`]).
//! - `.xp`: REXPaint's (layers of one image; CP437 glyphs) ([`xp`]).
//! - `.ans`: ANSI art, the classic kind (CP437 bytes, 16 colours, SAUCE
//!   record) and the modern (UTF-8, 256 and 24-bit colours) ([`ansi`]).
//! - `.txt`: plain text.
//! - Out only: `.png` (a frame drawn in a font), `.gif` (the frames, each
//!   its own time) ([`image`]).
//!
//! [`load`] and [`save`] pick the format by the file's extension.

#![warn(missing_docs)]

use std::path::Path;

use ae_core::{AnimFrame, Animation, Blend, Cell, FrameEvent, Grid, Tag, pt};

pub mod aeg;
pub mod ansi;
pub mod image;
pub mod xp;

/// Something read or written that went wrong.
#[derive(Debug)]
pub enum IoError {
    /// The file couldn't be read or written.
    Io(std::io::Error),
    /// Not what the format says should be there.
    Format(String),
    /// A format this doesn't know (by the extension).
    Unknown(String),
}

impl std::fmt::Display for IoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IoError::Io(e) => write!(f, "{e}"),
            IoError::Format(e) => write!(f, "{e}"),
            IoError::Unknown(e) => write!(f, "unknown format: {e}"),
        }
    }
}

impl std::error::Error for IoError {}

impl From<std::io::Error> for IoError {
    fn from(e: std::io::Error) -> Self {
        IoError::Io(e)
    }
}

pub(crate) fn bad<T>(m: impl Into<String>) -> Result<T, IoError> {
    Err(IoError::Format(m.into()))
}

/// A layer's name and how it's drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerInfo {
    /// Its name in an editor.
    pub name: String,
    /// Hidden layers are left out when flattening.
    pub visible: bool,
    /// Not to be drawn on (an editor's lock; drawn as usual).
    pub locked: bool,
    /// How it combines with the layers below.
    pub blend: Blend,
}

impl LayerInfo {
    /// A visible, unlocked layer drawn over the ones below.
    pub fn new(name: &str) -> Self {
        Self { name: name.into(), visible: true, locked: false, blend: Blend::Over }
    }
}

/// A frame: a grid per layer, and its time on screen (s).
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// One grid per layer, in the document's layer order.
    pub layers: Vec<Grid>,
    /// Seconds on screen.
    pub duration: f32,
}

/// A piece of ASCII art: layers over frames, tags and events.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// Size in cells (every layer of every frame).
    pub width: i32,
    /// Size in cells.
    pub height: i32,
    /// The layers, bottom first.
    pub layers: Vec<LayerInfo>,
    /// The frames, in play order.
    pub frames: Vec<Frame>,
    /// Named frame ranges ("walk", "attack").
    pub tags: Vec<Tag>,
    /// Names on frames, told when the frame starts playing.
    pub events: Vec<FrameEvent>,
    /// The artist's palette (kept with the art; not every colour used).
    pub palette: Vec<ae_core::Rgba>,
}

impl Document {
    /// One transparent layer, one frame of 0.1 s.
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            layers: vec![LayerInfo::new("layer 1")],
            frames: vec![Frame { layers: vec![Grid::transparent(width, height)], duration: 0.1 }],
            tags: Vec::new(),
            events: Vec::new(),
            palette: Vec::new(),
        }
    }

    /// A grid as a one-layer, one-frame document.
    pub fn from_grid(g: &Grid) -> Self {
        let mut d = Self::new(g.width(), g.height());
        d.frames[0].layers[0] = g.clone();
        d
    }

    /// An animation's frames as one layer each.
    pub fn from_animation(a: &Animation) -> Self {
        let (w, h) = a.frames.first().map_or((1, 1), |f| (f.grid.width(), f.grid.height()));
        let mut d = Self::new(w, h);
        d.frames = a
            .frames
            .iter()
            .map(|f| {
                let mut g = Grid::transparent(w, h);
                g.blit(&f.grid, pt(0, 0), Blend::Replace);
                Frame { layers: vec![g], duration: f.duration }
            })
            .collect();
        if d.frames.is_empty() {
            d.frames.push(Frame { layers: vec![Grid::transparent(w, h)], duration: 0.1 });
        }
        d.tags = a.tags.clone();
        d.events = a.events.clone();
        d
    }

    /// Frame `i`'s visible layers, bottom to top, onto a transparent grid.
    pub fn flatten(&self, i: usize) -> Grid {
        let mut out = Grid::transparent(self.width, self.height);
        if let Some(f) = self.frames.get(i) {
            for (info, g) in self.layers.iter().zip(&f.layers) {
                if info.visible {
                    out.blit(g, pt(0, 0), info.blend);
                }
            }
        }
        out
    }

    /// Every frame flattened, with the tags and events: for a game to play.
    pub fn animation(&self) -> Animation {
        Animation {
            frames: (0..self.frames.len())
                .map(|i| AnimFrame { grid: self.flatten(i), duration: self.frames[i].duration })
                .collect(),
            tags: self.tags.clone(),
            events: self.events.clone(),
        }
    }

    /// Adds a layer on top (transparent in every frame).
    pub fn add_layer(&mut self, name: &str) -> usize {
        self.layers.push(LayerInfo::new(name));
        for f in &mut self.frames {
            f.layers.push(Grid::transparent(self.width, self.height));
        }
        self.layers.len() - 1
    }

    /// Adds a frame after the last (a copy of it, or transparent).
    pub fn add_frame(&mut self, copy_last: bool) -> usize {
        let f = match self.frames.last() {
            Some(last) if copy_last => last.clone(),
            last => Frame {
                layers: self.layers.iter().map(|_| Grid::transparent(self.width, self.height)).collect(),
                duration: last.map_or(0.1, |l| l.duration),
            },
        };
        self.frames.push(f);
        self.frames.len() - 1
    }

    /// Checks that every frame has a grid per layer, all the right size.
    pub fn check(&self) -> Result<(), IoError> {
        if self.frames.is_empty() || self.layers.is_empty() {
            return bad("no frames or no layers");
        }
        for (i, f) in self.frames.iter().enumerate() {
            if f.layers.len() != self.layers.len() {
                return bad(format!("frame {i}: {} layers, not {}", f.layers.len(), self.layers.len()));
            }
            if f.layers.iter().any(|g| g.width() != self.width || g.height() != self.height) {
                return bad(format!("frame {i}: a layer not {}×{}", self.width, self.height));
            }
        }
        for t in &self.tags {
            if t.from > t.to || t.to >= self.frames.len() {
                return bad(format!("tag `{}`: frames {}..={} of {}", t.name, t.from, t.to, self.frames.len()));
            }
        }
        Ok(())
    }
}

/// Plain text as a grid (light grey on transparent; tabs to 8).
pub fn from_text(text: &str) -> Grid {
    let rows: Vec<String> = text
        .lines()
        .map(|l| {
            let mut out = String::new();
            for c in l.chars() {
                if c == '\t' {
                    let n = 8 - out.chars().count() % 8;
                    out.extend(std::iter::repeat_n(' ', n));
                } else {
                    out.push(c);
                }
            }
            out
        })
        .collect();
    let w = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0).max(1) as i32;
    let mut g = Grid::transparent(w, rows.len().max(1) as i32);
    for (y, r) in rows.iter().enumerate() {
        for (x, c) in r.chars().enumerate() {
            if c != ' ' {
                g.set(pt(x as i32, y as i32), Cell::new(c, ansi::VGA[7], ae_core::Rgba::TRANSPARENT));
            }
        }
    }
    g
}

fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Reads a document by its extension: `.aeg`, `.xp`, `.ans` (and `.asc`,
/// `.diz`, `.nfo`), `.txt`.
pub fn load(path: impl AsRef<Path>) -> Result<Document, IoError> {
    let path = path.as_ref();
    let bytes = ae_core::files::read(path)?;
    match ext(path).as_str() {
        "aeg" => aeg::read(&String::from_utf8_lossy(&bytes)),
        "xp" => xp::read(&bytes),
        "ans" | "asc" | "diz" | "nfo" => Ok(Document::from_grid(&ansi::read(&bytes, None))),
        "txt" | "" => Ok(Document::from_grid(&from_text(&String::from_utf8_lossy(&bytes)))),
        e => Err(IoError::Unknown(e.into())),
    }
}

/// Writes a document by its extension: `.aeg` (all of it), `.xp` (frame
/// 0's layers), `.ans` / `.txt` (frame 0 flattened), `.png` (frame 0
/// drawn in the default font), `.gif` (every frame).
pub fn save(doc: &Document, path: impl AsRef<Path>) -> Result<(), IoError> {
    let path = path.as_ref();
    match ext(path).as_str() {
        "aeg" => std::fs::write(path, aeg::write(doc)?)?,
        "xp" => std::fs::write(path, xp::write(doc, 0)?)?,
        "ans" => std::fs::write(path, ansi::write(&doc.flatten(0)))?,
        "txt" => std::fs::write(path, doc.flatten(0).to_text())?,
        "png" => image::png(&doc.flatten(0), &Default::default())?.save_png(path).map_err(IoError::Format)?,
        "gif" => std::fs::write(path, image::gif(doc, &Default::default())?)?,
        e => return Err(IoError::Unknown(e.into())),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
