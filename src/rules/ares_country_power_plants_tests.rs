//! Ares 3.0 `[Country] AI.PowerPlants=` (HouseTypeExt), read by the common
//! country reader `0x1001C5D0` on every pass, and `GetPowerplants @
//! 0x1001BD20`, which answers it while it is non-empty, else the side's
//! `[General]` plants.

use super::*;
use crate::rules::ruleset::RuleSet;

fn processed(ini: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(ini))
        .process()
        .expect("country power plant rules parse");
    RuleSet::from_processed_rules(&processed).expect("country power plant projection")
}

const REGISTRY: &str = "\
[General]\nGDIPowerPlant=GAPOWR\nNodRegularPower=NAPOWR\nNodAdvancedPower=NAAPWR\n\
[BuildingTypes]\n0=GAPOWR\n1=NAAPWR\n2=NAPOWR\n\
[GAPOWR]\n[NAAPWR]\n[NAPOWR]\n";

fn plants(rules: &RuleSet, names: &[&str]) -> Vec<i32> {
    names
        .iter()
        .map(|name| rules.building_type_index(name).unwrap())
        .collect()
}

/// `0x1001BD45..0x1001BDB7`: an empty list answers the side's plants, side 1
/// both Nod plants in slot order; side 2's `ThirdPowerPlant=` is unset here
/// and side 3 has none.
#[test]
fn ares_country_without_power_plants_answers_the_side_plants() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = processed(&format!("{REGISTRY}[Countries]\n0=Greece\n[Greece]\n"));
    assert_eq!(
        rules.ares_power_plants("Greece", 0),
        plants(&rules, &["GAPOWR"])
    );
    assert_eq!(
        rules.ares_power_plants("Greece", 1),
        plants(&rules, &["NAPOWR", "NAAPWR"])
    );
    assert!(rules.ares_power_plants("Greece", 2).is_empty());
    assert!(rules.ares_power_plants("Nowhere", 3).is_empty());
}
