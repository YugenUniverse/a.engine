//! Pictures → glyphs: load an image, size it for the grid, convert.

use std::path::Path;

use ae_core::{Grid, Rect};

use crate::ascii::{Style, draw};
use crate::render::Raster;

pub use image::RgbaImage;

/// Reads an image file (PNG, JPEG, ...).
pub fn load(path: impl AsRef<Path>) -> Result<RgbaImage, String> {
    let path = path.as_ref();
    let bytes = ae_core::files::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    image::load_from_memory(&bytes).map(|i| i.to_rgba8()).map_err(|e| format!("{}: {e}", path.display()))
}

/// The largest `cols × rows` that fits `max_cols × max_rows` and keeps the
/// picture's shape, for cells `cell_aspect` (width / height) wide.
pub fn fit_cells(img_w: u32, img_h: u32, max_cols: u32, max_rows: u32, cell_aspect: f32) -> (u32, u32) {
    let (w, h) = (img_w.max(1) as f32, img_h.max(1) as f32);
    let ratio = w / h / cell_aspect.max(1e-3); // cols per row
    let mut cols = max_cols.max(1) as f32;
    let mut rows = cols / ratio;
    if rows > max_rows.max(1) as f32 {
        rows = max_rows.max(1) as f32;
        cols = rows * ratio;
    }
    (cols.round().max(1.0) as u32, rows.round().max(1.0) as u32)
}

/// Resample a picture to exactly `cols × sub.0` by `rows × sub.1` pixels.
pub fn to_raster(img: &RgbaImage, cols: u32, rows: u32, sub: (u32, u32), cell_aspect: f32) -> Raster {
    let (w, h) = (cols.max(1) * sub.0.max(1), rows.max(1) * sub.1.max(1));
    let small = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
    Raster::from_rgba(w as usize, h as usize, small.as_raw(), cell_aspect * sub.1 as f32 / sub.0 as f32)
}

/// Convert a picture into a new grid at most `max_cols × max_rows` cells.
pub fn convert(img: &RgbaImage, max_cols: u32, max_rows: u32, cell_aspect: f32, style: &Style) -> Grid {
    let (cols, rows) = fit_cells(img.width(), img.height(), max_cols, max_rows, cell_aspect);
    let sub = style
        .glyphs
        .as_ref()
        .filter(|_| style.mode == crate::Mode::Shapes)
        .map_or(style.mode.sub(), |g| (g.sx as u32, g.sy as u32));
    let r = to_raster(img, cols, rows, sub, cell_aspect);
    let mut g = Grid::new(cols as i32, rows as i32);
    draw(&r, &mut g, Rect::new(0, 0, cols as i32, rows as i32), style);
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_shape() {
        // A square picture on 1:2 cells needs twice as many columns as rows.
        assert_eq!(fit_cells(100, 100, 80, 80, 0.5), (80, 40));
        assert_eq!(fit_cells(100, 100, 200, 30, 0.5), (60, 30));
        assert_eq!(fit_cells(400, 100, 40, 40, 1.0), (40, 10));
    }

    #[test]
    fn converts_a_gradient() {
        let img = RgbaImage::from_fn(64, 32, |x, _| image::Rgba([(x * 4) as u8, (x * 4) as u8, (x * 4) as u8, 255]));
        let g = convert(&img, 16, 16, 0.5, &Style::default());
        assert_eq!((g.width(), g.size().y), (16, 4));
        let first = g.to_text().lines().next().unwrap().to_string();
        assert!(first.starts_with(' ') && first.trim_end().ends_with('@'), "{first:?}");
    }
}
