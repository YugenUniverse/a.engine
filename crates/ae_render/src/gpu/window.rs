//! The windowed GPU backend: winit drives the window, the engine drives the
//! loop. winit's `pump_app_events` lets [`Backend::poll`] pull events instead
//! of handing control to winit.
//!
//! In the browser the page drives: [`run_web`] hands the loop to winit,
//! which calls back once per animation frame.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use ae_core::{Event, Grid, Key, KeyEvent, KeyState, Mods, MouseButton, MouseEvent, MouseKind, pt};
use ae_font::{Atlas, FontSpec};
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key as WKey, NamedKey};
#[cfg(not(target_arch = "wasm32"))]
use winit::platform::pump_events::{EventLoopExtPumpEvents, PumpStatus};
use winit::window::{Window, WindowId};

#[cfg(not(target_arch = "wasm32"))]
use super::request_device;
use super::{GpuContext, GpuRenderer, Layer, PostFx, Viewport};
use crate::Backend;

/// Options for the GPU window.
#[derive(Clone, Debug)]
pub struct WindowOptions {
    /// The window's title.
    pub title: String,
    /// Grid size in cells.
    pub cols: i32,
    /// Grid size in cells.
    pub rows: i32,
    /// The font the cells are drawn in.
    pub font: FontSpec,
    /// Prefer a vsynced present mode. The loop itself always runs at the
    /// configured fps; presents are paced by the compositor either way.
    pub vsync: bool,
    /// The grid follows the window: resizing or zooming changes how many
    /// cells there are. Otherwise the fixed grid is scaled to fit.
    pub fit_window: bool,
    /// Initial pixel zoom; 0 picks the largest that fits the monitor.
    pub zoom: u32,
}

/// Largest pixel zoom.
pub const MAX_ZOOM: u32 = 8;

struct Gfx {
    info: String,
    adapter: String,
    compute: bool,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// Vsync off while presents are throttled (a hidden window).
    vsync: super::vsync::VsyncFallback,
    renderer: GpuRenderer,
    /// Everything submitted up to the last frame (the grid and any 3D
    /// drawn on this device): the next frame waits for it.
    last_frame: Option<wgpu::SubmissionIndex>,
}

impl Gfx {
    /// Configure the surface again with vsync on or off (None: as it is).
    fn set_vsync(&mut self, on: Option<bool>) {
        let Some(on) = on else { return };
        self.config.present_mode = if on { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        self.surface.configure(&self.device, &self.config);
    }

    /// Keep at most about one frame of GPU work queued ahead. Without
    /// this, a GPU slower than the loop lets work pile up in the driver,
    /// which then stalls at random: frames reach the screen unevenly while
    /// the loop (and its fps count and `dt`) still looks smooth. With it,
    /// a slow GPU slows the loop evenly, and `dt` tells the truth. (The
    /// browser paces frames itself and can't wait.)
    fn pace(&mut self, submitted: Option<wgpu::SubmissionIndex>) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let Some(submitted) = submitted else { return };
        if let Some(prev) = self.last_frame.replace(submitted) {
            let _ = self.device.poll(wgpu::PollType::Wait {
                submission_index: Some(prev),
                timeout: Some(std::time::Duration::from_millis(250)),
            });
        }
    }
}

/// A GPU found for a window: what [`App::setup`] needs.
struct Found {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    compute: bool,
}

/// The browser's GPU, found in the background, once found.
#[cfg(target_arch = "wasm32")]
type Pending = std::rc::Rc<std::cell::RefCell<Option<Result<Found, String>>>>;

/// The canvas, and the GPU being looked for.
#[cfg(target_arch = "wasm32")]
struct Waiting {
    window: Arc<Window>,
    found: Pending,
}

struct App {
    opts: WindowOptions,
    /// (Native: made with the event loop. Browser: made when the GPU is
    /// found, WebGPU if the browser has it, else WebGL2.)
    #[cfg(not(target_arch = "wasm32"))]
    instance: wgpu::Instance,
    #[cfg(target_arch = "wasm32")]
    pending: Option<Waiting>,
    atlas: Option<Atlas>,
    gfx: Option<Gfx>,
    error: Option<String>,
    events: Vec<Event>,
    mods: Mods,
    cursor: Option<(f64, f64)>,
    buttons: Vec<MouseButton>,
    viewport: Viewport,
    /// Size of the last presented grid, in cells (for mouse mapping).
    grid_cells: (i32, i32),
    zoom: u32,
    /// The compositor is ready for a new frame. On Wayland a hidden window
    /// gets no frame callbacks, and presenting anyway blocks inside
    /// `eglSwapBuffers`, freezing the loop ("application not responding").
    /// So we only present after winit's `RedrawRequested`, which it sends
    /// once the previous frame's callback has arrived.
    can_present: bool,
}

impl App {
    fn cell_px(&self) -> (u32, u32) {
        match (&self.gfx, &self.atlas) {
            (Some(g), _) => g.renderer.cell_size(),
            (None, Some(a)) => a.cell_size(),
            _ => (8, 16),
        }
    }

    fn cells_px(&self, cells: (i32, i32)) -> (u32, u32) {
        let (cw, ch) = self.cell_px();
        (cells.0.max(1) as u32 * cw, cells.1.max(1) as u32 * ch)
    }

    fn window_px(&self) -> (u32, u32) {
        self.gfx.as_ref().map_or((1, 1), |g| (g.config.width, g.config.height))
    }

    fn update_viewport(&mut self) {
        if self.gfx.is_none() {
            return;
        }
        self.viewport = self.viewport_for(self.grid_cells);
    }

    /// Where a grid of `cells` lands in the window.
    fn viewport_for(&self, cells: (i32, i32)) -> Viewport {
        let (gw, gh) = self.cells_px(cells);
        let (ww, wh) = self.window_px();
        if self.opts.fit_window {
            // Exact zoom; the grid was sized to fit, so only a sliver remains.
            let (w, h) = ((gw * self.zoom) as f32, (gh * self.zoom) as f32);
            Viewport { x: ((ww as f32 - w) / 2.0).floor().max(0.0), y: ((wh as f32 - h) / 2.0).floor().max(0.0), w, h }
        } else {
            Viewport::fit((gw, gh), (ww, wh))
        }
    }

    /// Cells that fit the window at the current zoom.
    fn fitting_cells(&self) -> (i32, i32) {
        let (cw, ch) = self.cell_px();
        let (ww, wh) = self.window_px();
        (((ww / (cw * self.zoom)) as i32).max(1), ((wh / (ch * self.zoom)) as i32).max(1))
    }

    /// The window, sized to the grid at the largest zoom that fits the
    /// monitor (the browser: the canvas, as the page sizes it).
    fn create_window(&mut self, el: &ActiveEventLoop) -> Result<Arc<Window>, String> {
        let (cw, ch) = self.cell_px();
        let (gw, gh) = (self.opts.cols.max(1) as u32 * cw, self.opts.rows.max(1) as u32 * ch);
        // Largest integer scale that fits comfortably on the monitor.
        let scale = el
            .primary_monitor()
            .or_else(|| el.available_monitors().next())
            .map(|m| {
                let s = m.size();
                ((s.width as f32 * 0.85 / gw as f32).min(s.height as f32 * 0.85 / gh as f32)).floor()
            })
            .unwrap_or(1.0)
            .clamp(1.0, MAX_ZOOM as f32) as u32;
        let scale = if self.opts.zoom > 0 { self.opts.zoom.min(MAX_ZOOM) } else { scale };
        self.zoom = scale;
        let attrs = Window::default_attributes()
            .with_title(self.opts.title.clone())
            .with_min_inner_size(PhysicalSize::new(cw * 8, ch * 4));
        #[cfg(not(target_arch = "wasm32"))]
        let attrs = attrs.with_inner_size(PhysicalSize::new(gw * scale, gh * scale));
        #[cfg(target_arch = "wasm32")]
        let attrs = {
            use winit::platform::web::WindowAttributesExtWebSys;
            attrs.with_append(true).with_prevent_default(true)
        };
        // `AE_APP_ID`: the window's app id (Wayland) / class (X11), so a
        // window manager rule can place it (test runs on a hidden
        // workspace).
        #[cfg(target_os = "linux")]
        let attrs = match std::env::var("AE_APP_ID") {
            Ok(id) if !id.is_empty() => {
                use winit::platform::wayland::WindowAttributesExtWayland;
                use winit::platform::x11::WindowAttributesExtX11;
                let attrs = WindowAttributesExtWayland::with_name(attrs, id.clone(), id.clone());
                WindowAttributesExtX11::with_name(attrs, id.clone(), id)
            }
            _ => attrs,
        };
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        #[cfg(target_arch = "wasm32")]
        {
            use winit::platform::web::WindowExtWebSys;
            // Crisp cells on high-density screens; keys go to the canvas.
            self.zoom = self.zoom.max(window.scale_factor().round() as u32).min(MAX_ZOOM);
            if let Some(c) = window.canvas() {
                let _ = c.focus();
            }
        }
        Ok(window)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn init(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let window = self.create_window(el)?;
        let surface = self.instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(self.instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue, compute) = request_device(&adapter)?;
        self.setup(Found { window, surface, adapter, device, queue, compute })
    }

    /// Open the canvas and look for the GPU in the background
    /// ([`App::found`] finishes when it is there).
    #[cfg(target_arch = "wasm32")]
    fn init(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let window = self.create_window(el)?;
        let pending = Pending::default();
        self.pending = Some(Waiting { window: window.clone(), found: pending.clone() });
        window.request_redraw();
        wasm_bindgen_futures::spawn_local(async move {
            let found = async {
                let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
                desc.backends = wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL;
                let instance = wgpu::util::new_instance_with_webgpu_detection(desc).await;
                let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
                let adapter = instance
                    .request_adapter(&wgpu::RequestAdapterOptions {
                        compatible_surface: Some(&surface),
                        ..Default::default()
                    })
                    .await
                    .map_err(|e| format!("no GPU adapter: {e}"))?;
                let (device, queue, compute) = super::request_device_async(&adapter).await?;
                // (Nothing else reports GPU errors in the browser.)
                device.on_uncaptured_error(std::sync::Arc::new(|e: wgpu::Error| log_error(&format!("GPU: {e}"))));
                device.set_device_lost_callback(|why, msg| log_error(&format!("GPU device lost ({why:?}): {msg}")));
                Ok(Found { window, surface, adapter, device, queue, compute })
            }
            .await;
            *pending.borrow_mut() = Some(found);
        });
        Ok(())
    }

    /// The browser's GPU, set up if it has been found. True once ready.
    #[cfg(target_arch = "wasm32")]
    fn found(&mut self) -> bool {
        if self.gfx.is_none()
            && let Some(found) = self.pending.as_ref().and_then(|p| p.found.borrow_mut().take())
        {
            self.pending = None;
            if let Err(e) = found.and_then(|f| self.setup(f)) {
                self.error = Some(e);
            }
        }
        self.gfx.is_some()
    }

    fn setup(&mut self, found: Found) -> Result<(), String> {
        let Found { window, surface, adapter, device, queue, compute } = found;
        let ai = adapter.get_info();
        let info = format!("gpu · {} · {:?}", ai.name, ai.backend);
        let adapter_name = format!("{} ({:?})", ai.name, ai.backend);

        let caps = surface.get_capabilities(&adapter);
        let format = surface_format(&caps.formats).ok_or("surface has no formats")?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface not supported by adapter")?;
        config.format = format;
        config.present_mode =
            if self.opts.vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        surface.configure(&device, &config);

        let atlas = self.atlas.take().ok_or("atlas already used")?;
        let renderer = GpuRenderer::new(&device, format, atlas);
        self.gfx = Some(Gfx {
            info,
            adapter: adapter_name,
            compute,
            window,
            surface,
            device,
            queue,
            config,
            vsync: super::vsync::VsyncFallback::new(self.opts.vsync),
            renderer,
            last_frame: None,
        });
        self.update_viewport();
        Ok(())
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if let Some(g) = &mut self.gfx
            && size.width > 0
            && size.height > 0
        {
            g.config.width = size.width;
            g.config.height = size.height;
            g.surface.configure(&g.device, &g.config);
        }
        self.update_viewport();
    }

    fn mouse_cell(&self) -> Option<ae_core::Point> {
        let (x, y) = self.cursor?;
        let (cx, cy) = self.viewport.cell_at(x, y, self.grid_cells.0, self.grid_cells.1);
        Some(pt(cx, cy))
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        #[cfg(target_arch = "wasm32")]
        let started = self.pending.is_some();
        #[cfg(not(target_arch = "wasm32"))]
        let started = false;
        if self.gfx.is_none()
            && !started
            && self.error.is_none()
            && let Err(e) = self.init(el)
        {
            self.error = Some(e);
        }
    }

    fn window_event(&mut self, _el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.events.push(Event::Quit),
            WindowEvent::RedrawRequested => self.can_present = true,
            WindowEvent::Resized(size) => self.resize(size),
            WindowEvent::Focused(f) => {
                if f && let Some(g) = &mut self.gfx {
                    let on = g.vsync.focused();
                    g.set_vsync(on);
                }
                self.events.push(Event::Focus(f));
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                let mut mods = Mods::empty();
                mods.set(Mods::SHIFT, s.shift_key());
                mods.set(Mods::CTRL, s.control_key());
                mods.set(Mods::ALT, s.alt_key());
                mods.set(Mods::SUPER, s.super_key());
                self.mods = mods;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(key) = convert_key(&event.logical_key, self.mods) {
                    let state = match (event.state, event.repeat) {
                        (ElementState::Released, _) => KeyState::Released,
                        (ElementState::Pressed, true) => KeyState::Repeat,
                        (ElementState::Pressed, false) => KeyState::Pressed,
                    };
                    self.events.push(Event::Key(KeyEvent { key, mods: self.mods, state }));
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some((position.x, position.y));
                if let Some(pos) = self.mouse_cell() {
                    let kind = match self.buttons.last() {
                        Some(&b) => MouseKind::Drag(b),
                        None => MouseKind::Move,
                    };
                    self.events.push(Event::Mouse(MouseEvent { pos, kind, mods: self.mods }));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    winit::event::MouseButton::Left => MouseButton::Left,
                    winit::event::MouseButton::Right => MouseButton::Right,
                    winit::event::MouseButton::Middle => MouseButton::Middle,
                    _ => return,
                };
                let kind = match state {
                    ElementState::Pressed => {
                        self.buttons.push(b);
                        MouseKind::Down(b)
                    }
                    ElementState::Released => {
                        self.buttons.retain(|&x| x != b);
                        MouseKind::Up(b)
                    }
                };
                if let Some(pos) = self.mouse_cell() {
                    self.events.push(Event::Mouse(MouseEvent { pos, kind, mods: self.mods }));
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y,
                };
                if let (Some(pos), true) = (self.mouse_cell(), dy != 0.0) {
                    let kind = if dy > 0.0 { MouseKind::ScrollUp } else { MouseKind::ScrollDown };
                    self.events.push(Event::Mouse(MouseEvent { pos, kind, mods: self.mods }));
                }
            }
            _ => {}
        }
    }
}

fn convert_key(k: &WKey, mods: Mods) -> Option<Key> {
    Some(match k {
        WKey::Character(s) => Key::Char(s.chars().next()?),
        WKey::Named(n) => match n {
            NamedKey::Enter => Key::Enter,
            NamedKey::Escape => Key::Escape,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Tab if mods.contains(Mods::SHIFT) => Key::BackTab,
            NamedKey::Tab => Key::Tab,
            NamedKey::Space => Key::Char(' '),
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::Insert => Key::Insert,
            NamedKey::Delete => Key::Delete,
            NamedKey::F1 => Key::F(1),
            NamedKey::F2 => Key::F(2),
            NamedKey::F3 => Key::F(3),
            NamedKey::F4 => Key::F(4),
            NamedKey::F5 => Key::F(5),
            NamedKey::F6 => Key::F(6),
            NamedKey::F7 => Key::F(7),
            NamedKey::F8 => Key::F(8),
            NamedKey::F9 => Key::F(9),
            NamedKey::F10 => Key::F(10),
            NamedKey::F11 => Key::F(11),
            NamedKey::F12 => Key::F(12),
            NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super => return None,
            _ => Key::Other,
        },
        _ => Key::Other,
    })
}

/// A native window rendering the grid with wgpu (in the browser, a canvas:
/// see `run_web`, in builds for the browser).
pub struct GpuBackend {
    #[cfg(not(target_arch = "wasm32"))]
    event_loop: EventLoop<()>,
    app: App,
    fx: PostFx,
    start: Instant,
    #[cfg(not(target_arch = "wasm32"))]
    exited: bool,
}

fn new_app(opts: WindowOptions, #[cfg(not(target_arch = "wasm32"))] instance: wgpu::Instance) -> io::Result<App> {
    let font = opts.font.load().map_err(|e| io::Error::other(e.to_string()))?;
    let (opts_cols, opts_rows) = (opts.cols, opts.rows);
    Ok(App {
        opts,
        #[cfg(not(target_arch = "wasm32"))]
        instance,
        #[cfg(target_arch = "wasm32")]
        pending: None,
        atlas: Some(Atlas::new(font)),
        gfx: None,
        error: None,
        events: Vec::new(),
        mods: Mods::empty(),
        cursor: None,
        buttons: Vec::new(),
        viewport: Viewport { x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
        grid_cells: (opts_cols, opts_rows),
        zoom: 1,
        can_present: true,
    })
}

#[cfg(not(target_arch = "wasm32"))]
impl GpuBackend {
    /// Open the window. Fails (so callers can fall back to the terminal) if
    /// there is no display, no GPU, or the font cannot be loaded.
    pub fn new(opts: WindowOptions) -> io::Result<Self> {
        let err = |e: String| io::Error::other(e);
        let event_loop = EventLoop::new().map_err(|e| err(e.to_string()))?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(
            event_loop.owned_display_handle(),
        )));
        let app = new_app(opts, instance)?;
        let mut b = Self { event_loop, app, fx: PostFx::NONE, start: Instant::now(), exited: false };
        // Pump until the window and GPU are up.
        let deadline = Instant::now() + Duration::from_secs(10);
        while b.app.gfx.is_none() {
            if let Some(e) = b.app.error.take() {
                return Err(err(e));
            }
            if Instant::now() > deadline {
                return Err(err("timed out creating the window".into()));
            }
            if let PumpStatus::Exit(_) = b.event_loop.pump_app_events(Some(Duration::from_millis(10)), &mut b.app) {
                return Err(err("event loop exited during startup".into()));
            }
        }
        Ok(b)
    }
}

impl Backend for GpuBackend {
    fn present(&mut self, grid: &Grid) -> io::Result<()> {
        if !self.app.can_present {
            // The compositor hasn't asked for a frame (busy, or hidden):
            // skip it, but still pace any 3D work drawn this tick.
            if let Some(g) = &mut self.app.gfx {
                let done = g.queue.submit([]);
                g.pace(done);
            }
            return Ok(());
        }
        if self.app.gfx.is_none() {
            return Ok(()); // no window yet
        }
        if self.app.grid_cells != (grid.width(), grid.height()) {
            self.app.grid_cells = (grid.width(), grid.height());
            self.app.update_viewport();
        }
        let Some(g) = &mut self.app.gfx else {
            return Ok(());
        };
        let started = Instant::now();
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                g.surface.configure(&g.device, &g.config);
                return Ok(());
            }
            _ => return Ok(()), // timeout, occluded, validation: skip this frame
        };
        let view = frame.texture.create_view(&Default::default());
        let mut enc = g.device.create_command_encoder(&Default::default());
        let t = self.start.elapsed().as_secs_f32();
        g.renderer.render(&g.device, &g.queue, &mut enc, grid, &view, self.app.viewport, self.fx, t);
        let done = g.queue.submit([enc.finish()]);
        g.window.pre_present_notify();
        g.queue.present(frame);
        g.pace(done);
        let on = g.vsync.presented(started.elapsed(), Instant::now());
        g.set_vsync(on);
        self.app.can_present = false;
        g.window.request_redraw();
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    fn poll(&mut self, _timeout: Duration, out: &mut Vec<Event>) -> io::Result<()> {
        // The browser delivers events between frames: hand them over.
        out.append(&mut self.app.events);
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll(&mut self, timeout: Duration, out: &mut Vec<Event>) -> io::Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let status = self.event_loop.pump_app_events(Some(left), &mut self.app);
            if matches!(status, PumpStatus::Exit(_)) && !self.exited {
                self.exited = true;
                self.app.events.push(Event::Quit);
            }
            out.append(&mut self.app.events);
            if left.is_zero() || self.exited {
                return Ok(());
            }
        }
    }

    fn supports_key_release(&self) -> bool {
        true
    }

    fn screenshot(&mut self, grid: &Grid) -> Option<Result<ae_font::software::Image, String>> {
        let g = self.app.gfx.as_mut()?;
        let (w, h) = (g.config.width, g.config.height);
        let target = g.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ae screenshot"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: g.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = target.create_view(&Default::default());
        let mut enc = g.device.create_command_encoder(&Default::default());
        let t = self.start.elapsed().as_secs_f32();
        g.renderer.render(&g.device, &g.queue, &mut enc, grid, &view, self.app.viewport, self.fx, t);
        g.queue.submit([enc.finish()]);
        let bgra = matches!(g.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        Some(super::read_texture(&g.device, &g.queue, &target).map(|mut img| {
            if bgra {
                img.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
            }
            img
        }))
    }

    fn set_post_fx(&mut self, fx: PostFx) {
        self.fx = fx;
    }

    fn output_cells(&self) -> Option<ae_core::Point> {
        self.app.opts.fit_window.then(|| {
            let (c, r) = self.app.fitting_cells();
            pt(c, r)
        })
    }

    fn zoom(&self) -> u32 {
        self.app.zoom
    }

    fn set_zoom(&mut self, zoom: u32) {
        let z = zoom.clamp(1, MAX_ZOOM);
        if z != self.app.zoom {
            self.app.zoom = z;
            self.app.update_viewport();
        }
    }

    fn cell_aspect(&self) -> f32 {
        let (cw, ch) = self.app.cell_px();
        cw as f32 / ch as f32
    }

    fn name(&self) -> &'static str {
        "gpu"
    }

    fn gpu(&self) -> Option<GpuContext> {
        self.app.gfx.as_ref().map(|g| GpuContext {
            device: g.device.clone(),
            queue: g.queue.clone(),
            adapter: g.adapter.clone(),
            compute: g.compute,
        })
    }

    fn layer_px(&self, cells: ae_core::Point) -> Option<(u32, u32)> {
        let v = self.app.viewport_for((cells.x, cells.y));
        Some((v.w.round().max(1.0) as u32, v.h.round().max(1.0) as u32))
    }

    fn set_backdrop(&mut self, layer: Option<Layer>) {
        if let Some(g) = &mut self.app.gfx {
            g.renderer.set_backdrop(layer);
        }
    }

    fn info(&self) -> String {
        self.app.gfx.as_ref().map_or_else(|| "gpu".into(), |g| g.info.clone())
    }
}

/// Run in the browser: a canvas filling its place in the page (style it
/// with CSS), and `frame` called once per animation frame once the GPU is
/// up, until it returns false. Returns at once; the page runs the loop.
#[cfg(target_arch = "wasm32")]
pub fn run_web(opts: WindowOptions, frame: impl FnMut(&mut dyn Backend) -> bool + 'static) -> io::Result<()> {
    use winit::platform::web::EventLoopExtWebSys;

    struct Web<F> {
        backend: GpuBackend,
        frame: F,
        running: bool,
        told: bool,
    }

    impl<F: FnMut(&mut dyn Backend) -> bool> ApplicationHandler for Web<F> {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            self.backend.app.resumed(el);
        }

        fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
            let redraw = matches!(event, WindowEvent::RedrawRequested);
            if matches!(event, WindowEvent::CloseRequested) {
                self.running = false;
            }
            self.backend.app.window_event(el, id, event);
            if !redraw || !self.running {
                return;
            }
            if let Some(e) = self.backend.app.error.take().filter(|_| !self.told) {
                self.told = true;
                log_error(&e);
                return;
            }
            if self.backend.app.found() && !(self.frame)(&mut self.backend) {
                self.running = false;
                el.exit();
                return;
            }
            // The next frame (presenting asks too; a skipped present doesn't).
            let app = &self.backend.app;
            if let Some(g) = &app.gfx {
                g.window.request_redraw();
            } else if let Some(w) = &app.pending {
                w.window.request_redraw(); // still looking for the GPU
            }
        }
    }

    let event_loop = EventLoop::new().map_err(|e| io::Error::other(e.to_string()))?;
    let backend = GpuBackend { app: new_app(opts)?, fx: PostFx::NONE, start: Instant::now() };
    event_loop.spawn_app(Web { backend, frame, running: true, told: false });
    Ok(())
}

/// Report an error where the user can see it: the browser's console, and
/// on the page (or a player sees only a black page: a GPU that can't
/// start, a panic).
#[cfg(target_arch = "wasm32")]
pub fn log_error(e: &str) {
    web_sys::console::error_1(&format!("a.engine: {e}").into());
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let note = match doc.get_element_by_id("ae-error") {
        Some(n) => n,
        None => {
            let Ok(n) = doc.create_element("pre") else { return };
            n.set_id("ae-error");
            let _ = n.set_attribute(
                "style",
                "position:fixed;left:0;right:0;bottom:0;margin:0;padding:8px 12px;max-height:40vh;\
                 overflow:auto;background:#200;color:#f99;font:13px monospace;white-space:pre-wrap;z-index:9",
            );
            if let Some(body) = doc.body() {
                let _ = body.append_child(&n);
            }
            n
        }
    };
    let old = note.text_content().unwrap_or_default();
    note.set_text_content(Some(&format!("{old}{}error: {e}", if old.is_empty() { "" } else { "\n" })));
}

/// The window's format: 8-bit and not sRGB (grid colors are already sRGB
/// bytes), BGRA or RGBA, before any other; else any non-sRGB one, else the
/// first. (Vulkan on Mesa lists 10- and 16-bit formats too: twice the
/// bytes a frame for nothing, and the screenshot reads 8-bit pixels.)
fn surface_format(formats: &[wgpu::TextureFormat]) -> Option<wgpu::TextureFormat> {
    use wgpu::TextureFormat::{Bgra8Unorm, Rgba8Unorm};
    let has = |f: wgpu::TextureFormat| formats.contains(&f).then_some(f);
    has(Bgra8Unorm)
        .or_else(|| has(Rgba8Unorm))
        .or_else(|| formats.iter().copied().find(|f| !f.has_srgb_suffix()))
        .or_else(|| formats.first().copied())
}

#[cfg(test)]
mod format_tests {
    use super::surface_format;
    use wgpu::TextureFormat as F;

    #[test]
    fn the_window_takes_plain_8_bit_first() {
        let listed = [F::Rgb10a2Unorm, F::Rgba16Float, F::Bgra8UnormSrgb, F::Bgra8Unorm];
        assert_eq!(surface_format(&listed), Some(F::Bgra8Unorm));
        assert_eq!(surface_format(&[F::Rgba8UnormSrgb, F::Rgba8Unorm]), Some(F::Rgba8Unorm));
        assert_eq!(surface_format(&[F::Bgra8UnormSrgb, F::Rgb10a2Unorm]), Some(F::Rgb10a2Unorm));
        assert_eq!(surface_format(&[F::Bgra8UnormSrgb]), Some(F::Bgra8UnormSrgb));
        assert_eq!(surface_format(&[]), None);
    }
}
