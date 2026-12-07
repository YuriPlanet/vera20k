//! The player's launch setting for one engine extension: `[VERA] Ares=`,
//! `Kratos=`, `NPatch=` or `Phobos=` in VERA.INI and the Options screen's
//! Extensions page.
//!
//! NPatch's three layers are the model every extension switch follows
//! (issue #5361): this launch setting, the game's data master switch
//! (`[General] Ares=`, `Kratos=`, `NPatch=`, `Phobos=`), and the automatic
//! detection that reads the game's own keys. The launch setting is the outer
//! one: On plays the extension in every game, its default values included, and
//! Off plays none of it, so an extension's mod plays as the original game reads
//! it. Auto, the default, leaves the answer to the game's data.
//!
//! The setting is read before the game's files open and holds until the next
//! start (`AssetManager::<extension>_setting`); the processed rules carry it, so
//! a save, a replay and every peer reach the same answer. Ares keeps its own
//! setting type ([`AresSetting`](crate::util::ares_launch::AresSetting)): it
//! also answers whether a mounted `ares.mix` plays Ares under Off, which this
//! one does not say.

use serde::{Deserialize, Serialize};

/// The player's launch setting for one engine extension.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ExtensionSetting {
    /// The game's data decides (`rules::<extension>_switch`): its data master
    /// switch, or a key only its readers find in the game's rules, map or art.
    #[default]
    Auto,
    /// Every game plays the extension, as if its mod shipped it: the switch is
    /// on whatever the game's keys say, so its default values apply too.
    On,
    /// No game plays the extension: its keys turn nothing on, so a mod that
    /// ships it plays as the original game reads it.
    Off,
}

impl ExtensionSetting {
    /// The value as written: `Auto`, `On` or `Off`.
    pub const fn ini_value(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::On => "On",
            Self::Off => "Off",
        }
    }

    /// Read a written value: `Auto`, `On`/`Yes`/`True`/`1` or
    /// `Off`/`No`/`False`/`0`, in any case. `None` for anything else, an empty
    /// value included.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "on" | "yes" | "true" | "1" => Some(Self::On),
            "off" | "no" | "false" | "0" => Some(Self::Off),
            _ => None,
        }
    }

    /// [`Self::parse`], where a value it does not know reads as
    /// [`Self::Auto`], so an unknown value never changes the game.
    pub fn from_ini_text(text: &str) -> Self {
        Self::parse(text).unwrap_or_default()
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn the_written_values_round_trip_and_unknown_reads_auto() {
        for setting in [
            ExtensionSetting::Auto,
            ExtensionSetting::On,
            ExtensionSetting::Off,
        ] {
            assert_eq!(
                ExtensionSetting::from_ini_text(setting.ini_value()),
                setting
            );
        }
        for text in ["yes", "TRUE", "1", " on "] {
            assert_eq!(
                ExtensionSetting::parse(text),
                Some(ExtensionSetting::On),
                "{text}"
            );
        }
        for text in ["no", "False", "0", "off"] {
            assert_eq!(
                ExtensionSetting::parse(text),
                Some(ExtensionSetting::Off),
                "{text}"
            );
        }
        assert_eq!(
            ExtensionSetting::from_ini_text("sometimes"),
            ExtensionSetting::Auto
        );
        assert_eq!(ExtensionSetting::parse(""), None);
    }
}
