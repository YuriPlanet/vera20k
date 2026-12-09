//! Tests for the zone map: native base topology, row projection and repair.

use crate::sim::pathfinding::zone_map::*;
use crate::map::resolved_terrain::{
    BridgeDirection, BridgeLayer, ResolvedTerrainCell, ResolvedTerrainGrid, zone_class,
};
use crate::map::tube_facts::{TubeFact, TubeId, TubeSource};
use crate::rules::locomotor_type::MovementZone;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::pathfinding::PathGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::rebuild_zone_grid;

fn water_row_terrain(width: u16) -> ResolvedTerrainGrid {
    let cells = (0..width)
        .map(|rx| ResolvedTerrainCell {
            land_type: crate::sim::pathfinding::passability::LandType::Water.as_index(),
            zone_type: 4,
            ..crate::map::resolved_terrain::test_flat_cell(rx, 0)
        })
        .collect();
    ResolvedTerrainGrid::from_cells(width, 1, cells)
}

fn clear_beach_water_row_terrain() -> ResolvedTerrainGrid {
    let land_types = [
        crate::sim::pathfinding::passability::LandType::Clear.as_index(),
        crate::sim::pathfinding::passability::LandType::Beach.as_index(),
        crate::sim::pathfinding::passability::LandType::Water.as_index(),
    ];
    let cells = land_types
        .into_iter()
        .enumerate()
        .map(|(rx, land_type)| ResolvedTerrainCell {
            land_type,
            zone_type: match land_type {
                x if x == crate::sim::pathfinding::passability::LandType::Water.as_index() => 4,
                x if x == crate::sim::pathfinding::passability::LandType::Beach.as_index() => 3,
                _ => 0,
            },
            ..crate::map::resolved_terrain::test_flat_cell(rx as u16, 0)
        })
        .collect();
    ResolvedTerrainGrid::from_cells(3, 1, cells)
}

fn automatic_tube_shell_ground_terrain() -> ResolvedTerrainGrid {
    let mut cells = Vec::new();
    let mut tubes = Vec::new();
    for rx in 0..5u16 {
        let is_low_bridge = (1..=3).contains(&rx);
        let tube_index = if is_low_bridge {
            let tube_id = TubeId(tubes.len() as u16);
            tubes.push(TubeFact::auto_low_bridge((rx, 0), 2));
            Some(tube_id)
        } else {
            None
        };
        cells.push(ResolvedTerrainCell {
            land_type: if is_low_bridge {
                crate::sim::pathfinding::passability::LandType::Tunnel.as_index()
            } else {
                crate::sim::pathfinding::passability::LandType::Clear.as_index()
            },
            zone_type: zone_class::GROUND,
            has_bridge_deck: is_low_bridge,
            bridge_layer: is_low_bridge.then(|| BridgeLayer {
                deck_level: 0,
                direction: BridgeDirection::Low,
            }),
            tube_index,
            ..crate::map::resolved_terrain::test_flat_cell(rx, 0)
        });
    }
    ResolvedTerrainGrid::from_cells_with_tubes(5, 1, cells, tubes)
}

pub(super) fn terrain_from_zone_classes(
    width: u16,
    height: u16,
    classes: &[u8],
    levels: &[u8],
) -> ResolvedTerrainGrid {
    assert_eq!(classes.len(), width as usize * height as usize);
    assert_eq!(levels.len(), classes.len());
    let prototype = water_row_terrain(1).cells()[0].clone();
    let cells = classes
        .iter()
        .zip(levels)
        .enumerate()
        .map(|(index, (&zone_type, &level))| {
            let mut cell = prototype.clone();
            cell.rx = (index % width as usize) as u16;
            cell.ry = (index / width as usize) as u16;
            cell.level = level;
            cell.zone_type = zone_type;
            cell.outside_playfield = zone_type == zone_class::OUTSIDE;
            cell.land_type = if zone_type == zone_class::WATER {
                crate::sim::pathfinding::passability::LandType::Water.as_index()
            } else if zone_type == zone_class::BEACH {
                crate::sim::pathfinding::passability::LandType::Beach.as_index()
            } else {
                crate::sim::pathfinding::passability::LandType::Clear.as_index()
            };
            cell.ground_walk_blocked = false;
            cell.terrain_object_blocks = false;
            cell.overlay_blocks = false;
            cell
        })
        .collect();
    ResolvedTerrainGrid::from_cells(width, height, cells)
}

fn native_nonbridge_zone_fixture(width: u16, height: u16) -> ZoneGrid {
    let cell_count = usize::from(width) * usize::from(height);
    let terrain = terrain_from_zone_classes(
        width,
        height,
        &vec![zone_class::GROUND; cell_count],
        &vec![0; cell_count],
    );
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    ZoneGrid::build_with_terrain(&path_grid, &terrain, &[], width, height)
}

#[test]
fn gsi_04_01_nonbridge_getzoneid_uses_padded_square_clamps_and_raw_rows() {
    let mut zones = native_nonbridge_zone_fixture(2, 2);
    {
        let base = zones.base_topology_mut_for_test();
        *base.movement_classes_mut_for_test() = vec![0; 4];
        *base.zone_ids_mut_for_test() = vec![2, 3, 4, 5];
        for row in base.raw_zone_ids_by_row_mut_for_test() {
            row.resize(6, 0);
        }
        base.raw_zone_ids_by_row_mut_for_test()[MovementZone::Normal.matrix_row().unwrap()][0] = 41;
        base.raw_zone_ids_by_row_mut_for_test()[MovementZone::Normal.matrix_row().unwrap()][2] = 42;
        base.raw_zone_ids_by_row_mut_for_test()[MovementZone::Crusher.matrix_row().unwrap()][2] = 1;
        base.raw_zone_ids_by_row_mut_for_test()[MovementZone::Destroyer.matrix_row().unwrap()][2] =
            u16::MAX as ZoneId;
        base.raw_zone_ids_by_row_mut_for_test()[MovementZone::Amphibious.matrix_row().unwrap()][2] = 73;
    }

    assert_eq!(
        zones.get_zone_id_nonbridge_native((2, 0), MovementZone::Normal),
        Some(41),
        "the native W+1 padded final column owns base cluster 0"
    );
    assert_eq!(
        zones.get_zone_id_nonbridge_native((0, 2), MovementZone::Normal),
        Some(41),
        "the native W+1 padded final row owns base cluster 0"
    );
    assert_eq!(
        zones.get_zone_id_nonbridge_native((-1, 0), MovementZone::Normal),
        Some(42),
        "a negative linear index clamps to the first real base entry"
    );
    assert_eq!(
        zones.get_zone_id_nonbridge_native((u16::MAX.into(), 0), MovementZone::Normal),
        Some(42),
        "coordinate components truncate to their packed signed-i16 words"
    );
    assert_eq!(
        zones
            .get_zone_id_nonbridge_native((i16::MAX.into(), i16::MAX.into()), MovementZone::Normal),
        Some(41),
        "an oversized positive linear index clamps to the final padded entry"
    );

    assert_eq!(
        zones.get_zone_id_nonbridge_native((0, 0), MovementZone::Normal),
        Some(42)
    );
    assert_eq!(
        zones.get_zone_id_nonbridge_native((0, 0), MovementZone::Crusher),
        Some(1),
        "raw reserved label 1 is not flattened"
    );
    assert_eq!(
        zones.get_zone_id_nonbridge_native((0, 0), MovementZone::Destroyer),
        Some(u16::MAX as ZoneId),
        "raw 0xffff is not flattened"
    );
    assert_eq!(
        zones.get_zone_id_nonbridge_native((0, 0), MovementZone::Amphibious),
        Some(73),
        "the same base cluster projects through the selected movement row"
    );
}

#[test]
fn gsi_04_06_scanline_storage_fringe_merges_isometric_cardinal_cells() {
    let terrain = terrain_from_zone_classes(
        2,
        2,
        &[zone_class::GROUND, 7, 7, zone_class::GROUND],
        &[0; 4],
    );
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_terrain(&path_grid, &terrain, &[], 2, 2);
    let normal = zones.map_for(MovementZone::Normal).unwrap();

    assert_eq!(normal.zone_at(0, 0, MovementLayer::Ground), 2);
    assert_eq!(normal.zone_at(1, 1, MovementLayer::Ground), 2);
}

#[test]
fn gsi_04_06_class_transition_merges_for_amphibious_not_normal() {
    let terrain =
        terrain_from_zone_classes(2, 1, &[zone_class::GROUND, zone_class::BEACH], &[0; 2]);
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_terrain(&path_grid, &terrain, &[], 2, 1);

    let amphibious = zones.map_for(MovementZone::Amphibious).unwrap();
    assert_eq!(amphibious.zone_at(0, 0, MovementLayer::Ground), 2);
    assert_eq!(amphibious.zone_at(1, 0, MovementLayer::Ground), 2);

    let normal = zones.map_for(MovementZone::Normal).unwrap();
    assert_eq!(normal.zone_at(0, 0, MovementLayer::Ground), 2);
    assert_eq!(normal.zone_at(1, 0, MovementLayer::Ground), ZONE_INVALID);
}

#[test]
fn gsi_04_06_simulation_detects_class_only_change_with_identical_pathgrid() {
    let terrain = terrain_from_zone_classes(1, 1, &[zone_class::GROUND], &[0]);
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    let mut sim = crate::sim::world::Simulation::new();
    sim.map.resolved_terrain = Some(terrain);
    rebuild_zone_grid(
        sim.playfield_bounds(),
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &path_grid,
    );
    assert_ne!(
        sim.map
            .zone_grid
            .as_ref()
            .unwrap()
            .map_for(MovementZone::Normal)
            .unwrap()
            .zone_at(0, 0, MovementLayer::Ground),
        ZONE_INVALID
    );

    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cells_mut_for_test()[0]
        .zone_type = zone_class::CRUSHABLE;
    rebuild_zone_grid(
        sim.playfield_bounds(),
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        sim.map.resolved_terrain.as_ref(),
        sim.map.bridge_state.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &path_grid,
    );

    let zones = sim.map.zone_grid.as_ref().unwrap();
    assert_eq!(
        zones
            .map_for(MovementZone::Normal)
            .unwrap()
            .zone_at(0, 0, MovementLayer::Ground),
        ZONE_INVALID
    );
    assert_ne!(
        zones
            .map_for(MovementZone::Crusher)
            .unwrap()
            .zone_at(0, 0, MovementLayer::Ground),
        ZONE_INVALID
    );
}

#[test]
fn can_reach_compares_the_two_zone_ids() {
    // Ground | rock | ground: the rock splits the ground rows, not Fly.
    let classes = [
        zone_class::GROUND,
        zone_class::IMPASSABLE,
        zone_class::GROUND,
    ];
    let terrain = terrain_from_zone_classes(3, 1, &classes, &[0; 3]);
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let zg = ZoneGrid::build_with_terrain(&grid, &terrain, &[], 3, 1);
    let ground = MovementLayer::Ground;
    assert!(zg.can_reach(MovementZone::Normal, (0, 0), ground, (0, 0), ground));
    assert!(!zg.can_reach(MovementZone::Normal, (0, 0), ground, (2, 0), ground));
    assert!(
        !zg.can_reach(MovementZone::Normal, (0, 0), ground, (1, 0), ground),
        "an invalid cell reaches nothing"
    );
    assert!(zg.can_reach(MovementZone::Fly, (0, 0), ground, (2, 0), ground));
    assert!(
        zg.can_reach(MovementZone::Invalid, (0, 0), ground, (2, 0), ground),
        "no zone row: reachable"
    );
}

#[test]
fn waterbeach_zone_grid_connects_beach_to_water_with_resolved_terrain() {
    let terrain = clear_beach_water_row_terrain();
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let zg = ZoneGrid::build_with_terrain(&grid, &terrain, &[], 3, 1);
    assert!(zg.can_reach(
        MovementZone::WaterBeach,
        (1, 0),
        MovementLayer::Ground,
        (2, 0),
        MovementLayer::Ground,
    ));
    assert!(zg.can_reach(
        MovementZone::Amphibious,
        (0, 0),
        MovementLayer::Ground,
        (2, 0),
        MovementLayer::Ground,
    ));
}

#[test]
fn automatic_tube_shells_keep_ground_connectivity_without_bridge_records() {
    let terrain = automatic_tube_shell_ground_terrain();
    assert!(
        terrain
            .tube_facts()
            .iter()
            .all(|tube| tube.source == TubeSource::AutoLowBridge && tube.path_len() == 0)
    );

    let bridge_state = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 300);
    let records = bridge_state.endpoint_records();
    // ComputeBridgeZones56D6E0 requires current ordinal < Tube exit ordinal.
    // Native bridge_records.json automatic_shells proves these same-cell
    // shells emit nothing. This synthetic row remains class GROUND throughout;
    // ordinary class connectivity must not depend on an invented Tube span.
    assert!(records.is_empty());

    let grid = PathGrid::from_resolved_terrain(&terrain);
    let zg = ZoneGrid::build_with_terrain(&grid, &terrain, records, 5, 1);
    assert!(zg.can_reach(
        MovementZone::Normal,
        (0, 0),
        MovementLayer::Ground,
        (4, 0),
        MovementLayer::Ground,
    ));
    assert!(zg.can_reach(
        MovementZone::Infantry,
        (0, 0),
        MovementLayer::Ground,
        (4, 0),
        MovementLayer::Ground,
    ));

    let normal_map = zg.map_for(MovementZone::Normal).expect("normal zone map");
    assert_eq!(
        normal_map.zone_at(2, 0, MovementLayer::Bridge),
        ZONE_INVALID,
        "automatic Tube shells do not create high-bridge redirect records"
    );
}
