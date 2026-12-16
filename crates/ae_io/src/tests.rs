use super::*;
use ae_core::{CellFlags, Playback, Rgba};

/// Two layers, three frames, tags and events, colours with alpha,
/// attributes, glyphs from all over.
fn sample() -> Document {
    let mut d = Document::new(6, 3);
    d.add_layer("ink");
    d.layers[1].blend = Blend::Over;
    d.layers[0].name = "paper, \"old\"".into();
    for i in 0..3 {
        if i > 0 {
            d.add_frame(true);
        }
        let f = &mut d.frames[i];
        f.duration = 0.1 * (i + 1) as f32;
        let r = f.layers[0].rect();
        f.layers[0].fill(r, Cell::new('░', Rgba::rgb(60, 50, 40), Rgba::rgb(20, 16, 12)));
        f.layers[1].clear(Cell::TRANSPARENT);
        f.layers[1].put(pt(i as i32, 1), '@', Rgba::new(255, 200, 80, 200), Rgba::TRANSPARENT);
        f.layers[1].set(
            pt(5, 0),
            Cell {
                glyph: '★',
                fg: Rgba::rgb(255, 255, 0),
                bg: Rgba::rgb(0, 0, 90),
                flags: CellFlags::BOLD | CellFlags::UNDERLINE,
            },
        );
        f.layers[1].put(pt(0, 2), '"', Rgba::WHITE, Rgba::BLACK);
        f.layers[1].put(pt(1, 2), '\\', Rgba::WHITE, Rgba::BLACK);
    }
    d.tags.push(Tag { name: "walk".into(), from: 0, to: 2, playback: Playback::PingPong });
    d.events.push(FrameEvent { frame: 1, name: "step".into() });
    d.palette = vec![Rgba::rgb(1, 2, 3), Rgba::new(4, 5, 6, 7)];
    d
}

#[test]
fn aeg_keeps_everything() {
    let d = sample();
    let text = aeg::write(&d).unwrap();
    if std::env::var_os("AE_PRINT").is_some() {
        eprintln!("{text}");
    }
    assert!(text.contains("░░░░░░") && text.contains("@"), "the art reads in the file:\n{text}");
    let back = aeg::read(&text).unwrap();
    assert_eq!(back, d);
    // Runs keep it small: 3 frames of 2 layers of 18 cells.
    assert!(text.len() < 2500, "{} bytes", text.len());
}

#[test]
fn aeg_says_what_is_wrong() {
    let d = sample();
    let text = aeg::write(&d).unwrap();
    assert!(aeg::read(&text.replace("version: 1", "version: 9")).unwrap_err().to_string().contains("newer"));
    assert!(aeg::read(&text.replacen("fg: \"", "fg: \"0 ", 1)).is_err(), "a cell too many");
    assert!(aeg::read("(format: \"png\")").is_err());
    let mut bad = d.clone();
    bad.tags[0].to = 7;
    assert!(aeg::write(&bad).is_err());
}

#[test]
fn a_document_flattens_and_plays() {
    let d = sample();
    let g = d.flatten(1);
    assert_eq!(g.get(pt(1, 1)).unwrap().glyph, '@', "the ink over the paper");
    assert_eq!(g.get(pt(0, 1)).unwrap().glyph, '░');
    let mut hidden = d.clone();
    hidden.layers[1].visible = false;
    assert_eq!(hidden.flatten(1).get(pt(1, 1)).unwrap().glyph, '░');
    let a = d.animation();
    assert_eq!(a.frames.len(), 3);
    let mut p = ae_core::AnimPlayer::new(&a, "walk");
    assert_eq!(p.update(&a, 0.1), ["step"]);
    assert_eq!(Document::from_animation(&a).flatten(2), d.flatten(2));
}

#[test]
fn xp_round_trips_and_reads_by_the_spec() {
    let d = sample();
    let bytes = xp::write(&d, 0).unwrap();
    let back = xp::read(&bytes).unwrap();
    assert_eq!(back.layers.len(), 2);
    let (a, b) = (&d.frames[0].layers, &back.frames[0].layers);
    // The paper: CP437 glyphs and opaque colours come back as they were.
    assert_eq!(a[0], b[0]);
    // The ink: a glyph over nothing takes the colour under it; ★ isn't
    // CP437; alpha is lost.
    let at = b[1].get(pt(0, 1)).unwrap();
    assert_eq!((at.glyph, at.fg, at.bg), ('@', Rgba::rgb(255, 200, 80), Rgba::rgb(20, 16, 12)));
    assert_eq!(b[1].get(pt(5, 0)).unwrap().glyph, '?');
    assert_eq!(*b[1].get(pt(3, 1)).unwrap(), Cell::TRANSPARENT, "magenta: nothing there");
    assert_eq!(xp::unmapped(&d, 0), ['★']);
    // A file made by hand from the format's description: version -1, one
    // 2×1 layer, cells column by column.
    let mut raw = Vec::new();
    for v in [-1i32, 1, 2, 1] {
        raw.extend(v.to_le_bytes());
    }
    raw.extend(1u32.to_le_bytes()); // ☺
    raw.extend([255, 255, 255, 0, 0, 0]);
    raw.extend(219u32.to_le_bytes()); // █
    raw.extend([255, 0, 0, 0, 0, 255]);
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut z, &raw).unwrap();
    let d = xp::read(&z.finish().unwrap()).unwrap();
    assert_eq!(d.flatten(0).to_text(), "☺█\n");
    assert_eq!(d.flatten(0).get(pt(1, 0)).unwrap().bg, Rgba::rgb(0, 0, 255));
    assert!(xp::read(b"not gzip").is_err());
}

#[test]
fn modern_ansi_round_trips() {
    let g = sample().flatten(0);
    let text = ansi::write(&g);
    assert!(text.contains("\x1b[0;1;4;38;2;255;255;0;48;2;0;0;90m★"), "{text:?}");
    let back = ansi::read(text.as_bytes(), None);
    assert_eq!(back.width(), g.width());
    for y in 0..g.height() {
        for x in 0..g.width() {
            let (a, b) = (g.get(pt(x, y)).unwrap(), back.get(pt(x, y)).unwrap());
            assert_eq!((a.glyph, a.bg, a.flags), (b.glyph, b.bg, b.flags), "at {x},{y}");
            assert_eq!((a.fg.r, a.fg.g, a.fg.b), (b.fg.r, b.fg.g, b.fg.b), "at {x},{y} (alpha is lost)");
        }
    }
}

#[test]
fn classic_ansi_art_reads() {
    // CP437 bytes: bold makes 31 bright red; ESC[2C skips two columns; the
    // line wraps at the SAUCE record's width (4); 256 and 24-bit colours.
    let mut b: Vec<u8> = Vec::new();
    b.extend(b"\x1b[0;1;31m\xdb\x1b[0;44m \x1b[2C\xb0\xb1\xb2\r\n");
    b.extend(b"\x1b[0m\x1b[38;5;196mx\x1b[38;2;1;2;3my\x1b[7mz");
    b.push(0x1a);
    let mut rec = [b' '; 128];
    rec[..7].copy_from_slice(b"SAUCE00");
    rec[96..98].copy_from_slice(&4u16.to_le_bytes());
    rec[98..100].copy_from_slice(&3u16.to_le_bytes());
    b.extend(rec);
    assert_eq!(ansi::sauce(&b), Some((4, 3)));
    let g = ansi::read(&b, None);
    assert_eq!(g.to_text(), "█\n░▒▓\nxyz\n", "{:?}", g.to_text());
    assert_eq!(g.width(), 4);
    let c = |x, y| *g.get(pt(x, y)).unwrap();
    assert_eq!(c(0, 0).fg, ansi::VGA[9], "bold red is bright red");
    assert_eq!(c(1, 0).bg, ansi::VGA[4]);
    assert_eq!(c(2, 0), Cell::TRANSPARENT, "skipped");
    assert_eq!(c(0, 2).fg, Rgba::rgb(255, 0, 0), "colour 196 of 256");
    assert_eq!(c(1, 2).fg, Rgba::rgb(1, 2, 3));
    assert_eq!((c(2, 2).fg, c(2, 2).bg), (Rgba::BLACK, Rgba::rgb(1, 2, 3)), "reversed");
}

#[test]
fn classic_ansi_writes_and_reads_back() {
    let mut g = Grid::transparent(3, 2);
    g.put(pt(0, 0), '█', ansi::VGA[12], ansi::VGA[1]);
    g.put(pt(1, 0), 'é', Rgba::rgb(250, 250, 240), Rgba::TRANSPARENT);
    g.put(pt(2, 1), '★', Rgba::rgb(0, 160, 0), Rgba::BLACK);
    let b = ansi::write_classic(&g, "a test");
    assert_eq!(ansi::sauce(&b), Some((3, 2)));
    let back = ansi::read(&b, None);
    assert_eq!(back.to_text(), "█é\n  ?\n");
    assert_eq!(back.get(pt(0, 0)).unwrap().fg, ansi::VGA[12], "bright blue by bold");
    assert_eq!(back.get(pt(1, 0)).unwrap().fg, ansi::VGA[15], "the nearest of the 16");
    assert_eq!(back.get(pt(2, 1)).unwrap().fg, ansi::VGA[2]);
}

#[test]
fn text_in_and_out() {
    let g = from_text("ab\tc\n  d\n");
    assert_eq!(g.to_text(), "ab      c\n  d\n");
    assert_eq!(*g.get(pt(0, 1)).unwrap(), Cell::TRANSPARENT);
}

#[test]
fn pictures_png_and_gif() {
    let d = sample();
    let font = ae_font::FontSpec::default();
    let img = image::png(&d.flatten(0), &font).unwrap();
    assert!(img.w > 6 * 4 && img.h > 3 * 8);
    let bytes = image::gif(&d, &font).unwrap();
    let mut dec = gif::DecodeOptions::new().read_info(&bytes[..]).unwrap();
    let mut delays = Vec::new();
    while let Some(f) = dec.read_next_frame().unwrap() {
        delays.push(f.delay);
    }
    assert_eq!(delays, [10, 20, 30], "each frame its own time");
}

#[test]
fn files_by_extension() {
    let dir = std::env::temp_dir().join(format!("ae_io_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = sample();
    for ext in ["aeg", "xp", "ans", "txt", "png", "gif"] {
        save(&d, dir.join(format!("a.{ext}"))).unwrap();
    }
    assert_eq!(load(dir.join("a.aeg")).unwrap(), d);
    assert_eq!(load(dir.join("a.xp")).unwrap().layers.len(), 2);
    assert_eq!(load(dir.join("a.ans")).unwrap().flatten(0).get(pt(5, 0)).unwrap().glyph, '★');
    assert!(load(dir.join("a.txt")).unwrap().flatten(0).to_text().contains("@░░░░"));
    assert!(matches!(save(&d, dir.join("a.doc")), Err(IoError::Unknown(_))));
    let _ = std::fs::remove_dir_all(dir);
}

/// Sizes and counts come from the file: a corrupt or hostile one is an
/// error or is cut off, never an allocation that takes the program down.
#[test]
fn huge_counts_in_files_are_refused() {
    let doc = sample();
    let text = aeg::write(&doc).unwrap();
    // A run long enough to exhaust memory if believed.
    let bad = text.replacen("fg: \"", "fg: \"0*99999999999999 ", 1);
    assert!(aeg::read(&bad).is_err());
    // Cursor moves far past any art: the cells there are dropped.
    let g = ansi::read(b"\x1b[999999999Cx\x1b[999999999By\x1b[999999999;999999999Hz", None);
    assert!(g.width() <= ansi::MAX_SIDE as i32 && g.height() <= ansi::MAX_SIDE as i32, "{}×{}", g.width(), g.height());
}
