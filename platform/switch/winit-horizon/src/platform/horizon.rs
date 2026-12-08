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
    /// Saved value for an action the player deliberately left unbound.
    pub const PROFILE_UNBOUND: &'static str = "none";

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

    /// Three-state profile parse: `None` keeps the factory default, while
    /// `Some(None)` is an explicit unbind written by the settings page.
    pub fn parse_profile(value: &str) -> Option<Option<Self>> {
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        if value.eq_ignore_ascii_case(Self::PROFILE_UNBOUND) {
            return Some(None);
        }
        Self::parse(value).map(Some)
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
    /// In-game hotkey command, named by its stable catalog `ini_name`. The app
    /// dispatches these through the same path as a keyboard hotkey.
    Command(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Action {
    pub key: &'static str,
    pub default: Option<Chord>,
    pub output: Output,
}

const fn action(key: &'static str, trigger: u8, prefix: Option<u8>, output: Output) -> Action {
    Action {
        key,
        default: Some(Chord::new(trigger, prefix)),
        output,
    }
}

const fn command(key: &'static str) -> Action {
    Action {
        key,
        default: None,
        output: Output::Command(key),
    }
}

// Chords win over a single action on their trigger. When two prefixes are
// held, the first matching chord wins. Keep create, select, scatter/guard in
// this order so the default retains the same simultaneous-button behavior.
//
// The retail actions keep their factory chords. The extra command rows start
// unbound and share the catalog's `ini_name`, so the settings page and the
// VERA.INI section can name them without depending on table order.
pub const ACTIONS: [Action; 103] = [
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
    // Camera bookmarks and view control.
    command("Follow"),
    command("View1"),
    command("View2"),
    command("View3"),
    command("View4"),
    command("SetView1"),
    command("SetView2"),
    command("SetView3"),
    command("SetView4"),
    command("CenterBase"),
    command("CenterView"),
    command("CenterOnRadarEvent"),
    // Sidebar and tabs.
    command("SidebarUp"),
    command("SidebarDown"),
    command("StructureTab"),
    command("DefenseTab"),
    command("UnitTab"),
    command("InfantryTab"),
    // Unit selection and orders.
    command("StopObject"),
    command("AllToCheer"),
    command("PreviousObject"),
    command("NextObject"),
    command("CombatantSelect"),
    command("HealthNav"),
    command("VeterancyNav"),
    command("ToggleAlliance"),
    command("PlaceBeacon"),
    // Control groups beyond the four chorded factory slots.
    command("TeamCreate_5"),
    command("TeamCreate_6"),
    command("TeamCreate_7"),
    command("TeamCreate_8"),
    command("TeamCreate_9"),
    command("TeamCreate_10"),
    command("TeamSelect_5"),
    command("TeamSelect_6"),
    command("TeamSelect_7"),
    command("TeamSelect_8"),
    command("TeamSelect_9"),
    command("TeamSelect_10"),
    command("TeamAddSelect_1"),
    command("TeamAddSelect_2"),
    command("TeamAddSelect_3"),
    command("TeamAddSelect_4"),
    command("TeamAddSelect_5"),
    command("TeamAddSelect_6"),
    command("TeamAddSelect_7"),
    command("TeamAddSelect_8"),
    command("TeamAddSelect_9"),
    command("TeamAddSelect_10"),
    command("TeamCenter_1"),
    command("TeamCenter_2"),
    command("TeamCenter_3"),
    command("TeamCenter_4"),
    command("TeamCenter_5"),
    command("TeamCenter_6"),
    command("TeamCenter_7"),
    command("TeamCenter_8"),
    command("TeamCenter_9"),
    command("TeamCenter_10"),
    // Taunts.
    command("Taunt_1"),
    command("Taunt_2"),
    command("Taunt_3"),
    command("Taunt_4"),
    command("Taunt_5"),
    command("Taunt_6"),
    command("Taunt_7"),
    command("Taunt_8"),
    // VERA conveniences.
    command("SuperweaponTimers"),
    command("GuardZone"),
    command("Ferry"),
    command("FormationLock"),
    command("RotatePrimary"),
    command("ConvenienceHelp"),
    command("ToggleHdArt"),
    command("RelationColors"),
    command("TeamColours"),
    command("AutoLoad"),
    // Ares enhancements (only take effect when Ares is active).
    command("TogglePower"),
    command("FPSCounter"),
    // Remaining retail actions.
    command("Delete"),
    command("ScreenCapture"),
];

pub const MAX_DEAD_ZONE: u8 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadSettings {
    bindings: [Option<Chord>; ACTIONS.len()],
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
    pub fn binding(&self, action: usize) -> Option<Chord> {
        self.bindings[action]
    }

    /// Take the chord for `action`, clearing whoever held it before. An
    /// unordered physical pair has one owner even when it was recorded in the
    /// opposite order. Returns the displaced action so the page can warn.
    pub fn bind(&mut self, action: usize, chord: Chord) -> Option<usize> {
        let conflict = self
            .bindings
            .iter()
            .enumerate()
            .find_map(|(index, current)| {
                (index != action
                    && current.is_some_and(|current| {
                        current == chord
                            || (current.prefix == Some(chord.trigger)
                                && chord.prefix == Some(current.trigger))
                    }))
                .then_some(index)
            });
        if let Some(index) = conflict {
            self.bindings[index] = None;
        }
        self.bindings[action] = Some(chord);
        conflict
    }

    pub fn unbind(&mut self, action: usize) {
        self.bindings[action] = None;
    }

    /// Apply saved rows together so parsing a valid displacement never clears
    /// twice. `None` keeps the factory default, `Some(None)` is an explicit
    /// unbind, and duplicate rows fall back through the normal conflict rule.
    pub fn from_profile(
        bindings: [Option<Option<Chord>>; ACTIONS.len()],
        dead_zones: [u8; 2],
    ) -> Self {
        let mut settings = Self::default();
        for (index, binding) in bindings.into_iter().enumerate() {
            match binding {
                None => {}
                Some(None) => settings.bindings[index] = None,
                Some(Some(chord)) => {
                    settings.bind(index, chord);
                }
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
        // triggers with their single-button mappings. Unbound actions skip.
        let mut used = 0;
        [true, false]
            .into_iter()
            .flat_map(move |chorded| {
                self.bindings
                    .iter()
                    .zip(ACTIONS)
                    .filter_map(move |(chord, action)| {
                        let chord = (*chord)?;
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
    fn remapped_chord_displaces_the_previous_owner() {
        let mut settings = PadSettings::default();
        // Bind LeftClick to Up; Deploy held Up and loses it.
        assert_eq!(settings.bind(10, Chord::new(13, None)), Some(19));
        assert_eq!(settings.binding(10), Some(Chord::new(13, None)));
        assert_eq!(settings.binding(19), None);
        assert_eq!(
            settings.resolve(1 << 13).collect::<Vec<_>>(),
            [Output::Click(1)]
        );
        // A no longer maps to Deploy because the displaced action is unbound.
        assert!(settings.resolve(1).next().is_none());
        assert_eq!(
            settings.resolve(1 | (1 << 8)).collect::<Vec<_>>(),
            [Output::Key(108)]
        );
        let saved = settings.bindings.map(|chord| {
            Some(chord.map(|chord| Chord::parse(&chord.profile_value()).expect("round trip")))
        });
        assert_eq!(PadSettings::from_profile(saved, [15, 15]), settings);
    }

    #[test]
    fn explicit_unbind_survives_the_profile_round_trip() {
        let cleared = [Some(None); ACTIONS.len()];
        let settings = PadSettings::from_profile(cleared, [15, 15]);
        assert_eq!(settings.binding(0), None);
        assert!(settings.resolve(BUTTON_MASK).next().is_none());
        let saved = settings.bindings.map(|chord| {
            Some(chord.map(|chord| Chord::parse(&chord.profile_value()).expect("round trip")))
        });
        assert_eq!(PadSettings::from_profile(saved, [15, 15]), settings);
    }

    #[test]
    fn missing_profile_rows_keep_the_factory_defaults() {
        assert_eq!(
            PadSettings::from_profile([None; ACTIONS.len()], [15, 15]),
            PadSettings::default()
        );
        assert_eq!(ACTIONS[22].default, None);
    }

    #[test]
    fn independently_filters_drift_at_the_configured_boundary() {
        let settings = PadSettings::from_profile([None; ACTIONS.len()], [0, 30]);
        assert!(settings.filter(0, 8000) > 0.0);
        assert_eq!(settings.filter(1, 8000), 0.0);
        assert_eq!(settings.filter(1, -32768), -1.0);
    }
}
