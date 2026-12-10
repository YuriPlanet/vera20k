//!487A10 damage/repair adapter to the shared numeric cell-entry authority.
use super::*;

pub(super) fn impassable(
    live: &mut LivePublication<'_>,
    object: CellObjectMember,
    cell: Cell,
) -> Result<bool, String> {
    crate::sim::world::object_entry::classify_object(
        live.sim.playfield_bounds(),
        live.sim.object_placement_scope_depth(),
        &live.sim.substrate.occupancy,
        &live.sim.substrate.raw_cell_occupation,
        &live.sim.substrate.entities, &live.sim.substrate.slave_managers,
        &live.sim.interner,
        &live.sim.terrain_objects,
        &live.sim.session,
        &live.sim.debug_tools,
        &live.sim.fog,
        &live.sim.house_alliances,
        &*live.sim.team_script_vm,
        &live.sim.houses,
        live.sim.map.resolved_terrain.as_ref(),
        live.sim.map.overlay_grid.as_ref(),
        &live.sim.ares_firestorm,
        live.rules,
        object,
        cell,
        crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
    )
    .map(|code| code == 7)
}
