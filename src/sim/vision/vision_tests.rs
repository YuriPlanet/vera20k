//! Tests for the fog/shroud visibility system.

use super::*;
use crate::sim::intern;

// -- Flat grid unit tests --

#[test]
fn elevation_truncates_each_operation_before_the_sight_walk() {
    for (steps, radius) in [
        (0, 5),
        (1, 5),
        (2, 5),
        (3, 6),
        (4, 6),
        (6, 7),
        (8, 8),
        (10, 10),
    ] {
        assert_eq!(elevated_sight(5, steps, false), radius, "{steps} steps");
    }
    // The source retains the raw radius even when the map caps the walk.
    assert_eq!(elevated_sight(10, 2, false), 11);
    assert_eq!(elevated_sight(5, 2, true), 6);
    assert_eq!(elevated_sight(5, 16, false), 13);
    let max = i128::from(i32::MAX);
    assert_eq!(
        elevated_sight(i32::MAX, i32::MAX, false),
        (max * (100 + 10 * max) / 100) as i32
    );
}

#[test]
fn owner_visibility_ground_bits_outlive_the_sight_that_set_them() {
    let mut vis = OwnerVisibility::new(2, 2);
    assert_eq!(vis.ground_flags_raw()[3], 0);
    vis.mark_visible(1, 1);
    vis.mark_visible(1, 1);
    assert_eq!(vis.ground_flags_raw()[3], 0x18);

    vis.clear_all_visible();

    assert_eq!(vis.ground_flags_raw()[3], 0x18);
    assert_eq!(vis.ground_flags_raw()[0], 0, "an unseen cell keeps none");
    assert!(!vis.is_visible(1, 1));
    assert!(
        vis.is_revealed(1, 1),
        "clearing sight never clears exploration"
    );
}

#[test]
fn shroud_current_sight_timer_gate_matches_original_signed_frame_cases() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/shroud_current_sight.json",
    ))
    .unwrap();
    let cases = corpus["timer_cases"].as_array().unwrap();
    assert_eq!(cases.len(), 9);
    for case in cases {
        let timer = crate::sim::timer::CdTimer::from_raw(
            case["start"].as_i64().unwrap() as i32,
            case["duration"].as_i64().unwrap() as i32,
        );
        assert_eq!(
            timer.expired(case["frame"].as_i64().unwrap() as i32),
            case["due"].as_bool().unwrap(),
            "{case}"
        );
    }
}

#[test]
fn ares_sight_limits_rings_and_checks_levels_toward_the_viewer() {
    let config = VisionConfig {
        ares: true,
        ..VisionConfig::default()
    };
    let mut cells = Vec::new();
    config.extend_area_cells(&mut cells, (260, 260), u16::MAX, 0, None, (522, 522));
    assert_eq!(cells.len(), 175789);
    assert!(cells.contains(&(4, 260)));
    assert!(!cells.contains(&(3, 260)));
    let (outer, inner) = moving_sight_border(i32::MAX, true);
    ares_border_into((260, 260, 0), outer, inner, &mut cells);
    assert!(cells.contains(&(4, 260)));
    assert!(cells.contains(&(7, 260)));
    assert!(!cells.contains(&(8, 260)));
    assert!(!cells.contains(&(3, 260)));
    assert_eq!(moving_sight_border(i32::MIN, true), (3, -3));
    let mut levels = vec![0; 80 * 80];
    levels[42 * 80 + 71] = 4;
    cells.clear();
    config.extend_area_cells(
        &mut cells,
        (40, 40),
        30,
        0,
        Some(CellLevels::Plane(&levels)),
        (80, 80),
    );
    assert!(!cells.contains(&(70, 40)));
    assert!(cells.contains(&(69, 40)));
    assert!(cells.contains(&(10, 40)));
    let outline = VisionConfig {
        ares: true,
        reveal_by_height: false,
        ..VisionConfig::default()
    }
    .with_outline(true);
    cells.clear();
    outline.extend_area_cells(&mut cells, (40, 40), 30, 0, None, (80, 80));
    assert!(cells.contains(&(70, 40)));
    assert!(cells.contains(&(67, 40)));
    assert!(!cells.contains(&(66, 40)));
    assert!(!cells.contains(&(40, 40)));
    // A height check must consider the centre even on an incremental pass.
    cells.clear();
    config
        .with_outline(true)
        .extend_area_cells(&mut cells, (40, 40), 30, 0, None, (80, 80));
    assert!(cells.contains(&(40, 40)));

    let mut fog = FogState::new(80, 80);
    let owner = intern::test_intern("Americans");
    for ares in [false, true, false] {
        fog.refresh_sight_border(owner, (40, 40, 0), 30, 27, ares, None);
        assert_eq!(fog.last_border_cells().contains(&(70, 40)), ares);
        assert!(!fog.last_border_cells().contains(&(40, 40)));
    }
}

/// A border's bounds from the rings' extents are its cells' bounds, whether
/// or not they wrap round the coordinates, and a reused list holds only the
/// latest border's cells, in spiral order.
#[test]
fn sight_border_bounds_are_the_bounds_of_its_cells() {
    let mut cells = vec![(7, 7); 400];
    let origins = [
        (0, 0),
        (4, 9),
        (40, 3),
        (40, 40),
        (100, 200),
        (32_760, 32_762),
        (32_767, 0),
        (32_768, 65_535),
        (65_535, 65_535),
    ];
    for (x, y) in origins {
        for z in [-2_000, 0, 1_000] {
            for radius in -1..=13 {
                for inner in -1..=9 {
                    let last = radius.clamp(3, 11) as usize;
                    let start = if inner <= 0 {
                        0
                    } else {
                        REVEAL_RING_SIZES[inner.min(8) as usize - 1]
                    };
                    if start > REVEAL_RING_SIZES[last] {
                        // The spiral has no such slice.
                        continue;
                    }
                    let origin = (x, y, z);
                    let bounds = sight_border_into(origin, radius, inner, &mut cells);
                    let center = height_shifted_cell_origin(origin);
                    let center = (center.0 as i16, center.1 as i16);
                    let expected: Vec<(u16, u16)> = REVEAL_SPIRAL[start..REVEAL_RING_SIZES[last]]
                        .iter()
                        .map(|&(dx, dy)| {
                            (
                                center.0.wrapping_add(i16::from(dx)) as u16,
                                center.1.wrapping_add(i16::from(dy)) as u16,
                            )
                        })
                        .collect();
                    assert_eq!(cells, expected, "{origin:?} {radius} {inner}");
                    assert_eq!(
                        bounds,
                        CellBounds::of(&cells),
                        "{origin:?} {radius} {inner}"
                    );
                }
            }
        }
    }
}

/// Consume the executed561910 table, including the radius11 border tail.
/// Ring membership alone cannot establish native order or numeric identity.
#[test]
fn reveal_spiral_and_border_match_original_startup_table() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/procedural_drawing_oracle/shroud_frontier.json",
    ))
    .unwrap();
    let native = &corpus["spiral"];
    assert!(
        corpus["inputs"]["startup"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry.as_str() == Some("00561910"))
    );
    assert_eq!(
        serde_json::json!(super::REVEAL_RING_SIZES),
        native["counts"]
    );
    assert_eq!(super::REVEAL_SPIRAL.len(), 369);
    let pairs: Vec<[i8; 2]> = super::REVEAL_SPIRAL.iter().map(|&(x, y)| [x, y]).collect();
    assert_eq!(serde_json::json!(pairs), native["pairs"]);
    // Zero-height whole-disc output must use this same ordered owner. Offset
    // translation is fixture input construction; expected offsets are native.
    for radius in [3_usize, 9, 11] {
        let actual: Vec<[i32; 2]> = super::sight_border_cells((32, 32, 0), radius as i32, 0)
            .into_iter()
            .map(|(x, y)| [i32::from(x) - 32, i32::from(y) - 32])
            .collect();
        let count = native["counts"][radius].as_u64().unwrap() as usize;
        assert_eq!(
            serde_json::json!(actual),
            serde_json::json!(&native["pairs"].as_array().unwrap()[..count])
        );
    }
}

#[test]
fn spatial_picture_replaces_bootstrap_sight_and_drops_previous_interest() {
    let viewer = intern::test_intern("Preview");
    let mut fog = FogState::new(8, 8);
    fog.ensure_viewer(viewer);
    fog.by_owner.get_mut(&viewer).unwrap().mark_visible(7, 7);
    fog.reset_spatial_picture(viewer);
    assert!(!fog.is_cell_revealed(viewer, 7, 7));
    let first = [(1, 1, true), (2, 1, false)];
    fog.update_spatial_picture(viewer, &[], &first);
    assert!(fog.is_cell_visible(viewer, 1, 1));
    assert!(fog.is_cell_revealed(viewer, 2, 1));
    assert!(!fog.is_cell_visible(viewer, 2, 1));
    fog.update_spatial_picture(viewer, &first, &[(2, 1, true)]);
    assert!(!fog.is_cell_revealed(viewer, 1, 1));
    assert!(fog.is_cell_visible(viewer, 2, 1));
}
