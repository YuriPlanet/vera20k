//! Ares 3.0 `[Country] ParaDrop.*` and `Parachute.Anim=` overrides, read by
//! the common country reader `0x1001C5D0` on every pass and consulted by the
//! three country resolvers before the SideExt values.

use super::*;
use crate::rules::ruleset::RuleSet;

fn processed(ini: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(ini))
        .process()
        .expect("country paradrop rules parse");
    RuleSet::from_processed_rules(&processed).expect("country paradrop projection")
}

const REGISTRY: &str = "\
[InfantryTypes]\n0=ENG\n\
[VehicleTypes]\n0=MTANK\n\
[AircraftTypes]\n0=CARGO\n1=PLANEZ\n\
[Animations]\n0=PARA1\n";

#[test]
fn ares_country_paradrop_overrides_resolve_by_identity() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = processed(&format!(
        "{REGISTRY}[Countries]\n0=Greece\n\
         [Greece]\n\
         Parachute.Anim=PARA1\n\
         ParaDrop.Aircraft=PLANEZ\n\
         ParaDrop.Types=MTANK,ENG,NOTHING\n\
         ParaDrop.Num=2,3\n"
    ));
    assert_eq!(rules.country_parachute_anim("Greece"), Some("PARA1"));
    assert_eq!(rules.country_paradrop_aircraft("Greece"), Some("PLANEZ"));
    let expected: Option<(&[String], &[i32])> = Some((
        &[String::from("MTANK"), String::from("ENG")][..],
        &[2, 3][..],
    ));
    // `remove_non_paradroppables` drops the unregistered third name.
    assert_eq!(rules.country_paradrop_lists("Greece"), expected);
}
