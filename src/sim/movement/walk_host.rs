//! World placement corridors of Walk75AEC0: boundary75C117 and completion75BD7D.
//! walk_step owns the paid numeric approach; this owner supplies synchronous
//! Mark/PerCell placement before the pass tail.
use super::ground_pose;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::mech::mech_crush_ahead;
use crate::sim::movement::track_host::track_survives;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::walk_head::walk_find_sub_cell_dest;
use crate::sim::movement::walk_path::walk_stop_moving;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::{
    components::DriveCoord,
    world::{FrameEffects, Simulation},
};

#[cfg(all(test, tests_sim_movement))]
#[path = "walk_completion_tests.rs"]
mod tests;

impl Simulation {
    /// Walk75BE42..75BF64 runs after PerCell and reloads the live destination.
    /// The Infantry setter may refuse; the separate speed/Stop suffix still runs.
    /// Original executable comparison: tools/spatial_oracle/walk_completion.
    #[cfg(test)]
    pub(crate) fn finish_walk_navigation(
        &mut self,
        id: u64,
        rules: &RuleSet,
    ) -> Result<(), String> {
        finish_walk_navigation(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
        )
    }
}

/// Walk75BE42..75BF64 runs after PerCell and reloads the live destination.
/// The Infantry setter may refuse; the separate speed/Stop suffix still runs.
/// Original executable comparison: tools/spatial_oracle/walk_completion.
pub(crate) fn finish_walk_navigation(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let Some((actor, status)) = substrate.entities.get_with_status(id) else {
        return Ok(());
    };
    if !status.is_object_alive() || status.in_limbo() || actor.is_falling_down() {
        return Ok(());
    }
    let Some(loco) = actor.locomotor.as_ref().filter(|l| {
        matches!(
            l.active_kind(),
            crate::rules::locomotor_type::LocomotorKind::Walk
                | crate::rules::locomotor_type::LocomotorKind::Mech
        )
    }) else {
        return Ok(());
    };
    let destination = loco.walk_destination();
    let arrived = if let Some(destination) = destination {
        // Foot+4C may supply a retained head or Tube exit after PerCell;
        // the physical XYZ alone is not the navigation coordinate owner.
        let current =
            super::foot_coordinate::navigation_coordinate(actor, resolved_terrain.as_ref())?;
        let position = if loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech {
            // 5B12FF tests the physical cell before the Foot's navigation Z.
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
    if arrived {
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        if let Some(actor) = substrate.entities.get_mut(id) {
            //75BF38 invokes Foot4D3710(0.0), independently of setter admission.
            actor
                .foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
            if let Some(loco) = actor.locomotor.as_mut() {
                loco.set_step_head(None);
            }
        }
        let answer = walk_stop_moving(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            terrain_objects,
            session,
            debug_tools,
            &mut *rng,
            fog,
            alliances,
            &mut *lifecycle_test_events,
            &mut *sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        );
        answer?;
    }
    Ok(())
}

/// Walk75C117..75C1AE relinks current XYZ while retaining the paid head
/// and Foot path entry. This corridor does not invoke PerCell.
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
    ) -> Result<bool, crate::sim::world::FrameAdvanceError> {
        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            id,
            rules,
            registry,
        );
        let (mech, deferred_followers) = {
            let Some((e, status)) = self.substrate.entities.get_mut_with_status(id) else {
                return Ok(false);
            };
            let head = e
                .locomotor
                .as_ref()
                .and_then(|l| l.step_head())
                .unwrap_or(head);
            super::path_markers::consume_walk_path_replay(e.navigation.path_replay_mut());
            // Update position at the completed head; only split the borrow when a
            // parasite eater or open-topped riders must follow before updating height.
            let changed = ground_pose::position_world_coord(&e.position) != head;
            e.position.put_location(head);
            let eater = (changed && rules.parasite_follows_set_location())
                .then(|| e.parasite().eater())
                .flatten();
            let has_passengers = changed
                && e.passenger_role()
                    .cargo()
                    .is_some_and(|cargo| !cargo.passengers().is_empty());
            if eater.is_some() || has_passengers {
                (false, Some((head, eater, has_passengers)))
            } else {
                e.navigation
                    .path_replay_mut()
                    .rebase((e.position.rx() as i16, e.position.ry() as i16));
                let on_bridge = status.on_bridge();
                e.position.set_height(
                    on_bridge,
                    0,
                    self.map.resolved_terrain.as_ref(),
                    self.map.path_grid.as_deref(),
                );
                e.navigation.path_runtime_mut().clear_blockage();
                let mech = e.locomotor.as_ref().is_some_and(|l| {
                    l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech
                });
                if !mech {
                    let (sub_x, sub_y) = (e.position.sub_x(), e.position.sub_y());
                    e.seldom.sub_cell.hold_offset(sub_x, sub_y);
                }
                (mech, None)
            }
        };
        let mech = if let Some((head, eater, has_passengers)) = deferred_followers {
            if let Some(eater) = eater {
                ground_pose::foot_set_location(
                    &mut self.substrate.entities,
                    eater,
                    head,
                    rules,
                    &self.interner,
                );
            }
            if has_passengers {
                crate::sim::passenger::open_topped_riders_follow(
                    &mut self.substrate.entities,
                    id,
                    rules,
                    &self.interner,
                );
            }
            let Some((e, status)) = self.substrate.entities.get_mut_with_status(id) else {
                return Ok(false);
            };
            e.navigation
                .path_replay_mut()
                .rebase((e.position.rx() as i16, e.position.ry() as i16));
            let on_bridge = status.on_bridge();
            e.position.set_height(
                on_bridge,
                0,
                self.map.resolved_terrain.as_ref(),
                self.map.path_grid.as_deref(),
            );
            e.navigation.path_runtime_mut().clear_blockage();
            let mech = e
                .locomotor
                .as_ref()
                .is_some_and(|l| l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech);
            if !mech {
                let (sub_x, sub_y) = (e.position.sub_x(), e.position.sub_y());
                e.seldom.sub_cell.hold_offset(sub_x, sub_y);
            }
            mech
        } else {
            mech
        };
        //75BE18: FindSubCellDest(null) retires the head, clearing its raw
        //bits and marking the Foot's own.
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
        .map_err(|cause| crate::sim::world::FrameAdvanceError {
            tick: self.session.tick(),
            binary_frame: self.session.binary_frame(),
            entity_id: id,
            cause,
        })?;
        if !self.substrate.call_follow_ups.is_empty() {
            self.apply_call_follow_ups(rules, effects);
        }
        //75BE20..75BE2F calls Foot4D3710(0.0) for the -1 path head BEFORE
        //PerCell can conceal a boarding passenger and skip the finish suffix.
        //An intermediate head retains its fraction. Native execution controls:
        //tools/spatial_oracle/foot_speed_owner.walk_arrival.json (Steam gamemd).
        if let Some(e) = self
            .substrate
            .entities
            .get_mut_if(id, |e| e.navigation.path_replay().remaining_directions().is_empty())
        {
            e.foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        }
        // Mech 5B12A1..5B136C enables Unit raw occupation and settles
        // navigation before Per_Cell_Process. Walk settles after the callback.
        if mech {
            self.substrate.entities.resume_foot_occupation(id);
            let finished = finish_walk_navigation(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            if !self.substrate.call_follow_ups.is_empty() {
                self.apply_call_follow_ups(rules, effects);
            }
            finished.map_err(|cause| crate::sim::world::FrameAdvanceError {
                tick: self.session.tick(),
                binary_frame: self.session.binary_frame(),
                entity_id: id,
                cause,
            })?;
        }
        //75BE3C: Per_Cell_Process(2); 75BE42..75BE69 then leaves at 75C1F1
        //for a dead, limboed or falling owner.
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
            let finished = finish_walk_navigation(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            if !self.substrate.call_follow_ups.is_empty() {
                self.apply_call_follow_ups(rules, effects);
            }
            finished.map_err(|cause| crate::sim::world::FrameAdvanceError {
                tick: self.session.tick(),
                binary_frame: self.session.binary_frame(),
                entity_id: id,
                cause,
            })?;
        }
        foot_mark_put(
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
            id,
            rules,
            registry,
        );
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
