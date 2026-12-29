//! Native TubeClass movement for explicit map tubes.
//!
//! gamemd: `UnitClass::TubeMovement` 0x007359F0, which reads the cell's tube
//! through `CellClass::GetTubeAtCell` 0x00484F20 and, on exit, drives
//! `FacingClass::UpdateFacing` from the record's +0x2C direction field.
//!
//! Automatic tunnel/low-bridge records have a zero-length path. They are
//! predicate and zone metadata only: the retail producer divides by path
//! length, so a zero-step shell must never become active movement state.

use super::infantry_entry::InfantryEntryArgs;
use super::track_process::TrackFamily;
use super::{MovementTickStats, PerCellReason, walk_head};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::map::tube_facts::{TubeFact, TubeId};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, NavTargetRef, Position};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ScatterFlags;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::ground_pose;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::track_path::complete_pending_order;
use crate::sim::movement::walk_head::foot_force_immediate_destination;
use crate::sim::movement::walk_path::walk_stop_moving;
use crate::sim::occupancy::OccupancyGrid;
#[cfg(all(test, tests_sim_movement))]
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::update_techno_discovery_from_shroud;
use crate::sim::world::{FrameAdvanceError, FrameEffects, Simulation};
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO};
use crate::util::native_x87::{NativeF64Bits, X87Chop53, distance_3d_leptons};

pub use vera20k_sim_world::sim::movement::state::LowBridgeTubeMovementState;

/// The tube check of the path head word (Foot `+0x5E0`), Walk's
/// (`0x0075B302..0x0075B356`) and Drive's (`0x004B1297`,
/// `0x004B1302..0x004B1322`; Ship twin `0x006A095F`, `0x006A09CA..0x006A09EA`):
/// a word of 8 reads the tube index (`+0x116`) of the Cell holding the
/// Location on either layer (Walk `0x0075B338`, Hover `0x0051505F`,
/// Drive's GetCell vt+0x1BC `0x005F6960`).
///
/// The record's full index selects the first target, including above 127.
/// Automatic and empty records have no first target. Native divides by
/// their zero length at entry (Walk 75B53D, Drive 4B1474, Hover 5152B4);
/// the caller safely falls through or drops the head.
fn movement_tube_at<'a>(
    position: &Position,
    terrain: &'a ResolvedTerrainGrid,
) -> Option<(TubeId, &'a TubeFact)> {
    let id = terrain.cell(position.rx(), position.ry())?.tube_index?;
    let tube = terrain.tube(id)?;
    Some((id, tube))
}

/// The exit Cell's centre at Z 0, the head each entry stores (Walk
/// `0x0075B3CA..0x0075B3D2`, Drive `0x004B1332..0x004B135A`, Ship
/// `0x006A09FA..0x006A0A22`).
fn tube_exit_centre(tube: &TubeFact) -> DriveCoord {
    DriveCoord {
        x: i32::from(tube.exit.0 as i16) * 256 + 128,
        y: i32::from(tube.exit.1 as i16) * 256 + 128,
        z: 0,
    }
}

/// The first tube target's Z (Walk `0x0075B4E6..0x0075B544`, Drive
/// `0x004B13FB..0x004B147A`, Ship `0x006A0AC3..0x006A0B42`): the floor under
/// the Location (`0x00578080`) plus one step's share of the rise to the exit
/// centre's floor (path length `+0x1C0`).
///
/// A Location VERA holds without an exact Z takes the one SetHeight(0)
/// gives it, the floor plus the deck when OnBridge, so the steps measure
/// from it.
fn tube_first_z(
    position: &mut Position,
    on_bridge: bool,
    tube: &TubeFact,
    terrain: &ResolvedTerrainGrid,
    hover: bool,
) -> Result<i32, String> {
    let steps = i32::try_from(tube.path_len()).map_err(|_| "tube path too long")?;
    let [x, y] = ground_pose::position_world_xy(position);
    let cells = NativeCellQuery::canonical(terrain);
    let ground = ground_pose::query_ground_height(&cells, DriveCoord { x, y, z: 0 })?;
    let exit = ground_pose::query_ground_height(&cells, tube_exit_centre(tube))?;
    if position.exact_z_leptons().is_none() {
        let z = if on_bridge {
            ground_pose::deck_surface_z(&cells, cells.lookup_world(x, y), ground)
        } else {
            ground
        };
        position.put_z(z);
    }
    // Hover 51522D, 5152BB adds the rise to ObjectClass::GetZ (5F5F30).
    // Walk, Drive and Ship add it to the floor under the current Location.
    let base = if hover {
        ground_pose::position_world_coord(position).z
    } else {
        ground
    };
    Ok(base.wrapping_add(exit.wrapping_sub(ground) / steps))
}

/// Walk's first tube target (`0x0075B40C..0x0075B544`): the Location moved
/// by the first path step (the next Cell's centre less the entry Cell's,
/// `0x005657A0`, `0x00480A30`), at [`tube_first_z`].
fn walk_or_hover_tube_target(
    position: &mut Position,
    on_bridge: bool,
    tube: &TubeFact,
    terrain: &ResolvedTerrainGrid,
    hover: bool,
) -> Result<DriveCoord, String> {
    let (dx, dy) = crate::util::direction::cell_delta_unchecked((tube.path_steps[0] & 7) as u8);
    let [x, y] = ground_pose::position_world_xy(position);
    Ok(DriveCoord {
        x: x.wrapping_add(dx.wrapping_mul(256)),
        y: y.wrapping_add(dy.wrapping_mul(256)),
        z: tube_first_z(position, on_bridge, tube, terrain, hover)?,
    })
}

/// Drive's and Ship's first tube target (Drive `0x004B1390..0x004B13F8`,
/// Ship `0x006A0A58..0x006A0AC0`): the centre of the Cell one step from the
/// tube's entry (`0x005657A0`, `0x00480A30`), at [`tube_first_z`].
fn track_tube_target(
    position: &mut Position,
    on_bridge: bool,
    tube: &TubeFact,
    terrain: &ResolvedTerrainGrid,
) -> Result<DriveCoord, String> {
    let (dx, dy) = crate::util::direction::cell_delta_unchecked((tube.path_steps[0] & 7) as u8);
    let cell_x = (tube.entry.0 as i16).wrapping_add(dx as i16);
    let cell_y = (tube.entry.1 as i16).wrapping_add(dy as i16);
    Ok(DriveCoord {
        x: i32::from(cell_x) * 256 + 128,
        y: i32::from(cell_y) * 256 + 128,
        z: tube_first_z(position, on_bridge, tube, terrain, false)?,
    })
}

/// Result of resolving Walk's or Hover's tube head. An automatic or empty
/// shell falls through Walk's admission, as it does for the Drive/Ship track.
#[derive(PartialEq, Eq)]
pub(super) enum TubeEntry {
    Entered,
    Missing,
    Empty,
}

/// Walk's fresh-head tube check (`0x0075B302..0x0075B599`), ahead of the
/// admission the Process resumes at `0x0075B59C`
/// ([`Simulation::run_walk_admission_request`]). A path head word of 8
/// (direction 8):
/// - at a live tube, enters it ([`enter_walk_or_hover_tube`]);
/// - at no tube (`0x0075B34A`, `0x0075B356`), clears the head word and
///   the Walk head (`0x0075B554..0x0075B57A`), then calls Walk's
///   Stop_Moving (ILocomotion `+0x48`, `0x0075B57D`) and the class
///   setter's null destination (vt+0x480(NULL, 1), `0x0075B58C`). Both are
///   left for the world caller: the stop's notes, then the setter
///   ([`crate::sim::world::CallFollowUp::NullDestination`]), which it
///   applies when its call returns, in that order.
///
/// Answers whether the word was a tube word; either arm ends the Process.
pub(crate) fn walk_tube_head(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Walk tube owner")?;
    if resolved_terrain.as_ref().is_none()
        || actor
            .navigation
            .path_replay()
            .remaining_directions()
            .first()
            != Some(&crate::util::direction::TUBE_STEP_DIRECTION)
    {
        return Ok(false);
    }
    match enter_walk_or_hover_tube(
        playfield_bounds,
        &mut *substrate,
        &*interner,
        &mut *lifecycle_test_events,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        structure_navigation_cells,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        id,
        rules,
        registry,
    )? {
        TubeEntry::Entered => return Ok(true),
        TubeEntry::Empty => return Ok(false),
        TubeEntry::Missing => {}
    }
    if let Some(actor) = substrate.entities.get_mut(id) {
        actor.navigation.path_replay_mut().clear_live_head();
        if let Some(locomotor) = actor.locomotor.as_mut() {
            locomotor.set_step_head(None);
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
        zone_grid_slot.as_ref(),
        &*path_grid_slot,
        &*resolved_terrain,
        shared_cell_dummy,
        overlay_grid.as_ref(),
        ares_firestorm,
        triggers,
        id,
        rules,
    );
    answer?;
    //0x0075B58C: the class setter, left behind the stop's own notes (a Wasm
    //DeployAllowed deploy), so its refusal gate (0x0051AA49) reads Doing
    //after the deploy, as in gamemd.
    substrate.call_follow_ups.null_destination(id);
    Ok(true)
}

/// Walk's tube entry (`0x0075B35C..0x0075B54E`): Mark(UP)
/// (`0x0075B363`) and the raw receiver's REMOVE at the Location (vt+0xF4,
/// `0x0075B391`), the Walk head at the exit Cell's centre with Z 0
/// (`0x0075B3CA..0x0075B3D2`), the path shift
/// (`0x0075B3E0..0x0075B3EB`), then the tube, cursor 0
/// (`0x0075B3FC..0x0075B405`) and its first target ([`walk_or_hover_tube_target`]).
/// The target reads only the Location and the floor, which the Mark and
/// the raw receiver leave alone, so it is taken first.
/// Hover 51503B..5152CE shares the Mark, raw removal, path shift and
/// first XY target. Hover additionally resets Foot+558 to the exit and
/// starts its first Z from the live hovering unit.
pub(super) fn enter_walk_or_hover_tube(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<TubeEntry, String> {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return Ok(TubeEntry::Missing);
    };
    let (actor, status) = substrate
        .entities
        .get_mut_with_status(id)
        .ok_or("retired tube owner")?;
    let Some((tube_id, tube)) = movement_tube_at(&actor.position, terrain) else {
        return Ok(TubeEntry::Missing);
    };
    if tube.path_len() == 0 {
        return Ok(TubeEntry::Empty);
    }
    let head = tube_exit_centre(tube);
    let hover = actor
        .locomotor
        .as_ref()
        .is_some_and(|l| l.hover_runtime().is_some());
    let on_bridge = status.on_bridge();
    let target = walk_or_hover_tube_target(&mut actor.position, on_bridge, tube, terrain, hover)?;
    let location = ground_pose::position_world_coord(&actor.position);
    foot_mark_remove(
        playfield_bounds,
        substrate,
        interner,
        lifecycle_test_events,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        id,
        rules,
        registry,
    );
    Simulation::object_raw_receiver_at(
        &mut *substrate,
        &*path_grid_slot,
        &*resolved_terrain,
        id,
        location,
        false,
        rules.ares_form(),
    );
    {
        let actor = substrate
            .entities
            .get_mut(id)
            .ok_or("retired Walk tube owner")?;
        if let Some(locomotor) = actor.locomotor.as_mut() {
            if let Some(hover) = locomotor.hover_runtime_mut() {
                hover.set_head(Some(head));
            } else {
                locomotor.set_step_head(Some(head));
            }
        }
        let queue = actor.navigation.path_replay_mut();
        if hover {
            queue.accept(super::foot_path::coord_cell(head), 1);
        } else {
            queue.consume(1);
        }
    }
    // Unconditional, including `entered() == None` on a `u8::MAX` byte:
    // clearing a prior row is the point, and the setter's peek keeps
    // an already-`None` row wake-free. Borrow dropped first.
    substrate.entities.set_low_bridge_tube_state(
        id,
        LowBridgeTubeMovementState::entered(tube_id, target),
    );
    Ok(TubeEntry::Entered)
}

/// Drive's and Ship's Process_Track tube arm (Drive
/// `0x004B1297..0x004B148E`, Ship `0x006A095F..0x006A0B5D`), after the
/// speed prefix: a path head word of 8 (direction 8) with no selected
/// track (`+0x58` of -1, `0x004B12A8`). The owner's Mark(UP)
/// (vt+0x124(0), `0x004B12BA`) runs first, then a set HeadTo (`+0x40`)
/// clears with the track's valid byte (`+0x63`,
/// `0x004B12C0..0x004B12FF`). Then:
/// - at a live tube, HeadTo becomes the exit Cell's centre at Z 0
///   (`0x004B1352`), the path shifts (`0x004B135D..0x004B1373`), the
///   tube and cursor 0 are stored (`0x004B1380..0x004B1389`) with the
///   first target ([`track_tube_target`]), and the valid byte sets
///   (`0x004B1480`);
/// - at no tube (`0x004B1498`), the head word clears and HeadTo stays
///   null, while the Mark(UP) stands.
///
/// Either way the selector retires (`0x004B1484`, `0x004B14A3`) and
/// Process_Track returns false (`0x004B148C`, `0x004B25FC`).
///
/// Answers whether the arm ran. A Unit takes no raw REMOVE here: its
/// Mark(UP) clears the vehicle bit while `+0x6B6` holds, and the arm
/// leaves `+0x6B6` as it is for the exit's Mark(DOWN)
/// ([`Simulation::unit_tube_exit`]).
pub(crate) fn track_tube_head(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    family: TrackFamily,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return Ok(false);
    };
    let Some((actor, status)) = substrate.entities.get_mut_with_status(id) else {
        return Ok(false);
    };
    if actor
        .locomotor
        .as_ref()
        .and_then(|loco| loco.track_progress(family))
        .is_none_or(|progress| progress.turn_index() != -1)
    {
        return Ok(false);
    }
    if actor
        .navigation
        .path_replay()
        .remaining_directions()
        .first()
        != Some(&crate::util::direction::TUBE_STEP_DIRECTION)
    {
        return Ok(false);
    }
    // The target reads only the Location and the floor, which Mark(UP)
    // leaves alone, so it is taken first.
    let entry = if let Some((tube_id, tube)) = movement_tube_at(&actor.position, terrain) {
        if tube.path_len() == 0 {
            return Ok(false);
        }
        let on_bridge = status.on_bridge();
        let target = track_tube_target(&mut actor.position, on_bridge, tube, terrain)?;
        Some((tube_id, tube_exit_centre(tube), target))
    } else {
        None
    };
    foot_mark_remove(
        playfield_bounds,
        substrate,
        interner,
        lifecycle_test_events,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        id,
        rules,
        registry,
    );
    let entered;
    {
        let actor = substrate
            .entities
            .get_mut(id)
            .ok_or("retired Drive tube owner")?;
        let locomotor = actor
            .locomotor
            .as_mut()
            .ok_or("Drive tube entry lost its locomotor")?;
        if locomotor.track_head(family).is_some() {
            locomotor.store_track_head(family, None);
            locomotor.store_track_valid(family, false);
        }
        let mut progress = locomotor
            .track_progress(family)
            .ok_or("Drive tube entry lost its track state")?;
        // The tube state is stored after the locomotor's writes, which borrow
        // the same object; nothing between them reads it.
        entered = match entry {
            Some((tube_id, head, target)) => {
                locomotor.store_track_head(family, Some(head));
                actor.navigation.path_replay_mut().consume(1);
                locomotor.store_track_valid(family, true);
                Some(LowBridgeTubeMovementState::entered(tube_id, target))
            }
            None => {
                actor.navigation.path_replay_mut().clear_live_head();
                None
            }
        };
        progress.retire_selector();
        locomotor.store_track_progress(family, progress);
    }
    if let Some(state) = entered {
        substrate.entities.set_low_bridge_tube_state(id, state);
    }
    Ok(true)
}

/// What one tube step did ([`tick_active_tube_object`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TubeTurn {
    /// The object holds no tube.
    Inactive,
    /// The object moved along its tube.
    Moved,
    /// A Unit at its tube's end found the exit Cell taken: the blocked exit
    /// [`Simulation::tube_object_turn`] runs.
    Blocked,
    /// A Unit stands at its tube's end with the exit Cell free
    /// ([`Simulation::unit_tube_exit`]).
    UnitExit,
    /// An infantryman stands at its tube's end: admitted
    /// ([`infantry_tube_exit_admission`]), its exit is
    /// [`Simulation::infantry_tube_exit`], otherwise the blocked one.
    InfantryExit,
}

/// One step of an active Unit/Infantry TubeMovement. The exits that read the
/// whole Simulation are left to [`Simulation::tube_object_turn`].
fn tick_active_tube_object(
    entities: &mut EntityStore,
    entity_id: u64,
    terrain: &ResolvedTerrainGrid,
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> TubeTurn {
    // Gated, by value, read before the entity borrow.
    let Some(mut state) = entities.active_tube(entity_id) else {
        return TubeTurn::Inactive;
    };
    let Some((entity, status)) = entities.get_with_status(entity_id) else {
        return TubeTurn::Inactive;
    };
    let Some(tube) = terrain.tube(state.tube_id()) else {
        return TubeTurn::Moved;
    };
    let category = entity.category();
    let speed = interner
        .object_type(entity.type_ref(), rules)
        .map_or(0, |object| {
            crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed)
        });
    let budget = if category.is_unit() {
        speed.wrapping_mul(3) / 2
    } else {
        speed
    };
    let z_step = live_z_step(terrain, tube).unwrap_or(0);

    if usize::from(state.cursor()) >= tube.path_len() {
        return tube_end(entity, occupancy, terrain_objects);
    }

    // 0x00735A2F..0x00735A47: GetCoords (vt+0x48) less the target (+0x568),
    // through Distance3D.
    let current = ground_pose::object_get_coords(entity, status.on_bridge(), Some(terrain));
    let target = state.target();
    let distance = distance_3d_leptons(
        [current.x, current.y, current.z],
        [target.x, target.y, target.z],
    );
    if distance > budget {
        let raw_step = tube.path_steps[usize::from(state.cursor())];
        let next = advance_amount(current, target, budget, raw_step, z_step);
        ground_pose::foot_set_location(entities, entity_id, next, rules, interner);
        return TubeTurn::Moved;
    }

    state.advance_cursor();
    entities.set_low_bridge_tube_state(entity_id, Some(state));
    ground_pose::foot_set_location(entities, entity_id, target, rules, interner);
    if usize::from(state.cursor()) >= tube.path_len() {
        return entities.get(entity_id).map_or(TubeTurn::Moved, |entity| {
            tube_end(entity, occupancy, terrain_objects)
        });
    }

    let next_raw = tube.path_steps[usize::from(state.cursor())];
    let (dx, dy) = crate::util::direction::cell_delta_unchecked((next_raw & 7) as u8);
    let old_target = state.target();
    state.shift_target(dx, dy, z_step);
    let leftover = budget.wrapping_sub(distance);
    let next = advance_amount(old_target, state.target(), leftover, next_raw, z_step);
    entities.set_low_bridge_tube_state(entity_id, Some(state));
    ground_pose::foot_set_location(entities, entity_id, next, rules, interner);
    TubeTurn::Moved
}

/// The tube's end (Unit `0x00735E36`, Infantry `0x0051B798`). An
/// infantryman's exit asks its Cell first ([`infantry_tube_exit_admission`]).
/// A Unit's is [`Simulation::unit_tube_exit`] unless any object on the ground
/// list (`+0xE4`) of the Cell holding the Location blocks it
/// (`0x00735E5F..0x00735E6E`): then it takes the blocked exit
/// [`Simulation::tube_object_turn`] runs.
fn tube_end(
    entity: &GameEntity,
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
) -> TubeTurn {
    if entity.category().is_infantry() {
        return TubeTurn::InfantryExit;
    }
    // Trees block release even though only mobile occupants can scatter.
    let cell = (entity.position.rx(), entity.position.ry());
    if crate::sim::world::first_ground_cell_object(occupancy, terrain_objects, cell).is_some() {
        TubeTurn::Blocked
    } else {
        TubeTurn::UnitExit
    }
}

/// An infantryman's tube exit its Cell admits
/// ([`infantry_tube_exit_admission`]): the Location and the Cell holding it,
/// as the admission read them.
#[derive(Debug, Clone, Copy)]
struct AdmittedTubeExit {
    location: DriveCoord,
    at: (u16, u16),
}

/// The admission of `InfantryClass` TubeMovement's exit
/// (`0x0051B798..0x0051BAA8`), once the last step put the infantryman at its
/// target: it asks its own `Can_Enter_Cell` (`+0x1AC`) at the Cell holding
/// its Location (`0x0051B7BE`), with direction -1, height 0, no previous cell
/// and mode 1 (`0x0051B7C3..0x0051B7D8`).
///
/// Answers the admitted exit, which [`Simulation::infantry_tube_exit`]
/// takes. Refused (`None`), [`Simulation::tube_object_turn`] runs the blocked
/// exit: it scatters the stationary Units and Infantry there, sets the
/// infantryman's speed to 0 and it stays in the tube. It draws no RNG and
/// takes every owner shared; its canonical cell queries stamp the shared
/// off-map Dummy on a miss, as every `Get_CellClass` port does.
fn infantry_tube_exit_admission(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    rules: &RuleSet,
) -> Result<Option<AdmittedTubeExit>, String> {
    let terrain = resolved_terrain.ok_or("Infantry tube exit requires map cells")?;
    let actor = substrate.entities.get(id).ok_or("retired tube mover")?;
    let location = ground_pose::position_world_coord(&actor.position);
    let at = (actor.position.rx(), actor.position.ry());
    let cell = NativeCellQuery::canonical(terrain).lookup_world(location.x, location.y);
    let args = InfantryEntryArgs {
        direction: -1,
        height: 0,
        previous_cell: None,
    };
    if crate::sim::world::entry_reads(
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
        rules,
    )
    .foot_can_enter(id, cell, args)?
        != 0
    {
        return Ok(None);
    }
    Ok(Some(AdmittedTubeExit { location, at }))
}

/// What one active tube object turn did ([`Simulation::tube_object_turn`]).
#[derive(Debug, Default)]
pub(crate) struct TubeObjectTurn {
    pub(crate) movement: MovementTickStats,
    pub(crate) bridge_state_changed: bool,
    /// The exit ran `Per_Cell_Process(2)`.
    pub(crate) per_cell_ran: bool,
}

impl Simulation {
    /// The TubeMovement the class AI runs in place of the rest of its turn
    /// while the object holds a tube (`+0x684`): `UnitClass` `0x007359F0`
    /// (called at `0x007363B0`) and `InfantryClass` `0x0051B350` (called at
    /// `0x0051BAC2`). It takes a step along the tube, or at its end the exit,
    /// which runs Per_Cell_Process(2) (Unit `0x0073603F`, before its speed and
    /// facing; Infantry `0x0051BA9B`, last). No locomotor Process runs: one
    /// the exit calls (the Infantry self-Scatter's, `0x0051D478`) is the
    /// locomotor's alone and reads no tube.
    ///
    /// An infantryman's exit asks its Cell first
    /// ([`infantry_tube_exit_admission`]). One its Cell refuses, and a Unit's
    /// whose Cell is taken ([`tube_end`]), is the blocked exit, whose
    /// Scatters this function makes.
    ///
    /// The owed destination setter ([`crate::sim::movement::track_path::complete_pending_order`])
    /// runs first, as at a Process entry.
    pub(crate) fn tube_object_turn(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<TubeObjectTurn, FrameAdvanceError> {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::MOVEMENT);
        let mut turn = TubeObjectTurn::default();
        complete_pending_order(
            &mut self.substrate.entities,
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
        );
        self.apply_call_follow_ups(rules, effects);
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return Ok(turn);
        };
        let step = tick_active_tube_object(
            &mut self.substrate.entities,
            id,
            terrain,
            &self.substrate.occupancy,
            &self.terrain_objects,
            rules,
            &self.interner,
        );
        let exit = 'exit: {
            let admitted = match step {
                TubeTurn::Inactive => return Ok(turn),
                TubeTurn::Moved => break 'exit Ok(false),
                TubeTurn::UnitExit => {
                    break 'exit self.unit_tube_exit(id, rules, registry, effects);
                }
                TubeTurn::Blocked => None,
                TubeTurn::InfantryExit => match infantry_tube_exit_admission(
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
                    rules,
                ) {
                    Ok(admitted) => admitted,
                    Err(cause) => break 'exit Err(cause),
                },
            };
            if let Some(admitted) = admitted {
                break 'exit self.infantry_tube_exit(id, admitted, rules, registry, effects);
            }
            // A tube exit its Cell refuses. Each Unit or Infantry on the ground list (`+0xE4`)
            // of the Cell holding the Location whose locomotor is not moving
            // ([`tube_exit_scatters`]) takes `Scatter(null, 1, 1)`: the list is copied first
            // and each copy tested as the loop reaches it (Unit `0x00735E74..0x00735F62`,
            // Infantry `0x0051B7E6..0x0051B8F4`). A Scatter error ends the exit there. Then the
            // object's speed becomes 0 (Unit `0x00735F6A`, Infantry `0x0051B8FC`) and it stays
            // in the tube, to try again on its next turn. The exit answers whether an Infantry
            // Scatter's immediate Process changed bridge state.
            let occupants = self
                .substrate
                .entities
                .get(id)
                .and_then(|actor| {
                    self.substrate
                        .occupancy
                        .get(actor.position.rx(), actor.position.ry())
                })
                .map_or_else(Vec::new, |cell| cell.snapshot_layer(MovementLayer::Ground));
            let mut bridge_state_changed = false;
            for blocker in occupants {
                if self
                    .substrate
                    .entities
                    .get(blocker)
                    .is_some_and(tube_exit_scatters)
                {
                    match self.scatter(
                        blocker,
                        None,
                        ScatterFlags::new(true, true),
                        rules,
                        registry,
                        effects,
                    ) {
                        Ok(changed) => bridge_state_changed |= changed,
                        Err(cause) => break 'exit Err(cause),
                    }
                }
            }
            stop_blocked_mover(&mut self.substrate.entities, id);
            Ok(bridge_state_changed)
        };
        turn.movement.movers_total = 1;
        turn.bridge_state_changed = exit.map_err(|cause| {
            FrameAdvanceError::new(self.session.tick(), self.session.binary_frame(), id, cause)
        })?;
        // Only a completed exit leaves the tube, and each runs its
        // Per_Cell_Process(2).
        turn.per_cell_ran = self.substrate.entities.get(id).is_some()
            && self.substrate.entities.active_tube(id).is_none();
        // Infantry51BACD/Unit7363BB call the same virtual+4A0(0) after the
        // tube leaf; this early-return path bypasses common Techno AI.
        update_techno_discovery_from_shroud(
            &mut self.substrate.entities,
            &self.session,
            &self.fog,
            self.map.resolved_terrain.as_ref(),
            id,
        );
        Ok(turn)
    }

    /// `UnitClass` TubeMovement's exit (`0x00735FA1..0x007360AA`), once the
    /// last step put the unit at its target and the Cell holding its
    /// Location has an empty ground list ([`tube_end`]). SetLocation
    /// (vt+0x1B4, `0x00735FEC`) puts it at the exit Cell's centre at the
    /// target's Z (`+0x570`), it leaves the tube (`+0x684 = -1`,
    /// `0x00735FF8`), and Mark(DOWN) lists it (`0x00735FFF`). A NavCom
    /// naming that Cell scatters the unit itself (`Scatter(null, 1, 1)`,
    /// `0x00736005..0x00736028`: EBX still holds the Cell from
    /// `0x00735E64`). Then it latches `+0x68B` (`0x00736038`), runs
    /// Per_Cell_Process(2) (`0x0073603F`), takes speed 1 (`0x0073604F`) and
    /// faces along the exit Cell's tube (`0x00736055..0x007360A5`). Without
    /// rules no Scatter admits, so none runs.
    ///
    /// Mark(DOWN) writes the raw vehicle bit while `+0x6B6` holds: the Drive
    /// entry left it as it was ([`track_tube_head`]).
    ///
    /// Answers whether Per_Cell_Process changed bridge state.
    fn unit_tube_exit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let terrain = self
            .map
            .resolved_terrain
            .as_ref()
            .ok_or("Unit tube exit requires map cells")?;
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired tube mover")?;
        // Raw read: the exit must see rows above the signed-byte gate.
        let state = self
            .substrate
            .entities
            .low_bridge_tube_state(id)
            .ok_or("Unit tube exit without a tube")?;
        let tube = terrain
            .tube(state.tube_id())
            .ok_or("Unit tube exit lost its tube")?;
        let at = (actor.position.rx(), actor.position.ry());
        let exit = DriveCoord::cell(tube.exit.0, tube.exit.1, state.target().z);
        let level = {
            let cells = NativeCellQuery::canonical(terrain);
            cells.ground_fields(cells.lookup_world(exit.x, exit.y)).0
        };
        self.foot_set_location_marked(id, exit, rules, registry);
        if let Some((actor, status)) = self.substrate.entities.get_mut_with_status(id) {
            // VERA's level cache follows the Location.
            let on_bridge = status.on_bridge();
            actor.position.store_cell_level(level, on_bridge);
        }
        self.substrate
            .entities
            .set_low_bridge_tube_state(id, None);
        self.foot_mark_put(id, rules, registry);
        let navcom_names_cell = self.substrate.entities.get(id).is_some_and(|actor| {
            matches!(actor.navigation.nav_com(), Some(NavTargetRef::Cell { rx, ry }) if (rx, ry) == at)
        });
        if navcom_names_cell {
            self.scatter(
                id,
                None,
                ScatterFlags::new(true, true),
                rules,
                registry,
                effects,
            )?;
        }
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.seldom.runtime_bridge_transition.latch();
        }
        let bridge_state_changed = self
            .per_cell_process(id, PerCellReason::Arrival, rules, registry, effects)
            .map_err(|error| error.cause)?;
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.foot_speed.set_speed_fraction(SIM_ONE);
        }
        if let Some(terrain) = self.map.resolved_terrain.as_ref() {
            update_unit_final_facing(
                &mut self.substrate.entities,
                id,
                terrain,
                self.session.binary_frame(),
            );
        }
        Ok(bridge_state_changed)
    }

    /// `InfantryClass` TubeMovement's exit (`0x0051B798..0x0051BAA8`), once
    /// the last step put the infantryman at its target and the Cell holding
    /// its Location admitted it ([`infantry_tube_exit_admission`]).
    /// PlaceInfantryInCell (`0x00481180`, `0x0051B967`) picks a spot on the
    /// Cell's ground plane, and SetLocation (`0x0051B99C`) puts it there at
    /// the floor (`0x00578080`, `0x0051B98A`). Then come the locomotor's
    /// Force_Immediate_Destination(null) (`0x0051B9F4`) and
    /// Stop_Movement_Animation (`0x0051BA16`), Mark(DOWN) (`0x0051BA22`) and
    /// the raw receiver (vt+0xF0, `0x0051BA45`). A NavCom naming the Cell
    /// scatters the infantryman itself (`0x0051BA4B..0x0051BA6F`); otherwise
    /// its speed becomes 1 (`0x0051BA81`). Last, it leaves the tube
    /// (`+0x684 = -1`, `0x0051BA8D`), latches `+0x68B` (`0x0051BA94`) and
    /// runs Per_Cell_Process(2) (`0x0051BA9B`).
    ///
    /// The exit does not test PlaceInfantryInCell's answer. Without a spot
    /// it answers the zeroed coordinate at `0x0089E778` (`0x004812EC`,
    /// `0x004813CC`; zeroed by `0x0047B300`), so the infantryman goes to the
    /// floor at (0, 0). That needs an occupant the `+0x1AC` admits but the
    /// placement refuses, such as a vehicle the infantryman is entering.
    ///
    /// The Walk head the entry stored at the exit Cell's centre
    /// ([`enter_walk_or_hover_tube`]) is what Force_Immediate_Destination(null)
    /// releases: FindSubCellDest clears that spot's raw bit (`0x0075C2A0`).
    ///
    /// Answers whether its Scatter's immediate Process or Per_Cell_Process
    /// changed bridge state.
    fn infantry_tube_exit(
        &mut self,
        id: u64,
        admitted: AdmittedTubeExit,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let AdmittedTubeExit { location, at } = admitted;
        let out = Self::place_infantry_in_ground_cell(
            &self.interner,
            &mut self.scenario_rng,
            &self.substrate,
            &self.map.resolved_terrain,
            rules,
            location,
        )
        .map_or(DriveCoord { x: 0, y: 0, z: 0 }, |spot| {
            walk_head::selected_head(location, spot, 0, false)
        });
        let (exit, level) = {
            let cells = NativeCellQuery::canonical(
                self.map
                    .resolved_terrain
                    .as_ref()
                    .ok_or("Infantry tube exit requires map cells")?,
            );
            let exit = DriveCoord {
                z: ground_pose::query_ground_height(&cells, out)?,
                ..out
            };
            (
                exit,
                cells.ground_fields(cells.lookup_world(exit.x, exit.y)).0,
            )
        };
        ground_pose::foot_set_location(
            &mut self.substrate.entities,
            id,
            exit,
            rules,
            &self.interner,
        );
        if let Some((actor, status)) = self.substrate.entities.get_mut_with_status(id) {
            // VERA's spot and level caches follow the Location: the spot is
            // the one the raw receiver reads from it.
            actor
                .seldom
                .sub_cell
                .hold(cell_kernel::infantry_preferred_spot(
                    cell_kernel::CellQueryPoint {
                        x: exit.x,
                        y: exit.y,
                    },
                ));
            let on_bridge = status.on_bridge();
            actor.position.store_cell_level(level, on_bridge);
        }
        let forced = foot_force_immediate_destination(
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
            None,
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, effects);
        forced?;
        if let Some(locomotor) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|actor| actor.locomotor.as_mut())
        {
            locomotor.stop_movement_animation();
        }
        self.foot_mark_put(id, rules, registry);
        if let Some(actor) = self.substrate.entities.get(id) {
            let location = ground_pose::position_world_coord(&actor.position);
            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                id,
                location,
                true,
                rules.ares_form(),
            );
        }

        let navcom_names_cell = self.substrate.entities.get(id).is_some_and(|actor| {
            matches!(actor.navigation.nav_com(), Some(NavTargetRef::Cell { rx, ry }) if (rx, ry) == at)
        });
        let mut bridge_state_changed = false;
        if navcom_names_cell {
            bridge_state_changed = self.scatter(
                id,
                None,
                ScatterFlags::new(true, true),
                rules,
                registry,
                effects,
            )?;
        } else if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.foot_speed.set_speed_fraction(SIM_ONE);
        }
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.seldom.runtime_bridge_transition.latch();
        }
        self.substrate
            .entities
            .set_low_bridge_tube_state(id, None);
        bridge_state_changed |= self
            .per_cell_process(id, PerCellReason::Arrival, rules, registry, effects)
            .map_err(|error| error.cause)?;
        Ok(bridge_state_changed)
    }
}

/// Whether a blocked tube exit scatters `blocker`: a Unit or Infantry
/// (`WhatAmI` 1 or 0xF) whose locomotor is not moving (ILocomotion +0x10).
/// Unit `0x00735EF9..0x00735F31`, Infantry `0x0051B88E..0x0051B8C6`. A Foot
/// without a locomotor raises a COM error natively (`0x00735F19`); here it is
/// skipped.
fn tube_exit_scatters(blocker: &GameEntity) -> bool {
    matches!(
        blocker.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) && blocker.locomotor.is_some()
        && super::motion_query::is_moving(blocker) != Some(true)
}

/// The blocked exit's speed 0 (Unit `0x00735F6A`, Infantry `0x0051B8FC`):
/// vt+0x544 is `FootClass::SetSpeedFraction` (`0x004D3710`) for both, which
/// writes the Foot's applied fraction alone.
fn stop_blocked_mover(entities: &mut EntityStore, entity_id: u64) {
    if let Some(entity) = entities.get_mut(entity_id) {
        entity.foot_speed.set_speed_fraction(SIM_ZERO);
    }
}

/// `UnitClass::TubeMovement` (`0x007359F0`)'s exit facing (`0x00736055..0x007360A5`):
/// GetTubeAtCell (`0x00484F20`) at the exit Cell, then its direction (`+0x2C`).
fn update_unit_final_facing(
    entities: &mut EntityStore,
    entity_id: u64,
    terrain: &ResolvedTerrainGrid,
    native_frame: u32,
) {
    let Some((entity, body_facing)) = entities.get_mut_with_body_facing(entity_id) else {
        return;
    };
    let Some(tube) = terrain
        .cell(entity.position.rx(), entity.position.ry())
        .and_then(|cell| cell.tube_index)
        .and_then(|tube_id| terrain.tube(tube_id))
    else {
        return;
    };
    let q32 = tube.direction.wrapping_shl(13).wrapping_sub(0x6001) & 0xffff_e000_u32 as i32;
    body_facing.snap(q32 as u16, native_frame);
}

fn live_z_step(terrain: &ResolvedTerrainGrid, tube: &TubeFact) -> Option<i32> {
    let count = i32::try_from(tube.path_len()).ok()?;
    if count == 0 {
        return None;
    }
    let entry = floor_at_cell_center(terrain, tube.entry)?;
    let exit = floor_at_cell_center(terrain, tube.exit)?;
    Some(exit.wrapping_sub(entry) / count)
}

/// The floor height (`0x00578080`) at a cell's centre, as the live Z step
/// reads it at the tube's entry and exit (`0x00735B05`, `0x00735B16`).
fn floor_at_cell_center(terrain: &ResolvedTerrainGrid, cell: (u16, u16)) -> Option<i32> {
    let center = DriveCoord::cell(cell.0, cell.1, 0);
    ground_pose::ground_surface_z_at([center.x, center.y], false, Some(terrain), None)
}

fn advance_amount(
    base: DriveCoord,
    target: DriveCoord,
    amount: i32,
    raw_step: i32,
    z_step: i32,
) -> DriveCoord {
    let facing = crate::util::direction_tables::facing16_from_delta(
        target.x.wrapping_sub(base.x),
        target.y.wrapping_sub(base.y),
    );
    // `0x00735C53..0x00735CC0` (and `0x00735D56..0x00735DC1`) are the Walk
    // step's instructions (`0x0075C067..0x0075C0CB`): the stored radians of
    // the facing word, `SinFromTable`/`CosFromTable`, times the amount, added
    // to the coordinate and cut by ftol.
    let [x, y] = crate::util::native_trig::facing_step_world_xy([base.x, base.y], facing, amount);
    let amount_x87 = X87Chop53::load_i32(amount);

    let nominal_bits = if raw_step & 1 == 0 {
        256.0_f64.to_bits()
    } else {
        0x4076_a09e_667f_3bcd
    };
    let nominal = X87Chop53::load_f64(NativeF64Bits::from_bits(nominal_bits))
        .expect("nominal tube segment length is finite");
    let ratio = X87Chop53::div(amount_x87, nominal).expect("nominal length is nonzero");
    let z_delta = X87Chop53::mul(ratio, X87Chop53::load_i32(z_step));
    let z = X87Chop53::ftol_i64(X87Chop53::add(X87Chop53::load_i32(base.z), z_delta))
        .expect("tube Z fits i32") as i32;
    DriveCoord { x, y, z }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::map::tube_facts::TubeSource;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::occupancy::VEHICLE_OCCUPATION_BIT;

    fn flat_cell(rx: u16, ry: u16, tube_index: Option<TubeId>) -> ResolvedTerrainCell {
        ResolvedTerrainCell {
            tube_index,
            ..crate::map::resolved_terrain::test_loader_clear_cell(rx, ry)
        }
    }

    fn explicit_terrain(path: Vec<i32>) -> ResolvedTerrainGrid {
        let exit = path.len() as u16;
        tube_terrain(path, exit)
    }

    /// Four clear cells in a row. The tube enters at (0, 0), follows `path`
    /// and records its exit at (`exit`, 0).
    fn tube_terrain(path: Vec<i32>, exit: u16) -> ResolvedTerrainGrid {
        let mut cells = Vec::new();
        for x in 0..=3 {
            cells.push(flat_cell(x, 0, (x == 0).then_some(TubeId(0))));
        }
        ResolvedTerrainGrid::from_cells_with_tubes(
            4,
            1,
            cells,
            vec![TubeFact {
                entry: (0, 0),
                exit: (exit, 0),
                direction: 2,
                path_steps: path,
                source: TubeSource::ExplicitMap,
            }],
        )
    }

    fn unit(id: u64) -> (GameEntity, crate::sim::entity_store::HotRow) {
        unit_of(id, "MTNK")
    }

    fn unit_of(id: u64, kind: &str) -> (GameEntity, crate::sim::entity_store::HotRow) {
        let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
            id,
            0,
            0,
            0,
            0,
            crate::sim::intern::test_intern("Americans"),
            Health::new(100),
            crate::sim::intern::test_intern(kind),
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        entity.locomotor = Some(LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        ));
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .ensure_installed_track_state();
        (entity, hot)
    }

    /// One walking infantryman (id 1, `Americans` `E1`) at the end of
    /// [`explicit_terrain`]'s two-step tube: at in-cell (64, 192) of the
    /// exit (2, 0), on Clear ground with a Foot speed row, its movement
    /// animation running and its Walk head where the entry put it.
    fn infantry_at_tube_end() -> (Simulation, RuleSet) {
        use crate::rules::ini_parser::IniFile;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=APC\n[AircraftTypes]\n[BuildingTypes]\n\
             [E1]\nStrength=100\nSpeed=4\n[APC]\nStrength=100\nSpeed=4\n",
        ))
        .expect("rules");
        let mut terrain = explicit_terrain(vec![2, 2]);
        for x in 0..=3 {
            terrain.cell_mut_for_test(x, 0).unwrap().speed_costs.foot =
                Some(crate::util::native_x87::NativeF32Bits::ONE);
        }
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let kind = sim.interner.intern("E1");
        let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            2,
            0,
            0,
            0,
            owner,
            Health::new(100),
            kind,
            EntityCategory::Infantry,
            0,
            5,
            true,
        );
        let spot = DriveCoord {
            x: 2 * 256 + 64,
            y: 192,
            z: 0,
        };
        entity.position.put_location(spot);
        let mut walk = crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Walk,
        );
        walk.set_step_head(Some(spot));
        walk.begin_walk_motion();
        // The Walk entry's head: the exit Cell's centre at Z 0.
        walk.set_step_head(Some(DriveCoord::cell(2, 0, 0)));
        entity.locomotor = Some(walk);
        sim.substrate.entities.insert_pair((entity, hot));
        sim.substrate
            .entities
            .set_low_bridge_tube_state(1, Some(LowBridgeTubeMovementState::for_test(
                TubeId(0),
                2,
                spot,
            )));
        let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(false);
        sim.map.resolved_terrain = Some(terrain);
        (sim, rules)
    }

    /// Infantry leaves a tube at the spot PlaceInfantryInCell picks
    /// (`0x0051B967`), at the floor there (`0x00578080` at `0x0051B98A`),
    /// through SetLocation (`0x0051B99C`). Its movement animation stops
    /// (`0x0051BA16`), Mark(DOWN) lists it (`0x0051BA22`), the raw receiver
    /// marks its spot (`0x0051BA45`), its speed becomes 1 (`0x0051BA81`),
    /// it latches `+0x68B` (`0x0051BA94`) and runs Per_Cell_Process(2)
    /// (`0x0051BA9B`), whose Techno tail promotes it into the playfield
    /// (`0x006F511A`).
    /// The floor is native's: `tools/ramp_height_vectors.json`
    /// `ramp_1_sub_64_192` (level 0, ramp 1, sub-cell (64, 192)) is 26.
    /// The rider is bound past the exit, so that arrival's idle entry
    /// (`0x0051A88B`) leaves him alone.
    #[test]
    fn infantry_leaves_a_tube_at_the_floor_of_its_spot() {
        let (mut sim, rules) = infantry_at_tube_end();
        sim.set_playfield_bounds_for_test(Some(crate::sim::arena_fixture::OPEN_PLAYFIELD));
        let (rider, rider_status) = sim.substrate.entities.get_mut_with_status_for_test(1).unwrap();
        rider_status.set_in_playfield_for_test(false);
        rider
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(3, 0)));
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(2, 0)
            .unwrap()
            .slope_type = 1;
        let turn = sim
            .tube_object_turn(1, &rules, None, &mut FrameEffects::default())
            .expect("tube turn");
        assert!(turn.per_cell_ran);
        assert_eq!(turn.movement.movers_total, 1);
        let (owner, owner_status) = sim.substrate.entities.get_with_status(1).unwrap();
        assert!(sim.substrate.entities.low_bridge_tube_state(1).is_none());
        assert_eq!(
            owner.locomotor.as_ref().unwrap().walk_animation_moving(),
            Some(false)
        );
        assert_eq!(owner.sub_cell(), Some(3));
        assert_eq!(
            ground_pose::position_world_coord(&owner.position),
            DriveCoord {
                x: 2 * 256 + 64,
                y: 192,
                z: 26
            }
        );
        assert!(owner_status.cell_marked());
        assert!(sim.substrate.occupancy.contains_entity(2, 0, 1));
        assert_eq!(
            sim.substrate.raw_cell_occupation.bits_at(
                crate::sim::occupancy::RawCellKey::Real(2, 0),
                MovementLayer::Ground
            ),
            1 << 3
        );
        assert_eq!(owner.foot_speed.applied_fraction(), SIM_ONE);
        assert!(owner.seldom.runtime_bridge_transition.pending_mismatch());
        assert!(owner_status.in_playfield());
    }

    /// The infantryman of [`infantry_at_tube_end`], moved to spot 3 of cell
    /// `(rx, 0)` before any tube, listed with its raw spot marked, walking
    /// east to cell (3, 0) with the path `[8, 2]`: a tube word, then a step.
    fn infantry_walking_into(rx: u16) -> (Simulation, RuleSet) {
        let (mut sim, rules) = infantry_at_tube_end();
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let spot = DriveCoord {
            x: i32::from(rx) * 256 + 64,
            y: 192,
            z: 0,
        };
        sim.substrate.entities.set_low_bridge_tube_state(1, None);
        let infantry = sim.substrate.entities.get_mut(1).unwrap();
        infantry.locomotor.as_mut().unwrap().set_step_head(None);
        infantry.position.put_location(spot);
        infantry.set_sub_cell_for_test(Some(3));
        infantry.navigation.set_path_replay_for_test(
            crate::sim::components::FootPathQueue::for_test(vec![8, 2], 0, Some((0, 0))),
        );
        infantry
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 3, ry: 0 }));
        infantry
            .locomotor
            .as_mut()
            .unwrap()
            .set_walk_destination(Some(DriveCoord::cell(3, 0, 0)));
        sim.add_entity_occupancy(1);
        Simulation::object_raw_receiver_at(
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            1,
            spot,
            true,
            rules.ares_form(),
        );
        (sim, rules)
    }

    /// The Walk head the entry stores at the exit Cell's centre
    /// (`0x0075B3CA..0x0075B3D2`) is the one the exit's
    /// Force_Immediate_Destination(null) releases (`0x0051B9F4`): its
    /// FindSubCellDest clears that spot's raw bit (`0x0075C2A0`), here a
    /// friend's. The infantryman walks in, along the tube and out at the
    /// spot PlaceInfantryInCell picks.
    #[test]
    fn the_exit_releases_the_head_the_entry_stored() {
        let (mut sim, rules) = infantry_walking_into(0);
        let owner = sim.interner.intern("Americans");
        let kind = sim.interner.intern("E1");
        let (mut friend, hot) = GameEntity::new_at_frame_zero_for_test(
            2,
            2,
            0,
            0,
            0,
            owner,
            Health::new(100),
            kind,
            EntityCategory::Infantry,
            0,
            5,
            true,
        );
        let centre = DriveCoord::cell(2, 0, 0);
        friend.position.put_location(centre);
        friend.set_sub_cell_for_test(Some(0));
        friend.locomotor = Some(LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Walk,
        ));
        sim.substrate.entities.insert_pair((friend, hot));
        sim.add_entity_occupancy(2);
        Simulation::object_raw_receiver_at(
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            2,
            centre,
            true,
            rules.ares_form(),
        );
        let exit_bits = |sim: &Simulation| {
            sim.substrate.raw_cell_occupation.bits_at(
                crate::sim::occupancy::RawCellKey::Real(2, 0),
                MovementLayer::Ground,
            )
        };
        assert_eq!(exit_bits(&sim), 1);

        sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
            .expect("Walk Process");
        let mut turns = 0;
        while sim.substrate.entities.low_bridge_tube_state(1).is_some() {
            sim.tube_object_turn(1, &rules, None, &mut FrameEffects::default())
                .expect("tube turn");
            turns += 1;
            assert!(turns < 1000, "the tube's two steps end");
        }
        let infantry = sim.substrate.entities.get(1).unwrap();
        assert_eq!(infantry.sub_cell(), Some(3));
        assert_eq!(infantry.locomotor.as_ref().unwrap().step_head(), None);
        assert_eq!(exit_bits(&sim), 1 << 3, "the centre's bit is released");
    }

    /// A head of 8 at a Cell without a tube takes the out-of-range arm
    /// (`0x0075B551..0x0075B599`): the head word clears, Walk's Stop_Moving
    /// drops its destination and the class setter's null destination its
    /// NavCom. The infantryman stays where it is, listed.
    #[test]
    fn a_tube_word_without_a_tube_stops_the_infantryman() {
        let (mut sim, rules) = infantry_walking_into(1);
        sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
            .expect("Walk Process");
        let infantry = sim.substrate.entities.get(1).unwrap();
        assert!(sim.substrate.entities.low_bridge_tube_state(1).is_none());
        assert!(
            infantry
                .navigation
                .path_replay()
                .remaining_directions()
                .is_empty()
        );
        let walk = infantry.locomotor.as_ref().unwrap();
        assert_eq!(walk.step_head(), None);
        assert_eq!(walk.walk_destination(), None);
        assert_eq!(infantry.navigation.nav_com(), None);
        assert!(sim.substrate.occupancy.contains_entity(1, 0, 1));
        assert_eq!(
            ground_pose::position_world_coord(&infantry.position),
            DriveCoord {
                x: 256 + 64,
                y: 192,
                z: 0
            }
        );
    }

    /// The raw vehicle bit of cell `(rx, 0)`'s ground plane.
    fn vehicle_bits(raw_occupation: &RawCellOccupationGrid, rx: u16) -> u8 {
        raw_occupation.bits_at(
            crate::sim::occupancy::RawCellKey::Real(rx, 0),
            MovementLayer::Ground,
        ) & VEHICLE_OCCUPATION_BIT
    }

    /// [`unit_driving_on`] the two-step tube of [`explicit_terrain`].
    fn unit_driving_into(rx: u16) -> (Simulation, RuleSet) {
        unit_driving_on(rx, explicit_terrain(vec![2, 2]))
    }

    /// One Drive unit (id 1, `Americans` `APC`, mission Move) at the centre
    /// of cell `(rx, 0)` of `terrain`, listed with its raw vehicle bit, no
    /// track selected and its last head still set, driving east to cell
    /// (3, 0) with the path `[8, 2]`.
    fn unit_driving_on(rx: u16, terrain: ResolvedTerrainGrid) -> (Simulation, RuleSet) {
        use crate::rules::ini_parser::IniFile;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n0=APC\n[AircraftTypes]\n[BuildingTypes]\n\
             [APC]\nStrength=100\nSpeed=4\n",
        ))
        .expect("rules");
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let kind = sim.interner.intern("APC");
        let (mut vehicle, mut hot) = unit(1);
        vehicle.set_owner_for_test(owner);
        vehicle.set_type_ref_for_test(kind);
        hot.mission_mut_for_test().set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
            0,
        );
        vehicle.position.put_location(DriveCoord::cell(rx, 0, 0));
        vehicle.navigation.set_path_replay_for_test(
            crate::sim::components::FootPathQueue::for_test(vec![8, 2], 0, Some((rx as i16, 0))),
        );
        vehicle
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 3, ry: 0 }));
        let locomotor = vehicle.locomotor.as_mut().unwrap();
        locomotor.store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(rx, 0, 0)));
        locomotor.store_track_valid(TrackFamily::Drive, true);
        sim.substrate.entities.insert_pair((vehicle, hot));
        let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(false);
        sim.map.resolved_terrain = Some(terrain);
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        sim.add_entity_occupancy(1);
        assert!(sim.substrate.entities.status(1).unwrap().cell_marked());
        assert_ne!(vehicle_bits(&sim.substrate.raw_cell_occupation, rx), 0);
        (sim, rules)
    }

    /// Process_Track's tube arm (`0x004B1297..0x004B148E`): Mark(UP)
    /// unlists the unit and clears its raw vehicle bit (`0x004B12BA`),
    /// HeadTo becomes the exit Cell's centre at Z 0 with the valid byte set
    /// (`0x004B1352`, `0x004B1480`), the path shifts and keeps the reference
    /// cell (`0x004B1362`), the selector stays retired (`0x004B1484`), and
    /// the first target is the centre of the entry Cell's neighbour along
    /// the path (`0x004B1390..0x004B147A`): the unit stands off its Cell's
    /// centre, where Walk's target, its Location a cell on, would differ.
    /// Nothing writes `+0x6B6`, the NavCom or the destination.
    #[test]
    fn a_tube_word_takes_a_drive_unit_into_the_tube() {
        let (mut sim, rules) = unit_driving_into(0);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .position
            .put_location(DriveCoord {
                x: 60,
                y: 200,
                z: 0,
            });
        sim.substrate.entities.set_steady(1);
        assert!(sim.substrate.entities.is_steady(1));
        assert_eq!(
            track_tube_head(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &sim.interner,
                &mut sim.lifecycle_test_events,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                1,
                TrackFamily::Drive,
                &rules,
                None
            ),
            Ok(true)
        );
        assert!(!sim.substrate.entities.is_steady(1));
        let vehicle = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            sim.substrate.entities.low_bridge_tube_state(1),
            Some(LowBridgeTubeMovementState::for_test(
                TubeId(0),
                0,
                DriveCoord::cell(1, 0, 0),
            ))
        );
        let locomotor = vehicle.locomotor.as_ref().unwrap();
        assert_eq!(
            locomotor.track_head(TrackFamily::Drive),
            Some(DriveCoord::cell(2, 0, 0))
        );
        assert_eq!(locomotor.track_valid(TrackFamily::Drive), Some(true));
        assert_eq!(
            locomotor
                .track_progress(TrackFamily::Drive)
                .unwrap()
                .turn_index(),
            -1
        );
        assert!(!sim.substrate.entities.status(1).unwrap().cell_marked());
        assert!(!sim.substrate.occupancy.contains_entity(0, 0, 1));
        assert_eq!(vehicle_bits(&sim.substrate.raw_cell_occupation, 0), 0);
        assert!(sim.substrate.entities.foot_occupation_enabled(1));
        assert_eq!(vehicle.navigation.path_replay().remaining_directions(), [2]);
        assert_eq!(
            vehicle.navigation.path_replay().reference_cell(),
            Some((0, 0))
        );
        assert_eq!(
            vehicle.navigation.nav_com(),
            Some(NavTargetRef::Cell { rx: 3, ry: 0 })
        );
    }

    /// Hover ProcessMovement 51503B..5152CE consumes the tunnel word,
    /// rebases the remaining path at the exit, and measures the first step
    /// from the hovering Foot's live XYZ, including its altitude.
    #[test]
    fn hover_enters_at_its_live_altitude_and_rebases_the_path() {
        let (mut sim, rules) = unit_driving_into(0);
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        let mut loco =
            LocomotorState::for_test_kind(crate::rules::locomotor_type::LocomotorKind::Hover);
        *loco.hover_runtime_mut().unwrap() =
            crate::sim::movement::hover::HoverRuntime::moving_for_test(
                Some(DriveCoord::cell(3, 0, 0)),
                NativeF64Bits::ONE,
            );
        unit.locomotor = Some(loco);
        unit.position.put_location(DriveCoord {
            x: 60,
            y: 200,
            z: 42,
        });
        sim.hover_move_to_path_step(1, &rules, &mut FrameEffects::default())
            .unwrap();
        let unit = sim.substrate.entities.get(1).unwrap();
        let transit = sim
            .substrate
            .entities
            .low_bridge_tube_state(1)
            .expect("Hover entered the tube");
        assert_eq!(
            transit.target(),
            DriveCoord {
                x: 316,
                y: 200,
                z: 42
            }
        );
        assert_eq!(
            unit.locomotor.as_ref().unwrap().step_head(),
            Some(DriveCoord::cell(2, 0, 0))
        );
        assert_eq!(unit.navigation.path_replay().reference_cell(), Some((2, 0)));
        assert_eq!(unit.navigation.path_replay().remaining_directions(), [2]);
        assert_eq!(vehicle_bits(&sim.substrate.raw_cell_occupation, 0), 0);
    }

    /// Drive masks every authored step to its compass direction at 4B1396
    /// on entry and 735B72 on crossing a target.
    #[test]
    fn tube_movement_uses_the_low_three_bits_of_each_authored_word() {
        let (mut sim, rules) = unit_driving_on(0, explicit_terrain(vec![10, -6]));
        assert!(
            track_tube_head(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &sim.interner,
                &mut sim.lifecycle_test_events,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                1,
                TrackFamily::Drive,
                &rules,
                None
            )
            .unwrap()
        );
        let first = sim
            .substrate
            .entities
            .low_bridge_tube_state(1)
            .unwrap()
            .target();
        assert_eq!(first, DriveCoord::cell(1, 0, 0));
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        unit.position.put_location(first);
        sim.tube_object_turn(1, &rules, None, &mut FrameEffects::default())
            .unwrap();
        let state = sim.substrate.entities.low_bridge_tube_state(1).unwrap();
        assert_eq!(
            (state.cursor(), state.target()),
            (1, DriveCoord::cell(2, 0, 0))
        );
    }

    /// The unit of [`unit_driving_into`] at the end of the tube: at the exit
    /// Cell (2, 0)'s centre, unlisted, its cursor past the path, with HeadTo
    /// at that centre as the entry stored it.
    fn unit_at_tube_end() -> (Simulation, RuleSet) {
        let (mut sim, rules) = unit_driving_into(2);
        sim.remove_entity_occupancy(1);
        {
            let vehicle = sim.substrate.entities.get_mut(1).unwrap();
            vehicle.navigation.set_path_replay_for_test(
                crate::sim::components::FootPathQueue::for_test(vec![8, 2], 1, Some((0, 0))),
            );
        }
        sim.substrate
            .entities
            .set_low_bridge_tube_state(1, Some(LowBridgeTubeMovementState::for_test(
                TubeId(0),
                2,
                DriveCoord::cell(2, 0, 0),
            )));
        assert!(!sim.substrate.entities.status(1).unwrap().cell_marked());
        assert_eq!(vehicle_bits(&sim.substrate.raw_cell_occupation, 2), 0);
        (sim, rules)
    }

    /// `TechnoClass::ChangeOwner` marks a unit off its cell and back on
    /// (`0x00701674`, `0x00701691`), a unit in a tunnel too, which was on none.
    /// The 9.5.4 client leaves that one alone, whatever its tunnel's number.
    #[test]
    fn a_recorded_client_keeps_a_captured_unit_in_its_tunnel_or_not() {
        use crate::rules::cncnet_client::CncnetClient;
        use crate::rules::recording_rules::RecordingRules;
        let new = Some(CncnetClient::V9_5_4);
        for client in [None, Some(CncnetClient::V9_5_3), new] {
            for (tube, marked) in [
                (None, true),
                (Some(0), false),
                (Some(200), false),
                (Some(0), true),
            ] {
                let (mut sim, mut rules) = if marked {
                    unit_driving_into(2)
                } else {
                    unit_at_tube_end()
                };
                rules.set_recording_for_test(client.map(RecordingRules::new));
                if let Some(tube) = tube {
                    sim.substrate.entities.set_low_bridge_tube_state(
                        1,
                        Some(LowBridgeTubeMovementState::for_test(
                            TubeId(tube),
                            2,
                            DriveCoord::cell(2, 0, 0),
                        )),
                    );
                }
                sim.substrate
                    .entities
                    .cached_spatial_threat_mut_for_test(1)
                    .unwrap()
                    .withdraw();
                let russians = sim.interner.intern("Russians");
                sim.houses
                    .register(crate::sim::house_state::HouseState::new(
                        russians, 1, None, true, 0, 10,
                    ));
                sim.change_owner_with_rules(
                    1,
                    russians,
                    &rules,
                    None,
                    &mut FrameEffects::default(),
                );
                assert_eq!(sim.substrate.entities.get(1).unwrap().owner(), russians);
                let on_cell = marked || client != new;
                assert_eq!(
                    (
                        sim.substrate.entities.status(1).unwrap().cell_marked(),
                        vehicle_bits(&sim.substrate.raw_cell_occupation, 2) != 0,
                    ),
                    (on_cell, on_cell),
                    "{client:?}, tunnel {tube:?}, marked {marked}"
                );
            }
        }
    }

    /// The Unit exit (`0x00735FA1..0x007360AA`): SetLocation at the exit
    /// Cell's centre (`0x00735FEC`), Mark(DOWN) lists it with its raw
    /// vehicle bit (`0x00735FFF`; `+0x6B6` held), the `+0x68B` latch
    /// (`0x00736038`), Per_Cell_Process(2) (`0x0073603F`), whose Techno
    /// tail promotes it into the playfield (`0x006F511A`), and speed 1
    /// (`0x0073604F`). Its NavCom names another cell, so it keeps it.
    #[test]
    fn a_unit_leaves_a_tube_through_mark() {
        let (mut sim, rules) = unit_at_tube_end();
        sim.substrate
            .entities
            .status_mut_for_test(1)
            .unwrap()
            .set_in_playfield_for_test(false);
        let turn = sim
            .tube_object_turn(1, &rules, None, &mut FrameEffects::default())
            .expect("tube turn");
        assert!(turn.per_cell_ran);
        let (vehicle, vehicle_status) = sim.substrate.entities.get_with_status(1).unwrap();
        assert!(sim.substrate.entities.low_bridge_tube_state(1).is_none());
        assert_eq!(
            ground_pose::position_world_coord(&vehicle.position),
            DriveCoord::cell(2, 0, 0)
        );
        assert!(vehicle_status.cell_marked());
        assert!(sim.substrate.occupancy.contains_entity(2, 0, 1));
        assert_ne!(vehicle_bits(&sim.substrate.raw_cell_occupation, 2), 0);
        assert!(vehicle.seldom.runtime_bridge_transition.pending_mismatch());
        assert!(vehicle_status.in_playfield());
        assert_eq!(vehicle.foot_speed.applied_fraction(), SIM_ONE);
        assert_eq!(
            vehicle.navigation.nav_com(),
            Some(NavTargetRef::Cell { rx: 3, ry: 0 })
        );
    }

    #[test]
    fn a_stopped_vehicle_waits_inside_the_tube_until_the_tree_is_gone() {
        use crate::sim::terrain_object::TerrainObjectState;
        let (mut sim, rules) = unit_at_tube_end();
        let exit = (2, 0);
        let tree = TerrainObjectState::for_test(5, sim.intern("TREE01"), exit.0, exit.1);
        sim.terrain_objects.insert_constructed(tree, false);
        sim.terrain_objects.add_to_cell(5, exit);
        {
            let vehicle = sim.substrate.entities.get_mut(1).unwrap();
            vehicle.navigation.set_nav_com_for_test(None);
            vehicle.foot_speed.set_speed_fraction(SIM_ONE);
        }
        // Reach the last target on this turn, then retry from rest.
        sim.substrate
            .entities
            .set_low_bridge_tube_state(1, Some(LowBridgeTubeMovementState::for_test(
                TubeId(0),
                1,
                DriveCoord::cell(2, 0, 0),
            )));
        for _ in 0..3 {
            let turn = sim
                .tube_object_turn(1, &rules, None, &mut FrameEffects::default())
                .unwrap();
            assert!(!turn.per_cell_ran);
            let (vehicle, status) = sim.substrate.entities.get_with_status(1).unwrap();
            assert_eq!(
                sim.substrate.entities.active_tube(1).unwrap().cursor(),
                2
            );
            assert_eq!(vehicle.foot_speed.applied_fraction(), SIM_ZERO);
            assert!(!status.cell_marked());
            assert_eq!(vehicle_bits(&sim.substrate.raw_cell_occupation, 2), 0);
            assert_eq!(sim.terrain_objects.id_at(exit), Some(5));
        }

        sim.terrain_objects.detach_from_cell(5, exit);
        let turn = sim
            .tube_object_turn(1, &rules, None, &mut FrameEffects::default())
            .unwrap();
        assert!(turn.per_cell_ran);
        let (vehicle, status) = sim.substrate.entities.get_with_status(1).unwrap();
        assert!(sim.substrate.entities.active_tube(1).is_none());
        assert!(status.cell_marked());
        assert_eq!(vehicle.foot_speed.applied_fraction(), SIM_ONE);
    }

    #[test]
    fn a_deck_occupant_leaves_the_ground_exit_clear_and_infantry_check_their_own_spot() {
        use crate::sim::occupancy::CellListInsertion::PrependNonBuilding;
        let (mut sim, _) = unit_at_tube_end();
        let occupancy = &mut sim.substrate.occupancy;
        let vehicle = sim.substrate.entities.get(1).unwrap();
        occupancy.add(2, 0, 5, MovementLayer::Bridge, None, PrependNonBuilding);
        assert!(matches!(
            tube_end(vehicle, occupancy, &sim.terrain_objects),
            TubeTurn::UnitExit
        ));
        occupancy.add(2, 0, 6, MovementLayer::Ground, Some(1), PrependNonBuilding);
        assert!(matches!(
            tube_end(vehicle, occupancy, &sim.terrain_objects),
            TubeTurn::Blocked
        ));
        let (walk, _) = infantry_at_tube_end();
        let soldier = walk.substrate.entities.get(1).unwrap();
        assert!(matches!(
            tube_end(soldier, occupancy, &sim.terrain_objects),
            TubeTurn::InfantryExit
        ));
    }
}
