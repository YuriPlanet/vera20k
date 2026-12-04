//! Live bridge edges. MapClass removes them at 0x584E50 and appends them at 0x5851B0.
//! Native corpus: tools/spatial_oracle/bridge_repair_zones.{py,json,meta.json}.
//! Full/local582D70 temporary edge buckets have different duplicate semantics.

use super::{ZoneGrid, ZoneId, cell_is_in_native_map_diamond};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::MovementZone;
use crate::sim::bridge_state::BridgeEndpointRecord;
use crate::sim::cell_rect::{
    CellRef, PlayfieldBounds, cell_is_in_playfield_height_aware, get_cellclass_fallback,
};
use crate::sim::pathfinding::zone_build::hierarchy::HIGH_BRIDGE_HIERARCHY_DIRECTIONS;
use crate::sim::pathfinding::zone_hierarchy::{ZoneEdgeRecord, ZoneHierarchy, ZoneLevelGraph};

type BridgeLane = ((u16, u16), (u16, u16));

fn side_direction(terrain: &ResolvedTerrainGrid, record: &BridgeEndpointRecord) -> Option<u8> {
    let (x, y) = record.endpoint_a;
    match get_cellclass_fallback(Some(terrain), i32::from(x as i16), i32::from(y as i16)) {
        CellRef::Real(cell) => terrain
            .high_bridge_tile_offset(cell)
            .map(|offset| HIGH_BRIDGE_HIERARCHY_DIRECTIONS[offset] as u8),
        CellRef::Dummy { .. } => None,
    }
}

/// 584E50 and 5851B0 visit the center and both side lanes, in each direction,
/// at each hierarchy level. Zone lookup reads the requested coordinate even
/// when it aliases padding or the same node as the other endpoint.
fn bridge_lanes(record: &BridgeEndpointRecord, direction: Option<u8>) -> [BridgeLane; 3] {
    let step = |coord: (u16, u16), direction: u8| {
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[usize::from(direction & 7)];
        (
            coord.0.wrapping_add(dx as u16),
            coord.1.wrapping_add(dy as u16),
        )
    };
    let (a, b) = (record.endpoint_a, record.endpoint_b);
    // 584E9C..584EAF initializes all four side coordinates to the zero
    // cell. The collapse of a record with an unrecognized tile keeps them.
    let side_pair = |opposite: u8| {
        direction.map_or(((0, 0), (0, 0)), |side| {
            let side = side.wrapping_sub(opposite);
            (step(a, side), step(b, side))
        })
    };
    [(a, b), side_pair(0), side_pair(4)]
}

fn lane_zones(
    graph: &ZoneLevelGraph,
    lanes: [BridgeLane; 3],
    source_size: Option<(i32, i32)>,
) -> [[Option<ZoneId>; 2]; 3] {
    lanes.map(|(a, b)| {
        [
            graph.native_zone_at(a, source_size),
            graph.native_zone_at(b, source_size),
        ]
    })
}

fn append_repaired_bridge_edges(
    hierarchy: &mut ZoneHierarchy,
    record: &BridgeEndpointRecord,
    direction: u8,
    source_size: Option<(i32, i32)>,
) -> Result<(), String> {
    let lanes = bridge_lanes(record, Some(direction));
    for graph in hierarchy.levels_mut() {
        for [a, b] in lane_zones(graph, lanes, source_size) {
            let a = a.ok_or("repair bridge source has no native hierarchy projection")?;
            let b = b.ok_or("repair bridge destination has no native hierarchy projection")?;
            for (from, to) in [(a, b), (b, a)] {
                // 5851B0 sign-extends the source word into an unchecked node pointer.
                if (!graph.cell_grid().is_extended() && from > i16::MAX as ZoneId)
                    || from as usize >= graph.record_slot_count()
                {
                    return Err(format!(
                        "repair bridge hierarchy node {from} is not represented"
                    ));
                }
                graph.push_edge(from, ZoneEdgeRecord::new(to, 0));
            }
        }
    }
    Ok(())
}

impl ZoneGrid {
    /// InvalidateBridgeZones calls 0x584E50 while this record is still active.
    pub(crate) fn remove_bridge_zone_edges(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        record: &BridgeEndpointRecord,
    ) {
        self.invalidate_navigation_history();
        let lanes = bridge_lanes(record, side_direction(terrain, record));
        for graph in self.hierarchy.levels_mut() {
            for pair in lane_zones(graph, lanes, self.native_bridge_source_size) {
                // A missing Rust slot holds no edge. A represented slot past
                // 32767 is safe to erase from even on a classic-size map.
                if let [Some(a), Some(b)] = pair {
                    graph.remove_first_edge_to(a, b);
                    graph.remove_first_edge_to(b, a);
                }
            }
        }
    }

    /// Called after the record's native active byte is set. The return value
    /// requests the separate56C510 base connectivity pass; this operation never
    /// changes base cluster IDs or any of the13 raw movement rows.
    pub(crate) fn activate_repaired_bridge(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        record: &BridgeEndpointRecord,
        bounds: Option<PlayfieldBounds>,
    ) -> Result<bool, String> {
        self.invalidate_navigation_history();
        let signed = |p: (u16, u16)| (i32::from(p.0 as i16), i32::from(p.1 as i16));
        let a = signed(record.endpoint_a);
        let b = signed(record.endpoint_b);
        let direction = side_direction(terrain, record)
            .ok_or("repair bridge endpoint A is outside the proven high-tile domain")?;
        let size = self
            .native_bridge_source_size
            .ok_or("repair bridge has no native Map Size")?;
        append_repaired_bridge_edges(&mut self.hierarchy, record, direction, Some(size))?;
        //56D100 mode1 A lookup, optional A-fringe shortcut, then mode1 B
        // lookup even though B-fringe is disabled. The B lookup can stamp the
        // shared dummy. Raw zone reads follow B then A; equal0/1/FFFF succeed.
        if !cell_is_in_playfield_height_aware(a, bounds, Some(terrain))
            && cell_is_in_native_map_diamond(a, size.0, size.1)
        {
            return Ok(false);
        }
        let _ = cell_is_in_playfield_height_aware(b, bounds, Some(terrain));
        let zb = self
            .get_zone_id_nonbridge_native(b, MovementZone::Normal)
            .ok_or("repair bridge destination row0 is not represented")?;
        let za = self
            .get_zone_id_nonbridge_native(a, MovementZone::Normal)
            .ok_or("repair bridge source row0 is not represented")?;
        Ok(za != zb)
    }

    /// Synchronize the retained source records after native record mutation.
    /// Replacing the hierarchy here would erase5851B0's ordered append history.
    pub(crate) fn retain_bridge_records(
        &mut self,
        path: &crate::sim::pathfinding::PathGrid,
        terrain: &ResolvedTerrainGrid,
        records: &[BridgeEndpointRecord],
    ) {
        self.invalidate_navigation_history();
        if self.bridge_records.as_slice() != records {
            // This updates the redirect and its source records. The next
            // 56C510 must still rebuild the base movement rows for that change.
            self.rebuilt_unchanged = None;
        }
        // Compatibility readers retain a derived redirect per movement row.
        // Activation changes structural-cell lookup from the broken span's
        // chosen endpoint to A even when56DB70 requests no connectivity pass.
        // This legacy projection is side-effect free (no native dummy writes).
        let redirect = crate::sim::pathfinding::zone_build::build_bridge_redirect(
            path,
            Some(terrain),
            records,
            self.width,
            self.height,
        );
        for (movement, map) in &mut self.maps {
            if movement.can_use_bridges() {
                map.set_bridge_redirect(redirect.clone());
            }
        }
        self.bridge_records = records.to_vec();
    }
}

#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
#[path = "bridge_repair_zones_tests.rs"]
mod tests;
