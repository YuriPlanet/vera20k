//! The group spread's height reads against the original `0x0064CDA0` slices:
//! tools/spatial_oracle/group_spread_gates.{py,json,meta.json}.

use super::{FormationKey, formation_key, spread_height, within_spread_band};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::world::Simulation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::command_schedule::take_frame_commands_for_test;
use crate::sim::world::common_raw_test_terrain_cell;
use crate::sim::world::group_orders::adjust_staged_megamission_destinations;
use crate::sim::world::planning::encode_plan_commit_record;
use crate::sim::world::planning::encode_planning_order_record;
use crate::sim::world::planning::planning_draw_graph;
use crate::sim::world::planning::publish_planning_commands;
use crate::sim::world::world_commands::decode_native_command_record;
use crate::sim::world::world_commands::encode_megamission_record;

/// `0x0064CDA0` returns at once unless the destination token is a Cell
/// (`0x0064CDCA..0x0064CDDC`): a Move onto an object and an attack-move with a
/// target or an object destination have no run key.
#[test]
fn only_a_cell_destination_has_a_spread_key() {
    let attack_move = |target, destination| Command::AttackMove {
        entity_id: 1,
        target,
        destination,
    };
    let move_to_cell = Command::Move {
        entity_id: 1,
        target_rx: 4,
        target_ry: 5,
    };
    assert_eq!(
        formation_key(&move_to_cell),
        Some(FormationKey {
            action: 2,
            target: 0,
            target_kind: 0,
            destination: 5004,
            cell: (4, 5)
        })
    );
    assert_eq!(
        formation_key(&attack_move(None, Some(TargetKind::Cell(4, 5)))),
        Some(FormationKey {
            action: 29,
            target: 0,
            target_kind: 0,
            destination: 5004,
            cell: (4, 5)
        })
    );
    for command in [
        Command::MoveToObject {
            entity_id: 1,
            target_id: 2,
        },
        attack_move(None, Some(TargetKind::Entity(2))),
        attack_move(Some(TargetKind::Entity(2)), None),
    ] {
        assert_eq!(formation_key(&command), None, "{command:?}");
    }
}

#[test]
fn spread_heights_and_band_match_the_original_slices() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/group_spread_gates.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 524);
    for row in rows {
        let input = &row["input"];
        let cell = |x, level: &str, flags: &str| {
            let level = input[level].as_i64().unwrap() as i8 as u8;
            let mut cell = common_raw_test_terrain_cell(x, 0, level, false);
            cell.bridge_facts.raw_flags = input[flags].as_u64().unwrap() as u32;
            cell
        };
        let terrain = ResolvedTerrainGrid::from_cells(
            2,
            1,
            vec![
                cell(0, "target_level", "target_flags"),
                cell(1, "candidate_level", "candidate_flags"),
            ],
        );
        let target = spread_height(&terrain, terrain.native_cell_identity((0, 0)));
        assert_eq!(
            i64::from(target),
            row["target_height"].as_i64().unwrap(),
            "{input}"
        );
        // VERA keeps a reservation (`+0x140 & 0x8000`) in the distributor's
        // reserved set, which it tests before the band, as native does.
        if input["candidate_flags"].as_u64().unwrap() & 0x8000 != 0 {
            assert_eq!(row["outcome"], "reserved", "{input}");
            continue;
        }
        let candidate = spread_height(&terrain, terrain.native_cell_identity((1, 0)));
        assert_eq!(
            within_spread_band(target, candidate),
            row["outcome"] == "code_test",
            "{input}"
        );
    }
}

/// A raw Cell token can project to coordinates no Cell token expresses: here
/// a negative remainder and a wrapped quotient, which the packed Map lookup
/// still resolves to the real cell (19, 17). The run keeps its records, and
/// the game goes on with them.
#[test]
fn a_run_on_coordinates_no_cell_token_expresses_keeps_its_records() {
    use crate::sim::command::CommandEnvelope;
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=PLANNER\n[PLANNER]\nStrength=100\nSpeed=8\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    let records: Vec<_> = [(15, 15), (16, 15)]
        .into_iter()
        .map(|(x, y)| {
            let entity_id = sim
                .spawn_object_with_overlay_registry(
                    "PLANNER",
                    "Americans",
                    x,
                    y,
                    0,
                    &rules,
                    &registry,
                )
                .unwrap();
            let mut record = encode_megamission_record(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                owner,
                &Command::Move {
                    entity_id,
                    target_rx: 19,
                    target_ry: 17,
                },
            )
            .unwrap();
            record.payload_mut()[12..16].copy_from_slice(&(-65_518_493_i32).to_le_bytes());
            CommandEnvelope::synchronized(record, 0)
        })
        .collect();
    let mut run: Vec<_> = records
        .iter()
        .cloned()
        .map(super::QueuedCommand::from_envelope)
        .collect();
    let before = run.clone();
    adjust_staged_megamission_destinations(
        sim.entry_reads(&rules),
        sim.map.zone_grid.as_ref(),
        &mut run,
        None,
    );
    assert_eq!(run, before);

    sim.apply_due_commands(&records, &rules, 0, &mut Default::default());
    let grid = sim.map.path_grid.clone();
    for _ in 0..32 {
        sim.advance_tick(&[], Some(&rules), grid.as_deref(), Some(&registry), 67);
    }
}

/// `0x0064D27A` takes a member's probe ray from vt+0x4C, its head while it
/// moves, against the anchor's source cell. The third member stands at
/// (15, 16) heading to (16, 16): its ray is diagonal, not straight down.
#[test]
fn a_moving_member_takes_its_probe_ray_from_its_head() {
    use crate::sim::command::CommandEnvelope;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::track_process::TrackFamily;
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=PLANNER\n[PLANNER]\nStrength=100\nSpeed=8\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    let actors: Vec<_> = [(15, 15), (16, 15), (15, 16)]
        .into_iter()
        .map(|(x, y)| {
            sim.spawn_object_with_overlay_registry(
                "PLANNER",
                "Americans",
                x,
                y,
                0,
                &rules,
                &registry,
            )
            .unwrap()
        })
        .collect();
    let mut commands: Vec<_> = actors
        .iter()
        .map(|actor| {
            CommandEnvelope::new(
                owner,
                1,
                Command::Move {
                    entity_id: *actor,
                    target_rx: 19,
                    target_ry: 17,
                },
            )
        })
        .collect();
    let loco = sim
        .substrate
        .entities
        .get_mut(actors[2])
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap();
    assert!(loco.ensure_installed_track_state());
    assert!(loco.store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(16, 16, 0))));
    adjust_staged_megamission_destinations(
        sim.entry_reads(&rules),
        sim.map.zone_grid.as_ref(),
        &mut commands,
        None,
    );
    let destination = |command: &CommandEnvelope| match command.payload {
        Command::Move {
            target_rx,
            target_ry,
            ..
        } => (target_rx, target_ry),
        _ => unreachable!(),
    };
    assert_eq!(destination(&commands[1]), (20, 17));
    // Straight down from its Location the first probe would be (19, 18).
    assert_eq!(destination(&commands[2]), (20, 18));
}

#[test]
fn planning_flags_use_the_production_group_destination_distributor() {
    use crate::sim::command::{CommandEnvelope, MegaMissionRecord};
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=PLANNER\n[PLANNER]\nStrength=100\nSpeed=8\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    let actors: Vec<_> = [(15, 15), (16, 15), (15, 16)]
        .into_iter()
        .map(|(x, y)| {
            sim.spawn_object_with_overlay_registry(
                "PLANNER",
                "Americans",
                x,
                y,
                0,
                &rules,
                &registry,
            )
            .unwrap()
        })
        .collect();
    let commands: Vec<_> = actors
        .iter()
        .map(|actor| {
            CommandEnvelope::new(
                owner,
                1,
                Command::Move {
                    entity_id: *actor,
                    target_rx: 19,
                    target_ry: 17,
                },
            )
        })
        .collect();
    let mut ordinary = commands.clone();
    adjust_staged_megamission_destinations(
        sim.entry_reads(&rules),
        sim.map.zone_grid.as_ref(),
        &mut ordinary,
        None,
    );
    assert!(
        ordinary
            .iter()
            .zip(&commands)
            .any(|(a, b)| a.payload != b.payload),
        "fixture must exercise actual destination redistribution"
    );
    // Getter6E6E20 stores quotient/remainder as WORDs. These two raw Cell
    // values therefore project to one destination, but64CB42..64CB5C keeps
    // them in separate runs. Neither single-member run may rewrite bytes.
    let mut distinct: Vec<_> = commands[..2]
        .iter()
        .map(|command| {
            let record = encode_megamission_record(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                owner,
                &command.payload,
            )
            .unwrap();
            super::QueuedCommand::from_envelope(CommandEnvelope::synchronized(record, 1))
        })
        .collect();
    let record = distinct[1].record_mut().unwrap();
    let destination = i32::from_le_bytes(record.payload()[12..16].try_into().unwrap());
    record.payload_mut()[12..16].copy_from_slice(&(destination + 65536 * 1000).to_le_bytes());
    let before = distinct.clone();
    adjust_staged_megamission_destinations(
        sim.entry_reads(&rules),
        sim.map.zone_grid.as_ref(),
        &mut distinct,
        None,
    );
    assert_eq!(
        distinct, before,
        "raw destination identity, not projected geometry, owns the run"
    );
    for flag in [1, 2] {
        let mut planned: Vec<_> = commands
            .iter()
            .map(|command| {
                let mut record = encode_planning_order_record(
                    &sim.substrate.entities,
                    &sim.session,
                    &sim.houses,
                    owner,
                    &command.payload,
                    None,
                )
                .unwrap();
                record.payload_mut()[22] = flag;
                CommandEnvelope::new(owner, 1, Command::PlanningRecord { record })
            })
            .collect();
        adjust_staged_megamission_destinations(
            sim.entry_reads(&rules),
            sim.map.zone_grid.as_ref(),
            &mut planned,
            None,
        );
        for (actual, expected) in planned.iter().zip(&ordinary) {
            let Command::PlanningRecord { record } = &actual.payload else {
                unreachable!()
            };
            assert_eq!(record.payload()[22], flag);
            let (decoded, _) = MegaMissionRecord::decode_planned(record).unwrap();
            let Command::Move {
                target_rx,
                target_ry,
                ..
            } = expected.payload
            else {
                unreachable!()
            };
            assert_eq!(
                decoded.order,
                crate::sim::command::MegaMissionOrder::Move {
                    target_x: target_rx as i16,
                    target_y: target_ry as i16
                }
            );
        }
    }

    // A group click must retain one shared planning node even though the
    // scheduled group distributor gives the actors different destinations.
    let records: Vec<_> = commands
        .iter()
        .map(|command| {
            CommandEnvelope::synchronized(
                encode_planning_order_record(
                    &sim.substrate.entities,
                    &sim.session,
                    &sim.houses,
                    owner,
                    &command.payload,
                    None,
                )
                .unwrap(),
                0,
            )
        })
        .collect();
    sim.apply_due_commands(
        &records,
        &rules,
        0,
        &mut crate::sim::world::FrameEffects::empty(),
    );
    let graph = planning_draw_graph(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &sim.planning,
        owner,
        None,
        None,
    );
    assert_eq!(graph.nodes.len(), 1, "one click is one shared waypoint");
    assert_eq!(graph.nodes[0].members, actors);
    assert_eq!(
        graph.nodes[0].coord,
        crate::sim::components::DriveCoord::cell(19, 17, 0)
    );
    for (x, y) in [(20, 15), (18, 14)] {
        let batch: Vec<_> = actors
            .iter()
            .map(|&actor| {
                CommandEnvelope::synchronized(
                    encode_planning_order_record(
                        &sim.substrate.entities,
                        &sim.session,
                        &sim.houses,
                        owner,
                        &Command::Move {
                            entity_id: actor,
                            target_rx: x,
                            target_ry: y,
                        },
                        None,
                    )
                    .unwrap(),
                    0,
                )
            })
            .collect();
        sim.apply_due_commands(&batch, &rules, 0, &mut Default::default());
    }
    let graph = planning_draw_graph(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &sim.planning,
        owner,
        None,
        None,
    );
    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.nodes[1].incoming.len(), 1);
    assert_eq!(graph.nodes[2].incoming.len(), 1);
    assert!(
        graph
            .actors
            .iter()
            .all(|actor| actor.connection.as_ref().unwrap().target == graph.nodes[0].coord)
    );

    // Default rate 5 makes frame 5 the plan events' send boundary.
    sim.session.set_binary_frame_for_test(4);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    let command = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &commit,
        0,
    )
    .unwrap();
    assert!(sim.apply_command("Americans", &command.payload, Some(&rules)));
    // This component fixture closes the post-DoList publication rung.
    publish_planning_commands(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        &mut sim.planning,
    );
    let due = take_frame_commands_for_test(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        sim.replaying_recorded_commands,
    );
    sim.session.set_binary_frame_for_test(5);
    sim.apply_due_commands(&due, &rules, 2, &mut Default::default());
    for actor in actors {
        let entity = sim.entities().get(actor).unwrap();
        assert_eq!(
            entity.navigation.nav_com_aux(),
            Some(crate::sim::components::NavTargetRef::cell(19, 17))
        );
        assert!(entity.navigation.nav_com().is_some());
    }
}

#[test]
fn colossal_formation_crosses_the_decimal_boundary_and_keeps_the_planning_click() {
    use crate::sim::command::{MegaMissionOrder, MegaMissionRecord, MegaMissionTarget};

    let (sim, _, entity_id) = Simulation::walk_cell_input_test_scene(false);
    let owner = sim.interner.get("Local").unwrap();
    let clicked = (1000, 510);
    let move_to = |target_rx| Command::Move {
        entity_id,
        target_rx,
        target_ry: clicked.1,
    };
    let mut record = sim
        .encode_planning_order_record(owner, &move_to(1000), Some(clicked))
        .unwrap();
    for x in [1000, 999, 1001] {
        super::write_formation_destination(&mut record, (x, 510));
        let (planned, flag) = MegaMissionRecord::decode_planned(&record).unwrap();
        assert_eq!(flag, 1);
        assert_eq!(
            planned.auxiliary,
            MegaMissionTarget::Cell { x: 1000, y: 510 }
        );
        assert_eq!(
            planned.order,
            MegaMissionOrder::Move {
                target_x: x,
                target_y: 510
            }
        );
        let key = super::record_key(&record).unwrap();
        assert_eq!(key, formation_key(&move_to(x as u16)).unwrap());
    }
    for command in [
        move_to(1000),
        Command::AttackMove {
            entity_id,
            target: None,
            destination: Some(TargetKind::Cell(1000, 510)),
        },
        Command::ForceAttackCell {
            attacker_id: entity_id,
            target_rx: 1000,
            target_ry: 510,
        },
        Command::Guard {
            entity_id,
            target: Some(TargetKind::Cell(1000, 510)),
        },
    ] {
        let record = sim.encode_megamission_record(owner, &command).unwrap();
        let decoded = decode_native_command_record(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &record,
            1,
        )
        .unwrap();
        assert_eq!(decoded.payload, command);
    }
}

/// Two units west of the clicked cell (19, 17). The far one stands last, so
/// it is the anchor and the near one is spread to (20, 17).
fn near_and_far(
    kind: &str,
) -> (
    Simulation,
    crate::rules::ruleset::RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    crate::sim::intern::InternedId,
    [u64; 2],
) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=PLANNER\n[PLANNER]\nStrength=100\nSpeed=8\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    let ids = [(16, 17), (13, 17)].map(|(x, y)| {
        sim.spawn_object_with_overlay_registry(kind, "Americans", x, y, 0, &rules, &registry)
            .unwrap()
    });
    (sim, rules, registry, owner, ids)
}

/// `orders` as one staged run of synchronized records, and each record's
/// destination after the spread.
fn spread_records(
    sim: &Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: crate::sim::intern::InternedId,
    orders: &[Command],
) -> Vec<(i16, i16)> {
    use crate::sim::command::CommandEnvelope;
    let mut run: Vec<_> = orders
        .iter()
        .map(|order| {
            let record = sim.encode_megamission_record(owner, order).unwrap();
            super::QueuedCommand::from_envelope(CommandEnvelope::synchronized(record, 1))
        })
        .collect();
    adjust_staged_megamission_destinations(
        sim.entry_reads(rules),
        sim.map.zone_grid.as_ref(),
        &mut run,
        None,
    );
    run.iter()
        .map(|command| formation_key(command).unwrap().cell)
        .collect()
}

/// `0x0064D6E0..0x0064D73D` and `0x0064D816..0x0064D873` stop at the first
/// record of the run that names the actor, whatever its mission.
#[test]
fn only_an_actors_first_order_in_a_run_takes_the_spread_cell() {
    use crate::sim::mission::MissionType;
    let (sim, rules, _, owner, [near, far]) = near_and_far("PLANNER");
    let clicked = (19, 17);
    let orders: [fn(u64) -> Command; 3] = [
        |entity_id| Command::Move {
            entity_id,
            target_rx: 19,
            target_ry: 17,
        },
        |entity_id| Command::AttackMove {
            entity_id,
            target: None,
            destination: Some(TargetKind::Cell(19, 17)),
        },
        |entity_id| Command::MegaMission {
            entity_id,
            mission: MissionType::Harvest,
            target: None,
            destination: Some(TargetKind::Cell(19, 17)),
        },
    ];
    for order in orders {
        let spread = |ids: &[u64]| {
            let run: Vec<_> = ids.iter().map(|&id| order(id)).collect();
            spread_records(&sim, &rules, owner, &run)
        };
        assert_eq!(spread(&[near, far]), [(20, 17), clicked]);
        assert_eq!(
            spread(&[near, far, near, far]),
            [(20, 17), clicked, clicked, clicked],
            "{:?}",
            order(near)
        );
        // One unit clicked twice is its own anchor.
        assert_eq!(spread(&[near, near]), [clicked, clicked]);
    }
}

/// `0x0064CE59..0x0064CEDF` takes every order's soldier, vehicle or aircraft
/// that still exists, whoever owns it, alive or not, on the map or not. VERA
/// leaves out a slave and another player's unit, but not in a recording.
#[test]
fn a_recorded_group_move_places_every_unit_it_names() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::command::CommandEnvelope;
    use crate::sim::command_queue::CommandDispatchHouse;
    use crate::sim::components::DriveCoord;
    use crate::sim::scenario_session::ScenarioGameMode;
    use vera20k_sim_world::sim::movement::state::LowBridgeTubeMovementState;
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Third {
        Own,
        Carried,
        Killed,
        Transferred,
        Slave,
        InTube,
    }
    use Third::*;
    let tube = LowBridgeTubeMovementState::for_test(
        crate::map::tube_facts::TubeId(0),
        1,
        DriveCoord::cell(22, 17, 0),
    );
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        for third in [Own, Carried, Killed, Transferred, Slave, InTube] {
            let (mut sim, mut rules, registry, owner, [near, far]) = near_and_far("PLANNER");
            rules.set_recording_for_test(client.map(RecordingRules::new));
            sim.session.set_game_mode(ScenarioGameMode::Lan);
            let rival = sim.interner.intern("Russians");
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    rival, 0, None, true, 0, 10,
                ));
            let house = if third == Transferred {
                "Russians"
            } else {
                "Americans"
            };
            let east = sim
                .spawn_object_with_overlay_registry("PLANNER", house, 22, 17, 0, &rules, &registry)
                .unwrap();
            let entities = &mut sim.substrate.entities;
            match third {
                Own | Transferred => {}
                Carried | Killed => {
                    let status = entities.status_mut_for_test(east).unwrap();
                    status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
                    if third == Killed {
                        entities.health_mut_for_test(east).unwrap().set_for_test(0);
                    }
                }
                Slave => {
                    let entity = entities.get_mut(east).unwrap();
                    entity.seldom.slave.enslave_to(Some(near));
                }
                InTube => entities.set_low_bridge_tube_state(east, Some(tube)),
            }
            let spread = |ids: &[u64]| {
                let mut run: Vec<_> = ids
                    .iter()
                    .map(|&entity_id| {
                        let order = Command::Move {
                            entity_id,
                            target_rx: 19,
                            target_ry: 17,
                        };
                        let record = sim.encode_megamission_record(owner, &order).unwrap();
                        super::QueuedCommand::from_envelope(CommandEnvelope::synchronized(
                            record, 1,
                        ))
                    })
                    .collect();
                adjust_staged_megamission_destinations(
                    sim.entry_reads(&rules),
                    sim.map.zone_grid.as_ref(),
                    &mut run,
                    Some(CommandDispatchHouse::new(owner, 0, true)),
                );
                run.iter()
                    .map(|command| formation_key(command).unwrap().cell)
                    .collect::<Vec<_>>()
            };
            let placed = match third {
                Own | Carried | Killed => true,
                Transferred | Slave => client.is_some(),
                InTube => false,
            };
            let (three, two) = if placed {
                // The one nearest the centre of the three keeps the click.
                ([(19, 17), (18, 17), (20, 17)], [(18, 17), (19, 17)])
            } else {
                ([(20, 17), (19, 17), (19, 17)], [(19, 17), (19, 17)])
            };
            let case = format!("{client:?} {third:?}");
            assert_eq!(spread(&[near, far, east]), three, "{case}");
            assert_eq!(spread(&[near, east]), two, "{case}");
        }
    }
}

/// The same through a frame: a tank is mind-controlled between the click and
/// the frame the orders run in. It does not obey, but in a recording the two
/// others drive to where they do in the original.
#[test]
fn a_tank_lost_before_a_recorded_group_move_still_shifts_the_others() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::command::CommandEnvelope;
    use crate::sim::scenario_session::ScenarioGameMode;
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        let (mut sim, mut rules, registry, owner, [near, far]) = near_and_far("PLANNER");
        rules.set_recording_for_test(client.map(RecordingRules::new));
        sim.session.set_game_mode(ScenarioGameMode::Lan);
        sim.install_network_timing(10);
        sim.session.game_options_mut_for_test().short_game = false;
        let rival = sim.interner.intern("Russians");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                rival, 0, None, true, 0, 10,
            ));
        let lost = sim
            .spawn_object_with_overlay_registry("PLANNER", "Russians", 22, 17, 0, &rules, &registry)
            .unwrap();
        let orders = [near, far, lost].map(|entity_id| {
            let order = Command::Move {
                entity_id,
                target_rx: 19,
                target_ry: 17,
            };
            let record = sim.encode_megamission_record(owner, &order).unwrap();
            CommandEnvelope::synchronized(record, 0)
        });
        let grid = sim.map.path_grid.clone();
        let mut due = &orders[..];
        for _ in 0..400 {
            sim.advance_tick(due, Some(&rules), grid.as_deref(), Some(&registry), 67);
            due = &[];
        }
        let cells = [near, far, lost].map(|id| {
            let position = &sim.entities().get(id).unwrap().position;
            (position.rx(), position.ry())
        });
        let expected = if client.is_some() {
            [(19, 17), (18, 17), (22, 17)]
        } else {
            [(20, 17), (19, 17), (22, 17)]
        };
        assert_eq!(cells, expected, "{client:?}");
    }
}

/// `[JumpjetControls] LandNearby=` gives every jumpjet order its own cell.
#[test]
fn land_nearby_still_separates_repeated_jumpjet_orders() {
    let (sim, mut rules, _, owner, [near, far]) = near_and_far("JUMPJET");
    let run: Vec<_> = [near, far, near, far]
        .into_iter()
        .map(|entity_id| Command::Move {
            entity_id,
            target_rx: 19,
            target_ry: 17,
        })
        .collect();
    let clicked = (19, 17);
    assert_eq!(
        spread_records(&sim, &rules, owner, &run),
        [(20, 17), clicked, clicked, clicked]
    );
    rules.general.jumpjet_land_nearby = 3;
    let cells = spread_records(&sim, &rules, owner, &run);
    let distinct: std::collections::BTreeSet<_> = cells.iter().collect();
    assert_eq!(distinct.len(), 4, "{cells:?}");
}

/// Two quick clicks on one cell that run on the same frame. The nearer tank
/// gets there first and stops on the clicked cell, not on the cell beside it
/// that one click gives it.
#[test]
fn two_clicks_on_one_frame_send_the_nearer_tank_to_the_clicked_cell() {
    use crate::sim::command::CommandEnvelope;
    let stop = |clicks: usize| {
        let (mut sim, rules, registry, owner, ids) = near_and_far("PLANNER");
        let commands: Vec<_> = std::iter::repeat_n(ids, clicks)
            .flatten()
            .map(|entity_id| {
                CommandEnvelope::new(
                    owner,
                    0,
                    Command::Move {
                        entity_id,
                        target_rx: 19,
                        target_ry: 17,
                    },
                )
            })
            .collect();
        let grid = sim.map.path_grid.clone();
        let mut due = &commands[..];
        for _ in 0..400 {
            sim.advance_tick(due, Some(&rules), grid.as_deref(), Some(&registry), 67);
            due = &[];
        }
        let near = sim.entities().get(ids[0]).unwrap();
        assert_eq!(near.navigation.nav_com(), None, "the tank has stopped");
        (near.position.rx(), near.position.ry())
    };
    assert_eq!(stop(1), (20, 17));
    assert_eq!(stop(2), (19, 17));
}
