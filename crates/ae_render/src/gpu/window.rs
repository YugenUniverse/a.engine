//! The windowed GPU backend: winit drives the window, the engine drives the
//! loop. winit's `pump_app_events` lets [`Backend::poll`] pull events instead
//! of handing control to winit.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ae_core::{
    Event, Grid, Key, KeyEvent, KeyState, Mods, MouseButton, MouseEvent, MouseKind, pt,
};
use ae_font::{Atlas, FontSpec};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::platform::pump_events::{EventLoopExtPumpEvents, PumpStatus};
use winit::window::{Window, WindowId};

use super::{GpuRenderer, PostFx, Viewport, request_device};
use crate::Backend;

/// Options for the GPU window.
#[derive(Clone, Debug)]
pub struct WindowOptions {
    pub title: String,
    pub cols: i32,
    pub rows: i32,
    pub font: FontSpec,
    /// Prefer a vsynced present mode. The loop itself always runs at the
    /// configured fps; presents are paced by the compositor either way.
    pub vsync: bool,
}

struct Gfx {
    info: String,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: GpuRenderer,
}

struct App {
    opts: WindowOptions,
    instance: wgpu::Instance,
    atlas: Option<Atlas>,
    gfx: Option<Gfx>,
    error: Option<String>,
    events: Vec<Event>,
    mods: Mods,
    cursor: Option<(f64, f64)>,
    buttons: Vec<MouseButton>,
    viewport: Viewport,
    /// The compositor is ready for a new frame. On Wayland a hidden window
    /// gets no frame callbacks, and presenting anyway blocks inside
    /// `eglSwapBuffers`, freezing the loop ("application not responding").
    /// So we only present after winit's `RedrawRequested`, which it sends
    /// once the previous frame's callback has arrived.
    can_present: bool,
}

impl App {
    fn grid_px(&self) -> (u32, u32) {
        let (cw, ch) = match (&self.gfx, &self.atlas) {
            (Some(g), _) => g.renderer.cell_size(),
            (None, Some(a)) => a.cell_size(),
            _ => (8, 16),
        };
        (self.opts.cols as u32 * cw, self.opts.rows as u32 * ch)
    }

    fn update_viewport(&mut self) {
        if let Some(g) = &self.gfx {
            self.viewport = Viewport::fit(self.grid_px(), (g.config.width, g.config.height));
        }
    }

    fn init(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let (gw, gh) = self.grid_px();
        // Largest integer scale that fits comfortably on the monitor.
        let scale = el
            .primary_monitor()
            .or_else(|| el.available_monitors().next())
            .map(|m| {
                let s = m.size();
                ((s.width as f32 * 0.85 / gw as f32).min(s.height as f32 * 0.85 / gh as f32)).floor()
            })
            .unwrap_or(1.0)
            .max(1.0) as u32;
        let attrs = Window::default_attributes()
            .with_title(self.opts.title.clone())
            .with_inner_size(PhysicalSize::new(gw * scale, gh * scale))
            .with_min_inner_size(PhysicalSize::new(gw / 2, gh / 2));
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let surface = self.instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(self.instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue) = request_device(&adapter)?;
        let ai = adapter.get_info();
        let info = format!("gpu · {} · {:?}", ai.name, ai.backend);

        let caps = surface.get_capabilities(&adapter);
        // Prefer a non-sRGB format: grid colors are already sRGB bytes.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.has_srgb_suffix())
            .or_else(|| caps.formats.first().copied())
            .ok_or("surface has no formats")?;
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
        self.gfx = Some(Gfx { info, window, surface, device, queue, config, renderer });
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
        let (cx, cy) = self.viewport.cell_at(x, y, self.opts.cols, self.opts.rows);
        Some(pt(cx, cy))
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_none()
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
            WindowEvent::Focused(f) => self.events.push(Event::Focus(f)),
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

/// A native window rendering the grid with wgpu.
pub struct GpuBackend {
    event_loop: EventLoop<()>,
    app: App,
    fx: PostFx,
    start: Instant,
    exited: bool,
}

impl GpuBackend {
    /// Open the window. Fails (so callers can fall back to the terminal) if
    /// there is no display, no GPU, or the font cannot be loaded.
    pub fn new(opts: WindowOptions) -> io::Result<Self> {
        let err = |e: String| io::Error::other(e);
        let font = opts.font.load().map_err(|e| err(e.to_string()))?;
        let event_loop = EventLoop::new().map_err(|e| err(e.to_string()))?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(
            Box::new(event_loop.owned_display_handle()),
        ));
        let app = App {
            opts,
            instance,
            atlas: Some(Atlas::new(font)),
            gfx: None,
            error: None,
            events: Vec::new(),
            mods: Mods::empty(),
            cursor: None,
            buttons: Vec::new(),
            viewport: Viewport { x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
            can_present: true,
        };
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
        let Some(g) = &mut self.app.gfx else { return Ok(()) };
        if !self.app.can_present {
            return Ok(()); // the compositor hasn't asked for a frame (e.g. window hidden)
        }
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
        g.queue.submit([enc.finish()]);
        g.window.pre_present_notify();
        g.queue.present(frame);
        self.app.can_present = false;
        g.window.request_redraw();
        Ok(())
    }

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

    fn set_post_fx(&mut self, fx: PostFx) {
        self.fx = fx;
    }

    fn name(&self) -> &'static str {
        "gpu"
    }

    fn info(&self) -> String {
        self.app.gfx.as_ref().map_or_else(|| "gpu".into(), |g| g.info.clone())
    }
}
