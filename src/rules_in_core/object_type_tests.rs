//! Object type reader tests: retail and layered rules.ini reads of object
//! keys through `ObjectType::from_ini_section` and `RuleSet`.

use crate::rules::ini_parser::IniSection;
use crate::rules::ini_parser::ini_value::TechnoTypeCategory;

#[test]
fn guard_retry_delay_reads_a_buildings_single_or_range() {
    use crate::rules::ini_parser::ini_value::PartialIntPair;
    use crate::rules::ruleset::RuleSet;

    let read = |type_key: &str| {
        RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
            "[BuildingTypes]\n0=DEF\n\
             [VehicleTypes]\n0=TANK\n\
             [DEF]\nStrength=100\n{type_key}\
             [TANK]\nStrength=100\nGuardRetryDelay=7\n"
        )))
        .unwrap()
    };
    let absent = read("");
    assert_eq!(
        absent.object("DEF").unwrap().guard_retry_delay(),
        None,
        "an absent key inherits [General] and the stock delay"
    );
    assert_eq!(
        absent.object("TANK").unwrap().guard_retry_delay(),
        None,
        "the key is BuildingType-only"
    );
    assert_eq!(
        read("GuardRetryDelay=10,20\n")
            .object("DEF")
            .unwrap()
            .guard_retry_delay(),
        Some(PartialIntPair {
            low: 10,
            high: 20,
            values: 2,
        })
    );
    assert_eq!(
        read("GuardRetryDelay=7\n")
            .object("DEF")
            .unwrap()
            .guard_retry_delay(),
        Some(PartialIntPair {
            low: 7,
            high: 0,
            values: 1,
        }),
        "one token is a single value"
    );
    assert_eq!(
        read("GuardRetryDelay=\n")
            .object("DEF")
            .unwrap()
            .guard_retry_delay(),
        None,
        "a blank value leaves an unset key unset"
    );
    assert_eq!(
        read("GuardRetryDelay=none\n")
            .object("DEF")
            .unwrap()
            .guard_retry_delay(),
        None,
        "none clears back to the inherited value"
    );
    assert_eq!(
        read("GuardRetryDelay=<default>\n")
            .object("DEF")
            .unwrap()
            .guard_retry_delay(),
        None,
        "the nullable clear token returns the inherited value"
    );
    assert_eq!(
        read("GuardRetryDelay=7,<default>\n")
            .object("DEF")
            .unwrap()
            .guard_retry_delay(),
        Some(PartialIntPair {
            low: 7,
            high: 0,
            values: 1,
        }),
        "a failed second token keeps the one parsed value"
    );
}

#[test]
fn radar_invisible_to_house_reads_nullable_passes() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::phobos_shields::AffectedHouse;
    use crate::rules::ruleset::RuleSet;

    let read = |patch: &str| {
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=DOT\n\
             [DOT]\nRadarInvisible=yes\nRadarInvisibleToHouse=owner\n",
        ));
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str(&format!("[DOT]\nRadarInvisibleToHouse={patch}\n")),
        );
        let rules = RuleSet::from_rules_layers(&layers).expect("RadarInvisibleToHouse layers");
        rules.object("DOT").expect("DOT").radar_invisible_to_house
    };

    // Phobos `Nullable<AffectedHouse>` with `allowNone=false`: an empty or
    // unknown pass keeps the previous value; `<default>` clears it, which the
    // gate reads as enemies.
    assert_eq!(read("owner"), AffectedHouse::OWNER);
    assert_eq!(read(""), AffectedHouse::OWNER);
    assert_eq!(read("<default>"), AffectedHouse::ENEMIES);
    assert_eq!(read("bogus"), AffectedHouse::OWNER);
}

#[test]
fn considered_vehicle_overrides_the_stock_building_vehicle_gate() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [BuildingTypes]\n0=SMALL1\n1=WIDE\n2=SMALLNO\n3=NOUNDEPLOY\n4=WIDEYES\n\
             [VehicleTypes]\n0=TANK\n\
             [SMALL1]\nStrength=100\nUndeploysInto=TANK\n\
             [WIDE]\nStrength=100\nUndeploysInto=TANK\n\
             [SMALLNO]\nStrength=100\nUndeploysInto=TANK\nConsideredVehicle=no\n\
             [NOUNDEPLOY]\nStrength=100\nConsideredVehicle=yes\n\
             [WIDEYES]\nStrength=100\nUndeploysInto=TANK\nConsideredVehicle=yes\n\
             [TANK]\nStrength=100\nConsideredVehicle=yes\n",
        ),
        &IniFile::from_str(
            "[SMALL1]\nFoundation=1x1\n\
             [WIDE]\nFoundation=2x2\n\
             [SMALLNO]\nFoundation=1x1\n\
             [NOUNDEPLOY]\nFoundation=2x2\n\
             [WIDEYES]\nFoundation=2x2\n",
        ),
    )
    .expect("considered vehicle rules");

    assert!(rules.phobos());
    let small = rules.object("SMALL1").unwrap();
    assert_eq!(small.phobos_considered_vehicle(), None);
    assert!(small.is_1x1_with_undeploy());
    assert!(!rules.object("WIDE").unwrap().is_1x1_with_undeploy());
    let small_no = rules.object("SMALLNO").unwrap();
    assert_eq!(small_no.phobos_considered_vehicle(), Some(false));
    assert!(!small_no.is_1x1_with_undeploy());
    assert!(rules.object("NOUNDEPLOY").unwrap().is_1x1_with_undeploy());
    assert!(rules.object("WIDEYES").unwrap().is_1x1_with_undeploy());
    let vehicle = rules.object("TANK").unwrap();
    assert_eq!(
        vehicle.phobos_considered_vehicle(),
        None,
        "the key is ignored on a VehicleType"
    );
    assert!(!vehicle.is_1x1_with_undeploy());
}

#[test]
fn considered_vehicle_building_key_opens_phobos() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=BUILD\n\
         [BUILD]\nStrength=100\nConsideredVehicle=yes\n",
    ))
    .expect("building rules");

    assert!(rules.phobos(), "the BuildingType key is a Phobos input");
    assert_eq!(
        rules.object("BUILD").unwrap().phobos_considered_vehicle(),
        Some(true)
    );
}

#[test]
fn considered_vehicle_is_ignored_when_phobos_is_off() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nPhobos=no\n\
             [BuildingTypes]\n0=SMALL\n\
             [VehicleTypes]\n0=TANK\n\
             [SMALL]\nStrength=100\nUndeploysInto=TANK\nConsideredVehicle=no\n\
             [TANK]\nStrength=100\n",
        ),
        &IniFile::from_str("[SMALL]\nFoundation=1x1\n"),
    )
    .expect("stock rules");

    assert!(!rules.phobos(), "the explicit Phobos=no keeps it off");
    let small = rules.object("SMALL").unwrap();
    assert_eq!(small.phobos_considered_vehicle(), None);
    assert!(small.is_1x1_with_undeploy(), "the stock answer remains");
}

#[test]
fn considered_vehicle_on_a_non_building_does_not_turn_phobos_on() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nConsideredVehicle=yes\n",
    ))
    .expect("vehicle rules");

    assert!(!rules.phobos());
    assert_eq!(
        rules.object("TANK").unwrap().phobos_considered_vehicle(),
        None
    );
}

#[test]
fn building_radio_link_sync_owner_reads_global_and_building_overrides() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBuildingRadioLink.SyncOwner=no\n\
         [BuildingTypes]\n0=INHERIT\n1=FORCE\n2=CLEAR\n\
         [VehicleTypes]\n0=TANK\n\
         [INHERIT]\nStrength=100\n\
         [FORCE]\nStrength=100\nBuildingRadioLink.SyncOwner=yes\n\
         [CLEAR]\nStrength=100\nBuildingRadioLink.SyncOwner=<default>\n\
         [TANK]\nStrength=100\nBuildingRadioLink.SyncOwner=yes\n",
    ))
    .expect("building radio-link rules");

    assert!(rules.phobos(), "the General key is a Phobos input");
    assert!(!rules.general.phobos_building_radio_link_sync_owner);
    let inherit = rules.object("INHERIT").expect("INHERIT");
    assert_eq!(inherit.phobos_building_radio_link_sync_owner, None);
    assert!(!inherit.building_radio_link_sync_owner(&rules));
    let force = rules.object("FORCE").expect("FORCE");
    assert_eq!(force.phobos_building_radio_link_sync_owner, Some(true));
    assert!(force.building_radio_link_sync_owner(&rules));
    let clear = rules.object("CLEAR").expect("CLEAR");
    assert_eq!(clear.phobos_building_radio_link_sync_owner, None);
    assert!(!clear.building_radio_link_sync_owner(&rules));
    let tank = rules.object("TANK").expect("TANK");
    assert_eq!(
        tank.phobos_building_radio_link_sync_owner, None,
        "the key is ignored on a VehicleType"
    );
}

#[test]
fn building_radio_link_sync_owner_defaults_to_stock_with_phobos_on() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [BuildingTypes]\n0=BARR\n\
         [BARR]\nStrength=1000\n",
    ))
    .expect("building radio-link rules");
    assert!(rules.phobos());
    assert!(
        rules.general.phobos_building_radio_link_sync_owner,
        "the General key defaults to true"
    );
    let barracks = rules.object("BARR").expect("BARR");
    assert_eq!(barracks.phobos_building_radio_link_sync_owner, None);
    assert!(
        barracks.building_radio_link_sync_owner(&rules),
        "an absent BuildingType key inherits the stock true"
    );
}

#[test]
fn building_radio_link_sync_owner_type_key_alone_turns_phobos_on() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=BARR\n\
         [BARR]\nStrength=1000\nBuildingRadioLink.SyncOwner=no\n",
    ))
    .expect("building radio-link rules");
    assert!(
        rules.phobos(),
        "a BuildingType key is a Phobos input even without [General]"
    );
    let barracks = rules.object("BARR").expect("BARR");
    assert_eq!(barracks.phobos_building_radio_link_sync_owner, Some(false));
    assert!(!barracks.building_radio_link_sync_owner(&rules));
}

#[test]
fn building_radio_link_sync_owner_vehicle_key_is_ignored() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=BARR\n\
         [VehicleTypes]\n0=TANK\n\
         [BARR]\nStrength=1000\n\
         [TANK]\nStrength=100\nBuildingRadioLink.SyncOwner=no\n",
    ))
    .expect("building radio-link rules");
    assert!(!rules.phobos(), "a VehicleType key must not turn Phobos on");
    let tank = rules.object("TANK").expect("TANK");
    assert_eq!(
        tank.phobos_building_radio_link_sync_owner, None,
        "the key is read only from a BuildingType section"
    );
    assert!(
        tank.building_radio_link_sync_owner(&rules),
        "the stock owner sync stays when the VehicleType key is ignored"
    );
}

#[test]
fn building_radio_link_sync_owner_stays_stock_with_general_phobos_no() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n\
         [BuildingTypes]\n0=BARR\n\
         [BARR]\nStrength=1000\nBuildingRadioLink.SyncOwner=no\n",
    ))
    .expect("building radio-link rules");
    assert!(!rules.phobos(), "[General] Phobos=no keeps Phobos off");
    let barracks = rules.object("BARR").expect("BARR");
    assert_eq!(barracks.phobos_building_radio_link_sync_owner, Some(false));
    assert!(
        barracks.building_radio_link_sync_owner(&rules),
        "with Phobos off the stock owner sync remains"
    );
}

#[test]
fn building_radio_link_sync_owner_stays_stock_when_phobos_is_off() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBuildingRadioLink.SyncOwner=no\n\
         [BuildingTypes]\n0=BARR\n\
         [BARR]\nStrength=1000\nBuildingRadioLink.SyncOwner=no\n",
    ))
    .expect("building radio-link rules");
    assert!(rules.phobos());
    rules.set_phobos_for_test(false);
    let barracks = rules.object("BARR").expect("BARR");
    assert!(
        barracks.building_radio_link_sync_owner(&rules),
        "with Phobos off the stock owner sync remains"
    );
}

#[test]
fn self_heal_gain_type_parses_nullable_and_resolves_class_defaults() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [InfantryTypes]\n0=E1\n1=E2\n\
         [VehicleTypes]\n0=ORGV\n1=MTNK\n\
         [AircraftTypes]\n0=ORCA\n\
         [BuildingTypes]\n0=BUILD\n\
         [E1]\nStrength=100\nSelfHealGainType=noheal\n\
         [E2]\nStrength=100\nSelfHealGainType=units\n\
         [ORGV]\nStrength=200\nOrganic=yes\n\
         [MTNK]\nStrength=200\nOrganic=no\n\
         [ORCA]\nStrength=200\n\
         [BUILD]\nStrength=1000\nFoundation=2x2\nSelfHealGainType=infantry\n",
    ))
    .expect("self-heal gain types");

    assert_eq!(rules.object("E1").unwrap().self_heal_gain_type(), None);
    assert_eq!(
        rules.object("E2").unwrap().self_heal_gain_type(),
        Some(crate::rules::object_type::SelfHealGainType::Units)
    );
    assert_eq!(
        rules.object("ORGV").unwrap().self_heal_gain_type(),
        Some(crate::rules::object_type::SelfHealGainType::Infantry),
        "Organic=yes vehicle keeps the class default"
    );
    assert_eq!(
        rules.object("MTNK").unwrap().self_heal_gain_type(),
        Some(crate::rules::object_type::SelfHealGainType::Units)
    );
    assert_eq!(rules.object("ORCA").unwrap().self_heal_gain_type(), None);
    assert_eq!(
        rules.object("BUILD").unwrap().self_heal_gain_type(),
        Some(crate::rules::object_type::SelfHealGainType::Infantry),
        "an explicit arm reaches a class whose default is none"
    );
}

#[test]
fn self_heal_gain_type_nullable_tokens_clear_but_empty_keeps_the_current_value() {
    use crate::rules::ini_parser::IniSection;

    let section = |value: &str| {
        let mut section = IniSection::new("MTNK".to_owned());
        section.set("SelfHealGainType", value);
        section
    };
    let base = Some(crate::rules::object_type::SelfHealGainType::NoHeal);

    assert_eq!(
        crate::rules::object_type::SelfHealGainType::read_ini(&section("<default>"), base),
        None,
        "<default> clears the override"
    );
    assert_eq!(
        crate::rules::object_type::SelfHealGainType::read_ini(&section("none"), base),
        None,
        "Phobos Nullable treats none as an unset value"
    );
    assert_eq!(
        crate::rules::object_type::SelfHealGainType::read_ini(&section("<none>"), base),
        None,
        "Phobos Nullable treats <none> as an unset value"
    );
    assert_eq!(
        crate::rules::object_type::SelfHealGainType::read_ini(&section(""), base),
        base,
        "an empty value is never read by Phobos' INI_EX, so it retains the current value"
    );
    assert_eq!(
        crate::rules::object_type::SelfHealGainType::read_ini(&section("bogus"), base),
        base,
        "an unparsed value retains the current value"
    );
}

#[test]
fn half_damage_smoke_location_retains_stock_battle_building_values() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let authored = retail
        .authored_rules
        .section("GAREFN")
        .expect("stock Allied refinery section");
    assert_eq!(
        authored.read_coord3("HalfDamageSmokeLocation1", [9, 9, 9]),
        [0, 0, 0]
    );
    assert!(!authored.is_present("HalfDamageSmokeLocation2"));

    let building = retail
        .rules
        .object("GAREFN")
        .expect("stock Allied refinery BuildingType");
    assert_eq!(
        building.category,
        crate::rules::object_type::ObjectCategory::Building
    );
    assert_eq!(building.half_damage_smoke_location1, [0, 0, 0]);
    assert_eq!(building.half_damage_smoke_location2, [0, 0, 0]);
}

#[test]
fn half_damage_smoke_location_retains_native_current_values_across_rules_layers() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=HUT\n[VehicleTypes]\n0=HUTVEH\n[HUT]\nHalfDamageSmokeLocation1=11,22,33\n\
         HalfDamageSmokeLocation2=-4,5,6\n[HUTVEH]\n\
         HalfDamageSmokeLocation1=91,92,93\nHalfDamageSmokeLocation2=-94,95,96\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[HUT]\nHalfDamageSmokeLocation1=-7,8,9\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[HUT]\nStrength=100\n"),
    );

    let rules = RuleSet::from_rules_layers(&layers).expect("production layered rules");
    let building = rules.object("HUT").expect("registered BuildingType");
    assert_eq!(building.half_damage_smoke_location1, [-7, 8, 9]);
    assert_eq!(building.half_damage_smoke_location2, [-4, 5, 6]);
    let vehicle = rules.object("HUTVEH").expect("registered VehicleType");
    assert_eq!(
        vehicle.category,
        crate::rules::object_type::ObjectCategory::Vehicle
    );
    assert_eq!(vehicle.half_damage_smoke_location1, [0; 3]);
    assert_eq!(vehicle.half_damage_smoke_location2, [0; 3]);
}

#[test]
fn invisible_in_game_forces_building_flags_and_retains_them_across_layers() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=HIDDEN\n[VehicleTypes]\n0=VISIBLE\n\
         [HIDDEN]\nInvisible=no\nInvisibleInGame=yes\nRadarVisible=yes\n\
         [VISIBLE]\nInvisible=no\nInvisibleInGame=yes\nRadarVisible=yes\n",
    ));
    let flags = |layers: &RulesLayerStack, name: &str| {
        let rules = RuleSet::from_rules_layers(layers).unwrap();
        let object = rules.object(name).unwrap();
        (
            object.invisible_in_game,
            object.invisible,
            object.radar_visible,
        )
    };
    assert_eq!(flags(&layers, "HIDDEN"), (true, true, false));
    assert_eq!(flags(&layers, "VISIBLE"), (true, false, true));

    // Clearing the building-only key does not undo earlier derived writes.
    // Invalid base-reader values retain those writes as their defaults.
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str(
            "[HIDDEN]\nInvisibleInGame=no\nInvisible=invalid\nRadarVisible=invalid\n",
        ),
    );
    assert_eq!(flags(&layers, "HIDDEN"), (false, true, false));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[HIDDEN]\nInvisible=no\nRadarVisible=yes\n"),
    );
    assert_eq!(flags(&layers, "HIDDEN"), (false, false, true));

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let lamp = retail.rules.object("INGALITE").unwrap();
    assert!(lamp.invisible_in_game && lamp.invisible);
    assert!(!lamp.radar_visible);
}

/// `RevealToAll=` through the production reader on the retail layers.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn reveal_to_all_reads_the_seven_stock_types() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut types: Vec<_> = retail
        .rules
        .all_objects()
        .filter(|object| object.reveal_to_all)
        .map(|object| object.id.as_str())
        .collect();
    types.sort_unstable();
    assert_eq!(
        types,
        [
            "GACSPH", "GADUMY", "GAWEAT", "NAIRON", "NAMISL", "YAGNTC", "YAPPET"
        ]
    );
}

#[test]
fn combatant_type_default_and_retained_layer_reads_match_original_execution() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;
    use std::fmt::Write;

    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/input_oracle/selection_navigation.json",
    ))
    .unwrap();
    let family = &native["combatant_type_histories"];
    assert_eq!(family["key"], "IsSelectableCombatant");
    assert_eq!(family["field_offset"], 0xDBC);
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=AUTHORED\n[AUTHORED]\nStrength=100\n",
    ));
    assert!(
        !RuleSet::from_rules_layers(&layers)
            .unwrap()
            .object("AUTHORED")
            .unwrap()
            .is_selectable_combatant
    );
    for constructor in family["constructors"].as_array().unwrap() {
        assert_eq!(constructor["value_before"], 0xA5);
        assert_eq!(
            constructor["value_after"], false,
            "original {} constructor",
            constructor["type_id"]
        );
    }
    let mut previous = false;
    for row in family["authored_history"].as_array().unwrap() {
        assert_eq!(row["before"].as_bool().unwrap(), previous);
        let mut text = String::new();
        for (section, values) in row["sections"].as_object().unwrap() {
            writeln!(text, "[{section}]").unwrap();
            for (key, value) in values.as_object().unwrap() {
                writeln!(text, "{key}={}", value.as_str().unwrap()).unwrap();
            }
        }
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(&text));
        let rules = RuleSet::from_rules_layers(&layers).expect("native retained-reader history");
        previous = rules.object("AUTHORED").unwrap().is_selectable_combatant;
        assert_eq!(
            previous,
            row["after"].as_bool().unwrap(),
            "original {}",
            row["id"]
        );
        for read in row["reads"].as_array().unwrap() {
            assert_eq!(read["key"], "IsSelectableCombatant");
            assert_eq!(read["reader"], "0x5295f0");
        }
    }
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn combatant_retail_rules_mode_map_reads_match_original_execution() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/input_oracle/selection_navigation.json",
    ))
    .unwrap();
    let rows = native["combatant_type_histories"]["retail_histories"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let name = row["type_id"].as_str().unwrap();
        assert_eq!(
            retail.rules.object(name).unwrap().is_selectable_combatant,
            row["final"].as_bool().unwrap(),
            "{name}: physical retail startup -> Battle -> XMP03T4 layers",
        );
    }
}

#[test]
fn flight_level_reader_and_fallback_match_original_executable() {
    #[derive(serde::Deserialize)]
    struct Row {
        raw: Option<String>,
        general: i32,
        stored: i32,
        effective: i32,
    }
    let rows: Vec<Row> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/flight_level.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 30);
    for row in rows {
        let mut ini = IniFile::from_str("[PLANE]\nStrength=100\n");
        if let Some(raw) = &row.raw {
            ini.projection_section_mut("PLANE").set("FlightLevel", raw);
        }
        let obj = ObjectType::from_ini_section(
            "PLANE",
            ini.section("PLANE").unwrap(),
            ObjectCategory::Aircraft,
        );
        assert_eq!(obj.flight_level, row.stored, "{:?}", row.raw);
        assert_eq!(
            obj.flight_level(row.general),
            row.effective,
            "{:?}",
            row.raw
        );
    }
}

#[test]
fn grinding_extension_keys_are_read_only_for_buildings() {
    use crate::rules::ini_parser::IniFile;

    let ini = IniFile::from_str(
        "[TANK]\nGrinding.AllowAllies=yes\nGrinding.AllowOwner=no\n\
         Grinding.AllowTypes=CIV\nGrinding.DisallowTypes=TANK\n\
         Grinding.PlayDieSound=no\nGrinding.Sound=Grind\nGrinding.Weapon=Gun\n\
         Grinding.Weapon.RequiredCredits=10\n",
    );
    let section = ini.section("TANK").unwrap();
    let tank = ObjectType::from_ini_section("TANK", section, ObjectCategory::Vehicle);
    assert!(
        !tank.grinding_allow_allies,
        "a vehicle ignores the building key"
    );
    assert!(tank.grinding_allow_owner);
    assert!(tank.grinding_play_die_sound);
    assert!(tank.grinding_allow_types.is_empty());
    assert!(tank.grinding_disallow_types.is_empty());
    assert_eq!(tank.grinding_sound, None);
    assert_eq!(tank.grinding_weapon, None);
    assert_eq!(tank.grinding_weapon_required_credits, 0);

    let building = ObjectType::from_ini_section("TANK", section, ObjectCategory::Building);
    assert!(building.grinding_allow_allies);
    assert!(!building.grinding_allow_owner);
    assert_eq!(building.grinding_allow_types, ["CIV"]);
    assert_eq!(building.grinding_disallow_types, ["TANK"]);
    assert!(!building.grinding_play_die_sound);
    assert_eq!(building.grinding_sound.as_deref(), Some("Grind"));
    assert_eq!(building.grinding_weapon.as_deref(), Some("Gun"));
    assert_eq!(building.grinding_weapon_required_credits, 10);
}

#[test]
fn docking_offsets_keep_sparse_radio_slots_up_to_the_contact_limit() {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::object_type::DOCK_CONTACT_LIMIT;
    use crate::rules::ruleset::RuleSet;

    let ini = IniFile::from_str(
        "[BuildingTypes]\n0=PAD\n1=SMALL\n2=EMPTY\n\
         [PAD]\nNumberOfDocks=300\n[SMALL]\nNumberOfDocks=4\n[EMPTY]\nNumberOfDocks=4\n",
    );
    let art = IniFile::from_str(
        "[PAD]\nDockingOffset255=-1,2,-3\nDockingOffset8=10,20,30\nDockingOffset0=5,6,7\n\
         dockingoffset4=7,8,9\n\
         DockingOffset03=4,5,6\nDockingOffset5=12,bad,7\nDockingOffset+6=1,2,3\n\
         [SMALL]\nDockingOffset2=11,12,13\nDockingOffset8=10,20,30\n\
         [EMPTY]\nDockingOffset256=4,5,6\nDockingOffset999999999999999999999=4,5,6\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let pads = &rules.object("PAD").unwrap().pads;
    assert_eq!(pads.len(), DOCK_CONTACT_LIMIT as usize);
    assert_eq!(pads[0].lepton_offset, (5, 6, 7));
    assert!(pads[1..8].iter().all(|p| p.lepton_offset == (0, 0, 0)));
    assert_eq!(pads[8].lepton_offset, (10, 20, 30));
    assert_eq!(pads[255].lepton_offset, (-1, 2, -3));
    let small = &rules.object("SMALL").unwrap().pads;
    assert_eq!(small.len(), 4);
    assert_eq!(small[2].lepton_offset, (11, 12, 13));
    assert_eq!(small[3].lepton_offset, (0, 0, 0));
    assert!(rules.object("EMPTY").unwrap().pads.is_empty());
}

#[test]
fn signed_dock_count_is_distinct_from_contact_capacity() {
    #[derive(serde::Deserialize)]
    struct Row {
        initial: i32,
        raw: Option<String>,
        count: i32,
        capacity: u32,
    }
    // Executed original ReadInteger call site and separate contact clamp.
    // Non-constructor defaults test the shared reader, not Rules pass lifetime.
    let rows: Vec<Row> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/building_dock_count_rules.json",
    ))
    .unwrap();
    for row in rows {
        // The native corpus supplies cached INI entries directly. Physical
        // INI loading drops empty values; preserve the reader boundary here.
        let mut ini = IniFile::from_str("[PAD]\nStrength=100\n");
        if let Some(raw) = &row.raw {
            ini.projection_section_mut("PAD").set("NumberOfDocks", raw);
        }
        let section = ini.section("PAD").unwrap();
        assert_eq!(
            section.read_int("NumberOfDocks", row.initial),
            row.count,
            "initial={} raw={:?}",
            row.initial,
            row.raw
        );
        let mut object = ObjectType::from_ini_section("PAD", section, ObjectCategory::Building);
        if row.initial == 1 {
            assert_eq!(object.number_of_docks, row.count, "{:?}", row.raw);
        } else {
            object.number_of_docks = row.count;
        }
        // VERA bounds the native capacity (`DOCK_CONTACT_LIMIT`).
        assert_eq!(
            object.dock_contact_capacity(),
            row.capacity.min(DOCK_CONTACT_LIMIT as u32),
            "{:?}",
            row.raw
        );
    }
}

use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::*;

#[test]
fn firestorm_wall_matches_original_native_reader() {
    #[derive(serde::Deserialize)]
    struct Row {
        raw: Option<String>,
        output: bool,
    }
    #[derive(serde::Deserialize)]
    struct Fixture {
        firestorm_wall: Vec<Row>,
    }
    let fixture: Fixture = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/building_body_rules.json",
    ))
    .unwrap();
    for row in fixture.firestorm_wall {
        let mut section = IniSection::new("TEST".to_string());
        if let Some(raw) = &row.raw {
            section.set("FirestormWall", raw);
        }
        let object = ObjectType::from_ini_section("TEST", &section, ObjectCategory::Building);
        assert_eq!(object.firestorm_wall, row.output, "{:?}", row.raw);
    }
}

/// Phobos `UnitTypeExt`'s three `OreGathering.*` vectors through the
/// production layered reader: an absent key retains the whole list, a
/// present one replaces it, and an `Anims=` token the AnimType array lacks
/// drops out instead of holding a null slot.
#[test]
fn ore_gathering_lists_replace_retain_and_drop_unknown_anims() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let base = IniFile::from_str(
        "[VehicleTypes]\n0=HARV\n[Animations]\n0=GATHA\n\
         [HARV]\nHarvester=yes\nOreGathering.Anims=GATHA,NOPE,GATHB\n\
         OreGathering.Tiberiums=0,1\nOreGathering.FramesPerDir=10,20\n",
    );
    let rules = RuleSet::from_rules_layers(&RulesLayerStack::new(base))
        .expect("authored phobos gather lists");
    let gathering = rules.object("HARV").expect("HARV").ore_gathering();
    assert_eq!(gathering.anims, ["GATHA"], "the unknown token drops out");
    assert_eq!(gathering.tiberiums, [0, 1]);
    assert_eq!(gathering.frames_per_dir, [10, 20]);

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=HARV\n[Animations]\n0=GATHA\n\
         [HARV]\nHarvester=yes\nOreGathering.Anims=GATHA\n\
         OreGathering.Tiberiums=0,1\nOreGathering.FramesPerDir=10,20\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[HARV]\nOreGathering.Tiberiums=2\n"),
    );
    let rules = RuleSet::from_rules_layers(&layers).expect("layered phobos gather lists");
    let gathering = rules.object("HARV").expect("HARV").ore_gathering();
    assert_eq!(gathering.tiberiums, [2], "the named list replaces");
    assert_eq!(gathering.frames_per_dir, [10, 20], "the others retain");

    let stock = RuleSet::from_rules_layers(&RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=HARV\n[HARV]\nHarvester=yes\n",
    )))
    .expect("stock harvester rules");
    assert_eq!(
        stock.object("HARV").expect("HARV").ore_gathering(),
        &crate::rules::object_type::PhobosOreGathering::default(),
        "a type authoring none keeps every empty list"
    );
}

#[test]
fn weapon_count_stops_at_the_vera_bound() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=GUN\n[GUN]\nTurretCount=1\nWeaponCount=5000\nWeapon1=AG1\n",
    ))
    .unwrap();
    let gun = rules.object("GUN").unwrap();
    assert_eq!(gun.weapon_count, WEAPON_COUNT_LIMIT);
    assert_eq!(gun.weapon_list[0].as_deref(), Some("AG1"));
}

#[test]
fn retail_mtnk_and_e1_sizes_read_through_battle_layers() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };

    assert_eq!(retail.rules.object("MTNK").unwrap().size, 3.0);
    assert_eq!(retail.rules.object("E1").unwrap().size, 1.0);
}

#[test]
fn original_eight_refinery_smoke_frames_scalar_rows() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/refinery_smoke.json",
    ))
    .unwrap();
    let rows = corpus["frames_parser"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        // Feed the original ReadInt boundary directly. A physical empty
        // INI value is removed earlier by the separate lexical loader.
        let mut section = IniSection::new("B".to_owned());
        if let Some(raw) = row["raw"].as_str() {
            section.set("RefinerySmokeFrames", raw);
        }
        let object = ObjectType::from_ini_section("B", &section, ObjectCategory::Building);
        assert_eq!(
            object.refinery_smoke_frames,
            row["output"].as_i64().unwrap() as i32,
            "{row}"
        );
    }
}

#[test]
fn turret_spins_reads_constructor_default_and_rule_layer_overrides() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=DISK\n[DISK]\nTurret=yes\n",
    ));
    assert!(
        !RuleSet::from_rules_layers(&layers)
            .unwrap()
            .object("DISK")
            .unwrap()
            .turret_spins
    );

    for (kind, patch, expected) in [
        (RulesLayerKind::LangRule, "TurretSpins=yes", true),
        (RulesLayerKind::GameMode, "TurretSpins=malformed", true),
        (RulesLayerKind::Scenario, "TurretSpins=no", false),
        (RulesLayerKind::Scenario, "TurretSpins=yes", true),
    ] {
        layers.push(kind, IniFile::from_str(&format!("[DISK]\n{patch}\n")));
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_eq!(
            rules.object("DISK").unwrap().turret_spins,
            expected,
            "{patch}"
        );
    }
}

/// The production rules reader on the stock battle source stack. DISK is
/// the authored `TurretSpins=yes` type; an ordinary tank remains the
/// default-false control.
#[test]
fn retail_flying_disk_turret_spins_reads_from_battle_rules_layers() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    assert!(retail.rules.object("DISK").unwrap().turret_spins);
    assert!(!retail.rules.object("MTNK").unwrap().turret_spins);
}

#[test]
fn techno_category_retains_stock_battle_values() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };

    assert_eq!(
        battle.rules.object("E1").expect("stock E1").techno_category,
        TechnoTypeCategory::Soldier
    );
    assert_eq!(
        battle
            .rules
            .object("MTNK")
            .expect("stock MTNK")
            .techno_category,
        TechnoTypeCategory::ArmoredFightingVehicle
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn techno_category_uses_native_names_and_current_default_per_pass() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut layers = RulesLayerStack::new((*battle.authored_rules).clone());
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[E1]\nCategory=Armored Fighting Vehicle\n[MTNK]\nCategory=AFV\n"),
    );
    let named = RuleSet::from_rules_layers(&layers).expect("production Category pass");
    assert_eq!(
        named.object("E1").expect("registered E1").techno_category,
        TechnoTypeCategory::ArmoredFightingVehicle
    );
    assert_eq!(
        named
            .object("MTNK")
            .expect("registered MTNK")
            .techno_category,
        TechnoTypeCategory::ArmoredFightingVehicle
    );

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[E1]\nCost=1\n[MTNK]\nCategory=not-a-native-category\n"),
    );
    let missing_and_unknown =
        RuleSet::from_rules_layers(&layers).expect("production Category boundaries");
    assert_eq!(
        missing_and_unknown
            .object("E1")
            .expect("registered E1")
            .techno_category,
        TechnoTypeCategory::ArmoredFightingVehicle
    );
    assert_eq!(
        missing_and_unknown
            .object("MTNK")
            .expect("registered MTNK")
            .techno_category,
        TechnoTypeCategory::Unknown
    );

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[E1]\nCategory=not-a-native-category\n[MTNK]\nCost=1\n"),
    );
    let unknown = RuleSet::from_rules_layers(&layers).expect("production layered Category");
    assert_eq!(
        unknown.object("E1").expect("registered E1").techno_category,
        TechnoTypeCategory::Unknown
    );
    assert_eq!(
        unknown
            .object("MTNK")
            .expect("registered MTNK")
            .techno_category,
        TechnoTypeCategory::Unknown
    );
}

#[test]
fn health_bar_switches_bind_and_open_the_phobos_switch() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let stock = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n",
    ))
    .expect("stock object");
    let stock = stock.object("TEST").expect("stock TEST");
    assert!(!stock.health_bar_permanent());
    assert!(!stock.health_bar_hide());
    assert!(!stock.health_bar_hide_pips());
    assert!(!stock.health_bar_permanent_pip_scale());

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n\
         HealthBar.Permanent=yes\nHealthBar.Hide=yes\n\
         HealthBar.HidePips=yes\nHealthBar.Permanent.PipScale=yes\n",
    ))
    .expect("health bar switches");
    assert!(rules.phobos(), "a HealthBar key opens the runtime switch");
    let object = rules.object("TEST").expect("TEST");
    assert!(object.health_bar_permanent());
    assert!(object.health_bar_hide());
    assert!(object.health_bar_hide_pips());
    assert!(object.health_bar_permanent_pip_scale());
}

#[test]
fn phobos_custom_pip_frames_and_offsets_bind_and_open_the_switch() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let stock = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n",
    ))
    .expect("stock object");
    let stock = stock.object("TEST").expect("stock TEST");
    assert_eq!(stock.ammo_pip_frame(), 13);
    assert_eq!(stock.empty_ammo_pip_frame(), -1);
    assert_eq!(stock.ammo_pip_wrap_start_frame(), 14);
    assert_eq!(stock.ammo_pip_size(), None);
    assert_eq!(stock.ammo_pip_offset(), [0, 0]);
    assert!(stock.show_spawns_pips());
    assert_eq!(stock.spawns_pip_frame(), 1);
    assert_eq!(stock.empty_spawns_pip_frame(), 0);
    assert_eq!(stock.spawns_pip_size(), None);
    assert_eq!(stock.spawns_pip_offset(), [0, 0]);

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n\
         AmmoPipFrame=21\nEmptyAmmoPipFrame=22\nAmmoPipWrapStartFrame=23\n\
         AmmoPipSize=2,1\nAmmoPipOffset=-3,4\nShowSpawnsPips=no\n\
         SpawnsPipFrame=5\nEmptySpawnsPipFrame=6\nSpawnsPipSize=1,-2\n\
         SpawnsPipOffset=7,-8\n",
    ))
    .expect("custom pip object");
    assert!(
        rules.phobos(),
        "an AmmoPip or SpawnsPip key opens the runtime switch"
    );
    let object = rules.object("TEST").expect("TEST");
    assert_eq!(object.ammo_pip_frame(), 21);
    assert_eq!(object.empty_ammo_pip_frame(), 22);
    assert_eq!(object.ammo_pip_wrap_start_frame(), 23);
    assert_eq!(object.ammo_pip_size(), Some([2, 1]));
    assert_eq!(object.ammo_pip_offset(), [-3, 4]);
    assert!(!object.show_spawns_pips());
    assert_eq!(object.spawns_pip_frame(), 5);
    assert_eq!(object.empty_spawns_pip_frame(), 6);
    assert_eq!(object.spawns_pip_size(), Some([1, -2]));
    assert_eq!(object.spawns_pip_offset(), [7, -8]);
}

#[test]
fn building_occupancy_rof_multipliers_and_bunker_sounds_are_nullable() {
    use crate::rules::ini_parser::IniFile;

    let ini = IniFile::from_str(
        "[BuildingTypes]\n0=BUNK\n[VehicleTypes]\n0=TANK\n\
         [BUNK]\nStrength=100\n\
         OccupyDamageMultiplier=1.5\nOccupyROFMultiplier=2.5\n\
         BunkerDamageMultiplier=.75\nBunkerROFMultMultiplier=3\n\
         BunkerWallsUpSound=TypeBunkerUp\nBunkerWallsDownSound=TypeBunkerDown\n\
         [TANK]\nStrength=100\n\
         OccupyDamageMultiplier=9\nOccupyROFMultiplier=9\n\
         BunkerDamageMultiplier=9\nBunkerROFMultMultiplier=9\n\
         BunkerWallsUpSound=BadBunkerUp\nBunkerWallsDownSound=BadBunkerDown\n",
    );
    let section = ini.section("BUNK").unwrap();
    let building = crate::rules::object_type::ObjectType::from_ini_section(
        "BUNK",
        section,
        crate::rules::object_type::ObjectCategory::Building,
    );
    assert_eq!(building.occupy_damage_multiplier(), Some(1.5));
    assert_eq!(building.occupy_rof_multiplier(), Some(2.5));
    assert_eq!(building.bunker_damage_multiplier(), Some(0.75));
    assert_eq!(building.bunker_rof_multiplier(), Some(3.0));
    assert_eq!(building.bunker_walls_up_sound(), Some(Some("TypeBunkerUp")));
    assert_eq!(
        building.bunker_walls_down_sound(),
        Some(Some("TypeBunkerDown"))
    );

    // These are BuildingTypeExt keys. The same names in a Vehicle section
    // must stay unread rather than leaking into a vehicle's fire stages.
    let tank = crate::rules::object_type::ObjectType::from_ini_section(
        "TANK",
        ini.section("TANK").unwrap(),
        crate::rules::object_type::ObjectCategory::Vehicle,
    );
    assert_eq!(tank.occupy_damage_multiplier(), None);
    assert_eq!(tank.occupy_rof_multiplier(), None);
    assert_eq!(tank.bunker_damage_multiplier(), None);
    assert_eq!(tank.bunker_rof_multiplier(), None);
    assert_eq!(tank.bunker_walls_up_sound(), None);
    assert_eq!(tank.bunker_walls_down_sound(), None);

    let cleared_ini = IniFile::from_str(
        "[BUNK]\nStrength=100\n\
         OccupyROFMultiplier=<default>\nBunkerROFMultMultiplier=<none>\n\
         BunkerWallsUpSound=\nBunkerWallsDownSound=<default>\n",
    );
    let cleared = crate::rules::object_type::ObjectType::from_ini_section(
        "BUNK",
        cleared_ini.section("BUNK").unwrap(),
        crate::rules::object_type::ObjectCategory::Building,
    );
    assert_eq!(cleared.occupy_rof_multiplier(), None);
    assert_eq!(cleared.bunker_rof_multiplier(), None);
    assert_eq!(cleared.bunker_walls_up_sound(), None);
    assert_eq!(cleared.bunker_walls_down_sound(), None);
}

#[test]
fn building_occupancy_wall_cues_retain_valid_layers_and_allow_silence() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;
    use crate::rules::sound_ini::SoundRegistry;

    let sounds = SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=WallUp\n[WallUp]\nSounds=wallup\n",
    ));
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=BUNK\n[BUNK]\nStrength=100\nBunkerWallsUpSound=WallUp\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[BUNK]\nBunkerWallsUpSound=Missing\nBunkerWallsDownSound=none\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[BUNK]\nBunkerWallsUpSound=<default>\nBunkerWallsDownSound=Missing\n"),
    );
    let processed = layers.process().unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.bind_type_sound_references(&processed, &sounds);
    let bunker = rules.object("BUNK").unwrap();
    assert_eq!(bunker.bunker_walls_up_sound(), Some(Some("WallUp")));
    assert_eq!(bunker.bunker_walls_down_sound(), Some(None));
}

#[test]
fn building_spy_effect_custom_is_read_for_phobos_without_ares() {
    use crate::rules::ini_parser::IniFile;

    let ini = IniFile::from_str(
        "[BuildingTypes]\n0=SPYHOST\n[SPYHOST]\nStrength=100\n\
         SpyEffect.Custom=yes\nSpyEffect.VictimSuperWeapon=NUKE\n",
    );
    let building = crate::rules::object_type::ObjectType::from_ini_section(
        "SPYHOST",
        ini.section("SPYHOST").unwrap(),
        crate::rules::object_type::ObjectCategory::Building,
    );
    assert!(building.phobos_spy_effect_custom());
    assert_eq!(building.spy_effect_victim_super_weapon(), Some("NUKE"));
}

#[test]
fn phobos_building_spy_effect_superweapon_layers_retain_valueable_idx_values() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let read = |layers: &RulesLayerStack| {
        let rules = RuleSet::from_rules_layers(layers).expect("layered building rules");
        let building = rules.object("HOST").expect("HOST");
        (
            building.spy_effect_victim_super_weapon().map(str::to_owned),
            building
                .spy_effect_infiltrator_super_weapon()
                .map(str::to_owned),
        )
    };

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[General]\nPhobos=yes\n[BuildingTypes]\n0=HOST\n\
         [SuperWeaponTypes]\n0=GOODSW\n[GOODSW]\nType=Nuke\n\
         [HOST]\nStrength=100\nSpyEffect.Custom=yes\n\
         SpyEffect.VictimSuperWeapon=GOODSW\n\
         SpyEffect.InfiltratorSuperWeapon=GOODSW\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str(
            "[HOST]\nSpyEffect.VictimSuperWeapon=MISSING\n\
             SpyEffect.InfiltratorSuperWeapon=<none>\n",
        ),
    );
    assert_eq!(
        read(&layers),
        (Some("GOODSW".to_owned()), None),
        "an unknown later name keeps the resolved superweapon, while `<none>` clears it"
    );

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[HOST]\nSpyEffect.VictimSuperWeapon=goodsw\n"),
    );
    assert_eq!(
        read(&layers),
        (Some("GOODSW".to_owned()), None),
        "a valid name resolves to its canonical ID and an absent key retains the prior value"
    );

    let mut late = RulesLayerStack::new(IniFile::from_str(
        "[General]\nPhobos=yes\n[BuildingTypes]\n0=HOST\n\
         [HOST]\nStrength=100\nSpyEffect.Custom=yes\n\
         SpyEffect.VictimSuperWeapon=LATESW\n",
    ));
    late.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[SuperWeaponTypes]\n0=LATESW\n[LATESW]\nType=Nuke\n"),
    );
    assert_eq!(
        read(&late),
        (None, None),
        "a building pass cannot resolve a superweapon first allocated by a later layer"
    );
}

#[test]
fn phobos_building_extensions_are_dormant_when_phobos_is_off() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n[BuildingTypes]\n0=HOST\n1=UP\n2=REPAIR\n\
         [HOST]\nStrength=100\nAdjacent.Allowed=HOST\nAdjacent.Disallowed=UP\n\
         Adjacent.Disallowed.Prohibit=yes\nAdjacent.Disallowed.ProhibitDistance=5\n\
         NoBuildAreaOnBuildup=yes\nIsDestroyableObstacle=yes\nEngineerRepairAmount=75\n\
         BuildingRepairedSound=RepairCue\nSpyEffect.Custom=yes\n\
         SpyEffect.VictimSuperWeapon=NUKE\nSpyEffect.InfiltratorSuperWeapon=NUKE\n\
         [UP]\nStrength=100\nPowersUp.Buildings=HOST\nPowersUp.Owner=all\n\
         [REPAIR]\nStrength=100\nEngineerRepairAmount=25\n",
    ))
    .unwrap();
    assert!(!rules.phobos());
    let host = rules.object("HOST").unwrap();
    assert_eq!(host.engineer_repair_amount(), 0);
    assert_eq!(host.building_repaired_sound(), None);
    assert!(host.adjacent_allowed().is_empty());
    assert!(host.adjacent_disallowed().is_empty());
    assert!(!host.adjacent_disallowed_prohibit());
    assert_eq!(host.adjacent_disallowed_prohibit_distance(), 0);
    assert!(!host.no_build_area_on_buildup());
    assert!(!host.is_destroyable_obstacle());
    assert!(!host.phobos_spy_effect_custom());
    assert_eq!(host.spy_effect_victim_super_weapon(), None);
    assert_eq!(host.spy_effect_infiltrator_super_weapon(), None);
    let upgrade = rules.object("UP").unwrap().building_upgrade();
    assert_eq!(upgrade.host(), None);
    assert!(upgrade.hosts().is_empty());
    assert_eq!(
        upgrade.owner(),
        crate::rules::phobos_shields::AffectedHouse::OWNER
    );
    assert_eq!(rules.object("REPAIR").unwrap().engineer_repair_amount(), 0);
}

#[test]
fn building_repaired_sound_keeps_explicit_silence_after_sound_binding() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::sound_ini::SoundRegistry;

    let sounds = SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=RepairCue\n[RepairCue]\nSounds=repair\n",
    ));
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=FIX\n1=MUTE\n2=INHERIT\n\
         [FIX]\nStrength=100\nBuildingRepairedSound=RepairCue\n\
         [MUTE]\nStrength=100\nBuildingRepairedSound=<none>\n\
         [INHERIT]\nStrength=100\n",
    ))
    .process()
    .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.bind_type_sound_references(&processed, &sounds);
    assert_eq!(
        rules.object("FIX").unwrap().building_repaired_sound(),
        Some(Some("RepairCue"))
    );
    assert_eq!(
        rules.object("MUTE").unwrap().building_repaired_sound(),
        Some(None),
        "explicit none must silence instead of falling back to AudioVisual"
    );
    assert_eq!(
        rules.object("INHERIT").unwrap().building_repaired_sound(),
        None
    );
}

#[test]
fn building_occupancy_reload_hash_tracks_only_active_overrides() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    // Swap only the parsed object, keeping the input file digest fixed.
    for enabled in ["yes", "no"] {
        let read = |key: &str| {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\nPhobos={enabled}\n[BuildingTypes]\n0=BUNK\n[BUNK]\nStrength=100\n{key}\n"
            )))
            .unwrap()
        };
        let mut rules = read("");
        let original = rules.simulation_config_hash();
        for key in ["BunkerROFMultMultiplier=2", "OccupyROFMultiplier=2"] {
            let mut other = read(key);
            std::mem::swap(
                rules.object_mut_for_test("BUNK").unwrap(),
                other.object_mut_for_test("BUNK").unwrap(),
            );
            assert_eq!(rules.simulation_config_hash() != original, enabled == "yes");
        }
        let mut cleared = read("BunkerROFMultMultiplier=<default>");
        std::mem::swap(
            rules.object_mut_for_test("BUNK").unwrap(),
            cleared.object_mut_for_test("BUNK").unwrap(),
        );
        assert_eq!(rules.simulation_config_hash(), original);
    }
}

#[test]
fn phobos_barracks_exit_cell_is_a_building_point2d_and_opens_the_switch() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=BARR\n[BARR]\nStrength=1000\nBarracksExitCell=2,0\n",
    ))
    .expect("building with BarracksExitCell");
    assert!(rules.phobos(), "BarracksExitCell opens the runtime switch");
    assert_eq!(
        rules.object("BARR").unwrap().phobos_barracks_exit_cell,
        Some([2, 0])
    );

    let cleared = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=BARR\n[BARR]\nStrength=1000\nBarracksExitCell=<default>\n",
    ))
    .expect("cleared BarracksExitCell");
    assert_eq!(
        cleared.object("BARR").unwrap().phobos_barracks_exit_cell,
        None,
        "<default> leaves the stock exit search in place"
    );

    let vehicle = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nBarracksExitCell=2,0\n",
    ))
    .expect("vehicle with a same-named key");
    assert_eq!(
        vehicle.object("TANK").unwrap().phobos_barracks_exit_cell,
        None
    );
    assert!(
        !vehicle.phobos(),
        "a non-building key is not read and does not enable Phobos"
    );
}
