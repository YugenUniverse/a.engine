//! a.engine app runner: the game loop, per-frame input state, backend choice.
//!
//! ```no_run
//! use ae_app::{Config, Ctx, Game, run};
//! use ae_core::{Grid, Rgba, pt};
//!
//! struct Hi;
//! impl Game for Hi {
//!     fn update(&mut self, ctx: &mut Ctx) {}
//!     fn draw(&mut self, ctx: &Ctx, screen: &mut Grid) {
//!         screen.print(pt(1, 1), "hi", Rgba::WHITE, Rgba::TRANSPARENT);
//!     }
//! }
//! run(Config::default(), Hi).unwrap();
//! ```

use std::collections::HashSet;
use std::io;
use std::time::{Duration, Instant};

use ae_core::{Cell, Event, Grid, Key, KeyState, MouseKind, Point};
use ae_render::Backend;
use ae_render::headless::Headless;
use ae_render::terminal::TermBackend;

/// Which backend to run on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackendKind {
    /// GPU window when available (M1), else the terminal. `AE_HEADLESS=N`
    /// forces a headless run of N frames that prints the last frame.
    #[default]
    Auto,
    Terminal,
    /// No output; run this many frames, then print the last one as text.
    Headless(u32),
}

#[derive(Clone, Debug)]
pub struct Config {
    pub title: String,
    /// Grid size in cells.
    pub cols: i32,
    pub rows: i32,
    /// Target frames per second.
    pub fps: u32,
    pub backend: BackendKind,
    /// What the screen is cleared to before each `draw`.
    pub clear: Cell,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            title: "a.engine".into(),
            cols: 80,
            rows: 24,
            fps: 60,
            backend: BackendKind::Auto,
            clear: Cell::BLANK,
        }
    }
}

/// Your game. `update` runs logic, `draw` paints the screen; both once per frame.
pub trait Game {
    fn update(&mut self, ctx: &mut Ctx);
    fn draw(&mut self, ctx: &Ctx, screen: &mut Grid);
}

/// Per-frame context: time, input and control of the loop.
pub struct Ctx {
    dt: f32,
    time: f64,
    frame: u64,
    fps: f32,
    events: Vec<Event>,
    down: HashSet<Key>,
    key_release: bool,
    mouse: Option<Point>,
    size: Point,
    quit: bool,
    backend: &'static str,
}

impl Ctx {
    fn new(size: Point, key_release: bool, backend: &'static str) -> Self {
        Self {
            dt: 0.0,
            time: 0.0,
            frame: 0,
            fps: 0.0,
            events: Vec::new(),
            down: HashSet::new(),
            key_release,
            mouse: None,
            size,
            quit: false,
            backend,
        }
    }

    fn begin_frame(&mut self, dt: f32, events: &mut Vec<Event>) {
        // Without release events, "held" can only mean "pressed this frame".
        if !self.key_release {
            self.down.clear();
        }
        self.events.clear();
        self.events.append(events);
        for e in &self.events {
            match e {
                Event::Key(k) => match k.state {
                    KeyState::Pressed | KeyState::Repeat => {
                        self.down.insert(k.key);
                    }
                    KeyState::Released => {
                        self.down.remove(&k.key);
                    }
                },
                Event::Mouse(m) => {
                    if !matches!(m.kind, MouseKind::ScrollUp | MouseKind::ScrollDown) {
                        self.mouse = Some(m.pos);
                    }
                }
                Event::Focus(false) => self.down.clear(),
                Event::Quit => self.quit = true,
                _ => {}
            }
        }
        self.dt = dt;
        self.time += dt as f64;
        self.frame += 1;
        if dt > 0.0 {
            let inst = 1.0 / dt;
            self.fps = if self.fps == 0.0 { inst } else { self.fps * 0.9 + inst * 0.1 };
        }
    }

    /// Seconds since the previous frame (capped at 0.25 s).
    pub fn dt(&self) -> f32 {
        self.dt
    }
    /// Seconds since start.
    pub fn time(&self) -> f64 {
        self.time
    }
    /// Frame number, starting at 1.
    pub fn frame(&self) -> u64 {
        self.frame
    }
    /// Smoothed frames per second.
    pub fn fps(&self) -> f32 {
        self.fps
    }
    /// Grid size in cells.
    pub fn size(&self) -> Point {
        self.size
    }
    /// Name of the running backend.
    pub fn backend(&self) -> &'static str {
        self.backend
    }
    /// All input events of this frame, in order.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The key was pressed (or auto-repeated) this frame.
    pub fn pressed(&self, key: Key) -> bool {
        self.events.iter().any(|e| {
            matches!(e, Event::Key(k) if k.key == key && k.state != KeyState::Released)
        })
    }

    /// Any of the keys was pressed this frame.
    pub fn pressed_any(&self, keys: &[Key]) -> bool {
        keys.iter().any(|&k| self.pressed(k))
    }

    /// The key was released this frame (needs `supports_key_release`).
    pub fn released(&self, key: Key) -> bool {
        self.events
            .iter()
            .any(|e| matches!(e, Event::Key(k) if k.key == key && k.state == KeyState::Released))
    }

    /// The key is held. Exact with key-release support; otherwise true only
    /// on frames where the key was pressed or repeated.
    pub fn down(&self, key: Key) -> bool {
        self.down.contains(&key)
    }

    /// True if [`Ctx::down`] is exact on this backend.
    pub fn supports_key_release(&self) -> bool {
        self.key_release
    }

    /// Last known mouse position in grid cells.
    pub fn mouse(&self) -> Option<Point> {
        self.mouse
    }

    /// Stop the loop after this frame.
    pub fn quit(&mut self) {
        self.quit = true;
    }
}

/// The backend to use, and whether it is headless.
fn make_backend(kind: BackendKind) -> io::Result<(Box<dyn Backend>, bool)> {
    let headless_env = std::env::var("AE_HEADLESS").ok().and_then(|v| v.parse::<u32>().ok());
    Ok(match (kind, headless_env) {
        (BackendKind::Headless(n), _) | (BackendKind::Auto, Some(n)) => {
            (Box::new(Headless::new(n)), true)
        }
        (BackendKind::Auto | BackendKind::Terminal, _) => (Box::new(TermBackend::new()?), false),
    })
}

/// Run the game loop until the game quits (or a headless run ends).
///
/// A headless run prints the last frame to stdout as plain text.
pub fn run<G: Game>(config: Config, game: G) -> io::Result<()> {
    let (mut backend, headless) = make_backend(config.backend)?;
    let last = run_with(&config, game, backend.as_mut())?;
    drop(backend); // restores the terminal before anything is printed
    if headless {
        print!("{}", last.to_text());
    }
    Ok(())
}

/// Run on a backend you made yourself. Returns the last frame drawn.
pub fn run_with<G: Game>(config: &Config, mut game: G, backend: &mut dyn Backend) -> io::Result<Grid> {
    let mut screen = Grid::filled(config.cols, config.rows, config.clear);
    let mut ctx = Ctx::new(screen.size(), backend.supports_key_release(), backend.name());
    let frame_time = Duration::from_secs_f64(1.0 / config.fps.max(1) as f64);
    let mut events = Vec::new();
    let mut last = Instant::now();
    let mut next_frame = last;

    loop {
        // Collect input until the next frame is due: a steady frame rate.
        next_frame += frame_time;
        backend.poll(next_frame.saturating_duration_since(Instant::now()), &mut events)?;
        let now = Instant::now();
        if now > next_frame + frame_time {
            next_frame = now; // fell behind (debugger, slow frame): don't try to catch up
        }
        let dt = (now - last).as_secs_f32().min(0.25);
        last = now;

        ctx.begin_frame(dt, &mut events);
        if !ctx.quit {
            game.update(&mut ctx);
        }
        if ctx.quit {
            break;
        }
        screen.clear(config.clear);
        game.draw(&ctx, &mut screen);
        backend.present(&screen)?;
        if backend.finished() {
            break;
        }
    }
    Ok(screen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ae_core::{Rgba, pt};

    struct Mover {
        p: Point,
    }
    impl Game for Mover {
        fn update(&mut self, ctx: &mut Ctx) {
            if ctx.pressed(Key::Right) {
                self.p.x += 1;
            }
            if ctx.pressed(Key::Char('q')) {
                ctx.quit();
            }
        }
        fn draw(&mut self, _ctx: &Ctx, s: &mut Grid) {
            s.put(self.p, '@', Rgba::WHITE, Rgba::TRANSPARENT);
        }
    }

    fn cfg() -> Config {
        Config { cols: 5, rows: 1, fps: 1000, ..Default::default() }
    }

    #[test]
    fn scripted_input_moves_player() {
        let mut b = Headless::new(5)
            .with_event(1, Event::press(Key::Right))
            .with_event(3, Event::press(Key::Right));
        let last = run_with(&cfg(), Mover { p: pt(0, 0) }, &mut b).unwrap();
        assert_eq!(last.to_text(), "  @\n");
    }

    #[test]
    fn quit_stops_the_loop() {
        let mut b = Headless::new(100).with_event(2, Event::press(Key::Char('q')));
        run_with(&cfg(), Mover { p: pt(0, 0) }, &mut b).unwrap();
        assert!(!b.finished(), "stopped before 100 frames");
    }
}
