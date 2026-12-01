//! Object type reader tests: retail and layered rules.ini reads of object
//! keys through `ObjectType::from_ini_section` and `RuleSet`.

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

use super::*;
use crate::rules::ini_parser::IniFile;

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
#[cfg(feature = "phobos")]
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
