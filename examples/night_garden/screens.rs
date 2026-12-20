//! The screens over the garden (M9): the title, the pause menu, settings,
//! the journal and the controls, drawn with `ae_ui` into a layer over the
//! scene; the story's state (Wren's script, the quests, the journal) in
//! the language chosen; settings and saves kept with `ae_game`.

use aengine::audio::Bus;
use aengine::game::{Stack, Store};
use aengine::prelude::*;
use aengine::raster::glam::Vec3;
use aengine::story::{Command, Conversation, Journal, Quests, Script, Value, Vars, With};
use aengine::ui::{ControlsDid, ControlsText, SpeechDid, Theme, Ui, UiFrame, UiInput, centered, id};
use aengine::world::Transform;
use serde::{Deserialize, Serialize};

use crate::{Act, Deed, Garden, Quest, controls, sound};

/// A screen over the play (or the play itself, at the foot of the stack).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Play,
    Title,
    Pause,
    Settings,
    Journal,
    Controls,
}

/// Wren's script, the quests and the languages, as written.
pub const WREN: &str = include_str!("story/wren.story");
pub const QUESTS: &str = include_str!("story/quests.txt");
pub const LANGS: [(&str, &str, &str); 2] =
    [("en", "English", include_str!("story/lang/en.txt")), ("fr", "Français", include_str!("story/lang/fr.txt"))];

/// What the garden keeps between runs besides the volumes and controls.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: String,
    pub talk: String,
}

/// A save: the story so far and where the figure stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub quest: Quest,
    pub journal: Journal,
    pub vars: Vars,
    pub hp: i32,
    pub at: [f32; 3],
    pub lit: [f32; 4],
}

/// The garden's functions in Wren's script: `hp()`, `max_hp()`.
fn script_fn(name: &str, hp: i32) -> Option<Value> {
    match name {
        "hp" => Some(Value::from(hp)),
        "max_hp" => Some(Value::from(crate::HERO_HP)),
        _ => None,
    }
}

/// The save slot (one: the garden is short).
pub const SLOT: &str = "garden";
/// The version saves are written at.
pub const SAVE_VERSION: u32 = 1;

/// The story's state and the screens' (fields of the garden).
pub struct Story {
    /// The script as written, and in the language spoken.
    pub written: Script,
    pub script: Script,
    pub vars: Vars,
    pub written_quests: Quests,
    pub quests: Quests,
    pub journal: Journal,
    pub strings: aengine::game::Strings,
    pub store: Store,
    pub screens: Stack<Screen>,
    pub ui: Ui,
    /// The screens' layer, drawn over the scene.
    pub overlay: Grid,
    pub controls: aengine::ui::Controls<Act>,
    /// The journal's picked quest.
    pub page: usize,
    /// A line on a screen (saved, couldn't load) and when.
    pub note: Option<(String, f32)>,
    /// The screen open last frame (keys of a frame a screen closed on are
    /// the screen's, not the game's).
    pub was_open: bool,
}

impl Story {
    pub fn new() -> Self {
        let written = Script::parse(WREN).expect("wren.story");
        let written_quests = Quests::parse(QUESTS).expect("quests.txt");
        let mut strings = aengine::game::Strings::new();
        for (code, name, table) in LANGS {
            strings.add(code, name, table).expect("language table");
        }
        let store = if cfg!(test) { Store::nowhere(SAVE_VERSION) } else { Store::new("night_garden", SAVE_VERSION) };
        let mut s = Self {
            script: written.clone(),
            written,
            vars: Vars::default(),
            quests: written_quests.clone(),
            written_quests,
            journal: Journal::default(),
            strings,
            store,
            screens: Stack::new(Screen::Play),
            ui: Ui::default(),
            overlay: Grid::transparent(1, 1),
            controls: aengine::ui::Controls::new("play", &crate::PLAY_ACTS),
            page: 0,
            note: None,
            was_open: false,
        };
        s.relang();
        s
    }

    /// The text for `key` in the language spoken.
    pub fn tr<'a>(&'a self, key: &'a str) -> &'a str {
        self.strings.get(key)
    }

    /// The script and quests in the language spoken.
    pub fn relang(&mut self) {
        let st = &self.strings;
        self.script = self.written.translate(|id| match id.strip_prefix("who:") {
            Some(w) => st.find(&format!("who.{w}")).map(str::to_string),
            None => st.find(&format!("line.{id}")).map(str::to_string),
        });
        let mut q = self.written_quests.clone();
        for quest in &mut q.0 {
            if let Some(t) = st.find(&format!("quest.{}.title", quest.id)) {
                quest.title = t.to_string();
            }
            for stage in &mut quest.stages {
                if let Some(t) = st.find(&format!("quest.{}.{}", quest.id, stage.id)) {
                    stage.text = t.to_string();
                }
            }
        }
        self.quests = q;
    }

    pub fn open(&self) -> bool {
        !self.screens.is(&Screen::Play)
    }

    /// The world stands still (a menu over the play; under the title it
    /// goes on, the fire burning, the fox about).
    pub fn frozen(&self) -> bool {
        self.open() && !self.screens.has(&Screen::Title)
    }
}

/// The talk box's look: warm, like the fire.
pub fn talk_theme() -> Theme {
    Theme {
        bg: Rgba::new(8, 9, 16, 235),
        border: rgb(120, 100, 70),
        title: rgb(245, 205, 130),
        fg: rgb(225, 222, 210),
        value: rgb(255, 235, 170),
        dim: rgb(150, 155, 170),
        marker: '›',
        ..Theme::default()
    }
}

impl Quest {
    /// As the script names it (`$quest`).
    pub fn id(self) -> &'static str {
        match self {
            Quest::Unasked => "unasked",
            Quest::Hunting => "hunting",
            Quest::Slain => "slain",
            Quest::Done => "done",
        }
    }
}

impl Garden {
    pub fn tr<'a>(&'a self, key: &'a str) -> &'a str {
        self.story.tr(key)
    }

    /// Say a line from the language table.
    pub fn say_tr(&mut self, key: &str) {
        let text = self.tr(key).to_string();
        self.say(&text);
    }

    /// Talk to Wren, if she's near: her script from the top.
    pub fn talk_to_wren(&mut self) {
        let wren = self.sim.world.get::<Transform>(self.keeper.entity).unwrap().translation;
        if self.talk.is_none() && self.hero.up() && self.figure.pos.distance(wren) < crate::TALK_RANGE {
            self.story.vars.set("quest", self.quest.id());
            let hp = self.hero.hp;
            let mut host = With(&mut self.story.vars, |name: &str, _: &[Value]| script_fn(name, hp));
            let Some((c, cmds)) = Conversation::start(&self.story.script, "Wren", &mut host) else { return };
            self.speech.hints = (self.tr("talk.close").to_string(), self.tr("talk.pick").to_string());
            self.speech.say(c.serial, &c.who, &c.text, &c.choices);
            self.talk = Some(c);
            self.talk_ui.reset_focus();
            self.cues.push(sound::Cue::Blip);
            self.input.set_active("talk", true);
            self.commands(cmds);
        }
    }

    /// A frame of talking: the box spells the line out and takes the
    /// keys (the talk's bindings too: t, e, space go on), the
    /// conversation goes on as it says.
    pub fn talking(&mut self, ctx: &Ctx) {
        let letters = self.speech.update(ctx.dt());
        let who = if self.speech.who.starts_with("Wren") { "Wren" } else { "other" };
        self.cues.extend(letters.chars().map(|c| sound::Cue::Letter { c, who }));
        let mut input = UiInput::from_ctx(ctx);
        input.activate |= self.input.pressed(ctx, Act::MenuPick);
        input.up |= self.input.pressed(ctx, Act::MenuUp);
        input.down |= self.input.pressed(ctx, Act::MenuDown);
        input.back |= self.input.pressed(ctx, Act::MenuBack);
        let size = ctx.size();
        if self.talk_layer.width() != size.x || self.talk_layer.height() != size.y {
            self.talk_layer = Grid::transparent(size.x, size.y);
        }
        self.talk_layer.clear(Cell::TRANSPARENT);
        let pick = self.speech.picked();
        let did = {
            let mut f = self.talk_ui.frame(input, &mut self.talk_layer);
            let area = f.grid().rect();
            let did = f.speech(area, id("talk"), &mut self.speech);
            f.end();
            did
        };
        if did != SpeechDid::Nothing || pick != self.speech.picked() {
            self.cues.push(sound::Cue::Blip);
        }
        let hp = self.hero.hp;
        let Some(c) = self.talk.as_mut() else { return };
        let mut host = With(&mut self.story.vars, |name: &str, _: &[Value]| script_fn(name, hp));
        let cmds = match did {
            SpeechDid::Next => c.next(None, &mut host),
            SpeechDid::Chose(i) => c.next(Some(i), &mut host),
            SpeechDid::Closed => {
                c.over = true;
                Vec::new()
            }
            SpeechDid::Nothing => Vec::new(),
        };
        self.speech.say(c.serial, &c.who, &c.text, &c.choices);
        let over = c.over;
        self.commands(cmds);
        if over {
            self.talk = None;
            self.input.set_active("talk", false);
        }
    }

    /// What the script's commands do: `<<deed hunt>>`, `<<quest wolf asked>>`.
    pub fn commands(&mut self, cmds: Vec<Command>) {
        for (name, args) in cmds {
            let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
            match name.as_str() {
                "deed" => match arg(0) {
                    "hunt" => self.deed(Deed::Hunt),
                    "thanks" => self.deed(Deed::Thanks),
                    other => eprintln!("night garden: wren.story: no deed `{other}`"),
                },
                "quest" => self.reach(arg(0), arg(1)),
                "heal" => {
                    self.hero.hp = crate::HERO_HP;
                    self.say_tr("note.mended");
                }
                other => eprintln!("night garden: wren.story: no command `{other}`"),
            }
        }
    }

    /// A quest reaches a stage: the journal says so.
    pub fn reach(&mut self, quest: &str, stage: &str) {
        if self.story.journal.reach(quest, stage)
            && let Some(q) = self.story.quests.get(quest)
        {
            let line = self.story.strings.fmt("journal.new", &[("quest", &q.title)]);
            self.sound_note = Some((line, self.t));
        }
    }

    /// The screens, a frame: what's on top takes the input (the menu
    /// context blocks the play's) and draws into the overlay.
    pub fn screens(&mut self, ctx: &mut Ctx) {
        let open_before = self.story.open();
        self.story.was_open = open_before;
        if !open_before {
            if self.talk.is_none() {
                if self.input.pressed(ctx, Act::Menu) {
                    self.open_screen(Screen::Pause);
                } else if self.input.pressed(ctx, Act::Journal) {
                    self.open_screen(Screen::Journal);
                } else if self.input.pressed(ctx, Act::Controls) {
                    self.open_screen(Screen::Controls);
                }
            }
            if !self.story.open() {
                return;
            }
        }
        let size = ctx.size();
        if self.story.overlay.width() != size.x || self.story.overlay.height() != size.y {
            self.story.overlay = Grid::transparent(size.x, size.y);
        }
        self.story.overlay.clear(Cell::TRANSPARENT);
        let mut input = UiInput::from_ctx(ctx);
        if !open_before {
            // (The key that opened it isn't for the screen.)
            input = UiInput { mouse: input.mouse, ..UiInput::default() };
        }
        let mut overlay = std::mem::replace(&mut self.story.overlay, Grid::transparent(1, 1));
        let mut ui = std::mem::take(&mut self.story.ui);
        {
            let mut f = ui.frame(input, &mut overlay);
            let area = f.grid().rect();
            match *self.story.screens.top() {
                Screen::Play => {}
                Screen::Title => self.title(&mut f, area, ctx),
                Screen::Pause => self.pause(&mut f, area, ctx),
                Screen::Settings => self.settings(&mut f, area),
                Screen::Journal => self.journal(&mut f, area),
                Screen::Controls => {
                    let did = self.story.controls.show(&mut f, area, ctx, &mut self.input);
                    match did {
                        ControlsDid::Changed => self.save_controls(),
                        ControlsDid::Reset => {
                            self.input = controls();
                            self.input.set_active("menu", true);
                            self.save_controls();
                        }
                        ControlsDid::Closed => self.close_screen(),
                        ControlsDid::Nothing => {}
                    }
                }
            }
            if let Some((text, at)) = &self.story.note
                && self.t - at < 2.5
            {
                let w = text.chars().count() as i32 + 4;
                let p = pt((area.w - w) / 2, area.bottom() - 2);
                let bg = f.theme().focus_bg;
                f.grid().print(p, &format!("  {text}  "), Rgba::WHITE, bg);
            }
            f.end();
        }
        self.story.ui = ui;
        self.story.overlay = overlay;
        self.input.set_active("menu", self.story.open());
    }

    pub fn open_screen(&mut self, s: Screen) {
        self.story.screens.push(s);
        self.story.ui.reset_focus();
        if s == Screen::Controls {
            self.story.controls = self.controls_screen();
        }
        self.input.set_active("menu", true);
    }

    /// The controls screen in the language spoken: its words
    /// (`controls.*`) and the actions' names (`act.<name>`).
    pub fn controls_screen(&self) -> aengine::ui::Controls<Act> {
        let st = &self.story.strings;
        let t = |k: &str, d: String| st.find(&format!("controls.{k}")).map_or(d, str::to_string);
        let d = ControlsText::default();
        let text = ControlsText {
            title: t("title", d.title),
            waiting: t("waiting", d.waiting),
            defaults: t("defaults", d.defaults),
            done: t("done", d.done),
            help: t("help", d.help),
            not_changed: t("not_changed", d.not_changed),
            bound: t("bound", d.bound),
            taken: t("taken", d.taken),
            reset: t("reset", d.reset),
        };
        let names = crate::PLAY_ACTS
            .iter()
            .map(|&a| {
                let name = self.input.name(a);
                st.find(&format!("act.{name}")).map_or_else(|| name.replace('_', " "), str::to_string)
            })
            .collect();
        aengine::ui::Controls::new("play", &crate::PLAY_ACTS).with_text(text).with_names(names)
    }

    pub fn close_screen(&mut self) {
        self.story.screens.pop();
        self.story.ui.reset_focus();
        self.input.set_active("menu", self.story.open());
    }

    fn note(&mut self, text: String) {
        self.story.note = Some((text, self.t));
    }

    /// Menu buttons down the middle of `area` under a title; returns the
    /// one pressed.
    fn menu(
        f: &mut UiFrame,
        area: Rect,
        title: &str,
        sub: &str,
        items: &[(&'static str, String)],
    ) -> Option<&'static str> {
        let w = items.iter().map(|(_, t)| t.chars().count()).max().unwrap_or(10).max(sub.chars().count()) as i32 + 8;
        let h = items.len() as i32 + if sub.is_empty() { 4 } else { 6 };
        let r = centered(area, w.max(26), h);
        let inner = f.panel(r, title);
        let mut y = inner.y + 1;
        if !sub.is_empty() {
            let x = inner.x + (inner.w - sub.chars().count() as i32) / 2;
            f.hint(pt(x, inner.y + 1), sub);
            y += 2;
        }
        let mut out = None;
        for (i, (key, text)) in items.iter().enumerate() {
            if f.button(Rect::new(inner.x + 1, y + i as i32, inner.w - 2, 1), id(key), text) {
                out = Some(*key);
            }
        }
        out
    }

    fn title(&mut self, f: &mut UiFrame, area: Rect, ctx: &mut Ctx) {
        let saved = self.story.store.info(SLOT).is_some();
        let mut items = Vec::new();
        if saved {
            items.push(("title.continue", self.tr("title.continue").to_string()));
        }
        for k in ["title.new", "menu.settings", "menu.controls", "menu.quit"] {
            items.push((k, self.tr(k).to_string()));
        }
        // Under the wordmark (`title::draw`): the line, then the words, no
        // box; the button gives focus and clicks, the look is the title's.
        let lay = crate::title::Layout::new(area.w, area.h, self.clock);
        let sub = self.tr("title.sub").to_string();
        let g = f.grid();
        let x = (area.w - sub.chars().count() as i32) / 2;
        g.print(pt(x, lay.below() + 2), &sub, rgb(126, 118, 104), Rgba::TRANSPARENT);
        let mut picked = None;
        for (i, (key, text)) in items.iter().enumerate() {
            let y = lay.below() + 5 + 2 * i as i32;
            let len = text.chars().count() as i32;
            let r = Rect::new((area.w - len) / 2 - 4, y, len + 8, 1);
            if f.button(r, id(key), text) {
                picked = Some(*key);
            }
            let focused = f.is_focused(id(key));
            crate::title::menu_row(f.grid(), y, text, focused, self.clock);
        }
        match picked {
            Some("title.continue") => {
                if self.load() {
                    self.story.screens.reset(Screen::Play);
                }
            }
            Some("title.new") => self.story.screens.reset(Screen::Play),
            Some("menu.settings") => self.open_screen(Screen::Settings),
            Some("menu.controls") => self.open_screen(Screen::Controls),
            Some("menu.quit") => ctx.quit(),
            _ => {}
        }
        let _ = f.back();
    }

    fn pause(&mut self, f: &mut UiFrame, area: Rect, ctx: &mut Ctx) {
        let saved = self.story.store.info(SLOT).is_some();
        let mut items = Vec::new();
        for k in ["menu.resume", "menu.journal", "menu.settings", "menu.controls", "menu.save"] {
            items.push((k, self.tr(k).to_string()));
        }
        if saved {
            items.push(("menu.load", self.tr("menu.load").to_string()));
        }
        items.push(("menu.title", self.tr("menu.title").to_string()));
        items.push(("menu.quit", self.tr("menu.quit").to_string()));
        let title = self.tr("menu.paused").to_string();
        let picked = Self::menu(f, area, &title, "", &items);
        if f.back() || picked == Some("menu.resume") {
            self.close_screen();
            return;
        }
        match picked {
            Some("menu.journal") => self.open_screen(Screen::Journal),
            Some("menu.settings") => self.open_screen(Screen::Settings),
            Some("menu.controls") => self.open_screen(Screen::Controls),
            Some("menu.save") => {
                let text = match self.save() {
                    Ok(()) => self.tr("menu.saved").to_string(),
                    Err(e) => self.story.strings.fmt("menu.save_failed", &[("why", &e)]),
                };
                self.note(text);
            }
            Some("menu.load") => {
                if self.load() {
                    self.story.screens.reset(Screen::Play);
                    self.say_tr("menu.loaded");
                }
            }
            Some("menu.title") => {
                self.story.screens.reset(Screen::Play);
                self.story.screens.push(Screen::Title);
                self.story.ui.reset_focus();
            }
            Some("menu.quit") => ctx.quit(),
            _ => {}
        }
    }

    fn settings(&mut self, f: &mut UiFrame, area: Rect) {
        let title = self.tr("settings.title").to_string();
        let r = centered(area, 60, 18);
        let inner = f.panel(r, &title);
        let row = |i: i32| Rect::new(inner.x + 1, inner.y + 1 + i, inner.w - 2, 1);
        let mut y = 0;
        if let Some(snd) = self.sounds.as_mut() {
            let mut v = snd.audio.volumes();
            let was = v;
            let buses = [
                ("settings.master", None),
                ("settings.music", Some(Bus::Music)),
                ("settings.effects", Some(Bus::Effects)),
                ("settings.ambience", Some(Bus::Ambience)),
                ("settings.voice", Some(Bus::Voice)),
            ];
            for (key, bus) in buses {
                let value = match bus {
                    None => &mut v.master,
                    Some(b) => v.of_mut(b),
                };
                f.slider(row(y), id(key), self.story.tr(key), value, 0.0, 1.0, 0.05);
                y += 1;
            }
            if v != was {
                v.muted = false;
                snd.set_volumes(v);
            }
        } else {
            f.hint(pt(inner.x + 2, inner.y + 1), self.story.tr("settings.silent"));
            y += 5;
        }
        y += 1;
        // Talk sound and language: enter (or left / right) steps them round.
        let talk_now = self.sounds.as_ref().map(|s| s.talk);
        if let Some(t) = talk_now {
            let name = self.story.tr(&format!("settings.talk.{}", t.name())).to_string();
            let label = format!("{:<22}‹ {name} ›", self.story.tr("settings.talk"));
            if f.button(row(y), id("settings.talk"), &label) {
                let next = t.next();
                if let Some(s) = self.sounds.as_mut() {
                    s.talk = next;
                }
                self.keep_settings();
            }
            y += 1;
        }
        let lang = self.story.strings.languages().find(|(c, _)| *c == self.story.strings.code()).map_or("", |l| l.1);
        let label = format!("{:<22}‹ {lang} ›", self.story.tr("settings.lang"));
        if f.button(row(y), id("settings.lang"), &label) {
            self.story.strings.cycle();
            self.story.relang();
            self.keep_settings();
        }
        y += 2;
        let mut flags = [self.grass_on, self.bloom, self.fog];
        for (i, key) in ["settings.grass", "settings.bloom", "settings.fog"].into_iter().enumerate() {
            f.checkbox(row(y), id(key), self.story.tr(key), &mut flags[i]);
            y += 1;
        }
        [self.grass_on, self.bloom, self.fog] = flags;
        let done = self.tr("menu.done").to_string();
        if f.button(Rect::new(inner.x + 1, inner.bottom(), 12, 1), id("settings.done"), &done) || f.back() {
            self.close_screen();
        }
    }

    fn journal(&mut self, f: &mut UiFrame, area: Rect) {
        let title = self.tr("journal.title").to_string();
        let r = centered(area, 84, 20);
        let inner = f.panel(r, &title);
        let entries = self.story.journal.entries(&self.story.quests);
        if entries.is_empty() {
            f.hint(pt(inner.x + 2, inner.y + 1), self.story.tr("journal.empty"));
        } else {
            let done = self.story.tr("journal.done");
            let names: Vec<String> = entries
                .iter()
                .map(|e| if e.done { format!("{} ({done})", e.title) } else { e.title.clone() })
                .collect();
            let list = Rect::new(inner.x + 1, inner.y + 1, 28, inner.h - 3);
            f.list(list, id("journal.list"), &names, &mut self.story.page);
            let e = &entries[self.story.page.min(entries.len() - 1)];
            let text = Rect::new(inner.x + 31, inner.y + 1, inner.w - 32, inner.h - 3);
            f.label(pt(text.x, text.y), &format!("[#fc8]{}[/]", e.title));
            // (The quest's own fields: who gave it, where to go now.)
            let quest = self.story.quests.get(&e.quest);
            let mut about = Vec::new();
            if let Some(g) = quest.and_then(|q| q.get("giver")) {
                about.push(self.story.strings.fmt("journal.from", &[("who", &g)]));
            }
            if let Some(w) = quest.and_then(|q| q.stage(&e.stage)).and_then(|s| s.get("where")) {
                let w = self.story.strings.find(&format!("place.{w}")).unwrap_or(w);
                about.push(self.story.strings.fmt("journal.where", &[("place", &w)]));
            }
            if !about.is_empty() {
                f.hint(pt(text.x, text.y + 1), &about.join(" · "));
            }
            let used = f.text(Rect::new(text.x, text.y + 3, text.w, text.h - 3), &e.now);
            let mut y = text.y + 4 + used;
            for before in e.before.iter().rev() {
                if y >= text.bottom() {
                    break;
                }
                let r = Rect::new(text.x, y, text.w, text.bottom() - y);
                let fg = rgb(110, 115, 130);
                y += f.grid().print_wrapped(r, before, fg, Rgba::TRANSPARENT) + 1;
            }
        }
        let done = self.tr("menu.done").to_string();
        if f.button(Rect::new(inner.x + 1, inner.bottom(), 12, 1), id("journal.done"), &done) || f.back() {
            self.close_screen();
        }
    }

    /// Keeps the language and talk sound.
    pub fn keep_settings(&self) {
        let s = Settings {
            lang: self.story.strings.code().to_string(),
            talk: self.sounds.as_ref().map_or(String::new(), |s| s.talk.name().to_string()),
        };
        match self.story.store.save_settings("settings", &s) {
            Ok(()) | Err(aengine::game::StoreError::Nowhere) => {}
            Err(e) => eprintln!("night garden: settings: {e}"),
        }
    }

    /// The language and talk sound kept from an earlier run.
    pub fn load_settings(&mut self) {
        let s: Settings = self.story.store.load_settings("settings");
        if self.story.strings.set(&s.lang) {
            self.story.relang();
        }
        if let Some(snd) = self.sounds.as_mut() {
            for _ in 0..3 {
                if snd.talk.name() == s.talk || s.talk.is_empty() {
                    break;
                }
                snd.talk = snd.talk.next();
            }
        }
    }

    pub fn saved(&self) -> Saved {
        let at = self.figure.pos;
        Saved {
            quest: self.quest,
            journal: self.story.journal.clone(),
            vars: self.story.vars.clone(),
            hp: self.hero.hp,
            at: [at.x, at.y, at.z],
            lit: self.lit,
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let summary = self.tr(&format!("quest.{}", self.quest.id())).to_string();
        self.story.store.save(SLOT, &summary, &self.saved()).map_err(|e| e.to_string())
    }

    /// Loads the save; says why not, if it can't.
    pub fn load(&mut self) -> bool {
        match self.story.store.load::<Saved>(SLOT) {
            Ok(s) => {
                self.restore(s);
                true
            }
            Err(e) => {
                let text = self.story.strings.fmt("menu.load_failed", &[("why", &e)]);
                self.note(text);
                false
            }
        }
    }

    /// Puts the garden as `s` has it: the quest (the wolf out while it's
    /// hunted), the journal, the figure.
    pub fn restore(&mut self, s: Saved) {
        self.quest = s.quest;
        self.story.journal = s.journal;
        self.story.vars = s.vars;
        self.hero = crate::Hero::new();
        self.hero.hp = s.hp.clamp(1, crate::HERO_HP);
        self.lit = s.lit;
        let at = Vec3::from(s.at);
        self.teleport(at);
        self.talk = None;
        self.input.set_active("talk", false);
        let wolf_out = self.quest == Quest::Hunting;
        match (&self.wolf, wolf_out) {
            (None, true) => {
                let den = self.land.ground(crate::WOLF_DEN.x, crate::WOLF_DEN.y);
                let e = crate::spawn_wolf(&mut self.sim, den);
                self.wolf = Some(crate::wolf::Wolf::new(e, &self.wolf_model, den));
            }
            (Some(w), false) => {
                self.sim.world.despawn(w.entity);
                self.wolf = None;
            }
            (Some(w), true) => {
                let (e, den) = (w.entity, w.den);
                self.sim.world.get_mut::<Transform>(e).unwrap().translation = den;
                self.wolf = Some(crate::wolf::Wolf::new(e, &self.wolf_model, den));
            }
            (None, false) => {}
        }
    }
}
