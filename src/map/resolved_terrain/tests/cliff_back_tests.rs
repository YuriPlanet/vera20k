//! Authored-load recalc and cliffs: LAT cardinal reads, the CliffBack
//! writers and their gates, reclass filters, and destroyable cliff collapse
//! and origin recovery.

use super::*;

#[test]
fn authored_load_cliff_back_uses_exact_six_probes_and_signed_levels() {
    const OFFSETS: [(i16, i16); 6] = [(0, -1), (-1, 0), (2, 2), (1, 1), (-1, 1), (1, -1)];
    let center = (3i16, 3i16);
    let center_index = 3 * 7 + 3;

    for (dx, dy) in OFFSETS {
        let mut cells = (0..7)
            .flat_map(|ry| (0..7).map(move |rx| make_test_cell(rx, ry)))
            .collect::<Vec<_>>();
        let nx = usize::try_from(center.0 + dx).unwrap();
        let ny = usize::try_from(center.1 + dy).unwrap();
        cells[ny * 7 + nx].level = 4;
        let grid = ResolvedTerrainGrid::from_cells(7, 7, cells);
        assert!(
            grid.authored_load_cell_is_behind_cliff(center_index),
            "verified probe ({dx},{dy}) must reach the four-level boundary"
        );
    }

    let mut excluded = (0..7)
        .flat_map(|ry| (0..7).map(move |rx| make_test_cell(rx, ry)))
        .collect::<Vec<_>>();
    excluded[4 * 7 + 5].level = 4;
    let excluded = ResolvedTerrainGrid::from_cells(7, 7, excluded);
    assert!(
        !excluded.authored_load_cell_is_behind_cliff(center_index),
        "the adjacent but unprobed (+2,+1) cell must not affect CliffBack"
    );

    let mut signed = (0..7)
        .flat_map(|ry| (0..7).map(move |rx| make_test_cell(rx, ry)))
        .collect::<Vec<_>>();
    signed[center_index].level = u8::MAX;
    signed[2 * 7 + 3].level = 3;
    let signed = ResolvedTerrainGrid::from_cells(7, 7, signed);
    assert!(
        signed.authored_load_cell_is_behind_cliff(center_index),
        "signed -1 plus four reaches signed +3"
    );
}

#[test]
fn gsi_04_04_invalid_clear_cliff_back_writer_bakes_base() {
    // Cell (1,1) at level 0, cell (1,0) at level 4.
    // Neighbor offset (0,-1) means (1,0) is checked from (1,1).
    // Height diff = 4 >= 4 → cell (1,1) should be marked impassable.
    let map = make_map(
        vec![
            MapCell {
                legacy_ice_byte: 0,
                rx: 0,
                ry: 0,
                tile_index: -1,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 1,
                ry: 0,
                tile_index: -1,
                sub_tile: 0,
                z: 4,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 0,
                ry: 1,
                tile_index: -1,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 1,
                ry: 1,
                tile_index: -1,
                sub_tile: 0,
                z: 0,
            },
        ],
        Vec::new(),
        Vec::new(),
    );
    let rules = clear_and_road_rules();
    let grid = ResolvedTerrainGrid::build(&map, None, None, Some(&rules), None, false, 2);
    let cell = grid.cell(1, 1).unwrap();
    assert!(
        cell.ground_walk_blocked,
        "Cell at base of cliff should be blocked"
    );
    assert_eq!(
        cell.land_type,
        crate::rules::terrain_rules::LandType::Rock.as_index(),
        "Cell at base of cliff should have Rock land type"
    );
    // The reclass precedes zone derivation: the reduced zone becomes
    // Impassable, and the base (pre-overlay) snapshot carries the reclass
    // so an overlay add/remove cycle cannot restore the original clear
    // terrain (levels never change at runtime).
    assert_eq!(cell.zone_type, zone_class::IMPASSABLE);
    assert_eq!(
        cell.base_land_type,
        crate::rules::terrain_rules::LandType::Rock.as_index()
    );
    assert!(cell.base_ground_walk_blocked);
    assert!(cell.base_build_blocked);
    assert_eq!(
        cell.land_type,
        crate::rules::terrain_rules::LandType::Rock.as_index()
    );
}

#[test]
fn gsi_04_03b_cliff_back_compares_levels_as_signed_bytes() {
    let map = make_map(
        vec![
            MapCell {
                legacy_ice_byte: 0,
                rx: 0,
                ry: 0,
                tile_index: -1,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 1,
                ry: 0,
                tile_index: -1,
                sub_tile: 0,
                z: 3,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 0,
                ry: 1,
                tile_index: -1,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 1,
                ry: 1,
                tile_index: -1,
                sub_tile: 0,
                z: 0xff,
            },
        ],
        Vec::new(),
        Vec::new(),
    );
    let rules = clear_and_road_rules();
    let grid = ResolvedTerrainGrid::build(&map, None, None, Some(&rules), None, false, 2);
    let cell = grid.cell(1, 1).expect("signed -1 cell");
    assert!(
        cell.ground_walk_blocked,
        "signed -1 to +3 is the exact four-level CliffBack boundary"
    );
}

#[test]
fn cliff_back_impassability_skips_when_disabled() {
    let map = make_map(
        vec![
            MapCell {
                legacy_ice_byte: 0,
                rx: 0,
                ry: 0,
                tile_index: -1,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 1,
                ry: 0,
                tile_index: -1,
                sub_tile: 0,
                z: 4,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 0,
                ry: 1,
                tile_index: -1,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 1,
                ry: 1,
                tile_index: -1,
                sub_tile: 0,
                z: 0,
            },
        ],
        Vec::new(),
        Vec::new(),
    );
    // cliff_back_impassability = 0 → disabled
    let grid = ResolvedTerrainGrid::build(&map, None, None, None, None, false, 0);
    let cell = grid.cell(1, 1).unwrap();
    assert!(
        !cell.ground_walk_blocked,
        "Should NOT be blocked when disabled"
    );
}

#[test]
fn gsi_04_04_normal_cliff_back_reclass_filter_includes_ice() {
    use crate::rules::terrain_rules::LandType;
    for land in [
        LandType::Clear,
        LandType::Water,
        LandType::Beach,
        LandType::Ice,
    ] {
        assert!(
            cliff_back_normal_reclass_applies(land.as_index()),
            "{land:?} must be reclassed to Rock behind a cliff"
        );
    }
    for land in [
        LandType::Road,
        LandType::Rock,
        LandType::Wall,
        LandType::Tiberium,
        LandType::Railroad,
        LandType::Rough,
        LandType::Tunnel,
        LandType::Weeds,
    ] {
        assert!(
            !cliff_back_normal_reclass_applies(land.as_index()),
            "{land:?} must keep its own land type behind a cliff"
        );
    }
}

#[test]
fn recalc_land_decision_keeps_branch_order_and_lazy_cliff_probe() {
    use crate::rules::terrain_rules::LandType;

    let mut probes = 0;
    let road = LandType::Road.as_index();
    assert_eq!(
        recalc_land_decision(0, Some(road), 0, || {
            probes += 1;
            true
        }),
        road,
        "disabled CliffBack must not replace an early overlay's land"
    );
    assert_eq!(probes, 0, "a disabled reclass must not probe neighbours");

    assert_eq!(
        recalc_land_decision(0, Some(road), 2, || {
            probes += 1;
            true
        }),
        LandType::Rock.as_index(),
        "an early overlay behind a cliff becomes Rock"
    );
    assert_eq!(probes, 1);

    assert_eq!(
        recalc_land_decision(0, None, 2, || {
            probes += 1;
            true
        }),
        LandType::Rock.as_index(),
        "Clear terrain behind a cliff becomes Rock"
    );
    assert_eq!(probes, 2);

    assert_eq!(
        recalc_land_decision(0, None, 0, || {
            probes += 1;
            true
        }),
        LandType::Clear.as_index(),
        "normal land keeps its TMP land when CliffBack is disabled"
    );
    assert_eq!(
        probes, 2,
        "normal disabled reclass must not probe neighbours"
    );
}

#[test]
fn destroyable_cliff_a_collapses_old_sparse_footprint_then_stamps_two_halves() {
    let mut cells = Vec::new();
    for ry in 0..4 {
        for rx in 0..6 {
            let mut cell = make_test_cell(rx, ry);
            let sub_tile = (ry * 6 + rx) as u8;
            if ![0, 5, 18, 23].contains(&usize::from(sub_tile)) {
                cell.final_tile_index = 100;
                cell.final_sub_tile = sub_tile;
            }
            cell.level = 1;
            cells.push(cell);
        }
    }
    let mut grid = ResolvedTerrainGrid::from_cells(6, 4, cells);
    grid.test_install_destroyable_cliff_catalog(100);

    let mutation = grid
        .collapse_destroyable_cliff_terrain(4, 1, None, |_, _| {})
        .expect("family-A destroyable cliff");

    assert_eq!(mutation.family, DestroyableCliffFamily::A);
    assert_eq!(mutation.origin, (0, 0));
    assert_eq!(mutation.original_footprint.len(), 20);
    assert_eq!(
        mutation.animation_cells,
        (0..3)
            .flat_map(|ry| (0..5).map(move |rx| (rx, ry)))
            .collect::<Vec<_>>(),
    );
    assert_eq!(mutation.changed_cells.len(), 20);
    for ry in 0..4 {
        for rx in 0..6 {
            let cell = grid.cell(rx, ry).unwrap();
            if [(0, 0), (5, 0), (0, 3), (5, 3)].contains(&(rx, ry)) {
                assert_eq!(cell.final_tile_index, 0, "sparse holes stay untouched");
                continue;
            }
            let (tile, sub_tile, slope) = if rx < 3 {
                (200, ry * 3 + rx, 1)
            } else {
                (201, ry * 3 + (rx - 3), 2)
            };
            assert_eq!(cell.final_tile_index, tile);
            assert_eq!(u16::from(cell.final_sub_tile), sub_tile);
            assert_eq!(cell.slope_type, slope);
            assert_eq!(cell.level, 1, "old height subtracts before replacement add");
            assert!(!cell.has_bridge_deck);
            assert_eq!(cell.bridge_facts, BridgeCellFacts::default());
        }
    }
}

#[test]
fn destroyable_cliff_collapse_turns_land_under_a_higher_neighbour_to_rock() {
    use crate::rules::terrain_rules::{LandType, LandTypeSemantics, SpeedCostProfile};
    let mut cells = Vec::new();
    for ry in 0..6u16 {
        for rx in 0..8u16 {
            let mut cell = make_test_cell(rx, ry);
            cell.level = 1;
            if (1..7).contains(&rx) && (1..5).contains(&ry) {
                let sub_tile = (ry - 1) * 6 + (rx - 1);
                if ![0, 5, 18, 23].contains(&sub_tile) {
                    cell.final_tile_index = 100;
                    cell.final_sub_tile = sub_tile as u8;
                }
            }
            cells.push(cell);
        }
    }
    // (3, 0) stands four levels over the stamped (3, 1)'s final Level 1.
    cells[3].level = 5;
    let mut grid = ResolvedTerrainGrid::from_cells(8, 6, cells);
    grid.test_install_destroyable_cliff_catalog(100);
    let rock = LandTypeSemantics {
        buildable: false,
        ground_blocked: true,
        speed_costs: SpeedCostProfile::ZERO,
    };

    grid.collapse_destroyable_cliff_terrain(4, 2, Some(&rock), |_, _| {})
        .expect("family-A destroyable cliff");

    let behind = grid.cell(3, 1).unwrap();
    assert_eq!(behind.land_type, LandType::Rock.as_index());
    assert_eq!(behind.base_land_type, LandType::Rock.as_index());
    assert!(behind.ground_walk_blocked);
    assert_eq!(behind.zone_type, zone_class::IMPASSABLE);
    let open = grid.cell(3, 3).unwrap();
    assert_eq!(open.land_type, LandType::Clear.as_index());
    assert!(!open.ground_walk_blocked);
}
