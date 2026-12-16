//! Kratos PP's `[CombatDamage] AllowAIAttackFriendlies=` switch.
//!
//! Kratos defines the boolean on `CombatDamageData` with default false
//! (`src/Ext/Common/CommonStatus.h`). Its `TechnoClass_Update_NotHuman_ClearTarget_Stand`
//! hook at `0x6FA45D` (`src/Hooks/StandExtHook.cpp`) jumps to `0x6FA472`
//! when the switch is true (or its separate Kratos Stand condition holds),
//! skipping the native `Assign_Target(NULL)` at the tail of
//! `TechnoClass::AI_Update`'s computer-house allied-target drop
//! (`0x006FA30C..0x006FA46C`). It only stops that drop; it does not make a
//! target scan choose an ally.

use crate::rules::ini_parser::IniSection;

/// The global input read from `[CombatDamage]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KratosAiAttackFriendlies {
    /// `AllowAIAttackFriendlies=`, default false.
    allow: bool,
}

impl KratosAiAttackFriendlies {
    /// Read `[CombatDamage]`; the key is read inside [`kratos_read`] so its
    /// presence can turn Kratos on in Auto mode.
    ///
    /// [`kratos_read`]: crate::rules::kratos_switch::kratos_read
    pub fn read(section: &IniSection) -> Self {
        Self {
            allow: crate::rules::kratos_switch::kratos_read(|| {
                section.read_bool("AllowAIAttackFriendlies", false)
            }),
        }
    }

    /// Whether Kratos skips the computer house's allied-target drop for this
    /// game. `kratos` is the per-game Kratos switch: the key has no effect
    /// when the player setting keeps Kratos off.
    pub fn allows_ai_attack_friendlies(&self, kratos: bool) -> bool {
        kratos && self.allow
    }
}
