//! a.engine demo: move the `@` with arrows / WASD / hjkl, hover with the mouse,
//! F2 toggles a CRT effect (GPU window), quit with q or Esc.
//!
//!     cargo run --example hello              # GPU window (terminal if no display)
//!     cargo run --example hello -- --term    # force the terminal
//!     AE_FONT=8x8 cargo run --example hello  # classic square 8×8 font
//!     AE_HEADLESS=3 cargo run --example hello   # prints a frame as text

use aengine::prelude::*;

const ROOM: Rect = Rect::new(1, 2, 50, 19);
const PANEL: Rect = Rect::new(52, 2, 27, 19);

struct Hello {
    player: Point,
    pillars: Vec<Point>,
    steps: u32,
}

impl Hello {
    fn new() -> Self {
        let mut pillars = Vec::new();
        for (x, y) in [(10, 6), (20, 6), (30, 6), (40, 6), (10, 15), (20, 15), (30, 15), (40, 15)] {
            pillars.extend([pt(x, y), pt(x + 1, y), pt(x, y + 1), pt(x + 1, y + 1)]);
        }
        Self { player: ROOM.center(), pillars, steps: 0 }
    }

    fn walkable(&self, p: Point) -> bool {
        ROOM.inset(1).contains(p) && !self.pillars.contains(&p)
    }
}

impl Game for Hello {
    fn update(&mut self, ctx: &mut Ctx) {
        if ctx.pressed_any(&[Key::Char('q'), Key::Escape]) {
            ctx.quit();
        }
        if ctx.pressed(Key::F(2)) {
            let fx = if ctx.post_fx().is_none() { PostFx::CRT } else { PostFx::NONE };
            ctx.set_post_fx(fx);
        }
        let mut d = Point::ZERO;
        if ctx.pressed_any(&[Key::Up, Key::Char('w'), Key::Char('k')]) {
            d += Point::UP;
        }
        if ctx.pressed_any(&[Key::Down, Key::Char('s'), Key::Char('j')]) {
            d += Point::DOWN;
        }
        if ctx.pressed_any(&[Key::Left, Key::Char('a'), Key::Char('h')]) {
            d += Point::LEFT;
        }
        if ctx.pressed_any(&[Key::Right, Key::Char('d'), Key::Char('l')]) {
            d += Point::RIGHT;
        }
        if d != Point::ZERO && self.walkable(self.player + d) {
            self.player += d;
            self.steps += 1;
        }
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        let t = ctx.time() as f32;
        let none = Rgba::TRANSPARENT;

        // Title bar with a slowly drifting hue.
        for x in 0..s.width() {
            let c = Rgba::from_hsv(x as f32 * 3.0 + t * 20.0, 0.6, 0.35);
            s.put(pt(x, 0), ' ', Rgba::WHITE, c);
        }
        s.print_centered(Rect::new(0, 0, s.width(), 1), " a.engine · hello ", Rgba::WHITE, none);

        // Floor lit by a flickering torch carried by the player.
        let radius = 9.0 + (t * 7.0).sin() * 0.3 + (t * 13.0).sin() * 0.2;
        for p in ROOM.inset(1).points() {
            let k = (1.0 - p.distance(self.player) / radius).clamp(0.0, 1.0);
            let k = k * k;
            let warm = rgb(60, 36, 14).scale(k);
            if self.pillars.contains(&p) {
                s.put(p, '#', rgb(150, 140, 120).scale(0.3 + 0.7 * k), warm);
            } else {
                s.put(p, '·', rgb(120, 110, 90).scale(0.25 + 0.75 * k), warm);
            }
        }

        // Mouse hover highlight.
        if let Some(m) = ctx.mouse().filter(|m| ROOM.inset(1).contains(*m)) {
            s.tint_bg(Rect::new(m.x, m.y, 1, 1), Rgba::CYAN.with_alpha(110));
        }

        s.put(self.player, '@', Rgba::YELLOW, none);
        if let Some(c) = s.get_mut(self.player) {
            c.flags = CellFlags::BOLD;
        }

        // Frames: drawing the panel divider over its frame joins into ├───┤.
        s.frame_titled(ROOM, "Dungeon", BoxStyle::Double, rgb(170, 150, 110), none);
        s.frame_titled(PANEL, "a.engine", BoxStyle::Rounded, Rgba::CYAN, none);
        s.hline(PANEL.left(), PANEL.right(), PANEL.y + 7, BoxStyle::Light, Rgba::CYAN, none);
        s.hline(PANEL.left(), PANEL.right(), PANEL.y + 13, BoxStyle::Light, Rgba::CYAN, none);

        let x = PANEL.x + 2;
        let lines = [
            "[#fd6]Milestone M1[/]",
            "GPU window + terminal",
            "[#8f8]TTF[/] · [#f88]CP437[/] · [#88f]8x8[/] fonts",
            "seamless ░▒▓█ ⣿ ╬═╗",
            "CRT post effect",
        ];
        for (i, l) in lines.iter().enumerate() {
            s.print_markup(pt(x, PANEL.y + 1 + i as i32), l, Rgba::LIGHT_GRAY, none);
        }

        let mouse = ctx.mouse().map_or("-".to_string(), |m| format!("{},{}", m.x, m.y));
        let crt = if ctx.post_fx().is_none() { "off" } else { "on" };
        let info = [
            format!("pos   [#ff6]{},{}[/]", self.player.x, self.player.y),
            format!("steps [#ff6]{}[/]", self.steps),
            format!("mouse [#6ff]{mouse}[/]"),
            format!("keyup [#6ff]{}[/] crt [#6ff]{crt}[/]", if ctx.supports_key_release() { "yes" } else { "no" }),
        ];
        for (i, l) in info.iter().enumerate() {
            s.print_markup(pt(x, PANEL.y + 8 + i as i32), l, Rgba::GRAY, none);
        }

        let help = [
            "[#fff]arrows[/]/[#fff]wasd[/]/[#fff]hjkl[/] move",
            "[#fff]mouse[/] hover · [#fff]F2[/] crt",
            "[#fff]q[/] / [#fff]esc[/] quit",
        ];
        for (i, l) in help.iter().enumerate() {
            s.print_markup(pt(x, PANEL.y + 14 + i as i32), l, Rgba::GRAY, none);
        }

        // A full-spectrum bar using half blocks: two colors per cell.
        for x in 1..s.width() - 1 {
            let h = (x as f32 / (s.width() - 2) as f32) * 360.0;
            s.put(pt(x, 22), '▀', Rgba::from_hsv(h, 0.9, 1.0), Rgba::from_hsv(h, 0.9, 0.45));
        }

        let status = format!(" {} · {:>3.0} fps · frame {} ", ctx.backend_info(), ctx.fps(), ctx.frame());
        s.print(pt(1, 23), &status, Rgba::DARK_GRAY.scale(1.8), none);
    }
}

fn main() -> std::io::Result<()> {
    let config = Config { title: "hello".into(), cols: 80, rows: 24, ..Default::default() };
    aengine::run(config, Hello::new())
}
