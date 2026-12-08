//! ReadPip's frame/index trap through its production reader and type-pass owner.
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::{NativeRulesRegistryState, RulesLayerKind, RulesLayerStack};
use crate::rules::object_type::{InfantryPips, ObjectCategory};
use crate::rules::ruleset::RuleSet;

fn native() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/procedural_drawing_oracle/passenger_pips.json")
}

fn cached_ini(sections: &serde_json::Value) -> IniFile {
    let mut ini = IniFile::empty();
    for (name, keys) in sections.as_object().unwrap() {
        let mut section = IniSection::new(name.clone());
        for (key, value) in keys.as_object().unwrap() {
            section.set(key, value.as_str().unwrap());
        }
        ini.replace_first_section(section);
    }
    ini
}

#[test]
fn original_read_pip_controls_use_string_defaults_and_mapped_frames() {
    let native = native();
    assert_eq!(native["original_code_unchanged"], true);
    let controls = native["read_pip"]["controls"].as_array().unwrap();
    assert!(!controls.is_empty());
    let mut adjacent_defaults = Vec::new();
    for row in controls {
        let input = &row["input"];
        let ini = cached_ini(&input["sections"]);
        let section = ini.section(input["section"].as_str().unwrap()).unwrap();
        let current = input["default"].as_u64().unwrap() as u32;
        assert_eq!(
            section.read_pip(input["key"].as_str().unwrap(), current),
            row["result"].as_u64().unwrap() as u32,
            "{row}"
        );
        if input["raw"].is_null() && matches!(current, 11 | 12) {
            assert_eq!(row["result"], 1, "adjacent names are not pip matches");
            adjacent_defaults.push(current);
        }
    }
    assert!(adjacent_defaults.contains(&11) && adjacent_defaults.contains(&12));
    for row in native["read_pip"]["table"].as_array().unwrap() {
        let mut section = IniSection::new("PipProbe".to_owned());
        section.set("Pip", row["name"].as_str().unwrap());
        let expected = if row["in_pip_table"] == true {
            row["value"].as_u64().unwrap() as u32
        } else {
            1
        };
        assert_eq!(section.read_pip("Pip", 1), expected, "{row}");
    }
}

#[test]
fn original_infantry_pip_passes_survive_process_handoffs() {
    let corpus = &native()["read_pip"];
    let constructor = InfantryPips::default();
    assert_eq!(
        serde_json::to_value(constructor).unwrap(),
        corpus["constructor"]
    );
    let mut state = NativeRulesRegistryState::default();
    for (index, row) in corpus["section_passes"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let mut pass = cached_ini(&row["input"]["sections"]);
        if index == 0 {
            let mut registry = IniSection::new("InfantryTypes".to_owned());
            registry.set("0", "E1");
            pass.replace_first_section(registry);
        }
        assert_eq!(
            pass.section("E1").is_some(),
            row["admitted"].as_bool().unwrap()
        );
        let processed = RulesLayerStack::new(pass)
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), state)
            .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        let infantry = rules.object("E1").unwrap();
        assert_eq!(
            serde_json::json!({"pip": infantry.pip(), "occupy_pip": infantry.occupy_pip()}),
            row["after"],
            "{}",
            row["name"]
        );
        let (_, trace) = processed.into_ini_and_native_type_construction_trace();
        state = trace.into_registry_state_discarding_events();
        // Saved process state retains the actual fields, not merged-key history.
        state = serde_json::from_value(serde_json::to_value(state).unwrap()).unwrap();
    }
}

#[test]
fn retail_pip_fields_and_capacities_match_original_readers() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let native = native();
    let layers = native["readers"]["layers"].as_array().unwrap();
    let files: Vec<_> = layers
        .iter()
        .map(|row| row["file"].as_str().unwrap())
        .collect();
    assert_eq!(
        files,
        [
            "RULESMD.INI",
            "LANGRULE.INI",
            "MPBattleMD.ini",
            "XMP03T4.MAP"
        ]
    );
    assert_eq!(layers[1]["absent"], true);
    for (name, expected) in native["readers"]["type_results"].as_object().unwrap() {
        let object = retail.rules.object(name).unwrap();
        assert_eq!(
            object.pip_max(&retail.rules),
            expected["pip_max"].as_i64().unwrap() as i32,
            "{name}"
        );
        if object.category == ObjectCategory::Infantry {
            assert_eq!(
                object.pip(),
                expected["pip"].as_u64().unwrap() as u32,
                "{name}"
            );
            assert_eq!(
                object.occupy_pip(),
                expected["occupy_pip"].as_u64().unwrap() as u32,
                "{name}"
            );
        }
    }
}

/// Ares replaces ReadPip (hook 0x004748A0): a missing value keeps the current
/// frame instead of reading it as a name index, and an integer is a frame.
#[test]
fn ares_read_pip_keeps_the_frame_and_takes_integers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut section = IniSection::new("E1".to_owned());
    for (key, value) in [
        ("Named", "PersonBlue"),
        ("Number", "6"),
        ("Junk", "striped"),
    ] {
        section.set(key, value);
    }
    assert_eq!(section.read_pip("Missing", 7), 7);
    assert_eq!(section.read_pip("Named", 7), 11);
    assert_eq!(section.read_pip("Number", 7), 6);
    assert_eq!(section.read_pip("Junk", 7), 7);
}

/// NPatch item 88 / issue #2929: a keyless pass keeps the current frame; a
/// held name still scans and an unknown name still returns 1.
#[test]
fn npatch_read_pip_keeps_the_frame_without_a_key() {
    let _stock = crate::rules::ares_switch::read_ares_way(false);
    let mut section = IniSection::new("E1".to_owned());
    section.set("Named", "red");
    section.set("Junk", "junk");
    assert_eq!(section.read_pip_with("Missing", 3, true), 3);
    assert_eq!(section.read_pip_with("Missing", 11, true), 11);
    assert_eq!(section.read_pip_with("Named", 3, true), 4);
    assert_eq!(section.read_pip_with("Junk", 7, true), 1);
}

/// NPatch item 88 / issue #2929: the per-game master switch, not a build
/// feature, keeps both pip frames across a keyless later Rules pass.
#[test]
fn npatch_keeps_pips_across_keyless_rules_passes() {
    let with_npatch = || {
        let mut stack = RulesLayerStack::new(IniFile::from_str(
            "[General]\nNPatch=yes\n[InfantryTypes]\n0=E1\n\
             [E1]\nPip=white\nOccupyPip=PersonBlue\n",
        ));
        stack.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[E1]\nStrength=100\n"),
        );
        stack.process().unwrap()
    };
    let rules = RuleSet::from_processed_rules(&with_npatch()).unwrap();
    let infantry = rules.object("E1").unwrap();
    assert_eq!((infantry.pip(), infantry.occupy_pip()), (3, 11));

    let mut stock = RulesLayerStack::new(IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nPip=white\nOccupyPip=PersonBlue\n",
    ));
    stock.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[E1]\nStrength=100\n"),
    );
    let rules = RuleSet::from_processed_rules(&stock.process().unwrap()).unwrap();
    let infantry = rules.object("E1").unwrap();
    assert_eq!((infantry.pip(), infantry.occupy_pip()), (4, 1));
}
