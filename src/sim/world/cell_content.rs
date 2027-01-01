//! Live CellClass object-list and overlay queries shared by bridge, debris,
//! cell-entry and movement callbacks.
//!
//! Occupancy owns entity list order; TerrainObjectStore owns Terrain membership;
//! OverlayGrid owns a real cell's overlay. This view adds no stored links.
//! Callers choose the native before/after-hit continuation point
//! (BlowUpBridge47DD96 versus AnimClass423A83).

use super::Simulation;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayCell;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::WorldMap;
use crate::sim::world::sim_map_services::cell_grid;
use crate::sim::world::sim_navigation_rebuild::publish_cell_and_assign_orphaned_zone;

/// AreaDamage48A2C4..48A319 (original gamemd.exe): redraw, clear only
/// Overlay identity, Recalc and AssignOrphaned/hierarchy. The Cell
/// pointer was looked up at489EA4, before bridge callbacks; a Dummy reads
/// its current fields here and is never looked up a second time. Answers
/// the cleared cell, whose detach sweep (70D4A0,
/// [`Simulation::stop_all_targeting_target`]) the caller,
/// `continue_area_damage`, makes next; `None` when no Explodes overlay
/// went.
#[must_use = "a removed overlay's cell owes stop_all_targeting_target"]
pub(crate) fn remove_exploding_overlay(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    cell: NativeCellIdentity,
    rules: &crate::rules::ruleset::RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> Option<(u16, u16)> {
    if !cell_overlay(
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        cell,
    )
    .overlay_id
    .and_then(|id| registry.flags(id))
    .is_some_and(|flags| flags.explodes)
    {
        return None;
    }
    let terrain = map.resolved_terrain.as_ref()?;
    let (x, y) = terrain.native_cell_coord(cell);
    let coord = (x as u16, y as u16);
    // CellRedraw486E70 unions the tactical rectangles and marks radar.
    // Tactical presentation rebuilds each frame; DirtyCells owns radar.
    dirty_cells.mark_cell(coord);
    match cell {
        NativeCellIdentity::Real(_) => {
            let (Some(grid), Some(terrain)) =
                (map.overlay_grid.as_mut(), map.resolved_terrain.as_mut())
            else {
                return None;
            };
            grid.clear_literal_overlay_identity(coord.0, coord.1);
            grid.recalculate_runtime_cell(terrain, registry, coord);
        }
        NativeCellIdentity::Dummy => {
            // Recalc47D2B8 returns immediately for the shared Dummy.
            terrain.shared_cell_dummy().write_overlay_identity(-1);
        }
    }
    publish_cell_and_assign_orphaned_zone(
        playfield_bounds,
        entities,
        interner,
        &mut map.zone_grid,
        &mut map.path_grid,
        &mut map.structure_navigation_cells,
        map.resolved_terrain.as_ref(),
        map.bridge_state.as_ref(),
        map.overlay_grid.as_ref(),
        rules,
        coord,
        None,
    );
    Some(coord)
}

/// Cell+0x44 overlay index, +0x11E data and +0x50 wall owner of a cell
/// already looked up, as Mark (0x005FC570), DestroyOverlay (0x00480CB0),
/// ore growth and the bridge writers leave them during play. OverlayGrid
/// owns a real cell's; the shared dummy keeps its own index and data.
pub fn cell_overlay(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cell: NativeCellIdentity,
) -> OverlayCell {
    let Some(terrain) = resolved_terrain else {
        return OverlayCell::default();
    };
    match cell {
        NativeCellIdentity::Real(index) => {
            let c = &terrain.cells()[index];
            overlays.map_or_else(OverlayCell::default, |grid| *grid.cell(c.rx, c.ry))
        }
        NativeCellIdentity::Dummy => {
            let (identity, state) = terrain.shared_cell_dummy().overlay_identity_state();
            OverlayCell {
                overlay_id: crate::rules::overlay_types::OverlayId::try_from(identity).ok(),
                overlay_data: state,
                wall_owner: None,
                rubble_building_type: None,
            }
        }
    }
}

impl Simulation {
    pub fn cell_objects(
        &self,
        cell: (u16, u16),
        layer: MovementLayer,
    ) -> impl Iterator<Item = CellObjectMember> + '_ {
        cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            cell,
            layer,
        )
    }
}

pub fn cell_objects<'w>(
    occupancy: &'w OccupancyGrid,
    terrain_objects: &'w TerrainObjectStore,
    cell: (u16, u16),
    layer: MovementLayer,
) -> impl Iterator<Item = CellObjectMember> + 'w {
    occupancy.cell_objects(cell.0, cell.1, layer, terrain_objects.members_at(cell))
}

/// `CellClass::GetContent`'s selected list: the deck list (`+0xE8`) when the
/// cell has a `BridgeHead` (`+0x140 & 0x100`), otherwise the ground list
/// (`+0xE4`).
#[inline]
fn native_cell_content_layer(bridge_flag: bool) -> MovementLayer {
    if bridge_flag {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    }
}

/// `CellClass::GetContent`: the deck list (`+0xE8`) when the cell has a
/// `BridgeHead` (`+0x140 & 0x100`), otherwise the ground list (`+0xE4`).
pub(crate) fn native_cell_content<'w>(
    occupancy: &'w OccupancyGrid,
    terrain_objects: &'w TerrainObjectStore,
    terrain: Option<&'w ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> impl Iterator<Item = CellObjectMember> + 'w {
    let layer = native_cell_content_layer(cell_has_bridge_head(terrain, cell));
    cell_objects(occupancy, terrain_objects, cell, layer)
}

/// Whether `native_cell_content`'s list holds a Techno. Terrain members are
/// omitted because they never produce [`CellObjectMember::Entity`], and
/// `GetContent`'s layer choice comes from the same structural bridge flag
/// [`native_cell_content`] reads.
pub(crate) fn native_cell_has_techno_content(
    occupancy: &OccupancyGrid,
    bridge_flag: bool,
    cell: (u16, u16),
) -> bool {
    occupancy
        .cell_objects(
            cell.0,
            cell.1,
            native_cell_content_layer(bridge_flag),
            std::iter::empty(),
        )
        .any(|member| matches!(member, CellObjectMember::Entity(_)))
}

/// `CellClass::ContainsBridge`: the cell's `BridgeHead` flag.
pub(crate) fn cell_has_bridge_head(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        crate::sim::cell_rect::get_cellclass_fallback(
            Some(terrain),
            i32::from(cell.0),
            i32::from(cell.1),
        )
        .bridge_flags_0x1180()
            & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
            != 0
    })
}

impl Simulation {
    /// The head of a cell's ground list (`CellClass+0xE4`), the object
    /// `Tactical::PickObjectAtScreenPoint @ 0x006DA380` falls back to when no
    /// registered object is near the point (`0x006DA4B8..0x006DA4FB`).
    pub fn first_ground_cell_object(&self, cell: (u16, u16)) -> Option<CellObjectMember> {
        first_ground_cell_object(&self.substrate.occupancy, &self.terrain_objects, cell)
    }
}

/// The head of a cell's ground list (`CellClass+0xE4`), the object
/// `Tactical::PickObjectAtScreenPoint @ 0x006DA380` falls back to when no
/// registered object is near the point (`0x006DA4B8..0x006DA4FB`).
pub fn first_ground_cell_object(
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    cell: (u16, u16),
) -> Option<CellObjectMember> {
    cell_objects(occupancy, terrain_objects, cell, MovementLayer::Ground).next()
}

pub fn cell_object_list_location(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    object: CellObjectMember,
) -> Option<((u16, u16), MovementLayer)> {
    match object {
        CellObjectMember::Entity(id) => {
            let (entity, status) = entities.get_with_status(id)?;
            let cell = (entity.position.rx(), entity.position.ry());
            // Object+30 links the list the object's Mark put it in, which
            // follows the object's own layer query, not its path layer:
            // a landed Jumpjet is listed on the ground.
            match occupancy.listed_layer(cell.0, cell.1, id) {
                Some(layer) => status.cell_marked().then_some((cell, layer)),
                None => occupancy.expired_list(id),
            }
        }
        CellObjectMember::Terrain(id) => {
            let terrain = terrain_objects.objects().get(&id)?;
            if !terrain.is_live() {
                return None;
            }
            // CellAddContent47E8D2 appends Buildings to the actual Cell
            // list; FogCell486BA4/contact483495 follow Object+30. The
            // list identity of an alias differs from Get_Cell_Packed.
            let (x, y) = terrain.cell();
            let cell = cell_grid(playfield_bounds, playfield_size_height, resolved_terrain)
                .canonical_coord(i32::from(x), i32::from(y))?;
            Some((cell, MovementLayer::Ground))
        }
    }
}

impl Simulation {
    /// Read Object+30 at the caller's before/after-hit continuation. Movement
    /// replaces the link; a found removal clears it. Never retain a snapshot
    /// of all targets across a synchronous receiver.
    #[cfg(any(test, feature = "test-support"))]
    pub fn next_cell_object(&self, object: CellObjectMember) -> Option<CellObjectMember> {
        next_cell_object(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            object,
        )
    }
}

/// Read Object+30 at the caller's before/after-hit continuation. Movement
/// replaces the link; a found removal clears it, and a casualty its
/// predecessor links past keeps it. Never retain a snapshot
/// of all targets across a synchronous receiver.
pub fn next_cell_object(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    object: CellObjectMember,
) -> Option<CellObjectMember> {
    if let CellObjectMember::Terrain(id) = object {
        // A non-head Terrain bypassed by PointerExpired5F5262 can
        // retain Next after Limbo (RemoveContent47EAF7). An after-hit
        // walker still follows that retained Terrain successor.
        if let Some(next) = terrain_objects.next_in_cell(id) {
            return Some(CellObjectMember::Terrain(next));
        }
    }
    let (cell, layer) = cell_object_list_location(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        entities,
        terrain_objects,
        terrain,
        object,
    )?;
    if matches!(object, CellObjectMember::Terrain(_)) {
        // The represented Terrain-before-Techno subsequence ends at
        // the first appended Building on a live object's ground list.
        return occupancy
            .first_building_on_layer(cell.0, cell.1, layer)
            .map(CellObjectMember::Entity);
    }
    occupancy.next_member(
        cell.0,
        cell.1,
        layer,
        terrain_objects.members_at(cell),
        object,
    )
}
