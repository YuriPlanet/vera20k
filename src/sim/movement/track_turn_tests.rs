//! Bounded comparisons with original gamemd entry and turn-latch execution.
//! The corpus metadata records callback substitutions.
//! The 120 sampler rows establish the latch transition, including the state
//! visible before reason0. Supplied callback mutations are not Rust world
//! parity: this production corridor has no callback-observation seam yet.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::components::{DriveCoord, NavTargetRef, TrackProgress};
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::PerCellReason;
use crate::sim::movement::facing_class::FacingClass;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::occupancy::OccupancyGridFixtures;
use crate::sim::pathfinding::PathGrid;
use crate::sim::snapshot::GameSnapshot;
use crate::util::save_codec;
use serde_json::{Value, json};

fn turn_cases() -> Vec<Value> {
    serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/track_turn_latch.json",
    ))
    .expect("original Drive/Ship Process turn corpus")
}

fn integer(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("signed corpus integer")).unwrap()
}

fn bit(value: &Value) -> bool {
    match integer(value) {
        0 => false,
        1 => true,
        other => panic!("non-boolean native byte {other}"),
    }
}

fn family(input: &Value) -> LocomotorKind {
    match input["family"].as_str().unwrap() {
        "drive" => LocomotorKind::Drive,
        "ship" => LocomotorKind::Ship,
        other => panic!("unexpected native family {other}"),
    }
}

fn retained(entity: &GameEntity, kind: LocomotorKind) -> (bool, bool, TrackProgress) {
    match kind {
        LocomotorKind::Drive => {
            let state = entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .unwrap();
            (state.track_valid(), state.turn_latched(), state.track())
        }
        LocomotorKind::Ship => {
            let state = entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_ship_runtime())
                .and_then(|r| r.retained())
                .unwrap();
            (state.track_valid(), state.turn_latched(), state.track())
        }
        _ => unreachable!(),
    }
}

fn set_retained(
    entity: &mut GameEntity,
    kind: LocomotorKind,
    valid: bool,
    latch: bool,
    track: TrackProgress,
) {
    match kind {
        LocomotorKind::Drive => {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.store_track_valid(
                crate::sim::movement::track_process::TrackFamily::Drive,
                valid
            ));
            assert!(state.store_track_turn_latched(
                crate::sim::movement::track_process::TrackFamily::Drive,
                latch
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Drive,
                track
            ));
        }
        LocomotorKind::Ship => {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.store_track_valid(
                crate::sim::movement::track_process::TrackFamily::Ship,
                valid
            ));
            assert!(state.store_track_turn_latched(
                crate::sim::movement::track_process::TrackFamily::Ship,
                latch
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Ship,
                track
            ));
        }
        _ => unreachable!(),
    }
}

fn fixture(kind: LocomotorKind) -> Simulation {
    let mut sim = Simulation::with_seed(0);
    let mut entity = GameEntity::test_default(1, "TURN", "Americans", 8, 8);
    entity.set_type_ref_for_test(sim.intern("TURN"));
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
    match kind {
        LocomotorKind::Drive => assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .install_drive_state_for_test(Some(DriveLocomotionRuntime::default()))
        ),
        LocomotorKind::Ship => assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .install_ship_state_for_test(Some(ShipLocomotionRuntime::default()))
        ),
        _ => unreachable!(),
    }
    sim.substrate.entities.insert(entity);
    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    sim.substrate.occupancy =
        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
    sim
}

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TURN\n[TURN]\nTurret=yes\nSpeed=0\nAccelerates=no\n",
    ))
    .unwrap()
}

fn event<'a>(case: &'a Value, name: &str) -> Option<&'a Value> {
    case["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["event"] == name)
}

#[test]
fn retained_sampler_matches_all_120_native_sampler_rows_before_external_callback() {
    let cases = turn_cases();
    assert_eq!(cases.len(), 136);
    let mut sampled = 0;
    let mut callbacks = 0;
    let mut bypassed = 0;
    for (index, case) in cases.iter().enumerate() {
        let Some(native_sample) = event(case, "sample_return") else {
            assert_eq!(case["boundary"], "active_track_dispatch", "row {index}");
            bypassed += 1;
            continue;
        };
        sampled += 1;
        let mut latch = bit(&case["before"]["latch"]);
        let completed = sample(&mut latch, bit(&native_sample["value"]));
        let callback = event(case, "completion_callback");
        assert_eq!(
            completed,
            callback.is_some(),
            "sampler {index}: {}",
            case["input"]
        );
        if let Some(callback) = callback {
            callbacks += 1;
            assert_eq!(integer(&callback["reason"]), 0, "row {index}");
            assert_eq!(
                latch,
                bit(&callback["state"]["latch"]),
                "pre-callback row {index}"
            );
            assert!(!latch, "native clears +62 before reason0 callback");
        } else {
            assert_eq!(latch, bit(&case["after"]["latch"]), "row {index}");
        }
    }
    assert_eq!((sampled, callbacks, bypassed), (120, 50, 16));
}

#[test]
fn live_facing_sampler_matches_108_representable_native_rows() {
    let mut compared = 0;
    let mut unsupported_profiles = 0;
    for (index, case) in turn_cases().iter().enumerate() {
        let Some(native_sample) = event(case, "sample_return") else {
            continue;
        };
        let profile = &case["profile"];
        // Current FacingClass uses an unsigned rate and None means no timer.
        // Native signed negative rate and paused start=-1 need a separate
        // primitive migration; do not reinterpret these profiles to make parity.
        if integer(&profile["rate"]) < 0 || integer(&profile["start"]) == -1 {
            unsupported_profiles += 1;
            continue;
        }
        let facing: FacingClass = serde_json::from_value(json!({
            "current": 0,
            "prev": profile.get("desired").and_then(Value::as_u64).unwrap_or(8192),
            "start_frame": profile["start"],
            "duration_frames": profile["duration"],
            "rot_per_frame": profile["rate"],
        }))
        .unwrap();
        let frame = u32::try_from(profile["frame"].as_u64().unwrap()).unwrap();
        assert_eq!(
            facing.is_rotating(frame),
            bit(&native_sample["value"]),
            "native sampler row {index}"
        );
        compared += 1;
    }
    assert_eq!((compared, unsupported_profiles), (108, 12));
}

fn setup_turn(sim: &mut Simulation, kind: LocomotorKind, live: bool, latch: bool, active: bool) {
    sim.session
        .set_binary_frame_for_test(if live { 101 } else { 132 });
    let (entity, body_facing) = sim.substrate.entities.get_mut_with_body_facing(1).unwrap();
    let mut facing = FacingClass::new(0, 1);
    facing.set(0x2000, 100);
    assert_eq!(facing.is_rotating(sim.session.binary_frame()), live);
    *body_facing = facing;
    set_retained(
        entity,
        kind,
        active,
        latch,
        TrackProgress::for_test(
            if active { 0 } else { -1 },
            0,
            false,
            if active { 0 } else { 4 },
        ),
    );
    if active {
        let head = Some(DriveCoord {
            x: 8 * 256 + 128,
            y: 7 * 256 + 128,
            z: 0,
        });
        match kind {
            LocomotorKind::Drive => assert!(entity.locomotor.as_mut().unwrap().store_track_head(
                crate::sim::movement::track_process::TrackFamily::Drive,
                head
            )),
            LocomotorKind::Ship => assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .store_track_head(crate::sim::movement::track_process::TrackFamily::Ship, head)
            ),
            _ => unreachable!(),
        }
    }
}

#[test]
fn actual_turn_completion_reason_zero_does_not_promote_queued_mission() {
    let rules = rules();
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut sim = fixture(kind);
        setup_turn(&mut sim, kind, false, true, false);
        sim.substrate
            .entities
            .mission_mut_for_test(1)
            .unwrap()
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Move),
                suspended: MissionId::NONE,
                queued: MissionId::from_known(MissionType::Unload),
                movement_bypass_latch: 0,
                handler_state: 4,
                mission_start_frame: 3,
                ai_counter: 11,
                dispatch_timer: MissionDispatchTimer::from_raw(3, 90),
            });
        let before = sim.substrate.entities.mission(1).unwrap();
        sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
            .unwrap();
        assert!(!retained(sim.substrate.entities.get(1).unwrap(), kind).1);
        assert_eq!(sim.substrate.entities.mission(1).unwrap(), before);
        // Positive control: the same receiver with arrival reason2 must
        // promote this fixture, without dispatching the new mission handler.
        sim.unit_per_cell_process(
            1,
            PerCellReason::Arrival,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let mission = sim.substrate.entities.mission(1).unwrap();
        assert_eq!(mission.current().known(), Some(MissionType::Unload));
        assert_eq!(mission.queued(), MissionId::NONE);
        assert_eq!(mission.handler_state(), 0);
        assert_eq!(mission.ai_counter(), 0);
    }
}

#[test]
fn actual_process_exact_destination_bypasses_sampler_for_guard_but_not_move() {
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for mission in [MissionType::Guard, MissionType::Move] {
            let mut sim = fixture(kind);
            setup_turn(&mut sim, kind, true, false, false);
            let entity = sim.substrate.entities.get_mut(1).unwrap();
            let destination = Some(super::super::ground_pose::position_world_coord(
                &entity.position,
            ));
            match kind {
                LocomotorKind::Drive => {
                    assert!(entity.locomotor.as_mut().unwrap().store_track_destination(
                        crate::sim::movement::track_process::TrackFamily::Drive,
                        destination
                    ))
                }
                LocomotorKind::Ship => {
                    assert!(entity.locomotor.as_mut().unwrap().store_track_destination(
                        crate::sim::movement::track_process::TrackFamily::Ship,
                        destination
                    ))
                }
                _ => unreachable!(),
            }
            sim.substrate
                .entities
                .mission_mut_for_test(1)
                .unwrap()
                .apply_test_fixture(MissionTestFixture {
                    current: MissionId::from_known(mission),
                    suspended: MissionId::NONE,
                    queued: MissionId::NONE,
                    movement_bypass_latch: 0,
                    handler_state: 0,
                    mission_start_frame: 0,
                    ai_counter: 0,
                    dispatch_timer: MissionDispatchTimer::from_raw(0, 0),
                });
            sim.process_ground_locomotor_for_test(1, None, None, None)
                .unwrap();
            assert_eq!(
                retained(sim.substrate.entities.get(1).unwrap(), kind).1,
                mission == MissionType::Move,
                "{kind:?} {mission:?}"
            );
        }
    }
}

#[test]
fn both_family_latches_survive_serde_snapshot_and_change_current_hash() {
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut sim = fixture(kind);
        setup_turn(&mut sim, kind, false, false, false);
        let unlatched_hash = sim.state_hash();
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        let (valid, _, track) = retained(entity, kind);
        set_retained(entity, kind, valid, true, track);
        match kind {
            LocomotorKind::Drive => {
                let state = entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap();
                let restored: DriveLocomotionRuntime =
                    save_codec::deserialize(&save_codec::serialize(state).unwrap()).unwrap();
                assert_eq!(&restored, state);
            }
            LocomotorKind::Ship => {
                let state = entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_ship_runtime())
                    .and_then(|r| r.retained())
                    .unwrap();
                let restored: ShipLocomotionRuntime =
                    save_codec::deserialize(&save_codec::serialize(state).unwrap()).unwrap();
                assert_eq!(&restored, state);
            }
            _ => unreachable!(),
        }
        let latched_hash = sim.state_hash();
        assert_ne!(
            latched_hash, unlatched_hash,
            "{kind:?} latch is deterministic state"
        );
        let bytes = GameSnapshot::save(&sim, 1, 2, "turn latch", 3);
        let restored = GameSnapshot::load(&bytes).unwrap().sim;
        let before = sim.substrate.entities.get(1).unwrap();
        let after = restored.substrate.entities.get(1).unwrap();
        assert_eq!(
            after
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .cloned(),
            before
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .cloned()
        );
        assert_eq!(
            after
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_ship_runtime())
                .and_then(|r| r.retained())
                .cloned(),
            before
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_ship_runtime())
                .and_then(|r| r.retained())
                .cloned()
        );
        assert_eq!(
            restored.substrate.entities.body_facing(1),
            sim.substrate.entities.body_facing(1)
        );
        assert_eq!(restored.state_hash(), latched_hash);
    }
}

#[test]
fn ordinary_fresh_turn_and_drive_refusal_reach_entry_without_running_speed() {
    use crate::sim::components::FootPathQueue;
    use crate::util::fixed_math::SimFixed;

    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/track_outer_entry_continuation.json",
    ))
    .unwrap();

    // The composed native outer/entry witness separates this reached fresh
    // return from the live-rotation Process return tested below. AL is ignored;
    // invalid descriptor/ordinary queue clears residual before the speed prefix.
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TURN\n[TURN]\nStrength=100\nSpeed=6\nAccelerates=no\n",
    ))
    .unwrap();
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for refused in [false, true] {
            // The native rows compose no Ship refusal; do not invent one.
            if refused && kind == LocomotorKind::Ship {
                continue;
            }
            for residual in [14, -2] {
                let mut sim = fixture(kind);
                let grid = crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
                sim.substrate
                    .entities
                    .mover_facts_mut_for_test(1)
                    .unwrap()
                    .set_drive_accelerates_for_test(false);
                let (entity, body_facing) =
                    sim.substrate.entities.get_mut_with_body_facing(1).unwrap();
                entity.set_category_for_test(crate::map::entities::EntityCategory::Unit);
                // Facing the path's east octant, the refused mover reaches
                // Can_Enter_Cell; facing north, the other turns first.
                *body_facing = FacingClass::new(if refused { 0x4000 } else { 0 }, 0);
                entity.foot_speed.set_speed_fraction(SimFixed::lit("0.25"));
                let speed_before = entity.foot_speed.clone();
                entity
                    .navigation
                    .set_nav_com_for_test(Some(NavTargetRef::cell(10, 8)));
                entity
                    .navigation
                    .set_path_replay_for_test(FootPathQueue::for_test(vec![2, 2], 0, Some((8, 8))));
                set_retained(entity, kind, false, false, {
                    let mut value = TrackProgress::default();
                    value.set_residual(residual);
                    value
                });
                super::super::navcom::set_destination_internal_cell(
                    entity,
                    (10, 8),
                    None,
                    0,
                    crate::sim::entity_store::ParasiteFacts::default(),
                );
                let target_fraction = SimFixed::lit("0.375");
                match kind {
                    LocomotorKind::Drive => {
                        assert!(
                            entity
                                .locomotor
                                .as_mut()
                                .unwrap()
                                .store_track_target_fraction(
                                    crate::sim::movement::track_process::TrackFamily::Drive,
                                    target_fraction
                                )
                        );
                    }
                    LocomotorKind::Ship => {
                        assert!(
                            entity
                                .locomotor
                                .as_mut()
                                .unwrap()
                                .store_track_target_fraction(
                                    crate::sim::movement::track_process::TrackFamily::Ship,
                                    target_fraction
                                )
                        );
                    }
                    _ => unreachable!(),
                }
                let before = super::super::ground_pose::position_world_coord(&entity.position);
                if refused {
                    // A live vehicle in the head cell's object list.
                    let mut blocker = GameEntity::test_default(99, "TURN", "Americans", 9, 8);
                    blocker.set_type_ref_for_test(sim.intern("TURN"));
                    blocker.set_owner_for_test(sim.intern("Americans"));
                    sim.substrate.entities.insert(blocker);
                    let status = sim.substrate.entities.status_mut_for_test(99).unwrap();
                    status
                        .lifecycle_mut_for_test()
                        .set_object_alive_for_test(true);
                    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
                    status
                        .lifecycle_mut_for_test()
                        .set_cell_marked_for_test(true);
                    sim.substrate.occupancy =
                        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
                }
                let stats = sim
                    .process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
                    .unwrap();
                let entity = sim.substrate.entities.get(1).unwrap();
                let (valid, _, track) = retained(entity, kind);
                assert_eq!(stats.moved_steps, 0, "{kind:?} refused={refused}");
                assert!(!valid);
                assert_eq!(track.turn_index(), -1);
                let native_rows: Vec<_> = native["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|row| {
                        let input = &row["input"];
                        family(input) == kind
                            && integer(&input["residual"]) == residual
                            && integer(&input["valid"]) == 0
                            && integer(&input["selector"]) == -1
                            && integer(&input["queue_head"]) == 2
                            && integer(&input["latch"]) == 0
                            && integer(&input["turret"]) == 0
                            && integer(&input["alive"]) == 1
                            && integer(&input["output"]) == 0
                    })
                    .collect();
                assert_eq!(native_rows.len(), 2, "both native fresh AL returns");
                for native in native_rows {
                    assert_eq!(native["track_called"], true);
                    assert_eq!(native["prefix_eligible"], false);
                    assert_eq!(
                        track.residual(),
                        integer(&native["after"]["residual"]),
                        "{kind:?} refused={refused} before={residual}"
                    );
                }
                assert_eq!(entity.foot_speed, speed_before);
                let retained_fraction = match kind {
                    LocomotorKind::Drive => entity
                        .locomotor
                        .as_ref()
                        .and_then(|l| l.selected_drive_runtime())
                        .and_then(|r| r.retained())
                        .unwrap()
                        .target_speed_fraction(),
                    LocomotorKind::Ship => entity
                        .locomotor
                        .as_ref()
                        .and_then(|l| l.selected_ship_runtime())
                        .and_then(|r| r.retained())
                        .unwrap()
                        .target_speed_fraction(),
                    _ => unreachable!(),
                };
                assert_eq!(retained_fraction, target_fraction);
                assert_eq!(
                    super::super::ground_pose::position_world_coord(&entity.position),
                    before,
                );
                assert_eq!(
                    sim.substrate.raw_cell_occupation.ground_bits(9, 8) & 0x20,
                    0
                );
                if !refused {
                    assert_eq!(
                        sim.substrate.entities.body_facing(1).unwrap().destination(),
                        0x4000
                    );
                    assert_eq!(
                        entity.navigation.path_replay().remaining_directions(),
                        &[2, 2]
                    );
                }
            }
        }
    }
}

#[test]
fn live_rotation_returns_before_fresh_selection_with_a_queued_path_and_no_display_target() {
    use crate::sim::components::FootPathQueue;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TURN\n[TURN]\nSpeed=6\nAccelerates=no\n",
    ))
    .unwrap();
    let grid = PathGrid::new(20, 20);
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut sim = fixture(kind);
        setup_turn(&mut sim, kind, true, false, false);
        let cells = (0..20)
            .flat_map(|ry| {
                (0..20).map(move |rx| {
                    let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
                    if (rx, ry) == (8, 8) {
                        cell.slope_type = 5;
                    }
                    cell
                })
            })
            .collect();
        sim.map.resolved_terrain =
            Some(crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(20, 20, cells));
        assert_eq!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(8, 8)
                .unwrap()
                .slope_type,
            5
        );
        let (entity, body_facing) = sim.substrate.entities.get_mut_with_body_facing(1).unwrap();
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .active_slope_transition_mut()
            .unwrap()
            .snap(2, 100);
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(8, 7)));
        entity
            .navigation
            .set_path_replay_for_test(FootPathQueue::for_test(vec![0, 0], 0, Some((8, 8))));
        let before_position = super::super::ground_pose::position_world_coord(&entity.position);
        let before_facing = serde_json::to_value(*body_facing).unwrap();
        let before_queue = entity.navigation.path_replay().clone();
        let before_track = retained(entity, kind).2;
        sim.substrate
            .entities
            .mover_facts_mut_for_test(1)
            .unwrap()
            .set_drive_accelerates_for_test(false);
        let stats = sim
            .process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
            .unwrap();
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            stats.movers_total, 0,
            "{kind:?}: no movement preparation during live turn"
        );
        assert_eq!(
            super::super::ground_pose::position_world_coord(&entity.position),
            before_position
        );
        assert_eq!(
            serde_json::to_value(sim.substrate.entities.body_facing(1).unwrap()).unwrap(),
            before_facing
        );
        assert_eq!(entity.navigation.path_replay().clone(), before_queue);
        assert_eq!(retained(entity, kind), (false, true, before_track));
        assert_eq!(
            super::super::slope_transition::state_for_entity(entity)
                .unwrap()
                .hash_fields(),
            (2, 5, 101, 3),
            "{kind:?}: slope prelude must run before the live-turn return"
        );
        sim.session.set_binary_frame_for_test(102);
        sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
            .unwrap();
        let slope = super::super::slope_transition::state_for_entity(
            sim.substrate.entities.get(1).unwrap(),
        )
        .unwrap();
        assert_eq!(slope.hash_fields(), (2, 5, 101, 3));
        assert_eq!(
            slope.remaining(102),
            2,
            "equal slope must not restart its timer"
        );
    }
}
