//! Walk75B59C..75BCBD: live Foot admission and the fresh-head response.
//!
//! The movement pass suspends before this owner so Foot+1AC reads the complete
//! Simulation. Its raw code is consumed here once; Clear never encounters the
//! route adapter's grid, cliff or occupancy classifiers. Native comparisons:
//! tools/spatial_oracle/walk_prehead_response (callee boundaries documented there).
//!
//! The shared Cell Scatter owner retains its existing per-occupant displacement
//! residuals. Infantry's +4F8 handoff from an unpiggybacked Jumpjet to Walk is
//! a separate locomotor mechanism; its continuation is reported explicitly.

use super::foot_path::{FindPathResult, coord_cell};
use super::ground_pose;
use super::infantry_entry::InfantryEntryArgs;
use super::locomotor::MovementLayer;
use super::movement_tick::{FootPathRequest, WalkAdmissionRequest};
use super::track_fresh::BlockingObject;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_kernel::native_xyz_distance;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_override_movement_blocker;
use crate::sim::movement::cell_contact::uncloak_cell_contacts;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::mech::mech_crush_ahead;
use crate::sim::movement::path_batch::batched_code2_urgency;
use crate::sim::movement::track_fresh::find_blocking_object;
use crate::sim::movement::track_fresh::scatter_cell_contacts;
use crate::sim::movement::track_fresh::track_stop_band;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::tube_movement::walk_tube_head;
use crate::sim::movement::walk_head::walk_find_sub_cell_dest;
use crate::sim::movement::walk_path::walk_stop_moving;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_overlay;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::fixed_math::SIM_ZERO;
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

impl Simulation {
    /// Resume the same Process at75B302 after releasing its mutable entity
    /// borrow: a tube word ends it ([`Self::walk_tube_head`]); otherwise the
    /// admission at75B59C. A retry returns the same visit for75AEC0(false)'s
    /// Find_Path; every other answer completes this fresh-head Process
    /// invocation.
    pub(crate) fn run_walk_admission_request(
        &mut self,
        request: WalkAdmissionRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Option<FootPathRequest>, String> {
        let id = request.entity_id;
        let tube = walk_tube_head(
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
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if tube? {
            return Ok(None);
        }
        #[cfg(any(test, feature = "test-support"))]
        self.export_bridge_engineer_entry_inputs(id, rules, "walk-prehead");
        let (actor, status) = self
            .substrate
            .entities
            .get_with_status(id)
            .ok_or("retired Walk admission owner")?;
        let physical = ground_pose::position_world_coord(&actor.position);
        let on_bridge = status.on_bridge();
        //75B302 retains the original word for+1AC. Only the coordinate
        //vector uses &7 at75B5A7; an empty (-1) word therefore selects NW.
        let direction = actor
            .navigation
            .path_replay()
            .remaining_directions()
            .first()
            .map_or(-1, |direction| i32::from(*direction));
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[(direction & 7) as usize];
        // Mech 5B088E..5B091D takes the neighbour cell's centre. Walk
        // advances the physical XY by a whole cell, retaining the subcell.
        let candidate = if actor
            .locomotor
            .as_ref()
            .is_some_and(|l| l.active_kind() == LocomotorKind::Mech)
        {
            DriveCoord::cell(
                (physical.x / 256 + dx) as u16,
                (physical.y / 256 + dy) as u16,
                0,
            )
        } else {
            DriveCoord {
                x: physical.x.wrapping_add(dx * 256),
                y: physical.y.wrapping_add(dy * 256),
                z: physical.z,
            }
        };
        let packed = coord_cell(candidate);
        //75B642 tests structural100 before5F5F00's two physical-cell
        //queries, then75B687 looks up the retained packed candidate again.
        let mismatch = {
            let terrain = self
                .map
                .resolved_terrain
                .as_ref()
                .ok_or("Walk admission requires map cells")?;
            let cells = NativeCellQuery::canonical(terrain);
            let candidate_cell = cells.lookup_world(candidate.x, candidate.y);
            (cells.flags(candidate_cell) & 0x100 != 0) != on_bridge
        };
        if mismatch {
            self.substrate
                .entities
                .get_mut(id)
                .ok_or("retired Walk admission owner")?
                .seldom
                .runtime_bridge_transition
                .latch();
        }
        let (height, cell) = {
            let cells = NativeCellQuery::canonical(self.map.resolved_terrain.as_ref().unwrap());
            let height = ground_pose::query_object_cell_height(&cells, physical, on_bridge);
            (height, cells.lookup(packed))
        };
        let code = foot_can_enter(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities, &self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            cell,
            InfantryEntryArgs {
                direction,
                height,
                previous_cell: None,
            },
            rules,
        )?;
        self.finish_walk_admission_response(
            request,
            candidate,
            code,
            rules,
            registry,
            frame_effects,
        )
    }

    ///75B696: one response owner for the live classifier and the corpus's
    ///explicitly supplied result boundary. Neither caller repeats admission.
    fn finish_walk_admission_response(
        &mut self,
        request: WalkAdmissionRequest,
        candidate: DriveCoord,
        code: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Option<FootPathRequest>, String> {
        let id = request.entity_id;
        let packed = coord_cell(candidate);
        let mech = self
            .substrate
            .entities
            .get(id)
            .and_then(|a| a.locomotor.as_ref())
            .is_some_and(|l| l.active_kind() == LocomotorKind::Mech);
        // Mech 5B0981..5B09AF admits a type with Crusher=yes against
        // overlay index zero even for codes 4 and 5.
        let crushes_wall = mech
            && matches!(code, 4 | 5)
            && self
                .substrate
                .entities
                .get(id)
                .and_then(|a| self.interner.object_type(a.type_ref(), rules))
                .is_some_and(|ty| ty.crusher)
            && cell_overlay(
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                walk_lookup_cell(self.map.resolved_terrain.as_ref(), packed)?,
            )
            .overlay_id
                == Some(0);
        if code == 0 || crushes_wall {
            let selected = walk_find_sub_cell_dest(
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
                Some(candidate),
                rules,
                registry,
            )?;
            self.apply_call_follow_ups(rules, frame_effects);
            if selected && mech {
                mech_crush_ahead(
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.map.resolved_terrain,
                    self.map.overlay_grid.as_ref(),
                    id,
                    rules,
                );
            }
            let (actor, mut hot) = self
                .substrate
                .entities
                .hot_slot_mut(id)
                .ok_or("retired Walk head owner")?;
            if selected {
                let alive = hot.status().is_object_alive();
                super::walk_head::finish_fresh_head(
                    actor,
                    alive,
                    hot.body_facing_mut(),
                    self.session.binary_frame(),
                );
            } else {
                //75BCC0..75BCD5: failed subcell selection only zeros speed.
                actor.foot_speed.set_speed_fraction(SIM_ZERO);
                actor.navigation.path_runtime_mut().clear_scold_latch();
            }
            return Ok(None);
        }
        if code > 7 {
            return Err("Walk Foot+1AC answered outside0..7".into());
        }
        self.substrate.walk_refused_animation(id)?;
        match code {
            1 => {
                //75BB9D..75BBAE runs every ground resident's+FC before
                //testing the once-only recursive retry flag.
                let native = walk_lookup_cell(self.map.resolved_terrain.as_ref(), packed)?;
                uncloak_cell_contacts(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.sound_events,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    native,
                    rules,
                )?;
                Self::walk_retry_admission(&self.session, &mut self.substrate, request)
            }
            2 => {
                self.walk_blocked_delay(request, rules, registry, frame_effects)?;
                Ok(None)
            }
            3 => {
                //75BA0E..75BA27: ignore gate answer, then+64C=10. Neither
                //timer nor path words are reset on this response.
                crate::sim::gate_runtime::request_gate_open_for_cell(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    (packed.0 as u16, packed.1 as u16),
                    id,
                    rules,
                );
                self.substrate
                    .entities
                    .get_mut(id)
                    .ok_or("retired Walk gate owner")?
                    .navigation
                    .path_runtime_mut()
                    .reload_retries();
                Ok(None)
            }
            4 | 5 => {
                //75BA46..75BA6C resolves the blocker BEFORE retry admission.
                let native = walk_lookup_cell(self.map.resolved_terrain.as_ref(), packed)?;
                let at = self
                    .map
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .native_cell_coord(native);
                let blocker = find_blocking_object(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    (at.0 as u16, at.1 as u16),
                    MovementLayer::Ground,
                );
                if request.allows_retry() {
                    return Self::walk_retry_admission(&self.session, &mut self.substrate, request);
                }
                let overridden = walk_override_blocker(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    &self.map,
                    id,
                    packed,
                    blocker,
                    rules,
                    registry,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                overridden?;
                //75BB59..75BB90: clear path, speed0, WalkStop. NavCom is
                //changed only by an admitted Override, not this Stop itself.
                self.substrate.clear_walk_admission_path(id)?;
                let actor = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .ok_or("retired Walk stop owner")?;
                actor.foot_speed.set_speed_fraction(SIM_ZERO);
                let answer = walk_stop_moving(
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
                    &self.trigger_runtime,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                answer?;
                let actor = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .ok_or("Walk stop owner retired during its callback")?;
                //75BB84/75BB90: both override/Stop exits clear the byte.
                actor.navigation.path_runtime_mut().clear_scold_latch();
                Ok(None)
            }
            6 => {
                //75B6B8..75B6C7 retains this Cell pointer across the stop
                //band's current-cell query, including the shared Dummy alias.
                let cell = walk_lookup_cell(self.map.resolved_terrain.as_ref(), packed)?;
                if request.allows_retry() {
                    return Self::walk_retry_admission(&self.session, &mut self.substrate, request);
                }
                let stopped = walk_scatter_or_stop(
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
                    cell,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                stopped?;
                Ok(None)
            }
            7 => Self::walk_retry_admission(&self.session, &mut self.substrate, request),
            _ => unreachable!("nonzero Foot entry domain checked above"),
        }
    }

    /// The native decoder corpus starts after+1AC at75B696. It supplies
    ///only that result, preserving this exact production response body.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn replay_walk_admission_response(
        &mut self,
        id: u64,
        allow_retry: bool,
        candidate: DriveCoord,
        code: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> Result<Option<FootPathRequest>, String> {
        let request =
            WalkAdmissionRequest::for_response_test(&self.substrate.entities, id, allow_retry)
                .ok_or("missing Walk corpus receiver")?;
        self.finish_walk_admission_response(
            request,
            candidate,
            code,
            rules,
            registry,
            &mut crate::sim::world::FrameEffects::default(),
        )
    }
}

fn walk_lookup_cell(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
) -> Result<NativeCellIdentity, String> {
    Ok(terrain
        .ok_or("Walk response requires map cells")?
        .native_cell_identity(cell))
}

impl Simulation {
    ///75B6D1/75BA76/75BBBF: clear one live path word, null the no-head
    ///coordinate, expire+640, and recurse once withargument0. Codes1/7 do
    ///nothing beyond+548 when that argument was alreadyfalse.
    fn walk_retry_admission(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        request: WalkAdmissionRequest,
    ) -> Result<Option<FootPathRequest>, String> {
        if !request.allows_retry() {
            return Ok(None);
        }
        let id = request.entity_id;
        substrate.clear_walk_admission_path(id)?;
        let actor = substrate
            .entities
            .get_mut(id)
            .ok_or("retired Walk retry owner")?;
        let loco = actor
            .locomotor
            .as_mut()
            .ok_or("Walk retry requires locomotor")?;
        loco.set_step_head(None);
        let destination = loco
            .walk_destination()
            .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        actor
            .navigation
            .path_runtime_mut()
            .start_movement(session.binary_frame(), 0);
        Ok(Some(request.into_path_request(destination, 0)))
    }

    ///75B8A9..75B9F9. Find_Path runs only after the exact-zero+640 gate;
    ///PathDelay is written AFTER it, before the result-specific continuation.
    fn walk_blocked_delay(
        &mut self,
        request: WalkAdmissionRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let id = request.entity_id;
        let frame = self.session.binary_frame();
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Walk code2 owner")?;
        let Some(urgency) = walk_code2_gate(
            actor.navigation.path_runtime_mut(),
            frame,
            rules.general.blockage_path_delay_ticks,
        ) else {
            return Ok(());
        };
        let destination = super::path_batch::code2_ladder_destination(actor)
            .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        // A batched re-path waits for the next frame's batch as if the +640
        // timer still ran (`path_batch`, a sim-scale deviation), unless it
        // heads for the Foot's own cell.
        if Self::defer_path_search(
            &mut self.path_batch,
            &self.map.resolved_terrain,
            &self.map.overlay_grid,
            &self.substrate.entities,
            id,
            super::path_batch::WaitingRequest::Code2Ladder { urgency },
        ) {
            return Ok(());
        }
        // An answered re-path searches at the urgency it registered at.
        let urgency = batched_code2_urgency(self.path_batch.as_ref(), id, urgency);
        let request = request.into_path_request(destination, urgency);
        let found = self.foot_find_path(&request, rules, registry, frame_effects)?;
        self.substrate
            .entities
            .get_mut(id)
            .ok_or("Walk code2 owner retired during Find_Path")?
            .navigation
            .path_runtime_mut()
            .start_movement(frame, rules.general.path_delay_ticks());
        if found == FindPathResult::Failed {
            //75B9B9 reads the live destination; the failed core's+500
            //receiver may have stopped it. Unlike75AFEE, this caller returns
            //immediately after+4F4, without the no-queue distance/retry tail.
            let destination = self
                .substrate
                .entities
                .get(id)
                .and_then(|actor| actor.locomotor.as_ref())
                .and_then(|loco| loco.walk_destination())
                .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
            if foot_path_zone_precheck(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &*self.team_script_vm,
                self.map.zone_grid.as_ref(),
                self.map.resolved_terrain.as_ref(),
                id,
                destination,
                rules,
            )? {
                walk_failed_path_receiver(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    id,
                    rules,
                )?;
                self.apply_call_follow_ups(rules, frame_effects);
            } else {
                assign_null_destination(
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
                self.apply_call_follow_ups(rules, frame_effects);
            }
        } else {
            walk_short_path_receiver(&self.substrate.entities, &self.interner, id, rules)?;
        }
        Ok(())
    }
}

fn walk_scatter_or_stop(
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
    cell: NativeCellIdentity,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Walk code6 owner")?;
    let physical = ground_pose::position_world_coord(&actor.position);
    let destination = actor
        .locomotor
        .as_ref()
        .and_then(|loco| loco.walk_destination())
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    let close = native_xyz_distance(
        physical.x.wrapping_sub(destination.x),
        physical.y.wrapping_sub(destination.y),
        physical.z.wrapping_sub(destination.z),
    ) < rules.general.close_enough;
    if close
        && actor.seldom.radio_contacts.is_empty()
        && track_stop_band(resolved_terrain.as_ref(), physical, destination)
    {
        //75B7E1..75B828: headNULL, Stop, speed0, classNULL setter, then
        //clearFoot+5E0 even when the class setter refuses the request.
        let actor = substrate
            .entities
            .get_mut(id)
            .ok_or("retired Walk code6 owner")?;
        if let Some(loco) = actor.locomotor.as_mut() {
            loco.set_step_head(None);
        }
        let left = substrate.call_follow_ups.len();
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
        substrate
            .entities
            .get_mut(id)
            .ok_or("Walk code6 owner retired during its callback")?
            .foot_speed
            .set_speed_fraction(SIM_ZERO);
        if substrate.call_follow_ups.len() > left {
            // The stop left its +0x54C deploy (a Wasm DeployAllowed check):
            // gamemd deploys inside Stop, before the setter's refusal gate
            // (0x0051AA49) reads Doing, so the setter waits behind it.
            substrate.call_follow_ups.null_destination(id);
        } else {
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
        }
        substrate.clear_walk_admission_path(id)?;
        return Ok(());
    }
    let terrain = resolved_terrain
        .as_ref()
        .ok_or("Walk scatter requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let deck = cells.flags(cell) & 0x100 != 0
        && (physical.z / GROUND_LEVEL_HEIGHT_LEPTONS
            - i32::from(cells.ground_fields(cell).0 as i8))
        .wrapping_abs()
            > 2;
    let at = cells.coord(cell);
    scatter_cell_contacts(
        &substrate.occupancy,
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &*interner,
        houses,
        at,
        deck,
        true,
        rules,
    );
    Ok(())
}

fn walk_override_blocker(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    cell: (i16, i16),
    blocker: Option<BlockingObject>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<(), String> {
    let target = match blocker {
        Some(BlockingObject::Entity(blocker)) => {
            let actor = entities.get(id).ok_or("retired Walk override owner")?;
            let other = entities.get(blocker).ok_or("retired Walk blocker")?;
            if alliances.is_allied(interner, actor.owner(), other.owner()) {
                return Ok(());
            }
            Some(TargetKind::Entity(blocker))
        }
        // 75BACE..75BAEB asks Is_Ally (0x004F9A90) for the tree too. A
        // TerrainClass has no house (vt+0x3C is 0x004104A0, which returns
        // NULL), so native orders Attack on it.
        Some(BlockingObject::Terrain(blocker)) => Some(TargetKind::Entity(blocker)),
        None => {
            //75BAF3..75BB49: three lookups of the Cell, for its +0x44,
            //its OverlayType's +0x2A8 and the Attack target.
            let first = walk_lookup_cell(map.resolved_terrain.as_ref(), cell)?;
            if cell_overlay(
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
                first,
            )
            .overlay_id
            .is_none()
            {
                return Ok(());
            }
            let second = walk_lookup_cell(map.resolved_terrain.as_ref(), cell)?;
            let wall = cell_overlay(
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
                second,
            )
            .overlay_id
            .and_then(|overlay| registry.and_then(|registry| registry.flags(overlay)))
            .is_some_and(|flags| flags.wall);
            if !wall {
                return Ok(());
            }
            let target_cell = walk_lookup_cell(map.resolved_terrain.as_ref(), cell)?;
            let terrain = map.resolved_terrain.as_ref().unwrap();
            let at = terrain.native_cell_coord(target_cell);
            Some(TargetKind::Cell(at.0 as u16, at.1 as u16))
        }
    };
    if let Some(target) = target {
        #[cfg(test)]
        if super::fresh_oracle_seam::substitute(
            super::fresh_oracle_seam::FreshCallRecord::Override { target },
        ) {
            return Ok(());
        }
        mission_override_movement_blocker(
            entities,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map,
            id,
            target,
            rules,
        );
    }
    Ok(())
}

/// Foot4DC030 (Infantry521DD0 prefix, Unit+4F4): Hunt alone clears
/// TarCom then calls the class NULL destination setter. Original gamemd.exe
/// InfantryClass +4F4 @00521DD0 only queries and discards the locomotor's
/// GetClassID afterward; it adds no conversion, RNG or timer writes.
/// Both setters are the receiver's last acts: left for the caller
/// ([`crate::sim::world::CallFollowUp::Target`], whose preflight answers
/// here, then [`crate::sim::world::CallFollowUp::NullDestination`]),
/// which makes them when its call returns.
pub(super) fn walk_failed_path_receiver(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let mission = entities
        .mission(id)
        .ok_or("retired Walk failed-path receiver")?;
    if mission.effective().raw() == 15 {
        crate::sim::mission::authority::leave_target_represented(
            entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            id,
            None,
            rules,
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
        call_follow_ups.null_destination(id);
    }
    Ok(())
}

/// Original gamemd.exe InfantryClass +4F8 @00521EB0 / Unit41C080.
/// Infantry with a current Walk returns false even with JumpJet=true;
/// only a current unpiggybacked Jumpjet admits the separate handoff body.
pub(super) fn walk_short_path_receiver(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = entities.get(id).ok_or("retired Walk short-path receiver")?;
    if actor.category() == EntityCategory::Infantry
        && actor.locomotor.as_ref().is_some_and(|locomotor| {
            locomotor.active_kind() == LocomotorKind::Jumpjet && locomotor.piggyback().is_none()
        })
        && actor.navigation.path_replay().remaining_directions().len() < 4
        && interner
            .object_type(actor.type_ref(), rules)
            .is_some_and(|object| object.jumpjet)
    {
        return Err(
            "Infantry+4F8 JumpJet short-path continuation requires its locomotor owner".into(),
        );
    }
    Ok(())
}

impl crate::sim::world::ObjectSubstrate {
    ///75B6A3 then+548: Infantry521B20 clears Doing3/6/17 only; Unit4DBA30
    ///returns without writes. This is independent of locomotor IsMoving+34.
    fn walk_refused_animation(&mut self, id: u64) -> Result<(), String> {
        self.entities
            .get_mut(id)
            .ok_or("retired Walk refusal owner")?
            .locomotor
            .as_mut()
            .ok_or("Walk refusal requires locomotor")?
            .stop_movement_animation();
        self.walk_owner_clear_doing(id)
    }
    /// The Walk owner's vt+0x548: Infantry 0x521B20 clears Doing 3/6/17
    /// only; Unit 0x4DBA30 returns without writes.
    pub(super) fn walk_owner_clear_doing(&mut self, id: u64) -> Result<(), String> {
        let actor = self.entities.get_mut(id).ok_or("retired Walk owner")?;
        clear_walk_doing(actor);
        Ok(())
    }
    fn clear_walk_admission_path(&mut self, id: u64) -> Result<(), String> {
        let actor = self.entities.get_mut(id).ok_or("retired Walk path owner")?;
        actor.clear_live_path_head();
        Ok(())
    }
}

/// Walk code 2 (0x0075B8A9..0x0075B979): the first refusal latches Foot+6B7
/// and starts the BlockagePathDelay grace (+668); a running +640 movement
/// delay waits; otherwise Find_Path runs with urgency 2 once the grace has
/// expired, else 1.
pub(super) fn walk_code2_gate(
    runtime: &mut crate::sim::components::FootPathRuntime,
    frame: u32,
    blockage_delay: i32,
) -> Option<u8> {
    runtime.latch_blockage(frame, blockage_delay);
    if !runtime.movement_timer().expired(frame as i32) {
        return None;
    }
    Some(runtime.code2_urgency(frame))
}

/// Whether the Walk owner's vt+0x548 changes `actor` (Infantry `0x00521B20`,
/// Unit `0x004DBA30`); see [`ObjectSubstrate::walk_owner_clear_doing`](crate::sim::world::ObjectSubstrate::walk_owner_clear_doing).
pub(super) fn walk_doing_to_clear(actor: &crate::sim::game_entity::GameEntity) -> bool {
    actor.category() == EntityCategory::Infantry
        && actor
            .mission_leaf
            .as_infantry()
            .is_some_and(|leaf| matches!(leaf.doing(), 3 | 6 | 17))
}

/// The Walk owner's vt+0x548 on `actor` (Infantry `0x00521B20`, Unit
/// `0x004DBA30`); see [`ObjectSubstrate::walk_owner_clear_doing`](crate::sim::world::ObjectSubstrate::walk_owner_clear_doing).
pub(super) fn clear_walk_doing(actor: &mut crate::sim::game_entity::GameEntity) {
    if walk_doing_to_clear(actor) {
        actor
            .mission_leaf
            .set_infantry_doing_verified(-1)
            .expect("-1 is in the Doing table");
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "walk_jumpjet_flag_tests.rs"]
mod jumpjet_flag_tests;

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use crate::sim::combat::TargetKind;
    use crate::sim::mission::MissionType;
    use crate::sim::timer::CdTimer;

    /// The code-4/5 response (`0x0075BA46..0x0075BB90`) for a Cell whose only
    /// object is a tree: retain its Object identity through Override and still
    /// stop the walker. The old unsupported-target error stopped the entire
    /// frame (#1517); replacing that error with a no-op also lost the Attack.
    #[test]
    fn a_tree_blocker_overrides_attack_without_stopping_the_frame() {
        use crate::sim::terrain_object::{TerrainObjectState, mark_terrain_raw_occupation};
        let (mut sim, rules, registry) =
            crate::sim::world::entry_test_fixture::fixture_with_rules("");
        let id = sim
            .spawn_object("ENGINEER", "Americans", 10, 10, 0, &rules)
            .expect("spawns");
        let tree = (11, 10);
        let type_ref = sim.interner.intern("TREE01");
        sim.terrain_objects.objects_mut_for_test().insert(
            900,
            TerrainObjectState::for_test(900, type_ref, tree.0, tree.1),
        );
        sim.terrain_objects
            .cell_index_mut_for_test()
            .insert(tree, 900);
        mark_terrain_raw_occupation(&mut sim.substrate.raw_cell_occupation, tree, 5);
        assert!(matches!(
            crate::sim::movement::track_fresh::find_blocking_object(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.terrain_objects,
                tree,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            ),
            Some(super::BlockingObject::Terrain(900))
        ));
        let candidate = crate::sim::components::DriveCoord::cell(11, 10, 0);

        let retry = sim
            .replay_walk_admission_response(id, false, candidate, 5, &rules, Some(&registry))
            .expect("the response completes");

        assert!(retry.is_none());
        let (walker, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
        assert_eq!(
            hot.mission().effective().known(),
            Some(MissionType::Attack)
        );
        assert_eq!(
            hot.attack_target().target(),
            Some(TargetKind::Entity(900))
        );
        assert_eq!(
            walker.foot_speed.applied_fraction(),
            crate::util::fixed_math::SIM_ZERO
        );
    }

    /// Original instructions 0x75B8A0..0x75B979 / 0x75C1F1, recheck with
    /// `python -m tools.infantry_scatter_oracle --check`: the grace latch and
    /// its preservation, the movement-delay gate and the urgency selection.
    /// Find_Path and the post-search PathDelay restart are outside the oracle.
    #[test]
    fn walk_code2_gate_matches_native_vectors() {
        let data: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/infantry_scatter_oracle.json",
        ))
        .unwrap();
        assert_eq!(data["source"], "unicorn/gamemd.exe");
        let cases = data["walk_code2_timers"].as_array().unwrap();
        assert_eq!(cases.len(), 30);
        let mut observed = [0usize; 3];
        for case in cases {
            let n = |key: &str| case[key].as_i64().unwrap() as i32;
            let b = |key: &str| case[key].as_bool().unwrap();
            let frame = n("frame");
            let mut runtime = crate::sim::components::FootPathRuntime::default();
            runtime.set_path_blocked_for_test(b("already_blocked"));
            runtime.set_blocked_timer_for_test(CdTimer::from_raw(
                n("grace_start"),
                n("grace_duration"),
            ));
            runtime.set_movement_timer_for_test(CdTimer::from_raw(
                n("movement_start"),
                n("movement_duration"),
            ));
            let urgency = super::walk_code2_gate(&mut runtime, frame as u32, n("configured_grace"));
            assert_eq!(urgency.is_some(), b("repath"), "{case}");
            if let Some(urgency) = urgency {
                assert_eq!(
                    i64::from(urgency),
                    case["urgency"].as_i64().unwrap(),
                    "{case}"
                );
            }
            observed[urgency.map_or(0, usize::from)] += 1;
            assert_eq!(runtime.path_blocked(), b("out_blocked"), "{case}");
            assert_eq!(
                runtime.blocked_timer().remaining(frame),
                CdTimer::from_raw(n("out_grace_start"), n("out_grace_duration")).remaining(frame),
                "{case}"
            );
        }
        assert!(observed.iter().all(|&count| count > 0), "{observed:?}");
    }
}
