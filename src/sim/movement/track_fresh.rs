//! Drive/Ship `Process_Movement` (Drive `0x004B2630`, Ship `0x006A1C80`):
//! the prologue gates, the NavCom path trim and the fresh arm from the path
//! head (`0x4B3298`) through the finalize tail (`0x4B460C`), with the
//! recursive calls its retry and refusal arms make. The two bodies are
//! instruction twins in these arms; each Drive address below has a Ship twin.
//! The no-queue path request and its two continuations stay in `track_path`;
//! a found route re-enters the fresh arm in the same call (`0x4B3282`).
//!
//! Callers: the outer Process (`0x4B0A79`) and the track-end continuation
//! (`0x4B0647`) call Process_Movement(&out, 1, 0) and ignore its AL; only the
//! out byte (Foot gone, or an idle Move's Enter_Idle_Mode answer) ends the
//! Process. So this port returns the out byte and reproduces effects only.
//!
//! The first candidate is asked through Mark0 / Unit+1AC / Mark1
//! (`0x4B34AE..0x4B34D1`); the second candidate of a turning track is asked
//! without the Mark bracket (`0x4B4120`). Both use the native Unit
//! `Can_Enter_Cell` port ([`Simulation::foot_can_enter`]); the dispatch on
//! the coerced code is [`super::track_fresh_dispatch`]
//! (`tools/spatial_oracle/track_fresh_admission`), the code-2 timers are
//! `tools/spatial_oracle/track_blocked_timers`.
//!
//! Residuals:
//! - `vt+0x37C` (`GameEntity::is_under_emp`: EMP, or a Unit's running
//!   `DeathFrames=` counter) is not asked, so the prologue gate reads false.
//!   Trigger: an EMP'd or dying Unit. Effect: it could start a track native
//!   refuses. Frequency: Ares EMP; a death counter only on a modded
//!   `Crashable=` `DeathFrames=` Unit, whose Health of 0 stops the missions
//!   that would move it. Risk: modded EMP.
//! - Crates (`CellClass::PickupCrate 0x481A00`): the call at `0x4B405D` runs
//!   through [`Simulation::pickup_crate_at`]; the finalize tail's
//!   (`0x4B46E6`) is left for the world
//!   ([`crate::sim::movement::track_host::leave_crate_pickup`], sim-scale
//!   deviation). Without the OverlayType table either answers as a cell
//!   without a crate (the native early exit `0x481A39`). Production always
//!   binds it.
//! - Terrain blockers retain the actual Object target through the shared
//!   code-4/5 Override arm (4B3B8D..4B3BE9). The ordinary route must first
//!   admit that cell; a blocked zone can reject a destination before this arm.
//! - Ship's distinct +64 constructor/fresh writers and reader6A103A remain
//!   unported. Drive's +64 wall/CrusherAll pre-entry paths live in `track_host`.
//! - A candidate at a negative cell coordinate publishes no target speed
//!   (`publish_fresh_speed`); native reads the shared dummy Cell's land row.
//!   Trigger: a Foot on map row or column 0 heading off the map. Frequency:
//!   none in play (the playfield keeps movers inside). Risk: none.
//!
//! A tube word at the path head returns here (`0x4B3298`, and `0x4B2F45`
//! after a found route); the Process_Track after it enters the tube
//! ([`crate::sim::movement::tube_movement::track_tube_head`]).

use super::foot_path::{FindPathResult, FootPathOutcome, coord_cell};
use super::ground_pose;
use super::infantry_entry::InfantryEntryArgs;
use super::movement_tick::FootPathRequest;
use super::path_batch::WaitingRequest;
use super::track_fresh_dispatch::{
    FreshDispatch, FreshStage, coerce_entry_code, dispatch_entry, normalize_second_direction,
};
use super::track_path::{clear_track_head, track_destination, track_destination_or_null};
use super::track_process::TrackFamily;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::mission_data::MissionType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel::native_xyz_distance;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_override_movement_blocker;
use crate::sim::movement::cell_contact::uncloak_contacts_at_cell;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_query_lift;
use crate::sim::movement::foot_mark::foot_mark_query_restore;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::path_batch::answered_recursion;
use crate::sim::movement::path_batch::batched_code2_urgency;
use crate::sim::movement::scatter::scatter_cell_objects;
use crate::sim::movement::track_host::leave_crate_pickup;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::track_path::track_owner_alive;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_overlay;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::util::direction::TUBE_STEP_DIRECTION;
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEVELS, GROUND_LEVEL_HEIGHT_LEPTONS};

/// Arguments 2 and 3 of `Process_Movement(&out, arg2, arg3)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProcessMovementArgs {
    /// Arg2: a refused first candidate may drop the head and recurse once.
    pub allow_retry: bool,
    /// Arg3: select the straight track even when the path turns.
    pub force_single: bool,
}

impl ProcessMovementArgs {
    /// The outer Process and its track-end continuation (0x4B0A79, 0x4B0647).
    pub(crate) const OUTER: Self = Self {
        allow_retry: true,
        force_single: false,
    };
    /// Every retry recursion passes (0, 0) (0x4B397F, 0x4B4480, 0x4B4552).
    const RETRY: Self = Self {
        allow_retry: false,
        force_single: false,
    };

    /// The request a batched no-queue arm with these arguments makes: the
    /// outer call's (1, 0), a retry recursion's (0, 0), or the second stage's
    /// code-4/5 re-entry's (argument 2, 1), all of which wait in the next
    /// frame's batch unless heading for the Foot's own cell; see `path_batch`.
    fn waiting_request(self) -> WaitingRequest {
        match self {
            Self {
                allow_retry,
                force_single: true,
            } => WaitingRequest::StraightReentry { allow_retry },
            Self {
                allow_retry: false, ..
            } => WaitingRequest::RetryRecursion,
            Self {
                allow_retry: true, ..
            } => WaitingRequest::NoQueue,
        }
    }

    /// The arguments of the recursion `request` waited for.
    fn of_recursion(request: WaitingRequest) -> Option<Self> {
        match request {
            WaitingRequest::RetryRecursion => Some(Self::RETRY),
            WaitingRequest::StraightReentry { allow_retry } => Some(Self {
                allow_retry,
                force_single: true,
            }),
            WaitingRequest::NoQueue | WaitingRequest::Code2Ladder { .. } => None,
        }
    }
}

/// Mark0/Mark1 and the per-call services the arm reaches.
struct FreshCall<'a> {
    id: u64,
    family: TrackFamily,
    args: ProcessMovementArgs,
    rules: &'a RuleSet,
    frame_effects: FrameEffects<'a>,
}

#[inline]
fn path_word(entity: &GameEntity, index: usize) -> Option<u8> {
    let queue = entity.navigation.path_replay();
    if index == 0 {
        queue.first_direction()
    } else {
        queue.remaining_directions().get(index).copied()
    }
}

/// A short wait behind a friendly vehicle already leaving along this
/// line costs less than braking, turning and driving out of the lane.
/// Never change entry permission or the deadline for an urgent retry.
pub(super) fn clearing_lane(
    grid: Option<&PathGrid>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    driver: &GameEntity,
    cell: (i16, i16),
    direction: u8,
    frame: u32,
) -> bool {
    if direction >= 8
        || driver.unit_follower().is_some()
        || !super::path_batch::corridor_move(entities, driver)
    {
        return false;
    }
    let deck = entities.on_bridge(driver.stable_id());
    if (deck && direction % 2 != 0) || (!deck && path_word(driver, 1) != Some(direction)) {
        return false;
    }
    let Some(peers) = occupancy.get(cell.0 as u16, cell.1 as u16) else {
        return false;
    };
    let layer = if deck {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    peers.iter_layer(layer).any(|p| {
        if p.entity_id == driver.stable_id() || p.is_building {
            return false;
        }
        let Some((other, other_core)) = entities.get_with_core(p.entity_id) else {
            return false;
        };
        if driver.owner() != other.owner()
            || other.category() != EntityCategory::Unit
            || other_core.status().on_bridge() != deck
        {
            return false;
        }
        let headed = crate::util::direction_tables::dir_from_facing16(
            other_core.body_facing().current(frame),
        ) == direction;
        let continuing = path_word(other, 0) == Some(direction);
        let rolling = other
            .locomotor
            .as_ref()
            .and_then(|l| l.track_progress(TrackFamily::Drive))
            .is_some_and(|p| p.turn_index() >= 0);
        if deck {
            return continuing || (rolling && headed);
        }
        // On the ground keep the queue only while the driver ahead
        // is heading the same way, the orders are still parallel and
        // the next stretch has space on both sides.
        let route = |e: &GameEntity| {
            let NavTargetRef::Cell { rx, ry } = e.navigation.nav_com()? else {
                return None;
            };
            Some(((e.position.rx(), e.position.ry()), (rx, ry)))
        };
        headed
            && (continuing || rolling)
            && route(driver)
                .zip(route(other))
                .is_some_and(|(mine, theirs)| {
                    grid.is_some_and(|g| {
                        g.can_follow_on_ground(
                            mine,
                            theirs,
                            crate::sim::components::FIND_PATH_WINDOW_WORDS as u16,
                        )
                    })
                })
    })
}

impl Simulation {
    /// `Process_Movement(&out, args)` for a Drive/Ship Unit. Returns the out
    /// byte: true when the Foot is gone (0x4B3A21, 0x4B3F4E and the no-queue
    /// continuation 0x4B28BE) or an idle Move's Enter_Idle_Mode answered true
    /// (0x4B26C5).
    pub(crate) fn run_track_process_movement(
        &mut self,
        id: u64,
        family: TrackFamily,
        args: ProcessMovementArgs,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let mut call = FreshCall {
            id,
            family,
            args,
            rules,
            frame_effects: frame_effects.reborrow(),
        };
        self.track_process_movement(&mut call)
    }

    fn track_process_movement(&mut self, call: &mut FreshCall<'_>) -> Result<bool, String> {
        let id = call.id;
        let (actor, hot) = self
            .substrate
            .entities
            .get_with_hot(id)
            .ok_or("retired Drive/Ship Process_Movement owner")?;
        let status = hot.status();
        let head = path_word(actor, 0);
        let (moving, _) = super::track_head::motion_state(actor, call.family);
        //4B264D..4B26CD: not moving and no path word: clear the head; an
        //idle Move enters idle mode and its AL becomes the out byte.
        if !moving && head.is_none() {
            let mission = hot.mission().effective().known();
            let actor = self
                .substrate
                .entities
                .get_mut(id)
                .expect("same Process_Movement owner");
            clear_track_head(actor);
            if mission == Some(MissionType::Move) {
                return Ok(crate::sim::world::enter_idle_mode(
                    self,
                    id,
                    call.rules,
                    Some(call.rules.overlay_registry()),
                    &mut call.frame_effects,
                ));
            }
            return Ok(false);
        }
        //4B26D0..4B26F3: a null destination returns.
        if track_destination(actor).is_none() {
            return Ok(false);
        }
        //4B26F9..4B2719: the warp bytes (+270/+271 via vt+1D4/+1D8).
        if super::locomotor_owner::owner_is_warping(actor, status) {
            return Ok(false);
        }
        //4B271F..4B273E: launched missiles out (+2D0, 0x6B7D80).
        if self
            .substrate
            .spawn_managers
            .get(actor.stable_id())
            .is_some_and(|manager| {
                manager.count_launched_missiles(
                    &self.substrate.entities,
                    call.rules,
                    &self.interner,
                ) > 0
            })
        {
            return Ok(false);
        }
        //4B2741..4B2761: vt+37C (Unit 0x746C90: the EMP lock +504 or the
        //death-frame counter +6D8, not asked; see the residual) and
        //vt+380, FootClass::IsParalyzed 0x4DE770 (the Foot+6A0 timer a
        //parasite arms), return with the out byte clear. Ship's vt+380 gate
        //is6A1DA9. The consumed track_fresh_response controls cover both
        //families with active and expired timers through this shared owner.
        if actor.parasite().is_paralyzed(self.session.binary_frame()) {
            return Ok(false);
        }
        let head = if head.is_some() {
            if let Some(destination) = track_destination(actor) {
                self.substrate.trim_path_for_object_navcom(id, destination);
            }
            self.substrate
                .entities
                .get(id)
                .and_then(|actor| path_word(actor, 0))
        } else {
            None
        };
        if let Some(direction) = head {
            return self.track_fresh_arm(call, direction);
        }
        let Some((destination, args)) = track_no_queue_arm(
            &mut self.path_batch,
            &self.substrate.entities,
            &self.map,
            self.session.binary_frame() as i32,
            id,
            call.args,
        )?
        else {
            return Ok(false);
        };
        let call = &mut call.with_args(args);
        let request = track_path_request(
            self.playfield_bounds(),
            &self.substrate.entities,
            call,
            destination,
            0,
        )?;
        match self.run_track_path_request(
            &request,
            call.rules,
            Some(call.rules.overlay_registry()),
            &mut call.frame_effects,
        )? {
            FootPathOutcome::Deleted => Ok(true),
            FootPathOutcome::Returned => Ok(false),
            FootPathOutcome::Resume => {
                let head = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|actor| path_word(actor, 0));
                match head {
                    Some(direction) => self.track_fresh_arm(call, direction),
                    None => Ok(false),
                }
            }
        }
    }
}

/// A driver with no directions can wait, register a search, or resume
/// with the arguments saved when its request was deferred.
fn track_no_queue_arm(
    batch: &mut Option<super::path_batch::PathBatch>,
    entities: &EntityStore,
    map: &WorldMap,
    frame: i32,
    id: u64,
    args: ProcessMovementArgs,
) -> Result<Option<(DriveCoord, ProcessMovementArgs)>, String> {
    let actor = entities
        .get(id)
        .ok_or("retired Drive/Ship no-queue owner")?;
    //4B281C..4B2845: the Foot+640 exact-zero wait.
    if !actor
        .navigation
        .path_runtime()
        .movement_timer()
        .expired(frame)
    {
        return Ok(None);
    }
    let destination = track_destination(actor).ok_or("no-queue arm without destination")?;
    // A batched request (outer no-queue, retry recursion, or second-stage
    // code-4/5 re-entry) waits for the next frame's batch as if the timer
    // still ran (`path_batch`, a sim-scale deviation), unless it heads for
    // the Foot's own cell. A recursion registers as that recursion, and
    // the request that takes its answer resumes with the recursion's
    // arguments.
    let resumed =
        answered_recursion(batch.as_ref(), id).and_then(ProcessMovementArgs::of_recursion);
    if super::path_batch::defer_path_search_in(
        batch,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        entities,
        id,
        args.waiting_request(),
    ) {
        return Ok(None);
    }
    Ok(Some((destination, resumed.unwrap_or(args))))
}

fn track_path_request(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    call: &mut FreshCall<'_>,
    destination: DriveCoord,
    urgency: u8,
) -> Result<FootPathRequest, String> {
    FootPathRequest::track(entities, call.id, destination, urgency, playfield_bounds)
        .ok_or_else(|| "retired Drive/Ship Find_Path requester".into())
}

impl Simulation {
    /// The fresh arm, from 0x4B3298 with the live path head `direction`.
    fn track_fresh_arm(&mut self, call: &mut FreshCall<'_>, direction: u8) -> Result<bool, String> {
        let id = call.id;
        let rules = call.rules;
        //4B3298: a tube word returns; Process_Track's tube arm enters the tube.
        if direction == TUBE_STEP_DIRECTION {
            return Ok(false);
        }
        let frame = self.session.binary_frame();
        let terrain = self
            .map
            .resolved_terrain
            .as_ref()
            .ok_or("Drive/Ship fresh arm requires map cells")?;
        let (slot, actor) = self
            .substrate
            .entities
            .get_in_hot_slot(id)
            .ok_or("retired Drive/Ship fresh owner")?;
        let status = self.substrate.entities.status_at(slot);
        //4B32A1..4B32D5: the candidate is Foot XY plus the direction delta,
        //Z unchanged.
        let location = ground_pose::position_world_coord(&actor.position);
        let candidate = super::track_head::offset_head(location, direction);
        let cell = coord_cell(candidate);
        //4B32F0..4B3332: the current Cell's level, +4 on a bridge.
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let height = ground_pose::query_object_cell_height(&cells, location, status.on_bridge());
        //4B3376..4B3391: the candidate Cell's bridge bit against OnBridge.
        let bridge_mismatch = (cells.flags(cells.lookup(cell)) & 0x100 != 0) != status.on_bridge();
        let door_closed = actor.door_phase() == crate::sim::door::DoorPhase::ClosedStable;
        let body_facing_current = self
            .substrate
            .entities
            .body_facing_current_at(slot, frame);
        let loc_cell = coord_cell(location);
        let skip_query_mark = loc_cell != cell
            && !rules.ares_form()
            && status.cell_marked()
            && !status.in_limbo()
            && !status.on_bridge()
            && actor.seldom.tether.partner().is_none()
            && actor.category() == EntityCategory::Unit
            && crate::sim::occupancy::cell_list_layer_for_entity(actor, status, Some(terrain))
                == Some(MovementLayer::Ground)
            && loc_cell.0 >= 0
            && loc_cell.1 >= 0
            && terrain
                .native_fixed_cell_index(loc_cell.0, loc_cell.1)
                .is_some()
            && self
                .substrate
                .occupancy
                .get(loc_cell.0 as u16, loc_cell.1 as u16)
                .is_some_and(|list| {
                    list.iter_layer(MovementLayer::Ground)
                        .all(|occupant| occupant.entity_id == id)
                })
            && (!self.substrate.entities.foot_occupation_enabled_at(slot)
                || super::foot_mark::raw_occupation_plane(
                    location,
                    false,
                    Some(terrain),
                    self.map.path_grid.as_deref(),
                )
                .1 == MovementLayer::Ground)
            && crate::sim::world::lifecycle::player_discovery_is_noop(
                &self.substrate.entities,
                &self.session,
                &self.fog,
                &self.houses,
                Some(terrain),
                id,
                (loc_cell.0 as u16, loc_cell.1 as u16),
            );
        if bridge_mismatch {
            self.substrate.latch_foot_68b(id);
        }
        //4B3398..4B33A5: Unit744180 admits only the shared Techno door's
        //closed-stable predicate. Unit Move closes that same door.
        if !door_closed {
            return Ok(false);
        }
        //4B33B3..4B33FA: an allied gate that is not open yet holds the Foot.
        let mut gate_checked = false;
        if cell.0 >= 0
            && cell.1 >= 0
            && self
                .substrate
                .occupancy
                .first_building_on_layer(cell.0 as u16, cell.1 as u16, MovementLayer::Ground)
                .is_some()
        {
            gate_checked = true;
            if !crate::sim::gate_runtime::request_gate_open_for_cell(
                &mut self.substrate,
                &self.interner,
                &self.house_alliances,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                (cell.0 as u16, cell.1 as u16),
                id,
                rules,
            ) {
                return Ok(false);
            }
        }
        //4B3408..4B3458: the exact body facing gate; a mismatch turns
        //(Do_Turn 0x4B0EF0 -> Facing Set 0x4C9220) and returns.
        if !fresh_heading_ready(body_facing_current, direction) {
            Self::track_do_turn(
                &self.session,
                &mut self.substrate,
                id,
                u16::from(direction) << 13,
            );
            return Ok(false);
        }
        if self.path_batch.as_ref().is_some_and(|batch| {
            batch.in_file(id)
                && self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|actor| batch.file_waiting(&self.substrate.entities, actor, frame))
        }) {
            return Ok(false);
        }
        //4B345B..4B34D1: Mark0, Unit+1AC(cell, dir, height, 0, 1), Mark1.
        // The pair scopes the entry question to the candidate Cell. When that
        // Cell is not the one the mark holds, nothing reads the unmarked
        // state, so the pair's two Recalcs only round-trip
        // (`foot_mark_query_lift`, `foot_mark_query_restore`), and when the
        // owner is alone on a real ground cell with no discovery or raw-plane
        // difference, lifting and restoring is a pure no-op.
        let code = if loc_cell == cell {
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
                Some(call.rules.overlay_registry()),
            );
            let code = track_can_enter(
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
                rules,
                cell,
                direction,
                height,
            )?;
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
                Some(call.rules.overlay_registry()),
            );
            code
        } else if skip_query_mark && !gate_checked {
            track_can_enter(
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
                rules,
                cell,
                direction,
                height,
            )?
        } else {
            let registry = Some(call.rules.overlay_registry());
            let marked = foot_mark_query_lift(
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
            let code = track_can_enter(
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
                rules,
                cell,
                direction,
                height,
            );
            foot_mark_query_restore(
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
                marked,
            );
            code?
        };
        let object = track_object(&self.substrate.entities, &self.interner, id, rules)?;
        let overlay = track_overlay(
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            cell,
        );
        //4B34D7..4B351D: the train and crusher coercions.
        let code = coerce_entry_code(
            code,
            object.is_train,
            object.crusher,
            overlay.map_or(-1, i32::from),
        )
        .ok_or("Unit+1AC answered outside 0..7")?;
        //4B3525..4B357A: a crushable overlay (or a wall for CrusherAll) under
        //an admitted candidate forces the straight track later.
        let crush_overlay = code == 0
            && overlay.is_some_and(|overlay| {
                overlay_flags(Some(call.rules.overlay_registry()), overlay).is_some_and(
                    |(crushable, wall)| {
                        crushable || (wall && object.movement_zone == MovementZone::CrusherAll)
                    },
                )
            });
        let dispatch = dispatch_entry(FreshStage::First, code, call.args.allow_retry, true)
            .ok_or("fresh dispatch outside 0..7")?;
        match dispatch {
            FreshDispatch::Accept => {
                self.track_fresh_accept(call, direction, candidate, cell, height, crush_overlay)
            }
            FreshDispatch::UncloakContacts { retry } => {
                //4B394D..4B3984: ground contact callbacks, then recursion.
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
                )?;
                if retry.is_some() {
                    self.substrate.clear_path_head(id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }
                //4B398E..4B39CC then 4B31FC: clear the head, stop or take
                //the next waypoint.
                self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects);
                Ok(false)
            }
            FreshDispatch::BlockedDelay => {
                let following = rules.general.astar_corridor
                    && !object.is_train
                    && call.family == TrackFamily::Drive
                    && self.substrate.entities.get(id).is_some_and(|driver| {
                        clearing_lane(
                            self.map.path_grid.as_deref(),
                            &self.substrate.occupancy,
                            &self.substrate.entities,
                            driver,
                            cell,
                            direction,
                            frame,
                        )
                    });
                self.track_blocked_delay(call, following)
            }
            FreshDispatch::Gate { .. } => {
                //4B35EC..4B3602: the gate question, answer discarded.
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
                self.substrate.track_first_rejected_tail(id);
                Ok(false)
            }
            FreshDispatch::WallOrObject { retry } => {
                self.substrate.clear_track_head_of(id);
                if retry.is_some() {
                    //4B3AD3..4B3AFE then 4B4541: drop the head, expire the
                    //movement timer and recurse.
                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }
                //4B3B03..4B3BE9: attack the non-allied blocking object, or
                //the wall cell when the cell holds none.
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
                    call.id,
                    cell,
                    call.rules,
                    Some(call.rules.overlay_registry()),
                );
                self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
                //4B3C67..4B3C81: code != 7 retires the selector.
                if let Some(actor) = self.substrate.entities.get_mut(id) {
                    actor.navigation.path_runtime_mut().clear_scold_latch();
                }
                self.substrate.track_retire_selector(id);
                Ok(false)
            }
            FreshDispatch::ScatterOrStop { retry, .. } => {
                if retry.is_some() {
                    //4B3721..4B373D then 4B4541.
                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }
                //4B3742..4B38A1: close enough to the destination, level and
                //off a Tunnel: stop or take the next waypoint.
                if track_close_enough_stop(
                    &self.substrate.entities,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    rules,
                )? {
                    if self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects) {
                        //4B38A7: an entered idle mode returns at once.
                        return Ok(false);
                    }
                } else {
                    //4B38B3..4B393A: Scatter_Objects(Null, 1, 1, deck).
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
                    self.apply_call_follow_ups(rules, &mut call.frame_effects);
                }
                self.substrate.track_first_rejected_tail(id);
                Ok(false)
            }
            FreshDispatch::FirstOtherBlocked { retry } => {
                //4B3607 then4B3AA1..4B3ACE / 6A30F3..6A311D. The sound
                //guard is NOT cleared before the possible code7 recursion.
                self.substrate.clear_track_head_of(id);
                Self::play_foot_path_scold(&self.substrate, &mut self.sound_events, id, rules);
                if retry.is_some() {
                    //4B3BF6..4B3C21 then 4B4541.
                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }
                //4B3C26..4B3C62 then 4B31FC.
                self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects);
                Ok(false)
            }
            FreshDispatch::OwnerNotAlive
            | FreshDispatch::Retry(_)
            | FreshDispatch::ClearSecondThenRetry(_)
            | FreshDispatch::SecondRetryOrStop { .. } => {
                Err("second-stage dispatch at the first candidate".into())
            }
        }
    }

    /// 0x4B3607..0x4B3A94: the first candidate's code-2 ladder.
    fn track_blocked_delay(
        &mut self,
        call: &mut FreshCall<'_>,
        following: bool,
    ) -> Result<bool, String> {
        let id = call.id;
        let rules = call.rules;
        let frame = self.session.binary_frame();
        self.substrate.clear_track_head_of(id);
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Drive/Ship code-2 owner")?;
        let runtime = actor.navigation.path_runtime_mut();
        //4B3656..4B368D: the latch arms the blockage timer once.
        runtime.latch_blockage(frame, rules.general.blockage_path_delay_ticks);
        //4B3690..4B36B6: while the movement timer runs, the rejected tail.
        if !runtime.movement_timer().expired(frame as i32) {
            self.substrate.track_first_rejected_tail(id);
            return Ok(false);
        }
        //4B36BC..4B36EF / 4B39D1..4B3A0E: urgency 2 once the latched
        //blockage timer expired, else 1; Find_Path(cell(destination), 0, u).
        let urgency = runtime.code2_urgency(frame);
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship code-2 owner")?;
        // Keep the queued directions while the file is moving. A sustained
        // blockage still escalates to the normal urgent re-path.
        if urgency == 1
            && (following
                || self
                    .path_batch
                    .as_ref()
                    .is_some_and(|batch| batch.follows_file(&self.substrate.entities, actor)))
        {
            self.substrate.track_first_rejected_tail(id);
            return Ok(false);
        }
        let destination = super::path_batch::code2_ladder_destination(actor)
            .ok_or("Drive/Ship code-2 ladder without a track locomotor")?;
        // A batched re-path waits for the next frame's batch as if the timer
        // still ran (`path_batch`, a sim-scale deviation), unless it heads for
        // the Foot's own cell.
        if Self::defer_path_search(
            &mut self.path_batch,
            &self.map.resolved_terrain,
            &self.map.overlay_grid,
            &self.substrate.entities,
            id,
            super::path_batch::WaitingRequest::Code2Ladder { urgency },
        ) {
            self.substrate.track_first_rejected_tail(id);
            return Ok(false);
        }
        // An answered re-path searches at the urgency it registered at.
        let urgency = batched_code2_urgency(self.path_batch.as_ref(), id, urgency);
        let request = track_path_request(
            self.playfield_bounds(),
            &self.substrate.entities,
            call,
            destination,
            urgency,
        )?;
        let found = self.foot_find_path(
            &request,
            rules,
            Some(call.rules.overlay_registry()),
            &mut call.frame_effects,
        )?;
        //4B3A13..4B3A2A: a vanished Foot sets the out byte.
        if self.substrate.entities.get(id).is_none() {
            return Ok(true);
        }
        //4B3A2D..4B3A3C: found, or the destination is still reachable (+2CC
        //on the live +34, which a core failure's Stop has nulled).
        if found != FindPathResult::Failed
            || foot_path_zone_precheck(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &*self.team_script_vm,
                self.map.zone_grid.as_ref(),
                self.map.resolved_terrain.as_ref(),
                id,
                live_track_destination(&self.substrate.entities, id),
                rules,
            )?
        {
            //4B3A59..4B3A8C: +640 = (Frame, PathDelay).
            if let Some(actor) = self.substrate.entities.get_mut(id) {
                actor
                    .navigation
                    .path_runtime_mut()
                    .start_movement(frame, rules.general.path_delay_ticks());
            }
            return Ok(false);
        }
        //4B3A3E..4B3A56: SetDestination(NULL, 1).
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
        self.apply_call_follow_ups(rules, &mut call.frame_effects);
        Ok(false)
    }

    /// The accepted first candidate, 0x4B357F..0x4B45F6.
    fn track_fresh_accept(
        &mut self,
        call: &mut FreshCall<'_>,
        direction: u8,
        candidate: DriveCoord,
        cell: (i16, i16),
        height: i32,
        crush_overlay: bool,
    ) -> Result<bool, String> {
        let id = call.id;
        let rules = call.rules;
        //4B357F..4B35D6 / 4B3C84: within two levels the candidate's own level
        //and land speed row; otherwise the current height and Road (1).
        // An admitted fixed deck uses the Road row and retains its level for
        // the second entry query, even when the ground is close to the deck.
        let (level, fixed_deck) = track_cell_levels(self.map.resolved_terrain.as_ref(), cell)?;
        let road = fixed_deck == Some(height) || (height - level).abs() >= 2;
        let height2 = if road { height } else { level };
        //4B3C8D..4B3E21: publish the target speed fraction.
        publish_fresh_speed(
            *self.terrain_speed_config(),
            &mut self.substrate.entities,
            &self.interner,
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            id,
            cell,
            road,
            rules,
        );
        //4B3E27..4B3E65: Unit+534(cell, 1), the crusher's pre-entry scatter.
        let scattered = track_crusher_pre_scatter(
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            call,
            cell,
        );
        if !self.substrate.call_follow_ups.is_empty() {
            self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
        }
        scattered?;
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship accept owner")?;
        let mut second = path_word(actor, 1).map_or(-1, i32::from);
        //4B3E6B..4B3F74: the last path word with the destination more than
        //two cells out asks Find_Path for the next words. The +34 read
        //(4B3E89, Ship 6A34D8) has no null test: a destination stopped
        //earlier in this call (the Teleporter arm a Find_Path redirect
        //reaches, 0x0074258C, #1672) is the null coordinate, so Find_Path
        //asks for cell (0,0) and its precheck refuses.
        if second == -1 {
            let destination = live_track_destination(&self.substrate.entities, id);
            let location = ground_pose::position_world_coord(&actor.position);
            let distance = native_xyz_distance(
                location.x.wrapping_sub(destination.x),
                location.y.wrapping_sub(destination.y),
                location.z.wrapping_sub(destination.z),
            );
            if distance > 0x200 {
                // Drive 0x4B3EF8..0x4B3F37 / Ship 0x6A3547..0x6A3586: IsTrain
                // supplies Find_Path's one-word prefix on this call only.
                let mut request = track_path_request(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    call,
                    destination,
                    0,
                )?;
                request.retain_head =
                    track_object(&self.substrate.entities, &self.interner, id, rules)?.is_train;
                let found = self.foot_find_path(
                    &request,
                    rules,
                    Some(call.rules.overlay_registry()),
                    &mut call.frame_effects,
                )?;
                if found == FindPathResult::Failed {
                    //4B3F40..4B3F55: a vanished Foot sets the out byte.
                    if self.substrate.entities.get(id).is_none() {
                        return Ok(true);
                    }
                    //4B3F58..4B3F6E: an unreachable live destination clears.
                    if !foot_path_zone_precheck(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &*self.team_script_vm,
                        self.map.zone_grid.as_ref(),
                        self.map.resolved_terrain.as_ref(),
                        id,
                        live_track_destination(&self.substrate.entities, id),
                        rules,
                    )? {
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
                        self.apply_call_follow_ups(rules, &mut call.frame_effects);
                    }
                }
                second = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|actor| path_word(actor, 1))
                    .map_or(-1, i32::from);
            } else {
                second = i32::from(direction);
            }
        }
        //4B3F7D..4B3F93: tube, missing or forced-single words go straight.
        let mut second =
            normalize_second_direction(i32::from(direction), second, call.args.force_single);
        //4B3F93..4B4012: a crushable overlay (or a CrusherAll wall or Unit
        //under an overlay) in the next cell, or under this one, goes straight.
        let object = track_object(&self.substrate.entities, &self.interner, id, rules)?;
        let next_cell = {
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[(second & 7) as usize];
            (cell.0 + dx as i16, cell.1 + dy as i16)
        };
        let straight = crush_overlay || {
            match track_overlay(
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                next_cell,
            ) {
                Some(overlay) => {
                    let (crushable, wall) =
                        overlay_flags(Some(call.rules.overlay_registry()), overlay)
                            .unwrap_or((false, false));
                    //4B3FE1..4B4000: the Unit arm is Drive-only; Ship
                    //6A35E7..6A362C tests the crushable and wall bytes alone.
                    crushable
                        || (object.movement_zone == MovementZone::CrusherAll
                            && (wall
                                || (call.family == TrackFamily::Drive
                                    && next_cell.0 >= 0
                                    && next_cell.1 >= 0
                                    && self
                                        .substrate
                                        .occupancy
                                        .first_category_on_layer(
                                            next_cell.0 as u16,
                                            next_cell.1 as u16,
                                            MovementLayer::Ground,
                                            EntityCategory::Unit,
                                            &self.substrate.entities,
                                        )
                                        .is_some())))
                }
                None => false,
            }
        };
        if straight {
            second = i32::from(direction);
        }
        //4B4016..4B4034: the turn table, with the from*9 fallback; +58 and
        //+60 = 0 are written now, before the crate question and the second
        //query, so a second-stage stop or retry keeps the new selector.
        let turn_index = super::drive_track::fresh_turn_index(direction, second as u8);
        if let Some(loco) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|actor| actor.locomotor.as_mut())
        {
            if call.family == TrackFamily::Drive {
                //4B400C/4B4012: retain the actual crush-straight byte,
                //including false. A straight-looking selector is not this
                //decision; forced-single normalization alone does not set it.
                loco.ensure_installed_track_state();
                loco.store_drive_straight(straight);
            }
            super::track_head::select_fresh_progress(loco, turn_index);
        }
        let two_node = super::drive_track::turn_track_at(turn_index)
            .is_some_and(|turn| turn.flags & super::drive_track::TURN_TRACK_TURNS_FLAG != 0);
        if !two_node {
            //4B45F6..4B4609: shift one word, then the finalize tail.
            let accepted = track_fresh_finalize(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                call,
                Some(candidate),
                1,
                turn_index,
            );
            if !self.substrate.call_follow_ups.is_empty() {
                self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
            }
            return accepted;
        }
        //4B404B..4B4062: the crate question on the first cell.
        let picked = self.pickup_crate_at(
            id,
            coord_cell(candidate),
            call.rules,
            Some(call.rules.overlay_registry()),
            &mut call.frame_effects,
        );
        //4B4066..4B4089: a false answer (a placed free vehicle): an owner in
        //limbo rejoins the ordinary path, a dead one ends the Process, and a
        //live one skips the second query and takes code 7 at 4B4179.
        let mut forced_code = None;
        if !picked {
            let (in_limbo, alive) = self
                .substrate
                .entities
                .status(id)
                .map_or((false, false), |status| {
                    (status.in_limbo(), status.is_object_alive())
                });
            if !in_limbo {
                if !alive {
                    return Ok(false);
                }
                forced_code = Some(7);
            }
        }
        //4B4092..4B409D: the owner's life check.
        if !track_owner_alive(&self.substrate.entities, id) {
            return Ok(false);
        }
        //4B40A3..4B4126: the second candidate, without the Mark bracket.
        let second_candidate = super::track_head::offset_head(candidate, second as u8);
        let second_cell = coord_cell(second_candidate);
        let code = match forced_code {
            Some(code) => code,
            None => {
                let code = track_can_enter(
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
                    call.id,
                    call.rules,
                    second_cell,
                    second as u8,
                    height2,
                )?;
                let overlay = track_overlay(
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    second_cell,
                );
                coerce_entry_code(
                    code,
                    object.is_train,
                    object.crusher,
                    overlay.map_or(-1, i32::from),
                )
                .ok_or("Unit+1AC answered outside 0..7")?
            }
        };
        //4B4179..4B4184: the second query's life check.
        let alive = track_owner_alive(&self.substrate.entities, id);
        let dispatch = dispatch_entry(FreshStage::Second, code, call.args.allow_retry, alive)
            .ok_or("fresh dispatch outside 0..7")?;
        match dispatch {
            FreshDispatch::OwnerNotAlive => Ok(false),
            FreshDispatch::Accept => {
                //4B45CB..4B45F4: shift two words, Foot+68B = 1, then the
                //finalize tail.
                self.substrate.latch_foot_68b(id);
                let accepted = track_fresh_finalize(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    self.map.overlay_grid.as_ref(),
                    call,
                    Some(second_candidate),
                    2,
                    turn_index,
                );
                if !self.substrate.call_follow_ups.is_empty() {
                    self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
                }
                accepted
            }
            FreshDispatch::Gate { .. } => {
                //4B419B..4B41AE: the gate question, answer discarded.
                let _ = crate::sim::gate_runtime::request_gate_open_for_cell(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    (second_cell.0 as u16, second_cell.1 as u16),
                    id,
                    rules,
                );
                let refused = track_second_refused(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    self.map.overlay_grid.as_ref(),
                    call,
                );
                self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
                refused
            }
            FreshDispatch::Retry(retry) => {
                //4B420B..4B4219: recurse with arg3 = 1, nothing cleared.
                self.track_process_movement(&mut call.with_args(ProcessMovementArgs {
                    allow_retry: retry.allow_retry,
                    force_single: retry.force_single_direction,
                }))
            }
            FreshDispatch::ClearSecondThenRetry(retry) => {
                //4B41B3..4B41F7: clear, then recurse with arg3 = 1.
                self.substrate.clear_path_head(id);
                self.substrate.track_retire_selector(id);
                self.track_process_movement(&mut call.with_args(ProcessMovementArgs {
                    allow_retry: retry.allow_retry,
                    force_single: retry.force_single_direction,
                }))
            }
            FreshDispatch::ScatterOrStop { retry, .. } => {
                if retry.is_some() {
                    //4B424E..4B426E then 4B4541.
                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }
                //4B4273..4B43BE: the CloseEnough stop.
                if track_close_enough_stop(
                    &self.substrate.entities,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    rules,
                )? {
                    if self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects) {
                        return Ok(false);
                    }
                } else {
                    //4B43D0..4B4437: Scatter_Objects on the second cell.
                    scatter_blocked_track_cell(
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        id,
                        second_cell,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, &mut call.frame_effects);
                }
                let refused = track_second_refused(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    self.map.overlay_grid.as_ref(),
                    call,
                );
                self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
                refused
            }
            FreshDispatch::UncloakContacts { retry } => {
                //4B444A..4B4485: ground contact callbacks, then recursion.
                uncloak_contacts_at_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.sound_events,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    second_cell,
                    rules,
                )?;
                if retry.is_some() {
                    self.substrate.clear_path_head(id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }
                //4B448F..4B450D.
                self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects);
                Ok(false)
            }
            FreshDispatch::SecondRetryOrStop { retry } => {
                if retry.is_some() {
                    //4B4521..4B453D then 4B4541.
                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }
                //4B4561..4B45C8.
                self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects);
                Ok(false)
            }
            FreshDispatch::BlockedDelay
            | FreshDispatch::WallOrObject { .. }
            | FreshDispatch::FirstOtherBlocked { .. } => {
                Err("first-stage dispatch at the second candidate".into())
            }
        }
    }
}

/// 0x4B41B3..0x4B41E7 for a refused second candidate that does not
/// recurse, then the finalize tail with a null candidate.
fn track_second_refused(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    call: &mut FreshCall<'_>,
) -> Result<bool, String> {
    substrate.clear_path_head(call.id);
    substrate.track_retire_selector(call.id);
    track_fresh_finalize(
        playfield_bounds,
        playfield_size_height,
        substrate,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        call,
        None,
        0,
        0,
    )
}

/// 0x4B460C..0x4B4764. `consumed` path words (1 or 2) have been shifted;
/// a null candidate records Cell (0,0) as the reference and stops.
fn track_fresh_finalize(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    call: &mut FreshCall<'_>,
    candidate: Option<DriveCoord>,
    consumed: usize,
    turn_index: usize,
) -> Result<bool, String> {
    let id = call.id;
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("retired Drive/Ship finalize owner")?;
    //4B460C..4B4659: +63C = -1 (the shift's terminator), +558 = the
    //candidate's cell, Foot+68A = 0, class +5C = 0, then the head clears.
    let reference = candidate.map_or((0, 0), coord_cell);
    actor.navigation.path_runtime_mut().clear_scold_latch();
    clear_track_head(actor);
    let Some(candidate) = candidate else {
        actor.navigation.path_replay_mut().rebase(reference);
        return substrate.track_finalize_stop(id);
    };
    actor
        .navigation
        .path_replay_mut()
        .accept(reference, consumed);
    //4B46C3..4B46D7: install the selector and head (+63 = 1).
    if let Some(loco) = actor.locomotor.as_mut() {
        super::track_head::accept_fresh_progress(loco, turn_index);
        loco.store_track_head(call.family, Some(candidate));
    }
    //4B46DF..4B46FA: the crate question on the head, left for the world
    //(sim-scale deviation: native's false answer dropped the head at
    //4B4716), then limbo.
    leave_crate_pickup(
        playfield_bounds,
        playfield_size_height,
        &mut substrate.call_follow_ups,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        overlays,
        id,
        reference,
        Some(call.rules.overlay_registry()),
    );
    let status = substrate
        .entities
        .status(id)
        .ok_or("retired Drive/Ship finalize owner")?;
    let (in_limbo, alive) = (status.in_limbo(), status.is_object_alive());
    if !in_limbo {
        //4B46FC..4B4705: Apply_Track_Occupation_Mode(head, 1).
        Simulation::track_apply_occupation(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            call.family,
            true,
            call.rules.ares_form(),
        );
        return Ok(false);
    }
    //4B4716..4B473C: a limbo owner: a live owner drops the head again.
    if alive
        && let Some(actor) = substrate.entities.get_mut(id)
    {
        clear_track_head(actor);
    }
    substrate.track_finalize_stop(id)
}

/// The live Unit+1AC answer for one candidate, arguments (cell, dir, h, 0, 1).
pub(super) fn track_can_enter(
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
    rules: &RuleSet,
    cell: (i16, i16),
    direction: u8,
    height: i32,
) -> Result<u8, String> {
    let terrain = resolved_terrain.ok_or("Drive/Ship candidate query requires map cells")?;
    let native_cell = terrain.native_cell_identity(cell);
    let code = foot_can_enter(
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
        id,
        native_cell,
        InfantryEntryArgs {
            direction: i32::from(direction),
            height,
            previous_cell: None,
        },
        rules,
    )?;
    Ok(crossing_priority(
        occupancy, entities, id, rules, cell, direction, code,
    ))
}

#[inline]
pub(super) fn crossing_priority(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    id: u64,
    rules: &RuleSet,
    cell: (i16, i16),
    direction: u8,
    code: u8,
) -> u8 {
    // Two diagonals can intersect even if neither destination is
    // occupied. Give the driver already on the crossing priority.
    if code == 0
        && rules.general.astar_corridor
        && direction < 8
        && direction % 2 != 0
        && entities.get(id).is_some_and(|a| {
            !entities.on_bridge(id)
                && a.unit_follower().is_none()
                && a.locomotor.as_ref().is_some_and(|l| {
                    l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Drive
                })
        })
        && crossing_in_use(occupancy, entities, id, cell, direction)
    {
        return 2;
    }
    code
}

fn crossing_in_use(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    id: u64,
    cell: (i16, i16),
    direction: u8,
) -> bool {
    let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[usize::from(direction)];
    let a = (cell.0.wrapping_sub(dx as i16), cell.1);
    let b = (cell.0, cell.1.wrapping_sub(dy as i16));
    let crossing = |from: (i16, i16), to: (i16, i16)| {
        let Some(list) = occupancy.get(from.0 as u16, from.1 as u16) else {
            return false;
        };
        list.iter_layer(MovementLayer::Ground).any(|p| {
            if p.entity_id == id || p.is_building {
                return false;
            }
            let Some(actor) = entities.get(p.entity_id) else {
                return false;
            };
            let Some(loco) = actor.locomotor.as_ref() else {
                return false;
            };
            let family = TrackFamily::Drive;
            let (Some(track), Some(head)) = (loco.track_progress(family), loco.track_head(family))
            else {
                return false;
            };
            if track.turn_index() < 0 || entities.on_bridge(actor.stable_id()) {
                return false;
            }
            coord_cell(head) == to
                || super::track_host::track_handoff_coord(family, &track, head, head.z)
                    .is_some_and(|via| coord_cell(via) == to)
        })
    };
    crossing(a, b) || crossing(b, a)
}

pub(super) fn track_object<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &'r RuleSet,
) -> Result<&'r crate::rules::object_type::ObjectType, String> {
    let actor = entities.get(id).ok_or("retired Drive/Ship owner")?;
    interner
        .object_type(actor.type_ref(), rules)
        .ok_or_else(|| "Drive/Ship owner without ObjectType".into())
}

/// Cell+44, the overlay index of a Cell (the shared dummy has its own).
pub(super) fn track_overlay(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cell: (i16, i16),
) -> Option<crate::rules::overlay_types::OverlayId> {
    let terrain = resolved_terrain?;
    cell_overlay(
        resolved_terrain,
        overlays,
        terrain.native_cell_identity(cell),
    )
    .overlay_id
}

/// OverlayType +22D (Crushable) and +2A8 (Wall).
pub(super) fn overlay_flags(
    registry: Option<&OverlayTypeRegistry>,
    overlay: crate::rules::overlay_types::OverlayId,
) -> Option<(bool, bool)> {
    registry
        .and_then(|registry| registry.flags(overlay))
        .map(|flags| (flags.crushable, flags.wall))
}

/// Cell+11B of the candidate.
fn track_cell_levels(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
) -> Result<(i32, Option<i32>), String> {
    let terrain = resolved_terrain.ok_or("Drive/Ship accept arm requires map cells")?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let cell = cells.lookup(cell);
    Ok((
        i32::from(cells.ground_fields(cell).0 as i8),
        terrain.corrected_high_bridge_deck_at(cell).map(i32::from),
    ))
}

/// 0x4B3C8D..0x4B3E21: publish the admitted candidate's target speed.
fn publish_fresh_speed(
    terrain_speed_config: TerrainSpeedConfig,
    entities: &mut EntityStore,
    interner: &StringInterner,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell: (i16, i16),
    road: bool,
    rules: &RuleSet,
) {
    if cell.0 < 0 || cell.1 < 0 {
        return;
    }
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let Some((strength, damaged_speed)) = entities
        .get(id)
        .and_then(|actor| interner.object_type(actor.type_ref(), rules))
        .map(|object| (object.strength, rules.damaged_speed_for(object)))
    else {
        return;
    };
    let terrain_speed = *&terrain_speed_config;
    let Some((actor, hot)) = entities.hot_slot_mut(id) else {
        return;
    };
    let on_bridge = hot.status().on_bridge();
    let health = hot.health();
    super::track_speed::publish_fresh_track_target(
        actor,
        health,
        on_bridge,
        strength,
        rules,
        terrain,
        path_grid,
        &terrain_speed,
        (cell.0 as u16, cell.1 as u16),
        road,
        damaged_speed,
    );
}

/// The live Destination (+34) that 0x4B3E89 reads and 0x4B39D6 / 0x4B3E8F
/// address and hand to +2CC after Find_Path: Find_Path's core-failure
/// receiver (+500 -> locomotor Stop) and a redirect's Teleporter arm null
/// it, and a null reads as Cell (0,0).
fn live_track_destination(entities: &EntityStore, id: u64) -> DriveCoord {
    entities.get(id).map_or(
        super::foot_coordinate::NULL_COORD,
        track_destination_or_null,
    )
}

impl Simulation {
    /// Foot+640 = (Frame, 0) before a retry recursion (0x4B4541..0x4B4548).
    fn expire_movement_timer(session: &ScenarioSession, substrate: &mut ObjectSubstrate, id: u64) {
        let frame = session.binary_frame();
        if let Some(actor) = substrate.entities.get_mut(id) {
            actor.navigation.path_runtime_mut().start_movement(frame, 0);
        }
    }

    /// Do_Turn 0x4B0EF0: FacingClass::Set 0x4C9220 on the body facing.
    fn track_do_turn(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        id: u64,
        desired: u16,
    ) {
        let frame = session.binary_frame();
        let Some(body_facing) = substrate.entities.body_facing_mut(id) else {
            return;
        };
        super::drive_do_turn(body_facing, desired, frame);
    }
}

/// The CloseEnough stop tests of the fresh arm's code-6 responses
/// (0x4B3742..0x4B3829, 0x4B4273..0x4B4346): Sqrt_Approx of |Foot -
/// destination| below CloseEnough, then the stop band. The first site sums
/// dz*dz + dy*dy + dx*dx, the second (dx*dx + dz*dz) + dy*dy; integer
/// squares at map scale add exactly in a double, so one order serves both.
fn track_close_enough_stop(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Result<bool, String> {
    let actor = entities.get(id).ok_or("retired Drive/Ship code-6 owner")?;
    let destination = track_destination_or_null(actor);
    let location = ground_pose::position_world_coord(&actor.position);
    let distance = native_xyz_distance(
        location.x.wrapping_sub(destination.x),
        location.y.wrapping_sub(destination.y),
        location.z.wrapping_sub(destination.z),
    );
    Ok(distance < rules.general.close_enough && track_stop_band(terrain, location, destination))
}

/// The stop band both code-6 arms test after CloseEnough (fresh
/// 0x4B37CA..0x4B3829, continuation ally arm 0x4B2C9C..0x4B2CD7): the
/// destination within two levels of the Foot, and the Foot's Cell
/// (Unit+9C through 0x565730) not a Tunnel.
pub(super) fn track_stop_band(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    location: DriveCoord,
    destination: DriveCoord,
) -> bool {
    if destination.z.wrapping_sub(location.z).wrapping_abs() >= 2 * GROUND_LEVEL_HEIGHT_LEPTONS {
        return false;
    }
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    //Walk75B7D3..75B7DF consumes this same Cell+EC, including retained
    //Dummy state. The response corpus pins missing-current Clear/Tunnel.
    let current = cells.lookup_world(location.x, location.y);
    cells.land_type(current) != i32::from(LAND_TUNNEL)
}

/// Scatter_Objects(Null, 1, 1, deck) on a refused `cell` (fresh
/// 0x4B38B3..0x4B393A and 0x4B43D0..0x4B4437, the continuation's ally
/// arm 0x4B2D68..0x4B2DC0): the deck list when the Cell is structural and
/// the Foot (Unit+9C) is at or above a fixed deck, or (with no fixed deck)
/// more than two levels from the Cell's ground level.
pub(super) fn scatter_blocked_track_cell(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell: (i16, i16),
    rules: &RuleSet,
) {
    scatter_blocked_track_list(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        houses,
        terrain,
        id,
        cell,
        cell,
        rules,
    );
}

/// The same call with the deck flag read from `deck_cell` and the
/// objects taken from `list_cell`, which only the chain arm separates
/// (`0x004B1EC0..0x004B1F43`). Each Scatter is left for the world caller,
/// which makes them when its call returns.
pub(super) fn scatter_blocked_track_list(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    deck_cell: (i16, i16),
    list_cell: (i16, i16),
    rules: &RuleSet,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let Some(actor) = entities.get(id) else {
        return;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let native = cells.lookup(deck_cell);
    let level = i32::from(cells.ground_fields(native).0 as i8);
    let location = ground_pose::position_world_coord(&actor.position);
    let deck = cells.flags(native) & 0x100 != 0
        && ground_pose::corrected_deck_z(terrain, native).map_or_else(
            || (location.z / GROUND_LEVEL_HEIGHT_LEPTONS - level).abs() > 2,
            |deck_z| location.z >= deck_z,
        );
    scatter_cell_contacts(
        occupancy,
        entities,
        &mut *call_follow_ups,
        interner,
        houses,
        list_cell,
        deck,
        true,
        rules,
    );
}

/// `CellClass::Scatter_Objects(null, 1, no_kidding, deck)` on `cell`
/// ([`Self::scatter_cell_objects`]); also the computer's site clearing
/// (`sim::build_site::flush_for_placement`). Each Scatter is left for the
/// world caller, which makes them when its call returns.
pub(crate) fn scatter_cell_contacts(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    cell: (i16, i16),
    deck: bool,
    no_kidding: bool,
    rules: &RuleSet,
) {
    #[cfg(test)]
    if super::fresh_oracle_seam::substitute(super::fresh_oracle_seam::FreshCallRecord::Scatter {
        cell,
        no_kidding,
        deck,
    }) {
        return;
    }
    if cell.0 < 0 || cell.1 < 0 {
        return;
    }
    scatter_cell_objects(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        houses,
        (cell.0 as u16, cell.1 as u16),
        if deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
        None,
        super::ScatterFlags::new(true, no_kidding),
        rules,
    );
}

/// Unit+534(cell, 1) = 0x7416A0 with its second argument set: a Crusher
/// (Type+D28 or ability 0x11) scatters a Cell holding infantry (raw
/// +124/+128 & 0x1F) without force. The deck list applies on a structural
/// Cell the Foot rides or reaches from four levels above.
fn track_crusher_pre_scatter(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    call: &mut FreshCall<'_>,
    cell: (i16, i16),
) -> Result<(), String> {
    let Some(terrain) = resolved_terrain else {
        return Ok(());
    };
    let Some((actor, status)) = entities.get_with_status(call.id) else {
        return Ok(());
    };
    let Some(object) = interner.object_type(actor.type_ref(), call.rules) else {
        return Ok(());
    };
    //Type+D28, or HasWeaponAbility(0x11) by rank (0x70D0D0).
    let crusher = crate::sim::combat::veterancy::is_crusher(actor.veterancy.rank_kind(), object);
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let native = cells.lookup(cell);
    let deck = cells.flags(native) & 0x100 != 0 && {
        let level = i32::from(cells.ground_fields(native).0 as i8);
        let location = ground_pose::position_world_coord(&actor.position);
        let here = cells.lookup_world(location.x, location.y);
        let deck_level = terrain
            .corrected_high_bridge_deck_at(native)
            .map_or(level + BRIDGE_DECK_HEIGHT_LEVELS, i32::from);
        status.on_bridge() || i32::from(cells.ground_fields(here).0 as i8) == deck_level
    };
    if !crusher {
        return Ok(());
    }
    let layer = if deck {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let infantry = raw_occupation.bits_at(
        crate::sim::occupancy::RawCellKey::from_native(terrain, native),
        layer,
    ) & 0x1F
        != 0;
    if infantry {
        scatter_cell_contacts(
            occupancy,
            entities,
            &mut *call_follow_ups,
            interner,
            houses,
            cell,
            deck,
            false,
            call.rules,
        );
    }
    Ok(())
}

/// Code 4/5 without a retry (Drive 0x4B3B03..0x4B3BE9, Hover
/// 0x00515B97..0x00515C9C): `Find_Blocking_Object` then Override(Attack)
/// on a non-allied object, else on a wall cell.
pub(super) fn override_movement_blocker_at(
    occupancy: &OccupancyGrid,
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
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    if cell.0 < 0 || cell.1 < 0 {
        return;
    }
    let key = (cell.0 as u16, cell.1 as u16);
    match find_blocking_object(
        occupancy,
        &*entities,
        terrain_objects,
        key,
        MovementLayer::Ground,
    ) {
        Some(BlockingObject::Entity(blocker)) => {
            let (Some(actor), Some(target)) = (entities.get(id), entities.get(blocker)) else {
                return;
            };
            //4B3B52..4B3B62: the mover's House asks about the object.
            if alliances.is_allied(interner, actor.owner(), target.owner()) {
                return;
            }
            track_override(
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
                TargetKind::Entity(blocker),
                rules,
            );
        }
        Some(BlockingObject::Terrain(blocker)) => {
            // Terrain7F522C+3C ->4104A0 returns NULL, so the native
            // House4F9A90 test is false. Keep the Object pointer through
            // the same Foot4D8F40 target/destination transaction.
            track_override(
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
                TargetKind::Entity(blocker),
                rules,
            );
        }
        None => {
            //4B3B94..4B3BE3: a wall overlay makes the Cell the target.
            let wall = track_overlay(
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
                cell,
            )
            .and_then(|overlay| overlay_flags(registry, overlay))
            .is_some_and(|(_, wall)| wall);
            if wall {
                track_override(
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
                    TargetKind::Cell(key.0, key.1),
                    rules,
                );
            }
        }
    }
}

/// Foot::Override_Mission(Attack, target, NULL) at 0x4B3BE9.
fn track_override(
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
    target: TargetKind,
    rules: &RuleSet,
) {
    #[cfg(test)]
    if super::fresh_oracle_seam::substitute(super::fresh_oracle_seam::FreshCallRecord::Override {
        target,
    }) {
        return;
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

/// `CellClass::Find_Blocking_Object 0x47C5A0` with the zero point: the
/// first Aircraft of the ground list, else `Find_Nearest_Object`
/// (0x47C3D0), else the first terrain object. Track admission4B3BE9 and
/// CoordinateAttack6EB56F use ground; Script1 at6EC9F7 selects the
/// bridge list from Cell140 bit100, as Script59 at6ECAC7 also does.
/// This is their shared native owner.
pub fn find_blocking_object(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    cell: (u16, u16),
    layer: MovementLayer,
) -> Option<BlockingObject> {
    let list = occupancy.get(cell.0, cell.1);
    if let Some(aircraft) = list
        .into_iter()
        .flat_map(|list| list.iter_layer(MovementLayer::Ground))
        .find(|entry| {
            entities
                .get(entry.entity_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Aircraft)
        })
    {
        return Some(BlockingObject::Entity(aircraft.entity_id));
    }
    let nearest = nearest_cell_object(occupancy, entities, cell, layer, None);
    if let Some(object) = nearest {
        return Some(BlockingObject::Entity(object));
    }
    terrain_objects
        .cell_index()
        .get(&cell)
        .copied()
        .filter(|id| {
            // Phobos `UnitClass_CanEnterCell_PassableTerrain` (0x73FB71)
            // skips the terrain checks for an `IsPassable` object.
            terrain_objects
                .get(*id)
                .is_none_or(|terrain| !terrain.is_passable())
        })
        .map(BlockingObject::Terrain)
}

impl crate::sim::world::ObjectSubstrate {
    /// 0x4B2770..0x4B2813 (Hover 0x005163EC..0x00516485): while NavCom is a
    /// Unit or an Infantry, the path is cut at the cell count of
    /// |Foot - destination| (Distance3D >> 8) when that is below 24, so a
    /// chase re-plans as it closes in. Returns whether it cut.
    pub(super) fn trim_path_for_object_navcom(&mut self, id: u64, destination: DriveCoord) -> bool {
        let Some(actor) = self.entities.get(id) else {
            return false;
        };
        let object = match actor.navigation.nav_com() {
            Some(NavTargetRef::Object { id: object }) => object,
            _ => return false,
        };
        if !self.entities.get(object).is_some_and(|nav| {
            matches!(
                nav.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            )
        }) {
            return false;
        }
        let location = ground_pose::position_world_coord(&actor.position);
        let distance = crate::util::native_x87::distance_3d_leptons(
            [location.x, location.y, location.z],
            [destination.x, destination.y, destination.z],
        );
        let cells = crate::util::lepton::lepton_to_cell(distance);
        if cells >= 24 {
            return false;
        }
        let queue = &mut self
            .entities
            .get_mut(id)
            .expect("same NavCom trim owner")
            .navigation
            .path_replay_mut();
        let slot = usize::from(queue.cursor()) + cells as usize;
        queue.terminate_at(slot);
        true
    }
    /// Read-only check matching [`ObjectSubstrate::trim_path_for_object_navcom`].
    pub(super) fn trim_path_for_object_navcom_needed(
        entities: &EntityStore,
        actor: &GameEntity,
        destination: DriveCoord,
    ) -> bool {
        let object = match actor.navigation.nav_com() {
            Some(NavTargetRef::Object { id: object }) => object,
            _ => return false,
        };
        if !entities.get(object).is_some_and(|nav| {
            matches!(
                nav.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            )
        }) {
            return false;
        }
        let location = ground_pose::position_world_coord(&actor.position);
        let distance = crate::util::native_x87::distance_3d_leptons(
            [location.x, location.y, location.z],
            [destination.x, destination.y, destination.z],
        );
        crate::util::lepton::lepton_to_cell(distance) < 24
    }

    /// 0x4B3607 then 0x4B3AA1..0x4B3C81 for a code other than 2/4/5/7: clear
    /// the head; Foot+68A = 0 and the selector retires. This is a silent
    /// exit, distinct from the code7 sound/retry corridor.
    pub(super) fn track_first_rejected_tail(&mut self, id: u64) {
        self.clear_track_head_of(id);
        if let Some(actor) = self.entities.get_mut(id) {
            actor.navigation.path_runtime_mut().clear_scold_latch();
        }
        self.track_retire_selector(id);
    }
    /// 0x4B4740..0x4B4764: selector -1, path word -1, SetSpeedFraction(0).
    fn track_finalize_stop(&mut self, id: u64) -> Result<bool, String> {
        self.track_retire_selector(id);
        self.clear_path_head(id);
        if let Some(actor) = self.entities.get_mut(id) {
            actor
                .foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        }
        Ok(false)
    }
    fn clear_track_head_of(&mut self, id: u64) {
        if let Some(actor) = self.entities.get_mut(id) {
            clear_track_head(actor);
        }
    }
    /// Foot+68B = 1 (0x4B3391, 0x4B45ED): write-once in the program (the
    /// Foot constructor zeroes it; nothing clears it), read only by
    /// `FootClass::ComputeChecksum` (0x4DBD0C). Its persisted analogue is
    /// the hashed `RuntimeBridgeTransitionState::pending_mismatch`.
    pub(super) fn latch_foot_68b(&mut self, id: u64) {
        if let Some(actor) = self.entities.get_mut(id) {
            actor.seldom.runtime_bridge_transition.latch();
        }
    }
    /// Foot+5E0 = -1 on the live path word.
    pub(super) fn clear_path_head(&mut self, id: u64) {
        if let Some(actor) = self.entities.get_mut(id) {
            actor.clear_live_path_head();
        }
    }
    /// Class selector +58 = -1. Only the first-rejection/fresh-finalize
    /// callers also clear Foot+68A; second-candidate retries retain it.
    fn track_retire_selector(&mut self, id: u64) {
        let Some(actor) = self.entities.get_mut(id) else {
            return;
        };
        if let Some(loco) = actor.locomotor.as_mut()
            && let Some(family) = TrackFamily::from_kind(loco.active_kind())
            && let Some(mut progress) = loco.track_progress(family)
        {
            progress.retire_selector();
            loco.store_track_progress(family, progress);
        }
    }
}

/// What `Find_Blocking_Object` returned.
pub enum BlockingObject {
    Entity(u64),
    Terrain(u64),
}

/// LandType Tunnel (10), Cell+EC.
const LAND_TUNNEL: u8 = 10;

impl FreshCall<'_> {
    /// The same call with other arguments, lending this call's effects.
    fn with_args(&mut self, args: ProcessMovementArgs) -> FreshCall<'_> {
        FreshCall {
            id: self.id,
            family: self.family,
            args,
            rules: self.rules,
            frame_effects: self.frame_effects.reborrow(),
        }
    }
}

/// Drive 0x4B3408..0x4B3458 / Ship 0x6A2A57 twin: the fresh head needs the
/// body facing exactly on the head direction's octant (`direction << 13`),
/// with no tolerance; otherwise Process turns and returns. Original rows:
/// tools/spatial_oracle/drive_fresh_turn.json.
pub(super) fn fresh_heading_ready(body_facing: u16, direction: u8) -> bool {
    body_facing == u16::from(direction) << 13
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::sim::mission::MissionId;

    #[test]
    fn only_a_driver_continuing_on_the_same_deck_keeps_a_follower_in_lane() {
        use crate::sim::occupancy::CellListInsertion;
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=CAR\n[CAR]\nStrength=400\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let driver = sim
            .spawn_object("CAR", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let other = sim
            .spawn_object("CAR", "Americans", 11, 10, 0, &rules)
            .unwrap();
        let frame = sim.session.binary_frame();
        sim.substrate
            .entities
            .status_mut_for_test(driver)
            .unwrap()
            .set_on_bridge_for_test(true);
        sim.substrate
            .entities
            .mission_mut_for_test(driver)
            .unwrap()
            .assign_transition(MissionId::from_known(MissionType::Move), frame);
        let follows = |sim: &Simulation| {
            clearing_lane(
                None,
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                sim.substrate.entities.get(driver).unwrap(),
                (11, 10),
                2,
                frame,
            )
        };
        let route = |sim: &mut Simulation, dirs| {
            sim.substrate
                .entities
                .get_mut(other)
                .unwrap()
                .navigation
                .path_replay_mut()
                .set_directions_for_test(dirs);
        };
        route(&mut sim, vec![2; 3]);
        assert!(!follows(&sim));
        sim.substrate.occupancy.remove(11, 10, other);
        sim.substrate
            .entities
            .status_mut_for_test(other)
            .unwrap()
            .set_on_bridge_for_test(true);
        sim.substrate.occupancy.add(
            11,
            10,
            other,
            MovementLayer::Bridge,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        assert!(follows(&sim));
        route(&mut sim, vec![6; 3]);
        assert!(!follows(&sim));
        route(&mut sim, Vec::new());
        assert!(!follows(&sim));
    }

    #[test]
    fn a_crossing_diagonal_waits_only_for_a_committed_step() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=CAR\n[CAR]\nStrength=400\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let other = sim
            .spawn_object("CAR", "Americans", 10, 11, 0, &rules)
            .unwrap();
        let crossing = |sim: &Simulation| {
            crossing_in_use(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                0,
                (11, 11),
                3,
            )
        };
        assert!(!crossing(&sim));
        let set = |sim: &mut Simulation, turn, cell: (i32, i32)| {
            let loco = sim
                .substrate
                .entities
                .get_mut(other)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap();
            assert!(loco.ensure_installed_track_state());
            assert!(loco.store_track_head(
                TrackFamily::Drive,
                Some(DriveCoord {
                    x: cell.0 * 256 + 128,
                    y: cell.1 * 256 + 128,
                    z: 0
                })
            ));
            loco.store_track_progress(
                TrackFamily::Drive,
                crate::sim::components::TrackProgress::for_test(turn, 1, false, 0),
            );
        };
        set(&mut sim, 9, (11, 10));
        assert!(crossing(&sim));
        set(&mut sim, -1, (11, 10));
        assert!(!crossing(&sim));
        set(&mut sim, 18, (11, 11));
        assert!(!crossing(&sim));
    }

    #[test]
    fn train_extends_its_remaining_head_toward_the_original_destination() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=TRAIN\n[TRAIN]\nStrength=400\nSpeed=5\nSpeedType=Track\n\
             MovementZone=Normal\nIsTrain=yes\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let start = (15, 15);
        let goal = (15, 21);
        let id = sim
            .spawn_object("TRAIN", "Americans", start.0, start.1, 64, &rules)
            .unwrap();
        let mut effects = FrameEffects::default();
        assert!(sim.set_unit_destination(
            id,
            NavTargetRef::cell(goal.0, goal.1),
            &rules,
            true,
            &mut effects
        ));
        let frame = sim.session.binary_frame();
        let (actor, body_facing) = sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
        body_facing.snap(0x4000, frame);
        actor
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![2]); // east
        sim.run_track_process_movement(
            id,
            TrackFamily::Drive,
            ProcessMovementArgs::OUTER,
            &rules,
            &mut effects,
        )
        .unwrap();

        let queue = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .path_replay();
        assert_eq!(
            queue.directions().first(),
            Some(&2),
            "retain the unpaid east step"
        );
        assert_eq!(
            queue.installed_cells(start).last(),
            Some(&goal),
            "search from the end of that step"
        );
    }

    /// Unit73F865 supplies code 6 for a stationary ally. Find_Path4D3AA5
    /// keeps that distant occupied destination only for the train.
    #[test]
    fn train_keeps_the_distant_cell_occupied_by_a_parked_ally() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=ENGINE\n1=TRUCK\n\
             [ENGINE]\nStrength=400\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
             IsTrain=yes\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [TRUCK]\nStrength=400\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let destination = DriveCoord::cell(19, 15, 0);
        sim.spawn_object("TRUCK", "Americans", 19, 15, 0, &rules)
            .unwrap();
        for (kind, y, keeps_goal) in [("ENGINE", 15, true), ("TRUCK", 16, false)] {
            let mover = sim
                .spawn_object(kind, "Americans", 15, y, 0, &rules)
                .unwrap();
            let answer = crate::sim::movement::foot_path::find_path_target_answer(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                mover,
                destination,
                &rules,
            )
            .unwrap();
            assert_eq!(answer, Some(6), "{kind} encounters the stationary ally");
            let redirect = crate::sim::movement::foot_path::find_path_redirect(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                mover,
                destination,
                answer.unwrap(),
                &rules,
            )
            .unwrap();
            assert_eq!(redirect.is_none(), keeps_goal, "{kind}: {redirect:?}");
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn terrain_blocker_response_preserves_object_target_and_move_archive() {
        // Component boundary: original 4B3B24/4C/8D returns the Terrain
        // pointer, whose null House (7F522C+3C -> 4104A0) permits Attack at
        // 4B3BE9. This supplies that response's cell, not a path or an ordinary
        // map-route claim. Unit73FBAC and the real stock AP reader establish
        // the preceding code5; no CanEnter/FindPath/Override seam is installed.
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let tank = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("stock tank admitted on clear ground");
        assert_eq!(
            crate::sim::terrain_spawn::construct_terrain_objects(
                &mut sim,
                &[crate::map::overlay::TerrainObject {
                    rx: 11,
                    ry: 10,
                    name: "TREE01".into(),
                }],
                &rules,
                false,
            ),
            1
        );
        let tree = sim.terrain_objects.cell_index()[&(11, 10)];
        assert!(!sim.substrate.entities.contains(tree));
        // ObjectClass::Unlimbo5F4FEF..5F5045 admits only spawners to
        // Logic; an ordinary TREE01 remains indexed and displayed without it.
        assert!(!sim.terrain_objects.objects()[&tree].in_logic_vector());
        let cell = sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .native_cell_identity((11, 10));
        assert_eq!(
            crate::sim::world::foot_can_enter(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.substrate.slave_managers,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                tank,
                cell,
                InfantryEntryArgs {
                    direction: 2,
                    height: 0,
                    previous_cell: None,
                },
                &rules,
            )
            .expect("real Unit entry receiver"),
            5,
            "stock AP Wood admits the live Terrain as a destructible blocker"
        );
        let destination = NavTargetRef::cell(14, 10);
        assert!(sim.set_unit_destination(
            tank,
            destination,
            &rules,
            true,
            &mut FrameEffects::default(),
        ));
        sim.substrate
            .mission_assign_exact(tank, MissionId::from_known(MissionType::Move), 0)
            .unwrap();
        assert_eq!(
            sim.substrate
                .entities
                .mission(tank)
                .unwrap()
                .effective()
                .known(),
            Some(MissionType::Move)
        );

        override_movement_blocker_at(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            &sim.map,
            tank,
            (11, 10),
            &rules,
            None,
        );
        sim.apply_call_follow_ups_for_test(&rules);

        let (actor, hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
        assert_eq!(hot.mission().effective().known(), Some(MissionType::Attack));
        assert_eq!(hot.attack_target().target(), Some(TargetKind::Entity(tree)));
        assert_eq!(hot.mission().suspended().known(), Some(MissionType::Move));
        assert_eq!(actor.navigation.suspended_nav_com(), Some(destination));
        assert_eq!(actor.navigation.nav_com(), None);

        // This is a component save/restore, with the same external terrain and
        // rules rebound through the existing owners. It tests the retained
        // Object reference and interrupt stack, not app resource admission or
        // native save timing. Native load resets Scenario RNG, so these two
        // continuations assert the loop outcome, not matching clocks/hashes.
        let terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
        let speed_config = *sim.terrain_speed_config();
        let bytes =
            crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Terrain blocker interrupt", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("represented Terrain target has the existing wire shape")
            .sim;
        restored
            .restore_after_snapshot_load()
            .expect("real Terrain target resolves in its authoritative store");
        restored.resolve_type_handles(&rules);
        restored.rebuild_caches_after_load(terrain, speed_config, &rules);
        assert!(restored.rebuild_dynamic_navigation(&rules));
        let (actor, hot) = restored.substrate.entities.get_with_hot(tank).unwrap();
        assert_eq!(hot.attack_target().target(), Some(TargetKind::Entity(tree)));
        assert_eq!(hot.mission().suspended().known(), Some(MissionType::Move));
        assert_eq!(actor.navigation.suspended_nav_com(), Some(destination));

        for sim in [&mut sim, &mut restored] {
            // Continue through ordinary AI/FireAt/Bullet/Terrain damage and the
            // existing clear-before-Restore expiry owner, without a firing seam.
            // Both controls begin at the bounded response, not an ordinary path.
            sim.clear_lifecycle_test_events_for_test();
            let mut fired_at_tree = false;
            for _ in 0..1200 {
                sim.advance_tick(&[], Some(&rules), None, None, 22);
                fired_at_tree |= sim.fire_events.iter().any(|event| {
                    event.attacker_id == tank && event.target == TargetKind::Entity(tree)
                });
                if !sim.terrain_objects.cell_index().contains_key(&(11, 10)) {
                    break;
                }
            }
            assert!(fired_at_tree, "the retained Object target reaches FireAt");
            assert!(
                !sim.terrain_objects.cell_index().contains_key(&(11, 10)),
                "the existing Terrain receiver takes the cannon's Wood damage"
            );
            let (actor, hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
            assert_eq!(hot.attack_target().target(), None);
            assert_eq!(hot.mission().suspended(), MissionId::NONE);
            // Foot Restore4D8F80..4D8FA6 reads +5A8 into the destination
            // setter without clearing the retained archive.
            assert_eq!(actor.navigation.suspended_nav_com(), Some(destination));
            assert_eq!(actor.navigation.nav_com(), Some(destination));
            assert_eq!(hot.mission().effective().known(), Some(MissionType::Move));
            assert_eq!(
                sim.lifecycle_test_events_for_test()
                    .iter()
                    .filter(|event| matches!(
                        event, crate::sim::world::LifecycleTestEvent::TerrainExpiryBoundary {
                            stable_id, indexed: true, in_logic: false, live: true, ..
                        } if *stable_id == tree
                    ))
                    .count(),
                4,
                "all four lethal callbacks precede Terrain unlink"
            );
        }
    }

    #[test]
    fn fixed_vehicle_refuses_a_destination_and_holds_its_hull() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=FIXED\n1=MOVING\n\
             [FIXED]\nStrength=100\nSpeed=0\nSpeedType=Track\nMovementZone=Normal\n\
             [MOVING]\nStrength=100\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n",
        );
        let fixed = sim
            .spawn_object("FIXED", "Americans", 15, 15, 64, &rules)
            .unwrap();
        let moving = sim
            .spawn_object("MOVING", "Americans", 16, 15, 64, &rules)
            .unwrap();
        let frame = sim.session.binary_frame();

        let mut effects = FrameEffects::default();
        let accepted = sim.set_unit_destination(
            fixed,
            NavTargetRef::cell(18, 15),
            &rules,
            true,
            &mut effects,
        );
        assert!(!accepted, "a fixed Vehicle refuses the destination");
        assert!(
            sim.substrate
                .entities
                .get(fixed)
                .unwrap()
                .navigation
                .nav_com()
                .is_none(),
            "the refused destination never reaches the NavCom"
        );

        sim.substrate
            .entities
            .body_facing_mut_for_test(fixed)
            .unwrap()
            .snap(0, frame);
        let update = crate::sim::combat::UnitFacingUpdate {
            entity_id: fixed,
            turret_destination: None,
            turret_spins: false,
            hull_destination: Some(0x4000),
            turret_destination_is_idle_return: false,
        };
        crate::sim::world::unit_post::apply_unit_facing(
            &mut sim.substrate.entities,
            &[update],
            &rules,
            &sim.interner,
            frame,
        );
        assert_eq!(
            sim.substrate
                .entities
                .body_facing_current(fixed, frame + 100)
                .unwrap(),
            0,
            "the fixed hull ignores its facing write"
        );

        sim.substrate
            .entities
            .body_facing_mut_for_test(moving)
            .unwrap()
            .snap(0, frame);
        let moving_before = sim
            .substrate
            .entities
            .body_facing_current(moving, frame)
            .unwrap();
        let moving_update = crate::sim::combat::UnitFacingUpdate {
            entity_id: moving,
            turret_destination: None,
            turret_spins: false,
            hull_destination: Some(0x4000),
            turret_destination_is_idle_return: false,
        };
        crate::sim::world::unit_post::apply_unit_facing(
            &mut sim.substrate.entities,
            &[moving_update],
            &rules,
            &sim.interner,
            frame,
        );
        assert_ne!(
            sim.substrate
                .entities
                .body_facing_current(moving, frame + 100)
                .unwrap(),
            moving_before,
            "a moving Vehicle still accepts the same facing write"
        );
    }
}
