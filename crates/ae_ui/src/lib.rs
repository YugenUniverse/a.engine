//! a.engine UI: widgets drawn in cells, for menus, inventories, settings
//! and tools alike, in a GPU window or a terminal.
//!
//! Immediate mode: each frame, open a [`UiFrame`] over the grid with the
//! frame's input ([`UiInput::from_ctx`]) and call widgets. Each draws itself
//! and says what happened to it (a button pressed, a slider moved). Focus
//! moves with the arrow keys, tab, a gamepad's d-pad, stick and bumpers, or
//! the mouse; the focused widget takes the keys it needs first (a list its
//! up and down, a slider left and right, a text field the letters) and
//! what it leaves moves the focus. Widgets are known by an [`Id`] (`id("name")`)
//! that stays the same from frame to frame.
//!
//! ```
//! use ae_core::{Grid, Rect, pt};
//! use ae_ui::{Ui, UiInput, id};
//!
//! let mut ui = Ui::default();
//! let mut g = Grid::new(40, 12);
//! let mut volume = 0.5;
//! let mut f = ui.frame(UiInput::default(), &mut g);
//! let inner = f.panel(Rect::new(0, 0, 40, 12), "settings");
//! f.slider(Rect::new(inner.x, inner.y, inner.w, 1), id("volume"), "volume", &mut volume, 0.0, 1.0, 0.1);
//! if f.button(Rect::new(inner.x, inner.y + 2, 10, 1), id("done"), "done") { /* close */ }
//! f.end();
//! assert!(g.to_text().contains("settings"));
//! ```

#![warn(missing_docs)]

use std::collections::HashMap;

mod controls;
pub use controls::{Controls, ControlsDid, ControlsText};
mod speech;
pub use speech::{Speech, SpeechDid};

use ae_app::Ctx;
use ae_core::boxdraw::BoxStyle;
use ae_core::{
    Cell, Event, Grid, Key, KeyState, MouseButton, MouseKind, PadAxis, PadButton, PadEvent, Point, Rect, Rgba, pt, rgb,
};

/// A widget's name, the same every frame.
pub type Id = u64;

/// A widget's [`Id`] from a name (FNV-1a).
pub fn id(name: &str) -> Id {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// The same name told apart by a number (rows of a list built in a loop).
pub fn id_n(name: &str, n: usize) -> Id {
    id(name) ^ (n as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

// ----- input --------------------------------------------------------------------

/// What the UI hears this frame: directions, confirm and back, the mouse,
/// typed text. Built from a frame's events ([`UiInput::from_ctx`]) or by
/// hand (tests, scripted input).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiInput {
    /// Up: arrow, d-pad, stick.
    pub up: bool,
    /// Down.
    pub down: bool,
    /// Left.
    pub left: bool,
    /// Right.
    pub right: bool,
    /// Tab, a right bumper: the next widget.
    pub next: bool,
    /// Shift-tab, a left bumper: the one before.
    pub prev: bool,
    /// Enter, space, a pad's south button.
    pub activate: bool,
    /// Enter alone (a text field submits on it; space is a letter there).
    pub enter: bool,
    /// Escape, a pad's east button.
    pub back: bool,
    /// The mouse's cell, if it is over the grid.
    pub mouse: Option<Point>,
    /// The left button went down this frame.
    pub click: bool,
    /// Wheel steps this frame (up is negative).
    pub scroll: i32,
    /// Typing, in the order it came (a text field reads it).
    pub typed: Vec<Typing>,
}

/// A key a text field cares about, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typing {
    /// A letter.
    Char(char),
    /// Erase before the cursor.
    Backspace,
    /// Erase after the cursor.
    Delete,
    /// Cursor left.
    Left,
    /// Cursor right.
    Right,
    /// Cursor to the start.
    Home,
    /// Cursor to the end.
    End,
}

impl UiInput {
    /// From a frame's events (keys, mouse, pad buttons).
    pub fn from_events(events: &[Event]) -> Self {
        let mut i = UiInput::default();
        for e in events {
            match e {
                Event::Key(k) if k.state != KeyState::Released => match k.key {
                    Key::Up => i.up = true,
                    Key::Down => i.down = true,
                    Key::Left => {
                        i.left = true;
                        i.typed.push(Typing::Left);
                    }
                    Key::Right => {
                        i.right = true;
                        i.typed.push(Typing::Right);
                    }
                    Key::Tab => i.next = true,
                    Key::BackTab => i.prev = true,
                    Key::Enter => {
                        i.activate = true;
                        i.enter = true;
                    }
                    Key::Escape => i.back = true,
                    Key::Backspace => i.typed.push(Typing::Backspace),
                    Key::Delete => i.typed.push(Typing::Delete),
                    Key::Home => i.typed.push(Typing::Home),
                    Key::End => i.typed.push(Typing::End),
                    Key::Char(c) => {
                        if c == ' ' {
                            i.activate = true;
                        }
                        i.typed.push(Typing::Char(c));
                    }
                    _ => {}
                },
                Event::Mouse(m) => {
                    i.mouse = Some(m.pos);
                    match m.kind {
                        MouseKind::Down(MouseButton::Left) => i.click = true,
                        MouseKind::ScrollUp => i.scroll -= 1,
                        MouseKind::ScrollDown => i.scroll += 1,
                        _ => {}
                    }
                }
                Event::Pad(PadEvent::Down(b)) => match b {
                    PadButton::DPadUp => i.up = true,
                    PadButton::DPadDown => i.down = true,
                    PadButton::DPadLeft => i.left = true,
                    PadButton::DPadRight => i.right = true,
                    PadButton::South => i.activate = true,
                    PadButton::East => i.back = true,
                    PadButton::RightBumper => i.next = true,
                    PadButton::LeftBumper => i.prev = true,
                    _ => {}
                },
                _ => {}
            }
        }
        i
    }

    /// From the frame: its events, where the mouse is, and the left stick
    /// pushed past half way this frame (a step, like a d-pad press).
    pub fn from_ctx(ctx: &Ctx) -> Self {
        let mut i = Self::from_events(ctx.events());
        i.mouse = i.mouse.or(ctx.mouse());
        let crossed = |a: PadAxis, sign: f32| ctx.pad_axis(a) * sign > 0.5 && ctx.pad_axis_before(a) * sign <= 0.5;
        i.up |= crossed(PadAxis::LeftY, 1.0);
        i.down |= crossed(PadAxis::LeftY, -1.0);
        i.left |= crossed(PadAxis::LeftX, -1.0);
        i.right |= crossed(PadAxis::LeftX, 1.0);
        i
    }
}

// ----- looks --------------------------------------------------------------------

/// Colors and frames: one for a game, another for its tools.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Panel background.
    pub bg: Rgba,
    /// Text.
    pub fg: Rgba,
    /// Hints, placeholders, what can't be used.
    pub dim: Rgba,
    /// Panel frames.
    pub border: Rgba,
    /// The frames' lines.
    pub style: BoxStyle,
    /// Panel titles.
    pub title: Rgba,
    /// Behind the focused widget.
    pub focus_bg: Rgba,
    /// The focused widget's text.
    pub focus_fg: Rgba,
    /// Values: a slider's number, a binding, a count.
    pub value: Rgba,
    /// A slider's filled part.
    pub bar: Rgba,
    /// A slider's empty part.
    pub bar_bg: Rgba,
    /// A slider's bar: its filled and empty glyphs.
    pub bar_on: char,
    /// See `bar_on`.
    pub bar_off: char,
    /// Before the focused item.
    pub marker: char,
}

impl Default for Theme {
    /// Night blue, rounded frames (the night garden's).
    fn default() -> Self {
        Self {
            bg: Rgba::new(8, 10, 18, 235),
            fg: rgb(200, 205, 220),
            dim: rgb(140, 150, 170),
            border: rgb(120, 130, 160),
            style: BoxStyle::Rounded,
            title: rgb(255, 255, 255),
            focus_bg: Rgba::new(40, 60, 100, 255),
            focus_fg: rgb(255, 255, 255),
            value: rgb(140, 200, 255),
            bar: rgb(140, 200, 255),
            bar_bg: rgb(60, 70, 96),
            bar_on: '━',
            bar_off: '─',
            marker: '▸',
        }
    }
}

impl Theme {
    /// An old amber terminal: black, amber, double frames, `>`.
    pub fn amber() -> Self {
        let amber = rgb(255, 176, 0);
        Self {
            bg: Rgba::new(0, 0, 0, 245),
            fg: amber,
            dim: rgb(150, 100, 0),
            border: amber,
            style: BoxStyle::Double,
            title: rgb(255, 220, 120),
            focus_bg: amber,
            focus_fg: rgb(0, 0, 0),
            value: rgb(255, 220, 120),
            bar: amber,
            bar_bg: rgb(90, 60, 0),
            bar_on: '■',
            bar_off: '·',
            marker: '>',
        }
    }

    /// For fonts without box drawing (plain ASCII frames).
    pub fn plain() -> Self {
        Self { style: BoxStyle::Ascii, marker: '>', bar_on: '=', bar_off: '-', ..Self::default() }
    }
}

// ----- the UI -------------------------------------------------------------------

/// The UI's memory between frames: which widget has the focus, where text
/// cursors and list scrolls are.
#[derive(Default)]
pub struct Ui {
    /// How widgets look.
    pub theme: Theme,
    focus: Option<Id>,
    /// Focusable widgets in the order drawn: last frame's, and this one's.
    last: Vec<(Id, Rect)>,
    order: Vec<(Id, Rect)>,
    cursors: HashMap<Id, usize>,
    scrolls: HashMap<Id, usize>,
    /// Widgets' own state ([`UiFrame::state`]).
    states: HashMap<Id, Box<dyn std::any::Any>>,
    mouse_was: Option<Point>,
    typing: bool,
}

/// What a widget of your own gets from [`UiFrame::widget`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Widget {
    /// Its id.
    pub id: Id,
    /// Where it is.
    pub rect: Rect,
    /// It has the focus.
    pub focused: bool,
    /// Clicked this frame (the click is taken).
    pub clicked: bool,
    /// The mouse is over it.
    pub hovered: bool,
}

/// An input a widget can take ([`UiFrame::take`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    /// Up.
    Up,
    /// Down.
    Down,
    /// Left.
    Left,
    /// Right.
    Right,
    /// Tab: the next widget.
    Next,
    /// Shift-tab: the one before.
    Prev,
    /// Enter, space, the pad's south button.
    Activate,
    /// Enter alone.
    Enter,
    /// Escape, the pad's east button.
    Back,
    /// A click on it.
    Click,
}

/// Where a tooltip goes, by the widget it's for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    /// Under it.
    Below,
    /// Over it.
    Above,
    /// To its right.
    Right,
    /// To its left.
    Left,
    /// Just here.
    At(Point),
}

/// How a slider reads ([`UiFrame::slider_with`]).
pub struct Slider<'s> {
    /// The lowest value.
    pub min: f32,
    /// The highest value.
    pub max: f32,
    /// How much a key press moves it.
    pub step: f32,
    /// Cells before the bar (None: the label's length, at least 18, at
    /// most half the row).
    pub label_width: Option<i32>,
    /// The value as shown after the bar (None: a percentage of the range).
    pub show: Option<&'s dyn Fn(f32) -> String>,
    /// Cells for the shown value.
    pub value_width: i32,
}

impl<'s> Slider<'s> {
    /// From `min` to `max` in steps of `step`.
    pub fn new(min: f32, max: f32, step: f32) -> Self {
        Self { min, max, step, label_width: None, show: None, value_width: 5 }
    }

    /// With this many cells before the bar.
    pub fn label_width(mut self, w: i32) -> Self {
        self.label_width = Some(w);
        self
    }

    /// Show the value your way (`|v| format!("{v:.1}×")`).
    pub fn show(mut self, f: &'s dyn Fn(f32) -> String) -> Self {
        self.show = Some(f);
        self
    }

    /// With this many cells for the number.
    pub fn value_width(mut self, w: i32) -> Self {
        self.value_width = w;
        self
    }
}

/// How an item grid is laid out ([`UiFrame::items_with`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ItemGrid {
    /// Slots across.
    pub cols: usize,
    /// Cells a slot takes across and down (at least 3 × 1).
    pub slot_w: i32,
    /// See `slot_w`.
    pub slot_h: i32,
    /// Around the glyph, and in an empty slot.
    pub open: char,
    /// See `open`.
    pub close: char,
    /// See `open`.
    pub empty: char,
    /// Counts over 1 under the glyph (when slots are 2 or more tall).
    pub counts: bool,
    /// The picked item's name in a tooltip, and where.
    pub names: Option<Place>,
}

impl ItemGrid {
    /// `cols` across, slots 4 × 2: `[g]` and the count below.
    pub fn new(cols: usize) -> Self {
        Self { cols, slot_w: 4, slot_h: 2, open: '[', close: ']', empty: '·', counts: true, names: Some(Place::Below) }
    }
}

/// A text field's rules ([`UiFrame::text_input_with`]).
#[derive(Clone, Copy, Default)]
pub struct TextField<'s> {
    /// The most letters.
    pub max_len: Option<usize>,
    /// Which letters it takes (digits only, no spaces).
    pub allow: Option<fn(char) -> bool>,
    /// Shown dim while empty.
    pub placeholder: &'s str,
    /// Shown in place of each letter (a password).
    pub secret: Option<char>,
}

/// How a list row is to be drawn ([`UiFrame::list_with`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// Which item.
    pub index: usize,
    /// It's the selection; the list has the focus.
    pub picked: bool,
    /// See `picked`.
    pub focused: bool,
    /// The colours for it (the row is already filled when picked and
    /// focused).
    pub fg: Rgba,
    /// See `fg`.
    pub bg: Rgba,
}

/// An item in an item grid ([`UiFrame::items`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    /// What it looks like.
    pub glyph: char,
    /// The glyph's colour.
    pub color: Rgba,
    /// Its name (shown in the tooltip).
    pub name: String,
    /// How many (shown over 1).
    pub count: u32,
}

/// What a list or an item grid did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Picked {
    /// The selection moved.
    pub changed: bool,
    /// The selected item was chosen (enter, a click).
    pub chosen: bool,
}

/// What a text field did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    /// The text changed.
    pub changed: bool,
    /// Enter was pressed in it.
    pub submitted: bool,
}

impl Ui {
    /// A UI drawn in `theme`.
    pub fn new(theme: Theme) -> Self {
        Self { theme, ..Self::default() }
    }

    /// Opens this frame's UI over `g`.
    pub fn frame<'a>(&'a mut self, input: UiInput, g: &'a mut Grid) -> UiFrame<'a> {
        self.order.clear();
        let moved = input.mouse.is_some() && input.mouse != self.mouse_was;
        self.mouse_was = input.mouse.or(self.mouse_was);
        self.typing = false;
        UiFrame { ui: self, g, input, moved, tip: None, ended: false }
    }

    /// The widget with the focus.
    pub fn focused(&self) -> Option<Id> {
        self.focus
    }

    /// Gives `id` the focus.
    pub fn set_focus(&mut self, id: Id) {
        self.focus = Some(id);
    }

    /// Focus the first widget next frame (a window just opened).
    pub fn reset_focus(&mut self) {
        self.focus = None;
    }

    /// A text field had the keyboard last frame: keys are letters, not
    /// game commands.
    pub fn wants_keyboard(&self) -> bool {
        self.typing
    }
}

/// One frame of UI over a grid. Ends (moves the focus with what input is
/// left, draws the tooltip) when dropped or at [`UiFrame::end`].
pub struct UiFrame<'a> {
    ui: &'a mut Ui,
    g: &'a mut Grid,
    input: UiInput,
    /// The mouse moved this frame (it moves the focus only then).
    moved: bool,
    tip: Option<(Rect, String, Place)>,
    ended: bool,
}

impl UiFrame<'_> {
    /// How widgets look.
    pub fn theme(&self) -> &Theme {
        &self.ui.theme
    }

    /// The grid drawn into, to draw your own things.
    pub fn grid(&mut self) -> &mut Grid {
        self.g
    }

    /// This frame's input (what widgets have taken is gone).
    pub fn input(&self) -> &UiInput {
        &self.input
    }

    /// Drops the rest of this frame's input (a screen waiting for a key
    /// to bind, a window opening this frame).
    pub fn swallow(&mut self) {
        let mouse = self.input.mouse;
        self.input = UiInput { mouse, ..UiInput::default() };
        self.moved = false;
    }

    /// Back was pressed and nothing took it (close the window).
    pub fn back(&mut self) -> bool {
        std::mem::take(&mut self.input.back)
    }

    /// Whether `id` has the focus.
    pub fn is_focused(&self, id: Id) -> bool {
        self.ui.focus == Some(id)
    }

    /// Takes the focus slot for `id` in the order, and whether it is
    /// focused and was clicked.
    fn stop(&mut self, id: Id, r: Rect) -> (bool, bool) {
        self.ui.order.push((id, r));
        let over = self.input.mouse.is_some_and(|m| r.contains(m));
        if over && (self.moved || self.input.click) {
            self.ui.focus = Some(id);
        }
        // (Nothing focused yet: the first widget.)
        if self.ui.focus.is_none() {
            self.ui.focus = Some(id);
        }
        let clicked = over && self.input.click;
        if clicked {
            self.input.click = false;
        }
        (self.ui.focus == Some(id), clicked)
    }

    fn took(flag: &mut bool) -> bool {
        std::mem::take(flag)
    }

    // ----- your own widgets ------------------------------------------------------

    /// A widget of your own joins the focus order here (in the order
    /// drawn, like the others): whether it has the focus, was clicked,
    /// has the mouse over it. Take the input it uses with [`UiFrame::take`]
    /// (what it leaves moves the focus at the end of the frame), keep its
    /// state between frames in [`UiFrame::state`], and draw it with
    /// [`UiFrame::grid`] and [`UiFrame::highlight`].
    pub fn widget(&mut self, id: Id, r: Rect) -> Widget {
        let hovered = self.input.mouse.is_some_and(|m| r.contains(m));
        let (focused, clicked) = self.stop(id, r);
        Widget { id, rect: r, focused, clicked, hovered }
    }

    /// Takes an input of this frame (so nothing after it, and not the
    /// focus, sees it): whether it was there.
    pub fn take(&mut self, n: Nav) -> bool {
        let i = &mut self.input;
        std::mem::take(match n {
            Nav::Up => &mut i.up,
            Nav::Down => &mut i.down,
            Nav::Left => &mut i.left,
            Nav::Right => &mut i.right,
            Nav::Next => &mut i.next,
            Nav::Prev => &mut i.prev,
            Nav::Activate => &mut i.activate,
            Nav::Enter => &mut i.enter,
            Nav::Back => &mut i.back,
            Nav::Click => &mut i.click,
        })
    }

    /// This frame's input, to read or take from by hand (the mouse
    /// wheel, typed letters).
    pub fn input_mut(&mut self) -> &mut UiInput {
        &mut self.input
    }

    /// A widget's own state kept between frames (made with `Default` the
    /// first time).
    pub fn state<T: Default + 'static>(&mut self, id: Id) -> &mut T {
        let slot = self.ui.states.entry(id).or_insert_with(|| Box::new(T::default()));
        if !slot.is::<T>() {
            *slot = Box::new(T::default());
        }
        slot.downcast_mut::<T>().unwrap()
    }

    /// The row look of a focused widget: fills `r` with the focus colours
    /// when focused; returns the colours to draw it in (fg, bg).
    pub fn highlight(&mut self, r: Rect, focused: bool) -> (Rgba, Rgba) {
        self.row_bg(r, focused)
    }

    /// A window: its frame and title over a filled background; returns the
    /// room inside.
    pub fn panel(&mut self, r: Rect, title: &str) -> Rect {
        let t = &self.ui.theme;
        self.g.fill(r, Cell::new(' ', t.fg, t.bg));
        if title.is_empty() {
            self.g.frame(r, t.style, t.border, Rgba::TRANSPARENT);
        } else {
            self.g.frame_titled(r, title, t.style, t.border, Rgba::TRANSPARENT);
        }
        r.inset(1)
    }

    /// Text (markup allowed: `[#fc8]word[/]`).
    pub fn label(&mut self, p: Point, text: &str) {
        let fg = self.ui.theme.fg;
        self.g.print_markup(p, text, fg, Rgba::TRANSPARENT);
    }

    /// Dimmer text (hints, help).
    pub fn hint(&mut self, p: Point, text: &str) {
        let fg = self.ui.theme.dim;
        self.g.print_markup(p, text, fg, Rgba::TRANSPARENT);
    }

    /// Text wrapped to `r`; returns the rows used.
    pub fn text(&mut self, r: Rect, text: &str) -> i32 {
        let fg = self.ui.theme.fg;
        self.g.print_wrapped(r, text, fg, Rgba::TRANSPARENT)
    }

    /// A tooltip for the widget just drawn, shown while it has the focus
    /// (below it, or above at the foot of the screen).
    pub fn tooltip(&mut self, text: &str) {
        self.tooltip_at(text, Place::Below);
    }

    /// A tooltip for the widget just drawn, placed where you say.
    pub fn tooltip_at(&mut self, text: &str, place: Place) {
        if let Some(&(id, r)) = self.ui.order.last()
            && self.ui.focus == Some(id)
        {
            self.tip = Some((r, text.to_string(), place));
        }
    }

    fn row_bg(&mut self, r: Rect, focused: bool) -> (Rgba, Rgba) {
        let t = &self.ui.theme;
        if focused {
            self.g.fill(r, Cell::new(' ', t.focus_fg, t.focus_bg));
            (t.focus_fg, t.focus_bg)
        } else {
            (t.fg, Rgba::TRANSPARENT)
        }
    }

    /// A button: pressed by enter, space, the pad's south button or a click.
    pub fn button(&mut self, r: Rect, id: Id, label: &str) -> bool {
        let (focused, clicked) = self.stop(id, r);
        let pressed = clicked || (focused && Self::took(&mut self.input.activate));
        let (fg, bg) = self.row_bg(r, focused);
        let marker = if focused { self.ui.theme.marker } else { ' ' };
        self.g.print(pt(r.x, r.y), &format!("{marker} {label}"), fg, bg);
        pressed
    }

    /// A box to tick: `[x] label`.
    pub fn checkbox(&mut self, r: Rect, id: Id, label: &str, value: &mut bool) -> bool {
        let (focused, clicked) = self.stop(id, r);
        let flip = clicked || (focused && Self::took(&mut self.input.activate));
        if flip {
            *value = !*value;
        }
        let (fg, bg) = self.row_bg(r, focused);
        let marker = if focused { self.ui.theme.marker } else { ' ' };
        let tick = if *value { 'x' } else { ' ' };
        self.g.print(pt(r.x, r.y), &format!("{marker} [{tick}] {label}"), fg, bg);
        flip
    }

    /// A value between `min` and `max` by `step` (left and right, or a click
    /// on the bar): the label, a bar, the value as a percentage of the range.
    #[allow(clippy::too_many_arguments)]
    pub fn slider(&mut self, r: Rect, id: Id, label: &str, value: &mut f32, min: f32, max: f32, step: f32) -> bool {
        self.slider_with(r, id, label, value, &Slider::new(min, max, step))
    }

    /// A slider read your way ([`Slider`]: the label's width, the value
    /// shown).
    pub fn slider_with(&mut self, r: Rect, id: Id, label: &str, value: &mut f32, how: &Slider) -> bool {
        let (min, max, step) = (how.min, how.max, how.step);
        let (focused, clicked) = self.stop(id, r);
        let was = *value;
        // (Labels up to 15 letters line their bars up.)
        let label_w = how.label_width.unwrap_or_else(|| (r.w / 2).min((label.chars().count() as i32 + 3).max(18)));
        let bar = Rect::new(r.x + label_w, r.y, (r.w - label_w - how.value_width - 2).max(4), 1);
        // (A range may run high to low: right goes toward `max`.)
        let toward = if max < min { -step } else { step };
        if focused {
            if Self::took(&mut self.input.left) {
                *value -= toward;
            }
            if Self::took(&mut self.input.right) {
                *value += toward;
            }
        }
        if let Some(m) = self.input.mouse
            && clicked
            && bar.contains(m)
        {
            let k = (m.x - bar.x) as f32 / (bar.w - 1).max(1) as f32;
            *value = min + (max - min) * k;
            if step > 0.0 {
                *value = min + ((*value - min) / step).round() * step;
            }
        }
        if value.is_nan() {
            *value = was;
        }
        *value = value.clamp(min.min(max), max.max(min));
        let (fg, bg) = self.row_bg(r, focused);
        let marker = if focused { self.ui.theme.marker } else { ' ' };
        self.g.print(pt(r.x, r.y), &format!("{marker} {label}"), fg, bg);
        let k = if (max - min).abs() > 1e-9 { ((*value - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
        let filled = (k * bar.w as f32).round() as i32;
        let t = &self.ui.theme;
        for x in 0..bar.w {
            let on = x < filled;
            self.g.put(
                pt(bar.x + x, bar.y),
                if on { t.bar_on } else { t.bar_off },
                if on { t.bar } else { t.bar_bg },
                bg,
            );
        }
        let value_fg = if focused { t.focus_fg } else { t.value };
        let shown = match how.show {
            Some(f) => f(*value),
            None => format!("{:>3}%", (k * 100.0).round()),
        };
        self.g.print(pt(bar.right() + 2, r.y), &shown, value_fg, bg);
        *value != was
    }

    /// A list to pick from: up and down move the selection (past either end
    /// they move the focus on), enter or a click chooses; it scrolls to keep
    /// the selection in view.
    pub fn list<S: AsRef<str>>(&mut self, r: Rect, id: Id, items: &[S], selected: &mut usize) -> Picked {
        self.list_with(r, id, items.len(), selected, |g, t, line, row| {
            let marker = if row.picked { t.marker } else { ' ' };
            let text: String = items[row.index].as_ref().chars().take(line.w.max(2) as usize - 2).collect();
            g.print(pt(line.x, line.y), &format!("{marker} {text}"), row.fg, row.bg);
        })
    }

    /// A list of `n` rows you draw yourself (`draw(grid, theme, the row's
    /// rect, the row)`: icons, columns, colours), moved and chosen like
    /// [`UiFrame::list`].
    pub fn list_with(
        &mut self,
        r: Rect,
        id: Id,
        n: usize,
        selected: &mut usize,
        mut draw: impl FnMut(&mut Grid, &Theme, Rect, Row),
    ) -> Picked {
        let (focused, _) = self.stop(id, r);
        let mut out = Picked::default();
        if n == 0 {
            return out;
        }
        let was = (*selected).min(n - 1);
        *selected = was;
        if focused {
            if *selected > 0 && Self::took(&mut self.input.up) {
                *selected -= 1;
            }
            if *selected + 1 < n && Self::took(&mut self.input.down) {
                *selected += 1;
            }
            if Self::took(&mut self.input.activate) {
                out.chosen = true;
            }
        }
        let rows = r.h.max(1) as usize;
        let mut top = self.ui.scrolls.get(&id).copied().unwrap_or(0);
        if self.input.mouse.is_some_and(|m| r.contains(m)) && self.input.scroll != 0 {
            top = (top as i32 + self.input.scroll).clamp(0, n.saturating_sub(rows) as i32) as usize;
            self.input.scroll = 0;
        }
        if let Some(m) = self.input.mouse
            && self.input.click
            && r.contains(m)
        {
            let i = top + (m.y - r.y) as usize;
            if i < n {
                self.input.click = false;
                self.ui.focus = Some(id);
                *selected = i;
                out.chosen = true;
            }
        }
        // Keep the selection in view.
        if *selected < top {
            top = *selected;
        } else if *selected >= top + rows {
            top = *selected + 1 - rows;
        }
        self.ui.scrolls.insert(id, top);
        for (row, i) in (top..n.min(top + rows)).enumerate() {
            let line = Rect::new(r.x, r.y + row as i32, r.w, 1);
            let picked = i == *selected;
            let (fg, bg) = if picked && focused {
                self.row_bg(line, true)
            } else if picked {
                let t = &self.ui.theme;
                (t.value, Rgba::TRANSPARENT)
            } else {
                (self.ui.theme.fg, Rgba::TRANSPARENT)
            };
            draw(self.g, &self.ui.theme, line, Row { index: i, picked, focused, fg, bg });
        }
        if n > rows {
            let t = &self.ui.theme;
            if top > 0 {
                self.g.put(pt(r.right(), r.y), '↑', t.dim, Rgba::TRANSPARENT);
            }
            if top + rows < n {
                self.g.put(pt(r.right(), r.bottom()), '↓', t.dim, Rgba::TRANSPARENT);
            }
        }
        out.changed = *selected != was;
        out
    }

    /// A grid of items (an inventory, a toolbar): the arrows move about it
    /// (past an edge, the focus moves on), enter or a click chooses; the
    /// selected item's name shows as a tooltip. Each slot is 4 cells wide
    /// and 2 tall: `[g]` and its count below.
    pub fn items(&mut self, r: Rect, id: Id, cols: usize, slots: &[Option<Slot>], selected: &mut usize) -> Picked {
        self.items_with(r, id, slots, selected, &ItemGrid::new(cols))
    }

    /// An item grid laid out your way ([`ItemGrid`]: slot size, brackets,
    /// counts, where the name shows).
    pub fn items_with(
        &mut self,
        r: Rect,
        id: Id,
        slots: &[Option<Slot>],
        selected: &mut usize,
        how: &ItemGrid,
    ) -> Picked {
        let cols = how.cols;
        let (sw, sh) = (how.slot_w.max(3), how.slot_h.max(1));
        let (focused, _) = self.stop(id, r);
        let mut out = Picked::default();
        let n = slots.len();
        if n == 0 || cols == 0 {
            return out;
        }
        let was = (*selected).min(n - 1);
        *selected = was;
        if focused {
            let (c, row) = (*selected % cols, *selected / cols);
            if c > 0 && Self::took(&mut self.input.left) {
                *selected -= 1;
            }
            if c + 1 < cols && *selected + 1 < n && Self::took(&mut self.input.right) {
                *selected += 1;
            }
            if row > 0 && Self::took(&mut self.input.up) {
                *selected -= cols;
            }
            if *selected + cols < n && Self::took(&mut self.input.down) {
                *selected += cols;
            }
            if Self::took(&mut self.input.activate) {
                out.chosen = true;
            }
        }
        let cell = |i: usize| pt(r.x + (i % cols) as i32 * sw, r.y + (i / cols) as i32 * sh);
        if let Some(m) = self.input.mouse
            && self.input.click
            && let Some(i) = (0..n).find(|&i| Rect::new(cell(i).x, cell(i).y, 3, sh).contains(m))
        {
            self.input.click = false;
            self.ui.focus = Some(id);
            *selected = i;
            out.chosen = true;
        }
        for (i, slot) in slots.iter().enumerate() {
            let p = cell(i);
            let picked = i == *selected;
            let t = self.ui.theme.clone();
            let frame = if picked && focused {
                t.focus_bg
            } else if picked {
                t.value
            } else {
                t.border
            };
            self.g.put(p, how.open, frame, Rgba::TRANSPARENT);
            self.g.put(pt(p.x + 2, p.y), how.close, frame, Rgba::TRANSPARENT);
            match slot {
                Some(s) => {
                    let bg = if picked && focused { t.focus_bg } else { Rgba::TRANSPARENT };
                    self.g.put(pt(p.x + 1, p.y), s.glyph, s.color, bg);
                    if how.counts && sh >= 2 && s.count > 1 {
                        self.g.print(pt(p.x, p.y + 1), &format!("{:>3}", s.count.min(999)), t.dim, Rgba::TRANSPARENT);
                    }
                }
                None => self.g.put(pt(p.x + 1, p.y), how.empty, t.dim, Rgba::TRANSPARENT),
            }
        }
        // (Below, its name goes under the whole grid: below a slot it
        // would hide the counts of the row beneath.)
        if focused
            && let Some(place) = how.names
            && let Some(Some(s)) = slots.get(*selected)
        {
            let rows = n.div_ceil(cols) as i32;
            let at = match place {
                Place::Below => Rect::new(r.x, r.y, 1, rows * sh),
                _ => Rect::new(cell(*selected).x, cell(*selected).y, 3, 1),
            };
            self.tip = Some((at, s.name.clone(), place));
        }
        out.changed = *selected != was;
        out
    }

    /// A line of text to type in: letters, backspace and delete, left and
    /// right, home and end move the cursor, enter submits. While it has
    /// the focus it has the keyboard ([`Ui::wants_keyboard`]).
    pub fn text_input(&mut self, r: Rect, id: Id, text: &mut String) -> Typed {
        self.text_input_with(r, id, text, &TextField::default())
    }

    /// A text field with rules ([`TextField`]: the most letters, which
    /// letters, a placeholder, a password's dots).
    pub fn text_input_with(&mut self, r: Rect, id: Id, text: &mut String, how: &TextField) -> Typed {
        let (focused, _) = self.stop(id, r);
        let mut out = Typed::default();
        let len = text.chars().count();
        let mut cur = self.ui.cursors.get(&id).copied().unwrap_or(len).min(len);
        if focused {
            self.ui.typing = true;
            let before = text.clone();
            let mut chars: Vec<char> = text.chars().collect();
            for k in std::mem::take(&mut self.input.typed) {
                match k {
                    Typing::Char(c)
                        if !c.is_control()
                            && how.allow.is_none_or(|f| f(c))
                            && how.max_len.is_none_or(|m| chars.len() < m) =>
                    {
                        chars.insert(cur, c);
                        cur += 1;
                    }
                    Typing::Backspace if cur > 0 => {
                        cur -= 1;
                        chars.remove(cur);
                    }
                    Typing::Delete if cur < chars.len() => {
                        chars.remove(cur);
                    }
                    Typing::Left => cur = cur.saturating_sub(1),
                    Typing::Right => cur = (cur + 1).min(chars.len()),
                    Typing::Home => cur = 0,
                    Typing::End => cur = chars.len(),
                    _ => {}
                }
            }
            // (The arrows moved the cursor, not the focus.)
            self.input.left = false;
            self.input.right = false;
            // (Space typed a letter; enter submits.)
            self.input.activate = false;
            if Self::took(&mut self.input.enter) {
                out.submitted = true;
            }
            *text = chars.into_iter().collect();
            out.changed = *text != before;
        }
        self.ui.cursors.insert(id, cur);
        let t = self.ui.theme.clone();
        let field_bg = if focused { t.bar_bg } else { Rgba::TRANSPARENT };
        if focused {
            self.g.fill(r, Cell::new(' ', t.fg, field_bg));
        }
        // Scroll so the cursor shows.
        let w = r.w.max(1) as usize;
        let skip = (cur + 1).saturating_sub(w);
        let shown: String = match how.secret {
            Some(d) => text.chars().skip(skip).take(w).map(|_| d).collect(),
            None => text.chars().skip(skip).take(w).collect(),
        };
        self.g.print(pt(r.x, r.y), &shown, if focused { t.focus_fg } else { t.fg }, field_bg);
        if focused {
            let x = r.x + (cur - skip) as i32;
            let under = text.chars().nth(cur).map(|c| how.secret.unwrap_or(c)).unwrap_or(' ');
            if text.is_empty() && !how.placeholder.is_empty() {
                self.g.print(pt(r.x + 1, r.y), how.placeholder, t.dim, field_bg);
            }
            self.g.put(pt(x, r.y), under, t.focus_fg, t.focus_bg);
        } else {
            self.g.hline(r.x, r.right(), r.y, BoxStyle::Light, t.dim, Rgba::TRANSPARENT);
            if text.is_empty() {
                self.g.print(pt(r.x, r.y), how.placeholder, t.dim, Rgba::TRANSPARENT);
            }
            self.g.print(pt(r.x, r.y), &shown, t.fg, Rgba::TRANSPARENT);
        }
        out
    }

    /// Ends the frame: what input is left moves the focus (down, right and
    /// tab to the next widget; up, left and shift-tab back; round at the
    /// ends), and the tooltip is drawn.
    pub fn end(mut self) {
        self.finish();
    }

    fn finish(&mut self) {
        if self.ended {
            return;
        }
        self.ended = true;
        let order = std::mem::take(&mut self.ui.order);
        if !order.is_empty() {
            let at = self.ui.focus.and_then(|f| order.iter().position(|(i, _)| *i == f));
            let n = order.len();
            let i = match at {
                None => 0,
                Some(i) => {
                    let fwd = self.input.down || self.input.next || self.input.right;
                    let back = self.input.up || self.input.prev || self.input.left;
                    match (fwd, back) {
                        (true, false) => (i + 1) % n,
                        (false, true) => (i + n - 1) % n,
                        _ => i,
                    }
                }
            };
            self.ui.focus = Some(order[i].0);
        }
        self.ui.last = order;
        if let Some((r, text, place)) = self.tip.take() {
            let t = &self.ui.theme;
            let w = text.chars().count() as i32 + 2;
            let (mut x, mut y) = match place {
                Place::Below => (r.x, r.bottom() + 1),
                Place::Above => (r.x, r.y - 1),
                Place::Right => (r.right() + 2, r.y),
                Place::Left => (r.x - w - 1, r.y),
                Place::At(p) => (p.x, p.y),
            };
            if y >= self.g.height() {
                y = r.y - 1;
            }
            y = y.max(0);
            x = x.min(self.g.width() - w).max(0);
            self.g.print(pt(x, y), &format!(" {text} "), t.title, t.focus_bg);
        }
    }
}

impl Drop for UiFrame<'_> {
    fn drop(&mut self) {
        self.finish();
    }
}

/// A rectangle `w` × `h` in the middle of `area` (a window's place).
pub fn centered(area: Rect, w: i32, h: i32) -> Rect {
    let (w, h) = (w.min(area.w), h.min(area.h));
    Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h)
}

#[cfg(test)]
mod tests;
