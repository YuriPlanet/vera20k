// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Pure simulation geometry, coordinate, cell-lookup, playfield, bridge-record,
//! and foundation value primitives shared across `vera20k-sim-pathfinding`,
//! `vera20k-sim-bridge`, and `vera20k-sim`.
//!
//! Every item here is re-exported at its original `crate::sim::...` path so
//! higher simulation modules keep their existing module boundaries.

use crate::map::bridge_facts::MODELED_CELLCLASS_BRIDGE_FLAG_MASK;
use crate::map::cell_index::{CellGrid, NativeCellIdentity, packed_cell_coord};
use crate::map::map_file::MapHeader;
pub use crate::map::playfield::PlayfieldBounds;
use crate::map::playfield::lepton_to_packed_cell_component;
#[cfg(any(test, feature = "test-support"))]
use crate::map::resolved_terrain::SharedCellDummySnapshot;
use crate::map::resolved_terrain::{
    NativeCellQuery, ResolvedTerrainCell, ResolvedTerrainGrid, SharedCellDummy,
};
use crate::rules::foundation::Foundation;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::GeneralBuildingTypes;
use crate::util::lepton::{
    BRIDGE_DECK_HEIGHT_LEPTONS, CELL_CENTER_LEPTON_I32, GROUND_LEVEL_HEIGHT_LEPTONS,
    LEPTONS_PER_CELL_I32, ground_height_leptons,
};
use crate::util::native_x87::{
    MaskedX87Chop53 as X87, MaskedX87Ordering, MaskedX87Value, NativeF64Bits,
};

pub const LEPTONS_PER_CELL: i32 = LEPTONS_PER_CELL_I32;
pub const CELL_CENTER_LEPTONS: i32 = CELL_CENTER_LEPTON_I32;

/// Vertical movement layer for a unit or cell query.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum MovementLayer {
    /// Standard ground surface.
    Ground,
    /// Elevated bridge deck above the ground/water layer.
    Bridge,
    /// Airborne (aircraft, jumpjets at altitude).
    Air,
    /// Burrowed underground (tunnel units).
    Underground,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldCoordinate {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellCoordinate {
    pub x: i32,
    pub y: i32,
}

/// Packed `CellStruct` words, sign-extended as CellStruct-to-Coord642740
/// reads them.
impl From<(i16, i16)> for CellCoordinate {
    #[inline]
    fn from((x, y): (i16, i16)) -> Self {
        Self {
            x: i32::from(x),
            y: i32::from(y),
        }
    }
}

/// Integer world coordinate triplet used by DriveLocomotion state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DriveCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl DriveCoord {
    /// Cell (rx, ry)'s centre ([`cell_center`]) at height `z`.
    #[inline]
    pub fn cell(rx: u16, ry: u16, z: i32) -> Self {
        let cell = CellCoordinate {
            x: i32::from(rx),
            y: i32::from(ry),
        };
        cell_center(cell, z).into()
    }
}

impl From<WorldCoordinate> for DriveCoord {
    #[inline]
    fn from(point: WorldCoordinate) -> Self {
        Self {
            x: point.x,
            y: point.y,
            z: point.z,
        }
    }
}

/// CellStruct-to-Coord642740: centre of `cell` at `floor_z`.
#[inline]
pub fn cell_center(cell: CellCoordinate, floor_z: i32) -> WorldCoordinate {
    WorldCoordinate {
        x: cell
            .x
            .wrapping_mul(LEPTONS_PER_CELL)
            .wrapping_add(CELL_CENTER_LEPTONS),
        y: cell
            .y
            .wrapping_mul(LEPTONS_PER_CELL)
            .wrapping_add(CELL_CENTER_LEPTONS),
        z: floor_z,
    }
}

/// Native480510's overlay prefix returns here or continues through the
/// corresponding Building/Gate object-list arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallConnectionStep {
    Return(bool),
    Buildings(WallFamily),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallFamily {
    Gdi,
    Nod,
}

/// Read-only lookup into the live ground building list for wall connectivity
/// (0x0048055F and 0x004805BF), allowing `overlay_grid` to stay independent of
/// `OccupancyGrid` and `EntityStore`.
pub trait WallBuildingConnect {
    /// `family` is `None` for a wall gamemd joins to no building.
    fn connects(&self, cell: (u16, u16), family: Option<WallFamily>, east_west: bool) -> bool;
}

/// `CellClass::IsWallConnectableInDirection @ 0x00480510..0x00480622` overlay prefix.
#[inline]
pub fn wall_connection_step(
    stored: i32,
    requested: i32,
    overlays: Option<&OverlayTypeRegistry>,
    ares: bool,
    npatch: Option<&GeneralBuildingTypes>,
) -> WallConnectionStep {
    if stored != -1 && stored == requested {
        WallConnectionStep::Return(true)
    } else if requested == -1 {
        WallConnectionStep::Return(any_wall_overlay(stored, overlays, ares, npatch))
    } else {
        match requested {
            0 | 2 => WallConnectionStep::Buildings(WallFamily::Gdi),
            26 => WallConnectionStep::Buildings(WallFamily::Nod),
            _ => WallConnectionStep::Return(false),
        }
    }
}

#[inline]
fn any_wall_overlay(
    stored: i32,
    overlays: Option<&OverlayTypeRegistry>,
    ares: bool,
    npatch: Option<&GeneralBuildingTypes>,
) -> bool {
    if let Some(npatch) = npatch
        && crate::rules::overlay_types::OverlayId::try_from(stored)
            .ok()
            .is_some_and(|id| npatch.is_wall_overlay(id))
    {
        return true;
    }
    if ares && let Some(overlays) = overlays {
        return crate::rules::overlay_types::OverlayId::try_from(stored)
            .ok()
            .and_then(|id| overlays.flags(id))
            .is_some_and(|flags| flags.wall);
    }
    matches!(stored, 2 | 26 | 243)
}

/// Binary bridge record kind (`BridgeRecord+0x0C`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum BridgeRecordKind {
    #[default]
    High,
    Low,
}

/// A bridge's map-load endpoint pair for zone connectivity.
/// Mirrors gamemd.exe BridgeRecord at MapClass+0x54 (16 bytes each).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BridgeEndpointRecord {
    /// First endpoint discovered by the record builder.
    pub endpoint_a: (u16, u16),
    /// Matching far endpoint discovered by the record builder.
    pub endpoint_b: (u16, u16),
    /// Whether the bridge is traversable (false = destroyed).
    pub active: bool,
    /// High vs low bridge record kind.
    #[serde(default)]
    pub bridge_kind: BridgeRecordKind,
}

impl BridgeEndpointRecord {
    #[inline]
    pub fn is_high(&self) -> bool {
        self.bridge_kind == BridgeRecordKind::High
    }
}

/// Read-only bridge sprite check supplied by `OverlayGrid` to `PathGrid`
/// projection without coupling `vera20k-sim-pathfinding` to `overlay_grid` or
/// `bridge_state`.
pub trait BridgeOverlayLookup {
    fn has_intact_bridge_sprite(&self, rx: u16, ry: u16, raw_flags: u32) -> bool;
}

/// Zero-sized empty [`BridgeOverlayLookup`] for callers passing `None` overlays.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoBridgeOverlays;

impl BridgeOverlayLookup for NoBridgeOverlays {
    #[inline]
    fn has_intact_bridge_sprite(&self, _rx: u16, _ry: u16, _raw_flags: u32) -> bool {
        false
    }
}

/// A non-null cell reference — `Real` for an in-range, present cell, or `Dummy`
/// viewing the one live fallback CellClass identity after an out-of-range /
/// missing lookup.
#[derive(Debug, Clone)]
pub enum CellRef<'a> {
    Real(&'a ResolvedTerrainCell),
    Dummy { cell: SharedCellDummy },
}

impl PartialEq for CellRef<'_> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (CellRef::Real(a), CellRef::Real(b)) => std::ptr::eq(*a, *b),
            (CellRef::Dummy { cell: a }, CellRef::Dummy { cell: b }) => a.same_identity(b),
            _ => false,
        }
    }
}
impl Eq for CellRef<'_> {}

impl CellRef<'_> {
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn dummy_snapshot(&self) -> Option<SharedCellDummySnapshot> {
        match self {
            CellRef::Real(_) => None,
            CellRef::Dummy { cell } => Some(cell.snapshot()),
        }
    }

    /// `CellClass+0x11B`, the signed level of the real cell or of the shared
    /// dummy the stamping lookup selected.
    #[inline]
    pub fn signed_level(&self) -> i8 {
        match self {
            CellRef::Real(cell) => cell.level as i8,
            CellRef::Dummy { cell } => cell.snapshot().level,
        }
    }

    /// Live `CellClass+0x140 & 0x1180` view for consumers that must inspect
    /// the same real-or-dummy result selected by the stamping lookup.
    #[inline]
    pub fn bridge_flags_0x1180(&self) -> u32 {
        match self {
            CellRef::Real(cell) => cell.bridge_facts.raw_flags & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
            CellRef::Dummy { cell } => cell.bridge_flags_0x1180(),
        }
    }

    /// Cell486840/480A30: the receiver's signed packed center and current
    /// ground height, without a bridge-deck rise.
    #[inline]
    pub fn center_coordinate(&self) -> Option<DriveCoord> {
        let (x, y, level, slope) = self.packed_ground();
        cell_own_coords(x, y, level, slope)
    }

    /// [`Self::center_coordinate`], at Z 0 for a slope byte past the native
    /// 21-record table (21 and up).
    #[inline]
    pub fn get_coords(&self) -> DriveCoord {
        let (x, y, level, slope) = self.packed_ground();
        cell_coords_or_flat(x, y, level, slope)
    }

    /// The signed packed coordinate, level and slope GetCoords reads.
    #[inline]
    fn packed_ground(&self) -> (i32, i32, u8, u8) {
        match self {
            Self::Real(cell) => (
                i32::from(cell.rx as i16),
                i32::from(cell.ry as i16),
                cell.level,
                cell.slope_type,
            ),
            Self::Dummy { cell } => {
                let value = cell.snapshot();
                (
                    value.coord.0,
                    value.coord.1,
                    value.level as u8,
                    value.slope_type,
                )
            }
        }
    }
}

#[inline]
pub fn cell_own_coords(x: i32, y: i32, level: u8, slope: u8) -> Option<DriveCoord> {
    let point = cell_center(CellCoordinate { x, y }, 0);
    Some(DriveCoord {
        x: point.x,
        y: point.y,
        z: ground_height_leptons(level, slope, point.x, point.y).ok()?,
    })
}

/// Project a cell with the same out-of-table slope fallback as GetCoords.
#[inline]
pub fn cell_coords_or_flat(x: i32, y: i32, level: u8, slope: u8) -> DriveCoord {
    cell_own_coords(x, y, level, slope).unwrap_or_else(|| {
        let point = cell_center(CellCoordinate { x, y }, 0);
        DriveCoord {
            x: point.x,
            y: point.y,
            z: point.z,
        }
    })
}

#[inline]
fn detached_dummy(x: i32, y: i32) -> SharedCellDummy {
    let dummy = SharedCellDummy::fresh();
    dummy.stamp_coord(x, y);
    dummy
}

/// Engine `Get_CellClass`: coord -> cell via the fixed stride; an out-of-range or
/// missing cell returns `CellRef::Dummy`.
#[inline]
pub fn get_cellclass_fallback<'a>(
    terrain: Option<&'a ResolvedTerrainGrid>,
    x: i32,
    y: i32,
) -> CellRef<'a> {
    let (x, y) = packed_cell_coord(x, y);
    let Some(terrain) = terrain else {
        return CellRef::Dummy {
            cell: detached_dummy(x, y),
        };
    };
    let query = NativeCellQuery::canonical(terrain);
    native_cell_ref(&query, query.lookup((x as i16, y as i16)))
}

/// The view of one identity a Map lookup returned through `query`.
#[inline]
pub fn native_cell_ref<'a>(query: &NativeCellQuery<'a>, cell: NativeCellIdentity) -> CellRef<'a> {
    match cell {
        NativeCellIdentity::Real(index) => CellRef::Real(query.terrain().draw_cell_at(index)),
        NativeCellIdentity::Dummy => CellRef::Dummy {
            cell: query.dummy(),
        },
    }
}

/// The view of `cell`, an identity the canonical lookup on `terrain` returned.
#[inline]
pub fn canonical_cell_ref(terrain: &ResolvedTerrainGrid, cell: NativeCellIdentity) -> CellRef<'_> {
    native_cell_ref(&NativeCellQuery::canonical(terrain), cell)
}

#[inline]
pub fn get_cellclass_in_query<'a>(
    terrain: Option<&'a ResolvedTerrainGrid>,
    x: i32,
    y: i32,
    query: Option<&NativeCellQuery<'a>>,
) -> CellRef<'a> {
    let Some(query) = query else {
        return get_cellclass_fallback(terrain, x, y);
    };
    debug_assert!(terrain.is_some_and(|terrain| std::ptr::eq(terrain, query.terrain())));
    native_cell_ref(query, query.lookup((x as i16, y as i16)))
}

/// Engine world/lepton coordinate lookup, `MapClass::Get_CellClass @ 0x00565730`.
#[inline]
pub fn get_cellclass_fallback_leptons<'a>(
    terrain: Option<&'a ResolvedTerrainGrid>,
    x_leptons: i32,
    y_leptons: i32,
) -> CellRef<'a> {
    let Some(terrain) = terrain else {
        let (x, y) = packed_cell_coord(x_leptons / 256, y_leptons / 256);
        return CellRef::Dummy {
            cell: detached_dummy(x, y),
        };
    };
    let query = NativeCellQuery::canonical(terrain);
    native_cell_ref(&query, query.lookup_world(x_leptons, y_leptons))
}

/// Explicit mode-zero `MapClass::IsCellInPlayfield @ 0x00578460` seam.
#[cfg(any(test, feature = "test-support"))]
#[inline]
pub fn cell_is_in_playfield_geometry_only(cell: (i32, i32), bounds: PlayfieldBounds) -> bool {
    bounds.contains_geometry_packed(cell.0, cell.1)
}

/// Explicit mode-one `MapClass::IsCellInPlayfield @ 0x00578460` seam.
#[inline]
pub fn cell_is_in_playfield_height_aware(
    cell: (i32, i32),
    bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    cell_is_in_playfield_height_aware_in_query(cell, bounds, terrain, None)
}

/// Map578540 mode1 reads an already-retained Cell pointer.
#[inline]
pub fn retained_cell_is_in_playfield(
    cell: NativeCellIdentity,
    bounds: Option<PlayfieldBounds>,
    cells: &NativeCellQuery<'_>,
) -> bool {
    let Some(bounds) = bounds else { return false };
    let coord = cells.coord(cell);
    let (level, slope) = cells.ground_fields(cell);
    bounds.contains_height_aware_packed(i32::from(coord.0), i32::from(coord.1), level as i8, slope)
}

#[inline]
pub fn cell_is_in_playfield_height_aware_in_query(
    cell: (i32, i32),
    bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
    query: Option<&NativeCellQuery<'_>>,
) -> bool {
    let Some(bounds) = bounds else {
        return false;
    };
    let (x, y) = packed_cell_coord(cell.0, cell.1);
    let (level, slope) = match get_cellclass_in_query(terrain, x, y, query) {
        CellRef::Real(cell) => (cell.level as i8, cell.slope_type),
        CellRef::Dummy { cell } => {
            let snapshot = cell.snapshot();
            (snapshot.level, snapshot.slope_type)
        }
    };
    bounds.contains_height_aware_packed(x, y, level, slope)
}

/// `MapClass::Clamp_To_Playfield @ 0x00586E50`.
pub fn clamp_cell_to_playfield<'a>(
    cell: (i32, i32),
    bounds: PlayfieldBounds,
    terrain: Option<&'a ResolvedTerrainGrid>,
    query: Option<&NativeCellQuery<'a>>,
) -> (i32, i32) {
    let (mut x, mut y) = packed_cell_coord(cell.0, cell.1);
    let right = bounds
        .off_104
        .wrapping_add(bounds.off_fc)
        .wrapping_mul(2)
        .wrapping_sub(bounds.base);
    if x.wrapping_sub(y) >= right {
        let correction = 1_i32
            .wrapping_sub(bounds.off_fc)
            .wrapping_sub(bounds.off_104)
            .wrapping_mul(2)
            .wrapping_sub(y)
            .wrapping_add(bounds.base)
            .wrapping_add(x)
            / 2;
        x = x.wrapping_sub(correction);
        y = y.wrapping_add(correction);
    } else if y.wrapping_sub(x) >= bounds.base.wrapping_sub(bounds.off_fc.wrapping_mul(2)) {
        let correction = bounds
            .off_fc
            .wrapping_mul(2)
            .wrapping_add(2)
            .wrapping_sub(bounds.base)
            .wrapping_sub(x)
            .wrapping_add(y)
            / 2;
        y = y.wrapping_sub(correction);
        x = x.wrapping_add(correction);
    }

    let (level, slope) = match get_cellclass_in_query(terrain, x, y, query) {
        CellRef::Real(cell) => (cell.level as i8, cell.slope_type),
        CellRef::Dummy { cell } => {
            let snapshot = cell.snapshot();
            (snapshot.level, snapshot.slope_type)
        }
    };
    let sum = x.wrapping_add(y);
    let height = bounds.slope_adjusted_height(sum, level, slope);
    let low = bounds
        .base
        .wrapping_add(bounds.off_100.wrapping_mul(2))
        .wrapping_add(height);
    let high = bounds
        .base
        .wrapping_add(2)
        .wrapping_add(bounds.off_108.wrapping_add(bounds.off_100).wrapping_mul(2))
        .wrapping_add(height);
    let step = if sum <= low {
        1
    } else if sum > high {
        -1
    } else {
        return packed_cell_coord(x, y);
    };
    loop {
        x = x.wrapping_add(step);
        y = y.wrapping_add(step);
        if cell_is_in_playfield_height_aware_in_query((x, y), Some(bounds), terrain, query) {
            return packed_cell_coord(x, y);
        }
    }
}

/// Forced-mode-one signed-lepton wrapper for the playfield check, through an
/// optional caller-supplied cell query (`None` uses the canonical world query).
#[inline]
pub fn cell_is_in_playfield_leptons_in_query(
    coord: (i32, i32, i32),
    bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
    query: Option<&NativeCellQuery<'_>>,
) -> bool {
    let cell = (
        lepton_to_packed_cell_component(coord.0),
        lepton_to_packed_cell_component(coord.1),
    );
    cell_is_in_playfield_height_aware_in_query(cell, bounds, terrain, query)
}

/// Forced-mode-one signed-lepton wrapper from `MapClass::IsCoordInPlayfield @ 0x005785F0`.
#[inline]
pub fn cell_is_in_playfield_leptons(
    coord: (i32, i32, i32),
    bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    cell_is_in_playfield_leptons_in_query(coord, bounds, terrain, None)
}

/// Retained live high-bridge Z for a caller that already resolved its Cell.
#[inline]
pub fn corrected_deck_z(terrain: &ResolvedTerrainGrid, cell: NativeCellIdentity) -> Option<i32> {
    terrain
        .corrected_high_bridge_deck_at(cell)
        .map(|level| i32::from(level) * GROUND_LEVEL_HEIGHT_LEPTONS)
}

/// `ObjectClass::SetHeight @ 0x005F5FA0`'s Z for a sampled ground.
#[inline]
pub fn z_at_height(ground: i32, height: i32, on_bridge: bool) -> i32 {
    ground.wrapping_add(height).wrapping_add(if on_bridge {
        BRIDGE_DECK_HEIGHT_LEPTONS
    } else {
        0
    })
}

/// Map578080 through the caller's query identity.
#[inline]
pub fn query_ground_height(cells: &NativeCellQuery<'_>, point: DriveCoord) -> Result<i32, String> {
    let cell = cells.lookup_world(point.x, point.y);
    ground_height_in_cell(cells, cell, point)
}

#[inline]
pub fn ground_height_in_cell(
    cells: &NativeCellQuery<'_>,
    cell: NativeCellIdentity,
    point: DriveCoord,
) -> Result<i32, String> {
    let (level, slope) = cells.ground_fields(cell);
    ground_height_leptons(level, slope, point.x, point.y)
        .map_err(|error| format!("native ground query: {error:?}"))
}

/// Surface Z in leptons for a caller that already knows its layer.
#[inline]
pub fn query_surface_z(
    cells: &NativeCellQuery<'_>,
    point: DriveCoord,
    on_bridge: bool,
) -> Result<i32, String> {
    let cell = cells.lookup_world(point.x, point.y);
    if on_bridge && let Some(spans) = cells.terrain().bridge_spans() {
        let p = cells.coord(cell);
        if spans
            .level_at_z((p.0 as u16, p.1 as u16), point.z)
            .is_some()
        {
            return Ok(point.z);
        }
    }
    if on_bridge && let Some(deck) = corrected_deck_z(cells.terrain(), cell) {
        return Ok(deck);
    }
    let ground = ground_height_in_cell(cells, cell, point)?;
    Ok(z_at_height(ground, 0, on_bridge))
}

/// Deck Z for a caller that samples ground before its separate bridge lookup.
#[inline]
pub fn deck_surface_z(cells: &NativeCellQuery<'_>, cell: NativeCellIdentity, ground: i32) -> i32 {
    corrected_deck_z(cells.terrain(), cell).unwrap_or_else(|| z_at_height(ground, 0, true))
}

/// Object+1BC receiver5F6960 performs two Map565730 lookups from physical Object+9C.
#[inline]
pub fn query_object_cell(cells: &NativeCellQuery<'_>, physical: DriveCoord) -> NativeCellIdentity {
    let _ = cells.lookup_world(physical.x, physical.y);
    cells.lookup_world(physical.x, physical.y)
}

/// Object5F5F00: signed current-cell level plus four for OnBridge.
#[inline]
pub fn query_object_cell_height(
    cells: &NativeCellQuery<'_>,
    physical: DriveCoord,
    on_bridge: bool,
) -> i32 {
    let cell = query_object_cell(cells, physical);
    if on_bridge && let Some(spans) = cells.terrain().bridge_spans() {
        let p = cells.coord(cell);
        if let Some(level) = spans.level_at_z((p.0 as u16, p.1 as u16), physical.z) {
            return i32::from(level);
        }
    }
    if on_bridge && let Some(deck) = cells.terrain().corrected_high_bridge_deck_at(cell) {
        return i32::from(deck);
    }
    i32::from(cells.ground_fields(cell).0 as i8) + if on_bridge { 4 } else { 0 }
}

/// ObjectClass::GetHealthRatio (gamemd.exe 0x005F5C60..0x005F5C7F).
#[inline]
pub fn health_ratio(current: i32, strength: i32) -> MaskedX87Value {
    X87::div(X87::load_i32(current), X87::load_i32(strength))
}

/// Compare the native health ratio against `threshold` without host-float conversion.
#[inline]
pub fn compare_health_ratio(current: i32, strength: i32, threshold: f64) -> MaskedX87Ordering {
    X87::compare(
        health_ratio(current, strength),
        X87::load_f64(NativeF64Bits::from_bits(threshold.to_bits())),
    )
}

/// Padded spatial-threat index inlined by native readers (`0x0056BCD0`,
/// `0x00585F40`) and zone hierarchy seeds (`0x00581F90`, `0x00584550`).
#[inline]
pub fn spatial_threat_index_for_grid(grid: CellGrid, cell: (i16, i16)) -> i32 {
    let side = i32::from(grid.side()) / 4 + 2;
    side + 1 + i32::from(cell.0) / 4 + side * (i32::from(cell.1) / 4)
}

/// Map raw signed INI occupation mask bits (0..=7) into Cell+124 (`0x04|0x08|0x10`).
#[inline]
pub const fn terrain_raw_occupation_mask(source_mask: i32) -> u8 {
    ((source_mask & 0x07) as u8) << 2
}

/// The building's foundation cells in `vt+0x108(0)` list order, from its origin cell.
#[inline]
pub fn foundation_cells(
    rx: u16,
    ry: u16,
    foundation: &Foundation,
) -> impl Iterator<Item = (u16, u16)> + '_ {
    foundation.cell_offsets().filter_map(move |(dx, dy)| {
        let x = u16::try_from(i32::from(rx) + i32::from(dx)).ok()?;
        let y = u16::try_from(i32::from(ry) + i32::from(dy)).ok()?;
        Some((x, y))
    })
}

/// Building foundation cells that block ground movement, accounting for `Bib=yes`.
#[inline]
pub fn building_movement_blocking_cells(
    origin: (u16, u16),
    foundation: &Foundation,
    has_bib: bool,
) -> impl Iterator<Item = (u16, u16)> + '_ {
    let (origin_rx, origin_ry) = origin;
    foundation_cells(origin_rx, origin_ry, foundation).filter(move |&(x, y)| {
        !has_bib
            || x.checked_add(1).is_some_and(|east| {
                let dx = i32::from(east) - i32::from(origin_rx);
                let dy = i32::from(y) - i32::from(origin_ry);
                i16::try_from(dx)
                    .ok()
                    .zip(i16::try_from(dy).ok())
                    .is_some_and(|offset| foundation.contains_cell_offset(offset))
            })
    })
}

/// Native MapClass+0x124..+0x130 inclusive cell-array rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeStartBounds {
    pub min_rx: u16,
    pub min_ry: u16,
    pub width: u16,
    pub height: u16,
}

impl NativeStartBounds {
    /// Construct the post-Resize cell-array rectangle (`MapClass::Resize @
    /// 0x00565C10`) from diamond `[Map] Size` dimensions `(width, height)`.
    ///
    /// Both [`Self::from_map_header`] and `sim_map_services::map_rect` derive
    /// `MapRect` (`MapClass+0x124..+0x130`) through this single formula:
    /// `(1, 1, width + height - 1, width + height - 1)`.
    #[inline]
    pub fn from_diamond_size(width: i32, height: i32) -> Option<Self> {
        if width < 0 || height < 0 {
            return None;
        }
        let extent = width.checked_add(height)?;
        if extent <= 1 {
            return None;
        }
        let side = u16::try_from(extent - 1).ok()?;
        Some(Self {
            min_rx: 1,
            min_ry: 1,
            width: side,
            height: side,
        })
    }

    /// Construct the post-Resize cell-array rectangle directly from parsed
    /// `[Map] Size`, before Fill has produced a resolved terrain grid.
    #[inline]
    pub fn from_map_header(header: &MapHeader) -> Option<Self> {
        if !header.fits_cell_grid() {
            return None;
        }
        Self::from_diamond_size(
            i32::try_from(header.width).ok()?,
            i32::try_from(header.height).ok()?,
        )
    }

    /// Construct from explicit `(extent_x, extent_y)` cell-array extents.
    #[inline]
    pub fn from_extents(extent_x: u16, extent_y: u16) -> Self {
        Self {
            min_rx: 1,
            min_ry: 1,
            width: extent_x.saturating_sub(1),
            height: extent_y.saturating_sub(1),
        }
    }

    /// Return this rectangle as `[left, top, width, height]` (`MapClass+0x124..+0x130`).
    #[inline]
    pub const fn as_map_rect(self) -> [i32; 4] {
        [
            self.min_rx as i32,
            self.min_ry as i32,
            self.width as i32,
            self.height as i32,
        ]
    }

    /// The inclusive test native walks make against `+0x124..+0x130`.
    #[inline]
    pub fn contains(self, at: (i16, i16)) -> bool {
        let (left, top) = (i32::from(self.min_rx), i32::from(self.min_ry));
        (left..=left + i32::from(self.width)).contains(&i32::from(at.0))
            && (top..=top + i32::from(self.height)).contains(&i32::from(at.1))
    }

    #[inline]
    pub fn max_rx(self) -> u16 {
        self.min_rx.saturating_add(self.width.saturating_sub(1))
    }

    #[inline]
    pub fn max_ry(self) -> u16 {
        self.min_ry.saturating_add(self.height.saturating_sub(1))
    }

    #[inline]
    pub fn clamp(self, rx: i32, ry: i32) -> (u16, u16) {
        (
            rx.clamp(i32::from(self.min_rx), i32::from(self.max_rx())) as u16,
            ry.clamp(i32::from(self.min_ry), i32::from(self.max_ry())) as u16,
        )
    }
}

/// Retail power ratio left in x87 precision: output at least drain or zero drain
/// yields 1.0, zero output yields 0.0, otherwise `output / drain` under 53-bit chop.
pub fn native_power_ratio(output: i32, drain: i32) -> MaskedX87Value {
    if output >= drain || drain == 0 {
        X87::load_f64(NativeF64Bits::ONE)
    } else if output == 0 {
        X87::load_f64(NativeF64Bits::POSITIVE_ZERO)
    } else {
        X87::div(X87::load_i32(output), X87::load_i32(drain))
    }
}
