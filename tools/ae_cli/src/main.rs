//! `ae`: a.engine command-line tools.
//!
//!     ae convert photo.jpg                      # ANSI colors to the terminal
//!     ae convert photo.jpg --mode edges --cols 120 --out art.txt
//!     ae convert logo.png --mode braille --color mono:#8f8 --out logo.ans
//!     ae convert scene.png --mode shapes --out preview.png
//!     ae show walk.aeg                          # play it in the terminal
//!     ae export walk.aeg walk.gif --scale 2
//!     ae export old.xp new.aeg
//!     ae new my_game --template 3d              # a game to start from
//!     ae pack night_garden --example --archive  # a game to ship
//!     ae web rogue_demo --example --serve        # a game as a web page
//!
//! Run `ae help` for every option.

mod new;
mod pack;
mod web;

use std::process::ExitCode;
use std::sync::Arc;

use ae_core::Rgba;
use ae_raster::ascii::{Background, ColorStyle, GlyphSet, Mode, RAMP_LONG, Style};
use ae_raster::picture;

const HELP: &str = "\
ae convert <image> [options]     image → ASCII art

  --mode M        ramp (default) | edges | half | quad | braille | shapes
  --cols N        width in cells, 1-4096 (default: terminal width or 100)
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

ae export <in> <out> [options]   art file → art file or picture
  in:  .aeg .xp .ans .txt         out: .aeg .xp .ans .txt .png .gif
  --frame N       the frame for .xp .ans .txt .png (default 0)
  --font SPEC     font for .png and .gif
  --scale N       .png and .gif N times bigger (1-32)
  --classic       .ans as classic ANSI art (CP437, 16 colours, SAUCE)

ae show <file> [--frame N] [--once]   art in the terminal (frames play)
ae info <file>                        size, layers, frames, tags, events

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
        Some(cmd @ ("export" | "show" | "info" | "new" | "pack" | "web")) => {
            let r = match cmd {
                "export" => export(&args[1..]),
                "show" => show(&args[1..]),
                "new" => new::new(&args[1..]),
                "pack" => pack::pack(&args[1..]),
                "web" => web::web(&args[1..]),
                _ => info(&args[1..]),
            };
            match r {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("ae: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("help" | "-h" | "--help") | None => {
            print!("{HELP}{}\n{}\n{}", new::HELP, pack::HELP, web::HELP);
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
            "--cols" => cols = Some(cells(&val("--cols")?, "--cols")?),
            "--rows" => rows = cells(&val("--rows")?, "--rows")?,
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
    let cols = cols.unwrap_or_else(terminal_cols).clamp(1, MAX_CELLS);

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

/// The most cells across or down a picture is made at.
const MAX_CELLS: u32 = 4096;

/// A count of cells from the command line: a whole number, 1 to
/// [`MAX_CELLS`] (more is no picture, only memory).
fn cells(s: &str, name: &str) -> Result<u32, String> {
    s.parse::<u32>()
        .ok()
        .filter(|n| (1..=MAX_CELLS).contains(n))
        .ok_or(format!("{name}: a whole number from 1 to {MAX_CELLS}, not {s}"))
}

/// Options after the file names: `--name value` pairs and lone flags.
struct Opts {
    files: Vec<String>,
    frame: usize,
    font: ae_font::FontSpec,
    scale: u32,
    classic: bool,
    once: bool,
}

fn opts(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts { files: Vec::new(), frame: 0, font: Default::default(), scale: 1, classic: false, once: false };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |n: &str| it.next().cloned().ok_or(format!("{n} needs a value"));
        match a.as_str() {
            "--frame" => o.frame = val("--frame")?.parse().map_err(|_| "--frame: a number")?,
            "--scale" => {
                o.scale = val("--scale")?.parse().ok().filter(|s| (1..=32).contains(s)).ok_or("--scale: 1 to 32")?
            }
            "--font" => o.font = ae_font::FontSpec::parse(&val("--font")?).map_err(|e| e.to_string())?,
            "--classic" => o.classic = true,
            "--once" => o.once = true,
            f if f.starts_with("--") => return Err(format!("unknown option {f}")),
            f => o.files.push(f.to_string()),
        }
    }
    Ok(o)
}

fn load(path: &str) -> Result<ae_io::Document, String> {
    ae_io::load(path).map_err(|e| format!("{path}: {e}"))
}

fn export(args: &[String]) -> Result<(), String> {
    let o = opts(args)?;
    let [input, out] = &o.files[..] else { return Err("export <in> <out>".into()) };
    let doc = load(input)?;
    if o.frame >= doc.frames.len() {
        return Err(format!("{input} has {} frames", doc.frames.len()));
    }
    let err = |e: ae_io::IoError| format!("{out}: {e}");
    let ext = out.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let bytes = match ext.as_str() {
        "png" => {
            let img = ae_io::image::png_with(&doc.flatten(o.frame), &o.font, Rgba::BLACK, o.scale).map_err(err)?;
            img.save_png(out)?;
            None
        }
        "gif" => Some(ae_io::image::gif_with(&doc, &o.font, Rgba::BLACK, o.scale).map_err(err)?),
        "ans" if o.classic => Some(ae_io::ansi::write_classic(&doc.flatten(o.frame), "")),
        "ans" => Some(ae_io::ansi::write(&doc.flatten(o.frame)).into_bytes()),
        "txt" => Some(doc.flatten(o.frame).to_text().into_bytes()),
        "xp" => {
            let lost = ae_io::xp::unmapped(&doc, o.frame);
            if !lost.is_empty() {
                eprintln!("ae: .xp holds CP437 only; written as ?: {}", lost.iter().collect::<String>());
            }
            Some(ae_io::xp::write(&doc, o.frame).map_err(err)?)
        }
        "aeg" => Some(ae_io::aeg::write(&doc).map_err(err)?.into_bytes()),
        e => return Err(format!("{out}: unknown format .{e}")),
    };
    if let Some(b) = bytes {
        std::fs::write(out, b).map_err(|e| format!("{out}: {e}"))?;
    }
    eprintln!(
        "ae: wrote {out} ({}×{}, {} frames, {} layers)",
        doc.width,
        doc.height,
        doc.frames.len(),
        doc.layers.len()
    );
    Ok(())
}

fn show(args: &[String]) -> Result<(), String> {
    let o = opts(args)?;
    let [input] = &o.files[..] else { return Err("show <file>".into()) };
    let doc = load(input)?;
    if doc.frames.len() == 1 || o.once || std::env::var_os("AE_EXIT_AFTER").is_some() {
        print!("{}", ae_io::ansi::write(&doc.flatten(o.frame.min(doc.frames.len() - 1))));
        return Ok(());
    }
    // Plays until Ctrl-C: draws each frame over the last.
    let anim = doc.animation();
    let tag = anim.tags.first().map_or(String::new(), |t| t.name.clone());
    let mut player = ae_core::AnimPlayer::new(&anim, &tag);
    let step = 1.0 / 60.0;
    let mut shown = usize::MAX;
    loop {
        if player.frame() != shown {
            if shown != usize::MAX {
                print!("\x1b[{}A", doc.height);
            }
            shown = player.frame();
            print!("{}", ae_io::ansi::write(&anim.frames[shown].grid));
            use std::io::Write;
            let _ = std::io::stdout().flush();
        }
        std::thread::sleep(std::time::Duration::from_secs_f32(step));
        player.update(&anim, step);
        if player.finished() {
            return Ok(());
        }
    }
}

fn info(args: &[String]) -> Result<(), String> {
    let o = opts(args)?;
    let [input] = &o.files[..] else { return Err("info <file>".into()) };
    let d = load(input)?;
    println!("{input}: {}×{} cells", d.width, d.height);
    for l in &d.layers {
        let hidden = if l.visible { "" } else { " (hidden)" };
        println!("  layer {:?}{hidden}", l.name);
    }
    let time: f32 = d.frames.iter().map(|f| f.duration).sum();
    println!("  {} frames, {time:.2} s", d.frames.len());
    for t in &d.tags {
        println!("  tag {:?}: frames {}..={} {:?}", t.name, t.from, t.to, t.playback);
    }
    for e in &d.events {
        println!("  event {:?} on frame {}", e.name, e.frame);
    }
    Ok(())
}

fn terminal_cols() -> u32 {
    std::env::var("COLUMNS").ok().and_then(|c| c.parse().ok()).unwrap_or(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    /// Sizes past what a picture can be are refused when read, with the
    /// option named, rather than tried (`--cols 99999999` asked for 53 PB
    /// and aborted; `--scale 100000` ran out of memory).
    #[test]
    fn sizes_out_of_range_are_refused() {
        for a in ["--cols 99999999", "--cols 0", "--cols -5", "--cols nan", "--rows 0", "--rows 1e12"] {
            let e = convert(&args(&format!("missing.png {a}"))).unwrap_err();
            let opt = a.split(' ').next().unwrap();
            assert!(e.contains(opt), "{a}: {e}");
        }
        for a in ["--scale 0", "--scale 100000"] {
            let e = opts(&args(&format!("a.aeg b.png {a}"))).err().unwrap();
            assert!(e.contains("--scale"), "{a}: {e}");
        }
        assert!(opts(&args("a.aeg b.png --scale 4")).is_ok());
        assert!(convert(&args("missing.png --cols 80 --rows 40")).unwrap_err().contains("missing.png"));
    }
}
