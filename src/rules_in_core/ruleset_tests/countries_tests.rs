//! Tests of object costs and the country and side rules.

use super::*;

/// P7: per-country IncomeMult parses to PPM, defaults to the neutral 1.0×, and looks
/// up case-insensitively. The hand-written Default must NOT be a derived zero.
#[test]
fn cost_of_matches_the_original_cost_virtuals() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/cost_of.json",
    ))
    .unwrap();
    let bits = |value: &serde_json::Value| -> [NativeF32Bits; 5] {
        let bits: Vec<u32> = value
            .as_array()
            .unwrap()
            .iter()
            .map(|bits| bits.as_u64().unwrap() as u32)
            .collect();
        std::array::from_fn(|slot| NativeF32Bits::from_bits(bits[slot]))
    };
    let rows = rows.as_array().unwrap();
    for row in rows {
        let input = &row["input"];
        let cost = input["cost"].as_i64().unwrap();
        let techno = input["techno"].as_str();
        let own_cost = |kind: &str, other: i64| if techno == Some(kind) { cost } else { other };
        let free = input["free"].as_i64();
        let pads = &input["pads"];
        let key = |set: bool, line: &'static str| if set { line } else { "" };
        let separate = if input["separate_aircraft"] == 1 {
            "yes"
        } else {
            "no"
        };
        let ini = format!(
            "[General]\nSeparateAircraft={}\nPadAircraft=PAD1,PAD2\n\
                 [BuildingTypes]\n0=BUILDING\n[VehicleTypes]\n0=FREE\n\
                 [InfantryTypes]\n0=INF\n[AircraftTypes]\n0=PAD1\n1=PAD2\n\
                 [BUILDING]\nCost={cost}\n{}{}\n[FREE]\nCost={}\n[INF]\nCost={cost}\n\
                 [PAD1]\nCost={}\n{}\n[PAD2]\nCost={}\n",
            separate,
            key(free.is_some(), "FreeUnit=FREE\n"),
            key(input["build_cat"] == 5, "BuildCat=Combat"),
            own_cost("unit", free.unwrap_or(0)),
            own_cost("aircraft", pads[0].as_i64().unwrap()),
            key(input["docks"] == true, "Dock=BUILDING"),
            pads[1].as_i64().unwrap(),
        );
        let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
        let object = match techno {
            None => "BUILDING",
            Some("unit") => "FREE",
            Some("infantry") => "INF",
            Some(_) => "PAD1",
        };
        let factors = HouseCostFactors {
            country: bits(&input["country"]),
            factory_plant: bits(&input["plant"]),
            restricted_factory_plant: NativeF32Bits::ONE,
        };
        let house = (input["house"] == true).then_some(&factors);
        assert_eq!(
            rules.cost_of(rules.object(object).unwrap(), house),
            row["cost"].as_i64().unwrap() as i32,
            "native Cost_Of row {input}"
        );
    }
    assert_eq!(rows.len(), 90);
}

#[test]
fn cost_of_prices_nested_free_unit_with_its_own_restricted_factor() {
    use crate::rules::object_type::ObjectCategory;
    use crate::rules::ruleset::HouseCostFactorSource;

    struct Factors {
        outer: HouseCostFactors,
        free: HouseCostFactors,
    }
    impl HouseCostFactorSource for Factors {
        fn factors_for(&self, object: &ObjectType) -> HouseCostFactors {
            if object.category == ObjectCategory::Building {
                self.outer
            } else {
                self.free
            }
        }
    }

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=BUILDING\n[VehicleTypes]\n0=FREE\n\
         [BUILDING]\nCost=1000\nFreeUnit=FREE\n[FREE]\nCost=500\n",
    ))
    .unwrap();
    let one = HouseCostFactors {
        country: [NativeF32Bits::ONE; 5],
        factory_plant: [NativeF32Bits::ONE; 5],
        restricted_factory_plant: NativeF32Bits::ONE,
    };
    let outer = HouseCostFactors {
        restricted_factory_plant: NativeF32Bits::from_bits(0.5_f32.to_bits()),
        ..one
    };
    let factors = Factors { outer, free: one };
    assert_eq!(
        rules.cost_of_with(rules.object("BUILDING").unwrap(), Some(&outer)),
        500,
        "the building alone is discounted by its restricted factor"
    );
    assert_eq!(
        rules.cost_of_with(rules.object("BUILDING").unwrap(), Some(&factors)),
        750,
        "the FreeUnit is priced with its own (unrestricted) factor, not the building's"
    );
}

#[test]
fn country_cost_mults_read_doubles_into_floats() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nCostInfantryMult=.8\nCostUnitsMult=85%\n",
    ))
    .unwrap();
    let one = NativeF32Bits::ONE;
    assert_eq!(
        rules.country_cost_mults("americans"),
        [
            NativeF32Bits::from_bits(0.8_f32.to_bits()),
            // 0.85000000000000009 stored under the chop control word.
            NativeF32Bits::from_bits(0x3F59_9999),
            one,
            one,
            one,
        ]
    );
    assert_eq!(rules.country_cost_mults("Russians"), [one; 5]);
    assert_eq!(rules.country_cost_mults("Nowhere"), [one; 5]);
}

#[test]
fn native_income_and_purifier_field_readers_preserve_observed_bits() {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/refinery_income.json");
    let rows = corpus["reader_rows"].as_array().unwrap();
    assert_eq!(rows.len(), 12);
    for row in rows {
        let input = &row["input"];
        let field = input["field"].as_str().unwrap();
        let section = input["section"].as_str().unwrap();
        let current = NativeF32Bits::from_bits(
            u32::from_str_radix(input["default_bits"].as_str().unwrap(), 16).unwrap(),
        );
        let expected = NativeF32Bits::from_bits(
            u32::from_str_radix(row["output"]["bits"].as_str().unwrap(), 16).unwrap(),
        );
        let mut ini = IniFile::from_str(
            "[Countries]\n0=SYNTHCOUNTRY\n[SYNTHCOUNTRY]\nFixtureOnly=1\n[General]\nFixtureOnly=1\n",
        );
        if let Some(prefix) = input["prefix_raw"].as_str() {
            ini.merge(&IniFile::from_str(&format!(
                "[{section}]\n{field}={prefix}\n"
            )));
        }
        if let Some(raw) = input["raw"].as_str() {
            ini.merge(&IniFile::from_str(&format!("[{section}]\n{field}={raw}\n")));
        }
        let rules = RuleSet::from_ini(&ini).unwrap();
        let actual = match field {
            "IncomeMult" => rules.country_income_mult("SYNTHCOUNTRY"),
            "PurifierBonus" => rules.general.purifier_bonus,
            _ => unreachable!(),
        };
        assert_eq!(actual, expected, "{} {}", field, input["name"]);
        // Also compare the actual retained-default reader input, not just
        // the immutable view reconstructed from the processed layers.
        let raw = input["raw"]
            .as_str()
            .map_or(String::new(), |raw| format!("{field}={raw}\n"));
        let direct = IniFile::from_str(&format!("[{section}]\nFixtureOnly=1\n{raw}"));
        assert_eq!(
            direct
                .section(section)
                .unwrap()
                .read_double_to_float(field, current),
            expected
        );
    }
}

#[test]
fn ordered_country_side_source_identity_and_case_insensitive_lookup() {
    let ini = IniFile::from_str(
        "[Countries]\n9=Zulu\n2=Alpha\n7=Middle\n\
             [Sides]\nNorth=Alpha,Middle\nSouth=Zulu\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("country/side registries parse");

    assert_eq!(rules.country_index("zulu"), Some(CountryIdx(0)));
    assert_eq!(rules.country_index("ALPHA"), Some(CountryIdx(1)));
    assert_eq!(rules.country_index("Middle"), Some(CountryIdx(2)));
    assert_eq!(rules.country_name(CountryIdx(1)), Some("Alpha"));
    assert_eq!(rules.side_index("north"), Some(SideIdx(0)));
    assert_eq!(rules.side_index("SOUTH"), Some(SideIdx(1)));
    assert_eq!(rules.side_name(SideIdx(0)), Some("North"));
}

#[cfg(feature = "phobos")]
#[test]
fn sidebar_gdi_positions_default_the_first_side_and_read_side_sections() {
    let ini = IniFile::from_str(
        "[Countries]\n0=Alpha\n1=Beta\n2=Gamma\n\
             [Sides]\nNorth=Alpha\nSouth=Beta\nThird=Gamma\n\
             [North]\nSidebar.GDIPositions=no\n\
             [Third]\nSidebar.GDIPositions=yes\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("side sections parse");
    assert!(!rules.side_gdi_positions(0), "explicit no");
    assert!(!rules.side_gdi_positions(1), "default non-first side");
    assert!(rules.side_gdi_positions(2), "explicit yes");
    assert!(!rules.side_gdi_positions(99), "missing side is NOD");
    assert!(!rules.side_gdi_positions(-1), "negative side is NOD");

    let defaults = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Alpha\n1=Beta\n[Sides]\nNorth=Alpha\nSouth=Beta\n",
    ))
    .expect("default side positions parse");
    assert!(defaults.side_gdi_positions(0));
    assert!(!defaults.side_gdi_positions(1));
}

#[test]
fn country_color_catalog_survives_handoff_and_is_cleared_by_type_reset() {
    let first = RulesLayerStack::new(IniFile::from_str(
        "[Colors]\nLightGold=25,255,255\nGold=43,239,255\n\
             [Countries]\n0=Americans\n[Americans]\nColor=Gold\n",
    ))
    .process()
    .unwrap();
    let (_, trace) = first.into_ini_and_native_type_construction_trace();
    let second = RulesLayerStack::new(IniFile::from_str("[Americans]\nColor=UnknownName\n"))
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap();
    let rules = RuleSet::from_processed_rules(&second).unwrap();
    assert_eq!(rules.country_color_scheme("Americans"), 3);
    assert_eq!(
        rules
            .color_schemes
            .iter()
            .map(|scheme| scheme.name.as_str())
            .collect::<Vec<_>>(),
        ["LightGold", "Gold"]
    );
    let (_, trace) = second.into_ini_and_native_type_construction_trace();
    let after_reset = RulesLayerStack::new(IniFile::from_str(
        "[Colors]\nNewAccent=0,0,0\n[Countries]\n0=Americans\n\
             [Americans]\nColor=UnknownName\n",
    ))
    .process_with_fixed_art_and_registry_state(
        &IniFile::empty(),
        trace
            .into_registry_state_discarding_events()
            .destructive_reset(),
    )
    .unwrap();
    let rules = RuleSet::from_processed_rules(&after_reset).unwrap();
    assert_eq!(rules.country_color_scheme("Americans"), 0);
    assert_eq!(
        rules
            .color_schemes
            .iter()
            .map(|scheme| scheme.name.as_str())
            .collect::<Vec<_>>(),
        ["NewAccent"]
    );
}

#[test]
fn trigger_house_type_owner_uses_alias_then_id_and_native_signed_special() {
    let ini = IniFile::from_str(
        "[Countries]\n0=First\n1=Second\n2=Third\n\
             [First]\nName=Shared Alias\n\
             [Second]\nName=Shared Alias\n\
             [Third]\nName=Third Alias\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("country aliases parse");

    assert_eq!(
        rules.trigger_house_type_index("shared alias"),
        Some(CountryIdx(0)),
        "duplicate aliases keep first registration order"
    );
    assert_eq!(
        rules.trigger_house_type_index("second"),
        Some(CountryIdx(1))
    );
    assert_eq!(
        rules.trigger_house_type_index("THIRD ALIAS"),
        Some(CountryIdx(2))
    );
    assert_eq!(
        rules.trigger_house_type_index("<none>"),
        Some(CountryIdx(0))
    );
    assert_eq!(rules.trigger_house_type_index("<random>"), None);
    assert_eq!(rules.trigger_house_type_index("missing"), None);
    assert_eq!(
        rules.scenario_country_name(Some("shared alias")),
        Some("First")
    );
    assert_eq!(rules.scenario_country_name(Some("second")), Some("Second"));
}

#[test]
fn gsi_02_13_ruleset_exposes_parsed_color_add_table() {
    let ini = IniFile::from_str(
        "[ColorAdd]\n\
             First=1,2,3\n\
             StrongGreen=0,63,0\n\
             BrightWhite=31,63,31\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("ColorAdd rules parse");

    assert_eq!(rules.color_add.entries()[0].name.as_deref(), Some("First"));
    assert_eq!(rules.color_add.entries()[0].rgb, [1, 2, 3]);
    assert_eq!(
        rules.color_add.entries()[1].name.as_deref(),
        Some("StrongGreen")
    );
    assert_eq!(rules.color_add.entries()[1].rgb, [0, 63, 0]);
    assert_eq!(rules.color_add.entries()[2].rgb, [31, 63, 31]);
    assert_eq!(
        rules.color_add.entries()[15],
        crate::rules::color_add::ColorAddEntry::default()
    );
}

#[test]
fn ordered_country_side_members_do_not_allocate_unknown_country() {
    let ini = IniFile::from_str(
        "[Countries]\n0=Alpha\n\
             [Sides]\nGDI=Alpha,Beta\n\
             [Beta]\nSide=NewSide\nMultiplayPassive=yes\n",
    );
    let processed = RulesLayerStack::new(ini)
        .process()
        .expect("Side members process");
    let rules = RuleSet::from_processed_rules(&processed).expect("registered Country projects");

    assert_eq!(rules.country_index("Beta"), None);
    assert_eq!(rules.side_index("NewSide"), None);
    assert_eq!(rules.country_side_index("beta"), None);
    assert_eq!(rules.country_side_index("Alpha"), Some(SideIdx(0)));
    assert_eq!(processed.country_color_scheme("Beta"), None);
    assert_eq!(
        processed
            .native_type_construction_trace()
            .registry_state()
            .side_country_members("GDI"),
        Some([0].as_slice()),
        "ReadHouses4767C0 skips unknown Beta; its orphan body is never read",
    );
}

#[test]
fn ordered_country_side_failed_binding_keeps_the_live_vector_until_reset() {
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};

    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str("[Countries]\n0=Alpha\n"),
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .expect("cold Rules owner");
    let broken = IniFile::from_str("[Countries]\n0=Alpha\n[Sides]\nBroken=<random>\n");
    let empty_map = IniFile::empty();
    let error = owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(Some(&broken)),
            &empty_map,
        )
        .err()
        .expect("native Country[-2] binding is outside admitted Rules sources");
    assert!(matches!(
        error,
        RulesError::InvalidValue { section, key, value, .. }
            if section == "Sides" && key == "Broken" && value == "-2"
    ));

    // This next real owner transition resolves the retained Side, then
    // expands its actual signed vector. Losing the failed pass's registry
    // or replacing its vector with empty would incorrectly succeed here.
    let probe = IniFile::from_str("[Sides]\nProbe=Broken\n");
    let error = owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(Some(&probe)),
            &empty_map,
        )
        .err()
        .expect("a failed Process retains its actual Side vector");
    assert!(matches!(
        error,
        RulesError::InvalidValue { section, key, value, .. }
            if section == "Sides" && key == "Probe" && value == "-2"
    ));

    let repair = IniFile::from_str("[Sides]\nBroken=Alpha\n");
    let loaded = owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(Some(&repair)),
            &empty_map,
        )
        .expect("the corrected vector reaches the native destructive reset");
    let (rules, _, _, _) = loaded.into_parts();
    assert_eq!(rules.country_index("Alpha"), Some(CountryIdx(0)));
    assert_eq!(rules.country_side_index("Alpha"), None);
    assert_eq!(rules.side_index("Broken"), None);
    assert_eq!(rules.side_index("Probe"), None);
}

/// NPATCH #2960 (NPExt changelog item 71): an organic VehicleType (dolphin,
/// squid) keeps the country's Cost*Mult but loses the FactoryPlant discount.
/// Native `TechnoTypeClass::Cost_Of` (0x00711F00) selects the slot by RTTI
/// only and has no organic arm.
#[test]
fn npatch_an_industrial_plant_does_not_discount_organic_vehicles() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=DOLPHIN\n1=TANK\n\
         [InfantryTypes]\n[BuildingTypes]\n[AircraftTypes]\n\
         [DOLPHIN]\nCost=500\nOrganic=yes\n\
         [TANK]\nCost=500\n\
         [PLANT]\nFactoryPlant=yes\nUnitsCostBonus=0.75\n",
    ))
    .expect("organic cost fixture rules");
    let factors = HouseCostFactors {
        country: [NativeF32Bits::ONE; 5],
        factory_plant: [NativeF32Bits::from_bits(0.75_f32.to_bits()); 5],
        restricted_factory_plant: NativeF32Bits::ONE,
    };
    let cost =
        |rules: &RuleSet, name: &str| rules.cost_of(rules.object(name).unwrap(), Some(&factors));
    assert_eq!(cost(&rules, "DOLPHIN"), 375, "stock discounts the dolphin");
    assert_eq!(cost(&rules, "TANK"), 375, "stock discounts the tank");
    rules.set_npatch_fixes_for_test(true);
    assert_eq!(
        cost(&rules, "DOLPHIN"),
        500,
        "the plant skips an organic unit"
    );
    assert_eq!(cost(&rules, "TANK"), 375, "the tank keeps its discount");
}

/// Phobos reads the industrial-plant restriction keys from `[BuildingType]`.
/// They are type-level facts, and a missing key leaves the stock behaviour:
/// no target lists and no `MaxCount` cap.
#[test]
fn phobos_industrial_plant_restrictions_round_trip() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=PLANT\n1=TARGET\n2=OTHER\n\
         [PLANT]\nFactoryPlant=yes\nUnitsCostBonus=0.5\n\
         ExcludeFromMultipleFactoryBonus=yes\n\
         FactoryPlant.AllowTypes=TARGET\n\
         FactoryPlant.DisallowTypes=OTHER\n\
         FactoryPlant.MaxCount=2\n\
         [TARGET]\nCost=100\n\
         [OTHER]\nCost=100\n",
    ))
    .expect("Phobos industrial plant fixture rules");
    let plant = rules.object("PLANT").unwrap();
    assert!(plant.exclude_from_multiple_factory_bonus());
    assert_eq!(plant.factory_plant_allow_types(), &["TARGET".to_string()]);
    assert_eq!(plant.factory_plant_disallow_types(), &["OTHER".to_string()]);
    assert_eq!(plant.factory_plant_max_count(), 2);
    let target = rules.object("TARGET").unwrap();
    assert!(!target.exclude_from_multiple_factory_bonus());
    assert!(target.factory_plant_allow_types().is_empty());
    assert_eq!(target.factory_plant_max_count(), -1);
}

/// A game that authors a factory restriction must not agree with one that
/// does not; the keys decide prices and build speed in a match.
#[test]
fn phobos_factory_restriction_keys_enter_the_rules_digest() {
    let base = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=PLANT\n1=TARGET\n\
         [PLANT]\nFactoryPlant=yes\nBuildingsCostBonus=0.5\n\
         [TARGET]\nCost=100\n",
    ))
    .unwrap();
    let same = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=PLANT\n1=TARGET\n\
         [PLANT]\nFactoryPlant=yes\nBuildingsCostBonus=0.5\n\
         [TARGET]\nCost=100\n",
    ))
    .unwrap();
    assert_eq!(base.simulation_config_hash(), same.simulation_config_hash());
    let restricted = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=PLANT\n1=TARGET\n\
         [PLANT]\nFactoryPlant=yes\nBuildingsCostBonus=0.5\n\
         FactoryPlant.AllowTypes=TARGET\nFactoryPlant.MaxCount=1\n\
         [TARGET]\nCost=100\n",
    ))
    .unwrap();
    assert_ne!(
        base.simulation_config_hash(),
        restricted.simulation_config_hash()
    );
}
