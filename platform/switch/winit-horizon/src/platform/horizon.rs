//! Switch controller samples and the bindings consumed by Horizon's event loop.
use std::fmt;

pub use crate::platform_impl::{CameraPan, TouchPan};

pub const BUTTONS: &[(u8, &str)] = &[
    (0, "A"),
    (1, "B"),
    (2, "X"),
    (3, "Y"),
    (4, "L Stick"),
    (5, "R Stick"),
    (6, "L"),
    (7, "R"),
    (8, "ZL"),
    (9, "ZR"),
    (10, "+"),
    (11, "−"),
    (12, "←"),
    (13, "↑"),
    (14, "→"),
    (15, "↓"),
    (24, "Left SL"),
    (25, "Left SR"),
    (26, "Right SL"),
    (27, "Right SR"),
];

pub const BUTTON_MASK: u64 = 0x0f00_ffff;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadSample {
    pub held: u64,
    pub sticks: [[i32; 2]; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub trigger: u8,
    pub prefix: Option<u8>,
}

impl Chord {
    pub const fn new(trigger: u8, prefix: Option<u8>) -> Self {
        Self { trigger, prefix }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let (prefix, trigger) = match value.split_once('+') {
            Some((prefix, trigger)) => (Some(prefix.parse().ok()?), trigger.parse().ok()?),
            None => (None, value.parse().ok()?),
        };
        let exists = |id| BUTTONS.iter().any(|button| button.0 == id);
        if !exists(trigger) || prefix.is_some_and(|id| !exists(id) || id == trigger) {
            return None;
        }
        Some(Self::new(trigger, prefix))
    }

    pub fn profile_value(self) -> String {
        match self.prefix {
            Some(prefix) => format!("{prefix}+{}", self.trigger),
            None => self.trigger.to_string(),
        }
    }

    fn held(self, buttons: u64) -> bool {
        buttons & (1 << self.trigger) != 0
            && self
                .prefix
                .is_none_or(|prefix| buttons & (1 << prefix) != 0)
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = |id| {
            BUTTONS
                .iter()
                .find(|button| button.0 == id)
                .map_or("?", |b| b.1)
        };
        if let Some(prefix) = self.prefix {
            write!(f, "{} + ", name(prefix))?;
        }
        f.write_str(name(self.trigger))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Key(u16),
    Click(u32),
    Speed,
}

#[derive(Clone, Copy, Debug)]
pub struct Action {
    pub key: &'static str,
    pub default: Chord,
    pub output: Output,
}

const fn action(key: &'static str, trigger: u8, prefix: Option<u8>, output: Output) -> Action {
    Action {
        key,
        default: Chord::new(trigger, prefix),
        output,
    }
}

// Chords win over a single action on their trigger. When two prefixes are
// held, the first matching chord wins. Keep create, select, scatter/guard in
// this order so the default retains the same simultaneous-button behavior.
pub const ACTIONS: [Action; 22] = [
    action("Create1", 0, Some(8), Output::Key(108)),
    action("Create2", 1, Some(8), Output::Key(109)),
    action("Create3", 2, Some(8), Output::Key(110)),
    action("Create4", 3, Some(8), Output::Key(111)),
    action("Select1", 0, Some(9), Output::Key(112)),
    action("Select2", 1, Some(9), Output::Key(113)),
    action("Select3", 2, Some(9), Output::Key(114)),
    action("Select4", 3, Some(9), Output::Key(115)),
    action("Scatter", 2, Some(7), Output::Key(106)),
    action("Guard", 3, Some(7), Output::Key(107)),
    action("LeftClick", 0, None, Output::Click(1)),
    action("RightClick", 1, None, Output::Click(2)),
    action("Sell", 2, None, Output::Key(104)),
    action("Repair", 3, None, Output::Key(105)),
    action("SpeedAndShift", 6, None, Output::Speed),
    action("ForceCommand", 7, None, Output::Key(224)),
    action("Menu", 10, None, Output::Key(41)),
    action("Options", 11, None, Output::Key(67)),
    action("TypeSelect", 12, None, Output::Key(73)),
    action("Deploy", 13, None, Output::Key(72)),
    action("AreaGuard", 14, None, Output::Key(107)),
    action("Planning", 15, None, Output::Key(83)),
];

pub const MAX_DEAD_ZONE: u8 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadSettings {
    bindings: [Chord; ACTIONS.len()],
    pub dead_zones: [u8; 2],
}

impl Default for PadSettings {
    fn default() -> Self {
        Self {
            bindings: ACTIONS.map(|action| action.default),
            dead_zones: [15; 2],
        }
    }
}

impl PadSettings {
    pub fn binding(&self, action: usize) -> Chord {
        self.bindings[action]
    }

    /// Exchange the previous owner on collision. An unordered physical pair
    /// has one owner even when it was recorded in the opposite order.
    pub fn bind(&mut self, action: usize, chord: Chord) -> Option<usize> {
        let conflict = self
            .bindings
            .iter()
            .enumerate()
            .find_map(|(index, current)| {
                (index != action
                    && (*current == chord
                        || (current.prefix == Some(chord.trigger)
                            && chord.prefix == Some(current.trigger))))
                .then_some(index)
            });
        if let Some(index) = conflict {
            self.bindings[index] = self.bindings[action];
        }
        self.bindings[action] = chord;
        conflict
    }

    /// Apply saved rows together so parsing a valid swap never swaps twice.
    /// Invalid or duplicate rows fall back through the normal conflict rule.
    pub fn from_profile(bindings: [Option<Chord>; ACTIONS.len()], dead_zones: [u8; 2]) -> Self {
        let mut settings = Self::default();
        for (index, chord) in bindings.into_iter().enumerate() {
            if let Some(chord) = chord {
                settings.bind(index, chord);
            }
        }
        settings.dead_zones = dead_zones.map(|value| value.min(MAX_DEAD_ZONE));
        settings
    }

    pub fn filter(&self, stick: usize, value: i32) -> f64 {
        let axis = (f64::from(value) / 32767.0).clamp(-1.0, 1.0);
        let dead = f64::from(self.dead_zones[stick].min(MAX_DEAD_ZONE)) / 100.0;
        axis.signum() * ((axis.abs() - dead).max(0.0) / (1.0 - dead))
    }

    pub(crate) fn resolve(&self, held: u64) -> impl Iterator<Item = Output> + '_ {
        // Select the first held chord for each trigger, then fill in remaining
        // triggers with their single-button mappings.
        let mut used = 0;
        [true, false]
            .into_iter()
            .flat_map(move |chorded| {
                self.bindings
                    .iter()
                    .zip(ACTIONS)
                    .filter_map(move |(chord, action)| {
                        (chord.prefix.is_some() == chorded && chord.held(held))
                            .then_some((chord.trigger, action.output))
                    })
            })
            .filter_map(move |(trigger, output)| {
                let mask = 1 << trigger;
                if used & mask != 0 {
                    return None;
                }
                used |= mask;
                Some(output)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remapped_chord_and_swapped_button_drive_runtime_outputs() {
        let mut settings = PadSettings::default();
        assert_eq!(settings.bind(10, Chord::new(13, None)), Some(19));
        assert_eq!(
            settings.resolve(1 << 13).collect::<Vec<_>>(),
            [Output::Click(1)]
        );
        assert_eq!(settings.resolve(1).collect::<Vec<_>>(), [Output::Key(72)]);
        assert_eq!(
            settings.resolve(1 | (1 << 8)).collect::<Vec<_>>(),
            [Output::Key(108)]
        );
        let saved = settings
            .bindings
            .map(|chord| Chord::parse(&chord.profile_value()));
        assert_eq!(PadSettings::from_profile(saved, [15, 15]), settings);
    }

    #[test]
    fn independently_filters_drift_at_the_configured_boundary() {
        let settings = PadSettings::from_profile([None; ACTIONS.len()], [0, 30]);
        assert!(settings.filter(0, 8000) > 0.0);
        assert_eq!(settings.filter(1, 8000), 0.0);
        assert_eq!(settings.filter(1, -32768), -1.0);
    }
}
