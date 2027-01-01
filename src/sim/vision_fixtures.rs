//! Fog-only fixtures that run the world's whole-map transition: a scratch
//! `Simulation` borrows the fog, walks the map and hands it back.

use std::collections::BTreeMap;

use crate::sim::intern::InternedId;
use crate::sim::vision::{FogState, MapTransition, VisionConfig};
use crate::sim::world::{Simulation, UninitContext};

/// The fog-only whole-map fixtures. Each re-admits only `owner`'s own
/// latched sight (`FogState::own_latched_sources_for_test`): no live
/// callbacks, gap pass or map-clear byte.
pub trait FogStateFixtures {
    /// Shroud `owner`'s whole buffer again. The game resets a map through the
    /// house map owner (`MapClass::Reset_Shroud @ 0x00577AB0`).
    fn reset_explored_for_owner(&mut self, owner: InternedId);

    /// Explore `owner`'s whole buffer, without granting current sight. The
    /// game reveals a map through the house map owner (`MapClass::Reveal @
    /// 0x00577D90`) or `Simulation::reveal_entire_map`
    /// (`MapClass::RevealEntireMap @ 0x00577F30`).
    fn reveal_all_for_owner(&mut self, owner: InternedId);

    /// [`Self::reveal_all_for_owner`] over the given cells only. Repeated
    /// materialization is suppressed by the native House240 counterpart.
    fn reveal_cells_for_owner<I>(&mut self, owner: InternedId, cells: I)
    where
        I: IntoIterator<Item = (u16, u16)>;
}

impl FogStateFixtures for FogState {
    fn reset_explored_for_owner(&mut self, owner: InternedId) {
        let cells = self.rectangular_cells();
        transition_whole_map(self, owner, cells, MapTransition::ResetShroud);
    }

    fn reveal_all_for_owner(&mut self, owner: InternedId) {
        let cells = self.rectangular_cells();
        transition_whole_map(self, owner, cells, MapTransition::Reveal);
    }

    fn reveal_cells_for_owner<I>(&mut self, owner: InternedId, cells: I)
    where
        I: IntoIterator<Item = (u16, u16)>,
    {
        transition_whole_map(
            self,
            owner,
            cells.into_iter().collect(),
            MapTransition::Reveal,
        );
    }
}

/// Each own source is re-admitted with the footprint it holds.
fn transition_whole_map(
    fog: &mut FogState,
    owner: InternedId,
    cells: Vec<(u16, u16)>,
    transition: MapTransition,
) {
    let sources = fog.own_latched_sources_for_test(owner);
    let mut world = Simulation::default();
    world.fog = std::mem::take(fog);
    world.transition_whole_map_with_gap_reentry(
        owner,
        cells,
        transition,
        false,
        &sources,
        None,
        &BTreeMap::new(),
        &VisionConfig::default(),
        UninitContext::default(),
    );
    *fog = world.fog;
}
