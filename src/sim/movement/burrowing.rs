//! Unit741970's row-six destination handling and Unit7447B0's route planner.
//! The planner writes the existing NavQueue, then returns and removes its first
//! target. Its map queries share the canonical Dummy; it owns no route state,
//! movement timers, marks or RNG draws.

use super::{air_movement, foot_coordinate, foot_path, ground_pose, motion_query};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::{
    BurrowingContents, cell_allows_burrowing, cell_is_in_playfield_height_aware_in_query,
};
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_coordinate::foot_should_be_on_bridge;
use crate::sim::movement::foot_path::estimate_zone_cost_in_query;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_build::{
    find_high_bridge_record_index, native_packed_cell_distance,
};
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::pathfinding::zone_map::ZoneQueryCell;
use crate::sim::pathfinding::zone_search::native_path_entry::resolve_bridge_endpoint;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::Simulation;
use crate::sim::world::entity_object_type;
use crate::sim::world::map_size_diamond;

/// Signed packed cell words, copied from a virtual coordinate / 256 toward zero.
type CellCoord = (i16, i16);

fn unsigned_cell((x, y): CellCoord) -> (u16, u16) {
    (x as u16, y as u16)
}

fn source_cell(
    entities: &EntityStore,
    cells: &NativeCellQuery<'_>,
    id: u64,
) -> Result<CellCoord, String> {
    let actor = entities.get(id).ok_or("retired burrowing Unit")?;
    let point = foot_coordinate::navigation_coordinate(actor, Some(cells.terrain()))?;
    Ok(((point.x / 256) as i16, (point.y / 256) as i16))
}

fn target_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    cells: &NativeCellQuery<'_>,
    target: NavTargetRef,
) -> Result<CellCoord, String> {
    let point = ground_pose::target_get_coords(
        target.into(),
        entities,
        voxel_anims,
        terrain_objects,
        Some(cells),
    )
    .ok_or("burrowing destination object disappeared")?;
    Ok(((point.x / 256) as i16, (point.y / 256) as i16))
}

fn height(entities: &EntityStore, cells: &NativeCellQuery<'_>, id: u64) -> Result<i32, String> {
    let actor = entities.get(id).ok_or("retired burrowing Unit")?;
    Ok(air_movement::queried_flight_height(actor, Some(cells)))
}

fn zone_id(
    zone_grid: Option<&ZoneGrid>,
    cells: &NativeCellQuery<'_>,
    cell: CellCoord,
    movement: MovementZone,
    bridge: bool,
) -> Result<u32, String> {
    zone_grid
        .ok_or("burrowing route requires zone topology")?
        .get_zone_id_native_in_query(
            cells.terrain(),
            unsigned_cell(cell),
            movement,
            bridge,
            Some(cells),
        )
        .ok_or_else(|| "burrowing route requires the native movement row".into())
}

/// Every Unit7447B0 Map56D100 call uses Normal and a false fringe flag.
fn normal_reachable(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    zone_grid: Option<&ZoneGrid>,
    cells: &NativeCellQuery<'_>,
    from: CellCoord,
    to: CellCoord,
    from_bridge: bool,
    to_bridge: bool,
) -> Result<bool, String> {
    let bounds = playfield_bounds.ok_or("burrowing route requires playfield bounds")?;
    let size = map_size_diamond(playfield_bounds, playfield_size_height)
        .ok_or("burrowing route requires Map Size")?;
    zone_grid
        .ok_or("burrowing route requires zone topology")?
        .can_reach_native(
            cells,
            ZoneQueryCell::Copied(from),
            ZoneQueryCell::Copied(to),
            MovementZone::Normal,
            from_bridge,
            to_bridge,
            false,
            bounds,
            size,
        )
        .ok_or_else(|| "burrowing route requires the native movement row".into())
}

/// Unit746000 is a routing decision, not an A* call. Height and normal-zone
/// reachability precede even equal/adjacent cells. Larger local routes use the
/// existing EstimateZoneCost42D170 owner with the explicit Normal override.
fn needs_burrowing_route(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    cells: &NativeCellQuery<'_>,
    id: u64,
    from: CellCoord,
    to: CellCoord,
    rules: &RuleSet,
) -> Result<bool, String> {
    if height(entities, cells, id)? < 0
        || !normal_reachable(
            playfield_bounds,
            playfield_size_height,
            zone_grid,
            cells,
            from,
            to,
            false,
            false,
        )?
    {
        return Ok(true);
    }
    let distance = foot_path::chebyshev(from, to);
    if distance <= 1 {
        return Ok(false);
    }
    if distance >= 12 {
        return Ok(true);
    }
    for cell in [from, to] {
        if !cell_is_in_playfield_height_aware_in_query(
            (i32::from(cell.0), i32::from(cell.1)),
            playfield_bounds,
            Some(cells.terrain()),
            Some(cells),
        ) {
            return Ok(true);
        }
    }
    let to_bridge = cells.flags(cells.lookup(to)) & 0x100 != 0;
    Ok(estimate_zone_cost_in_query(
        playfield_bounds,
        entities,
        interner,
        teams,
        houses,
        zone_grid,
        terrain,
        id,
        ZoneQueryCell::Copied(from),
        ZoneQueryCell::Copied(to),
        false,
        to_bridge,
        rules,
        Some(MovementZone::Normal),
    )? > 15)
}

fn bridge_endpoint(
    playfield_bounds: Option<PlayfieldBounds>,
    zone_grid: Option<&ZoneGrid>,
    cells: &NativeCellQuery<'_>,
    at: CellCoord,
    reference: CellCoord,
) -> Result<CellCoord, String> {
    let records = zone_grid.ok_or("burrowing route requires bridge records")?;
    let result = resolve_bridge_endpoint(
        cells,
        records.bridge_records(),
        ZoneQueryCell::Copied(at),
        ZoneQueryCell::Copied(reference),
        playfield_bounds,
    )?;
    Ok((result.0 as i16, result.1 as i16))
}

/// Unit7447B0's FNPC calls all use Track, Normal, 1x1, allowBridge, zero
/// closeTo and no overlay/occupancy check. Only these three flags and the zone
/// vary. The existing owner supplies frame selection and shared Dummy writes.
fn nearby(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    seed: CellCoord,
    zone: Option<u32>,
    bridge_aware: bool,
    check_height: bool,
    require_burrowable: bool,
) -> Option<CellCoord> {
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
        (i32::from(seed.0), i32::from(seed.1)),
        NearbyArgs {
            check_height,
            require_burrowable,
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: SpeedType::Track,
                    required_zone_id: zone,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: bridge_aware,
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
    .filter(|&cell| cell != (0, 0))
    .map(|(x, y)| (x as i16, y as i16))
}

fn nearby_burrowable_in_zone(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    cells: &NativeCellQuery<'_>,
    seed: CellCoord,
    zone_source: CellCoord,
) -> Result<Option<CellCoord>, String> {
    let zone = zone_id(zone_grid, cells, zone_source, MovementZone::Normal, false)?;
    Ok(nearby(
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
        seed,
        Some(zone),
        false,
        true,
        true,
    ))
}

#[derive(Clone, Copy)]
enum NormalFallback {
    Bridge,
    GroundWithHeight,
    Ground,
}

/// The N3/N6/N7 fallbacks require a nonempty FNPC answer, then a fresh
/// GetHeight>=0 check (744CA7,74551F,745738 and equivalent return arms).
fn normal_fallback(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    cells: &NativeCellQuery<'_>,
    id: u64,
    from: CellCoord,
    to: CellCoord,
    fallback: NormalFallback,
) -> Result<Option<CellCoord>, String> {
    let bridge = matches!(fallback, NormalFallback::Bridge);
    let check_height = !matches!(fallback, NormalFallback::Ground);
    let zone = zone_id(zone_grid, cells, from, MovementZone::Normal, bridge)?;
    let found = nearby(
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
        to,
        Some(zone),
        bridge,
        check_height,
        false,
    );
    if found.is_some() && height(entities, cells, id)? >= 0 {
        Ok(found)
    } else {
        Ok(None)
    }
}

#[derive(Clone, Copy)]
enum RouteTarget {
    Original(NavTargetRef),
    Cell(CellCoord),
}

/// Native queue commit points: each intermediate is looked up and appended
/// before the next lookup, then the final pointer is appended.744C07 removes
/// and returns the first entry. Do not deduplicate or defer these mutations.
fn commit_route(
    entities: &mut EntityStore,
    id: u64,
    cells: &NativeCellQuery<'_>,
    intermediates: &[CellCoord],
    target: RouteTarget,
) -> Result<Option<NavTargetRef>, String> {
    let entity = entities.get_mut(id).ok_or("retired burrowing Unit")?;
    let note = entity.note_names();
    let navigation = &mut entity.navigation;
    for &coord in intermediates {
        let (x, y) = cells.coord(cells.lookup(coord));
        navigation.append_nav_queue(NavTargetRef::cell(x as u16, y as u16), note);
    }
    let target = match target {
        RouteTarget::Original(target) => target,
        RouteTarget::Cell(coord) => {
            let (x, y) = cells.coord(cells.lookup(coord));
            NavTargetRef::cell(x as u16, y as u16)
        }
    };
    navigation.append_nav_queue(target, note);
    Ok(navigation.pop_nav_queue_front())
}

impl Simulation {
    /// CellClass::PassesTileAndOccupancyChecks486FF0 on a live Cell with the
    /// game's building and terrain-object lists: the burrowing setter, the
    /// planner and the Tunnel locomotor ask it.
    pub(crate) fn cell_allows_burrowing(
        &self,
        cells: &NativeCellQuery<'_>,
        cell: NativeCellIdentity,
    ) -> bool {
        cell_allows_burrowing(
            cells,
            cell,
            self.playfield_bounds(),
            Some(BurrowingContents {
                occupancy: &self.substrate.occupancy,
                terrain_objects: self.terrain_objects.cell_index(),
            }),
        )
    }

    /// Unit741E8E..7422D7, before the ordinary queue clear/Foot setter tail.
    /// Both of its exits reach742314's queue-prepend arm, which only a
    /// surfacing Tunnel enters (`Simulation::set_unit_destination`).
    pub(super) fn burrowing_setter_destination(
        &mut self,
        id: u64,
        destination: Option<NavTargetRef>,
        clear_queue: bool,
        rules: &RuleSet,
    ) -> Result<(Option<NavTargetRef>, bool), String> {
        let Some(requested) = destination else {
            return Ok((destination, clear_queue));
        };
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired burrowing Unit")?;
        let movement = entity_object_type(&self.interner, actor, rules)
            .ok_or("burrowing Unit type disappeared")?
            .movement_zone;
        if movement != MovementZone::Subterranean {
            return Ok((destination, clear_queue));
        }
        let moving = motion_query::is_moving(actor).ok_or("burrowing Unit has no locomotor")?;
        let drive = actor
            .locomotor
            .as_ref()
            .is_some_and(|loco| loco.active_kind() == LocomotorKind::Drive);
        if moving && drive {
            //741F73..741FB6 preserves the loop flag and every existing post.
            let entity = self
                .substrate
                .entities
                .get_mut(id)
                .ok_or("retired burrowing Unit")?;
            let note = entity.note_names();
            let navigation = &mut entity.navigation;
            navigation.prepend_nav_list(requested, note);
            navigation.clear_nav_queue();
            let cells = NativeCellQuery::canonical(
                self.resolved_terrain
                    .as_ref()
                    .ok_or("burrowing retask requires map cells")?,
            );
            let mut current = ground_pose::entity_navigation_cell_identity(
                self.substrate
                    .entities
                    .get(id)
                    .ok_or("retired burrowing Unit")?,
                &cells,
                Some((rules, &self.interner)),
            )?;
            if cells.flags(current) & 0x100 != 0
                && !foot_should_be_on_bridge(
                    &self.substrate.entities,
                    self.resolved_terrain.as_ref(),
                    id,
                )?
            {
                //742023 retains Cell+24 across GetZoneID, then rereads it as
                // FNPC's seed. This one call uses the type's row, not Normal.
                let zone = zone_id(
                    self.zone_grid.as_ref(),
                    &cells,
                    cells.coord(current),
                    movement,
                    false,
                )?;
                let seed = cells.coord(current);
                if let Some(found) = nearby_passable_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    (i32::from(seed.0), i32::from(seed.1)),
                    NearbyArgs::plain(
                        PassabilityArgs {
                            speed_type: SpeedType::Track,
                            required_zone_id: Some(zone),
                            movement_zone: movement,
                            bridge_aware_zone: false,
                        },
                        NearbyFootprint::SINGLE,
                    ),
                )
                .filter(|&cell| cell != (0, 0))
                {
                    current = cells.lookup((found.0 as i16, found.1 as i16));
                }
            }
            let (x, y) = cells.coord(current);
            return Ok((Some(NavTargetRef::cell(x as u16, y as u16)), false));
        }
        if !clear_queue {
            return Ok((destination, false));
        }
        let needs_plan = {
            let cells = NativeCellQuery::canonical(
                self.resolved_terrain
                    .as_ref()
                    .ok_or("burrowing setter requires map cells")?,
            );
            let on_bridge = foot_should_be_on_bridge(
                &self.substrate.entities,
                self.resolved_terrain.as_ref(),
                id,
            )?;
            let from = source_cell(&self.substrate.entities, &cells, id)?;
            let from_burrowable = self.cell_allows_burrowing(&cells, cells.lookup(from));
            let to = target_cell(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                &cells,
                requested,
            )?;
            let target_cell = cells.lookup(to);
            let target_bridge = cells.flags(target_cell) & 0x100 != 0;
            let to_burrowable = self.cell_allows_burrowing(&cells, target_cell);
            let actor_height = height(&self.substrate.entities, &cells, id)?; //742194 is unconditional.
            if on_bridge && target_bridge {
                //7421C0/7421D5 use tolerance3; the inactive same-record
                // exception measures E(A,A) against E(D,D), not E(A,D).
                let records = self
                    .zone_grid
                    .as_ref()
                    .ok_or("burrowing setter requires bridge records")?
                    .bridge_records();
                let source_record =
                    find_high_bridge_record_index(records, 0, unsigned_cell(from), 3);
                let target_record = find_high_bridge_record_index(records, 0, unsigned_cell(to), 3);
                let same_bridge = if let Some(index) =
                    source_record.filter(|&index| Some(index) == target_record)
                {
                    records[index].active || {
                        let a = bridge_endpoint(
                            self.playfield_bounds(),
                            self.zone_grid.as_ref(),
                            &cells,
                            from,
                            from,
                        )?;
                        let b = bridge_endpoint(
                            self.playfield_bounds(),
                            self.zone_grid.as_ref(),
                            &cells,
                            to,
                            to,
                        )?;
                        native_packed_cell_distance(unsigned_cell(a), unsigned_cell(b)) <= 2
                    }
                } else {
                    false
                };
                !same_bridge
            } else if on_bridge || target_bridge {
                true
            } else {
                !((from_burrowable || actor_height < 0) && to_burrowable)
            }
        };
        if needs_plan {
            //7422D0 bypasses the ordinary clear:7447B0 already owns the queue.
            Ok((
                self.burrowing_plan_destination(id, requested, rules)?,
                false,
            ))
        } else {
            Ok((destination, true))
        }
    }

    /// Original Unit::Find_Path7447B0, all nine source/target cases. Its
    /// initial clear persists on a null return or an unavailable dependency.
    fn burrowing_plan_destination(
        &mut self,
        id: u64,
        requested: NavTargetRef,
        rules: &RuleSet,
    ) -> Result<Option<NavTargetRef>, String> {
        self.substrate
            .entities
            .get_mut(id)
            .ok_or("retired burrowing Unit")?
            .navigation
            .clear_nav_queue();
        let cells = NativeCellQuery::canonical(
            self.resolved_terrain
                .as_ref()
                .ok_or("burrowing planner requires map cells")?,
        );
        let source_bridge =
            foot_should_be_on_bridge(&self.substrate.entities, self.resolved_terrain.as_ref(), id)?;
        let from = source_cell(&self.substrate.entities, &cells, id)?;
        let from_burrowable = self.cell_allows_burrowing(&cells, cells.lookup(from));
        //744835 asks GetHeight only if the source predicate failed.
        let underground = from_burrowable || height(&self.substrate.entities, &cells, id)? < 0;
        let to = target_cell(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            &cells,
            requested,
        )?;
        let target_cell = cells.lookup(to);
        let target_bridge = cells.flags(target_cell) & 0x100 != 0;
        let to_burrowable = self.cell_allows_burrowing(&cells, target_cell);
        let original = RouteTarget::Original(requested);
        let fallback = match (source_bridge, underground, target_bridge, to_burrowable) {
            //7448CA: bridge to bridge. The second N1 uses EA's zone.
            (true, _, true, _) => {
                let ea = bridge_endpoint(
                    self.playfield_bounds(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                )?;
                let ed = bridge_endpoint(
                    self.playfield_bounds(),
                    self.zone_grid.as_ref(),
                    &cells,
                    to,
                    to,
                )?;
                let endpoints = [ea, ed];
                if !needs_burrowing_route(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    &cells,
                    id,
                    ea,
                    ed,
                    rules,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ea == from)..],
                        original,
                    );
                }
                let q1 = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    ea,
                    ea,
                )?;
                let q2 = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    ed,
                    ea,
                )?;
                if let (Some(q1), Some(q2)) = (q1, q2) {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[q1, q2],
                        original,
                    );
                }
                if normal_reachable(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                    true,
                    true,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ea == from)..],
                        original,
                    );
                }
                if let Some(q1) = q1
                    && let Some(q) = nearby(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.terrain_objects,
                        self.zone_grid.as_ref(),
                        self.path_grid.as_deref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        self.session.binary_frame(),
                        to,
                        None,
                        true,
                        false,
                        true,
                    )
                    .filter(|q| *q != q1)
                {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[q1],
                        RouteTarget::Cell(q),
                    );
                }
                NormalFallback::Bridge
            }
            //744DDC: bridge to a burrowable ground destination.
            (true, _, false, true) => {
                let ea = bridge_endpoint(
                    self.playfield_bounds(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                )?;
                let endpoints = [ea];
                if !needs_burrowing_route(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    &cells,
                    id,
                    ea,
                    to,
                    rules,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ea == from)..],
                        original,
                    );
                }
                if let Some(q) = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    ea,
                    ea,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[q], original);
                }
                if normal_reachable(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                    true,
                    false,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ea == from)..],
                        original,
                    );
                }
                NormalFallback::Bridge
            }
            //744FAA: bridge to nonburrowable ground; N4 retains height checks.
            (true, _, false, false) => {
                let ea = bridge_endpoint(
                    self.playfield_bounds(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                )?;
                let endpoints = [ea];
                if !needs_burrowing_route(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    &cells,
                    id,
                    ea,
                    to,
                    rules,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ea == from)..],
                        original,
                    );
                }
                let q1 = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    ea,
                    ea,
                )?;
                let q2 = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    to,
                    to,
                )?;
                if let (Some(q1), Some(q2)) = (q1, q2) {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[q1, q2],
                        original,
                    );
                }
                if normal_reachable(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                    true,
                    false,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ea == from)..],
                        original,
                    );
                }
                if let Some(q1) = q1
                    && let Some(q) = nearby(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.terrain_objects,
                        self.zone_grid.as_ref(),
                        self.path_grid.as_deref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        self.session.binary_frame(),
                        to,
                        None,
                        true,
                        true,
                        true,
                    )
                    .filter(|q| *q != q1)
                {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[q1],
                        RouteTarget::Cell(q),
                    );
                }
                NormalFallback::Bridge
            }
            //745364: burrowable/underground source to bridge.
            (false, true, true, _) => {
                let ed = bridge_endpoint(
                    self.playfield_bounds(),
                    self.zone_grid.as_ref(),
                    &cells,
                    to,
                    to,
                )?;
                let endpoints = [ed];
                if !needs_burrowing_route(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    &cells,
                    id,
                    from,
                    ed,
                    rules,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ed == from)..],
                        original,
                    );
                }
                if let Some(q) = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    ed,
                    ed,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[q], original);
                }
                if normal_reachable(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                    false,
                    true,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ed == from)..],
                        original,
                    );
                }
                if let Some(q) = nearby(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    to,
                    None,
                    false,
                    false,
                    true,
                ) {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[],
                        RouteTarget::Cell(q),
                    );
                }
                NormalFallback::GroundWithHeight
            }
            //745590: both ground cells already admit burrowing.
            (false, true, false, true) => {
                return commit_route(&mut self.substrate.entities, id, &cells, &[], original);
            }
            //745598: leaving burrowable ground for an unburrowable destination.
            (false, true, false, false) => {
                if !needs_burrowing_route(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    &cells,
                    id,
                    from,
                    to,
                    rules,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[], original);
                }
                if let Some(q) = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    to,
                    to,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[q], original);
                }
                if normal_reachable(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                    true,
                    true,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[], original);
                }
                if let Some(q) = nearby(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    to,
                    None,
                    false,
                    false,
                    true,
                ) {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[],
                        RouteTarget::Cell(q),
                    );
                }
                NormalFallback::Ground
            }
            //745768: nonburrowable ground source to bridge.
            (false, false, true, _) => {
                let ed = bridge_endpoint(
                    self.playfield_bounds(),
                    self.zone_grid.as_ref(),
                    &cells,
                    to,
                    to,
                )?;
                let endpoints = [ed];
                if !needs_burrowing_route(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    &cells,
                    id,
                    from,
                    ed,
                    rules,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ed == from)..],
                        original,
                    );
                }
                let q1 = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    from,
                    from,
                )?;
                let q2 = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    ed,
                    ed,
                )?;
                if let (Some(q1), Some(q2)) = (q1, q2) {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[q1, q2],
                        original,
                    );
                }
                if normal_reachable(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                    false,
                    true,
                )? {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &endpoints[usize::from(ed == from)..],
                        original,
                    );
                }
                if let Some(q1) = q1
                    && let Some(q) = nearby(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.terrain_objects,
                        self.zone_grid.as_ref(),
                        self.path_grid.as_deref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        self.session.binary_frame(),
                        to,
                        None,
                        false,
                        false,
                        true,
                    )
                    .filter(|q| *q != q1)
                {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[q1],
                        RouteTarget::Cell(q),
                    );
                }
                NormalFallback::Ground
            }
            //745B1B: unburrowable source, burrowable ground destination.
            (false, false, false, true) => {
                if !needs_burrowing_route(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    &cells,
                    id,
                    from,
                    to,
                    rules,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[], original);
                }
                if let Some(q) = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    from,
                    from,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[q], original);
                }
                if normal_reachable(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                    false,
                    false,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[], original);
                }
                NormalFallback::Ground
            }
            //745C54: both ground cells refuse burrowing.
            (false, false, false, false) => {
                if !needs_burrowing_route(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    &cells,
                    id,
                    from,
                    to,
                    rules,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[], original);
                }
                let q1 = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    from,
                    from,
                )?;
                let q2 = nearby_burrowable_in_zone(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    &cells,
                    to,
                    to,
                )?;
                if let (Some(q1), Some(q2)) = (q1, q2) {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[q1, q2],
                        original,
                    );
                }
                if normal_reachable(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.zone_grid.as_ref(),
                    &cells,
                    from,
                    to,
                    true,
                    true,
                )? {
                    return commit_route(&mut self.substrate.entities, id, &cells, &[], original);
                }
                if let Some(q1) = q1
                    && let Some(q) = nearby(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.terrain_objects,
                        self.zone_grid.as_ref(),
                        self.path_grid.as_deref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        self.session.binary_frame(),
                        to,
                        None,
                        false,
                        false,
                        true,
                    )
                    .filter(|q| *q != q1)
                {
                    return commit_route(
                        &mut self.substrate.entities,
                        id,
                        &cells,
                        &[q1],
                        RouteTarget::Cell(q),
                    );
                }
                NormalFallback::Ground
            }
        };
        match normal_fallback(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.terrain_objects,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            &cells,
            id,
            from,
            to,
            fallback,
        )? {
            Some(q) => commit_route(
                &mut self.substrate.entities,
                id,
                &cells,
                &[],
                RouteTarget::Cell(q),
            ),
            None => Ok(None), //745FEB: the initial queue clear remains in force.
        }
    }
}
