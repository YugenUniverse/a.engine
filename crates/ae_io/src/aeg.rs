//! `.aeg`: the engine's own art file, as readable text (RON).
//!
//! ```text
//! (
//!     format: "aeg", version: 1, width: 3, height: 1,
//!     colors: ["#ffffffff", "#00000000", "#ff8800ff"],
//!     palette: [2],
//!     layers: [(name: "layer 1", visible: true, locked: false, blend: "over")],
//!     frames: [(duration: 0.1, layers: [(
//!         glyphs: ["@ ."],
//!         fg: "0 2*2",        // colour indices, run-length: 2*2 is "2 2"
//!         bg: "1*3",
//!         flags: "",          // empty: none set
//!     )])],
//!     tags: [(name: "all", from: 0, to: 0, playback: "loop")],
//!     events: [(frame: 0, name: "step")],
//! )
//! ```
//!
//! Each colour the art uses is listed once; cells name them by index, row
//! by row, runs of the same written once (`index*count`). Glyph rows are
//! plain strings, so the art can be read in the file itself.

use ae_core::{Blend, Cell, CellFlags, FrameEvent, Grid, Playback, Rgba, Tag, pt};
use serde::{Deserialize, Serialize};

use crate::{Document, Frame, IoError, LayerInfo, bad};

/// The version written; older ones read too.
pub const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    format: String,
    version: u32,
    width: i32,
    height: i32,
    colors: Vec<String>,
    #[serde(default)]
    palette: Vec<usize>,
    layers: Vec<LayerFile>,
    frames: Vec<FrameFile>,
    #[serde(default)]
    tags: Vec<TagFile>,
    #[serde(default)]
    events: Vec<EventFile>,
}

#[derive(Serialize, Deserialize)]
struct LayerFile {
    name: String,
    #[serde(default = "yes")]
    visible: bool,
    #[serde(default)]
    locked: bool,
    #[serde(default = "over")]
    blend: String,
}

fn yes() -> bool {
    true
}

fn over() -> String {
    "over".into()
}

#[derive(Serialize, Deserialize)]
struct FrameFile {
    duration: f32,
    layers: Vec<CellsFile>,
}

#[derive(Serialize, Deserialize)]
struct CellsFile {
    glyphs: Vec<String>,
    fg: String,
    bg: String,
    #[serde(default)]
    flags: String,
}

#[derive(Serialize, Deserialize)]
struct TagFile {
    name: String,
    from: usize,
    to: usize,
    #[serde(default)]
    playback: String,
}

#[derive(Serialize, Deserialize)]
struct EventFile {
    frame: usize,
    name: String,
}

fn hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
}

fn unhex(s: &str) -> Result<Rgba, IoError> {
    let h = s.trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("zz"), 16);
    match h.len() {
        6 | 8 => {
            let a = if h.len() == 8 { byte(6) } else { Ok(255) };
            match (byte(0), byte(2), byte(4), a) {
                (Ok(r), Ok(g), Ok(b), Ok(a)) => Ok(Rgba::new(r, g, b, a)),
                _ => bad(format!("not a colour: {s}")),
            }
        }
        _ => bad(format!("not a colour: {s}")),
    }
}

/// Numbers, runs of the same as `n*count`.
fn runs(values: impl Iterator<Item = usize>) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut last: Option<(usize, usize)> = None;
    let flush = |l: Option<(usize, usize)>, out: &mut Vec<String>| {
        if let Some((v, n)) = l {
            out.push(if n == 1 { v.to_string() } else { format!("{v}*{n}") });
        }
    };
    for v in values {
        last = match last {
            Some((lv, n)) if lv == v => Some((lv, n + 1)),
            l => {
                flush(l, &mut out);
                Some((v, 1))
            }
        };
    }
    flush(last, &mut out);
    out.join(" ")
}

fn unruns(s: &str, n: usize) -> Result<Vec<usize>, IoError> {
    let mut out = Vec::with_capacity(n);
    for w in s.split_whitespace() {
        let (v, k) = match w.split_once('*') {
            Some((v, k)) => (v, k.parse::<usize>().map_err(|_| IoError::Format(format!("bad run `{w}`")))?),
            None => (w, 1),
        };
        let v: usize = v.parse().map_err(|_| IoError::Format(format!("bad run `{w}`")))?;
        // (Checked before growing: a corrupt count must not take the memory.)
        if k > n - out.len().min(n) {
            return bad(format!("more values than the {n} cells"));
        }
        out.extend(std::iter::repeat_n(v, k));
    }
    if out.len() != n && !(s.is_empty() && n == 0) {
        return bad(format!("{} values where {n} cells are", out.len()));
    }
    Ok(out)
}

fn blend_name(b: Blend) -> &'static str {
    match b {
        Blend::Over => "over",
        Blend::Replace => "replace",
    }
}

fn playback_name(p: Playback) -> &'static str {
    match p {
        Playback::Once => "once",
        Playback::Loop => "loop",
        Playback::PingPong => "pingpong",
    }
}

/// The document as `.aeg` text.
pub fn write(doc: &Document) -> Result<String, IoError> {
    doc.check()?;
    let mut colors: Vec<Rgba> = Vec::new();
    let mut index = |c: Rgba| match colors.iter().position(|&k| k == c) {
        Some(i) => i,
        None => {
            colors.push(c);
            colors.len() - 1
        }
    };
    let palette: Vec<usize> = doc.palette.iter().map(|&c| index(c)).collect();
    let mut frames = Vec::new();
    for f in &doc.frames {
        let mut layers = Vec::new();
        for g in &f.layers {
            let cells: Vec<Cell> = (0..g.height()).flat_map(|y| g.row(y).to_vec()).collect();
            let glyphs = (0..g.height())
                .map(|y| g.row(y).iter().map(|c| if c.glyph == '\0' { ' ' } else { c.glyph }).collect())
                .collect();
            let fg: Vec<usize> = cells.iter().map(|c| index(c.fg)).collect();
            let bg: Vec<usize> = cells.iter().map(|c| index(c.bg)).collect();
            let flags = if cells.iter().all(|c| c.flags.is_empty()) {
                String::new()
            } else {
                runs(cells.iter().map(|c| c.flags.bits() as usize))
            };
            layers.push(CellsFile { glyphs, fg: runs(fg.into_iter()), bg: runs(bg.into_iter()), flags });
        }
        frames.push(FrameFile { duration: f.duration, layers });
    }
    let file = File {
        format: "aeg".into(),
        version: VERSION,
        width: doc.width,
        height: doc.height,
        colors: colors.iter().map(|&c| hex(c)).collect(),
        palette,
        layers: doc
            .layers
            .iter()
            .map(|l| LayerFile {
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                blend: blend_name(l.blend).into(),
            })
            .collect(),
        frames,
        tags: doc
            .tags
            .iter()
            .map(|t| TagFile {
                name: t.name.clone(),
                from: t.from,
                to: t.to,
                playback: playback_name(t.playback).into(),
            })
            .collect(),
        events: doc.events.iter().map(|e| EventFile { frame: e.frame, name: e.name.clone() }).collect(),
    };
    let cfg = ron::ser::PrettyConfig::default().struct_names(false).depth_limit(4);
    ron::ser::to_string_pretty(&file, cfg).map_err(|e| IoError::Format(e.to_string()))
}

/// A document from `.aeg` text.
pub fn read(text: &str) -> Result<Document, IoError> {
    let f: File = ron::from_str(text).map_err(|e| IoError::Format(format!("not .aeg: {e}")))?;
    if f.format != "aeg" {
        return bad(format!("not .aeg (format `{}`)", f.format));
    }
    if f.version > VERSION {
        return bad(format!("made by a newer version ({}; this reads up to {VERSION})", f.version));
    }
    if f.width <= 0 || f.height <= 0 || f.width > 4096 || f.height > 4096 {
        return bad(format!("size {}×{}", f.width, f.height));
    }
    let colors: Vec<Rgba> = f.colors.iter().map(|c| unhex(c)).collect::<Result<_, _>>()?;
    let color = |i: usize| colors.get(i).copied().ok_or_else(|| IoError::Format(format!("no colour {i}")));
    let (w, h) = (f.width, f.height);
    let n = (w * h) as usize;
    let mut frames = Vec::new();
    for (fi, ff) in f.frames.iter().enumerate() {
        let mut layers = Vec::new();
        for cf in &ff.layers {
            let fg = unruns(&cf.fg, n)?;
            let bg = unruns(&cf.bg, n)?;
            let flags = if cf.flags.is_empty() { vec![0; n] } else { unruns(&cf.flags, n)? };
            if cf.glyphs.len() != h as usize {
                return bad(format!("frame {fi}: {} rows of glyphs, not {h}", cf.glyphs.len()));
            }
            let mut g = Grid::transparent(w, h);
            for (y, row) in cf.glyphs.iter().enumerate() {
                let chars: Vec<char> = row.chars().collect();
                for x in 0..w as usize {
                    let i = y * w as usize + x;
                    let glyph = chars.get(x).copied().unwrap_or(' ');
                    let flags = CellFlags::from_bits_truncate(flags[i] as u8);
                    g.set(pt(x as i32, y as i32), Cell { glyph, fg: color(fg[i])?, bg: color(bg[i])?, flags });
                }
            }
            layers.push(g);
        }
        frames.push(Frame { layers, duration: ff.duration.max(0.0) });
    }
    let doc = Document {
        width: w,
        height: h,
        layers: f
            .layers
            .into_iter()
            .map(|l| LayerInfo {
                name: l.name,
                visible: l.visible,
                locked: l.locked,
                blend: if l.blend == "replace" { Blend::Replace } else { Blend::Over },
            })
            .collect(),
        frames,
        tags: f
            .tags
            .into_iter()
            .map(|t| Tag {
                name: t.name,
                from: t.from,
                to: t.to,
                playback: match t.playback.as_str() {
                    "once" => Playback::Once,
                    "pingpong" => Playback::PingPong,
                    _ => Playback::Loop,
                },
            })
            .collect(),
        events: f.events.into_iter().map(|e| FrameEvent { frame: e.frame, name: e.name }).collect(),
        palette: f.palette.iter().map(|&i| color(i)).collect::<Result<_, _>>()?,
    };
    doc.check()?;
    Ok(doc)
}
