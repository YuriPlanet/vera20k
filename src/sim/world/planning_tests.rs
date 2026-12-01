//! Production planning-state regression checks against the bounded native corpus.

use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandRecord};
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;
use crate::sim::world::command_schedule::admit_native_command_record;
use crate::sim::world::command_schedule::pending_command_snapshot;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::command_schedule::take_frame_commands_for_test;
use crate::sim::world::network_commands::network_command_queues;
use crate::sim::world::planning::encode_plan_commit_record;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::planning::encode_plan_connect_record;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::planning::encode_plan_node_delete_record;
use crate::sim::world::planning::encode_planning_order_record;
use crate::sim::world::planning::planning_detach_actor;
use crate::sim::world::planning::planning_draw_graph;
use crate::sim::world::planning::planning_has_remaining_nodes;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::planning::planning_node_at_cell;
use crate::sim::world::planning::planning_paths;
use crate::sim::world::planning::publish_planning_commands;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::sim_state_access::install_control_grants;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::world_commands::decode_native_command_record;
use crate::util::save_codec;

/// `0x00639A50`: an append from one member of a shared tail puts every member
/// on the new node with itself as source, and that member's own same-frame
/// event then finds the node and adds nothing (`0x00638208`).
#[test]
fn appending_from_a_shared_tail_moves_the_whole_group() {
    let (mut sim, rules, owner) = fixture();
    append(&mut sim, &rules, owner, 1, (12, 15));
    append(&mut sim, &rules, owner, 2, (12, 15));
    append(&mut sim, &rules, owner, 1, (16, 15));
    assert_eq!(sim.planning.paths[&2].nodes, sim.planning.paths[&1].nodes);
    let tail = *sim.planning.paths[&2].nodes.last().unwrap();
    let source = sim.planning.nodes[&tail].order(2).unwrap().payload()[0..4].to_vec();
    assert_eq!(source, 2i32.to_le_bytes());
    sim.sound_events.clear_for_test();
    append(&mut sim, &rules, owner, 2, (16, 15));
    assert_eq!(sim.planning.paths[&2].nodes.len(), 2);
    assert_eq!(sim.planning.nodes.len(), 2);
    // 0x00638210 jumps past the command sound for a joining member.
    assert!(sim.sound_events.as_slice().is_empty());
}

fn fixture() -> (Simulation, RuleSet, InternedId) {
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\nSpeed=4\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n",
    )).unwrap();
    let mut sim = Simulation::new();
    let grid = crate::sim::pathfinding::PathGrid::new(40, 40);
    install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    for actor in 1..=3 {
        assert_eq!(sim.substrate.allocate_stable_id(), actor);
        crate::sim::world::lifecycle_tests::insert_entity(
            &mut sim,
            actor,
            crate::map::entities::EntityCategory::Unit,
        );
        let entity = sim.substrate.entities.get_mut(actor).unwrap();
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.seldom.in_logic_vector.set_for_test(true);
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::from_object_type(
                rules.object("TEST").unwrap(),
                0,
            ),
        );
    }
    sim.substrate.logic.set_order_for_test(vec![1, 2, 3]);
    (sim, rules, owner)
}

fn apply(sim: &mut Simulation, rules: &RuleSet, record: CommandRecord) {
    let envelope = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        sim.session.tick(),
    )
    .unwrap();
    assert!(sim.apply_command("Americans", &envelope.payload, Some(rules)));
    // This component fixture closes the post-DoList publication rung.
    publish_planning_commands(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        &mut sim.planning,
    );
}

fn append(sim: &mut Simulation, rules: &RuleSet, owner: InternedId, actor: u64, cell: (u16, u16)) {
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Move {
            entity_id: actor,
            target_rx: cell.0,
            target_ry: cell.1,
        },
        None,
    )
    .unwrap();
    apply(sim, rules, record);
}

fn shared_plan_world() -> (Simulation, RuleSet, InternedId) {
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;
    use std::num::NonZeroU8;

    let (mut sim, rules, primary) = fixture();
    let beta = sim.intern("Beta");
    let gamma = sim.intern("Gamma");
    sim.houses
        .register(HouseState::new(beta, 1, None, false, 0, 10));
    sim.houses
        .register(HouseState::new(gamma, 2, None, false, 0, 10));
    sim.change_owner(1, beta);
    sim.change_owner(2, beta);
    sim.change_owner(3, gamma);
    sim.session.set_game_mode(ScenarioGameMode::Lan);
    sim.session.install_network_timing(10);
    sim.session
        .install_shared_house_sources(vec![0, 0], Some(0));
    network_command_queues(
        &sim.substrate.entities,
        &mut sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    )
    .install_timing(0, NonZeroU8::new(5).unwrap(), [0, 1]);
    install_control_grants(
        &mut sim.session,
        &sim.houses,
        vec![
            ControlGrant {
                source: 0,
                house: 1,
                level: ControlGrantLevel::FullControl,
            },
            ControlGrant {
                source: 1,
                house: 1,
                level: ControlGrantLevel::UnitsOnly,
            },
            ControlGrant {
                source: 0,
                house: 2,
                level: ControlGrantLevel::UnitsOnly,
            },
        ],
    )
    .unwrap();
    (sim, rules, primary)
}

fn execute_shared_plan(
    sim: &mut Simulation,
    rules: &RuleSet,
    sender: i8,
    mut record: CommandRecord,
) {
    record.set_issue_header(record.opcode(), i32::from(sender), record.frame_stamp());
    assert!(admit_native_command_record(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        record
    ));
    sim.apply_due_commands(
        &[],
        rules,
        sim.session.tick(),
        &mut crate::sim::world::FrameEffects::default(),
    );
}

fn append_shared(
    sim: &mut Simulation,
    rules: &RuleSet,
    primary: InternedId,
    sender: i8,
    actor: u64,
    cell: (u16, u16),
) {
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        primary,
        &Command::Move {
            entity_id: actor,
            target_rx: cell.0,
            target_ry: cell.1,
        },
        None,
    )
    .unwrap();
    execute_shared_plan(sim, rules, sender, record);
}

#[test]
fn custom_snapshot_resumes_a_shared_plan_through_source_scoped_commands() {
    use crate::sim::mission::{MissionId, MissionType};
    use crate::sim::snapshot::GameSnapshot;

    let (mut sim, rules, primary) = shared_plan_world();
    for actor in [1, 2] {
        sim.substrate
            .entities
            .get_mut(actor)
            .unwrap()
            .mission
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    }
    append_shared(&mut sim, &rules, primary, 0, 1, (12, 15));
    append_shared(&mut sim, &rules, primary, 1, 2, (12, 15));

    let bytes = GameSnapshot::save_validated(&sim, 17, 19, "shared plan", 0);
    let snapshot = GameSnapshot::load_validated(&bytes, 17, 19, sim.session.map_name()).unwrap();
    let mut restored = snapshot.restore_references_for_test().unwrap();
    assert_eq!(restored.state_hash(), sim.state_hash());

    let commit = encode_plan_commit_record(&sim.session, &sim.houses, primary).unwrap();
    execute_shared_plan(&mut restored, &rules, 1, commit.clone());
    execute_shared_plan(&mut sim, &rules, 1, commit);
    assert!(restored.planning.paths[&1].executing && restored.planning.paths[&2].executing);
    assert_eq!(restored.state_hash(), sim.state_hash());
}

#[test]
fn planning_internal_checkpoint_restores_shared_nodes_loops_current_records_and_hash() {
    use crate::sim::snapshot::GameSnapshot;
    let (mut sim, rules, owner) = fixture();
    // Snapshot loading intentionally reseeds the unsaved Scenario RNG to zero.
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let empty_hash = sim.state_hash();
    for actor in [1, 2] {
        append(&mut sim, &rules, owner, actor, (12, 15));
    }
    append(&mut sim, &rules, owner, 1, (16, 15));
    let connect = encode_plan_connect_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        1,
        (12, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, connect);
    let mut record = sim.planning.nodes[&0].order(1).unwrap().clone();
    record.payload_mut()[22] = 2;
    let path = sim.planning.paths.get_mut(&1).unwrap();
    path.current = Some(record);
    path.executing = true;
    let hash = sim.state_hash();
    assert_ne!(hash, empty_hash);
    let bytes = GameSnapshot::save(&sim, 0, 0, "planning", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    assert_eq!(restored.state_hash(), hash);
    assert_eq!(
        save_codec::serialize(&restored.planning).unwrap(),
        save_codec::serialize(&sim.planning).unwrap()
    );
    assert_eq!(restored.planning.paths[&1].loop_start, Some(0));
    assert!(restored.planning.paths[&1].executing);
    restored.planning.paths.get_mut(&1).unwrap().pending += 1;
    assert_ne!(restored.state_hash(), hash);
}

#[test]
fn ownership_transfer_detaches_path_preserves_generated_event_and_restores_snapshot() {
    use crate::sim::mission::{MissionId, MissionType};
    use crate::sim::snapshot::GameSnapshot;
    let (mut sim, rules, owner) = fixture();
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    for cell in [(12, 15), (16, 15), (20, 15)] {
        append(&mut sim, &rules, owner, 1, cell);
    }
    append(&mut sim, &rules, owner, 2, (20, 15));
    for (actor, mission) in [(1, MissionType::Guard), (2, MissionType::Move)] {
        sim.substrate
            .entities
            .get_mut(actor)
            .unwrap()
            .mission
            .set_current_for_test(MissionId::from_known(mission), 0);
    }
    sim.session.set_binary_frame_for_test(4);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    let envelope = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &commit,
        sim.session.tick(),
    )
    .unwrap();
    assert!(sim.apply_command("Americans", &envelope.payload, Some(&rules)));
    let pending = sim.planning.pending_publication.clone();
    assert_eq!(pending.len(), 1);
    assert!(
        pending_command_snapshot(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.pending_commands,
            &sim.local_commands
        )
        .is_empty()
    );
    let new_owner = sim.interner.intern("Russians");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            new_owner, 1, None, false, 0, 10,
        ));
    // Techno701585 ->638840 clears the path, not PlanMgr's independent copy.
    sim.change_owner(1, new_owner);
    assert_eq!(sim.substrate.entities.get(1).unwrap().owner(), new_owner);
    assert!(sim.planning.paths[&1].nodes.is_empty());
    assert!(sim.planning.paths[&1].executing);
    assert_eq!(sim.planning.nodes.len(), 1);
    assert!(
        sim.planning
            .nodes
            .values()
            .all(|node| !node.orders.contains_key(&1))
    );
    assert_eq!(
        planning_paths(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner
        )[0]
        .cells,
        vec![(20, 15)]
    );
    assert_eq!(sim.planning.pending_publication, pending);
    let hash = sim.state_hash();
    let bytes = GameSnapshot::save(&sim, 0, 0, "planning", 0);
    let mut restored = save_codec::deserialize::<GameSnapshot>(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.state_hash(), hash);
    assert!(restored.planning.paths[&1].nodes.is_empty());
    assert!(restored.planning.paths[&1].executing);
    assert_eq!(
        planning_paths(
            &restored.substrate.entities,
            &restored.substrate.voxel_anims,
            &restored.terrain_objects,
            restored.map.resolved_terrain.as_ref(),
            &restored.planning,
            owner
        )[0]
        .cells,
        vec![(20, 15)]
    );
    assert_eq!(restored.planning.pending_publication, pending);
    publish_planning_commands(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        &mut sim.planning,
    );
    publish_planning_commands(
        &restored.session,
        &mut restored.pending_commands,
        &restored.local_commands,
        &restored.dispatch_reserved_slots,
        &mut restored.frame_command_admissions,
        &mut restored.planning,
    );
    let generated = pending_command_snapshot(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.pending_commands,
        &sim.local_commands,
    );
    assert_eq!(generated.len(), 1);
    assert_eq!(
        pending_command_snapshot(
            &restored.substrate.entities,
            &restored.session,
            &restored.houses,
            &restored.pending_commands,
            &restored.local_commands
        ),
        generated
    );
    assert!(sim.planning.pending_publication.is_empty());
    assert_eq!(restored.state_hash(), sim.state_hash());
    let session = &mut *sim.session;
    session.set_tick_for_test(session.tick() + 1);
    session.set_binary_frame_for_test(session.binary_frame().wrapping_add(1));
    let due = take_frame_commands_for_test(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    );
    assert_eq!(due, generated);
    sim.apply_due_commands(
        &due,
        &rules,
        sim.session.tick() + 1,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate.entities.get(1).unwrap().navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::cell(12, 15)),
        "a published flag2 event still executes after capture"
    );
    assert_eq!(sim.substrate.entities.get(1).unwrap().owner(), new_owner);
    assert!(!planning_has_remaining_nodes(&sim.planning, 1));
    assert!(!sim.planning.paths[&1].executing);
}

#[test]
fn planning_restore_rejects_broken_graph_record_actor_and_house_references() {
    use crate::sim::snapshot::GameSnapshot;
    let (mut sim, rules, owner) = fixture();
    append(&mut sim, &rules, owner, 1, (12, 15));
    for corrupt in 0..8 {
        let mut planning = sim.planning.clone();
        match corrupt {
            0 => planning.next_node = 0,
            1 => planning.nodes.get_mut(&0).unwrap().id = 9,
            2 => planning.paths.get_mut(&1).unwrap().nodes[0] = 9,
            3 => planning.paths.get_mut(&1).unwrap().pending = 2,
            4 => planning.paths.get_mut(&1).unwrap().loop_start = Some(1),
            5 => planning.nodes.get_mut(&0).unwrap().member_order.clear(),
            6 => planning.paths.get_mut(&1).unwrap().nodes.clear(),
            7 => {
                let record = planning
                    .nodes
                    .get_mut(&0)
                    .unwrap()
                    .orders
                    .get_mut(&1)
                    .unwrap()
                    .front_mut()
                    .unwrap();
                record.record.payload_mut()[0..4].copy_from_slice(&2_i32.to_le_bytes());
            }
            _ => unreachable!(),
        }
        let bytes = save_codec::serialize(&planning).unwrap();
        assert!(
            save_codec::deserialize::<super::PlanningState>(&bytes).is_err(),
            "corrupt planning case {corrupt}"
        );
    }
    for missing_actor in [true, false] {
        let (mut sim, rules, owner) = fixture();
        append(&mut sim, &rules, owner, 1, (12, 15));
        if missing_actor {
            sim.substrate.entities.remove(1);
        } else {
            sim.houses.remove_for_test(&owner);
        }
        let bytes = GameSnapshot::save(&sim, 0, 0, "planning", 0);
        let mut restored = save_codec::deserialize::<GameSnapshot>(&bytes).unwrap().sim;
        assert!(matches!(
            restored.restore_after_snapshot_load(),
            Err(crate::sim::snapshot::SnapshotRestoreError::InvalidPlanningReferences { .. })
        ));
    }
}

#[test]
fn planning_restore_retains_stale_encounter_entries_after_member_detach() {
    let (mut sim, rules, owner) = fixture();
    for actor in [1, 2] {
        append(&mut sim, &rules, owner, actor, (12, 15));
    }
    planning_detach_actor(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.planning,
        1,
    );
    assert_eq!(sim.planning.nodes[&0].member_order, vec![1, 2]);
    let bytes = save_codec::serialize(&sim.planning).unwrap();
    *sim.planning = save_codec::deserialize(&bytes).unwrap();
    let connect = encode_plan_connect_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        3,
        (12, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, connect);
    assert_eq!(sim.planning.paths[&3].nodes, sim.planning.paths[&2].nodes);
}

#[test]
fn object_nodes_follow_live_xyz_share_and_retain_target_through_connect_delete() {
    let (mut sim, rules, owner) = fixture();
    sim.substrate
        .entities
        .get_mut(3)
        .unwrap()
        .position
        .set_rx_for_test(20);
    sim.substrate
        .entities
        .get_mut(3)
        .unwrap()
        .position
        .set_ry_for_test(18);
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Attack {
            attacker_id: 1,
            target_id: 3,
        },
        None,
    )
    .unwrap();
    apply(&mut sim, &rules, record);
    assert_eq!(
        planning_paths(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner
        )[0]
        .cells,
        vec![(20, 18)]
    );
    sim.substrate
        .entities
        .get_mut(3)
        .unwrap()
        .position
        .set_rx_for_test(21);
    assert!(!planning_node_at_cell(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (20, 18)
    ));
    assert!(planning_node_at_cell(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (21, 18)
    ));
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Attack {
            attacker_id: 2,
            target_id: 3,
        },
        None,
    )
    .unwrap();
    apply(&mut sim, &rules, record);
    assert_eq!(
        sim.planning.nodes.len(),
        1,
        "live XYZ and frame share the moved object node"
    );
    let connect = encode_plan_connect_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        3,
        (21, 18),
    )
    .unwrap();
    assert_eq!(
        super::read_target(&connect, 5),
        Some(crate::sim::command::MegaMissionTarget::Object { id: 3 })
    );
    apply(&mut sim, &rules, connect);
    assert_eq!(sim.planning.paths[&3].nodes, sim.planning.paths[&1].nodes);
    let delete = encode_plan_node_delete_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (21, 18),
    )
    .unwrap();
    sim.substrate
        .entities
        .get_mut(3)
        .unwrap()
        .position
        .set_rx_for_test(22);
    apply(&mut sim, &rules, delete);
    assert!(sim.planning.nodes.is_empty());
    assert!(
        sim.planning
            .paths
            .values()
            .all(|path| path.nodes.is_empty())
    );
}

#[test]
fn overlapping_connect_delete_removes_each_occurrence_and_restores_graph() {
    let (mut sim, rules, owner) = fixture();
    append(&mut sim, &rules, owner, 1, (12, 15));
    append(&mut sim, &rules, owner, 1, (20, 15));
    append(&mut sim, &rules, owner, 2, (16, 15));
    append(&mut sim, &rules, owner, 2, (20, 15));
    let connect = encode_plan_connect_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        1,
        (16, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, connect);
    assert_eq!(sim.planning.paths[&1].nodes, vec![0, 1, 2, 1]);
    let delete = encode_plan_node_delete_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (20, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, delete);
    assert_eq!(sim.planning.paths[&1].nodes, vec![0, 2]);
    let bytes = save_codec::serialize(&sim.planning).unwrap();
    *sim.planning = save_codec::deserialize(&bytes).unwrap();
}

#[test]
fn draw_graph_current_destination_uses_attack_target_and_mega_resume_latch() {
    use crate::sim::{
        combat::TargetKind,
        components::NavTargetRef,
        mission::{MissionId, MissionType, mega_mission::MegaMission},
    };
    let (mut sim, rules, owner) = fixture();
    append(&mut sim, &rules, owner, 1, (20, 15));
    {
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(16, 15)));
        entity
            .navigation
            .set_nav_com_aux_for_test(Some(NavTargetRef::cell(12, 15)));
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
    let actor = &graph.actors[0];
    assert_eq!(
        actor.current_leg.as_ref().unwrap().target,
        crate::sim::components::DriveCoord::cell(12, 15, 0)
    );
    assert_eq!(
        actor.connection.as_ref().unwrap().source,
        actor.current_leg.as_ref().unwrap().target
    );
    {
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity
            .mission
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        entity
            .attack_target
            .set_for_test(Some(TargetKind::Entity(2)));
        entity.seldom.mega_mission =
            MegaMission::for_test(true, Some(TargetKind::Cell(16, 15)), None, true);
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
    let actor = &graph.actors[0];
    assert_eq!(
        actor.current_leg.as_ref().unwrap().target,
        crate::sim::movement::ground_pose::object_get_coords(
            sim.substrate.entities.get(2).unwrap(),
            None
        )
    );
    assert!(actor.connection.is_none());
    assert_eq!(
        actor.mega_leg.as_ref().unwrap().source,
        actor.current_leg.as_ref().unwrap().target
    );
    assert_eq!(
        actor.mega_leg.as_ref().unwrap().target,
        crate::sim::components::DriveCoord::cell(16, 15, 0)
    );
    assert_eq!(actor.mega_badge, Some(super::PlanningBadgeKind::AttackMove));
    // A MegaTarget off the map is read without leaving the lookup's stamp in
    // the simulation.
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            40,
            40,
            (0..40)
                .flat_map(|y| {
                    (0..40).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y))
                })
                .collect(),
        ),
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .mega_mission = MegaMission::for_test(true, Some(TargetKind::Cell(5, 600)), None, true);
    let dummy = effective_shared_cell_dummy(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
    )
    .snapshot();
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
    assert!(graph.actors[0].mega_leg.is_some());
    assert_eq!(
        effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy
        )
        .snapshot(),
        dummy
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .mission
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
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
    assert!(graph.actors[0].current_leg.is_none());
    assert!(graph.actors[0].connection.is_some());
}
