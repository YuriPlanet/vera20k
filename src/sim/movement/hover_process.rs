//! `HoverLocomotionClass` methods that move the Foot: Process (0x00514310)
//! with SpeedUpdate (0x00515ED0), the path/arrival continuation
//! (0x005164D0), ProcessMovement (0x00514F70) and the path trim
//! (0x005163B0), plus the Move_To (0x00514D90) and Stop_Moving (0x00516320)
//! state writes the Foot setter reaches and the Power_Off override
//! (0x00516BF0) that Deactivate and the Unit's docks reach.
//!
//! Hover shares the Foot's path words (+0x5E0), timers and latches with
//! Walk, Drive and Ship, and asks the one `Find_Path` (0x004D3920) and
//! Unit `Can_Enter_Cell` (0x0073F0A0) ports. It does not ride the movement
//! pass; `world::object_turn` calls [`Simulation::process_hover_locomotor`]
//! as the Foot's one Process.
//!
//! Residuals:
//! - Move_To's early return for a null coordinate (0x00514D90 entry) is not
//!   ported: every VERA caller passes a resolved coordinate, so it is dormant.
//! - The water wake (Rules+0x94 anim every 10 frames, 0x00514A21..0x00514AC3)
//!   comes from the shared wake pass (`Simulation::spawn_wakes_for_frame`,
//!   gated on the Hover's Is_Moving_Now), not from this Process tail. WAKE1
//!   draws no RNG; the residual is the anim's creation order (its AbstractClass
//!   ID) relative to the objects after this one. Process also returns before
//!   the wake when the unit is dead after its speed update
//!   (`0x00514342..0x0051435E`), dead, in limbo or falling after its cell
//!   step (`0x00514640..0x00514664` to `0x005149F4`, and
//!   `0x005146D3..0x005146F9`), and once it is in a tube (Foot `+0x684` >= 0,
//!   `0x00514705..0x00514717`); the shared pass does not check those, which
//!   no player sees.
//! - The vein tag (0x00486920) is not ported: the vein cell has no retail
//!   user.
//! - Crates (0x00481A00 at 0x005153E9) run through `Simulation::pickup_crate_at`,
//!   as in Drive; a host called without the OverlayType table answers as a
//!   cell without a crate.

use super::HoverRuntime;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::mission_data::MissionType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_kernel::{native_xy_distance, native_xyz_distance};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::cell_contact::uncloak_contacts_at_cell;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::foot_path::{FindPathResult, coord_cell};
use crate::sim::movement::ground_pose;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::movement_tick::FootPathRequest;
use crate::sim::movement::track_fresh::override_movement_blocker_at;
use crate::sim::movement::track_fresh::scatter_blocked_track_cell;
use crate::sim::movement::track_fresh::track_stop_band;
use crate::sim::movement::track_host::track_survives;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::track_path::drop_unfireable_target;
use crate::sim::movement::track_path::foot_can_fire_at_target;
use crate::sim::movement::track_path::teleporter_unit;
use crate::sim::movement::tube_movement::enter_walk_or_hover_tube;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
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
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::drop_as_bomb;
use crate::sim::world::{FrameAdvanceError, FrameEffects, Simulation};
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::facing16_from_delta;
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO};
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS};
use crate::util::native_x87::distance_3d_leptons;
use std::sync::Arc;

/// What one Hover Process did that its caller reports.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct HoverProcessOutcome {
    /// Per_Cell_Process(2) ran (0x005146CA or 0x00515A1C).
    pub(crate) per_cell_ran: bool,
    pub(crate) bridge_state_changed: bool,
}

/// The `HoverLocomotionClass` object behind the Foot's Locomotor (`+0x674`).
fn runtime(entity: &GameEntity) -> Option<&HoverRuntime> {
    entity.locomotor.as_ref()?.hover_runtime()
}

fn runtime_mut(entity: &mut GameEntity) -> Option<&mut HoverRuntime> {
    entity.locomotor.as_mut()?.hover_runtime_mut()
}

fn null_coord(coord: Option<DriveCoord>) -> DriveCoord {
    coord.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 })
}

fn path_word(entity: &GameEntity, index: usize) -> Option<u8> {
    entity
        .navigation
        .path_replay()
        .remaining_directions()
        .get(index)
        .copied()
}

/// What [`hover_move_to`] leaves to its caller, the owner of the Simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoverMoveTo {
    /// The Foot is not on Hover.
    NotHover,
    /// Move_To returned after its state writes.
    Done,
    /// Move_To goes on to [`Simulation::hover_move_to_path_step`].
    PathStepOwed,
}

/// `Move_To` 0x00514D90 on a Hover Foot, as the Foot setter (0x004D94B0)
/// dispatches it: the destination, dropped to the ground (a deck on a
/// structural cell), then the speed request. House 0x0053A130 answers false,
/// so the ion-storm Power_Off arm (0x00514DC7..0x00514DF0) is dead. The
/// caller finishes with [`Simulation::hover_move_to_path_step`] on
/// [`HoverMoveTo::PathStepOwed`].
pub(crate) fn hover_move_to(
    entity: &mut GameEntity,
    on_bridge: bool,
    coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    frame: u32,
) -> HoverMoveTo {
    let paralyzed = entity.parasite().is_paralyzed(frame);
    let airborne = hover_is_powered(
        entity,
        on_bridge,
        terrain.map(NativeCellQuery::canonical).as_ref(),
    );
    let Some(hover) = runtime_mut(entity) else {
        return HoverMoveTo::NotHover;
    };
    //514D9C..514DBE: the coordinate is stored before the paralysis return.
    hover.assign_destination(Some(coord));
    if paralyzed {
        return HoverMoveTo::Done;
    }
    //514DE5..514E26: ground height, plus the deck on a structural cell.
    let z = terrain.map_or(coord.z, |terrain| {
        let cells = NativeCellQuery::canonical(terrain);
        let ground = ground_pose::query_ground_height(&cells, coord).unwrap_or(coord.z);
        let cell = cells.lookup_world(coord.x, coord.y);
        if cells.flags(cell) & 0x100 != 0 {
            ground_pose::deck_surface_z(&cells, cell, ground)
        } else {
            ground
        }
    });
    hover.assign_destination(Some(DriveCoord { z, ..coord }));
    if !airborne {
        return HoverMoveTo::Done;
    }
    //514E66: Is_Moving_Now is moving with a nonzero request. A Foot already
    //moving to a head keeps it; one without a head (514EA1) takes the request.
    let moving_now = hover.is_moving_now();
    if moving_now && hover.head().is_some() {
        return HoverMoveTo::Done;
    }
    if moving_now {
        hover.request_full_speed();
    }
    entity.foot_speed.set_speed_fraction(SIM_ONE);
    HoverMoveTo::PathStepOwed
}

/// `Stop_Moving` 0x00516320 on a Hover Foot: a destination other than the
/// head is cleared with the Foot's path head (+0x5E0 = -1). Returns false
/// when the Foot is not on Hover.
pub(crate) fn hover_stop_moving(entity: &mut GameEntity) -> bool {
    let Some(hover) = runtime_mut(entity) else {
        return false;
    };
    if hover.stop_moving() {
        entity.navigation.path_replay_mut().clear_live_head();
    }
    true
}

/// Hover's `Is_Powered` (0x00516C70): the locomotor's powered byte (base
/// 0x0055A930, called at 0x00516C76), or the Foot above its surface
/// (GetHeight 0x005F5F40 > 0, its vt+0x1C8 at 0x00516C84). Draw_Matrix
/// (0x00513F88) asks it too ([`super::hover_draw_slope`]), so the height reads
/// through the caller's cell query: the simulation's canonical one, or an
/// isolated one whose miss stamps its own dummy.
pub(crate) fn hover_is_powered(
    entity: &GameEntity,
    on_bridge: bool,
    cells: Option<&NativeCellQuery<'_>>,
) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|loco| loco.is_powered())
        || super::super::air_movement::queried_flight_height(entity, on_bridge, cells) > 0
}

fn hover_error(
    binary_frame: u32,
    tick: u64,
    id: u64,
    cause: impl Into<String>,
) -> FrameAdvanceError {
    FrameAdvanceError {
        tick,
        binary_frame,
        entity_id: id,
        cause: cause.into(),
    }
}

fn hover(entities: &EntityStore, id: u64) -> Option<&HoverRuntime> {
    entities.get(id).and_then(runtime)
}

fn hover_alive(entities: &EntityStore, id: u64) -> bool {
    entities.is_object_alive(id)
}

fn hover_is_moving(entities: &EntityStore, id: u64) -> bool {
    hover(entities, id).is_some_and(HoverRuntime::is_moving)
}

fn hover_location(entities: &EntityStore, id: u64) -> Option<DriveCoord> {
    entities
        .get(id)
        .map(|e| ground_pose::position_world_coord(&e.position))
}

/// `0x005152D7..0x0051531E` and its twin `0x0051541F..0x0051546D`: the
/// Foot's path head (+0x5E0 = -1), the dummy head, `SetDestination(NULL,
/// 1)`, the four zeroed speeds and `SetSpeedFraction(0.0)`.
fn hover_drop_track(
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
) {
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.navigation.path_replay_mut().clear_live_head();
        if let Some(hover) = runtime_mut(entity) {
            hover.clear_head();
        }
    }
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
    substrate.hover_halt(id);
}

impl Simulation {
    /// `Power_Off` 0x00516BF0, Hover's override of ILocomotion+0x5C: a
    /// powered Hover (its Is_Powered, 0x00516C70: the powered byte, or any
    /// height) whose Foot's mission (`+0xAC`, read raw) is neither Sleep nor
    /// Enter spins as it settles, a Shove of `Random(20, 30)` steps negated
    /// when `Random(0, 99) < 50` (0x00516C11..0x00516C4B), which Process pays
    /// back while it stays aloft; a moving one stops (0x00516C4E..0x00516C5B,
    /// Stop_Moving 0x00516320, which keeps the head); then the base
    /// Power_Off (0x0055A910) clears the powered byte. Returns false when
    /// `id` is not on Hover.
    pub(crate) fn hover_power_off(
        scenario_rng: &mut SimRng,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
    ) -> bool {
        let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
            return false;
        };
        let status = hot.status();
        if runtime(entity).is_none() {
            return false;
        }
        let powered = hover_is_powered(
            entity,
            status.on_bridge(),
            resolved_terrain
                .as_ref()
                .map(NativeCellQuery::canonical)
                .as_ref(),
        );
        let settled = matches!(
            hot.mission().current().known(),
            Some(MissionType::Sleep | MissionType::Enter)
        );
        if powered && !settled {
            let steps = scenario_rng.next_range_i32_inclusive(20, 30);
            let negate = scenario_rng.next_range_i32_inclusive(0, 99) < 50;
            let hover = substrate.hover_mut(id).expect("same Hover Foot");
            hover.begin_shove(if negate { steps.wrapping_neg() } else { steps });
        }
        let entity = substrate.entities.get_mut(id).expect("same Hover Foot");
        if runtime(entity).is_some_and(HoverRuntime::is_moving) {
            hover_stop_moving(entity);
        }
        if let Some(locomotor) = entity.locomotor.as_mut() {
            locomotor.power_off();
        }
        true
    }

    /// `if (head) { Unit vt+0xF4(head); head = null; }`.
    fn hover_release_head(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        ares: bool,
    ) {
        if let Some(head) = substrate.hover_mut(id).and_then(HoverRuntime::take_head) {
            Self::track_raw_mark_at(
                substrate,
                path_grid,
                resolved_terrain,
                id,
                head,
                false,
                ares,
            );
        }
    }
}

/// The Foot's current speed (vt+0x538, GetCurrentSpeed 0x004DB1A0).
fn hover_foot_speed(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let Some(entity) = entities.get(id) else {
        return 0;
    };
    super::super::foot_speed::owner_current_speed(
        entity,
        interner.object_type(entity.type_ref(), rules),
        rules.general.veteran_speed,
        houses,
    )
}

fn hover_foot_speed_full(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let Some(entity) = entities.get(id) else {
        return 0;
    };
    let object = interner.object_type(entity.type_ref(), rules);
    let adjusted = super::super::foot_speed::adjusted_speed(
        entity,
        object,
        rules.general.veteran_speed,
        houses,
    );
    super::super::foot_speed::owner_current_speed_from_native_fraction(
        adjusted,
        crate::util::native_x87::NativeF64Bits::ONE,
        entity.effect_speed_multiplier(),
    )
}

impl Simulation {
    /// The same-cell stop arm of `hover_path_and_arrival`
    /// (`0x5164E1..0x51657F`): stop the Hover, send a null destination through
    /// the Foot's class setter, then apply its follow-ups. The planned Hover
    /// commit calls the same owner with the pre-arrival runtime.
    fn hover_stop_in_destination_cell(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            hover_stop_moving(entity);
        }
        self.assign_null_destination(id, rules);
        self.apply_call_follow_ups(rules, effects);
    }

    /// The tail of Move_To 0x00514D90 ([`HoverMoveTo::PathStepOwed`]):
    /// `Path_And_Arrival(0)` then `ProcessMovement(1)` (0x00514E85..0x00514E92
    /// and 0x00514F4A..0x00514F5B; the second site's skip of ProcessMovement
    /// needs a head, and it runs only without one). The Foot setter has just
    /// restarted the movement timer, so neither call searches: they stop a
    /// Foot already in its destination's cell and step along a retained path.
    /// A new route's search belongs to the next Process.
    pub(crate) fn hover_move_to_path_step(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), FrameAdvanceError> {
        let registry = Some(rules.overlay_registry());
        self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
        let mut out = HoverProcessOutcome::default();
        self.hover_process_movement(id, true, rules, registry, &mut out, effects)?;
        Ok(())
    }

    /// FootClass::AI's Process call for a Hover Foot (ILocomotion +0x40,
    /// 0x00514310).
    pub(crate) fn process_hover_locomotor(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<HoverProcessOutcome, FrameAdvanceError> {
        let mut out = HoverProcessOutcome::default();
        if hover_is_moving(&self.substrate.entities, id)
            && !self.hover_move(id, rules, registry, &mut out, effects)?
        {
            return Ok(out);
        }
        hover_process_tail(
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
            effects,
        );
        Ok(out)
    }

    /// Process 0x00514325..0x00514A1E. Returns false when Process returns
    /// before its tail.
    fn hover_move(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        out: &mut HoverProcessOutcome,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        let frame = self.session.binary_frame();
        self.hover_speed_update(id, rules, registry, out, effects)?;
        //514349..514358: a dead Foot returns before the tail.
        if !hover_alive(&self.substrate.entities, id) {
            return Ok(false);
        }
        let Some(start) = hover_location(&self.substrate.entities, id) else {
            return Ok(false);
        };
        let mut speed = self::hover(&self.substrate.entities, id).map_or(0, |hover| {
            hover.step_leptons(hover_foot_speed(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                id,
                rules,
            ))
        });
        let head =
            null_coord(self::hover(&self.substrate.entities, id).and_then(HoverRuntime::head));
        let desired =
            facing16_from_delta(head.x.wrapping_sub(start.x), head.y.wrapping_sub(start.y));
        //5143DE..5144B9: a stopped Foot facing its head exactly restarts.
        let aligned = self::hover(&self.substrate.entities, id)
            .is_some_and(|hover| hover.facing_current(frame) == desired);
        if speed == 0 && aligned {
            let at_head_cell = self::hover(&self.substrate.entities, id)
                .and_then(HoverRuntime::head)
                .is_none_or(|head| coord_cell(head) == coord_cell(start));
            if let Some(hover) = self.substrate.hover_mut(id) {
                hover.request_full_speed();
            }
            self.substrate.hover_set_speed(id, true);
            self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
            if at_head_cell {
                self.hover_process_movement(id, true, rules, registry, out, effects)?;
            }
            speed = self::hover(&self.substrate.entities, id).map_or(0, |hover| {
                hover.step_leptons(hover_foot_speed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    id,
                    rules,
                ))
            });
        }
        //5144BD..514513: the planar distance to the head, Location-based.
        let Some(location) = hover_location(&self.substrate.entities, id) else {
            return Ok(false);
        };
        let head =
            null_coord(self::hover(&self.substrate.entities, id).and_then(HoverRuntime::head));
        let reach = native_xy_distance(
            location.x.wrapping_sub(head.x),
            location.y.wrapping_sub(head.y),
        );
        if speed >= reach {
            match self.hover_arrive(id, rules, registry, out, effects)? {
                Arrival::Return => return Ok(false),
                Arrival::Tail => return Ok(true),
                Arrival::Step => {}
            }
        }
        if speed > 0 {
            let refusal = if rules.blocks_hover_slide_into_impassable() {
                Self::hover_slide_refusal(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate,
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
                    start.z,
                    speed,
                    rules,
                )?
            } else {
                None
            };
            hover_step(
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
                start.z,
                speed,
                refusal.map(|refusal| refusal.kept),
                rules,
                registry,
            );
            if refusal.is_some_and(|refusal| refusal.pinned) {
                Self::hover_stop_at_refused_cell(
                    &self.session,
                    &mut self.substrate,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    id,
                    rules,
                );
            }
        }
        Ok(true)
    }

    /// Fix Original Gameplay Bugs
    /// ([`RuleSet::blocks_hover_slide_into_impassable`]): whether this
    /// frame's step (the facing step of 0x00514803..0x00514860 from the
    /// Location) leaves the Foot's cell for one other than its head's that
    /// Unit `Can_Enter_Cell` (0x0073F0A0) refuses outright. The head's cell
    /// is the one ProcessMovement (0x00514F70) has already admitted, so the
    /// path's own steps are never asked twice. Refused outright: a closed
    /// gate (3), a wall or building the Foot could only enter by destroying
    /// it (4, 5) or no entry at all (7: impassable terrain, the playfield's
    /// edge, a tube crossing, a crate for a computer's Foot), when no Unit or
    /// Infantry stands in the cell on the Foot's layer (deck or ground).
    /// Moving objects keep overlapping as natively (a cell is refused for its
    /// occupants as well: 1, 2 and 6 always, 4, 5 and 7 for some), so only
    /// walls, the terrain, buildings and the map stop the step. The answer keeps the step inside the Foot's cell: each axis
    /// that would leave it is clamped to the cell's edge, so the Foot slides
    /// along the edge (round the corner of a wall to a diagonal head) and is
    /// pinned when neither axis moves.
    fn hover_slide_refusal(
        playfield_bounds: Option<PlayfieldBounds>,
        object_placement_scope_depth: u32,
        substrate: &ObjectSubstrate,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        debug_tools: &DebugTools,
        fog: &FogState,
        alliances: &HouseAlliances,
        teams: &dyn TeamRoster,
        houses: &Houses,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        ares_firestorm: &FirestormHouses,
        id: u64,
        z: i32,
        speed: i32,
        rules: &RuleSet,
    ) -> Result<Option<SlideRefusal>, FrameAdvanceError> {
        let frame = session.binary_frame();
        let Some(location) = hover_location(&substrate.entities, id) else {
            return Ok(None);
        };
        let Some(hover) = self::hover(&substrate.entities, id) else {
            return Ok(None);
        };
        let [x, y] = crate::util::native_trig::facing_step_world_xy(
            [location.x, location.y],
            hover.facing_current(frame),
            speed,
        );
        let next = DriveCoord { x, y, z };
        let from = coord_cell(location);
        let to = coord_cell(next);
        if to == from || hover.head().is_some_and(|head| coord_cell(head) == to) {
            return Ok(None);
        }
        let Some(direction) = crate::util::direction::direction_from_delta(
            i32::from(to.0.wrapping_sub(from.0).signum()),
            i32::from(to.1.wrapping_sub(from.1).signum()),
        ) else {
            return Ok(None);
        };
        let code = hover_can_enter(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.slave_managers,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain,
            overlays,
            ares_firestorm,
            id,
            to,
            direction,
            rules,
        )?;
        if !matches!(code, 3 | 4 | 5 | 7) {
            return Ok(None);
        }
        let layer = if substrate.entities.on_bridge(id) {
            super::super::locomotor::MovementLayer::Bridge
        } else {
            super::super::locomotor::MovementLayer::Ground
        };
        let occupied = u16::try_from(to.0)
            .ok()
            .zip(u16::try_from(to.1).ok())
            .and_then(|(rx, ry)| substrate.occupancy.get(rx, ry))
            .is_some_and(|cell| {
                cell.iter()
                    .any(|object| object.layer == layer && !object.is_building)
            });
        if occupied {
            return Ok(None);
        }
        let edge = |value: i32, cell: i16| {
            let low = i32::from(cell) * 256;
            value.clamp(low, low + 255)
        };
        let kept = DriveCoord {
            x: edge(next.x, from.0),
            y: edge(next.y, from.1),
            z,
        };
        Ok(Some(SlideRefusal {
            kept,
            pinned: kept.x == location.x && kept.y == location.y,
        }))
    }

    /// Fix Original Gameplay Bugs: a Foot pinned against a refused cell
    /// ([`Self::hover_slide_refusal`]) loses its speed, so it no longer
    /// coasts (+0x48 and +0x50 zeroed; `Set_Speed` is left, so the next
    /// SpeedUpdate accelerates it again once its facing allows). A head
    /// beside its cell stays: the step toward it crosses only that cell, or
    /// slides round the corner of a diagonal one. A head farther away (the
    /// Foot coasted off its path) may lie behind the refused cell, so the
    /// Foot drops it as ProcessMovement's retry drops a refused head (Unit
    /// vt+0xF4 and head null, then [`Self::hover_restart_path`]): the next
    /// SpeedUpdate (0x005162BA, moving with no head) asks for a new route
    /// from where the Foot is. Without a destination it stops there, as an
    /// arrival with neither path nor destination does (0x00514519..0x00514581),
    /// and marks its Location as an arrival without a head does (0x00514698).
    fn hover_stop_at_refused_cell(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let cell = coord_cell(ground_pose::position_world_coord(&entity.position));
        let Some(hover) = runtime(entity) else {
            return;
        };
        let head_beside = hover.head().is_some_and(|head| {
            let head = coord_cell(head);
            head.0.abs_diff(cell.0) <= 1 && head.1.abs_diff(cell.1) <= 1
        });
        let has_destination = hover.destination().is_some();
        Self::hover_apply_refused_stop(
            session,
            substrate,
            path_grid,
            resolved_terrain,
            id,
            rules,
            head_beside,
            has_destination,
        );
    }

    /// Shared tail of [`Self::hover_stop_at_refused_cell`], called by the
    /// deferred Hover commit with the planned `head_beside`/`has_destination`
    /// facts and the runtime installed by the planned frame.
    fn hover_apply_refused_stop(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
        head_beside: bool,
        has_destination: bool,
    ) {
        if let Some(hover) = substrate.hover_mut(id) {
            hover.zero_speeds();
        }
        if head_beside {
            return;
        }
        Self::hover_release_head(
            substrate,
            path_grid,
            resolved_terrain,
            id,
            rules.ares_form(),
        );
        if has_destination {
            Self::hover_restart_path(session, substrate, id);
        } else {
            substrate.entities.resume_foot_occupation(id);
            if let Some(entity) = substrate.entities.get_mut(id) {
                entity.navigation.path_runtime_mut().clear_blockage();
            }
            //As 0x00514698 on an arrival without a head: mark the Location,
            //whose claim the first moving frame released (0x00514775).
            if let Some(location) = hover_location(&substrate.entities, id) {
                Self::track_raw_mark_at(
                    substrate,
                    path_grid,
                    resolved_terrain,
                    id,
                    location,
                    true,
                    rules.ares_form(),
                );
            }
        }
    }

    /// The arrival arm 0x00514519..0x00514740.
    fn hover_arrive(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        out: &mut HoverProcessOutcome,
        effects: &mut FrameEffects<'_>,
    ) -> Result<Arrival, FrameAdvanceError> {
        self.substrate.entities.resume_foot_occupation(id);
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.navigation.path_runtime_mut().clear_blockage();
            if let Some(hover) = runtime_mut(entity) {
                hover.clear_pushed();
            }
        }
        self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
        //51453A..514581: no path and no destination: the head drops (no F4).
        if let Some(entity) = self.substrate.entities.get_mut(id)
            && path_word(entity, 0).is_none()
            && let Some(hover) = runtime_mut(entity)
            && hover.destination().is_none()
        {
            hover.clear_head();
        }
        //514584..5145FF: the cell of radio slot 0's vt+0x4C (with this
        //Foot as requester), else the null cell (0, 0).
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(Arrival::Return);
        };
        let contact_cell = match entity.seldom.radio_contacts.slot(0) {
            Some(contact) => {
                let coord = super::super::navcom::nav_target_coordinate(
                    NavTargetRef::Object { id: contact },
                    Some(id),
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )
                .map_err(|cause| {
                    hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
                })?;
                coord_cell(coord)
            }
            None => (0, 0),
        };
        let at_contact =
            coord_cell(ground_pose::position_world_coord(&entity.position)) == contact_cell;
        let has_destination = runtime(entity).is_some_and(|hover| hover.destination().is_some());
        if !has_destination && !at_contact {
            return Ok(Arrival::Step);
        }
        let code = self.hover_process_movement(id, true, rules, registry, out, effects)?;
        if !track_survives(&self.substrate.entities, id) {
            return Ok(Arrival::Return);
        }
        let head_null =
            self::hover(&self.substrate.entities, id).is_some_and(|hover| hover.head().is_none());
        if code == 0 && head_null {
            //514698..5146EF: mark the Location, then Per_Cell_Process(2).
            if let Some(location) = hover_location(&self.substrate.entities, id) {
                Self::track_raw_mark_at(
                    &mut self.substrate,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    id,
                    location,
                    true,
                    rules.ares_form(),
                );
            }
            out.bridge_state_changed |= self.per_cell_process(
                id,
                super::super::PerCellReason::Arrival,
                rules,
                registry,
                effects,
            )?;
            out.per_cell_ran = true;
            if !track_survives(&self.substrate.entities, id) {
                return Ok(Arrival::Return);
            }
        }
        if code == 7 {
            //514705..514740: inside a tube the Foot returns; otherwise the
            //order ends and the Foot still takes this frame's step.
            if self
                .substrate
                .entities
                .get(id)
                .is_some_and(|e| e.active_tube().is_some())
            {
                return Ok(Arrival::Return);
            }
            self.assign_null_destination(id, rules);
            self.apply_call_follow_ups(rules, effects);
            self.substrate.hover_halt(id);
        } else if code != 0 {
            //514982..5149EA.
            self.substrate.hover_halt(id);
            Self::hover_release_head(
                &mut self.substrate,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                id,
                rules.ares_form(),
            );
            return Ok(Arrival::Tail);
        }
        Ok(Arrival::Step)
    }
}

/// The XY step 0x00514746..0x00514973 along the steering facing.
fn hover_step(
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
    z: i32,
    speed: i32,
    refused: Option<DriveCoord>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let frame = session.binary_frame();
    let Some(location) = hover_location(&substrate.entities, id) else {
        return;
    };
    //514775..5147DF: the first moving frame releases the Location's
    //claim; +6B6 then keeps AddContent from marking until arrival.
    let release = substrate
        .entities
        .get_in_hot_slot(id)
        .is_some_and(|(slot, entity)| {
            substrate.entities.foot_occupation_enabled_at(slot)
                && runtime(entity).is_some_and(|h| h.head().is_some())
        });
    if release {
        Simulation::track_raw_mark_at(
            &mut *substrate,
            &*path_grid_slot,
            &*resolved_terrain,
            id,
            location,
            false,
            rules.ares_form(),
        );
        substrate.entities.suspend_foot_occupation(id);
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.navigation.path_runtime_mut().clear_blockage();
        }
    }
    let Some(facing) =
        self::hover(&substrate.entities, id).map(|hover| hover.facing_current(frame))
    else {
        return;
    };
    let [x, y] =
        crate::util::native_trig::facing_step_world_xy([location.x, location.y], facing, speed);
    let next = DriveCoord { x, y, z };
    //Fix Original Gameplay Bugs: a refused cell keeps the Foot in its own,
    //stepped there as within it (Simulation::hover_slide_refusal).
    let next = refused.unwrap_or(next);
    if coord_cell(next) == coord_cell(location) {
        //5149F7..514A1E: SetCoords and SetZ with +74 cleared, so without
        //a Mark; VERA's SetCoords never marks.
        super::super::ground_pose::foot_set_location(
            &mut substrate.entities,
            id,
            next,
            rules,
            interner,
        );
        return;
    }
    //5148DF..514973: Mark(REMOVE), SetCoords, SetZ, the bridge byte from
    //the new cell and the height, Mark(PUT).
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
    super::super::ground_pose::foot_set_location(
        &mut substrate.entities,
        id,
        next,
        rules,
        interner,
    );
    let terrain = resolved_terrain.as_ref();
    if let (Some(terrain), Some((entity, status))) =
        (terrain, substrate.entities.get_with_status(id))
    {
        let cells = NativeCellQuery::canonical(terrain);
        let entered = cells.lookup_world(x, y);
        let structural = cells.flags(entered) & 0x100 != 0;
        let height = super::super::air_movement::current_fly_height(
            entity,
            status.on_bridge(),
            Some(terrain),
        );
        let reaches_deck = ground_pose::corrected_deck_z(terrain, entered)
            .map_or(height >= BRIDGE_DECK_HEIGHT_LEPTONS, |deck| next.z >= deck);
        let on_bridge = structural && (status.on_bridge() || reaches_deck);
        let level = cells.ground_fields(entered).0;
        let deck = terrain.corrected_high_bridge_deck_at(entered);
        if let Some((entity, status)) = substrate.entities.get_mut_with_status(id) {
            status.on_bridge_mut().store(on_bridge);
            entity
                .position
                .store_cell_level_on_deck(level, on_bridge, deck);
        }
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
}

/// Process 0x00514A21..0x00514C12: the altitude controller and the
/// Shove tail and the water DropAsBomb gate.
fn hover_process_tail(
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
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    Simulation::hover_altitude(session, &mut *substrate, &*resolved_terrain, id, rules);
    hover_spin_tail(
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
        effects,
    );
}

/// Original Process suffix514AD0..514C12, after altitude adjustment.
fn hover_spin_tail(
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
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    //514AD0..514AD5: an object not spinning on entry skips the entire
    // tail, including water admission. Power_Off516BF0 starts the spin.
    let was_spinning = substrate
        .entities
        .get(id)
        .and_then(runtime)
        .is_some_and(HoverRuntime::is_shove_turning);
    Simulation::hover_shove(session, &mut *substrate, &*resolved_terrain, id);
    //514B49..514C0C: when this spin ends, water below floor+104 drops
    //the Foot as a bomb. Startup513AE0 initializes A8F1C0=104;
    //this is a positive threshold, not one level below the surface.
    let drop = was_spinning
        && substrate.entities.get(id).is_some_and(|entity| {
            runtime(entity).is_some_and(|h| !h.is_shove_turning())
                && hover_shove_end_drops(
                    ground_pose::position_world_coord(&entity.position),
                    resolved_terrain.as_ref(),
                )
        });
    if drop {
        drop_as_bomb(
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
            crate::sim::world::UninitContext::new(rules).with_effects(effects),
        );
    }
}

/// `0x00514B49..0x00514C0C`: a shove turn that ends over water below
/// floor+104 drops the Foot as a bomb. Shared by the serial tail and the pure
/// planner so both decide from the same post-altitude location.
fn hover_shove_end_drops(at: DriveCoord, terrain: Option<&ResolvedTerrainGrid>) -> bool {
    let Some(terrain) = terrain else {
        return false;
    };
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup_world(at.x, at.y);
    cells.land_type(cell) == 2
        && ground_pose::query_ground_height(&cells, at)
            .is_ok_and(|floor| at.z < floor.wrapping_add(GROUND_LEVEL_HEIGHT_LEPTONS))
}

impl Simulation {
    fn hover_shove(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
    ) {
        let frame = session.binary_frame();
        let cells = resolved_terrain.as_ref().map(NativeCellQuery::canonical);
        let powered = substrate
            .entities
            .get_with_status(id)
            .is_some_and(|(entity, status)| {
                hover_is_powered(entity, status.on_bridge(), cells.as_ref())
            });
        let Some((entity, body_facing)) = substrate.entities.get_mut_with_body_facing(id) else {
            return;
        };
        let Some(hover) = runtime_mut(entity) else {
            return;
        };
        if !hover.is_shove_turning() {
            return;
        }
        if !powered {
            hover.stop_shove_turning();
            return;
        }
        //514AE5..514B47: PrimaryFacing.UpdateFacing(Current + steps << 8),
        //then one step back toward zero.
        let steps = hover.shove_steps();
        let paid = steps.signum();
        hover.pay_shove_steps(paid);
        let current = body_facing.current(frame);
        body_facing.snap(current.wrapping_add((steps << 8) as u16), frame);
    }

    /// 0x00513D20 on the Foot: GetHeight, the controller, SetHeight with the
    /// mark byte cleared.
    fn hover_altitude(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        let frame = session.binary_frame() as i32;
        let terrain = resolved_terrain.as_ref();
        let Some((entity, status)) = substrate.entities.get_mut_with_status(id) else {
            return;
        };
        let height =
            super::super::air_movement::current_fly_height(entity, status.on_bridge(), terrain);
        let location = ground_pose::position_world_coord(&entity.position);
        //513D45..513DDC: the ground (0x00578080) one direction step ahead
        //above the ground here.
        let climbing = terrain.is_some_and(|terrain| {
            let cells = NativeCellQuery::canonical(terrain);
            path_word(entity, 0).is_some_and(|direction| {
                let ahead = super::super::track_head::offset_head(location, direction);
                let ground = |at: DriveCoord| ground_pose::query_ground_height(&cells, at).ok();
                matches!((ground(ahead), ground(location)), (Some(next), Some(here)) if next > here)
            })
        });
        let powered = entity
            .locomotor
            .as_ref()
            .is_some_and(|loco| loco.is_powered());
        // The scenario ID sets the bob phase, and its parity selects the period.
        let scenario_id = entity.native_unique_id();
        let Some(hover) = runtime_mut(entity) else {
            return;
        };
        let visible = hover.altitude_step(height, climbing, scenario_id, frame, powered, rules);
        //513E74..513E8C: SetHeight with +0x74 cleared, so unmarked.
        Self::set_object_height_unmarked(substrate, resolved_terrain, id, visible);
    }

    /// SpeedUpdate 0x00515ED0.
    fn hover_speed_update(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        out: &mut HoverProcessOutcome,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), FrameAdvanceError> {
        let frame = self.session.binary_frame();
        let terrain = self.map.resolved_terrain.as_ref();
        let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
            return Ok(());
        };
        let Some(hover) = runtime(entity) else {
            return Ok(());
        };
        let Some(head) = hover.head() else {
            //5162BA..516309: moving with no head asks for one.
            if hover.is_moving() {
                self.substrate.hover_set_speed(id, true);
                self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
                self.hover_process_movement(id, true, rules, registry, out, effects)?;
            }
            return Ok(());
        };
        let foot = ground_pose::position_world_coord(&entity.position);
        let airborne = hover_is_powered(
            entity,
            status.on_bridge(),
            terrain.map(NativeCellQuery::canonical).as_ref(),
        );
        let pushed = hover.is_pushed();
        let boost = matches!(
            (path_word(entity, 0), path_word(entity, 1)),
            (Some(first), Some(second)) if first == second
        );
        let look_ahead = match path_word(entity, 0) {
            Some(direction) if direction != crate::util::direction::TUBE_STEP_DIRECTION => {
                super::super::track_head::offset_head(head, direction)
            }
            _ => head,
        };
        let (entity, body_facing) = self
            .substrate
            .entities
            .get_mut_with_body_facing(id)
            .expect("same Hover Foot");
        let Some(hover) = runtime_mut(entity) else {
            return Ok(());
        };
        hover.choose_request(foot, head, airborne, frame);
        hover.ramp_speed(boost, rules);
        //5161E7..5162AD: a moving, unpushed Foot points its PrimaryFacing
        //one cell past the head.
        let request_positive = hover.request_is_positive();
        if request_positive && !pushed {
            let look = facing16_from_delta(
                look_ahead.x.wrapping_sub(foot.x),
                look_ahead.y.wrapping_sub(foot.y),
            );
            body_facing.set(look, frame);
        }
        Ok(())
    }
}

/// A stationary Hover whose Process tail is only the altitude controller and
/// the shove-turn spin tail.
#[derive(Debug, Clone)]
pub(crate) struct HoverIdlePlan {
    pub(crate) runtime: HoverRuntime,
    pub(crate) height: i32,
    pub(crate) on_bridge: bool,
    /// Body facing snap from a powered shove turn (514AE5..514B47).
    pub(crate) facing: Option<u16>,
    pub(crate) drop_as_bomb: bool,
}

impl HoverIdlePlan {
    pub(crate) const fn has_ordered_effects(&self) -> bool {
        self.drop_as_bomb
    }
}

/// Plan `HoverLocomotionClass::Process` (0x00514310) for a stationary Hover.
/// The altitude controller is pure; a shove turn ending over water is
/// recorded for the deferred ordered `drop_as_bomb` commit. Moving Hovers
/// still take the serial Process.
pub(crate) fn plan_hover_idle_step(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
) -> Option<HoverIdlePlan> {
    let (entity, status) = entry.entities.get_with_status(id)?;
    let loco = entity.locomotor.as_ref()?;
    let hover = loco.hover_runtime()?;
    if hover.is_moving() {
        return None;
    }
    let rules = entry.rules;
    let frame = entry.session.binary_frame();
    let terrain = entry.terrain;
    let height =
        super::super::air_movement::current_fly_height(entity, status.on_bridge(), terrain);
    let location = ground_pose::position_world_coord(&entity.position);
    let climbing = terrain.is_some_and(|terrain| {
        let cells = NativeCellQuery::canonical(terrain);
        path_word(entity, 0).is_some_and(|direction| {
            let ahead = super::super::track_head::offset_head(location, direction);
            let ground = |at: DriveCoord| ground_pose::query_ground_height(&cells, at).ok();
            matches!((ground(ahead), ground(location)), (Some(next), Some(here)) if next > here)
        })
    });
    let powered = loco.is_powered();
    let scenario_id = entity.native_unique_id();
    let mut next = hover.clone();
    let visible = next.altitude_step(height, climbing, scenario_id, frame as i32, powered, rules);
    let mut post_position = entity.position;
    post_position.set_height(status.on_bridge(), visible, terrain, None);
    let at = ground_pose::position_world_coord(&post_position);
    let was_spinning = hover.is_shove_turning();
    let facing = if was_spinning {
        // 514AE5..514B47 runs after 513D20 set the altitude. `hover_is_powered`
        // reads the base power flag or the post-altitude GetHeight.
        let post_height = if post_position.exact_z_leptons().is_some() {
            let cells = terrain.map(NativeCellQuery::canonical);
            super::super::air_movement::object_height_in_query(
                at,
                status.on_bridge(),
                cells.as_ref(),
            )
        } else {
            0
        };
        if powered || post_height > 0 {
            let steps = hover.shove_steps();
            let current = entry.entities.body_facing_current(id, frame)?;
            next.pay_shove_steps(steps.signum());
            Some(current.wrapping_add((steps << 8) as u16))
        } else {
            next.stop_shove_turning();
            None
        }
    } else {
        None
    };
    let drop_as_bomb =
        was_spinning && !next.is_shove_turning() && hover_shove_end_drops(at, terrain);
    Some(HoverIdlePlan {
        runtime: next,
        height: visible,
        on_bridge: status.on_bridge(),
        facing,
        drop_as_bomb,
    })
}

/// Read-only twin of [`Simulation::hover_slide_refusal`] for a planned Hover
/// step. The outer `None` asks the caller to fall back to the serial path
/// (missing terrain or an entry query error), mirroring the serial error.
fn plan_hover_slide_refusal(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
    entity: &GameEntity,
    on_bridge: bool,
    location: DriveCoord,
    z: i32,
    speed: i32,
    facing: u16,
    next_head: Option<DriveCoord>,
) -> Option<Option<SlideRefusal>> {
    let terrain = entry.terrain?;
    let [x, y] =
        crate::util::native_trig::facing_step_world_xy([location.x, location.y], facing, speed);
    let next = DriveCoord { x, y, z };
    let from = coord_cell(location);
    let to = coord_cell(next);
    if to == from || next_head.is_some_and(|head| coord_cell(head) == to) {
        return Some(None);
    }
    let Some(direction) = crate::util::direction::direction_from_delta(
        i32::from(to.0.wrapping_sub(from.0).signum()),
        i32::from(to.1.wrapping_sub(from.1).signum()),
    ) else {
        return Some(None);
    };
    let cells = NativeCellQuery::canonical(terrain);
    let height = ground_pose::query_object_cell_height(
        &cells,
        ground_pose::position_world_coord(&entity.position),
        on_bridge,
    );
    let code = entry
        .foot_can_enter(
            id,
            terrain.native_cell_identity(to),
            crate::sim::movement::infantry_entry::InfantryEntryArgs {
                direction: i32::from(direction),
                height,
                previous_cell: None,
            },
        )
        .ok()?;
    if !matches!(code, 3 | 4 | 5 | 7) {
        return Some(None);
    }
    let layer = if on_bridge {
        super::super::locomotor::MovementLayer::Bridge
    } else {
        super::super::locomotor::MovementLayer::Ground
    };
    let occupied = u16::try_from(to.0)
        .ok()
        .zip(u16::try_from(to.1).ok())
        .and_then(|(rx, ry)| entry.occupancy.get(rx, ry))
        .is_some_and(|cell| {
            cell.iter()
                .any(|object| object.layer == layer && !object.is_building)
        });
    if occupied {
        return Some(None);
    }
    let edge = |value: i32, cell: i16| {
        let low = i32::from(cell) * 256;
        value.clamp(low, low + 255)
    };
    let kept = DriveCoord {
        x: edge(next.x, from.0),
        y: edge(next.y, from.1),
        z,
    };
    Some(Some(SlideRefusal {
        kept,
        pinned: kept.x == location.x && kept.y == location.y,
    }))
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct HoverRefusedStopPlan {
    /// The remaining head lies in the stopped cell or one of its eight
    /// neighbours, so [`Simulation::hover_apply_refused_stop`] keeps it.
    pub(crate) head_beside: bool,
    /// A destination sends the stopped Hover through `hover_restart_path`.
    pub(crate) has_destination: bool,
}

/// A moving Hover frame whose speed update, position step, altitude controller
/// and shove-turn spin tail have no path or occupancy side effects beyond a
/// first moving frame's location-claim release, a cross-cell Mark pair, a
/// simple or away-radio-contact arrival's occupation resume, an in-cell
/// destination stop with its null-destination setter, followers carried by a
/// same-cell step, and FixOriginalBugs' pinned refused-slide stop.
#[derive(Debug, Clone)]
pub(crate) struct HoverMovePlan {
    pub(crate) runtime: HoverRuntime,
    pub(crate) location: Option<DriveCoord>,
    pub(crate) body_facing: Option<u16>,
    /// Body facing snap from a powered shove turn (514AE5..514B47), applied
    /// after the speed update's steering write.
    pub(crate) shove_facing: Option<u16>,
    pub(crate) height: i32,
    pub(crate) on_bridge: bool,
    /// Whether this step crosses a cell boundary. The deferred commit runs
    /// Mark(REMOVE), `foot_set_location`, the destination cell's bridge/deck
    /// fields and Mark(PUT) in that serial order.
    pub(crate) cross_cell: bool,
    /// Destination cell ground level and high-bridge deck stored with
    /// `store_cell_level_on_deck` on a cross-cell step.
    pub(crate) cell_surface: Option<(u8, Option<i16>)>,
    /// The location step moves OpenTopped riders or a parasite follower, so
    /// the deferred commit replays `foot_set_location` before setting height.
    pub(crate) follows_tail: bool,
    /// A simple arrival resumes Foot occupation and clears path blockage
    /// before the step; the deferred commit replays those writes first.
    pub(crate) resume_occupation: bool,
    /// `hover_stop_in_destination_cell` (`0x5164E1..0x51657F`) stopped an
    /// in-cell destination: replay that shared stop and null-destination call
    /// before the step fields.
    pub(crate) stop_at_destination: bool,
    /// Fix Original Gameplay Bugs pinned the step against a refused cell: the
    /// deferred commit zeroes speed and runs the shared refused-stop tail.
    pub(crate) refused_stop: Option<HoverRefusedStopPlan>,
    /// A stopped Hover facing its head restarts at full Fuel speed: the serial
    /// host sets `foot_speed` to one and computes the post-restart step from
    /// that full fraction.
    pub(crate) set_full_speed: bool,
    /// The old head's raw claim released by the restart's ProcessMovement.
    pub(crate) release_head: Option<DriveCoord>,
    pub(crate) release_occupation: Option<DriveCoord>,
    pub(crate) drop_as_bomb: bool,
}

impl HoverMovePlan {
    pub(crate) fn has_ordered_effects(&self) -> bool {
        self.release_occupation.is_some()
            || self.drop_as_bomb
            || self.follows_tail
            || self.cross_cell
            || self.resume_occupation
            || self.stop_at_destination
            || self.refused_stop.is_some()
            || self.set_full_speed
            || self.release_head.is_some()
    }
}

/// Publish the Hover fields of a planned frame. Shared by the pure commit path
/// and the deferred ordered commit.
pub(crate) fn commit_hover_move_fields(
    entities: &mut EntityStore,
    slot: EntitySlot,
    id: u64,
    step: &HoverMovePlan,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {
    let mut applied = false;
    let Some(()) = entities.edit_movement(slot, id, false, |entity, mut hot| {
        if let Some(loco) = entity.locomotor.as_mut()
            && let Some(installed) = loco.hover_runtime_mut()
        {
            *installed = step.runtime.clone();
            applied = true;
        }
        if !step.follows_tail {
            if let Some(location) = step.location
                && !step.cross_cell
            {
                entity.position.put_location(location);
            }
            if let Some(facing) = step.body_facing {
                hot.body_facing_mut().set(facing, binary_frame);
            }
            if let Some(facing) = step.shove_facing {
                hot.body_facing_mut().snap(facing, binary_frame);
            }
            entity
                .position
                .set_height(step.on_bridge, step.height, resolved_terrain, None);
        } else {
            if let Some(facing) = step.body_facing {
                hot.body_facing_mut().set(facing, binary_frame);
            }
            if let Some(facing) = step.shove_facing {
                hot.body_facing_mut().snap(facing, binary_frame);
            }
        }
    }) else {
        return false;
    };
    applied
}

/// Publish a planned stationary Hover frame and its recorded ordered
/// `DropAsBomb`, committed in slot order by the deferred loop.
pub(crate) fn apply_planned_hover_idle_step(
    sim: &mut Simulation,
    id: u64,
    slot: EntitySlot,
    step: &HoverIdlePlan,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let binary_frame = sim.session.binary_frame();
    let resolved_terrain = sim.map.resolved_terrain.as_ref();
    let mut applied = false;
    let Some(()) = sim
        .substrate
        .entities
        .edit_movement(slot, id, false, |entity, mut hot| {
            if let Some(loco) = entity.locomotor.as_mut()
                && let Some(installed) = loco.hover_runtime_mut()
            {
                *installed = step.runtime.clone();
                applied = true;
            }
            if let Some(facing) = step.facing {
                hot.body_facing_mut().snap(facing, binary_frame);
            }
            entity
                .position
                .set_height(step.on_bridge, step.height, resolved_terrain, None);
        })
    else {
        return false;
    };
    if !applied {
        return false;
    }
    if step.drop_as_bomb {
        sim.drop_as_bomb(
            id,
            crate::sim::world::UninitContext::new(rules).with_effects(effects),
        );
    }
    true
}

/// Publish a planned Hover frame with recorded ordered effects. The first
/// moving frame's occupation release runs at the pre-step location before the
/// planned runtime and pose fields commit; a shove turn ending over water runs
/// `DropAsBomb` after that commit.
pub(crate) fn apply_planned_hover_step(
    sim: &mut Simulation,
    id: u64,
    slot: EntitySlot,
    step: &HoverMovePlan,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((_, entity)) = sim.substrate.entities.get_at_slot(slot, id) else {
        return false;
    };
    if !entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.hover_runtime())
        .is_some()
    {
        return false;
    }
    if step.resume_occupation {
        sim.substrate.entities.resume_foot_occupation(id);
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.navigation.path_runtime_mut().clear_blockage();
        }
    }
    if step.stop_at_destination {
        sim.hover_stop_in_destination_cell(id, rules, effects);
    }
    if step.set_full_speed
        && let Some(entity) = sim.substrate.entities.get_mut(id)
    {
        entity.foot_speed.set_speed_fraction(SIM_ONE);
    }
    if let Some(head) = step.release_head {
        Simulation::track_raw_mark_at(
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            id,
            head,
            false,
            rules.ares_form(),
        );
    }
    if let Some(coord) = step.release_occupation {
        Simulation::track_raw_mark_at(
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            id,
            coord,
            false,
            rules.ares_form(),
        );
        sim.substrate.entities.suspend_foot_occupation(id);
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.navigation.path_runtime_mut().clear_blockage();
        }
    }
    if step.cross_cell
        && let Some(location) = step.location
    {
        sim.foot_mark_remove(id, rules, Some(rules.overlay_registry()));
        crate::sim::movement::ground_pose::foot_set_location(
            &mut sim.substrate.entities,
            id,
            location,
            rules,
            &sim.interner,
        );
        if let Some((level, deck)) = step.cell_surface
            && let Some((entity, status)) = sim.substrate.entities.get_mut_with_status(id)
        {
            status.on_bridge_mut().store(step.on_bridge);
            entity
                .position
                .store_cell_level_on_deck(level, step.on_bridge, deck);
        }
        sim.foot_mark_put(id, rules, Some(rules.overlay_registry()));
    }
    if !commit_hover_move_fields(
        &mut sim.substrate.entities,
        slot,
        id,
        step,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
    ) {
        return false;
    }
    if step.follows_tail
        && let Some(location) = step.location
    {
        crate::sim::movement::ground_pose::foot_set_location(
            &mut sim.substrate.entities,
            id,
            location,
            rules,
            &sim.interner,
        );
        let terrain = sim.map.resolved_terrain.as_ref();
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity
                .position
                .set_height(step.on_bridge, step.height, terrain, None);
        }
    }
    if step.drop_as_bomb {
        sim.drop_as_bomb(
            id,
            crate::sim::world::UninitContext::new(rules).with_effects(effects),
        );
    }
    if let Some(stop) = step.refused_stop {
        Simulation::hover_apply_refused_stop(
            &sim.session,
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            id,
            rules,
            stop.head_beside,
            stop.has_destination,
        );
    }
    true
}

fn hover_radio_contact_cell(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
    entity: &crate::sim::game_entity::GameEntity,
) -> Option<(i16, i16)> {
    match entity.seldom.radio_contacts.slot(0) {
        None => Some((0, 0)),
        Some(contact) => {
            let contact_entity = entry.entities.get(contact)?;
            let coordinate = super::super::navcom::live_object_navigation_coordinate(
                contact_entity,
                entry.entities,
                Some(id),
                entry.terrain,
                Some((entry.rules, entry.interner)),
            )
            .ok()?;
            Some(coord_cell(coordinate))
        }
    }
}

/// Plan `HoverLocomotionClass::Process` for a moving Hover whose path search
/// does not run. A crossing records the destination cell's bridge/deck fields
/// and Mark pair; with FixOriginalBugs a refused slide clamps the step to its
/// current cell and a pinned step records the zero-speed refused-stop tail
/// (head keep, release or path restart). A stopped Hover facing its in-cell
/// head records the full-speed restart; when its destination is in that cell,
/// it also records the destination stop and keeps or releases the head as the
/// serial Process does. A simple or away-radio-contact arrival resumes Foot
/// occupation; an in-cell destination arrival also records the shared stop
/// and null-destination setter for deferred replay. The first moving frame's
/// release and a shove turn ending over water are recorded for ordered commit.
pub(crate) fn plan_hover_move_step(
    entry: crate::sim::world::EntryReadContext<'_>,
    id: u64,
) -> Option<HoverMovePlan> {
    let rules = entry.rules;
    let frame = entry.session.binary_frame();
    let terrain = entry.terrain;
    let (entity, status) = entry.entities.get_with_status(id)?;
    if !entry.entities.is_object_alive(id) {
        return None;
    }
    let loco = entity.locomotor.as_ref()?;
    let hover = loco.hover_runtime()?;
    if !hover.is_moving() || hover.head().is_none() {
        return None;
    }
    let has_followers = (rules.parasite_follows_set_location()
        && entity.parasite().eater().is_some())
        || entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty());
    let (slot, _) = entry.entities.get_in_hot_slot(id)?;
    let head = hover.head()?;
    let foot = ground_pose::position_world_coord(&entity.position);
    let airborne = hover_is_powered(
        entity,
        status.on_bridge(),
        terrain.map(NativeCellQuery::canonical).as_ref(),
    );
    let pushed = hover.is_pushed();
    let boost = matches!(
        (path_word(entity, 0), path_word(entity, 1)),
        (Some(first), Some(second)) if first == second
    );
    let look_ahead = match path_word(entity, 0) {
        Some(direction) if direction != crate::util::direction::TUBE_STEP_DIRECTION => {
            super::super::track_head::offset_head(head, direction)
        }
        _ => head,
    };
    let mut next = hover.clone();
    next.choose_request(foot, head, airborne, frame);
    next.ramp_speed(boost, rules);
    let body_facing = (next.request_is_positive() && !pushed).then(|| {
        facing16_from_delta(
            look_ahead.x.wrapping_sub(foot.x),
            look_ahead.y.wrapping_sub(foot.y),
        )
    });
    let mut speed = next.step_leptons(hover_foot_speed(
        entry.entities,
        entry.interner,
        entry.houses,
        id,
        rules,
    ));
    let head_now = null_coord(next.head());
    let desired = facing16_from_delta(
        head_now.x.wrapping_sub(foot.x),
        head_now.y.wrapping_sub(foot.y),
    );
    let aligned = next.facing_current(frame) == desired;
    let mut set_full_speed = false;
    let mut release_head = None;
    let mut resume_occupation = false;
    let mut stop_at_destination = false;
    if speed == 0 && aligned {
        let path_none = path_word(entity, 0).is_none();
        let head_at_foot = next
            .head()
            .is_some_and(|head| coord_cell(head) == coord_cell(foot));
        let simple = hover.destination().is_none()
            && path_none
            && !entity.parasite().is_paralyzed(frame)
            && head_at_foot;
        let destination_restart = !simple
            && path_none
            && !entity.parasite().is_paralyzed(frame)
            && entity.category() == crate::map::entities::EntityCategory::Unit
            && entity.navigation.nav_com().is_none()
            && !entity.seldom.setter_force_reassign.is_raised()
            && !teleporter_unit(entry.interner, entity, rules)
            && entry
                .interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| !object.balloon_hover)
            && hover.destination().is_some()
            && hover.destination() != hover.head()
            && hover.destination().is_some_and(|destination| {
                coord_cell(destination) == coord_cell(foot)
                    && foot_navigation_coordinate(entry.entities, terrain, id).is_ok_and(
                        |navigation| {
                            navigation.z.wrapping_sub(destination.z).wrapping_abs()
                                < 2 * GROUND_LEVEL_HEIGHT_LEPTONS
                        },
                    )
            });
        if !simple && !destination_restart {
            return None;
        }
        next.request_full_speed();
        if destination_restart {
            next.stop_moving();
            stop_at_destination = true;
            if head_at_foot {
                release_head = next.take_head();
            }
        } else {
            release_head = next.take_head();
        }
        set_full_speed = true;
        speed = next.step_leptons(hover_foot_speed_full(
            entry.entities,
            entry.interner,
            entry.houses,
            id,
            rules,
        ));
        if destination_restart {
            let head_after_restart = null_coord(next.head());
            let reach_after_restart = native_xy_distance(
                foot.x.wrapping_sub(head_after_restart.x),
                foot.y.wrapping_sub(head_after_restart.y),
            );
            if speed >= reach_after_restart {
                if head_at_foot || speed >= native_xy_distance(foot.x, foot.y) {
                    return None;
                }
                let contact_cell = hover_radio_contact_cell(entry, id, entity)?;
                if coord_cell(foot) == contact_cell {
                    return None;
                }
                next.clear_head();
                next.clear_pushed();
                resume_occupation = true;
            }
        }
    }
    let head_after = null_coord(next.head());
    let reach = native_xy_distance(
        foot.x.wrapping_sub(head_after.x),
        foot.y.wrapping_sub(head_after.y),
    );
    if speed >= reach {
        let path_none = path_word(entity, 0).is_none();
        let contact_cell = hover_radio_contact_cell(entry, id, entity)?;
        if coord_cell(foot) == contact_cell {
            return None;
        }
        let simple = hover.destination().is_none() && path_none;
        let settled_destination = (hover.destination().is_some()
            && hover.destination() != hover.head()
            && entity.category() == crate::map::entities::EntityCategory::Unit
            && !teleporter_unit(entry.interner, entity, rules)
            && entry
                .interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| !object.balloon_hover)
            && path_none)
            .then(|| {
                let destination = next.destination()?;
                if coord_cell(destination) != coord_cell(foot) {
                    return None;
                }
                let navigation = foot_navigation_coordinate(entry.entities, terrain, id).ok()?;
                let dz = navigation.z.wrapping_sub(destination.z).wrapping_abs();
                (dz < 2 * GROUND_LEVEL_HEIGHT_LEPTONS).then_some(())
            })
            .flatten()
            .is_some();
        if !simple && !settled_destination {
            return None;
        }
        next.clear_pushed();
        if settled_destination {
            // `hover_path_and_arrival` stops the Foot and sends the null
            // destination through the class setter before dropping the head.
            next.stop_moving();
            stop_at_destination = true;
        }
        next.clear_head();
        resume_occupation = true;
    }
    let release_occupation =
        (speed > 0 && next.head().is_some() && entry.entities.foot_occupation_enabled_at(slot))
            .then_some(foot);
    let mut position = entity.position;
    let mut location = None;
    let mut cross_cell = false;
    let mut refused_stop = None;
    if speed > 0 {
        let facing = next.facing_current(frame);
        let [x, y] =
            crate::util::native_trig::facing_step_world_xy([foot.x, foot.y], facing, speed);
        let mut stepped = DriveCoord { x, y, z: foot.z };
        if rules.blocks_hover_slide_into_impassable() && coord_cell(stepped) != coord_cell(foot) {
            let refusal = plan_hover_slide_refusal(
                entry,
                id,
                entity,
                status.on_bridge(),
                foot,
                foot.z,
                speed,
                facing,
                next.head(),
            )?;
            if let Some(refusal) = refusal {
                stepped = refusal.kept;
                if refusal.pinned {
                    let cell = coord_cell(stepped);
                    let head_beside = next.head().is_some_and(|head| {
                        let head = coord_cell(head);
                        head.0.abs_diff(cell.0) <= 1 && head.1.abs_diff(cell.1) <= 1
                    });
                    refused_stop = Some(HoverRefusedStopPlan {
                        head_beside,
                        has_destination: next.destination().is_some(),
                    });
                }
            }
        }
        if coord_cell(stepped) != coord_cell(foot) {
            cross_cell = true;
        }
        position.put_location(stepped);
        location = Some(stepped);
    }
    let mut on_bridge = status.on_bridge();
    let mut cell_surface = None;
    if cross_cell {
        let stepped = location?;
        if let Some(terrain) = terrain {
            let cells = NativeCellQuery::canonical(terrain);
            let entered = cells.lookup_world(stepped.x, stepped.y);
            let structural = cells.flags(entered) & 0x100 != 0;
            let before = ground_pose::position_world_coord(&position);
            let height_before = if position.exact_z_leptons().is_some() {
                super::super::air_movement::object_height_in_query(before, on_bridge, Some(&cells))
            } else {
                0
            };
            let reaches_deck = ground_pose::corrected_deck_z(terrain, entered)
                .map_or(height_before >= BRIDGE_DECK_HEIGHT_LEPTONS, |deck| {
                    stepped.z >= deck
                });
            on_bridge = structural && (on_bridge || reaches_deck);
            let level = cells.ground_fields(entered).0;
            let deck = terrain.corrected_high_bridge_deck_at(entered);
            position.store_cell_level_on_deck(level, on_bridge, deck);
            cell_surface = Some((level, deck));
        }
    }
    let at = ground_pose::position_world_coord(&position);
    let height = if position.exact_z_leptons().is_some() {
        let cells = terrain.map(NativeCellQuery::canonical);
        super::super::air_movement::object_height_in_query(at, on_bridge, cells.as_ref())
    } else {
        0
    };
    let climbing = terrain.is_some_and(|terrain| {
        let cells = NativeCellQuery::canonical(terrain);
        path_word(entity, 0).is_some_and(|direction| {
            let ahead = super::super::track_head::offset_head(at, direction);
            let ground = |at: DriveCoord| ground_pose::query_ground_height(&cells, at).ok();
            matches!((ground(ahead), ground(at)), (Some(next), Some(here)) if next > here)
        })
    });
    let powered = loco.is_powered();
    let scenario_id = entity.native_unique_id();
    let visible = next.altitude_step(height, climbing, scenario_id, frame as i32, powered, rules);
    position.set_height(on_bridge, visible, terrain, None);
    let was_spinning = hover.is_shove_turning();
    let mut facing_state = entry.entities.body_facing(id)?;
    if let Some(target) = body_facing {
        facing_state.set(target, frame);
    }
    let shove_facing = if was_spinning {
        // 514AE5..514B47 runs after 513D20 set the altitude.
        let post_height = if position.exact_z_leptons().is_some() {
            let post_at = ground_pose::position_world_coord(&position);
            let cells = terrain.map(NativeCellQuery::canonical);
            super::super::air_movement::object_height_in_query(
                post_at,
                status.on_bridge(),
                cells.as_ref(),
            )
        } else {
            0
        };
        if powered || post_height > 0 {
            let steps = hover.shove_steps();
            let current = facing_state.current(frame);
            next.pay_shove_steps(steps.signum());
            Some(current.wrapping_add((steps << 8) as u16))
        } else {
            next.stop_shove_turning();
            None
        }
    } else {
        None
    };
    let drop_as_bomb = was_spinning
        && !next.is_shove_turning()
        && hover_shove_end_drops(ground_pose::position_world_coord(&position), terrain);
    Some(HoverMovePlan {
        runtime: next,
        location,
        body_facing,
        shove_facing,
        height: visible,
        on_bridge,
        cross_cell,
        cell_surface,
        follows_tail: !cross_cell && has_followers && location.is_some(),
        resume_occupation,
        stop_at_destination,
        refused_stop,
        set_full_speed,
        release_head,
        release_occupation,
        drop_as_bomb,
    })
}

/// 0x005163B0: an object NavCom (Unit or Infantry) within 24 cells cuts
/// the path there; else a TarCom the Foot can fire at drops the head.
fn hover_trim_path(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if !runtime(entity).is_some_and(HoverRuntime::is_moving) || path_word(entity, 0).is_none() {
        return;
    }
    let destination = null_coord(runtime(entity).and_then(HoverRuntime::destination));
    if substrate.trim_path_for_object_navcom(id, destination) {
        return;
    }
    if foot_can_fire_at_target(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        binary_frame,
        id,
        rules,
        registry,
    ) == Some(true)
        && let Some(entity) = substrate.entities.get_mut(id)
    {
        entity.navigation.path_replay_mut().clear_live_head();
    }
}

impl Simulation {
    /// `Path_And_Arrival` 0x005164D0; `urgency` is Find_Path's third
    /// argument.
    fn hover_path_and_arrival(
        &mut self,
        id: u64,
        urgency: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), FrameAdvanceError> {
        let frame = self.session.binary_frame();
        hover_trim_path(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
            registry,
        );
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(());
        };
        let location = ground_pose::position_world_coord(&entity.position);
        let navigation = foot_navigation_coordinate(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        )
        .map_err(|cause| {
            hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
        })?;
        let entity = self.substrate.entities.get(id).expect("same Hover Foot");
        let Some(destination) = runtime(entity).and_then(HoverRuntime::destination) else {
            return Ok(());
        };
        let same_cell = coord_cell(location) == coord_cell(destination);
        let dz = navigation.z.wrapping_sub(destination.z).wrapping_abs();
        //5164E1..51657F: standing in the destination's cell and band stops.
        if same_cell && dz < 2 * GROUND_LEVEL_HEIGHT_LEPTONS {
            self.hover_stop_in_destination_cell(id, rules, effects);
            return Ok(());
        }
        if path_word(entity, 0).is_some() {
            return Ok(());
        }
        if same_cell && dz <= 2 * GROUND_LEVEL_HEIGHT_LEPTONS {
            return Ok(());
        }
        if !entity
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(frame as i32)
        {
            return Ok(());
        }
        let request = FootPathRequest::track(
            &self.substrate.entities,
            id,
            destination,
            urgency,
            self.playfield_bounds(),
        )
        .ok_or_else(|| {
            hover_error(
                self.session.binary_frame(),
                self.session.tick(),
                id,
                "retired Hover Find_Path requester",
            )
        })?;
        let found = self
            .foot_find_path(&request, rules, registry, effects)
            .map_err(|cause| {
                hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
            })?;
        //51668B..5166BA / 5168D0..516904: +640 = (Frame, PathDelay).
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity
                .navigation
                .path_runtime_mut()
                .start_movement(frame, rules.general.path_delay_ticks());
        } else {
            return Ok(());
        }
        if found != FindPathResult::Failed {
            let answer = hover_found_path(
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
            self.apply_call_follow_ups(rules, effects);
            return answer;
        }
        let answer = hover_failed_path(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut *self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, effects);
        answer
    }
}

/// 0x005168D0..0x00516BCD after a found route.
fn hover_found_path(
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
) -> Result<(), FrameAdvanceError> {
    let Some(entity) = substrate.entities.get(id) else {
        return Ok(());
    };
    if let Some(direction) = path_word(entity, 0) {
        let location = ground_pose::position_world_coord(&entity.position);
        let (dx, dy) = DIRECTION_DELTAS[usize::from(direction & 7)];
        let current = coord_cell(location);
        let cell = (i32::from(current.0) + dx, i32::from(current.1) + dy);
        if crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            cell,
            playfield_bounds,
            resolved_terrain.as_ref(),
        ) && hover_can_enter(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.slave_managers,
            &*interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain.as_ref(),
            overlays,
            ares_firestorm,
            id,
            (cell.0 as i16, cell.1 as i16),
            direction,
            rules,
        )? == 6
            && hover_ally_cell(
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
                cell,
                rules,
            )?
        {
            return Ok(());
        }
    }
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.navigation.path_runtime_mut().reload_retries();
    }
    Ok(())
}

/// The found route's code-6 arm (0x005169BD..0x00516BC5): the nearest
/// object of the cell's list (the deck above three levels), when an ally,
/// either ends the move — close enough, no radio contact, in the stop
/// band — or has the cell scattered. Returns true when the move ended.
fn hover_ally_cell(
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
    cell: (i32, i32),
    rules: &RuleSet,
) -> Result<bool, FrameAdvanceError> {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return Ok(false);
    };
    let cells = NativeCellQuery::canonical(terrain);
    let Some(entity) = substrate.entities.get(id) else {
        return Ok(false);
    };
    let location = ground_pose::position_world_coord(&entity.position);
    let centre = DriveCoord {
        x: cell.0 * 256 + 128,
        y: cell.1 * 256 + 128,
        z: 0,
    };
    let ground = ground_pose::query_ground_height(&cells, centre)
        .map_err(|cause| hover_error(session.binary_frame(), session.tick(), id, cause))?;
    let layer = if location.z > ground + 3 * GROUND_LEVEL_HEIGHT_LEPTONS {
        super::super::locomotor::MovementLayer::Bridge
    } else {
        super::super::locomotor::MovementLayer::Ground
    };
    let Some(nearest) = nearest_cell_object(
        &substrate.occupancy,
        &substrate.entities,
        (cell.0 as u16, cell.1 as u16),
        layer,
        None,
    ) else {
        return Ok(false);
    };
    let allied = substrate
        .entities
        .get(nearest)
        .is_some_and(|object| alliances.is_allied(&*interner, entity.owner(), object.owner()));
    if !allied {
        return Ok(false);
    }
    let destination = null_coord(runtime(entity).and_then(HoverRuntime::destination));
    let close = native_xyz_distance(
        location.x.wrapping_sub(destination.x),
        location.y.wrapping_sub(destination.y),
        location.z.wrapping_sub(destination.z),
    ) < rules.general.close_enough;
    if close
        && entity.seldom.radio_contacts.is_empty()
        && track_stop_band(resolved_terrain.as_ref(), location, destination)
    {
        if let Some(entity) = substrate.entities.get_mut(id) {
            hover_stop_moving(entity);
        }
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
        return Ok(true);
    }
    scatter_blocked_track_cell(
        &substrate.occupancy,
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &*interner,
        houses,
        resolved_terrain.as_ref(),
        id,
        (cell.0 as i16, cell.1 as i16),
        rules,
    );
    Ok(false)
}

/// 0x0051668B..0x005168C3 after Find_Path refused.
fn hover_failed_path(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &mut dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<(), FrameAdvanceError> {
    //5166BD..5166DD: the zone precheck on the live destination, which the
    //failed search's +500 receiver (Stop_Moving) may have nulled.
    let destination =
        null_coord(self::hover(&substrate.entities, id).and_then(HoverRuntime::destination));
    if !foot_path_zone_precheck(
        playfield_bounds,
        playfield_size_height,
        &substrate.entities,
        &*interner,
        session,
        &*teams,
        map.zone_grid.as_ref(),
        map.resolved_terrain.as_ref(),
        id,
        destination,
        rules,
    )
    .map_err(|cause| hover_error(session.binary_frame(), session.tick(), id, cause))?
    {
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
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
            &*teams,
            houses,
            map.zone_grid.as_ref(),
            &map.path_grid,
            &map.resolved_terrain,
            &map.shared_cell_dummy,
            map.overlay_grid.as_ref(),
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        return Ok(());
    }
    let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
        return Ok(());
    };
    let mission = hot.mission().effective().known();
    let location = ground_pose::position_world_coord(&entity.position);
    //5166E7..5167BD: not Enter, close enough, Move or AreaGuard.
    if mission != Some(MissionType::Enter)
        && native_xyz_distance(
            location.x.wrapping_sub(destination.x),
            location.y.wrapping_sub(destination.y),
            location.z.wrapping_sub(destination.z),
        ) < rules.general.close_enough
        && matches!(mission, Some(MissionType::Move | MissionType::AreaGuard))
    {
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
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
            &*teams,
            houses,
            map.zone_grid.as_ref(),
            &map.path_grid,
            &map.resolved_terrain,
            &map.shared_cell_dummy,
            map.overlay_grid.as_ref(),
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        if !hover_alive(&substrate.entities, id) {
            return Ok(());
        }
    } else if substrate
        .entities
        .get(id)
        .is_some_and(|e| e.navigation.path_runtime().retries_left() > 0)
    {
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity
                .navigation
                .path_runtime_mut()
                .decrement_retries_left();
        }
    } else {
        //5167D5..51681B: give up, with the retained scold sound.
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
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
            &*teams,
            houses,
            map.zone_grid.as_ref(),
            &map.path_grid,
            &map.resolved_terrain,
            &map.shared_cell_dummy,
            map.overlay_grid.as_ref(),
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        if !hover_alive(&substrate.entities, id) {
            return Ok(());
        }
        Simulation::play_foot_path_scold(&*substrate, &mut *sounds, id, rules);
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.navigation.path_runtime_mut().clear_scold_latch();
        }
    }
    // Sim-scale deviation (notes wait for the world caller): what the
    // null setters above leave, then the target drop below, apply after
    // the scold, the head and Stop_Moving (516822..5168C3).
    //516822..5168C3: a stopped Foot drops a target it cannot fire at;
    //then the head and Stop_Moving.
    if !hover_is_moving(&substrate.entities, id) {
        drop_unfireable_target(
            playfield_bounds,
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            &mut substrate.call_follow_ups,
            &substrate.voxel_anims,
            &*interner,
            terrain_objects,
            session,
            alliances,
            teams,
            houses,
            map,
            id,
            rules,
            registry,
        );
    }
    Simulation::hover_release_head(
        &mut *substrate,
        &map.path_grid,
        &map.resolved_terrain,
        id,
        rules.ares_form(),
    );
    if let Some(entity) = substrate.entities.get_mut(id) {
        hover_stop_moving(entity);
    }
    Ok(())
}

/// Unit `Can_Enter_Cell` (+0x1AC) for a Hover candidate, with the Techno
/// height (0x005F5F00).
fn hover_can_enter(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    cell: (i16, i16),
    direction: u8,
    rules: &RuleSet,
) -> Result<u8, FrameAdvanceError> {
    let terrain = resolved_terrain.ok_or_else(|| {
        hover_error(
            session.binary_frame(),
            session.tick(),
            id,
            "Hover Can_Enter_Cell requires map cells",
        )
    })?;
    let (entity, status) = entities.get_with_status(id).ok_or_else(|| {
        hover_error(
            session.binary_frame(),
            session.tick(),
            id,
            "retired Hover Foot",
        )
    })?;
    let cells = NativeCellQuery::canonical(terrain);
    let height = ground_pose::query_object_cell_height(
        &cells,
        ground_pose::position_world_coord(&entity.position),
        status.on_bridge(),
    );
    crate::sim::world::entry_reads(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        rules,
    )
    .foot_can_enter(
        id,
        terrain.native_cell_identity(cell),
        InfantryEntryArgs {
            direction: i32::from(direction),
            height,
            previous_cell: None,
        },
    )
    .map_err(|cause| hover_error(session.binary_frame(), session.tick(), id, cause))
}

impl Simulation {
    /// `ProcessMovement` 0x00514F70; `retry` is its argument. Returns its
    /// code: 0 accepted or no work, 7 stopped, else the refusal code.
    fn hover_process_movement(
        &mut self,
        id: u64,
        retry: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        out: &mut HoverProcessOutcome,
        effects: &mut FrameEffects<'_>,
    ) -> Result<u8, FrameAdvanceError> {
        let frame = self.session.binary_frame();
        //514F83..514FCA: the old head's claim goes first.
        Self::hover_release_head(
            &mut self.substrate,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            id,
            rules.ares_form(),
        );
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(7);
        };
        if entity.parasite().is_paralyzed(frame) {
            return Ok(7);
        }
        let Some(hover) = runtime(entity) else {
            return Ok(0);
        };
        if !hover.is_moving() || hover.destination().is_none() {
            return Ok(0);
        }
        let Some(direction) = path_word(entity, 0) else {
            //515DEE: no path word asks the continuation.
            self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
            return Ok(0);
        };
        if direction == crate::util::direction::TUBE_STEP_DIRECTION {
            if enter_walk_or_hover_tube(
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
            )
            .map_err(|cause| {
                hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
            })? != crate::sim::movement::tube_movement::TubeEntry::Entered
            {
                // 5152D1..51532E: no valid tube. Drop the track, then send
                // the second null destination through the Foot's class setter.
                hover_drop_track(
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
                self.apply_call_follow_ups(rules, effects);
                self.assign_null_destination(id, rules);
                self.apply_call_follow_ups(rules, effects);
            }
            return Ok(7);
        }
        let location = ground_pose::position_world_coord(&entity.position);
        let current = coord_cell(location);
        let (dx, dy) = DIRECTION_DELTAS[usize::from(direction & 7)];
        let cell = (
            current.0.wrapping_add(dx as i16),
            current.1.wrapping_add(dy as i16),
        );
        let terrain = self.map.resolved_terrain.as_ref().ok_or_else(|| {
            hover_error(
                self.session.binary_frame(),
                self.session.tick(),
                id,
                "Hover ProcessMovement requires map cells",
            )
        })?;
        let cells = NativeCellQuery::canonical(terrain);
        //51533C..5153D5: the head is the candidate's centre on its ground, or
        //its deck when the Foot rides three levels above that ground.
        let mut head = DriveCoord {
            x: i32::from(cell.0) * 256 + 128,
            y: i32::from(cell.1) * 256 + 128,
            z: 0,
        };
        let ground = ground_pose::query_ground_height(&cells, head).map_err(|cause| {
            hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
        })?;
        head.z = if ground + 3 * GROUND_LEVEL_HEIGHT_LEPTONS <= location.z {
            ground + BRIDGE_DECK_HEIGHT_LEPTONS
        } else {
            ground
        };
        let probe = super::super::track_head::offset_head(location, direction);
        let probe_structural = cells.flags(cells.lookup_world(probe.x, probe.y)) & 0x100 != 0;
        if let Some(hover) = self.substrate.hover_mut(id) {
            hover.set_head(Some(head));
        }
        //5153D8..5153EE: the crate question on the candidate cell.
        if !self.pickup_crate_at(id, cell, rules, registry, effects) {
            //5153F6..515478: a false answer (a placed free vehicle): an owner
            //in limbo rejoins the ordinary checks; a dead or falling one
            //returns; a live one drops its path head, head and speeds and
            //returns.
            let in_limbo = self.substrate.entities.in_limbo(id);
            if !in_limbo {
                if track_survives(&self.substrate.entities, id) {
                    hover_drop_track(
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
                    self.apply_call_follow_ups(rules, effects);
                }
                return Ok(7);
            }
        }
        //51547B..5154A2: a dead, limbo or falling Foot returns.
        if !track_survives(&self.substrate.entities, id) {
            return Ok(7);
        }
        //5154A8..515513: the candidate cell's bridge bit against OnBridge.
        if probe_structural != self.substrate.entities.on_bridge(id) {
            self.substrate.latch_foot_68b(id);
        }
        let code = hover_can_enter(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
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
            direction,
            rules,
        )?;
        match code {
            0 => {
                //515A1C: Per_Cell_Process(2), then the claim and the shift.
                out.bridge_state_changed |= self.per_cell_process(
                    id,
                    super::super::PerCellReason::Arrival,
                    rules,
                    registry,
                    effects,
                )?;
                out.per_cell_ran = true;
                if !track_survives(&self.substrate.entities, id) {
                    return Ok(7);
                }
                let in_playfield = self.substrate.entities.in_playfield(id);
                if in_playfield
                    && let Some(head) =
                        self::hover(&self.substrate.entities, id).and_then(HoverRuntime::head)
                {
                    Self::track_raw_mark_at(
                        &mut self.substrate,
                        &self.map.path_grid,
                        &self.map.resolved_terrain,
                        id,
                        head,
                        true,
                        rules.ares_form(),
                    );
                }
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    let queue = entity.navigation.path_replay_mut();
                    queue.consume(1);
                    queue.rebase(coord_cell(head));
                }
                Ok(0)
            }
            1 | 7 => {
                uncloak_contacts_at_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.sound_events,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    cell,
                    rules,
                )
                .map_err(|cause| {
                    hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
                })?;
                let mut code = code;
                if retry {
                    self.substrate.hover_halt(id);
                    Self::hover_release_head(
                        &mut self.substrate,
                        &self.map.path_grid,
                        &self.map.resolved_terrain,
                        id,
                        rules.ares_form(),
                    );
                    Self::hover_restart_path(&self.session, &mut self.substrate, id);
                    self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
                    code = self.hover_process_movement(id, false, rules, registry, out, effects)?;
                }
                if code != 0 {
                    if let Some(hover) = self.substrate.hover_mut(id) {
                        hover.clear_head();
                    }
                    self.substrate.hover_halt(id);
                }
                Ok(code)
            }
            2 => {
                if let Some(hover) = self.substrate.hover_mut(id) {
                    hover.clear_head();
                }
                self.substrate.hover_halt(id);
                let entity = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .expect("same Hover Foot");
                let runtime = entity.navigation.path_runtime_mut();
                runtime.latch_blockage(frame, rules.general.blockage_path_delay_ticks);
                if runtime.movement_timer().expired(frame as i32) {
                    entity.navigation.path_replay_mut().clear_live_head();
                }
                let runtime = &entity.navigation.path_runtime_mut();
                let urgency =
                    if runtime.path_blocked() && runtime.blocked_timer().expired(frame as i32) {
                        2
                    } else {
                        1
                    };
                self.hover_path_and_arrival(id, urgency, rules, registry, effects)?;
                Ok(2)
            }
            3 => {
                if let Some(hover) = self.substrate.hover_mut(id) {
                    hover.clear_head();
                }
                let _ = crate::sim::gate_runtime::request_gate_open_for_cell(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    (cell.0 as u16, cell.1 as u16),
                    id,
                    rules,
                );
                self.substrate.hover_halt(id);
                Ok(3)
            }
            4 | 5 => {
                if let Some(hover) = self.substrate.hover_mut(id) {
                    hover.clear_head();
                }
                if retry {
                    self.substrate.hover_halt(id);
                    Self::hover_restart_path(&self.session, &mut self.substrate, id);
                    self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
                    return self.hover_process_movement(id, false, rules, registry, out, effects);
                }
                override_movement_blocker_at(
                    &self.substrate.occupancy,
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
                    cell,
                    rules,
                    registry,
                );
                self.apply_call_follow_ups(rules, effects);
                Ok(code)
            }
            6 => {
                if retry {
                    if let Some(hover) = self.substrate.hover_mut(id) {
                        hover.clear_head();
                    }
                    self.substrate.hover_halt(id);
                    Self::hover_restart_path(&self.session, &mut self.substrate, id);
                    self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
                    return self.hover_process_movement(id, false, rules, registry, out, effects);
                }
                //51581D..5158F4: close enough and in the stop band ends it.
                let entity = self.substrate.entities.get(id).expect("same Hover Foot");
                let destination = null_coord(runtime(entity).and_then(HoverRuntime::destination));
                let close = distance_3d_leptons(
                    [location.x, location.y, location.z],
                    [destination.x, destination.y, destination.z],
                ) < rules.general.close_enough;
                if close
                    && track_stop_band(self.map.resolved_terrain.as_ref(), location, destination)
                {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        hover_stop_moving(entity);
                    }
                    self.assign_null_destination(id, rules);
                    self.apply_call_follow_ups(rules, effects);
                    return Ok(7);
                }
                //515902..5159E1: scatter the head cell; the head drops.
                scatter_blocked_track_cell(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    cell,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                if let Some(hover) = self.substrate.hover_mut(id) {
                    hover.clear_head();
                }
                self.substrate.hover_halt(id);
                Ok(6)
            }
            other => Err(hover_error(
                self.session.binary_frame(),
                self.session.tick(),
                id,
                format!("Can_Enter_Cell code {other}"),
            )),
        }
    }

    /// The retry preamble: +640 = (Frame, 0) and the path head dropped.
    fn hover_restart_path(session: &ScenarioSession, substrate: &mut ObjectSubstrate, id: u64) {
        let frame = session.binary_frame();
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity
                .navigation
                .path_runtime_mut()
                .start_movement(frame, 0);
            entity.navigation.path_replay_mut().clear_live_head();
        }
    }
}

impl crate::sim::world::ObjectSubstrate {
    fn hover_mut(&mut self, id: u64) -> Option<&mut HoverRuntime> {
        self.entities.get_mut(id).and_then(runtime_mut)
    }
    /// `Set_Speed` (Foot vt+0x544, SetSpeedFraction 0x004D3710).
    fn hover_set_speed(&mut self, id: u64, full: bool) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity
                .foot_speed
                .set_speed_fraction(if full { SIM_ONE } else { SIM_ZERO });
        }
    }
    /// The zeroed request/current pair and `Set_Speed(0)`.
    fn hover_halt(&mut self, id: u64) {
        if let Some(hover) = self.hover_mut(id) {
            hover.zero_speeds();
        }
        self.hover_set_speed(id, false);
    }
}

/// A step [`Simulation::hover_slide_refusal`] keeps out of a refused cell.
#[derive(Debug, Clone, Copy)]
struct SlideRefusal {
    /// The step's end with each axis that would leave the Foot's cell
    /// clamped to the cell's edge.
    kept: DriveCoord,
    /// Neither axis moved: the Foot is pinned against the refused cell.
    pinned: bool,
}

enum Arrival {
    /// Process returns before its tail.
    Return,
    /// Skip the step, run the tail.
    Tail,
    /// Take the step, then the tail.
    Step,
}

#[cfg(all(test, tests_sim_movement))]
#[path = "hover_wall_slide_tests.rs"]
mod wall_slide_tests;

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    /// Hover::Path_And_Arrival stops at 51657C and sends NULL at 5166D7 through
    /// Foot+480. Human Infantry in deploy Doing 27 refuses at 51AA7E.
    #[test]
    fn hover_arrival_obeys_the_infantry_destination_receiver() {
        let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[InfantryTypes]\n0=GUARD\n[GUARD]\nStrength=100\nSpeed=4\nSpeedType=Foot\nMovementZone=Infantry\nLocomotor={4A582742-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let house = sim.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                house, 0, None, true, 0, 10,
            ));
        let id = sim
            .spawn_object("GUARD", "Americans", 15, 15, 0, &rules)
            .unwrap();
        let destination = crate::sim::components::NavTargetRef::cell(15, 15);
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        let at = ground_pose::position_world_coord(&actor.position);
        let note = actor.note_names();
        actor.navigation.publish_nav_com(Some(destination), note);
        actor.mission_leaf.set_infantry_doing_verified(27).unwrap();
        runtime_mut(actor).unwrap().assign_destination(Some(at));
        sim.hover_path_and_arrival(id, 0, &rules, Some(&registry), &mut FrameEffects::default())
            .unwrap();
        let actor = sim.entities().get(id).unwrap();
        assert_eq!(actor.navigation.nav_com(), Some(destination));
        assert!(runtime(actor).unwrap().destination().is_none());
    }

    /// A Hover Foot that steps into a cell under a fixed high-bridge deck
    /// stores that deck as its level (`0x005148DF..0x00514973` sets the
    /// bridge byte from the new cell), not the dip's ground plus four.
    #[test]
    fn hover_cell_entry_over_a_dip_stores_the_decks_level() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};

        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0);
        // The anchor at level 5 puts the deck at 9; its lane (10, 9) is a dip.
        let mut terrain = test_grid(32, 32, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = if (x, y) == (10, 9) { 0 } else { 5 };
            cell
        });
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new((10, 8), 0, true),
            BridgeStampFamily::Nesw,
        );
        sim.install_resolved_terrain_for_new_map(terrain);
        let mut entity = GameEntity::test_default(1, "ROBO", "Americans", 10, 10);
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Hover,
            ),
        );
        sim.substrate.entities.insert(entity);

        // Facing 0 at a cell's speed steps north out of (10, 10), at the
        // deck's height.
        hover_step(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,
            &mut sim.map.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            1,
            9 * 104,
            256,
            None,
            &rules,
            None,
        );

        let (entity, status) = sim.substrate.entities.get_with_status(1).unwrap();
        assert_eq!((entity.position.rx(), entity.position.ry()), (10, 9));
        assert!(status.on_bridge());
        assert_eq!(entity.position.z(), 9);
    }

    /// Recorded flat-ground heights for a stock Hover Transport. Cut power at
    /// frame 32. Only the scenario ID should affect phase and time to ground.
    #[test]
    fn hover_transport_uses_scenario_id_through_power_loss() {
        use crate::sim::native_identity::NativeUniqueIdCursor;

        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let traces: [(u32, [i32; 60]); 4] = [
            (
                1,
                [
                    0, 4, 9, 14, 19, 24, 29, 35, 40, 44, 47, 50, 53, 56, 58, 60, 62, 63, 63, 62,
                    61, 60, 59, 58, 58, 58, 58, 58, 58, 58, 58, 58, 59, 57, 53, 49, 46, 43, 40, 37,
                    34, 31, 29, 26, 23, 21, 19, 17, 15, 12, 9, 6, 2, 0, 0, 0, 0, 0, 0, 0,
                ],
            ),
            (
                2,
                [
                    1, 5, 10, 15, 20, 25, 30, 35, 39, 43, 46, 49, 52, 54, 56, 58, 59, 60, 61, 62,
                    61, 60, 59, 58, 58, 58, 58, 58, 58, 58, 58, 58, 58, 55, 50, 46, 42, 38, 34, 31,
                    28, 25, 22, 20, 18, 16, 14, 12, 10, 8, 6, 4, 1, 0, 0, 0, 0, 0, 0, 0,
                ],
            ),
            (
                7,
                [
                    1, 5, 9, 13, 17, 20, 23, 25, 27, 29, 31, 33, 34, 35, 35, 35, 35, 35, 35, 35,
                    36, 38, 40, 42, 45, 48, 51, 54, 57, 60, 64, 67, 69, 68, 65, 62, 59, 55, 51, 47,
                    42, 37, 31, 25, 19, 13, 8, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
            ),
            (
                100_000,
                [
                    1, 5, 10, 15, 20, 25, 30, 35, 39, 42, 44, 46, 47, 48, 49, 50, 50, 50, 50, 50,
                    50, 50, 50, 50, 50, 50, 50, 50, 50, 51, 52, 54, 56, 54, 51, 48, 45, 42, 39, 36,
                    33, 30, 27, 24, 21, 19, 17, 15, 12, 9, 6, 2, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
            ),
        ];
        for (scenario_id, heights) in traces {
            for handle in [1, 8] {
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 71);
                sim.intern_rule_type_ids(&rules);
                sim.resolve_type_handles(&rules);
                sim.native_unique_ids =
                    Some(NativeUniqueIdCursor::test_at_current_value(scenario_id - 1));
                sim.set_next_stable_object_id_for_test(handle);
                let id = sim
                    .spawn_object("LCRF", "Americans", 14, 16, 0, &rules)
                    .unwrap();
                assert_eq!(id, handle);
                assert_eq!(
                    sim.entities().get(id).unwrap().native_unique_id(),
                    scenario_id as i32
                );
                let grid = sim.path_grid_snapshot().unwrap();
                for (frame, expected) in heights.into_iter().enumerate() {
                    assert_eq!(sim.session.binary_frame(), frame as u32);
                    if frame == 32 {
                        sim.substrate
                            .entities
                            .get_mut(id)
                            .unwrap()
                            .locomotor
                            .as_mut()
                            .unwrap()
                            .power_off();
                    }
                    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
                    let unit = sim.entities().get(id).unwrap();
                    let height = ground_pose::position_world_coord(&unit.position).z;
                    assert_eq!(
                        height, expected,
                        "scenario {scenario_id}, handle {handle}, frame {frame}"
                    );
                }
            }
        }
    }

    #[test]
    fn production_hover_spin_exit_water_gate_matches_native() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/drop_as_bomb.json",
        ))
        .unwrap();
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap();
        let mut count = 0;
        for row in rows
            .iter()
            .filter(|row| row["input"]["kind"] == "hover_water")
        {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0);
            let cell = sim
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(10, 10)
                .unwrap();
            cell.land_type = input["land"].as_u64().unwrap_or(2) as u8;
            let mut entity = GameEntity::test_default(1, "ROBO", "Americans", 10, 10);
            entity
                .position
                .set_exact_z_leptons_for_test(Some(input["z"].as_i64().unwrap() as i32));
            let mut loco = crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Hover,
            );
            loco.set_powered_for_test(input["powered"].as_u64().unwrap_or(0) != 0);
            let hover = loco.hover_runtime_mut().unwrap();
            hover.set_shove_for_test(
                input["spinning"].as_u64().unwrap_or(0) != 0,
                input["steps"].as_i64().unwrap_or(2) as i32,
            );
            entity.locomotor = Some(loco);
            sim.substrate.entities.insert(entity);
            hover_spin_tail(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                &mut sim.power_states,
                &sim.trigger_runtime,
                1,
                &rules,
                &mut FrameEffects::default(),
            );
            let entity = sim.substrate.entities.get(1).unwrap();
            assert_eq!(
                entity.was_dropped_as_bomb(),
                row["bomb"].as_bool().unwrap(),
                "{name}"
            );
            assert_eq!(
                entity.is_falling_down(),
                row["falling"].as_bool().unwrap(),
                "{name}"
            );
            count += 1;
        }
        assert_eq!(count, 8);
    }
}
