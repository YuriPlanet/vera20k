// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! One house's map changes when a satellite switches, a crate is collected,
//! a spy disables radar, or a scenario action changes the shroud.

use super::{
    DirtyCells, FogState, HouseAlliances, Houses, InternedId, ObjectSubstrate, PathGrid,
    PlayfieldBounds, PowerStates, ResolvedTerrainGrid, RevealViewers, RuleSet, ScenarioSession,
    Simulation, StringInterner, TriggerRuntime, UninitContext, allocated_map_cells, fog_viewers,
    next_allocated_map_cell_of, represented_player_maps, walk_map_sight,
};
use crate::map::resolved_terrain::NativeAllocatedCellCursor;
use crate::sim::vision::MapTransition;

/// Only the owners used while releasing sight, changing explored cells
/// and reacquiring each source. A transition runs all three steps together.
pub(crate) struct HouseMaps<'a> {
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &'a mut ObjectSubstrate,
    interner: &'a StringInterner,
    session: &'a ScenarioSession,
    fog: &'a mut FogState,
    alliances: &'a HouseAlliances,
    houses: &'a mut Houses,
    reveal_viewers: &'a RevealViewers,
    path_grid_slot: &'a Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &'a Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &'a mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &'a mut DirtyCells,
    power_states: &'a mut PowerStates,
    triggers: &'a TriggerRuntime,
}

impl Simulation {
    pub(crate) fn house_maps(&mut self) -> HouseMaps<'_> {
        house_maps(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_explored_for_test(
        &mut self,
        owner: InternedId,
        explored: bool,
        rules: &RuleSet,
    ) {
        self.house_maps().set_explored(owner, explored, rules);
    }
}

pub(crate) fn house_maps<'a>(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &'a mut ObjectSubstrate,
    interner: &'a StringInterner,
    session: &'a ScenarioSession,
    fog: &'a mut FogState,
    alliances: &'a HouseAlliances,
    houses: &'a mut Houses,
    reveal_viewers: &'a RevealViewers,
    path_grid_slot: &'a Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &'a Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &'a mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &'a mut DirtyCells,
    power_states: &'a mut PowerStates,
    triggers: &'a TriggerRuntime,
) -> HouseMaps<'a> {
    HouseMaps {
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        native_allocated_cell_cursor_slot,
        dirty_cells,
        power_states,
        triggers,
    }
}

impl HouseMaps<'_> {
    pub(crate) fn set_explored(&mut self, owner: InternedId, explored: bool, rules: &RuleSet) {
        let transition = if explored {
            MapTransition::Reveal
        } else {
            MapTransition::ResetShroud
        };
        self.transition(owner, transition, rules);
    }

    /// The trigger preserves reveal counters. Only the incoming house's
    /// flag changes. Without one, reshroud each represented player's map.
    pub(crate) fn reshroud(&mut self, incoming: Option<InternedId>, rules: &RuleSet) {
        if let Some(house) = incoming.and_then(|owner| self.houses.get_mut(&owner)) {
            house.mark_map_shrouded();
        }
        for player in represented_player_maps(self.session, self.houses) {
            if incoming.is_none_or(|owner| owner == player) {
                self.transition(player, MapTransition::Reshroud, rules);
            }
        }
    }

    fn sight(&mut self, owner: InternedId, release: bool, context: UninitContext<'_>) {
        walk_map_sight(
            self.playfield_bounds,
            self.playfield_size_height,
            self.object_placement_scope_depth,
            self.substrate,
            self.interner,
            self.session,
            self.fog,
            self.alliances,
            self.houses,
            self.reveal_viewers,
            self.path_grid_slot,
            self.resolved_terrain,
            self.dirty_cells,
            self.power_states,
            self.triggers,
            context,
            release,
            Some(&[owner]),
            false,
        );
    }

    /// A house can own a satellite without a local map. Update the house
    /// even then. Both sight passes see the old satellite state.
    fn transition(&mut self, owner: InternedId, transition: MapTransition, rules: &RuleSet) {
        if transition != MapTransition::Reshroud
            && let Some(house) = self.houses.get_mut(&owner)
        {
            if transition == MapTransition::Reveal {
                house.mark_map_clear();
            } else {
                house.mark_map_shrouded();
            }
        }
        if !fog_viewers(self.session, self.houses, self.reveal_viewers).contains(&owner)
            || !self.fog.begin_map_transition(owner, transition)
        {
            return;
        }
        let mut context = UninitContext::new(rules);
        self.sight(owner, true, context.reborrow());
        // No callbacks run during these writes. Read each cell in shared
        // cursor order after the last sight release has finished.
        let terrain = self.resolved_terrain.as_ref();
        let mut walk = allocated_map_cells(
            self.playfield_bounds,
            self.playfield_size_height,
            self.fog,
            terrain,
            self.native_allocated_cell_cursor_slot,
            &context,
        );
        let cells = std::iter::from_fn(|| {
            next_allocated_map_cell_of(
                self.playfield_bounds,
                self.playfield_size_height,
                terrain,
                self.native_allocated_cell_cursor_slot,
                &mut walk,
                &context,
            )
        });
        self.fog.store_map_transition(owner, cells, transition);
        let fixes_fog = self.session.game_options().fog_of_war && rules.fixes_original_bugs();
        let reset = transition != MapTransition::Reveal;
        if fixes_fog && reset {
            self.fog.stamp_unmapped_objects_fogged(owner);
        }
        self.sight(owner, false, context);
        if fixes_fog && !reset {
            // Bulk reveal bypasses the callbacks that discard frozen views.
            self.fog.thaw_all_fogged_objects(owner);
        }
        if reset {
            self.fog.invalidate_whole_map_reveal_for_owner(owner);
        }
        self.fog.refresh_radar(owner);
    }
}
