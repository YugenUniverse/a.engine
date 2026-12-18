//! `ae_ui`'s widgets in one place: a pack to sort (an item grid with
//! tooltips), a list of places, settings (sliders, ticks, a name to type),
//! and the theme switched at a press. The settings and the theme are kept
//! between runs (`ae_game::Store`: a file on a desktop, the browser's
//! storage on the web). The same in a window and in a terminal:
//!
//!     cargo run --release --example ui_gallery
//!     cargo run --release --example ui_gallery -- --term
//!
//! Arrows / tab / pad move the focus, enter / space / the pad's south
//! button choose, the mouse points and clicks, escape quits.

use aengine::game::Store;
use aengine::prelude::*;
use aengine::ui::{Slot, Theme, Ui, UiInput, id};
use serde::{Deserialize, Serialize};

/// What the gallery keeps between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    name: String,
    volume: f32,
    speed: f32,
    subtitles: bool,
    theme: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self { name: "Wren".into(), volume: 0.5, speed: 1.0, subtitles: true, theme: 0 }
    }
}

struct Gallery {
    ui: Ui,
    store: Store,
    /// As last kept (saved again when the settings differ).
    kept: Settings,
    theme: usize,
    pack: Vec<Option<Slot>>,
    picked: usize,
    places: Vec<&'static str>,
    place: usize,
    name: String,
    volume: f32,
    speed: f32,
    subtitles: bool,
    log: Vec<String>,
}

fn slot(glyph: char, color: Rgba, name: &str, count: u32) -> Option<Slot> {
    Some(Slot { glyph, color, name: name.into(), count })
}

impl Gallery {
    fn new(store: Store) -> Self {
        let kept: Settings = store.load_settings("settings");
        let mut pack = vec![
            slot('!', rgb(255, 90, 90), "healing draught", 3),
            slot('/', rgb(200, 160, 110), "ash staff", 1),
            slot('$', rgb(255, 215, 0), "gold", 120),
            slot('%', rgb(170, 220, 120), "dried herbs", 7),
            slot('?', rgb(220, 220, 255), "scroll of light", 2),
            slot('*', rgb(140, 220, 255), "lantern oil", 4),
        ];
        pack.resize(16, None);
        Self {
            ui: Ui::default(),
            theme: kept.theme,
            pack,
            picked: 0,
            places: vec![
                "the ruin on the hill",
                "the west meadow",
                "the crypt stairs",
                "the caravan road",
                "the mill",
                "the rope bridge",
                "the old well",
                "the lantern posts",
                "the fox's den",
            ],
            place: 0,
            name: kept.name.clone(),
            volume: kept.volume,
            speed: kept.speed,
            subtitles: kept.subtitles,
            log: vec!["welcome to the gallery".into()],
            store,
            kept,
        }
    }

    fn settings(&self) -> Settings {
        Settings {
            name: self.name.clone(),
            volume: self.volume,
            speed: self.speed,
            subtitles: self.subtitles,
            theme: self.theme % 3,
        }
    }

    fn say(&mut self, text: String) {
        self.log.push(text);
        if self.log.len() > 4 {
            self.log.remove(0);
        }
    }

    fn frame(&mut self, input: UiInput, s: &mut Grid) {
        let themes = [Theme::default(), Theme::amber(), Theme::plain()];
        self.ui.theme = themes[self.theme % 3].clone();
        let bg = self.ui.theme.bg;
        s.fill(s.rect(), Cell::new(' ', Rgba::WHITE, Rgba::new(bg.r / 2, bg.g / 2, bg.b / 2, 255)));
        let area = s.rect().inset(1);
        let col = (area.w / 2).max(30);
        let mut said = Vec::new();
        let mut f = self.ui.frame(input, s);
        // The pack.
        let pack = f.panel(Rect::new(area.x, area.y, col - 1, 12), "pack");
        let p = f.items(Rect::new(pack.x + 1, pack.y + 1, 16, 8), id("pack"), 4, &self.pack, &mut self.picked);
        if p.chosen
            && let Some(Some(s)) = self.pack.get_mut(self.picked)
        {
            s.count -= 1;
            said.push(format!("used the {}", s.name));
            if s.count == 0 {
                self.pack[self.picked] = None;
            }
        }
        f.hint(pt(pack.x + 20, pack.y + 1), "enter: use one");
        // Places.
        let places = f.panel(Rect::new(area.x, area.y + 12, col - 1, 9), "travel");
        let l = f.list(places.inset(1), id("places"), &self.places, &mut self.place);
        if l.chosen {
            said.push(format!("off to {}", self.places[self.place]));
        }
        // Settings.
        let set = f.panel(Rect::new(area.x + col, area.y, area.w - col, 12), "settings");
        let row = |i: i32| Rect::new(set.x + 1, set.y + 1 + i, set.w - 2, 1);
        f.slider(row(0), id("volume"), "volume", &mut self.volume, 0.0, 1.0, 0.1);
        // (Shown as a speed, not a percentage.)
        let times = |v: f32| format!("{v:.2}×");
        let how = aengine::ui::Slider::new(0.5, 2.0, 0.25).show(&times);
        f.slider_with(row(1), id("speed"), "text speed", &mut self.speed, &how);
        if f.checkbox(row(2), id("subs"), "subtitles", &mut self.subtitles) {
            said.push(format!("subtitles {}", if self.subtitles { "on" } else { "off" }));
        }
        f.label(pt(set.x + 3, set.y + 4), "name");
        if f.text_input(Rect::new(set.x + 9, set.y + 4, 20, 1), id("name"), &mut self.name).submitted {
            said.push(format!("hello, {}", self.name));
        }
        f.tooltip("type a name, enter to greet");
        let names = ["night blue", "amber", "plain ascii"];
        if f.button(row(6), id("theme"), &format!("theme: {}", names[self.theme % 3])) {
            self.theme += 1;
        }
        // What happened.
        let log = f.panel(Rect::new(area.x + col, area.y + 12, area.w - col, 9), "log");
        for (i, line) in self.log.iter().enumerate() {
            f.label(pt(log.x + 1, log.y + i as i32), line);
        }
        f.hint(pt(area.x, area.bottom()), "arrows / tab: move · enter / space: choose · mouse · esc: quit");
        f.end();
        for s in said {
            self.say(s);
        }
        // Kept as they change.
        let now = self.settings();
        if now != self.kept {
            if let Err(e) = self.store.save_settings("settings", &now) {
                self.say(format!("settings not kept: {e}"));
            }
            self.kept = now;
        }
    }
}

impl Game for Gallery {
    fn update(&mut self, ctx: &mut Ctx) {
        if ctx.pressed(Key::Escape) && !self.ui.wants_keyboard() {
            ctx.quit();
        }
    }

    fn draw(&mut self, ctx: &Ctx, s: &mut Grid) {
        self.frame(UiInput::from_ctx(ctx), s);
    }
}

// The heap shows in the profiler (F3).
aengine::profile::count_heap!();

fn main() -> std::io::Result<()> {
    let config =
        Config { title: "a.engine · ui gallery".into(), cols: 80, rows: 24, fit_window: true, ..Default::default() };
    aengine::run(config, Gallery::new(Store::new("ui_gallery", 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gallery_works_by_keys() {
        let mut g = Gallery::new(Store::nowhere(1));
        let mut s = Grid::new(80, 24);
        let key = |k| UiInput::from_events(&[Event::press(k)]);
        g.frame(UiInput::default(), &mut s);
        // Use a healing draught (the pack has the focus first).
        g.frame(key(Key::Enter), &mut s);
        assert_eq!(g.pack[0].as_ref().unwrap().count, 2);
        // Down a row to the herbs' row... (slot 4: the scroll), right to the oil.
        g.frame(key(Key::Down), &mut s);
        g.frame(key(Key::Right), &mut s);
        assert_eq!(g.picked, 5);
        g.frame(UiInput::default(), &mut s);
        assert!(s.to_text().contains("lantern oil"), "the tooltip names it");
        // Tab to the list of places, down twice, enter.
        g.frame(key(Key::Tab), &mut s);
        g.frame(key(Key::Down), &mut s);
        g.frame(key(Key::Down), &mut s);
        g.frame(key(Key::Enter), &mut s);
        assert!(g.log.last().unwrap().contains("the crypt stairs"));
        // The theme button: amber, double frames.
        g.ui.set_focus(id("theme"));
        g.frame(key(Key::Enter), &mut s);
        g.frame(UiInput::default(), &mut s);
        assert!(s.to_text().contains('╔'));
        if std::env::var_os("NG_PRINT").is_some() {
            eprintln!("{}", s.to_text());
        }
    }

    #[test]
    fn settings_are_kept_between_runs() {
        let dir = std::env::temp_dir().join(format!("ae_gallery_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Grid::new(80, 24);
        let mut g = Gallery::new(Store::at(&dir, 1));
        g.frame(UiInput::default(), &mut s);
        g.ui.set_focus(id("volume"));
        g.frame(UiInput::from_events(&[Event::press(Key::Right)]), &mut s);
        g.ui.set_focus(id("theme"));
        g.frame(UiInput::from_events(&[Event::press(Key::Enter)]), &mut s);
        let again = Gallery::new(Store::at(&dir, 1));
        assert!((again.volume - 0.6).abs() < 1e-4, "{}", again.volume);
        assert_eq!(again.theme, 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
