//! Input actions: a game asks about *its* actions ("jump", "move left"),
//! and keys, mouse buttons and gamepad buttons and sticks are bound to
//! them, in contexts (gameplay, a menu) that can be switched on and off and
//! rebound while playing, then saved as text.
//!
//! ```
//! use ae_app::actions::{Binding, InputMap};
//! use ae_core::{Key, PadAxis, PadButton};
//!
//! #[derive(Clone, Copy, PartialEq, Eq, Debug)]
//! enum Act { Jump, Left, Right, Back }
//! let mut map = InputMap::new()
//!     .action(Act::Jump, "jump")
//!     .action(Act::Left, "left")
//!     .action(Act::Right, "right")
//!     .action(Act::Back, "back")
//!     .context("play", false)
//!     .bind("play", Act::Jump, Binding::Key(Key::Char(' ')))
//!     .bind("play", Act::Jump, Binding::Pad(PadButton::South))
//!     .bind("play", Act::Left, Binding::Axis(PadAxis::LeftX, false))
//!     .bind("play", Act::Right, Binding::Axis(PadAxis::LeftX, true))
//!     // A menu over the game: while it's on, the game's bindings are not.
//!     .context("menu", true)
//!     .bind("menu", Act::Back, Binding::Key(Key::Escape));
//! map.set_active("menu", false);
//! let saved = map.save();
//! assert!(saved.contains("play.jump = key:space, pad:south"));
//! ```

use ae_core::{Event, Key, KeyState, MouseButton, MouseKind, PadAxis, PadButton, PadEvent};

use crate::Ctx;

/// One input an action can be bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Binding {
    /// A keyboard key.
    Key(Key),
    /// A mouse button.
    Mouse(MouseButton),
    /// The wheel: up (true) or down.
    Scroll(bool),
    /// A gamepad button.
    Pad(PadButton),
    /// A gamepad axis pushed one way: positive (true) or negative.
    Axis(PadAxis, bool),
}

struct Layer<A> {
    name: String,
    active: bool,
    /// While active, the contexts below it are not heard.
    blocks: bool,
    binds: Vec<(A, Binding)>,
}

/// Actions, and what's bound to them in each context (see the module
/// docs). Contexts are listed bottom to top in the order they were added.
pub struct InputMap<A> {
    names: Vec<(A, String)>,
    layers: Vec<Layer<A>>,
    /// Sticks: pushed less than this counts as nothing (and values above
    /// it start from 0).
    pub dead_zone: f32,
    /// Sticks and triggers: pushed past this counts as a press.
    pub press_at: f32,
}

impl<A> Default for InputMap<A> {
    fn default() -> Self {
        Self { names: Vec::new(), layers: Vec::new(), dead_zone: 0.2, press_at: 0.5 }
    }
}

impl<A: Copy + PartialEq> InputMap<A> {
    /// An empty map: no actions, no layers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Name an action (its name in saved bindings and on screen).
    pub fn action(mut self, a: A, name: &str) -> Self {
        self.names.push((a, name.to_string()));
        self
    }

    /// Add a context (on), above those already added. `blocks`: while it's
    /// on, the contexts below aren't heard (a menu over the game).
    pub fn context(mut self, name: &str, blocks: bool) -> Self {
        self.layers.push(Layer { name: name.to_string(), active: true, blocks, binds: Vec::new() });
        self
    }

    /// Bind `b` to `a` in `context`.
    pub fn bind(mut self, context: &str, a: A, b: Binding) -> Self {
        if let Some(l) = self.layer_mut(context) {
            l.binds.push((a, b));
        }
        self
    }

    fn layer_mut(&mut self, context: &str) -> Option<&mut Layer<A>> {
        self.layers.iter_mut().find(|l| l.name == context)
    }

    /// Turns a context's bindings on or off (a menu's while it is open).
    pub fn set_active(&mut self, context: &str, on: bool) {
        if let Some(l) = self.layer_mut(context) {
            l.active = on;
        }
    }

    /// Whether a context's bindings are on (false if there is no such context).
    pub fn is_active(&self, context: &str) -> bool {
        self.layers.iter().any(|l| l.name == context && l.active)
    }

    /// The actions, with their names, in the order they were named.
    pub fn actions(&self) -> impl Iterator<Item = (A, &str)> {
        self.names.iter().map(|(a, n)| (*a, n.as_str()))
    }

    /// The action's name, for menus and saved controls (`"?"` if unnamed).
    pub fn name(&self, a: A) -> &str {
        self.names.iter().find(|(x, _)| *x == a).map_or("?", |(_, n)| n.as_str())
    }

    /// What's bound to `a` in `context`.
    pub fn bindings(&self, context: &str, a: A) -> Vec<Binding> {
        self.layers
            .iter()
            .filter(|l| l.name == context)
            .flat_map(|l| l.binds.iter().filter(|(x, _)| *x == a).map(|(_, b)| *b))
            .collect()
    }

    /// What to show in an on-screen hint for `a` in `context` ("t",
    /// "space", "right click"): the first key or mouse button bound to it,
    /// or with `pad` the first pad button or stick; "?" if none. Hints
    /// built from this follow a rebinding.
    pub fn hint(&self, context: &str, a: A, pad: bool) -> String {
        let all = self.bindings(context, a);
        let wanted = |b: &Binding| matches!(b, Binding::Pad(_) | Binding::Axis(..)) == pad;
        all.iter().find(|b| wanted(b)).or(all.first()).map_or_else(|| "?".into(), |b| b.short())
    }

    /// The bindings heard now for `a`: from the top active context down,
    /// stopping below one that blocks.
    fn live(&self, a: A) -> impl Iterator<Item = Binding> + '_ {
        let mut blocked = false;
        self.layers
            .iter()
            .rev()
            .filter(|l| l.active)
            .take_while(move |l| {
                let open = !blocked;
                blocked |= l.blocks;
                open
            })
            .flat_map(move |l| l.binds.iter().filter(move |(x, _)| *x == a).map(|(_, b)| *b))
    }

    /// `a` was pressed this frame (not key repeats).
    pub fn pressed(&self, ctx: &Ctx, a: A) -> bool {
        self.live(a).any(|b| self.binding_pressed(ctx, b))
    }

    /// `a` was let go this frame.
    pub fn released(&self, ctx: &Ctx, a: A) -> bool {
        self.live(a).any(|b| match b {
            // (Letters ignore case, as in `pressed`: Shift may be held as it's let go.)
            Binding::Key(k) => ctx.events().iter().any(
                |e| matches!(e, Event::Key(x) if x.state == KeyState::Released && crate::fold(x.key) == crate::fold(k)),
            ),
            Binding::Mouse(m) => {
                ctx.events().iter().any(|e| matches!(e, Event::Mouse(x) if x.kind == MouseKind::Up(m)))
            }
            Binding::Scroll(_) => false,
            Binding::Pad(p) => ctx.pad_released(p),
            Binding::Axis(ax, pos) => {
                let s = if pos { 1.0 } else { -1.0 };
                ctx.pad_axis_before(ax) * s > self.press_at && ctx.pad_axis(ax) * s <= self.press_at
            }
        })
    }

    /// `a` is held.
    pub fn down(&self, ctx: &Ctx, a: A) -> bool {
        self.live(a).any(|b| self.binding_down(ctx, b))
    }

    fn binding_down(&self, ctx: &Ctx, b: Binding) -> bool {
        match b {
            Binding::Key(k) => ctx.down(k),
            Binding::Mouse(m) => ctx.mouse_down(m),
            Binding::Scroll(_) => self.binding_pressed(ctx, b),
            Binding::Pad(p) => ctx.pad_down(p),
            Binding::Axis(ax, pos) => ctx.pad_axis(ax) * if pos { 1.0 } else { -1.0 } > self.press_at,
        }
    }

    /// How much `a` is held, 0..1: buttons 0 or 1, sticks and triggers as
    /// far as pushed (past the dead zone); the most of its bindings.
    pub fn value(&self, ctx: &Ctx, a: A) -> f32 {
        self.live(a)
            .map(|b| match b {
                Binding::Axis(ax, pos) => {
                    let v = ctx.pad_axis(ax) * if pos { 1.0 } else { -1.0 };
                    ((v - self.dead_zone) / (1.0 - self.dead_zone)).clamp(0.0, 1.0)
                }
                _ => {
                    if self.binding_down(ctx, b) || self.binding_pressed(ctx, b) {
                        1.0
                    } else {
                        0.0
                    }
                }
            })
            .fold(0.0, f32::max)
    }

    /// Two actions as one axis: `pos` minus `neg`, -1..1.
    pub fn axis(&self, ctx: &Ctx, neg: A, pos: A) -> f32 {
        self.value(ctx, pos) - self.value(ctx, neg)
    }

    /// Four actions as a direction (x right, y up), at most 1 long: walking
    /// with keys or a stick alike.
    pub fn stick(&self, ctx: &Ctx, left: A, right: A, down: A, up: A) -> (f32, f32) {
        let (x, y) = (self.axis(ctx, left, right), self.axis(ctx, down, up));
        let len = (x * x + y * y).sqrt();
        if len > 1.0 { (x / len, y / len) } else { (x, y) }
    }

    fn binding_pressed(&self, ctx: &Ctx, b: Binding) -> bool {
        match b {
            Binding::Key(k) => ctx.events().iter().any(
                |e| matches!(e, Event::Key(x) if x.state == KeyState::Pressed && crate::fold(x.key) == crate::fold(k)),
            ),
            Binding::Mouse(m) => ctx.mouse_pressed(m),
            Binding::Scroll(up) => ctx.events().iter().any(|e| {
                matches!(e, Event::Mouse(x) if x.kind == if up { MouseKind::ScrollUp } else { MouseKind::ScrollDown })
            }),
            Binding::Pad(p) => ctx.pad_pressed(p),
            Binding::Axis(ax, pos) => {
                let s = if pos { 1.0 } else { -1.0 };
                ctx.pad_axis_before(ax) * s <= self.press_at && ctx.pad_axis(ax) * s > self.press_at
            }
        }
    }

    /// The first input given this frame (a key or button pressed, a stick
    /// or trigger pushed past `press_at`), for rebinding: "press the key
    /// for jump".
    pub fn capture(&self, ctx: &Ctx) -> Option<Binding> {
        for e in ctx.events() {
            match e {
                Event::Key(k) if k.state == KeyState::Pressed && k.key != Key::Other => {
                    return Some(Binding::Key(crate::fold(k.key)));
                }
                Event::Mouse(m) => match m.kind {
                    MouseKind::Down(b) => return Some(Binding::Mouse(b)),
                    MouseKind::ScrollUp => return Some(Binding::Scroll(true)),
                    MouseKind::ScrollDown => return Some(Binding::Scroll(false)),
                    _ => {}
                },
                Event::Pad(PadEvent::Down(b)) => return Some(Binding::Pad(*b)),
                _ => {}
            }
        }
        PadAxis::ALL.into_iter().find_map(|ax| {
            [true, false].into_iter().map(|pos| Binding::Axis(ax, pos)).find(|&b| self.binding_pressed(ctx, b))
        })
    }

    /// Bind `new` to `a` in `context` in place of `old` (or besides the
    /// others when `old` is `None`). An action that had `new` in the same
    /// context loses it: the actions it was taken from are returned.
    pub fn rebind(&mut self, context: &str, a: A, old: Option<Binding>, new: Binding) -> Vec<A> {
        let Some(l) = self.layer_mut(context) else { return Vec::new() };
        let mut taken = Vec::new();
        l.binds.retain(|&(x, b)| {
            if b == new && x != a {
                taken.push(x);
                false
            } else {
                true
            }
        });
        let slot = old.and_then(|o| l.binds.iter().position(|&(x, b)| x == a && b == o));
        match slot {
            Some(i) => l.binds[i].1 = new,
            None if !l.binds.contains(&(a, new)) => l.binds.push((a, new)),
            None => {}
        }
        // (Replacing `old` with a binding the action already had: once.)
        let mut seen = false;
        l.binds.retain(|&(x, b)| {
            let dup = x == a && b == new && seen;
            seen |= x == a && b == new;
            !dup
        });
        taken
    }

    /// Take `b` off `a` in `context`.
    pub fn unbind(&mut self, context: &str, a: A, b: Binding) {
        if let Some(l) = self.layer_mut(context) {
            l.binds.retain(|&(x, y)| !(x == a && y == b));
        }
    }

    /// Every binding as text, a line per context and action:
    /// `play.jump = key:space, pad:south`.
    pub fn save(&self) -> String {
        let mut out = String::new();
        for l in &self.layers {
            for (a, name) in &self.names {
                let bs: Vec<String> = l.binds.iter().filter(|(x, _)| x == a).map(|(_, b)| b.to_string()).collect();
                if !bs.is_empty() {
                    out += &format!("{}.{} = {}\n", l.name, name, bs.join(", "));
                }
            }
        }
        out
    }

    /// Bindings from [`InputMap::save`]'s text: each line replaces what that
    /// context's action had (actions not mentioned keep theirs). `#` starts
    /// a comment. Nothing changes if a line is wrong.
    pub fn load(&mut self, text: &str) -> Result<(), String> {
        let mut lines = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let err = |what: &str| format!("line {}: {what}: {line}", n + 1);
            let (key, value) = line.split_once('=').ok_or_else(|| err("no `=`"))?;
            let (context, action) = key.trim().split_once('.').ok_or_else(|| err("not `context.action`"))?;
            if !self.layers.iter().any(|l| l.name == context) {
                return Err(err("no such context"));
            }
            let a =
                self.names.iter().find(|(_, x)| x == action).map(|(a, _)| *a).ok_or_else(|| err("no such action"))?;
            let binds = value
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.parse::<Binding>().map_err(|e| err(&e)))
                .collect::<Result<Vec<_>, _>>()?;
            lines.push((context.to_string(), a, binds));
        }
        for (context, a, binds) in lines {
            let l = self.layer_mut(&context).expect("checked above");
            l.binds.retain(|(x, _)| *x != a);
            l.binds.extend(binds.into_iter().map(|b| (a, b)));
        }
        Ok(())
    }
}

const PAD_NAMES: [(PadButton, &str); 16] = [
    (PadButton::South, "south"),
    (PadButton::East, "east"),
    (PadButton::West, "west"),
    (PadButton::North, "north"),
    (PadButton::LeftBumper, "left_bumper"),
    (PadButton::RightBumper, "right_bumper"),
    (PadButton::LeftTrigger, "left_trigger"),
    (PadButton::RightTrigger, "right_trigger"),
    (PadButton::Select, "select"),
    (PadButton::Start, "start"),
    (PadButton::LeftStick, "left_stick"),
    (PadButton::RightStick, "right_stick"),
    (PadButton::DPadUp, "dpad_up"),
    (PadButton::DPadDown, "dpad_down"),
    (PadButton::DPadLeft, "dpad_left"),
    (PadButton::DPadRight, "dpad_right"),
];

const AXIS_NAMES: [(PadAxis, &str); 6] = [
    (PadAxis::LeftX, "left_x"),
    (PadAxis::LeftY, "left_y"),
    (PadAxis::RightX, "right_x"),
    (PadAxis::RightY, "right_y"),
    (PadAxis::LeftTrigger, "left_trigger"),
    (PadAxis::RightTrigger, "right_trigger"),
];

/// Keys with a name in saved bindings. `,` and `#` need one: the saved
/// text separates bindings with commas and starts comments with `#`.
const KEY_NAMES: [(Key, &str); 18] = [
    (Key::Char(' '), "space"),
    (Key::Char(','), "comma"),
    (Key::Char('#'), "hash"),
    (Key::Enter, "enter"),
    (Key::Escape, "escape"),
    (Key::Backspace, "backspace"),
    (Key::Tab, "tab"),
    (Key::BackTab, "backtab"),
    (Key::Up, "up"),
    (Key::Down, "down"),
    (Key::Left, "left"),
    (Key::Right, "right"),
    (Key::Home, "home"),
    (Key::End, "end"),
    (Key::PageUp, "pageup"),
    (Key::PageDown, "pagedown"),
    (Key::Insert, "insert"),
    (Key::Delete, "delete"),
];

impl Binding {
    /// A short name for hints: the key or button alone ("t", "space",
    /// "right click", "wheel up", "pad south", "left stick").
    pub fn short(&self) -> String {
        let full = self.to_string();
        let (kind, name) = full.split_once(':').unwrap_or(("", full.as_str()));
        match (kind, self) {
            ("key", _) => name.to_string(),
            ("mouse", _) => format!("{name} click"),
            ("scroll", _) => format!("wheel {name}"),
            ("pad", _) => format!("pad {name}"),
            (_, Binding::Axis(a, _)) => {
                let n = AXIS_NAMES.iter().find(|(x, _)| x == a).map_or("?", |p| p.1);
                match n.split_once('_') {
                    Some((side, "trigger")) => format!("{side} trigger"),
                    Some((side, _)) => format!("{side} stick"),
                    None => n.to_string(),
                }
            }
            _ => full,
        }
    }
}

impl std::fmt::Display for Binding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Binding::Key(k) => match KEY_NAMES.iter().find(|(x, _)| *x == k) {
                Some((_, n)) => write!(f, "key:{n}"),
                None => match k {
                    Key::Char(c) => write!(f, "key:{c}"),
                    Key::F(n) => write!(f, "key:f{n}"),
                    _ => write!(f, "key:other"),
                },
            },
            Binding::Mouse(b) => {
                let n = match b {
                    MouseButton::Left => "left",
                    MouseButton::Right => "right",
                    MouseButton::Middle => "middle",
                };
                write!(f, "mouse:{n}")
            }
            Binding::Scroll(up) => write!(f, "scroll:{}", if up { "up" } else { "down" }),
            Binding::Pad(b) => write!(f, "pad:{}", PAD_NAMES.iter().find(|(x, _)| *x == b).map_or("?", |p| p.1)),
            Binding::Axis(a, pos) => write!(
                f,
                "axis:{}{}",
                AXIS_NAMES.iter().find(|(x, _)| *x == a).map_or("?", |p| p.1),
                if pos { '+' } else { '-' }
            ),
        }
    }
}

impl std::str::FromStr for Binding {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let (kind, name) = s.split_once(':').ok_or_else(|| format!("`{s}`: not `kind:name`"))?;
        let bad = || format!("`{s}`: unknown");
        Ok(match kind {
            "key" => {
                if let Some((k, _)) = KEY_NAMES.iter().find(|(_, n)| *n == name) {
                    Binding::Key(*k)
                } else if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
                    Binding::Key(Key::F(n))
                } else {
                    let mut cs = name.chars();
                    match (cs.next(), cs.next()) {
                        (Some(c), None) => Binding::Key(Key::Char(c.to_ascii_lowercase())),
                        _ => return Err(bad()),
                    }
                }
            }
            "mouse" => Binding::Mouse(match name {
                "left" => MouseButton::Left,
                "right" => MouseButton::Right,
                "middle" => MouseButton::Middle,
                _ => return Err(bad()),
            }),
            "scroll" => Binding::Scroll(match name {
                "up" => true,
                "down" => false,
                _ => return Err(bad()),
            }),
            "pad" => Binding::Pad(PAD_NAMES.iter().find(|(_, n)| *n == name).ok_or_else(bad)?.0),
            "axis" => {
                let (n, pos) = match name.strip_suffix('+') {
                    Some(n) => (n, true),
                    None => (name.strip_suffix('-').ok_or_else(bad)?, false),
                };
                Binding::Axis(AXIS_NAMES.iter().find(|(_, x)| *x == n).ok_or_else(bad)?.0, pos)
            }
            _ => return Err(bad()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ae_core::{KeyEvent, Mods, PadEvent, pt};

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Act {
        Jump,
        Left,
        Right,
        Down,
        Up,
        Back,
    }

    fn map() -> InputMap<Act> {
        InputMap::new()
            .action(Act::Jump, "jump")
            .action(Act::Left, "left")
            .action(Act::Right, "right")
            .action(Act::Down, "down")
            .action(Act::Up, "up")
            .action(Act::Back, "back")
            .context("play", false)
            .bind("play", Act::Jump, Binding::Key(Key::Char(' ')))
            .bind("play", Act::Jump, Binding::Pad(PadButton::South))
            .bind("play", Act::Left, Binding::Key(Key::Char('a')))
            .bind("play", Act::Left, Binding::Axis(PadAxis::LeftX, false))
            .bind("play", Act::Right, Binding::Key(Key::Char('d')))
            .bind("play", Act::Right, Binding::Axis(PadAxis::LeftX, true))
            .bind("play", Act::Down, Binding::Key(Key::Char('s')))
            .bind("play", Act::Up, Binding::Key(Key::Char('w')))
            .context("menu", true)
            .bind("menu", Act::Back, Binding::Key(Key::Escape))
    }

    fn ctx() -> Ctx {
        Ctx::new(pt(10, 10), true, "test", crate::PostFx::NONE)
    }

    fn key(k: Key, state: KeyState) -> Event {
        Event::Key(KeyEvent { key: k, mods: Mods::empty(), state })
    }

    fn frame(c: &mut Ctx, mut events: Vec<Event>) {
        c.begin_frame(1.0 / 60.0, &mut events);
    }

    #[test]
    fn keys_and_pads_press_hold_and_release() {
        let mut m = map();
        m.set_active("menu", false);
        let mut c = ctx();
        frame(&mut c, vec![key(Key::Char(' '), KeyState::Pressed)]);
        assert!(m.pressed(&c, Act::Jump) && m.down(&c, Act::Jump));
        frame(&mut c, vec![key(Key::Char(' '), KeyState::Repeat)]);
        assert!(!m.pressed(&c, Act::Jump), "repeats aren't presses");
        assert!(m.down(&c, Act::Jump));
        frame(&mut c, vec![key(Key::Char(' '), KeyState::Released)]);
        assert!(m.released(&c, Act::Jump) && !m.down(&c, Act::Jump));
        // A letter let go with Shift held is still the same key.
        frame(&mut c, vec![key(Key::Char('a'), KeyState::Pressed)]);
        frame(&mut c, vec![key(Key::Char('A'), KeyState::Released)]);
        assert!(m.released(&c, Act::Left) && !m.down(&c, Act::Left));
        frame(&mut c, vec![Event::Pad(PadEvent::Down(PadButton::South))]);
        assert!(m.pressed(&c, Act::Jump), "the pad's south button jumps too");
        // Shifted letters are the same key.
        frame(&mut c, vec![key(Key::Char('A'), KeyState::Pressed)]);
        assert!(m.pressed(&c, Act::Left));
    }

    #[test]
    fn sticks_have_a_dead_zone_and_press_past_a_threshold() {
        let mut m = map();
        m.set_active("menu", false);
        let mut c = ctx();
        frame(&mut c, vec![Event::Pad(PadEvent::Axis(PadAxis::LeftX, 0.15))]);
        assert_eq!(m.value(&c, Act::Right), 0.0, "within the dead zone");
        frame(&mut c, vec![Event::Pad(PadEvent::Axis(PadAxis::LeftX, 0.6))]);
        assert!((m.value(&c, Act::Right) - 0.5).abs() < 1e-5, "(0.6 - 0.2) / 0.8");
        assert!(m.pressed(&c, Act::Right) && !m.pressed(&c, Act::Left));
        frame(&mut c, vec![]);
        assert!(!m.pressed(&c, Act::Right) && m.down(&c, Act::Right), "held, not pressed again");
        frame(&mut c, vec![Event::Pad(PadEvent::Axis(PadAxis::LeftX, -1.0))]);
        assert!(m.released(&c, Act::Right) && m.pressed(&c, Act::Left));
        assert_eq!(m.axis(&c, Act::Left, Act::Right), -1.0);
        // Keys on a diagonal make a direction no longer than a full stick.
        frame(&mut c, vec![Event::Pad(PadEvent::Axis(PadAxis::LeftX, 0.0))]);
        frame(&mut c, vec![key(Key::Char('d'), KeyState::Pressed), key(Key::Char('w'), KeyState::Pressed)]);
        let (x, y) = m.stick(&c, Act::Left, Act::Right, Act::Down, Act::Up);
        assert!(((x * x + y * y).sqrt() - 1.0).abs() < 1e-5 && x > 0.0 && y > 0.0, "{x} {y}");
    }

    #[test]
    fn a_menu_context_blocks_the_game_below() {
        let mut m = map();
        let mut c = ctx();
        frame(&mut c, vec![key(Key::Char(' '), KeyState::Pressed), key(Key::Escape, KeyState::Pressed)]);
        assert!(!m.pressed(&c, Act::Jump), "the menu is on: no jumping");
        assert!(m.pressed(&c, Act::Back));
        m.set_active("menu", false);
        assert!(m.pressed(&c, Act::Jump) && !m.pressed(&c, Act::Back));
    }

    #[test]
    fn rebinding_captures_the_next_input_and_takes_it_from_others() {
        let mut m = map();
        let mut c = ctx();
        frame(&mut c, vec![]);
        assert_eq!(m.capture(&c), None);
        frame(&mut c, vec![key(Key::Char('A'), KeyState::Pressed)]);
        let b = m.capture(&c).unwrap();
        assert_eq!(b, Binding::Key(Key::Char('a')));
        let taken = m.rebind("play", Act::Jump, Some(Binding::Key(Key::Char(' '))), b);
        assert_eq!(taken, [Act::Left], "`a` was left's");
        assert_eq!(m.bindings("play", Act::Jump), [b, Binding::Pad(PadButton::South)]);
        assert_eq!(m.bindings("play", Act::Left), [Binding::Axis(PadAxis::LeftX, false)]);
        // A stick pushed past the threshold is captured as that direction.
        frame(&mut c, vec![Event::Pad(PadEvent::Axis(PadAxis::RightY, -0.9))]);
        assert_eq!(m.capture(&c), Some(Binding::Axis(PadAxis::RightY, false)));
    }

    #[test]
    fn bindings_save_and_load_as_text() {
        let mut m = map();
        m.rebind("play", Act::Jump, Some(Binding::Key(Key::Char(' '))), Binding::Key(Key::F(5)));
        let text = m.save();
        assert!(text.contains("play.jump = key:f5, pad:south\n"), "{text}");
        assert!(text.contains("play.left = key:a, axis:left_x-\n"), "{text}");
        let mut fresh = map();
        fresh.load(&text).unwrap();
        assert_eq!(fresh.save(), text);
        // Every kind of binding reads back as written.
        for b in [
            "key:space",
            "key:q",
            "key:f12",
            "key:pageup",
            "mouse:right",
            "scroll:down",
            "pad:dpad_left",
            "axis:right_trigger+",
            "key:comma",
            "key:hash",
        ] {
            assert_eq!(b.parse::<Binding>().unwrap().to_string(), b);
        }
        // Keys that are part of the text's own syntax save and load back.
        fresh.rebind("play", Act::Back, None, Binding::Key(Key::Char(',')));
        fresh.rebind("play", Act::Back, None, Binding::Key(Key::Char('#')));
        let text = fresh.save();
        let mut again = map();
        again.load(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!(again.bindings("play", Act::Back), [Binding::Key(Key::Char(',')), Binding::Key(Key::Char('#'))]);
        // A wrong line changes nothing.
        let before = fresh.save();
        let e = fresh.load("play.jump = key:x\nplay.fly = key:f").unwrap_err();
        assert!(e.contains("line 2") && e.contains("no such action"), "{e}");
        assert_eq!(fresh.save(), before);
        fresh.load("# mine\nplay.jump = key:x  # x to jump\n").unwrap();
        assert_eq!(fresh.bindings("play", Act::Jump), [Binding::Key(Key::Char('x'))]);
    }

    /// Hints name the key bound, and follow a rebinding.
    #[test]
    fn hints_show_what_is_bound() {
        let mut m = InputMap::new()
            .context("play", false)
            .context("menu", false)
            .bind("play", Act::Jump, Binding::Key(Key::Char(' ')))
            .bind("play", Act::Jump, Binding::Pad(PadButton::South))
            .bind("play", Act::Back, Binding::Mouse(MouseButton::Right))
            .bind("play", Act::Back, Binding::Axis(PadAxis::RightTrigger, true));
        assert_eq!(m.hint("play", Act::Jump, false), "space");
        assert_eq!(m.hint("play", Act::Jump, true), "pad south");
        assert_eq!(m.hint("play", Act::Back, false), "right click");
        assert_eq!(m.hint("play", Act::Back, true), "right trigger");
        m.rebind("play", Act::Jump, Some(Binding::Key(Key::Char(' '))), Binding::Key(Key::Char('j')));
        assert_eq!(m.hint("play", Act::Jump, false), "j");
        assert_eq!(m.hint("menu", Act::Jump, false), "?");
    }
}
