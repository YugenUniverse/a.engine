//! Art as pictures: a frame as a PNG, the frames as a GIF, drawn in a font
//! (`FontSpec::default()`: the engine's bundled Noto Sans Mono; or a
//! CP437 sheet, any TTF).

use ae_core::{Blend, Grid, Rgba, pt};
use ae_font::{Atlas, FontSpec, Image};

use crate::{Document, IoError};

fn atlas(font: &FontSpec) -> Result<Atlas, IoError> {
    Ok(Atlas::new(font.load().map_err(|e| IoError::Format(format!("font: {e}")))?))
}

/// `g` drawn in `font` over `backdrop` (transparent cells show it).
fn draw(g: &Grid, atlas: &mut Atlas, backdrop: Rgba) -> Image {
    let mut on = Grid::filled(g.width(), g.height(), ae_core::Cell::new(' ', Rgba::WHITE, backdrop));
    on.blit(g, pt(0, 0), Blend::Over);
    ae_font::software::render(&on, atlas)
}

/// A grid as a picture (transparent cells black), `scale` times its size.
pub fn png(g: &Grid, font: &FontSpec) -> Result<Image, IoError> {
    png_with(g, font, Rgba::BLACK, 1)
}

/// A grid as a picture over `backdrop`, `scale` times the font's size.
pub fn png_with(g: &Grid, font: &FontSpec, backdrop: Rgba, scale: u32) -> Result<Image, IoError> {
    let mut atlas = atlas(font)?;
    let img = draw(g, &mut atlas, backdrop);
    Ok(if scale > 1 { img.upscale(scale) } else { img })
}

/// The document's frames as an animated GIF (each its own time, looping
/// for ever), drawn in `font` over black.
pub fn gif(doc: &Document, font: &FontSpec) -> Result<Vec<u8>, IoError> {
    gif_with(doc, font, Rgba::BLACK, 1)
}

/// The frames as a GIF over `backdrop`, `scale` times the font's size.
pub fn gif_with(doc: &Document, font: &FontSpec, backdrop: Rgba, scale: u32) -> Result<Vec<u8>, IoError> {
    doc.check()?;
    let mut atlas = atlas(font)?;
    let frames: Vec<Image> = (0..doc.frames.len())
        .map(|i| {
            let img = draw(&doc.flatten(i), &mut atlas, backdrop);
            if scale > 1 { img.upscale(scale) } else { img }
        })
        .collect();
    let (w, h) = (frames[0].w, frames[0].h);
    if w > u16::MAX as u32 || h > u16::MAX as u32 {
        return Err(IoError::Format(format!("{w}×{h} is too big for a GIF")));
    }
    let gerr = |e: gif::EncodingError| IoError::Format(format!("gif: {e}"));
    let mut out = Vec::new();
    {
        let mut enc = gif::Encoder::new(&mut out, w as u16, h as u16, &[]).map_err(gerr)?;
        enc.set_repeat(gif::Repeat::Infinite).map_err(gerr)?;
        for (img, f) in frames.into_iter().zip(&doc.frames) {
            let mut rgba = img.rgba;
            let mut frame = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut rgba, 10);
            // (Hundredths of a second; browsers slow anything under 2.)
            frame.delay = (f.duration * 100.0).round().clamp(2.0, 65535.0) as u16;
            enc.write_frame(&frame).map_err(gerr)?;
        }
    }
    Ok(out)
}
