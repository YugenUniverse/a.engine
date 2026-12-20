//! What the player can do and the keys, buttons and sticks for it
//! (rebindable, kept in the config folder).

use super::*;

/// What the player can do (bound to keys, mouse and gamepad in
/// `controls()`; rebound on the controls screen, `k`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Forward,
    Back,
    Left,
    Right,
    Jump,
    Attack,
    Talk,
    LookLeft,
    LookRight,
    LookUp,
    LookDown,
    ZoomIn,
    ZoomOut,
    Trail,
    Pause,
    View,
    Controls,
    Journal,
    Menu,
    Quit,
    // The controls screen.
    MenuUp,
    MenuDown,
    MenuPick,
    MenuBack,
    MenuReset,
}

/// The actions the controls screen lists (rebindable).
pub(crate) const PLAY_ACTS: [Act; 20] = [
    Act::Forward,
    Act::Back,
    Act::Left,
    Act::Right,
    Act::Jump,
    Act::Attack,
    Act::Talk,
    Act::LookLeft,
    Act::LookRight,
    Act::LookUp,
    Act::LookDown,
    Act::ZoomIn,
    Act::ZoomOut,
    Act::Trail,
    Act::Pause,
    Act::View,
    Act::Controls,
    Act::Journal,
    Act::Menu,
    Act::Quit,
];

/// The default bindings: keyboard and mouse, and a gamepad (left stick
/// walks, right stick looks).
pub(crate) fn controls() -> InputMap<Act> {
    use Binding::{Axis, Key as K, Mouse, Pad, Scroll};
    let c = |ch| K(Key::Char(ch));
    let play = [
        (Act::Forward, vec![c('w'), K(Key::Up), Axis(PadAxis::LeftY, true)]),
        (Act::Back, vec![c('s'), K(Key::Down), Axis(PadAxis::LeftY, false)]),
        (Act::Left, vec![c('a'), K(Key::Left), Axis(PadAxis::LeftX, false)]),
        (Act::Right, vec![c('d'), K(Key::Right), Axis(PadAxis::LeftX, true)]),
        (Act::Jump, vec![c(' '), Pad(PadButton::South)]),
        (Act::Attack, vec![c('e'), Mouse(aengine::core::MouseButton::Right), Pad(PadButton::West)]),
        (Act::Talk, vec![c('t'), K(Key::Enter), Pad(PadButton::East)]),
        (Act::LookLeft, vec![c('z'), Axis(PadAxis::RightX, false)]),
        (Act::LookRight, vec![c('x'), Axis(PadAxis::RightX, true)]),
        (Act::LookUp, vec![Axis(PadAxis::RightY, true)]),
        (Act::LookDown, vec![Axis(PadAxis::RightY, false)]),
        (Act::ZoomIn, vec![Scroll(true), Pad(PadButton::RightBumper)]),
        (Act::ZoomOut, vec![Scroll(false), Pad(PadButton::LeftBumper)]),
        (Act::Trail, vec![c('o'), Pad(PadButton::North)]),
        (Act::Pause, vec![c('p')]),
        (Act::View, vec![c('v'), Pad(PadButton::RightStick)]),
        (Act::Controls, vec![c('k')]),
        (Act::Journal, vec![c('j'), Pad(PadButton::Select)]),
        (Act::Menu, vec![K(Key::Escape), Pad(PadButton::Start)]),
        (Act::Quit, vec![c('q')]),
    ];
    let menu = [
        (Act::MenuUp, vec![K(Key::Up), c('w'), Pad(PadButton::DPadUp), Axis(PadAxis::LeftY, true)]),
        (Act::MenuDown, vec![K(Key::Down), c('s'), Pad(PadButton::DPadDown), Axis(PadAxis::LeftY, false)]),
        (Act::MenuPick, vec![K(Key::Enter), Pad(PadButton::South), Mouse(aengine::core::MouseButton::Left)]),
        (Act::MenuBack, vec![K(Key::Escape), c('k'), Pad(PadButton::East), Pad(PadButton::Select)]),
        (Act::MenuReset, vec![K(Key::Delete), K(Key::Backspace), Pad(PadButton::West)]),
    ];
    let names = [
        (Act::Forward, "walk forward"),
        (Act::Back, "walk back"),
        (Act::Left, "walk left"),
        (Act::Right, "walk right"),
        (Act::Jump, "jump"),
        (Act::Attack, "swing the lantern"),
        (Act::Talk, "talk"),
        (Act::LookLeft, "look left"),
        (Act::LookRight, "look right"),
        (Act::LookUp, "look up"),
        (Act::LookDown, "look down"),
        (Act::ZoomIn, "zoom in"),
        (Act::ZoomOut, "zoom out"),
        (Act::Trail, "walk the trail"),
        (Act::Pause, "pause"),
        (Act::View, "change view"),
        (Act::Controls, "controls"),
        (Act::Journal, "journal"),
        (Act::Menu, "menu"),
        (Act::Quit, "quit"),
        (Act::MenuUp, "menu_up"),
        (Act::MenuDown, "menu_down"),
        (Act::MenuPick, "menu_pick"),
        (Act::MenuBack, "menu_back"),
        (Act::MenuReset, "menu_reset"),
    ];
    let mut m = InputMap::new();
    for (a, n) in names {
        m = m.action(a, &n.replace(' ', "_"));
    }
    m = m.context("play", false).context("menu", true).context("talk", true);
    for (a, bs) in play {
        for b in bs {
            m = m.bind("play", a, b);
        }
    }
    for (a, bs) in menu {
        for b in bs {
            m = m.bind("menu", a, b);
        }
    }
    // Talking: up and down through the choices, on, away.
    let talk = [
        (Act::MenuUp, vec![K(Key::Up), c('w'), Pad(PadButton::DPadUp), Axis(PadAxis::LeftY, true)]),
        (Act::MenuDown, vec![K(Key::Down), c('s'), Pad(PadButton::DPadDown), Axis(PadAxis::LeftY, false)]),
        (
            Act::MenuPick,
            vec![K(Key::Enter), c(' '), c('t'), c('e'), Pad(PadButton::South), Mouse(aengine::core::MouseButton::Left)],
        ),
        (Act::MenuBack, vec![K(Key::Escape), Pad(PadButton::East)]),
    ];
    for (a, bs) in talk {
        for b in bs {
            m = m.bind("talk", a, b);
        }
    }
    m.set_active("menu", false);
    m.set_active("talk", false);
    m
}

/// Where rebound controls are kept between runs.
pub(crate) fn controls_file() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None; // (tests leave the player's controls alone)
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    Some(base.join("aengine").join("night_garden.keys"))
}
