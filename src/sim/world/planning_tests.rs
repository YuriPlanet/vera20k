//! Production planning-state regression checks against the bounded native corpus.

use super::PlanningPath;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandRecord};
use crate::sim::intern::InternedId;
use crate::sim::mission::mega_mission::mega_mission;
use crate::sim::world::command_schedule::admit_native_command_record;
use crate::sim::world::command_schedule::available_local_command_slots;
use crate::sim::world::command_schedule::issue_local_commands;
use crate::sim::world::command_schedule::pending_command_snapshot;
use crate::sim::world::command_schedule::take_due_commands;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::command_schedule::take_frame_commands_for_test;
use crate::sim::world::command_schedule::transfer_local_commands;
use crate::sim::world::network_commands::network_command_queues;
use crate::sim::world::planning::apply_planning_record;
use crate::sim::world::planning::encode_plan_commit_record;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::planning::encode_plan_connect_record;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::planning::encode_plan_node_delete_record;
use crate::sim::world::planning::encode_plan_node_delete_record_for_node;
use crate::sim::world::planning::encode_planning_order_record;
use crate::sim::world::planning::planning_acknowledge;
use crate::sim::world::planning::planning_acknowledge_generated;
use crate::sim::world::planning::planning_connect_actors;
use crate::sim::world::planning::planning_connect_record_to_node;
use crate::sim::world::planning::planning_detach_actor;
use crate::sim::world::planning::planning_draw_graph;
use crate::sim::world::planning::planning_enter_idle;
use crate::sim::world::planning::planning_has_remaining_nodes;
use crate::sim::world::planning::planning_hover_node;
use crate::sim::world::planning::planning_invalid_node_reason;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::planning::planning_node_at_cell;
use crate::sim::world::planning::planning_node_coords;
use crate::sim::world::planning::planning_node_exists;
use crate::sim::world::planning::planning_paths;
use crate::sim::world::planning::planning_press_refusal;
use crate::sim::world::planning::planning_release_refused;
use crate::sim::world::planning::planning_select_partners;
use crate::sim::world::planning::planning_selection_check;
use crate::sim::world::planning::planning_selection_refusal;
use crate::sim::world::planning::planning_start_actor;
use crate::sim::world::planning::prune_invalid_planning_nodes;
use crate::sim::world::planning::publish_planning_commands;
use crate::sim::world::planning::validate_planning_references;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::sim_state_access::install_control_grants;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::world_commands::decode_native_command_record;
use crate::sim::world::world_commands::encode_object_action_record;
use crate::sim::world::world_commands::encode_repair_record;
use crate::sim::world::{PlanningSelectionCheck, Simulation};
use crate::util::save_codec;
use serde_json::Value;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/planning_mode.json")
}

fn path(pending: i32, loop_start: Option<usize>) -> PlanningPath {
    PlanningPath {
        nodes: vec![0, 1, 2],
        pending,
        loop_start,
        loop_changed: loop_start.is_some(),
        executing: false,
        current: None,
    }
}

#[test]
fn native_commit_rows_reset_pending_and_loop_edit() {
    for row in corpus()["commits"].as_array().unwrap() {
        let mut actual = path(
            row["pending"].as_i64().unwrap() as i32,
            (row["loop_start"].as_i64().unwrap() >= 0)
                .then(|| row["loop_start"].as_u64().unwrap() as usize),
        );
        actual.loop_changed = row["loop_changed"].as_bool().unwrap();
        actual.commit();
        assert_eq!(
            actual.pending,
            row["after_pending"].as_i64().unwrap() as i32
        );
        assert_eq!(
            actual.loop_changed,
            row["after_loop_changed"].as_i64().unwrap() != 0
        );
    }
}

#[test]
fn native_lookup_rows_match_remaining_and_loop_indexing() {
    for row in corpus()["lookups"].as_array().unwrap() {
        let actual = path(
            -1,
            (row["loop_start"].as_i64().unwrap() >= 0)
                .then(|| row["loop_start"].as_u64().unwrap() as usize),
        );
        assert_eq!(
            actual.node_at(row["index"].as_i64().unwrap() as i32),
            row["node"].as_i64().map(|value| value as u64),
            "lookup row {row:?}"
        );
    }
}

#[test]
fn native_loop_consumption_rotates_head_and_updates_pending() {
    for row in corpus()["loop_consumes"].as_array().unwrap() {
        let mut actual = path(row["pending"].as_i64().unwrap() as i32, Some(0));
        assert_eq!(actual.consume(), Some(0));
        let expected: Vec<_> = row["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap())
            .collect();
        assert_eq!(actual.nodes, expected);
        assert_eq!(
            actual.loop_start,
            Some(row["loop_start"].as_u64().unwrap() as usize)
        );
        assert_eq!(
            actual.pending,
            row["after_pending"].as_i64().unwrap() as i32
        );
    }
}

#[test]
fn edit_append_commit_preserves_missions_and_shares_same_frame_nodes() {
    let (mut sim, rules, owner) = fixture();
    let before = sim.substrate.entities.get(1).unwrap().mission.clone();
    append(&mut sim, &rules, owner, 1, (12, 15));
    append(&mut sim, &rules, owner, 2, (12, 15));
    assert_eq!(sim.planning.nodes.len(), 1);
    assert_eq!(
        sim.planning.nodes[&0]
            .orders
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(sim.substrate.entities.get(1).unwrap().mission, before);
    assert!(
        planning_paths(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner
        )
        .iter()
        .all(|view| view.editing)
    );
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    assert!(
        planning_paths(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner
        )
        .iter()
        .all(|view| !view.editing)
    );
    let session = &mut *sim.session;
    session.set_binary_frame_for_test(session.binary_frame() + 1);
    append(&mut sim, &rules, owner, 1, (16, 15));
    assert_eq!(sim.planning.paths[&1].pending, 1);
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
        vec![(12, 15), (16, 15)]
    );
}

/// `0x00639040` with `0x00639E30`: a selection plans together only when no
/// member has a node or each shares the first one's tail node.
#[test]
fn mixed_planning_selection_is_heterogeneous() {
    let (mut sim, rules, owner) = fixture();
    assert_eq!(
        planning_selection_check(&sim.substrate.entities, &sim.planning, &[1, 2]),
        PlanningSelectionCheck::Admit
    );
    append(&mut sim, &rules, owner, 1, (12, 15));
    assert_eq!(
        planning_selection_check(&sim.substrate.entities, &sim.planning, &[1, 2]),
        PlanningSelectionCheck::Heterogeneous
    );
    append(&mut sim, &rules, owner, 2, (12, 15));
    append(&mut sim, &rules, owner, 3, (16, 15));
    assert_eq!(
        planning_selection_check(&sim.substrate.entities, &sim.planning, &[2, 1]),
        PlanningSelectionCheck::Admit
    );
    assert_eq!(
        planning_selection_check(&sim.substrate.entities, &sim.planning, &[1, 3]),
        PlanningSelectionCheck::Heterogeneous
    );
    // Both directions: 1 and 2 move on, then 3 joins their old node. 1 is
    // on 3's tail, but 3 is not on 1's.
    append(&mut sim, &rules, owner, 1, (20, 15));
    append(&mut sim, &rules, owner, 3, (12, 15));
    assert_eq!(sim.planning.nodes[&0].live_members.len(), 3);
    assert_eq!(
        planning_selection_check(&sim.substrate.entities, &sim.planning, &[3, 1]),
        PlanningSelectionCheck::Heterogeneous
    );
}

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
fn shared_plan_commit_and_delete_use_source_scope_and_live_actor_charges() {
    use crate::sim::command::MegaMissionRecord;
    use crate::sim::mission::{MissionId, MissionType};

    let (mut sim, rules, primary) = shared_plan_world();
    append_shared(&mut sim, &rules, primary, 0, 1, (12, 15));
    append_shared(&mut sim, &rules, primary, 1, 2, (12, 15));
    append_shared(&mut sim, &rules, primary, 1, 3, (16, 15));
    assert!(!sim.planning.paths.contains_key(&3));
    append_shared(&mut sim, &rules, primary, 0, 3, (16, 15));
    assert_eq!(sim.planning.paths[&1].nodes, sim.planning.paths[&2].nodes);
    assert_eq!(&sim.planning.house_charges[..3], &[0, 2, 1]);

    let node = sim.planning.paths[&3].nodes[0];
    let delete = encode_plan_node_delete_record_for_node(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.planning,
        primary,
        node,
    )
    .unwrap();
    execute_shared_plan(&mut sim, &rules, 1, delete);
    assert!(planning_node_exists(&sim.planning, node));

    for actor in [1, 2, 3] {
        sim.substrate
            .entities
            .get_mut(actor)
            .unwrap()
            .mission
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    }
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, primary).unwrap();
    execute_shared_plan(&mut sim, &rules, 1, commit);
    assert!(sim.planning.paths[&1].executing && sim.planning.paths[&2].executing);
    assert!(!sim.planning.paths[&3].executing);
    assert_eq!(sim.planning.paths[&3].pending, 0);
    assert_eq!(&sim.planning.house_charges[..3], &[0, 0, 1]);
    let generated: Vec<_> = sim
        .planning
        .pending_publication
        .iter()
        .map(|record| {
            let (order, flag) = MegaMissionRecord::decode_planned(record).unwrap();
            (order.source_id, record.house_id(), flag)
        })
        .collect();
    assert_eq!(generated, [(1, 0, 2), (2, 1, 2)]);
}

#[test]
fn shared_plan_connect_copies_its_sender_and_protects_mixed_nodes() {
    let (mut sim, rules, primary) = shared_plan_world();
    append_shared(&mut sim, &rules, primary, 0, 1, (12, 15));
    let node = sim.planning.paths[&1].nodes[0];
    let connect = planning_connect_record_to_node(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.planning,
        primary,
        2,
        node,
    )
    .unwrap();
    execute_shared_plan(&mut sim, &rules, 1, connect);
    let shared = &sim.planning.nodes[&node];
    assert_eq!(shared.order(1).unwrap().house_id(), 0);
    assert_eq!(shared.order(2).unwrap().house_id(), 1);

    let connect = planning_connect_record_to_node(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.planning,
        primary,
        3,
        node,
    )
    .unwrap();
    execute_shared_plan(&mut sim, &rules, 0, connect);
    assert_eq!(planning_connect_actors(&sim.planning, &[1]), [1, 2, 3]);
    append_shared(&mut sim, &rules, primary, 1, 1, (16, 15));
    assert_eq!(sim.planning.nodes.len(), 1);
    let delete = encode_plan_node_delete_record_for_node(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.planning,
        primary,
        node,
    )
    .unwrap();
    execute_shared_plan(&mut sim, &rules, 1, delete.clone());
    assert_eq!(planning_connect_actors(&sim.planning, &[1]), [1, 2, 3]);
    execute_shared_plan(&mut sim, &rules, 0, delete);
    assert!(!planning_node_exists(&sim.planning, node));
    assert!(
        sim.planning
            .paths
            .values()
            .all(|path| path.nodes.is_empty())
    );
}

#[test]
fn retired_planning_sources_acknowledge_in_flight_orders_and_skip_unstarted_work() {
    use crate::sim::command::{MegaMissionOrder, MegaMissionRecord};
    use crate::sim::mission::{MissionId, MissionType};

    let (mut sim, rules, primary) = shared_plan_world();
    append_shared(&mut sim, &rules, primary, 1, 1, (12, 15));
    append_shared(&mut sim, &rules, primary, 1, 1, (14, 15));
    append_shared(&mut sim, &rules, primary, 1, 2, (18, 15));
    append_shared(&mut sim, &rules, primary, 0, 2, (19, 15));
    for (actor, mission) in [(1, MissionType::Guard), (2, MissionType::Sleep)] {
        sim.substrate
            .entities
            .get_mut(actor)
            .unwrap()
            .mission
            .set_current_for_test(MissionId::from_known(mission), 0);
    }
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, primary).unwrap();
    execute_shared_plan(&mut sim, &rules, 1, commit);
    assert!(sim.planning.paths[&1].executing);
    assert!(!sim.planning.paths[&2].executing);

    let mut generated = sim.planning.pending_publication.pop().unwrap();
    let mission = sim.substrate.entities.get(1).unwrap().mission.clone();
    sim.session.retire_network_command_source(1);
    let mut wrong_sender = generated.clone();
    wrong_sender.set_issue_header(generated.opcode(), 0, generated.frame_stamp());
    assert!(!planning_acknowledge_generated(
        &mut sim.planning,
        1,
        &wrong_sender
    ));
    assert!(sim.planning.paths[&1].executing);

    generated.set_frame_stamp(generated.frame_stamp() + 5);
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(Some(1)),
            "Americans",
            &Command::PlanningRecord { record: generated },
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ))
        .is_err()
    );
    assert!(!sim.planning.paths[&1].executing);
    assert!(!planning_start_actor(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.planning,
        1,
        &rules
    ));
    assert!(sim.planning.paths[&1].nodes.is_empty());
    assert_eq!(sim.substrate.entities.get(1).unwrap().mission, mission);
    assert!(sim.planning.pending_publication.is_empty());

    assert!(planning_start_actor(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.planning,
        2,
        &rules
    ));
    let record = &sim.planning.pending_publication[0];
    let (order, flag) = MegaMissionRecord::decode_planned(record).unwrap();
    assert_eq!((order.source_id, record.house_id(), flag), (2, 0, 2));
    assert_eq!(
        order.order,
        MegaMissionOrder::Move {
            target_x: 19,
            target_y: 15
        }
    );
    assert_eq!(sim.planning.house_charges[1], 0);
}

#[test]
fn stop_repair_sale_or_uninit_detaches_only_its_actor_from_shared_nodes() {
    for action in ["stop", "repair_dead", "sale_dead", "uninit"] {
        let (mut sim, rules, owner) = fixture();
        for actor in [1, 2] {
            append(&mut sim, &rules, owner, actor, (12, 15));
        }
        if action == "uninit" {
            sim.uninit(1);
            assert!(
                planning_has_remaining_nodes(&sim.planning, 1),
                "UnInit retains +514 until destruction"
            );
            sim.process_pending_delete_with(&rules, &mut Default::default(), 1, false);
        } else if action == "repair_dead" || action == "sale_dead" {
            sim.substrate
                .entities
                .get_mut(1)
                .unwrap()
                .lifecycle
                .set_object_alive_for_test(false);
            // REPAIR4C6EE0 / SELL4C6F20 detach before +90/alive refusal.
            let record = if action == "repair_dead" {
                encode_repair_record(&sim.session, &sim.houses, owner, 1)
            } else {
                encode_object_action_record(
                    &sim.session,
                    &sim.houses,
                    owner,
                    &Command::SellBuilding { entity_id: 1 },
                )
            }
            .unwrap();
            let envelope = decode_native_command_record(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                &record,
                0,
            )
            .unwrap();
            assert!(!sim.apply_command("Americans", &envelope.payload, Some(&rules)));
        } else {
            assert!(sim.apply_command("Americans", &Command::Stop { entity_id: 1 }, Some(&rules)));
        }
        assert!(!sim.planning.paths.contains_key(&1), "{action}");
        assert_eq!(sim.planning.house_charges[0], 1, "{action}");
        assert_eq!(
            sim.planning.registered_tokens.contains(&1),
            action != "uninit",
            "only destruction unregisters the token: {action}"
        );
        assert!(sim.planning.paths.contains_key(&2), "{action}");
        assert_eq!(
            sim.planning.nodes[&0]
                .orders
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
            vec![2],
            "{action}"
        );
    }
}

fn special_ordinary_retask_cancels_shared_route(kind: &str) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=PLANNER\n1=CARRIER\n[PLANNER]\nStrength=100\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nHarvester=yes\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n[CARRIER]\nStrength=200\nSpeed=6\nSpeedType=Track\nPassengers=5\nSizeLimit=10\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n[BuildingTypes]\n1=DEPOT\n[DEPOT]\nStrength=800\nUnitRepair=yes\n",
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    let actor = sim
        .spawn_object("PLANNER", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let survivor = sim
        .spawn_object("PLANNER", "Americans", 16, 15, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object(
            if kind == "repair" { "DEPOT" } else { "CARRIER" },
            "Americans",
            18,
            15,
            0,
            &rules,
        )
        .unwrap();
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .health
        .set_for_test(50);
    for id in [actor, survivor] {
        append(&mut sim, &rules, owner, id, (17, 16));
        append(&mut sim, &rules, owner, id, (17, 17));
    }
    // A committed route waiting for idle must not resume after the new order.
    // Commit only its existing state here, without publishing an in-flight leg.
    for path in sim.planning.paths.values_mut() {
        path.commit();
    }
    let command = match kind {
        "harvest" => Command::clicked_mission(
            actor,
            crate::sim::mission::MissionType::Harvest,
            crate::sim::combat::TargetKind::Cell(18, 16),
        ),
        "repair" | "board" => Command::clicked_mission(
            actor,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(target),
        ),
        _ => unreachable!(),
    };
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &command,
            &rules,
            Some(&registry),
            &mut crate::sim::world::FrameEffects::default()
        ))
        .is_ok(),
        "accepted {kind} order"
    );
    assert!(
        !sim.planning.paths.contains_key(&actor),
        "{kind} must detach the old route"
    );
    assert_eq!(sim.planning.paths[&survivor].nodes.len(), 2);
    assert_eq!(sim.planning.nodes.len(), 2);
    for node in sim.planning.nodes.values() {
        assert_eq!(
            node.orders.keys().copied().collect::<Vec<_>>(),
            vec![survivor]
        );
    }
    assert!(
        !planning_enter_idle(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.planning,
            actor,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            true
        ),
        "{kind} must not restart an old leg"
    );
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
}

#[test]
fn ordinary_harvest_repair_and_boarding_cancel_shared_planning_route() {
    for kind in ["harvest", "repair", "board"] {
        special_ordinary_retask_cancels_shared_route(kind);
    }
}

#[test]
fn native_commit_admission_rows_match_production_mission_and_target_query() {
    let rows = corpus();
    assert_eq!(rows["commit_admissions"].as_array().unwrap().len(), 15);
    for row in rows["commit_admissions"].as_array().unwrap() {
        let (mut sim, rules, owner) = fixture();
        append(&mut sim, &rules, owner, 1, (12, 15));
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity.mission.set_current_for_test(
            crate::sim::mission::MissionId::from_raw(row["mission"].as_i64().unwrap() as i32),
            0,
        );
        entity
            .attack_target
            .set_for_test(match row["target_kind"].as_str().unwrap() {
                "none" => None,
                "cell" => Some(crate::sim::combat::TargetKind::Cell(10, 12)),
                "object" => Some(crate::sim::combat::TargetKind::Entity(2)),
                other => panic!("unknown native target {other}"),
            });
        let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
        apply(&mut sim, &rules, commit);
        let admit = row["admit"].as_bool().unwrap();
        assert_eq!(sim.planning.paths[&1].executing, admit, "{row:?}");
        assert_eq!(
            sim.planning.paths[&1].nodes.len(),
            usize::from(!admit),
            "{row:?}"
        );
        assert_eq!(sim.planning.paths[&1].pending, -1);
    }
}

#[test]
fn native_dispatch_latches_match_production_flags_and_keep_path_shape() {
    for row in corpus()["dispatch_latches"].as_array().unwrap() {
        // Flag1's original sample executes only DispatchLatch6386E0, before
        // append638120. Production flag1 includes append and changes count.
        if row["flag"] != 2 {
            continue;
        }
        let (mut sim, rules, owner) = fixture();
        for cell in [(12, 15), (16, 15), (20, 15)] {
            append(&mut sim, &rules, owner, 1, cell);
        }
        let record = sim.planning.nodes[&0].order(1).unwrap().clone();
        let path = sim.planning.paths.get_mut(&1).unwrap();
        path.pending = 1;
        path.loop_start = Some(0);
        path.executing = true;
        let mut dispatch = record;
        dispatch.payload_mut()[22] = row["flag"].as_u64().unwrap() as u8;
        apply(&mut sim, &rules, dispatch);
        let path = &sim.planning.paths[&1];
        assert_eq!(
            path.executing,
            row["executing"].as_bool().unwrap(),
            "{row:?}"
        );
        assert_eq!(path.nodes.len(), row["count"].as_u64().unwrap() as usize);
        assert_eq!(path.pending, row["pending"].as_i64().unwrap() as i32);
        assert_eq!(
            path.loop_start,
            Some(row["loop_start"].as_u64().unwrap() as usize)
        );
    }
}

/// The node start queues Deliberate with commence 1 (`0x00638606`), so a
/// ready object makes it current at once and queues nothing.
#[test]
fn guard_commit_consumes_first_node_stages_deliberate_and_retains_next_node() {
    let (mut sim, rules, owner) = fixture();
    append(&mut sim, &rules, owner, 1, (12, 15));
    append(&mut sim, &rules, owner, 1, (16, 15));
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .mission
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
        );
    // Default rate5 makes the following frame a real publication boundary.
    sim.session.set_binary_frame_for_test(4);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    let path = &sim.planning.paths[&1];
    assert!(path.executing);
    assert_eq!(path.nodes.len(), 1);
    assert_eq!(path.pending, -1);
    assert_eq!(path.current.as_ref().unwrap().payload()[22], 2);
    let mission = &sim.substrate.entities.get(1).unwrap().mission;
    assert_eq!(
        mission.current().known(),
        Some(crate::sim::mission::MissionType::Deliberate)
    );
    assert_eq!(mission.queued(), crate::sim::mission::MissionId::NONE);
    assert!(take_due_commands(&sim.session, &mut sim.pending_commands).is_empty());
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
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].execute_tick, sim.session.tick() + 1);
    assert!(matches!(&due[0].payload, Command::PlanningRecord { record }
        if record.payload()[22] == 2 && record.frame_stamp() == sim.session.binary_frame() as i32));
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
fn same_batch_commit_precedes_staged_edit_and_next_batch_commit_starts_path() {
    use crate::sim::command::CommandEnvelope;
    use crate::sim::world::FrameEffects;
    let (mut sim, rules, owner) = fixture();
    sim.session.set_binary_frame_for_test(4);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .mission
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
        );
    let edit = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Move {
            entity_id: 1,
            target_rx: 12,
            target_ry: 15,
        },
        None,
    )
    .unwrap();
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    let batch = [edit, commit]
        .map(|record| CommandEnvelope::new(owner, 1, Command::PlanningRecord { record }));
    sim.apply_due_commands(&batch, &rules, 1, &mut FrameEffects::default());
    publish_planning_commands(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        &mut sim.planning,
    );
    assert_eq!(
        sim.planning.paths[&1].pending, 0,
        "commit runs before staged flag1 even when flag1 was inserted first"
    );
    assert!(!sim.planning.paths[&1].executing);
    assert!(take_due_commands(&sim.session, &mut sim.pending_commands).is_empty());
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    let batch = [CommandEnvelope::new(
        owner,
        2,
        Command::PlanningRecord { record: commit },
    )];
    sim.session.set_tick_for_test(1);
    sim.apply_due_commands(&batch, &rules, 2, &mut FrameEffects::default());
    publish_planning_commands(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        &mut sim.planning,
    );
    assert_eq!(sim.planning.paths[&1].pending, -1);
    assert!(sim.planning.paths[&1].executing);
    assert!(take_due_commands(&sim.session, &mut sim.pending_commands).is_empty());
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
    assert_eq!(due.len(), 1);
    assert!(
        matches!(&due[0].payload, Command::PlanningRecord { record } if record.payload()[22] == 2)
    );
}

#[test]
fn plan_publication_fits_beside_a_whole_queued_click() {
    use crate::sim::command::CommandEnvelope;
    use crate::sim::mission::{MissionId, MissionType};
    let (mut sim, rules, owner) = fixture();
    sim.session.set_binary_frame_for_test(4);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .mission
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    append(&mut sim, &rules, owner, 1, (12, 15));
    let free = available_local_command_slots(
        &sim.session,
        &sim.houses,
        &sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
    );
    let stop = CommandEnvelope::new(owner, 0, Command::Stop { entity_id: 999 });
    assert!(issue_local_commands(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
        std::iter::repeat_n(stop, free)
    ));
    assert_eq!(
        available_local_command_slots(
            &sim.session,
            &sim.houses,
            &sim.pending_commands,
            &sim.local_commands,
            &sim.dispatch_reserved_slots
        ),
        0
    );
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    assert_eq!(
        sim.pending_commands.native_len(),
        1,
        "EventClass::Add652230 checks only the DoList, not the queued click"
    );
    transfer_local_commands(
        &sim.session,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    );
    assert_eq!(sim.pending_commands.native_len(), free + 1);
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
fn two_planned_move_legs_progress_through_spawn_and_master_frame_lifecycle() {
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
    let actor = sim
        .spawn_object_with_overlay_registry("PLANNER", "Americans", 15, 15, 0, &rules, &registry)
        .unwrap();
    let initial = sim.substrate.entities.get(actor).unwrap().position;
    for cell in [(16, 15), (17, 15)] {
        append(&mut sim, &rules, owner, actor, cell);
    }
    let record = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    let commit = CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::PlanningRecord { record },
    );
    let grid = sim.map.path_grid.clone();
    sim.advance_tick(
        &[commit],
        Some(&rules),
        grid.as_deref(),
        Some(&registry),
        67,
    );
    let mut saw_first = false;
    let mut finished = false;
    for _ in 0..600 {
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&due, Some(&rules), grid.as_deref(), Some(&registry), 67);
        let entity = sim.substrate.entities.get(actor).unwrap();
        saw_first |= entity.position.rx() == 16 && entity.position.ry() == 15;
        if entity.position.rx() == 17
            && entity.position.ry() == 15
            && entity.navigation.nav_com().is_none()
        {
            finished = true;
            break;
        }
    }
    assert!(saw_first, "production movement must visit the first leg");
    assert!(
        finished,
        "production Move completion/idle must start and finish the second leg"
    );
    let position = sim.substrate.entities.get(actor).unwrap().position;
    assert_ne!((position.rx(), position.ry()), (initial.rx(), initial.ry()));
    assert!(
        planning_paths(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner
        )
        .is_empty(),
        "finished nonloop route releases its path"
    );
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
fn object_node_sharing_compares_z_and_screen_hit_box_is_half_open() {
    let (mut sim, rules, owner) = fixture();
    for actor in [2, 3] {
        let position = &mut sim.substrate.entities.get_mut(actor).unwrap().position;
        position.set_rx_for_test(20);
        position.set_ry_for_test(18);
        position.set_exact_z_leptons_for_test(Some(if actor == 2 { 0 } else { 104 }));
    }
    for (actor, target) in [(1, 2), (2, 3)] {
        let record = encode_planning_order_record(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            owner,
            &Command::Attack {
                attacker_id: actor,
                target_id: target,
            },
            None,
        )
        .unwrap();
        apply(&mut sim, &rules, record);
    }
    assert_eq!(
        sim.planning.nodes.len(),
        2,
        "same cell with different Z does not share"
    );
    let coord = planning_node_coords(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        1,
    )
    .unwrap();
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let point = [x as i32, y as i32];
    assert!(
        planning_hover_node(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner,
            &[],
            [point[0] - 8, point[1] - 8]
        )
        .is_some()
    );
    assert!(
        planning_hover_node(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner,
            &[],
            [point[0] + 8, point[1]]
        )
        .is_none()
    );
    let node = planning_hover_node(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        &[],
        point,
    )
    .unwrap();
    let delete = encode_plan_node_delete_record_for_node(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.planning,
        owner,
        node,
    )
    .unwrap();
    assert_eq!(
        super::read_target(&delete, 0),
        Some(crate::sim::command::MegaMissionTarget::Object { id: 3 })
    );
}

#[test]
fn planning_target_priority_is_secondary_auxiliary_destination() {
    use crate::sim::command::{MegaMissionOrder, MegaMissionRecord, MegaMissionTarget};
    let mut record = CommandRecord::encode(4, 0, 0, &[]).unwrap();
    MegaMissionRecord {
        auxiliary: MegaMissionTarget::Null,
        house_id: 0,
        frame: 0,
        source_id: 1,
        order: MegaMissionOrder::AttackMove {
            target: MegaMissionTarget::Object { id: 3 },
            destination: MegaMissionTarget::Cell { x: 20, y: 18 },
        },
    }
    .write_into(&mut record)
    .unwrap();
    assert_eq!(
        super::planning_record_target(&record),
        Some(MegaMissionTarget::Object { id: 3 })
    );
    record.payload_mut()[11] = 0;
    let (value, kind) = MegaMissionTarget::Object { id: 2 }.token().unwrap();
    record.payload_mut()[17..21].copy_from_slice(&value.to_le_bytes());
    record.payload_mut()[21] = kind;
    assert_eq!(
        super::planning_record_target(&record),
        Some(MegaMissionTarget::Object { id: 2 })
    );
    record.payload_mut()[21] = 0;
    assert_eq!(
        super::planning_record_target(&record),
        Some(MegaMissionTarget::Cell { x: 20, y: 18 })
    );
}

#[test]
fn planning_append_rejects_exact_sixteen_and_any_loop() {
    use super::PlanningAppendMessage::{NodeMaximum, PostLoop};
    use crate::sim::world::lifecycle::LifecycleOutput::{
        PlanningAppendRefused, PlanningFramePassQueued,
    };
    let (mut sim, rules, owner) = fixture();
    // Distinct cells: a same-frame append onto a node the actor is already on
    // adds nothing (0x00638208).
    for x in 4..19 {
        append(&mut sim, &rules, owner, 1, (x, 10));
    }
    // 0x006383B4: the sixteenth node queues NodeMaximum for the frame pass.
    sim.lifecycle_outputs.clear_for_test();
    append(&mut sim, &rules, owner, 1, (19, 10));
    assert!(
        sim.lifecycle_outputs
            .as_slice()
            .contains(&PlanningFramePassQueued {
                owner,
                message: NodeMaximum,
            })
    );
    sim.lifecycle_outputs.clear_for_test();
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Move {
            entity_id: 1,
            target_rx: 16,
            target_ry: 15,
        },
        None,
    )
    .unwrap();
    assert!(!apply_planning_record(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.planning,
        None,
        "Americans".into(),
        &record,
        crate::rules::ruleset::RuleSet::empty_for_test()
    ));
    assert_eq!(sim.planning.paths[&1].nodes.len(), 16);
    assert_eq!(
        sim.lifecycle_outputs.as_slice(),
        [PlanningAppendRefused {
            owner,
            message: NodeMaximum,
        }]
    );
    append(&mut sim, &rules, owner, 2, (20, 15));
    let record = encode_plan_connect_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        2,
        (20, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, record);
    sim.lifecycle_outputs.clear_for_test();
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Move {
            entity_id: 2,
            target_rx: 16,
            target_ry: 15,
        },
        None,
    )
    .unwrap();
    assert!(!apply_planning_record(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.planning,
        None,
        "Americans".into(),
        &record,
        crate::rules::ruleset::RuleSet::empty_for_test()
    ));
    assert_eq!(
        sim.lifecycle_outputs.as_slice(),
        [PlanningAppendRefused {
            owner,
            message: PostLoop,
        }]
    );
}

#[test]
fn connect_rotates_source_loop_suffix_and_preserves_auxiliary_provenance() {
    for clicked in [0, 1, 2] {
        let (mut sim, rules, owner) = fixture();
        for cell in [(12, 15), (16, 15), (20, 15)] {
            append(&mut sim, &rules, owner, 1, cell);
        }
        let loop_record = encode_plan_connect_record(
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
        apply(&mut sim, &rules, loop_record);
        let target_cell = [(12, 15), (16, 15), (20, 15)][clicked];
        let connect = encode_plan_connect_record(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner,
            2,
            target_cell,
        )
        .unwrap();
        apply(&mut sim, &rules, connect);
        let expected = match clicked {
            0 => vec![0, 1, 2],
            1 => vec![1, 2],
            _ => vec![2, 1],
        };
        assert_eq!(sim.planning.paths[&2].nodes, expected);
        assert_eq!(
            sim.planning.paths[&2].loop_start,
            Some(usize::from(clicked == 0))
        );
        assert!(sim.planning.paths[&2].loop_changed);
        let template = sim.planning.nodes[&(clicked as u64)].order(1).unwrap();
        let record = sim.planning.nodes[&(clicked as u64)].order(2).unwrap();
        assert_eq!(
            i32::from_le_bytes(record.payload()[0..4].try_into().unwrap()),
            2
        );
        assert_eq!(
            &record.payload()[17..22],
            &template.payload()[17..22],
            "connect rewrites only source, preserving native auxiliary provenance"
        );
        let bytes = save_codec::serialize(&sim.planning).unwrap();
        *sim.planning = save_codec::deserialize(&bytes).unwrap();
    }
}

#[test]
fn connect_actor_group_follows_tail_encounter_order_and_deduplicates() {
    let (mut sim, rules, owner) = fixture();
    for actor in [2, 1] {
        append(&mut sim, &rules, owner, actor, (12, 15));
    }
    assert_eq!(
        planning_connect_actors(&sim.planning, &[1, 2, 3]),
        vec![2, 1, 3]
    );
    planning_detach_actor(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.planning,
        2,
    );
    assert_eq!(planning_connect_actors(&sim.planning, &[1, 3]), vec![1, 3]);
}

#[test]
fn deleting_loop_node_cancels_too_short_loop_and_normalizes_last_pending() {
    let (mut sim, rules, owner) = fixture();
    for cell in [(12, 15), (16, 15), (20, 15)] {
        append(&mut sim, &rules, owner, 1, cell);
    }
    let record = encode_plan_connect_record(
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
    apply(&mut sim, &rules, record);
    let delete = encode_plan_node_delete_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (16, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, delete);
    assert_eq!(sim.planning.paths[&1].loop_start, None);
    let delete = encode_plan_node_delete_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (12, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, delete);
    sim.planning.paths.get_mut(&1).unwrap().executing = true;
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
    assert_eq!(sim.planning.paths[&1].pending, -1);
}

#[test]
fn cell_attack_and_area_guard_tails_are_terminal_for_append() {
    use crate::sim::command::{MegaMissionOrder, MegaMissionRecord, MegaMissionTarget};
    for order in [
        MegaMissionOrder::Attack {
            target: MegaMissionTarget::Cell { x: 12, y: 15 },
        },
        MegaMissionOrder::AreaGuard {
            post: MegaMissionTarget::Cell { x: 12, y: 15 },
        },
    ] {
        let (mut sim, rules, owner) = fixture();
        let mut record = CommandRecord::encode(4, 0, 0, &[]).unwrap();
        MegaMissionRecord {
            auxiliary: MegaMissionTarget::Null,
            house_id: 0,
            frame: 0,
            source_id: 1,
            order,
        }
        .write_into(&mut record)
        .unwrap();
        record.payload_mut()[22] = 1;
        apply(&mut sim, &rules, record);
        let record = encode_planning_order_record(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            owner,
            &Command::Move {
                entity_id: 1,
                target_rx: 16,
                target_ry: 15,
            },
            None,
        )
        .unwrap();
        sim.lifecycle_outputs.clear_for_test();
        assert!(!apply_planning_record(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.planning,
            None,
            "Americans".into(),
            &record,
            crate::rules::ruleset::RuleSet::empty_for_test()
        ));
        assert_eq!(sim.planning.paths[&1].nodes.len(), 1);
        // 638CE0 answers 2: PostContinualCommand (0x0063831B).
        assert_eq!(
            sim.lifecycle_outputs.as_slice(),
            [
                crate::sim::world::lifecycle::LifecycleOutput::PlanningAppendRefused {
                    owner,
                    message: super::PlanningAppendMessage::PostContinualCommand,
                }
            ]
        );
    }
}

/// 638CE0 answers 1 for an Enter, Capture or Eaten tail; the terminal
/// event itself queues PostTerminatingCommand for the frame pass (0x00638393).
#[test]
fn enter_tail_refuses_append_with_post_terminating_command() {
    use super::PlanningAppendMessage::PostTerminatingCommand;
    use crate::sim::world::lifecycle::LifecycleOutput::{
        PlanningAppendRefused, PlanningFramePassQueued,
    };
    let (mut sim, rules, owner) = fixture();
    sim.lifecycle_outputs.clear_for_test();
    let enter = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::clicked_mission(
            1,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(2),
        ),
        None,
    )
    .unwrap();
    apply(&mut sim, &rules, enter);
    assert!(
        sim.lifecycle_outputs
            .as_slice()
            .contains(&PlanningFramePassQueued {
                owner,
                message: PostTerminatingCommand,
            })
    );
    sim.lifecycle_outputs.clear_for_test();
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Move {
            entity_id: 1,
            target_rx: 16,
            target_ry: 15,
        },
        None,
    )
    .unwrap();
    assert!(!apply_planning_record(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.planning,
        None,
        "Americans".into(),
        &record,
        &rules
    ));
    assert_eq!(sim.planning.paths[&1].nodes.len(), 1);
    assert_eq!(
        sim.lifecycle_outputs.as_slice(),
        [PlanningAppendRefused {
            owner,
            message: PostTerminatingCommand,
        }]
    );
}

#[test]
fn planned_force_attack_preserves_admitted_friendly_target_through_native_dispatch() {
    let (mut sim, rules, owner) = fixture();
    assert_eq!(
        sim.substrate.entities.get(1).unwrap().owner(),
        sim.substrate.entities.get(2).unwrap().owner()
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .mission
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
        );
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Attack {
            attacker_id: 1,
            target_id: 2,
        },
        None,
    )
    .unwrap();
    apply(&mut sim, &rules, record);
    append(&mut sim, &rules, owner, 1, (16, 15));
    sim.session.set_binary_frame_for_test(4);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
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
    assert_eq!(due.len(), 1);
    assert!(
        matches!(&due[0].payload, Command::PlanningRecord { record } if record.payload()[22] == 2)
    );
    assert!(
        sim.apply_command("Americans", &due[0].payload, Some(&rules)),
        "native Attack event retains the Ctrl-admitted friendly target"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .attack_target
            .target(),
        Some(crate::sim::combat::TargetKind::Entity(2))
    );
    assert_eq!(
        sim.planning.paths[&1].nodes.len(),
        1,
        "executing the planned attack preserves the following leg"
    );
}

#[test]
fn captured_actor_path_commits_for_current_house_and_preserves_original_issuer() {
    let (mut sim, rules, owner) = fixture();
    let new_owner = sim.interner.intern("Russians");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            new_owner, 1, None, false, 0, 10,
        ));
    append(&mut sim, &rules, owner, 2, (12, 15));
    sim.change_owner(1, new_owner);
    // The old issuer's delayed flag1 is admitted after capture. Its actor's
    // current house determines node grouping and commit; event bytes keep issuer.
    append(&mut sim, &rules, owner, 1, (12, 15));
    assert_eq!(
        sim.planning.nodes.len(),
        1,
        "same-coordinate firstmember house still matches the old issuer"
    );
    // Detach the first member before the next leg: while it shares actor 1's
    // tail, 0x00639A50 would put it on that leg too.
    planning_detach_actor(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.planning,
        2,
    );
    assert!(
        planning_node_at_cell(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            new_owner,
            (12, 15)
        ),
        "removing the first member exposes the captured actor's current group"
    );
    assert!(!planning_node_at_cell(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (12, 15)
    ));
    append(&mut sim, &rules, owner, 1, (16, 15));
    assert!(planning_node_at_cell(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        new_owner,
        (16, 15)
    ));
    assert!(!planning_node_at_cell(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (16, 15)
    ));
    assert_eq!(
        planning_paths(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            new_owner
        )
        .len(),
        1
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .mission
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
        );
    sim.session.set_binary_frame_for_test(4);
    let record = encode_plan_commit_record(&sim.session, &sim.houses, new_owner).unwrap();
    let envelope = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        sim.session.tick(),
    )
    .unwrap();
    assert!(sim.apply_command("Russians", &envelope.payload, Some(&rules)));
    publish_planning_commands(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        &mut sim.planning,
    );
    let generated = pending_command_snapshot(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.pending_commands,
        &sim.local_commands,
    );
    assert_eq!(generated.len(), 1);
    assert_eq!(generated[0].owner, owner);
    assert!(
        matches!(&generated[0].payload, Command::PlanningRecord { record } if record.house_id() == 0)
    );
    let bytes = save_codec::serialize(&sim.planning).unwrap();
    *sim.planning = save_codec::deserialize(&bytes).unwrap();
    validate_planning_references(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.planning,
    )
    .unwrap();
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
    assert!(sim.apply_command("Americans", &due[0].payload, Some(&rules)));
    assert_eq!(
        sim.substrate.entities.get(1).unwrap().navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::cell(12, 15))
    );
    assert!(planning_node_at_cell(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        new_owner,
        (16, 15)
    ));
}

#[test]
fn append_and_connect_receivers_defer_actor_owner_and_lifetime_admission() {
    {
        let (mut sim, rules, owner) = fixture();
        let actor = sim.substrate.entities.get_mut(1).unwrap();
        actor.lifecycle.set_object_alive_for_test(false);
        actor.lifecycle.set_in_limbo_for_test(true);
        append(&mut sim, &rules, owner, 1, (12, 15));
        assert_eq!(sim.planning.paths[&1].nodes.len(), 1);
        let bytes = save_codec::serialize(&sim.planning).unwrap();
        *sim.planning = save_codec::deserialize(&bytes).unwrap();
        validate_planning_references(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &sim.planning,
        )
        .unwrap();
    }
    {
        let (mut sim, rules, owner) = fixture();
        append(&mut sim, &rules, owner, 1, (12, 15));
        let connect = encode_plan_connect_record(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner,
            2,
            (12, 15),
        )
        .unwrap();
        let new_owner = sim.interner.intern("Russians");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                new_owner, 1, None, false, 0, 10,
            ));
        sim.change_owner(2, new_owner);
        let actor = sim.substrate.entities.get_mut(2).unwrap();
        actor.lifecycle.set_object_alive_for_test(false);
        actor.lifecycle.set_in_limbo_for_test(true);
        apply(&mut sim, &rules, connect);
        assert_eq!(sim.planning.paths[&2].nodes, sim.planning.paths[&1].nodes);
    }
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
fn overlapping_connect_consumption_preserves_occurrences_and_loop_first_record() {
    for looped in [false, true] {
        let (mut sim, rules, owner) = fixture();
        let position = &mut sim.substrate.entities.get_mut(3).unwrap().position;
        position.set_rx_for_test(20);
        position.set_ry_for_test(15);
        position.set_sub_x_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
        position.set_sub_y_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
        append(&mut sim, &rules, owner, 1, (12, 15));
        let attack = encode_planning_order_record(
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
        apply(&mut sim, &rules, attack);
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
        assert_eq!(sim.planning.nodes[&1].orders[&1].len(), 2);
        if looped {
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
        }
        // Keep fixture actors on Move, so commit does not start consumption.
        let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
        apply(&mut sim, &rules, commit);
        for (step, mission) in [2, 1, 2, if looped { 1 } else { 2 }]
            .into_iter()
            .enumerate()
        {
            assert!(planning_start_actor(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.planning,
                1,
                crate::rules::ruleset::RuleSet::empty_for_test()
            ));
            assert_eq!(
                sim.planning.paths[&1].current.as_ref().unwrap().payload()[5],
                mission,
                "looped={looped}, consume step={step}"
            );
            if step == 1 {
                assert_eq!(
                    sim.planning.nodes[&1].orders[&1].len(),
                    if looped { 2 } else { 1 }
                );
            }
            let bytes = save_codec::serialize(&sim.planning).unwrap();
            *sim.planning = save_codec::deserialize(&bytes).unwrap();
            planning_acknowledge(&mut sim.planning, 1);
        }
        if looped {
            assert_eq!(sim.planning.paths[&1].nodes, vec![0, 1, 2, 1]);
            assert_eq!(sim.planning.nodes[&1].orders[&1].len(), 2);
        } else {
            assert!(!planning_has_remaining_nodes(&sim.planning, 1));
            assert!(!sim.planning.nodes[&1].orders.contains_key(&1));
        }
    }
}

#[test]
fn connect_suffix_copies_the_selected_source_actor_order_at_shared_node() {
    let (mut sim, rules, owner) = fixture();
    let position = &mut sim.substrate.entities.get_mut(1).unwrap().position;
    position.set_rx_for_test(20);
    position.set_ry_for_test(15);
    position.set_sub_x_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
    position.set_sub_y_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
    append(&mut sim, &rules, owner, 2, (16, 15));
    let attack = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Attack {
            attacker_id: 3,
            target_id: 1,
        },
        None,
    )
    .unwrap();
    apply(&mut sim, &rules, attack);
    append(&mut sim, &rules, owner, 2, (20, 15));
    assert_eq!(
        sim.planning.paths[&2].nodes[1],
        sim.planning.paths[&3].nodes[0]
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
        1,
        (16, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, connect);
    let node = sim.planning.paths[&1].nodes[1];
    let record = sim.planning.nodes[&node].order(1).unwrap().clone();
    assert_eq!(
        record.payload()[5],
        2,
        "source actor Move survives a different first member Attack"
    );
}

#[test]
fn draw_graph_merges_equal_predecessor_coords_and_tracks_commit_boundary() {
    let (mut sim, rules, owner) = fixture();
    for actor in [2, 1] {
        append(&mut sim, &rules, owner, actor, (12, 15));
        append(&mut sim, &rules, owner, actor, (16, 15));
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
    assert_eq!(
        graph.nodes.iter().map(|node| node.id).collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(graph.nodes[0].members, vec![2, 1]);
    assert!(graph.nodes[0].incoming.is_empty());
    assert_eq!(graph.nodes[1].incoming.len(), 1);
    assert!(graph.nodes[1].incoming[0].bright);
    assert_eq!(graph.actors.len(), 2);
    assert!(
        graph
            .actors
            .iter()
            .all(|actor| actor.connection.as_ref().unwrap().bright)
    );
    assert!(graph.nodes.iter().all(|node| node.badge.is_none()));
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    append(&mut sim, &rules, owner, 1, (20, 15));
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
    assert!(!graph.nodes[0].marker_bright);
    assert!(!graph.nodes[1].incoming[0].bright);
    assert!(graph.nodes[2].incoming[0].bright);
    assert!(
        graph
            .actors
            .iter()
            .all(|actor| !actor.connection.as_ref().unwrap().bright)
    );
}

#[test]
fn native_patrol_conversion_updates_shared_events_and_preserves_other_bytes() {
    for row in corpus()["patrol_conversions"].as_array().unwrap() {
        let (mut sim, _, owner) = fixture();
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[VehicleTypes]\n0=TEST\n1=UNARMED\n[TEST]\nStrength=100\nSpeed=4\nPrimary=GUN\n[UNARMED]\nStrength=100\nSpeed=4\n[WeaponTypes]\n0=GUN\n[GUN]\nDamage=10\nRange=5\n",
        )).unwrap();
        let unarmed = sim.interner.intern("UNARMED");
        let capabilities = row["capabilities"].as_array().unwrap();
        for (member, capable) in capabilities.iter().enumerate() {
            if !capable.as_bool().unwrap() {
                sim.substrate
                    .entities
                    .get_mut(member as u64 + 1)
                    .unwrap()
                    .set_type_ref_for_test(unarmed);
            }
        }
        let missions = row["missions"].as_array().unwrap();
        for (index, _) in missions.iter().enumerate() {
            for member in 0..capabilities.len() {
                append(
                    &mut sim,
                    &rules,
                    owner,
                    member as u64 + 1,
                    (12 + index as u16 * 4, 15),
                );
            }
        }
        let mut before = Vec::new();
        for (index, missions) in missions.iter().enumerate() {
            for (member, mission) in missions.as_array().unwrap().iter().enumerate() {
                let order = sim
                    .planning
                    .nodes
                    .get_mut(&(index as u64))
                    .unwrap()
                    .orders
                    .get_mut(&(member as u64 + 1))
                    .unwrap()
                    .front_mut()
                    .unwrap();
                order.record.payload_mut()[5] = mission.as_u64().unwrap() as u8;
                before.push((index as u64, member as u64 + 1, order.record.clone()));
            }
        }
        let start = row["loop_start"].as_u64().unwrap() as u16;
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
            (12 + start * 4, 15),
        )
        .unwrap();
        apply(&mut sim, &rules, connect);
        for (node, actor, mut expected) in before {
            expected.payload_mut()[5] = row["after"][node as usize][actor as usize - 1]
                .as_u64()
                .unwrap() as u8;
            assert_eq!(
                sim.planning.nodes[&node].order(actor).unwrap(),
                &expected,
                "{row:?}"
            );
        }
    }
}

#[test]
fn closed_move_patrol_dispatches_attack_move_through_the_production_receiver() {
    use crate::sim::mission::{MissionId, MissionType};
    let (mut sim, _, owner) = fixture();
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\nSpeed=4\nPrimary=GUN\n[WeaponTypes]\n0=GUN\n[GUN]\nDamage=10\nRange=5\n",
    )).unwrap();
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
    assert_eq!(sim.planning.nodes[&1].orders[&1].len(), 2);
    for node in sim.planning.nodes.values() {
        assert!(
            node.orders
                .values()
                .flatten()
                .all(|order| order.record.payload()[5] == 29)
        );
    }
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .mission
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    let dispatch = sim.planning.paths[&1].current.clone().unwrap();
    assert_eq!(dispatch.payload()[5], 29);
    assert_eq!(dispatch.payload()[22], 2);
    apply(&mut sim, &rules, dispatch);
    let mega = mega_mission(&sim.substrate.entities, 1);
    assert!(mega.is_attack_move());
    assert_eq!(
        mega.destination(),
        Some(crate::sim::combat::TargetKind::Cell(12, 15))
    );
    assert_eq!(sim.planning.paths[&1].loop_start, Some(0));
}

#[test]
fn attack_move_loop_keeps_task_badges_on_entry_and_closing_legs() {
    use crate::sim::combat::TargetKind;
    let (mut sim, rules, owner) = fixture();
    for (x, y) in [(12, 15), (16, 15), (16, 19)] {
        let record = encode_planning_order_record(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            owner,
            &Command::AttackMove {
                entity_id: 1,
                target: None,
                destination: Some(TargetKind::Cell(x, y)),
            },
            None,
        )
        .unwrap();
        apply(&mut sim, &rules, record);
    }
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
    for committed in [false, true] {
        if committed {
            let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
            apply(&mut sim, &rules, commit);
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
        assert!(
            graph
                .nodes
                .iter()
                .all(|node| { node.badge == Some(super::PlanningBadgeKind::AttackMove) })
        );
        let closing = graph.nodes[0].loop_segment.as_ref().unwrap();
        assert_eq!(closing.source, graph.nodes[2].coord);
        assert_eq!(closing.target, graph.nodes[0].coord);
        assert_eq!(closing.bright, !committed);
        assert_eq!(
            graph
                .nodes
                .iter()
                .map(|node| node.incoming.len())
                .sum::<usize>(),
            2
        );
        assert_eq!(
            graph.actors[0].badge,
            Some(super::PlanningBadgeKind::AttackMove)
        );
        assert_eq!(
            graph.actors[0].connection.as_ref().unwrap().target,
            graph.nodes[0].coord
        );
    }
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

#[test]
fn delete_handoff_uses_first_member_successor_and_invalidates_retained_node() {
    use crate::sim::world::lifecycle::LifecycleOutput;
    let (mut sim, rules, owner) = fixture();
    append(&mut sim, &rules, owner, 2, (12, 15));
    append(&mut sim, &rules, owner, 2, (16, 15));
    // Actor 1's own leg first, so its later join of node 0 shares no tail.
    append(&mut sim, &rules, owner, 1, (20, 15));
    append(&mut sim, &rules, owner, 1, (12, 15));
    sim.lifecycle_outputs.clear_for_test();
    let delete = encode_plan_node_delete_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (12, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, delete);
    assert_eq!(
        sim.lifecycle_outputs.as_slice(),
        vec![LifecycleOutput::PlanningNodeDeleted {
            owner,
            node_id: 0,
            next_node: Some(1),
        }]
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
        Some(0),
    );
    assert_eq!(graph.highlighted_node, None);
    assert_eq!(graph.hovered_coord, None);
    assert_eq!(
        planning_draw_graph(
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
            Some(1)
        )
        .highlighted_node,
        Some(1)
    );
    sim.lifecycle_outputs.clear_for_test();
    let delete = encode_plan_node_delete_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        (16, 15),
    )
    .unwrap();
    apply(&mut sim, &rules, delete);
    assert_eq!(
        sim.lifecycle_outputs.as_slice(),
        vec![LifecycleOutput::PlanningNodeDeleted {
            owner,
            node_id: 1,
            next_node: None,
        }]
    );
}

#[test]
fn retained_highlight_keeps_hidden_node_coordinates_and_full_membership() {
    let (mut sim, rules, owner) = fixture();
    let enemy = sim.interner.intern("Russians");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            enemy, 1, None, false, 0, 10,
        ));
    sim.change_owner(2, enemy);
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        enemy,
        &Command::Move {
            entity_id: 2,
            target_rx: 12,
            target_ry: 15,
        },
        None,
    )
    .unwrap();
    let envelope = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        sim.session.tick(),
    )
    .unwrap();
    assert!(sim.apply_command("Russians", &envelope.payload, Some(&rules)));
    // Connect receiver639800 resolves actors without an owner gate. The node
    // remains hidden by its FIRST member while containing a visible actor.
    let connect = encode_plan_connect_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        enemy,
        1,
        (12, 15),
    )
    .unwrap();
    let envelope = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &connect,
        sim.session.tick(),
    )
    .unwrap();
    assert!(sim.apply_command("Russians", &envelope.payload, Some(&rules)));
    let coord = planning_node_coords(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        0,
    )
    .unwrap();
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
        Some(0),
    );
    assert!(graph.nodes.is_empty());
    assert_eq!(graph.actors.len(), 1);
    assert_eq!(graph.actors[0].actor_id, 1);
    assert_eq!(graph.highlighted_node, Some(0));
    assert_eq!(graph.highlighted_coord, Some(coord));
    assert_eq!(graph.highlighted_members, vec![2, 1]);
    assert_eq!(graph.hovered_coord, None);
}

#[test]
fn press_refusals_and_hover_follow_the_selected_paths() {
    use super::PlanningPressRefusal::{InvalidNode, NoAircraft, NoBuildings, NoUnknowns};
    use crate::map::entities::EntityCategory;
    let (mut sim, rules, owner) = fixture();
    for (id, category) in [
        (4, EntityCategory::Aircraft),
        (5, EntityCategory::Structure),
    ] {
        assert_eq!(sim.substrate.allocate_stable_id(), id);
        crate::sim::world::lifecycle_tests::insert_entity(&mut sim, id, category);
    }
    for cell in [(12, 15), (16, 15), (20, 15), (24, 15)] {
        append(&mut sim, &rules, owner, 1, cell);
    }
    append(&mut sim, &rules, owner, 2, (30, 15));
    let point = |sim: &Simulation, node: u64| {
        let coord = planning_node_coords(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            node,
        )
        .unwrap();
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        [x as i32, y as i32]
    };
    // 63AC70: the first selected token decides; objects without one pass.
    assert_eq!(
        planning_invalid_node_reason(&sim.planning, &[1], 3),
        Some(2)
    );
    assert_eq!(
        planning_invalid_node_reason(&sim.planning, &[1], 2),
        Some(3)
    );
    assert_eq!(planning_invalid_node_reason(&sim.planning, &[1], 1), None);
    assert_eq!(
        planning_invalid_node_reason(&sim.planning, &[2], 1),
        Some(5)
    );
    assert_eq!(
        planning_invalid_node_reason(&sim.planning, &[3, 4, 1], 3),
        Some(2)
    );
    assert_eq!(planning_invalid_node_reason(&sim.planning, &[3], 3), None);

    let last = point(&sim, 3);
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[1],
            last
        ),
        Some(InvalidNode)
    );
    assert_eq!(
        planning_hover_node(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner,
            &[1],
            last
        ),
        None
    );
    assert!(planning_release_refused(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        &[1],
        last
    ));
    let first = point(&sim, 1);
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[1],
            first
        ),
        None
    );
    assert_eq!(
        planning_hover_node(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner,
            &[1],
            first
        ),
        Some(1)
    );
    assert!(!planning_release_refused(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        &[1],
        first
    ));
    // A node hit skips 639DA0, so an aircraft without a token passes.
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[4, 5],
            first
        ),
        None
    );
    // Radar653CD1 calls639DA0 directly: even a tactical node that admits
    // this selection cannot bypass the radar's selection-only check.
    assert_eq!(
        planning_selection_refusal(&sim.substrate.entities, &[4, 5]),
        Some(NoAircraft)
    );
    assert_eq!(
        planning_selection_refusal(&sim.substrate.entities, &[1, 3]),
        None
    );

    // 639DA0 with no node hit: the first object that cannot use waypoints.
    let open = [first[0] + 200, first[1] + 200];
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[1, 3],
            open
        ),
        None
    );
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[1, 5, 4],
            open
        ),
        Some(NoBuildings)
    );
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[4, 5],
            open
        ),
        Some(NoAircraft)
    );
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[1, 99],
            open
        ),
        Some(NoUnknowns)
    );

    // The press and release loops hit every house's nodes; the hover keeps
    // only own ones.
    let rival = sim.interner.intern("Russians");
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_owner_for_test(rival);
    let foreign = point(&sim, 4);
    assert_eq!(
        planning_hover_node(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner,
            &[],
            foreign
        ),
        None
    );
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[1],
            foreign
        ),
        Some(InvalidNode)
    );
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[4],
            foreign
        ),
        None
    );

    // A loop (token+0x94) refuses every node until the plan is cleared.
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
    assert_eq!(sim.planning.paths[&1].loop_start, Some(0));
    assert_eq!(
        planning_invalid_node_reason(&sim.planning, &[1], 1),
        Some(1)
    );
    assert_eq!(
        planning_press_refusal(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            &[1],
            first
        ),
        Some(InvalidNode)
    );
}

/// TechnoClass::Enter_Idle_Mode asks vt+0x430 before the node start
/// (`0x00709A6B`): an Aircraft answers its `+0x6D5` byte (`0x0041B9E0`),
/// which only Mission_Attack state 10 clears around its idle call, so that
/// call starts no planned node; a later idle entry does.
#[test]
fn an_aircraft_starts_its_planned_node_only_with_its_arrival_byte_set() {
    let (mut sim, rules, owner) = fixture();
    assert_eq!(sim.substrate.allocate_stable_id(), 4);
    crate::sim::world::lifecycle_tests::insert_entity(
        &mut sim,
        4,
        crate::map::entities::EntityCategory::Aircraft,
    );
    let jet = sim.substrate.entities.get_mut(4).unwrap();
    jet.lifecycle.set_in_limbo_for_test(false);
    jet.seldom.in_logic_vector.set_for_test(true);
    append(&mut sim, &rules, owner, 4, (12, 15));
    append(&mut sim, &rules, owner, 4, (16, 15));
    let path = sim.planning.paths.get_mut(&4).unwrap();
    path.pending = 1;
    path.executing = false;
    assert!(!planning_enter_idle(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.planning,
        4,
        &rules,
        false
    ));
    assert!(!sim.planning.paths[&4].executing);
    assert!(planning_enter_idle(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.planning,
        4,
        &rules,
        true
    ));
    assert!(sim.planning.paths[&4].executing);
}

/// The local player's Planning Mode byte (`0x00AC4CF4`).
struct PlanningMode;

impl crate::sim::world::LocalPlanningBoundary for PlanningMode {
    fn leave_planning(
        &mut self,
        _: crate::sim::world::ClientWorld<'_>,
        _: &RuleSet,
    ) -> Option<crate::sim::command::CommandEnvelope> {
        None
    }

    fn planning_active(&self) -> bool {
        true
    }
}

/// A connect (`0x0063AD50`, no owner check; receiver `0x00637F4D..0x00637F64`
/// checks only the node's house) can put another house's object on the
/// player's node. Selecting the player's actor then runs `0x00637840` over
/// it: each member's `TechnoClass::Select @ 0x006FBFA0` admits it only when
/// discovered (`+0x41B`) or the human player's, and `ObjectClass::Select @
/// 0x005F4520` runs Unselect_All (`0x0048DC90`) when its owner's human status
/// differs from the first selected object's or that one is not the
/// player's (`0x005F45AF..0x005F45F8`). Members [player 1, enemy 2, player
/// 3]: the enemy drains the actor and the player's member drains the enemy,
/// each Deselect (`0x005F44A0`) releasing Follow.
#[test]
fn a_tail_node_enemy_passes_the_select_gate_and_unselects_all() {
    for discovered in [true, false] {
        let (mut sim, rules, owner) = fixture();
        let enemy = sim.interner.intern("Russians");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                enemy, 1, None, false, 0, 10,
            ));
        append(&mut sim, &rules, owner, 1, (12, 15));
        let connect = encode_plan_connect_record(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.planning,
            owner,
            2,
            (12, 15),
        )
        .unwrap();
        sim.change_owner(2, enemy);
        apply(&mut sim, &rules, connect);
        append(&mut sim, &rules, owner, 3, (12, 15));
        assert_eq!(planning_select_partners(&sim.planning, 1, true), [1, 2, 3]);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(discovered);
        sim.lifecycle_outputs.clear_for_test();

        let mut mode = PlanningMode;
        let mut planning =
            crate::sim::world::FrameEffects::default().with_local_planning(&mut mode);
        let mut effects = planning.without_selection_voice();
        assert!(sim.techno_select(
            1,
            crate::sim::world::UninitContext::new(&rules).with_effects(&mut effects),
        ));
        sim.apply_call_follow_ups(&rules, &mut effects);
        let selected: Vec<u64> = (1..=3)
            .filter(|&id| {
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .seldom
                    .selection
                    .is_selected()
            })
            .collect();
        // Each Unselect_All Deselect releases Follow (`0x005F4503..
        // 0x005F4513`) before the draining Select inserts its object.
        let outputs: Vec<(&str, u64)> = sim
            .lifecycle_outputs
            .as_slice()
            .iter()
            .filter_map(|output| match output {
                crate::sim::world::LifecycleOutput::ObjectSelected { stable_id } => {
                    Some(("select", *stable_id))
                }
                crate::sim::world::LifecycleOutput::FollowReleased { stable_id } => {
                    Some(("release", *stable_id))
                }
                _ => None,
            })
            .collect();
        if discovered {
            assert_eq!(selected, [3]);
            assert_eq!(
                outputs,
                [
                    ("select", 1),
                    ("release", 1),
                    ("select", 2),
                    ("release", 2),
                    ("select", 3)
                ]
            );
        } else {
            assert_eq!(selected, [1, 3], "an undiscovered enemy is refused");
            assert_eq!(outputs, [("select", 1), ("select", 3)]);
        }
    }
}

/// `0x0063AD50` expands a selected actor's tail group whatever the actor's
/// owner (`0x0063ADB0..0x0063AEBC`).
#[test]
fn connect_actor_group_expands_another_houses_actor() {
    let (mut sim, rules, owner) = fixture();
    let enemy = sim.interner.intern("Russians");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            enemy, 1, None, false, 0, 10,
        ));
    append(&mut sim, &rules, owner, 1, (12, 15));
    let connect = encode_plan_connect_record(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.planning,
        owner,
        2,
        (12, 15),
    )
    .unwrap();
    sim.change_owner(2, enemy);
    apply(&mut sim, &rules, connect);
    assert_eq!(planning_connect_actors(&sim.planning, &[2]), vec![1, 2]);
}

#[test]
fn finalized_target_pruning_retains_the_empty_token_and_its_house_charge() {
    let (mut sim, rules, owner) = fixture();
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
    sim.uninit(3);
    prune_invalid_planning_nodes(
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.planning,
    );
    assert!(
        planning_has_remaining_nodes(&sim.planning, 1),
        "the retired target remains registered until actual destruction"
    );
    let frame = sim.session.binary_frame();
    let mut inputs =
        crate::sim::world::master_frame::FrameInputs::new(&rules, None, 33, Default::default());
    assert!(sim.commit_frame_tail(&mut inputs, sim.session.tick() + 1));
    assert_eq!(sim.session.binary_frame(), frame.wrapping_add(1));
    assert!(!sim.substrate.entities.contains(3));
    assert!(!planning_has_remaining_nodes(&sim.planning, 1));
    assert!(sim.planning.registered_tokens.contains(&1));
    assert_eq!(
        sim.planning.house_charges[0], 1,
        "late pruning does not release the retained charge"
    );
    append(&mut sim, &rules, owner, 1, (16, 15));
    assert_eq!(sim.planning.house_charges[0], 2);
    planning_detach_actor(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.planning,
        1,
    );
    assert_eq!(
        sim.planning.house_charges[0], 1,
        "ordinary cancellation releases only the new nonempty path"
    );
}
