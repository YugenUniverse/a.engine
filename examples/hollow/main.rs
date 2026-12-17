//! The hollow (M11): a small game whose area was built in the editor and
//! whose behaviour is partly in scripts.
//!
//! Light the three shrine lanterns, keep out of the sentry's sight, and
//! leave by the gate when it sinks. The area is `assets/scenes/hollow.ron`
//! (open it in `cargo run --release -p ae_editor -- assets/scenes/hollow.ron`
//! and save: the running game loads it again). The lanterns, the gate,
//! the sentry, the fireflies and the way out are `.rhai` scripts in
//! `assets/scripts` (save one while the game runs and it reloads).
//!
//!     cargo run --release --example hollow
//!
//! W A S D / arrows: walk · Q / E or right drag: turn the view · wheel:
//! zoom · r: start again · F1: edit the area here (the editor's keys; F1
//! back; ctrl+s saves the file) · Esc: skip the intro · ctrl+q: quit.
//!
//! Needs the GPU window; in a terminal it says so and quits.

mod game;

use aengine::audio::synth;
use aengine::audio::{Audio, Bus, Sfx, Spatial};
use aengine::gpu3d::Gpu3D;
use aengine::prelude::*;
use aengine::raster::glam::{Vec2, Vec3};
use aengine::raster::{CameraBlend, CameraPath, Orbit, Style};
use aengine::script::ScriptInput;
use aengine::world::CameraTrack;
use aengine::world::prelude::{Environment, draw_world};

use ae_editor::parts::Parts;
use ae_editor::{EditInput, Scene};
use game::{Cue, Hollow, area};

struct Sounds {
    audio: Audio,
    chime: Sfx,
    low: Sfx,
    gong: Sfx,
    tick: Sfx,
}

impl Sounds {
    fn open() -> Option<Self> {
        let audio = Audio::open().ok()?;
        Some(Self {
            audio,
            chime: Sfx::made([synth::chime(synth::note(76.0), 2.0), synth::chime(synth::note(79.0), 2.0)]).gain(0.5),
            low: Sfx::made([synth::chime(synth::note(45.0), 1.5)]).gain(0.7),
            gong: Sfx::made([synth::chime(synth::note(52.0), 4.0)]).gain(0.8),
            tick: Sfx::made([synth::gravel_step(3), synth::gravel_step(4)]).gain(0.4),
        })
    }

    fn play(&mut self, cue: Cue, listener: Vec3) {
        let near = Spatial { near: 2.0, far: 18.0, ..Spatial::default() };
        let a = &mut self.audio;
        a.set_listener(listener, aengine::raster::glam::Quat::IDENTITY);
        match cue {
            Cue::Lit(at) => a.play_at(&self.chime, Bus::Effects, at, Spatial { far: 40.0, ..near }, 0.0),
            Cue::Opening => {
                a.play(&self.gong, Bus::Effects, 0.8, 0.0);
            }
            Cue::Spotted => {
                a.play(&self.low, Bus::Effects, 0.9, 0.0);
            }
            Cue::Escaped => {
                a.play(&self.chime, Bus::Effects, 0.8, 0.0);
                a.play(&self.gong, Bus::Effects, 0.5, 0.0);
            }
            Cue::Turned(at) => a.play_at(&self.tick, Bus::Effects, at, near, 0.0),
        }
    }
}

struct App {
    game: Option<Hollow>,
    gpu: Option<Gpu3D>,
    error: Option<String>,
    style: Style,
    orbit: Orbit,
    /// The intro (a track in the area) and how far it has played.
    intro: Option<(CameraPath, f32, f32)>,
    blend: Option<CameraBlend>,
    editing: bool,
    sounds: Option<Sounds>,
    drag: Option<Point>,
}

impl App {
    fn start_intro(&mut self) {
        let Some(g) = &mut self.game else { return };
        self.intro = g.named("intro").map(|track| {
            let path = CameraTrack::path(&g.sim.world, track);
            let length = path.duration();
            (path, 0.0, length)
        });
    }
}

impl Game for App {
    fn update(&mut self, ctx: &mut Ctx) {
        let ctrl_q = ctx.events().iter().any(|e| {
            matches!(e, Event::Key(k) if k.state != KeyState::Released && k.mods.contains(Mods::CTRL) && matches!(k.key, Key::Char('q' | 'Q')))
        });
        if ctrl_q || ctx.events().iter().any(|e| matches!(e, Event::Quit)) {
            ctx.quit();
        }
        let dt = ctx.dt().min(0.1);
        let Some(g) = &mut self.game else { return };
        let f1 = ctx
            .events()
            .iter()
            .any(|e| matches!(e, Event::Key(k) if k.key == Key::F(1) && k.state == KeyState::Pressed));
        if f1 {
            self.editing = !self.editing;
            if self.editing {
                g.ed.orbit = self.orbit;
                g.ed.say("editing the area: F1 back to the game, ctrl+s saves it");
            } else {
                g.seen_area();
            }
        }
        if self.editing {
            g.sim.propagate();
            g.seen_area();
            return;
        }
        let input = {
            let mut input = g.sim.world.resource_mut::<ScriptInput>();
            input.feed(ctx.events());
            input.clone()
        };
        let held = |names: &[&str]| names.iter().any(|n| input.held.contains(*n));
        if input.pressed.contains("r") {
            if let Err(e) = g.load() {
                g.say(e);
            }
            self.intro = None;
        }
        // The intro plays first; any key but the walk keys' release skips it.
        if let Some((_, t, length)) = &mut self.intro {
            *t += dt;
            if *t >= *length || !input.pressed.is_empty() {
                self.intro = None;
                let mut blend = CameraBlend::new(1.2);
                if let Some(r) = &self.gpu {
                    blend.start(r.camera);
                }
                self.blend = Some(blend);
            }
            g.step(Vec2::ZERO, Vec3::NEG_Z, dt);
        } else {
            let wish = Vec2::new(
                held(&["d", "right"]) as i32 as f32 - held(&["a", "left"]) as i32 as f32,
                held(&["w", "up"]) as i32 as f32 - held(&["s", "down"]) as i32 as f32,
            );
            let turn = held(&["e"]) as i32 as f32 - held(&["q"]) as i32 as f32;
            self.orbit.yaw += turn * 1.8 * dt;
            let ahead = self.gpu.as_ref().map_or(Vec3::NEG_Z, |r| r.camera.ground_forward());
            g.step(wish, ahead, dt);
        }
        // The mouse: right drag turns, the wheel zooms.
        for e in ctx.events() {
            if let Event::Mouse(m) = e {
                match m.kind {
                    MouseKind::Down(MouseButton::Right) => self.drag = Some(m.pos),
                    MouseKind::Up(MouseButton::Right) => self.drag = None,
                    MouseKind::Move | MouseKind::Drag(_) => {
                        if let Some(from) = self.drag {
                            self.orbit.yaw -= (m.pos.x - from.x) as f32 * 0.04;
                            self.orbit.pitch = (self.orbit.pitch - (m.pos.y - from.y) as f32 * 0.04).clamp(-1.2, -0.15);
                            self.drag = Some(m.pos);
                        }
                    }
                    MouseKind::ScrollUp => self.orbit.distance = (self.orbit.distance / 1.1).max(3.0),
                    MouseKind::ScrollDown => self.orbit.distance = (self.orbit.distance * 1.1).min(25.0),
                    _ => {}
                }
            }
        }
        let target = g.player_at() + Vec3::Y * 1.0;
        self.orbit.target = self.orbit.target.lerp(target, (dt * 6.0).min(1.0));
        let cues = std::mem::take(&mut g.cues);
        if let Some(s) = &mut self.sounds {
            for c in cues {
                s.play(c, target);
            }
        }
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        s.fill(s.rect(), Cell::TRANSPARENT);
        if self.gpu.is_none() && self.error.is_none() {
            let made =
                ctx.gpu().ok_or("the hollow needs the GPU window (run without --term)".to_string()).and_then(|gpu| {
                    let mut r = Gpu3D::with_context(gpu)?;
                    let parts = Parts::upload(&mut r)?;
                    let game = Hollow::new(&parts, area())?;
                    Ok((r, game))
                });
            match made {
                Ok((r, g)) => {
                    self.orbit.target = g.player_at() + Vec3::Y;
                    self.gpu = Some(r);
                    self.game = Some(g);
                    self.sounds = Sounds::open();
                    self.start_intro();
                }
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(e) = &self.error {
            s.print(pt(2, 1), e, Rgba::WHITE, rgb(120, 20, 20));
            return;
        }
        let (Some(px), Some(r), Some(g)) = (ctx.layer_px(), &mut self.gpu, &mut self.game) else { return };
        let view = if self.editing { g.ed.viewport(s.size()) } else { s.rect() };
        // The camera: the editor's while editing, the intro, or following.
        if self.editing {
            g.ed.orbit.apply(&mut r.camera);
        } else if let Some((path, t, _)) = &self.intro {
            path.apply(*t, &mut r.camera);
        } else {
            self.orbit.apply(&mut r.camera);
            if let Some(b) = &mut self.blend {
                r.camera = b.apply(r.camera, self.orbit.target, ctx.dt());
                if !b.active() {
                    self.blend = None;
                }
            }
        }
        r.fine_letters = 2;
        r.fit_hybrid_in(view, (s.size().x, s.size().y), px);
        let env = Environment::of(&mut g.sim.world).unwrap_or_default();
        env.apply(r);
        r.lights.clear();
        r.time = g.sim.time().elapsed() as f32;
        r.begin(env.background);
        draw_world(&mut g.sim.world, r);
        match r.render_hybrid(s, &self.style) {
            Ok(layer) => ctx.set_backdrop(Some(layer)),
            Err(e) => self.error = Some(e),
        }
        if self.editing {
            let cell_w = px.0 as f32 / s.size().x.max(1) as f32;
            let cell_h = px.1 as f32 / s.size().y.max(1) as f32;
            let aspect = view.w as f32 * cell_w / (view.h as f32 * cell_h).max(1.0);
            let mut sc = Scene { world: &mut g.sim.world, registry: &g.registry, camera: &mut r.camera, aspect };
            g.ed.frame(&mut sc, &EditInput::from_ctx(ctx), s, ctx.dt());
            return;
        }
        hud(g, self.intro.is_some(), s);
    }
}

/// The lanterns lit, what happened, the keys.
fn hud(g: &Hollow, intro: bool, s: &mut Grid) {
    let (w, h) = (s.size().x, s.size().y);
    let dim = rgb(120, 130, 150);
    // A dark band behind text, so it reads over bright ground.
    let bg = Rgba::new(0, 0, 0, 190);
    if intro {
        s.print(pt(1, h - 2), " the hollow  ·  any key to begin ", rgb(200, 210, 230), bg);
        return;
    }
    let mut x = 2;
    s.print(pt(x - 1, 1), " lanterns ", dim, bg);
    x += 9;
    for i in 0..g.lanterns {
        let lit = i < g.lit.len();
        let (c, col) = if lit { ('☼', rgb(255, 190, 90)) } else { ('o', rgb(90, 100, 130)) };
        s.set(pt(x, 1), Cell::new(c, col, bg));
        s.set(pt(x + 1, 1), Cell::new(' ', col, bg));
        x += 2;
    }
    if g.open {
        s.print(pt(x, 1), "· the gate is open ", rgb(120, 230, 200), bg);
    }
    for (i, (text, age)) in g.said.iter().enumerate() {
        let fade = (1.0 - ((age - 5.0) / 3.0).clamp(0.0, 1.0)) * 0.85 + 0.15;
        let c = (235.0 * fade) as u8;
        let y = h - 3 - (g.said.len() - 1 - i) as i32;
        s.print(pt(1, y), &format!(" {text} "), rgb(c, c, (c as f32 * 0.92) as u8), bg);
    }
    let keys = "wasd walk · q e / right drag turn · wheel zoom · r again · F1 edit the area";
    s.print(pt((w - keys.chars().count() as i32 - 3).max(1), h - 1), &format!(" {keys} "), dim, bg);
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let config = Config {
        title: "the hollow".into(),
        cols: 160,
        rows: 50,
        fit_window: true,
        zoom_keys: false,
        ..Default::default()
    };
    let style = Style { exposure: 0.7, auto_exposure: Some(Default::default()), ..Style::letters() };
    let orbit = Orbit { distance: 6.5, pitch: -0.45, yaw: 0.0, ..Orbit::default() };
    aengine::run(
        config,
        App {
            game: None,
            gpu: None,
            error: None,
            style,
            orbit,
            intro: None,
            blend: None,
            editing: false,
            sounds: None,
            drag: None,
        },
    )
}
