//! Colors and glyphs showcase: half-block color fields, every box style,
//! shades and blocks, and a braille plot (2×4 dots per cell).
//!
//!     cargo run --example colors
//!     AE_FONT=8x8 cargo run --example colors
//!
//! F2 toggles the CRT effect, q / Esc quits.

use aengine::prelude::*;

struct Colors;

/// Braille bit for dot column `x` (0..2) and row `y` (0..4) inside a cell.
fn braille_bit(x: i32, y: i32) -> u32 {
    const BITS: [[u32; 4]; 2] = [[0, 1, 2, 6], [3, 4, 5, 7]];
    1 << BITS[x as usize][y as usize]
}

impl Game for Colors {
    fn update(&mut self, ctx: &mut Ctx) {
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        if ctx.pressed(Key::F(2)) {
            let fx = if ctx.post_fx().is_none() { PostFx::CRT } else { PostFx::NONE };
            ctx.set_post_fx(fx);
        }
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        let t = ctx.time() as f32;
        let none = Rgba::TRANSPARENT;
        let w = s.width();

        s.print_centered(Rect::new(0, 0, w, 1), "a.engine · colors & glyphs", Rgba::WHITE, none);

        // Hue × value field. '▀' paints the top half in fg and the bottom in
        // bg, so each cell shows two pixels: 2× vertical color resolution.
        let field = Rect::new(2, 2, w - 4, 6);
        for p in field.points() {
            let hue = (p.x - field.x) as f32 / field.w as f32 * 360.0 + t * 30.0;
            let v = |row: i32| 1.0 - row as f32 / (field.h * 2) as f32;
            let top = Rgba::from_hsv(hue, 0.85, v((p.y - field.y) * 2));
            let bot = Rgba::from_hsv(hue, 0.85, v((p.y - field.y) * 2 + 1));
            s.put(p, '▀', top, bot);
        }
        s.frame_titled(field.inset(-1), "half-block color field", BoxStyle::Light, Rgba::GRAY, none);

        // Every box style, plus overlapping frames that join.
        let styles = [
            (BoxStyle::Light, "light"),
            (BoxStyle::Rounded, "rounded"),
            (BoxStyle::Heavy, "heavy"),
            (BoxStyle::Double, "double"),
            (BoxStyle::Ascii, "ascii"),
        ];
        for (i, (style, name)) in styles.iter().enumerate() {
            let r = Rect::new(2 + i as i32 * 15, 10, 13, 5);
            let c = Rgba::from_hsv(i as f32 * 60.0 + 180.0, 0.5, 0.95);
            s.frame(r, *style, c, none);
            s.hline(r.left(), r.right(), r.y + 2, *style, c, none);
            s.vline(r.x + 9, r.top(), r.bottom(), *style, c, none);
            s.print(pt(r.x + 1, r.y + 1), name, Rgba::WHITE, none);
        }

        // Shades, blocks, quadrants: drawn procedurally, so they tile without seams.
        let y = 16;
        s.print(pt(2, y), "shades", Rgba::GRAY, none);
        for (i, ch) in "░▒▓█".chars().enumerate() {
            s.fill_glyph(Rect::new(10 + i as i32 * 4, y, 4, 2), ch, Rgba::from_hsv(30.0, 0.7, 1.0), none);
        }
        s.print(pt(28, y), "eighths ▁▂▃▄▅▆▇█▉▊▋▌▍▎▏", Rgba::CYAN, none);
        s.print(pt(28, y + 1), "quadrants ▖▗▘▙▚▛▜▝▞▟ ▀▄▌▐", Rgba::MAGENTA, none);

        // A braille plot: each cell is 2×4 dots, so curves get sub-cell detail.
        let plot = Rect::new(2, 20, w - 4, 3);
        let mut bits = vec![0u32; (plot.w * plot.h) as usize];
        let (dw, dh) = (plot.w * 2, plot.h * 4);
        for dx in 0..dw {
            for (k, phase) in [(1.0f32, 0.0f32), (0.5, 2.0)] {
                let fy = (dx as f32 * 0.08 * (1.0 + k) + t * 2.0 + phase).sin() * 0.5 + 0.5;
                let dy = (fy * (dh - 1) as f32).round() as i32;
                let i = ((dy / 4) * plot.w + dx / 2) as usize;
                bits[i] |= braille_bit(dx % 2, dy % 4);
            }
        }
        for p in plot.points() {
            let b = bits[((p.y - plot.y) * plot.w + (p.x - plot.x)) as usize];
            if b != 0 {
                let c = Rgba::from_hsv((p.x as f32) * 4.0 + t * 40.0, 0.6, 1.0);
                s.put(p, char::from_u32(0x2800 + b).unwrap(), c, none);
            }
        }
        s.frame_titled(plot.inset(-1), "braille plot", BoxStyle::Rounded, Rgba::GRAY, none);

        let footer = format!("{} · {:.0} fps · F2 crt · q quit", ctx.backend_info(), ctx.fps());
        s.print(pt(2, s.height() - 1), &footer, Rgba::DARK_GRAY.scale(1.8), none);
    }
}

fn main() -> std::io::Result<()> {
    let config = Config { title: "colors".into(), cols: 80, rows: 26, ..Default::default() };
    aengine::run(config, Colors)
}
