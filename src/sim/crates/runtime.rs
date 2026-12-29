//! Live crate slot clear, identity-specific overlay removal, and the per-tick
//! `CrateRegen` scan.
//!
//! `MapClass__UpdateCrateRegenTimers @ 0x0056BBE0` maintains the 256 persistent
//! crate slots alongside pickup removal at `0x0056C020`. `LogicClass__PerTickUpdate
//! @ 0x0055AFB0` calls it once per tick at `0x0055B65A`, after
//! `AlphaShapeClass::PurgeDisabled` and before the Tactical, Factory and House
//! callbacks, and it does nothing at all unless the game mode is nonzero and the
//! lobby Crates option byte is set.
//!
//! One ascending pass over all 256 slots expires every slot whose timer is up.
//! Each expiry runs `CrateSlot__ClearAndPreserveTimer @ 0x004A1750` — which
//! removes the crate overlay from the cell, frees the coordinate and rebases the
//! remaining duration — and then exactly one
//! `MapClass__PlaceCrateAtRandomCell @ 0x0056BD40`, the same placer scenario
//! start uses. Because the clear always frees the slot the scan is standing on,
//! the placer's lowest-free scan can only reinstall at an index at or below it:
//! a replacement is never revisited later in the same pass, and there is no
//! cascade. Several slots can still expire in one pass, each spending its own
//! placement draws in ascending slot order.
//!
//! ## Dependency rules
//! Part of `sim/` — depends on `rules/`, `map/` grid types and other `sim/`
//! modules only. Never on render/, ui/, audio/, net/.

use crate::rules::crate_rules::CrateRules;
use crate::rules::overlay_types::{OverlayId, OverlayTypeRegistry};
use crate::rules::rule_policy::AuthoredCratePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::overlay_mark_host::RuntimeOverlayError;

use super::state::CRATE_SLOT_CAPACITY;
use super::{
    CrateMarkCellRef, ForcedPostPrecheckFailure, OneCrateResult, place_one_random_crate,
    resolve_crate_mark_cell,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::crates::CrateAuthority;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::ObjectPlacementScope;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::crate_slot_updates;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::map_cell_in_bounds;

/// Outcome of one `MapClass__UpdateCrateRegenTimers` pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CrateRegeneration {
    /// Slots whose timer expired and were cleared this pass.
    pub expired: u32,
    /// Replacement placer calls that took a slot, including timed ghosts.
    pub accepted: u32,
    /// Replacement calls that installed a visible overlay.
    pub visible: u32,
}

/// `CrateSlot__RemoveCrateOverlayFromCell @ 0x004A1AA0`.
///
/// Native order is `MapClass::In_Bounds @ 0x00568300`,
/// `MapClass::Get_CellClass @ 0x005657A0`, the `CellClass+0x44` identity test at
/// `0x004A1ACD..0x004A1AFE`, one screen-dirty request, and only then the two
/// field writes. The identity test is exact pointer equality against the three
/// live `RulesClass` crate images at `Rules+0xF8`, `+0xFC` and `+0x100` — an
/// unrelated overlay, or a crate overlay after the images were re-read to other
/// names, is left alone and the caller still frees the slot.
///
/// The rectangle union and `TacticalClass::DirtyScreenRect(..., force = 0)` at
/// `0x004A1B04..0x004A1BDC` are screen-space presentation; the sim-visible
/// effect is exactly `CellClass+0x44 = -1` and `CellClass+0x11E = 0`, published
/// through the OverlayGrid dirty receipt.
fn remove_crate_overlay_from_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    cell: (i16, i16),
) -> bool {
    if !map_cell_in_bounds(playfield_bounds, playfield_size_height, cell) {
        return false;
    }
    let cell_ref = resolve_crate_mark_cell(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlay_grid.as_ref(),
        cell,
    );
    let overlay_id = match &cell_ref {
        CrateMarkCellRef::Real(rx, ry) => overlay_grid
            .as_ref()
            .and_then(|grid| grid.cell(*rx, *ry).overlay_id),
        CrateMarkCellRef::Dummy(dummy) => dummy.overlay_fields().0,
    };
    let Some(overlay_id) = overlay_id else {
        return false;
    };
    if !is_live_crate_image(&rules.crate_rules, registry, overlay_id) {
        return false;
    }
    clear_crate_overlay_fields(overlay_grid, cell_ref)
}

fn clear_crate_overlay_fields(
    overlay_grid: &mut Option<OverlayGrid>,
    cell_ref: CrateMarkCellRef,
) -> bool {
    match cell_ref {
        CrateMarkCellRef::Real(rx, ry) => overlay_grid
            .as_mut()
            .is_some_and(|grid| grid.clear_crate_mark_fields(rx, ry)),
        CrateMarkCellRef::Dummy(dummy) => {
            dummy.set_overlay_fields(None, 0);
            true
        }
    }
}

/// `MapClass` pickup removal at `0x0056C020`, called by Cell481A00 before
/// replacement generation and the selected effect. Native comparisons:
/// `tools/spatial_oracle/crate_pickup.json` (removal-reaching rows).
///
/// Stock multiplayer clears only the first occupied slot with this coordinate. A
/// missing slot leaves even a visible crate untouched. Solo instead looks up
/// the cell directly, without the In_Bounds diamond test, and accepts any
/// OverlayType whose Crate flag is set; it never modifies runtime slots.
/// A scenario that also keeps authored crates can clear an unregistered one.
pub(super) fn remove_pickup_crate(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    session: &ScenarioSession,
    rng: &mut SimRng,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    crate_authority: &mut CrateAuthority,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    cell: (i16, i16),
) -> bool {
    let policy = session.rule_policy();
    if policy.uses_match_crates() {
        if let Some(index) = crate_authority
            .slots()
            .iter()
            .position(|slot| !slot.is_empty() && (slot.cell_x, slot.cell_y) == cell)
        {
            return clear_crate_slot(
                playfield_bounds,
                playfield_size_height,
                rng,
                terrain,
                shared_cell_dummy,
                overlay_grid,
                crate_authority,
                rules,
                registry,
                index,
                session.binary_frame() as i32,
            );
        }
        if policy.crates() == AuthoredCratePolicy::Skip {
            return false;
        }
    }
    let cell_ref = resolve_crate_mark_cell(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlay_grid.as_ref(),
        cell,
    );
    let overlay_id = match &cell_ref {
        CrateMarkCellRef::Real(rx, ry) => overlay_grid
            .as_ref()
            .and_then(|grid| grid.cell(*rx, *ry).overlay_id),
        CrateMarkCellRef::Dummy(dummy) => dummy.overlay_fields().0,
    };
    if !overlay_id
        .and_then(|id| registry.flags(id))
        .is_some_and(|flags| flags.crate_type)
    {
        return false;
    }
    clear_crate_overlay_fields(&mut *overlay_grid, cell_ref)
}

/// The map cell at `cell` when it holds an overlay that a crate's removal may
/// take, for a match that updates the cell then
/// ([`RuleSet::crate_removal_updates_cell`]).
pub(super) fn crate_cell_to_update(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    map: &WorldMap,
    rules: &RuleSet,
    cell: (i16, i16),
) -> Option<(u16, u16)> {
    if !rules.crate_removal_updates_cell()
        || !map_cell_in_bounds(playfield_bounds, playfield_size_height, cell)
    {
        return None;
    }
    let overlays = map.overlay_grid.as_ref()?;
    let at = resolve_crate_mark_cell(
        playfield_bounds,
        playfield_size_height,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        Some(overlays),
        cell,
    );
    match at {
        CrateMarkCellRef::Real(rx, ry) => overlays.cell(rx, ry).overlay_id.map(|_| (rx, ry)),
        CrateMarkCellRef::Dummy(_) => None,
    }
}

/// Recalc of `cell` ([`crate_cell_to_update`]) if its crate's overlay went,
/// before a new crate is placed. The zones stay as they are.
pub(super) fn update_cleared_crate_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    map: &mut WorldMap,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    cell: Option<(u16, u16)>,
) {
    if let Some((rx, ry)) = cell
        && let Some(overlays) = map.overlay_grid.as_mut()
        && overlays.cell(rx, ry).overlay_id.is_none()
        && let Some(terrain) = map.resolved_terrain.as_mut()
    {
        overlays.recalculate_runtime_cell(terrain, registry, (rx, ry));
        if let Some(cell) = terrain.cell(rx, ry) {
            map.dynamic_terrain_cells.record(cell);
        }
        crate::sim::world::publish_recalculated_cells(
            playfield_bounds,
            &substrate.entities,
            interner,
            &mut map.zone_grid,
            &mut map.path_grid,
            &mut map.structure_navigation_cells,
            map.resolved_terrain.as_ref(),
            map.bridge_state.as_ref(),
            map.overlay_grid.as_ref(),
            rules,
            &[(rx, ry)],
        );
    }
}

/// Exact `Rules+0xF8`/`+0xFC`/`+0x100` pointer identity, expressed over the
/// OverlayType ids those three `RulesClass` image pointers resolve to. A rules
/// image that names no live OverlayType is a null pointer natively and can
/// never match a live cell identity.
fn is_live_crate_image(
    rules: &CrateRules,
    registry: &OverlayTypeRegistry,
    overlay_id: OverlayId,
) -> bool {
    [
        rules.wood_crate_img.as_deref(),
        rules.crate_img.as_deref(),
        rules.water_crate_img.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|name| registry.id_for_name(name))
    .any(|id| id == overlay_id)
}

/// `CrateSlot__ClearAndPreserveTimer @ 0x004A1750`.
///
/// An already-empty coordinate returns false with no mutation at all — no
/// removal attempt and no timer touch (`0x004A1754..0x004A176F`). Otherwise the
/// overlay removal runs first, its result is discarded, and the coordinate is
/// freed unconditionally. The timer is then rebased only when a start frame is
/// live: an unexpired timer keeps `duration - elapsed`, an already-expired one
/// is zeroed at `0x004A17AB`, and a slot that is already paused at `start == -1`
/// keeps its stored duration untouched.
fn clear_crate_slot(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    rng: &mut SimRng,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    crate_authority: &mut CrateAuthority,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    slot_index: usize,
    current_frame: i32,
) -> bool {
    let slot = crate_authority.slots()[slot_index];
    if slot.is_empty() {
        return false;
    }
    let _ = remove_crate_overlay_from_cell(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        &mut *overlay_grid,
        rules,
        registry,
        (slot.cell_x, slot.cell_y),
    );
    crate_slot_updates(&mut *rng, &mut *crate_authority)
        .clear_and_preserve_timer(slot_index, current_frame);
    true
}

/// `MapClass__UpdateCrateRegenTimers @ 0x0056BBE0`.
///
/// The two gate reads at `0x0056BBE0` and `0x0056BBEC` are the live game mode
/// and the lobby Crates option; either one clear makes the whole call a no-op,
/// so paused crates never regenerate and never spend a draw. The scan itself is
/// a fixed ascending walk of the 256 slots on the pre-increment frame counter,
/// the same one the accepted-placement timer stored as its start.
pub(crate) fn tick_crate_regeneration(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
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
) -> Result<CrateRegeneration, RuntimeOverlayError> {
    let mut result = CrateRegeneration::default();
    if !session.rule_policy().uses_match_crates() || !session.game_options().crates {
        return Ok(result);
    }
    let current_frame = session.binary_frame() as i32;
    for index in 0..CRATE_SLOT_CAPACITY {
        // Reload the live slot: an earlier expiry in this same pass may have
        // reinstalled a crate at or below this index.
        let slot = map.crate_authority.slots()[index];
        // `0x0056BC1C..0x0056BC35`: a paused slot expires once its stored
        // time is zero, and then on every tick until a crate takes it.
        if slot.is_empty() || !slot.timer().expired(current_frame) {
            continue;
        }
        result.expired = result.expired.wrapping_add(1);
        let crate_cell = crate_cell_to_update(
            playfield_bounds,
            playfield_size_height,
            map,
            rules,
            (slot.cell_x, slot.cell_y),
        );
        clear_crate_slot(
            playfield_bounds,
            playfield_size_height,
            &mut *rng,
            map.resolved_terrain.as_ref(),
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.crate_authority,
            rules,
            overlay_registry,
            index,
            current_frame,
        );
        update_cleared_crate_cell(
            playfield_bounds,
            substrate,
            interner,
            map,
            rules,
            overlay_registry,
            crate_cell,
        );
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
            ForcedPostPrecheckFailure::None,
        )? {
            OneCrateResult::HardRejected => {}
            OneCrateResult::AcceptedGhost => result.accepted = result.accepted.wrapping_add(1),
            OneCrateResult::AcceptedVisible => {
                result.accepted = result.accepted.wrapping_add(1);
                result.visible = result.visible.wrapping_add(1);
            }
        }
    }
    Ok(result)
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    use crate::sim::crates::state::CrateSlot;

    use super::super::tests::{crate_ruleset, sim_with_grid};

    /// A crate whose overlay turned the ground to water runs out of time, and
    /// the next one's first draw is the same cell. The original still finds
    /// water there and puts the water image down; both recorded clients gave
    /// the cell its own land back before.
    #[test]
    fn a_recording_recalculates_a_cell_before_the_next_crate() {
        use crate::rules::cncnet_client::CncnetClient;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::recording_rules::RecordingRules;
        use crate::rules::terrain_rules::LandType;
        let ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [CrateRules]\nCrateImg=WCRATE\nWoodCrateImg=WOOD\nWaterCrateImg=WCRATE\n\
             [OverlayTypes]\n0=WCRATE\n1=WOOD\n[WOOD]\nCrate=yes\nLand=Rough\n\
             [WCRATE]\nCrate=yes\nLand=Water\n\
             [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\n\
             [Rough]\nFoot=100%\nTrack=80%\nWheel=50%\nFloat=0%\n",
        );
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        let rough = LandType::Rough.as_index();
        for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
            let mut rules = RuleSet::from_ini(&ini).unwrap();
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let mut sim = sim_with_grid(17);
            let mut terrain = sim.map.resolved_terrain.take().unwrap();
            terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
            let cell = terrain.cell_mut_for_test(15, 15).unwrap();
            cell.land_type = rough;
            cell.base_land_type = rough;
            cell.speed_costs = rules.terrain_rules.row(LandType::Rough).speed_costs;
            cell.base_speed_costs = cell.speed_costs;
            sim.install_resolved_terrain_for_new_map(terrain);
            sim.session.set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
            );
            let grid = sim.map.overlay_grid.as_mut().unwrap();
            grid.place_overlay(15, 15, 0, 10);
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            grid.recalculate_runtime_cell(terrain, &registry, (15, 15));
            assert_eq!(
                terrain.cell(15, 15).unwrap().land_type,
                LandType::Water.as_index()
            );
            assert!(sim.rebuild_dynamic_navigation(&rules));
            *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot {
                cell_x: 15,
                cell_y: 15,
                start_frame: 0,
                duration: 0,
                aux: 0,
            };
            let frame = super::super::crate_random_frame(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
            )
            .unwrap();
            let seed = (0..100_000)
                .find(|&seed| {
                    super::super::draw_crate_candidate(&mut SimRng::new(seed), frame) == (15, 15)
                })
                .unwrap();
            sim.scenario_rng = SimRng::new(seed);
            let regeneration = tick_crate_regeneration(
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
                &rules,
                &registry,
            )
            .unwrap();
            assert_eq!((regeneration.expired, regeneration.visible), (1, 1));
            let grid = sim.map.overlay_grid.as_ref().unwrap();
            assert_eq!(
                grid.cell(15, 15).overlay_id,
                Some(if client.is_some() { 1 } else { 0 }),
                "{client:?}"
            );
        }
    }

    #[test]
    fn user_load_retains_removed_crate_land_without_resetting_snapshots() {
        use crate::map::resolved_terrain::{SavedTerrainError, SavedTerrainTemplate};
        use crate::rules::ini_parser::IniFile;
        use crate::rules::terrain_rules::LandType;
        use crate::sim::snapshot::GameSnapshot;
        use crate::util::save_codec;

        // Same Water-over-Rough state as shipped XMP25MW. Removal4A1AA0
        // precedes saving here, so no current overlay can explain saved Land.
        let ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [CrateRules]\nCrateImg=WCRATE\nWoodCrateImg=WCRATE\nWaterCrateImg=WCRATE\n\
             [OverlayTypes]\n0=WCRATE\n[WCRATE]\nCrate=yes\nLand=Water\n\
             [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\n\
             [Rough]\nFoot=100%\nTrack=80%\nWheel=50%\nFloat=0%\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        let mut sim = sim_with_grid(17);
        let mut baseline = sim.map.resolved_terrain.take().unwrap();
        baseline.set_land_speed_rules_for_test(&rules.terrain_rules);
        let cell = baseline.cell_mut_for_test(15, 15).unwrap();
        cell.land_type = 7;
        cell.base_land_type = 7;
        cell.speed_costs = rules.terrain_rules.row(LandType::Rough).speed_costs;
        cell.base_speed_costs = cell.speed_costs;
        sim.install_resolved_terrain_for_new_map(baseline.clone());
        // A retained replacement record can predate the later overlay. Its
        // stale effective Land must not override the actual saved Cell value.
        sim.map.dynamic_terrain_cells.record(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .cell(15, 15)
                .unwrap(),
        );
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(15, 15, 0, 10);
        crate::sim::overlay_grid::recalc_overlay_passability(
            sim.map.overlay_grid.as_mut().unwrap(),
            sim.map.resolved_terrain.as_mut().unwrap(),
            &registry,
            15,
            15,
        );
        let slot = CrateSlot {
            start_frame: 30,
            aux: 0x1234,
            duration: 80,
            cell_x: 15,
            cell_y: 15,
        };
        *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = slot;
        assert!(sim.rebuild_dynamic_navigation(&rules));

        let bytes = GameSnapshot::save(&sim, 0, 0, "internal", 0);
        let mut internal = GameSnapshot::load(&bytes).unwrap().sim;
        internal.restore_after_snapshot_load().unwrap();
        internal.rebuild_caches_after_load(baseline.clone(), Default::default(), &rules);
        internal
            .restore_map_authority_after_snapshot_load(&rules, &registry, None)
            .unwrap();
        assert_eq!(
            internal.overlay_grid().unwrap().cell(15, 15).overlay_id,
            Some(0)
        );
        assert_eq!(internal.crate_authority().slots()[0], slot);
        assert!(matches!(
            baseline
                .capture_saved_template()
                .unwrap()
                .user_load_land_values(),
            Err(SavedTerrainError::BaselineOnlyLand)
        ));

        assert!(remove_crate_overlay_from_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &rules,
            &registry,
            (15, 15)
        ));
        assert_eq!(
            sim.resolved_terrain()
                .unwrap()
                .cell(15, 15)
                .unwrap()
                .land_type,
            2
        );
        // A stale derived speed cache must not become saved authority. Native
        // movement indexes the bound Rules table using retained Cell Land.
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(15, 15)
            .unwrap()
            .speed_costs = rules.terrain_rules.row(LandType::Rough).speed_costs;
        let retained_map = serde_json::to_value(sim.zone_grid()).unwrap();
        let timers = (slot.start_frame, slot.aux, slot.duration);
        // Two successive user files prove that overlay-free retained Land is
        // captured again, rather than reconstructed from old crate provenance.
        for _ in 0..2 {
            let mut saved = baseline.capture_saved_template().unwrap();
            saved
                .capture_live_cell_land(sim.resolved_terrain().unwrap())
                .unwrap();
            let saved: SavedTerrainTemplate =
                save_codec::deserialize(&save_codec::serialize(&saved).unwrap()).unwrap();
            let land = saved.user_load_land_values().unwrap();
            let bytes = GameSnapshot::save(&sim, 0, 0, "user", 0);
            let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
            loaded.restore_after_snapshot_load().unwrap();
            loaded.rebuild_caches_after_load(baseline.clone(), Default::default(), &rules);
            loaded
                .restore_map_authority_after_user_load(&rules, &registry, None, land)
                .unwrap();
            let cell = loaded.resolved_terrain().unwrap().cell(15, 15).unwrap();
            assert_eq!(
                (cell.land_type, cell.base_land_type, cell.zone_type),
                (2, 7, 0)
            );
            assert_eq!(
                (cell.speed_costs.track, cell.speed_costs.float),
                (
                    Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
                    Some(crate::util::native_x87::NativeF32Bits::ONE)
                )
            );
            assert!(!cell.overlay_blocks);
            assert!(loaded.path_grid().unwrap().is_walkable(15, 15));
            let admits = |speed_type| {
                crate::sim::cell_rect::check_cell_passability(
                    &crate::sim::cell_rect::CellRef::Real(cell),
                    crate::sim::cell_rect::CellPassabilityArgs {
                        speed_type,
                        ignore_infantry: true,
                        ignore_vehicles: true,
                        zone: None,
                        movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                        level: None,
                        is_bridge: false,
                    },
                    &crate::sim::cell_rect::cell_passability_map(
                        &loaded.substrate.raw_cell_occupation,
                        loaded.map.zone_grid.as_ref(),
                        loaded.map.resolved_terrain.as_ref(),
                        loaded.map.overlay_grid.as_ref(),
                    ),
                )
                .admits()
            };
            assert!(!admits(crate::rules::locomotor_type::SpeedType::Track));
            assert!(!admits(crate::rules::locomotor_type::SpeedType::Wheel));
            assert!(admits(crate::rules::locomotor_type::SpeedType::Float));
            assert!(
                loaded
                    .resolved_terrain()
                    .unwrap()
                    .iter()
                    .all(|cell| cell.zone_type == 0)
            );
            assert_eq!(loaded.overlay_grid().unwrap().cell(15, 15).overlay_id, None);
            // The load keeps the saved slot, coordinate and timer words alike.
            let kept = loaded.crate_authority().slots()[0];
            assert_eq!((kept.cell_x, kept.cell_y), (15, 15));
            assert_eq!((kept.start_frame, kept.aux, kept.duration), timers);
            assert_eq!(
                serde_json::to_value(loaded.zone_grid()).unwrap(),
                retained_map
            );
            sim = loaded;
        }
        crate::sim::overlay_grid::recalc_overlay_passability(
            sim.map.overlay_grid.as_mut().unwrap(),
            sim.map.resolved_terrain.as_mut().unwrap(),
            &registry,
            15,
            15,
        );
        assert_eq!(
            sim.resolved_terrain()
                .unwrap()
                .cell(15, 15)
                .unwrap()
                .land_type,
            7
        );
        let saved = baseline
            .capture_user_saved_template(sim.resolved_terrain().unwrap())
            .unwrap();
        let mut next = baseline.clone();
        next.restore_user_loaded_land(&saved.user_load_land_values().unwrap())
            .unwrap();
        assert_eq!(next.cell(15, 15).unwrap().land_type, 7);
    }

    /// A player load keeps every saved crate, Ares or not. Natively CellLoad
    /// clears a CRATE or WCRATE overlay (179, 242) and Map no-init empties the
    /// slots; Ares skips both (hooks `0x00483BF1`, `0x00565215`), and VERA
    /// does so in every game.
    #[test]
    fn user_load_keeps_crates_in_every_game() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::snapshot::GameSnapshot;

        let crates = [
            (
                179,
                3,
                CrateSlot {
                    start_frame: 30,
                    aux: 0x1234,
                    duration: 80,
                    cell_x: 15,
                    cell_y: 15,
                },
            ),
            (
                242,
                7,
                CrateSlot {
                    start_frame: 45,
                    aux: 0x5678,
                    duration: 120,
                    cell_x: 12,
                    cell_y: 14,
                },
            ),
        ];
        for ares in [false, true] {
            let _way = crate::rules::ares_switch::read_ares_way(ares);
            let rules = crate_ruleset(if ares {
                "[General]\nTogglePowerAllowed=yes\n"
            } else {
                ""
            });
            assert_eq!(rules.ares(), ares);
            let registry =
                OverlayTypeRegistry::from_ini(&IniFile::from_str("[OverlayTypes]\n"), None);
            let mut sim = sim_with_grid(17);
            let mut baseline = sim.map.resolved_terrain.take().unwrap();
            baseline.set_land_speed_rules_for_test(&rules.terrain_rules);
            sim.install_resolved_terrain_for_new_map(baseline.clone());
            for (index, &(overlay, data, slot)) in crates.iter().enumerate() {
                sim.map.overlay_grid.as_mut().unwrap().place_overlay(
                    slot.cell_x as u16,
                    slot.cell_y as u16,
                    overlay,
                    data,
                );
                *sim.crate_authority_mut_for_test().slot_mut_for_test(index) = slot;
            }
            assert!(sim.rebuild_dynamic_navigation(&rules));
            assert!(!sim.retains_snapshot_continuation());

            let mut saved = baseline.capture_saved_template().unwrap();
            saved
                .capture_live_cell_land(sim.resolved_terrain().unwrap())
                .unwrap();
            let land = saved.user_load_land_values().unwrap();
            let bytes = GameSnapshot::save(&sim, 0, 0, "user", 0);
            let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
            loaded.restore_after_snapshot_load().unwrap();
            loaded.rebuild_caches_after_load(baseline, Default::default(), &rules);
            loaded
                .restore_map_authority_after_user_load(&rules, &registry, None, land)
                .unwrap();

            for (index, &(overlay, data, slot)) in crates.iter().enumerate() {
                let cell = loaded
                    .overlay_grid()
                    .unwrap()
                    .cell(slot.cell_x as u16, slot.cell_y as u16);
                assert_eq!(
                    (cell.overlay_id, cell.overlay_data),
                    (Some(overlay), data),
                    "ares={ares}"
                );
                assert_eq!(loaded.crate_authority().slots()[index], slot);
            }
            assert_eq!(loaded.crate_authority(), sim.crate_authority());
        }
    }

    #[test]
    fn pickup_removal_matches_original_cell_pickup_outputs() {
        // Compare only rows that reach Map56C020; guard/selection/effect
        // coverage belongs to the complete pickup dispatcher, not this owner.
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/crate_pickup.json",
        ))
        .unwrap();
        let mut compared = 0;
        for row in rows {
            if !row["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e == "0056c020")
            {
                continue;
            }
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let cell = input["cell"].as_array().map_or((10, 10), |v| {
                (v[0].as_i64().unwrap() as i16, v[1].as_i64().unwrap() as i16)
            });
            let mut sim = sim_with_grid(31);
            sim.session.set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                    input["mode"].as_i64() != Some(0),
                ),
            );
            sim.session.set_binary_frame_for_test(100);
            sim.playfield_bounds_mut_for_test().as_mut().unwrap().base = 10;
            sim.set_playfield_size_height_for_test(Some(10));
            let mut rules = crate_ruleset("");
            if input["different_image"] == true {
                rules.crate_rules.wood_crate_img = Some("SILVER".into());
            }
            let registry = rules.overlay_registry();
            let wood = registry.id_for_name("WOOD").unwrap();
            sim.map.overlay_grid.as_mut().unwrap().place_overlay(
                cell.0 as u16,
                cell.1 as u16,
                wood,
                input["selection"].as_u64().unwrap_or(10) as u8,
            );
            // The native fixture explicitly zeroes the slot memory.
            for (index, start, aux, duration) in [(0, 50, 777, 100), (1, 60, 888, 200)] {
                let occupied = if index == 0 {
                    input["registered"] != false
                } else {
                    input["duplicate_slot"] == true
                };
                *sim.crate_authority_mut_for_test().slot_mut_for_test(index) = if occupied {
                    CrateSlot {
                        start_frame: start,
                        aux,
                        duration,
                        cell_x: cell.0,
                        cell_y: cell.1,
                    }
                } else {
                    CrateSlot {
                        start_frame: 0,
                        ..CrateSlot::default()
                    }
                };
            }
            let removed = remove_pickup_crate(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.session,
                &mut sim.scenario_rng,
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.crate_authority,
                &rules,
                registry,
                cell,
            );
            assert_eq!(
                serde_json::json!([u8::from(removed)]),
                row["removal_returns"],
                "{name}"
            );
            let actual = sim
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(cell.0 as u16, cell.1 as u16);
            assert_eq!(
                actual.overlay_id,
                (row["overlay"] != -1).then_some(wood),
                "{name}"
            );
            assert_eq!(
                i64::from(actual.overlay_data),
                row["selection"].as_i64().unwrap(),
                "{name}"
            );
            for (index, key) in [(0, "slot"), (1, "second_slot")] {
                let slot = sim.crate_authority().slots()[index];
                assert_eq!(
                    serde_json::json!([
                        slot.start_frame,
                        slot.aux,
                        slot.duration,
                        slot.cell_x,
                        slot.cell_y
                    ]),
                    row[key],
                    "{name} {key}"
                );
            }
            let dirty = sim
                .map
                .overlay_grid
                .as_mut()
                .unwrap()
                .take_removed_render_cells();
            assert_eq!(
                dirty.len(),
                row["events"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|e| *e == "dirty_screen")
                    .count(),
                "{name}"
            );
            compared += 1;
        }
        assert_eq!(compared, 24);
    }

    /// Clear frees the coordinate, rebases a live timer, and pauses the slot.
    #[test]
    fn crate_slot_clear_rebases_live_timer_and_pauses() {
        let mut sim = sim_with_grid(0x51);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        *sim.crate_authority_mut_for_test().slot_mut_for_test(2) = CrateSlot {
            start_frame: 100,
            aux: 0x1234,
            duration: 500,
            cell_x: 9,
            cell_y: 11,
        };

        assert!(clear_crate_slot(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.scenario_rng,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.crate_authority,
            &rules,
            registry,
            2,
            380
        ));

        let slot = sim.crate_authority().slots()[2];
        assert_eq!(slot.cell_x, 0);
        assert_eq!(slot.cell_y, 0);
        assert_eq!(slot.start_frame, -1);
        assert_eq!(slot.duration, 220, "500 - (380 - 100) remaining frames");
        assert_eq!(slot.aux, 0x1234, "the auxiliary word is never rewritten");
    }

    /// An expired timer is zeroed, not carried negative, and an already-paused
    /// slot keeps its stored duration.
    #[test]
    fn crate_slot_clear_zeroes_expired_and_preserves_paused_duration() {
        let mut sim = sim_with_grid(0x52);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();

        *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot {
            start_frame: 10,
            aux: 0,
            duration: 30,
            cell_x: 4,
            cell_y: 4,
        };
        assert!(clear_crate_slot(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.scenario_rng,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.crate_authority,
            &rules,
            registry,
            0,
            900
        ));
        assert_eq!(sim.crate_authority().slots()[0].duration, 0);
        assert_eq!(sim.crate_authority().slots()[0].start_frame, -1);

        *sim.crate_authority_mut_for_test().slot_mut_for_test(1) = CrateSlot {
            start_frame: -1,
            aux: 0,
            duration: 77,
            cell_x: 5,
            cell_y: 5,
        };
        assert!(clear_crate_slot(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.scenario_rng,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.crate_authority,
            &rules,
            registry,
            1,
            900
        ));
        assert_eq!(
            sim.crate_authority().slots()[1].duration,
            77,
            "a paused slot keeps its remaining frames verbatim"
        );
        assert_eq!(sim.crate_authority().slots()[1].start_frame, -1);
    }

    /// Removal accepts only the three live Rules crate images and writes exactly
    /// the two CellClass overlay fields, keeping the cell's wall owner.
    ///
    /// Both cells sit inside the `MapClass::In_Bounds @ 0x00568300` diamond
    /// (`size_width < x + y`), which removal tests before it looks at any
    /// CellClass at all.
    #[test]
    fn crate_overlay_removal_is_identity_specific_and_two_fields_wide() {
        let mut sim = sim_with_grid(0x54);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        let wood = registry.id_for_name("WOOD").expect("WOOD overlay");
        let tiberium = registry.id_for_name("TIB01").expect("TIB01 overlay");

        {
            let grid = sim.map.overlay_grid.as_mut().expect("grid");
            grid.place_overlay(15, 15, wood, 0xFF);
            grid.place_overlay(16, 15, tiberium, 3);
            grid.cell_mut_for_test(15, 15).wall_owner =
                Some(crate::sim::intern::InternedId::from_index(5));
            let _ = grid.take_dirty_cells();
        }

        assert!(
            !remove_crate_overlay_from_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &rules,
                registry,
                (16, 15)
            ),
            "a non-crate identity is never removed"
        );
        assert_eq!(
            sim.map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(16, 15)
                .overlay_id,
            Some(tiberium)
        );

        assert!(remove_crate_overlay_from_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &rules,
            registry,
            (15, 15)
        ));
        let cleared = sim.map.overlay_grid.as_ref().unwrap().cell(15, 15);
        assert_eq!(cleared.overlay_id, None);
        assert_eq!(cleared.overlay_data, 0);
        assert_eq!(
            cleared.wall_owner,
            Some(crate::sim::intern::InternedId::from_index(5)),
            "removal writes CellClass+0x44 and +0x11E only"
        );
        assert_eq!(
            sim.map
                .overlay_grid
                .as_mut()
                .unwrap()
                .take_removed_render_cells(),
            vec![(15, 15)],
            "the removed cell publishes exactly one presentation receipt"
        );
    }

    /// `CrateSlot__RemoveCrateOverlayFromCell` ends at its two field writes with
    /// no `CellClass::RecalcAttributes` tail, so the cell keeps the land type
    /// the crate gave it. The erased coordinate must therefore reach
    /// presentation through the removal channel and NOT through `dirty_cells`,
    /// whose frame-tail drain re-derives land from the pristine tile.
    #[test]
    fn crate_overlay_removal_publishes_a_removal_and_never_a_recalc_dirty_cell() {
        let mut sim = sim_with_grid(0x61);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        let wood = registry.id_for_name("WOOD").expect("WOOD overlay");
        {
            let grid = sim.map.overlay_grid.as_mut().expect("grid");
            grid.place_overlay(15, 15, wood, 0xFF);
            let _ = grid.take_dirty_cells();
            let _ = grid.take_removed_render_cells();
        }

        assert!(remove_crate_overlay_from_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &rules,
            registry,
            (15, 15)
        ));

        let grid = sim.map.overlay_grid.as_mut().expect("grid");
        assert_eq!(
            grid.take_dirty_cells(),
            Vec::new(),
            "a removal must not enter the attribute-recalc queue"
        );
        assert_eq!(
            grid.take_removed_render_cells(),
            vec![(15, 15)],
            "presentation learns about the erased cell on its own channel"
        );
    }
}
