// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The sidebar's view of a superweapon: the cameo's charge display, its
//! status text and the right strip's per-type row (`superweapon_views_for_owner`
//! in `vera20k-sim` fills them). Plain data, below the simulation, so the
//! client's interface (`vera20k-ui`) reads it without depending on the
//! simulation crate.

use crate::sim::intern::InternedId;

/// Derived native status text, without a presentation-local phase/timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuperWeaponStatus {
    Hold,
    Ready,
    Charging,
    Active,
}

/// Shared NameReadiness/AnimStage/ShouldDrawProgress projection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SuperWeaponDisplay {
    pub stage: i32,
    pub draw_progress: bool,
    pub status: Option<SuperWeaponStatus>,
}

/// Why Ares's sidebar select hook (10034DA0) refuses a cameo press, in its
/// test order. Ephemeral; gameplay state stays with the Super/House owners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AresCameoRefusal {
    /// CanFire6CC360 refuses: plays `EVA.Impatient` (gamemd's empty
    /// `0x006CC070`), prints nothing.
    NotReady,
    /// Prints `Message.InsufficientFunds`.
    InsufficientFunds,
    /// A `SW.UseAITargeting` type's constraints refuse; prints
    /// `Message.CannotFire`.
    CannotFire,
    /// `SW.AutoFire` without `SW.ManualFire`: refused without a message.
    ManualFireDisabled,
    /// A draining `SW.Unstoppable` charge-drain type: refused silently.
    Unstoppable,
}

/// One building's individual charge state for a superweapon tracking
/// per-building charges (`SuperWeaponPerBuilding=yes`), exposed so the
/// experimental Left Support Powers sidebar can render 1-building-1-slot
/// (`#1..#N`) without merging silos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SuperWeaponBuildingShot {
    pub building_id: u64,
    pub progress: f32,
    pub display: SuperWeaponDisplay,
    pub is_ready: bool,
    pub frames_left: i32,
}

/// View struct for sidebar display — no sim internals exposed.
#[derive(Debug, Clone, PartialEq)]
pub struct SuperWeaponView {
    pub type_id: InternedId,
    /// Immutable selection flag projected from the common Rules owner.
    pub use_ai_targeting: bool,
    pub display_name: String,
    pub progress: f32,
    pub display: SuperWeaponDisplay,
    pub is_ready: bool,
    pub is_online: bool,
    /// Derived `SuperClass::ShouldFlashTab @ 0x006CE1A0` result for the
    /// current simulation frame; the sidebar owns only the shared flash phase.
    pub should_flash_tab: bool,
    /// Native CanFire6CC360, independently of the raw charge/display flags.
    pub can_fire: bool,
    /// Derived from the same wallet predicate used at launch, not readiness.
    pub can_afford: bool,
    /// A `SW.UseAITargeting` type whose Ares constraints fail for a manual
    /// launch (IsTargetConstraintsEligible10032110). Ares's sidebar hooks
    /// darken (10034F3F) and refuse (10034E75) it, as Phobos's
    /// SWButtonClass does. Always false without Ares.
    pub constraints_blocked: bool,
    /// The select hook's refusal of a press, if any. None without Ares.
    pub ares_refusal: Option<AresCameoRefusal>,
    /// The shots charged and waiting (`SuperWeaponInstance::ready_shots` in `vera20k-sim`):
    /// more than one only with Superweapon Limit, when the cameo counts them.
    pub ready_shots: usize,
    /// Independent per-building charge shots sorted stably by `building_id`.
    /// Empty unless the superweapon tracks per-building charges (`charge_owner`
    /// or `building_charges` present).
    pub building_shots: Vec<SuperWeaponBuildingShot>,
    /// Whether the right-sidebar strip shows this super's cameo. Ares
    /// replaces `HouseClass::UpdateSuperWeaponsUnavailable` (hook
    /// `0x0050B1D0`, `10039580`): when it grants the player's House a super
    /// it adds the cameo when `SW.ShowCameo` holds and skips it when
    /// `SW.AutoFire` does, else adds it (`0x10039617..0x1003965F`). Always
    /// true without Ares. Residual: Ares's spy-infiltration grant adds the
    /// cameo without this test (`0x100123C7`); VERA hides the type on every
    /// grant path.
    pub ares_show_cameo: bool,
    /// Phobos `TabIndex`: 0 building, 1 defense (default), 2 infantry, 3
    /// vehicle. Only the Phobos runtime reads it; otherwise 1.
    pub phobos_tab_index: i32,
}

impl SuperWeaponView {
    /// The strip cameo's enabled state, the inverse of its darken flag (BL).
    /// Stock StripDraw clears BL for every superweapon (0x006A99B5); Ares's
    /// hook there (10034EF0) sets it while CanFire (0x006CC360) holds and the
    /// type is unaffordable or its constraints refuse a manual launch.
    pub fn sidebar_enabled(&self) -> bool {
        !(self.can_fire && (!self.can_afford || self.constraints_blocked))
    }
}

#[cfg(all(test, tests_sim_base))]
mod tests {
    use super::*;
    use crate::sim::intern::StringInterner;

    fn sample_view(can_fire: bool, can_afford: bool, constraints_blocked: bool) -> SuperWeaponView {
        let mut interner = StringInterner::new();
        SuperWeaponView {
            type_id: interner.intern("NukeSpecial"),
            use_ai_targeting: false,
            display_name: "Nuclear Missile".to_string(),
            progress: 1.0,
            display: SuperWeaponDisplay::default(),
            is_ready: can_fire,
            is_online: true,
            should_flash_tab: false,
            can_fire,
            can_afford,
            constraints_blocked,
            ares_refusal: None,
            ready_shots: usize::from(can_fire),
            building_shots: Vec::new(),
            ares_show_cameo: true,
            phobos_tab_index: 1,
        }
    }

    #[test]
    fn sidebar_enabled_darkens_only_when_can_fire_and_unaffordable_or_blocked() {
        let cases = [
            (false, false, false, true),
            (false, false, true, true),
            (false, true, false, true),
            (false, true, true, true),
            (true, false, false, false),
            (true, false, true, false),
            (true, true, false, true),
            (true, true, true, false),
        ];
        for (can_fire, can_afford, constraints_blocked, expected) in cases {
            let view = sample_view(can_fire, can_afford, constraints_blocked);
            assert_eq!(
                view.sidebar_enabled(),
                expected,
                "can_fire={can_fire} can_afford={can_afford} constraints_blocked={constraints_blocked}"
            );
        }
    }
}
