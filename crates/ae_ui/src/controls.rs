//! The controls screen every game can use: its actions and what's bound to
//! them, picked and rebound by pressing the new key or button.

use ae_app::Ctx;
use ae_app::actions::{Binding, InputMap};
use ae_core::{Key, Rect, pt};

use crate::{Typing, UiFrame, id};

/// What the controls screen did this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlsDid {
    /// Nothing.
    Nothing,
    /// A binding changed (keep the map: `InputMap::save`).
    Changed,
    /// Back to the defaults asked for (delete, or the button): the game
    /// puts its default map back.
    Reset,
    /// Closed (back, or the button).
    Closed,
}

/// The controls screen's words, to put in another language (English by
/// default).
#[derive(Clone, Debug, PartialEq)]
pub struct ControlsText {
    /// The panel's title.
    pub title: String,
    /// Shown while waiting for the input to bind.
    pub waiting: String,
    /// The reset button.
    pub defaults: String,
    /// The close button.
    pub done: String,
    /// The keys, at the foot.
    pub help: String,
    /// After a rebind was cancelled.
    pub not_changed: String,
    /// After a rebind.
    pub bound: String,
    /// After a rebind that took the input from another action.
    pub taken: String,
    /// After a reset.
    pub reset: String,
}

impl Default for ControlsText {
    fn default() -> Self {
        Self {
            title: "controls".into(),
            waiting: "press a key or button…".into(),
            defaults: "defaults".into(),
            done: "done".into(),
            help: "enter rebind · delete defaults · esc close".into(),
            not_changed: "not changed".into(),
            bound: "bound".into(),
            taken: "bound (taken from another action)".into(),
            reset: "back to the defaults".into(),
        }
    }
}

/// The controls screen's state: the action picked, whether it waits for
/// the input to bind.
#[derive(Clone, Debug)]
pub struct Controls<A> {
    context: String,
    acts: Vec<A>,
    /// The action picked (its row).
    pub selected: usize,
    /// Waiting for the input to bind to it.
    pub listening: bool,
    /// What happened last (shown at the foot).
    pub note: Option<String>,
    /// Its words.
    pub text: ControlsText,
    /// The actions' names as shown, in the order given (empty: the
    /// input map's names, `_` as spaces).
    pub names: Vec<String>,
    /// How a binding is written (None: `key:space`, as saved).
    pub show: Option<fn(&Binding) -> String>,
}

impl<A: Copy + PartialEq> Controls<A> {
    /// Lists `acts` of `context` (the game's rebindable actions).
    pub fn new(context: &str, acts: &[A]) -> Self {
        Self {
            context: context.to_string(),
            acts: acts.to_vec(),
            selected: 0,
            listening: false,
            note: None,
            text: ControlsText::default(),
            names: Vec::new(),
            show: None,
        }
    }

    /// In other words ([`ControlsText`]).
    pub fn with_text(mut self, text: ControlsText) -> Self {
        self.text = text;
        self
    }

    /// The actions' names as shown (in the order of the actions given).
    pub fn with_names(mut self, names: Vec<String>) -> Self {
        self.names = names;
        self
    }

    /// A frame of the screen in `area`. While it waits, the first input of
    /// the frame (`ctx`) is bound to the picked action in place of its
    /// binding of the same kind (keyboard and mouse, or gamepad), so each
    /// action keeps one of each; escape cancels.
    pub fn show(&mut self, f: &mut UiFrame, area: Rect, ctx: &Ctx, map: &mut InputMap<A>) -> ControlsDid {
        let mut did = ControlsDid::Nothing;
        if self.listening {
            // (The input is for the binding, not the widgets.)
            f.swallow();
            if let Some(b) = map.capture(ctx) {
                let a = self.acts[self.selected];
                if b == Binding::Key(Key::Escape) {
                    self.note = Some(self.text.not_changed.clone());
                } else {
                    let pad = |b: &Binding| matches!(b, Binding::Pad(_) | Binding::Axis(..));
                    let old = map.bindings(&self.context, a).into_iter().find(|o| pad(o) == pad(&b));
                    let taken = map.rebind(&self.context, a, old, b);
                    self.note = Some(if taken.is_empty() { self.text.bound.clone() } else { self.text.taken.clone() });
                    did = ControlsDid::Changed;
                }
                self.listening = false;
            }
        }
        let names: Vec<String> = (0..self.acts.len())
            .map(|i| self.names.get(i).cloned().unwrap_or_else(|| map.name(self.acts[i]).replace('_', " ")))
            .collect();
        // (The names' column fits the longest.)
        let name_w = names.iter().map(|n| n.chars().count()).max().unwrap_or(0).max(16) + 2;
        let w = (name_w as i32 + 46).min(area.w);
        let h = (self.acts.len() as i32 + 6).min(area.h);
        let r = crate::centered(area, w, h);
        let inner = f.panel(r, &self.text.title);
        let rows: Vec<String> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let a = self.acts[i];
                let bound = if i == self.selected && self.listening {
                    self.text.waiting.clone()
                } else {
                    let show = self.show.unwrap_or(|b: &Binding| b.to_string());
                    map.bindings(&self.context, a).iter().map(show).collect::<Vec<_>>().join("  ")
                };
                format!("{name:<name_w$}{bound}")
            })
            .collect();
        let list = Rect::new(inner.x, inner.y + 1, inner.w, inner.h - 4);
        let was = self.listening;
        if f.list(list, id("controls.list"), &rows, &mut self.selected).chosen && !was {
            self.listening = true;
            self.note = None;
        }
        if f.input().typed.contains(&Typing::Delete) && !self.listening {
            self.note = Some(self.text.reset.clone());
            did = ControlsDid::Reset;
        }
        let by = inner.bottom();
        let dw = self.text.defaults.chars().count() as i32 + 4;
        if f.button(Rect::new(inner.x, by, dw, 1), id("controls.defaults"), &self.text.defaults) {
            self.note = Some(self.text.reset.clone());
            did = ControlsDid::Reset;
        }
        let done_w = self.text.done.chars().count() as i32 + 4;
        if f.button(Rect::new(inner.x + dw + 2, by, done_w, 1), id("controls.done"), &self.text.done) || f.back() {
            did = ControlsDid::Closed;
        }
        let help = self.note.as_deref().unwrap_or(&self.text.help);
        f.hint(pt(inner.x + 2, by - 1), &help.chars().take((inner.w - 2).max(0) as usize).collect::<String>());
        did
    }
}
