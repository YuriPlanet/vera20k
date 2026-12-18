use super::*;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::occupancy::OccupancyGridFixtures;
use crate::sim::pathfinding::PathGrid;
use crate::util::fixed_math::SimFixed;

fn corpus() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/locomotor_head_coordinates.json")
}

fn coord(value: &serde_json::Value) -> DriveCoord {
    DriveCoord {
        x: value[0].as_i64().unwrap() as i32,
        y: value[1].as_i64().unwrap() as i32,
        z: value[2].as_i64().unwrap() as i32,
    }
}

#[test]
fn original_head_coordinate_expressions_match_all_288_saved_cases() {
    let corpus = corpus();
    let cases = corpus["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 288);
    for case in cases {
        let input = &case["input"];
        let source = if input["operation"] == "fresh" {
            &input["current"]
        } else {
            &input["base"]
        };
        assert_eq!(
            offset_head(coord(source), input["direction"].as_u64().unwrap() as u8),
            coord(&case["output"]),
            "{input}"
        );
    }
}

#[test]
fn first_process_publishes_raw_head_and_matching_progress_for_drive_and_ship() {
    let corpus = corpus();
    for (kind, family) in [
        (LocomotorKind::Drive, "drive"),
        (LocomotorKind::Ship, "ship"),
    ] {
        let case = corpus["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| {
                let input = &case["input"];
                input["family"] == family
                    && input["operation"] == "fresh"
                    && input["name"] == "noncentered_retained_z"
                    && input["direction"] == 2
            })
            .unwrap();
        let initial = coord(&case["input"]["current"]);
        let expected = coord(&case["output"]);
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
        entity.locomotor = Some(LocomotorState::for_test_kind(kind));
        entity
            .position
            .set_sub_x_for_test(SimFixed::from_num(initial.x % 256));
        entity
            .position
            .set_sub_y_for_test(SimFixed::from_num(initial.y % 256));
        entity.position.set_z_for_test(1); // Deliberately differs from the retained raw Z.
        entity
            .position
            .set_exact_z_leptons_for_test(Some(initial.z));
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=0\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.interner = crate::sim::intern::test_interner();
        let grid = crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let id = entity.stable_id();
        sim.substrate.entities.insert(entity);
        let status = sim.substrate.entities.status_mut_for_test(id).unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        sim.substrate
            .entities
            .body_facing_mut_for_test(1)
            .unwrap()
            .snap(0x4000, 0);
        assert!(sim.set_unit_destination(
            1,
            crate::sim::components::NavTargetRef::cell(11, 8),
            &rules,
            true,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        assert!(committed_track_head(sim.substrate.entities.get(1).unwrap()).is_none());
        sim.substrate.occupancy =
            crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
        sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
            .unwrap();
        let entity = sim.substrate.entities.get(1).unwrap();
        let head = match kind {
            LocomotorKind::Drive => entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .unwrap()
                .head_to(),
            LocomotorKind::Ship => entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_ship_runtime())
                .and_then(|r| r.retained())
                .unwrap()
                .head_to(),
            _ => unreachable!(),
        };
        assert_eq!(head, Some(expected), "{kind:?}");
        assert_eq!(committed_track_head(entity), Some(expected));
        let progress = match kind {
            LocomotorKind::Drive => {
                let state = entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap();
                state.track()
            }
            LocomotorKind::Ship => {
                let state = entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_ship_runtime())
                    .and_then(|r| r.retained())
                    .unwrap();
                state.track()
            }
            _ => unreachable!(),
        };
        assert_eq!(progress.turn_index(), 18);
        assert_eq!(progress.cursor(), 0);
        assert!(!progress.reversed());
    }
}

#[test]
fn destination_change_preserves_the_committed_head() {
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let head = DriveCoord {
        x: 2389,
        y: 2201,
        z: 731,
    };
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_head_to_for_test(Some(head))
            ))
    );
    crate::sim::movement::navcom::set_destination_internal_cell(&mut entity, (13, 8), None, 0);
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .head_to(),
        Some(head)
    );
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination(),
        Some(DriveCoord::cell(13, 8, 0))
    );
    crate::sim::movement::navcom::refresh_drive_destination_coord(
        &mut entity,
        crate::sim::entity_store::HotStatus::default(),
        DriveCoord {
            x: 3109,
            y: 2201,
            z: -347,
        },
        None,
        0,
    );
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .head_to(),
        Some(head)
    );
}

#[test]
fn chained_queue_consumption_preserves_the_native_replay_reference() {
    let mut queue =
        crate::sim::components::FootPathQueue::for_test(vec![2, 3, 4], 2, Some((10, 9)));
    queue.consume(1);
    assert_eq!(queue.cursor(), 3);
    assert_eq!(queue.reference_cell(), Some((10, 9)));
}

#[test]
fn committed_head_requires_active_family_head_and_selector_independently_of_drive_valid() {
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
    let head = DriveCoord {
        x: 2389,
        y: 2201,
        z: 731,
    };
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default()
                    .with_head_to_for_test(Some(head))
                    .with_track_for_test({
                        let mut value = crate::sim::components::TrackProgress::default();
                        value.set_turn_index(18);
                        value
                    })
                    .with_track_valid_for_test(false)
            ))
    );
    assert_eq!(committed_track_head(&entity), Some(head));
    assert!(entity.locomotor.as_mut().unwrap().store_track_head(
        crate::sim::movement::track_process::TrackFamily::Drive,
        None
    ));
    assert_eq!(committed_track_head(&entity), None);
    assert!(entity.locomotor.as_mut().unwrap().store_track_head(
        crate::sim::movement::track_process::TrackFamily::Drive,
        Some(head)
    ));
    {
        let mut progress = entity
            .locomotor
            .as_mut()
            .unwrap()
            .track_progress(crate::sim::movement::track_process::TrackFamily::Drive)
            .unwrap();
        progress.set_turn_index(-1);
        assert!(entity.locomotor.as_mut().unwrap().store_track_progress(
            crate::sim::movement::track_process::TrackFamily::Drive,
            progress
        ));
    };
    assert_eq!(committed_track_head(&entity), None);
    {
        let mut progress = entity
            .locomotor
            .as_mut()
            .unwrap()
            .track_progress(crate::sim::movement::track_process::TrackFamily::Drive)
            .unwrap();
        progress.set_turn_index(18);
        assert!(entity.locomotor.as_mut().unwrap().store_track_progress(
            crate::sim::movement::track_process::TrackFamily::Drive,
            progress
        ));
    };
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
    assert_eq!(
        committed_track_head(&entity),
        None,
        "inactive Drive cannot supply a Ship head"
    );
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_ship_state_for_test(Some(
                ShipLocomotionRuntime::default()
                    .with_head_to_for_test(Some(head))
                    .with_track_for_test({
                        let mut value = crate::sim::components::TrackProgress::default();
                        value.set_turn_index(18);
                        value
                    })
            ))
    );
    assert_eq!(committed_track_head(&entity), Some(head));
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
    assert_eq!(committed_track_head(&entity), None);
}

#[test]
fn production_process_admission_uses_valid_selector_independently_of_head() {
    use crate::sim::components::TrackProgress;
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for valid in [false, true] {
            for selector in [-1, 0] {
                for nonnull_head in [false, true] {
                    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
                    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
                    entity.foot_speed.set_speed_fraction(SimFixed::lit("0.25"));
                    let track = {
                        let mut value = TrackProgress::default();
                        value.set_turn_index(selector);
                        value.set_cursor(0);
                        value
                    };
                    let head_to = nonnull_head.then_some(DriveCoord::cell(8, 7, 0));
                    if kind == LocomotorKind::Drive {
                        assert!(
                            entity
                                .locomotor
                                .as_mut()
                                .unwrap()
                                .install_drive_state_for_test(Some(
                                    DriveLocomotionRuntime::default()
                                        .with_track_for_test(track)
                                        .with_head_to_for_test(head_to)
                                        .with_track_valid_for_test(valid)
                                        .with_target_speed_fraction_for_test(SimFixed::lit("0.75"))
                                ))
                        );
                    } else {
                        assert!(
                            entity
                                .locomotor
                                .as_mut()
                                .unwrap()
                                .install_ship_state_for_test(Some(
                                    ShipLocomotionRuntime::default()
                                        .with_track_for_test(track)
                                        .with_head_to_for_test(head_to)
                                        .with_track_valid_for_test(valid)
                                        .with_target_speed_fraction_for_test(SimFixed::lit("0.75"))
                                ))
                        );
                    }
                    let mut sim = crate::sim::world::Simulation::new();
                    sim.interner = crate::sim::intern::test_interner();
                    sim.substrate.entities.insert(entity);
                    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
                    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
                    status
                        .lifecycle_mut_for_test()
                        .set_cell_marked_for_test(true);
                    sim.substrate
                        .entities
                        .mover_facts_mut_for_test(1)
                        .unwrap()
                        .set_drive_accelerates_for_test(false);
                    let grid = PathGrid::new(20, 20);
                    // A non-null head away from the owner is Is_Moving, so the
                    // fresh arm's Process_Movement runs and returns at its null
                    // destination (0x4B26D0).
                    let rules = crate::rules::ruleset::RuleSet::from_ini(
                        &crate::rules::ini_parser::IniFile::from_str(
                            "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=0\n",
                        ),
                    )
                    .unwrap();
                    sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
                        .unwrap();
                    let entity = sim.substrate.entities.get(1).unwrap();
                    assert_eq!(
                        entity.foot_speed.applied_fraction(),
                        // Drive4B0828 / Ship69FEF0 clear a fully empty mover
                        // at the common tail even after its active prefix ran.
                        // Head/selector admission remains independent; a
                        // retained head suppresses that later rest write.
                        SimFixed::lit(if !nonnull_head {
                            "0"
                        } else if valid && selector != -1 {
                            "0.75"
                        } else {
                            "0.25"
                        }),
                        "{kind:?} valid={valid} selector={selector} head={nonnull_head}"
                    );
                }
            }
        }
    }
}

#[test]
fn retained_admission_matches_native_entry_cases_without_tube_or_turn_latch() {
    use crate::sim::components::TrackProgress;
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/track_process_entry.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 144);
    let mut checked = 0;
    for row in rows {
        let input = &row["input"];
        // This production predicate owns the retained-track branch. The
        // separate tube8 and Process-latched +62 gate are not represented by it.
        if input["class_flag_62"] != 0 || input["queue_head"] == 8 {
            continue;
        }
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
        let valid = input["track_valid"].as_u64().unwrap() != 0;
        let track = {
            let mut value = TrackProgress::default();
            value.set_turn_index(input["selector"].as_i64().unwrap() as i32);
            value
        };
        if input["family"] == "drive" {
            entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_drive_state_for_test(Some(
                        DriveLocomotionRuntime::default()
                            .with_track_for_test(track)
                            .with_track_valid_for_test(valid)
                    ))
            );
        } else {
            entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_ship_state_for_test(Some(
                        ShipLocomotionRuntime::default()
                            .with_track_for_test(track)
                            .with_track_valid_for_test(valid)
                    ))
            );
        }
        assert_eq!(
            active_track_family(&entity).is_some(),
            row["prefix_eligible"].as_bool().unwrap(),
            "{input}"
        );
        assert_eq!(row["original_code_and_vtable_unchanged"], true);
        checked += 1;
    }
    assert_eq!(checked, 48);
}
