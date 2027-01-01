//! Committed order voices through the production Simulation owner. Native
//! Capture708DC0/Enter709020/Harvest709060 fallback to Move708FC0; the
//! QueueMegaMission6FFCBD enable gate precedes the reached sound function.

use super::Simulation;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::rng::{SimRng, trace_draws};
use crate::sim::world::network_commands::network_command_queues;
use crate::sim::world::selection_voice::attack_voice_request;
use crate::sim::world::selection_voice::deploy_voice_request;
use crate::sim::world::selection_voice::order_voice_request;
use crate::sim::world::selection_voice::selection_voice_request;
use crate::sim::world::selection_voice::voice_request_from_list;
use crate::sim::world::sim_state_access::install_control_grants;
use crate::sim::world::sim_state_access::install_network_timing;
use crate::sim::world::sim_state_access::install_session_mode;
use crate::sim::world::world_orders::house_is_human_player;

// Ares replaces VoiceAttack's choice (TechnoClass_SelectFiringVoice
// 1004B1D0, hook 0x7090A8): `ares_firing_voice_tiers_fall_through`.
#[test]
fn retail_attack_acknowledgement_spends_the_original_singleton_main_draw() {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;

    let corpus = crate::test_fixture::json("tools/spatial_oracle/attack_order_voice.json");
    let row = corpus["voice_controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "stock_mtnk_target")
        .unwrap();
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut sim = Simulation::with_seed(row["input"]["seed"].as_u64().unwrap());
    let local = sim.interner.intern("Local");
    sim.session.set_current_house_for_test(Some(local));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.houses
        .register(HouseState::new(local, 0, None, true, 0, 10));
    let type_ref = sim.interner.intern("MTNK");
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            local,
            Health::new(retail.rules.object("MTNK").unwrap().strength),
            type_ref,
            EntityCategory::Unit,
            0,
            5,
            false,
        ));
    assert_eq!(
        sim.main_rng.native_state_hex(),
        row["output"]["main_before_hex"].as_str().unwrap()
    );
    let scenario = sim.scenario_rng.logical_state();
    let mapgen = sim.mapgen_rng.logical_state();
    let (_, draws) = trace_draws(|| {
        order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &retail.rules,
            1,
            "VoiceAttack",
            None,
            true,
        )
    });
    // Original6FFBE0 ->7090A0 calls Main65C780 at709193, even for
    // the actual stock singleton. The original selector's secondary-NULL
    // return occurs before any target read; no Rust modulo supplies this golden.
    assert_eq!(
        serde_json::json!(draws.iter().map(|draw| &draw["value"]).collect::<Vec<_>>()),
        row["output"]["main_draws"]
    );
    assert_eq!(
        sim.main_rng.native_state_hex(),
        row["output"]["main_after_hex"].as_str().unwrap()
    );
    assert_eq!(sim.scenario_rng.logical_state(), scenario);
    assert_eq!(sim.mapgen_rng.logical_state(), mapgen);
}

#[test]
fn delegated_voice_follows_the_local_source_without_changing_the_shared_hash() {
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
    use crate::sim::scenario_session::ScenarioGameMode;

    let (mut sim, rules, actor) = scene_with_input(
        "VoiceSelect=Move\nVoiceMove=Move\nVoiceAttack=Attack\nVoiceDeploy=Enter\n",
        &serde_json::json!({"actor_owner": "other"}),
    );
    install_session_mode(&mut sim.session, &mut sim.mapgen_rng, ScenarioGameMode::Lan);
    install_network_timing(&mut sim.session, 10);
    network_command_queues(
        &sim.substrate.entities,
        &mut sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        sim.replaying_recorded_commands,
    )
    .install_timing(0, std::num::NonZeroU8::new(5).unwrap(), [0, 1]);
    sim.session
        .install_shared_house_sources(vec![0, 0], Some(0));
    install_control_grants(
        &mut sim.session,
        &sim.houses,
        vec![ControlGrant {
            source: 0,
            house: 1,
            level: ControlGrantLevel::UnitsOnly,
        }],
    )
    .unwrap();
    let shared = sim.state_hash();

    let (selected, draws) = trace_draws(|| {
        selection_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.main_rng,
            &sim.houses,
            &rules,
            actor,
            true,
        )
    });
    assert_eq!((selected, draws.len()), (Some("Move"), 1));
    let (moving, draws) = trace_draws(|| {
        order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceMove",
            None,
            true,
        )
    });
    assert_eq!((moving, draws.len()), (Some("Move"), 1));
    let (attacking, draws) = trace_draws(|| {
        order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceAttack",
            None,
            true,
        )
    });
    assert_eq!((attacking, draws.len()), (Some("Attack"), 1));
    let (deploying, draws) = trace_draws(|| {
        deploy_voice_request(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
            actor,
            true,
        )
    });
    assert_eq!((deploying, draws.len()), (Some("Enter"), 0));
    assert_eq!(sim.state_hash(), shared);

    sim.session
        .install_shared_house_sources(vec![0, 0], Some(1));
    let (selected, draws) = trace_draws(|| {
        selection_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.main_rng,
            &sim.houses,
            &rules,
            actor,
            true,
        )
    });
    assert_eq!((selected, draws.len()), (None, 0));
    let (moving, draws) = trace_draws(|| {
        order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceMove",
            None,
            true,
        )
    });
    assert_eq!((moving, draws.len()), (None, 1));
    assert_eq!(
        deploy_voice_request(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
            actor,
            true
        ),
        None
    );
    assert_eq!(sim.state_hash(), shared);

    let neutral = sim.interner.get("Other").unwrap();
    sim.houses
        .get_mut(&neutral)
        .unwrap()
        .set_multiplay_passive_for_test(true);
    let (selected, draws) = trace_draws(|| {
        selection_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.main_rng,
            &sim.houses,
            &rules,
            actor,
            true,
        )
    });
    assert_eq!((selected, draws.len()), (None, 1));
}

fn scene(body: &str) -> (Simulation, RuleSet, u64) {
    scene_with_input(body, &serde_json::json!({}))
}

fn scene_with_input(body: &str, input: &serde_json::Value) -> (Simulation, RuleSet, u64) {
    let ini = IniFile::from_str(&format!(
        "[InfantryTypes]\n0=ENGINEER\n[ENGINEER]\nStrength=100\n{body}"
    ));
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    let native_sounds: String = input["voice_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_i64().filter(|id| *id >= 0))
        .enumerate()
        .map(|(index, id)| format!("Native{index}=Sound{id}\n"))
        .collect();
    let sounds = SoundRegistry::from_ini(&IniFile::from_str(&format!(
        "[SoundList]\n0=Move\n1=Enter\n2=Capture\n3=Harvest\n4=Attack\n5=Special\n{native_sounds}"
    )));
    rules.bind_type_sound_references(&ini, &sounds);
    scene_for_rules(
        rules,
        input,
        "ENGINEER",
        crate::map::entities::EntityCategory::Infantry,
    )
}

fn scene_for_rules(
    rules: RuleSet,
    input: &serde_json::Value,
    type_name: &str,
    category: crate::map::entities::EntityCategory,
) -> (Simulation, RuleSet, u64) {
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;

    let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap_or(1));
    let local = sim.interner.intern("Local");
    let other = sim.interner.intern("Other");
    let actor_owner = match input["actor_owner"].as_str().unwrap_or("local") {
        "local" => local,
        "other" => other,
        other => panic!("unknown native actor owner {other}"),
    };
    let type_ref = sim.interner.intern(type_name);
    sim.session.set_current_house_for_test(Some(local));
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
            input["mode"].as_u64().unwrap_or(1) != 0,
        ),
    );
    sim.houses
        .register(HouseState::new(local, 0, None, true, 0, 10));
    let mut other_house = HouseState::new(
        other,
        1,
        None,
        input["other_human"].as_bool().unwrap_or(false),
        0,
        10,
    );
    other_house
        .set_player_control_for_test(input["other_player_control"].as_bool().unwrap_or(false));
    sim.houses.register(other_house);
    let id = 1;
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            id,
            0,
            0,
            0,
            0,
            actor_owner,
            Health::new(rules.object(type_name).unwrap().strength),
            type_ref,
            category,
            0,
            5,
            false,
        ));
    (sim, rules, id)
}

fn move_control_rules(corpus: &serde_json::Value, reader_case: &str) -> RuleSet {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::test_fixture::ini_sections;

    // The action fixture supplies a positive-health MTNK actor shell. Its
    // voice fields come only from the linked original raw reader history.
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n",
    ));
    for row in corpus["readers"]["layers"].as_array().unwrap() {
        if row["absent"] != true {
            layers.push(RulesLayerKind::Scenario, ini_sections(&row["selected"]));
        }
    }
    if reader_case != "stock" {
        let mut found = false;
        for row in corpus["readers"]["retained_controls"].as_array().unwrap() {
            layers.push(
                RulesLayerKind::Scenario,
                ini_sections(&row["input"]["sections"]),
            );
            if row["name"] == reader_case {
                found = true;
                break;
            }
        }
        assert!(found, "native raw reader history {reader_case}");
    }
    let processed = layers.process().unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let sounds = SoundRegistry::from_ini(&ini_sections(&corpus["readers"]["sound"]["selected"]));
    rules.bind_type_sound_references(processed.ini(), &sounds);
    rules
}

fn assert_move_voice_request(corpus: &serde_json::Value, row: &serde_json::Value, rules: RuleSet) {
    let label = row["name"].as_str().unwrap();
    let input = &row["input"];
    let output = &row["output"];
    let sound_name = |index: i64| {
        corpus["readers"]["sound"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|sound| sound["fixture_index"] == index)
            .unwrap()["name"]
            .as_str()
            .unwrap()
    };
    let voices: Vec<_> = input["voice_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|index| sound_name(index.as_i64().unwrap()).to_owned())
        .collect();
    assert_eq!(
        rules.object("MTNK").unwrap().voice_move(),
        voices,
        "{label}"
    );
    let (mut sim, rules, actor) = scene_for_rules(
        rules,
        input,
        "MTNK",
        crate::map::entities::EntityCategory::Unit,
    );
    // A declared native action boundary, before event encoding/audio. These
    // complete states are installed once, never reseeded between draws.
    sim.main_rng =
        SimRng::from_native_state_hex_for_test(output["main_before_hex"].as_str().unwrap());
    sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(output["scenario_before_hex"].as_str().unwrap());
    sim.mapgen_rng =
        SimRng::from_native_state_hex_for_test(output["mapgen_before_hex"].as_str().unwrap());
    let enabled = input["voices_enabled"].as_bool().unwrap();
    let entry = input["caller_entry"].as_str().unwrap();
    let field = match entry {
        "0x006FFBE0" | "0x00708FC0" => "VoiceMove",
        "0x00709020" => "VoiceEnter",
        "0x00708DC0" => "VoiceCapture",
        "0x00709060" => "VoiceHarvest",
        other => panic!("unhandled native order voice {other}"),
    };
    let human = house_is_human_player(
        &sim.session,
        &sim.houses,
        sim.entities().get(actor).unwrap().owner(),
    );
    let world = sim.state_hash();
    let (request, draws) = trace_draws(|| {
        if entry == "0x00708FC0" && !enabled {
            // Direct disabled VoiceMove bypasses QueueMegaMission's earlier
            // caller gate, while still consuming the production-bound list.
            voice_request_from_list(
                &mut sim.main_rng,
                rules.object("MTNK").unwrap().voice_move(),
                enabled,
                human,
            )
        } else {
            order_voice_request(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.main_rng,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &rules,
                actor,
                field,
                None,
                enabled,
            )
        }
    });
    let queued = request.map_or_else(
        || output["queued_voice_before"].as_i64().unwrap(),
        |name| {
            corpus["readers"]["sound"]["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|sound| sound["name"] == name)
                .expect("queued name belongs to the fixed native catalog")["fixture_index"]
                .as_i64()
                .unwrap()
        },
    );
    assert_eq!(
        queued, output["queued_voice_after"],
        "{label}: native request"
    );
    assert_eq!(
        serde_json::json!(draws.iter().map(|draw| &draw["value"]).collect::<Vec<_>>()),
        output["main_draws"],
        "{label}: raw draw count/order"
    );
    for (stream, actual, key) in [
        ("main", sim.main_rng.native_state_hex(), "main_after_hex"),
        (
            "scenario",
            sim.scenario_rng.native_state_hex(),
            "scenario_after_hex",
        ),
        (
            "mapgen",
            sim.mapgen_rng.native_state_hex(),
            "mapgen_after_hex",
        ),
    ] {
        assert_eq!(
            actual,
            output[key].as_str().unwrap(),
            "{label}: full {stream}"
        );
    }
    assert_eq!(
        sim.state_hash(),
        world,
        "{label}: voice has no world effect"
    );
    for expected in output["main_next_four"].as_array().unwrap() {
        assert_eq!(
            u64::from(sim.main_rng.next_u32()),
            expected.as_u64().unwrap(),
            "{label}"
        );
    }
}

#[test]
fn move_voice_matches_original_linked_readers_fallbacks_and_all_streams() {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/move_order_voice.json");
    let rows = corpus["voice_controls"].as_array().unwrap();
    assert_eq!(rows.len(), 18, "all original action controls");
    for row in rows {
        assert_move_voice_request(
            corpus,
            row,
            move_control_rules(corpus, row["input"]["reader_case"].as_str().unwrap()),
        );
    }
}

#[test]
#[ignore = "slow; requires retail Battle map rules and fixed sound catalog"]
fn retail_move_voice_matches_original_fixed_reader_and_request() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let corpus = crate::test_fixture::json("tools/spatial_oracle/move_order_voice.json");
    let row = corpus["voice_controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "stock_caller")
        .unwrap();
    assert_move_voice_request(corpus, row, retail.rules.clone());
}

fn attack_control_rules(corpus: &serde_json::Value, input: &serde_json::Value) -> RuleSet {
    use std::collections::BTreeMap;

    let names: BTreeMap<_, _> = corpus["readers"]["sound"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["fixture_index"].as_i64().unwrap(),
                row["name"].as_str().unwrap(),
            )
        })
        .collect();
    let mut catalog = String::from("[SoundList]\n");
    for (index, name) in &names {
        catalog.push_str(&format!("{index}={name}\n"));
    }
    let sounds = SoundRegistry::from_ini(&IniFile::from_str(&catalog));
    let type_name = input["type_name"].as_str().unwrap();
    let voices = input["voice_ids"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|id| names.get(&id.as_i64().unwrap()).copied())
        .collect::<Vec<_>>()
        .join(",");
    let mut body = format!("[VehicleTypes]\n0={type_name}\n");
    if type_name != "MTNK" {
        body.push_str("1=MTNK\n[MTNK]\nStrength=300\n");
    }
    body.push_str(&format!(
        "[BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=750\n\
         [{type_name}]\nStrength=300\nVoiceAttack={voices}\n"
    ));
    for (key, id) in [
        "VoicePrimaryWeaponAttack",
        "VoicePrimaryEliteWeaponAttack",
        "VoiceSecondaryWeaponAttack",
        "VoiceSecondaryEliteWeaponAttack",
    ]
    .into_iter()
    .zip(input["weapon_voice_slots"].as_array().unwrap())
    {
        if let Some(name) = names.get(&id.as_i64().unwrap()) {
            body.push_str(&format!("{key}={name}\n"));
        }
    }
    if input["null_weapon"] != true {
        body.push_str("Primary=VOICE_CONTROL\n");
    }
    match input["selector_boundary"].as_i64() {
        Some(1) => {
            // The native component supplies index1 at its declared selector
            // seam. Use the existing gunner owner to reach the same index,
            // rather than duplicating selection in the voice implementation.
            // Ares validates index1 against WeaponCount. Both original
            // secondary rows keep that record's weapon pointer null.
            body.push_str("TurretCount=1\nWeaponCount=2\nWeapon1=VOICE_CONTROL\n");
        }
        Some(-1) => body.push_str("DeployFire=yes\nDeployFireWeapon=-1\n"),
        None | Some(0) => {}
        other => panic!("unhandled native selector boundary {other:?}"),
    }
    body.push_str(&format!(
        "[VOICE_CONTROL]\nDamage={}\nAmbientDamage={}\nProjectile=VOICE_PROJECTILE\n",
        input["damage"].as_i64().unwrap(),
        input["ambient_damage"].as_i64().unwrap(),
    ));
    if input["missing_warhead"] != true {
        body.push_str("Warhead=VOICE_WARHEAD\n[VOICE_WARHEAD]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n");
    }
    body.push_str("[VOICE_PROJECTILE]\nAG=yes\nAA=yes\n");
    if let Some(name) = names.get(&input["voice_ifv_repair"].as_i64().unwrap()) {
        body.push_str(&format!("[AudioVisual]\nVoiceIFVRepair={name}\n"));
    }
    let ini = IniFile::from_str(&body);
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.bind_type_sound_references(&ini, &sounds);
    rules
}

// Ares replaces VoiceAttack's choice (TechnoClass_SelectFiringVoice
// 1004B1D0, hook 0x7090A8): `ares_firing_voice_tiers_fall_through`.
#[test]
fn attack_voice_matches_native_target_slots_rng_and_queue_admission() {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::{Health, TargetKind};
    use crate::sim::game_entity::GameEntity;
    use crate::util::native_x87::NativeF32Bits;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let corpus = crate::test_fixture::json("tools/spatial_oracle/attack_order_voice.json");
    let sound_name = |index: i64| {
        corpus["readers"]["sound"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["fixture_index"].as_i64() == Some(index))
            .unwrap()["name"]
            .as_str()
            .unwrap()
    };
    let mut full_requests = 0;
    let mut unbound_vector_kernel = 0;
    let mut native_faults = 0;
    for row in corpus["voice_controls"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        let input = &row["input"];
        let output = &row["output"];
        let type_name = input["type_name"].as_str().unwrap();
        let (mut sim, rules, actor) = scene_for_rules(
            attack_control_rules(&corpus, input),
            input,
            type_name,
            EntityCategory::Unit,
        );
        let object = rules.object(type_name).unwrap();
        let entity = sim.substrate.entities.get_mut(actor).unwrap();
        entity.veterancy.set_raw_for_test(NativeF32Bits::from_bits(
            input["raw_veterancy_bits"].as_u64().unwrap() as u32,
        ));
        // A stale opposite cache cannot choose the weapon voice tier.
        entity
            .veterancy
            .set_rank_cache_for_test(if input["raw_veterancy_bits"] == 0 {
                0
            } else {
                2
            });
        if let Some(index) = input["selector_boundary"].as_i64() {
            if index == -1 {
                entity.set_unit_simple_deploy_for_test(true, false, false);
            } else {
                entity.set_gunner_weapon(index as i32, object, rules.ares());
            }
        }
        let target = if input["null_target"] == true {
            None
        } else {
            let type_ref = sim.interner.intern(input["target_type"].as_str().unwrap());
            let owner = sim.interner.get("Other").unwrap();
            let category = if input["target_type"] == "GAPOWR" {
                EntityCategory::Structure
            } else {
                EntityCategory::Unit
            };
            sim.substrate
                .entities
                .insert_pair(GameEntity::new_at_frame_zero_for_test(
                    2,
                    4,
                    0,
                    0,
                    0,
                    owner,
                    Health::new(100),
                    type_ref,
                    category,
                    0,
                    5,
                    false,
                ));
            Some(TargetKind::Entity(2))
        };
        assert_eq!(
            sim.main_rng.native_state_hex(),
            output["main_before_hex"].as_str().unwrap(),
            "{name}"
        );
        let scenario = sim.scenario_rng.native_state_hex();
        let mapgen = sim.mapgen_rng.native_state_hex();
        let hash = sim.state_hash();
        let enabled = input["voices_enabled"].as_bool().unwrap();
        let direct = input["caller_entry"] == "0x007090A0";
        let unbound = input["voice_ids"] == serde_json::json!([-1]);
        let unbound_voices = [String::new()];
        let human = house_is_human_player(
            &sim.session,
            &sim.houses,
            sim.entities().get(actor).unwrap().owner(),
        );
        let (result, draws) = trace_draws(|| {
            catch_unwind(AssertUnwindSafe(|| {
                if unbound {
                    // Original ReadSoundList never binds -1. This deliberately
                    // prepared vector belongs only to the shared list kernel.
                    voice_request_from_list(&mut sim.main_rng, &unbound_voices, enabled, human)
                } else if direct {
                    attack_voice_request(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &mut sim.main_rng,
                        &sim.house_alliances,
                        &sim.houses,
                        Some(&sim.bombs),
                        Some(&sim.substrate.occupancy),
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.overlay_grid.as_ref(),
                        &rules,
                        actor,
                        target,
                        enabled,
                    )
                } else {
                    order_voice_request(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &mut sim.main_rng,
                        &sim.house_alliances,
                        &sim.houses,
                        sim.map.resolved_terrain.as_ref(),
                        sim.map.overlay_grid.as_ref(),
                        &rules,
                        actor,
                        "VoiceAttack",
                        target,
                        enabled,
                    )
                }
            }))
        });
        if output["fault"].is_object() {
            native_faults += 1;
            // VoiceAttack7090C0 dereferences the NULL slot here; VERA carries
            // on with no attack voice and, as checked below, no draw.
            assert_eq!(
                result.unwrap(),
                None,
                "{name}: no voice where the original faults on a NULL slot"
            );
        } else {
            let request = result.unwrap();
            let queued = output["queued_voice_after"].as_i64().unwrap();
            let expected = (queued != output["queued_voice_before"].as_i64().unwrap())
                .then(|| sound_name(queued));
            assert_eq!(request, expected, "{name}: native QueueVoice admission");
            if unbound {
                unbound_vector_kernel += 1;
            } else {
                full_requests += 1;
            }
        }
        assert_eq!(
            serde_json::json!(draws.iter().map(|draw| &draw["value"]).collect::<Vec<_>>()),
            output["main_draws"],
            "{name}: raw Main draws"
        );
        assert_eq!(
            sim.main_rng.native_state_hex(),
            output["main_after_hex"].as_str().unwrap(),
            "{name}: full Main continuation"
        );
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            scenario,
            "{name}: Scenario unchanged"
        );
        assert_eq!(
            sim.mapgen_rng.native_state_hex(),
            mapgen,
            "{name}: MapGen unchanged"
        );
        assert_eq!(
            sim.state_hash(),
            hash,
            "{name}: voice owns no simulation state"
        );
        assert_eq!(output["timer_start_calls"], 0, "{name}");
        assert_eq!(output["detach_calls"], 0, "{name}");
        for expected in output["main_next_four"].as_array().unwrap() {
            assert_eq!(
                u64::from(sim.main_rng.next_u32()),
                expected.as_u64().unwrap(),
                "{name}: continuation"
            );
        }
    }
    assert_eq!(
        (full_requests, unbound_vector_kernel, native_faults),
        (19, 1, 1)
    );
}

#[test]
fn attack_voice_selects_for_the_committed_target_without_retargeting_the_actor() {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::{Health, TargetKind};
    use crate::sim::game_entity::GameEntity;

    let corpus = crate::test_fixture::json("tools/spatial_oracle/attack_order_voice.json");
    let native_voice = |name: &str| {
        let index = corpus["voice_controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap()["output"]["queued_voice_after"]
            .as_i64()
            .unwrap();
        corpus["readers"]["sound"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["fixture_index"] == index)
            .unwrap()["name"]
            .as_str()
            .unwrap()
    };
    let primary = native_voice("primary_override");
    let secondary = native_voice("secondary_override");
    // These authored target/Verses priors exercise the existing selection
    // owner's live target arm. The voice values are the original7090A0
    // slot controls, not a new spatial/weapon-selection golden.
    let ini = IniFile::from_str(&format!(
        "[VehicleTypes]\n0=MTNK\n1=OLD\n2=NEW\n\
         [MTNK]\nStrength=300\nPrimary=P\nSecondary=S\n\
         VoicePrimaryWeaponAttack={primary}\nVoiceSecondaryWeaponAttack={secondary}\n\
         [OLD]\nStrength=300\nArmor=none\n[NEW]\nStrength=300\nArmor=heavy\n\
         [P]\nDamage=65\nProjectile=Q\nWarhead=PRIMARY_WH\n\
         [S]\nDamage=65\nProjectile=Q\nWarhead=SECONDARY_WH\n\
         [Q]\nAG=yes\nAA=no\n\
         [PRIMARY_WH]\nVerses=100%,100%,100%,100%,100%,0%,100%,100%,100%,100%,100%\n\
         [SECONDARY_WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ));
    let sounds = SoundRegistry::from_ini(&IniFile::from_str(&format!(
        "[SoundList]\n0={primary}\n1={secondary}\n"
    )));
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.bind_type_sound_references(&ini, &sounds);
    let (mut sim, rules, actor) =
        scene_for_rules(rules, &serde_json::json!({}), "MTNK", EntityCategory::Unit);
    let owner = sim.interner.get("Other").unwrap();
    for (id, type_name) in [(2, "OLD"), (3, "NEW")] {
        let kind = sim.interner.intern(type_name);
        sim.substrate
            .entities
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                id,
                id as u16,
                0,
                0,
                0,
                owner,
                Health::new(300),
                kind,
                EntityCategory::Unit,
                0,
                5,
                false,
            ));
    }
    sim.assign_target_represented(
        actor,
        Some(TargetKind::Entity(2)),
        &rules,
        &mut crate::sim::world::FrameEffects::empty(),
    )
    .unwrap();
    for (target, expected) in [
        (None, primary),
        (Some(TargetKind::Entity(2)), primary),
        (Some(TargetKind::Entity(3)), secondary),
        (Some(TargetKind::Cell(3, 3)), primary),
    ] {
        let main = sim.main_rng.native_state_hex();
        let world = sim.state_hash();
        let request = order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceAttack",
            target,
            true,
        );
        assert_eq!(request, Some(expected), "committed target {target:?}");
        assert_eq!(
            sim.entities().attack_target(actor).unwrap().target(),
            Some(TargetKind::Entity(2))
        );
        assert_eq!(
            sim.main_rng.native_state_hex(),
            main,
            "scalar override draws none"
        );
        assert_eq!(sim.state_hash(), world, "voice must not retarget the actor");
    }
}

/// Ares 3.0 TechnoClass_SelectFiringVoice (1004B1D0, hook 0x7090A8): an
/// elite unit without an elite override speaks its rookie override, with no
/// Main draw (stock draws from VoiceAttack instead).
#[test]
fn ares_firing_voice_tiers_fall_through() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::util::native_x87::NativeF32Bits;
    let (mut sim, rules, actor) = scene(
        "Primary=Gun\nVoicePrimaryWeaponAttack=Special\nVoiceAttack=Attack\n\
         [Gun]\nDamage=10\nWarhead=AP\n[AP]\nVerses=100%\n",
    );
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .veterancy
        .set_raw_for_test(NativeF32Bits::from_bits(2.0f32.to_bits()));
    let main = sim.main_rng.native_state_hex();
    assert_eq!(
        order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceAttack",
            None,
            true
        ),
        Some("Special")
    );
    assert_eq!(sim.main_rng.native_state_hex(), main);
}

#[test]
fn phobos_repair_voice_reads_type_ifv_repair_not_ares_voice_repair() {
    use crate::map::entities::EntityCategory;
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[AudioVisual]\nVoiceIFVRepair=GEN_REPAIR\n\
         [VehicleTypes]\n0=MTNK\n1=FV\n\
         [MTNK]\nStrength=100\nPrimary=REPAIR\nVoiceRepair=ARES_REPAIR\n\
         VoiceIFVRepair=TYPE_REPAIR\n\
         [FV]\nStrength=100\nPrimary=REPAIR\nVoiceRepair=ARES_REPAIR\n\
         [REPAIR]\nDamage=-10\nWarhead=HEAL\n[HEAL]\nVerses=100%\n",
    );
    let sounds = SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=GEN_REPAIR\n1=ARES_REPAIR\n2=TYPE_REPAIR\n",
    ));
    for (type_name, expected) in [("MTNK", "TYPE_REPAIR"), ("FV", "GEN_REPAIR")] {
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.bind_type_sound_references(&ini, &sounds);
        let (mut sim, rules, actor) = scene_for_rules(
            rules,
            &serde_json::json!({}),
            type_name,
            EntityCategory::Unit,
        );
        let request = order_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.main_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &rules,
            actor,
            "VoiceAttack",
            None,
            true,
        );
        assert_eq!(request, Some(expected), "{type_name}");
    }
}

#[test]
fn phobos_voice_pickup_replaces_the_carryall_move_line() {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::{Health, TargetKind};
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;

    fn carryall_voice<'a>(
        sim: &mut Simulation,
        rules: &'a RuleSet,
        target: Option<TargetKind>,
    ) -> Option<&'a str> {
        sim.order_voice_request(rules, 1, "VoiceMove", target, true)
    }

    let ini = IniFile::from_str(
        "[AircraftTypes]\n0=CARRY\n1=HELI\n\
         [CARRY]\nStrength=100\nCarryall=yes\nVoiceMove=Move\nVoicePickup=Pickup\n\
         [HELI]\nStrength=100\nCarryall=no\nVoiceMove=Move\nVoicePickup=Pickup\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\n",
    );
    let rules = RuleSet::from_ini_with_sounds_for_test(&ini, &["Move", "Pickup"]).unwrap();
    assert!(rules.phobos(), "VoicePickup= is a Phobos key");
    assert_eq!(
        rules.object("CARRY").unwrap().voice_pickup(),
        Some("Pickup")
    );
    assert!(
        rules.sound_names().holds("Pickup"),
        "the cue joins the set's sound-name table"
    );

    let mut sim = Simulation::with_seed(1);
    let local = sim.interner.intern("Local");
    sim.session.set_current_house_for_test(Some(local));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.houses
        .register(HouseState::new(local, 0, None, true, 0, 10));
    let aircraft_type = sim.interner.intern("CARRY");
    let heli_type = sim.interner.intern("HELI");
    let unit_type = sim.interner.intern("MTNK");
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            1,
            5,
            5,
            0,
            0,
            local,
            Health::new(rules.object("CARRY").unwrap().strength),
            aircraft_type,
            EntityCategory::Aircraft,
            0,
            5,
            false,
        ));
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            3,
            4,
            5,
            0,
            0,
            local,
            Health::new(rules.object("HELI").unwrap().strength),
            heli_type,
            EntityCategory::Aircraft,
            0,
            5,
            false,
        ));
    sim.substrate
        .entities
        .insert_pair(GameEntity::new_at_frame_zero_for_test(
            2,
            6,
            5,
            0,
            0,
            local,
            Health::new(rules.object("MTNK").unwrap().strength),
            unit_type,
            EntityCategory::Unit,
            0,
            5,
            false,
        ));
    let request = carryall_voice(&mut sim, &rules, Some(TargetKind::Entity(2)));
    assert_eq!(request, Some("Pickup"), "the pickup cue, no list draw");

    let request =
        sim.order_voice_request(&rules, 3, "VoiceMove", Some(TargetKind::Entity(2)), true);
    assert_eq!(request, Some("Move"), "a non-Carryall keeps VoiceMove");

    let request = carryall_voice(&mut sim, &rules, None);
    assert_eq!(request, Some("Move"), "a plain move keeps VoiceMove");

    // Phobos off: the pickup command keeps the VoiceMove list.
    let off_ini = IniFile::from_str(
        "[General]\nPhobos=no\n\
         [AircraftTypes]\n0=CARRY\n\
         [CARRY]\nStrength=100\nCarryall=yes\nVoiceMove=Move\nVoicePickup=Pickup\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\n",
    );
    let off_rules = RuleSet::from_ini_with_sounds_for_test(&off_ini, &["Move", "Pickup"]).unwrap();
    assert!(!off_rules.phobos());
    assert_eq!(
        carryall_voice(&mut sim, &off_rules, Some(TargetKind::Entity(2))),
        Some("Move"),
        "Phobos off: the pickup command keeps VoiceMove"
    );

    // The key absent: Phobos on still answers the pickup with VoiceMove.
    let absent_ini = IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [AircraftTypes]\n0=CARRY\n\
         [CARRY]\nStrength=100\nCarryall=yes\nVoiceMove=Move\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\n",
    );
    let absent_rules =
        RuleSet::from_ini_with_sounds_for_test(&absent_ini, &["Move", "Pickup"]).unwrap();
    assert!(absent_rules.phobos());
    assert_eq!(absent_rules.object("CARRY").unwrap().voice_pickup(), None);
    assert_eq!(
        carryall_voice(&mut sim, &absent_rules, Some(TargetKind::Entity(2))),
        Some("Move"),
        "an absent VoicePickup= keeps VoiceMove"
    );
}

#[test]
fn voice_pickup_is_an_aircraft_type_key() {
    let ini =
        IniFile::from_str("[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nVoicePickup=Pickup\n");
    let rules = RuleSet::from_ini_with_sounds_for_test(&ini, &["Pickup"]).unwrap();
    assert_eq!(rules.object("MTNK").unwrap().voice_pickup(), None);
    assert!(
        !rules.phobos(),
        "a unit's VoicePickup= is not a Phobos AircraftType read"
    );
}

#[test]
fn deferred_sound_binding_resolves_processed_numbered_voices() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::sound_ini::SoundRegistry;

    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=TURRET\n\
         [TURRET]\nStrength=100\nTurretCount=1\nWeaponCount=2\n\
         Weapon1=GUN\nWeapon2=GUN\n\
         VoiceWeapon1Attack=ONE\nVoiceEliteWeapon1Attack=none\n",
    );
    let processed = RulesLayerStack::new(ini).process().unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert!(
        rules.phobos(),
        "a numbered voice key selects Phobos even in a rules-only fixture"
    );
    let sounds = SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=ONE\n"));
    rules.bind_type_sound_references(processed.ini(), &sounds);
    let turret = rules.object("TURRET").unwrap();
    assert_eq!(turret.voice_weapon_attack(0, false), Some("ONE"));
    assert_eq!(turret.voice_weapon_attack(0, true), None);
}

#[test]
fn numbered_voice_keys_select_phobos_and_elite_inherits_rookie() {
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=TURRET\n1=TANK\n2=SUPPRESS\n\
         [TURRET]\nStrength=100\nTurretCount=1\nWeaponCount=2\n\
         Weapon1=GUN\nWeapon2=GUN\n\
         VoiceWeapon1Attack=ONE\nVoiceEliteWeapon1Attack=MISSING\n\
         [TANK]\nStrength=100\nTurretCount=0\nVoiceWeapon1Attack=ONE\n\
         [SUPPRESS]\nStrength=100\nTurretCount=1\nWeaponCount=1\n\
         Weapon1=GUN\nVoiceWeapon1Attack=ONE\nVoiceEliteWeapon1Attack=none\n",
    );
    let rules = RuleSet::from_ini_with_sounds_for_test(&ini, &["ONE"]).unwrap();
    let turret = rules.object("TURRET").unwrap();
    assert!(rules.phobos(), "VoiceWeaponNAttack= is a Phobos key");
    assert_eq!(turret.voice_weapon_attack(0, false), Some("ONE"));
    assert_eq!(
        turret.voice_weapon_attack(0, true),
        Some("ONE"),
        "an absent or unknown VoiceEliteWeaponNAttack inherits VoiceWeaponNAttack"
    );
    assert_eq!(turret.voice_weapon_attack(1, false), None);
    let suppress = rules.object("SUPPRESS").unwrap();
    assert_eq!(suppress.voice_weapon_attack(0, false), Some("ONE"));
    assert_eq!(
        suppress.voice_weapon_attack(0, true),
        None,
        "an explicit none suppresses elite inheritance"
    );
    assert!(rules.sound_names().holds("ONE"));

    let ignored_ini = IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=100\nTurretCount=0\nVoiceWeapon1Attack=ONE\n",
    );
    let ignored = RuleSet::from_ini_with_sounds_for_test(&ignored_ini, &["ONE"]).unwrap();
    assert!(
        !ignored.phobos(),
        "a numbered voice key without numbered weapons is ignored"
    );
    assert_eq!(
        ignored
            .object("TANK")
            .unwrap()
            .voice_weapon_attack(0, false),
        None
    );
}

#[test]
fn phobos_multi_weapon_voices_use_slots_elite_fallback_and_secondary_classification() {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::{Health, TargetKind};
    use crate::sim::game_entity::GameEntity;
    use crate::util::native_x87::NativeF32Bits;

    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=MW\n1=TH\n2=TN\n3=TM\n4=TS\n\
         [MW]\nStrength=500\nTurretCount=0\nMultiWeapon=yes\nWeaponCount=4\n\
         MultiWeapon.SelectCount=4\nMultiWeapon.IsSecondary=1,3\n\
         Weapon1=W1\nWeapon2=W2\nWeapon3=W3\nWeapon4=W4\n\
         VoiceWeapon1Attack=ONE\nVoiceWeapon2Attack=TWO\n\
         VoiceEliteWeapon2Attack=ELITE_TWO\n\
         VoicePrimaryWeaponAttack=PRIM\nVoiceSecondaryWeaponAttack=SEC\n\
         VoiceSecondaryEliteWeaponAttack=SEC_E\nVoiceAttack=LIST\n\
         [TH]\nStrength=100\nArmor=heavy\n\
         [TN]\nStrength=100\nArmor=none\n\
         [TM]\nStrength=100\nArmor=medium\n\
         [TS]\nStrength=100\nArmor=steel\n\
         [W1]\nDamage=10\nProjectile=Q\nWarhead=WH_HEAVY\n\
         [W2]\nDamage=10\nProjectile=Q\nWarhead=WH_NONE\n\
         [W3]\nDamage=10\nProjectile=Q\nWarhead=WH_MED\n\
         [W4]\nDamage=10\nProjectile=Q\nWarhead=WH_STEEL\n\
         [Q]\nAG=yes\nAA=no\n\
         [WH_HEAVY]\nVerses=0%,0%,0%,0%,0%,100%,0%,0%,0%,0%,0%\n\
         [WH_NONE]\nVerses=100%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [WH_MED]\nVerses=0%,0%,0%,0%,100%,0%,0%,0%,0%,0%,0%\n\
         [WH_STEEL]\nVerses=0%,0%,0%,0%,0%,0%,0%,100%,0%,0%,0%\n",
    );
    let sounds = ["ONE", "TWO", "ELITE_TWO", "PRIM", "SEC", "SEC_E", "LIST"];
    let rules = RuleSet::from_ini_with_sounds_for_test(&ini, &sounds).unwrap();
    assert!(rules.phobos());
    let (mut sim, mut rules, actor) =
        scene_for_rules(rules, &serde_json::json!({}), "MW", EntityCategory::Unit);
    let other = sim.interner.get("Other").unwrap();
    for (id, type_name) in [(2, "TH"), (3, "TN"), (4, "TM"), (5, "TS")] {
        let kind = sim.interner.intern(type_name);
        sim.substrate
            .entities
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                id,
                id as u16,
                2,
                0,
                0,
                other,
                Health::new(100),
                kind,
                EntityCategory::Unit,
                0,
                5,
                false,
            ));
    }
    let cases = [
        (2, "ONE", "ONE"),
        (3, "TWO", "ELITE_TWO"),
        (4, "PRIM", "PRIM"),
        (5, "SEC", "SEC_E"),
    ];
    for (target_id, rookie, elite) in cases {
        for (raw, expected) in [(0.0f32, rookie), (2.0f32, elite)] {
            sim.substrate
                .entities
                .get_mut(actor)
                .unwrap()
                .veterancy
                .set_raw_for_test(NativeF32Bits::from_bits(raw.to_bits()));
            let main = sim.main_rng.native_state_hex();
            let request = sim.order_voice_request(
                &rules,
                actor,
                "VoiceAttack",
                Some(TargetKind::Entity(target_id)),
                true,
            );
            assert_eq!(
                request,
                Some(expected),
                "target {target_id} at veterancy {raw}"
            );
            assert_eq!(
                sim.main_rng.native_state_hex(),
                main,
                "scalar voice draws none"
            );
        }
    }

    // With Phobos off the numbered keys and MultiWeapon classification do not
    // apply; native slot classification treats slot 2 as secondary.
    rules.set_phobos_for_test(false);
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .veterancy
        .set_raw_for_test(NativeF32Bits::from_bits(0.0f32.to_bits()));
    assert_eq!(
        sim.order_voice_request(
            &rules,
            actor,
            "VoiceAttack",
            Some(TargetKind::Entity(2)),
            true
        ),
        Some("PRIM"),
        "Phobos off: VoiceWeapon1Attack= and MultiWeapon selection are ignored"
    );
}

fn rules_with_scenario_layers(
    base: &str,
    prefix: crate::rules::process_owner::NativeScenarioRulesPrefix<'_>,
    map: &IniFile,
    sound_names: &[&str],
) -> RuleSet {
    use crate::rules::process_owner::NativeRulesProcessOwner;

    let mut catalog = String::from("[SoundList]\n");
    for (index, name) in sound_names.iter().enumerate() {
        catalog.push_str(&format!("{index}={name}\n"));
    }
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str(base),
        None,
        IniFile::empty(),
        std::sync::Arc::new(SoundRegistry::from_ini(&IniFile::from_str(&catalog))),
        std::sync::Arc::default(),
    )
    .unwrap();
    owner.load_scenario(prefix, map).unwrap().into_parts().0
}

#[test]
fn phobos_numbered_voice_layers_retain_trim_and_inherit() {
    use crate::rules::process_owner::NativeScenarioRulesPrefix;

    let base = "[VehicleTypes]\n0=TURRET\n\
        [TURRET]\nStrength=100\nTurretCount=1\nWeaponCount=2\n\
        Weapon1=GUN\nWeapon2=GUN\n\
        VoiceWeapon1Attack=ONE\nVoiceEliteWeapon1Attack=ELITE_ONE\n\
        VoiceWeapon2Attack=TWO\n\
        [GUN]\nDamage=10\n";
    let mode = IniFile::from_str("[TURRET]\nVoiceWeapon2Attack=none\n");
    let map = IniFile::from_str(
        "[TURRET]\nWeaponCount=4\nVoiceWeapon1Attack=UNKNOWN\n\
         VoiceWeapon3Attack=THREE\nVoiceEliteWeapon3Attack=none\n\
         VoiceWeapon4Attack=FOUR\n",
    );
    let rules = rules_with_scenario_layers(
        base,
        NativeScenarioRulesPrefix::NonCampaign(Some(&mode)),
        &map,
        &["ONE", "ELITE_ONE", "TWO", "THREE", "FOUR"],
    );
    assert!(rules.phobos());
    let turret = rules.object("TURRET").unwrap();
    assert_eq!(
        turret.voice_weapon_attack(0, false),
        Some("ONE"),
        "an unknown later-layer name keeps the prior normal cue"
    );
    assert_eq!(
        turret.voice_weapon_attack(0, true),
        Some("ELITE_ONE"),
        "an absent later-layer elite key keeps the prior elite cue"
    );
    assert_eq!(
        turret.voice_weapon_attack(1, false),
        None,
        "none clears an existing slot's normal cue"
    );
    assert_eq!(
        turret.voice_weapon_attack(1, true),
        Some("TWO"),
        "an absent elite key keeps the existing slot's elite cue after none"
    );
    assert_eq!(turret.voice_weapon_attack(2, false), Some("THREE"));
    assert_eq!(
        turret.voice_weapon_attack(2, true),
        None,
        "a newly created slot suppresses inheritance on explicit none"
    );
    assert_eq!(turret.voice_weapon_attack(3, false), Some("FOUR"));
    assert_eq!(
        turret.voice_weapon_attack(3, true),
        Some("FOUR"),
        "a newly created slot inherits an absent elite key from its normal cue"
    );

    let base = "[VehicleTypes]\n0=TURRET\n\
        [TURRET]\nStrength=100\nTurretCount=1\nWeaponCount=3\n\
        Weapon1=GUN\nWeapon2=GUN\nWeapon3=GUN\n\
        VoiceWeapon1Attack=ONE\nVoiceEliteWeapon1Attack=ELITE_ONE\n\
        VoiceWeapon3Attack=THREE\n\
        [GUN]\nDamage=10\n";
    let map = IniFile::from_str("[TURRET]\nWeaponCount=1\n");
    let named = IniFile::from_str("[TURRET]\nWeaponCount=3\n");
    let rules = rules_with_scenario_layers(
        base,
        NativeScenarioRulesPrefix::Campaign(Some(&named)),
        &map,
        &["ONE", "ELITE_ONE", "THREE"],
    );
    let turret = rules.object("TURRET").unwrap();
    assert_eq!(turret.voice_weapon_attack(0, false), Some("ONE"));
    assert_eq!(
        turret.voice_weapon_attack(2, false),
        None,
        "shrinking WeaponCount erases the extra slot before it grows back"
    );
    assert_eq!(turret.voice_weapon_attack(2, true), None);
}

#[test]
fn phobos_multi_weapon_keys_gate_and_gattling_secondary() {
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=OFF\n1=NOCOUNT\n2=MW\n3=GAT\n\
         [OFF]\nStrength=100\nMultiWeapon=no\nWeaponCount=2\n\
         Weapon1=W1\nWeapon2=W1\n\
         MultiWeapon.SelectCount=3\nMultiWeapon.IsSecondary=1\n\
         [NOCOUNT]\nStrength=100\nMultiWeapon=yes\nWeaponCount=0\n\
         MultiWeapon.SelectCount=3\nMultiWeapon.IsSecondary=1\n\
         [MW]\nStrength=100\nMultiWeapon=yes\nWeaponCount=4\n\
         Weapon1=W1\nWeapon2=W1\nWeapon3=W1\nWeapon4=W1\n\
         MultiWeapon.SelectCount=4\nMultiWeapon.IsSecondary=1,3\n\
         [GAT]\nStrength=100\nIsGattling=yes\nTurretCount=1\nWeaponCount=4\n\
         Weapon1=W1\nWeapon2=W1\nWeapon3=W1\nWeapon4=W1\n\
         [W1]\nDamage=10\n",
    );
    let rules = RuleSet::from_ini_with_sounds_for_test(&ini, &[]).unwrap();
    assert!(rules.phobos());
    let off = rules.object("OFF").unwrap();
    assert_eq!(
        off.multi_weapon_select_count, 2,
        "MultiWeapon=no does not read MultiWeapon.SelectCount"
    );
    assert!(
        off.multi_weapon_is_secondary.is_empty(),
        "MultiWeapon=no clears the secondary mask"
    );
    let nocount = rules.object("NOCOUNT").unwrap();
    assert_eq!(
        nocount.multi_weapon_select_count, 3,
        "SelectCount is read with MultiWeapon=yes even at WeaponCount=0"
    );
    assert!(
        nocount.multi_weapon_is_secondary.is_empty(),
        "IsSecondary is not read when WeaponCount is 0"
    );
    assert_eq!(
        rules.object("MW").unwrap().multi_weapon_is_secondary,
        vec![1, 3]
    );
    let gat = rules.object("GAT").unwrap();
    assert!(!gat.is_secondary_weapon(&rules, 0));
    assert!(gat.is_secondary_weapon(&rules, 1));
    assert!(!gat.is_secondary_weapon(&rules, 2));
    assert!(gat.is_secondary_weapon(&rules, 3));

    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    let base = "[VehicleTypes]\n0=MW\n\
        [MW]\nStrength=100\nMultiWeapon=yes\nWeaponCount=2\n\
        Weapon1=W1\nWeapon2=W1\nMultiWeapon.IsSecondary=1\n\
        [W1]\nDamage=10\n";
    let map = IniFile::from_str("[MW]\nWeaponCount=3\nMultiWeapon.IsSecondary=2\n");
    let rules = rules_with_scenario_layers(
        base,
        NativeScenarioRulesPrefix::NonCampaign(None),
        &map,
        &[],
    );
    assert_eq!(
        rules.object("MW").unwrap().multi_weapon_is_secondary,
        vec![1, 2],
        "a non-empty IsSecondary list resizes and merges into prior secondary slots"
    );
}

#[test]
fn phobos_voice_ifv_repair_layers_retain_and_clear() {
    use crate::rules::process_owner::NativeScenarioRulesPrefix;

    let base = "[VehicleTypes]\n0=REP\n1=REP2\n\
        [REP]\nStrength=100\nVoiceIFVRepair=FIXED\n\
        [REP2]\nStrength=100\nVoiceIFVRepair=FIXED\n";
    let mode = IniFile::from_str("[REP]\nVoiceIFVRepair=UNKNOWN\n[REP2]\nVoiceIFVRepair=UNKNOWN\n");
    let map = IniFile::from_str("[REP2]\nVoiceIFVRepair=none\n");
    let rules = rules_with_scenario_layers(
        base,
        NativeScenarioRulesPrefix::NonCampaign(Some(&mode)),
        &map,
        &["FIXED"],
    );
    assert!(
        rules.phobos(),
        "VoiceIFVRepair= alone selects Phobos in automatic mode"
    );
    assert_eq!(
        rules.object("REP").unwrap().phobos_voice_ifv_repair(),
        Some("FIXED"),
        "an unknown or empty later-layer name keeps the prior repair cue"
    );
    assert_eq!(
        rules.object("REP2").unwrap().phobos_voice_ifv_repair(),
        None,
        "none clears the repair cue"
    );
    assert!(rules.sound_names().holds("FIXED"));
}

#[test]
fn phobos_voice_ifv_repair_precedence() {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::{Health, TargetKind};
    use crate::sim::game_entity::GameEntity;

    let case = |type_id: &str, extra: &str| -> Option<String> {
        let ini = IniFile::from_str(&format!(
            "[AudioVisual]\nVoiceIFVRepair=GLOBAL_FIX\n\
             [VehicleTypes]\n0={type_id}\n1=TARGET\n\
             [{type_id}]\nStrength=500\nPrimary=HEAL\n{extra}\
             [TARGET]\nStrength=100\nArmor=heavy\n\
             [HEAL]\nDamage=-100\nProjectile=Q\nWarhead=WH\n\
             [Q]\nAG=yes\nAA=no\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ));
        let rules = RuleSet::from_ini_with_sounds_for_test(
            &ini,
            &["GLOBAL_FIX", "FIXED", "PER_TYPE", "OVERRIDE", "ONE"],
        )
        .unwrap();
        assert!(
            rules.phobos(),
            "a Phobos repair or numbered voice key enables Phobos for {type_id}"
        );
        let (mut sim, rules, actor) =
            scene_for_rules(rules, &serde_json::json!({}), type_id, EntityCategory::Unit);
        let other = sim.interner.get("Other").unwrap();
        let target_kind = sim.interner.intern("TARGET");
        sim.substrate
            .entities
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                2,
                2,
                2,
                0,
                0,
                other,
                Health::new(100),
                target_kind,
                EntityCategory::Unit,
                0,
                5,
                false,
            ));
        sim.order_voice_request(
            &rules,
            actor,
            "VoiceAttack",
            Some(TargetKind::Entity(2)),
            true,
        )
        .map(str::to_owned)
    };

    assert_eq!(
        case(
            "REP",
            "VoiceIFVRepair=FIXED\nVoicePrimaryWeaponAttack=OVERRIDE\n"
        ),
        Some("FIXED".to_string()),
        "per-type VoiceIFVRepair wins for a non-FV repairing weapon"
    );
    assert_eq!(
        case(
            "NOFIX",
            "VoiceIFVRepair=none\nVoicePrimaryWeaponAttack=OVERRIDE\n"
        ),
        Some("OVERRIDE".to_string()),
        "explicit none falls through to the primary override for a non-FV"
    );
    assert_eq!(
        case(
            "FV",
            "VoiceIFVRepair=PER_TYPE\nTurretCount=1\nWeaponCount=1\nWeapon1=HEAL\n\
             VoiceWeapon1Attack=ONE\n"
        ),
        Some("PER_TYPE".to_string()),
        "per-type VoiceIFVRepair overrides the FV global cue"
    );
    assert_eq!(
        case(
            "FV",
            "VoiceIFVRepair=none\nTurretCount=1\nWeaponCount=1\nWeapon1=HEAL\n\
             VoiceWeapon1Attack=ONE\n"
        ),
        Some("GLOBAL_FIX".to_string()),
        "explicit none on FV falls back to the global cue before numbered voices"
    );
    assert_eq!(
        case(
            "FV",
            "TurretCount=1\nWeaponCount=1\nWeapon1=HEAL\nVoiceWeapon1Attack=ONE\n"
        ),
        Some("GLOBAL_FIX".to_string()),
        "an absent FV repair cue uses the global cue before numbered voices"
    );
}
