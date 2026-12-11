//! Backend-independent input events.

use crate::geom::Point;

/// A keyboard key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A printable character, as typed (`'a'`, `'A'`, `'?'`).
    Char(char),
    Enter,
    Escape,
    Backspace,
    Tab,
    BackTab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    F(u8),
    /// A key the engine does not name.
    Other,
}

bitflags::bitflags! {
    /// Modifier keys held during an event.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Mods: u8 {
        const SHIFT = 1 << 0;
        const CTRL  = 1 << 1;
        const ALT   = 1 << 2;
        const SUPER = 1 << 3;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyState {
    Pressed,
    /// The OS auto-repeat while a key is held.
    Repeat,
    /// Only reported by backends where `supports_key_release()` is true.
    Released,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyEvent {
    pub key: Key,
    pub mods: Mods,
    pub state: KeyState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseKind {
    Down(MouseButton),
    Up(MouseButton),
    Drag(MouseButton),
    Move,
    ScrollUp,
    ScrollDown,
}

/// A mouse event. `pos` is in grid cells, and can be outside the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MouseEvent {
    pub pos: Point,
    pub kind: MouseKind,
    pub mods: Mods,
}

/// A gamepad button, by position (South is A on an Xbox pad, Cross on a
/// PlayStation one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadButton {
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    Select,
    Start,
    LeftStick,
    RightStick,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}

/// A gamepad axis: sticks from -1 to 1 (right and up positive), triggers
/// from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

impl PadAxis {
    pub const ALL: [PadAxis; 6] =
        [PadAxis::LeftX, PadAxis::LeftY, PadAxis::RightX, PadAxis::RightY, PadAxis::LeftTrigger, PadAxis::RightTrigger];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// A gamepad event (from any connected pad).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadEvent {
    Down(PadButton),
    Up(PadButton),
    Axis(PadAxis, f32),
    Connected(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Key(KeyEvent),
    Mouse(MouseEvent),
    Pad(PadEvent),
    /// The output area changed size (terminal columns/rows or window cells).
    Resize {
        cols: i32,
        rows: i32,
    },
    Focus(bool),
    /// Pasted text.
    Paste(String),
    /// The window was closed or the user asked to quit (Ctrl+C).
    Quit,
}

impl Event {
    /// Shorthand for a plain key press (used by scripted/headless input).
    pub fn press(key: Key) -> Event {
        Event::Key(KeyEvent { key, mods: Mods::empty(), state: KeyState::Pressed })
    }
}
