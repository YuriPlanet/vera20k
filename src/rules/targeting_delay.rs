//! Phobos targeting cadence: who scans how often.
//!
//! gamemd re-arms a techno's passive-scan timer with `[General]
//! NormalTargetingDelay=` (`Rules+0xE08`) or, in Area Guard,
//! `GuardAreaTargetingDelay=` (`Rules+0xE04`), plus a `RandomRanged(0, 2)`
//! draw (`TechnoClass::Retaliate_And_Scan @ 0x00709820`,
//! `0x0070982E..0x007098B6`). Phobos' hook at `0x70982C` (resumed at
//! `0x70989C`, `src/Ext/Techno/Hooks.Targeting.cpp`) replaces the delay it
//! adds with a value picked in this order:
//!
//! 1. an attack-mover (`MegaMissionIsAttackMove`, vt+0x4C4) uses
//!    `AIAttackMoveTargetingDelay=` or `PlayerAttackMoveTargetingDelay=`,
//!    falling back to `NormalTargetingDelay=`;
//! 2. an Area Guard uses `AIGuardAreaTargetingDelay=` or
//!    `PlayerGuardAreaTargetingDelay=`, falling back to
//!    `GuardAreaTargetingDelay=`;
//! 3. everything else uses `AINormalTargetingDelay=` or
//!    `PlayerNormalTargetingDelay=`, falling back to `NormalTargetingDelay=`.
//!
//! The side is the owner's `HouseClass::IsControlledByHuman @ 0x0050B730`.
//! Every key is a Phobos `Nullable<int>` (`[General]`, `src/Ext/Rules/Body.cpp`)
//! and is also read on a TechnoType (`src/Ext/TechnoType/Body.cpp`), where a
//! set value wins over the global one and an unset one inherits it.
//!
//! Phobos' `DistributeTargetingFrame` re-arms a new techno's targeting timer
//! for `45 + RandomFactor` frames at `TechnoClass_Init` (`0x006F42F7`), with
//! `RandomFactor = RandomRanged(0, 15)` and the `[General]` switch and its
//! `.AIOnly` gate, overridden by the type's own key.

use crate::rules::ini_parser::IniSection;

/// Which cadence a passive scan re-arms its timer with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetingDelayKind {
    /// `NormalTargetingDelay=` and its AI/player overrides.
    Normal,
    /// `GuardAreaTargetingDelay=` and its AI/player overrides.
    GuardArea,
    /// `NormalTargetingDelay=`'s AI/player attack-move overrides.
    AttackMove,
}

/// The six per-side delay keys, as `[General]` and a TechnoType read them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TargetingDelays {
    pub ai_normal: Option<i32>,
    pub player_normal: Option<i32>,
    pub ai_guard_area: Option<i32>,
    pub player_guard_area: Option<i32>,
    pub ai_attack_move: Option<i32>,
    pub player_attack_move: Option<i32>,
}

impl TargetingDelays {
    /// Read the six keys as Phobos `Nullable<int>`: absent, blank and
    /// `<default>` leave the value unset, a present number sets it.
    pub(crate) fn read(section: &IniSection) -> Self {
        Self {
            ai_normal: section.read_phobos_nullable_int("AINormalTargetingDelay", None),
            player_normal: section.read_phobos_nullable_int("PlayerNormalTargetingDelay", None),
            ai_guard_area: section.read_phobos_nullable_int("AIGuardAreaTargetingDelay", None),
            player_guard_area: section
                .read_phobos_nullable_int("PlayerGuardAreaTargetingDelay", None),
            ai_attack_move: section.read_phobos_nullable_int("AIAttackMoveTargetingDelay", None),
            player_attack_move: section
                .read_phobos_nullable_int("PlayerAttackMoveTargetingDelay", None),
        }
    }

    /// The key that applies to `kind` and the owner's side.
    pub const fn delay(&self, kind: TargetingDelayKind, human: bool) -> Option<i32> {
        match (kind, human) {
            (TargetingDelayKind::Normal, false) => self.ai_normal,
            (TargetingDelayKind::Normal, true) => self.player_normal,
            (TargetingDelayKind::GuardArea, false) => self.ai_guard_area,
            (TargetingDelayKind::GuardArea, true) => self.player_guard_area,
            (TargetingDelayKind::AttackMove, false) => self.ai_attack_move,
            (TargetingDelayKind::AttackMove, true) => self.player_attack_move,
        }
    }

    /// Whether any key is set. A game that sets none keeps its earlier digest,
    /// as Phobos' absent keys change nothing.
    pub const fn any_set(&self) -> bool {
        self.ai_normal.is_some()
            || self.player_normal.is_some()
            || self.ai_guard_area.is_some()
            || self.player_guard_area.is_some()
            || self.ai_attack_move.is_some()
            || self.player_attack_move.is_some()
    }
}

/// `[General]`'s six delay keys and the two `DistributeTargetingFrame`
/// switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TargetingDelayGlobals {
    pub delays: TargetingDelays,
    /// Phobos `[General] DistributeTargetingFrame=`, default false.
    pub distribute_targeting_frame: bool,
    /// Phobos `[General] DistributeTargetingFrame.AIOnly=`, default true: a
    /// player-controlled owner keeps the constructor's 45 frames.
    pub distribute_targeting_frame_ai_only: bool,
}

impl Default for TargetingDelayGlobals {
    fn default() -> Self {
        Self {
            delays: TargetingDelays::default(),
            distribute_targeting_frame: false,
            distribute_targeting_frame_ai_only: true,
        }
    }
}

impl TargetingDelayGlobals {
    /// Read the block as Phobos' `RulesExt` does (`src/Ext/Rules/Body.cpp`).
    /// The two switches are `Valueable<bool>`, not nullable.
    pub(crate) fn read(section: &IniSection) -> Self {
        Self {
            delays: TargetingDelays::read(section),
            distribute_targeting_frame: section.read_bool("DistributeTargetingFrame", false),
            distribute_targeting_frame_ai_only: section
                .read_bool("DistributeTargetingFrame.AIOnly", true),
        }
    }
}

/// A TechnoType's six delay keys and its `DistributeTargetingFrame=`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TargetingDelayOverrides {
    pub delays: TargetingDelays,
    /// Phobos `TechnoTypeExt::DistributeTargetingFrame`, a `Nullable<bool>`:
    /// unset inherits `[General]`.
    pub distribute_targeting_frame: Option<bool>,
}

impl TargetingDelayOverrides {
    /// Read the block as Phobos' `TechnoTypeExt` does
    /// (`src/Ext/TechnoType/Body.cpp`).
    pub(crate) fn read(section: &IniSection) -> Self {
        Self {
            delays: TargetingDelays::read(section),
            distribute_targeting_frame: section
                .read_phobos_nullable_bool("DistributeTargetingFrame", None),
        }
    }

    /// Whether any key is set, for the digest's authored-value gate.
    pub const fn any_set(&self) -> bool {
        self.delays.any_set() || self.distribute_targeting_frame.is_some()
    }
}
