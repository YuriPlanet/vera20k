//! The occupancy grid compiles in `vera20k-sim-world`; this module re-exports
//! it at its old path with the reads it needs from the runtime: the cell list
//! an object joins follows its display layer.

use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::MovementLayer;
pub use vera20k_sim_world::sim::occupancy::*;

/// The cell list Mark addresses for this object now: none unless its layer
/// query (vt+0x78, [`entity_layer`]) answers Ground, then the OnBridge
/// (`+0x8C`) one. `MapClass::Place_Down` (`0x005683C0`) and `Pick_Up`
/// (`0x005687F0`) ask that query for every object (`0x00568405`,
/// `0x00568835`) and touch the cell only on a Ground answer, passing OnBridge
/// to AddContent (`0x005684B1`); a Foot's Mark also asks it first
/// (`0x004D37A6`). A Ground answer does not depend on rules.
///
/// It answers for the object as it stands, marked or not, because Mark(UP)
/// asks after clearing +0x74. Whether the object is listed now also takes
/// `cell_marked`.
///
/// [`entity_layer`]: crate::sim::world::entity_layer
pub(crate) fn cell_list_layer_for_entity(
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    falling: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<MovementLayer> {
    (crate::sim::world::entity_layer(entity, status, falling, terrain, None)
        == crate::sim::world::display_layers::DisplayLayer::GROUND)
        .then_some(if status.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        })
}

/// The legacy whole-store projection (`OccupancyGrid::rebuild_with`) over
/// [`cell_list_layer_for_entity`].
#[cfg(any(test, feature = "test-support"))]
pub trait OccupancyGridFixtures {
    fn rebuild(entities: &crate::sim::entity_store::EntityStore) -> Self;
}

#[cfg(any(test, feature = "test-support"))]
impl OccupancyGridFixtures for OccupancyGrid {
    fn rebuild(entities: &crate::sim::entity_store::EntityStore) -> Self {
        Self::rebuild_with(entities, |entity, status| {
            let falling = entities.is_falling_down(entity.stable_id());
            cell_list_layer_for_entity(entity, status, falling, None)
        })
    }
}
