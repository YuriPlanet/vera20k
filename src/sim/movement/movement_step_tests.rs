use super::*;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity_state::GameEntity;

/// WalkLocomotionClass::ProcessMovement `0x0075BD33..0x0075BD70` executed on
/// each row's owner and head (`tools/spatial_oracle/sqrt_approx_distances.py`):
/// a head the owner stands less than 17 leptons from completes.
#[test]
fn walk_head_completion_matches_original_rows() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/sqrt_approx_distances.json",
    ))
    .unwrap();
    let rows = corpus["walk"].as_array().unwrap();
    for row in rows {
        let [owner, head] = [&row["owner"], &row["head"]]
            .map(|v| serde_json::from_value::<[i32; 3]>(v.clone()).unwrap());
        let mut entity = GameEntity::test_default(1, "E1", "Americans", 0, 0);
        entity.position.put_world_xy([owner[0], owner[1]]);
        let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Walk);
        let [x, y, z] = head;
        locomotor.set_step_head(Some(DriveCoord { x, y, z }));
        assert_eq!(
            completed_walk_head(&entity.position, &Some(locomotor), None).is_some(),
            row["expected"].as_i64().unwrap() < 17,
            "{}",
            row["name"]
        );
    }
    assert_eq!(rows.len(), 5);
}

/// Body/hull in-place turn duration = abs(delta_8bit) / ROT native frames
/// (gamemd DriveLocomotionClass::Do_Turn on the hull FacingClass at the
/// unit's rules ROT). Verified in
/// docs/research/BODY_FACING_DRIVE_LOCOMOTOR_ROT_GHIDRA_REPORT.md: for ROT=5
/// a 90° (0x40) turn is 12 frames and a 180° (0x80) turn is 25 frames — the
/// values gamemd produces, and the whole point of the frame-based model
/// (the old ms-integrated path was tick-rate-dependent and ~2× too fast).
#[test]
fn test_body_rotation_matches_native_frame_duration() {
    // Drive the in-place rotation frame by frame, returning the native-frame
    // count at which it completes (ReadyToMove with the exact target reached).
    fn frames_to_turn(from: u8, to: u8, rot: i32) -> u32 {
        let target = u16::from(to) << 8;
        let mut body_facing = crate::sim::movement::FacingClass::new(u16::from(from) << 8, rot);
        crate::sim::movement::drive_locomotion::drive_do_turn(&mut body_facing, target, 0);
        for frame in 0..1000u32 {
            match handle_vehicle_rotation(&body_facing, frame) {
                RotationResult::ReadyToMove => {
                    assert_eq!(
                        body_facing.current(frame),
                        target,
                        "rotation must land exactly on the target"
                    );
                    return frame;
                }
                RotationResult::StillRotating => {}
            }
        }
        panic!("rotation did not complete within 1000 frames");
    }

    // ROT=5 (MTNK/AMCV/HTNK/…): 0x40 = 16384/1280 = 12 frames; 0x80 = 25.
    assert_eq!(
        frames_to_turn(0x00, 0x40, 5),
        12,
        "90° at ROT=5 = 12 frames"
    );
    assert_eq!(
        frames_to_turn(0x00, 0x80, 5),
        25,
        "180° at ROT=5 = 25 frames"
    );
    // Counter-clockwise 90° (shortest arc) is the same duration.
    assert_eq!(
        frames_to_turn(0x40, 0x00, 5),
        12,
        "CCW 90° at ROT=5 = 12 frames"
    );
    // ROT=0 snaps instantly (no gradual rotation).
    assert_eq!(frames_to_turn(0x00, 0x40, 0), 0, "ROT=0 turns instantly");
    // Native signed ROT preserves the low byte: -255 is +0x0100,
    // while -1 is the non-positive rate0xFF00.
    assert_eq!(frames_to_turn(0x00, 0x40, -255), 64);
    assert_eq!(frames_to_turn(0x00, 0x40, -1), 0);
}

/// With Phobos a walker's own speed decides, not the original's fixed
/// 17 leptons (Mech: 16), on either side of it.
#[test]
fn a_current_speed_replaces_the_fixed_arrival_distance() {
    for (kind, fixed) in [(LocomotorKind::Walk, 17), (LocomotorKind::Mech, 16)] {
        for (speed, reach) in [(None, fixed), (Some(10), 10), (Some(25), 25), (Some(0), 0)] {
            for distance in 0..40 {
                let mut entity = GameEntity::test_default(1, "E1", "Americans", 0, 0);
                entity.position.put_world_xy([1000, 1000]);
                let mut locomotor = LocomotorState::for_test_kind(kind);
                locomotor.set_step_head(Some(DriveCoord {
                    x: 1000 + distance,
                    y: 1000,
                    z: 0,
                }));
                assert_eq!(
                    completed_walk_head(&entity.position, &Some(locomotor), speed).is_some(),
                    distance < reach,
                    "{kind:?} {speed:?} {distance}"
                );
            }
        }
    }
}
