use super::*;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::{command::Command, pathfinding::PathGrid};
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::jumpjet_movement::jumpjet_stop_moving;
use crate::sim::movement::run_walk_boundary;
pub(super) use crate::sim::world::entry_test_fixture::{fixture, fixture_with_rules};
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::overlay_cell_mut_for_test;
use crate::sim::world::sim_state_access::retain_process_state_for_load;

/// The engineer's owner as the player's house (mode 0's PlayerControl): the
/// repair order is the player's, and Mission_Capture sends a computer
/// house's capturer without a target hunting (`0x004D4C14..0x004D4C6B`).
fn player_house(sim: &mut Simulation) {
    let owner = sim.interner.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 0, 0);
    house.set_player_control_for_test(true);
    sim.houses.register(house);
    // The hut's computer owner.
    let soviets = sim.interner.intern("Soviets");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            soviets, 1, None, false, 0, 0,
        ));
}

/// The boundary (`0x0075C117..0x0075C1AE`) relinks the man at his current
/// XYZ through Mark, which skips an Infantry's raw receiver
/// (`0x0047E9EA` / `0x0047EAFE`): his bit stays on the head his acceptance
/// marked, after it cleared his old spot (`0x0075C2A0` / `0x0075C5F1`).
#[cfg(tests_sim_world_a_b)]
#[test]
fn walk_boundary_relinks_current_xyz_and_leaves_the_raw_bit_on_the_head() {
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::{ground_pose, locomotor::MovementLayer, walk_head};
    use crate::util::fixed_math::SimFixed;

    let (mut sim, rules, registry) = fixture();
    let id = sim
        .spawn_object("ENGINEER", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let grid = path_grid_snapshot(&sim.map.path_grid);
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: id,
            target_rx: 17,
            target_ry: 15,
        },
        Some(&rules),
    ));
    drop(grid);
    let head = DriveCoord {
        x: 16 * 256 + 192,
        y: 15 * 256 + 192,
        z: 0,
    };
    let (owner, queue) = {
        let e = sim.substrate.entities.get_mut(id).unwrap();
        e.position.set_sub_x_for_test(SimFixed::from_num(192));
        e.position.set_sub_y_for_test(SimFixed::from_num(64));
        e.locomotor.as_mut().unwrap().set_step_head(Some(head));
        (e.owner(), e.navigation.path_replay().clone())
    };
    sim.substrate
        .raw_cell_occupation
        .clear_ground_infantry(15, 15, 0x1f);
    walk_head::raw_at(
        &mut sim.substrate.raw_cell_occupation,
        owner,
        head,
        true,
        sim.map.resolved_terrain.as_ref(),
        None,
    );
    let crossing = DriveCoord {
        x: 16 * 256 + 8,
        y: 15 * 256 + 64,
        z: 0,
    };
    run_walk_boundary(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        id,
        crossing,
        &rules,
        Some(&registry),
    );
    let (e, e_status) = sim.substrate.entities.get_with_status(id).unwrap();
    assert_eq!(ground_pose::position_world_coord(&e.position), crossing);
    assert!(e_status.cell_marked() && sim.substrate.entities.foot_occupation_enabled(id));
    assert_eq!(e.sub_cell(), Some(0));
    assert_eq!(e.locomotor.as_ref().unwrap().step_head(), Some(head));
    assert_eq!(e.navigation.path_replay().clone(), queue);
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(15, 15) & 0x1f,
        0
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(16, 15) & 0x1f,
        0x10
    );
    assert_eq!(
        sim.substrate
            .raw_cell_occupation
            .ground_infantry_owner(16, 15),
        Some(owner)
    );
    assert!(sim.substrate.occupancy.get(15, 15).is_none_or(|list| {
        !list
            .iter_layer(MovementLayer::Ground)
            .any(|entry| entry.entity_id == id)
    }));
    assert!(sim.substrate.occupancy.get(16, 15).is_some_and(|list| {
        list.iter_layer(MovementLayer::Ground)
            .any(|entry| entry.entity_id == id && entry.sub_cell == Some(0))
    }));
    assert!(repair_sounds(&sim).is_empty());
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn production_fresh_head_and_raw_history_match_original_walk_producer() {
    use crate::sim::components::DriveCoord;
    use crate::util::fixed_math::SimFixed;
    let data: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/walk_head_occupation.json",
    ))
    .unwrap();
    let cases = data["producer"].as_array().unwrap();
    assert_eq!(cases.len(), 4);
    for case in cases {
        let (mut sim, rules, registry) = fixture();
        let id = sim
            .spawn_object("ENGINEER", "Americans", 9, 10, 0, &rules)
            .unwrap();
        for x in [9, 10] {
            let c = sim
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, 10)
                .unwrap();
            c.level = 2;
            c.slope_type = 1;
        }
        sim.map.path_grid = Some(Arc::new(PathGrid::from_resolved_terrain(
            sim.map.resolved_terrain.as_ref().unwrap(),
        )));
        let owner = {
            let e = sim.substrate.entities.get_mut(id).unwrap();
            e.position.set_sub_x_for_test(SimFixed::from_num(192));
            e.position.set_sub_y_for_test(SimFixed::from_num(64));
            e.position.set_z_for_test(2);
            e.position.set_exact_z_leptons_for_test(Some(260));
            e.owner()
        };
        sim.substrate
            .raw_cell_occupation
            .clear_ground_infantry(9, 10, 0x1f);
        sim.substrate
            .raw_cell_occupation
            .mark_ground_infantry_for_test(9, 10, 4, owner);
        let ground = case["input"]["ground"].as_u64().unwrap() as u8;
        sim.substrate
            .raw_cell_occupation
            .mark_ground_infantry_for_test(10, 10, ground, owner);
        let grid = path_grid_snapshot(&sim.map.path_grid);
        assert!(sim.apply_command(
            "Americans",
            &Command::Move {
                entity_id: id,
                target_rx: 10,
                target_ry: 10,
            },
            Some(&rules),
        ));
        drop(grid);
        sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        let output = &case["output"];
        let expected = DriveCoord {
            x: output["head"][0].as_i64().unwrap() as i32,
            y: output["head"][1].as_i64().unwrap() as i32,
            z: output["head"][2].as_i64().unwrap() as i32,
        };
        let accepted = output["accepted"].as_bool().unwrap();
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .step_head(),
            accepted.then_some(expected),
            "{case}"
        );
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(9, 10),
            output["current_ground"].as_u64().unwrap() as u8,
            "{case}"
        );
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(10, 10),
            output["ground"].as_u64().unwrap() as u8,
            "{case}"
        );
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .ground_infantry_owner(9, 10),
            (!accepted).then_some(owner),
            "{case}"
        );
    }
}

// The legacy global-repair tests below now start at an admitted completed
// Walk head. Actual command traversal is covered above; these cases isolate
// PerCell's publication and live Logic-vector continuation.
pub(in crate::sim::world) fn ready_repair_fixture(
    overlay: Option<u8>,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    u64,
) {
    let (mut sim, rules, registry) = fixture();
    sim.mapgen_rng = Simulation::with_seed(0).mapgen_rng;
    player_house(&mut sim);
    let hut = sim
        .spawn_object("CABHUT", "Soviets", 16, 15, 0, &rules)
        .unwrap();
    if let Some(overlay) = overlay {
        for (x, y) in [(17, 14), (17, 15), (17, 16)] {
            overlay_cell_mut_for_test(
                sim.map.resolved_terrain.as_ref(),
                &mut sim.map.overlay_grid,
                x,
                y,
            )
            .overlay_id = Some(crate::rules::overlay_types::OverlayId::from(overlay));
            sim.map
                .overlay_grid
                .as_mut()
                .unwrap()
                .write_bridge_overlay_identity(x, y, overlay);
        }
    }
    (sim, rules, registry, hut)
}

pub(in crate::sim::world) fn ready_engineer(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    hut: u64,
) -> u64 {
    use crate::sim::components::{DriveCoord, NavTargetRef};
    let id = sim
        .spawn_object("ENGINEER", "Americans", 15, 15, 0, rules)
        .unwrap();
    accept_destination(sim, id, rules);
    sim.substrate
        .mission_assign_exact(
            id,
            crate::sim::mission::MissionId::from_known(
                crate::rules::mission_data::MissionType::Capture,
            ),
            sim.session.binary_frame(),
        )
        .unwrap();
    let e = sim.substrate.entities.get_mut(id).unwrap();
    e.navigation
        .set_nav_com_for_test(Some(NavTargetRef::Object { id: hut }));
    let head = DriveCoord::cell(16, 15, 0);
    e.locomotor
        .as_mut()
        .unwrap()
        .set_walk_destination(Some(head));
    run_walk_boundary(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        id,
        head,
        rules,
        Some(registry),
    );
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .set_step_head(Some(head));
    id
}

pub(in crate::sim::world) fn repair_frame(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> crate::sim::world::TickResult {
    sim.advance_tick(&[], Some(rules), None, Some(registry), 67)
}

/// One entry per repair announcement: whether it published the type-14 radar
/// request whose client-side accept gates `EVA_BridgeRepaired`.
fn repair_sounds(sim: &Simulation) -> Vec<bool> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            crate::sim::world::SimSoundEvent::BridgeRepaired { radar, .. } => {
                Some(radar.is_some_and(|request| {
                    request.event_type == crate::sim::radar::RadarEventType::BridgeRepaired
                }))
            }
            _ => None,
        })
        .collect()
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn repair_pointer_expiry_uses_descending_infantry_registry_and_preserves_paid_heads() {
    use crate::sim::components::NavTargetRef;
    let (mut sim, rules, registry, hut) = ready_repair_fixture(None);
    let a = ready_engineer(&mut sim, &rules, &registry, hut);
    let b = ready_engineer(&mut sim, &rules, &registry, hut);
    let c = ready_engineer(&mut sim, &rules, &registry, hut);
    let mut expected = sim.scenario_rng.clone();
    let mut delays = BTreeMap::new();
    let mut locomotors = BTreeMap::new();
    for id in [c, b, a] {
        delays.insert(id, expected.next_range_u32_inclusive(4, 8));
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(hut)));
        let e = sim.substrate.entities.get_mut(id).unwrap();
        e.navigation
            .set_nav_com_aux_for_test(Some(NavTargetRef::Cell { rx: 19, ry: 19 }));
        e.navigation
            .push_nav_queue_for_test(NavTargetRef::Object { id: hut });
        e.navigation
            .push_nav_queue_for_test(NavTargetRef::Cell { rx: 16, ry: 15 });
        e.mark_live_contact_with(hut);
        locomotors.insert(id, serde_json::to_value(&e.locomotor).unwrap());
        sim.substrate
            .entities
            .passive_scan_mut_for_test(id)
            .unwrap()
            .timer_mut_for_test()
            .arm(sim.session.binary_frame(), 30);
    }
    // Registry membership survives Limbo and is independent of Logic's list.
    sim.substrate
        .entities
        .status_mut_for_test(c)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    // The hut itself is not an Infantry receiver even if it holds the pointer.
    sim.substrate
        .entities
        .get_mut(hut)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::Object { id: hut }));
    sim.expire_infantry_bridge_hut_targets(
        hut,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(sim.scenario_rng.state(), expected.state());
    for id in [a, b, c] {
        let e = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            sim.substrate
                .entities
                .passive_scan(id)
                .unwrap()
                .timer()
                .duration(),
            delays[&id]
        );
        assert!(sim.substrate.entities.attack_target_of(id).is_none());
        assert_eq!(e.navigation.nav_com(), None);
        assert_eq!(e.navigation.nav_com_aux(), None, "native clears the pair");
        assert_eq!(
            e.navigation.nav_queue(),
            [NavTargetRef::Cell { rx: 16, ry: 15 }]
        );
        assert_eq!(serde_json::to_value(&e.locomotor).unwrap(), locomotors[&id]);
        assert!(
            e.has_live_contact_with(hut),
            "control0 keeps radio contacts"
        );
    }
    assert_eq!(
        sim.substrate
            .entities
            .get(hut)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::Object { id: hut })
    );
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn hut_queries_pending_uninit_and_active_tube_exit_before_other_gates() {
    use crate::map::resolved_terrain::ResolvedTerrainGrid;
    use crate::map::tube_facts::{TubeFact, TubeId};
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
    let (mut sim, rules, registry) = fixture();
    let hut = sim
        .spawn_object("CABHUT", "Americans", 16, 15, 0, &rules)
        .unwrap();
    let id = sim
        .spawn_object("ENGINEER", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/hut_scatter.json",
    ))
    .unwrap();
    let row = &rows[8];
    let head = DriveCoord {
        x: 10368,
        y: 10624,
        z: 0,
    };
    let (e, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(id)
        .unwrap();
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(false);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
    e.locomotor.as_mut().unwrap().set_step_head(Some(head));
    assert!(
        !sim.scatter_building_infantry(
            hut,
            &rules,
            Some(&registry),
            &mut crate::sim::world::FrameEffects::default()
        )
        .unwrap()
    );
    let dummy = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .shared_cell_dummy()
        .snapshot();
    assert_eq!(
        serde_json::json!([dummy.coord.0, dummy.coord.1]),
        row["output"]["dummy"]
    );
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    sim.map.resolved_terrain = Some(ResolvedTerrainGrid::from_cells_with_tubes(
        33,
        33,
        terrain.cells().to_vec(),
        vec![TubeFact::explicit((15, 15), (u16::MAX, 2), 0, vec![0])],
    ));
    {
        let e = sim.substrate.entities.get_mut(id).unwrap();
        e.locomotor = None;
    }
    sim.substrate
        .entities
        .set_low_bridge_tube_state(
            id,
            Some(LowBridgeTubeMovementState::for_test(
                TubeId(0),
                0,
                DriveCoord::cell(7, 8, 999),
            )),
        );
    let coord = foot_navigation_coordinate(
        &sim.substrate.entities,
        sim.map.resolved_terrain.as_ref(),
        id,
    )
    .unwrap();
    assert_eq!(
        serde_json::json!([coord.x, coord.y, coord.z]),
        rows[11]["output"]["coordinates"][0]
    );
}

/// An unrelated stock-kind Rocketeer still receives +4C before the hut gate.
/// Covers production construction/order and native phase0 activation; full
/// Jumpjet flight/landing and a Rocketeer actually occupying the hut are separate.
#[cfg(tests_sim_world_a_b)]
#[test]
fn repair_queries_unrelated_rocketeer_after_move_and_snapshot_restore() {
    use crate::sim::{components::DriveCoord, snapshot::GameSnapshot};
    for ordered in [false, true] {
        let (mut sim, rules, registry, hut) = ready_repair_fixture(Some(231));
        let rocketeer = sim
            .spawn_object("JUMPJET", "Americans", 19, 15, 0, &rules)
            .unwrap();
        let current = crate::sim::movement::ground_pose::position_world_coord(
            &sim.substrate.entities.get(rocketeer).unwrap().position,
        );
        assert_eq!(
            foot_navigation_coordinate(
                &sim.substrate.entities,
                sim.map.resolved_terrain.as_ref(),
                rocketeer
            )
            .unwrap(),
            current
        );
        if ordered {
            // Infantry's accepted Foot setter4D96C2..9707 runs after Jumpjet
            // MoveTo: reset timers/latch while preserving the retry dword.
            let path_runtime = sim
                .substrate
                .entities
                .get_mut(rocketeer)
                .unwrap()
                .navigation
                .path_runtime_mut();
            path_runtime.set_movement_timer_for_test(crate::sim::timer::CdTimer::from_raw(-1, 7));
            path_runtime.set_blocked_timer_for_test(crate::sim::timer::CdTimer::from_raw(-1, 31));
            path_runtime.set_path_blocked_for_test(true);
            path_runtime.set_retries_left_for_test(256);
            let grid = path_grid_snapshot(&sim.map.path_grid);
            assert!(
                (sim.apply_command_with_overlays(
                    crate::sim::command::CommandSender::Player(None),
                    "Americans",
                    &Command::Move {
                        entity_id: rocketeer,
                        target_rx: 20,
                        target_ry: 15,
                    },
                    &rules,
                    Some(&registry),
                    &mut crate::sim::world::FrameEffects::default()
                ))
                .is_ok()
            );
            drop(grid);
            let mut expected_runtime =
                crate::sim::components::FootPathRuntime::at_frame(sim.session.binary_frame());
            expected_runtime.set_blocked_timer_for_test(crate::sim::timer::CdTimer::started(
                sim.session.binary_frame() as i32,
                60,
            ));
            expected_runtime.set_retries_left_for_test(256);
            assert_eq!(
                sim.substrate
                    .entities
                    .get(rocketeer)
                    .unwrap()
                    .navigation
                    .path_runtime()
                    .clone(),
                expected_runtime
            );
            let state = sim
                .substrate
                .entities
                .get(rocketeer)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .jumpjet_runtime()
                .unwrap();
            assert!(state.moving());
            assert_eq!(state.phase(), 0, "MoveTo does not activate phase0");
            assert_ne!(
                state.destination(),
                DriveCoord::cell(20, 15, 0),
                "Infantry keeps the selected subcell"
            );
            // A Rocketeer is a Jumpjet, so its locomotor owns the tick now:
            // `Process 0x0054AEC0` dispatches State 0 (`0x0054B980`), which is
            // what promotes a moving owner out of the ground state. The air
            // adapter no longer touches Jumpjets at all.
            sim.tick_air_movement_with_cell_lists_one(
                rocketeer,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
            assert_eq!(
                sim.substrate
                    .entities
                    .get(rocketeer)
                    .unwrap()
                    .locomotor
                    .as_ref()
                    .unwrap()
                    .jumpjet_runtime()
                    .unwrap()
                    .phase(),
                1
            );
        }
        let state = sim
            .substrate
            .entities
            .get(rocketeer)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .clone();
        let coordinate = foot_navigation_coordinate(
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
            rocketeer,
        )
        .unwrap();
        // Map assets are deliberately skipped by the snapshot envelope.
        // Supply the same map-load grid and run the production restore owners
        // before resuming repair; this fixture has no wall contributions.
        let map_terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
        let saved = GameSnapshot::save(&sim, 0, 0, "jumpjet", 0);
        let mut restored = GameSnapshot::load(&saved).unwrap().sim;
        retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&sim),
        );
        restored.restore_after_snapshot_load().unwrap();
        resolve_type_handles(&mut restored.interner, &mut restored.rule_handles, &rules);
        rebuild_caches_after_load(
            &mut restored.interner,
            &restored.terrain_objects,
            &mut restored.map.resolved_terrain,
            &restored.map.shared_cell_dummy,
            &mut restored.bridge_explosions,
            &mut restored.metallic_debris,
            &mut restored.terrain_speed_config,
            map_terrain,
            crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
            &rules,
        );
        restored
            .restore_map_authority_after_snapshot_load(&rules, &registry, None)
            .unwrap();
        assert_eq!(
            foot_navigation_coordinate(
                &restored.substrate.entities,
                restored.map.resolved_terrain.as_ref(),
                rocketeer
            )
            .unwrap(),
            coordinate
        );
        assert_eq!(
            restored
                .substrate
                .entities
                .get(rocketeer)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .jumpjet_runtime(),
            Some(&state)
        );
        let engineer = ready_engineer(&mut restored, &rules, &registry, hut);
        assert!(
            restored
                .object_type(
                    restored
                        .substrate
                        .entities
                        .get(engineer)
                        .unwrap()
                        .type_ref(),
                    &rules
                )
                .is_some_and(|t| t.engineer)
        );
        assert!(
            restored
                .object_type(
                    restored.substrate.entities.get(hut).unwrap().type_ref(),
                    &rules
                )
                .is_some_and(|t| t.bridge_repair_hut)
        );
        let describe = |world: &Simulation| {
            let e = world.substrate.entities.get_with_hot(engineer);
            format!(
                "actor={:?}; first_hut={:?}; overlay={:?}; wood={}; sounds={:?}",
                e.map(|(e, hot)| (
                    crate::sim::movement::ground_pose::position_world_coord(&e.position),
                    hot.mission().current(),
                    e.navigation.nav_com(),
                    e.locomotor.as_ref().and_then(|l| l.step_head()),
                    hot.status().lifecycle(),
                )),
                world.substrate.occupancy.first_building_on_layer(
                    16,
                    15,
                    crate::sim::movement::locomotor::MovementLayer::Ground
                ),
                [(17, 14), (17, 15), (17, 16)].map(|(x, y)| world
                    .map
                    .overlay_grid
                    .as_ref()
                    .unwrap()
                    .cell(x, y)
                    .overlay_id),
                world
                    .map
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .wood_bridge_set_base(),
                repair_sounds(world)
            )
        };
        let before = describe(&restored);
        let result = repair_frame(&mut restored, &rules, &registry);
        assert!(
            result.bridge_state_changed,
            "ordered={ordered}; before={before}; after={}",
            describe(&restored)
        );
        assert!(restored.substrate.entities.get(engineer).is_none());
        assert!(restored.substrate.entities.is_alive(rocketeer));
        assert_eq!(repair_sounds(&restored), [true]);
    }
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn jumpjet_query_fields_hash_and_restore_as_one_suspended_instance() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::{components::DriveCoord, snapshot::GameSnapshot};
    let (mut sim, rules, _) = fixture();
    let id = sim
        .spawn_object("JUMPJET", "Americans", 19, 15, 0, &rules)
        .unwrap();
    let initial = sim.state_hash();
    let runtime = sim
        .substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .jumpjet_runtime_mut()
        .unwrap();
    *runtime = runtime.clone().with_destination_for_test(DriveCoord {
        x: 5312,
        y: 3904,
        z: 208,
    });
    let coordinate_hash = sim.state_hash();
    assert_ne!(initial, coordinate_hash);
    let runtime = sim
        .substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .jumpjet_runtime_mut()
        .unwrap();
    *runtime = runtime.clone().with_moving_for_test(true);
    let moving_hash = sim.state_hash();
    assert_ne!(coordinate_hash, moving_hash);
    let runtime = sim
        .substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .jumpjet_runtime_mut()
        .unwrap();
    *runtime = runtime.clone().with_phase_for_test(3);
    assert_ne!(moving_hash, sim.state_hash());
    let retained = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap()
        .clone();
    let loco = sim
        .substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap();
    assert!(loco.begin_piggyback(LocomotorKind::Walk, 0));
    let saved = GameSnapshot::save(&sim, 0, 0, "jumpjet stash", 0);
    let mut restored = GameSnapshot::load(&saved).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    let before = restored.state_hash();
    // The suspended payload is hashed too; active Walk is unchanged.
    let loco = restored
        .substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap();
    let original = serde_json::to_string(&loco.piggyback()).unwrap();
    let mut changed = original.clone();
    assert!(changed.contains("5312"));
    changed = changed.replacen("5312", "5313", 1);
    loco.set_piggyback_for_test(serde_json::from_str(&changed).unwrap());
    assert_ne!(before, restored.state_hash());
    let loco = restored
        .substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap();
    loco.set_piggyback_for_test(serde_json::from_str(&original).unwrap());
    assert!(loco.end_piggyback().is_some());
    assert_eq!(loco.jumpjet_runtime(), Some(&retained));
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn failed_jumpjet_stop_stock_fatal_receiver_precedes_cache_retirement() {
    use crate::sim::{components::DriveCoord, movement::jumpjet_movement::JumpjetRuntime};
    use serde_json::json;
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/jumpjet_stop_damage.json",
    ))
    .unwrap();
    assert_eq!(
        rows[0]["output"], rows[1]["output"],
        "original alias/copied fatal core controls"
    );
    for row in [&rows[0], &rows[2], &rows[3], &rows[4]] {
        let (mut sim, mut rules, _) = fixture();
        rules.bridge_warheads.c4_name = "Super".into();
        let id = sim
            .spawn_object("JUMPJET", "Americans", 19, 15, 0, &rules)
            .unwrap();
        // Supplied failed-search terrain exercises the real FNPC receiver;
        // it is not a claim that every stock map can strand a Rocketeer.
        for y in 0..33 {
            for x in 0..33 {
                sim.map
                    .resolved_terrain
                    .as_mut()
                    .unwrap()
                    .cell_mut_for_test(x, y)
                    .unwrap()
                    .speed_costs
                    .hover = Some(crate::rules::terrain_rules::test_speed_percent(0));
            }
        }
        let (e, health) = sim.substrate.entities.get_mut_with_health(id).unwrap();
        health.set_for_test(i32::try_from(row["input"]["health"].as_i64().unwrap()).unwrap());
        *e.locomotor.as_mut().unwrap().jumpjet_runtime_mut().unwrap() = JumpjetRuntime::default()
            .with_destination_for_test(DriveCoord {
                x: 2752,
                y: 2752,
                z: 208,
            })
            .with_moving_for_test(true)
            .with_phase_for_test(1);
        assert!(jumpjet_stop_moving(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &mut sim.scenario_rng,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            id,
            &rules
        ));
        sim.apply_call_follow_ups(&rules, &mut crate::sim::world::FrameEffects::default());
        let (e, e_core) = sim.substrate.entities.get_with_core(id).unwrap();
        let state = e.locomotor.as_ref().unwrap().jumpjet_runtime().unwrap();
        assert_eq!(
            i64::from(e_core.health().current()),
            row["output"]["health"].as_i64().unwrap()
        );
        assert_eq!(
            json!([
                state.destination().x,
                state.destination().y,
                state.destination().z
            ]),
            row["output"]["state"]["destination"]
        );
        assert_eq!(json!(state.moving()), row["output"]["state"]["moving"]);
        assert_eq!(json!(state.phase()), row["output"]["state"]["phase"]);
        if row["input"]["health"] == 100 {
            assert!(
                e_core.status().is_dying() || !e_core.is_alive(),
                "fatal receiver/lifecycle completed before Stop returns"
            );
            assert_eq!(row["output"]["damage_trace"][1]["health"], 0);
            assert_ne!(
                row["output"]["damage_trace"][1]["destination"],
                json!([0, 0, 0]),
                "native HP0 precedes callback and cache clear"
            );
        } else {
            assert!(
                !e_core.status().is_dying(),
                "nonpositive-health Stop never dispatches damage"
            );
            assert!(row["output"]["damage_trace"].as_array().unwrap().is_empty());
        }
    }
}

/// The accepted setter's timer tail (Foot 0x4D96C2..0x4D9707); callers
/// supply the Walk destination and head.
fn accept_destination(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    let timing =
        crate::sim::movement::DestinationTiming::from_rules(sim.session.binary_frame(), rules);
    let e = sim.substrate.entities.get_mut(id).unwrap();
    crate::sim::movement::movement_commands::accept_destination_timing(timing, e);
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn floating_ordinary_bridge_middle_collapses_kills_units_and_opens_water_passage() {
    use crate::map::resolved_terrain::zone_class;
    use crate::rules::locomotor_type::MovementZone;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::movement::locomotor::MovementLayer;

    let mut extra = String::from(
        "[VehicleTypes]\n0=MTNK\n1=BSUB\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [BSUB]\nStrength=300\nArmor=heavy\nNaval=yes\nSpeed=4\nSpeedType=Float\n\
         MovementZone=Water\nLocomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n\
         [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\nBuildable=no\n\
         [Road]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\nBuildable=no\n",
    );
    for id in 74..=99 {
        extra.push_str(&format!("[O{id}]\nLand=Road\nNoUseTileLandType=yes\n"));
    }
    // Retail LOBRDG27 (100): Land=Clear, NoUseTileLandType=no so recalc
    // restores the underlying TMP Water tile's LandType::Water & WATER zone.
    extra.push_str("[O100]\nLand=Clear\nNoUseTileLandType=no\n");

    let (mut sim, rules, _registry) = fixture_with_rules(&extra);
    player_house(&mut sim);
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);

    // Carve a north-south water channel across x=15..=17, separated by dry land
    // at x<=14 and x>=18 north/south of the bridge, crossed by a 3-wide wooden
    // NS bridge at x=12..=20, y=15..=17 (ramps at x=12 and x=20, body over
    // water at x=13..=19). Breaking x=13 alone leaves x=14..=19 standing and
    // cannot connect to x=15..=17 (even diagonally); breaking x=19 detaches
    // x=14..=18 and collapses the entire middle into water.
    {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        crate::map::resolved_terrain::install_water_repair_test_catalog_with_rules(
            terrain,
            &rules.terrain_rules,
        );
        terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
        let water_costs = terrain.land_speed_costs(i32::from(LandType::Water.as_index()));
        let road_costs = terrain.land_speed_costs(i32::from(LandType::Road.as_index()));
        let grid = sim.map.overlay_grid.as_mut().unwrap();

        for y in 0..33u16 {
            for x in 15..=17u16 {
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.final_tile_index = 1;
                cell.final_sub_tile = 0;
                cell.land_type = LandType::Water.as_index();
                cell.base_land_type = LandType::Water.as_index();
                cell.speed_costs = water_costs;
                cell.base_speed_costs = water_costs;
                cell.zone_type = zone_class::WATER;
                cell.ground_walk_blocked = true;
            }
        }
        for x in 12..=20u16 {
            let overlay = match x {
                12 => 92u16,
                20 => 94u16,
                _ => 74u16,
            };
            for y in 15..=17u16 {
                grid.place_overlay(x, y, overlay, 0);
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                // Body spans (13..=19) sit over water tile 1; ramps (12, 20) sit on dry bank tile 0.
                cell.final_tile_index = if (13..=19).contains(&x) { 1 } else { 0 };
                cell.final_sub_tile = 0;
                cell.land_type = LandType::Road.as_index();
                cell.speed_costs = road_costs;
                cell.zone_type = zone_class::GROUND;
                cell.ground_walk_blocked = false;
            }
        }
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));

    // Spawn infantry and a tank on top of the middle bridge section, plus a
    // naval unit in the south river basin.
    let infantry = sim
        .spawn_object("ENGINEER", "Americans", 16, 16, 0, &rules)
        .expect("spawn infantry on bridge middle");
    let tank = sim
        .spawn_object("MTNK", "Americans", 15, 16, 0, &rules)
        .expect("spawn tank on bridge middle");
    let bsub = sim
        .spawn_object("BSUB", "Americans", 16, 19, 0, &rules)
        .expect("spawn BSUB in south water");

    assert!(
        !sim.map.zone_grid.as_ref().unwrap().can_reach(
            MovementZone::Water,
            (16, 19),
            MovementLayer::Ground,
            (16, 13),
            MovementLayer::Ground,
        ),
        "intact wooden bridge must block water passage"
    );

    // Hit 1 & 2: destroy west bridge end at (13, 16).
    let mut effects = FrameEffects::default();
    assert!(
        !BridgeDamageDrivers {
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
            frame_effects: effects.reborrow(),
        }
        .publication()
        .damage_ordinary((13, 16), Family::Low)
        .unwrap()
        .returned
    );
    assert!(
        BridgeDamageDrivers {
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
            frame_effects: effects.reborrow(),
        }
        .publication()
        .damage_ordinary((13, 16), Family::Low)
        .unwrap()
        .returned
    );
    // Middle section (14..=19) is still attached to east bank: units survive, channel still blocked.
    assert!(sim.substrate.entities.is_alive(infantry));
    assert!(sim.substrate.entities.is_alive(tank));
    assert!(
        !sim.map.zone_grid.as_ref().unwrap().can_reach(
            MovementZone::Water,
            (16, 19),
            MovementLayer::Ground,
            (16, 13),
            MovementLayer::Ground,
        ),
        "single broken end beside shore bank must not open the middle water channel"
    );

    // Hit 3 & 4: destroy east bridge end at (19, 16), detaching x=14..=18 from both banks.
    assert!(
        !BridgeDamageDrivers {
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
            frame_effects: effects.reborrow(),
        }
        .publication()
        .damage_ordinary((19, 16), Family::Low)
        .unwrap()
        .returned
    );
    assert!(
        BridgeDamageDrivers {
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
            frame_effects: effects.reborrow(),
        }
        .publication()
        .damage_ordinary((19, 16), Family::Low)
        .unwrap()
        .returned
    );

    // The entire middle span (x=13..=19, y=15..=17) collapsed into open water.
    for x in 13..=19u16 {
        for y in 15..=17u16 {
            assert_eq!(
                sim.map.overlay_grid.as_ref().unwrap().cell(x, y).overlay_id,
                Some(100),
                "collapsed cell ({x},{y}) must carry destroyed overlay 100"
            );
            let cell = sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(x, y)
                .unwrap();
            assert_eq!(
                cell.land_type,
                LandType::Water.as_index(),
                "collapsed cell ({x},{y}) must become Water"
            );
            assert_eq!(
                cell.zone_type,
                zone_class::WATER,
                "collapsed cell ({x},{y}) must have WATER zone class"
            );
        }
    }
    // Shore ramps remain standing.
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(12, 16)
            .overlay_id,
        Some(93)
    );
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(20, 16)
            .overlay_id,
        Some(95)
    );

    // Every unit standing on top of the detached middle bridge was destroyed.
    assert!(
        sim.substrate
            .entities
            .core_of(infantry)
            .is_none_or(|core| !core.is_alive() || core.status().is_dying()),
        "infantry on detached bridge middle must be destroyed"
    );
    assert!(
        sim.substrate
            .entities
            .core_of(tank)
            .is_none_or(|core| !core.is_alive() || core.status().is_dying()),
        "tank on detached bridge middle must be destroyed"
    );

    // Sea vessels can now reach and route straight across through the opened gap.
    assert!(
        sim.map.zone_grid.as_ref().unwrap().can_reach(
            MovementZone::Water,
            (16, 19),
            MovementLayer::Ground,
            (16, 13),
            MovementLayer::Ground,
        ),
        "collapsing the detached middle must connect south and north water zones"
    );
    let dest = sim
        .cell_click_destination(owner, bsub, (16, 13), false, &rules)
        .expect("naval click resolves");
    assert_eq!(
        dest,
        Some((16, 13)),
        "BSUB must be able to navigate straight across through the collapsed bridge gap"
    );

    // Ground traffic across the river is blocked while the bridge is collapsed.
    assert!(
        !sim.map.zone_grid.as_ref().unwrap().can_reach(
            MovementZone::Normal,
            (11, 16),
            MovementLayer::Ground,
            (21, 16),
            MovementLayer::Ground,
        ),
        "collapsed bridge must disconnect west and east banks for ground traffic"
    );

    // Now repair the fully collapsed bridge via an Engineer at the west hut.
    assert!(
        crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(&sim, (12, 14)),
        "repair hut must recognize collapsed ordinary bridge as repairable"
    );
    let sub_in_gap = sim
        .spawn_object("BSUB", "Americans", 16, 16, 0, &rules)
        .expect("spawn BSUB inside open bridge gap");
    let repair_eng = sim
        .spawn_object("ENGINEER", "Americans", 12, 14, 0, &rules)
        .expect("spawn repair engineer at west hut");
    assert!(
        repair_from_engineer(&mut sim, &rules, repair_eng, &mut effects)
            .expect("engineer repairs collapsed ordinary bridge")
    );

    // Every span cell (x=13..=19, y=15..=17) is restored to Road/GROUND, and
    // shore ramps return to healthy (92/94).
    for x in 13..=19u16 {
        for y in 15..=17u16 {
            let overlay = sim.map.overlay_grid.as_ref().unwrap().cell(x, y).overlay_id;
            assert!(
                matches!(overlay, Some(74..=77)),
                "repaired cell ({x},{y}) must carry healthy bridge overlay, got {overlay:?}"
            );
            let cell = sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(x, y)
                .unwrap();
            assert_eq!(
                cell.land_type,
                LandType::Road.as_index(),
                "repaired cell ({x},{y}) must return to Road"
            );
            assert_eq!(
                cell.zone_type,
                zone_class::GROUND,
                "repaired cell ({x},{y}) must return to GROUND zone class"
            );
        }
    }
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(12, 16)
            .overlay_id,
        Some(92)
    );
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(20, 16)
            .overlay_id,
        Some(94)
    );
    assert!(
        !crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(&sim, (12, 14)),
        "repaired bridge must no longer report as needing repair"
    );

    // Any sea vessel sitting inside the gap when repaired is destroyed.
    assert!(
        sim.substrate
            .entities
            .core_of(sub_in_gap)
            .is_none_or(|core| !core.is_alive() || core.status().is_dying()),
        "naval unit inside the gap when bridge is repaired must be destroyed"
    );

    // Ground traffic can cross the repaired bridge again.
    assert!(
        sim.map.zone_grid.as_ref().unwrap().can_reach(
            MovementZone::Normal,
            (11, 16),
            MovementLayer::Ground,
            (21, 16),
            MovementLayer::Ground,
        ),
        "repaired bridge must reconnect west and east banks for ground traffic"
    );
    let crossing_tank = sim
        .spawn_object("MTNK", "Americans", 11, 16, 0, &rules)
        .expect("spawn tank on west bank");
    assert_eq!(
        sim.cell_click_destination(owner, crossing_tank, (21, 16), false, &rules)
            .expect("ground click resolves"),
        Some((21, 16)),
        "ground tank must route straight across the repaired bridge"
    );

    // Sea traffic is blocked again by the repaired bridge.
    assert!(
        !sim.map.zone_grid.as_ref().unwrap().can_reach(
            MovementZone::Water,
            (16, 19),
            MovementLayer::Ground,
            (16, 13),
            MovementLayer::Ground,
        ),
        "repaired bridge must block water connectivity again"
    );
    let blocked_dest = sim
        .cell_click_destination(owner, bsub, (16, 13), false, &rules)
        .expect("naval click resolves");
    assert!(
        blocked_dest.is_none_or(|(_, ry)| ry >= 18),
        "BSUB must not route across the repaired bridge, got {blocked_dest:?}"
    );
}

#[cfg(tests_sim_world_a_b)]
#[test]
fn collapse_detached_bridges_no_keeps_retail_floating_middle_and_alters_config_hash() {
    use crate::map::resolved_terrain::zone_class;
    use crate::sim::pathfinding::passability::LandType;

    let mut base_extra = String::from(
        "[OverlayTypes]\n74=O74\n75=O75\n76=O76\n77=O77\n80=O80\n81=O81\n82=O82\n92=O92\n93=O93\n94=O94\n95=O95\n100=O100\n",
    );
    for id in [74, 75, 76, 77, 80, 81, 82, 92, 93, 94, 95] {
        base_extra.push_str(&format!("[O{id}]\nLand=Road\nNoUseTileLandType=yes\n"));
    }
    base_extra.push_str("[O100]\nLand=Clear\nNoUseTileLandType=no\n");

    let (_, default_rules, _) = fixture_with_rules(&base_extra);
    assert!(default_rules.general.collapse_detached_bridges);

    let strict_extra = format!("[General]\nCollapseDetachedBridges=no\n{base_extra}");
    let (mut sim, rules, _) = fixture_with_rules(&strict_extra);
    assert!(!rules.general.collapse_detached_bridges);
    assert_ne!(
        default_rules.simulation_config_hash(),
        rules.simulation_config_hash(),
        "CollapseDetachedBridges=no must change simulation_config_hash"
    );

    {
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        crate::map::resolved_terrain::install_water_repair_test_catalog_with_rules(
            terrain,
            &rules.terrain_rules,
        );
        terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
        let road_costs = terrain.land_speed_costs(i32::from(LandType::Road.as_index()));
        let grid = sim.map.overlay_grid.as_mut().unwrap();
        for x in 12..=20u16 {
            let overlay = match x {
                12 => 92u16,
                20 => 94u16,
                _ => 74u16,
            };
            for y in 15..=17u16 {
                grid.place_overlay(x, y, overlay, 0);
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.final_tile_index = if (13..=19).contains(&x) { 1 } else { 0 };
                cell.land_type = LandType::Road.as_index();
                cell.speed_costs = road_costs;
                cell.zone_type = zone_class::GROUND;
                cell.ground_walk_blocked = false;
            }
        }
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));

    let mut effects = FrameEffects::default();
    for x in [13, 19] {
        assert!(
            !BridgeDamageDrivers {
                sim: &mut sim,
                rules: &rules,
                collapsed: false,
                frame_effects: effects.reborrow(),
            }
            .publication()
            .damage_ordinary((x, 16), Family::Low)
            .unwrap()
            .returned
        );
        assert!(
            BridgeDamageDrivers {
                sim: &mut sim,
                rules: &rules,
                collapsed: false,
                frame_effects: effects.reborrow(),
            }
            .publication()
            .damage_ordinary((x, 16), Family::Low)
            .unwrap()
            .returned
        );
    }

    // Strict gamemd.exe parity: middle cells x=14..=18 stay standing.
    for x in 14..=18u16 {
        assert_ne!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(x, 16)
                .overlay_id,
            Some(100),
            "CollapseDetachedBridges=no must leave detached middle ({x},16) standing"
        );
    }
}

/// A broken high bridge over a river that also has a ford: both banks already
/// share a zone, so the repair requests no base connectivity (0x56C510).
#[cfg(tests_sim_world_a_b)]
#[test]
fn a_repaired_deck_joins_its_banks_when_a_ford_already_does() {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::pathfinding::zone_map::ZoneGrid;
    use crate::sim::world::entry_test_fixture::{FORD_BRIDGE_ROW, broken_bridge_beside_a_ford};
    use crate::util::save_codec;

    let (mut sim, rules, engineer) = broken_bridge_beside_a_ford();
    let zone = |zones: &ZoneGrid, x, layer| {
        zones
            .map_for(MovementZone::Normal)
            .unwrap()
            .zone_at(x, FORD_BRIDGE_ROW, layer)
    };
    let zones = sim.map.zone_grid.as_ref().unwrap();
    let bank = zone(zones, 17, MovementLayer::Ground);
    assert_ne!(bank, 0);
    assert_eq!(
        zone(zones, 22, MovementLayer::Ground),
        bank,
        "the ford joins the banks"
    );

    assert!(
        repair_from_engineer(&mut sim, &rules, engineer, &mut FrameEffects::default()).unwrap()
    );
    assert!(sim.rebuild_dynamic_navigation(&rules));

    let live = sim.map.zone_grid.as_ref().unwrap();
    for x in 18..=21 {
        assert_eq!(zone(live, x, MovementLayer::Ground), 0, "water at {x}");
        assert_eq!(zone(live, x, MovementLayer::Bridge), bank, "deck at {x}");
    }
    // A loaded game builds the same table from the saved bridge.
    let bytes = save_codec::serialize::<ZoneGrid>(live).unwrap();
    let mut loaded: ZoneGrid = save_codec::deserialize(&bytes).unwrap();
    loaded
        .finish_native_load(
            sim.map.path_grid.as_deref().unwrap(),
            sim.map.resolved_terrain.as_ref().unwrap(),
            sim.map.bridge_state.as_ref().unwrap().endpoint_records(),
            sim.playfield_bounds,
        )
        .unwrap();
    let deck = |zones: &ZoneGrid| {
        zones
            .map_for(MovementZone::Normal)
            .unwrap()
            .bridge_redirect_for_test()
            .cloned()
    };
    assert_eq!(deck(live), deck(&loaded));
}
