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
use crate::sim::occupancy::RawPlanes;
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
pub(crate) fn cell_overlay(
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
                overlay_id: u8::try_from(identity).ok(),
                overlay_data: state,
                wall_owner: None,
                rubble_building_type: None,
            }
        }
    }
}

impl Simulation {
    const STRUCTURAL_OCCUPATION_BITS: u8 = 0xA0;
    /// The infantry sub-cell bits: `0x01`, `0x02`, `0x04`, `0x08` and `0x10`.
    const INFANTRY_OCCUPATION_BITS: u8 = 0x1F;

    /// The bits this plane may drop: none while any content member holds the
    /// cell, otherwise vehicles and buildings, plus the infantry sub-cells when
    /// the plane records the Infantry that wrote them.
    ///
    /// The owner is one slot per plane (`RawCellOccupation::write` overwrites
    /// it), so the infantry half is a heuristic, not a per-bit proof: a plane
    /// that mixed an anim's MakeInfantry reservation (`None`) with a real
    /// Infantry owner reads as owned and loses the anim's bits with the stale
    /// one's. That errs towards the anim, which re-marks on its next frame, and
    /// it is the only signal the byte carries.
    pub(crate) fn orphan_mask(bits: u8, owned: bool, occupied: bool) -> u8 {
        if occupied {
            return 0;
        }
        let structural = bits & Self::STRUCTURAL_OCCUPATION_BITS;
        let infantry = if owned {
            bits & Self::INFANTRY_OCCUPATION_BITS
        } else {
            0
        };
        structural | infantry
    }

    /// VERA: a raw occupation byte is a derived fact, so a plane may never claim
    /// an occupant the cell's content list does not hold. Native keeps the two
    /// as independent writes and several paths leave them apart for good - the
    /// invisible "air wall" that refuses vehicles and building placement while
    /// nothing stands there. Clearing orphans once per frame, after every
    /// object turn, keeps the invariant without each path remembering it.
    /// VERA-only by design: the wall is a defect, not behaviour.
    ///
    /// Deliberately conservative, because the byte and the lists do not agree
    /// on which plane they mean (`raw_occupation_plane` picks by Z,
    /// `cell_list_layer_for_entity` by `on_bridge`):
    ///
    /// * A member on **either** layer keeps the whole cell: a plane mismatch
    ///   must never read as an orphan.
    /// * `0x40`, a landed aircraft's ObjectClass mark, is never touched: an
    ///   airborne object is no cell-list member either.
    /// * The shared dummy cell lives beside the grid, not in it, so it is not
    ///   swept here.
    ///
    /// The clear goes through [`RawCellOccupationGrid::write_occupant`], the
    /// Unmark semantics that also resets the Infantry owner once the functional
    /// sub-cells (`0x1C`) are clear - otherwise the entry could never be pruned
    /// and an unoccupied cell would gain a second representation in the grid
    /// and in the state hash.
    pub(crate) fn reconcile_cell_occupation(&mut self) {
        use MovementLayer as Layer;
        let planes: Vec<((u16, u16), RawPlanes)> =
            self.substrate.raw_cell_occupation.planes().collect();
        let mut orphans: Vec<((u16, u16), Layer, u8)> = Vec::new();
        for (cell, raw) in planes {
            let occupied = self.cell_objects(cell, Layer::Ground).next().is_some()
                || self.cell_objects(cell, Layer::Bridge).next().is_some();
            let ground =
                Self::orphan_mask(raw.ground, raw.ground_infantry_owner.is_some(), occupied);
            let deck = Self::orphan_mask(raw.deck, raw.deck_infantry_owner.is_some(), occupied);
            if ground != 0 {
                orphans.push((cell, Layer::Ground, ground));
            }
            if deck != 0 {
                orphans.push((cell, Layer::Bridge, deck));
            }
        }
        for &((x, y), layer, bits) in &orphans {
            self.substrate.raw_cell_occupation.write_occupant(
                crate::sim::occupancy::RawCellKey::Real(x, y),
                layer,
                bits,
                None,
                false,
            );
        }
        if let Some(&(cell, layer, bits)) = orphans.first() {
            log::warn!(
                "occupation: cleared {count} orphan plane(s) this frame, e.g. {cell:?} {layer:?} bit=0x{bits:02X}",
                count = orphans.len()
            );
        }
    }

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

/// `CellClass::GetContent`: the deck list (`+0xE8`) when the cell has a
/// `BridgeHead` (`+0x140 & 0x100`), otherwise the ground list (`+0xE4`).
pub(crate) fn native_cell_content<'w>(
    occupancy: &'w OccupancyGrid,
    terrain_objects: &'w TerrainObjectStore,
    terrain: Option<&'w ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> impl Iterator<Item = CellObjectMember> + 'w {
    let layer = if cell_has_bridge_head(terrain, cell) {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    cell_objects(occupancy, terrain_objects, cell, layer)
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

pub(crate) fn cell_object_list_location(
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
            let entity = entities.get(id)?;
            let cell = (entity.position.rx(), entity.position.ry());
            // Object+30 links the list the object's Mark put it in, which
            // follows the object's own layer query, not its path layer:
            // a landed Jumpjet is listed on the ground.
            let layer = occupancy.listed_layer(cell.0, cell.1, id)?;
            entity.lifecycle.cell_marked().then_some((cell, layer))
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
    #[cfg(test)]
    pub(crate) fn next_cell_object(&self, object: CellObjectMember) -> Option<CellObjectMember> {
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
/// replaces the link; a found removal clears it. Never retain a snapshot
/// of all targets across a synchronous receiver.
pub(crate) fn next_cell_object(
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
    let mut members = cell_objects(occupancy, terrain_objects, cell, layer);
    members.find(|candidate| *candidate == object)?;
    members.next()
}
