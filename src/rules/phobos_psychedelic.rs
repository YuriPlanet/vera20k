//! Phobos `Psychedelic.StackingMode` and the Temporal warhead switches.
//!
//! `[CombatDamage] Psychedelic.StackingMode=` and
//! `[WarheadType] Psychedelic.StackingMode=` select how a Psychedelic hit
//! combines with the target's current berserk timer. Phobos reads them in
//! `Ext/Rules/Body.cpp:559` and `Ext/WarheadType/Body.cpp:474`, defines
//! the enum in `Utilities/Enum.h:265`, and computes the result in
//! `Utilities/EnumFunctions.cpp:119-158` (`CalcValueWithStackingMode`).
//!
//! The stacking formulas clamp `min`, `subtract` and `multiply` at zero and
//! leave the current timer unchanged when `divide` divides by zero.

use crate::rules::ini_parser::IniSection;

/// How a Phobos Psychedelic duration combines with the target's current timer.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum PsychedelicStackingMode {
    /// `override` (0): replace the current timer, the stock behaviour.
    #[default]
    Override,
    /// `setifzero` (1): apply only when the current timer is zero.
    SetIfZero,
    /// `min` (2): keep the shorter non-negative duration.
    Min,
    /// `max` (3): keep the longer duration.
    Max,
    /// `add` (4): add the new duration to the current timer.
    Add,
    /// `subtract` (5): subtract the new duration, clamped at zero.
    Subtract,
    /// `multiply` (6): multiply by the new duration, clamped at zero.
    Multiply,
    /// `divide` (7): divide by the new duration; zero divisor keeps the old value.
    Divide,
}

impl PsychedelicStackingMode {
    /// Parse one Phobos enum token (`_stricmp` over the eight names).
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        [
            ("override", Self::Override),
            ("setifzero", Self::SetIfZero),
            ("min", Self::Min),
            ("max", Self::Max),
            ("add", Self::Add),
            ("subtract", Self::Subtract),
            ("multiply", Self::Multiply),
            ("divide", Self::Divide),
        ]
        .into_iter()
        .find_map(|(name, mode)| raw.eq_ignore_ascii_case(name).then_some(mode))
    }

    /// `EnumFunctions::CalcValueWithStackingMode` with the documented
    /// non-negative clamp on `min`, `subtract` and `multiply`.
    pub fn apply(self, current: i32, new_value: i32) -> i32 {
        match self {
            Self::Override => new_value,
            Self::SetIfZero => {
                if current == 0 {
                    new_value
                } else {
                    current
                }
            }
            Self::Min => current.min(new_value).max(0),
            Self::Max => current.max(new_value),
            Self::Add => current.saturating_add(new_value),
            Self::Subtract => current.saturating_sub(new_value).max(0),
            Self::Multiply => {
                let product = i64::from(current) * i64::from(new_value);
                product.clamp(0, i64::from(i32::MAX)) as i32
            }
            Self::Divide => {
                if new_value == 0 {
                    current
                } else {
                    current.saturating_div(new_value)
                }
            }
        }
    }
}

/// Phobos `Valueable<PsychedelicStackingMode>` read: absent, blank and unknown
/// values keep `current`; valid names replace it.
pub(crate) fn read_stacking_mode(
    section: &IniSection,
    key: &str,
    current: PsychedelicStackingMode,
) -> PsychedelicStackingMode {
    section.read_string_with(key, 2048, current, |current, raw| {
        PsychedelicStackingMode::parse(raw).unwrap_or(current)
    })
}

/// Phobos per-warhead `Nullable<PsychedelicStackingMode>` read.
pub(crate) fn read_nullable_stacking_mode(
    section: &IniSection,
    key: &str,
    current: Option<PsychedelicStackingMode>,
) -> Option<PsychedelicStackingMode> {
    section.read_phobos_nullable_with(key, current, PsychedelicStackingMode::parse)
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn parses_all_stacking_tokens_case_insensitively() {
        for (raw, expected) in [
            ("override", PsychedelicStackingMode::Override),
            ("SetIfZero", PsychedelicStackingMode::SetIfZero),
            (" MIN ", PsychedelicStackingMode::Min),
            ("max", PsychedelicStackingMode::Max),
            ("add", PsychedelicStackingMode::Add),
            ("subtract", PsychedelicStackingMode::Subtract),
            ("multiply", PsychedelicStackingMode::Multiply),
            ("divide", PsychedelicStackingMode::Divide),
        ] {
            assert_eq!(PsychedelicStackingMode::parse(raw), Some(expected));
        }
        assert_eq!(PsychedelicStackingMode::parse("bogus"), None);
        assert_eq!(PsychedelicStackingMode::parse(""), None);
    }

    #[test]
    fn applies_stacking_formulas_with_clamps() {
        use PsychedelicStackingMode as Mode;
        assert_eq!(Mode::Override.apply(100, 60), 60);
        assert_eq!(Mode::SetIfZero.apply(100, 60), 100);
        assert_eq!(Mode::SetIfZero.apply(0, 60), 60);
        assert_eq!(Mode::Min.apply(100, 60), 60);
        assert_eq!(Mode::Min.apply(0, 60), 0);
        assert_eq!(Mode::Min.apply(-5, 60), 0);
        assert_eq!(Mode::Max.apply(100, 60), 100);
        assert_eq!(Mode::Max.apply(0, 60), 60);
        assert_eq!(Mode::Add.apply(100, 60), 160);
        assert_eq!(Mode::Subtract.apply(100, 60), 40);
        assert_eq!(Mode::Subtract.apply(20, 60), 0);
        assert_eq!(Mode::Multiply.apply(100, 3), 300);
        assert_eq!(Mode::Multiply.apply(20, 0), 0);
        assert_eq!(Mode::Multiply.apply(-2, 3), 0);
        assert_eq!(Mode::Multiply.apply(i32::MAX, 2), i32::MAX);
        assert_eq!(Mode::Divide.apply(100, 4), 25);
        assert_eq!(Mode::Divide.apply(100, 0), 100);
        assert_eq!(Mode::Divide.apply(-100, 4), -25);
        assert_eq!(Mode::Divide.apply(i32::MIN, -1), i32::MAX);
    }
}
