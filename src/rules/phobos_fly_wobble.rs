//! Phobos `FlyNoWobbles` for technos on `Locomotor=Fly`.
//!
//! Retail `0x4CF8B1` tests `TechnoType+C95` (`IsDropship`) to decide whether
//! `FlyLocomotionClass::Draw_Point` skips its wobble, so a mod can only turn
//! the wobble off by also taking every other `IsDropship` behaviour. Phobos's
//! `FlyLocomotionClass_Draw_Point_NoWobbles` hook at that same address
//! (`src/Ext/Techno/Hooks.cpp`) replaces the read with `FlyNoWobbles`, stored
//! per TechnoType in `AircraftTypeExt` (`src/Ext/AircraftType/Body.cpp`) and
//! globally in `RulesExt` from `[AudioVisual]` (`src/Ext/Rules/Body.cpp`).
//!
//! The resolution is the hook's
//! `pTypeExt->FlyNoWobbles.Get(Global()->FlyNoWobbles.Get(pType->IsDropship))`:
//! the type's own value, then the global, then the retail `IsDropship` rule.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on app/, render/, ui/, sim/ or audio/.

/// The value original `0x4CF8B1` branches on: `true` skips the wobble.
pub fn resolve(techno: Option<bool>, global: Option<bool>, is_dropship: bool) -> bool {
    techno.or(global).unwrap_or(is_dropship)
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn techno_then_global_then_the_retail_dropship_rule() {
        // The type's own value always wins, either way.
        assert!(resolve(Some(true), Some(false), false));
        assert!(!resolve(Some(false), Some(true), true));
        // Unset types take the global switch.
        assert!(resolve(None, Some(true), false));
        assert!(!resolve(None, Some(false), true));
        // Both unset keeps the retail rule, which reads IsDropship alone.
        assert!(!resolve(None, None, false));
        assert!(resolve(None, None, true));
    }
}
