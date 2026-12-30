//! Walking pays for the approach in the movement pass. Here a step
//! changes cell ownership and runs the arrival callbacks in order.
use super::ground_pose;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::mech::mech_crush_ahead;
use crate::sim::movement::track_host::track_survives;
use crate::sim::movement::walk_head::walk_find_sub_cell_dest;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::{
    components::DriveCoord,
    world::{FrameAdvanceError, FrameEffects, Simulation},
};

#[cfg(all(test, tests_sim_movement))]
#[path = "walk_completion_tests.rs"]
mod tests;

fn walk_arrived(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Result<bool, String> {
    let active_tube = entities.active_tube(id);
    let Some((actor, status)) = entities.get_with_status(id) else {
        return Ok(false);
    };
    if !status.is_object_alive() || status.in_limbo() || entities.is_falling_down(id) {
        return Ok(false);
    }
    let Some(loco) = actor.locomotor.as_ref().filter(|l| {
        matches!(
            l.active_kind(),
            crate::rules::locomotor_type::LocomotorKind::Walk
                | crate::rules::locomotor_type::LocomotorKind::Mech
        )
    }) else {
        return Ok(false);
    };
    let destination = loco.walk_destination();
    let arrived = if let Some(destination) = destination {
        // A retained step head or tube exit can still supply the navigation height.
        let current = super::foot_coordinate::navigation_coordinate(actor, active_tube, terrain)?;
        let position = if loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech {
            // A mech compares its physical cell and its navigation height.
            ground_pose::position_world_coord(&actor.position)
        } else {
            current
        };
        super::foot_path::coord_cell(position) == super::foot_path::coord_cell(destination)
            && current.z.wrapping_sub(destination.z).wrapping_abs()
                < 2 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
    } else {
        true
    };
    Ok(arrived)
}

impl Simulation {
    /// An infantryman may refuse to clear its destination. Even then the
    /// step head, speed and stop callback must settle once.
    pub(in crate::sim) fn finish_walk_navigation(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), FrameAdvanceError> {
        let finished = walk_arrived(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        )
        .and_then(|arrived| {
            if !arrived {
                return Ok(());
            }
            self.assign_null_destination(id, rules);
            if let Some(actor) = self.substrate.entities.get_mut(id) {
                actor
                    .foot_speed
                    .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
                if let Some(loco) = actor.locomotor.as_mut() {
                    loco.set_step_head(None);
                }
            }
            self.walk_stop_moving(id, rules)
        });
        if !self.substrate.call_follow_ups.is_empty() {
            self.apply_call_follow_ups(rules, effects);
        }
        finished.map_err(|cause| FrameAdvanceError {
            tick: self.session.tick(),
            binary_frame: self.session.binary_frame(),
            entity_id: id,
            cause,
        })
    }
}

/// Relink the current position. This boundary keeps the paid head
/// and path entry and does not run the arrival callbacks.
pub(crate) fn run_walk_boundary(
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
    id: u64,
    coord: DriveCoord,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(old_cell) = substrate
        .entities
        .get(id)
        .map(|e| (e.position.rx(), e.position.ry()))
    else {
        return;
    };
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
        id,
        rules,
        registry,
    );
    //75C12E: SetLocation (vt+0x1B4).
    ground_pose::foot_set_location(&mut substrate.entities, id, coord, rules, interner);
    let Some((e, status)) = substrate.entities.get_mut_with_status(id) else {
        return;
    };
    let cell = (e.position.rx(), e.position.ry());
    // Recalc may replace the canonical PathGrid. Read its current cell
    // flags after REMOVE, then SetHeight samples current resolved terrain.
    let update = super::movement_bridge::resolve_cell_transition_bridge_state(
        &mut e.position,
        path_grid_slot.as_deref(),
        resolved_terrain.as_ref(),
        old_cell,
        cell,
        status.on_bridge(),
    );
    super::movement_bridge::apply_bridge_layer_state(
        &mut e.locomotor,
        status.on_bridge_mut(),
        update,
    );
    let on_bridge = status.on_bridge();
    e.position.set_height(
        on_bridge,
        0,
        resolved_terrain.as_ref(),
        path_grid_slot.as_deref(),
    );
    // OccupancyGrid is a list projection, not an independent subcell
    // reservation chooser. The current coordinate supplies its slot.
    if e.locomotor
        .as_ref()
        .is_some_and(|l| l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Walk)
    {
        e.seldom
            .sub_cell
            .hold(crate::sim::cell_kernel::infantry_preferred_spot(
                crate::sim::cell_kernel::CellQueryPoint {
                    x: coord.x,
                    y: coord.y,
                },
            ));
        e.navigation.path_runtime_mut().clear_blockage();
    }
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
        id,
        rules,
        registry,
    );
    //75C1EA: the boundary placement tail clears +68A after Mark(PUT).
    //This is not the post-PerCell dead/limbo/falling exit at75C1F1.
    if let Some(e) = substrate.entities.get_mut(id) {
        e.navigation.path_runtime_mut().clear_scold_latch();
    }
}

impl Simulation {
    pub(crate) fn run_completed_walk_step(
        &mut self,
        id: u64,
        head: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        self.foot_mark_remove(id, rules, registry);
        let entities = &mut self.substrate.entities;
        let Some(actor) = entities.get_mut(id) else {
            return Ok(false);
        };
        let head = actor
            .locomotor
            .as_ref()
            .and_then(|l| l.step_head())
            .unwrap_or(head);
        super::path_markers::consume_walk_path_replay(actor.navigation.path_replay_mut());
        // Attached riders and a parasite follow the new position before
        // the actor settles onto the bridge or terrain.
        ground_pose::foot_set_location(entities, id, head, rules, &self.interner);
        let Some((actor, status)) = entities.get_mut_with_status(id) else {
            return Ok(false);
        };
        let pos = &mut actor.position;
        actor
            .navigation
            .path_replay_mut()
            .rebase((pos.rx() as i16, pos.ry() as i16));
        pos.set_height(
            status.on_bridge(),
            0,
            self.map.resolved_terrain.as_ref(),
            self.map.path_grid.as_deref(),
        );
        actor.navigation.path_runtime_mut().clear_blockage();
        let mech = actor
            .locomotor
            .as_ref()
            .is_some_and(|l| l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech);
        if !mech {
            actor.seldom.sub_cell.hold_offset(pos.sub_x(), pos.sub_y());
        }
        // Retiring the head returns the subcell to the actor.
        walk_find_sub_cell_dest(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.interner,
            &mut self.scenario_rng,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            id,
            None,
            rules,
            registry,
        )
        .map_err(|cause| FrameAdvanceError {
            tick: self.session.tick(),
            binary_frame: self.session.binary_frame(),
            entity_id: id,
            cause,
        })?;
        if !self.substrate.call_follow_ups.is_empty() {
            self.apply_call_follow_ups(rules, effects);
        }
        // A final step loses its speed before boarding can hide the
        // passenger. An intermediate head retains its fraction.
        if let Some(e) = self.substrate.entities.get_mut_if(id, |e| {
            e.navigation.path_replay().remaining_directions().is_empty()
        }) {
            e.foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        }
        // Mechs claim the cell and settle before its callbacks.
        // Infantry settle afterwards, provided they survived.
        if mech {
            self.substrate.entities.resume_foot_occupation(id);
            self.finish_walk_navigation(id, rules, effects)?;
        }
        let changed = self.per_cell_process(
            id,
            super::per_cell::PerCellReason::Arrival,
            rules,
            registry,
            effects,
        )?;
        if !track_survives(&self.substrate.entities, id) {
            return Ok(changed);
        }
        if mech {
            mech_crush_ahead(
                &mut self.substrate.entities,
                &self.interner,
                &self.map.resolved_terrain,
                self.map.overlay_grid.as_ref(),
                id,
                rules,
            );
        } else {
            self.finish_walk_navigation(id, rules, effects)?;
        }
        self.foot_mark_put(id, rules, registry);
        //75BF77 follows the final Mark(PUT). The earlier post-PerCell exits
        //jump to75C1F1 and must retain the byte on a surviving object.
        if let Some(e) = self
            .substrate
            .entities
            .get_mut_if(id, |e| e.navigation.path_runtime().scold_latch_raw() != 0)
        {
            e.navigation.path_runtime_mut().clear_scold_latch();
        }
        Ok(changed)
    }
}
