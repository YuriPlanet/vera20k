//! Phobos `AircraftTypeExt::CurleyShuffle` for aircraft attack missions.
//!
//! Retail `AircraftClass::Mission_Attack @ 0x00417FE0` reads the global
//! `[General] CurleyShuffle` at four sites. Phobos patches `0x4183C3`,
//! `0x418671`, `0x418733` and `0x418782` to read
//! `AircraftTypeExt::CurleyShuffle.Get(RulesClass::Instance->CurleyShuffle)`,
//! so one aircraft type can shuffle while another does not. `src/Ext/Aircraft/
//! Hooks.cpp` holds the hooks, `src/Ext/AircraftType/Body.cpp` reads the
//! nullable key and the global remains the fallback.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on app/, render/, ui/, sim/ or audio/.

/// The value the four attack hooks branch on. With Phobos off the type key is
/// inert and the retail global answers.
pub fn resolve(phobos: bool, aircraft: Option<bool>, global: bool) -> bool {
    if phobos {
        aircraft.unwrap_or(global)
    } else {
        global
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn the_type_then_the_global_and_the_stock_default() {
        assert!(!resolve(true, Some(false), true));
        assert!(resolve(true, Some(true), false));
        assert!(resolve(true, None, true));
        assert!(!resolve(true, None, false));
        assert!(resolve(false, Some(false), true));
        assert!(!resolve(false, Some(true), false));
    }

    #[test]
    fn the_type_key_is_aircraft_only_and_turns_phobos_on() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nCurleyShuffle=yes\n\
             [AircraftTypes]\n0=ORCA\n1=HORNET\n\
             [VehicleTypes]\n0=MTNK\n\
             [ORCA]\nStrength=200\n\
             [HORNET]\nStrength=150\nCurleyShuffle=no\n\
             [MTNK]\nStrength=300\nCurleyShuffle=no\n",
        ))
        .expect("CurleyShuffle rules");
        assert!(rules.phobos(), "the AircraftType key alone turns Phobos on");
        assert!(
            rules.curley_shuffle_for(rules.object("ORCA").expect("ORCA")),
            "an unset aircraft inherits the global yes"
        );
        assert!(
            !rules.curley_shuffle_for(rules.object("HORNET").expect("HORNET")),
            "the aircraft's own no overrides the global yes"
        );
        assert!(
            rules.curley_shuffle_for(rules.object("MTNK").expect("MTNK")),
            "a VehicleType cannot read the AircraftType key and keeps the global yes"
        );
    }

    #[test]
    fn a_non_aircraft_key_is_ignored_and_does_not_turn_phobos_on() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n\
             [MTNK]\nStrength=300\nCurleyShuffle=no\n\
             [E1]\nStrength=50\nCurleyShuffle=no\n",
        ))
        .expect("non-aircraft CurleyShuffle");
        assert!(!rules.phobos(), "a non-aircraft key is not a Phobos input");
        assert_eq!(
            rules.object("MTNK").expect("MTNK").curley_shuffle,
            None,
            "the VehicleType key is not read"
        );
        assert_eq!(
            rules.object("E1").expect("E1").curley_shuffle,
            None,
            "the InfantryType key is not read"
        );
    }

    #[test]
    fn phobos_off_keeps_the_global_answer() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=no\nCurleyShuffle=yes\n\
             [AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=200\nCurleyShuffle=no\n",
        ))
        .expect("Phobos off");
        assert!(!rules.phobos());
        assert!(
            rules.curley_shuffle_for(rules.object("ORCA").expect("ORCA")),
            "with Phobos off the type key is inert and the global remains"
        );
    }

    #[test]
    fn nullable_clearing_leaves_the_global() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nCurleyShuffle=no\n\
             [AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=200\nCurleyShuffle=<default>\n",
        ))
        .expect("nullable clearing");
        assert_eq!(rules.object("ORCA").expect("ORCA").curley_shuffle, None);
        assert!(!rules.curley_shuffle_for(rules.object("ORCA").expect("ORCA")));
    }
}
