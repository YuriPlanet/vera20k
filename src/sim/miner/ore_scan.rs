//! The Foot tiberium search Mission_Harvest runs for a harvester:
//! `FootClass::Search_For_Tiberium_And_Move @ 0x004DCFE0`,
//! `FootClass::Scan_For_Tiberium @ 0x004DD0A0` (Unit and Infantry vtable
//! `+0x338`) and `FootClass::Is_Cell_Harvestable @ 0x004DCE80`; and the
//! Building's `TechnoClass::Scan_For_Tiberium @ 0x0070F8F0`, which a Slave
//! Miner refinery runs for its relocation.
//!
//! Evidence: `tools/spatial_oracle/harvest_field.json` `scan` and `search`
//! rows, replayed by `world/harvest_field_oracle_tests.rs`; the Building
//! body runs natively in `tools/spatial_oracle/slave_manager.json`'s state-5
//! rows (`world/slave_manager_oracle_tests.rs`).
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/world, sim/movement, sim/pathfinding,
//!   sim/tiberium, rules/.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::overlay_types::{OverlayTypeRegistry, TiberiumImageError};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::ground_pose;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::pathfinding::zone_map::ZoneQueryCell;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
#[cfg(all(test, tests_sim_h_o))]
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::ObjectPlacementScope;

/// A `[General]` harvester value one of Ares' `Hooks.Harvester.cpp` hooks
/// replaces with a TechnoTypeExt `Harvester.*` key of the type it names
/// (+0x61C..+0x63C, `rules::ares_tiberium`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HarvesterKey {
    /// `Harvester.LongScan` (leptons).
    LongScan,
    /// `Harvester.ShortScan` (leptons).
    ShortScan,
    /// `Harvester.ScanCorrection` (leptons).
    ScanCorrection,
    /// `Harvester.TooFarDistance` (cells).
    TooFarDistance,
    /// `Harvester.KickDelay` (frames).
    KickDelay,
}

/// `rules_value`, or in a game read the Ares way `object`'s `Harvester.*`
/// override of it when set (Nullable `.Get(rules_value)`).
pub(crate) fn harvester_value(
    object: Option<&crate::rules::object_type::ObjectType>,
    key: HarvesterKey,
    rules_value: i32,
) -> i32 {
    // Runs in every game: only Rules read the Ares way set a `Harvester.*`
    // key (TechnoTypeExt `1003DFB0`), and an unset one answers `rules_value`.
    if let Some(object) = object {
        let ext = object.techno_combat().tiberium();
        return match key {
            HarvesterKey::LongScan => ext.harvester_long_scan(rules_value),
            HarvesterKey::ShortScan => ext.harvester_short_scan(rules_value),
            HarvesterKey::ScanCorrection => ext.harvester_scan_correction(rules_value),
            HarvesterKey::TooFarDistance => ext.harvester_too_far_distance(rules_value),
            HarvesterKey::KickDelay => ext.harvester_kick_delay(rules_value),
        };
    }
    rules_value
}

/// A `[General]` scan radius in leptons as Mission_Harvest hands it on:
/// `CDQ; AND EDX,0xFF; ADD EAX,EDX; SAR EAX,8`, the signed division by 256
/// (`0x0073E851`, `0x0073EAA6`).
pub(crate) fn scan_cells(leptons: i32) -> i32 {
    leptons.wrapping_add((leptons >> 31) & 0xFF) >> 8
}

/// Which overlay resource a harvest scan works.
///
/// `Weeder=` takes the native `FootClass::Search_For_Weed @ 0x004DD150` /
/// `UnitClass::Harvest_Ore_Tick @ 0x0073D450` weed arm instead of the
/// Tiberium arm: the cell must be `LandType::Weeds` and its VEINS overlay at
/// least [`FIRST_SOLID_VEIN`] (`0x0073D45C`, `0x0073D4A6`). Phobos
/// `Hooks.VeinholeMonster.cpp` clears the stock `Weeder` gate that kept the
/// arm dormant in YR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HarvestField {
    Ore,
    Weed,
}

/// `OVERLAYDATA_FIRST_SOLID_VEIN` (`0x30`): the lowest VEINS `OverlayData` a
/// weeder may harvest, and the animation's own continue test
/// (`Phobos AnimExt::VeinAttackAI`).
pub(crate) const FIRST_SOLID_VEIN: u8 = 0x30;

/// Whether `cell` is a harvestable VEINS cell: `LandType::Weeds` from the
/// resolved terrain (or the overlay's `Land=` fixture proxy), a `IsVeins=yes`
/// overlay, and `OverlayData >= FIRST_SOLID_VEIN`.
pub(crate) fn cell_is_weed_land(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
) -> bool {
    let Some(grid) = overlays else {
        return false;
    };
    if cell.0 >= grid.width() || cell.1 >= grid.height() {
        return false;
    }
    let overlay = grid.cell(cell.0, cell.1);
    if overlay.overlay_data < FIRST_SOLID_VEIN {
        return false;
    }
    let is_veins = overlay
        .overlay_id
        .zip(overlay_registry)
        .and_then(|(id, registry)| registry.flags(id))
        .is_some_and(|flags| flags.is_veins);
    if !is_veins {
        return false;
    }
    match resolved_terrain {
        Some(terrain) => terrain
            .cell(cell.0, cell.1)
            .is_some_and(|cell| cell.land_type == LandType::Weeds.as_index()),
        // Fixture proxy: a VEINS overlay writes land type Weeds in
        // `CellClass::RecalcAttributes @ 0x0047D2B0`.
        None => true,
    }
}

/// The resource test for a [`HarvestField`].
pub(crate) fn cell_has_harvest_field(
    field: HarvestField,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
) -> bool {
    match field {
        HarvestField::Ore => {
            cell_is_tiberium_land(resolved_terrain, overlays, overlay_registry, cell)
        }
        HarvestField::Weed => cell_is_weed_land(resolved_terrain, overlays, overlay_registry, cell),
    }
}

/// Whether `cell` holds LandType 5 (`CellClass+0xEC`), the Tiberium land an
/// ore or gem overlay gives its cell. The resolved terrain's land type is the
/// authority; a fixture with no resolved terrain reads the overlay's own
/// `Land=`, the value `CellClass::RecalcAttributes @ 0x0047D2B0` writes for a
/// tiberium overlay (`NoUseTileLandType` is set).
pub(crate) fn cell_is_tiberium_land(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
) -> bool {
    if let Some(terrain) = resolved_terrain {
        return terrain
            .cell(cell.0, cell.1)
            .is_some_and(|cell| cell.land_type == LandType::Tiberium.as_index());
    }
    let overlay = overlays
        .filter(|grid| cell.0 < grid.width() && cell.1 < grid.height())
        .and_then(|grid| grid.cell(cell.0, cell.1).overlay_id);
    overlay
        .zip(overlay_registry)
        .and_then(|(id, registry)| registry.flags(id))
        .is_some_and(|flags| flags.land == LandType::Tiberium)
}

/// `CellClass::Get_Tiberium_Value @ 0x00485020`: the overlay's tiberium
/// `Value=` times `OverlayData + 1`, or 0 without a tiberium overlay.
fn tiberium_value(
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
) -> Result<i32, TiberiumImageError> {
    match (overlays, overlay_registry) {
        (Some(grid), Some(registry)) => Ok(crate::sim::tiberium::tiberium_cell_view(
            grid,
            registry,
            &rules.tiberium_types,
            cell,
        )?
        .map_or(0, |view| view.nominal_value)),
        _ => Ok(0),
    }
}

/// The scan's ranking value. Ore uses `CellClass::Get_Tiberium_Value`; a
/// weed cell has no value at all in `Search_For_Weed @ 0x004DD150` — every
/// admitted cell ties, and [`best_in_rings`]'s `tie_last` keeps the last hit in
/// the first ring (the native ring body writes `bestcell` on each hit).
fn harvest_field_value(
    field: HarvestField,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
) -> Result<i32, TiberiumImageError> {
    match field {
        HarvestField::Ore => tiberium_value(overlays, rules, overlay_registry, cell),
        HarvestField::Weed => Ok(1),
    }
}

/// What `FootClass::Search_For_Tiberium_And_Move @ 0x004DCFE0` found up to
/// its scan ([`search_for_tiberium`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchScan {
    /// A mover holding a NavCom answers false without scanning
    /// (`0x004DCFE7`); so does an object that is gone.
    Skipped,
    /// The scan's answer (`vt+0x338` at `0x004DD008`); `None` is the `(0,0)`
    /// no-cell answer.
    Scanned(Option<(u16, u16)>),
}

/// `FootClass::Search_For_Tiberium_And_Move @ 0x004DCFE0` up to its scan.
/// The caller holding the world asks a Wasm module deciding `HarvestCell`
/// about the scan's answer right after it
/// ([`harvest_cell_ask`](crate::sim::ext_modules::harvest_cell_ask)) and goes
/// on with [`search_for_tiberium_move`].
pub(crate) fn search_for_tiberium(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    field: HarvestField,
    id: u64,
    range: i32,
) -> Result<SearchScan, TiberiumImageError> {
    let Some(entity) = entities.get(id) else {
        return Ok(SearchScan::Skipped);
    };
    if entity.navigation.nav_com().is_some() {
        return Ok(SearchScan::Skipped);
    }
    let native = scan_for_tiberium(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        fog,
        alliances,
        teams,
        houses,
        map,
        ares_firestorm,
        rules,
        overlay_registry,
        field,
        id,
        range,
    )?;
    Ok(SearchScan::Scanned(native))
}

/// What the rest of `Search_For_Tiberium_And_Move` did with the cell
/// ([`search_for_tiberium_move`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchMove {
    /// The mover's own cell: it answers true.
    Here,
    /// No cell: false.
    Missed,
    /// Another cell became the destination through the class setter, left
    /// for the world caller to apply right after: false.
    Sent,
}

/// The rest of `FootClass::Search_For_Tiberium_And_Move`
/// (`0x004DD00E..0x004DD08C`) on `cell`, the scan's answer a Wasm module
/// deciding `HarvestCell` let stand: no cell answers false; the mover's own
/// (GetCoords, `vt+0x48` at `0x004DD034`) true; any other becomes the
/// destination through the class setter `vt+0x480(cell, 1)` (`0x004DD086`),
/// which leaves its notes for the world caller, and answers false.
pub(crate) fn search_for_tiberium_move(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    rules: &RuleSet,
    id: u64,
    cell: Option<(u16, u16)>,
) -> SearchMove {
    let Some(cell) = cell else {
        return SearchMove::Missed;
    };
    let Some(entity) = entities.get(id) else {
        return SearchMove::Missed;
    };
    if cell == (entity.position.rx(), entity.position.ry()) {
        return SearchMove::Here;
    }
    super::miner_system::assign_miner_cell_destination(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map,
        rules,
        id,
        cell,
        false,
    );
    SearchMove::Sent
}

/// `Search_For_Tiberium_And_Move` whole, as Mission_Harvest's world caller
/// runs it: [`search_for_tiberium`], the `HarvestCell` ask, then
/// [`search_for_tiberium_move`] and the notes its setter left.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn search_for_tiberium_and_move_for_test(
    sim: &mut crate::sim::world::Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    range: i32,
    frame_effects: &mut crate::sim::world::FrameEffects<'_>,
) -> Result<bool, TiberiumImageError> {
    let SearchScan::Scanned(native) = search_for_tiberium(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.object_placement_scope,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        &sim.map,
        &sim.ares_firestorm,
        rules,
        overlay_registry,
        HarvestField::Ore,
        id,
        range,
    )?
    else {
        return Ok(false);
    };
    let answer = crate::sim::ext_modules::harvest_cell_ask(&sim.trigger_runtime, id, native)
        .and_then(|ask| sim.decide(rules, ask).answer);
    let cell = crate::sim::ext_modules::harvest_cell_answer(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        native,
        answer,
    );
    Ok(
        match search_for_tiberium_move(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            &sim.map,
            rules,
            id,
            cell,
        ) {
            SearchMove::Here => true,
            SearchMove::Missed => false,
            SearchMove::Sent => {
                sim.apply_call_follow_ups(rules, frame_effects);
                false
            }
        },
    )
}

/// Whether `cell` carries a structural high-bridge deck (`CellClass+0x140 &
/// 0x100`). `Move_To` and `Find_Path` always target the deck plane of a
/// structural bridge cell (not the ground beneath it), so ore cells under a
/// structural bridge cannot be targeted as a ground harvest destination.
pub(crate) fn cell_is_structural_bridge(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> bool {
    terrain
        .and_then(|grid| grid.cell(cell.0, cell.1))
        .is_some_and(|c| c.bridge_facts.has_structural_bridge())
}

/// Whether an entity at `own` (possibly on an elevated bridge deck when
/// `own_on_bridge` is set) lies within `max_diff` elevation levels of ground
/// cell `target`. Returns `true` when terrain or either cell is unavailable so
/// flat/synthetic fixtures keep their original behavior.
pub(crate) fn entity_within_cell_elevation(
    terrain: Option<&ResolvedTerrainGrid>,
    own: (u16, u16),
    own_on_bridge: bool,
    target: (u16, u16),
    max_diff: i16,
) -> bool {
    let Some(terrain) = terrain else {
        return true;
    };
    let (Some(ca), Some(cb)) = (terrain.cell(own.0, own.1), terrain.cell(target.0, target.1))
    else {
        return true;
    };
    let own_level = if own_on_bridge {
        ca.high_bridge_deck_level().unwrap_or_else(|| {
            if ca.bridge_facts.has_structural_bridge() {
                ca.level.wrapping_add(4)
            } else {
                ca.level
            }
        })
    } else {
        ca.level
    };
    i16::from(own_level as i8).abs_diff(i16::from(cb.level as i8)) <= max_diff.max(0) as u16
}

/// Whether ground cells `a` and `b` lie within `max_diff` terrain elevation
/// levels of each other (signed cell levels). Returns `true` when terrain or
/// either cell is unavailable so flat/synthetic fixtures keep their original
/// behavior.
pub(crate) fn cells_within_elevation(
    terrain: Option<&ResolvedTerrainGrid>,
    a: (u16, u16),
    b: (u16, u16),
    max_diff: i16,
) -> bool {
    entity_within_cell_elevation(terrain, a, false, b, max_diff)
}

/// `Scan_For_Tiberium(range)`, the `vt+0x338` virtual: FootClass's body for
/// a Unit or Infantry ([`foot_scan_for_tiberium`]), TechnoClass's for a
/// Building ([`techno_scan_for_tiberium`]). Its third argument (0 for
/// `SlaveMinerShortScan`, 1 for `SlaveMinerLongScan` at `0x006B006B` and
/// `0x006B00BB`) is read by neither body. `None` is the `(0,0)` no-cell
/// answer. A Wasm module deciding `HarvestCell` has the last word on it: each
/// caller holding the world asks right after the scan
/// ([`harvest_cell_ask`](crate::sim::ext_modules::harvest_cell_ask)).
pub(crate) fn scan_for_tiberium(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    field: HarvestField,
    id: u64,
    range: i32,
) -> Result<Option<(u16, u16)>, TiberiumImageError> {
    scan_for_tiberium_within_elevation(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        fog,
        alliances,
        teams,
        houses,
        map,
        ares_firestorm,
        rules,
        overlay_registry,
        field,
        id,
        range,
        None,
    )
}

/// [`scan_for_tiberium`] optionally restricted to ore cells within
/// `max_level_diff` terrain elevation levels of the scanner's own cell.
pub(crate) fn scan_for_tiberium_within_elevation(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    field: HarvestField,
    id: u64,
    range: i32,
    max_level_diff: Option<i16>,
) -> Result<Option<(u16, u16)>, TiberiumImageError> {
    let Some(entity) = entities.get(id) else {
        return Ok(None);
    };
    let native = if entity.category().is_structure() {
        // A Building has storage, not a weed harvester arm: native
        // `TechnoClass::Scan_For_Tiberium @ 0x0070F8F0` reads only LandType 5.
        if field != HarvestField::Ore {
            return Ok(None);
        }
        techno_scan_for_tiberium(
            entities,
            terrain_objects,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            rules,
            overlay_registry,
            id,
            range,
            max_level_diff,
        )?
    } else {
        foot_scan_for_field(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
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
            map.zone_grid.as_ref(),
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            ares_firestorm,
            rules,
            overlay_registry,
            field,
            id,
            range,
            max_level_diff,
        )?
    };
    Ok(native)
}

/// `FootClass::Scan_For_Tiberium @ 0x004DD0A0` / `Search_For_Weed @
/// 0x004DD150`: the mover's own cell when it holds the field; else the rings
/// ([`best_in_rings`]) over the cells Is_Cell_Harvestable admits. `None` is the
/// `(0,0)` no-cell answer (`0x008B3D88`).
#[allow(clippy::too_many_arguments)]
fn foot_scan_for_field(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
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
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    field: HarvestField,
    id: u64,
    range: i32,
    max_level_diff: Option<i16>,
) -> Result<Option<(u16, u16)>, TiberiumImageError> {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return Ok(None);
    };
    let own = (entity.position.rx(), entity.position.ry());
    if !status.on_bridge()
        && !cell_is_structural_bridge(terrain, own)
        && cell_has_harvest_field(field, terrain, overlays, overlay_registry, own)
    {
        return Ok(Some(own));
    }
    let checks_player_shroud = session.uses_local_player_shroud();
    best_in_rings(
        terrain,
        overlays,
        own,
        range,
        field == HarvestField::Weed,
        |resolved_terrain, overlays, candidate| {
            let Some(cell) = is_cell_harvestable(
                playfield_bounds,
                playfield_size_height,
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
                zone_grid,
                resolved_terrain,
                overlays,
                ares_firestorm,
                rules,
                id,
                candidate,
                checks_player_shroud,
            ) else {
                return Ok(None);
            };
            if let Some(max_diff) = max_level_diff
                && !entity_within_cell_elevation(
                    resolved_terrain,
                    own,
                    status.on_bridge(),
                    cell,
                    max_diff,
                )
            {
                return Ok(None);
            }
            Ok(Some((
                cell,
                harvest_field_value(field, overlays, rules, overlay_registry, cell)?,
            )))
        },
    )
}

/// `TechnoClass::Scan_For_Tiberium @ 0x0070F8F0`, a Building's: the same
/// rings around its GetCoords cell (the foundation centre,
/// `BuildingClass::GetCoords @ 0x00447AC0`), where a candidate needs only
/// LandType 5 (`0x00487DF0`, `0x0070F9C3`): no playfield, zone or occupancy
/// test. `None` is the `(0,0)` no-cell answer (`0x00B0EA50`).
fn techno_scan_for_tiberium(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    range: i32,
    max_level_diff: Option<i16>,
) -> Result<Option<(u16, u16)>, TiberiumImageError> {
    let Some((x, y, _, _)) = crate::sim::combat::resolve_target_coords(
        &crate::sim::combat::TargetKind::Entity(id),
        entities,
        terrain_objects,
        terrain,
    ) else {
        return Ok(None);
    };
    let own = (x, y);
    if !cell_is_structural_bridge(terrain, own)
        && cell_is_tiberium_land(terrain, overlays, overlay_registry, own)
    {
        return Ok(Some(own));
    }
    best_in_rings(
        terrain,
        overlays,
        own,
        range,
        false,
        |resolved_terrain, overlays, (cx, cy)| {
            let (Ok(cx), Ok(cy)) = (u16::try_from(cx), u16::try_from(cy)) else {
                return Ok(None);
            };
            let cell = (cx, cy);
            if cell_is_structural_bridge(resolved_terrain, cell)
                || !cell_is_tiberium_land(resolved_terrain, overlays, overlay_registry, cell)
            {
                return Ok(None);
            }
            if let Some(max_diff) = max_level_diff
                && !cells_within_elevation(resolved_terrain, own, cell, max_diff)
            {
                return Ok(None);
            }
            Ok(Some((
                cell,
                tiberium_value(overlays, rules, overlay_registry, cell)?,
            )))
        },
    )
}

/// The ring walk both Scan_For_Tiberium bodies share: rings `r = 1..range`
/// around `own` (the bound itself is not scanned), each walking `i = -r..=r`
/// over `(x+i, y-r)`, `(x+i, y+r)`, `(x-r, y+i)`, `(x+r, y+i)` (corners
/// twice). A candidate the body admits (`value_at` answers its cell and
/// Tiberium value, `0x00485020`) whose value beats the best so far
/// (strictly, so ties keep the earlier cell) becomes the best, and the first
/// ring with a hit ends the scan.
fn best_in_rings(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    own: (u16, u16),
    range: i32,
    tie_last: bool,
    mut value_at: impl FnMut(
        Option<&ResolvedTerrainGrid>,
        Option<&OverlayGrid>,
        (i32, i32),
    ) -> Result<Option<((u16, u16), i32)>, TiberiumImageError>,
) -> Result<Option<(u16, u16)>, TiberiumImageError> {
    let (x, y) = (i32::from(own.0), i32::from(own.1));
    let mut best_value = -1;
    let mut best = None;
    // Ordinary scans keep their visits (including native Dummy lookups).
    // A radius larger than any supported grid cannot find additional ore.
    let range = if range > i32::from(crate::map::cell_index::MAX_CELL_SIDE) {
        let (width, height) = resolved_terrain.map_or_else(
            || overlays.map_or((0, 0), |grid| (grid.width(), grid.height())),
            |terrain| (terrain.width(), terrain.height()),
        );
        range.min(crate::map::cell_index::square_rings_covering_rect(
            (x, y),
            [0, 0, i32::from(width), i32::from(height)],
        ))
    } else {
        range
    };
    for r in 1..range {
        for i in -r..=r {
            for candidate in [
                (x + i, y - r),
                (x + i, y + r),
                (x - r, y + i),
                (x + r, y + i),
            ] {
                let Some((cell, value)) = value_at(resolved_terrain, overlays, candidate)? else {
                    continue;
                };
                if value > best_value || (tie_last && value == best_value) {
                    best_value = value;
                    best = Some(cell);
                }
            }
        }
        if best_value != -1 {
            break;
        }
    }
    Ok(best)
}

/// The `MapClass::Can_Reach_Zone @ 0x0056D100` request Is_Cell_Harvestable
/// makes for every candidate of one scan (`0x004DCF26..0x004DCF92`): the
/// cell of the mover's `vt+0x4C` coordinate (`FootClass::GetDestination @
/// 0x004DBDF0`: a tube's exit, else the locomotor's head-to, else the mover's
/// own coordinate), its type's MovementZone (`TechnoType+0x5B4`) and its
/// ShouldBeOnBridge answer (`vt+0xBC`, `0x004DDC40` → `0x005F6A70`).
/// Is_Cell_Harvestable passes no destination bridge and no fringe shortcut,
/// the same shape as the base-defence response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HarvestReach {
    pub(crate) source: (i32, i32),
    pub(crate) movement_zone: Option<MovementZone>,
    pub(crate) source_on_bridge: bool,
}

impl HarvestReach {
    /// Can_Reach_Zone from this source to `destination` with no destination
    /// bridge and no fringe shortcut. None without zone topology.
    pub(crate) fn reaches(
        &self,
        playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        zone_grid: Option<&ZoneGrid>,
        cells: &NativeCellQuery,
        destination: (i16, i16),
    ) -> Option<bool> {
        let bounds = playfield_bounds?;
        zone_grid?.can_reach_native(
            cells,
            ZoneQueryCell::Copied((self.source.0 as i16, self.source.1 as i16)),
            ZoneQueryCell::Copied(destination),
            self.movement_zone.unwrap_or(MovementZone::Invalid),
            self.source_on_bridge,
            false,
            false,
            bounds,
            (bounds.base, playfield_size_height?),
        )
    }
}

pub(crate) fn harvest_reach(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
) -> Option<HarvestReach> {
    let in_tube = entities.active_tube(id).is_some();
    let (entity, status) = entities.get_with_status(id)?;
    // `CDQ; AND EDX,0xFF; ADD; SAR 8` (`0x004DCF3E..0x004DCF5D`).
    let cell = crate::util::lepton::lepton_to_cell_packed;
    let navigation = foot_navigation_coordinate(entities, terrain, id).ok()?;
    let source = (i32::from(cell(navigation.x)), i32::from(cell(navigation.y)));
    let cells = NativeCellQuery::canonical(terrain?);
    // Original4DCF6F queries the source layer for each admitted probe. These
    // ground lookups can stamp shared Dummy; caching OnBridge per scan loses
    // both the head-height decision and the query order.
    let current = ground_pose::position_world_coord(&entity.position);
    let source_on_bridge = ground_pose::navigation_should_be_on_bridge(
        &cells,
        if in_tube { current } else { navigation },
        current,
        status.on_bridge(),
        in_tube,
    )
    .ok()?;
    Some(HarvestReach {
        source,
        movement_zone: interner
            .object_type(entity.type_ref(), rules)
            .map(|object| object.movement_zone)
            .filter(|&zone| zone != MovementZone::Invalid),
        source_on_bridge,
    })
}

/// `FootClass::Is_Cell_Harvestable @ 0x004DCE80`: the cell is in the
/// playfield (`0x00578460(cell, 1)`); the mover can reach its zone
/// ([`HarvestReach`]); it is Tiberium land; and the class's own
/// Can_Enter_Cell answers MOVE_OK (`vt+0x1AC(cell, -1, -1, 0, 1)`,
/// [`EntryReadContext::foot_can_enter`](crate::sim::world::EntryReadContext::foot_can_enter)). Answers the cell.
///
/// The zone and ground queries may stamp shared Dummy. Preserve native
/// order: candidate playfield, campaign/current-player ground/shroud gate,
/// source coordinate/layer, zone reach, LandType, then the class entry receiver.
fn is_cell_harvestable(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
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
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    id: u64,
    candidate: (i32, i32),
    checks_player_shroud: bool,
) -> Option<(u16, u16)> {
    let terrain = resolved_terrain;
    if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        candidate,
        playfield_bounds,
        terrain,
    ) {
        return None;
    }
    // Original4DCEA0..4DCF20: only GameMode0 and the retained Techno+41A
    // owner byte query the current client's shroud. The caller constructs
    // its packed candidate's centre, samples Map578080's floor (no bridge
    // rise), then calls Map586360 before even asking for the source zone.
    if checks_player_shroud
        && entities.get(id)?.seldom.discovery.owned_by_current_house()
        && let Some(viewer) = session.current_house()
    {
        let cells = NativeCellQuery::canonical(terrain?);
        let centre = crate::sim::cell_kernel::cell_center(
            crate::sim::cell_kernel::CellCoordinate {
                x: i32::from(candidate.0 as i16),
                y: i32::from(candidate.1 as i16),
            },
            0,
        );
        let mut point = crate::sim::components::DriveCoord {
            x: centre.x,
            y: centre.y,
            z: 0,
        };
        point.z = ground_pose::query_ground_height(&cells, point).ok()?;
        if crate::sim::vision::point_is_shrouded(fog, &cells, viewer, point) {
            return None;
        }
    }
    let reach = harvest_reach(entities, interner, resolved_terrain, rules, id)?;
    let cells = NativeCellQuery::canonical(resolved_terrain?);
    if !reach.reaches(
        playfield_bounds,
        playfield_size_height,
        zone_grid,
        &cells,
        (candidate.0 as i16, candidate.1 as i16),
    )? {
        return None;
    }
    // Original4DCF9B resolves the packed candidate again before reading
    // Cell+EC; even a LandType refusal must preserve this Dummy stamp.
    let packed = (candidate.0 as i16, candidate.1 as i16);
    let native_cell = cells.lookup(packed);
    if cells.land_type(native_cell) != LandType::Tiberium.as_index() as i32 {
        return None;
    }
    // `Move_To` and `Find_Path` always target the deck plane of a structural
    // high-bridge cell (`0x100`), never the ground beneath it, so an ore cell
    // sitting under a bridge is unreachable on the ground (and parapet cells
    // have an invalid bridge zone). Skip it so slaves and harvesters route
    // under the bridge to harvestable ore beyond instead of stalling at the
    // bridge edge.
    if cells.flags(native_cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {
        return None;
    }
    let cell = (packed.0 as u16, packed.1 as u16);
    let code = crate::sim::world::entry_reads(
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
        native_cell,
        crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
    )
    .ok()?;
    (code == 0).then_some(cell)
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    /// The original4DCF26..4DCF97 query seam, excluding the prior playfield
    /// gate and later LandType/CanEnter. Expected arguments and reach verdicts
    /// come from native execution, not from the Rust scan.
    #[test]
    fn weed_rings_keep_the_last_equal_hit() {
        // `Search_For_Weed` (0x004DD150) writes `bestcell` on every admitted
        // cell and stops at the first ring with any hit. Every weed cell has
        // the same rank, so the last visited cell of ring 1 wins.
        let mut visited = Vec::new();
        let chosen = best_in_rings(None, None, (10, 10), 2, true, |_, _, candidate| {
            visited.push(candidate);
            Ok(Some(((candidate.0 as u16, candidate.1 as u16), 1)))
        })
        .unwrap();
        assert_eq!(chosen, Some((11, 11)));
        assert_eq!(visited.len(), 12, "a full ring visits 12 cells");

        // The ore scan keeps its strict comparison: the first equal hit wins.
        let chosen = best_in_rings(None, None, (10, 10), 2, false, |_, _, candidate| {
            Ok(Some(((candidate.0 as u16, candidate.1 as u16), 1)))
        })
        .unwrap();
        assert_eq!(chosen, Some((9, 9)));
    }

    #[test]
    fn native_bridge_harvest_reach_matches_all_seven_original_seams() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::movement::bridge_layer_oracle_tests as native;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MINER\n[MINER]\nStrength=100\nMovementZone=Normal\n",
        ))
        .unwrap();
        let corpus = native::corpus();
        let rows = corpus["harvest_seams"].as_array().unwrap();
        assert_eq!(rows.len(), 7);
        for row in rows {
            let input = &row["input"];
            let terrain = native::terrain(input);
            let mut sim = Simulation::new();
            sim.map.zone_grid = Some(native::zones(&terrain, row).into());
            sim.map.resolved_terrain = Some(terrain);
            let (miner, miner_hot) = native::candidate(input, 1, "MINER");
            sim.substrate
                .entities
                .insert_with_hot_for_test(miner, miner_hot);
            native::install_tube(&mut sim.substrate.entities, input, 1);
            sim.interner = crate::sim::intern::test_interner();
            let reach = harvest_reach(
                &sim.substrate.entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                &rules,
                1,
            )
            .unwrap();
            assert_eq!(
                serde_json::json!([reach.source.0, reach.source.1]),
                row["output"]["source_cell"],
                "{input}: source"
            );
            assert_eq!(
                reach.source_on_bridge,
                row["output"]["source_on_bridge"].as_bool().unwrap(),
                "{input}: layer"
            );
            let terrain = sim.map.resolved_terrain.as_ref().unwrap();
            native::assert_dummy(
                terrain,
                &row["output"]["dummy_at_reach"],
                input["name"].as_str().unwrap(),
            );
            let cells = NativeCellQuery::canonical(terrain);
            let target = &row["clicked_cell"];
            let answer = sim
                .map
                .zone_grid
                .as_ref()
                .unwrap()
                .can_reach_native(
                    &cells,
                    ZoneQueryCell::Copied((reach.source.0 as i16, reach.source.1 as i16)),
                    ZoneQueryCell::Copied((
                        target[0].as_i64().unwrap() as i16,
                        target[1].as_i64().unwrap() as i16,
                    )),
                    reach.movement_zone.unwrap_or(MovementZone::Invalid),
                    reach.source_on_bridge,
                    false,
                    false,
                    crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
                        8, 0, 0, 8, 8,
                    ),
                    (8, 8),
                )
                .unwrap();
            assert_eq!(
                answer,
                row["output"]["reachable"].as_bool().unwrap(),
                "{input}: raw zone verdict"
            );
            native::assert_dummy(
                terrain,
                &row["output"]["final_dummy"],
                input["name"].as_str().unwrap(),
            );
        }
    }
}
