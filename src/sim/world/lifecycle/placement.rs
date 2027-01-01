//! Cell marks of placement: Mark/UnMark (`mark_entity_put`,
//! `unmark_entity_remove`), building base-reservation rects and their
//! perimeter repair, BasePlan fill/invalidate, and drop-as-bomb.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::rule_policy::AiBasePolicy;
use crate::sim::cell_rect::{CellRect, resolve_reservation_real_cell, scan_cell_rect};
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::occupancy::{
    BUILDING_OCCUPATION_BIT, CellListInsertion, cell_list_layer_for_entity, entity_occupancy_cells,
};
use crate::sim::world::{ObjectSubstrate, Simulation};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::{
    RevealPosition, UninitContext, base_reservation_perimeter_rect, building_base_reservation_rect,
    building_base_reservation_repair_rect, packed_reservation_coord,
};
use crate::sim::anim_class::AnimStore;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::building_art::reposition_building_anim_slots;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;
use crate::sim::occupancy::HiddenOccupationGrid;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::discovery::discover_by_player;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::sim_navigation_rebuild::publish_recalculated_cells;

/// `BuildingClass::Unlimbo @ 0x00440580` calls
/// `FUN_0042F260 @ 0x0042F260` at `0x0044159D..0x004415B3` for
/// successful non-human BasePlan satisfaction.
pub(super) fn fill_base_plan_from_successful_building_unlimbo(
    entities: &EntityStore,
    session: &ScenarioSession,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    stable_id: u64,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let Some((owner, type_index, packed_cell, has_undeploy_target)) =
        entities.get(stable_id).and_then(|entity| {
            (entity.category().is_structure()
                && entity.seldom.type_facts.base_plan_type_index() >= 0)
                .then_some((
                    entity.owner(),
                    entity.seldom.type_facts.base_plan_type_index(),
                    crate::sim::base_plan::pack_base_plan_cell(
                        i32::from(entity.position.rx()),
                        i32::from(entity.position.ry()),
                    ),
                    entity.seldom.type_facts.base_plan_has_undeploy_target(),
                ))
        })
    else {
        return;
    };
    let policy = session.rule_policy();
    let Some(house) = houses.get_mut(&owner) else {
        return;
    };
    if house.is_controlled_by_human(policy) {
        return;
    }
    let _filled = house
        .base_plan_mut()
        .fill_successful_building(type_index, packed_cell, has_undeploy_target)
        .is_some();
    #[cfg(any(test, feature = "test-support"))]
    if _filled {
        trace_lifecycle_for_test(
            lifecycle_test_events,
            LifecycleTestEvent::BasePlanFilled { stable_id },
        );
    }
}

impl Simulation {
    /// `BuildingClass__Limbo @ 0x00445880` calls
    /// `FUN_0050A490 @ 0x0050A490` for BasePlan invalidation before the common
    /// Techno/Object concealment path. VERA has no map-editor runtime; every
    /// call to this lifecycle seam is therefore outside editor mode.
    pub(super) fn invalidate_base_plan_from_building_limbo(
        policy: AiBasePolicy,
        substrate: &ObjectSubstrate,
        houses: &mut Houses,
        stable_id: u64,
    ) {
        let Some((owner, type_index, packed_cell, is_base_defense, in_limbo)) = substrate
            .entities
            .get_with_status(stable_id)
            .and_then(|(entity, status)| {
                (entity.category().is_structure()
                    && entity.seldom.type_facts.base_plan_type_index() >= 0)
                    .then_some((
                        entity.owner(),
                        entity.seldom.type_facts.base_plan_type_index(),
                        crate::sim::base_plan::pack_base_plan_cell(
                            i32::from(entity.position.rx()),
                            i32::from(entity.position.ry()),
                        ),
                        entity.seldom.type_facts.base_plan_is_defense(),
                        status.in_limbo(),
                    ))
            })
        else {
            return;
        };
        if in_limbo {
            return;
        }
        if let Some(house) = houses.get_mut(&owner) {
            house.base_plan_mut().invalidate_limbo_building(
                type_index,
                packed_cell,
                is_base_defense,
                policy,
            );
        }
    }

    /// Test composite for [`begin_mark_entity_put`] +
    /// [`mark_building_cell_put`] + [`Self::finish_building_put`]
    /// (production DRAINs: `exit_land`, `try_reveal_entity_with_context`,
    /// `change_owner_inherited`).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mark_entity_put(
        &mut self,
        stable_id: u64,
        mut context: UninitContext<'_>,
    ) -> bool {
        match begin_mark_entity_put(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.object_placement_scope,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            context.reborrow(),
        ) {
            MarkPut::Done(ok) => ok,
            MarkPut::Building(put) => {
                for index in 0..put.linked_cell_count() {
                    mark_building_cell_put(
                        &mut self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.session,
                        &self.object_placement_scope,
                        &self.fog,
                        &mut self.houses,
                        &self.map,
                        &mut self.power_states,
                        &self.trigger_runtime,
                        stable_id,
                        &put,
                        index,
                        context.reborrow(),
                    );
                    self.apply_call_follow_ups(context.rules(), context.effects());
                }
                self.finish_building_put(stable_id, put, context)
            }
        }
    }
}

/// Mark(PUT) through the object's vt+0x124: `FootClass::Mark`
/// ([`crate::sim::movement::foot_mark::foot_mark_put`]) for Infantry, Unit
/// and Aircraft (`MarkPut::Done`), or the building transaction start for a
/// Structure (`MarkPut::Building`), whose CellPUTs then run via
/// [`mark_building_cell_put`] before [`Simulation::finish_building_put`].
#[must_use = "for MarkPut::Building, run mark_building_cell_put + drain then finish_building_put"]
pub(crate) fn begin_mark_entity_put(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    map: &mut WorldMap,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    context: UninitContext<'_>,
) -> MarkPut {
    let Some(entity) = substrate.entities.get(stable_id) else {
        return MarkPut::Done(false);
    };
    if !entity.category().is_structure() {
        return MarkPut::Done(foot_mark_put(
            playfield_bounds,
            object_placement_scope.depth(),
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            &mut map.zone_grid,
            &mut map.path_grid,
            &map.structure_navigation_cells,
            &mut map.resolved_terrain,
            &mut map.overlay_grid,
            power_states,
            triggers,
            stable_id,
            context.rules,
            context.registry(),
        ));
    }
    match begin_building_put(
        &mut substrate.entities,
        map.resolved_terrain.as_ref(),
        stable_id,
    ) {
        Some(put) => MarkPut::Building(put),
        None => MarkPut::Done(false),
    }
}

/// Link one footprint cell (`index`) of a Structure's `Mark(PUT)` and run
/// its CellPUT `discover_by_player`, leaving its discovery follow-ups for
/// the caller to drain before the next cell's link.
pub(crate) fn mark_building_cell_put(
    occupancy: &mut OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    houses: &mut Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    put: &BuildingPut,
    index: usize,
    context: UninitContext<'_>,
) {
    let Some(layer) = put.layer else {
        return;
    };
    let (rx, ry) = put.cells[index];
    let slot = entities.slot_of(stable_id);
    occupancy.add_with_slot(rx, ry, stable_id, slot, layer, None, put.insertion);
    discover_by_player(
        entities,
        call_follow_ups,
        interner,
        session,
        object_placement_scope,
        fog,
        houses,
        map,
        power_states,
        triggers,
        stable_id,
        Some((rx, ry)),
        context,
    );
}

impl Simulation {
    /// [`finish_building_put`] with the world's owners: the tail both puts
    /// share.
    pub(crate) fn finish_building_put(
        &mut self,
        stable_id: u64,
        put: BuildingPut,
        context: UninitContext<'_>,
    ) -> bool {
        let cells = put.cells.clone();
        let obstacle = set_destroyable_obstacle_cells_on_put(
            &self.substrate.entities,
            &self.interner,
            context.rules(),
            &mut self.map.resolved_terrain,
            stable_id,
            &cells,
        );
        let finished = finish_building_put(
            self.playfield_bounds(),
            &mut self.substrate.raw_cell_occupation,
            &mut self.substrate.hidden_occupation,
            &mut self.substrate.entities,
            &mut self.substrate.anims,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            self.map.resolved_terrain.as_ref(),
            self.map.bridge_state.as_ref(),
            self.map.overlay_grid.as_ref(),
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            stable_id,
            put,
            context,
        );
        if finished && obstacle {
            repair_destroyable_obstacle_zones(
                self.playfield_bounds(),
                &mut self.map.zone_grid,
                self.map.path_grid.as_deref(),
                self.map.resolved_terrain.as_ref(),
                self.map.bridge_state.as_ref(),
                &cells,
            );
        }
        finished
    }
}

/// Phobos `BuildingClass::Unlimbo` hook 0x440D01 for `IsDestroyableObstacle`:
/// the marked foundation classifies its cells as Wall (RecalcZoneType 0x483D8E)
/// before the cell publication rebuilds path/zone caches.
fn set_destroyable_obstacle_cells_on_put(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    stable_id: u64,
    cells: &[(u16, u16)],
) -> bool {
    if !rules.phobos() {
        return false;
    }
    let Some(object) = entities
        .get(stable_id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
    else {
        return false;
    };
    if !object.is_destroyable_obstacle() {
        return false;
    }
    let Some(terrain) = resolved_terrain.as_mut() else {
        return false;
    };
    for &cell in cells {
        terrain.recalc_destroyable_obstacle_at(cell, true);
    }
    true
}

fn repair_destroyable_obstacle_zones(
    playfield_bounds: Option<PlayfieldBounds>,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    cells: &[(u16, u16)],
) {
    let (Some(terrain), Some(path)) = (resolved_terrain, path_grid) else {
        return;
    };
    for &cell in cells {
        crate::sim::world::repair_zone_after_recalc(
            zone_grid_slot,
            path,
            terrain,
            bridge_state,
            playfield_bounds,
            cell,
            crate::sim::pathfinding::zone_incremental::ZoneRepairKind::AssignOrphaned,
        );
    }
}

/// Phobos `BuildingClass::Limbo` hook 0x445D87: recalculate the foundation
/// cells, keeping Wall when another marked destroyable-obstacle building still
/// occupies the cell.
fn restore_destroyable_obstacle_cells(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    cells: &[(u16, u16)],
) {
    if !rules.phobos() {
        return;
    }
    let Some(terrain) = resolved_terrain.as_mut() else {
        return;
    };
    for &(rx, ry) in cells {
        let mut occupied_by_obstacle = false;
        for member in substrate
            .occupancy
            .get(rx, ry)
            .into_iter()
            .flat_map(|occupants| {
                occupants.iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
            })
        {
            if !member.is_building {
                continue;
            }
            let Some(entity) = substrate.entities.get(member.entity_id) else {
                continue;
            };
            if !substrate
                .entities
                .status(member.entity_id)
                .is_some_and(|status| status.cell_marked())
            {
                continue;
            }
            if interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.is_destroyable_obstacle())
            {
                occupied_by_obstacle = true;
                break;
            }
        }
        terrain.recalc_destroyable_obstacle_at((rx, ry), occupied_by_obstacle);
    }
}

/// [`Self::mark_entity_put`] after a height write: SetHeight's Mark(PUT)
/// (`0x005F6009`) and a fall's (`0x005F3F58`). A Structure's CellPUT
/// discovery is left for the world
/// ([`super::leave_player_discovery`], sim-scale deviation): no
/// production caller lifts or drops a building, and a building already
/// on the map is known to the player its cells showed it to. A body of
/// its own rather than a mode of [`Self::mark_entity_put`]: a mode would
/// put [`super::discovery::discover_by_player`], which reaches the
/// re-entrant core, back in reach of every height write.
pub(crate) fn mark_entity_put_leaving_discovery(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    context: UninitContext<'_>,
) -> bool {
    let Some(entity) = substrate.entities.get(stable_id) else {
        return false;
    };
    if !entity.category().is_structure() {
        return foot_mark_put(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            &*structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            stable_id,
            context.rules,
            context.registry(),
        );
    }
    let Some(put) = begin_building_put(
        &mut substrate.entities,
        resolved_terrain.as_ref(),
        stable_id,
    ) else {
        return false;
    };
    if let Some(layer) = put.layer {
        for &(rx, ry) in &put.cells {
            substrate
                .occupancy
                .add(rx, ry, stable_id, layer, None, put.insertion);
            super::leave_player_discovery(
                object_placement_scope_depth,
                &mut substrate.entities,
                &mut substrate.discovery_follow_ups,
                interner,
                session,
                fog,
                &mut *houses,
                resolved_terrain.as_ref(),
                &mut *power_states,
                triggers,
                stable_id,
                (rx, ry),
                context.rules(),
            );
        }
    }
    let obstacle = set_destroyable_obstacle_cells_on_put(
        &substrate.entities,
        interner,
        context.rules(),
        resolved_terrain,
        stable_id,
        &put.cells,
    );
    let cells = put.cells.clone();
    let finished = finish_building_put(
        playfield_bounds,
        &mut substrate.raw_cell_occupation,
        &mut substrate.hidden_occupation,
        &mut substrate.entities,
        &mut substrate.anims,
        interner,
        building_upgrade_art_names,
        session,
        &mut *lifecycle_test_events,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        &mut *structure_navigation_cells,
        resolved_terrain.as_ref(),
        bridge_state,
        overlay_grid.as_ref(),
        &mut *smudge_grid_slot,
        &mut *dirty_cells,
        stable_id,
        put,
        context,
    );
    if finished && obstacle {
        repair_destroyable_obstacle_zones(
            playfield_bounds,
            zone_grid_slot,
            path_grid_slot.as_deref(),
            resolved_terrain.as_ref(),
            bridge_state,
            &cells,
        );
    }
    finished
}

/// The building transaction's rest after its cells link
/// ([`begin_building_put`]): the hidden and raw occupation, the cell
/// publication, the retained animations and the smudge clear.
fn finish_building_put(
    playfield_bounds: Option<PlayfieldBounds>,
    raw_occupation: &mut RawCellOccupationGrid,
    hidden_occupation: &mut HiddenOccupationGrid,
    entities: &mut EntityStore,
    anims: &mut AnimStore,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    session: &ScenarioSession,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    stable_id: u64,
    put: BuildingPut,
    context: UninitContext<'_>,
) -> bool {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let BuildingPut {
        cells,
        layer,
        foundation,
        hidden_profile,
        current_cell,
        width,
        height,
        ..
    } = put;
    if let Some(layer) = layer {
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut *lifecycle_test_events,
            LifecycleTestEvent::RawOccupationListLinked,
        );
        if layer == crate::sim::movement::locomotor::MovementLayer::Ground
            && let Some(affected) = hidden_profile.and_then(|profile| {
                hidden_occupation.enter_building(
                    current_cell,
                    &foundation,
                    profile,
                    Some((session.map_width(), session.map_height())),
                    context.rules.ares_form(),
                )
            })
        {
            entities.wake_hidden_cells(&affected);
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut *lifecycle_test_events,
                LifecycleTestEvent::HiddenOccupationEntered,
            );
        }
        for &(rx, ry) in &cells {
            raw_occupation.mark_ground(rx, ry, BUILDING_OCCUPATION_BIT);
        }
        #[cfg(any(test, feature = "test-support"))]
        if !cells.is_empty() {
            trace_lifecycle_for_test(
                &mut *lifecycle_test_events,
                LifecycleTestEvent::RawOccupationMarked,
            );
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(&mut *lifecycle_test_events, LifecycleTestEvent::CellMarked);
    // Building Mark43F180 -> PlaceDown5683C0 publishes AddContent and
    // Cell Recalc47D2B0 before returning. Keep the derived path view at
    // that boundary too; the marked structures remain its authority.
    publish_recalculated_cells(
        playfield_bounds,
        &*entities,
        interner,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        &mut *structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlays,
        context.rules(),
        &cells,
    );
    // BuildingMark43F738 moves its retained animations after PlaceDown
    // publishes the cells, before43F79B begins the smudge-clear scan.
    reposition_building_anim_slots(
        &*entities,
        &mut *anims,
        interner,
        building_upgrade_art_names,
        session,
        resolved_terrain,
        stable_id,
        context.rules(),
    );
    if let (Some(grid), Some(terrain)) = (smudge_grid_slot.as_mut(), resolved_terrain) {
        // BuildingMark43F79B..43F91E follows PlaceDown, visits the full
        // rectangle (including refinery holes), and clears by current
        // SmudgeData/Width rather than a placement-time origin cache.
        'sources: for dy in 0..height {
            for dx in 0..width {
                let source = (
                    (current_cell.0 as i16).wrapping_add(dx as i16),
                    (current_cell.1 as i16).wrapping_add(dy as i16),
                );
                let cleared = grid.clear_footprint_identity_at(
                    source,
                    &context.rules().smudge_types,
                    terrain,
                    |identity, at, _| {
                        // Cell4852D0 invalidates every target, including
                        // already-empty overlaps, without a radar write.
                        if matches!(
                            identity,
                            crate::map::cell_index::NativeCellIdentity::Real(_)
                        ) {
                            dirty_cells.mark_tactical((at.0 as u16, at.1 as u16));
                        }
                    },
                );
                if cleared.is_none() {
                    // Native faults here on an invalid type/zero divisor.
                    // Keep committed placement and earlier clear writes.
                    log::debug!("BuildingMark stopped an invalid smudge clear");
                    break 'sources;
                }
            }
        }
    }
    entities
        .status(stable_id)
        .is_some_and(|status| status.cell_marked())
}

/// Outcome of [`begin_mark_entity_put`].
#[must_use = "for MarkPut::Building, run mark_building_cell_put + drain then finish_building_put"]
pub(crate) enum MarkPut {
    Done(bool),
    Building(BuildingPut),
}

/// A Structure's Mark(PUT) as its cells are about to link
/// ([`begin_building_put`]).
pub(crate) struct BuildingPut {
    cells: Vec<(u16, u16)>,
    layer: Option<crate::sim::movement::locomotor::MovementLayer>,
    insertion: CellListInsertion,
    foundation: crate::rules::foundation::Foundation,
    hidden_profile: Option<crate::rules::object_type::BuildingHiddenOccupancyProfile>,
    current_cell: (u16, u16),
    width: u16,
    height: u16,
}

impl BuildingPut {
    /// Number of footprint cells that need CellPUT occupancy + discovery.
    pub(crate) fn linked_cell_count(&self) -> usize {
        if self.layer.is_some() {
            self.cells.len()
        } else {
            0
        }
    }
}

/// The building transaction's start (Building Mark `0x0043F180`): an
/// unmarked Structure is marked, with the cells it links and their layer.
/// `None` for a marked one, which Mark(PUT) leaves alone.
fn begin_building_put(
    entities: &mut EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
) -> Option<BuildingPut> {
    let (entity, status) = entities.get_mut_with_status(stable_id)?;
    if status.cell_marked() {
        return None;
    }
    status.lifecycle_mut().replace_cell_marked(true);
    let foundation = entity.seldom.type_facts.foundation().to_owned();
    let (width, height) = foundation.dimensions();
    Some(BuildingPut {
        cells: entity_occupancy_cells(entity),
        layer: cell_list_layer_for_entity(entity, *status, terrain),
        insertion: CellListInsertion::from_category(entity.category()),
        hidden_profile: entity.seldom.type_facts.building_hidden_occupancy(),
        current_cell: (entity.position.rx(), entity.position.ry()),
        foundation,
        width,
        height,
    })
}

/// IsCellInPlayfield (`0x00578460`, mode 1) of the Reveal position's
/// origin Cell, which AircraftClass::Unlimbo asks through `0x005785F0`
/// (`0x00414352`) for its Z ([`Self::unlimbo_z`]). Unbounded synthetic
/// fixtures retain their historical permissive behavior.
pub(super) fn reveal_position_is_in_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
    position: RevealPosition,
) -> bool {
    let Some(bounds) = playfield_bounds else {
        return true;
    };
    crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (i32::from(position.rx()), i32::from(position.ry())),
        Some(bounds),
        terrain,
    )
}

pub(crate) fn base_reservation_house_index(houses: &Houses, owner: InternedId) -> Option<i32> {
    // Active YR Full_Init constructs the complete HouseClass array before
    // Terrain/Techno map sections reveal objects. Scenario loading preserves
    // that order, so Reveal writes the final house-index bit immediately.
    if houses.is_empty() {
        return None;
    }
    let index = houses
        .index_of(owner)
        .and_then(|index| i32::try_from(index).ok());
    debug_assert!(
        index.is_some(),
        "base-reservation owner must be registered in the House array"
    );
    index
}

pub(super) fn mark_building_base_reservation_with_arg(
    substrate: &mut ObjectSubstrate,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    stable_id: u64,
    repair_only: bool,
) -> bool {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    // Only base planning uses the reservation grid and perimeter lists.
    // Occupation, visibility and the building's light are independent.
    if resolved_terrain
        .as_ref()
        .is_some_and(ResolvedTerrainGrid::is_picture)
    {
        return false;
    }
    let Some((owner, rect)) =
        base_reservation_writer(&substrate.entities, resolved_terrain.as_ref(), stable_id)
    else {
        return false;
    };
    let Some(house_index) = base_reservation_house_index(&*houses, owner) else {
        return false;
    };
    substrate
        .base_reservations
        .reserve_rect(resolved_terrain.as_ref(), rect, house_index);
    if let Some(house) = houses.get_mut(&owner) {
        house
            .base_reservation_mut()
            .update_bounds(rect.x, rect.y, rect.width, rect.height);
    } else {
        debug_assert!(false, "base-reservation owner must have HouseState");
    }
    if !repair_only {
        Simulation::update_base_reservation_perimeter_after_mark(
            &*substrate,
            &mut *houses,
            resolved_terrain,
            owner,
            house_index,
            rect,
        );
    }
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        lifecycle_test_events,
        LifecycleTestEvent::BaseReservationMarked,
    );
    true
}

impl Simulation {
    fn update_base_reservation_perimeter_after_mark(
        substrate: &ObjectSubstrate,
        houses: &mut Houses,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        owner: InternedId,
        house_index: i32,
        rect: CellRect,
    ) {
        scan_cell_rect(base_reservation_perimeter_rect(rect), |x, y| {
            let neighbor_mask = substrate.base_reservations.house_reservation_neighbor_mask(
                resolved_terrain.as_ref(),
                x,
                y,
                house_index,
            );
            let packed = packed_reservation_coord(x, y);
            if let Some(house) = houses.get_mut(&owner) {
                match neighbor_mask {
                    0x0000_00ff => house.base_reservation_mut().remove_perimeter_cell(packed),
                    1..=0x0000_00fe => house
                        .base_reservation_mut()
                        .append_perimeter_cell_if_absent(packed),
                    0 | u32::MAX => {}
                    _ => unreachable!("neighbor mask is eight bits or the absent-center sentinel"),
                }
            }
            true
        });
    }

    fn update_base_reservation_perimeter_after_clear(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        owner: InternedId,
        house_index: i32,
        rect: CellRect,
    ) {
        scan_cell_rect(base_reservation_perimeter_rect(rect), |x, y| {
            let neighbor_mask = substrate.base_reservations.house_reservation_neighbor_mask(
                resolved_terrain.as_ref(),
                x,
                y,
                house_index,
            );
            let packed = packed_reservation_coord(x, y);
            match neighbor_mask {
                0x0000_00ff => {
                    if let Some(house) = houses.get_mut(&owner) {
                        house.base_reservation_mut().remove_perimeter_cell(packed);
                    }
                }
                1..=0x0000_00fe => {
                    if let Some(house) = houses.get_mut(&owner) {
                        house
                            .base_reservation_mut()
                            .append_perimeter_cell_if_absent(packed);
                    }
                }
                0 | u32::MAX => {
                    if let Some(house) = houses.get_mut(&owner) {
                        house.base_reservation_mut().remove_perimeter_cell(packed);
                    }
                    // Native resolves the center again before the extra clear.
                    substrate
                        .base_reservations
                        .clear(resolved_terrain.as_ref(), x, y, house_index);
                }
                _ => unreachable!("neighbor mask is eight bits or the absent-center sentinel"),
            }
            true
        });
    }
}

/// The rectangle of the base-reservation writer `0x00455F10`: Location's cell
/// less `AIBaseSpacing=`, the foundation plus twice the spacing.
fn base_reservation_writer(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
) -> Option<(InternedId, CellRect)> {
    let (entity, status) = entities.get_with_status(stable_id)?;
    let spacing = entity.seldom.type_facts.base_reservation_spacing()?;
    // Ares IsBaseNormal (10011810, hooks 0x00440C08 Unlimbo and
    // 0x00456370 the neighbour repair): a delivered building marked
    // NoBaseNormal reserves no base space.
    (entity.category().is_structure()
        && entity.unit_delivery_provides_base_space()
        && status.is_object_alive()
        && !status.in_limbo()
        && status.cell_marked()
        && cell_list_layer_for_entity(entity, status, terrain)
            == Some(crate::sim::movement::locomotor::MovementLayer::Ground))
    .then(|| {
        (
            entity.owner(),
            building_base_reservation_rect(
                entity.position.rx(),
                entity.position.ry(),
                entity.seldom.type_facts.foundation(),
                spacing,
            ),
        )
    })
}

/// The base-reservation clear and neighbor repair `0x004561F0` that Building
/// Limbo calls (`0x00445A9A`), over the same rectangle from Location's cell.
pub(super) fn clear_building_base_reservation_and_repair(
    substrate: &mut ObjectSubstrate,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    stable_id: u64,
) -> bool {
    if resolved_terrain
        .as_ref()
        .is_some_and(ResolvedTerrainGrid::is_picture)
    {
        return false;
    }
    let Some((entity, status)) = substrate.entities.get_with_status(stable_id) else {
        return false;
    };
    let Some(spacing) = entity.seldom.type_facts.base_reservation_spacing() else {
        return false;
    };
    // Ares IsBaseNormal at Limbo's test (hook 0x00445A72): NoBaseNormal
    // skips the clear.
    if !entity.category().is_structure()
        || !entity.unit_delivery_provides_base_space()
        || !status.cell_marked()
        || cell_list_layer_for_entity(entity, status, resolved_terrain.as_ref())
            != Some(crate::sim::movement::locomotor::MovementLayer::Ground)
    {
        return false;
    }
    let owner = entity.owner();
    let rect = building_base_reservation_rect(
        entity.position.rx(),
        entity.position.ry(),
        entity.seldom.type_facts.foundation(),
        spacing,
    );
    let (foundation_width, foundation_height) = entity.seldom.type_facts.foundation().dimensions();
    let repair_rect = building_base_reservation_repair_rect(
        entity.position.rx(),
        entity.position.ry(),
        foundation_width,
        foundation_height,
        spacing,
    );
    let Some(house_index) = base_reservation_house_index(&*houses, owner) else {
        return false;
    };

    substrate
        .base_reservations
        .clear_rect(resolved_terrain.as_ref(), rect, house_index);
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        lifecycle_test_events,
        LifecycleTestEvent::BaseReservationCleared,
    );

    // The native repair scan happens while this building is still linked in
    // the ground list. Each lookup selects only the first Building and calls
    // its repair-only writer immediately; identities are not deduplicated.
    scan_cell_rect(repair_rect, |x, y| {
        let neighbor_id =
            resolve_reservation_real_cell(resolved_terrain.as_ref(), x, y).and_then(|(rx, ry)| {
                substrate.occupancy.first_building_on_layer(
                    rx,
                    ry,
                    crate::sim::movement::locomotor::MovementLayer::Ground,
                )
            });
        if let Some(neighbor_id) = neighbor_id
            && neighbor_id != stable_id
        {
            mark_building_base_reservation_with_arg(
                substrate,
                lifecycle_test_events,
                houses,
                resolved_terrain,
                neighbor_id,
                true,
            );
        }
        true
    });
    Simulation::update_base_reservation_perimeter_after_clear(
        &mut *substrate,
        &mut *houses,
        resolved_terrain,
        owner,
        house_index,
        rect,
    );
    true
}

impl Simulation {
    /// Mark(REMOVE) through the object's vt+0x124: `FootClass::Mark`
    /// ([`crate::sim::movement::foot_mark::foot_mark_remove`]) for Infantry, Unit and Aircraft, the
    /// building transaction below for a Structure. Kratos StandSync uses the
    /// Structure arm to drop a building Stand's multi-cell foundation.
    pub(crate) fn unmark_entity_remove(
        &mut self,
        stable_id: u64,
        context: UninitContext<'_>,
    ) -> bool {
        unmark_entity_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            stable_id,
            context,
        )
    }
}

/// Mark(REMOVE) through the object's vt+0x124: `FootClass::Mark`
/// ([`crate::sim::movement::foot_mark::foot_mark_remove`]) for Infantry, Unit and Aircraft, the
/// building transaction below for a Structure.
pub(crate) fn unmark_entity_remove(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    stable_id: u64,
    context: UninitContext<'_>,
) -> bool {
    let Some((entity, status)) = substrate.entities.get_mut_with_status(stable_id) else {
        return false;
    };
    if !entity.category().is_structure() {
        return foot_mark_remove(
            playfield_bounds,
            substrate,
            interner,
            lifecycle_test_events,
            zone_grid_slot,
            path_grid_slot,
            &*structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            stable_id,
            context.rules,
            context.registry(),
        );
    }
    if !status.cell_marked() {
        return false;
    }
    let was_destroyable_obstacle = context.rules.phobos()
        && interner
            .object_type(entity.type_ref(), context.rules)
            .is_some_and(|object| object.is_destroyable_obstacle());
    status.lifecycle_mut().replace_cell_marked(false);
    let cells = entity_occupancy_cells(entity);
    let layer = cell_list_layer_for_entity(entity, *status, resolved_terrain.as_ref());
    let foundation = entity.seldom.type_facts.foundation().to_owned();
    let hidden_profile = entity.seldom.type_facts.building_hidden_occupancy();
    let current_cell = (entity.position.rx(), entity.position.ry());
    if let Some(layer) = layer {
        for &(rx, ry) in &cells {
            substrate
                .occupancy
                .remove_on_layer(rx, ry, stable_id, layer);
        }
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut *lifecycle_test_events,
            LifecycleTestEvent::RawOccupationListUnlinked,
        );
        if layer == crate::sim::movement::locomotor::MovementLayer::Ground
            && let Some(affected) = hidden_profile.and_then(|profile| {
                substrate.hidden_occupation.exit_building(
                    current_cell,
                    &foundation,
                    profile,
                    Some((session.map_width(), session.map_height())),
                    context.rules.ares_form(),
                )
            })
        {
            substrate.entities.wake_hidden_cells(&affected);
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut *lifecycle_test_events,
                LifecycleTestEvent::HiddenOccupationExited,
            );
        }
        for &(rx, ry) in &cells {
            substrate
                .raw_cell_occupation
                .clear_ground(rx, ry, BUILDING_OCCUPATION_BIT);
        }
        #[cfg(any(test, feature = "test-support"))]
        if !cells.is_empty() {
            trace_lifecycle_for_test(
                &mut *lifecycle_test_events,
                LifecycleTestEvent::RawOccupationCleared,
            );
        }
    }
    if was_destroyable_obstacle {
        restore_destroyable_obstacle_cells(
            substrate,
            interner,
            context.rules(),
            resolved_terrain,
            &cells,
        );
    }
    // Building Mark43F180 -> PlaceUp5687F0 unlinks each Cell47EA90,
    // clears occupation453DC0 and recalculates47D2B0 before Conceal
    // resumes at5F4D73. Fatal Bullet receivers can remove Logic here,
    // so no later object/frame visit may be required to release the path.
    // Executed shared death path: tools/spatial_oracle/
    // building_death_anims_joined_stock_smudges.json (building_mark).
    // This projects current marked owners, retaining overlapping or
    // still-marked dying structures; it adds no RNG/timer/detach work.
    publish_recalculated_cells(
        playfield_bounds,
        &substrate.entities,
        interner,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        &mut *structure_navigation_cells,
        resolved_terrain.as_ref(),
        bridge_state,
        overlay_grid.as_ref(),
        context.rules(),
        &cells,
    );
    if was_destroyable_obstacle {
        repair_destroyable_obstacle_zones(
            playfield_bounds,
            zone_grid_slot,
            path_grid_slot.as_deref(),
            resolved_terrain.as_ref(),
            bridge_state,
            &cells,
        );
    }
    true
}

impl Simulation {
    /// ObjectClass::DropAsBomb5F4160: latch the fall before removing the
    /// old layer, clear OnBridge, then re-enter the ground list. Location,
    /// FallRate, parachute byte and locomotor order remain authoritative.
    /// Native multi-cell content hooks differ from full teardown Mark:
    /// neither building smudges nor unrelated track reservations are retired.
    /// Residual: hidden-building content callbacks beyond this relayer.
    #[cfg(test)]
    pub(crate) fn drop_as_bomb(&mut self, stable_id: u64, context: UninitContext<'_>) {
        drop_as_bomb(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            context,
        )
    }
}

/// ObjectClass::DropAsBomb5F4160: latch the fall before removing the
/// old layer, clear OnBridge, then re-enter the ground list. Location,
/// FallRate, parachute byte and locomotor order remain authoritative.
/// Native multi-cell content hooks differ from full teardown Mark:
/// neither building smudges nor unrelated track reservations are retired.
/// Residual: hidden-building content callbacks beyond this relayer.
pub(crate) fn drop_as_bomb(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    context: UninitContext<'_>,
) {
    let rules = context.rules;
    use crate::sim::movement::locomotor::MovementLayer;
    let Some((entity, status)) = substrate.entities.get_with_status(stable_id) else {
        return;
    };
    let cells = entity_occupancy_cells(entity);
    let sub_cell = entity.sub_cell();
    let insertion = CellListInsertion::from_category(entity.category());
    let old_layer = cell_list_layer_for_entity(entity, status, resolved_terrain.as_ref());
    let world_z = crate::sim::movement::ground_pose::object_world_z_leptons(
        entity,
        status.on_bridge(),
        resolved_terrain.as_ref(),
    );
    substrate
        .entities
        .get_mut(stable_id)
        .unwrap()
        .begin_bomb_fall();
    let foot = substrate.entities.get(stable_id).is_some_and(|entity| {
        matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        )
    });
    if foot {
        foot_mark_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            stable_id,
            rules,
            context.registry(),
        );
    } else {
        for &(rx, ry) in &cells {
            substrate.occupancy.remove_on_layer(
                rx,
                ry,
                stable_id,
                old_layer.unwrap_or(MovementLayer::Ground),
            );
        }
    }
    substrate.display.remove(stable_id);
    let (entity, status) = substrate
        .entities
        .get_mut_with_status(stable_id)
        .expect("member remains represented");
    status.on_bridge_mut().store(false);
    entity.position.put_z(world_z);
    Simulation::submit_entity_display(
        interner,
        &mut *substrate,
        &*resolved_terrain,
        stable_id,
        rules,
    );
    if foot {
        foot_mark_put(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            stable_id,
            rules,
            context.registry(),
        );
    } else {
        let slot = substrate.entities.slot_of(stable_id);
        for &(rx, ry) in &cells {
            substrate.occupancy.add_with_slot(
                rx,
                ry,
                stable_id,
                slot,
                MovementLayer::Ground,
                sub_cell,
                insertion,
            );
        }
    }
    //5F41D0..5F4218: Foot's active Is_Moving chooses the shared
    // locomotor occupation release or the owner's raw Location receiver.
    if let Some(entity) = substrate.entities.get(stable_id)
        && matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        )
        && entity.locomotor.is_some()
    {
        let moving = crate::sim::movement::motion_query::is_moving(entity).unwrap_or(false);
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        if moving {
            locomotor_mark_all_occupation_bits(
                substrate,
                lifecycle_test_events,
                &*path_grid_slot,
                &*resolved_terrain,
                stable_id,
                false,
                rules.ares_form(),
            );
        } else {
            Simulation::object_raw_receiver_at(
                &mut *substrate,
                &*path_grid_slot,
                &*resolved_terrain,
                stable_id,
                coord,
                false,
                rules.ares_form(),
            );
        }
    }
}

impl Simulation {
    /// Fixture boundary: puts a fixture object on the map and marks it
    /// (idempotent). Fixtures are constructed in Limbo, which Mark refuses
    /// (`0x005F5854`), so this clears InLimbo first.
    #[cfg(any(test, feature = "test-support"))]
    pub fn add_entity_occupancy(&mut self, stable_id: u64) {
        if let Some(status) = self.substrate.entities.status_mut(stable_id) {
            status.lifecycle_mut().leave_limbo();
        }
        let _ = self.mark_entity_put(stable_id, UninitContext::default());
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// Fixture boundary; common lifecycle code calls the private unmark
    /// transaction instead.
    pub fn remove_entity_occupancy(&mut self, stable_id: u64) {
        unmark_entity_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            stable_id,
            UninitContext::default(),
        );
    }
}
