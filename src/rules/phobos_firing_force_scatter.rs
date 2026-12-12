//! Phobos `FiringForceScatter` for aircraft attack missions.
//!
//! Retail `AircraftClass::Mission_Attack @ 0x00417FE0` calls
//! `CellClass::Scatter_Objects @ 0x00481670` on the target's cell after the
//! state-4 burst and after every shot of states 5..9. Phobos patches six sites
//! (`0x0041847E`, `0x004186DD`, `0x0041882C`, `0x0041893B`, `0x00418A4A`,
//! `0x00418B46`) with `AircraftClass_MissionAttack_ScatterCell1/2`; when
//! `AircraftTypeExt::FiringForceScatter.Get(RulesExt::Global()->
//! AircraftFiringForceScatter)` is false they return past the calls.
//!
//! `src/Ext/Aircraft/Hooks.cpp` holds the hooks, `src/Ext/AircraftType/Body.cpp`
//! reads the type's nullable key, and `src/Ext/Rules/Body.cpp` reads the
//! global from `[General]`. The global constructor default is true; the type
//! key inherits it when absent. With Phobos off, VERA keeps the retail
//! Scatter.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on app/, render/, ui/, sim/ or audio/.

/// The value the attack hooks branch on: `true` keeps the retail Scatter.
pub fn resolve(phobos: bool, aircraft: Option<bool>, global: bool) -> bool {
    if phobos {
        aircraft.unwrap_or(global)
    } else {
        true
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn the_type_then_the_global_and_the_stock_default() {
        // The aircraft's own value wins, either way.
        assert!(resolve(true, Some(true), false));
        assert!(!resolve(true, Some(false), true));
        // An unset type takes the global switch.
        assert!(resolve(true, None, true));
        assert!(!resolve(true, None, false));
        // Without Phobos both keys are inert and retail keeps its Scatter.
        assert!(resolve(false, Some(false), false));
        assert!(resolve(false, Some(true), true));
    }

    #[test]
    fn the_rules_reader_resolves_the_global_and_the_aircraft_key() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[AircraftTypes]\n0=ORCA\n1=HORNET\n\
             [VehicleTypes]\n0=MTNK\n\
             [ORCA]\nStrength=200\n\
             [HORNET]\nStrength=150\nFiringForceScatter=yes\n\
             [MTNK]\nStrength=300\nFiringForceScatter=no\n",
        ))
        .expect("firing-force-scatter rules");
        assert!(
            rules.firing_force_scatter_for(rules.object("ORCA").expect("ORCA")),
            "without either key retail keeps the forced Scatter"
        );

        let global_no = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nAircraftFiringForceScatter=no\n\
             [AircraftTypes]\n0=ORCA\n1=HORNET\n\
             [ORCA]\nStrength=200\n\
             [HORNET]\nStrength=150\nFiringForceScatter=yes\n",
        ))
        .expect("global off");
        assert!(
            global_no.phobos(),
            "the [General] key alone turns Phobos on"
        );
        assert!(
            !global_no.firing_force_scatter_for(global_no.object("ORCA").expect("ORCA")),
            "an unset aircraft inherits the global no"
        );
        assert!(
            global_no.firing_force_scatter_for(global_no.object("HORNET").expect("HORNET")),
            "the aircraft's own yes overrides the global no"
        );
    }

    #[test]
    fn the_aircraft_key_alone_turns_phobos_on_and_a_ground_copy_is_inert() {
        let aircraft = RuleSet::from_ini(&IniFile::from_str(
            "[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=200\nFiringForceScatter=no\n",
        ))
        .expect("aircraft type key only");
        assert!(
            aircraft.phobos(),
            "the AircraftType key is what switches Phobos on"
        );
        assert!(!aircraft.firing_force_scatter_for(aircraft.object("ORCA").expect("ORCA")));

        let ground = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\nFiringForceScatter=no\n",
        ))
        .expect("ground type");
        assert!(
            !ground.phobos(),
            "a ground type's repeated key stays unread, so it turns nothing on"
        );
        assert!(ground.firing_force_scatter_for(ground.object("TEST").expect("TEST")));
    }

    #[test]
    fn the_master_switch_off_keeps_the_retail_scatter() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=no\nAircraftFiringForceScatter=no\n\
             [AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=200\nFiringForceScatter=no\n",
        ))
        .expect("switch off");
        assert!(!rules.phobos(), "[General] Phobos=no keeps the switch off");
        assert!(
            rules.firing_force_scatter_for(rules.object("ORCA").expect("ORCA")),
            "without Phobos the retail Scatter stays"
        );
    }
}
