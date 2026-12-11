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

/// [`resolve`] under the Phobos switch. With Phobos off, or on data that never
/// sets either key, this is the retail branch: `IsDropship` alone.
pub fn resolve_enabled(
    phobos: bool,
    techno: Option<bool>,
    global: Option<bool>,
    is_dropship: bool,
) -> bool {
    if phobos {
        resolve(techno, global, is_dropship)
    } else {
        is_dropship
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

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

    #[test]
    fn phobos_off_ignores_both_keys() {
        assert!(!resolve_enabled(false, Some(true), Some(true), false));
        assert!(resolve_enabled(false, Some(false), Some(false), true));
        assert!(!resolve_enabled(true, Some(false), Some(true), true));
        assert!(resolve_enabled(true, None, Some(true), false));
    }

    #[test]
    fn the_keys_reach_the_aircraft_through_the_rules() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [AudioVisual]\nFlyNoWobbles=yes\n\
             [AircraftTypes]\n0=ORCA\n1=ORCA2\n2=SHAD\n\
             [VehicleTypes]\n0=MTNK\n\
             [ORCA]\nStrength=200\n\
             [ORCA2]\nStrength=200\nFlyNoWobbles=no\n\
             [SHAD]\nStrength=200\nIsDropship=yes\n\
             [MTNK]\nStrength=300\nFlyNoWobbles=yes\n",
        ))
        .expect("wobble rules");

        assert!(rules.phobos(), "the keys turn the Phobos switch on");
        let orca = rules.object("ORCA").expect("ORCA");
        assert_eq!(orca.fly_no_wobbles(), None);
        assert!(
            rules.fly_no_wobbles_for(orca),
            "the [AudioVisual] key reaches a type that sets none"
        );
        let orca2 = rules.object("ORCA2").expect("ORCA2");
        assert_eq!(orca2.fly_no_wobbles(), Some(false));
        assert!(
            !rules.fly_no_wobbles_for(orca2),
            "the type's own value wins"
        );
        let shad = rules.object("SHAD").expect("SHAD");
        assert!(
            rules.fly_no_wobbles_for(shad),
            "the global key overrides the retail IsDropship rule"
        );
        assert_eq!(
            rules.object("MTNK").expect("MTNK").fly_no_wobbles(),
            None,
            "Phobos keeps the key on aircraft types, so a vehicle's copy is ignored"
        );
    }

    #[test]
    fn the_aircraft_type_key_alone_turns_phobos_on() {
        let aircraft = RuleSet::from_ini(&IniFile::from_str(
            "[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=200\nFlyNoWobbles=no\n",
        ))
        .expect("type key only");
        assert!(
            aircraft.phobos(),
            "the AircraftType key is what switches Phobos on"
        );
        assert!(!aircraft.fly_no_wobbles_for(aircraft.object("ORCA").expect("ORCA")));

        let ground = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\nFlyNoWobbles=yes\n",
        ))
        .expect("ground type");
        assert!(
            !ground.phobos(),
            "a ground type's repeated key stays unread, so it turns nothing on"
        );
        assert!(!ground.fly_no_wobbles_for(ground.object("TEST").expect("TEST")));
    }

    /// The page says one key alone turns Phobos on for its game; this is the
    /// `[AudioVisual]` half of that (the type key is the test above). Without
    /// the key's read in the Phobos scope, `phobos()` stays off and the
    /// aircraft keeps the retail wobble.
    #[test]
    fn the_audio_visual_key_alone_turns_phobos_on() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[AudioVisual]\nFlyNoWobbles=yes\n\
             [AircraftTypes]\n0=ORCA\n\
             [ORCA]\nStrength=200\n",
        ))
        .expect("global key only");

        assert!(
            rules.phobos(),
            "the [AudioVisual] key is what switches Phobos on"
        );
        assert!(rules.fly_no_wobbles_for(rules.object("ORCA").expect("ORCA")));
    }

    #[test]
    fn a_dropship_wobbles_when_the_global_key_says_no() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [AudioVisual]\nFlyNoWobbles=no\n\
             [AircraftTypes]\n0=SHAD\n\
             [SHAD]\nStrength=200\nIsDropship=yes\n",
        ))
        .expect("wobble rules");

        assert!(
            !rules.fly_no_wobbles_for(rules.object("SHAD").expect("SHAD")),
            "setting the global key is how a dropship gets the wobble back"
        );
    }

    #[test]
    fn a_switchless_game_keeps_the_retail_dropship_rule() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=no\n\
             [AudioVisual]\nFlyNoWobbles=yes\n\
             [AircraftTypes]\n0=ORCA\n1=SHAD\n\
             [ORCA]\nStrength=200\n\
             [SHAD]\nStrength=200\nIsDropship=yes\n",
        ))
        .expect("wobble rules");

        assert!(!rules.phobos(), "[General] Phobos=no keeps the switch off");
        assert!(
            !rules.fly_no_wobbles_for(rules.object("ORCA").expect("ORCA")),
            "without the switch a plain aircraft keeps the retail wobble"
        );
        assert!(
            rules.fly_no_wobbles_for(rules.object("SHAD").expect("SHAD")),
            "without the switch IsDropship alone still skips the wobble"
        );
    }
}
