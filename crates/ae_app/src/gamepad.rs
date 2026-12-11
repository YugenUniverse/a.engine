//! Gamepads (gilrs, with the `gamepad` feature): their events as
//! [`PadEvent`]s in the frame's input.

use ae_core::{Event, PadAxis, PadButton, PadEvent};

#[cfg(feature = "gamepad")]
pub(crate) struct Pads(Option<gilrs::Gilrs>, u32);

#[cfg(feature = "gamepad")]
impl Pads {
    /// Without gamepad support on this system, no pads (and no error).
    pub(crate) fn new() -> Self {
        // (Headless runs and tests stay deterministic: no pads.)
        if std::env::var_os("AE_HEADLESS").is_some() || std::env::var_os("AE_NO_GAMEPAD").is_some() {
            return Pads(None, 0);
        }
        let g = gilrs::Gilrs::new().ok();
        // Pads already plugged in are reported as connecting on the first poll.
        let already = g.as_ref().map_or(0, |g| g.gamepads().count() as u32);
        Pads(g, already)
    }

    pub(crate) fn poll(&mut self, out: &mut Vec<Event>) {
        let Some(g) = &mut self.0 else { return };
        for _ in 0..std::mem::take(&mut self.1) {
            out.push(Event::Pad(PadEvent::Connected(true)));
        }
        while let Some(gilrs::Event { event, .. }) = g.next_event() {
            use gilrs::EventType as E;
            let e = match event {
                E::ButtonPressed(b, _) => button(b).map(PadEvent::Down),
                E::ButtonReleased(b, _) => button(b).map(PadEvent::Up),
                E::ButtonChanged(gilrs::Button::LeftTrigger2, v, _) => Some(PadEvent::Axis(PadAxis::LeftTrigger, v)),
                E::ButtonChanged(gilrs::Button::RightTrigger2, v, _) => Some(PadEvent::Axis(PadAxis::RightTrigger, v)),
                E::AxisChanged(a, v, _) => axis(a).map(|a| PadEvent::Axis(a, v)),
                E::Connected => Some(PadEvent::Connected(true)),
                E::Disconnected => Some(PadEvent::Connected(false)),
                _ => None,
            };
            out.extend(e.map(Event::Pad));
        }
    }
}

#[cfg(feature = "gamepad")]
fn button(b: gilrs::Button) -> Option<PadButton> {
    use gilrs::Button as B;
    Some(match b {
        B::South => PadButton::South,
        B::East => PadButton::East,
        B::West => PadButton::West,
        B::North => PadButton::North,
        B::LeftTrigger => PadButton::LeftBumper,
        B::RightTrigger => PadButton::RightBumper,
        B::LeftTrigger2 => PadButton::LeftTrigger,
        B::RightTrigger2 => PadButton::RightTrigger,
        B::Select => PadButton::Select,
        B::Start => PadButton::Start,
        B::LeftThumb => PadButton::LeftStick,
        B::RightThumb => PadButton::RightStick,
        B::DPadUp => PadButton::DPadUp,
        B::DPadDown => PadButton::DPadDown,
        B::DPadLeft => PadButton::DPadLeft,
        B::DPadRight => PadButton::DPadRight,
        _ => return None,
    })
}

#[cfg(feature = "gamepad")]
fn axis(a: gilrs::Axis) -> Option<PadAxis> {
    use gilrs::Axis as A;
    Some(match a {
        A::LeftStickX => PadAxis::LeftX,
        A::LeftStickY => PadAxis::LeftY,
        A::RightStickX => PadAxis::RightX,
        A::RightStickY => PadAxis::RightY,
        A::LeftZ => PadAxis::LeftTrigger,
        A::RightZ => PadAxis::RightTrigger,
        _ => return None,
    })
}

#[cfg(not(feature = "gamepad"))]
pub(crate) struct Pads;

#[cfg(not(feature = "gamepad"))]
impl Pads {
    pub(crate) fn new() -> Self {
        Pads
    }

    pub(crate) fn poll(&mut self, _out: &mut Vec<Event>) {
        let _ = (PadAxis::LeftX, PadButton::South, PadEvent::Connected(false));
    }
}
