//! Backend-independent input events.

use crate::geom::Point;

/// A keyboard key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A printable character, as typed (`'a'`, `'A'`, `'?'`).
    Char(char),
    /// Enter (Return).
    Enter,
    /// Escape.
    Escape,
    /// Backspace.
    Backspace,
    /// Tab.
    Tab,
    /// Shift-tab.
    BackTab,
    /// Arrow up.
    Up,
    /// Arrow down.
    Down,
    /// Arrow left.
    Left,
    /// Arrow right.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Insert.
    Insert,
    /// Delete.
    Delete,
    /// A function key: `F(1)` is F1.
    F(u8),
    /// A key the engine does not name.
    Other,
}

bitflags::bitflags! {
    /// Modifier keys held during an event.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Mods: u8 {
        /// Shift.
        const SHIFT = 1 << 0;
        /// Control.
        const CTRL  = 1 << 1;
        /// Alt (Option).
        const ALT   = 1 << 2;
        /// The system key (Windows, Command).
        const SUPER = 1 << 3;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
/// What a key did.
pub enum KeyState {
    /// Went down.
    Pressed,
    /// The OS auto-repeat while a key is held.
    Repeat,
    /// Only reported by backends where `supports_key_release()` is true.
    Released,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
/// A key going down, repeating or coming up.
pub struct KeyEvent {
    /// Which key.
    pub key: Key,
    /// Modifiers held.
    pub mods: Mods,
    /// What it did.
    pub state: KeyState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
/// A mouse button.
pub enum MouseButton {
    /// The left button.
    Left,
    /// The right button.
    Right,
    /// The middle button (the wheel).
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
/// What the mouse did.
pub enum MouseKind {
    /// A button went down.
    Down(MouseButton),
    /// A button came up.
    Up(MouseButton),
    /// Moved with a button held.
    Drag(MouseButton),
    /// Moved, no button held.
    Move,
    /// The wheel turned up (away from you).
    ScrollUp,
    /// The wheel turned down.
    ScrollDown,
}

/// A mouse event. `pos` is in grid cells, and can be outside the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MouseEvent {
    /// The cell under the pointer.
    pub pos: Point,
    /// What happened.
    pub kind: MouseKind,
    /// Modifiers held.
    pub mods: Mods,
}

/// A gamepad button, by position (South is A on an Xbox pad, Cross on a
/// PlayStation one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadButton {
    /// Bottom face button (A, Cross).
    South,
    /// Right face button (B, Circle).
    East,
    /// Left face button (X, Square).
    West,
    /// Top face button (Y, Triangle).
    North,
    /// Left shoulder button.
    LeftBumper,
    /// Right shoulder button.
    RightBumper,
    /// Left trigger, as a button.
    LeftTrigger,
    /// Right trigger, as a button.
    RightTrigger,
    /// Select (Back, View, Share).
    Select,
    /// Start (Menu, Options).
    Start,
    /// Left stick pressed in.
    LeftStick,
    /// Right stick pressed in.
    RightStick,
    /// D-pad up.
    DPadUp,
    /// D-pad down.
    DPadDown,
    /// D-pad left.
    DPadLeft,
    /// D-pad right.
    DPadRight,
}

/// A gamepad axis: sticks from -1 to 1 (right and up positive), triggers
/// from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadAxis {
    /// Left stick, across.
    LeftX,
    /// Left stick, up and down.
    LeftY,
    /// Right stick, across.
    RightX,
    /// Right stick, up and down.
    RightY,
    /// Left trigger.
    LeftTrigger,
    /// Right trigger.
    RightTrigger,
}

impl PadAxis {
    /// Every axis, in `index` order.
    pub const ALL: [PadAxis; 6] =
        [PadAxis::LeftX, PadAxis::LeftY, PadAxis::RightX, PadAxis::RightY, PadAxis::LeftTrigger, PadAxis::RightTrigger];

    /// Its place in `ALL`.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// A gamepad event (from any connected pad).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadEvent {
    /// A button went down.
    Down(PadButton),
    /// A button came up.
    Up(PadButton),
    /// An axis moved, to this value.
    Axis(PadAxis, f32),
    /// A pad was connected (true) or disconnected.
    Connected(bool),
}

#[derive(Clone, Debug, PartialEq)]
/// Something that happened: input, a resize, focus, a paste.
pub enum Event {
    /// A key.
    Key(KeyEvent),
    /// The mouse.
    Mouse(MouseEvent),
    /// A gamepad.
    Pad(PadEvent),
    /// The output area changed size (terminal columns/rows or window cells).
    Resize {
        /// Columns now.
        cols: i32,
        /// Rows now.
        rows: i32,
    },
    /// The window gained (true) or lost focus.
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

    /// Shorthand for a plain key release (scripted input).
    pub fn release(key: Key) -> Event {
        Event::Key(KeyEvent { key, mods: Mods::empty(), state: KeyState::Released })
    }
}
