//! Nearby-cell behaviour that runs through runtime owners: the walk head's
//! raw occupation writes.

use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::sim::find_nearby_cell::*;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::pathfinding::PathGrid;

fn track_args() -> PassabilityArgs {
    PassabilityArgs {
        speed_type: SpeedType::Track,
        required_zone_id: None,
        movement_zone: MovementZone::Normal,
        bridge_aware_zone: false,
    }
}

/// Clear cells carrying the retail Clear row, with the grid's land rows
/// bound as a loaded scenario binds them.
fn flat_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_retail_clear_grid(width, height)
}

fn base_query<'a>(terrain: &'a ResolvedTerrainGrid, path_grid: &'a PathGrid) -> NearbyQuery<'a> {
    NearbyQuery {
        native_cells: None,
        raw_occupation: None,
        passability: track_args(),
        footprint: NearbyFootprint::SINGLE,
        allow_bridge_cells: true,
        check_height: false,
        require_burrowable: false,
        burrowing_contents: None,
        check_occupancy: false,
        radius_cap: RADIUS_HARD_CAP,
        target_cell: None,
        path_grid: Some(path_grid),
        resolved_terrain: Some(terrain),
        overlay_grid: None,
        occupancy: None,
        entities: None,
        zone_grid: None,
        playfield_bounds: Some(covering_bounds()),
    }
}

/// A playfield diamond that admits every cell of these small grids, so the
/// leaf tests isolate the predicates after the anchor gate.
fn covering_bounds() -> crate::sim::cell_rect::PlayfieldBounds {
    crate::sim::cell_rect::PlayfieldBounds {
        base: 0,
        off_fc: -100,
        off_100: -100,
        off_104: 200,
        off_108: 200,
    }
}

#[test]
fn nearby_raw_and_retained_seed_match_original_bounded_queries() {
    let cases: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/nearby_raw_occupation.json",
    ))
    .unwrap();
    let cases = cases.as_array().unwrap();
    assert_eq!(cases.len(), 8);
    for case in cases {
        let input = &case["input"];
        let output = &case["output"];
        let mut terrain = flat_terrain(21, 21);
        // Leave the cache at its initial level/flags to ensure the exact
        // query uses the live CellClass fields sampled by original code.
        let grid = PathGrid::from_resolved_terrain(&terrain);
        let cell = &mut terrain.cells_mut_for_test()[10 * 21 + 10];
        cell.level = input["level"].as_u64().unwrap() as u8;
        cell.bridge_facts.raw_flags = if input["structural"].as_bool().unwrap() {
            BRIDGE_FLAG_STRUCTURAL
        } else {
            0
        };
        terrain.shared_cell_dummy().stamp_coord(0, 0);
        let mut raw = RawCellOccupationGrid::default();
        raw.mark_ground(10, 10, input["ground"].as_u64().unwrap() as u8);
        raw.mark_deck(10, 10, input["deck"].as_u64().unwrap() as u8);
        if let Some(actions) = input["dummy_actions"].as_array() {
            for action in actions {
                let c = &action["coord"];
                crate::sim::movement::walk_head::raw_at(
                    &mut raw,
                    crate::sim::intern::InternedId::from_index(
                        action["owner"].as_u64().unwrap() as u32
                    ),
                    crate::sim::components::DriveCoord {
                        x: c[0].as_i64().unwrap() as i32,
                        y: c[1].as_i64().unwrap() as i32,
                        z: c[2].as_i64().unwrap() as i32,
                    },
                    action["put"].as_bool().unwrap(),
                    Some(&terrain),
                    None,
                );
            }
        }
        let seed = (
            input["seed"][0].as_i64().unwrap() as i32,
            input["seed"][1].as_i64().unwrap() as i32,
        );
        let mut q = base_query(&terrain, &grid);
        q.raw_occupation = Some(&raw);
        q.passability.speed_type = SpeedType::Foot;
        q.passability.bridge_aware_zone = input["bridge_aware"].as_bool().unwrap();
        q.check_height = input["height"].as_bool().unwrap();
        q.radius_cap = input["cap"].as_u64().unwrap() as u16;
        q.target_cell = Some(seed);
        // Match the native corpus's declared playfield/direct-projection
        // substitutions; the live query/rectangle/raw bodies stay shared.
        let mut projections = 0;
        let mut project = |_, _, _| {
            projections += 1;
            true
        };
        let result = find_nearby_passable_cell_with_projection(
            seed,
            &q,
            NearbySearchOptions::default(),
            0,
            &mut project,
        )
        .unwrap_or((0, 0));
        assert_eq!(
            serde_json::json!([result.0, result.1]),
            output["cell"],
            "{case}"
        );
        let dummy = terrain.shared_cell_dummy().snapshot().coord;
        assert_eq!(
            serde_json::json!([dummy.0, dummy.1]),
            output["dummy"],
            "{case}"
        );
        assert_eq!(
            projections,
            output["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|event| event.as_str() == Some("projection"))
                .count(),
            "{case}"
        );
        if !output["dummy_raw"].is_null() {
            use crate::sim::{movement::locomotor::MovementLayer, occupancy::RawCellKey};
            for (index, layer) in [MovementLayer::Ground, MovementLayer::Bridge]
                .into_iter()
                .enumerate()
            {
                assert_eq!(
                    raw.bits_at(RawCellKey::Dummy, layer),
                    output["dummy_raw"][index].as_u64().unwrap() as u8,
                    "{case}"
                );
                assert_eq!(
                    raw.occupant_at(RawCellKey::Dummy, layer)
                        .1
                        .map_or(u32::MAX, |owner| owner.index()),
                    output["dummy_owners"][index].as_u64().unwrap() as u32,
                    "{case}"
                );
            }
            assert_eq!(
                raw.entry_count(),
                0,
                "missing lookups must not create coordinate-key entries"
            );
        }
    }
}
