//! Authoritative regular-wall autofill scanning.
//!
//! Native provenance: `HouseClass::Place_Production @ 0x004FB0E0` admits and
//! consumes the ready product and `FUN_00588750 @ 0x00588750` constructs
//! ordinary fillers. Each filler's Overlay reaches the one
//! `OverlayClass::Mark @ 0x005FC570` port ([`crate::map::overlay_mark`])
//! through Building Unlimbo, which the shared world lifecycle owner keeps.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::{OverlayId, OverlayTypeRegistry};
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::{FrameEffects, Simulation};

/// Native regular-wall visit order: north, east, south, west.
const CARDINAL_DIRECTIONS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// Resolve a BuildingType through its merged ART `ToOverlay=` identity.
pub(crate) fn linked_overlay_id(
    object_type: &ObjectType,
    registry: &OverlayTypeRegistry,
) -> Option<OverlayId> {
    let overlay_id = registry.id_for_name(object_type.to_overlay.as_deref()?)?;
    registry
        .flags(overlay_id)
        .is_some_and(|flags| flags.wall)
        .then_some(overlay_id)
}

/// Scan one regular-wall direction.
///
/// `FUN_00588750 @ 0x00588750` checks a same-ToOverlay, same-owner endpoint
/// before asking whether the visited cell can accept a filler
/// (`CellClass::Is_Clear_To_Build` for the wall type and owner, `0x0058886E`).
/// Any blocker discards the whole direction; a found endpoint returns the gap
/// in nearest-to-click order. Rust stores GuardRange in I16F16 cells, so
/// integer conversion is the equivalent of native's signed fixed-point shift
/// by 8.
fn scan_autofill_direction(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    resolved_terrain_grid: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    object_type: &ObjectType,
    origin: (u16, u16),
    owner: InternedId,
    overlay_id: OverlayId,
    direction: (i32, i32),
    native_cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Vec<(u16, u16)> {
    let limit = object_type
        .guard_range
        .map(|range| range.to_num::<i32>())
        .unwrap_or(0)
        .max(0) as usize;
    if limit == 0 {
        return Vec::new();
    }
    let (Some(grid), Some(terrain)) = (overlays, resolved_terrain_grid) else {
        return Vec::new();
    };
    let canonical = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let query = native_cells.unwrap_or(&canonical);
    let (width, height) = (i32::from(grid.width()), i32::from(grid.height()));
    let (mut cx, mut cy) = (
        i32::from(origin.0) + direction.0,
        i32::from(origin.1) + direction.1,
    );
    let mut gap = Vec::with_capacity(limit.saturating_sub(1));

    while gap.len() < limit {
        if cx < 0 || cy < 0 || cx >= width || cy >= height {
            return Vec::new();
        }
        let cell_coord = (cx as u16, cy as u16);
        let cell = *grid.cell(cell_coord.0, cell_coord.1);
        if cell.overlay_id == Some(overlay_id) && cell.wall_owner == Some(owner) {
            return gap;
        }
        if !crate::sim::build_site::is_clear_to_build(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            resolved_terrain_grid,
            overlays,
            rules,
            Some(registry),
            query.lookup((cx as i16, cy as i16)),
            crate::sim::build_site::building_speed_type(object_type),
            Some(object_type),
            Some(owner),
            Some(query),
            None,
        ) {
            return Vec::new();
        }
        gap.push(cell_coord);
        cx += direction.0;
        cy += direction.1;
    }
    Vec::new()
}

pub(super) fn autofill_cells(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    object_type: &ObjectType,
    origin: (u16, u16),
    owner: InternedId,
    overlay_id: OverlayId,
    native_cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Vec<(u16, u16)> {
    let mut cells = Vec::new();
    for direction in CARDINAL_DIRECTIONS {
        cells.extend(scan_autofill_direction(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            terrain,
            overlays,
            rules,
            registry,
            object_type,
            origin,
            owner,
            overlay_id,
            direction,
            native_cells,
        ));
    }
    cells
}

/// Phobos `AINodeWallsOnly=yes` (`0x5887C1`, `0x5885D1`): the cell the run
/// extends into (`origin + direction`) must be one of the house's base nodes of
/// the same wall type.
pub(crate) fn wall_cell_is_base_node(
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    object_type: &ObjectType,
    cell: (u16, u16),
) -> bool {
    let (Some(type_index), Ok(rx), Ok(ry)) = (
        rules.building_type_index(&object_type.id),
        i16::try_from(cell.0),
        i16::try_from(cell.1),
    ) else {
        return false;
    };
    houses.get(&owner).is_some_and(|house| {
        house.base_plan().nodes().iter().any(|node| {
            node.type_or_control == type_index
                && crate::sim::base_plan::unpack_base_plan_cell(node.packed_cell) == (rx, ry)
        })
    })
}

fn offset_cell(origin: (u16, u16), dx: i32, dy: i32) -> Option<(u16, u16)> {
    Some((
        u16::try_from(i32::from(origin.0) + dx).ok()?,
        u16::try_from(i32::from(origin.1) + dy).ok()?,
    ))
}

/// The cells [`autofill_walls`] would fill if wall `object_type` went up at
/// `origin` for `owner` now, in its order, with its `AINodeWallsOnly=` gate.
/// Each direction's fillers stand off every other direction's line, so a
/// later direction's scan reads the same cells it would after the earlier
/// fillers went up.
pub(crate) fn autofill_preview(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    map: &crate::sim::world::WorldMap,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    object_type: &ObjectType,
    origin: (u16, u16),
    owner: InternedId,
) -> Vec<(u16, u16)> {
    let Some(overlay_id) = linked_overlay_id(object_type, registry) else {
        return Vec::new();
    };
    let node_gate = rules.phobos()
        && rules.general.ai_node_walls_only
        && !crate::sim::world::owner_is_human(session, houses, owner);
    let mut cells = Vec::new();
    for (dx, dy) in CARDINAL_DIRECTIONS {
        if node_gate
            && !offset_cell(origin, dx, dy)
                .is_some_and(|cell| wall_cell_is_base_node(houses, rules, owner, object_type, cell))
        {
            continue;
        }
        cells.extend(scan_autofill_direction(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            rules,
            registry,
            object_type,
            origin,
            owner,
            overlay_id,
            (dx, dy),
            None,
        ));
    }
    cells
}

/// `MapClass588750`: after successful origin Unlimbo, construct every filler
/// nearest-to-click in cardinal order and call its ordinary Building Unlimbo.
/// Both HousePlace4FB29A and BuildingExit445408 reach this same scan.
/// Source: original588750..588952; building_death_anims wall-autofill controls.
pub(crate) fn autofill_walls(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    object_type: &ObjectType,
    origin: (u16, u16),
    owner: InternedId,
    effects: &mut FrameEffects<'_>,
) {
    let Some(overlay_id) = linked_overlay_id(object_type, registry) else {
        return;
    };
    // Phobos `AINodeWallsOnly=yes` (`MapClass_BuildingToWall_SkipExtraWalls @
    // 0x5887C1` and `MapClass_BuildingToFirestormWall_SkipExtraWalls @
    // 0x5885D1`): per direction, the cell the run extends into (origin plus
    // the direction step; the hook's count is zeroed for each direction at
    // `0x58878C`) must be a base node of that wall type. A direction whose
    // adjacent cell is not a node is skipped whole.
    let node_gate = rules.phobos()
        && rules.general.ai_node_walls_only
        && !crate::sim::world::owner_is_human(&sim.session, &sim.houses, owner);
    for (dx, dy) in CARDINAL_DIRECTIONS {
        if node_gate {
            let Some(cell) = offset_cell(origin, dx, dy) else {
                continue;
            };
            if !wall_cell_is_base_node(&sim.houses, rules, owner, object_type, cell) {
                continue;
            }
        }
        let gap = scan_autofill_direction(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
            registry,
            object_type,
            origin,
            owner,
            overlay_id,
            (dx, dy),
            None,
        );
        for (rx, ry) in gap {
            //5888CE constructs through BuildingType45E880/Building43B740;
            //the shared constructor owns Scenario RNG, IDs and tracking.
            let Some(filler) = sim.construct_object_limbo_at_height(
                &object_type.id,
                owner,
                rx,
                ry,
                0,
                0,
                rules,
                effects,
            ) else {
                continue;
            };
            //58890C ignores failure and keeps that alive-limbo constructor.
            //Requested Z is literal0, independent of the cell's terrain level.
            let _ = sim.reveal_constructed_object_at_coord_with_overlay_context(
                filler,
                crate::sim::components::DriveCoord {
                    x: i32::from(rx).wrapping_mul(256).wrapping_add(128),
                    y: i32::from(ry).wrapping_mul(256).wrapping_add(128),
                    z: 0,
                },
                0,
                crate::sim::world::PlacementEvidence::EvaluateMark,
                rules,
                Some(registry),
                effects,
            );
        }
    }
}
