//! Controller state shared by the engine's pad backends.
//!
//! Physical HID enumeration and DualSense features will sit behind [`PadSource`]. The state and
//! merging rules are deterministic so remote play, keyboard mapping and tests can use the same
//! representation.

use std::fmt;
use std::path::{Path, PathBuf};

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

/// A pad source that reads a small `key=value` state file.
///
/// The file is how a headless harness, a second process or a test can drive the engine without
/// a HID device. It is a real backend, not a fixture: the same parser serves an external
/// controller bridge that writes this file.
///
/// ```text
/// connected=1
/// buttons=cross,options
/// left=0.5,-0.25
/// right=0,0
/// lt=0.4
/// rt=0.0
/// ```
#[derive(Clone, Debug)]
pub struct FilePadSource {
    path: PathBuf,
}

impl FilePadSource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl PadSource for FilePadSource {
    fn poll(&mut self, _player: u8) -> Result<Option<PadState>, PadError> {
        let text = std::fs::read_to_string(&self.path).map_err(|error| {
            PadError(format!("cannot read {}: {error}", self.path.display()))
        })?;
        Ok(parse_pad_state(&text))
    }
}

/// Parses the [`FilePadSource`] format. `None` when no recognised key is present, so a missing or
/// empty file is "no pad", not a pad with every button released.
pub fn parse_pad_state(text: &str) -> Option<PadState> {
    let mut state = PadState::default();
    let mut recognised = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "connected" => {
                state.connected = matches!(value, "1" | "true" | "yes");
                recognised = true;
            }
            "buttons" => {
                for name in value.split(',') {
                    if let Some(bit) = button_by_name(name.trim()) {
                        state.buttons |= bit;
                    }
                }
                recognised = true;
            }
            "left" | "right" => {
                let Some(stick) = parse_pair(value) else {
                    continue;
                };
                if key == "left" {
                    state.left_stick = stick;
                } else {
                    state.right_stick = stick;
                }
                recognised = true;
            }
            "lt" | "rt" => {
                let Ok(trigger) = value.parse::<f32>() else {
                    continue;
                };
                if key == "lt" {
                    state.left_trigger = trigger;
                } else {
                    state.right_trigger = trigger;
                }
                recognised = true;
            }
            _ => {}
        }
    }
    recognised.then_some(state.clamp())
}

fn parse_pair(value: &str) -> Option<[f32; 2]> {
    let (x, y) = value.split_once(',')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}

fn button_by_name(name: &str) -> Option<u32> {
    Some(match name.to_ascii_lowercase().as_str() {
        "cross" | "a" => button::CROSS,
        "circle" | "b" => button::CIRCLE,
        "square" | "x" => button::SQUARE,
        "triangle" | "y" => button::TRIANGLE,
        "l1" => button::L1,
        "r1" => button::R1,
        "l2" => button::L2,
        "r2" => button::R2,
        "share" | "back" => button::SHARE,
        "options" | "start" => button::OPTIONS,
        "l3" => button::L3,
        "r3" => button::R3,
        "ps" => button::PS,
        "touchpad" => button::TOUCHPAD,
        _ => return None,
    })
}

/// Several pad backends merged into one. A disconnected source never erases a live one.
#[derive(Default)]
pub struct MergedSource {
    sources: Vec<Box<dyn PadSource>>,
}

impl MergedSource {
    pub fn new(sources: impl IntoIterator<Item = Box<dyn PadSource>>) -> Self {
        Self {
            sources: sources.into_iter().collect(),
        }
    }

    pub fn push(&mut self, source: Box<dyn PadSource>) {
        self.sources.push(source);
    }

    pub fn len(&self) -> usize {
        self.sources.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }
}

impl PadSource for MergedSource {
    fn poll(&mut self, player: u8) -> Result<Option<PadState>, PadError> {
        let mut merged: Option<PadState> = None;
        for source in &mut self.sources {
            if let Some(state) = source.poll(player)? {
                merged = Some(match merged {
                    Some(current) => current.merge(state),
                    None => state,
                });
            }
        }
        Ok(merged)
    }
}

/// The XInput button mask the GDK's gamepad API uses, and its mapping from [`PadState`].
pub mod xbox {
    use super::{button, PadState};

    pub const DPAD_UP: u16 = 0x0001;
    pub const DPAD_DOWN: u16 = 0x0002;
    pub const DPAD_LEFT: u16 = 0x0004;
    pub const DPAD_RIGHT: u16 = 0x0008;
    pub const START: u16 = 0x0010;
    pub const BACK: u16 = 0x0020;
    pub const LEFT_THUMB: u16 = 0x0040;
    pub const RIGHT_THUMB: u16 = 0x0080;
    pub const LEFT_SHOULDER: u16 = 0x0100;
    pub const RIGHT_SHOULDER: u16 = 0x0200;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;

    /// Translates a pad state into the XInput mask. Stick values are not part of the mask.
    pub fn xinput_buttons(state: &PadState) -> u16 {
        let mut mask = 0;
        if state.pressed(button::CROSS) {
            mask |= A;
        }
        if state.pressed(button::CIRCLE) {
            mask |= B;
        }
        if state.pressed(button::SQUARE) {
            mask |= X;
        }
        if state.pressed(button::TRIANGLE) {
            mask |= Y;
        }
        if state.pressed(button::L1) {
            mask |= LEFT_SHOULDER;
        }
        if state.pressed(button::R1) {
            mask |= RIGHT_SHOULDER;
        }
        if state.pressed(button::SHARE) {
            mask |= BACK;
        }
        if state.pressed(button::OPTIONS) {
            mask |= START;
        }
        if state.pressed(button::L3) {
            mask |= LEFT_THUMB;
        }
        if state.pressed(button::R3) {
            mask |= RIGHT_THUMB;
        }
        if state.left_trigger > 0.5 {
            mask |= LEFT_SHOULDER;
        }
        if state.right_trigger > 0.5 {
            mask |= RIGHT_SHOULDER;
        }
        mask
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

    #[test]
    fn parses_a_state_file_and_rejects_an_empty_one() {
        assert_eq!(parse_pad_state(""), None);
        assert_eq!(parse_pad_state("connected=0\n"), Some(PadState::default()));
        let state = parse_pad_state(
            "# a pad\nconnected=1\nbuttons=cross, options\nleft=0.5,-0.25\nlt=0.75\n",
        )
        .expect("pad");
        assert!(state.connected);
        assert!(state.pressed(button::CROSS));
        assert!(state.pressed(button::OPTIONS));
        assert_eq!(state.left_stick, [0.5, -0.25]);
        assert_eq!(state.left_trigger, 0.75);
    }

    #[test]
    fn polls_a_real_state_file() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "elvora-pad-{}-{stamp}.txt",
            std::process::id()
        ));
        std::fs::write(&path, "connected=1\nbuttons=triangle\nright=0.9,0\n").expect("write");
        let mut source = FilePadSource::new(&path);
        let state = source.poll(0).expect("poll").expect("pad");
        assert!(state.pressed(button::TRIANGLE));
        assert_eq!(state.right_stick, [0.9, 0.0]);

        std::fs::remove_file(&path).expect("cleanup");
        assert!(source.poll(0).is_err(), "a missing file must be an error");
    }

    #[test]
    fn merges_sources_and_maps_to_xinput() {
        let a = MenuSource(Some(PadState {
            buttons: button::CROSS,
            connected: true,
            ..PadState::default()
        }));
        let b = MenuSource(Some(PadState {
            buttons: button::OPTIONS,
            left_trigger: 1.0,
            ..PadState::default()
        }));
        let sources: Vec<Box<dyn PadSource>> = vec![Box::new(a), Box::new(b)];
        let mut merged = MergedSource::new(sources);
        assert_eq!(merged.len(), 2);
        let state = merged.poll(0).expect("poll").expect("pad");
        assert!(state.pressed(button::CROSS));
        assert!(state.pressed(button::OPTIONS));
        let mask = xbox::xinput_buttons(&state);
        assert_eq!(mask & xbox::A, xbox::A);
        assert_eq!(mask & xbox::START, xbox::START);
        assert_eq!(mask & xbox::LEFT_SHOULDER, xbox::LEFT_SHOULDER);
        assert_eq!(mask & xbox::Y, 0);
    }

    struct MenuSource(Option<PadState>);

    impl PadSource for MenuSource {
        fn poll(&mut self, _player: u8) -> Result<Option<PadState>, PadError> {
            Ok(self.0)
        }
    }
}
