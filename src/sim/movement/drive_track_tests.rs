//! Tests for drive track data validation, selection and retained projections.
//!
//! The retired detached executor tests are covered by the native cursor corpus
//! in track_process_tests::retained_cursor_and_paid_samples_match_original_drive_and_ship
//! (3,540 samples, fresh/chain selectors, all arrays, terminal budgets), its
//! residual_scalar_and_cell_identity_gate_match_original_instructions comparison,
//! and movement_step_tests' production-host budget and terminal regressions.
//! Coordinate relinking, chain callbacks and occupation are exercised by
//! track_host_tests; ground_pose_tests retain the exact-Z and snapshot routes.

use super::*;

/// Native comparison: every recorded `Can_Use_Track` answer from
/// `tools/spatial_oracle/locomotor_can_use_track.json` (Drive `0x004B4B00`,
/// Ship `0x006A4130`, executed from the retail image) against the Rust port.
/// The Ship family runs over the Drive tables VERA shares between the two
/// locomotors; a Ship-only divergence would surface here as a failed case.
#[test]
fn occupant_can_use_track_matches_native_oracle() {
    use crate::sim::components::TrackProgress;
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/locomotor_can_use_track.json",
    ))
    .unwrap();
    let mut checked = 0;
    for family in ["drive", "ship"] {
        for case in corpus[family].as_array().unwrap() {
            let track = TrackProgress::for_test(
                case["turn"].as_i64().unwrap() as i32,
                case["cursor"].as_i64().unwrap() as i32,
                case["reversed"].as_bool().unwrap(),
                0,
            );
            let head = match case["head"].as_i64().unwrap() {
                -1 => None,
                head => Some(head as u8),
            };
            let expected = case["answer"].as_i64().unwrap() != 0;
            assert_eq!(
                occupant_can_use_track(&track, head),
                expected,
                "{family} case {case}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 6400 + 5920);
}

#[test]
fn raw_track_3_is_north_to_ne_curve() {
    let points = raw_track_points(3);
    assert_eq!(points.len(), 54);
    // Phase 1 (0-13): straight north, x=-256, face=0
    for (i, point) in points.iter().enumerate().take(14) {
        assert_eq!(point.x, -256, "Track3 phase1 point {} x", i);
        assert_eq!(point.facing, 0, "Track3 phase1 point {} face", i);
    }
    // Entry index is 12: vehicle starts here
    assert_eq!(points[12].y, 373);
    // Phase 2 (14-36): turning — face increases from 1 toward 31
    assert_eq!(points[14].facing, 1, "first turn point");
    assert_eq!(points[36].facing, 31, "last turn point before jump");
    // Jump index 37: face reaches 32 (NE), cell transition
    assert_eq!(points[37].facing, 32, "jump point faces NE");
    assert_eq!(points[37].x, -136);
    assert_eq!(points[37].y, 136);
    // Phase 3 (37-53): straight NE exit, face=32
    for (i, point) in points.iter().enumerate().take(54).skip(37) {
        assert_eq!(point.facing, 32, "Track3 phase3 point {} face", i);
    }
    // Final point near origin (sentinel removed, last real point is index 53)
    assert_eq!(points[53].x, -8);
    assert_eq!(points[53].y, 8);
}

// ---------------------------------------------------------------------------
// select_drive_track tests
// ---------------------------------------------------------------------------

#[test]
fn select_drive_track_null_track_returns_none() {
    // Facing N (0), moving SE (96) → entry 3: normal_track=0 (null).
    // Too sharp a turn — should return None.
    let sel = select_drive_track(0, 96, false);
    assert!(sel.is_none(), "135° turn should return None (null track)");
}

// ---------------------------------------------------------------------------
// GSI-06.13 — the path-window selection basis, through the fresh owners
// ---------------------------------------------------------------------------

/// Facing bytes used by the fixtures. `0x00`=N, `0x40`=E, `0x80`=S, `0xC0`=W.
const FACE_E: u8 = 0x40;
const FACE_S: u8 = 0x80;
const FACE_W: u8 = 0xC0;
/// Direction octants (`util::direction::DIRECTION_DELTAS` order).
const DIR_E: u8 = 2;
const DIR_S: u8 = 4;
const DIR_SW: u8 = 5;

#[test]
fn fresh_heading_gate_and_facing_setter_match_original_native_rows() {
    use crate::sim::movement::track_fresh::fresh_heading_ready;
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/drive_fresh_turn.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 120);
    let mut sub_byte_refusals = 0;
    for row in rows {
        let input = &row["input"];
        let initial = input["initial"].as_u64().unwrap() as u16;
        let direction = input["direction"].as_u64().unwrap() as u8;
        let call = &row["calls"][0];
        let refused = !fresh_heading_ready(initial, direction);
        assert_eq!(refused, call["boundary"] == "turn_then_return", "{input}");
        if refused && initial >> 8 == u16::from(direction) << 5 {
            sub_byte_refusals += 1;
        }
        let rate = input["rate"].as_i64().unwrap();
        if rate < 0 {
            // A supplied raw negative Facing rate is not produced by SetROT.
            continue;
        }
        let mut facing =
            crate::sim::movement::facing_class::FacingClass::new(initial, (rate >> 8) as u8);
        if refused {
            facing.set(u16::from(direction) << 13, 2);
        }
        for call in row["calls"].as_array().unwrap() {
            assert_eq!(
                u64::from(facing.current(call["frame"].as_u64().unwrap() as u32)),
                call["sampled_after"].as_u64().unwrap(),
                "{input}"
            );
        }
    }
    assert_eq!(sub_byte_refusals, 10);
}

/// A fresh selection from the cell centre (128,128) as Process_Movement makes
/// it: the turn table entry, its turns flag (two path nodes) and the head
/// reached by one `offset_head` per node.
struct Fresh {
    turn_index: usize,
    turn: &'static TurnTrack,
    two_node: bool,
    head: crate::sim::components::DriveCoord,
}

fn fresh(from: u8, to: u8) -> Fresh {
    let offset = super::super::track_head::offset_head;
    let turn_index = fresh_turn_index(from, to);
    let turn = &TURN_TRACKS[turn_index];
    let two_node = turn.flags & TURN_TRACK_TURNS_FLAG != 0;
    let centre = crate::sim::components::DriveCoord {
        x: 128,
        y: 128,
        z: 0,
    };
    let first = offset(centre, from);
    Fresh {
        turn_index,
        turn,
        two_node,
        head: if two_node { offset(first, to) } else { first },
    }
}

fn head_cell(fresh: &Fresh) -> (i32, i32) {
    (fresh.head.x.div_euclid(256), fresh.head.y.div_euclid(256))
}

/// Fixture A. Path E then S: gamemd indexes `to + from * 8` = 4 + 16 = 20,
/// whose flags carry the turns bit, so the curve spans two cells and reserves
/// (1,1), not the straight-east entry 18 with a one-cell head.
#[test]
fn gsi_06_13_path_window_indexes_from_the_two_leading_path_directions() {
    let f = fresh(DIR_E, DIR_S);
    assert_eq!(f.turn_index, 20, "E->S turn table entry");
    assert_eq!(f.turn.normal_track, 4, "90 degree curve");
    assert_eq!(f.turn.flags, 11);
    assert_eq!(f.turn.target_facing, FACE_S);
    assert_eq!(
        head_cell(&f),
        (1, 1),
        "the reserved head is the two-cell endpoint"
    );
    assert!(f.two_node, "turning curve consumes two path nodes");
}

/// Fixture C. Entry 21 (E->SW) is a null curve, so gamemd falls back to
/// `from * 9` = 18: a straight run along the head node's direction, one node,
/// head (1,0).
#[test]
fn gsi_06_13_null_curve_falls_back_to_head_node_direction_not_body_facing() {
    assert_eq!(TURN_TRACKS[21].normal_track, 0);
    let f = fresh(DIR_E, DIR_SW);
    assert_eq!(f.turn_index, 18, "E*9 straight entry");
    assert_eq!(f.turn.normal_track, 1);
    assert_eq!(f.turn.target_facing, FACE_E);
    assert_eq!(head_cell(&f), (1, 0));
    assert!(!f.two_node);
}

/// The last step of a path has no successor: Process_Movement normalises the
/// `-1` terminator to `to := from` (track_fresh), giving the straight entry.
#[test]
fn gsi_06_13_last_step_normalises_to_the_straight_entry() {
    let f = fresh(DIR_E, DIR_E);
    assert_eq!(f.turn_index, 18);
    assert!(!f.two_node);
    assert_eq!(head_cell(&f), (1, 0));
}

/// The exact-facing precondition: the body facing must equal
/// `direction << 13` with zero tolerance.
#[test]
fn gsi_06_13_body_off_the_head_octant_turns_before_any_selection() {
    use crate::sim::movement::track_fresh::fresh_heading_ready;
    assert!(!fresh_heading_ready(u16::from(FACE_W) << 8, DIR_E));
    assert!(!fresh_heading_ready((u16::from(FACE_E) << 8) + 1, DIR_E));
    assert!(fresh_heading_ready(u16::from(FACE_E) << 8, DIR_E));
}
