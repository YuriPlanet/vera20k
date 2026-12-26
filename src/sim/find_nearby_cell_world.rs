//! The nearby-cell search compiles in `vera20k-sim-world`; this module
//! re-exports it at its old path with the searches that read runtime state
//! (terrain objects, voxel anims, slaves, firestorm walls, the scenario).

use crate::map::cell_index::square_ring_cells;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::map_size_diamond;
pub use vera20k_sim_world::sim::find_nearby_cell::*;

/// Map580BC0, called on Script22's first visit at6E9597. Its first24
/// qualifying cells in square-ring order are selected by one Scenario
/// range request (65C7E0); an empty pool returns the original centre.
/// Qualification is only Map578460(mode1), Cell47B3A0 floor, then
/// IsShrouded586360. No movement, occupancy, zone or FNPC filters apply.
/// Original gamemd instructions580BC0..581082; floor/shroud/identity and
/// RNG keep their existing owners. The argument is an Abstract pointer,
/// read through virtual+48 before scanning; the result is a Cell pointer.
pub(crate) fn nearby_shrouded_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    fog: &FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    origin: crate::sim::combat::TargetKind,
    viewer: crate::sim::intern::InternedId,
) -> Option<crate::sim::components::NavTargetRef> {
    let (width, height) = map_size_diamond(playfield_bounds, playfield_size_height)?;
    let terrain = resolved_terrain?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let coord = crate::sim::movement::ground_pose::target_get_coords(
        origin,
        entities,
        voxel_anims,
        terrain_objects,
        Some(&cells),
    )?;
    let center = ((coord.x / 256) as i16, (coord.y / 256) as i16);
    let mut pool = Vec::with_capacity(MAX_CANDIDATES);
    'rings: for radius in 0..map_owned_radius_cap(width, height) {
        for (x, y) in square_ring_cells(
            (i32::from(center.0), i32::from(center.1)),
            i32::from(radius),
        ) {
            let cell = (x as i16, y as i16);
            if !crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
                (i32::from(cell.0), i32::from(cell.1)),
                playfield_bounds,
                Some(terrain),
                Some(&cells),
            ) {
                continue;
            }
            let world = crate::sim::cell_kernel::cell_center(cell.into(), 0);
            let mut point = crate::sim::components::DriveCoord {
                x: world.x,
                y: world.y,
                z: 0,
            };
            // Native samples this world coordinate through Map565730,
            // then reads the selected Cell's floor, without a deck rise.
            point.z = crate::sim::movement::ground_pose::query_ground_height(&cells, point).ok()?;
            if crate::sim::vision::point_is_shrouded(fog, &cells, viewer, point) {
                pool.push(cell);
                if pool.len() == MAX_CANDIDATES {
                    break 'rings;
                }
            }
        }
    }
    let selected = if pool.is_empty() {
        center
    } else {
        pool[rng.next_range_i32_inclusive(0, pool.len() as i32 - 1) as usize]
    };
    //58100C/58104E resolves the chosen packed cell AFTER the draw; this
    //lookup also publishes the final Dummy stamp when no slot exists.
    let (x, y) = cells.coord(cells.lookup(selected));
    Some(crate::sim::components::NavTargetRef::cell(
        x as u16, y as u16,
    ))
}

/// Foot4CBC40's class-specific entry receiver. Native looks up each
/// candidate before dispatching +1AC, including an Aircraft receiver.
pub(crate) fn foot_nearby_location(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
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
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    from: (i16, i16),
    target: (i16, i16),
    radii: std::ops::Range<i32>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<(i16, i16)> {
    use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain?);
    find_nearby_foot_cell(from, target, radii, |cell, direction| {
        let _ = cells.lookup(cell);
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
            terrain,
            overlays,
            ares_firestorm,
            rules,
        )
        .mover_can_enter(
            id,
            cell,
            InfantryEntryArgs {
                direction: i32::from(direction),
                height: -1,
                previous_cell: None,
            },
            EntryQueryMode::CheckLocomotor,
        )
        .is_ok_and(|code| code == 0)
    })
    .filter(|&cell| cell != (0, 0))
}

/// `MapClass::Find_Nearby_Passable_Cell @ 0x0056DC20` on the live map:
/// its cells and their raw occupation, the path, overlay, object and
/// zone grids, the playfield, the radius cap from the map's Size
/// ([`map_owned_radius_cap`]) and the current frame for the no-target
/// pick. `None` when nothing passes or the map size is unknown.
pub fn nearby_passable_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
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
    seed: (i32, i32),
    args: NearbyArgs,
) -> Option<(u16, u16)> {
    #[cfg(test)]
    if let Some(answer) = crate::sim::movement::fresh_oracle_seam::supplied_nearby_cell(seed, args)
    {
        return answer;
    }
    let (width, height) = map_size_diamond(playfield_bounds, playfield_size_height)?;
    let native_cells = if args.require_burrowable {
        terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical)
    } else {
        None
    };
    find_nearby_passable_cell_with_options(
        seed,
        &NearbyQuery {
            native_cells: native_cells.as_ref(),
            raw_occupation: Some(raw_occupation),
            passability: args.passability,
            footprint: args.footprint,
            allow_bridge_cells: args.allow_bridge_cells,
            check_height: args.check_height,
            require_burrowable: args.require_burrowable,
            burrowing_contents: Some(crate::sim::cell_rect::BurrowingContents {
                occupancy,
                terrain_objects: terrain_objects.cell_index(),
            }),
            check_occupancy: args.check_occupancy,
            radius_cap: map_owned_radius_cap(width, height),
            target_cell: args.target_cell,
            path_grid,
            resolved_terrain: terrain,
            overlay_grid: overlays,
            occupancy: Some(occupancy),
            entities: Some(entities),
            zone_grid,
            playfield_bounds,
        },
        args.options,
        // The frame counter is committed late, so during an advance it
        // still holds the current frame, the value the pick aliases.
        binary_frame,
    )
}

/// TechnoClass NearbyLocation `0x00703590`: FNPC seeded at the cell of
/// `anchor`'s coordinate (its vt+0x48; the object's own when `anchor` is
/// NULL) with the object's SpeedType (Winged read as Track), its
/// MovementZone, `GetZoneID(seed, MovementZone, OnBridge)` and OnBridge.
pub(crate) fn techno_nearby_location(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    anchor: Option<u64>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<(i16, i16)> {
    let (entity, status) = entities.get_with_status(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let speed_type = if object.speed_type == SpeedType::Winged {
        SpeedType::Track
    } else {
        object.speed_type
    };
    let seed = match anchor {
        None => (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        ),
        Some(anchor) => {
            let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entities.get(anchor)?);
            // 0x007035E8: `(c + (c >> 31 & 0xFF)) >> 8`, toward zero.
            (x / 256, y / 256)
        }
    };
    let zone = zone_grid
        .zip(resolved_terrain)
        .and_then(|(zones, terrain)| {
            zones.get_zone_id_native(
                terrain,
                (seed.0 as u16, seed.1 as u16),
                object.movement_zone,
                status.on_bridge(),
            )
        });
    let cell = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        seed,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type,
                required_zone_id: zone,
                movement_zone: object.movement_zone,
                bridge_aware_zone: status.on_bridge(),
            },
            NearbyFootprint::SINGLE,
        ),
    )?;
    Some((cell.0 as i16, cell.1 as i16))
}

/// `MapClass::Find_Nearby_Passable_Cell` in the argument shape
/// OnConstructionComplete's FreeUnit searches (`0x00446BF4..0x00446CCD`,
/// `0x00446D42..0x00446E10`) and the Unit setter's Dock arm
/// (`0x00743032..0x007430EE`) push: SpeedType 2 (Wheel), whatever the
/// mover's own; the zone `MapClass::GetZoneID @ 0x0056D230` gives the seed
/// for `movement_zone` (`Type+0x5B4`) without the bridge lookup, and that
/// MovementZone; not bridge-aware; 1x1; the height gate on; no obstacle
/// gate; bridge cells refused; a zero target cell, so selection is the
/// frame-counter modulo and draws no RNG; no quadrant skip; no final
/// occupancy check. `options` carries the overlay rejection. `None` when
/// nothing passes or the map size is unknown.
pub(crate) fn nearby_wheel_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    seed: (u16, u16),
    movement_zone: MovementZone,
    options: NearbySearchOptions,
) -> Option<(u16, u16)> {
    let zone = zone_grid
        .zip(resolved_terrain)
        .and_then(|(zones, terrain)| zones.get_zone_id_native(terrain, seed, movement_zone, false));
    nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        (i32::from(seed.0), i32::from(seed.1)),
        NearbyArgs {
            passability: PassabilityArgs {
                speed_type: SpeedType::Wheel,
                required_zone_id: zone,
                movement_zone,
                bridge_aware_zone: false,
            },
            footprint: NearbyFootprint::SINGLE,
            allow_bridge_cells: false,
            check_height: true,
            require_burrowable: false,
            check_occupancy: false,
            target_cell: None,
            options,
        },
    )
}
