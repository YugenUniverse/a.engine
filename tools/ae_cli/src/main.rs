//! `ae`: a.engine command-line tools.
//!
//!     ae convert photo.jpg                      # ANSI colors to the terminal
//!     ae convert photo.jpg --mode edges --cols 120 --out art.txt
//!     ae convert logo.png --mode braille --color mono:#8f8 --out logo.ans
//!     ae convert scene.png --mode shapes --out preview.png
//!
//! Run `ae help` for every option.

use std::process::ExitCode;
use std::sync::Arc;

use ae_core::Rgba;
use ae_raster::ascii::{Background, ColorStyle, GlyphSet, Mode, RAMP_LONG, Style};
use ae_raster::picture;

const HELP: &str = "\
ae convert <image> [options]     image → ASCII art

  --mode M        ramp (default) | edges | half | quad | braille | shapes
  --cols N        width in cells (default: terminal width or 100)
  --rows N        height limit in cells (default: no limit)
  --color C       full (default) | gray | mono:#rrggbb
  --bg B          keep (default) | black | shade[:0.3] | #rrggbb
  --ramp TEXT     dark→bright characters (\"long\" = a 70-step ramp)
  --dither        ordered dithering
  --threshold F   braille: brightness that turns a dot on (default 0.25)
  --exposure F    brightness multiplier (default 1)
  --gamma F       < 1 brightens shadows (default 1)
  --invert        swap dark and bright (for light backgrounds)
  --aspect F      cell width / height (default 0.5; PNG output uses the font's)
  --font SPEC     font for shapes and PNG (default, 8x8, file.ttf:16, sheet.png)
  --out FILE      .txt plain text, .ans ANSI colors, .png picture
                  (default: ANSI to the terminal)
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("convert") => match convert(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("ae: {e}");
                ExitCode::FAILURE
            }
        },
        Some("help" | "-h" | "--help") | None => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("ae: unknown command {other:?}\n\n{HELP}");
            ExitCode::FAILURE
        }
    }
}

fn convert(args: &[String]) -> Result<(), String> {
    let mut input = None;
    let mut style = Style::default();
    let mut cols: Option<u32> = None;
    let mut rows = u32::MAX / 4;
    let mut aspect: Option<f32> = None;
    let mut out: Option<String> = None;
    let mut font_spec = ae_font::FontSpec::default();
    let mut invert = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        let num = |s: String, name: &str| s.parse::<f32>().map_err(|_| format!("{name}: not a number: {s}"));
        match a.as_str() {
            "--mode" => {
                let v = val("--mode")?;
                style.mode = Mode::parse(&v).ok_or(format!("unknown mode {v:?}"))?;
            }
            "--cols" => cols = Some(num(val("--cols")?, "--cols")? as u32),
            "--rows" => rows = num(val("--rows")?, "--rows")? as u32,
            "--color" => {
                let v = val("--color")?;
                style.color = match v.as_str() {
                    "full" => ColorStyle::Full,
                    "gray" | "grey" | "none" => ColorStyle::Gray,
                    m if m.starts_with("mono:") => {
                        ColorStyle::Mono(Rgba::hex(&m[5..]).ok_or(format!("bad color {:?}", &m[5..]))?)
                    }
                    _ => return Err(format!("unknown color style {v:?}")),
                };
            }
            "--bg" => {
                let v = val("--bg")?;
                style.background = match v.as_str() {
                    "keep" | "none" => Background::Keep,
                    "black" => Background::Solid(Rgba::BLACK),
                    "shade" => Background::Shade(0.3),
                    s if s.starts_with("shade:") => Background::Shade(num(s[6..].to_string(), "--bg shade")?),
                    s => Background::Solid(Rgba::hex(s).ok_or(format!("bad background {s:?}"))?),
                };
            }
            "--ramp" => {
                let v = val("--ramp")?;
                style.ramp = if v == "long" { RAMP_LONG.chars().collect() } else { v.chars().collect() };
                if style.ramp.is_empty() {
                    return Err("--ramp is empty".into());
                }
            }
            "--dither" => style.dither = true,
            "--threshold" => style.dot_threshold = num(val("--threshold")?, "--threshold")?,
            "--invert" => invert = true,
            "--exposure" => style.exposure = num(val("--exposure")?, "--exposure")?,
            "--gamma" => style.gamma = num(val("--gamma")?, "--gamma")?,
            "--aspect" => aspect = Some(num(val("--aspect")?, "--aspect")?),
            "--font" => font_spec = ae_font::FontSpec::parse(&val("--font")?).map_err(|e| e.to_string())?,
            "--out" | "-o" => out = Some(val("--out")?),
            s if s.starts_with('-') => return Err(format!("unknown option {s:?}")),
            s => input = Some(s.to_string()),
        }
    }
    let input = input.ok_or("convert: which image?")?;
    let png_out = out.as_deref().is_some_and(|o| o.ends_with(".png"));
    let needs_font = png_out || style.mode == Mode::Shapes;
    let font = if needs_font { Some(font_spec.load().map_err(|e| e.to_string())?) } else { None };
    let aspect = aspect.unwrap_or_else(|| match (&font, png_out) {
        (Some(f), true) => f.cell_size().0 as f32 / f.cell_size().1 as f32,
        _ => 0.5,
    });
    if let (Mode::Shapes, Some(f)) = (style.mode, &font) {
        let (sx, sy) = Mode::Shapes.sub();
        style.glyphs = Some(Arc::new(GlyphSet::from_font(f, ae_raster::ascii::ASCII, sx as usize, sy as usize)));
    }
    if invert {
        style.ramp.reverse();
    }
    let cols = cols.unwrap_or_else(terminal_cols);

    let img = picture::load(&input)?;
    let grid = picture::convert(&img, cols, rows, aspect, &style);
    match out {
        None => print!("{}", grid.to_ansi()),
        Some(path) if path.ends_with(".png") => {
            let mut atlas = ae_font::Atlas::new(font.unwrap());
            let img = ae_font::software::render(&grid, &mut atlas);
            img.save_png(&path)?;
            eprintln!("ae: wrote {path} ({}×{} cells, {}×{} px)", grid.width(), grid.size().y, img.w, img.h);
        }
        Some(path) => {
            let text = if path.ends_with(".ans") { grid.to_ansi() } else { grid.to_text() };
            std::fs::write(&path, text).map_err(|e| format!("{path}: {e}"))?;
            eprintln!("ae: wrote {path} ({}×{} cells)", grid.width(), grid.size().y);
        }
    }
    Ok(())
}

fn terminal_cols() -> u32 {
    std::env::var("COLUMNS").ok().and_then(|c| c.parse().ok()).unwrap_or(100)
}
