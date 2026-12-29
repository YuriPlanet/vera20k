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
pub(crate) use vera20k_sim_world::sim::crates::state;

#[cfg(test)]
pub(crate) use pickup::multiplayer_eligible_slot;
#[cfg(test)]
pub(crate) use speed::apply_speed_crate;

#[cfg(test)]
pub(crate) use effects::{Multiplier, apply_multiplier_crate};

pub(crate) use effects::{HEAL_PERIOD, with_crate_heal};
pub use effects::{UPGRADE_KINDS, UpgradeKind};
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
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::ObjectPlacementScope;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::bridge_orchestrator::refresh_bridge_runtime_after_crate_mark;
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

/// An object's upgrade levels by [`UpgradeKind`], for its presentation
/// record (`presentation::upgrade_icons`).
pub fn object_upgrade_levels(entity: &crate::sim::game_entity::GameEntity) -> [u16; UPGRADE_KINDS] {
    let multipliers = &entity.seldom.crate_multipliers;
    let mut levels = [0; UPGRADE_KINDS];
    for (kind, level) in multipliers.upgrades() {
        levels[kind as usize] = level;
    }
    // Without an Upgrade Crate Limit gamemd's own arms count nothing: a
    // stock multiplier away from 1 is the one crate the object took.
    for kind in [UpgradeKind::Armor, UpgradeKind::Firepower] {
        if levels[kind as usize] == 0 && multipliers.stock_taken(kind) {
            levels[kind as usize] = 1;
        }
    }
    if levels[UpgradeKind::Speed as usize] == 0
        && entity.foot_speed.crate_multiplier() != crate::util::native_x87::NativeF64Bits::ONE
    {
        levels[UpgradeKind::Speed as usize] = 1;
    }
    levels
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
    place_scenario_start_crates_for(
        crate::sim::scenario_post_map::ScenarioPurpose::Play,
        sim,
        rules,
        overlay_registry,
        player_count,
    )
}

pub(crate) fn place_scenario_start_crates_for(
    purpose: crate::sim::scenario_post_map::ScenarioPurpose,
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    player_count: i32,
) -> Result<CratePlacement, RuntimeOverlayError> {
    place_scenario_start_crates_with_failure(
        purpose,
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
    purpose: crate::sim::scenario_post_map::ScenarioPurpose,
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
        // Crates change the live cells in placement order. Both loads need
        // the resulting bridges, but only a playable match needs routes.
        // Refresh once after the batch without spending another random draw.
        refresh_bridge_runtime_after_crate_mark(
            playfield_bounds,
            playfield_size_height,
            map.resolved_terrain.as_ref(),
            &mut map.bridge_state,
        );
        if purpose == crate::sim::scenario_post_map::ScenarioPurpose::Play {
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
    let older_phobos = rules.draws_crate_cells_as_older_phobos();
    let mut sample_playfield = rules.phobos();
    for _ in 0..MAX_PLACEMENT_ATTEMPTS {
        // Phobos' `MapClass_PlaceRandomCrate_Sampling @ 0x56BD8B` replaces the
        // stock `MapRect` draw with a diamond draw over `MapClass::VisibleRect`
        // (`MapClass+0xFC`, the map's `[Map] LocalSize=` playfield rectangle).
        // VERA samples that same playfield uniformly by rejecting draws over
        // the stock `MapRect` square until one lies inside `IsCellInPlayfield`,
        // removing the border bias the stock draw plus snap produces; stock
        // play keeps the stock draw.
        let drawn = if older_phobos {
            let Some(cell) =
                draw_local_size_cell(&mut *rng, playfield_bounds, map.resolved_terrain.as_ref())
            else {
                continue;
            };
            cell
        } else if sample_playfield {
            if let Some(cell) = draw_playfield_candidate(
                &mut *rng,
                frame,
                playfield_bounds,
                playfield_size_height,
                map.resolved_terrain.as_ref(),
            ) {
                cell
            } else {
                // Stop retrying the playfield rejection search once a malformed
                // or tiny playfield misses, so outer attempts stay bounded.
                sample_playfield = false;
                draw_crate_candidate(&mut *rng, frame)
            }
        } else {
            draw_crate_candidate(&mut *rng, frame)
        };

        // The drawn cell's own land type selects the snap, before any snapping
        // happens. A draw outside the grid takes the land branch, matching the
        // native fallback cell.
        let movement_surface = crate_surface_at_packed(
            playfield_bounds,
            playfield_size_height,
            map.resolved_terrain.as_ref(),
            drawn,
        );
        // Phobos `MapClass_PlaceRandomCrate_Sampling @ 0x56BD8B`: a drawn
        // Water cell is skipped outright when `CrateOnlyOnLand` is on, before
        // any snapping. The draw above is already Phobos' playfield sample
        // when the switch is on.
        if rules.phobos()
            && rules.crate_rules.crate_only_on_land
            && movement_surface == CrateSurface::Water
        {
            continue;
        }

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

/// How many draws a Phobos game may spend finding a cell inside the playfield.
/// Rejection keeps the distribution uniform; a playfield that never accepts
/// (none exist in a valid map) stops the tick rather than looping forever.
const PLAYFIELD_DRAWS: u32 = 4096;

/// `MapClass_PlaceRandomCrate_Sampling @ 0x56BD8B`: draw uniformly over the
/// scenario's playfield cells (`[Map] LocalSize=`). The stock `MapRect` square
/// also covers cells outside `IsCellInPlayfield`, and the later `NearByLocation`
/// pulls them back to the border, so the stock sampler overweights the edge.
/// Rejection over that same square gives every playfield cell the same chance.
/// `None` when the playfield is absent, empty, or too small to hit in
/// [`PLAYFIELD_DRAWS`]; the caller then falls back to the stock draw.
fn draw_playfield_candidate(
    rng: &mut crate::sim::rng::SimRng,
    frame: CrateRandomFrame,
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<(i32, i32)> {
    let bounds = playfield_bounds?;
    playfield_size_height?;
    if bounds.off_104 <= 0 || bounds.off_108 < 0 {
        return None;
    }
    for _ in 0..PLAYFIELD_DRAWS {
        let (x, y) = draw_crate_candidate(rng, frame);
        // A Size diamond reaches past the `[Map] Size` grid edges; those
        // coordinates have no CellClass and the Mark would only ghost them.
        let on_grid = match terrain {
            None => true,
            Some(terrain) => match (u16::try_from(x), u16::try_from(y)) {
                (Ok(x), Ok(y)) => terrain.cell(x, y).is_some(),
                _ => false,
            },
        };
        if on_grid && cell_is_in_playfield_height_aware((x, y), playfield_bounds, terrain) {
            return Some((x, y));
        }
    }
    None
}

/// One attempt of Phobos 0.4.0.2's hook at `0x0056BD8B`: a random row and
/// column of the `[Map] LocalSize=` diamond, turned into a cell. `None` when
/// that is no playable cell; both numbers are spent all the same.
fn draw_local_size_cell(
    rng: &mut crate::sim::rng::SimRng,
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<(i32, i32)> {
    let bounds = playfield_bounds?;
    let across = (2 * bounds.off_fc - bounds.base)
        .wrapping_add(rng.next_range_i32_inclusive(0, 2 * bounds.off_104));
    let down = (2 * bounds.off_100 + bounds.base)
        .wrapping_add(rng.next_range_i32_inclusive(0, 2 * bounds.off_108 + 2));
    let x = i32::from(((across + down) / 2) as i16);
    let y = i32::from(((down - across) / 2) as i16);
    let on_grid = terrain.is_none_or(|terrain| {
        matches!((u16::try_from(x), u16::try_from(y)), (Ok(x), Ok(y)) if terrain.cell(x, y).is_some())
    });
    (on_grid && cell_is_in_playfield_height_aware((x, y), playfield_bounds, terrain))
        .then_some((x, y))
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
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &CrateRules,
    full_rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    cell: (u16, u16),
    selected_id: crate::rules::overlay_types::OverlayId,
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
) -> Option<crate::rules::overlay_types::OverlayId> {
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
) -> (Option<crate::rules::overlay_types::OverlayId>, u8) {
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
            crate::sim::scenario_post_map::ScenarioPurpose::Play,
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
        houses: &Houses,
        map: &mut WorldMap,
        dirty_cells: &mut DirtyCells,
        alpha_shapes: &mut AlphaShapes,
        crate_rules: &CrateRules,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        cell: (u16, u16),
        selected: crate::rules::overlay_types::OverlayId,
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

    use std::fmt::Write as _;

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
            let default_low_bridge =
                crate::rules::overlay_types::is_bridge_overlay_index(id as u16)
                    && !crate::rules::overlay_types::is_high_bridge_index(id as u16);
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
        sim.scenario_rng = crate::sim::rng::SimRng::new(seed);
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
        sim.map.overlay_grid = Some(OverlayGrid::new(MAP, MAP));
        sim.map.resolved_terrain = Some(uniform_terrain(false));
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

    #[cfg(tests_sim_c_g)]
    #[test]
    fn map_picture_places_identical_crates_without_movement_grids() {
        use crate::sim::scenario_post_map::ScenarioPurpose;

        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=12\nCrateOnlyOnLand=no\n");
        let registry = rules.overlay_registry();
        let size = i32::from(MAP);
        let bounds = PlayfieldBounds::from_raw_local_size(size, size, [0, 0, 20, 20]);
        for seed in [0, 37, 2026] {
            let mut play = sim_with_grid(seed);
            play.set_playfield_bounds_for_test(Some(bounds));
            play.set_playfield_size_height_for_test(Some(size));
            let mut still = play.clone();
            assert!(play.rebuild_dynamic_navigation(&rules));
            let expected = place_scenario_start_crates(&mut play, &rules, registry, 12);
            let actual = super::place_scenario_start_crates_for(
                ScenarioPurpose::MapPicture,
                &mut still,
                &rules,
                registry,
                12,
            )
            .unwrap();

            assert!(expected.visible > 0);
            assert_eq!(actual, expected);
            assert_eq!(
                crate_cells(still.map.overlay_grid.as_ref(), registry),
                crate_cells(play.map.overlay_grid.as_ref(), registry)
            );
            assert_eq!(still.scenario_rng.state(), play.scenario_rng.state());
            assert!(still.map.path_grid.is_none());
            assert!(still.map.zone_grid.is_none());
        }
    }

    #[cfg(tests_sim_c_g)]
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

    /// Phobos `MapClass_PlaceRandomCrate_Sampling @ 0x56BD8B`: with
    /// `CrateOnlyOnLand` on, a drawn Water cell is skipped instead of snapped;
    /// a stock game still places a water crate there.
    #[cfg(tests_sim_c_g)]
    #[test]
    fn phobos_crate_only_on_land_skips_every_water_draw() {
        let grid = PathGrid::test_all_passable(MAP, MAP);
        for (extra, expected) in [
            ("CrateMinimum=1\nCrateMaximum=1\n", 1),
            ("CrateMinimum=1\nCrateMaximum=1\nCrateOnlyOnLand=yes\n", 0),
        ] {
            let rules = crate_ruleset(extra);
            let registry = rules.overlay_registry();
            let mut sim = sim_with_grid(0x0BAD_5EED);
            crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
            sim.map.resolved_terrain = Some(uniform_terrain(true));

            let result = place_scenario_start_crates(&mut sim, &rules, registry, 1);

            assert_eq!(result.accepted, expected, "{extra}");
            assert_eq!(result.visible, expected, "{extra}");
        }
    }

    /// Phobos' sampler is unconditional while Phobos plays: rejection over the
    /// stock `MapRect` square against `IsCellInPlayfield` gives every playfield
    /// cell the same chance, instead of the border bias the stock draw plus
    /// snap produces.
    #[cfg(tests_sim_c_g)]
    #[test]
    fn phobos_crates_sample_the_playfield_uniformly() {
        let size = i32::from(MAP);
        // A LocalSize that keeps the whole playfield inside the 40x40 fixture
        // terrain: the Size diamond of a 40-cell map reaches past coordinate
        // 40, but these crate draws must land on cells the fixture has.
        let bounds = PlayfieldBounds::from_raw_local_size(size, size, [0, 0, 20, 20]);
        let rules = crate_ruleset("CrateMinimum=1\nCrateMaximum=12\nCrateOnlyOnLand=no\n");
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let mut sim = sim_with_grid(0x0BAD_5EED);
        sim.set_playfield_bounds_for_test(Some(bounds));
        sim.set_playfield_size_height_for_test(Some(size));
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        assert!(rules.phobos(), "crate keys must turn Phobos on");

        let mut rng = sim.scenario_rng.clone();
        let frame = crate_random_frame(Some(bounds), Some(size)).expect("map rect");
        let mut distinct = std::collections::BTreeSet::new();
        for _ in 0..64 {
            let cell = draw_playfield_candidate(
                &mut rng,
                frame,
                Some(bounds),
                Some(size),
                sim.map.resolved_terrain.as_ref(),
            )
            .expect("playfield cell");
            assert!(cell_is_in_playfield_height_aware(
                cell,
                Some(bounds),
                sim.map.resolved_terrain.as_ref()
            ));
            distinct.insert(cell);
        }
        assert!(
            distinct.len() > 8,
            "the sampler is not spreading: {distinct:?}"
        );

        let result = place_scenario_start_crates(&mut sim, &rules, registry, 12);

        assert_eq!(result.accepted, 12, "{result:?}");
        let cells = cells_with_overlay(sim.map.overlay_grid.as_ref(), registry, "WOOD");
        assert_eq!(cells.len(), 12, "{cells:?}");
        for &(x, y) in &cells {
            assert!(
                cell_is_in_playfield_height_aware(
                    (i32::from(x), i32::from(y)),
                    Some(bounds),
                    sim.map.resolved_terrain.as_ref()
                ),
                "placed ({x}, {y}) outside the playfield"
            );
        }
    }

    /// The clients' Phobos (`0x0056BD8B`) takes two numbers for each attempt,
    /// and the attempt is lost when they give no playable cell.
    #[cfg(tests_sim_c_g)]
    #[test]
    fn a_recorded_crate_spends_two_draws_on_each_attempt() {
        use crate::rules::cncnet_client::CncnetClient;
        use crate::rules::recording_rules::RecordingRules;
        let size = i32::from(MAP);
        let bounds = PlayfieldBounds::from_raw_local_size(size, size, [3, 4, 20, 18]);
        let mut rules = crate_ruleset("CrateOnlyOnLand=no\n");
        let registry = rules.overlay_registry().clone();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let (mut most_attempts, mut own_draws) = (0, false);
        for seed in 0..40 {
            let mut place = |client: Option<CncnetClient>| {
                rules.set_recording_for_test(client.map(RecordingRules::new));
                let mut sim = sim_with_grid(seed);
                sim.set_playfield_bounds_for_test(Some(bounds));
                sim.set_playfield_size_height_for_test(Some(size));
                crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
                let result = place_scenario_start_crates(&mut sim, &rules, &registry, 1);
                assert_eq!(result.visible, 1);
                let slot = sim.crate_authority().slots()[0];
                let cell = (i32::from(slot.cell_x), i32::from(slot.cell_y));
                (cell, sim.scenario_rng.state())
            };
            let mut rng = crate::sim::rng::SimRng::new(seed);
            let mut attempts = 0;
            let expected = loop {
                attempts += 1;
                let across = 2 * 3 - size + rng.next_range_i32_inclusive(0, 2 * 20);
                let down = 2 * 4 + size + rng.next_range_i32_inclusive(0, 2 * 18 + 2);
                let cell = ((across + down) / 2, (down - across) / 2);
                let on_grid = cell.0 < size && cell.1 < size;
                if on_grid && bounds.contains_height_aware_packed(cell.0, cell.1, 0, 0) {
                    break cell;
                }
            };
            most_attempts = most_attempts.max(attempts);
            rng.next_range_u32_inclusive(0, 0x7fff_fffe);
            for client in CncnetClient::ALL {
                assert_eq!(place(Some(client)), (expected, rng.state()), "seed {seed}");
            }
            own_draws |= place(None) != (expected, rng.state());
        }
        assert!(most_attempts > 1, "no attempt was lost");
        assert!(own_draws, "every other match draws in its own way");
    }

    /// `[General] Phobos=no` is the outer answer: the key is read but must not
    /// skip a water draw.
    #[cfg(tests_sim_c_g)]
    #[test]
    fn phobos_master_switch_off_keeps_crate_only_on_land_off() {
        let rules = crate_ruleset(
            "CrateMinimum=1\nCrateMaximum=1\nCrateOnlyOnLand=yes\n[General]\nPhobos=no\n",
        );
        let registry = rules.overlay_registry();
        let grid = PathGrid::test_all_passable(MAP, MAP);
        let mut sim = sim_with_grid(0x0BAD_5EED);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        sim.map.resolved_terrain = Some(uniform_terrain(true));

        let result = place_scenario_start_crates(&mut sim, &rules, registry, 1);

        assert_eq!(
            result.visible, 1,
            "Phobos=no must keep the stock water crate"
        );
    }

    /// `MapClass::Place_Crate @ 0x0056BEC0`: one commit at the snapped
    /// requested cell with only the slot timer's draw; a fixed powerup lands
    /// in the overlay data byte, the random one (`0x14`) leaves the Mark's.
    #[cfg(tests_sim_c_g)]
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

    /// Mark5FD065..5FD070 passes both ignore flags0 for the crate pointers.
    ///483558..483570 therefore refuses every nonzero raw occupation bit.
    /// The scenario-start snap never returns an occupied Cell, so this enters
    /// at the slot.
    #[cfg(tests_sim_c_g)]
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
    #[cfg(tests_sim_c_g)]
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

    #[cfg(tests_sim_c_g)]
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

    #[cfg(tests_sim_c_g)]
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

    #[cfg(tests_sim_c_g)]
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

    #[cfg(tests_sim_c_g)]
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

    /// `OverlayClass::Mark` (`0x005FC570`) ends in its Recalc (`0x005FD200`),
    /// whose CliffBack test reads cell (0, 1)'s missing neighbours (-1, 1)
    /// and (-1, 2). An ordinary Overlay whose projection waits for its batch
    /// makes those reads inside Mark all the same, and the batch makes none.
    #[cfg(tests_sim_c_g)]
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

    #[cfg(tests_sim_c_g)]
    #[test]
    fn crate_authority_every_raw_word_changes_the_hash() {
        use crate::sim::crates::state::CrateSlot;
        use crate::sim::world::Simulation;

        let baseline_current = Simulation::new().state_hash();
        for slot in [
            CrateSlot {
                start_frame: 8,
                ..CrateSlot::default()
            },
            CrateSlot {
                aux: 9,
                ..CrateSlot::default()
            },
            CrateSlot {
                duration: -10,
                ..CrateSlot::default()
            },
            CrateSlot {
                cell_x: -11,
                ..CrateSlot::default()
            },
            CrateSlot {
                cell_y: 12,
                ..CrateSlot::default()
            },
        ] {
            let mut changed = Simulation::new();
            *changed.crate_authority_mut_for_test().slot_mut_for_test(73) = slot;
            assert_ne!(baseline_current, changed.state_hash());
        }
    }

    #[cfg(tests_sim_c_g)]
    #[test]
    fn crate_authority_is_excluded_from_retail_multiplayer_checksum() {
        use crate::sim::crates::state::CrateSlot;
        use crate::sim::world::Simulation;

        let mut baseline = Simulation::with_seed(0x1414);
        let mut changed = Simulation::with_seed(0x1414);
        *changed.crate_authority_mut_for_test().slot_mut_for_test(4) = CrateSlot {
            start_frame: i32::MAX,
            aux: u32::MAX,
            duration: i32::MIN,
            cell_x: -7,
            cell_y: 31,
        };
        assert_eq!(
            baseline
                .retail_multiplayer_checksum()
                .expect("baseline checksum"),
            changed
                .retail_multiplayer_checksum()
                .expect("changed checksum")
        );
    }
}
