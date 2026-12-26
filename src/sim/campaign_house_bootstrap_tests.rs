//! Original campaign House5009B0/500B40/4F54A0/4F6EC0 comparisons.
//! The native numeric-ID prior covers selected Country/Side/SuperType
//! constructors only. Tests replay that segment; it is not full Rules Pcount.

use serde_json::Value;

use super::initialize_campaign_current_house;
use super::initialize_map_roster_houses;
use super::{
    AuthoredCampaignStart, FreshScenarioPrefix, FreshScenarioPrefixError, ScenarioBootstrapRng,
};
use crate::map::campaign_manifest::{CampaignGrant, CampaignManifest, ManifestControlScope};
use crate::map::houses::is_allied_with;
use crate::map::houses::{HouseRoster, parse_house_roster};
use crate::map::map_file::MapFile;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::rng::SimRng;
use crate::sim::scenario_bootstrap::prefix_plan::AuthoredCampaignLaunch;
use crate::sim::scenario_session::{ScenarioDescriptor, ScenarioGameMode};
use crate::sim::world::Simulation;

fn corpus() -> Value {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/input_oracle/campaign_start_houses.json",
    ))
    .unwrap();
    native
}

fn cached_sections(sections: &Value) -> IniFile {
    let mut ini_sections = Vec::new();
    for (name, entries) in sections.as_object().unwrap() {
        let mut section = IniSection::new(name.clone());
        // These fixtures record contiguous numbered House entries. Preserve
        // their input registration order despite JSON's sorted object keys.
        if name == "Houses" {
            let entries = entries.as_object().unwrap();
            for index in 0..entries.len() {
                let key = index.to_string();
                section.set(&key, entries[&key].as_str().unwrap());
            }
        } else {
            for (key, value) in entries.as_object().unwrap() {
                section.set(key, value.as_str().unwrap());
            }
        }
        ini_sections.push(section);
    }
    IniFile::from_sections_for_test(ini_sections)
}

#[test]
fn campaign_country_color_reader_matches_original_full_country_controls() {
    let native = corpus();
    let controls = &native["color_controls"];
    let mut colors = IniSection::new("Colors".to_string());
    for scheme in controls["registry"].as_array().unwrap() {
        if scheme["shade_count"] != 1 {
            continue;
        }
        let name = scheme["name"].as_str().unwrap();
        let value = controls["physical_colors"]
            .get(name)
            .or_else(|| controls["synthetic_colors"].get(name))
            .unwrap()
            .as_str()
            .unwrap();
        colors.set(name, value);
    }
    let mut countries = IniSection::new("Countries".to_string());
    countries.set("0", "Control");
    let catalog = IniFile::from_sections_for_test([colors, countries]);
    let rows = controls["country_rows"].as_array().unwrap();
    assert_eq!(rows.len(), 24);
    for row in rows {
        let mut root = catalog.clone();
        root.merge(&cached_sections(&row["setup_sections"]));
        let before = RulesLayerStack::new(root).process().unwrap();
        assert_eq!(
            before.country_color_scheme("Control"),
            Some(i32_at(row, "before")),
            "original511850 setup {row}",
        );
        let (_, trace) = before.into_ini_and_native_type_construction_trace();
        let input = if let Some(physical) = row["physical_ini"].as_str() {
            IniFile::from_str(physical)
        } else {
            cached_sections(&row["sections"])
        };
        let mut continuation = RulesLayerStack::new(IniFile::empty());
        continuation.push(RulesLayerKind::Scenario, input);
        let after = continuation
            .process_with_fixed_art_and_registry_state(
                &IniFile::empty(),
                trace.into_registry_state_discarding_events(),
            )
            .unwrap();
        let rules = crate::rules::ruleset::RuleSet::from_processed_rules(&after).unwrap();
        assert_eq!(
            rules.country_color_scheme("Control"),
            i32_at(row, "after"),
            "original511850 field+C0 {row}",
        );
    }
}

fn i32_at(row: &Value, key: &str) -> i32 {
    row[key].as_i64().unwrap() as i32
}

fn le_bits(value: &Value) -> u64 {
    let hex = value.as_str().unwrap();
    let bytes: Vec<u8> = hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    u64::from_le_bytes(bytes.try_into().unwrap())
}

fn assert_houses(
    sim: &Simulation,
    roster: &HouseRoster,
    rules: &crate::rules::ruleset::RuleSet,
    rows: &Value,
    id_offset: i32,
) {
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), sim.houses.order().len());
    for (index, expected) in rows.iter().enumerate() {
        let owner = sim.houses.order()[index];
        let actual = &sim.houses[&owner];
        assert_eq!(
            sim.interner.resolve(owner),
            expected["name"].as_str().unwrap()
        );
        assert_eq!(
            actual.native_unique_id(),
            Some(i32_at(expected, "id").wrapping_add(id_offset))
        );
        assert_eq!(actual.side_index() as i32, i32_at(expected, "side"));
        assert_eq!(
            actual.country().map(|id| sim.interner.resolve(id)),
            expected["country"].as_str()
        );
        assert_eq!(actual.is_human(), expected["human"].as_bool().unwrap());
        assert_eq!(
            actual.player_control(),
            expected["player_control"].as_bool().unwrap()
        );
        assert_eq!(actual.difficulty() as i32, i32_at(expected, "difficulty"));
        assert_eq!(actual.tech_level(), i32_at(expected, "tech_level"));
        assert_eq!(actual.current_iq(), i32_at(expected, "iq"));
        assert_eq!(actual.authored_iq(), i32_at(expected, "iq"));
        assert_eq!(
            actual.economy().scenario_credits(),
            i32_at(expected, "scenario_credits")
        );
        assert_eq!(actual.economy().credits(), i32_at(expected, "balance"));
        assert_eq!(actual.authored_edge(), i32_at(expected, "edge"));
        assert_eq!(
            actual.team_creation().ratio(),
            i32_at(expected, "ratio_ai_trigger_team")
        );
        assert_eq!(
            actual.scenario_team_ratios(),
            ["ratio_aircraft", "ratio_infantry", "ratio_units"].map(|key| i32_at(expected, key))
        );
        for (name, value) in [
            "firepower",
            "groundspeed",
            "airspeed",
            "armor",
            "rof",
            "cost",
            "build_time",
            "repair_delay",
            "build_delay",
        ]
        .into_iter()
        .zip(actual.scalar_difficulty_biases())
        {
            assert_eq!(
                value.bits(),
                le_bits(&expected["doubles"][name]),
                "House{index} {name}"
            );
        }
        let (timer, initial_delay) = actual.native_attack_timer().unwrap();
        assert_eq!(
            [timer.start_frame(), timer.duration(), initial_delay],
            ["start", "duration", "initial_delay"]
                .map(|key| i32_at(&expected["attack_timer"], key))
        );
        let timer = actual.team_creation().timer();
        assert_eq!(
            [timer.start_frame(), timer.duration()],
            ["start", "duration"].map(|key| i32_at(&expected["team_timer"], key))
        );
        // The palette owner exposes logical Colors indexes; native registers
        // paired1/53-shade schemes and ReadColor selects the odd member.
        assert_eq!(
            u32::from(roster.houses[index].color.0),
            expected["initial_color_index"].as_u64().unwrap() as u32 / 2,
            "House{index} {} inherited/authored Color",
            roster.houses[index].name
        );
        let mask = expected["alliance_mask"].as_u64().unwrap() as u32;
        for (target_index, target) in roster.houses.iter().enumerate() {
            if index != target_index {
                assert_eq!(
                    is_allied_with(
                        sim.house_alliances.as_map(),
                        &roster.houses[index].name,
                        &target.name
                    ),
                    mask & 1u32.wrapping_shl(target_index as u32) != 0,
                    "House{index} -> House{target_index}"
                );
            }
        }
        assert_eq!(
            sim.super_weapons[&owner].len(),
            rules.super_weapon_order.len()
        );
        let supers = expected["supers"].as_array().unwrap();
        assert_eq!(supers.len(), rules.super_weapon_order.len());
        for (name, expected) in rules.super_weapon_order.iter().zip(supers) {
            assert_eq!(name, expected["type_name"].as_str().unwrap());
            let actual = &sim.super_weapons[&owner][&sim.interner.get(name).unwrap()];
            assert_eq!(
                actual.native_unique_id(),
                Some(i32_at(expected, "id").wrapping_add(id_offset))
            );
            assert_eq!(
                actual.charge_start_tick(),
                i32_at(&expected["charge_timer"], "start")
            );
            assert_eq!(
                actual.charge_duration(),
                i32_at(&expected["charge_timer"], "duration")
            );
            assert_eq!(actual.is_active(), expected["granted"].as_bool().unwrap());
            assert_eq!(actual.is_ready(), expected["charged"].as_bool().unwrap());
            assert_eq!(
                actual.is_suspended(),
                expected["on_hold"].as_bool().unwrap()
            );
        }
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn campaign_house_segment_matches_six_stock_rows_and_nine_startup_controls() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let root = IniFile::from_bytes(assets.get_ref("RULESMD.INI").unwrap()).unwrap();
    let art = IniFile::from_bytes(assets.get_ref("ARTMD.INI").unwrap()).unwrap();
    let native = corpus();
    assert_eq!(native["stock_rows"].as_array().unwrap().len(), 6);
    let mut compared = 0;
    for row in native["stock_rows"]
        .as_array()
        .unwrap()
        .iter()
        .chain(native["controls"].as_array().unwrap().iter())
    {
        if row["scenario_init"].as_i64() != Some(2) || row["name"] == "missing_houses_fallback" {
            // Native fallback is outside the authored stock-roster admission;
            // counter-zero live CanAlly is outside ScenarioInit's bypass.
            continue;
        }
        let ini = if let Some(filename) = row["filename"].as_str() {
            IniFile::from_bytes(assets.get_ref(filename).unwrap()).unwrap()
        } else {
            cached_sections(&row["sections"])
        };
        let mut source = root.clone();
        source.merge(&cached_sections(&row["rule_sections_override"]));
        let mut process = NativeRulesProcessOwner::from_cold_start_sources(
            source,
            None,
            art.clone(),
            std::sync::Arc::default(),
            Default::default(),
        )
        .unwrap();
        let (rules, _, _, receipt) = process
            .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &ini)
            .unwrap()
            .into_parts();
        let expected_types: Vec<_> = row["superweapon_types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value["name"].as_str().unwrap())
            .collect();
        assert_eq!(rules.super_weapon_order, expected_types);
        assert_eq!(rules.super_weapon_order.len(), 12);
        assert_eq!(
            rules.general.attack_delay.to_bits(),
            le_bits(&row["rules"]["ai_attack_delay_bits"])
        );
        assert_eq!(
            rules.general.game_speed_bias.to_bits(),
            le_bits(&row["rules"]["game_speed_bias_bits"])
        );
        let roster = parse_house_roster(&ini, &rules.color_schemes, Some(&rules));
        let mut sim = Simulation::from_descriptor(&ScenarioDescriptor {
            seed: row["seed"].as_u64().unwrap() as u32,
            ..Default::default()
        });
        sim.session
            .initialize_campaign_startup(
                i32_at(row, "option"),
                i32_at(row, "mission_number"),
                None,
                0,
                crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                None,
            )
            .unwrap();
        sim.native_unique_ids = Some(NativeUniqueIdCursor::begin_campaign_prefix(
            0,
            row["id_before"].as_u64().unwrap() as usize - 1_000_000,
        ));
        sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
        sim.main_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
        sim.mapgen_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["mapgen"].as_str().unwrap());
        initialize_map_roster_houses(&mut sim, &roster, &rules, Some(&ini));
        assert_houses(&sim, &roster, &rules, &row["houses"], 0);
        initialize_campaign_current_house(&mut sim.session, &mut sim.houses, &ini);
        assert_houses(&sim, &roster, &rules, &row["final_houses"], 0);
        let current = sim.session.current_house().unwrap();
        assert_eq!(
            sim.interner.resolve(current),
            row["current_house_name"].as_str().unwrap()
        );
        assert_eq!(
            sim.houses[&current].native_unique_id(),
            Some(i32_at(row, "current_house_id"))
        );
        assert_eq!(
            sim.native_unique_ids.as_ref().unwrap().current_raw(),
            row["id_after"].as_u64().unwrap() as u32
        );
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            row["rng_after"]["scenario"].as_str().unwrap()
        );
        assert_eq!(
            sim.main_rng.native_state_hex(),
            row["rng_after"]["main"].as_str().unwrap()
        );
        assert_eq!(
            sim.mapgen_rng.native_state_hex(),
            row["rng_after"]["mapgen"].as_str().unwrap()
        );
        let saved = serde_json::to_vec(&sim.houses[&current]).unwrap();
        let restored: crate::sim::house_state::HouseState = serde_json::from_slice(&saved).unwrap();
        assert_eq!(
            restored.native_unique_id(),
            sim.houses[&current].native_unique_id()
        );
        assert_eq!(
            restored.scalar_difficulty_biases(),
            sim.houses[&current].scalar_difficulty_biases()
        );
        assert_eq!(
            restored.economy().scenario_credits(),
            sim.houses[&current].economy().scenario_credits()
        );
        if let Some(filename) = row["filename"].as_str() {
            let map = MapFile::from_bytes(assets.get_ref(filename).unwrap()).unwrap();
            let descriptor = ScenarioDescriptor {
                seed: row["seed"].as_u64().unwrap() as u32,
                ..Default::default()
            };
            let mut bootstrap = ScenarioBootstrapRng::new(descriptor.seed);
            bootstrap.install_process_mapgen_continuation(
                SimRng::from_native_state_hex_for_test(
                    row["rng_before"]["mapgen"].as_str().unwrap(),
                )
                .mapgen_continuation(),
            );
            let (fresh, projection) = bootstrap
                .into_fresh_staged_simulation(
                    &descriptor,
                    FreshScenarioPrefix::Campaign {
                        network: None,
                        native_rules_receipt: receipt,
                        rules: &rules,
                        map_data: &map,
                        house_roster: &roster,
                        difficulty: i32_at(row, "option"),
                        mission_counter: i32_at(row, "mission_number"),
                        game_options: None,
                        campaign_index: 0,
                        restart_carry_over:
                            crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    },
                )
                .unwrap();
            assert!(
                projection.is_none(),
                "campaigns do not synthesize an offline start plan"
            );
            let first = fresh.houses.order()[0];
            // Rebase the bounded native House segment against the actual
            // Rules receipt. This validates House allocation order without
            // asserting that the native fixture established full Pcount.
            let offset = fresh.houses[&first]
                .native_unique_id()
                .unwrap()
                .wrapping_sub(i32_at(&row["final_houses"][0], "id"));
            assert_houses(&fresh, &roster, &rules, &row["final_houses"], offset);
            assert_eq!(
                fresh.scenario_rng.native_state_hex(),
                row["rng_after"]["scenario"].as_str().unwrap()
            );
            assert_eq!(
                fresh.main_rng.native_state_hex(),
                row["rng_after"]["main"].as_str().unwrap()
            );
            assert_eq!(
                fresh.mapgen_rng.native_state_hex(),
                row["rng_after"]["mapgen"].as_str().unwrap()
            );
            assert!(
                fresh.entities().is_empty() && fresh.terrain_objects.objects().is_empty(),
                "the actual House generation completes before Fill and every object section"
            );
        }
        compared += 1;
    }
    assert_eq!(compared, 15);
}

#[test]
fn fresh_campaign_constructs_registered_supers_without_supported_dispatch_bodies() {
    // House4F6202..4F6290 and Super6CAF90 use the registered type pointer,
    // not its Type+B4 dispatch. campaign_start.py --houses executes the same
    // constructors with twelve freshly registered, unread (Type=-1) types.
    let root = IniFile::from_str(
        "[Colors]\nLightGold=25,255,255\nGold=43,239,255\n\
         [Countries]\n0=Americans\n[Americans]\nColor=Gold\n\
         [General]\nTeamDelays=1,1,1\n\
         [SuperWeaponTypes]\n0=KnownDispatch\n1=UnknownDispatch\n2=UnreadType\n\
         [KnownDispatch]\nType=PsychicReveal\n\
         [UnknownDispatch]\nType=FutureExtension\n",
    );
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    let map = MapFile::from_bytes(
        b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
          [Basic]\nPlayer=KnownHouse\n\
          [Houses]\n0=KnownHouse\n1=OtherHouse\n\
          [KnownHouse]\nCountry=Americans\n\
          [OtherHouse]\nCountry=Americans\n",
    )
    .unwrap();
    let (rules, _, _, receipt) = process
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    assert_eq!(
        rules.super_weapon_order,
        ["KnownDispatch", "UnknownDispatch", "UnreadType"]
    );
    assert!(rules.super_weapon("KnownDispatch").is_some());
    for name in ["UnknownDispatch", "UnreadType"] {
        assert_eq!(
            rules.super_weapon(name).unwrap().kind,
            crate::rules::superweapon_type::SuperWeaponKind::NoEffect
        );
    }
    let roster = parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let (sim, projection) = ScenarioBootstrapRng::new(31)
        .into_fresh_staged_simulation(
            &ScenarioDescriptor {
                seed: 31,
                ..Default::default()
            },
            FreshScenarioPrefix::Campaign {
                network: None,
                native_rules_receipt: receipt,
                rules: &rules,
                map_data: &map,
                house_roster: &roster,
                difficulty: 1,
                mission_counter: 1,
                game_options: None,
                campaign_index: 0,
                restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
            },
        )
        .expect("registered Super instances do not require a supported launch body");
    assert!(projection.is_none());
    assert_eq!(sim.houses.order().len(), 2);
    for &owner in sim.houses.order() {
        let house_id = sim.houses[&owner].native_unique_id().unwrap();
        let supers = &sim.super_weapons[&owner];
        assert_eq!(supers.len(), 3);
        for (index, name) in rules.super_weapon_order.iter().enumerate() {
            let instance = &supers[&sim.interner.get(name).unwrap()];
            assert_eq!(
                instance.native_unique_id(),
                Some(house_id + index as i32 + 1)
            );
            assert!(!instance.is_active() && !instance.is_ready() && !instance.is_suspended());
        }
    }
}

fn fresh_repeated_house_campaign_fixture() -> Simulation {
    let root = IniFile::from_str(
        "[Colors]\nLightGold=25,255,255\nGold=43,239,255\n\
         [Countries]\n0=Americans\n[Americans]\nColor=Gold\n\
         [General]\nTeamDelays=1,1,1\n",
    );
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    let map = MapFile::from_bytes(
        b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
          [Basic]\nPlayer=GDI\n\
          [Houses]\n0=GDI\n1=GDI\n2=gdi\n3=Nod\n\
          [GDI]\nCountry=Americans\nAllies=gdi,Nod\n\
          [gdi]\nCountry=Americans\nAllies=GDI,Nod\n\
          [Nod]\nCountry=Americans\nAllies=GDI,Nod\n",
    )
    .unwrap();
    let (rules, _, _, receipt) = process
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    let roster = parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    assert_eq!(roster.houses.len(), 4);
    let (sim, projection) = ScenarioBootstrapRng::new(31)
        .into_fresh_staged_simulation(
            &ScenarioDescriptor {
                seed: 31,
                ..Default::default()
            },
            FreshScenarioPrefix::Campaign {
                network: None,
                native_rules_receipt: receipt,
                rules: &rules,
                map_data: &map,
                house_roster: &roster,
                difficulty: 1,
                mission_counter: 1,
                game_options: None,
                campaign_index: 0,
                restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
            },
        )
        .expect("repeated [Houses] entries keep their House-array positions");
    assert!(projection.is_none());
    sim
}

#[test]
fn fresh_campaign_keeps_repeated_house_names_at_distinct_indices_and_ally_bits() {
    let sim = fresh_repeated_house_campaign_fixture();
    let order = sim.houses.order();
    assert_eq!(order.len(), 4);
    for (index, expected) in ["GDI", "GDI", "gdi", "Nod"].into_iter().enumerate() {
        assert_eq!(
            sim.houses[&order[index]].native_scenario_name(),
            Some(expected)
        );
        assert_eq!(sim.house_display_name(order[index]), expected);
    }
    assert_eq!(sim.interner.resolve(order[0]), "GDI");
    assert_eq!(sim.interner.resolve(order[1]), "\0HOUSE:1:GDI");
    assert_eq!(sim.interner.resolve(order[2]), "\0HOUSE:2:gdi");
    assert_eq!(sim.interner.resolve(order[3]), "Nod");
    assert_eq!(
        Simulation::scenario_house_named(&sim.houses, "GDI"),
        Some(order[0])
    );
    assert_eq!(
        Simulation::scenario_house_named(&sim.houses, "gdi"),
        Some(order[2])
    );
    assert_eq!(
        Simulation::scenario_house_named(&sim.houses, "Nod"),
        Some(order[3])
    );
    let allied = |asker, other| {
        sim.house_alliances
            .is_allied(&sim.interner, order[asker], order[other])
    };
    // [GDI] resolves `gdi` at index 2 and `Nod` at index 3.
    assert!(!allied(0, 1));
    assert!(allied(0, 2));
    assert!(allied(0, 3));
    // Both exact GDI entries read the same section but remain separate rows.
    assert!(allied(1, 2));
    assert!(allied(1, 3));
    assert!(!allied(1, 0));
    // [gdi] `Allies=GDI` resolves the first GDI (index 0), not index 1.
    assert!(allied(2, 0));
    assert!(!allied(2, 1));
    assert!(allied(2, 3));
    // [Nod] resolves GDI at index 0 and Nod itself at index 3.
    assert!(allied(3, 0));
    assert!(!allied(3, 1));
    assert!(!allied(3, 2));
}

#[test]
fn repeated_house_save_round_trip_keeps_internal_keys_display_names_and_allies() {
    use crate::sim::snapshot::GameSnapshot;

    let mut sim = fresh_repeated_house_campaign_fixture();
    let before = sim.houses.order().to_vec();
    sim.session.set_current_house_for_test(Some(before[1]));
    // Stock in-scenario load restarts Scenario RNG from Seed(0).
    *sim.scenario_rng_mut_for_test() = crate::sim::rng::SimRng::new(0);
    let expected_hash = sim.state_hash();
    let bytes = GameSnapshot::save_validated(&sim, 0, 0, "repeated houses", 0);
    let mut restored = GameSnapshot::load_validated(&bytes, 0, 0, sim.session().map_name())
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();

    assert_eq!(restored.state_hash(), expected_hash);
    let order = restored.houses.order().to_vec();
    assert_eq!(order.len(), 4);
    for (index, (expected_name, expected_key)) in [
        ("GDI", "GDI"),
        ("GDI", "\0HOUSE:1:GDI"),
        ("gdi", "\0HOUSE:2:gdi"),
        ("Nod", "Nod"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            restored.houses[&order[index]].native_scenario_name(),
            Some(expected_name)
        );
        assert_eq!(restored.house_display_name(order[index]), expected_name);
        assert_eq!(restored.interner.resolve(order[index]), expected_key);
    }
    assert_eq!(restored.session.current_house(), Some(order[1]));
    let allied = |asker, other| {
        restored
            .house_alliances
            .is_allied(&restored.interner, order[asker], order[other])
    };
    assert!(allied(0, 2) && allied(0, 3) && !allied(0, 1));
    assert!(allied(1, 2) && allied(1, 3) && !allied(1, 0));
    assert!(allied(2, 0) && allied(2, 3) && !allied(2, 1));
    assert!(allied(3, 0) && !allied(3, 1) && !allied(3, 2));
}

#[test]
fn fresh_campaign_rejects_an_absent_stock_roster_instead_of_fabricating_offline_houses() {
    assert!(matches!(
        campaign_roster_error(""),
        FreshScenarioPrefixError::MissingCampaignHouseRoster
    ));
}

#[test]
fn fresh_campaign_cannot_borrow_a_country_from_a_later_house() {
    assert!(matches!(
        campaign_roster_error("[Houses]\n0=First\n1=Later\n[Later]\nCountry=New\n"),
        FreshScenarioPrefixError::MissingCampaignCountryRegistry
    ));
}

fn campaign_roster_error(rows: &str) -> FreshScenarioPrefixError {
    let ini =
        IniFile::from_str("[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n");
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        ini,
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    let source = format!("[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n{rows}");
    let map = MapFile::from_bytes(source.as_bytes()).unwrap();
    let (rules, _, _, receipt) = process
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    let roster = parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let result = ScenarioBootstrapRng::new(31).into_fresh_staged_simulation(
        &ScenarioDescriptor::default(),
        FreshScenarioPrefix::Campaign {
            network: None,
            native_rules_receipt: receipt,
            rules: &rules,
            map_data: &map,
            house_roster: &roster,
            difficulty: 1,
            mission_counter: 1,
            game_options: None,
            campaign_index: 0,
            restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
        },
    );
    result.err().expect("invalid campaign roster was accepted")
}

#[test]
fn fresh_campaign_constructs_missing_countries_before_their_first_house() {
    for retail in [true, false] {
        assert_campaign_country_registration(retail);
    }
}

fn assert_campaign_country_registration(retail: bool) {
    let root = IniFile::from_str(
        "[Colors]\nLightGold=25,255,255\nGold=43,239,255\n\
         [Countries]\n0=Americans\n1=ABCDEFGHIJKLMNOPQRSTUVWX\n\
         [Americans]\nName=America\nColor=Gold\n\
         [ABCDEFGHIJKLMNOPQRSTUVWX]\nMultiplayPassive=yes\nWallOwner=no\n\
         [SuperWeaponTypes]\n0=KnownDispatch\n[KnownDispatch]\nType=PsychicReveal\n\
         [General]\nTeamDelays=1,1,1\n",
    );
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    process.set_retail_pathfinding(retail);
    let map = MapFile::from_bytes(
        b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
          [Basic]\nPlayer=KnownHouse\n\
          [Houses]\n0=KnownHouse\n1=Americans2 House\n2=Repeat\n3=Absent\n4=Long\n5=Twin\n6=Original\n\
          [KnownHouse]\nCountry=America\n\
          [Americans2 House]\nCountry=Americans2\n\
          [Americans2]\nColor=Gold\nMultiplayPassive=yes\nWallOwner=no\n\
          [Repeat]\nCountry=AMERICANS2\n\
          [Long]\nCountry=AnUnregisteredCountryLongerThanTheStoredName\n\
          [Twin]\nCountry=ABCDEFGHIJKLMNOPQRSTUVWX2\n\
          [Original]\nCountry=ABCDEFGHIJKLMNOPQRSTUVWX\n",
    )
    .unwrap();
    let (rules, _, _, receipt) = process
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    let restored = process
        .project_saved_scenario_rules(process.saved_scenario_rules().unwrap())
        .unwrap();
    for projection in [&rules, &restored] {
        assert_eq!(projection.general.astar_corridor, !retail);
        assert_eq!(projection.country_index("Americans2").unwrap().0, 2);
        assert_eq!(projection.country_color_scheme("Americans2"), 0);
        assert!(!projection.country_multiplay_passive("Americans2"));
        assert!(projection.country_wall_owner("Americans2"));
        assert_eq!(
            projection
                .country_index("AnUnregisteredCountryLon")
                .unwrap()
                .0,
            3
        );
    }
    let roster = parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let (sim, _) = ScenarioBootstrapRng::new(31)
        .into_fresh_staged_simulation(
            &ScenarioDescriptor {
                seed: 31,
                ..Default::default()
            },
            FreshScenarioPrefix::Campaign {
                network: None,
                native_rules_receipt: receipt,
                rules: &rules,
                map_data: &map,
                house_roster: &roster,
                difficulty: 1,
                mission_counter: 1,
                game_options: None,
                campaign_index: 0,
                restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
            },
        )
        .unwrap();
    let houses: Vec<_> = sim
        .houses
        .order()
        .iter()
        .map(|id| &sim.houses[id])
        .collect();
    let countries: Vec<_> = houses
        .iter()
        .map(|house| sim.interner.resolve(house.country().unwrap()))
        .collect();
    assert_eq!(
        &countries[..5],
        [
            "Americans",
            "Americans2",
            "Americans2",
            "Americans",
            "AnUnregisteredCountryLon"
        ]
    );
    let twin = countries[5];
    let original = countries[6];
    assert_eq!(original, "ABCDEFGHIJKLMNOPQRSTUVWX");
    assert!(!houses[5].multiplay_passive());
    assert!(houses[6].multiplay_passive());
    assert!(!sim.interner.house_is_passive(houses[5].name()));
    assert!(sim.interner.house_is_passive(houses[6].name()));
    for projection in [&rules, &restored] {
        let slot = projection.country_index(twin).unwrap();
        assert_eq!(slot.0, 4);
        assert_eq!(
            crate::sim::world::house_by_country_index(&sim.interner, &sim.houses, slot, projection),
            Some(sim.houses.order()[5])
        );
        assert_eq!(projection.country_name(slot), Some(original));
        assert_eq!(projection.country_index(original).unwrap().0, 1);
        assert!(projection.country_wall_owner(twin));
        assert!(!projection.country_wall_owner(original));
    }
    // One house and one super per row, plus a country on rows 1, 4 and 5.
    let first = houses[0].native_unique_id().unwrap();
    let offsets: Vec<_> = houses
        .iter()
        .map(|house| house.native_unique_id().unwrap() - first)
        .collect();
    assert_eq!(offsets, [0, 3, 5, 7, 10, 13, 15]);
}

fn authored_start(difficulty: i32) -> AuthoredCampaignStart {
    let manifest = CampaignManifest::read(
        "campaign.ini",
        b"[Stage Start]\nMap=first.map\n[Roles Start]\nLead=One\nSupport=Two\n\
          [Grants Start]\nSupport.Computer=UnitsOnly\n"
            .as_slice(),
    )
    .unwrap();
    AuthoredCampaignStart::from_stage(&manifest.stages[0], 0, difficulty, Default::default())
        .unwrap()
}

fn construct_authored_campaign(
    start: &AuthoredCampaignStart,
    local_source: Option<i8>,
) -> Simulation {
    construct_authored_campaign_with_map(
        start,
        local_source,
        b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
          [Basic]\nPlayer=One\n[Houses]\n0=One\n1=Two\n2=Computer\n\
          [One]\nCountry=Americans\nCredits=10\nPlayerControl=Yes\n\
          [Two]\nCountry=Americans\nCredits=10\n\
          [Computer]\nCountry=Americans\nCredits=10\nPlayerControl=Yes\n",
    )
}

fn construct_authored_campaign_with_map(
    start: &AuthoredCampaignStart,
    local_source: Option<i8>,
    map_bytes: &[u8],
) -> Simulation {
    let root = IniFile::from_str(
        "[Colors]\nLightGold=25,255,255\nGold=43,239,255\n\
         [Countries]\n0=Americans\n[Americans]\nColor=Gold\n\
         [General]\nTeamDelays=1,1,1\nCampaignMoneyDeltaEasy=250\nCampaignMoneyDeltaHard=-150\n",
    );
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    let map = MapFile::from_bytes(map_bytes).unwrap();
    let (rules, _, _, receipt) = process
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    let roster = parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    ScenarioBootstrapRng::new(31)
        .into_fresh_staged_simulation(
            &ScenarioDescriptor::default(),
            FreshScenarioPrefix::Campaign {
                native_rules_receipt: receipt,
                rules: &rules,
                map_data: &map,
                house_roster: &roster,
                difficulty: 1,
                mission_counter: 1,
                game_options: None,
                campaign_index: 0,
                restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                network: Some(AuthoredCampaignLaunch {
                    start,
                    mode: ScenarioGameMode::Wol,
                    local_source,
                }),
            },
        )
        .unwrap()
        .0
}

#[test]
fn authored_manifest_house_references_stay_case_insensitive_and_take_first_roster_match() {
    use crate::sim::control_authority::ControlScope;

    // Manifest House references are authored VERA IDs compared without ASCII
    // case (docs/en/campaign-manifest.md and CampaignStage::validate_house_names;
    // read_grant rejects a primary-House target case-insensitively). When the map
    // carries both spellings, the first roster entry matching case-insensitively
    // takes the role and grant; native FromName for live objects stays byte-exact.
    let manifest = CampaignManifest::read(
        "campaign.ini",
        b"[Stage Start]\nMap=first.map\n[Roles Start]\nLead=gdi\nSupport=Nod\n\
          [Grants Start]\nsupport.GDI=UnitsOnly\n"
            .as_slice(),
    )
    .unwrap();
    let stage = &manifest.stages[0];
    stage.validate_house_names(["GDI", "gdi", "Nod"]).unwrap();
    let start = AuthoredCampaignStart::from_stage(stage, 0, 1, Default::default()).unwrap();
    let sim = construct_authored_campaign_with_map(
        &start,
        Some(0),
        b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
          [Basic]\nPlayer=GDI\n[Houses]\n0=GDI\n1=gdi\n2=Nod\n\
          [GDI]\nCountry=Americans\nCredits=10\nPlayerControl=Yes\n\
          [gdi]\nCountry=Americans\nCredits=10\n\
          [Nod]\nCountry=Americans\nCredits=10\n",
    );
    let order = sim.houses.order();
    assert_eq!(order.len(), 3);
    assert_eq!(sim.house_display_name(order[0]), "GDI");
    assert_eq!(sim.house_display_name(order[1]), "gdi");
    assert_eq!(
        Simulation::scenario_house_named(&sim.houses, "gdi"),
        Some(order[1])
    );
    assert!(sim.houses[&order[0]].is_human());
    assert!(sim.houses[&order[2]].is_human());
    assert!(!sim.houses[&order[1]].is_human());
    assert_eq!(
        sim.control_scope_for_source(0, order[0]),
        ControlScope::OwnFull
    );
    assert_eq!(
        sim.control_scope_for_source(1, order[2]),
        ControlScope::OwnFull
    );
    assert_eq!(
        sim.control_scope_for_source(1, order[0]),
        ControlScope::UnitsOnly
    );
    assert_eq!(
        sim.control_scope_for_source(0, order[2]),
        ControlScope::None
    );
    assert_eq!(
        sim.control_scope_for_source(1, order[1]),
        ControlScope::None
    );
}

#[test]
fn authored_roles_receive_player_difficulty_and_credits_on_easy_and_hard() {
    for (difficulty, balance) in [(0, 1250), (2, 850)] {
        let sim = construct_authored_campaign(&authored_start(difficulty), Some(0));
        let second = &sim.houses[&sim.interner.get("Two").unwrap()];
        assert!(second.is_human() && !second.player_control());
        assert_eq!(
            (second.difficulty(), second.economy().credits()),
            (HouseDifficulty::from_native(difficulty).unwrap(), balance),
        );
        let opponent = &sim.houses[&sim.interner.get("Computer").unwrap()];
        assert!(!opponent.is_human() && opponent.player_control());
        assert_eq!(
            opponent.difficulty(),
            HouseDifficulty::from_native(2 - difficulty).unwrap()
        );
        assert_eq!(opponent.economy().credits(), 1000);
    }
}

#[test]
fn shared_campaign_players_control_one_house_with_one_budget_and_the_same_state() {
    use crate::sim::control_authority::ControlScope;

    let manifest = CampaignManifest::read(
        "campaign.ini",
        b"[Stage Start]\nMap=first.map\nMaxPlayers=4\n".as_slice(),
    )
    .unwrap();
    let stage = &manifest.stages[0];
    let start = AuthoredCampaignStart::for_players(stage, 0, 0, Default::default(), 3).unwrap();
    let first = construct_authored_campaign(&start, Some(0));
    let player = first.interner.get("One").unwrap();
    let computer = first.interner.get("Computer").unwrap();
    assert_eq!(
        first
            .houses
            .in_order()
            .filter(|house| house.is_human())
            .count(),
        1
    );
    assert_eq!(first.houses[&player].economy().credits(), 1250);
    assert_eq!(
        first
            .session
            .network_sources(first.houses.len())
            .collect::<Vec<_>>(),
        [(0, 0), (1, 0), (2, 0)]
    );
    for source in 0..3 {
        assert_eq!(
            first.control_scope_for_source(source, player),
            ControlScope::OwnFull
        );
        assert_eq!(
            first.control_scope_for_source(source, computer),
            ControlScope::None
        );
    }
    assert_eq!(
        first.control_scope_for_source(3, player),
        ControlScope::None
    );
    let hash = first.state_hash();
    for source in [Some(1), Some(2), None] {
        let client = construct_authored_campaign(&start, source);
        assert_eq!(client.session.watcher(), source.is_none());
        assert_eq!(client.session.local_shared_house_source(), source);
        assert_eq!(client.session.current_house(), Some(player));
        assert_eq!(client.state_hash(), hash);
    }
}

#[test]
fn shared_campaign_role_grants_follow_each_controller_but_not_another_role_on_the_house() {
    use crate::sim::control_authority::ControlScope;

    let mut start = authored_start(1);
    start.roles[0].house = "Two".into();
    start.roles.push(start.roles[1].clone());
    let sim = construct_authored_campaign(&start, Some(2));
    let player = sim.interner.get("Two").unwrap();
    let other = sim.interner.get("Computer").unwrap();
    assert_eq!(sim.session.current_house(), Some(player));
    for source in 0..3 {
        assert_eq!(
            sim.control_scope_for_source(source, player),
            ControlScope::OwnFull
        );
        assert_eq!(
            sim.control_scope_for_source(source, other),
            if source == 0 {
                ControlScope::None
            } else {
                ControlScope::UnitsOnly
            }
        );
    }
    let json = serde_json::to_string(&start).unwrap();
    let rebuilt: AuthoredCampaignStart = serde_json::from_str(&json).unwrap();
    assert_eq!(
        sim.state_hash(),
        construct_authored_campaign(&rebuilt, Some(0)).state_hash()
    );
    start.roles[2].house = "One".into();
    assert!(start.validate().is_err());
}

/// Players sharing the map's own `Player=` house look it up by its owner key,
/// so one that repeats an earlier name in another case is still found.
#[test]
fn shared_players_of_a_repeated_house_name_find_their_own_house() {
    const MAP: &str = "[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
        [Basic]\nPlayer=gdi\n[Houses]\n0=GDI\n1=gdi\n\
        [GDI]\nCountry=Americans\n[gdi]\nCountry=Americans\nPlayerControl=Yes\n";
    let manifest = CampaignManifest::read(
        "campaign.ini",
        b"[Stage Start]\nMap=first.map\nMaxPlayers=2\n".as_slice(),
    )
    .unwrap();
    let start =
        AuthoredCampaignStart::for_players(&manifest.stages[0], 0, 0, Default::default(), 2)
            .unwrap();
    let sim = construct_authored_campaign_with_map(&start, Some(0), MAP.as_bytes());
    let ini = IniFile::from_str(MAP);
    let roster = crate::map::houses::parse_house_roster(&ini, &[], None);
    let keys = start.primary_house_names(&roster, &ini).unwrap();
    assert_eq!(keys, ["\0HOUSE:1:gdi"; 2]);
    let owner = sim.interner.get(&keys[0]).unwrap();
    assert_eq!(owner, sim.houses.order()[1]);
    assert!(sim.houses[&owner].is_human());
}

#[test]
fn shared_campaign_replay_count_is_bounded_and_exclusive_to_implicit_players() {
    let manifest = CampaignManifest::read(
        "campaign.ini",
        b"[Stage Start]\nMap=first.map\nMaxPlayers=4\n".as_slice(),
    )
    .unwrap();
    let solo =
        AuthoredCampaignStart::from_stage(&manifest.stages[0], 0, 1, Default::default()).unwrap();
    let mut encoded = serde_json::to_value(&solo).unwrap();
    assert!(encoded.get("shared_players").is_none());
    let legacy: AuthoredCampaignStart = serde_json::from_value(encoded.clone()).unwrap();
    assert_eq!(legacy.player_count(), 1);
    for count in [0, 1, 129] {
        encoded["shared_players"] = count.into();
        let bad: AuthoredCampaignStart = serde_json::from_value(encoded.clone()).unwrap();
        assert!(bad.validate().is_err());
    }
    let mut named = serde_json::to_value(authored_start(1)).unwrap();
    named["shared_players"] = 2.into();
    let bad: AuthoredCampaignStart = serde_json::from_value(named).unwrap();
    assert!(bad.validate().is_err());
}

#[test]
fn authored_campaign_local_source_changes_only_the_view() {
    let start = authored_start(1);
    let first = construct_authored_campaign(&start, Some(0));
    let second = construct_authored_campaign(&start, Some(1));
    assert_eq!(second.session.game_mode(), ScenarioGameMode::Wol);
    assert_eq!(second.session.local_shared_house_source(), Some(1));
    assert_eq!(second.session.current_house(), second.interner.get("Two"));
    let target = second.interner.get("Computer").unwrap();
    assert_eq!(
        second.control_scope_for_source(1, target),
        crate::sim::control_authority::ControlScope::UnitsOnly
    );
    assert_eq!(first.state_hash(), second.state_hash());
    let watcher = construct_authored_campaign(&start, None);
    assert!(watcher.session.watcher());
    assert_eq!(watcher.session.local_shared_house_source(), None);
    assert_eq!(watcher.houses.len(), first.houses.len());
    assert_eq!(watcher.state_hash(), first.state_hash());
}

#[test]
fn authored_start_rejects_unknown_and_conflicting_grants_before_construction() {
    let start = authored_start(0);
    assert!(start.validate().is_ok());
    let mut unknown = start.clone();
    unknown.grants[0].role = "Watcher".into();
    assert!(
        unknown
            .validate()
            .unwrap_err()
            .to_string()
            .contains("unknown campaign role")
    );
    let mut conflicting = start;
    conflicting.grants.push(CampaignGrant {
        role: "support".into(),
        house: "computer".into(),
        scope: ManifestControlScope::FullControl,
    });
    assert!(
        conflicting
            .validate()
            .unwrap_err()
            .to_string()
            .contains("repeats its grant")
    );
}
