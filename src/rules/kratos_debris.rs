//! Kratos `[AudioVisual] AllowMakeVoxelDebrisByKratos=`.
//!
//! KratosPP v0.2.4 `CommonStatus.h` keeps it in the shared data singleton with
//! constructor default `true`. The switch wraps both debris producers
//! (`0x702299` techno death and `0x469D5C` warhead detonation). The shared
//! `[CombatDamage] AllowDamageIfDebrisHitWater=` and
//! `AllowAnimDamageTakeOverByKratos=` switches are owned by
//! [`CombatDamageDefaults`](crate::rules::combat_damage::CombatDamageDefaults).
//!
//! The key is read as Kratos reads so its presence alone selects Kratos in
//! Auto mode, while its `true` default leaves retail games on stock data.

use crate::rules::ini_parser::IniFile;
use crate::rules::kratos_switch::kratos_read;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KratosDebrisRules {
    /// `[AudioVisual] AllowMakeVoxelDebrisByKratos=`, default `yes`.
    pub allow_make_voxel_debris_by_kratos: bool,
}

impl Default for KratosDebrisRules {
    fn default() -> Self {
        Self {
            allow_make_voxel_debris_by_kratos: true,
        }
    }
}

impl KratosDebrisRules {
    pub fn read(ini: &IniFile) -> Self {
        let mut rules = Self::default();
        if let Some(section) = ini.section("AudioVisual") {
            rules.allow_make_voxel_debris_by_kratos =
                kratos_read(|| section.read_bool("AllowMakeVoxelDebrisByKratos", true));
        }
        rules
    }

    /// Both Kratos voxel-debris hooks check this switch; `no` leaves the
    /// stock or Phobos debris block in charge.
    pub fn voxel_debris_enabled(self, kratos: bool) -> bool {
        kratos && self.allow_make_voxel_debris_by_kratos
    }
}
