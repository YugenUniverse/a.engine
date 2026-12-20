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

#![warn(missing_docs)]

use std::cell::RefCell;
use std::collections::HashSet;
use std::io;
use std::time::Duration;

use web_time::Instant;

use ae_core::{
    Cell, Event, Grid, Key, KeyState, Mods, MouseButton, MouseKind, PadAxis, PadButton, PadEvent, Point, pt,
};

pub mod actions;
mod gamepad;
mod profiler;
pub use actions::{Binding, InputMap};
pub use ae_font::FontSpec;
use ae_render::Backend;
pub use ae_render::PostFx;
#[cfg(not(target_arch = "wasm32"))]
use ae_render::gpu::GpuBackend;
use ae_render::gpu::WindowOptions;
#[cfg(not(target_arch = "wasm32"))]
use ae_render::headless::Headless;
#[cfg(not(target_arch = "wasm32"))]
use ae_render::terminal::TermBackend;
pub use ae_render::{GpuContext, Layer};

/// Which backend to run on.
///
/// Overrides, so any game can be switched without code changes:
/// - `--gpu` / `--term` on the command line, or `AE_BACKEND=gpu|term`;
/// - `AE_HEADLESS=N`: run N frames without output and print the last one
///   as text (add `AE_SNAPSHOT=out.png` to also save it as an image);
/// - `AE_KEYS="5:Right 9:a 12:Enter"`: press keys on given frames, in any
///   backend (see [`Script`]: held keys, screenshots on the way).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackendKind {
    /// GPU window when a display is available, else the terminal.
    #[default]
    Auto,
    /// The GPU window.
    Gpu,
    /// The terminal this runs in.
    Terminal,
    /// No output; run this many frames, then print the last one as text.
    Headless(u32),
}

#[derive(Clone, Debug)]
/// How a game starts: its window, grid and pace. Start from `Config::default()`.
pub struct Config {
    /// The window's title.
    pub title: String,
    /// Grid size in cells.
    pub cols: i32,
    /// Rows; see `cols`.
    pub rows: i32,
    /// Target frames per second.
    pub fps: u32,
    /// Where it shows (`--gpu`, `--term` and `AE_BACKEND` override it).
    pub backend: BackendKind,
    /// What the screen is cleared to before each `draw`.
    pub clear: Cell,
    /// Font for the GPU window (and snapshots). Override with `AE_FONT`,
    /// e.g. `AE_FONT=8x8`, `AE_FONT=default:20`, `AE_FONT=my.ttf:18@16x16`.
    pub font: FontSpec,
    /// GPU window: prefer a vsynced present mode. The loop runs at `fps`
    /// either way, and frames are only presented when the compositor is ready.
    pub vsync: bool,
    /// Initial screen effects (GPU window only). Change at runtime with
    /// [`Ctx::set_post_fx`].
    pub post_fx: PostFx,
    /// Stop after this many frames (smoke tests). `AE_EXIT_AFTER=N` sets it.
    pub max_frames: Option<u64>,
    /// The grid follows the output size: resizing the window or terminal, or
    /// zooming, changes how many cells there are (`Event::Resize` reports it).
    /// `cols`/`rows` are then only the initial size. Otherwise the grid stays
    /// `cols × rows` and is scaled to fit.
    pub fit_window: bool,
    /// Initial output zoom (font pixel scale) for the GPU window; 0 = pick
    /// the largest that fits the monitor.
    pub zoom: u32,
    /// Built-in zoom keys: Ctrl + `=`/`-`/`0` and Ctrl + mouse wheel.
    pub zoom_keys: bool,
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
            font: FontSpec::default(),
            vsync: true,
            post_fx: PostFx::NONE,
            max_frames: None,
            fit_window: false,
            zoom: 0,
            zoom_keys: true,
        }
    }
}

/// Your game. `update` runs logic, `draw` paints the screen; both once per frame.
pub trait Game {
    /// Advance the game: read input from `ctx`, change state. Called once a frame before `draw`.
    fn update(&mut self, ctx: &mut Ctx);
    /// Draw the game into `screen` (cleared to `Config::clear` first).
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
    mouse_down: HashSet<MouseButton>,
    pad_down: HashSet<PadButton>,
    /// Pad axes now and at the start of this frame (see [`PadAxis::index`]).
    axes: [f32; 6],
    axes_before: [f32; 6],
    pads: u32,
    key_release: bool,
    mouse: Option<Point>,
    size: Point,
    quit: bool,
    backend: &'static str,
    backend_info: String,
    post_fx: PostFx,
    zoom: u32,
    cell_aspect: f32,
    gpu: Option<GpuContext>,
    layer_px: Option<(u32, u32)>,
    /// Interior mutability so `Game::draw(&Ctx, …)` can set it.
    backdrop: RefCell<Option<Layer>>,
}

impl Ctx {
    fn new(size: Point, key_release: bool, backend: &'static str, post_fx: PostFx) -> Self {
        Self {
            dt: 0.0,
            time: 0.0,
            frame: 0,
            fps: 0.0,
            events: Vec::new(),
            down: HashSet::new(),
            mouse_down: HashSet::new(),
            pad_down: HashSet::new(),
            axes: [0.0; 6],
            axes_before: [0.0; 6],
            pads: 0,
            key_release,
            mouse: None,
            size,
            quit: false,
            backend,
            backend_info: backend.to_string(),
            post_fx,
            zoom: 1,
            cell_aspect: 0.5,
            gpu: None,
            layer_px: None,
            backdrop: RefCell::new(None),
        }
    }

    fn begin_frame(&mut self, dt: f32, events: &mut Vec<Event>) {
        // Without release events, "held" can only mean "pressed this frame".
        if !self.key_release {
            self.down.clear();
        }
        self.events.clear();
        self.events.append(events);
        self.axes_before = self.axes;
        for e in &self.events {
            match e {
                Event::Key(k) => match k.state {
                    KeyState::Pressed | KeyState::Repeat => {
                        self.down.insert(fold(k.key));
                    }
                    KeyState::Released => {
                        self.down.remove(&fold(k.key));
                    }
                },
                Event::Mouse(m) => {
                    if !matches!(m.kind, MouseKind::ScrollUp | MouseKind::ScrollDown) {
                        self.mouse = Some(m.pos);
                    }
                    match m.kind {
                        MouseKind::Down(b) => {
                            self.mouse_down.insert(b);
                        }
                        MouseKind::Up(b) => {
                            self.mouse_down.remove(&b);
                        }
                        _ => {}
                    }
                }
                Event::Pad(p) => match *p {
                    PadEvent::Down(b) => {
                        self.pad_down.insert(b);
                    }
                    PadEvent::Up(b) => {
                        self.pad_down.remove(&b);
                    }
                    PadEvent::Axis(a, v) => self.axes[a.index()] = v,
                    PadEvent::Connected(on) => {
                        self.pads = if on { self.pads + 1 } else { self.pads.saturating_sub(1) };
                        if self.pads == 0 {
                            self.pad_down.clear();
                            self.axes = [0.0; 6];
                        }
                    }
                },
                Event::Focus(false) => {
                    self.down.clear();
                    self.mouse_down.clear();
                }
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
    /// Backend details, e.g. `gpu · Intel(R) UHD Graphics 620 · Gl`.
    pub fn backend_info(&self) -> &str {
        &self.backend_info
    }
    /// All input events of this frame, in order.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The key was pressed (or auto-repeated) this frame.
    pub fn pressed(&self, key: Key) -> bool {
        self.events.iter().any(|e| matches!(e, Event::Key(k) if k.key == key && k.state != KeyState::Released))
    }

    /// Any of the keys was pressed this frame.
    pub fn pressed_any(&self, keys: &[Key]) -> bool {
        keys.iter().any(|&k| self.pressed(k))
    }

    /// The key was released this frame (needs `supports_key_release`).
    pub fn released(&self, key: Key) -> bool {
        self.events.iter().any(|e| matches!(e, Event::Key(k) if k.key == key && k.state == KeyState::Released))
    }

    /// The key is held. Exact with key-release support; otherwise true only
    /// on frames where the key was pressed or repeated. Letters ignore case,
    /// so releasing Shift before `A` does not leave `a` stuck.
    pub fn down(&self, key: Key) -> bool {
        self.down.contains(&fold(key))
    }

    /// True if [`Ctx::down`] is exact on this backend.
    pub fn supports_key_release(&self) -> bool {
        self.key_release
    }

    /// A mouse button is held.
    pub fn mouse_down(&self, b: MouseButton) -> bool {
        self.mouse_down.contains(&b)
    }

    /// A mouse button went down this frame.
    pub fn mouse_pressed(&self, b: MouseButton) -> bool {
        self.events.iter().any(|e| matches!(e, Event::Mouse(m) if m.kind == MouseKind::Down(b)))
    }

    /// A gamepad button (on any pad) went down this frame.
    pub fn pad_pressed(&self, b: PadButton) -> bool {
        self.events.iter().any(|e| matches!(e, Event::Pad(PadEvent::Down(x)) if *x == b))
    }

    /// A gamepad button (on any pad) went up this frame.
    pub fn pad_released(&self, b: PadButton) -> bool {
        self.events.iter().any(|e| matches!(e, Event::Pad(PadEvent::Up(x)) if *x == b))
    }

    /// A gamepad button is held (on any pad).
    pub fn pad_down(&self, b: PadButton) -> bool {
        self.pad_down.contains(&b)
    }

    /// A gamepad axis now (sticks -1..1, right and up positive; triggers
    /// 0..1), raw: no dead zone.
    pub fn pad_axis(&self, a: PadAxis) -> f32 {
        self.axes[a.index()]
    }

    /// The axis as it was at the start of this frame.
    pub fn pad_axis_before(&self, a: PadAxis) -> f32 {
        self.axes_before[a.index()]
    }

    /// Gamepads connected.
    pub fn pads(&self) -> u32 {
        self.pads
    }

    /// Last known mouse position in grid cells.
    pub fn mouse(&self) -> Option<Point> {
        self.mouse
    }

    /// Stop the loop after this frame.
    pub fn quit(&mut self) {
        self.quit = true;
    }

    /// Output zoom: font pixels per screen pixel (GPU window).
    pub fn zoom(&self) -> u32 {
        self.zoom
    }

    /// Change the output zoom (1..=8). With `fit_window` this changes how
    /// many cells fit; otherwise the GPU window ignores it.
    pub fn set_zoom(&mut self, zoom: u32) {
        self.zoom = zoom.clamp(1, ae_render::gpu::MAX_ZOOM);
    }

    /// Cell width / height (≈0.5 for typical fonts, 1.0 for square cells).
    /// Use it to make motion and 3D projection look round.
    pub fn cell_aspect(&self) -> f32 {
        self.cell_aspect
    }

    /// The window's GPU device, to create a 3D renderer on (for example
    /// `Gpu3D::with_context`) whose output stays on the GPU. `None` in a
    /// terminal or headless run: fall back to drawing glyphs into the grid.
    pub fn gpu(&self) -> Option<&GpuContext> {
        self.gpu.as_ref()
    }

    /// Pixel size the whole screen grid covers in the window this frame:
    /// render a backdrop [`Layer`] at this size for 1:1 pixels.
    pub fn layer_px(&self) -> Option<(u32, u32)> {
        self.layer_px
    }

    /// Show `layer` under the grid from now on (`None` removes it). Cells
    /// with a transparent background (`Rgba::TRANSPARENT`) let it through;
    /// glyphs and opaque backgrounds draw over it. Callable from `draw`.
    pub fn set_backdrop(&self, layer: Option<Layer>) {
        *self.backdrop.borrow_mut() = layer;
    }

    /// Current screen effects.
    pub fn post_fx(&self) -> PostFx {
        self.post_fx
    }

    /// Change screen effects (GPU window; ignored elsewhere).
    pub fn set_post_fx(&mut self, fx: PostFx) {
        self.post_fx = fx;
    }
}

/// Zoom change requested by one event (Ctrl + `=`/`+`/`-`/`0`, Ctrl + wheel).
/// `to_reset` is the step that would return to the starting zoom.
fn zoom_step(e: &Event, to_reset: i32) -> i32 {
    match e {
        Event::Key(k) if k.mods.contains(Mods::CTRL) && k.state != KeyState::Released => match k.key {
            Key::Char('=' | '+') => 1,
            Key::Char('-') => -1,
            Key::Char('0') => to_reset,
            _ => 0,
        },
        Event::Mouse(m) if m.mods.contains(Mods::CTRL) => match m.kind {
            MouseKind::ScrollUp => 1,
            MouseKind::ScrollDown => -1,
            _ => 0,
        },
        _ => 0,
    }
}

/// Case-fold letter keys for held-key tracking.
fn fold(key: Key) -> Key {
    match key {
        Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
        k => k,
    }
}

/// Scripted input, `AE_KEYS="frame:item ..."`: for tests, demos and
/// recorded play-throughs, in any backend. An item is
/// - `key`: pressed on that frame (and released on the next, where the
///   backend reports releases);
/// - `+key` / `-key`: pressed and held / released (walking);
/// - `shot`: the frame saved as an image, at `AE_SNAPSHOT`'s path with
///   the frame's number added (`out.png` → `out-0120.png`; windows only).
///
/// Keys: a single character, or Up Down Left Right Enter Esc Space Tab
/// F1..F12.
#[derive(Clone, Debug, Default)]
pub struct Script {
    /// Events and the frame each comes on.
    pub events: Vec<(usize, Event)>,
    /// Frames to save.
    pub shots: Vec<usize>,
}

impl Script {
    /// Read a script (`releases`: whether the backend reports key
    /// releases, so a tap ends a frame later).
    pub fn parse(spec: &str, releases: bool) -> Script {
        let mut s = Script::default();
        for item in spec.split_whitespace() {
            let Some((frame, name)) = item.split_once(':') else {
                continue;
            };
            let Ok(frame) = frame.parse::<usize>() else { continue };
            if name == "shot" {
                s.shots.push(frame);
                continue;
            }
            let (hold, name) = match name.strip_prefix('+').or(name.strip_prefix('-').filter(|n| !n.is_empty())) {
                Some(rest) => (Some(name.starts_with('+')), rest),
                None => (None, name),
            };
            let Some(key) = key_named(name) else { continue };
            match hold {
                Some(true) => s.events.push((frame, Event::press(key))),
                Some(false) => s.events.push((frame, Event::release(key))),
                None => {
                    s.events.push((frame, Event::press(key)));
                    if releases {
                        s.events.push((frame + 1, Event::release(key)));
                    }
                }
            }
        }
        s
    }

    /// The events due on `frame`, into `out`.
    pub fn due(&self, frame: usize, out: &mut Vec<Event>) {
        out.extend(self.events.iter().filter(|(at, _)| *at == frame).map(|(_, e)| e.clone()));
    }

    fn is_empty(&self) -> bool {
        self.events.is_empty() && self.shots.is_empty()
    }
}

/// `out.png` with frame 120 → `out-0120.png`.
fn numbered(path: &str, frame: usize) -> String {
    match path.rsplit_once('.') {
        Some((stem, ext)) if !ext.contains('/') => format!("{stem}-{frame:04}.{ext}"),
        _ => format!("{path}-{frame:04}"),
    }
}

/// Feed `AE_KEYS` presses to a headless run (scripted tests).
#[cfg(not(target_arch = "wasm32"))]
fn scripted_keys(mut h: Headless) -> Headless {
    let Some(spec) = env("AE_KEYS") else { return h };
    for (frame, e) in Script::parse(&spec, false).events {
        h = h.with_event(frame as u32, e);
    }
    h
}

/// A key by its name in a script.
fn key_named(name: &str) -> Option<Key> {
    Some(match name {
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Left" => Key::Left,
        "Right" => Key::Right,
        "Enter" => Key::Enter,
        "Esc" => Key::Escape,
        "Space" => Key::Char(' '),
        "Tab" => Key::Tab,
        f if f.len() > 1 && f.starts_with('F') => Key::F(f[1..].parse().ok()?),
        c if c.chars().count() == 1 => Key::Char(c.chars().next()?),
        _ => return None,
    })
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

#[cfg(not(target_arch = "wasm32"))]
/// The backend asked for by config, command line and environment.
fn choose_kind(config: &Config) -> BackendKind {
    if let Some(n) = env("AE_HEADLESS").and_then(|v| v.parse().ok()) {
        return BackendKind::Headless(n);
    }
    let args: Vec<String> = std::env::args().collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    match env("AE_BACKEND").as_deref() {
        Some("gpu") => return BackendKind::Gpu,
        Some("term" | "terminal") => return BackendKind::Terminal,
        _ => {}
    }
    if flag("--gpu") {
        BackendKind::Gpu
    } else if flag("--term") {
        BackendKind::Terminal
    } else {
        config.backend
    }
}

/// Windows: a packaged game is a windowed program (`ae pack` makes it
/// one), with no console of its own, so no console window opens beside
/// it. Started from a terminal it writes there (errors, a headless run's
/// text, the profile); asked for the terminal backend with none, it
/// opens one. (A console build, as `cargo run` makes, already has its
/// console: then this does nothing.)
#[cfg(windows)]
fn console(kind: BackendKind) {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole};
    // SAFETY: plain calls with no pointers; failing just leaves things as
    // they were.
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 && kind == BackendKind::Terminal {
            AllocConsole();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// True if a window could plausibly be opened.
fn has_display() -> bool {
    if cfg!(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd")) {
        env("WAYLAND_DISPLAY").is_some() || env("DISPLAY").is_some()
    } else {
        true
    }
}

fn window_options(config: &Config) -> WindowOptions {
    WindowOptions {
        title: config.title.clone(),
        cols: config.cols,
        rows: config.rows,
        font: config.font.clone(),
        vsync: config.vsync,
        fit_window: config.fit_window,
        zoom: config.zoom,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn make_backend(config: &Config, kind: BackendKind) -> io::Result<Box<dyn Backend>> {
    let gpu = || GpuBackend::new(window_options(config));
    Ok(match kind {
        BackendKind::Headless(n) => Box::new(scripted_keys(Headless::new(n))),
        BackendKind::Terminal => Box::new(TermBackend::new()?),
        BackendKind::Gpu => Box::new(gpu()?),
        BackendKind::Auto if has_display() => match gpu() {
            Ok(b) => Box::new(b),
            Err(e) => {
                eprintln!("a.engine: GPU window unavailable ({e}); using the terminal");
                Box::new(TermBackend::new()?)
            }
        },
        BackendKind::Auto => Box::new(TermBackend::new()?),
    })
}

/// Run the game loop until the game quits (or a headless run ends).
///
/// A headless run prints the last frame to stdout as plain text. With
/// `AE_SNAPSHOT=path.png` the last frame is also saved as an image.
///
/// In the browser this opens a canvas and returns at once: the page runs
/// the loop, a frame per animation frame (the game must own its data).
#[cfg(target_arch = "wasm32")]
pub fn run<G: Game + 'static>(config: Config, game: G) -> io::Result<()> {
    std::panic::set_hook(Box::new(|info| ae_render::gpu::log_error(&info.to_string())));
    let mut game = Some(game);
    let mut runner: Option<Runner<G>> = None;
    let mut events = Vec::new();
    let opts = window_options(&config);
    ae_render::gpu::run_web(opts, move |backend| {
        ae_profile::frame();
        let r = match &mut runner {
            Some(r) => r,
            None => runner.insert(Runner::new(config.clone(), game.take().expect("one game"), backend)),
        };
        let go = backend.poll(Duration::ZERO, &mut events).and_then(|_| r.step(backend, &mut events));
        go.unwrap_or_else(|e| {
            ae_render::gpu::log_error(&e.to_string());
            false
        })
    })
}

/// Run the game loop until the game quits (or a headless run ends).
///
/// A headless run prints the last frame to stdout as plain text. With
/// `AE_SNAPSHOT=path.png` the last frame is also saved as an image.
#[cfg(not(target_arch = "wasm32"))]
pub fn run<G: Game + 'static>(mut config: Config, game: G) -> io::Result<()> {
    if let Some(spec) = env("AE_FONT") {
        config.font = FontSpec::parse(&spec).map_err(io::Error::other)?;
    }
    if let Some(n) = env("AE_EXIT_AFTER").and_then(|v| v.parse().ok()) {
        config.max_frames = Some(n);
    }
    let kind = choose_kind(&config);
    #[cfg(windows)]
    console(kind);
    let mut backend = make_backend(&config, kind)?;
    // (A headless backend plays the script itself.)
    let script = match (kind, env("AE_KEYS")) {
        (BackendKind::Headless(_), _) | (_, None) => Script::default(),
        (_, Some(spec)) => Script::parse(&spec, backend.supports_key_release()),
    };
    let last = run_scripted(&config, game, backend.as_mut(), &script)?;
    // A window shows its own picture (with the 3D backdrop).
    let shot = env("AE_SNAPSHOT").and_then(|path| Some((path, backend.screenshot(&last)?)));
    drop(backend); // closes the window / restores the terminal before printing
    if let BackendKind::Headless(_) = kind {
        print!("{}", last.to_text());
    }
    if let Some((path, img)) = shot {
        img.map_err(io::Error::other)?.save_png(&path).map_err(io::Error::other)?;
        eprintln!("a.engine: saved {path}");
    } else if let Some(path) = env("AE_SNAPSHOT") {
        let font = config.font.load().map_err(io::Error::other)?;
        let img = ae_font::software::render(&last, &mut ae_font::Atlas::new(font));
        img.upscale(2).save_png(&path).map_err(io::Error::other)?;
        eprintln!("a.engine: saved {path}");
    }
    Ok(())
}

/// Run on a backend you made yourself. Returns the last frame drawn.
///
/// F3 shows the profiler ([`ae_profile`]): the last frames' CPU and GPU
/// time against the frame budget, the costliest spans and GPU passes,
/// and the heap. `AE_PROFILE=1` starts with it shown and prints the last
/// frames summed up when the run ends.
pub fn run_with<G: Game>(config: &Config, game: G, backend: &mut dyn Backend) -> io::Result<Grid> {
    run_scripted(config, game, backend, &Script::default())
}

/// [`run_with`], playing `script` as it goes.
pub fn run_scripted<G: Game>(config: &Config, game: G, backend: &mut dyn Backend, script: &Script) -> io::Result<Grid> {
    let mut runner = Runner::new(config.clone(), game, backend);
    let mut events = Vec::new();
    let mut next_frame = Instant::now();
    let mut frame = 0;
    loop {
        ae_profile::frame();
        // Collect input until the next frame is due: a steady frame rate.
        next_frame += runner.frame_time;
        backend.poll(next_frame.saturating_duration_since(Instant::now()), &mut events)?;
        let now = Instant::now();
        if now > next_frame + runner.frame_time {
            next_frame = now; // fell behind (debugger, slow frame): don't try to catch up
        }
        if !script.is_empty() {
            script.due(frame, &mut events);
        }
        if !runner.step(backend, &mut events)? {
            break;
        }
        if script.shots.contains(&frame)
            && let Some(path) = env("AE_SNAPSHOT")
            && let Some(img) = backend.screenshot(&runner.screen)
        {
            let path = numbered(&path, frame);
            img.map_err(io::Error::other)?.save_png(&path).map_err(io::Error::other)?;
            eprintln!("a.engine: saved {path}");
        }
        frame += 1;
    }
    Ok(runner.finish())
}

/// The game loop one frame at a time: [`run_with`] calls [`Runner::step`]
/// after waiting for input; a browser calls it on each animation frame.
pub struct Runner<G> {
    config: Config,
    game: G,
    screen: Grid,
    ctx: Ctx,
    start_zoom: u32,
    applied_fx: PostFx,
    frame_time: Duration,
    pads: gamepad::Pads,
    last: Instant,
    overlay: profiler::Overlay,
    print_profile: bool,
    /// Every frame one frame's time, however long it really took
    /// (`AE_FIXED_STEP`: filming with `AE_KEYS` shots, smooth however slow).
    fixed_step: bool,
}

impl<G: Game> Runner<G> {
    /// Starts `game` on `backend` (it is resized to `config`'s grid).
    pub fn new(config: Config, game: G, backend: &mut dyn Backend) -> Self {
        let initial = Self::fit_size(&config, backend).unwrap_or(pt(config.cols, config.rows));
        let screen = Grid::filled(initial.x, initial.y, config.clear);
        let mut ctx = Ctx::new(screen.size(), backend.supports_key_release(), backend.name(), config.post_fx);
        ctx.backend_info = backend.info();
        ctx.zoom = backend.zoom();
        ctx.cell_aspect = backend.cell_aspect();
        ctx.gpu = backend.gpu();
        backend.set_post_fx(config.post_fx);
        let mut overlay = profiler::Overlay::new(config.fps);
        let print_profile = env("AE_PROFILE").is_some_and(|v| v != "0");
        if print_profile {
            overlay.show(true);
        }
        Self {
            start_zoom: ctx.zoom,
            applied_fx: config.post_fx,
            frame_time: Duration::from_secs_f64(1.0 / config.fps.max(1) as f64),
            pads: gamepad::Pads::new(),
            last: Instant::now(),
            overlay,
            print_profile,
            fixed_step: env("AE_FIXED_STEP").is_some_and(|v| v != "0"),
            config,
            game,
            screen,
            ctx,
        }
    }

    fn fit_size(config: &Config, b: &dyn Backend) -> Option<Point> {
        b.output_cells().filter(|_| config.fit_window)
    }

    /// One frame with the input in `events` (taken): update, draw,
    /// present. False when the run is over (the game quit, the frame limit,
    /// a finished backend).
    pub fn step(&mut self, backend: &mut dyn Backend, events: &mut Vec<Event>) -> io::Result<bool> {
        let (config, ctx) = (&self.config, &mut self.ctx);
        self.pads.poll(events);
        let now = Instant::now();
        if events.iter().any(|e| matches!(e, Event::Key(k) if k.key == Key::F(3) && k.state == KeyState::Pressed)) {
            self.overlay.toggle();
        }
        let dt = if backend.fixed_step() || self.fixed_step {
            self.frame_time.as_secs_f32()
        } else {
            (now - self.last).as_secs_f32().min(0.25)
        };
        self.last = now;

        if config.zoom_keys {
            let mut z = ctx.zoom as i32;
            for e in events.iter() {
                z += zoom_step(e, self.start_zoom as i32 - z);
            }
            ctx.set_zoom(z.max(1) as u32);
        }
        if ctx.zoom != backend.zoom() {
            backend.set_zoom(ctx.zoom);
            ctx.zoom = backend.zoom();
        }
        if let Some(size) = Self::fit_size(config, backend) {
            // The grid follows the output: the loop reports the new grid
            // size once (a terminal reports its own resize too).
            events.retain(|e| !matches!(e, Event::Resize { .. }));
            if size != self.screen.size() {
                self.screen = Grid::filled(size.x, size.y, config.clear);
                ctx.size = size;
                events.push(Event::Resize { cols: size.x, rows: size.y });
            }
        }

        ctx.layer_px = backend.layer_px(ctx.size);
        ctx.begin_frame(dt, events);
        if !ctx.quit {
            let _s = ae_profile::span("update");
            self.game.update(ctx);
        }
        if ctx.quit {
            return Ok(false);
        }
        if ctx.post_fx != self.applied_fx {
            self.applied_fx = ctx.post_fx;
            backend.set_post_fx(self.applied_fx);
        }
        self.screen.clear(config.clear);
        {
            let _s = ae_profile::span("draw");
            self.game.draw(ctx, &mut self.screen);
        }
        if self.overlay.shown {
            let _s = ae_profile::span("profiler");
            self.overlay.draw(&mut self.screen);
        }
        backend.set_backdrop(ctx.backdrop.borrow().clone());
        {
            let _s = ae_profile::span("present");
            backend.present(&self.screen)?;
        }
        ae_profile::value(profiler::CPU, now.elapsed().as_secs_f64() * 1000.0);
        Ok(!(backend.finished() || config.max_frames.is_some_and(|n| ctx.frame >= n)))
    }

    /// End the run: the profile summary (`AE_PROFILE`); the last frame.
    pub fn finish(self) -> Grid {
        if self.print_profile {
            eprint!("{}", profiler::summary(self.config.fps));
        }
        self.screen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_taps_holds_and_shoots() {
        let s = Script::parse("2:Right 5:+w 9:-w 9:shot 12:F3 x:y", true);
        let at = |f: usize| s.events.iter().filter(|(a, _)| *a == f).map(|(_, e)| e.clone()).collect::<Vec<_>>();
        assert_eq!(at(2), [Event::press(Key::Right)]);
        assert_eq!(at(3), [Event::release(Key::Right)], "a tap ends a frame later");
        assert_eq!(at(5), [Event::press(Key::Char('w'))]);
        assert!(at(6).is_empty(), "held");
        assert_eq!(at(9), [Event::release(Key::Char('w'))]);
        assert_eq!(at(12), [Event::press(Key::F(3))]);
        assert_eq!(s.shots, [9]);
        // Without releases, a tap is a press alone; `-` is the key minus.
        let s = Script::parse("2:Right 3:-", false);
        assert_eq!(s.events, [(2, Event::press(Key::Right)), (3, Event::press(Key::Char('-')))]);
        assert_eq!(numbered("out/a.png", 120), "out/a-0120.png");
        assert_eq!(numbered("shot", 7), "shot-0007");
    }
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
        let mut b = Headless::new(5).with_event(1, Event::press(Key::Right)).with_event(3, Event::press(Key::Right));
        let last = run_with(&cfg(), Mover { p: pt(0, 0) }, &mut b).unwrap();
        assert_eq!(last.to_text(), "  @\n");
    }

    /// A backend whose output grows on frame 2, reporting it like a
    /// terminal does.
    struct Growing {
        frame: u32,
        size: Point,
    }
    impl Backend for Growing {
        fn present(&mut self, _: &Grid) -> io::Result<()> {
            self.frame += 1;
            Ok(())
        }
        fn poll(&mut self, _: Duration, out: &mut Vec<Event>) -> io::Result<()> {
            if self.frame == 2 {
                self.size = pt(9, 3);
                out.push(Event::Resize { cols: 9, rows: 3 });
            }
            Ok(())
        }
        fn supports_key_release(&self) -> bool {
            false
        }
        fn fixed_step(&self) -> bool {
            true
        }
        fn finished(&self) -> bool {
            self.frame >= 4
        }
        fn output_cells(&self) -> Option<Point> {
            Some(self.size)
        }
        fn name(&self) -> &'static str {
            "growing"
        }
    }

    #[test]
    fn a_resize_is_reported_once() {
        type Seen = std::rc::Rc<RefCell<(Vec<usize>, Point)>>;
        struct Count(Seen);
        impl Game for Count {
            fn update(&mut self, ctx: &mut Ctx) {
                let mut seen = self.0.borrow_mut();
                seen.0.push(ctx.events().iter().filter(|e| matches!(e, Event::Resize { .. })).count());
                seen.1 = ctx.size();
            }
            fn draw(&mut self, _: &Ctx, _: &mut Grid) {}
        }
        let config = Config { fit_window: true, ..cfg() };
        let mut b = Growing { frame: 0, size: pt(5, 1) };
        let seen = Seen::default();
        let last = run_with(&config, Count(seen.clone()), &mut b).unwrap();
        let seen = seen.borrow();
        assert_eq!(seen.0, [0, 0, 1, 0], "one resize, on the frame it happened");
        assert_eq!((seen.1, last.size()), (pt(9, 3), pt(9, 3)));
    }

    #[test]
    fn quit_stops_the_loop() {
        let mut b = Headless::new(100).with_event(2, Event::press(Key::Char('q')));
        run_with(&cfg(), Mover { p: pt(0, 0) }, &mut b).unwrap();
        assert!(!b.finished(), "stopped before 100 frames");
    }
}
