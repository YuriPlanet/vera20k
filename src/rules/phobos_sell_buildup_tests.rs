//! Phobos `BuildingTypeExt::SellBuildupLength`: the rulesmd.ini BuildingType
//! key that sets the stage at which an archive-less `UndeploysInto=` sale
//! becomes ready (native `BuildingClass_AnimationAI_SellBuildup`, `0x4511D6`).

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;

fn rules_with(general: &str, building: &str, vehicle: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(&format!(
        "[General]\n{general}\
         [BuildingTypes]\n0=HOST\n\
         [VehicleTypes]\n0=UNIT\n\
         [HOST]\nStrength=1000\nUndeploysInto=UNIT\n{building}\n\
         [UNIT]\nStrength=100\n{vehicle}\n"
    )))
    .process()
    .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

#[test]
fn the_building_key_selects_phobos_and_sets_the_sale_length() {
    let rules = rules_with("", "SellBuildupLength=10\n", "");
    assert!(rules.phobos(), "the BuildingType key selects Phobos");
    let host = rules.object("HOST").unwrap();
    assert_eq!(host.phobos_sell_buildup_length, Some(10));
    assert_eq!(host.sell_buildup_length(&rules), 10);

    let default = rules_with("", "", "");
    assert!(!default.phobos());
    let host = default.object("HOST").unwrap();
    assert_eq!(host.phobos_sell_buildup_length, None);
    assert_eq!(host.sell_buildup_length(&default), 23);

    let off = rules_with("Phobos=no\n", "SellBuildupLength=10\n", "");
    assert!(!off.phobos(), "[General] Phobos=no wins over the key");
    assert_eq!(
        off.object("HOST").unwrap().sell_buildup_length(&off),
        23,
        "a game with Phobos off keeps the stock length"
    );

    let vehicle = rules_with("", "", "SellBuildupLength=10\n");
    assert!(
        !vehicle.phobos(),
        "a BuildingType key on a VehicleType is not read"
    );
    assert_eq!(
        vehicle.object("UNIT").unwrap().phobos_sell_buildup_length,
        None
    );
}

#[test]
fn a_non_default_length_enters_the_multiplayer_rules_hash() {
    let base = rules_with("Phobos=yes\n", "", "");
    assert!(base.phobos());
    let before = base.simulation_config_hash();

    let mut custom = base.clone();
    custom
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("HOST"))
        .unwrap()
        .phobos_sell_buildup_length = Some(10);
    assert_ne!(
        before,
        custom.simulation_config_hash(),
        "a non-default sale length is part of the digest"
    );

    let mut explicit_default = base.clone();
    explicit_default
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("HOST"))
        .unwrap()
        .phobos_sell_buildup_length = Some(23);
    assert_eq!(
        before,
        explicit_default.simulation_config_hash(),
        "an explicit 23 is stock behaviour and keeps the old digest"
    );
}
