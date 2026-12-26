use super::*;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::game_entity_state::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};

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
