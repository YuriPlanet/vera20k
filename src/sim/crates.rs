//! Scenario-start crate placement — gamemd `ScenarioClass::Post_Map_Init`.
//!
//! When the lobby "Crates" option is on (stock default), the scenario clamps the
//! player count between `[CrateRules] CrateMinimum` and `CrateMaximum` and calls
//! the map's random-cell crate placer exactly that many times. Each placer call
//! first looks for a free entry in the map's 256-entry crate-slot array and
//! returns immediately — spending no draws — if there is none. Otherwise it walks
//! a bounded retry loop; every attempt draws a random X then a random Y inside
//! the active Map rectangle, snaps the result to a nearby passable cell, and
//! submits the destination to the crate-specific native Mark transaction.
//!
//! The drawn cell decides the snap movement: water uses *float*, anything else
//! uses *track*. After snapping, the destination cell independently chooses
//! `WaterCrateImg` or `WoodCrateImg` from its own land type.
//!
//! This module owns startup placement and its persistent slot/timer result.
//! The [`runtime`] submodule owns the live slot clear, the identity-specific
//! overlay removal, and the per-tick `CrateRegen` scan. [`pickup`] owns
//! `CellClass::PickupCrate @ 0x00481A00`, the pickup the movement hosts call
//! when a Foot commits to a crate cell; [`effects`] and [`speed`] own its
//! effect arms.
//!
//! [`construct_runtime_overlay`] is the runtime `OverlayClass::OverlayClass
//! @ 0x005FC380` owner; its Mark is the one port in [`crate::map::overlay_mark`].
//! Meteor landing calls it with its own selected type and scope; crate
//! validation still owns its clearing bracket.
//!
//! ## Dependency rules
//! Part of `sim/` — depends on `rules/`, `map/` grid types and other `sim/`
//! modules only. Never on render/, ui/, audio/, net/.

mod effects;
mod pickup;
mod runtime;
mod speed;
mod state;

#[cfg(test)]
pub(crate) use pickup::multiplayer_eligible_slot;
#[cfg(test)]
pub(crate) use speed::apply_speed_crate;

#[cfg(test)]
pub(crate) use effects::{Multiplier, apply_multiplier_crate};

pub(crate) use effects::CrateMultipliers;
pub(crate) use pickup::{crate_pickup_due, pickup_crate};
pub(crate) use runtime::tick_crate_regeneration;
pub(crate) use state::CrateSlotUpdates;
pub use state::{CrateAuthority, CrateSlot};

use crate::map::overlay_mark::{
    MarkCrateImages, OverlayMarkOutcome, OverlayMarkRequest, mark_overlay,
};
use crate::rules::crate_rules::CrateRules;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::cell_rect::cell_is_in_playfield_height_aware;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
pub use crate::sim::overlay_mark_host::RuntimeOverlayError;
use crate::sim::overlay_mark_host::{OverlayRecalc, SimulationMarkHost};
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_post_map::refresh_bridge_runtime_after_crate_mark;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::ObjectPlacementScope;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_grid;
use crate::sim::world::crate_slot_updates;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::map_rect;
use crate::sim::world::rebuild_dynamic_navigation;

/// Retry budget inside one placer call. Every attempt spends its two draws
/// whether or not the cell works out; after this many failures the call gives up
/// and no crate is placed.
const MAX_PLACEMENT_ATTEMPTS: u32 = 1000;

/// Outcome of one scenario-start crate pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CratePlacement {
    /// Signed attempts selected by native minimum/human/maximum comparisons.
    pub requested: i32,
    /// Accepted calls, including timed ghosts whose overlay Mark failed.
    pub accepted: u32,
    /// Accepted calls that installed a visible overlay.
    pub visible: u32,
}

/// `min(max(CrateMinimum, player_count), CrateMaximum)`.
///
/// gamemd applies the floor first and the ceiling second, so a `CrateMaximum`
/// below `CrateMinimum` wins — the clamp is not symmetric and must not be
/// rewritten as a single `clamp()` call with the arguments in rules order.
pub fn scenario_start_crate_count(rules: &CrateRules, player_count: i32) -> i32 {
    rules.maximum.min(rules.minimum.max(player_count))
}

/// The human seat count the crate clamp is applied to.
///
/// gamemd's pregame setup assigns the crate-count global straight from the value
/// it logs as "Pregame setup for N players", and the sibling `Post_Map_Init`
/// budget gate adds the AI count to that same value — so it is human seats only.
/// In a 1v3 skirmish this is 1, not 4. Passive houses (Neutral, Special) are
/// never seats.
pub fn human_player_count(houses: &Houses) -> i32 {
    i32::try_from(
        houses
            .values()
            .filter(|house| house.is_human() && !house.multiplay_passive())
            .count(),
    )
    .unwrap_or(i32::MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OneCrateResult {
    HardRejected,
    AcceptedGhost,
    AcceptedVisible,
}

/// Native allocation, Unlimbo, and Mark failures all collapse to the same
/// gameplay result after the two hard prechecks: an accepted timed ghost.
/// Production invariants select `None`; focused tests inject the other cases
/// without importing gamemd's object allocator into simulation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ForcedPostPrecheckFailure {
    #[default]
    None,
    #[cfg(any(test, feature = "test-support"))]
    Allocation,
    #[cfg(any(test, feature = "test-support"))]
    Unlimbo,
    #[cfg(any(test, feature = "test-support"))]
    Mark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AcceptedCellResult {
    Ghost,
    Visible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CrateRandomFrame {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

/// Place the scenario-start crates.
///
/// `player_count` is the lobby *human* player count. gamemd clamps a session
/// global that the pregame-setup routine assigns from the same value it logs as
/// "Pregame setup for N players", and the sibling budget gate in `Post_Map_Init`
/// adds the AI count to it separately — so it counts human seats only, not
/// human + AI. Callers pass VERA's human, non-passive house count.
///
/// ## RNG
/// Both coordinates are drawn from the scenario stream — the placer loads the
/// scenario instance pointer and adds `0x218` before each `RandomRanged` call,
/// the same member `Gather_Start_Positions` binds and the one VERA models as
/// `scenario_rng`. Failed attempts spend X then Y. A successful overlay spends
/// one additional `RandomRanged(0, 0x7fff_fffe)` draw for its crate slot timer.
pub fn place_scenario_start_crates(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    player_count: i32,
) -> Result<CratePlacement, RuntimeOverlayError> {
    place_scenario_start_crates_with_failure(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &sim.debug_tools,
        &mut sim.object_placement_scope,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.load_objects,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.lighting_sources,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &mut sim.map,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        overlay_registry,
        player_count,
        ForcedPostPrecheckFailure::None,
    )
}

fn place_scenario_start_crates_with_failure(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    player_count: i32,
    forced_failure: ForcedPostPrecheckFailure,
) -> Result<CratePlacement, RuntimeOverlayError> {
    if !session.game_options().crates {
        return Ok(CratePlacement {
            requested: 0,
            accepted: 0,
            visible: 0,
        });
    }
    let requested = scenario_start_crate_count(&rules.crate_rules, player_count);
    if requested <= 0 {
        return Ok(CratePlacement {
            requested,
            accepted: 0,
            visible: 0,
        });
    }

    let mut accepted = 0u32;
    let mut visible = 0u32;
    for _ in 0..requested {
        match place_one_random_crate(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            native_unique_ids_slot,
            load_objects,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            rules,
            overlay_registry,
            forced_failure,
        )? {
            OneCrateResult::HardRejected => {}
            OneCrateResult::AcceptedGhost => accepted = accepted.wrapping_add(1),
            OneCrateResult::AcceptedVisible => {
                accepted = accepted.wrapping_add(1);
                visible = visible.wrapping_add(1);
            }
        }
    }
    if visible != 0 {
        // Post_Map_Init publishes navigation before crate placement. Native
        // Mark mutates live CellClass land/zone/bridge state synchronously;
        // refresh Rust's derived bridge and path projections once after the
        // ordered crate batch, without introducing another RNG boundary.
        refresh_bridge_runtime_after_crate_mark(
            playfield_bounds,
            playfield_size_height,
            map.resolved_terrain.as_ref(),
            &mut map.bridge_state,
        );
        let _ = rebuild_dynamic_navigation(
            playfield_bounds,
            &substrate.entities,
            &*interner,
            &mut map.zone_grid,
            &mut map.path_grid,
            &mut map.structure_navigation_cells,
            map.resolved_terrain.as_ref(),
            map.bridge_state.as_ref(),
            map.overlay_grid.as_ref(),
            rules,
        );
    }
    log::info!(
        "Scenario-start crates: requested {requested}, accepted {accepted}, visible {visible}"
    );
    Ok(CratePlacement {
        requested,
        accepted,
        visible,
    })
}

/// Native water-vs-land classification, evaluated independently at the drawn
/// cell for movement and at the snapped destination for image selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CrateSurface {
    Land,
    Water,
}

/// One `MapClass__PlaceCrateAtRandomCell @ 0x0056BD40` call.
fn place_one_random_crate(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    forced_failure: ForcedPostPrecheckFailure,
) -> Result<OneCrateResult, RuntimeOverlayError> {
    let Some(slot_index) = map.crate_authority.first_empty_index() else {
        // The native full-table return precedes every random draw.
        return Ok(OneCrateResult::HardRejected);
    };
    let Some(frame) = crate_random_frame(playfield_bounds, playfield_size_height) else {
        return Ok(OneCrateResult::HardRejected);
    };
    for _ in 0..MAX_PLACEMENT_ATTEMPTS {
        let drawn = draw_crate_candidate(&mut *rng, frame);

        // The drawn cell's own land type selects the snap, before any snapping
        // happens. A draw outside the grid takes the land branch, matching the
        // native fallback cell.
        let movement_surface = crate_surface_at_packed(
            playfield_bounds,
            playfield_size_height,
            map.resolved_terrain.as_ref(),
            drawn,
        );

        let Some(cell) = snap_to_passable(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &*terrain_objects,
            map.zone_grid.as_ref(),
            map.path_grid.as_deref(),
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            session.binary_frame(),
            drawn,
            movement_surface,
        ) else {
            continue;
        };
        if let Some(accepted) = place_overlay_and_init_timer(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            native_unique_ids_slot,
            load_objects,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            rules,
            overlay_registry,
            slot_index,
            cell,
            forced_failure,
        )? {
            return Ok(match accepted {
                AcceptedCellResult::Ghost => OneCrateResult::AcceptedGhost,
                AcceptedCellResult::Visible => OneCrateResult::AcceptedVisible,
            });
        }
    }
    Ok(OneCrateResult::HardRejected)
}

/// `CrateSlot__PlaceOverlayAndInitTimer @ 0x004A17C0` for the empty slot
/// `slot_index`: `CrateSlot__ValidateCellAndCreateOverlay` at `cell` (playfield,
/// no overlay, then the crate Mark), and on acceptance the slot coordinate and
/// its one Scenario timer draw. `None` when the cell is refused, before any
/// draw. Shared by the random placer (`0x0056BD40`) and `MapClass::Place_Crate
/// @ 0x0056BEC0`.
fn place_overlay_and_init_timer(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    slot_index: usize,
    cell: (u16, u16),
    forced_failure: ForcedPostPrecheckFailure,
) -> Result<Option<AcceptedCellResult>, RuntimeOverlayError> {
    if cell == (0, 0)
        || !cell_is_in_playfield_height_aware(
            (i32::from(cell.0), i32::from(cell.1)),
            playfield_bounds,
            map.resolved_terrain.as_ref(),
        )
    {
        return Ok(None);
    }
    // A cell that already carries ore, a wall, a bridge piece or another
    // crate cannot take one.
    if map
        .overlay_grid
        .as_ref()
        .is_some_and(|grid| grid.cell(cell.0, cell.1).overlay_id.is_some())
    {
        return Ok(None);
    }
    let accepted = validate_and_stamp_candidate_with_rules(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        debug_tools,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        load_objects,
        lifecycle_test_events,
        sounds,
        lighting_sources,
        projectiles,
        waves,
        houses,
        map,
        dirty_cells,
        alpha_shapes,
        rules,
        overlay_registry,
        cell,
        forced_failure,
    )?;

    let current_frame = session.binary_frame() as i32;
    crate_slot_updates(&mut *rng, &mut map.crate_authority).accept_placement(
        slot_index,
        cell,
        rules.crate_rules.regen,
        current_frame,
    );
    Ok(Some(accepted))
}

/// `MapClass::Place_Crate @ 0x0056BEC0` at `cell` with a fixed powerup slot,
/// or `None` for the random one (`0x14`). The requested cell's land type
/// selects the snap (Float on water, else Track) through the same
/// Find_Nearby_Passable_Cell arguments as the random placer (`0x0056BF08..
/// 0x0056BF69`); the first empty slot then takes one
/// [`place_overlay_and_init_timer`] attempt (`0x0056BF7B..0x0056BFBC`). On
/// acceptance a fixed powerup is written to the snapped cell's overlay data
/// byte (`0x0056BFC2..0x0056BFF9`), which the pickup reads as its stored
/// selection. No retry and no draw before the commit.
pub(crate) fn place_crate(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    cell: (i16, i16),
    powerup: Option<u8>,
) -> Result<bool, RuntimeOverlayError> {
    let requested = (i32::from(cell.0), i32::from(cell.1));
    let surface = crate_surface_at_packed(
        playfield_bounds,
        playfield_size_height,
        map.resolved_terrain.as_ref(),
        requested,
    );
    let Some(snapped) = snap_to_passable(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        &*terrain_objects,
        map.zone_grid.as_ref(),
        map.path_grid.as_deref(),
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        session.binary_frame(),
        requested,
        surface,
    ) else {
        return Ok(false);
    };
    let Some(slot_index) = map.crate_authority.first_empty_index() else {
        return Ok(false);
    };
    if place_overlay_and_init_timer(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        debug_tools,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        load_objects,
        lifecycle_test_events,
        sounds,
        lighting_sources,
        projectiles,
        waves,
        houses,
        map,
        dirty_cells,
        alpha_shapes,
        rules,
        overlay_registry,
        slot_index,
        snapped,
        ForcedPostPrecheckFailure::None,
    )?
    .is_none()
    {
        return Ok(false);
    }
    if let Some(powerup) = powerup {
        write_crate_mark_raw_data(
            playfield_bounds,
            playfield_size_height,
            map.resolved_terrain.as_ref(),
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            (snapped.0 as i16, snapped.1 as i16),
            powerup,
        );
    }
    Ok(true)
}

/// Active Map rectangle used by random placement ([`Simulation::map_rect`]);
/// LocalSize and the canonical Rust cell-array extent do not own these draws.
fn crate_random_frame(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
) -> Option<CrateRandomFrame> {
    let [left, top, width, height] = map_rect(playfield_bounds, playfield_size_height)?;
    Some(CrateRandomFrame {
        left,
        top,
        width,
        height,
    })
}

/// `MapClass__PlaceCrateAtRandomCell @ 0x0056BD8B..0x0056BDD3` always draws
/// X then Y, adds the signed rectangle origin with dword wrapping, and stores
/// each result through a 16-bit word before the later MOVSX reads it back.
fn draw_crate_candidate(rng: &mut crate::sim::rng::SimRng, frame: CrateRandomFrame) -> (i32, i32) {
    let x = frame
        .left
        .wrapping_add(rng.next_range_i32_inclusive(0, frame.width.wrapping_sub(1)));
    let y = frame
        .top
        .wrapping_add(rng.next_range_i32_inclusive(0, frame.height.wrapping_sub(1)));
    (x as i16 as i32, y as i16 as i32)
}

#[cfg(any(test, feature = "test-support"))]
fn validate_and_stamp_candidate(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &CrateRules,
    overlay_registry: &OverlayTypeRegistry,
    cell: (u16, u16),
    forced_failure: ForcedPostPrecheckFailure,
) -> Result<AcceptedCellResult, RuntimeOverlayError> {
    validate_and_stamp_candidate_inner(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        debug_tools,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        load_objects,
        lifecycle_test_events,
        sounds,
        lighting_sources,
        projectiles,
        waves,
        houses,
        map,
        dirty_cells,
        alpha_shapes,
        rules,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        overlay_registry,
        cell,
        forced_failure,
    )
}

fn validate_and_stamp_candidate_with_rules(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    cell: (u16, u16),
    forced_failure: ForcedPostPrecheckFailure,
) -> Result<AcceptedCellResult, RuntimeOverlayError> {
    validate_and_stamp_candidate_inner(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        debug_tools,
        object_placement_scope,
        rng,
        native_unique_ids_slot,
        load_objects,
        lifecycle_test_events,
        sounds,
        lighting_sources,
        projectiles,
        waves,
        houses,
        map,
        dirty_cells,
        alpha_shapes,
        &rules.crate_rules,
        rules,
        overlay_registry,
        cell,
        forced_failure,
    )
}

fn validate_and_stamp_candidate_inner(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &CrateRules,
    full_rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    cell: (u16, u16),
    forced_failure: ForcedPostPrecheckFailure,
) -> Result<AcceptedCellResult, RuntimeOverlayError> {
    // CrateValidate4A18F0 clears A8E7AC at4A190B, then restores it on
    // both returns. The constructor/Mark below also serves non-crate callers.
    let suspended = object_placement_scope.suspend();
    let result = 'placement: {
        let selected = match crate_surface_at(map.resolved_terrain.as_ref(), cell) {
            CrateSurface::Water => rules.water_crate_img.as_deref(),
            CrateSurface::Land => rules.wood_crate_img.as_deref(),
        }
        .and_then(|name| overlay_registry.id_for_name(name));
        let Some(selected_id) = selected else {
            break 'placement Ok(AcceptedCellResult::Ghost);
        };
        if forced_failure != ForcedPostPrecheckFailure::None {
            break 'placement Ok(AcceptedCellResult::Ghost);
        }
        construct_runtime_overlay(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            debug_tools,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *load_objects,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *lighting_sources,
            &mut *projectiles,
            &mut *waves,
            houses,
            &mut *map,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            full_rules,
            overlay_registry,
            cell,
            selected_id,
            OverlayRecalc::Immediate,
        )
    };
    object_placement_scope.resume(suspended);
    result
}

/// Runtime `OverlayClass::OverlayClass @ 0x005FC380` with constructor
/// argument -1, revealed into the one `OverlayClass::Mark @ 0x005FC570` port
/// ([`crate::map::overlay_mark`]) on the live Simulation. CrateValidate owns
/// its own ScenarioInit bracket; meteor landing keeps the current scope.
/// LoadObjectLifecycle keeps the transient Overlay's registries and identity.
/// Visible when Mark left a new identity on the cell.
pub(crate) fn construct_runtime_overlay(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &CrateRules,
    full_rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    cell: (u16, u16),
    selected_id: u8,
    recalc: OverlayRecalc,
) -> Result<AcceptedCellResult, RuntimeOverlayError> {
    let selected_flags = overlay_registry.flags(selected_id).ok_or(
        crate::rules::overlay_types::TiberiumImageError::MissingOverlay(i32::from(selected_id)),
    )?;
    // Original5FC380 constructs Object/Abstract and joins all five registries
    // before its Terrain/Unlimbo/Mark gates. Reuse the authored/runtime owner:
    // an ordinary crate spends an ID even though Mark immediately UnInit's
    // this transient object. Evidence: trigger_crate money.lifecycle and the
    // shared bridge_constructor corpus. Allocate before a nested CellAnim.
    let stable_id = substrate.allocate_stable_id();
    let handle = load_objects.construct_overlay(stable_id, cell, || {
        crate::sim::native_identity::NativeUniqueIdCursor::assign_runtime(
            &mut *native_unique_ids_slot,
        )
    })?;
    // `OverlayClass::OverlayClass @ 0x005FC380` performs the TerrainClass scan
    // before calling Unlimbo. A hit skips Unlimbo, so Mark never runs.
    if terrain_objects.cell_index().contains_key(&cell) {
        load_objects.finish_unrevealed_survivor(handle)?;
        return Ok(AcceptedCellResult::Ghost);
    }
    if map
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .is_none()
    {
        load_objects.finish_unrevealed_survivor(handle)?;
        return Ok(AcceptedCellResult::Ghost);
    }
    let dirty_cell = load_objects.begin_mark(handle, None)?;
    dirty_cells.mark_tactical(dirty_cell);

    let identity_before = crate_cell_identity(map.overlay_grid.as_ref(), cell);
    let request = OverlayMarkRequest {
        overlay_id: selected_id,
        flags: selected_flags,
        cell: (cell.0 as i16, cell.1 as i16),
        location: [
            i32::from(cell.0).wrapping_mul(256).wrapping_add(128),
            i32::from(cell.1).wrapping_mul(256).wrapping_add(128),
            0,
        ],
        registry: overlay_registry,
        tiberium_types: Some(&full_rules.tiberium_types),
        crate_images: MarkCrateImages::resolve(rules, overlay_registry),
    };
    let outcome = mark_overlay(
        &mut SimulationMarkHost::new(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            full_rules,
            overlay_registry,
            recalc,
        ),
        &request,
    )?;
    match outcome {
        OverlayMarkOutcome::SlopeRefused => {
            load_objects.finish_slope_survivor(handle)?;
            return Ok(AcceptedCellResult::Ghost);
        }
        OverlayMarkOutcome::WallRefused => {
            load_objects.finish_wall_reject(handle, &mut substrate.pending_delete)?;
            return Ok(AcceptedCellResult::Ghost);
        }
        OverlayMarkOutcome::Marked => {
            load_objects.finish_common(handle, &mut substrate.pending_delete)?
        }
    }
    let identity_after = crate_cell_identity(map.overlay_grid.as_ref(), cell);
    if identity_after.is_some() && identity_after != identity_before {
        Ok(AcceptedCellResult::Visible)
    } else {
        Ok(AcceptedCellResult::Ghost)
    }
}

fn crate_cell_identity(
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    cell: (u16, u16),
) -> Option<u8> {
    overlays.and_then(|grid| grid.cell(cell.0, cell.1).overlay_id)
}

#[derive(Debug, Clone)]
enum CrateMarkCellRef {
    Real(u16, u16),
    Dummy(crate::map::resolved_terrain::SharedCellDummy),
}

fn resolve_crate_mark_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    cell: (i16, i16),
) -> CrateMarkCellRef {
    let x = i32::from(cell.0);
    let y = i32::from(cell.1);
    if let Some((rx, ry)) =
        cell_grid(playfield_bounds, playfield_size_height, resolved_terrain).canonical_coord(x, y)
        && resolved_terrain
            .and_then(|terrain| terrain.cell(rx, ry))
            .is_some()
        && overlays.is_some_and(|grid| rx < grid.width() && ry < grid.height())
    {
        return CrateMarkCellRef::Real(rx, ry);
    }
    let dummy = effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy);
    dummy.stamp_coord(x, y);
    CrateMarkCellRef::Dummy(dummy)
}

fn read_crate_mark_fields(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    cell: (i16, i16),
) -> (Option<u8>, u8) {
    match resolve_crate_mark_cell(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlays,
        cell,
    ) {
        CrateMarkCellRef::Real(rx, ry) => {
            let cell = overlays
                .expect("real crate Mark cell requires OverlayGrid")
                .cell(rx, ry);
            (cell.overlay_id, cell.overlay_data)
        }
        CrateMarkCellRef::Dummy(dummy) => dummy.overlay_fields(),
    }
}

fn write_crate_mark_raw_data(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    cell: (i16, i16),
    overlay_data: u8,
) {
    match resolve_crate_mark_cell(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlay_grid.as_ref(),
        cell,
    ) {
        CrateMarkCellRef::Real(rx, ry) => {
            if let Some(grid) = overlay_grid.as_mut() {
                let _ = grid.write_crate_mark_data_field(rx, ry, overlay_data);
            }
        }
        CrateMarkCellRef::Dummy(dummy) => {
            let (overlay_id, _) = dummy.overlay_fields();
            dummy.set_overlay_fields(overlay_id, overlay_data);
        }
    }
}

fn crate_surface_at(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> CrateSurface {
    if resolved_terrain
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .is_some_and(|cell| cell.land_type == LandType::Water.as_index())
    {
        CrateSurface::Water
    } else {
        CrateSurface::Land
    }
}

fn crate_surface_at_packed(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (i32, i32),
) -> CrateSurface {
    let Some((rx, ry)) =
        cell_grid(playfield_bounds, playfield_size_height, terrain).canonical_coord(cell.0, cell.1)
    else {
        return CrateSurface::Land;
    };
    crate_surface_at(terrain, (rx, ry))
}

/// Snap a drawn cell onto a nearby passable cell of the matching surface.
/// A nonpositive map Size sum scans no rings ([`map_owned_radius_cap`]), after
/// the X/Y draws have occurred.
///
/// [`map_owned_radius_cap`]: crate::sim::find_nearby_cell::map_owned_radius_cap
fn snap_to_passable(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    drawn: (i32, i32),
    surface: CrateSurface,
) -> Option<(u16, u16)> {
    // gamemd-derived: every FNPC candidate path, including crate placement,
    // calls Is_Cell_In_Playfield_CellClass(cell, 1) @ 0x00578540 before
    // CellRect passability (caller PlaceCrateAtRandomCell @ 0x0056BD40), and
    // PlaceCrateAtRandomCell initializes the reference to the engine zero
    // cell, which FNPC @ 0x0056DC20 reads as "no target": the plain shape.
    nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        drawn,
        NearbyArgs::plain(
            PassabilityArgs {
                // Verified: the placer passes native speed type 5 (float) when
                // the drawn cell is water and 1 (track) otherwise.
                speed_type: match surface {
                    CrateSurface::Water => SpeedType::Float,
                    CrateSurface::Land => SpeedType::Track,
                },
                required_zone_id: None,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    )
}

#[cfg(test)] // shared by test groups
pub(crate) mod tests {
    use super::*;

    fn place_scenario_start_crates(
        sim: &mut Simulation,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        count: i32,
    ) -> CratePlacement {
        super::place_scenario_start_crates(sim, rules, registry, count)
            .expect("valid crate fixture")
    }
    fn place_scenario_start_crates_with_failure(
        sim: &mut Simulation,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        count: i32,
        failure: ForcedPostPrecheckFailure,
    ) -> CratePlacement {
        super::place_scenario_start_crates_with_failure(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.debug_tools,
            &mut sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.load_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.map,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            registry,
            count,
            failure,
        )
        .expect("valid crate fixture")
    }
    fn place_overlay_and_init_timer(
        sim: &mut Simulation,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        index: usize,
        cell: (u16, u16),
        failure: ForcedPostPrecheckFailure,
    ) -> Option<AcceptedCellResult> {
        super::place_overlay_and_init_timer(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.debug_tools,
            &mut sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.load_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.map,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            registry,
            index,
            cell,
            failure,
        )
        .expect("valid crate fixture")
    }
    pub(crate) fn place_crate(
        sim: &mut Simulation,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        cell: (i16, i16),
        powerup: Option<u8>,
    ) -> bool {
        super::place_crate(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.debug_tools,
            &mut sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.load_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.map,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            registry,
            cell,
            powerup,
        )
        .expect("valid crate fixture")
    }
    fn validate_and_stamp_candidate(
        sim: &mut Simulation,
        rules: &CrateRules,
        registry: &OverlayTypeRegistry,
        cell: (u16, u16),
        failure: ForcedPostPrecheckFailure,
    ) -> AcceptedCellResult {
        super::validate_and_stamp_candidate(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.debug_tools,
            &mut sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.load_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.map,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            registry,
            cell,
            failure,
        )
        .expect("valid crate fixture")
    }
    fn validate_and_stamp_candidate_with_rules(
        sim: &mut Simulation,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        cell: (u16, u16),
        failure: ForcedPostPrecheckFailure,
    ) -> AcceptedCellResult {
        super::validate_and_stamp_candidate_with_rules(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.debug_tools,
            &mut sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.load_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.map,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            registry,
            cell,
            failure,
        )
        .expect("valid crate fixture")
    }
    fn construct_runtime_overlay(
        playfield_bounds: Option<PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        interner: &mut StringInterner,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        debug_tools: &DebugTools,
        rng: &mut crate::sim::rng::SimRng,
        native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
        load_objects: &mut LoadObjectLifecycle,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
        lighting_sources: &mut LightingSources,
        projectiles: &mut ProjectileStore,
        waves: &mut WaveStore,
        houses: &Houses,
        map: &mut WorldMap,
        dirty_cells: &mut DirtyCells,
        alpha_shapes: &mut AlphaShapes,
        crate_rules: &CrateRules,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        cell: (u16, u16),
        selected: u8,
    ) -> AcceptedCellResult {
        super::construct_runtime_overlay(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            rng,
            native_unique_ids_slot,
            load_objects,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            crate_rules,
            rules,
            registry,
            cell,
            selected,
            OverlayRecalc::Immediate,
        )
        .expect("valid crate fixture")
    }

    use std::collections::BTreeSet;
    use std::fmt::Write as _;

    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::overlay_types::OverlayTypeRegistry;
    use crate::sim::cell_rect::PlayfieldBounds;
    use crate::sim::occupancy::OBJECT_OCCUPATION_BIT;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::pathfinding::PathGrid;

    const MAP: u16 = 40;

    /// The land row of every [`uniform_terrain`] cell: each SpeedType at
    /// 100%. A crate overlay's `Land=` (Clear) reads it from the registry's
    /// rules, and the grid's land rows from the same keys.
    const OPEN_LAND_KEYS: &str = "Foot=100%\nTrack=100%\nWheel=100%\nFloat=100%\n\
        Hover=100%\nAmphibious=100%\nFloatBeach=100%\n";

    pub(crate) fn crate_ruleset(extra: &str) -> RuleSet {
        standard_crate_rules_with_images("WOOD", "SILVER", "WATER", extra)
    }

    pub(super) fn standard_crate_rules_with_images(
        wood: &str,
        common: &str,
        water: &str,
        extra: &str,
    ) -> RuleSet {
        crate_ruleset_with_images(
            wood,
            common,
            water,
            &format!(
                "{extra}\n[OverlayTypes]\n0=TIB01\n1=SILVER\n2=WOOD\n3=WATER\n\
                [TIB01]\nTiberium=yes\n[SILVER]\nCrate=yes\n\
                [WOOD]\nCrate=yes\n[WATER]\nCrate=yes\n[Clear]\n{OPEN_LAND_KEYS}"
            ),
        )
    }

    fn crate_ruleset_with_images(wood: &str, common: &str, water: &str, extra: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [CrateRules]\nCrateImg={common}\nWoodCrateImg={wood}\nWaterCrateImg={water}\n{extra}",
        ));
        RuleSet::from_ini(&ini).expect("rules")
    }

    fn crate_registry_with_raw_b2() -> OverlayTypeRegistry {
        let mut ini_text = String::from("[OverlayTypes]\n");
        for index in 0..=0xB2u16 {
            let name = if index == 0xB2 {
                "STEEPCRATE".to_owned()
            } else {
                format!("OV{index:03}")
            };
            writeln!(&mut ini_text, "{index}={name}").expect("string write");
        }
        ini_text.push_str("[STEEPCRATE]\nCrate=yes\n");
        OverlayTypeRegistry::from_ini(&IniFile::from_str(&ini_text), None)
    }

    fn dense_registry(last: u8, overrides: &[(u8, &str, &str)]) -> OverlayTypeRegistry {
        let mut names: Vec<String> = (0..=last).map(|id| format!("OV{id:03}")).collect();
        for &(id, name, _) in overrides {
            names[usize::from(id)] = name.to_owned();
        }
        let mut ini_text = String::from("[OverlayTypes]\n");
        for (id, name) in names.iter().enumerate() {
            writeln!(&mut ini_text, "{id}={name}").unwrap();
        }
        for (id, name) in names.iter().enumerate() {
            let override_section = overrides.iter().find_map(|(candidate, _, section)| {
                (usize::from(*candidate) == id).then_some(*section)
            });
            let default_low_bridge = crate::rules::overlay_types::is_bridge_overlay_index(id as u8)
                && !crate::rules::overlay_types::is_high_bridge_index(id as u8);
            let section = override_section.or(default_low_bridge.then_some("Land=Road\n"));
            if let Some(section) = section {
                writeln!(&mut ini_text, "[{name}]").unwrap();
                ini_text.push_str(section);
            }
        }
        OverlayTypeRegistry::from_ini(&IniFile::from_str(&ini_text), None)
    }

    /// `seed` positions the scenario cursor; the placer draws from there.
    pub(crate) fn sim_with_grid(seed: u64) -> Simulation {
        let mut sim = Simulation::new();
        sim.session.set_seed_for_test(seed);
        *sim.scenario_rng = crate::sim::rng::SimRng::new(seed);
        sim.session.set_map_width_for_test(MAP);
        sim.session.set_map_height_for_test(MAP);
        // Production installs MapClass authority before Post_Map_Init reaches
        // crate placement. Keep this focused fixture intentionally broad while
        // exercising the same required mode-one gate.
        sim.set_playfield_bounds_for_test(Some(PlayfieldBounds {
            base: 20,
            off_fc: -128,
            off_100: -128,
            off_104: 256,
            off_108: 256,
        }));
        sim.set_playfield_size_height_for_test(Some(20));
        sim.session.game_options_mut_for_test().crates = true;
        *sim.map.overlay_grid = Some(OverlayGrid::new(MAP, MAP));
        *sim.map.resolved_terrain = Some(uniform_terrain(false));
        sim
    }

    fn cells_with_overlay(
        overlays: Option<&OverlayGrid>,
        registry: &OverlayTypeRegistry,
        name: &str,
    ) -> Vec<(u16, u16)> {
        let id = registry.id_for_name(name).expect("overlay type");
        let grid = overlays.expect("overlay grid");
        let mut cells = Vec::new();
        for ry in 0..grid.height() {
            for rx in 0..grid.width() {
                if grid.cell(rx, ry).overlay_id == Some(id) {
                    cells.push((rx, ry));
                }
            }
        }
        cells
    }

    pub(crate) fn crate_cells(
        overlays: Option<&OverlayGrid>,
        registry: &OverlayTypeRegistry,
    ) -> Vec<(u16, u16)> {
        cells_with_overlay(overlays, registry, "WOOD")
    }

    fn first_random_cell(
        playfield_bounds: Option<PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        rng: &crate::sim::rng::SimRng,
    ) -> ((u16, u16), crate::sim::rng::SimRng) {
        let frame = crate_random_frame(playfield_bounds, playfield_size_height)
            .expect("valid crate random frame");
        let mut replay = (*rng).clone();
        let cell =
            (
                frame.left.wrapping_add(
                    replay.next_range_u32_inclusive(0, (frame.width - 1) as u32) as i32,
                ) as u16,
                frame.top.wrapping_add(
                    replay.next_range_u32_inclusive(0, (frame.height - 1) as u32) as i32,
                ) as u16,
            );
        (cell, replay)
    }

    #[test]
    fn gsi_01_04_crate_count_applies_minimum_then_maximum() {
        let rules = CrateRules {
            minimum: 1,
            maximum: 255,
            ..CrateRules::default()
        };
        // Stock shape: one crate per player, never below CrateMinimum.
        assert_eq!(scenario_start_crate_count(&rules, 0), 1);
        assert_eq!(scenario_start_crate_count(&rules, 1), 1);
        assert_eq!(scenario_start_crate_count(&rules, 4), 4);
        assert_eq!(scenario_start_crate_count(&rules, 900), 255);

        let floored = CrateRules {
            minimum: 6,
            maximum: 255,
            ..CrateRules::default()
        };
        assert_eq!(scenario_start_crate_count(&floored, 2), 6);

        // The ceiling is applied after the floor, so a maximum under the
        // minimum wins outright.
        let inverted = CrateRules {
            minimum: 10,
            maximum: 3,
            ..CrateRules::default()
        };
        assert_eq!(scenario_start_crate_count(&inverted, 1), 3);

        let signed = CrateRules {
            minimum: -9,
            maximum: -3,
            ..CrateRules::default()
        };
        assert_eq!(scenario_start_crate_count(&signed, -7), -7);
        assert_eq!(scenario_start_crate_count(&signed, 4), -3);

        let uncapped_slot_count = CrateRules {
            minimum: 300,
            maximum: i32::MAX,
            ..CrateRules::default()
        };
        assert_eq!(scenario_start_crate_count(&uncapped_slot_count, 1), 300);
    }

    #[test]
    fn gsi_01_04_crate_rules_read_all_three_image_keys() {
        let rules = crate_ruleset("CrateMinimum=2\nCrateMaximum=9\n");
        assert_eq!(rules.crate_rules.minimum, 2);
        assert_eq!(rules.crate_rules.maximum, 9);
        assert_eq!(rules.crate_rules.crate_img.as_deref(), Some("SILVER"));
        assert_eq!(rules.crate_rules.wood_crate_img.as_deref(), Some("WOOD"));
        assert_eq!(rules.crate_rules.water_crate_img.as_deref(), Some("WATER"));

        let defaults = crate_ruleset("");
        assert_eq!(defaults.crate_rules.minimum, 1);
        assert_eq!(defaults.crate_rules.maximum, 255);
    }

    #[test]
    fn gsi_01_04_crate_disabled_spends_no_rng_and_places_nothing() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=255\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let mut sim = sim_with_grid(7);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        sim.session.game_options_mut_for_test().crates = false;
        let rng_before = sim.scenario_rng.state();

        let result = place_scenario_start_crates(&mut sim, &rules, registry, 4);

        assert_eq!(
            result,
            CratePlacement {
                requested: 0,
                accepted: 0,
                visible: 0,
            }
        );
        assert!(crate_cells(sim.map.overlay_grid.as_ref(), registry).is_empty());
        assert_eq!(sim.scenario_rng.state(), rng_before);
    }

    #[test]
    fn scenario_start_crate_missing_map_size_authority_invents_no_rectangle() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let mut sim = sim_with_grid(0xBAD5_1E00);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        sim.set_playfield_size_height_for_test(None);
        let before = sim.scenario_rng.state();

        let result = place_scenario_start_crates(&mut sim, &rules, registry, 1);

        assert_eq!((result.accepted, result.visible), (0, 0));
        assert_eq!(sim.scenario_rng.state(), before);
        assert!(sim.crate_authority().slots()[0].is_empty());
    }

    /// A successful request spends X, Y, then the crate-slot timer draw.
    #[test]
    fn gsi_01_04_crate_success_spends_x_y_then_timer() {
        let rules = crate_ruleset("CrateMinimum=3\nCrateMaximum=255\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);

        let mut first = sim_with_grid(0xABCD);
        crate::sim::world::install_fixture_path_grid(&mut first.map.path_grid, Some(&grid));
        let mut replay = first.scenario_rng.clone();
        place_scenario_start_crates(&mut first, &rules, registry, 3);

        // Three successful first attempts: X, Y, timer for each crate.
        for _ in 0..3 {
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1));
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1));
            replay.next_range_u32_inclusive(0, 0x7fff_fffe);
        }
        assert_eq!(
            first.scenario_rng.state(),
            replay.state(),
            "successful crates must leave the cursor after X, Y, timer"
        );

        let mut same_cursor = sim_with_grid(0xABCD);
        crate::sim::world::install_fixture_path_grid(&mut same_cursor.map.path_grid, Some(&grid));
        place_scenario_start_crates(&mut same_cursor, &rules, registry, 3);
        let mut other_cursor = sim_with_grid(0x1111);
        crate::sim::world::install_fixture_path_grid(&mut other_cursor.map.path_grid, Some(&grid));
        place_scenario_start_crates(&mut other_cursor, &rules, registry, 3);

        assert_eq!(
            crate_cells(first.map.overlay_grid.as_ref(), registry),
            crate_cells(same_cursor.map.overlay_grid.as_ref(), registry),
            "the same scenario cursor must scatter crates identically"
        );
        assert_ne!(
            crate_cells(first.map.overlay_grid.as_ref(), registry),
            crate_cells(other_cursor.map.overlay_grid.as_ref(), registry),
            "a different scenario cursor must scatter crates differently"
        );
    }

    /// `MapClass::Place_Crate @ 0x0056BEC0`: one commit at the snapped
    /// requested cell with only the slot timer's draw; a fixed powerup lands
    /// in the overlay data byte, the random one (`0x14`) leaves the Mark's.
    #[test]
    fn place_crate_commits_at_the_requested_cell_with_one_timer_draw() {
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let wood = registry.id_for_name("WOOD").unwrap();
        for (powerup, data) in [(Some(0u8), 0u8), (None, u8::MAX)] {
            let mut sim = sim_with_grid(0x5EED);
            crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
            let mut replay = sim.scenario_rng.clone();

            assert!(place_crate(&mut sim, &rules, registry, (12, 14), powerup));

            replay.next_range_u32_inclusive(0, 0x7fff_fffe);
            assert_eq!(sim.scenario_rng.state(), replay.state(), "{powerup:?}");
            let cell = *sim.map.overlay_grid.as_ref().unwrap().cell(12, 14);
            assert_eq!((cell.overlay_id, cell.overlay_data), (Some(wood), data));
            let slot = sim.crate_authority().slots()[0];
            assert_eq!((slot.cell_x, slot.cell_y), (12, 14));
        }
    }

    #[test]
    fn gsi_01_04_crate_failed_attempt_spends_only_x_y_before_success_timer() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let mut sim = sim_with_grid(0xA11CE);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        let mut replay = sim.scenario_rng.clone();

        let first = (
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
        );
        let second = (
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
        );
        assert_ne!(first, second, "fixture needs a distinct second attempt");
        replay.next_range_u32_inclusive(0, 0x7fff_fffe);

        let blocker = registry.id_for_name("TIB01").expect("overlay type");
        sim.map
            .overlay_grid
            .as_mut()
            .expect("overlay grid")
            .place_overlay(first.0, first.1, blocker, 0);

        let result = place_scenario_start_crates(&mut sim, &rules, registry, 1);

        assert_eq!((result.accepted, result.visible), (1, 1));
        assert_eq!(
            crate_cells(sim.map.overlay_grid.as_ref(), registry),
            vec![second]
        );
        assert_eq!(sim.scenario_rng.state(), replay.state());
    }

    #[test]
    fn gsi_01_04_crate_second_request_sees_first_overlay_immediately() {
        let rules = crate_ruleset("CrateMinimum=2\nCrateMaximum=2\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);

        // Seed 1671 yields (37,4), timer, (37,4), then retry (5,8).
        let mut sim = sim_with_grid(1671);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        let mut replay = sim.scenario_rng.clone();
        let first = (
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
        );
        assert_eq!(first, (37, 4));
        replay.next_range_u32_inclusive(0, 0x7fff_fffe);
        assert_eq!(
            (
                replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
                replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
            ),
            first
        );
        let retry = (
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
        );
        assert_eq!(retry, (5, 8));
        replay.next_range_u32_inclusive(0, 0x7fff_fffe);

        let result = place_scenario_start_crates(&mut sim, &rules, registry, 2);

        assert_eq!((result.accepted, result.visible), (2, 2));
        assert_eq!(
            crate_cells(sim.map.overlay_grid.as_ref(), registry)
                .into_iter()
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([first, retry])
        );
        assert_eq!(sim.scenario_rng.state(), replay.state());
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn gsi_01_04_crate_one_thousand_failures_spend_exactly_two_thousand_draws() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let mut sim = sim_with_grid(0xF411ED);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        // Empty diamond: every FNPC candidate fails the mandatory anchor gate
        // (and the independent final playfield gate would reject it too).
        sim.set_playfield_bounds_for_test(Some(PlayfieldBounds {
            base: 20,
            off_fc: 0,
            off_100: 0,
            off_104: 0,
            off_108: 0,
        }));
        let mut replay = sim.scenario_rng.clone();
        for _ in 0..MAX_PLACEMENT_ATTEMPTS {
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1));
            replay.next_range_u32_inclusive(1, u32::from(MAP - 1));
        }

        let result = place_scenario_start_crates(&mut sim, &rules, registry, 1);

        assert_eq!((result.accepted, result.visible), (0, 0));
        assert!(crate_cells(sim.map.overlay_grid.as_ref(), registry).is_empty());
        assert_eq!(sim.crate_authority().slots()[0], CrateSlot::default());
        assert_eq!(sim.scenario_rng.state(), replay.state());
    }

    #[test]
    fn gsi_01_04_crate_full_slot_array_stops_before_more_rng() {
        let rules = crate_ruleset("CrateMinimum=300\nCrateMaximum=300\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let mut sim = sim_with_grid(0x5107_0256);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        let mut replay = sim.scenario_rng.clone();
        let mut occupied = BTreeSet::new();
        while occupied.len() < state::CRATE_SLOT_CAPACITY {
            let cell = (
                replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
                replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
            );
            if occupied.insert(cell) {
                replay.next_range_u32_inclusive(0, 0x7fff_fffe);
            }
        }

        let result = place_scenario_start_crates(&mut sim, &rules, registry, 300);

        assert_eq!(result.requested, 300);
        assert_eq!(
            (result.accepted, result.visible),
            (
                state::CRATE_SLOT_CAPACITY as u32,
                state::CRATE_SLOT_CAPACITY as u32,
            )
        );
        assert_eq!(sim.scenario_rng.state(), replay.state());
    }

    /// The scenario-start snap reads the live raw occupation byte. FNPC's
    /// `CellRect::CheckPassability @ 0x0056E7C0` pushes both ignore flags 0
    /// (`0x0056E854`, `0x0056E856`), so `CellClass::CheckCellPassability @
    /// 0x004834A0` refuses any nonzero `+0x124` byte (`0x00483552..
    /// 0x0048357A`). A drawn Cell holding any bit sends the crate, visible, to
    /// the first ring, with no draw beyond X, Y and the slot timer.
    #[test]
    fn scenario_start_crate_snap_skips_any_raw_ground_occupation_bit() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);

        for bit in [1, 2, 4, 8, 16, 32, 64, 128] {
            let mut sim = sim_with_grid(0x0CC0_0000 + u64::from(bit));
            crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
            let (drawn, mut replay) = first_random_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.scenario_rng,
            );
            replay.next_range_u32_inclusive(0, 0x7fff_fffe);
            sim.substrate
                .raw_cell_occupation
                .mark_ground(drawn.0, drawn.1, bit);

            let result = place_scenario_start_crates(&mut sim, &rules, registry, 1);

            assert_eq!(
                (result.accepted, result.visible),
                (1, 1),
                "tested {bit:#04x}"
            );
            let placed = crate_cells(sim.map.overlay_grid.as_ref(), registry);
            assert_eq!(placed.len(), 1, "tested {bit:#04x}");
            let placed = placed[0];
            assert_eq!(
                placed.0.abs_diff(drawn.0).max(placed.1.abs_diff(drawn.1)),
                1,
                "the snap skips the occupied drawn Cell; tested {bit:#04x}"
            );
            let slot = sim.crate_authority().slots()[0];
            assert_eq!(
                (slot.cell_x, slot.cell_y),
                (placed.0 as i16, placed.1 as i16)
            );
            assert_eq!(sim.scenario_rng.state(), replay.state());
        }
    }

    /// Mark5FD065..5FD070 passes both ignore flags0 for the crate pointers.
    ///483558..483570 therefore refuses every nonzero raw occupation bit.
    /// The scenario-start snap never returns an occupied Cell, so this enters
    /// at the slot.
    #[test]
    fn crate_slot_any_raw_ground_occupation_bit_ghosts() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let cell = (12, 13);

        for bit in [1, 2, 4, 8, 16, 32, 64, 128] {
            let mut sim = sim_with_grid(0x0CC0_0000 + u64::from(bit));
            crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
            sim.substrate
                .raw_cell_occupation
                .mark_ground(cell.0, cell.1, bit);
            let accepted = place_overlay_and_init_timer(
                &mut sim,
                &rules,
                registry,
                0,
                cell,
                ForcedPostPrecheckFailure::None,
            );
            assert_eq!(
                accepted,
                Some(AcceptedCellResult::Ghost),
                "crate Mark passes neither ignore flag; tested {bit:#04x}"
            );
            assert!(sim.crate_authority().slots()[0].cell_x != 0);
            assert_eq!(
                crate_cells(sim.map.overlay_grid.as_ref(), registry).contains(&cell),
                false,
                "occupied crate Mark preserves the timed ghost"
            );
        }
    }

    /// Non-crate5FD03D uses both ignore flags1; SceneInit5FCFE7 skips
    /// passability and5FD079 skips Overrides. Exercise the actual shared
    /// constructor and lifecycle, without the crate caller's scope bracket.
    #[test]
    fn ordinary_overlay_constructor_keeps_its_own_ignore_and_scope_policy() {
        // The flagged ordinary overlay may enter germination even though this
        // test is about Mark admission. Supply its real numeric Image binding.
        let ini =
            crate::rules::tiberium_type::with_tiberium_image_slots(&IniFile::from_str(&format!(
                "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [OverlayTypes]\n0=TIB01\n1=SILVER\n2=WOOD\n3=WATER\n\
             [TIB01]\nTiberium=yes\n[SILVER]\nCrate=yes\n[WOOD]\nCrate=yes\n[WATER]\nCrate=yes\n\
             [CrateRules]\nCrateImg=SILVER\nWoodCrateImg=WOOD\nWaterCrateImg=WATER\n\
             [Tiberiums]\n0=Ore\n[Ore]\nImage=1\n[Clear]\n{OPEN_LAND_KEYS}",
            )));
        let rules = RuleSet::from_ini(&ini).unwrap();
        let registry = rules.overlay_registry().clone();
        let ordinary = registry.id_for_name("TIB01").unwrap();
        let cell = (12, 13);
        for bit in [0, 1, 2, 4, 8, 16, 32, 64, 128] {
            let mut sim = sim_with_grid(77);
            sim.substrate
                .raw_cell_occupation
                .mark_ground(cell.0, cell.1, bit);
            let before = sim.scenario_rng.native_state_hex();
            let result = construct_runtime_overlay(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.load_objects,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.houses,
                &mut sim.map,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                &rules.crate_rules,
                &rules,
                &registry,
                cell,
                ordinary,
            );
            assert_eq!(
                result,
                if bit == 0x40 {
                    AcceptedCellResult::Ghost
                } else {
                    AcceptedCellResult::Visible
                }
            );
            assert_eq!(
                sim.scenario_rng.native_state_hex(),
                before,
                "ordinary Clear/CellAnim-free input draws nothing"
            );
        }
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str(
                "[OverlayTypes]\n0=BLOCK\n1=WOOD\n[BLOCK]\nOverrides=yes\n[WOOD]\nCrate=yes\n",
            ),
            None,
        );
        let old = registry.id_for_name("BLOCK").unwrap();
        let incoming = registry.id_for_name("WOOD").unwrap();
        for (initial_scope, occupation) in [(false, 0), (false, 0xFF), (true, 0), (true, 0xFF)] {
            let mut sim = sim_with_grid(78);
            sim.map
                .overlay_grid
                .as_mut()
                .unwrap()
                .place_overlay(cell.0, cell.1, old, 7);
            sim.substrate
                .raw_cell_occupation
                .mark_ground(cell.0, cell.1, occupation);
            let result = if initial_scope {
                sim.with_object_placement_scope(|sim| {
                    construct_runtime_overlay(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &mut sim.interner,
                        &mut sim.terrain_objects,
                        &sim.ore_growth_config,
                        &mut sim.ore_growth_state,
                        &sim.session,
                        &sim.debug_tools,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        &mut sim.load_objects,
                        &mut sim.lifecycle_test_events,
                        &mut sim.sound_events,
                        &mut sim.lighting_sources,
                        &mut sim.projectiles,
                        &mut sim.waves,
                        &sim.houses,
                        &mut sim.map,
                        &mut sim.dirty_cells,
                        &mut sim.alpha_shapes,
                        &rules.crate_rules,
                        &rules,
                        &registry,
                        cell,
                        incoming,
                    )
                })
            } else {
                construct_runtime_overlay(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.load_objects,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.lighting_sources,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    &rules.crate_rules,
                    &rules,
                    &registry,
                    cell,
                    incoming,
                )
            };
            assert_eq!(
                result,
                if initial_scope {
                    AcceptedCellResult::Visible
                } else {
                    AcceptedCellResult::Ghost
                }
            );
            let fields = sim.map.overlay_grid.as_ref().unwrap().cell(cell.0, cell.1);
            assert_eq!(
                (fields.overlay_id, fields.overlay_data),
                if initial_scope {
                    (Some(incoming), 255)
                } else {
                    (Some(old), 7)
                }
            );
        }
    }

    #[test]
    fn scenario_start_crate_null_image_and_terrain_object_are_accepted_ghosts() {
        let null_rules = standard_crate_rules_with_images(
            "none",
            "SILVER",
            "WATER",
            "CrateMinimum=1\nCrateMaximum=1\nCrateRegen=3\n",
        );
        let ordinary_rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\nCrateRegen=3\n");
        let registry = ordinary_rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);

        let mut null_sim = sim_with_grid(0xA011_0001);
        crate::sim::world::install_fixture_path_grid(&mut null_sim.map.path_grid, Some(&grid));
        null_sim.session.set_binary_frame_for_test(u32::MAX);
        let (null_cell, mut null_replay) = first_random_cell(
            null_sim.playfield_bounds(),
            null_sim.playfield_size_height(),
            &null_sim.scenario_rng,
        );
        let timer_draw = null_replay.next_range_u32_inclusive(0, 0x7fff_fffe);
        let expected_timer = state::crate_timer_words(
            null_rules.crate_rules.regen,
            timer_draw,
            null_sim.session.binary_frame() as i32,
        );
        let null_result = place_scenario_start_crates(
            &mut null_sim,
            &null_rules,
            null_rules.overlay_registry(),
            1,
        );
        assert_eq!((null_result.accepted, null_result.visible), (1, 0));
        assert!(
            null_sim
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .iter_occupied()
                .next()
                .is_none()
        );
        let null_slot = null_sim.crate_authority().slots()[0];
        assert_eq!(
            (null_slot.cell_x, null_slot.cell_y),
            (null_cell.0 as i16, null_cell.1 as i16)
        );
        assert_eq!(
            (null_slot.start_frame, null_slot.aux, null_slot.duration),
            expected_timer
        );
        assert_eq!(null_sim.scenario_rng.state(), null_replay.state());

        let mut terrain_sim = sim_with_grid(0xA011_0002);
        crate::sim::world::install_fixture_path_grid(&mut terrain_sim.map.path_grid, Some(&grid));
        let (cell, _) = first_random_cell(
            terrain_sim.playfield_bounds(),
            terrain_sim.playfield_size_height(),
            &terrain_sim.scenario_rng,
        );
        terrain_sim
            .terrain_objects
            .cell_index_mut_for_test()
            .insert(cell, 77);
        let terrain_result =
            place_scenario_start_crates(&mut terrain_sim, &ordinary_rules, registry, 1);
        assert_eq!((terrain_result.accepted, terrain_result.visible), (1, 0));
        assert_eq!(
            (
                terrain_sim.crate_authority().slots()[0].cell_x,
                terrain_sim.crate_authority().slots()[0].cell_y
            ),
            (cell.0 as i16, cell.1 as i16)
        );
    }

    #[test]
    fn crate_placement_forced_post_precheck_failures_are_timed_ghosts() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\nCrateRegen=3\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);

        for failure in [
            ForcedPostPrecheckFailure::Allocation,
            ForcedPostPrecheckFailure::Unlimbo,
            ForcedPostPrecheckFailure::Mark,
        ] {
            let mut sim = sim_with_grid(0xFA11_0000 + failure as u64);
            crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
            let result =
                place_scenario_start_crates_with_failure(&mut sim, &rules, registry, 1, failure);
            assert_eq!((result.accepted, result.visible), (1, 0));
            let slot = sim.crate_authority().slots()[0];
            assert!(!slot.is_empty());
            assert_eq!(slot.aux, 0x40b5_1800);
            assert!(
                sim.map
                    .overlay_grid
                    .as_ref()
                    .unwrap()
                    .iter_occupied()
                    .next()
                    .is_none()
            );
        }
    }

    #[test]
    fn crate_placement_mark_uses_water_first_numeric_identity_alias() {
        let rules = standard_crate_rules_with_images(
            "WOOD",
            "SILVER",
            "WOOD",
            "CrateMinimum=1\nCrateMaximum=1\n",
        );
        let registry = rules.overlay_registry();
        let mut sim = sim_with_grid(0xA11A_5001);
        let cell = (7, 9);
        let terrain_cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap();
        terrain_cell.speed_costs.track =
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
        terrain_cell.speed_costs.float = Some(crate::util::native_x87::NativeF32Bits::ONE);

        let result = validate_and_stamp_candidate(
            &mut sim,
            &rules.crate_rules,
            registry,
            cell,
            ForcedPostPrecheckFailure::None,
        );

        assert_eq!(result, AcceptedCellResult::Visible);
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .overlay_id,
            registry.id_for_name("WOOD")
        );

        let mut zero_float = sim_with_grid(0xA11A_5002);
        let zero_cell = zero_float
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap();
        zero_cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        zero_cell.speed_costs.float = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
        assert_eq!(
            validate_and_stamp_candidate(
                &mut zero_float,
                &rules.crate_rules,
                registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost,
            "the aliased selected identity must use Water/Float, not Wood/Track"
        );
    }

    #[test]
    fn crate_placement_bridge_selects_full_deck_byte_and_bypasses_speed_zero() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\n");
        let registry = rules.overlay_registry();
        let cell = (8, 11);

        let mut visible = sim_with_grid(0xB21D_0001);
        let terrain_cell = visible
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap();
        terrain_cell.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        terrain_cell.speed_costs.track =
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
        visible
            .substrate
            .raw_cell_occupation
            .mark_ground(cell.0, cell.1, 0x80);
        assert_eq!(
            validate_and_stamp_candidate(
                &mut visible,
                &rules.crate_rules,
                registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Visible,
            "structural bridge chooses empty deck and bypasses ground speed zero"
        );

        let mut non_object_deck = sim_with_grid(0xB21D_0002);
        let terrain_cell = non_object_deck
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap();
        terrain_cell.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        terrain_cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        non_object_deck
            .substrate
            .raw_cell_occupation
            .mark_deck(cell.0, cell.1, 0x01);
        // The crate Mark ignores neither occupant class (`0x005FD065..
        // 0x005FD070` push EDI = 0 for both), so an infantry bit in the
        // selected deck byte refuses too.
        assert_eq!(
            validate_and_stamp_candidate(
                &mut non_object_deck,
                &rules.crate_rules,
                registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost,
            "crate Mark passes ignore0/0: any selected deck occupation bit refuses"
        );

        let mut object_deck = sim_with_grid(0xB21D_0003);
        let terrain_cell = object_deck
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap();
        terrain_cell.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        terrain_cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        object_deck
            .substrate
            .raw_cell_occupation
            .mark_deck(cell.0, cell.1, OBJECT_OCCUPATION_BIT);
        assert_eq!(
            validate_and_stamp_candidate(
                &mut object_deck,
                &rules.crate_rules,
                registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost,
            "selected deck object bit 0x40 rejects Mark"
        );
    }

    #[test]
    fn crate_placement_steep_slope_uses_exact_raw_b2_exception() {
        let ordinary_rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\n");
        let ordinary_registry = ordinary_rules.overlay_registry();
        let cell = (12, 12);
        let mut ordinary = sim_with_grid(0xB200_0001);
        ordinary
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap()
            .slope_type = 5;
        assert_eq!(
            validate_and_stamp_candidate(
                &mut ordinary,
                &ordinary_rules.crate_rules,
                ordinary_registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost
        );

        let b2_registry = crate_registry_with_raw_b2();
        assert_eq!(b2_registry.id_for_name("STEEPCRATE"), Some(0xB2));
        let b2_rules = CrateRules {
            wood_crate_img: Some("STEEPCRATE".to_owned()),
            crate_img: Some("STEEPCRATE".to_owned()),
            water_crate_img: Some("STEEPCRATE".to_owned()),
            ..CrateRules::default()
        };
        let mut exempt = sim_with_grid(0xB200_0002);
        exempt
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap()
            .slope_type = u8::MAX;
        assert_eq!(
            validate_and_stamp_candidate(
                &mut exempt,
                &b2_rules,
                &b2_registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Visible
        );
    }

    #[test]
    fn crate_mark_publishes_navigation_before_next_reader_and_frame_delivery() {
        use crate::sim::world::TickLane;
        use std::sync::Arc;

        let rules = crate_ruleset_with_images(
            "ROADBOX",
            "ROADBOX",
            "ROADBOX",
            "CrateMinimum=0\n[OverlayTypes]\n0=ROADBOX\n[ROADBOX]\nLand=Road\n[Road]\nFoot=37%\nTrack=100%\n",
        );
        let registry = rules.overlay_registry();
        let mut sim = sim_with_grid(0xDA7A_0020);
        sim.hash_state_every(std::num::NonZeroU64::MIN);
        // Mark is invoked below; autonomous crate spawning is outside this fixture.
        sim.session.game_options_mut_for_test().crates = false;
        sim.ore_growth_config.set_grows_for_test(false);
        sim.ore_growth_config.set_spreads_for_test(false);
        assert!(sim.rebuild_dynamic_navigation(&rules));
        let cells = [(12, 13), (6, 13)];
        for cell in cells {
            assert_eq!(
                validate_and_stamp_candidate(
                    &mut sim,
                    &rules.crate_rules,
                    registry,
                    cell,
                    ForcedPostPrecheckFailure::None,
                ),
                AcceptedCellResult::Visible
            );
            let projected = sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .unwrap();
            assert_eq!(projected.land_type, LandType::Road.as_index());
            assert_eq!(
                projected.speed_costs.foot,
                Some(crate::rules::terrain_rules::test_speed_percent(37))
            );
        }
        let repeated = sim
            .map
            .overlay_grid
            .as_mut()
            .unwrap()
            .recalculate_runtime_cell(
                sim.map.resolved_terrain.as_mut().unwrap(),
                registry,
                cells[0],
            );
        assert!(!repeated.navigation_changed);
        let mut pending = sim.map.overlay_grid.as_ref().unwrap().clone();
        assert_eq!(pending.take_synchronous_navigation_cells(), cells);
        assert_eq!(pending.take_dirty_cells(), cells);

        // Even an empty receiver batch executes the production consequence settlement.
        // It must publish pending crate terrain before its next navigation reader.
        sim.commit_noncombat_aoe_receivers(
            &rules,
            Some(registry),
            &[],
            &mut crate::sim::world::FrameEffects::default(),
        );
        let mut pending = sim.map.overlay_grid.as_ref().unwrap().clone();
        assert!(pending.take_synchronous_navigation_cells().is_empty());
        assert_eq!(
            pending.take_dirty_cells(),
            cells,
            "next-reader settlement does not consume presentation dirtiness"
        );
        let settled = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        let first = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");
        assert_eq!(
            first
                .overlay_updates
                .iter()
                .map(|entry| (entry.rx, entry.ry))
                .collect::<Vec<_>>(),
            cells
        );
        assert_eq!(first.tick.state_hash, Some(sim.state_hash()));
        let published = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        assert!(
            Arc::ptr_eq(&settled, &published),
            "the next-reader settlement already published the Recalc"
        );
        let second = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");
        assert!(second.overlay_updates.is_empty());
        assert!(Arc::ptr_eq(
            &published,
            &crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap()
        ));
        assert_eq!(second.tick.state_hash, Some(sim.state_hash()));
    }

    #[test]
    fn railroad_crate_mark_bypasses_ordinary_blockers_and_forces_data_zero() {
        let registry = dense_registry(0, &[(0, "RAILCRATE", "Land=Railroad\nCrate=yes\n")]);
        let rules = CrateRules {
            wood_crate_img: Some("RAILCRATE".to_owned()),
            crate_img: Some("RAILCRATE".to_owned()),
            water_crate_img: Some("RAILCRATE".to_owned()),
            ..CrateRules::default()
        };
        let mut sim = sim_with_grid(0x14090001);
        let cell = (12, 13);
        sim.substrate
            .raw_cell_occupation
            .mark_ground(cell.0, cell.1, 0xFF);
        sim.substrate
            .raw_cell_occupation
            .mark_deck(cell.0, cell.1, 0xFF);
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap()
            .speed_costs
            .track = Some(crate::rules::terrain_rules::test_speed_percent(0));

        assert_eq!(
            validate_and_stamp_candidate(
                &mut sim,
                &rules,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Visible
        );
        let written = sim.map.overlay_grid.as_ref().unwrap().cell(cell.0, cell.1);
        assert_eq!(written.overlay_id, Some(0));
        assert_eq!(written.overlay_data, 0, "Railroad wins over Crate=yes");
    }

    #[test]
    fn wall_crate_mark_uses_building_passability_and_crate_never_overrides_data() {
        let registry = dense_registry(0, &[(0, "WALLCRATE", "Wall=yes\nLand=Wall\nCrate=yes\n")]);
        // The ground's `[Clear]` row decides.
        let rules = crate_ruleset_with_images(
            "WALLCRATE",
            "WALLCRATE",
            "WALLCRATE",
            "[Clear]\nTrack=100%\n",
        );
        let cell = (12, 13);
        let mut visible = sim_with_grid(0x14090002);
        visible
            .substrate
            .raw_cell_occupation
            .mark_ground(cell.0, cell.1, 0xFF);
        visible
            .map
            .overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(cell.0 + 1, cell.1, 0, 0);

        assert_eq!(
            validate_and_stamp_candidate_with_rules(
                &mut visible,
                &rules,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Visible
        );
        let grid = visible.map.overlay_grid.as_ref().unwrap();
        assert_eq!(grid.cell(cell.0, cell.1).overlay_data, 0x02);
        assert_eq!(grid.cell(cell.0 + 1, cell.1).overlay_data, 0x08);

        let mut blocked = sim_with_grid(0x14090003);
        let trackless =
            crate_ruleset_with_images("WALLCRATE", "WALLCRATE", "WALLCRATE", "[Clear]\nTrack=0%\n");
        assert_eq!(
            validate_and_stamp_candidate_with_rules(
                &mut blocked,
                &trackless,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost
        );
        assert_eq!(
            blocked
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .overlay_id,
            None
        );
    }

    #[test]
    fn wall_crate_mark_preserves_cell_metadata_and_publishes_retained_neighbors() {
        let registry = dense_registry(0, &[(0, "WALLCRATE", "Wall=yes\nLand=Wall\n")]);
        let rules = crate_ruleset_with_images(
            "WALLCRATE",
            "WALLCRATE",
            "WALLCRATE",
            "[Clear]\nTrack=100%\n",
        );
        let mut sim = sim_with_grid(0x1409_0004);
        let cell = (12, 13);
        let retained_owner = sim.interner.intern("RetainedOwner");
        let rubble = sim.interner.intern("RetainedRubble");
        {
            let grid = sim.map.overlay_grid.as_mut().unwrap();
            let target = grid.cell_mut_for_test(cell.0, cell.1);
            target.wall_owner = Some(retained_owner);
            target.rubble_building_type = Some(rubble);
            target.overlay_data = u8::MAX;
        }

        let result = sim.with_object_placement_scope(|sim| {
            let result = validate_and_stamp_candidate_with_rules(
                sim,
                &rules,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            );
            assert!(sim.object_placement_scope_active());
            result
        });
        assert_eq!(result, AcceptedCellResult::Visible);
        assert!(!sim.object_placement_scope_active());
        let grid = sim.map.overlay_grid.as_ref().unwrap();
        let marked = grid.cell(cell.0, cell.1);
        assert_eq!((marked.overlay_id, marked.overlay_data), (Some(0), 0));
        assert_eq!(marked.wall_owner, Some(retained_owner));
        assert_eq!(marked.rubble_building_type, Some(rubble));
        //5FC75A..775 contributes to eight neighboring Cell+122 bytes,
        //not the source; later Foot/wall cleanup consumes this retained plane.
        let counts = grid.retained_neighbor_counts();
        let at = |x: u16, y: u16| counts[usize::from(y) * usize::from(MAP) + usize::from(x)];
        assert_eq!(at(cell.0 - 1, cell.1), 1);
        assert_eq!(at(cell.0 + 1, cell.1 - 1), 1);
        assert_eq!(at(cell.0, cell.1), 0);
        assert_eq!(
            counts
                .iter()
                .map(|&count| usize::from(count))
                .sum::<usize>(),
            8
        );
        assert!(sim.dirty_cells.radar().contains(&cell));
        assert!(
            sim.dirty_cells
                .tactical_for_test()
                .contains(&(cell.0 - 1, cell.1))
        );
    }

    #[test]
    fn wall_crate_mark_clears_and_restores_nested_placement_scope_on_refusal() {
        let registry = dense_registry(0, &[(0, "WALLCRATE", "Wall=yes\nLand=Wall\n")]);
        let rules = crate_ruleset_with_images(
            "WALLCRATE",
            "WALLCRATE",
            "WALLCRATE",
            "[Clear]\nBuildable=yes\nTrack=0%\n",
        );
        let mut sim = sim_with_grid(0x1409_0005);
        let cell = (12, 13);
        sim.with_object_placement_scope(|sim| {
            sim.with_object_placement_scope(|sim| {
                assert_eq!(
                    validate_and_stamp_candidate_with_rules(
                        sim,
                        &rules,
                        &registry,
                        cell,
                        ForcedPostPrecheckFailure::None,
                    ),
                    AcceptedCellResult::Ghost,
                    "4A190B's cleared scope must not bypass Track admission"
                );
                assert!(sim.object_placement_scope_active());
            });
            assert!(sim.object_placement_scope_active());
        });
        assert!(!sim.object_placement_scope_active());
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .overlay_id,
            None
        );
    }

    #[test]
    fn land_tiberium_crate_mark_germinates_from_same_type_neighbors() {
        // OverlayClass::Mark @ 0x005FD0D9 germinates for Land 5 (Tiberium)
        // only; a Land=Road ore type keeps the ordinary zero.
        for (land, expected) in [("Tiberium", 6), ("Road", 0)] {
            let ini = IniFile::from_str(&format!(
                "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
                 [OverlayTypes]\n0=LANDORE\n\
                 [LANDORE]\nTiberium=yes\nLand={land}\n\
                 [Tiberiums]\n0=Riparius\n[Riparius]\nImage=1\n\
                 [CrateRules]\nCrateImg=LANDORE\nWoodCrateImg=LANDORE\nWaterCrateImg=LANDORE\n",
            ));
            let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
            let registry = OverlayTypeRegistry::from_ini(&ini, None);
            let rules = RuleSet::from_ini(&ini).unwrap();
            let mut sim = sim_with_grid(0x14090004);
            let cell = (12, 13);
            for neighbor in [(11, 12), (12, 12), (13, 13), (12, 14)] {
                sim.map
                    .overlay_grid
                    .as_mut()
                    .unwrap()
                    .place_overlay(neighbor.0, neighbor.1, 0, 1);
            }

            assert_eq!(
                validate_and_stamp_candidate_with_rules(
                    &mut sim,
                    &rules,
                    &registry,
                    cell,
                    ForcedPostPrecheckFailure::None,
                ),
                AcceptedCellResult::Visible
            );
            assert_eq!(
                sim.map
                    .overlay_grid
                    .as_ref()
                    .unwrap()
                    .cell(cell.0, cell.1)
                    .overlay_data,
                expected,
                "Land={land}: four matching neighbors index the retail [0,1,3,4,6,...] table"
            );
        }
    }

    fn cell_anim_crate_rules_and_registry() -> (RuleSet, OverlayTypeRegistry) {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [Colors]\nGold=43,239,255\nNeonGreen=104,241,195\n\
             [Tiberiums]\n0=Riparius\n[Riparius]\nImage=1\nColor=NeonGreen\n\
             [OverlayTypes]\n0=ANIMBOX\n[ANIMBOX]\nTiberium=yes\nCellAnim=SPARK\n\
             [CrateRules]\nCrateImg=ANIMBOX\nWoodCrateImg=ANIMBOX\nWaterCrateImg=ANIMBOX\n",
        );
        let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
        let art_ini = IniFile::from_str("[SPARK]\nRate=1\nEnd=2\nLoopCount=1\n");
        // OverlayRead5FE897 allocates SPARK after this pass's Anim sweep;
        // the next normal pass supplies its ART before ordinary live Mark.
        let mut layers = crate::rules::native_processing::RulesLayerStack::new(ini);
        layers.push(
            crate::rules::native_processing::RulesLayerKind::Scenario,
            IniFile::empty(),
        );
        let processed = layers.process_with_fixed_art(&art_ini).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        let registry = rules.overlay_registry().clone();
        let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("SPARK", 2);
        rules.install_art_data(art);
        (rules, registry)
    }

    #[test]
    fn restored_crate_regeneration_keeps_light_independent_of_depth() {
        use crate::sim::scenario_session::{ScenarioLightingProfile, ScenarioLightingState};
        use crate::sim::snapshot::GameSnapshot;
        use crate::sim::world::SnapshotProcessState;

        let (rules, registry) = cell_anim_crate_rules_and_registry();
        let profiles = crate::map::lighting::parse_lighting_profiles(&IniFile::from_str(
            "[Lighting]\nAmbient=0.80\nRed=0.91\nGreen=0.72\nBlue=0.63\n\
             Ground=0.025\nLevel=0.005\nIonAmbient=1.20\nIonGround=0.040\n",
        ));
        let mut incoming = sim_with_grid(0x14_09_0007);
        incoming.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        incoming.session.set_binary_frame_for_test(100);
        incoming
            .session
            .set_lighting_for_test(ScenarioLightingState::from_map(&profiles));
        incoming
            .session
            .lighting_mut()
            .set_selected_profile_for_test(ScenarioLightingProfile::Ion);
        incoming
            .session
            .lighting_mut()
            .set_current_ambient_for_test(profiles.ion.ambient_percent);
        incoming
            .session
            .lighting_mut()
            .set_target_ambient_for_test(profiles.ion.ambient_percent);
        let terrain = incoming.map.resolved_terrain.take().unwrap();
        incoming.install_resolved_terrain_for_new_map(terrain.clone());
        incoming
            .map
            .overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(12, 13, 0, 1);
        *incoming.crate_authority_mut_for_test().slot_mut_for_test(0) = state::CrateSlot {
            start_frame: 0,
            aux: 0,
            duration: 0,
            cell_x: 12,
            cell_y: 13,
        };
        let bytes = GameSnapshot::save(&incoming, 0, 0, "incoming-lighting.map", 0);
        let mut outgoing = sim_with_grid(0x14_09_0008);
        outgoing
            .session
            .lighting_mut()
            .normal_mut_for_test()
            .ambient_percent = 150;
        outgoing
            .session
            .lighting_mut()
            .normal_mut_for_test()
            .ground_units = 50;
        let cold_main = crate::sim::rng::MainRng::new(0x14_09_0009);

        for in_game in [false, true] {
            let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
            crate::sim::world::retain_process_state_for_load(
                &mut restored.substrate.raw_cell_occupation,
                &mut restored.session,
                &mut restored.main_rng,
                &mut restored.mapgen_rng,
                &mut restored.map.resolved_terrain,
                &mut restored.map.shared_cell_dummy,
                if in_game {
                    SnapshotProcessState::Live(&outgoing)
                } else {
                    SnapshotProcessState::Cold(&cold_main)
                },
            );
            restored.restore_after_snapshot_load().unwrap();
            restored.rebuild_caches_after_load(terrain.clone(), Default::default(), &rules);
            restored
                .restore_map_authority_after_snapshot_load(&rules, &registry, None)
                .unwrap();
            assert_eq!(restored.session.lighting().normal(), profiles.normal.into());
            assert_eq!(
                restored.session.lighting().selected_profile(),
                ScenarioLightingProfile::Ion
            );

            restored.advance_tick(&[], Some(&rules), None, Some(&registry), 67);

            let anims: Vec<_> = restored
                .substrate
                .anims
                .iter()
                .map(|(_, anim)| anim)
                .collect();
            assert_eq!(
                anims.len(),
                1,
                "the expired slot must construct its replacement CellAnim"
            );
            assert_eq!(
                anims[0].z_adjust(),
                0,
                "OverlayMark5FD1F4 copies light to FC independently of depth100"
            );
        }
    }

    #[test]
    fn ordinary_cell_anim_spawns_after_visible_or_failed_ordinary_mark() {
        let (rules, registry) = cell_anim_crate_rules_and_registry();
        let cell = (12, 13);

        let mut visible = sim_with_grid(0x14090005);
        assert_eq!(
            validate_and_stamp_candidate_with_rules(
                &mut visible,
                &rules,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Visible
        );
        let visible_anim = visible.substrate.anims.iter().next().unwrap().1;
        assert_eq!(
            visible_anim.world_coord(),
            crate::sim::anim_class::AnimWorldCoord {
                x: i32::from(cell.0) * 256 + 128 + 0x180,
                y: i32::from(cell.1) * 256 + 128 + 0x180,
                z: 0,
            }
        );
        assert_eq!(visible_anim.draw_flags(), 0x600);
        assert_eq!(
            visible_anim.remap(),
            Some(crate::sim::anim_class::AnimRemap::ColorScheme(
                crate::rules::house_colors::HouseColorIndex(1)
            )),
            "the constructed CellAnim uses the live tiberium Color scheme"
        );
        assert_eq!(
            visible_anim.z_adjust(),
            0,
            "OverlayMark5FD1F4 copies light to FC independently of depth100"
        );
        let encoded =
            crate::util::save_codec::serialize(&visible).expect("serialize CellAnim remap state");
        let restored: Simulation =
            crate::util::save_codec::deserialize(&encoded).expect("restore CellAnim remap state");
        let restored_anim = restored.substrate.anims.iter().next().unwrap().1;
        assert_eq!(restored_anim.remap(), visible_anim.remap());
        assert_eq!(restored_anim.z_adjust(), visible_anim.z_adjust());

        let mut ghost = sim_with_grid(0x14090006);
        ghost
            .substrate
            .raw_cell_occupation
            .mark_ground(cell.0, cell.1, OBJECT_OCCUPATION_BIT);
        assert_eq!(
            validate_and_stamp_candidate_with_rules(
                &mut ghost,
                &rules,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost
        );
        let ghost_anim = ghost.substrate.anims.iter().next().unwrap().1;
        assert_eq!(ghost_anim.remap(), None);
        assert_eq!(
            ghost_anim.z_adjust(),
            0,
            "failed Mark leaves the Cell without tiberium, so native skips both post-writes"
        );
        assert_eq!(
            ghost
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .overlay_id,
            None
        );

        let mut terrain_object = sim_with_grid(0x14090007);
        terrain_object
            .terrain_objects
            .cell_index_mut_for_test()
            .insert(cell, 99);
        assert_eq!(
            validate_and_stamp_candidate_with_rules(
                &mut terrain_object,
                &rules,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost
        );
        assert_eq!(terrain_object.substrate.anims.iter().count(), 0);
        assert_eq!(
            terrain_object
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .overlay_id,
            None
        );
    }

    #[test]
    fn high_bridge_crate_mark_writes_setter_data_then_falls_through_crate_override() {
        let registry = dense_registry(0x18, &[(0x18, "HIGHCRATE", "Crate=yes\n")]);
        let rules = CrateRules {
            wood_crate_img: Some("HIGHCRATE".to_owned()),
            crate_img: Some("HIGHCRATE".to_owned()),
            water_crate_img: Some("HIGHCRATE".to_owned()),
            ..CrateRules::default()
        };
        let cell = (12, 13);
        let prefilled = |seed| {
            let mut sim = sim_with_grid(seed);
            for target in [(12, 13), (12, 12), (12, 11), (12, 10), (12, 14)] {
                write_crate_mark_raw_data(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.map.resolved_terrain.as_ref(),
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    (target.0 as i16, target.1 as i16),
                    7,
                );
            }
            let _ = sim.map.overlay_grid.as_mut().unwrap().take_dirty_cells();
            sim
        };

        // The crate-image comparisons precede the high-bridge exemption
        // (0x005FCFF9..0x005FD035): a high bridge configured as the water
        // crate image asks CheckCellPassability with Float and no ignores,
        // after its setter already stored the span's data.
        let mut blocked = prefilled(0x14090008);
        blocked
            .substrate
            .raw_cell_occupation
            .mark_ground(cell.0, cell.1, 0xFF);
        blocked
            .substrate
            .raw_cell_occupation
            .mark_deck(cell.0, cell.1, 0xFF);
        assert_eq!(
            validate_and_stamp_candidate(
                &mut blocked,
                &rules,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost
        );
        let grid = blocked.map.overlay_grid.as_ref().unwrap();
        assert_eq!(grid.cell(12, 13).overlay_id, None);
        for target in [(12, 13), (12, 12), (12, 11), (12, 14)] {
            assert_eq!(grid.cell(target.0, target.1).overlay_data, 0, "{target:?}");
        }

        let mut sim = prefilled(0x14090008);
        assert_eq!(
            validate_and_stamp_candidate(
                &mut sim,
                &rules,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Visible
        );
        let grid = sim.map.overlay_grid.as_ref().unwrap();
        assert_eq!(
            (grid.cell(12, 13).overlay_id, grid.cell(12, 13).overlay_data),
            (Some(0x18), u8::MAX),
            "Crate=yes runs after the direction-0 setter writes zero"
        );
        for target in [(12, 12), (12, 11), (12, 14)] {
            assert_eq!(grid.cell(target.0, target.1).overlay_data, 0, "{target:?}");
        }
        assert_eq!(grid.cell(12, 10).overlay_data, 7, "F3 gets flags, not data");

        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let anchor = terrain.cell(12, 13).unwrap().bridge_facts;
        assert!(anchor.is_anchor_self());
        assert!(anchor.has_structural_bridge());

        let mut terrain_blocked = sim_with_grid(0x14090009);
        write_crate_mark_raw_data(
            terrain_blocked.playfield_bounds(),
            terrain_blocked.playfield_size_height(),
            terrain_blocked.map.resolved_terrain.as_ref(),
            &terrain_blocked.map.shared_cell_dummy,
            &mut terrain_blocked.map.overlay_grid,
            (12, 13),
            7,
        );
        let _ = terrain_blocked
            .map
            .overlay_grid
            .as_mut()
            .unwrap()
            .take_dirty_cells();
        terrain_blocked
            .terrain_objects
            .cell_index_mut_for_test()
            .insert(cell, 100);
        assert_eq!(
            validate_and_stamp_candidate(
                &mut terrain_blocked,
                &rules,
                &registry,
                cell,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost
        );
        assert_eq!(
            terrain_blocked
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .overlay_data,
            7,
            "TerrainClass constructor gate runs before the high setter"
        );
        assert_eq!(
            terrain_blocked
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(cell.0, cell.1)
                .unwrap()
                .bridge_facts
                .raw_flags
                & BRIDGE_FLAG_STRUCTURAL,
            0
        );
        assert!(
            terrain_blocked
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .pending_dirty_cells()
                .is_empty()
        );
    }

    #[test]
    fn direction_six_high_bridge_setter_data_precedes_land_five_override() {
        // Mark keeps the setter's nine for a high bridge (0x005FD0B4..0x005FD0CC)
        // unless Land 5 (0x005FD0D9) then stores one.
        for (land, anchor_data) in [("Road", 9), ("Tiberium", 1)] {
            let section = format!("Land={land}\n");
            let registry = dense_registry(0x19, &[(0x19, "HIGHLAND", section.as_str())]);
            let rules = CrateRules {
                wood_crate_img: Some("HIGHLAND".to_owned()),
                crate_img: Some("HIGHLAND".to_owned()),
                water_crate_img: Some("HIGHLAND".to_owned()),
                ..CrateRules::default()
            };
            let cell = (12, 13);
            let mut sim = sim_with_grid(0x1409000A);

            assert_eq!(
                validate_and_stamp_candidate(
                    &mut sim,
                    &rules,
                    &registry,
                    cell,
                    ForcedPostPrecheckFailure::None,
                ),
                AcceptedCellResult::Visible
            );
            let grid = sim.map.overlay_grid.as_ref().unwrap();
            assert_eq!(
                (grid.cell(12, 13).overlay_id, grid.cell(12, 13).overlay_data),
                (Some(0x19), anchor_data),
                "Land={land} after the direction-6 setter writes nine"
            );
            for target in [(11, 13), (10, 13), (13, 13)] {
                assert_eq!(grid.cell(target.0, target.1).overlay_data, 9, "{target:?}");
            }
        }
    }

    #[test]
    fn low_bridge_crate_mark_uses_exact_table_raw_draws_and_success_noop() {
        let registry = dense_registry(0x7A, &[(0x7A, "LOWTRIGGER", "Land=Road\n")]);
        let rules = CrateRules {
            wood_crate_img: Some("LOWTRIGGER".to_owned()),
            crate_img: Some("LOWTRIGGER".to_owned()),
            water_crate_img: Some("LOWTRIGGER".to_owned()),
            ..CrateRules::default()
        };
        let origin = (20, 20);
        let mut sim = sim_with_grid(0x14090008);
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(15, 20, 0x5E, 1);
        let mut replay = sim.scenario_rng.clone();
        let body_draws: Vec<u8> = (0..12).map(|_| (replay.next_u32() & 3) as u8).collect();

        assert_eq!(
            validate_and_stamp_candidate(
                &mut sim,
                &rules,
                &registry,
                origin,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Visible
        );
        assert_eq!(sim.scenario_rng.state(), replay.state());
        let grid = sim.map.overlay_grid.as_ref().unwrap();
        assert_eq!(
            (grid.cell(20, 20).overlay_id, grid.cell(20, 20).overlay_data),
            (Some(0x5C), 1)
        );
        assert_eq!(grid.cell(16, 19).overlay_id, Some(0x4A + body_draws[0]));
        assert_eq!(grid.cell(16, 19).overlay_data, 0);
        assert_eq!(grid.cell(19, 21).overlay_id, Some(0x4A + body_draws[11]));
        assert_eq!(grid.cell(19, 21).overlay_data, 2);
        let origin_terrain = sim
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(origin.0, origin.1)
            .unwrap();
        assert!(origin_terrain.has_bridge_deck);
        assert!(!origin_terrain.bridge_walkable);
        assert_eq!(
            origin_terrain
                .bridge_layer
                .as_ref()
                .map(|layer| layer.direction),
            Some(crate::map::resolved_terrain::BridgeDirection::Low)
        );

        let mut occupied = sim_with_grid(0x14090009);
        occupied
            .map
            .overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(20, 19, 0, 0);
        let before = occupied.scenario_rng.state();
        assert_eq!(
            validate_and_stamp_candidate(
                &mut occupied,
                &rules,
                &registry,
                origin,
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost
        );
        assert_eq!(occupied.scenario_rng.state(), before);
        assert_eq!(
            occupied
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(origin.0, origin.1)
                .overlay_id,
            None
        );
    }

    #[test]
    fn low_bridge_crate_mark_preserves_shared_dummy_overlay_alias() {
        let registry = dense_registry(0x7C, &[(0x7C, "EDGELOW", "Land=Road\n")]);
        let rules = CrateRules {
            wood_crate_img: Some("EDGELOW".to_owned()),
            crate_img: Some("EDGELOW".to_owned()),
            water_crate_img: Some("EDGELOW".to_owned()),
            ..CrateRules::default()
        };
        let mut sim = sim_with_grid(0x14090012);
        let before = sim.scenario_rng.state();

        assert_eq!(
            validate_and_stamp_candidate(
                &mut sim,
                &rules,
                &registry,
                (0, 1),
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Visible
        );
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        assert_eq!(dummy.overlay_fields(), (Some(0x60), 0));
        assert_eq!(dummy.snapshot().coord, (-1, 1));

        // A different missing coordinate aliases that same native fallback
        // cell. Its retained overlay makes the later three-probe row occupied,
        // so the real trigger cell remains an accepted timed ghost.
        assert_eq!(
            validate_and_stamp_candidate(
                &mut sim,
                &rules,
                &registry,
                (0, 2),
                ForcedPostPrecheckFailure::None,
            ),
            AcceptedCellResult::Ghost
        );
        assert_eq!(dummy.overlay_fields(), (Some(0x60), 0));
        assert_eq!(dummy.snapshot().coord, (-1, 2));
        assert_eq!(sim.scenario_rng.state(), before);
    }

    /// `OverlayClass::Mark` (`0x005FC570`) ends in its Recalc (`0x005FD200`),
    /// whose CliffBack test reads cell (0, 1)'s missing neighbours (-1, 1)
    /// and (-1, 2). An ordinary Overlay whose projection waits for its batch
    /// makes those reads inside Mark all the same, and the batch makes none.
    #[test]
    fn a_deferred_ordinary_recalc_keeps_its_neighbour_reads_inside_mark() {
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str("[General]\nCliffBackImpassability=2\n[OverlayTypes]\n0=PLAIN\n"),
            None,
        );
        let marked = |recalc: OverlayRecalc| {
            let mut sim = sim_with_grid(0x14090013);
            assert_eq!(
                super::construct_runtime_overlay(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.load_objects,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.lighting_sources,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    &CrateRules::default(),
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                    &registry,
                    (0, 1),
                    0,
                    recalc
                )
                .expect("a plain Overlay marks"),
                AcceptedCellResult::Visible
            );
            sim
        };
        let dummy = |sim: &Simulation| {
            crate::sim::world::effective_shared_cell_dummy(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
            )
            .snapshot()
            .coord
        };
        assert_eq!(dummy(&marked(OverlayRecalc::Immediate)), (-1, 2));
        let mut deferred = marked(OverlayRecalc::DeferOrdinary);
        assert_eq!(dummy(&deferred), (-1, 2));

        crate::sim::world::effective_shared_cell_dummy(
            deferred.map.resolved_terrain.as_ref(),
            &deferred.map.shared_cell_dummy,
        )
        .stamp_coord(7, 7);
        deferred.publish_tiberium_cells(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &registry,
            &[(0, 1)],
        );
        assert_eq!(dummy(&deferred), (7, 7));
    }

    #[test]
    fn ts_legacy_veins_crate_ids_are_explicit_accepted_ghosts() {
        for (id, name) in [(0x7E, "VEINS"), (0xA7, "VEINHOLE")] {
            let registry = dense_registry(id, &[(id, name, "Crate=yes\n")]);
            let rules = CrateRules {
                wood_crate_img: Some(name.to_owned()),
                crate_img: Some(name.to_owned()),
                water_crate_img: Some(name.to_owned()),
                ..CrateRules::default()
            };
            let mut sim = sim_with_grid(0x14090010 + u64::from(id));
            let before = sim.scenario_rng.state();
            assert_eq!(
                validate_and_stamp_candidate(
                    &mut sim,
                    &rules,
                    &registry,
                    (12, 13),
                    ForcedPostPrecheckFailure::None,
                ),
                AcceptedCellResult::Ghost
            );
            assert_eq!(sim.scenario_rng.state(), before);
            assert_eq!(
                sim.map
                    .overlay_grid
                    .as_ref()
                    .unwrap()
                    .cell(12, 13)
                    .overlay_id,
                None
            );
        }
    }

    #[test]
    fn crate_random_rectangle_draws_signed_reversed_ranges_then_narrows_to_i16() {
        let mut sum_one = crate::sim::rng::SimRng::new(0x1401);
        let mut sum_one_expected = sum_one.clone();
        let sum_one_frame = CrateRandomFrame {
            left: 1,
            top: 1,
            width: 0,
            height: 0,
        };
        let sum_one_cell = draw_crate_candidate(&mut sum_one, sum_one_frame);
        let expected_sum_one = (
            sum_one_expected.next_range_u32_inclusive(0, 1) as i32,
            sum_one_expected.next_range_u32_inclusive(0, 1) as i32,
        );
        assert_eq!(sum_one_cell, expected_sum_one);
        assert_eq!(sum_one.state(), sum_one_expected.state());

        let mut negative = crate::sim::rng::SimRng::new(0x1402);
        let mut negative_expected = negative.clone();
        let negative_frame = CrateRandomFrame {
            left: i32::MAX,
            top: i32::MIN,
            width: -2,
            height: -2,
        };
        let negative_cell = draw_crate_candidate(&mut negative, negative_frame);
        let expected_negative = (
            i32::MAX.wrapping_add(-3 + negative_expected.next_range_u32_inclusive(0, 3) as i32)
                as i16 as i32,
            i32::MIN.wrapping_add(-3 + negative_expected.next_range_u32_inclusive(0, 3) as i32)
                as i16 as i32,
        );
        assert_eq!(negative_cell, expected_negative);
        assert_eq!(negative.state(), negative_expected.state());

        let mut wide = crate::sim::rng::SimRng::new(0x1403);
        let mut wide_expected = wide.clone();
        let wide_frame = CrateRandomFrame {
            left: 30_000,
            top: -30_000,
            width: 70_000,
            height: 70_000,
        };
        let wide_cell = draw_crate_candidate(&mut wide, wide_frame);
        let expected_wide = (
            30_000i32.wrapping_add(wide_expected.next_range_u32_inclusive(0, 69_999) as i32) as i16
                as i32,
            (-30_000i32).wrapping_add(wide_expected.next_range_u32_inclusive(0, 69_999) as i32)
                as i16 as i32,
        );
        assert_eq!(wide_cell, expected_wide);
        assert_eq!(wide.state(), wide_expected.state());
    }

    #[test]
    fn crate_random_frame_retains_nonpositive_signed_size_for_rng_before_empty_snap() {
        let mut sim = sim_with_grid(1);
        sim.playfield_bounds_mut_for_test().as_mut().unwrap().base = 1;
        sim.set_playfield_size_height_for_test(Some(0));
        assert_eq!(
            crate_random_frame(sim.playfield_bounds(), sim.playfield_size_height()),
            Some(CrateRandomFrame {
                left: 1,
                top: 1,
                width: 0,
                height: 0,
            })
        );

        sim.playfield_bounds_mut_for_test().as_mut().unwrap().base = -3;
        sim.set_playfield_size_height_for_test(Some(-2));
        assert_eq!(
            crate_random_frame(sim.playfield_bounds(), sim.playfield_size_height()),
            Some(CrateRandomFrame {
                left: 1,
                top: 1,
                width: -6,
                height: -6,
            })
        );
    }

    #[test]
    fn gsi_01_04_crate_mixed_surface_uses_drawn_movement_and_destination_image() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);

        for drawn_is_water in [true, false] {
            let mut sim = sim_with_grid(0x1234_5678);
            crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
            let mut replay = sim.scenario_rng.clone();
            let drawn = (
                replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
                replay.next_range_u32_inclusive(1, u32::from(MAP - 1)) as u16,
            );
            assert_eq!(drawn, (14, 13));

            let destination = (15, 13);
            let wrong_movement_decoy = (13, 12);
            let mut terrain = uniform_terrain(false);
            for cell in terrain.cells_mut_for_test() {
                cell.speed_costs.float =
                    Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
                cell.speed_costs.track =
                    Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
            }
            let drawn_cell = terrain
                .cell_mut_for_test(drawn.0, drawn.1)
                .expect("drawn cell");
            drawn_cell.land_type = if drawn_is_water {
                LandType::Water.as_index()
            } else {
                LandType::Clear.as_index()
            };

            // The real destination admits the drawn-cell FNPC movement and the
            // independently selected image's Mark movement. The nearer-to-(0,0)
            // decoy admits only the opposite FNPC type, so choosing the search
            // movement from anywhere but the draw lands on the decoy.
            let destination_cell = terrain
                .cell_mut_for_test(destination.0, destination.1)
                .expect("destination cell");
            destination_cell.speed_costs.float = Some(crate::util::native_x87::NativeF32Bits::ONE);
            destination_cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
            destination_cell.land_type = if drawn_is_water {
                LandType::Clear.as_index()
            } else {
                LandType::Water.as_index()
            };
            let decoy = terrain
                .cell_mut_for_test(wrong_movement_decoy.0, wrong_movement_decoy.1)
                .expect("wrong-movement decoy");
            if drawn_is_water {
                decoy.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
            } else {
                decoy.speed_costs.float = Some(crate::util::native_x87::NativeF32Bits::ONE);
            }
            *sim.map.resolved_terrain = Some(terrain);

            let result = place_scenario_start_crates(&mut sim, &rules, registry, 1);

            assert_eq!((result.accepted, result.visible), (1, 1));
            let expected_image = if drawn_is_water { "WOOD" } else { "WATER" };
            let drawn_image = if drawn_is_water { "WATER" } else { "WOOD" };
            assert_eq!(
                cells_with_overlay(sim.map.overlay_grid.as_ref(), registry, expected_image),
                vec![destination],
                "image must follow the snapped destination surface"
            );
            assert!(
                cells_with_overlay(sim.map.overlay_grid.as_ref(), registry, drawn_image).is_empty(),
                "image must not follow the drawn surface"
            );
            assert!(
                sim.map
                    .overlay_grid
                    .as_ref()
                    .expect("overlay grid")
                    .cell(wrong_movement_decoy.0, wrong_movement_decoy.1)
                    .overlay_id
                    .is_none(),
                "movement type must follow the drawn surface"
            );
        }
    }

    #[test]
    fn gsi_01_04_crate_snap_zero_reference_uses_live_frame_modulo() {
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        let mut sim = sim_with_grid(1);
        let mut terrain = uniform_terrain(false);
        for cell in terrain.cells_mut_for_test() {
            cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
        }
        // Both preferred candidates are on ring 9. Engine ring order encounters
        // (29,11) first and (11,20) second, while nearest-to-origin would choose
        // (11,20). Native's zero reference is a sentinel, not a real target.
        terrain
            .cell_mut_for_test(29, 11)
            .expect("candidate A")
            .speed_costs
            .track = Some(crate::rules::terrain_rules::test_speed_percent(100));
        let selected = terrain.cell_mut_for_test(11, 20).expect("candidate B");
        selected.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        selected.bridge_facts.raw_flags |= BRIDGE_FLAG_STRUCTURAL;
        *sim.map.resolved_terrain = Some(terrain);

        // An ordinary overlay would fail occupancy-rect checking, but this
        // caller passes occupancy_rect_check=false. Crate placement itself
        // performs its separate no-existing-overlay check after FNPC.
        let ore = registry.id_for_name("TIB01").expect("overlay type");
        sim.map
            .overlay_grid
            .as_mut()
            .expect("overlay grid")
            .place_overlay(11, 20, ore, 0);
        let grid = PathGrid::test_all_passable(MAP, MAP);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));

        sim.session.set_binary_frame_for_test(0);
        assert_eq!(
            snap_to_passable(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                (20, 20),
                CrateSurface::Land
            ),
            Some((29, 11)),
            "frame zero selects the first preferred survivor, not nearest to (0,0)"
        );

        sim.session.set_binary_frame_for_test(1);
        assert_eq!(
            snap_to_passable(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                (20, 20),
                CrateSurface::Land
            ),
            Some((11, 20)),
            "the live frame advances modulo the preferred pool"
        );
    }

    #[test]
    fn gsi_01_04_crate_snap_requires_native_candidate_anchor_diamond() {
        let mut sim = sim_with_grid(1);
        let mut terrain = uniform_terrain(false);
        for cell in terrain.cells_mut_for_test() {
            cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
        }
        // Both candidates are valid cells inside the 40x40 terrain rectangle.
        // Ring order visits (8,3) first, but the native diamond below admits
        // (8,5) only: on flat terrain it requires 12 < x+y <= 26,
        // x-y < 14, and y-x < 6.
        terrain
            .cell_mut_for_test(8, 3)
            .expect("rectangular-only candidate")
            .speed_costs
            .track = Some(crate::rules::terrain_rules::test_speed_percent(100));
        terrain
            .cell_mut_for_test(8, 5)
            .expect("in-diamond candidate")
            .speed_costs
            .track = Some(crate::rules::terrain_rules::test_speed_percent(100));
        *sim.map.resolved_terrain = Some(terrain);
        sim.set_playfield_bounds_for_test(Some(PlayfieldBounds {
            base: 10,
            off_fc: 2,
            off_100: 1,
            off_104: 10,
            off_108: 6,
        }));
        sim.session.set_binary_frame_for_test(0);
        let grid = PathGrid::test_all_passable(MAP, MAP);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));

        assert_eq!(
            snap_to_passable(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                (9, 4),
                CrateSurface::Land
            ),
            Some((8, 5)),
            "the earlier rectangularly valid but off-diamond anchor must be rejected"
        );

        sim.set_playfield_bounds_for_test(None);
        assert_eq!(
            snap_to_passable(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                (9, 4),
                CrateSurface::Land
            ),
            None,
            "missing MapClass playfield authority must reject, not bypass"
        );
    }

    /// Every cell the same land type, every speed type passable, so the only
    /// thing the water flag can change is which crate image is chosen. Its
    /// Clear and Water land rows are [`OPEN_LAND_KEYS`], bound as a loaded map
    /// binds its rules.
    fn uniform_terrain(water: bool) -> crate::map::resolved_terrain::ResolvedTerrainGrid {
        use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
        use crate::rules::terrain_rules::{LandType, SpeedCostProfile};

        let speed_costs = SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
            track: Some(crate::util::native_x87::NativeF32Bits::ONE),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            float: Some(crate::util::native_x87::NativeF32Bits::ONE),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
            float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
            hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        };
        let land_type = if water {
            LandType::Water.as_index()
        } else {
            LandType::Clear.as_index()
        };
        let template = ResolvedTerrainCell {
            land_type,
            speed_costs,
            allows_tiberium: true,
            zone_type: zone_class::GROUND,
            base_land_type: land_type,
            base_speed_costs: speed_costs,
            ..crate::map::resolved_terrain::test_flat_cell(0, 0)
        };
        let mut cells = Vec::with_capacity(MAP as usize * MAP as usize);
        for ry in 0..MAP {
            for rx in 0..MAP {
                let mut cell = template.clone();
                cell.rx = rx;
                cell.ry = ry;
                cells.push(cell);
            }
        }
        let mut grid = ResolvedTerrainGrid::from_cells(MAP, MAP, cells);
        grid.set_land_speed_rules_for_test(&crate::rules::terrain_rules::TerrainRules::from_ini(
            &IniFile::from_str(&format!(
                "[Clear]\n{OPEN_LAND_KEYS}[Water]\n{OPEN_LAND_KEYS}"
            )),
        ));
        grid
    }

    /// The count the loader feeds the clamp: human seats only. A 1v3 skirmish
    /// asks for one crate, not four.
    #[test]
    fn gsi_01_04_crate_one_human_and_seven_ai_requests_one() {
        use crate::sim::house_state::HouseState;

        let mut sim = sim_with_grid(0x1A17_0001);
        let mut add = |name: &str, is_human: bool, passive: bool| {
            let id = sim.interner.intern(name);
            let mut house = HouseState::new(id, 0, None, is_human, 10_000, 10);
            house.set_multiplay_passive_for_test(passive);
            sim.houses.register(house);
        };
        add("Local", true, false);
        for index in 1..=7 {
            add(&format!("Computer{index}"), false, false);
        }
        add("Neutral", false, true);
        add("Special", false, true);

        let player_count = human_player_count(&sim.houses);
        assert_eq!(player_count, 1);
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=255\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        let result = place_scenario_start_crates(&mut sim, &rules, registry, player_count);
        assert_eq!(result.requested, 1);
        assert_eq!((result.accepted, result.visible), (1, 1));
    }

    #[test]
    fn scenario_start_crate_draws_exact_active_rectangle_not_session_extent_or_localsize() {
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=1\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let mut sim = sim_with_grid(0x2468);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        sim.playfield_bounds_mut_for_test().as_mut().unwrap().base = 14;
        sim.set_playfield_size_height_for_test(Some(9));
        sim.session.set_map_width_for_test(37);
        let mut replay = sim.scenario_rng.clone();
        let expected = (
            1 + replay.next_range_u32_inclusive(0, 21) as u16,
            1 + replay.next_range_u32_inclusive(0, 21) as u16,
        );
        replay.next_range_u32_inclusive(0, 0x7fff_fffe);

        let result = place_scenario_start_crates(&mut sim, &rules, registry, 1);

        assert_eq!((result.accepted, result.visible), (1, 1));
        assert_eq!(
            crate_cells(sim.map.overlay_grid.as_ref(), registry),
            vec![expected]
        );
        assert!((1..=22).contains(&expected.0) && (1..=22).contains(&expected.1));
        assert_ne!(expected, (0, 0), "draw lies outside the 1x1 LocalSize");
        assert_eq!(sim.scenario_rng.state(), replay.state());
    }
}
