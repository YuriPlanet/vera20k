//! NPatch's own extra-Side keys.
//!
//! Every field Ares already has (`Crew`, `EVA.Tag`, `Sidebar.MixFileIndex`,
//! `CampaignScore.*`, ...) is read from that Side's Ares section, including
//! when Ares itself is off. This module only finds the keys Ares does not
//! own: the side-indexed gate lists, the wall-overlay list and the random
//! Country bound.

use crate::rules::ini_parser::IniFile;
use crate::util::npatch_launch::NpatchSetting;

/// The NPatch-only General keys that decide the automatic switch and have no
/// Ares counterpart. They are read by their feature owners; this reader only
/// records that at least one is present.
const SIDE_KEYS: [&str; 4] = [
    "OverlayWalls",
    "PlayableCountries",
    "SideGateOne",
    "SideGateTwo",
];

#[derive(Debug, Clone, Default)]
pub(crate) struct NpatchSideFeatures {
    has_keys: bool,
}

impl NpatchSideFeatures {
    pub(crate) fn read(ini: &IniFile) -> Self {
        let has_keys = ini
            .section("General")
            .is_some_and(|general| SIDE_KEYS.iter().any(|key| general.raw_value(key).is_some()));
        Self { has_keys }
    }

    pub(crate) fn has_keys(&self) -> bool {
        self.has_keys
    }

    /// The shell calls this outside the Rules projection, so it repeats the
    /// switch's data half: the launch setting, the last `[General] NPatch=`,
    /// then the NPatch-only keys this reader found in any layer.
    pub(crate) fn applies<'a>(
        setting: NpatchSetting,
        layers: impl IntoIterator<Item = &'a IniFile>,
    ) -> bool {
        let layers = layers.into_iter().collect::<Vec<_>>();
        match setting {
            NpatchSetting::Off => false,
            NpatchSetting::On => true,
            NpatchSetting::Auto => {
                let global = layers.iter().fold(None, |answer, ini| {
                    ini.section("General")
                        .and_then(|section| section.read_bool_value("NPatch"))
                        .or(answer)
                });
                global.unwrap_or_else(|| layers.into_iter().any(|ini| Self::read(ini).has_keys()))
            }
        }
    }
}
