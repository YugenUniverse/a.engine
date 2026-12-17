//! Terminal backend: diff-based ANSI output through crossterm.
//!
//! Only cells that changed since the last frame are written, with cursor
//! moves and color changes kept to a minimum. The grid is centered in the
//! terminal and clipped if the terminal is smaller.

use std::io::{self, BufWriter, Stdout, Write};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ae_core::{
    CellFlags, Event, Grid, Key, KeyEvent, KeyState, Mods, MouseButton, MouseEvent, MouseKind, Point, Rgba, pt,
};
use crossterm::{cursor, event as ct, queue, style, terminal};

use crate::Backend;

/// How colors are sent to the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    /// 24-bit `ESC[38;2;r;g;bm`. Most modern terminals.
    TrueColor,
    /// The xterm 256-color palette (nearest match).
    Ansi256,
}

impl ColorMode {
    /// Guess from `$COLORTERM` / `$TERM`; override with `AE_COLOR=truecolor|256`.
    pub fn detect() -> Self {
        let env = |k: &str| std::env::var(k).unwrap_or_default().to_lowercase();
        match env("AE_COLOR").as_str() {
            "truecolor" | "24bit" => return ColorMode::TrueColor,
            "256" => return ColorMode::Ansi256,
            _ => {}
        }
        let ct = env("COLORTERM");
        let term = env("TERM");
        // Many terminals do 24-bit without advertising it, but 256 is the safe guess.
        if ct.contains("truecolor") || ct.contains("24bit") || term.contains("direct") {
            ColorMode::TrueColor
        } else {
            ColorMode::Ansi256
        }
    }
}

/// Nearest xterm-256 palette index for an RGB color.
pub fn rgb_to_ansi256(c: Rgba) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let nearest_level = |v: u8| (0..6).min_by_key(|&i| (LEVELS[i] as i32 - v as i32).abs()).unwrap();
    let (ri, gi, bi) = (nearest_level(c.r), nearest_level(c.g), nearest_level(c.b));
    let cube = (LEVELS[ri], LEVELS[gi], LEVELS[bi]);
    let cube_idx = 16 + 36 * ri + 6 * gi + bi;

    let avg = (c.r as u32 + c.g as u32 + c.b as u32) / 3;
    let gray_i = ((avg as i32 - 8) / 10).clamp(0, 23) as u8;
    let gray_v = 8 + 10 * gray_i;

    let dist = |(r, g, b): (u8, u8, u8)| {
        let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
        d(r, c.r) + d(g, c.g) + d(b, c.b)
    };
    if dist((gray_v, gray_v, gray_v)) < dist(cube) { 232 + gray_i } else { cube_idx as u8 }
}

/// What a terminal can show in one cell for `ch`. Control characters
/// become spaces. Characters a terminal draws two columns wide (漢, most
/// emoji) or zero wide (combining marks) would push the rest of the row out
/// of place, since the grid gives every character one cell: they show as
/// `?`. (The GPU window draws them scaled into one cell.)
fn printable(ch: char) -> char {
    use unicode_width::UnicodeWidthChar;
    if ch.is_control() {
        ' '
    } else if ch.width() == Some(1) {
        ch
    } else {
        '?'
    }
}

/// Turns grids into ANSI output, writing only what changed. Pure: writes to
/// any `Write`, so it can be tested without a terminal.
pub struct TermRenderer {
    mode: ColorMode,
    prev: Option<Grid>,
    term_size: Point,
    origin: Point,
}

impl TermRenderer {
    /// Writes grids in `mode` to a terminal of `term_size` cells.
    pub fn new(mode: ColorMode, term_size: Point) -> Self {
        Self { mode, prev: None, term_size, origin: Point::ZERO }
    }

    /// Terminal size in cells.
    pub fn term_size(&self) -> Point {
        self.term_size
    }

    /// Where the grid's top-left cell is drawn in the terminal.
    pub fn origin(&self) -> Point {
        self.origin
    }

    /// The terminal changed size: the next frame is drawn in full.
    pub fn set_term_size(&mut self, size: Point) {
        self.term_size = size;
        self.prev = None;
    }

    /// Force a full redraw next frame.
    pub fn invalidate(&mut self) {
        self.prev = None;
    }

    fn color(&self, c: Rgba) -> style::Color {
        match self.mode {
            ColorMode::TrueColor => style::Color::Rgb { r: c.r, g: c.g, b: c.b },
            ColorMode::Ansi256 => style::Color::AnsiValue(rgb_to_ansi256(c)),
        }
    }

    /// Writes `grid` to `out`: only the cells changed since the last call, all of them the first time or after a resize.
    pub fn render<W: Write>(&mut self, out: &mut W, grid: &Grid) -> io::Result<()> {
        let full = self.prev.as_ref().is_none_or(|p| p.size() != grid.size());
        self.origin =
            pt(((self.term_size.x - grid.width()) / 2).max(0), ((self.term_size.y - grid.height()) / 2).max(0));
        if full {
            queue!(
                out,
                style::SetAttribute(style::Attribute::Reset),
                style::SetBackgroundColor(style::Color::Black),
                terminal::Clear(terminal::ClearType::All)
            )?;
        }

        let vis_w = grid.width().min(self.term_size.x - self.origin.x);
        let vis_h = grid.height().min(self.term_size.y - self.origin.y);
        let mut cursor: Option<Point> = None;
        let mut cur_fg: Option<Rgba> = None;
        let mut cur_bg: Option<Rgba> = None;
        // Unknown at the start of a frame: the last frame may have left
        // bold or underline on.
        let mut cur_flags: Option<CellFlags> = None;

        for y in 0..vis_h {
            let row = grid.row(y);
            let prev_row = if full { None } else { self.prev.as_ref().map(|p| p.row(y)) };
            for x in 0..vis_w {
                let cell = &row[x as usize];
                if prev_row.is_some_and(|pr| pr[x as usize] == *cell) {
                    continue;
                }
                let at = pt(self.origin.x + x, self.origin.y + y);
                if cursor != Some(at) {
                    queue!(out, cursor::MoveTo(at.x as u16, at.y as u16))?;
                }
                // REVERSE and DIM are already applied to the colors.
                let flags = cell.flags - CellFlags::REVERSE - CellFlags::DIM;
                if cur_flags != Some(flags) {
                    // Resetting attributes also resets colors.
                    queue!(out, style::SetAttribute(style::Attribute::Reset))?;
                    for (f, a) in [
                        (CellFlags::BOLD, style::Attribute::Bold),
                        (CellFlags::ITALIC, style::Attribute::Italic),
                        (CellFlags::UNDERLINE, style::Attribute::Underlined),
                        (CellFlags::BLINK, style::Attribute::SlowBlink),
                    ] {
                        if flags.contains(f) {
                            queue!(out, style::SetAttribute(a))?;
                        }
                    }
                    cur_flags = Some(flags);
                    cur_fg = None;
                    cur_bg = None;
                }
                let (fg, bg) = cell.display_colors();
                if cur_fg != Some(fg) {
                    queue!(out, style::SetForegroundColor(self.color(fg)))?;
                    cur_fg = Some(fg);
                }
                if cur_bg != Some(bg) {
                    queue!(out, style::SetBackgroundColor(self.color(bg)))?;
                    cur_bg = Some(bg);
                }
                queue!(out, style::Print(printable(cell.glyph)))?;
                cursor = Some(pt(at.x + 1, at.y));
            }
        }
        out.flush()?;

        match &mut self.prev {
            Some(p) if p.size() == grid.size() => p.clone_from(grid),
            prev => *prev = Some(grid.clone()),
        }
        Ok(())
    }
}

// ----- terminal session ------------------------------------------------------

static ENHANCED_KEYS: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK: Once = Once::new();

/// Put the terminal back the way we found it. Safe to call more than once.
pub fn restore_terminal() {
    let mut out = io::stdout();
    if ENHANCED_KEYS.swap(false, Ordering::SeqCst) {
        let _ = queue!(out, ct::PopKeyboardEnhancementFlags);
    }
    let _ = queue!(
        out,
        style::ResetColor,
        style::SetAttribute(style::Attribute::Reset),
        ct::DisableMouseCapture,
        ct::DisableBracketedPaste,
        cursor::Show,
        terminal::LeaveAlternateScreen
    );
    let _ = out.flush();
    let _ = terminal::disable_raw_mode();
}

/// A real terminal: raw mode, alternate screen, mouse capture.
/// Everything is restored on drop and on panic.
pub struct TermBackend {
    out: BufWriter<Stdout>,
    renderer: TermRenderer,
    key_release: bool,
}

impl TermBackend {
    /// Takes over the terminal (raw mode, alternate screen, mouse); it is restored on drop and on a panic.
    pub fn new() -> io::Result<Self> {
        PANIC_HOOK.call_once(|| {
            let prev = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                restore_terminal();
                prev(info);
            }));
        });

        terminal::enable_raw_mode()?;
        let mut out = BufWriter::with_capacity(1 << 16, io::stdout());
        queue!(out, terminal::EnterAlternateScreen, cursor::Hide, ct::EnableMouseCapture, ct::EnableBracketedPaste)?;
        // Key-release events need the kitty keyboard protocol.
        let key_release = matches!(terminal::supports_keyboard_enhancement(), Ok(true));
        if key_release {
            queue!(
                out,
                ct::PushKeyboardEnhancementFlags(
                    ct::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | ct::KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                )
            )?;
            ENHANCED_KEYS.store(true, Ordering::SeqCst);
        }
        out.flush()?;

        let (w, h) = terminal::size()?;
        let renderer = TermRenderer::new(ColorMode::detect(), pt(w as i32, h as i32));
        Ok(Self { out, renderer, key_release })
    }

    fn convert(&mut self, ev: ct::Event) -> Option<Event> {
        match ev {
            ct::Event::Key(k) => convert_key(k),
            ct::Event::Mouse(m) => {
                let o = self.renderer.origin();
                let pos = pt(m.column as i32 - o.x, m.row as i32 - o.y);
                let button = |b: ct::MouseButton| match b {
                    ct::MouseButton::Left => MouseButton::Left,
                    ct::MouseButton::Right => MouseButton::Right,
                    ct::MouseButton::Middle => MouseButton::Middle,
                };
                let kind = match m.kind {
                    ct::MouseEventKind::Down(b) => MouseKind::Down(button(b)),
                    ct::MouseEventKind::Up(b) => MouseKind::Up(button(b)),
                    ct::MouseEventKind::Drag(b) => MouseKind::Drag(button(b)),
                    ct::MouseEventKind::Moved => MouseKind::Move,
                    ct::MouseEventKind::ScrollUp => MouseKind::ScrollUp,
                    ct::MouseEventKind::ScrollDown => MouseKind::ScrollDown,
                    _ => return None,
                };
                Some(Event::Mouse(MouseEvent { pos, kind, mods: convert_mods(m.modifiers) }))
            }
            ct::Event::Resize(w, h) => {
                self.renderer.set_term_size(pt(w as i32, h as i32));
                Some(Event::Resize { cols: w as i32, rows: h as i32 })
            }
            ct::Event::FocusGained => Some(Event::Focus(true)),
            ct::Event::FocusLost => Some(Event::Focus(false)),
            ct::Event::Paste(s) => Some(Event::Paste(s)),
        }
    }
}

impl Drop for TermBackend {
    fn drop(&mut self) {
        let _ = self.out.flush();
        restore_terminal();
    }
}

impl Backend for TermBackend {
    fn present(&mut self, grid: &Grid) -> io::Result<()> {
        self.renderer.render(&mut self.out, grid)
    }

    fn poll(&mut self, timeout: Duration, out: &mut Vec<Event>) -> io::Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if !ct::poll(left)? {
                return Ok(());
            }
            if let Some(e) = self.convert(ct::read()?) {
                out.push(e);
            }
        }
    }

    fn supports_key_release(&self) -> bool {
        self.key_release
    }

    fn output_cells(&self) -> Option<Point> {
        Some(self.renderer.term_size())
    }

    fn name(&self) -> &'static str {
        "terminal"
    }
}

fn convert_mods(m: ct::KeyModifiers) -> Mods {
    let mut out = Mods::empty();
    out.set(Mods::SHIFT, m.contains(ct::KeyModifiers::SHIFT));
    out.set(Mods::CTRL, m.contains(ct::KeyModifiers::CONTROL));
    out.set(Mods::ALT, m.contains(ct::KeyModifiers::ALT));
    out.set(Mods::SUPER, m.contains(ct::KeyModifiers::SUPER));
    out
}

fn convert_key(k: ct::KeyEvent) -> Option<Event> {
    let key = match k.code {
        ct::KeyCode::Char(c) => Key::Char(c),
        ct::KeyCode::Enter => Key::Enter,
        ct::KeyCode::Esc => Key::Escape,
        ct::KeyCode::Backspace => Key::Backspace,
        ct::KeyCode::Tab => Key::Tab,
        ct::KeyCode::BackTab => Key::BackTab,
        ct::KeyCode::Up => Key::Up,
        ct::KeyCode::Down => Key::Down,
        ct::KeyCode::Left => Key::Left,
        ct::KeyCode::Right => Key::Right,
        ct::KeyCode::Home => Key::Home,
        ct::KeyCode::End => Key::End,
        ct::KeyCode::PageUp => Key::PageUp,
        ct::KeyCode::PageDown => Key::PageDown,
        ct::KeyCode::Insert => Key::Insert,
        ct::KeyCode::Delete => Key::Delete,
        ct::KeyCode::F(n) => Key::F(n),
        ct::KeyCode::Modifier(_) => return None,
        _ => Key::Other,
    };
    let mods = convert_mods(k.modifiers);
    // Raw mode swallows SIGINT: Ctrl+C becomes a quit request.
    if key == Key::Char('c') && mods.contains(Mods::CTRL) {
        return Some(Event::Quit);
    }
    let state = match k.kind {
        ct::KeyEventKind::Press => KeyState::Pressed,
        ct::KeyEventKind::Repeat => KeyState::Repeat,
        ct::KeyEventKind::Release => KeyState::Released,
    };
    Some(Event::Key(KeyEvent { key, mods, state }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(r: &mut TermRenderer, g: &Grid) -> Vec<u8> {
        let mut buf = Vec::new();
        r.render(&mut buf, g).unwrap();
        buf
    }

    #[test]
    fn unchanged_frame_writes_nothing() {
        let mut r = TermRenderer::new(ColorMode::TrueColor, pt(10, 4));
        let mut g = Grid::new(10, 4);
        g.print(pt(0, 0), "hello", Rgba::WHITE, Rgba::TRANSPARENT);
        assert!(!render(&mut r, &g).is_empty());
        assert!(render(&mut r, &g).is_empty());
    }

    #[test]
    fn diff_writes_only_changes() {
        let mut r = TermRenderer::new(ColorMode::TrueColor, pt(10, 4));
        let mut g = Grid::new(10, 4);
        render(&mut r, &g);
        g.put(pt(3, 2), '@', Rgba::YELLOW, Rgba::TRANSPARENT);
        let out = String::from_utf8(render(&mut r, &g)).unwrap();
        assert_eq!(out.matches('@').count(), 1);
        assert!(out.contains("\x1b[3;4H"), "cursor moves to row 3, col 4: {out:?}");
        assert!(!out.contains("\x1b[2J"), "no full clear");
    }

    #[test]
    fn grid_is_centered_and_clipped() {
        let mut r = TermRenderer::new(ColorMode::TrueColor, pt(12, 6));
        render(&mut r, &Grid::new(4, 2));
        assert_eq!(r.origin(), pt(4, 2));
        let mut r = TermRenderer::new(ColorMode::TrueColor, pt(3, 1));
        let mut g = Grid::new(10, 4);
        g.print(pt(0, 0), "abcdef", Rgba::WHITE, Rgba::TRANSPARENT);
        let out = String::from_utf8(render(&mut r, &g)).unwrap();
        assert!(out.contains("abc") && !out.contains('d'));
    }

    #[test]
    fn attributes_dont_leak_into_the_next_frame() {
        let mut r = TermRenderer::new(ColorMode::TrueColor, pt(4, 1));
        let mut g = Grid::new(4, 1);
        g.put(pt(3, 0), 'B', Rgba::WHITE, Rgba::BLACK);
        g.get_mut(pt(3, 0)).unwrap().flags = CellFlags::BOLD;
        render(&mut r, &g);
        // Next frame: only a plain cell changes. Bold is still on in the
        // terminal, so it must be reset before that cell is printed.
        g.put(pt(0, 0), 'p', Rgba::WHITE, Rgba::BLACK);
        let out = String::from_utf8(render(&mut r, &g)).unwrap();
        let reset = out.find("\x1b[0m").unwrap_or(usize::MAX);
        assert!(reset < out.find('p').unwrap(), "attributes reset before 'p': {out:?}");
    }

    #[test]
    fn wide_and_zero_width_characters_keep_the_row_in_place() {
        let mut r = TermRenderer::new(ColorMode::TrueColor, pt(6, 1));
        let mut g = Grid::new(6, 1);
        g.print(pt(0, 0), "a漢\u{301}é─b", Rgba::WHITE, Rgba::BLACK);
        let out = String::from_utf8(render(&mut r, &g)).unwrap();
        let shown: String = out.chars().filter(|c| "a漢?é─b".contains(*c)).collect();
        assert_eq!(shown, "a??é─b", "{out:?}");
    }

    #[test]
    fn ansi256_mapping() {
        assert_eq!(rgb_to_ansi256(Rgba::rgb(0, 0, 0)), 16);
        assert_eq!(rgb_to_ansi256(Rgba::rgb(255, 255, 255)), 231);
        assert_eq!(rgb_to_ansi256(Rgba::rgb(255, 0, 0)), 196);
        assert_eq!(rgb_to_ansi256(Rgba::rgb(128, 128, 128)), 244);
    }
}
