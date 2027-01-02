//! Production planning-state regression checks against the bounded native corpus.

use super::PlanningPath;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandRecord};
use crate::sim::intern::InternedId;
use crate::sim::mission::mega_mission::mega_mission;
use crate::sim::world::Simulation;
use crate::sim::world::command_schedule::admit_native_command_record;
use crate::sim::world::command_schedule::pending_command_snapshot;
use crate::sim::world::command_schedule::take_due_commands;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::command_schedule::take_frame_commands_for_test;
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
use crate::sim::world::planning::planning_change_owner;
use crate::sim::world::planning::planning_connect_actors;
use crate::sim::world::planning::planning_detach_actor;
use crate::sim::world::planning::planning_draw_graph;
use crate::sim::world::planning::planning_has_remaining_nodes;
use crate::sim::world::planning::planning_hover_node;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::planning::planning_node_at_cell;
use crate::sim::world::planning::planning_node_coords;
use crate::sim::world::planning::planning_paths;
use crate::sim::world::planning::planning_start_actor;
use crate::sim::world::planning::publish_planning_commands;
use crate::sim::world::planning::validate_planning_references;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::sim_state_access::install_control_grants;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::world_commands::decode_native_command_record;
use crate::util::save_codec;
use serde_json::Value;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/planning_mode.json")
}

/// A destroyed token leaves the registration order; the others keep their
/// places, an actor without a token changes nothing, and a new token joins
/// the end.
#[test]
fn destroying_a_token_keeps_the_others_in_registration_order() {
    let mut sim = Simulation::new();
    for actor in [7, 3, 9, 5] {
        super::initialize_planning_token(&mut sim.planning, actor);
    }
    for actor in [3, 4, 3] {
        super::destroy_planning_token(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.planning,
            actor,
        );
    }
    assert_eq!(sim.planning.token_order_for_test(), [7, 9, 5]);
    assert_eq!(sim.planning.registered_tokens_for_test(), [5, 7, 9]);
    super::initialize_planning_token(&mut sim.planning, 3);
    assert_eq!(sim.planning.token_order_for_test(), [7, 9, 5, 3]);
}

#[test]
fn tombstoned_token_compaction_preserves_order_and_save_codec_roundtrip() {
    let mut sim = Simulation::new();
    for actor in 1..=300u64 {
        super::initialize_planning_token(&mut sim.planning, actor);
    }
    // Remove > half of the 300 tokens to trigger lazy compaction (> 256 && live*2 < len).
    for actor in (1..=300u64).filter(|a| a % 3 != 0) {
        super::destroy_planning_token(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            &mut sim.planning,
            actor,
        );
    }
    let expected: Vec<u64> = (1..=300u64).filter(|a| a % 3 == 0).collect();
    assert_eq!(sim.planning.token_order_for_test(), expected);
    assert_eq!(sim.planning.registered_tokens_for_test(), expected);
    // Re-add one token at the end, then verify save_codec wire round-trip.
    super::initialize_planning_token(&mut sim.planning, 999);
    let mut expected_after = expected;
    expected_after.push(999);
    assert_eq!(sim.planning.token_order_for_test(), expected_after);
    let encoded = crate::util::save_codec::serialize(&sim.planning).expect("save_codec serialize");
    let decoded: super::PlanningState =
        crate::util::save_codec::deserialize(&encoded).expect("save_codec deserialize");
    assert_eq!(decoded.token_order_for_test(), expected_after);
    assert_eq!(decoded.registered_tokens_for_test(), expected_after);
}

#[test]
fn tombstoned_token_hash_matches_vec_u64_slice_encoding() {
    use crate::util::state_hasher::StateHasher;
    use std::hash::{Hash, Hasher};

    let digest = |planning: &super::PlanningState| {
        let mut h = StateHasher::new();
        planning.hash_state(&mut h);
        h.finish()
    };

    // Uncompacted tombstones (below the 256-slot compaction threshold).
    let mut tombstoned = Simulation::new();
    for actor in [7u64, 3, 9, 5, 11] {
        super::initialize_planning_token(&mut tombstoned.planning, actor);
    }
    for actor in [3u64, 9] {
        super::destroy_planning_token(
            &tombstoned.substrate.entities,
            &tombstoned.session,
            &tombstoned.houses,
            &mut tombstoned.planning,
            actor,
        );
    }
    let expected_order = vec![7u64, 5, 11];
    assert_eq!(tombstoned.planning.token_order_for_test(), expected_order);

    let mut clean = Simulation::new();
    for &actor in &expected_order {
        super::initialize_planning_token(&mut clean.planning, actor);
    }
    assert_eq!(
        digest(&tombstoned.planning),
        digest(&clean.planning),
        "tombstones must not affect PlanningState::hash_state"
    );

    // Pin exact Vec<u64>::hash encoding (slice write, not per-element write_u64).
    let mut expected = StateHasher::new();
    b"planning-v1".hash(&mut expected);
    0u64.hash(&mut expected);
    0usize.hash(&mut expected);
    0usize.hash(&mut expected);
    expected_order.hash(&mut expected);
    [0i32; 32].hash(&mut expected);
    assert_eq!(
        digest(&tombstoned.planning),
        expected.finish(),
        "PlanningState::hash_state must match Vec<u64>::hash slice encoding"
    );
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
fn bridge_planning_keeps_same_frame_stops_on_different_levels_distinct() {
    use crate::sim::command::{MegaMissionOrder, MegaMissionRecord};
    let (mut sim, rules, owner) = fixture();
    for (entity_id, level) in [(1, 4), (2, 8)] {
        let cmd = Command::MoveToDeck {
            entity_id,
            target_rx: 12,
            target_ry: 15,
            level,
        };
        let record = encode_planning_order_record(
            &sim.substrate.entities,
            &sim.session,
            &sim.houses,
            owner,
            &cmd,
            None,
        )
        .unwrap();
        apply(&mut sim, &rules, record);
        assert_eq!(sim.planning_move_destination(entity_id), Some((12, 15)));
    }
    assert_eq!(sim.planning.nodes.len(), 2);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    for (entity_id, level) in [(1, 4), (2, 8)] {
        let path = &sim.planning.paths[&entity_id];
        let record = path
            .current
            .as_ref()
            .or_else(|| sim.planning.nodes[&path.nodes[0]].order(entity_id))
            .unwrap();
        assert_eq!(
            MegaMissionRecord::decode_planned(record).unwrap().0.order,
            MegaMissionOrder::MoveToDeck {
                target_x: 12,
                target_y: 15,
                level
            }
        );
    }
}

#[test]
fn bridge_planning_draws_connects_and_deletes_at_the_requested_height() {
    use crate::sim::command::MegaMissionTarget;
    use crate::sim::components::DriveCoord;
    let (mut sim, rules, owner) = fixture();
    for (entity_id, level) in [(1, 4), (2, 8)] {
        let cmd = Command::MoveToDeck {
            entity_id,
            target_rx: 12,
            target_ry: 15,
            level,
        };
        let order = sim
            .encode_planning_order_record(owner, &cmd, Some((12, 15)))
            .unwrap();
        apply(&mut sim, &rules, order);
    }
    let graph = sim.planning_draw_graph(owner, None, None);
    assert_eq!(graph.nodes.len(), 2);
    for (node, level) in graph.nodes.iter().zip([4, 8]) {
        let coord = DriveCoord::cell(
            12,
            15,
            level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        );
        assert_eq!(node.coord, coord);
        let actor = graph
            .actors
            .iter()
            .find(|actor| actor.actor_id == node.members[0])
            .unwrap();
        assert_eq!(actor.connection.as_ref().unwrap().target, coord);
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        let point = [x as i32, y as i32];
        assert_eq!(
            sim.planning_input_node_at_screen(owner, Some(3), point),
            Some(node.id)
        );
    }
    let high = &graph.nodes[1];
    let (x, y) =
        crate::util::lepton::absolute_leptons_to_screen(high.coord.x, high.coord.y, high.coord.z);
    let connect = sim
        .encode_plan_connect_record_at_screen(owner, 3, [x as i32, y as i32])
        .unwrap();
    assert_eq!(
        super::read_edit_target(&connect, 5),
        Some((MegaMissionTarget::Cell { x: 12, y: 15 }, Some(8)))
    );
    apply(&mut sim, &rules, connect);
    assert_eq!(sim.planning.paths[&3].nodes, [high.id]);
    let delete = sim
        .encode_plan_node_delete_record_for_node(owner, high.id)
        .unwrap();
    let mut malformed = delete.clone();
    malformed.payload_mut()[3] |= 0x80;
    assert_planning_refused(&mut sim, &malformed);
    assert_eq!(sim.planning.nodes.len(), 2);
    apply(&mut sim, &rules, delete);
    assert!(sim.planning.paths[&3].nodes.is_empty());
    assert!(sim.planning.paths[&2].nodes.is_empty());
    assert_eq!(sim.planning.paths[&1].nodes, [graph.nodes[0].id]);
}

#[test]
fn bridge_planning_edit_preserves_wide_cells_and_rejects_invalid_heights() {
    use crate::sim::command::MegaMissionTarget;
    let target = MegaMissionTarget::Cell { x: 1023, y: 1001 };
    let (sim, _, owner) = fixture();
    let mut record = super::planning_header(&sim.session, &sim.houses, owner, 0x2c).unwrap();
    for level in [4, 8, 127] {
        let (value, kind) = super::deck_edit_token(target, level).unwrap();
        record.payload_mut()[0..4].copy_from_slice(&value.to_le_bytes());
        record.payload_mut()[4] = kind;
        assert_eq!(
            super::read_edit_target(&record, 0),
            Some((target, Some(level)))
        );
    }
    for level in [-1, 0, 3, 128] {
        assert!(super::deck_edit_token(target, level).is_none());
    }
    assert!(super::deck_edit_token(MegaMissionTarget::Cell { x: 1024, y: 0 }, 4).is_none());
}

#[test]
fn edit_append_commit_preserves_missions_and_shares_same_frame_nodes() {
    let (mut sim, rules, owner) = fixture();
    let before = sim.substrate.entities.mission(1).unwrap();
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
    assert_eq!(sim.substrate.entities.mission(1).unwrap(), before);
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
    let session = &mut sim.session;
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
        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(actor)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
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

fn assert_planning_refused(sim: &mut Simulation, record: &CommandRecord) {
    assert!(
        apply_planning_record(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.miners,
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
            record,
            crate::rules::ruleset::RuleSet::empty_for_test()
        )
        .is_none()
    );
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
    plan_world_at(1, true)
}

fn plan_world_at(beta_index: u8, delegated: bool) -> (Simulation, RuleSet, InternedId) {
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;
    use std::num::NonZeroU8;

    let (mut sim, rules, primary) = fixture();
    for index in 1..beta_index {
        let id = sim.intern(&format!("Other{index}"));
        sim.houses
            .register(HouseState::new(id, 0, None, false, 0, 10));
    }
    let beta = sim.intern("Beta");
    let gamma = sim.intern("Gamma");
    sim.houses
        .register(HouseState::new(beta, 1, None, !delegated, 0, 10));
    sim.houses
        .register(HouseState::new(gamma, 2, None, false, 0, 10));
    sim.change_owner(1, beta);
    sim.change_owner(2, beta);
    sim.change_owner(3, gamma);
    sim.session.set_game_mode(ScenarioGameMode::Lan);
    sim.session.install_network_timing(10);
    let first = if delegated { 0 } else { beta_index };
    sim.session
        .install_shared_house_sources(vec![first, 0], Some(0));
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
    .install_timing(0, NonZeroU8::new(5).unwrap(), [0, 1]);
    if !delegated {
        sim.session.set_current_house_for_test(Some(beta));
        return (sim, rules, beta);
    }
    install_control_grants(
        &mut sim.session,
        &sim.houses,
        vec![
            ControlGrant {
                source: 0,
                house: beta_index,
                level: ControlGrantLevel::FullControl,
            },
            ControlGrant {
                source: 1,
                house: beta_index,
                level: ControlGrantLevel::UnitsOnly,
            },
            ControlGrant {
                source: 0,
                house: beta_index + 1,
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
            .mission_mut_for_test(actor)
            .unwrap()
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
fn native_commit_admission_rows_match_production_mission_and_target_query() {
    let rows = corpus();
    assert_eq!(rows["commit_admissions"].as_array().unwrap().len(), 15);
    for row in rows["commit_admissions"].as_array().unwrap() {
        let (mut sim, rules, owner) = fixture();
        append(&mut sim, &rules, owner, 1, (12, 15));
        sim.substrate
            .entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_current_for_test(
                crate::sim::mission::MissionId::from_raw(row["mission"].as_i64().unwrap() as i32),
                0,
            );
        sim.substrate
            .entities
            .attack_target_mut_for_test(1)
            .unwrap()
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
        .mission_mut_for_test(1)
        .unwrap()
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
    let mission = sim.substrate.entities.mission(1).unwrap();
    assert_eq!(
        mission.current().known(),
        Some(crate::sim::mission::MissionType::Deliberate)
    );
    assert_eq!(mission.queued(), crate::sim::mission::MissionId::NONE);
    assert!(take_due_commands(&sim.session, &mut sim.pending_commands).is_empty());
    let session = &mut sim.session;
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
        sim.replaying_recorded_commands,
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
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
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
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    for cell in [(12, 15), (16, 15), (20, 15)] {
        append(&mut sim, &rules, owner, 1, cell);
    }
    append(&mut sim, &rules, owner, 2, (20, 15));
    for (actor, mission) in [(1, MissionType::Guard), (2, MissionType::Move)] {
        sim.substrate
            .entities
            .mission_mut_for_test(actor)
            .unwrap()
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
    let session = &mut sim.session;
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
        sim.replaying_recorded_commands,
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
        .mission_mut_for_test(1)
        .unwrap()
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
    let session = &mut sim.session;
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
        sim.replaying_recorded_commands,
    );
    assert_eq!(due.len(), 1);
    assert!(
        matches!(&due[0].payload, Command::PlanningRecord { record } if record.payload()[22] == 2)
    );
}

#[test]
fn planning_restore_rejects_broken_graph_record_actor_and_house_references() {
    use crate::sim::snapshot::GameSnapshot;
    let (mut sim, rules, owner) = fixture();
    append(&mut sim, &rules, owner, 1, (12, 15));
    for corrupt in 0..10 {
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
            8 => planning.extra_house_charges = vec![-1],
            9 => planning.extra_house_charges = vec![1, 0],
            _ => unreachable!(),
        }
        let bytes = save_codec::serialize(&planning).unwrap();
        assert!(
            save_codec::deserialize::<super::PlanningState>(&bytes).is_err(),
            "corrupt planning case {corrupt}"
        );
    }
    sim.planning.change_charge(32, 1);
    assert!(sim.validate_planning_references().is_err(), "no house 32");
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
    sim.planning = save_codec::deserialize(&bytes).unwrap();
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

fn planning_spawn_fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    InternedId,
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
    (sim, rules, registry, owner)
}

#[test]
fn idle_spawn_tokens_do_not_expand_the_draw_candidates() {
    use crate::sim::mission::{MissionId, MissionType};
    let (mut sim, rules, registry, owner) = planning_spawn_fixture();
    let mut ids = Vec::new();
    for y in 13..21 {
        for x in 13..21 {
            ids.push(
                sim.spawn_object_with_overlay_registry(
                    "PLANNER",
                    "Americans",
                    x,
                    y,
                    0,
                    &rules,
                    &registry,
                )
                .unwrap(),
            );
        }
    }
    assert!(
        ids.iter()
            .all(|id| sim.planning.token_positions.contains_key(id))
    );
    let candidates =
        |sim: &Simulation| super::planning_draw_candidates(&sim.substrate.entities, &sim.planning);
    assert!(candidates(&sim).is_empty());
    sim.substrate.entities.set_selected_for_test(ids[31], true);
    assert_eq!(candidates(&sim), [ids[31]]);

    let waiting = MissionId::from_known(MissionType::Deliberate);
    let queued = sim.substrate.entities.mission_mut_for_test(ids[3]).unwrap();
    queued.set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    queued.write_queue_and_clear_b8(waiting);
    sim.substrate
        .entities
        .mission_mut_for_test(ids[60])
        .unwrap()
        .set_current_for_test(waiting, 0);
    append(&mut sim, &rules, owner, ids[31], (22, 16));
    append(&mut sim, &rules, owner, ids[9], (22, 16));
    assert_eq!(candidates(&sim), [ids[3], ids[9], ids[31], ids[60]]);
}

#[test]
fn two_planned_move_legs_progress_through_spawn_and_master_frame_lifecycle() {
    use crate::sim::command::CommandEnvelope;
    let (mut sim, rules, registry, owner) = planning_spawn_fixture();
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
    assert_planning_refused(&mut sim, &record);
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
    assert_planning_refused(&mut sim, &record);
    assert_eq!(
        sim.lifecycle_outputs.as_slice(),
        [PlanningAppendRefused {
            owner,
            message: PostLoop,
        }]
    );
}

#[test]
fn close_and_join_each_change_the_local_tail_once_per_update() {
    use crate::sim::world::LifecycleOutput::FollowReleased;
    for selected in [&[][..], &[1], &[2], &[1, 2]] {
        let (mut sim, rules, owner) = fixture();
        for actor in [2, 1] {
            append(&mut sim, &rules, owner, actor, (12, 15));
            sim.entities_mut_for_test()
                .set_selected_for_test(actor, selected.contains(&actor));
        }
        append(&mut sim, &rules, owner, 2, (16, 15));
        append(&mut sim, &rules, owner, 2, (20, 15));
        sim.entities_mut_for_test().set_selected_for_test(3, true);
        let connect = |sim: &mut Simulation, actor| {
            let record = sim
                .encode_plan_connect_record(owner, actor, (12, 15))
                .unwrap();
            apply(sim, &rules, record);
        };
        sim.lifecycle_outputs.clear_for_test();
        connect(&mut sim, 1);
        let released: Vec<_> = [2, 1]
            .into_iter()
            .filter(|id| selected.contains(id))
            .map(|stable_id| FollowReleased { stable_id })
            .collect();
        assert_eq!(sim.lifecycle_outputs.as_slice(), released);
        assert_eq!(sim.entities().selected_ids().collect::<Vec<_>>(), [3]);

        // The second member's close still edits its path. A new selection
        // after the first close must survive that member's record.
        sim.entities_mut_for_test().set_selected_for_test(2, true);
        sim.lifecycle_outputs.clear_for_test();
        connect(&mut sim, 2);
        assert_eq!(sim.planning.paths[&2].loop_start, Some(0));
        assert!(sim.entities().is_selected(2));
        assert!(sim.lifecycle_outputs.as_slice().is_empty());

        // Joining the closed route has its own feedback in the same update.
        connect(&mut sim, 3);
        assert_eq!(
            sim.lifecycle_outputs.as_slice(),
            [
                FollowReleased { stable_id: 2 },
                FollowReleased { stable_id: 3 }
            ]
        );
        assert!(sim.entities().selected_ids().next().is_none());
        super::prune_invalid_planning_nodes(
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.planning,
        );
        sim.entities_mut_for_test().set_selected_for_test(1, true);
        connect(&mut sim, 1);
        assert!(!sim.entities().is_selected(1));
    }
}

#[test]
fn a_second_join_edits_the_path_but_waits_an_update_to_select_again() {
    let (mut sim, rules, owner) = fixture();
    append(&mut sim, &rules, owner, 1, (12, 15));
    let join = |sim: &mut Simulation, actor| {
        let record = sim
            .encode_plan_connect_record(owner, actor, (12, 15))
            .unwrap();
        apply(sim, &rules, record);
    };
    join(&mut sim, 2);
    assert!(sim.entities().is_selected(1));
    sim.entities_mut_for_test().set_selected_for_test(1, false);
    join(&mut sim, 3);
    assert_eq!(sim.planning.paths[&3].nodes, sim.planning.paths[&1].nodes);
    assert!(!sim.entities().is_selected(1));

    sim.planning_detach_actor(3);
    super::prune_invalid_planning_nodes(
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.planning,
    );
    join(&mut sim, 3);
    assert!(sim.entities().is_selected(1));
}

#[test]
fn only_the_issuing_shared_controller_changes_selection_on_connect() {
    let (mut sim, rules, primary) = plan_world_at(119, true);
    for cell in [(12, 15), (16, 15), (20, 15)] {
        append_shared(&mut sim, &rules, primary, 0, 1, cell);
    }
    for actor in [1, 2] {
        sim.substrate
            .entities
            .get_mut(actor)
            .unwrap()
            .seldom
            .discovery
            .set_discovered_by_current_house_for_test(true);
    }
    sim.entities_mut_for_test().set_selected_for_test(2, true);
    let mut teammate = sim.clone();
    teammate
        .session
        .install_shared_house_sources(vec![0, 0], Some(1));
    let mut watcher = sim.clone();
    watcher.session.install_watcher();
    let mut observer = sim.clone();
    observer
        .session
        .install_observer_houses_for_test(vec![primary]);

    let join = super::planning_connect_record_to_node(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.planning,
        primary,
        2,
        0,
    )
    .unwrap();
    for world in [&mut sim, &mut teammate, &mut watcher, &mut observer] {
        execute_shared_plan(world, &rules, 0, join.clone());
        assert_eq!(world.planning.paths[&2].nodes, [0, 1, 2]);
    }
    assert!(sim.entities().is_selected(1));
    for peer in [&teammate, &watcher, &observer] {
        assert!(!peer.entities().is_selected(1));
        assert!(peer.entities().is_selected(2));
        assert_eq!(peer.state_hash(), sim.state_hash());
    }

    // The other sender controls these units too. Their close clears only
    // their own selection, while every peer applies the same patrol.
    let close = super::planning_connect_record_to_node(
        &teammate.substrate.entities,
        &teammate.session,
        &teammate.houses,
        &teammate.planning,
        primary,
        1,
        0,
    )
    .unwrap();
    for world in [&mut sim, &mut teammate, &mut watcher, &mut observer] {
        execute_shared_plan(world, &rules, 1, close.clone());
        assert_eq!(world.planning.paths[&1].loop_start, Some(0));
    }
    assert!(!teammate.entities().is_selected(2));
    for peer in [&sim, &watcher, &observer] {
        assert!(peer.entities().is_selected(2));
        assert_eq!(peer.state_hash(), teammate.state_hash());
    }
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
        sim.planning = save_codec::deserialize(&bytes).unwrap();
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
        assert_planning_refused(&mut sim, &record);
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

#[test]
fn planned_force_attack_preserves_admitted_friendly_target_through_native_dispatch() {
    let (mut sim, rules, owner) = fixture();
    assert_eq!(
        sim.substrate.entities.get(1).unwrap().owner(),
        sim.substrate.entities.get(2).unwrap().owner()
    );
    sim.substrate
        .entities
        .mission_mut_for_test(1)
        .unwrap()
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
    let session = &mut sim.session;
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
        sim.replaying_recorded_commands,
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
        sim.substrate.entities.attack_target(1).unwrap().target(),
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
        .mission_mut_for_test(1)
        .unwrap()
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
    sim.planning = save_codec::deserialize(&bytes).unwrap();
    validate_planning_references(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &sim.planning,
    )
    .unwrap();
    let session = &mut sim.session;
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
        sim.replaying_recorded_commands,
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
    sim.planning = save_codec::deserialize(&bytes).unwrap();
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
                &sim.substrate.miners,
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
            sim.planning = save_codec::deserialize(&bytes).unwrap();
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
        .mission_mut_for_test(1)
        .unwrap()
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
        sim.substrate
            .entities
            .attack_target_mut_for_test(1)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(2)));
        let (entity, mission) = sim.substrate.entities.get_mut_with_mission(1).unwrap();
        mission.set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        *entity.seldom.mega_mission =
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
    let (target_entity, target_status) = sim.substrate.entities.get_with_status(2).unwrap();
    assert_eq!(
        actor.current_leg.as_ref().unwrap().target,
        crate::sim::movement::ground_pose::object_get_coords(
            target_entity,
            target_status.on_bridge(),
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
    *sim.substrate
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
        .mission_mut_for_test(1)
        .unwrap()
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

/// A single-waypoint route leaves its queue empty. The token keeps the
/// staged order and the executing leg is all that is left to draw.
#[test]
fn draw_graph_keeps_the_executing_leg_of_a_consumed_single_waypoint_route() {
    use crate::sim::components::{DriveCoord, NavTargetRef};
    use crate::sim::mission::{MissionId, MissionType};
    let (mut sim, rules, owner) = fixture();
    append(&mut sim, &rules, owner, 1, (20, 15));
    sim.substrate
        .entities
        .mission_mut_for_test(1)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    let path = &sim.planning.paths[&1];
    assert!(path.nodes.is_empty());
    assert!(path.current.is_some());
    // The commit commences Deliberate; settle the actor on Guard with no
    // queued mission so only the consumed route (not the deliberate pending
    // leg branch) is what draws.
    sim.substrate
        .entities
        .mission_mut_for_test(1)
        .unwrap()
        .assign_transition(MissionId::from_known(MissionType::Guard), 0);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(20, 15)));
    sim.substrate.entities.set_selected_for_test(1, false);
    assert!(super::planning_draw_candidates(&sim.substrate.entities, &sim.planning).contains(&1));
    let graph = sim.planning_draw_graph(owner, None, None);
    assert_eq!(graph.actors.len(), 1);
    let actor = &graph.actors[0];
    assert_eq!(actor.actor_id, 1);
    assert!(actor.connection.is_none());
    assert!(actor.badge.is_none());
    assert_eq!(
        actor.current_leg.as_ref().unwrap().target,
        DriveCoord::cell(20, 15, 0)
    );
    // The in-flight latch clears when the staged order is dispatched; the
    // move it started still draws.
    planning_acknowledge(&mut sim.planning, 1);
    let graph = sim.planning_draw_graph(owner, None, None);
    assert_eq!(graph.actors.len(), 1);
    assert_eq!(
        graph.actors[0].current_leg.as_ref().unwrap().target,
        DriveCoord::cell(20, 15, 0)
    );
    // At arrival the token remembers the order, but no marker should linger.
    let mut arrived = sim.clone();
    let actor = arrived.substrate.entities.get_mut(1).unwrap();
    actor.position.set_rx_for_test(20);
    actor.position.set_ry_for_test(15);
    actor.position.set_sub_x_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
    actor.position.set_sub_y_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
    actor.position.set_exact_z_leptons_for_test(Some(0));
    actor.navigation.set_nav_com_for_test(None);
    actor.navigation.set_nav_com_aux_for_test(None);
    assert!(arrived.planning_draw_graph(owner, None, None).actors.is_empty());

    // An ownership change leaves a token with neither a node nor a staged
    // order: that actor draws nothing.
    append(&mut sim, &rules, owner, 2, (16, 15));
    planning_change_owner(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.planning,
        2,
    );
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(16, 15)));
    let graph = sim.planning_draw_graph(owner, None, None);
    assert_eq!(
        graph
            .actors
            .iter()
            .map(|actor| actor.actor_id)
            .collect::<Vec<_>>(),
        vec![1]
    );
    // An ordinary order that replaced the plan leaves the token behind with
    // no node. Its leg is not the staged one, so the actor draws nothing.
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(24, 15)));
    planning_detach_actor(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.planning,
        1,
    );
    let graph = sim.planning_draw_graph(owner, None, None);
    assert!(
        graph.actors.is_empty(),
        "the replaced plan must not draw its old leg"
    );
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
fn selected_active_units_without_planned_nodes_draw_destination_and_badges() {
    use crate::sim::{
        combat::TargetKind,
        components::{DriveCoord, NavTargetRef},
        mission::{MissionId, MissionType, mega_mission::MegaMission},
    };
    let (mut sim, _rules, owner) = fixture();
    let enemy = sim.interner.intern("Russians");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            enemy, 1, None, false, 0, 10,
        ));
    sim.change_owner(3, enemy);

    // Actor 1: selected allied unit moving with no planned waypoints.
    // Actor 2: unselected allied unit moving with no planned waypoints.
    // Actor 3: selected enemy unit moving with no planned waypoints.
    for (id, selected, target) in [
        (1, true, (18, 22)),
        (2, false, (24, 15)),
        (3, true, (30, 15)),
    ] {
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(target.0, target.1)));
        sim.substrate.entities.set_selected_for_test(id, selected);
    }

    let graph = sim.planning_draw_graph(owner, None, None);
    assert!(graph.nodes.is_empty());
    assert_eq!(graph.actors.len(), 1);
    let actor = &graph.actors[0];
    assert_eq!(actor.actor_id, 1);
    assert!(actor.connection.is_none());
    assert!(actor.mega_leg.is_none());
    assert!(actor.marker_only.is_none());
    assert_eq!(actor.current_badge, None);
    let leg = actor
        .current_leg
        .as_ref()
        .expect("selected moving unit draws its destination leg");
    assert_eq!(leg.target, DriveCoord::cell(18, 22, 0));
    assert!(!leg.bright);

    // Idle Guard and idle AreaGuard draw nothing even when selected.
    {
        sim.substrate
            .entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    }
    assert!(sim.planning_draw_graph(owner, None, None).actors.is_empty());

    {
        sim.substrate
            .entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::AreaGuard), 0);
        sim.substrate
            .entities
            .attack_target_mut_for_test(1)
            .unwrap()
            .set_for_test(None);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity.navigation.set_nav_com_for_test(None);
    }
    assert!(sim.planning_draw_graph(owner, None, None).actors.is_empty());

    // Active AreaGuard draws its destination leg with the AreaGuard badge.
    {
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(14, 19)));
    }
    let graph = sim.planning_draw_graph(owner, None, None);
    assert_eq!(graph.actors.len(), 1);
    assert_eq!(
        graph.actors[0].current_leg.as_ref().unwrap().target,
        DriveCoord::cell(14, 19, 0)
    );
    assert_eq!(
        graph.actors[0].current_badge,
        Some(super::PlanningBadgeKind::AreaGuard)
    );

    // Attack-Move without an active target shows the AttackMove badge on current_leg.
    {
        sim.substrate
            .entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(26, 20)));
        *entity.seldom.mega_mission =
            MegaMission::for_test(true, Some(TargetKind::Cell(26, 20)), None, false);
    }
    let graph = sim.planning_draw_graph(owner, None, None);
    assert_eq!(graph.actors.len(), 1);
    assert_eq!(
        graph.actors[0].current_leg.as_ref().unwrap().target,
        DriveCoord::cell(26, 20, 0)
    );
    assert_eq!(
        graph.actors[0].current_badge,
        Some(super::PlanningBadgeKind::AttackMove)
    );
    assert!(graph.actors[0].mega_leg.is_none());

    // Attack-Move while engaging an enemy shows current_leg to the target and
    // mega_leg to the Attack-Move destination with the AttackMove badge.
    {
        sim.substrate
            .entities
            .mission_mut_for_test(1)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        sim.substrate
            .entities
            .attack_target_mut_for_test(1)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(3)));
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        *entity.seldom.mega_mission =
            MegaMission::for_test(true, Some(TargetKind::Cell(26, 20)), None, true);
    }
    let graph = sim.planning_draw_graph(owner, None, None);
    assert_eq!(graph.actors.len(), 1);
    let actor = &graph.actors[0];
    let enemy_coord = crate::sim::movement::ground_pose::object_get_coords(
        sim.substrate.entities.get(3).unwrap(),
        sim.substrate.entities.on_bridge(3),
        None,
    );
    assert_eq!(actor.current_leg.as_ref().unwrap().target, enemy_coord);
    assert_eq!(actor.current_badge, None);
    let mega = actor
        .mega_leg
        .as_ref()
        .expect("attack-move destination leg");
    assert_eq!(mega.source, enemy_coord);
    assert_eq!(mega.target, DriveCoord::cell(26, 20, 0));
    assert_eq!(actor.mega_badge, Some(super::PlanningBadgeKind::AttackMove));
    assert!(actor.connection.is_none());

    // A selected moving unit in limbo emits only the destination marker.
    {
        sim.substrate
            .entities
            .status_mut_for_test(1)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(true);
    }
    let graph = sim.planning_draw_graph(owner, None, None);
    assert_eq!(graph.actors.len(), 1);
    assert_eq!(graph.actors[0].marker_only, Some(enemy_coord));
    assert!(graph.actors[0].current_leg.is_none());
    assert!(graph.actors[0].mega_leg.is_none());
}

#[test]
fn deliberate_waiting_unit_draws_popped_order_leg_even_after_last_node() {
    use crate::sim::{
        combat::TargetKind,
        components::DriveCoord,
        mission::{MissionId, MissionType},
    };
    let (mut sim, rules, owner) = fixture();
    // Actor 1 has a single planned Attack-Move waypoint and starts idle in Guard.
    let order = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::AttackMove {
            entity_id: 1,
            target: None,
            destination: Some(TargetKind::Cell(18, 16)),
        },
        None,
    )
    .unwrap();
    apply(&mut sim, &rules, order);
    sim.substrate
        .entities
        .mission_mut_for_test(1)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);

    // Committing pops the sole node and puts the unit into Deliberate while
    // the published command waits to run; the path now has no remaining nodes.
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    assert!(sim.planning.paths[&1].nodes.is_empty());
    assert_eq!(
        sim.substrate.entities.mission(1).unwrap().current().known(),
        Some(MissionType::Deliberate)
    );

    let graph = sim.planning_draw_graph(owner, None, None);
    assert!(graph.nodes.is_empty());
    assert_eq!(graph.actors.len(), 1);
    let actor = &graph.actors[0];
    assert_eq!(actor.actor_id, 1);
    assert!(actor.connection.is_none());
    assert_eq!(
        actor.current_leg.as_ref().unwrap().target,
        DriveCoord::cell(18, 16, 0)
    );
    assert!(!actor.current_leg.as_ref().unwrap().bright);
    assert_eq!(
        actor.current_badge,
        Some(super::PlanningBadgeKind::AttackMove)
    );

    // Mid-route (two nodes, first popped into Deliberate): draws the popped
    // first leg alone without skipping ahead to the second node.
    append(&mut sim, &rules, owner, 2, (12, 15));
    append(&mut sim, &rules, owner, 2, (20, 15));
    sim.substrate
        .entities
        .mission_mut_for_test(2)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    assert_eq!(sim.planning.paths[&2].nodes.len(), 1);

    let graph = sim.planning_draw_graph(owner, None, None);
    let actor2 = graph
        .actors
        .iter()
        .find(|actor| actor.actor_id == 2)
        .expect("waiting actor with remaining nodes");
    assert_eq!(
        actor2.current_leg.as_ref().unwrap().target,
        DriveCoord::cell(12, 15, 0)
    );
    assert!(actor2.connection.is_none());
}

#[test]
fn selected_structures_aircraft_allies_and_custom_grants_follow_active_action_rules() {
    use crate::map::entities::EntityCategory;
    use crate::sim::{
        combat::TargetKind,
        components::{DriveCoord, NavTargetRef},
        mission::{MissionId, MissionType},
    };
    let (mut sim, _rules, owner) = fixture();
    let ally = sim.interner.intern("British");
    let granted = sim.interner.intern("French");
    let enemy = sim.interner.intern("Russians");
    for (house, idx, allied_with_owner) in [(ally, 1, true), (granted, 2, false), (enemy, 3, false)]
    {
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                house, idx, None, false, 0, 10,
            ));
        if allied_with_owner {
            let map = sim.house_alliances.as_map_mut_for_test();
            map.entry("AMERICANS".to_string())
                .or_default()
                .insert("BRITISH".to_string());
            map.entry("BRITISH".to_string())
                .or_default()
                .insert("AMERICANS".to_string());
        }
    }

    // Spawn a friendly structure (id 4) and aircraft (id 5).
    assert_eq!(sim.substrate.allocate_stable_id(), 4);
    crate::sim::world::lifecycle_tests::insert_entity(&mut sim, 4, EntityCategory::Structure);
    assert_eq!(sim.substrate.allocate_stable_id(), 5);
    crate::sim::world::lifecycle_tests::insert_entity(&mut sim, 5, EntityCategory::Aircraft);
    for id in [4, 5] {
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
    }

    // Actor 1 = allied teammate moving (selected), Actor 2 = custom-granted moving (selected),
    // Actor 3 = enemy (target), Actor 4 = own structure attacking Actor 3 (selected),
    // Actor 5 = own aircraft moving (selected).
    sim.change_owner(1, ally);
    sim.change_owner(2, granted);
    sim.change_owner(3, enemy);

    for (id, dest) in [(1, (15, 16)), (2, (19, 20)), (5, (28, 29))] {
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(dest.0, dest.1)));
        sim.substrate.entities.set_selected_for_test(id, true);
    }
    {
        sim.substrate
            .entities
            .mission_mut_for_test(4)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        sim.substrate
            .entities
            .attack_target_mut_for_test(4)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(3)));
        sim.substrate.entities.set_selected_for_test(4, true);
    }

    // Without custom grants: ally (1), attacking structure (4), and aircraft (5) draw;
    // non-allied house (2) does not.
    let graph = sim.planning_draw_graph(owner, None, None);
    let ids: Vec<_> = graph.actors.iter().map(|a| a.actor_id).collect();
    assert_eq!(ids, vec![1, 4, 5]);
    assert_eq!(graph.actors[0].owner, ally);
    assert_eq!(
        graph.actors[0].current_leg.as_ref().unwrap().target,
        DriveCoord::cell(15, 16, 0)
    );
    let enemy_coord = crate::sim::movement::ground_pose::object_get_coords(
        sim.substrate.entities.get(3).unwrap(),
        sim.substrate.entities.on_bridge(3),
        None,
    );
    assert_eq!(
        graph.actors[1].current_leg.as_ref().unwrap().target,
        enemy_coord
    );
    assert_eq!(
        graph.actors[2].current_leg.as_ref().unwrap().target,
        DriveCoord::cell(28, 29, 0)
    );

    // Idle Guard and AreaGuard structures draw nothing even when selected.
    for idle in [MissionType::Guard, MissionType::AreaGuard] {
        sim.substrate
            .entities
            .mission_mut_for_test(4)
            .unwrap()
            .set_current_for_test(MissionId::from_known(idle), 0);
        let ids: Vec<_> = sim
            .planning_draw_graph(owner, None, None)
            .actors
            .into_iter()
            .map(|a| a.actor_id)
            .collect();
        assert_eq!(ids, vec![1, 5]);
    }

    // With a custom control grant on `granted` (house 2) for local source 0,
    // an undiscovered actor stays hidden and a discovered actor is admitted.
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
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
        sim.replaying_recorded_commands,
    )
    .install_timing(0, std::num::NonZeroU8::new(5).unwrap(), [0, 1]);
    install_control_grants(
        &mut sim.session,
        &sim.houses,
        vec![crate::sim::control_authority::ControlGrant {
            source: 0,
            house: 2,
            level: crate::sim::control_authority::ControlGrantLevel::FullControl,
        }],
    )
    .unwrap();
    let ids: Vec<_> = sim
        .planning_draw_graph(owner, None, None)
        .actors
        .into_iter()
        .map(|a| a.actor_id)
        .collect();
    assert_eq!(ids, vec![1, 5]);

    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .seldom
        .discovery
        .set_discovered_by_current_house_for_test(true);
    let ids: Vec<_> = sim
        .planning_draw_graph(owner, None, None)
        .actors
        .into_iter()
        .map(|a| a.actor_id)
        .collect();
    assert_eq!(ids, vec![1, 2, 5]);
}

#[test]
fn deliberate_edge_cases_cover_token_fallback_dead_target_and_no_token() {
    use crate::sim::mission::{MissionId, MissionType};
    let (mut sim, rules, owner) = fixture();

    // Actor 1: registered token with no popped order, waiting in Deliberate ->
    // falls back to actor's own coordinate.
    super::initialize_planning_token(&mut sim.planning, 1);
    sim.substrate
        .entities
        .mission_mut_for_test(1)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Deliberate), 0);

    // Actor 2: popped planned Attack targeting actor 3, then actor 3 is removed ->
    // falls back to actor 2's own coordinate.
    let order = encode_planning_order_record(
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
    apply(&mut sim, &rules, order);
    sim.substrate
        .entities
        .mission_mut_for_test(2)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    apply(&mut sim, &rules, commit);
    sim.substrate.entities.remove(3);

    // Actor 4: unselected unit in Deliberate with no token or path -> excluded.
    assert_eq!(sim.substrate.allocate_stable_id(), 4);
    crate::sim::world::lifecycle_tests::insert_entity(
        &mut sim,
        4,
        crate::map::entities::EntityCategory::Unit,
    );
    {
        sim.substrate
            .entities
            .status_mut_for_test(4)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.substrate
            .entities
            .mission_mut_for_test(4)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Deliberate), 0);
    }

    let graph = sim.planning_draw_graph(owner, None, None);
    let ids: Vec<_> = graph.actors.iter().map(|a| a.actor_id).collect();
    assert_eq!(ids, vec![1, 2]);
    for (&actor_id, draw) in [1u64, 2u64].iter().zip(&graph.actors) {
        let own = crate::sim::movement::ground_pose::object_get_coords(
            sim.substrate.entities.get(actor_id).unwrap(),
            sim.substrate.entities.on_bridge(actor_id),
            None,
        );
        let leg = draw.current_leg.as_ref().expect("fallback leg");
        assert_eq!(leg.source, own);
        assert_eq!(leg.target, own);
        assert!(draw.connection.is_none());
    }
}

#[test]
fn shared_waypoint_cost() {
    use std::time::Instant;
    for count in [128u64, 2048, 20_000] {
        let (mut sim, rules, owner) = fixture();
        for actor in 4..=count {
            assert_eq!(sim.substrate.allocate_stable_id(), actor);
            crate::sim::world::lifecycle_tests::insert_entity(
                &mut sim,
                actor,
                crate::map::entities::EntityCategory::Unit,
            );
            sim.substrate
                .entities
                .status_mut_for_test(actor)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(false);
        }
        let selected: Vec<_> = (1..=count).collect();
        let admitted = sim.planning_selection_has_capacity(owner, &selected);
        assert!(admitted);
        let start = Instant::now();
        for &actor in &selected {
            append(&mut sim, &rules, owner, actor, (12, 15));
        }
        let first = start.elapsed();
        assert_eq!(
            sim.planning_selection_check(&selected),
            super::PlanningSelectionCheck::Admit
        );
        let check = start.elapsed() - first;
        for &actor in &selected {
            append(&mut sim, &rules, owner, actor, (13, 15));
        }
        let second = start.elapsed() - first - check;
        assert_eq!(sim.planning.nodes.len(), 2);
        assert!(
            selected
                .iter()
                .all(|actor| sim.planning.paths[actor].nodes.len() == 2)
        );
        eprintln!(
            "waypoint actors={count} admitted={admitted} first={first:?} check={check:?} extend={second:?}"
        );
    }
}

#[test]
fn shared_control_budgets_are_per_actor_house() {
    let (mut sim, rules, owner) = shared_plan_world();
    sim.planning.house_charges[1] = 19_999;
    assert!(!sim.planning_selection_has_capacity(owner, &[1, 2]));
    assert!(sim.planning_selection_has_capacity(owner, &[1, 3]));
    append_shared(&mut sim, &rules, owner, 0, 1, (12, 15));
    assert_eq!(sim.planning.house_charges[1], 20_000);
    assert!(sim.planning_selection_has_capacity(owner, &[1]));
    assert!(!sim.planning_selection_has_capacity(owner, &[2]));
}

#[test]
fn planning_budgets_follow_registered_houses_across_the_old_boundary() {
    for row in [31, 32, 119, 129] {
        for delegated in [false, true] {
            let (mut sim, rules, issuer) = plan_world_at(row, delegated);
            let index = usize::from(row);
            let beta = sim.houses.order()[index];
            let gamma = sim.houses.order()[index + 1];
            assert!(sim.planning_selection_has_capacity(issuer, &[1, 2]));
            let empty = sim.state_hash();
            sim.planning
                .change_charge(index, super::PLANNING_UNIT_LIMIT - 1);
            assert_ne!(sim.state_hash(), empty);
            assert!(sim.planning_selection_has_capacity(issuer, &[1]));
            assert!(!sim.planning_selection_has_capacity(issuer, &[1, 2]));
            if delegated {
                assert!(sim.planning_selection_has_capacity(issuer, &[1, 3]));
            }

            for cell in [(12, 15), (16, 15)] {
                append_shared(&mut sim, &rules, issuer, 0, 1, cell);
                assert_eq!(sim.planning.charge(index), super::PLANNING_UNIT_LIMIT);
                assert!(sim.planning_selection_has_capacity(issuer, &[1]));
                assert!(!sim.planning_selection_has_capacity(issuer, &[2]));
                assert!(!sim.planning_house_has_capacity(beta, &[2]));
                assert!(sim.planning_house_has_capacity(gamma, &[3]));
            }

            sim.planning_detach_actor(1);
            assert!(sim.planning_selection_has_capacity(issuer, &[2]));
            append_shared(&mut sim, &rules, issuer, 0, 2, (18, 15));
            assert!(!sim.planning_selection_has_capacity(issuer, &[1]));
            sim.change_owner(2, gamma);
            assert!(sim.planning_selection_has_capacity(issuer, &[1]));
            assert_eq!(sim.planning.charge(index), super::PLANNING_UNIT_LIMIT - 1);
            assert_eq!(sim.planning.charge(index + 1), 0);
        }
    }
}

#[test]
fn a_shared_high_house_plan_retains_then_releases_each_charge_after_load() {
    use crate::sim::mission::{MissionId, MissionType};
    use crate::sim::snapshot::GameSnapshot;

    let (mut sim, rules, primary) = plan_world_at(119, true);
    for (actor, sender) in [(1, 0), (2, 1)] {
        sim.substrate
            .entities
            .mission_mut_for_test(actor)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
        append_shared(&mut sim, &rules, primary, sender, actor, (12, 15));
    }
    assert_eq!(sim.planning.charge(119), 2);
    let bytes = GameSnapshot::save_validated(&sim, 17, 19, "shared plan", 0);
    let snapshot = GameSnapshot::load_validated(&bytes, 17, 19, sim.session.map_name()).unwrap();
    let mut restored = snapshot.restore_references_for_test().unwrap();
    assert_eq!(restored.planning.charge(119), 2);
    assert_eq!(sim.state_hash(), restored.state_hash());
    let commit = sim.encode_plan_commit_record(primary).unwrap();
    for world in [&mut sim, &mut restored] {
        execute_shared_plan(world, &rules, 1, commit.clone());
        assert!(world.planning.paths[&1].executing && world.planning.paths[&2].executing);
        assert_eq!(world.planning.charge(119), 0);
        assert!(world.planning.extra_house_charges.is_empty());
    }
    assert_eq!(sim.state_hash(), restored.state_hash());
}

#[test]
fn a_full_queue_retains_the_generated_leg_until_it_can_be_published() {
    let (mut sim, rules, owner) = fixture();
    for actor in [1, 2] {
        append(&mut sim, &rules, owner, actor, (12, 15));
        sim.substrate
            .entities
            .mission_mut(actor)
            .unwrap()
            .set_current_for_test(
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
                0,
            );
    }
    sim.dispatch_reserved_slots.total = crate::sim::command_queue::SINGLE_PLAYER_DOLIST_CAPACITY;
    let commit = sim.encode_plan_commit_record(owner).unwrap();
    apply(&mut sim, &rules, commit);
    assert_eq!(sim.planning.pending_publication.len(), 2);
    assert_eq!(sim.pending_commands.native_len(), 0);
    sim.dispatch_reserved_slots = Default::default();
    sim.session.set_binary_frame_for_test(6);
    sim.publish_planning_commands_for_test();
    assert!(sim.planning.pending_publication.is_empty());
    let sent: Vec<_> = sim
        .pending_commands
        .iter()
        .map(|command| {
            let record = command.record().unwrap();
            assert_eq!(record.frame_stamp(), 10);
            let (mission, flag) =
                crate::sim::command::MegaMissionRecord::decode_planned(record).unwrap();
            assert_eq!(flag, 2);
            mission.source_id
        })
        .collect();
    assert_eq!(sent, [1, 2]);
}

#[test]
fn house_planning_capacity_ignores_local_current_house() {
    let (mut sim, _rules, local_player) = fixture();
    let computer = sim.intern("Soviets");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            computer, 1, None, false, 0, 10,
        ));
    sim.change_owner(2, computer);
    assert_eq!(sim.session.current_house(), Some(local_player));

    // Filling the local player's pool must never refuse the computer house's
    // lockstep planning check.
    sim.planning.house_charges[0] = 20_000;
    sim.planning.house_charges[1] = 0;
    assert!(sim.planning_house_has_capacity(computer, &[2]));

    // Filling the computer house's own pool refuses it even when the local
    // player's pool is empty.
    sim.planning.house_charges[0] = 0;
    sim.planning.house_charges[1] = 20_000;
    assert!(!sim.planning_house_has_capacity(computer, &[2]));
}

#[test]
fn house_planning_source_rejects_shared_house_with_multiple_sources() {
    let (mut sim, _rules, house0) = fixture();
    let house1 = sim.intern("Soviets");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house1, 1, None, false, 0, 10,
        ));
    sim.session
        .install_shared_house_sources(vec![0, 0, 1], Some(0));
    assert_eq!(
        super::house_planning_source(&sim.session, &sim.houses, house0),
        None
    );
    assert_eq!(
        super::house_planning_source(&sim.session, &sim.houses, house1),
        Some(2)
    );
}

#[test]
fn planned_harvest_for_two_units_keeps_one_shared_waypoint_after_group_spread() {
    use crate::sim::combat::TargetKind;
    use crate::sim::command::{Command, CommandEnvelope, CommandSender};
    use crate::sim::mission::MissionType;
    use crate::sim::world::group_orders::adjust_staged_megamission_destinations;

    let (mut sim, rules, owner) = fixture();
    let mut group: Vec<CommandEnvelope> = [1u64, 2]
        .into_iter()
        .map(|actor| {
            let cmd =
                Command::clicked_mission(actor, MissionType::Harvest, TargetKind::Cell(12, 15));
            let record = super::encode_house_planning_record(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                owner,
                &super::HousePlanningEdit::Waypoint(cmd),
            )
            .expect("planned harvest record");
            CommandEnvelope::new(owner, 0, Command::PlanningRecord { record })
        })
        .collect();
    adjust_staged_megamission_destinations(
        sim.entry_reads(&rules),
        sim.map.zone_grid.as_ref(),
        &mut group,
        None,
    );
    for command in &group {
        assert_eq!(
            sim.apply_command_with_overlays(
                CommandSender::HouseOrder,
                owner,
                &command.payload,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            ),
            Ok(())
        );
    }
    assert_eq!(
        sim.planning.nodes.len(),
        1,
        "spread destinations must still share one planned harvest waypoint via NavComAux"
    );
    assert_eq!(
        sim.planning_selection_check(&[1, 2]),
        super::PlanningSelectionCheck::Admit
    );
}

#[test]
fn building_waypoints_refuse_non_attack_planning_orders() {
    let enabled = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[General]\nPhobos=yes\nBuildingWaypoints=yes\n",
    ))
    .unwrap();
    let (mut sim, _rules, owner) = fixture();
    assert_eq!(sim.substrate.allocate_stable_id(), 4);
    crate::sim::world::lifecycle_tests::insert_entity(
        &mut sim,
        4,
        crate::map::entities::EntityCategory::Structure,
    );
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Move {
            entity_id: 4,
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
    assert!(
        !sim.apply_command("Americans", &envelope.payload, Some(&enabled)),
        "a building planning record with a Move order is refused"
    );
    assert!(
        sim.planning.paths.get(&4).is_none(),
        "the refused order added no path"
    );
}

#[test]
fn idle_unit_with_completed_path_can_connect_to_another_path() {
    use crate::sim::command::{Command, CommandEnvelope, MegaMissionTarget};

    let (mut sim, rules, owner) = fixture();
    // Actor 1 commits a single-waypoint path and pops it, leaving an empty
    // `nodes` vec with `current.is_some()` retained in `planning.paths`.
    append(&mut sim, &rules, owner, 1, (12, 15));
    sim.substrate
        .entities
        .mission_mut(1)
        .unwrap()
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
        );
    let commit = sim.encode_plan_commit_record(owner).unwrap();
    apply(&mut sim, &rules, commit);
    assert!(sim.planning.paths[&1].nodes.is_empty());
    assert!(sim.planning.paths[&1].current.is_some());

    // Actor 2 has a fresh 3-node path; actor 1 now has no remaining waypoints
    // and must be allowed to connect onto actor 2's path.
    for cell in [(14, 15), (18, 15), (18, 19)] {
        append(&mut sim, &rules, owner, 2, cell);
    }
    let connect_record = super::encode_house_planning_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &super::HousePlanningEdit::Connect {
            actor: 1,
            target: MegaMissionTarget::Cell { x: 14, y: 15 },
        },
    )
    .expect("connect record");
    let order = [CommandEnvelope::new(
        owner,
        0,
        Command::PlanningRecord {
            record: connect_record,
        },
    )];
    assert!(
        sim.house_connect_group(&order).expect("connect").is_ok(),
        "an idle unit whose earlier path finished (nodes empty) must be allowed to join another path"
    );
}

#[test]
fn building_waypoints_accept_an_attack_planning_order() {
    let enabled = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[General]\nPhobos=yes\nBuildingWaypoints=yes\n",
    ))
    .unwrap();
    let (mut sim, _rules, owner) = fixture();
    assert_eq!(sim.substrate.allocate_stable_id(), 4);
    crate::sim::world::lifecycle_tests::insert_entity(
        &mut sim,
        4,
        crate::map::entities::EntityCategory::Structure,
    );
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Attack {
            attacker_id: 4,
            target_id: 3,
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
    assert!(
        sim.apply_command("Americans", &envelope.payload, Some(&enabled)),
        "a building planning record with an Attack order is accepted"
    );
    assert!(
        sim.planning.paths.get(&4).is_some(),
        "the Attack order added the building's path"
    );
}

#[test]
fn building_waypoints_gate_a_structure_selection() {
    let enabled = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[General]\nBuildingWaypoints=yes\n",
    ))
    .unwrap();
    let disabled = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    crate::sim::world::lifecycle_tests::insert_entity(
        &mut sim,
        1,
        crate::map::entities::EntityCategory::Structure,
    );

    assert_eq!(
        sim.planning_selection_refusal(&[1], Some(&disabled)),
        Some(crate::sim::world::planning::PlanningPressRefusal::NoBuildings)
    );
    assert_eq!(
        sim.planning_selection_refusal(&[1], Some(&enabled)),
        None,
        "BuildingWaypoints opens buildings to planning mode"
    );
    assert_eq!(
        sim.planning_selection_refusal(&[1], None),
        Some(crate::sim::world::planning::PlanningPressRefusal::NoBuildings),
        "without rules the stock refusal stays"
    );
}

#[test]
fn set_building_online_detaches_actor_from_planning_mode() {
    let enabled = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[General]\nBuildingWaypoints=yes\n\
         [BuildingTypes]\n0=GUN\n\
         [GUN]\nStrength=400\nPowered=yes\nPower=-50\n",
    ))
    .unwrap();
    let (mut sim, _rules, owner) = fixture();
    let target = 3;
    let building = 4;
    crate::sim::world::lifecycle_tests::insert_entity(
        &mut sim,
        building,
        crate::map::entities::EntityCategory::Structure,
    );
    let gun_type = sim.interner.intern("GUN");
    sim.substrate
        .entities
        .get_mut(building)
        .unwrap()
        .set_owner_for_test(owner);
    sim.substrate
        .entities
        .get_mut(building)
        .unwrap()
        .set_type_ref_for_test(gun_type);
    let _ = sim.reveal(building);
    let record = encode_planning_order_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &Command::Attack {
            attacker_id: building,
            target_id: target,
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
    assert!(sim.apply_command("Americans", &envelope.payload, Some(&enabled)));
    assert!(
        sim.planning.paths.get(&building).is_some(),
        "building has an active planning path before toggling power"
    );

    let _ = sim.apply_command(
        "Americans",
        &Command::SetBuildingOnLine {
            entity_id: building,
            on: false,
        },
        Some(&enabled),
    );
    assert!(
        sim.planning.paths.get(&building).is_none(),
        "SetBuildingOnLine must detach the building from planning mode"
    );
}

#[test]
fn unarmed_airfield_connect_respects_fix_original_bugs() {
    for fix in [false, true] {
        let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=100\nSpeed=4\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [BuildingTypes]\n0=GAAIRC\n[GAAIRC]\nStrength=1000\nUnitReload=yes\nNumberOfDocks=4\n",
        )).unwrap();
        rules.general.fix_original_bugs = fix;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        let owner = sim.interner.get("Americans").unwrap();
        let tank = sim
            .spawn_object("MTNK", "Americans", 5, 5, 0, &rules)
            .unwrap();
        let field = sim
            .spawn_object("GAAIRC", "Americans", 8, 8, 0, &rules)
            .unwrap();
        append(&mut sim, &rules, owner, tank, (12, 15));
        let record = sim
            .encode_plan_connect_record(owner, field, (12, 15))
            .unwrap();
        let command = sim
            .decode_native_command_record(&record, sim.session.tick())
            .unwrap();
        sim.apply_command("Americans", &command.payload, Some(&rules));
        assert_eq!(
            sim.planning.paths.contains_key(&field),
            !fix,
            "airfield path with fix={fix}"
        );
        assert_eq!(sim.planning.paths[&tank].nodes.len(), 1);
    }
}
