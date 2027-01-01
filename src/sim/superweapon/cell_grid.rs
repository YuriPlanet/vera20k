//! 3×3 cell grid iteration helper for area-of-effect superweapons.
//!
//! Shared native cell lookup; each launch policy owns its receiver traversal.
//!
//! ## Dependency rules
//! - Reads the map-owned CellClass lookup and world-owned cell membership.

use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};
use crate::sim::entity_store::EntityStore;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
#[cfg(all(test, tests_sim_superweapon))]
use crate::sim::world::Simulation;
use crate::sim::world::effective_shared_cell_dummy;

/// Runtime-initialized table at 0x00B0C038..0x00B0C05C. Native initializer
/// 0x006CAE00..0x006CAEBF; SuperClass::Launch adds each component as a word at
/// 0x006CCF39..0x006CCF44 (IC) and uses the same table for per-cell mutation.
/// Wrap each 16-bit component independently; never clamp an edge onto cell zero.
pub(super) fn native_cells_3x3(rx: u16, ry: u16) -> impl Iterator<Item = (i16, i16)> {
    const OFFSETS: [(i16, i16); 9] = [
        (0, 0),
        (1, 0),
        (1, -1),
        (0, -1),
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ];
    OFFSETS
        .into_iter()
        .map(move |(dx, dy)| ((rx as i16).wrapping_add(dx), (ry as i16).wrapping_add(dy)))
}

/// Select the canonical real cell and one live native object-list layer.
/// SuperClass::Launch tests CellClass+0x140 & 0x100, then reads +0xE8 or +0xE4
/// (IC 0x006CCF6A..0x006CCFEE). The existing GetCell facade owns fixed-stride
/// aliases, allocation and dummy stamping; requested coordinates are not keys.
/// The shared dummy has no represented object-list members in the Rust substrate.
pub(crate) fn selected_cell_list(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    x: i16,
    y: i16,
) -> Option<((u16, u16), MovementLayer)> {
    match get_cellclass_fallback(terrain, i32::from(x), i32::from(y)) {
        CellRef::Real(cell) => Some((
            (cell.rx, cell.ry),
            if cell.bridge_facts.raw_flags & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            },
        )),
        CellRef::Dummy { .. } => {
            if terrain.is_none() {
                effective_shared_cell_dummy(terrain, shared_cell_dummy)
                    .stamp_coord(i32::from(x), i32::from(y));
            }
            None
        }
    }
}

/// Whether `MapClass::GetCellAt @ 0x005657A0`'s cell for `(x, y)` carries
/// the bridge flag (`CellClass+0x140 & 0x100`). Off the map that is the
/// shared dummy's live flags: Launch reads `+0x140` of whatever cell the
/// lookup returned, with no dummy test (cases 1, 3, 4, 9 and 10 at
/// `0x006CCEA7`, `0x006CC409`, `0x006CC53A`, `0x006CD832` and `0x006CD0BD`;
/// the Chrono Warp's destinations by coordinate through `0x00565730` at
/// `0x006CCA31` and `0x006CCC13`).
pub(super) fn cell_has_bridge_flag(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    x: i16,
    y: i16,
) -> bool {
    get_cellclass_fallback(terrain, i32::from(x), i32::from(y)).bridge_flags_0x1180()
        & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
        != 0
}

/// Launch's structural-bridge adjustment, using the passed Z for the stock
/// fallback. A fixed deck is a world Z, including for relocated ground Feet.
pub(super) fn bridge_adjusted_z(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    x: i16,
    y: i16,
    z: i32,
) -> i32 {
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::movement::ground_pose::deck_surface_z;

    let Some(terrain) = resolved_terrain else {
        return if cell_has_bridge_flag(resolved_terrain, x, y) {
            z.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
        } else {
            z
        };
    };
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup((x, y));
    if cells.flags(cell) & BRIDGE_FLAG_STRUCTURAL != 0 {
        deck_surface_z(&cells, cell, z)
    } else {
        z
    }
}

/// Read an IC receiver's then-live link, including a callback that relayered
/// or relocated it. Retain the selected footprint cell while the object remains
/// on that list; after remove/re-add, its new membership owns the successor.
/// Native IC reads Object+0x30 after the call (0x006CD025); RemoveContent clears
/// it (0x0047EAF0), while PutContent may populate it from a different list.
/// A casualty its predecessor links past keeps it.
pub(super) fn live_successor(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    current: u64,
    visited_cell: (u16, u16),
    visited_layer: MovementLayer,
) -> Option<u64> {
    if let Some(cell) = occupancy.get(visited_cell.0, visited_cell.1)
        && cell
            .iter_layer(visited_layer)
            .any(|member| member.entity_id == current)
    {
        return cell.next_on_layer(visited_layer, current);
    }
    if occupancy.expired_list(current) == Some((visited_cell, visited_layer)) {
        return occupancy.next_entity(visited_cell.0, visited_cell.1, visited_layer, current);
    }
    let object = entities.get(current)?;
    let cell = occupancy.get(object.position.rx(), object.position.ry())?;
    // PUT may retain a Cell list even though the current virtual layer query
    // differs. Read the actual replacement list, not a fresh +78 projection.
    let layer = cell
        .iter()
        .find(|member| member.entity_id == current)?
        .layer;
    cell.next_on_layer(layer, current)
}

#[cfg(all(test, tests_sim_superweapon))]
mod tests {
    use super::*;

    /// Launch reads `+0x140` of whatever cell the lookup returned
    /// (`0x006CD0BD`), so an off-map cell carries the shared dummy's live
    /// bridge flag.
    #[test]
    fn an_off_map_cell_reads_the_dummys_live_bridge_flag() {
        let mut sim = Simulation::new();
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
                1,
                1,
                vec![crate::map::resolved_terrain::test_flat_cell(0, 0)],
            ),
        );
        assert!(!cell_has_bridge_flag(
            sim.map.resolved_terrain.as_ref(),
            5,
            5
        ));
        crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        )
        .test_set_retained_bridge_flags(crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL);
        assert!(cell_has_bridge_flag(
            sim.map.resolved_terrain.as_ref(),
            5,
            5
        ));
        assert!(!cell_has_bridge_flag(
            sim.map.resolved_terrain.as_ref(),
            0,
            0
        ));
    }
}
