//! Controller state shared by the engine's pad backends.
//!
//! Physical HID enumeration and DualSense features will sit behind [`PadSource`]. The state and
//! merging rules are deterministic so remote play, keyboard mapping and tests can use the same
//! representation.

use std::fmt;

pub mod button {
    pub const CROSS: u32 = 1 << 0;
    pub const CIRCLE: u32 = 1 << 1;
    pub const SQUARE: u32 = 1 << 2;
    pub const TRIANGLE: u32 = 1 << 3;
    pub const L1: u32 = 1 << 4;
    pub const R1: u32 = 1 << 5;
    pub const L2: u32 = 1 << 6;
    pub const R2: u32 = 1 << 7;
    pub const SHARE: u32 = 1 << 8;
    pub const OPTIONS: u32 = 1 << 9;
    pub const L3: u32 = 1 << 10;
    pub const R3: u32 = 1 << 11;
    pub const PS: u32 = 1 << 12;
    pub const TOUCHPAD: u32 = 1 << 13;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    pub buttons: u32,
    pub left_stick: [f32; 2],
    pub right_stick: [f32; 2],
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadError(String);

impl fmt::Display for PadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PadError {}

/// A source of pad samples. A backend may be HID, keyboard, or a remote-pad protocol.
pub trait PadSource {
    fn poll(&mut self, player: u8) -> Result<Option<PadState>, PadError>;
}

impl PadState {
    pub fn pressed(&self, button: u32) -> bool {
        self.buttons & button != 0
    }

    /// Merges two sources without letting a disconnected source erase a live one. Buttons are
    /// ORed, triggers take the stronger value, and each stick takes the larger magnitude.
    pub fn merge(self, other: Self) -> Self {
        Self {
            buttons: self.buttons | other.buttons,
            left_stick: stronger_stick(self.left_stick, other.left_stick),
            right_stick: stronger_stick(self.right_stick, other.right_stick),
            left_trigger: self.left_trigger.max(other.left_trigger),
            right_trigger: self.right_trigger.max(other.right_trigger),
            connected: self.connected || other.connected,
        }
    }

    pub fn clamp(mut self) -> Self {
        self.left_stick = clamp_stick(self.left_stick);
        self.right_stick = clamp_stick(self.right_stick);
        self.left_trigger = self.left_trigger.clamp(0.0, 1.0);
        self.right_trigger = self.right_trigger.clamp(0.0, 1.0);
        self
    }
}

fn clamp_stick(stick: [f32; 2]) -> [f32; 2] {
    let length = (stick[0] * stick[0] + stick[1] * stick[1]).sqrt();
    if length > 1.0 {
        [stick[0] / length, stick[1] / length]
    } else {
        stick
    }
}

fn stronger_stick(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    if a[0] * a[0] + a[1] * a[1] >= b[0] * b[0] + b[1] * b[1] {
        a
    } else {
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_buttons_and_sticks() {
        let a = PadState {
            buttons: button::CROSS,
            left_stick: [0.2, 0.0],
            connected: true,
            ..PadState::default()
        };
        let b = PadState {
            buttons: button::OPTIONS,
            left_stick: [0.0, 0.8],
            ..PadState::default()
        };
        let merged = a.merge(b);
        assert!(merged.pressed(button::CROSS));
        assert!(merged.pressed(button::OPTIONS));
        assert_eq!(merged.left_stick, [0.0, 0.8]);
        assert!(merged.connected);
    }

    #[test]
    fn clamps_sticks_to_the_unit_circle() {
        let state = PadState {
            left_stick: [3.0, 4.0],
            ..PadState::default()
        }
        .clamp();
        let length = (state.left_stick[0].powi(2) + state.left_stick[1].powi(2)).sqrt();
        assert!((length - 1.0).abs() < 1e-6);
    }
}
