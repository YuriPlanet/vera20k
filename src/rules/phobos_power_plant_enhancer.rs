//! Phobos power plant enhancer range display.
//!
//! Sources: `src/Ext/Rules/Body.{h,cpp}` (`ShowPowerPlantEnhancerRange`,
//! `[AudioVisual]`, constructor and reader default `true`),
//! `src/Misc/Hooks.UI.cpp` (`TacticalClass_DrawRadialIndicator_Building_Extras`
//! at `0x6DBEA3`: both switches, the current player's active enhancers, the
//! `1.5 * range` cell prefilter and `Game::DrawRadialIndicator` with
//! `draw_line=false`, `adjust_color=true`, `pixel_radius=false`,
//! `truncate_radius=true`) and `src/Ext/BuildingType/Body.cpp` (the
//! `PowerPlantEnhancer.*` per-type keys, read as `[SOMEBUILDING]`).
//!
//! Per-BuildingType fields live on `ObjectType`; the client
//! `[Phobos] ShowPowerPlantEnhancerRange` switch lives in
//! `app::persistence::phobos_settings`.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on app/, render/, ui/, sim/ or audio/.

use crate::rules::ini_parser::IniFile;
use crate::rules::phobos_switch::phobos_read;

/// `RulesExt`'s `[AudioVisual]` switches for this chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PowerPlantEnhancerGlobals {
    /// `[AudioVisual] ShowPowerPlantEnhancerRange=`, default `true`.
    pub show_range: bool,
}

impl Default for PowerPlantEnhancerGlobals {
    fn default() -> Self {
        Self { show_range: true }
    }
}

impl PowerPlantEnhancerGlobals {
    pub fn from_ini(ini: &IniFile) -> Self {
        Self {
            show_range: phobos_read(|| {
                ini.section_or_empty("AudioVisual")
                    .read_bool("ShowPowerPlantEnhancerRange", true)
            }),
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn the_global_switch_defaults_on_and_reads_audiovisual() {
        assert_eq!(
            PowerPlantEnhancerGlobals::from_ini(&IniFile::from_str("[General]\n")),
            PowerPlantEnhancerGlobals::default()
        );
        let off = IniFile::from_str("[AudioVisual]\nShowPowerPlantEnhancerRange=no\n");
        assert!(!PowerPlantEnhancerGlobals::from_ini(&off).show_range);
        let on = IniFile::from_str("[AudioVisual]\nShowPowerPlantEnhancerRange=yes\n");
        assert!(PowerPlantEnhancerGlobals::from_ini(&on).show_range);
    }

    /// The per-type enhancer keys and the `[AudioVisual]` switch are Phobos
    /// keys on their own: `rules::phobos_switch` turns Phobos on for the game,
    /// so every build plays the chain. Retail rules hold none of them.
    #[test]
    fn enhancer_keys_are_phobos_keys() {
        use crate::rules::ruleset::RuleSet;

        let retail = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=100\nPower=200\n",
        ))
        .expect("retail rules");
        assert!(!retail.phobos());

        let enhancer = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=ENH\n[ENH]\nStrength=100\n\
             PowerPlantEnhancer.PowerPlants=GAPOWR\n\
             PowerPlantEnhancer.Amount=10\n",
        ))
        .expect("enhancer rules");
        assert!(enhancer.phobos());
        let object = enhancer.object("ENH").expect("ENH type");
        assert!(object.is_power_plant_enhancer());
        assert!(object.power_plant_enhancer_enhances("gapowr"));
        assert_eq!(object.power_plant_enhancer_amount(), 10);

        let both = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=ENH\n1=GAPOWR\n2=NAPOWR\n[ENH]\nStrength=100\n\
             PowerPlantEnhancer.PowerPlants=GAPOWR\n\
             PowerPlantEnhancer.AffectTypes=NAPOWR\n\
             PowerPlantEnhancer.Amount=10\n",
        ))
        .expect("both enhancer keys");
        let object = both.object("ENH").expect("ENH type");
        assert!(object.power_plant_enhancer_enhances("napowr"));
        assert!(
            !object.power_plant_enhancer_enhances("gapowr"),
            "AffectTypes replaces the deprecated PowerPlants list"
        );

        let damage = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=GAPOWR\n\
             [GAPOWR]\nStrength=100\nPower=200\nPowerPlant.DamageFactor=0.5\n",
        ))
        .expect("damage rules");
        assert!(damage.phobos());
        assert_eq!(
            damage.object("GAPOWR").unwrap().power_plant_damage_factor(),
            0.5
        );

        let range_switch = RuleSet::from_ini(&IniFile::from_str(
            "[AudioVisual]\nShowPowerPlantEnhancerRange=no\n",
        ))
        .expect("range switch rules");
        assert!(range_switch.phobos());
        assert!(!range_switch.power_plant_enhancer.show_range);
    }
}
