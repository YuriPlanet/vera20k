use super::*;
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::world::Simulation;

/// An all-berserk selection's left release follows the best object's
/// class rung: Infantry NoMove (`0x0051F05E`, cell `0x0051FAAB`), Unit
/// NoMove over an object (`0x007403EB`) but 0 on the ground
/// (`0x007404B0`), JumpJet infantry 0 on the ground, and Aircraft 0
/// (`0x00417D7C`). The best is the nearest berserk object.
#[test]
fn an_all_berserk_click_follows_the_best_objects_class() {
    use LeftRelease::{Dispatch, Nothing, Select};
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n0=GI\n1=JUMPJET\n[VehicleTypes]\n0=MTNK\n\
             [AircraftTypes]\n0=ORCA\n[GI]\nStrength=125\n\
             [JUMPJET]\nStrength=125\nJumpJet=yes\n[MTNK]\nStrength=300\n\
             [ORCA]\nStrength=200\n",
        ))
        .unwrap();
    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    let mut spawn = |kind: &str, rx: u16, berserk: bool| {
        let id = sim
            .spawn_object(kind, "Americans", rx, 5, 0, &rules)
            .unwrap();
        sim.entities_mut_for_test()
            .set_berserk_for_test(id, crate::sim::combat::BerserkState::for_test(berserk, 0));
        id
    };
    let gi = spawn("GI", 3, true);
    let jumpjet = spawn("JUMPJET", 4, true);
    let tank = spawn("MTNK", 6, true);
    let orca = spawn("ORCA", 8, true);
    let friend = spawn("GI", 10, false);
    let over_friend = HoverTargetKindWithId {
        kind: HoverTargetKind::FriendlyUnit,
        stable_id: friend,
    };
    let click = |selection: &[u64], hover: Option<&HoverTargetKindWithId>, cell| {
        berserk_selection_click(&sim, &rules, selection, hover, cell, owner)
    };
    assert_eq!(click(&[gi], None, (3, 5)), Dispatch);
    assert_eq!(click(&[gi], Some(&over_friend), (3, 5)), Dispatch);
    assert_eq!(click(&[jumpjet], None, (3, 5)), Nothing);
    assert_eq!(click(&[jumpjet], Some(&over_friend), (3, 5)), Dispatch);
    assert_eq!(click(&[tank], None, (3, 5)), Nothing);
    assert_eq!(click(&[tank], Some(&over_friend), (3, 5)), Dispatch);
    assert_eq!(click(&[orca], None, (3, 5)), Nothing);
    assert_eq!(click(&[orca], Some(&over_friend), (3, 5)), Select);
    // Equal rank 0: the object nearer the clicked cell decides.
    assert_eq!(click(&[tank, gi], None, (3, 5)), Dispatch);
    assert_eq!(click(&[gi, tank], None, (6, 5)), Nothing);
    // 0 over an object already selected does nothing (`0x004ABE0B`).
    sim.entities_mut_for_test()
        .set_selected_for_test(friend, true);
    assert_eq!(
        berserk_selection_click(&sim, &rules, &[orca], Some(&over_friend), (3, 5), owner),
        Nothing
    );
}

/// The Ivan's self-bomb gate counts the whole selection (`[0xA8ECC8]`):
/// a calm Ivan clicked with a berserk escort still bombs himself, though
/// he is the only object that can send the order.
#[test]
fn the_ivan_self_bomb_gate_counts_the_whole_selection() {
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n0=IVAN\n[IVAN]\nStrength=100\nIvan=yes\n\
             AttackCursorOnFriendlies=yes\nBombable=yes\nPrimary=IvanBomber\n\
             [IvanBomber]\nRange=1.5\nProjectile=Invisible\nWarhead=IvanBomb\n\
             [Invisible]\nInviso=yes\n[IvanBomb]\nIvanBomb=yes\n",
        ))
        .unwrap();
    let mut sim = Simulation::new();
    sim.resolve_type_handles(&rules);
    let americans = sim.intern("Americans");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            americans, 0, None, false, 0, 10,
        ));
    // The rung is a human player's (`0x007003ED`).
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(americans));
    let ivan = sim
        .spawn_object("IVAN", "Americans", 3, 5, 0, &rules)
        .unwrap();
    assert!(friendly_ivans(&sim, &rules, &[ivan], 1, ivan, false, None).is_empty());
    assert_eq!(
        friendly_ivans(&sim, &rules, &[ivan], 2, ivan, false, None),
        [(ivan, FriendlyIvanAction::Bomb)]
    );
}

/// The retail modifier map, one row per chord. Ctrl force-fires, Alt forces
/// a move, Ctrl+Shift is attack move and Ctrl+Alt is guard area.
#[test]
fn modifier_map_matches_retail_chords() {
    // (ctrl, shift, alt) -> verb
    assert_eq!(
        resolve_order_modifiers(false, false, false),
        OrderModifier::Normal
    );
    assert_eq!(
        resolve_order_modifiers(true, false, false),
        OrderModifier::ForceFire
    );
    assert_eq!(
        resolve_order_modifiers(false, false, true),
        OrderModifier::ForceMove
    );
    assert_eq!(
        resolve_order_modifiers(true, true, false),
        OrderModifier::AttackMove
    );
    assert_eq!(
        resolve_order_modifiers(true, false, true),
        OrderModifier::GuardArea
    );
    assert_eq!(
        resolve_order_modifiers(false, true, false),
        OrderModifier::Shift
    );
    // The chord test reads the raw key state, so a held Alt does not defeat
    // attack move, and Shift outranks Alt without Ctrl.
    assert_eq!(
        resolve_order_modifiers(true, true, true),
        OrderModifier::AttackMove
    );
    assert_eq!(
        resolve_order_modifiers(false, true, true),
        OrderModifier::Shift
    );
}

/// Each order speaks the voice slot of the mission it commits, and missions
/// with no dedicated slot fall to the VoiceSpecialAttack default branch.
#[test]
fn order_voice_key_follows_the_committed_mission() {
    // A self-click's deploy, unload or deploy-fire is the Unload mission.
    for command in [
        Command::DeployMcv { entity_id: 1 },
        Command::ToggleInfantryDeploy { entity_id: 1 },
        Command::UnloadPassengers { transport_id: 1 },
    ] {
        assert_eq!(order_voice_key(&command), Some("VoiceDeploy"));
    }
    assert_eq!(
        order_voice_key(&Command::Move {
            entity_id: 1,
            target_rx: 0,
            target_ry: 0,
        }),
        Some("VoiceMove")
    );
    // Attack-move commits through the Move voice slot, not the Attack one.
    assert_eq!(
        order_voice_key(&Command::AttackMove {
            entity_id: 1,
            target: None,
            destination: Some(crate::sim::combat::TargetKind::Cell(0, 0)),
        }),
        Some("VoiceMove")
    );
    assert_eq!(
        order_voice_key(&Command::Attack {
            attacker_id: 1,
            target_id: 2,
        }),
        Some("VoiceAttack")
    );
    assert_eq!(
        order_voice_key(&Command::clicked_mission(
            1,
            crate::sim::mission::MissionType::Harvest,
            TargetKind::Cell(0, 0)
        )),
        Some("VoiceHarvest")
    );
    assert_eq!(
        order_voice_key(&Command::clicked_mission(
            1,
            crate::sim::mission::MissionType::Enter,
            TargetKind::Entity(2)
        )),
        Some("VoiceEnter")
    );
    assert_eq!(
        order_voice_key(&Command::CaptureBuilding {
            engineer_id: 1,
            target_building_id: 2,
        }),
        Some("VoiceCapture")
    );
    // Area guard and sabotage have no slot of their own.
    assert_eq!(
        order_voice_key(&Command::Guard {
            entity_id: 1,
            target: None,
        }),
        Some("VoiceSpecialAttack")
    );
    assert_eq!(
        order_voice_key(&Command::PlantC4 {
            attacker_id: 1,
            target_building_id: 2,
        }),
        Some("VoiceSpecialAttack")
    );
}

#[test]
fn a_loaded_bio_reactor_self_click_and_hover_cursor_offer_unload() {
    loaded_absorber_offers_unload("InfantryAbsorb");
}

/// The original's click accepts either absorber flag, so a building that
/// takes only vehicles lets them out the same way.
#[test]
fn a_loaded_unit_absorber_self_click_and_hover_cursor_offer_unload() {
    loaded_absorber_offers_unload("UnitAbsorb");
}

fn loaded_absorber_offers_unload(absorb_key: &str) {
    let rules = crate::rules::ruleset::RuleSet::from_ini(
        &crate::rules::ini_parser::IniFile::from_str(&format!(
            "[BuildingTypes]\n0=YAPOWR\n[YAPOWR]\nStrength=1000\n\
             {absorb_key}=yes\nPassengers=5\n",
        )),
    )
    .expect("absorber input rules");
    let mut sim = Simulation::new();
    sim.resolve_type_handles(&rules);
    let owner = sim.intern("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    let reactor = sim
        .spawn_object_limbo_at_height("YAPOWR", "Americans", 10, 10, 0, 0, &rules)
        .expect("the absorber builds");
    let mut cargo = crate::sim::passenger::PassengerCargo::new(5, 0.0);
    cargo.board_forced_chain(&[(99, 1.0)]);
    sim.entity_mut_for_test(reactor)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(cargo));
    let hover = HoverTargetKindWithId {
        kind: HoverTargetKind::FriendlyStructure,
        stable_id: reactor,
    };

    let command = self_click_command(&sim, &rules, None, owner, &[reactor], Some(&hover), false);
    let cursor = crate::app::input::cursor::capability_cursor_for_hover(
        &sim,
        &[reactor],
        Some(reactor),
        &hover,
        Some(&rules),
        None,
        crate::app::input::context_order::OrderModifier::Normal,
        false,
        false,
        &mut Default::default(),
    );

    assert_eq!(
        command,
        Some(Command::UnloadPassengers {
            transport_id: reactor
        })
    );
    assert_eq!(cursor, crate::app::types::CursorFeedbackKind::Deploy);
}

/// Supplies the ordinary object-route prerequisites, through production
/// object constructors and the existing terrain/type authorities.
fn engineer_hut_click_fixture(
    relation: &str,
    collapsed: bool,
    repairable: bool,
    capturable: bool,
    extra_hut_flags: &str,
    extra_actor_flags: &str,
) -> (
    Simulation,
    crate::rules::ruleset::RuleSet,
    u64,
    HoverTargetKindWithId,
) {
    let rules = crate::rules::ruleset::RuleSet::from_ini(
        &crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[InfantryTypes]\n0=ENGINEER\n[VehicleTypes]\n0=TRUCK\n[BuildingTypes]\n0=CABHUT\n\
             [TRUCK]\nStrength=100\nSpeed=4\n\
             [ENGINEER]\nStrength=75\nEngineer=yes\n{}\n\
             [CABHUT]\nStrength=200\nFoundation=1x1\nBridgeRepairHut=yes\nRepairable={}\nCapturable={}\n{}\n",
            extra_actor_flags,
            if repairable { "yes" } else { "no" },
            if capturable { "yes" } else { "no" },
            extra_hut_flags,
        )),
    ).unwrap();
    let mut sim = Simulation::with_seed(0x587410);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let house = Some(sim.intern("Americans"));
    sim.session_mut_for_test().set_current_house_for_test(house);
    let mut terrain = crate::map::resolved_terrain::test_grid(20, 20, |rx, ry| {
        crate::map::resolved_terrain::ResolvedTerrainCell {
            speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
        }
    });
    terrain.test_set_high_bridge_set_starts(Some(100), Some(200));
    sim.install_resolved_terrain_for_new_map(terrain);
    for y in 9..=11 {
        sim.overlay_cell_mut_for_test(12, y).overlay_id = Some(if collapsed { 0xE7 } else { 0xD4 });
    }
    *sim.bridge_state_mut_for_test() =
        Some(crate::sim::bridge_state::BridgeRuntimeState::default());
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let owner = if relation == "self" {
        "Americans"
    } else {
        "Soviets"
    };
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 8, 10, 0, &rules)
        .unwrap();
    let hut = sim
        .spawn_object("CABHUT", owner, 10, 10, 0, &rules)
        .unwrap();
    sim.entities_mut_for_test()
        .health_mut_for_test(hut)
        .unwrap()
        .set_for_test(150);
    if relation == "allied" {
        sim.house_alliances_mut_for_test()
            .entry("AMERICANS".into())
            .or_default()
            .insert("SOVIETS".into());
    }
    let kind = if relation == "hostile" {
        HoverTargetKind::EnemyStructure
    } else {
        HoverTargetKind::FriendlyStructure
    };
    (
        sim,
        rules,
        engineer,
        HoverTargetKindWithId {
            kind,
            stable_id: hut,
        },
    )
}

/// Original object-click51F190 maps action29 to Capture with Destination
/// hut; action32 consumes the click without queueing. Owner friendship is
/// absent from the admitted hut arm, including damaged/capturable traps.
#[test]
fn engineer_hut_context_orders_match_native_terminal_action_decisions() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/engineer_bridge_cursor_caller.json",
    ))
    .unwrap();
    for relation in ["hostile", "allied", "self"] {
        for collapsed in [false, true] {
            let (sim, rules, engineer, hover) =
                engineer_hut_click_fixture(relation, collapsed, true, true, "", "");
            let before = sim.state_hash();
            let actor = serde_json::to_value(sim.entities().get(engineer).unwrap()).unwrap();
            let rng = (
                sim.scenario_rng().logical_state(),
                sim.main_rng().logical_state(),
                sim.mapgen_rng().logical_state(),
            );
            let commands = engineer_capture_orders(&sim, &rules, &mut vec![engineer], &hover)
                .expect("an admitted hut arm always consumes the click, including false query");
            let row = native["object_clicks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| {
                    row["input"]["name"]
                        == format!("{relation}_{}", if collapsed { "True" } else { "False" })
                        && row["input"]["emp_blocked"] == false
                })
                .unwrap();
            assert_eq!(
                commands.len() as u64,
                row["output"]["queue_calls"].as_u64().unwrap()
            );
            let expected = if collapsed {
                vec![Command::CaptureBuilding {
                    engineer_id: engineer,
                    target_building_id: hover.stable_id,
                }]
            } else {
                vec![]
            };
            assert_eq!(
                commands, expected,
                "relation={relation} collapsed={collapsed}"
            );
            assert_eq!(
                sim.state_hash(),
                before,
                "input producer must not mutate gameplay"
            );
            assert_eq!(
                serde_json::to_value(sim.entities().get(engineer).unwrap()).unwrap(),
                actor
            );
            assert_eq!(
                (
                    sim.scenario_rng().logical_state(),
                    sim.main_rng().logical_state(),
                    sim.mapgen_rng().logical_state()
                ),
                rng
            );
        }
    }
}

/// The native object route checks Repairable before entering the hut
/// branch. Native repairable_false establishes exclusion/query_calls=0;
/// its later ordinary WhatAction continuation is outside those goldens.
#[test]
fn nonrepairable_noncapturable_hut_does_not_produce_hut_capture_order() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/engineer_bridge_cursor_caller.json",
    ))
    .unwrap();
    let row = native["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["route"] == "object" && row["input"]["name"] == "repairable_false")
        .unwrap();
    assert_eq!(row["output"]["query_calls"], 0);
    for relation in ["hostile", "allied", "self"] {
        let (sim, rules, engineer, hover) =
            engineer_hut_click_fixture(relation, true, false, false, "", "");
        let before = sim.state_hash();
        let actor = serde_json::to_value(sim.entities().get(engineer).unwrap()).unwrap();
        let rng = (
            sim.scenario_rng().logical_state(),
            sim.main_rng().logical_state(),
            sim.mapgen_rng().logical_state(),
        );
        assert_eq!(
            sim.engineer_building_action(engineer, hover.stable_id, &rules),
            None
        );
        assert_eq!(
            engineer_capture_orders(&sim, &rules, &mut vec![engineer], &hover),
            None
        );
        assert_eq!(sim.state_hash(), before);
        assert_eq!(
            serde_json::to_value(sim.entities().get(engineer).unwrap()).unwrap(),
            actor
        );
        assert_eq!(
            (
                sim.scenario_rng().logical_state(),
                sim.main_rng().logical_state(),
                sim.mapgen_rng().logical_state()
            ),
            rng
        );
    }
}
/// Executed local_false and undeploy_True_foundation_0 object rows stop
/// before the hut query. Both assertions are hut-arm exclusion, without
/// claiming the later ordinary WhatAction continuation's final action.
#[test]
fn engineer_hut_object_prerequisites_exclude_nonlocal_and_undeploy_targets() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/engineer_bridge_cursor_caller.json",
    ))
    .unwrap();
    for gate in ["nonlocal", "undeploy"] {
        let flags = if gate == "undeploy" {
            "UndeploysInto=TRUCK"
        } else {
            ""
        };
        let (mut sim, rules, engineer, hover) =
            engineer_hut_click_fixture("hostile", true, true, false, flags, "");
        if gate == "nonlocal" {
            let house = Some(sim.intern("Soviets"));
            sim.session_mut_for_test().set_current_house_for_test(house);
        } else {
            assert!(rules.object("CABHUT").unwrap().is_1x1_with_undeploy());
        }
        if gate == "nonlocal" {
            let row = native["actions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| {
                    row["input"]["route"] == "object" && row["input"]["name"] == "local_false"
                })
                .unwrap();
            assert_eq!(row["output"]["query_calls"], 0);
        }
        if gate == "undeploy" {
            let row = native["undeploy_controls"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| {
                    row["input"]["route"] == "object"
                        && row["input"]["name"] == "undeploy_True_foundation_0"
                })
                .unwrap();
            assert_eq!(row["output"]["query_calls"], 0);
        }
        let before = sim.state_hash();
        let actor = serde_json::to_value(sim.entities().get(engineer).unwrap()).unwrap();
        let rng = (
            sim.scenario_rng().logical_state(),
            sim.main_rng().logical_state(),
            sim.mapgen_rng().logical_state(),
        );
        assert_eq!(
            sim.engineer_building_action(engineer, hover.stable_id, &rules),
            None,
            "gate={gate}"
        );
        assert_eq!(
            engineer_capture_orders(&sim, &rules, &mut vec![engineer], &hover),
            None,
            "gate={gate}"
        );
        assert_eq!(sim.state_hash(), before);
        assert_eq!(
            serde_json::to_value(sim.entities().get(engineer).unwrap()).unwrap(),
            actor
        );
        assert_eq!(
            (
                sim.scenario_rng().logical_state(),
                sim.main_rng().logical_state(),
                sim.mapgen_rng().logical_state()
            ),
            rng
        );
    }
}
/// Original700C40 and its object-click caller are independently executed
/// in each paired golden group. These adapters supply represented owner
/// state; they do not assert that retail constructs missile-spawn Engineers
/// or imports arbitrary native EMP/Robot latch bytes.
#[test]
fn represented_infantry_controllability_gates_match_native_hut_clicks() {
    use crate::sim::spawn_manager::{SpawnManagerState, SpawnSlot, SpawnSlotState};
    use crate::sim::timer::CdTimer;
    let packet: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/engineer_bridge_cursor_caller.json",
    ))
    .unwrap();
    let mut compared = 0;
    let mut unrepresented = Vec::new();
    for row in packet["controllability_controls"].as_array().unwrap() {
        let input = &row["native"]["input"];
        let name = input["name"].as_str().unwrap();
        if matches!(
            name,
            "robot_native_save_control" | "emp_native_save_positive" | "emp_negative"
        ) {
            unrepresented.push(name);
            continue;
        }
        let gates = &input["gates"];
        let spawned = gates["spawned"].as_bool().unwrap_or(false);
        let capacity = gates["spawns_number"].as_i64().unwrap_or(1);
        let missile_child = gates["spawn_slots"]
            .as_array()
            .is_some_and(|slots| slots.iter().any(|slot| slot["missile_spawn"] == true));
        let actor_flags = format!(
            "Spawned={}\nSpawnsNumber={capacity}\nMissileSpawn={}\n",
            if spawned { "yes" } else { "no" },
            if missile_child { "yes" } else { "no" }
        );
        let (mut sim, rules, engineer, hover) =
            engineer_hut_click_fixture("hostile", true, true, false, "", &actor_flags);
        sim.session_mut_for_test()
            .set_binary_frame_for_test(gates["frame"].as_u64().unwrap_or(0) as u32);
        if gates["bunker"] == true {
            // Typed existing owner state: positive native pointer control,
            // not an assertion of ordinary Infantry bunker installation.
            sim.entities_mut_for_test()
                .bunker_mut_for_test(engineer)
                .unwrap()
                .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(
                    hover.stable_id,
                ));
        }
        if gates["paralysis_start"].is_number() {
            sim.entity_mut_for_test(engineer)
                .unwrap()
                .parasite_mut()
                .set_paralysis_for_test(CdTimer::from_raw(
                    gates["paralysis_start"].as_i64().unwrap() as i32,
                    gates["paralysis_duration"].as_i64().unwrap() as i32,
                ));
        }
        if gates["warp_out"] == true {
            let (entity, status) = sim
                .entities_mut_for_test()
                .get_mut_with_status_for_test(engineer)
                .unwrap();
            entity.set_temporal_for_test(
                status,
                crate::sim::temporal::TemporalState::warped_by_for_test(hover.stable_id),
            );
        }
        if gates["warp_in"] == true {
            sim.entity_mut_for_test(engineer)
                .unwrap()
                .install_teleport_state_for_test(Some(
                    crate::sim::movement::teleport_movement::TeleportState::for_test(
                        crate::sim::movement::teleport_movement::TeleportPhase::ChronoDelay,
                        8,
                        10,
                        1,
                    ),
                ));
        }
        if gates["slave_owner"] == true {
            sim.entity_mut_for_test(engineer)
                .unwrap()
                .set_slave_for_test(crate::sim::slave_manager::SlaveLink::for_test(
                    Some(hover.stable_id),
                    vec![],
                ));
        }
        if let Some(native_slots) = gates["spawn_slots"].as_array() {
            let mut slots = Vec::new();
            for (index, native_slot) in native_slots.iter().enumerate() {
                let child = if native_slot["state"] == 2 && native_slot["child"] != false {
                    let child = sim
                        .spawn_object("ENGINEER", "Americans", 5 + index as u16, 12, 0, &rules)
                        .unwrap();
                    sim.entities_mut_for_test()
                        .status_mut_for_test(child)
                        .unwrap()
                        .lifecycle_mut_for_test()
                        .set_in_limbo_for_test(native_slot["limbo"] == true);
                    Some(child)
                } else {
                    None
                };
                slots.push(SpawnSlot::for_test(
                    child,
                    match native_slot["state"].as_i64().unwrap() {
                        0 => SpawnSlotState::ReadyDocked,
                        1 => SpawnSlotState::KamikazeWait,
                        2 => SpawnSlotState::InFlight,
                        other => panic!("unrepresented native slot state {other}"),
                    },
                    CdTimer::default(),
                    false,
                ));
            }
            let spawn_type = sim.intern("ENGINEER");
            sim.install_spawn_manager_for_test(
                engineer,
                SpawnManagerState::for_test(spawn_type, slots),
            );
        }
        let before = sim.state_hash();
        let actor = serde_json::to_value(sim.entities().get(engineer).unwrap()).unwrap();
        let rng = (
            sim.scenario_rng().logical_state(),
            sim.main_rng().logical_state(),
            sim.mapgen_rng().logical_state(),
        );
        assert_eq!(
            sim.techno_player_controllable(engineer, &rules),
            row["native"]["output"]["returned_al"] == 1,
            "{name}"
        );
        assert_eq!(
            sim.engineer_building_action(engineer, hover.stable_id, &rules),
            Some(crate::sim::world::EngineerBuildingAction::Repair(true)),
            "control admission must not change WhatAction: {name}"
        );
        let mut selected = vec![engineer];
        let commands = engineer_capture_orders(&sim, &rules, &mut selected, &hover)
            .expect("hut arm consumes blocked and allowed clicks");
        assert_eq!(
            commands.len() as u64,
            row["object_click"]["output"]["queue_calls"]
                .as_u64()
                .unwrap(),
            "{name}"
        );
        assert!(
            selected.is_empty(),
            "handled Engineer must not reach a later input branch: {name}"
        );
        if !commands.is_empty() {
            assert_eq!(
                commands,
                [Command::CaptureBuilding {
                    engineer_id: engineer,
                    target_building_id: hover.stable_id
                }],
                "{name}"
            );
        }
        assert_eq!(sim.state_hash(), before, "{name}");
        assert_eq!(
            serde_json::to_value(sim.entities().get(engineer).unwrap()).unwrap(),
            actor,
            "{name}"
        );
        assert_eq!(
            (
                sim.scenario_rng().logical_state(),
                sim.main_rng().logical_state(),
                sim.mapgen_rng().logical_state()
            ),
            rng,
            "{name}"
        );
        compared += 1;
    }
    assert_eq!(compared, 21);
    assert_eq!(
        unrepresented,
        [
            "robot_native_save_control",
            "emp_native_save_positive",
            "emp_negative"
        ]
    );
}

#[test]
fn move_together_preserves_mixed_clicks_and_keeps_each_drawn_point() {
    use crate::app::input::state::MatchInputState;
    use crate::sim::command::{
        Command, CommandEnvelope, CommandRecord, MegaMissionOrder, MegaMissionRecord,
        MegaMissionTarget, MoveTogetherRecord,
    };
    let targets = [(11_u64, 10_u16), (18, 12), (31, 14)];
    let feedback = targets.map(|(entity_id, target_rx)| {
        CommandEnvelope::new(
            Default::default(),
            82,
            Command::Move {
                entity_id,
                target_rx,
                target_ry: 9,
            },
        )
    });
    let mut encoded = targets.map(|(id, x)| {
        let mut record = CommandRecord::encode(0, 0, 81, &[]).unwrap();
        MegaMissionRecord {
            house_id: 0,
            frame: 81,
            source_id: id as i32,
            order: MegaMissionOrder::Move {
                target_x: x as i16,
                target_y: 9,
            },
            auxiliary: MegaMissionTarget::Null,
        }
        .write_into(&mut record)
        .unwrap();
        CommandEnvelope::synchronized(record, 82)
    });
    let original = encoded.clone();
    let mut input = MatchInputState::new(Default::default());
    assert!(!orders::coordinate_moves(
        &mut input,
        &mut encoded,
        &feedback,
        |id| id == 18
    ));
    assert_eq!(encoded, original);
    assert!(orders::coordinate_moves(
        &mut input,
        &mut encoded,
        &feedback,
        |id| id != 18
    ));
    let decode = |order: &CommandEnvelope| {
        let Command::SynchronizedRecord { record } = &order.payload else {
            panic!("expected a synchronized move");
        };
        MoveTogetherRecord::decode(record).unwrap()
    };
    let group = decode(&encoded[0]).group;
    for (order, (id, x)) in encoded.iter().zip(targets) {
        let move_order = decode(order);
        assert_eq!(move_order.actor, id as u32);
        assert_eq!(move_order.group, group);
        assert_eq!(move_order.destination, (x, 9));
        assert_eq!(order.execute_tick, 82);
    }
    // Same first member and execution tick, but a second click.
    let mut second = original;
    assert!(orders::coordinate_moves(
        &mut input,
        &mut second[..2],
        &feedback[..2],
        |_| true
    ));
    assert_ne!(decode(&second[0]).group, group);
    assert_eq!(decode(&second[0]).group, decode(&second[1]).group);
}
