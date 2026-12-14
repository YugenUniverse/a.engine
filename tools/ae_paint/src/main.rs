//! `ae_paint`: draw ASCII art and animate it.
//!
//!     cargo run --release -p ae_paint                 # a blank 64×32 canvas
//!     cargo run --release -p ae_paint -- walk.aeg     # open (or start) a file
//!     cargo run --release -p ae_paint -- old.xp       # REXPaint, ANSI, text too
//!     cargo run --release -p ae_paint -- art.aeg --term
//!
//! The mouse draws (left), erases (right) and pans (middle; the wheel).
//! Keys: p l r b f t i s tools · 1 2 3 glyph/fg/bg on-off · x swap colours
//! · [ ] glyphs · { } glyph pages · space play · , . frames · n new frame
//! · o onion skin · T tag · E event · PgUp PgDn layers · ctrl+z / y undo,
//! redo · ctrl+c x v a · ctrl+s save · ctrl+shift+s save as / export ·
//! ctrl+o open · ctrl+n new · ctrl+r canvas size · ctrl+q quit.

use ae_paint::{Editor, PaintInput};
use aengine::prelude::*;

struct App {
    ed: Editor,
}

impl Game for App {
    fn update(&mut self, ctx: &mut Ctx) {
        if self.ed.quit || ctx.events().iter().any(|e| matches!(e, Event::Quit)) {
            ctx.quit();
        }
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        self.ed.frame(&PaintInput::from_ctx(ctx), s, 1.0 / 60.0);
    }
}

fn main() -> std::io::Result<()> {
    let file = std::env::args().skip(1).find(|a| !a.starts_with("--"));
    let ed = match &file {
        Some(f) if std::path::Path::new(f).exists() => match Editor::open(f) {
            Ok(ed) => ed,
            Err(e) => {
                eprintln!("ae_paint: {f}: {e}");
                std::process::exit(1);
            }
        },
        Some(f) => {
            let mut ed = Editor::new(64, 32);
            ed.path = Some(f.into());
            ed
        }
        None => Editor::new(64, 32),
    };
    let config = Config {
        title: "ae_paint".into(),
        cols: 120,
        rows: 40,
        fit_window: true,
        zoom_keys: true,
        ..Default::default()
    };
    aengine::run(config, App { ed })
}
