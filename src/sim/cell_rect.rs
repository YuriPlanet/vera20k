//! Native-shaped CellRect passability and occupancy validators, and the
//! shared cell leaf `CellClass::CheckCellPassability @ 0x004834A0`
//! ([`check_cell_passability`]) that the passability rectangle and every
//! single-cell caller use.
//!
//! These are read-only substrate facades over the existing Rust grids. They do
//! not collapse terrain, overlays, reservations, and object-list occupancy into
//! one store; the point is to expose the two distinct gamemd validator surfaces
//! while preserving the current Rust-native ownership split.

use std::collections::BTreeMap;

use crate::map::playfield::rect_playfield_corners;
use crate::map::resolved_terrain::{
    OverlayPassability, ResolvedTerrainGrid, SharedCellDummy, zone_class,
};
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS;

// Fixed cell indexing is map-owned (map::cell_index, F05); sim re-exports
// so runtime consumers keep their paths.
pub use crate::map::cell_index::{CELL_ROW_STRIDE, MAX_CELL_INDEX, cell_linear_index};
pub(crate) use crate::map::cell_index::{canonical_cell_coord, packed_cell_coord};
pub use crate::map::playfield::PlayfieldBounds;

pub use crate::sim::sim_geo::{
    CellRef, NativeStartBounds, canonical_cell_ref, cell_is_in_playfield_height_aware,
    cell_is_in_playfield_height_aware_in_query, cell_is_in_playfield_leptons,
    cell_is_in_playfield_leptons_in_query, clamp_cell_to_playfield, get_cellclass_fallback,
    get_cellclass_fallback_leptons, get_cellclass_in_query, native_cell_ref,
    retained_cell_is_in_playfield,
};
#[cfg(any(test, feature = "test-support"))]
pub use crate::sim::sim_geo::cell_is_in_playfield_geometry_only;

pub use crate::sim::cell_rect_state::{CellSpreadOffsets, MAX_CELL_SPREAD, cell_spread_offsets};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// The seven arguments of `CellClass::CheckCellPassability @ 0x004834A0`,
/// in native order: `(SpeedType, ignoreInfantry, ignoreVehicles, zone,
/// MovementZone, level, isBridge)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellPassabilityArgs {
    pub speed_type: SpeedType,
    pub ignore_infantry: bool,
    pub ignore_vehicles: bool,
    /// `None` is native zone `-1`: no zone comparison.
    pub zone: Option<u32>,
    pub movement_zone: MovementZone,
    /// `None` is native level `-1`: the deck of a bridge cell, else ground.
    pub level: Option<i16>,
    /// Forwarded to the nested `GetZoneID`, and admits the ground plane of a
    /// bridge cell at its base level.
    pub is_bridge: bool,
}

/// The live map [`check_cell_passability`] reads through one CellClass.
#[derive(Clone, Copy)]
pub struct CellPassabilityMap<'a> {
    /// The CellClass array. `None` only before Fill, when every CellClass
    /// still holds constructor defaults (pre-Fill `Gather_Start_Positions`).
    pub terrain: Option<&'a ResolvedTerrainGrid>,
    /// Owner of a real cell's `+0x44` overlay identity.
    pub overlays: Option<&'a OverlayGrid>,
    /// `MapClass::GetZoneID @ 0x0056D230` for a zone argument other than -1.
    pub zones: Option<&'a ZoneGrid>,
    /// The query that resolved the cell, reused by the nested zone lookup.
    pub native_cells: Option<&'a crate::map::resolved_terrain::NativeCellQuery<'a>>,
    /// Live `+0x124`/`+0x128` occupation planes.
    pub raw_occupation: Option<&'a RawCellOccupationGrid>,
    /// Without raw planes, a listed object on a layer projects to bit 0x40.
    pub listed_occupancy: Option<&'a OccupancyGrid>,
}

/// The live map's cells, overlays, zones and raw occupation planes, for
/// [`check_cell_passability`] on a cell from the canonical lookup.
pub fn cell_passability_map<'w>(
    raw_occupation: &'w RawCellOccupationGrid,
    zone_grid: Option<&'w ZoneGrid>,
    terrain: Option<&'w ResolvedTerrainGrid>,
    overlays: Option<&'w OverlayGrid>,
) -> CellPassabilityMap<'w> {
    CellPassabilityMap {
        terrain,
        overlays,
        zones: zone_grid,
        native_cells: None,
        raw_occupation: Some(raw_occupation),
        listed_occupancy: None,
    }
}

/// Deterministic result of `CellClass::CheckCellPassability @ 0x004834A0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsClearToMoveResult {
    /// Winged returns before CellClass selects a terrain or occupation plane.
    ClearWinged,
    Clear {
        selected_layer: MovementLayer,
    },
    ZoneMismatch,
    LevelMismatch,
    Occupied {
        remaining_bits: u8,
    },
    WallBlocked,
    LandBlocked,
}

impl IsClearToMoveResult {
    /// Whether `0x004834A0` returns true.
    pub fn admits(self) -> bool {
        matches!(self, Self::ClearWinged | Self::Clear { .. })
    }
}

/// `CellClass::CheckCellPassability @ 0x004834A0` on `cell`, the CellClass
/// its caller looked up. Every port of a native call to `0x004834A0` comes
/// here, directly or through [`check_rect_cell_passability`]
/// (`CellRect::CheckPassability @ 0x0056E7C0`). In order:
/// - Winged admits before any Cell read (`0x004834A7`);
/// - a zone other than -1 must equal `GetZoneID(+0x24, MovementZone,
///   isBridge)` (`0x004834BF..0x004834D6`);
/// - the level selects the ground (`+0x124`) or deck (`+0x128`) occupation
///   byte, or refuses (`0x004834E1..0x00483552`); the ignore arguments mask
///   it with `0xE0`/`0x5F` and any bit left refuses (`0x00483558..0x00483572`);
/// - the land half reads the cell ([`CellLand`], `0x0048357D..0x004835F4`).
pub fn check_cell_passability(
    cell: &CellRef<'_>,
    args: CellPassabilityArgs,
    map: &CellPassabilityMap<'_>,
) -> IsClearToMoveResult {
    if args.speed_type == SpeedType::Winged {
        return IsClearToMoveResult::ClearWinged;
    }
    let requested_zone = args.zone.filter(|&zone| zone != u32::MAX);
    // Raw row 0xFFFF and the missing-record DWORD 0xFFFFFFFF are distinct;
    // neither is projected through reduced layers. No answer never matches.
    let actual_zone = match (requested_zone, map.terrain, map.zones) {
        (None, _, _) => 0,
        (Some(_), Some(terrain), Some(zones)) => {
            let coord = match cell {
                CellRef::Real(cell) => (cell.rx, cell.ry),
                CellRef::Dummy { cell } => {
                    let (x, y) = cell.snapshot().coord;
                    (x as u16, y as u16)
                }
            };
            zones
                .get_zone_id_native_in_query(
                    terrain,
                    coord,
                    args.movement_zone,
                    args.is_bridge,
                    map.native_cells,
                )
                .unwrap_or(u32::MAX)
        }
        (Some(_), _, _) => u32::MAX,
    };
    let canonical = match cell {
        CellRef::Real(cell) => Some((cell.rx, cell.ry)),
        CellRef::Dummy { .. } => None,
    };
    let (ground_occupation_bits, deck_occupation_bits) = match map.raw_occupation {
        Some(raw) => {
            let key = canonical.map_or(crate::sim::occupancy::RawCellKey::Dummy, |(x, y)| {
                crate::sim::occupancy::RawCellKey::Real(x, y)
            });
            (
                raw.bits_at(key, MovementLayer::Ground),
                raw.bits_at(key, MovementLayer::Bridge),
            )
        }
        None => {
            let listed = |layer| {
                u8::from(canonical.is_some_and(|(x, y)| {
                    map.listed_occupancy
                        .is_some_and(|grid| grid.count_on_layer(x, y, layer) > 0)
                })) * 0x40
            };
            (listed(MovementLayer::Ground), listed(MovementLayer::Bridge))
        }
    };
    let base_level = i16::from(cell.signed_level());
    let has_bridge =
        cell.bridge_flags_0x1180() & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0;
    let requested_level = args.level.filter(|&level| level != -1);
    let fixed_deck_level = if has_bridge && requested_level.is_some() {
        canonical.and_then(|coord| map.terrain?.corrected_high_bridge_deck_level(coord))
    } else {
        None
    };
    evaluate_is_clear_to_move(IsClearToMoveRequest {
        speed_type: args.speed_type,
        movement_zone: args.movement_zone,
        requested_zone,
        actual_zone,
        base_level,
        has_bridge,
        fixed_deck_level,
        requested_level,
        is_bridge: args.is_bridge,
        ground_occupation_bits,
        deck_occupation_bits,
        ignore_infantry: args.ignore_infantry,
        ignore_vehicles: args.ignore_vehicles,
        land: map
            .terrain
            .map(|terrain| CellLand::read(cell, terrain, map.overlays)),
    })
}

/// What the land half of `0x004834A0` reads from its CellClass
/// (`0x0048357D..0x004835DE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CellLand {
    /// The row of table `0x0089EA40` the cell's Land (`+0xEC`) selects. A
    /// real cell keeps its resolved row; the shared Dummy keeps only its
    /// Land and indexes the grid's projection of the same rules.
    row: SpeedCostProfile,
    /// The Clear row, which a wall the mover passes switches to
    /// (`0x004835D3`).
    clear_row: SpeedCostProfile,
    /// `Wall=`/`Crushable=` of the type at `+0x44`: the OverlayGrid holds a
    /// real cell's identity, the Dummy its own.
    overlay: Option<OverlayPassability>,
}

impl CellLand {
    fn read(
        cell: &CellRef<'_>,
        terrain: &ResolvedTerrainGrid,
        overlays: Option<&OverlayGrid>,
    ) -> Self {
        let (row, overlay) = match cell {
            CellRef::Real(cell) => (
                cell.speed_costs,
                overlays
                    .and_then(|grid| grid.cell(cell.rx, cell.ry).overlay_id)
                    .map_or(-1, i32::from),
            ),
            CellRef::Dummy { cell } => (
                terrain.land_speed_costs(cell.land_type()),
                cell.overlay_identity_state().0,
            ),
        };
        Self {
            row,
            clear_row: terrain.land_speed_costs(i32::from(LandType::Clear.as_index())),
            overlay: terrain.overlay_passability(overlay),
        }
    }
}

/// The values `0x004834A0` decides on, once read from its CellClass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IsClearToMoveRequest {
    speed_type: SpeedType,
    movement_zone: MovementZone,
    /// `None` corresponds to native zone `-1` (no zone comparison).
    requested_zone: Option<u32>,
    actual_zone: u32,
    /// Native signed `CellClass+0x11B` base level.
    base_level: i16,
    /// Native `CellClass::Flags & 0x100` bridge gate.
    has_bridge: bool,
    /// A live authored deck, if this cell belongs to one.
    fixed_deck_level: Option<i16>,
    /// `None` corresponds to native level `-1` (select bridge occupation on a bridge cell).
    requested_level: Option<i16>,
    is_bridge: bool,
    /// Native normal `OccupationFlags+0x124` low byte.
    ground_occupation_bits: u8,
    /// Native alternate `AltOccupationFlags+0x128` low byte.
    deck_occupation_bits: u8,
    ignore_infantry: bool,
    ignore_vehicles: bool,
    /// `None` without a CellClass array (pre-Fill): VERA admits. Native's
    /// constructor-default cells read the Clear row, which refuses Float and
    /// FloatBeach; the one such caller, the pre-Fill start search, passes
    /// Track, which that row admits.
    land: Option<CellLand>,
}

fn evaluate_is_clear_to_move(input: IsClearToMoveRequest) -> IsClearToMoveResult {
    if input.speed_type == SpeedType::Winged {
        return IsClearToMoveResult::ClearWinged;
    }

    if input
        .requested_zone
        .is_some_and(|requested| requested != input.actual_zone)
    {
        return IsClearToMoveResult::ZoneMismatch;
    }

    let deck_level = input.fixed_deck_level.unwrap_or_else(|| {
        input
            .base_level
            .saturating_add(BRIDGE_DECK_HEIGHT_LEVELS as i16)
    });
    let selected_layer = match input.requested_level {
        // Native 4834A0 tests the ground first. A fixed deck can coincide
        // with the ground; a request for that deck must still see its list.
        Some(level) if input.has_bridge && input.fixed_deck_level == Some(level) => {
            MovementLayer::Bridge
        }
        Some(level) if level == input.base_level => {
            if input.has_bridge && !input.is_bridge {
                return IsClearToMoveResult::LevelMismatch;
            }
            MovementLayer::Ground
        }
        Some(level) if input.has_bridge && level == deck_level => MovementLayer::Bridge,
        Some(_) => return IsClearToMoveResult::LevelMismatch,
        None if input.has_bridge => MovementLayer::Bridge,
        None => MovementLayer::Ground,
    };

    let mut remaining_bits = match selected_layer {
        MovementLayer::Bridge => input.deck_occupation_bits,
        _ => input.ground_occupation_bits,
    };
    if input.ignore_infantry {
        remaining_bits &= 0xE0;
    }
    if input.ignore_vehicles {
        remaining_bits &= 0x5F;
    }
    if remaining_bits != 0 {
        return IsClearToMoveResult::Occupied { remaining_bits };
    }

    let Some(land) = input.land else {
        return IsClearToMoveResult::Clear { selected_layer };
    };
    // A Wall= type admits Destroyer, AmphibiousDestroyer, InfantryDestroyer
    // (`0x004835A2..0x004835AC`) and CrusherAll (`0x004835C5`); Crusher and
    // AmphibiousCrusher only when it is Crushable= (`0x004835B1..0x004835C3`).
    // The test precedes the deck bypass, so a wall refuses on a deck too.
    let row = match land.overlay {
        Some(overlay) if overlay.wall => {
            let passes = matches!(
                input.movement_zone,
                MovementZone::Destroyer
                    | MovementZone::AmphibiousDestroyer
                    | MovementZone::InfantryDestroyer
                    | MovementZone::CrusherAll
            ) || (overlay.crushable
                && matches!(
                    input.movement_zone,
                    MovementZone::Crusher | MovementZone::AmphibiousCrusher
                ));
            if !passes {
                return IsClearToMoveResult::WallBlocked;
            }
            land.clear_row
        }
        _ => land.row,
    };
    // `0x004835DE..0x004835F4`: a cost equal to 0.0 refuses unless the deck
    // was selected. A row the scenario rules lack reads as 0.0.
    if selected_layer != MovementLayer::Bridge
        && row
            .cost_for_speed_type(input.speed_type)
            .is_none_or(|cost| cost.is_zero())
    {
        return IsClearToMoveResult::LandBlocked;
    }
    IsClearToMoveResult::Clear { selected_layer }
}

impl CellRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn single(rx: u16, ry: u16) -> Self {
        Self::new(rx as i32, ry as i32, 1, 1)
    }
}

/// Native CellRect scan: x outer, y inner, wrapping endpoints and signed
/// comparisons. Returning false from `visit` stops at the first failed cell.
pub fn scan_cell_rect(rect: CellRect, mut visit: impl FnMut(i32, i32) -> bool) -> bool {
    let end_x = rect.x.wrapping_add(rect.width);
    let end_y = rect.y.wrapping_add(rect.height);
    let mut x = rect.x;
    while x < end_x {
        let mut y = rect.y;
        while y < end_y {
            if !visit(x, y) {
                return false;
            }
            y = y.wrapping_add(1);
        }
        x = x.wrapping_add(1);
    }
    true
}

/// Sparse authority for CellClass `+0xDC`. A fixed-stride coordinate selects a
/// real entry only when the active terrain has an allocated CellClass pointer;
/// every invalid or valid-but-unallocated lookup shares `dummy_mask`.
///
/// One bit per House id. Native allocates a 32-bit word per cell, and the
/// retail game never holds more than thirty-two Houses; VERA's offline
/// Skirmish seats up to one hundred twenty players beside Neutral and Special, so the
/// word widens to 128 bits ([`crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CellReservationGrid {
    #[serde(with = "saved_reservations")]
    masks: ReservationMasks,
    /// Native save iterates allocated CellClass pointers only. The process-global
    /// fallback CellClass is reconstructed cleared during load/Resize.
    #[serde(skip)]
    dummy_mask: u128,
}

#[derive(Debug,Clone)]
enum ReservationMasks {
    Dense(BTreeMap<(u16,u16),u128>),
    Regional(crate::sim::cell_map::CellMap<u128>),
}
impl Default for ReservationMasks {
    fn default()->Self {Self::Dense(BTreeMap::new())}
}
impl ReservationMasks {
    fn iter(&self)->impl ExactSizeIterator<Item=((u16,u16),u128)>+'_ {
        let (dense,items)=match self {
            Self::Dense(d)=>(Some(d),Vec::new()),
            Self::Regional(r)=>(None,r.iter().map(|(k,&v)|(k,v)).collect()),
        };
        let remaining=dense.map_or(items.len(),|d|d.len());
        ReservationIter{remaining,iter:dense.into_iter().flat_map(|d|d.iter().map(|(&k,&v)|(k,v))).chain(items)}
    }
    fn get(&self,key:&(u16,u16))->Option<&u128> {
        match self {Self::Dense(d)=>d.get(key),Self::Regional(r)=>r.get(key)}
    }
    fn get_mut(&mut self,key:&(u16,u16))->Option<&mut u128> {
        match self {Self::Dense(d)=>d.get_mut(key),Self::Regional(r)=>r.get_mut(key)}
    }
    fn or_mask(&mut self,key:(u16,u16),mask:u128) {
        match self {
            Self::Dense(d)=>*d.entry(key).or_default()|=mask,
            Self::Regional(r)=>*r.get_or_insert_with(key,||0)|=mask,
        }
    }
    fn remove(&mut self,key:&(u16,u16)) {
        match self {Self::Dense(d)=>{d.remove(key);},Self::Regional(r)=>{r.remove(key);}}
    }
    fn enable(&mut self,tile:u16)->bool {
        if let Self::Regional(r)=self {return r.enable_regional_storage(tile);}
        let Self::Dense(old)=std::mem::take(self) else {unreachable!()};
        let mut cells=crate::sim::cell_map::CellMap::new();
        cells.enable_regional_storage(tile);
        for (k,v) in old {cells.insert(k,v);}
        *self=Self::Regional(cells);
        true
    }
}
impl PartialEq for ReservationMasks {
    fn eq(&self,other:&Self)->bool {self.iter().eq(other.iter())}
}
impl Eq for ReservationMasks {}
struct ReservationIter<I>{remaining:usize,iter:I}
impl<I:Iterator> Iterator for ReservationIter<I>{
    type Item=I::Item;
    fn next(&mut self)->Option<Self::Item>{
        let item=self.iter.next();
        if item.is_some(){self.remaining-=1;}
        item
    }
    fn size_hint(&self)->(usize,Option<usize>){(self.remaining,Some(self.remaining))}
}
impl<I:Iterator> ExactSizeIterator for ReservationIter<I>{}

// Saves have always held a map from (u16, u16) to a 32-bit reservation word.
// A real cell uses at most ten coordinate bits. The top two bits of the saved
// x select the group of 32 houses; group zero keeps the original key and word.
// This changes neither the save layout nor the bytes for an ordinary game.
mod saved_reservations {
    use super::ReservationMasks;
    use std::collections::BTreeMap;
    use serde::{Deserialize, Deserializer, Serializer, ser::SerializeMap};

    const GROUP_SHIFT: u32 = u16::BITS - 2;
    const _: () = assert!(crate::map::cell_index::MAX_CELL_SIDE <= 1 << GROUP_SHIFT);

    fn words(cells: &ReservationMasks) -> impl Iterator<Item = ((u16, u16), u32)> + '_ {
        cells.iter().flat_map(|((x, y), mask)| {
            let mut remaining = mask;
            std::iter::from_fn(move || {
                if remaining == 0 {
                    return None;
                }
                let group = remaining.trailing_zeros() / u32::BITS;
                let shift = group * u32::BITS;
                let word = (remaining >> shift) as u32;
                remaining &= !(u128::from(u32::MAX) << shift);
                Some(((x | ((group as u16) << GROUP_SHIFT), y), word))
            })
        })
    }

    pub(super) fn serialize<S: Serializer>(
        cells: &ReservationMasks,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(words(cells).count()))?;
        for (key, word) in words(cells) {
            map.serialize_entry(&key, &word)?;
        }
        map.end()
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<ReservationMasks, D::Error> {
        let mut cells = BTreeMap::new();
        for ((saved_x, y), word) in BTreeMap::<(u16, u16), u32>::deserialize(deserializer)? {
            let x = saved_x & (u16::MAX >> 2);
            let group = u32::from(saved_x >> GROUP_SHIFT);
            if x >= crate::map::cell_index::MAX_CELL_SIDE
                || y >= crate::map::cell_index::MAX_CELL_SIDE
            {
                return Err(serde::de::Error::custom("invalid reservation cell"));
            }
            if word != 0 {
                *cells.entry((x, y)).or_default() |= u128::from(word) << (group * u32::BITS);
            }
        }
        Ok(ReservationMasks::Dense(cells))
    }
}

#[derive(Debug, Clone)]
enum ReservationCellSelection {
    Real(u16, u16),
    SharedDummy(SharedCellDummy),
    /// Unit-level/detached callers have no persistent shared dummy coordinate,
    /// but retain the existing real fixed-stride versus fallback mask split.
    DetachedDummy {
        requested: (i32, i32),
    },
}

impl ReservationCellSelection {
    fn live_coord(&self) -> (i32, i32) {
        match self {
            Self::Real(rx, ry) => (i32::from(*rx), i32::from(*ry)),
            Self::SharedDummy(cell) => cell.snapshot().coord,
            Self::DetachedDummy { requested } => *requested,
        }
    }
}

fn resolve_reservation_cell(
    terrain: Option<&ResolvedTerrainGrid>,
    x: i32,
    y: i32,
) -> ReservationCellSelection {
    let Some(terrain) = terrain else {
        return canonical_cell_coord(x, y).map_or_else(
            || ReservationCellSelection::DetachedDummy {
                requested: packed_cell_coord(x, y),
            },
            |(rx, ry)| ReservationCellSelection::Real(rx, ry),
        );
    };
    match get_cellclass_fallback(Some(terrain), x, y) {
        CellRef::Real(cell) => ReservationCellSelection::Real(cell.rx, cell.ry),
        CellRef::Dummy { cell } => ReservationCellSelection::SharedDummy(cell),
    }
}

pub fn resolve_reservation_real_cell(
    terrain: Option<&ResolvedTerrainGrid>,
    x: i32,
    y: i32,
) -> Option<(u16, u16)> {
    match resolve_reservation_cell(terrain, x, y) {
        ReservationCellSelection::Real(rx, ry) => Some((rx, ry)),
        ReservationCellSelection::SharedDummy(_)
        | ReservationCellSelection::DetachedDummy { .. } => None,
    }
}

impl CellReservationGrid {
    pub fn enable_regional_storage(&mut self,tile:u16)->bool {self.masks.enable(tile)}
    pub fn regional_summary(&self)->Option<(usize,usize)> {
        match &self.masks {
            ReservationMasks::Dense(_)=>None,
            ReservationMasks::Regional(r)=>r.regional_summary(),
        }
    }
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reserve(
        &mut self,
        terrain: Option<&ResolvedTerrainGrid>,
        x: i32,
        y: i32,
        reservation_arg: i32,
    ) {
        let mask = reservation_mask(reservation_arg);
        if mask == 0 {
            return;
        }
        match resolve_reservation_cell(terrain, x, y) {
            ReservationCellSelection::Real(rx, ry) => {
                self.masks.or_mask((rx,ry),mask);
            }
            ReservationCellSelection::SharedDummy(_)
            | ReservationCellSelection::DetachedDummy { .. } => self.dummy_mask |= mask,
        }
    }

    pub fn clear(
        &mut self,
        terrain: Option<&ResolvedTerrainGrid>,
        x: i32,
        y: i32,
        reservation_arg: i32,
    ) {
        let mask = reservation_mask(reservation_arg);
        if mask == 0 {
            return;
        }
        match resolve_reservation_cell(terrain, x, y) {
            ReservationCellSelection::Real(rx, ry) => {
                let cell = (rx, ry);
                if let Some(bits) = self.masks.get_mut(&cell) {
                    *bits &= !mask;
                    if *bits == 0 {
                        self.masks.remove(&cell);
                    }
                }
            }
            ReservationCellSelection::SharedDummy(_)
            | ReservationCellSelection::DetachedDummy { .. } => self.dummy_mask &= !mask,
        }
    }

    pub fn raw_mask(&self, terrain: Option<&ResolvedTerrainGrid>, x: i32, y: i32) -> u128 {
        self.raw_mask_for_selection(&resolve_reservation_cell(terrain, x, y))
    }

    fn raw_mask_for_selection(&self, cell: &ReservationCellSelection) -> u128 {
        match cell {
            ReservationCellSelection::Real(rx, ry) => {
                self.masks.get(&(*rx, *ry)).copied().unwrap_or(0)
            }
            ReservationCellSelection::SharedDummy(_)
            | ReservationCellSelection::DetachedDummy { .. } => self.dummy_mask,
        }
    }

    pub(crate) fn raw_mask_for_cell_ref(&self, cell: &CellRef<'_>) -> u128 {
        match cell {
            CellRef::Real(cell) => self.masks.get(&(cell.rx, cell.ry)).copied().unwrap_or(0),
            CellRef::Dummy { .. } => self.dummy_mask,
        }
    }

    pub fn has_reservation(
        &self,
        terrain: Option<&ResolvedTerrainGrid>,
        x: i32,
        y: i32,
        reservation_arg: i32,
    ) -> bool {
        let mask = reservation_mask(reservation_arg);
        mask != 0 && self.raw_mask(terrain, x, y) & mask != 0
    }

    pub fn reserve_rect(
        &mut self,
        terrain: Option<&ResolvedTerrainGrid>,
        rect: CellRect,
        reservation_arg: i32,
    ) {
        scan_cell_rect(rect, |x, y| {
            self.reserve(terrain, x, y, reservation_arg);
            true
        });
    }

    pub fn clear_rect(
        &mut self,
        terrain: Option<&ResolvedTerrainGrid>,
        rect: CellRect,
        reservation_arg: i32,
    ) {
        scan_cell_rect(rect, |x, y| {
            self.clear(terrain, x, y, reservation_arg);
            true
        });
    }

    /// Same-house reservation connectivity around a center cell. Bits are
    /// N, NE, E, SE, S, SW, W, NW. A center without the requested house bit
    /// returns the native `-1` sentinel as `u32::MAX`.
    pub fn house_reservation_neighbor_mask(
        &self,
        terrain: Option<&ResolvedTerrainGrid>,
        x: i32,
        y: i32,
        reservation_arg: i32,
    ) -> u32 {
        let mask = reservation_mask(reservation_arg);
        if mask == 0 {
            return u32::MAX;
        }
        let center = resolve_reservation_cell(terrain, x, y);
        if self.raw_mask_for_selection(&center) & mask == 0 {
            return u32::MAX;
        }
        let mut result = 0u32;
        for (index, (dx, dy)) in DIRECTION_DELTAS.into_iter().enumerate() {
            let (origin_x, origin_y) = center.live_coord();
            let neighbor = resolve_reservation_cell(
                terrain,
                origin_x.wrapping_add(dx),
                origin_y.wrapping_add(dy),
            );
            if self.raw_mask_for_selection(&neighbor) & mask != 0 {
                result |= 1u32 << index;
            }
        }
        result
    }

    pub fn entries(&self) -> impl ExactSizeIterator<Item = (u16, u16, u128)> + '_ {
        self.masks.iter().map(|((rx, ry), mask)| (rx, ry, mask))
    }

    pub fn dummy_mask(&self) -> u128 {
        self.dummy_mask
    }

    pub fn restore_saved_dummy_mask(&mut self, mask: u128) {
        self.dummy_mask = mask;
    }

    /// Reconstruct only the split `+0xDC` state of the fixed fallback
    /// CellClass; real-cell reservation authority is deliberately untouched.
    ///
    /// `MapClass::Resize @ 0x00565C10` reconstructs the fixed dummy through
    /// `CellClass::Constructor @ 0x0047BBF0`, whose write at `0x0047BC76`
    /// clears `CellClass+0xDC`.
    pub fn reconstruct_dummy_for_map_resize(&mut self) {
        self.dummy_mask = 0;
    }
}

pub struct CellRectPassabilityContext<'a> {
    /// Optional input-owned fallback identity for this whole nested query.
    pub native_cells: Option<&'a crate::map::resolved_terrain::NativeCellQuery<'a>>,
    pub rect: CellRect,
    pub speed_type: SpeedType,
    pub required_zone_id: Option<u32>,
    pub movement_zone: MovementZone,
    pub required_height_or_level: Option<i16>,
    pub bridge_aware_zone: bool,
    pub reject_any_overlay: bool,
    pub resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub overlay_grid: Option<&'a OverlayGrid>,
    pub occupancy: Option<&'a OccupancyGrid>,
    pub zone_grid: Option<&'a ZoneGrid>,
}

pub struct CellRectOccupancyContext<'a> {
    /// Optional input-owned fallback identity for this whole nested query.
    pub native_cells: Option<&'a crate::map::resolved_terrain::NativeCellQuery<'a>>,
    pub rect: CellRect,
    pub reservation_arg: i32,
    pub reservations: Option<&'a CellReservationGrid>,
    pub occupancy: Option<&'a OccupancyGrid>,
    /// Derived index of live TerrainClass objects in the active ground list.
    pub terrain_object_cells: Option<&'a BTreeMap<(u16, u16), u64>>,
    pub resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub overlay_grid: Option<&'a OverlayGrid>,
    /// The configured map's final normalized isometric-diamond fields. Absence
    /// rejects the query: active MapClass has no rectangular/unbounded substitute
    /// for `IsRectInPlayfield @ 0x00578390`.
    pub playfield_bounds: Option<PlayfieldBounds>,
}

#[cfg(any(test, feature = "test-support"))]
pub fn check_passability_rect(ctx: CellRectPassabilityContext<'_>) -> bool {
    check_passability_rect_with_raw_occupation(ctx, None)
}

/// Native rectangle query with the caller's live +124/+128 planes. Legacy
/// callers without this authority retain their declared list projection.
pub fn check_passability_rect_with_raw_occupation(
    ctx: CellRectPassabilityContext<'_>,
    raw: Option<&RawCellOccupationGrid>,
) -> bool {
    scan_cell_rect(ctx.rect, |x, y| {
        check_rect_cell_passability(&ctx, raw, x, y)
    })
}

pub fn check_occupancy_rect(ctx: CellRectOccupancyContext<'_>) -> bool {
    let mask = reservation_mask(ctx.reservation_arg);

    if !scan_cell_rect(ctx.rect, |x, y| {
        occupancy_blocker_at(&ctx, x, y, mask).is_none()
    }) {
        return false;
    }

    rect_playfield_corners(ctx.rect.x, ctx.rect.y, ctx.rect.width, ctx.rect.height)
        .into_iter()
        .all(|cell| {
            cell_is_in_playfield_height_aware_in_query(
                cell,
                ctx.playfield_bounds,
                ctx.resolved_terrain,
                ctx.native_cells,
            )
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OccupancyBlocker {
    TerrainObject,
    Reservation,
    Overlay,
    ZoneType,
    Slope,
    Building,
}

fn occupancy_blocker_at(
    ctx: &CellRectOccupancyContext<'_>,
    x: i32,
    y: i32,
    reservation_mask: u128,
) -> Option<OccupancyBlocker> {
    // Native `CellRect::CheckOccupancy @ 0x00586780` resolves the never-null
    // CellClass first. All following columns therefore observe the lookup's
    // shared-dummy coordinate write before their own first-blocker return.
    let cell = get_cellclass_in_query(ctx.resolved_terrain, x, y, ctx.native_cells);
    let canonical = match &cell {
        CellRef::Real(cell) => Some((cell.rx, cell.ry)),
        CellRef::Dummy { .. } => None,
    };

    if canonical.is_some_and(|cell| {
        ctx.terrain_object_cells
            .is_some_and(|terrain| terrain.contains_key(&cell))
    }) {
        return Some(OccupancyBlocker::TerrainObject);
    }
    let reserved = reservation_mask != 0
        && ctx.reservations.is_some_and(|reservations| {
            let raw_mask = match &cell {
                CellRef::Real(_) => reservations.raw_mask_for_cell_ref(&cell),
                CellRef::Dummy { .. } if ctx.resolved_terrain.is_some() => {
                    reservations.raw_mask_for_cell_ref(&cell)
                }
                // Detached tests have no shared CellClass identity to stamp.
                // Preserve CellReservationGrid's established canonical
                // real-versus-fallback split without inventing dummy state.
                CellRef::Dummy { .. } => reservations.raw_mask(None, x, y),
            };
            raw_mask & reservation_mask != 0
        });
    if reserved {
        return Some(OccupancyBlocker::Reservation);
    }
    if canonical.is_some_and(|(rx, ry)| overlay_present(ctx.overlay_grid, rx, ry)) {
        return Some(OccupancyBlocker::Overlay);
    }

    if matches!(&cell, CellRef::Real(cell) if cell.zone_type != zone_class::GROUND) {
        return Some(OccupancyBlocker::ZoneType);
    }
    if match &cell {
        CellRef::Real(cell) => cell.slope_type != 0,
        CellRef::Dummy { cell } => cell.snapshot().slope_type != 0,
    } {
        return Some(OccupancyBlocker::Slope);
    }
    // Original 586846 asks47C520 after every preceding blocker gate.
    if canonical.is_some_and(|(rx, ry)| {
        ctx.occupancy.is_some_and(|occupancy| {
            occupancy
                .first_building_on_layer(rx, ry, MovementLayer::Ground)
                .is_some()
        })
    }) {
        return Some(OccupancyBlocker::Building);
    }
    None
}

/// One cell of `CellRect::CheckPassability @ 0x0056E7C0`: the packed
/// `MapClass::GetCellClass @ 0x005657A0` lookup (`0x0056E7E8..0x0056E832`),
/// which Winged performs too, then the optional any-overlay refusal
/// (`0x0056E832..0x0056E83E`), then [`check_cell_passability`] with both
/// ignore arguments 0 (`0x0056E840..0x0056E859`). Fixed-stride aliases use
/// the real backing CellClass.
pub(crate) fn check_rect_cell_passability(
    ctx: &CellRectPassabilityContext<'_>,
    raw: Option<&RawCellOccupationGrid>,
    x: i32,
    y: i32,
) -> bool {
    let cell = get_cellclass_in_query(ctx.resolved_terrain, x, y, ctx.native_cells);
    if ctx.reject_any_overlay
        && matches!(&cell, CellRef::Real(cell) if overlay_present(ctx.overlay_grid, cell.rx, cell.ry))
    {
        return false;
    }
    check_cell_passability(
        &cell,
        CellPassabilityArgs {
            speed_type: ctx.speed_type,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: ctx.required_zone_id,
            movement_zone: ctx.movement_zone,
            level: ctx.required_height_or_level,
            is_bridge: ctx.bridge_aware_zone,
        },
        &CellPassabilityMap {
            terrain: ctx.resolved_terrain,
            overlays: ctx.overlay_grid,
            zones: ctx.zone_grid,
            native_cells: ctx.native_cells,
            raw_occupation: raw,
            listed_occupancy: ctx.occupancy,
        },
    )
    .admits()
}

fn overlay_present(overlay_grid: Option<&OverlayGrid>, rx: u16, ry: u16) -> bool {
    overlay_grid
        .map(|grid| grid.cell(rx, ry).overlay_id.is_some())
        .unwrap_or(false)
}

/// Height-aware `MapClass::IsRectInPlayfield @ 0x00578390`: test NW, NE,
/// SW, then SE with native wrapping/truncation and short-circuit order.
/// Missing configured bounds reject instead of substituting a rectangular or
/// unbounded approximation that active MapClass does not have.
#[cfg(any(test, feature = "test-support"))]
fn rect_is_in_playfield_height_aware(
    rect: CellRect,
    bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let Some(bounds) = bounds else {
        return false;
    };
    rect_playfield_corners(rect.x, rect.y, rect.width, rect.height)
        .into_iter()
        .all(|cell| cell_is_in_playfield_height_aware(cell, Some(bounds), terrain))
}



/// The native ground lists while GameActive(A8E9A0) is set. An absent
/// projection means the caller is in the inactive loading/teardown phase;
/// ScenarioSession.started is a different native byte.
#[derive(Clone, Copy)]
pub struct BurrowingContents<'a> {
    pub occupancy: &'a OccupancyGrid,
    pub terrain_objects: &'a BTreeMap<(u16, u16), u64>,
}

/// CellClass::PassesTileAndOccupancyChecks486FF0. The incoming Cell pointer
/// survives nested queries: this leaf never resolves its coordinate again.
/// Outside the playfield succeeds immediately; invalid signed tile indices
/// skip only the tile permission, not slope, bridge or active ground lists.
pub fn cell_allows_burrowing(
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    cell: crate::map::cell_index::NativeCellIdentity,
    bounds: Option<PlayfieldBounds>,
    contents: Option<BurrowingContents<'_>>,
) -> bool {
    if !retained_cell_is_in_playfield(cell, bounds, cells) {
        return true;
    }
    let terrain = cells.terrain();
    if !terrain.tile_allows_burrowing(terrain.native_cell_tile_index(cell))
        || cells.ground_fields(cell).1 != 0
        || cells.flags(cell) & 0x500 != 0
    {
        return false;
    }
    if let Some(contents) = contents {
        let coord = cells.coord(cell);
        let coord = (coord.0 as u16, coord.1 as u16);
        if contents
            .occupancy
            .first_building_on_layer(coord.0, coord.1, MovementLayer::Ground)
            .is_some()
            || contents.terrain_objects.contains_key(&coord)
        {
            return false;
        }
    }
    true
}



/// One bit per House id, the low seven bits of a non-negative argument, where
/// native takes the low five of its 32-bit word. `-1` reserves nothing; the
/// other negative arguments are native's own sentinels and keep the native
/// five-bit alias (`-2` is bit 30), so they never reach a widened bit.
fn reservation_mask(reservation_arg: i32) -> u128 {
    // Players + Neutral/Special + reserved slots fill the 128-bit word.
    const _: () = assert!(crate::skirmish_launch::SKIRMISH_HOUSE_SLOT_COUNT <= u128::BITS as usize);
    match reservation_arg {
        -1 => 0,
        arg if arg < 0 => 1u128 << ((arg as u32) & 0x1F),
        arg => 1u128 << (arg as u32 & 0x7F),
    }
}

#[cfg(all(test, tests_sim_world))]
#[path = "cell_rect_clamp_tests.rs"]
mod clamp_tests;

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::map::resolved_terrain::test_retail_clear_speed_costs;
    use crate::rules::terrain_rules::SpeedCostProfile;
    use crate::sim::occupancy::CellListInsertion;

    include!("cell_rect_native_tests.rs");

    #[test]
    fn spatial_scope_native_base_reservations_preserve_words_and_dummy() {
        let mut dense=CellReservationGrid::new();
        for (x,y,house) in [(7,7,0),(8,7,31),(8,7,65),(7,8,119),(8,8,95)] {
            dense.reserve(None,x,y,house);
        }
        dense.restore_saved_dummy_mask(1u128<<100);
        let mut regional=dense.clone();
        assert!(regional.enable_regional_storage(8));
        assert_eq!(regional.regional_summary(),Some((4,4)));
        let bytes=crate::util::save_codec::serialize(&dense).unwrap();
        assert_eq!(crate::util::save_codec::serialize(&regional).unwrap(),bytes);
        for grid in [&mut dense,&mut regional] {
            grid.clear(None,8,7,31);
            grid.reserve(None,8,7,33);
            grid.clear(None,7,8,119);
            grid.reserve(None,9,8,127);
            assert_eq!(grid.raw_mask(None,8,7),(1u128<<33)|(1u128<<65));
        }
        assert_eq!(dense,regional);
        assert_eq!(regional.dummy_mask(),1u128<<100);
        let bytes=crate::util::save_codec::serialize(&regional).unwrap();
        assert_eq!(bytes,crate::util::save_codec::serialize(&dense).unwrap());
        let restored:CellReservationGrid=crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(restored.regional_summary().is_none());
        assert_eq!(restored.entries().collect::<Vec<_>>(),regional.entries().collect::<Vec<_>>());
        assert_eq!(restored.dummy_mask(),0);
        eprintln!("spatial_scope_native_reservations actual_rows=true 128bit_words=true native_dummy=true canonical_bytes=true");
    }


    fn clear_land() -> CellLand {
        CellLand {
            row: test_retail_clear_speed_costs(),
            clear_row: test_retail_clear_speed_costs(),
            overlay: None,
        }
    }

    fn clear_to_move_request() -> IsClearToMoveRequest {
        IsClearToMoveRequest {
            speed_type: SpeedType::Track,
            movement_zone: MovementZone::Normal,
            requested_zone: None,
            actual_zone: 7,
            base_level: 2,
            has_bridge: false,
            fixed_deck_level: None,
            requested_level: Some(2),
            is_bridge: false,
            ground_occupation_bits: 0,
            deck_occupation_bits: 0,
            ignore_infantry: false,
            ignore_vehicles: false,
            land: Some(clear_land()),
        }
    }

    /// The land half of a request whose cell row refuses every SpeedType.
    fn zero_row_land(overlay: Option<OverlayPassability>) -> Option<CellLand> {
        Some(CellLand {
            row: SpeedCostProfile {
                foot: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
                track: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
                wheel: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
                float: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
                amphibious: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
                float_beach: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
                hover: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
                winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            },
            overlay,
            ..clear_land()
        })
    }

    const WALL: OverlayPassability = OverlayPassability {
        wall: true,
        crushable: false,
    };

    #[test]
    fn is_clear_to_move_keeps_winged_and_raw_ignore_masks_separate() {
        let winged = IsClearToMoveRequest {
            speed_type: SpeedType::Winged,
            requested_zone: Some(99),
            ground_occupation_bits: 0xFF,
            deck_occupation_bits: 0xFF,
            land: zero_row_land(Some(WALL)),
            ..clear_to_move_request()
        };
        assert_eq!(
            evaluate_is_clear_to_move(winged),
            IsClearToMoveResult::ClearWinged
        );

        let infantry_ignored = IsClearToMoveRequest {
            ground_occupation_bits: 0x01,
            ignore_infantry: true,
            ..clear_to_move_request()
        };
        assert!(matches!(
            evaluate_is_clear_to_move(infantry_ignored),
            IsClearToMoveResult::Clear { .. }
        ));

        let vehicle_ignored = IsClearToMoveRequest {
            ground_occupation_bits: 0x20,
            ignore_vehicles: true,
            ..clear_to_move_request()
        };
        assert!(matches!(
            evaluate_is_clear_to_move(vehicle_ignored),
            IsClearToMoveResult::Clear { .. }
        ));

        let generic_remains = IsClearToMoveRequest {
            ground_occupation_bits: 0x61,
            ignore_infantry: true,
            ignore_vehicles: true,
            ..clear_to_move_request()
        };
        assert_eq!(
            evaluate_is_clear_to_move(generic_remains),
            IsClearToMoveResult::Occupied {
                remaining_bits: 0x40
            }
        );
    }

    #[test]
    fn explicit_fixed_deck_level_selects_deck_occupation() {
        use crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;

        let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(8);
        let cell = terrain.native_cell_identity((3, 3));
        terrain.write_native_cell_flags(cell, BRIDGE_FLAG_ANCHOR_SELF | BRIDGE_FLAG_STRUCTURAL);
        terrain.write_native_cell_level(cell, 8);
        terrain.set_authored_high_bridge_deck(cell, 10);
        let mut listed = OccupancyGrid::new();
        listed.add(
            3,
            3,
            1,
            MovementLayer::Bridge,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        let map = CellPassabilityMap {
            terrain: Some(&terrain),
            overlays: None,
            zones: None,
            native_cells: None,
            raw_occupation: None,
            listed_occupancy: Some(&listed),
        };
        let mut args = mover(SpeedType::Track, MovementZone::Normal);
        let cell = canonical_cell_ref(&terrain, cell);
        args.level = Some(10);
        assert_eq!(
            check_cell_passability(&cell, args, &map),
            IsClearToMoveResult::Occupied {
                remaining_bits: 0x40
            }
        );
        args.level = Some(8);
        assert_eq!(
            check_cell_passability(&cell, args, &map),
            IsClearToMoveResult::Clear {
                selected_layer: MovementLayer::Ground
            }
        );
        args.level = Some(12);
        assert_eq!(
            check_cell_passability(&cell, args, &map),
            IsClearToMoveResult::LevelMismatch
        );
    }

    #[test]
    fn is_clear_to_move_preserves_bridge_and_wall_admission_order() {
        let bridge_unspecified = IsClearToMoveRequest {
            has_bridge: true,
            requested_level: None,
            deck_occupation_bits: 0,
            land: zero_row_land(None),
            ..clear_to_move_request()
        };
        assert_eq!(
            evaluate_is_clear_to_move(bridge_unspecified),
            IsClearToMoveResult::Clear {
                selected_layer: MovementLayer::Bridge
            }
        );

        let bridge_uses_deck_occupation = IsClearToMoveRequest {
            has_bridge: true,
            requested_level: None,
            ground_occupation_bits: 0x40,
            deck_occupation_bits: 0x20,
            ..clear_to_move_request()
        };
        assert_eq!(
            evaluate_is_clear_to_move(bridge_uses_deck_occupation),
            IsClearToMoveResult::Occupied {
                remaining_bits: 0x20
            }
        );

        let base_without_bridge_flag = IsClearToMoveRequest {
            has_bridge: true,
            requested_level: Some(2),
            is_bridge: false,
            ..clear_to_move_request()
        };
        assert_eq!(
            evaluate_is_clear_to_move(base_without_bridge_flag),
            IsClearToMoveResult::LevelMismatch
        );

        let crusher_wall = IsClearToMoveRequest {
            movement_zone: MovementZone::Crusher,
            land: zero_row_land(Some(OverlayPassability {
                wall: true,
                crushable: true,
            })),
            ..clear_to_move_request()
        };
        assert!(matches!(
            evaluate_is_clear_to_move(crusher_wall),
            IsClearToMoveResult::Clear {
                selected_layer: MovementLayer::Ground
            }
        ));

        let normal_wall = IsClearToMoveRequest {
            land: zero_row_land(Some(WALL)),
            ..clear_to_move_request()
        };
        assert_eq!(
            evaluate_is_clear_to_move(normal_wall),
            IsClearToMoveResult::WallBlocked
        );

        // `0x00483598` precedes the `0x004835F2` deck bypass.
        let wall_on_deck = IsClearToMoveRequest {
            has_bridge: true,
            requested_level: None,
            land: zero_row_land(Some(WALL)),
            ..clear_to_move_request()
        };
        assert_eq!(
            evaluate_is_clear_to_move(wall_on_deck),
            IsClearToMoveResult::WallBlocked
        );
    }

    fn mover(speed_type: SpeedType, movement_zone: MovementZone) -> CellPassabilityArgs {
        CellPassabilityArgs {
            speed_type,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: None,
            movement_zone,
            level: None,
            is_bridge: true,
        }
    }

    /// Clear cells carrying the retail Clear row, with the grid's rule rows
    /// bound as a loaded scenario binds them.
    fn flat_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_retail_clear_grid(width, height)
    }

    fn clear_passability_context<'a>(
        rect: CellRect,
        terrain: Option<&'a ResolvedTerrainGrid>,
    ) -> CellRectPassabilityContext<'a> {
        CellRectPassabilityContext {
            native_cells: None,
            rect,
            speed_type: SpeedType::Track,
            required_zone_id: None,
            movement_zone: MovementZone::Normal,
            required_height_or_level: None,
            bridge_aware_zone: false,
            reject_any_overlay: false,
            resolved_terrain: terrain,
            overlay_grid: None,
            occupancy: None,
            zone_grid: None,
        }
    }

    #[test]
    fn cellrect_dummy_land_speed_matches_original_4834a0() {
        use crate::map::resolved_terrain::NativeCellQuery;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::terrain_rules::TerrainRules;
        use crate::sim::occupancy::RawCellKey;

        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/procedural_drawing_oracle/rally_input.json",
        ))
        .unwrap();
        let rows = native["passability_cases"].as_array().unwrap();
        assert_eq!(rows.len(), 28);
        for row in rows {
            let input = &row["input"];
            let clear = input["table_clear_factor"].as_f64().unwrap();
            let water = input["table_water_factor"].as_f64().unwrap();
            let rules = TerrainRules::from_ini(&IniFile::from_str(&format!(
                "[Clear]\nFoot={clear}\nAmphibious={clear}\n\
                 [Water]\nFoot={water}\nAmphibious={water}\n"
            )));
            let mut terrain = flat_terrain(1, 1);
            terrain.set_land_speed_rules_for_test(&rules);
            let land = input["land_type"].as_i64().unwrap() as i32;
            let flags = input["flags"].as_u64().unwrap() as u32;
            let level = input["level"].as_i64().unwrap() as i8;
            let dummy = input["identity"] == "dummy";
            let coord = if dummy { (1, 0) } else { (0, 0) };
            if dummy {
                let cell = terrain.shared_cell_dummy();
                cell.test_set_land_type(land);
                cell.write_raw_flags(flags);
                terrain.test_set_dummy_cell_level_slope(level, 0);
            } else {
                let costs = terrain.land_speed_costs(land);
                let cell = &mut terrain.cells_mut_for_test()[0];
                cell.land_type = land as u8;
                cell.speed_costs = costs;
                cell.zone_type = zone_class::GROUND;
                cell.level = level as u8;
                cell.bridge_facts.raw_flags = flags;
            }
            let key = if dummy {
                RawCellKey::Dummy
            } else {
                RawCellKey::Real(0, 0)
            };
            let mut raw = RawCellOccupationGrid::default();
            for (layer, field) in [
                (MovementLayer::Ground, "ground_raw"),
                (MovementLayer::Bridge, "deck_raw"),
            ] {
                raw.write_occupant(key, layer, input[field].as_u64().unwrap() as u8, None, true);
            }
            assert_eq!(input["ignore_infantry"], false);
            assert_eq!(input["ignore_vehicles"], false);
            for isolated in [false, true] {
                terrain.stamp_dummy_cell_requested_coord(99, 98);
                let query = if isolated {
                    NativeCellQuery::isolated(&terrain)
                } else {
                    NativeCellQuery::canonical(&terrain)
                };
                let mut ctx =
                    clear_passability_context(CellRect::single(coord.0, coord.1), Some(&terrain));
                ctx.native_cells = Some(&query);
                ctx.speed_type = match input["speed_type"].as_u64().unwrap() {
                    0 => SpeedType::Foot,
                    4 => SpeedType::Winged,
                    6 => SpeedType::Amphibious,
                    value => panic!("uncovered native speed {value}"),
                };
                ctx.movement_zone = match input["movement_zone"].as_u64().unwrap() {
                    0 => MovementZone::Normal,
                    4 => MovementZone::AmphibiousCrusher,
                    9 => MovementZone::Fly,
                    value => panic!("uncovered native movement zone {value}"),
                };
                let zone = input["required_zone"].as_i64().unwrap();
                ctx.required_zone_id = (zone != -1).then_some(zone as u32);
                let height = input["required_level"].as_i64().unwrap();
                ctx.required_height_or_level = (height != -1).then_some(height as i16);
                ctx.bridge_aware_zone = input["bridge_aware"].as_bool().unwrap();
                assert_eq!(
                    check_rect_cell_passability(
                        &ctx,
                        Some(&raw),
                        i32::from(coord.0),
                        i32::from(coord.1)
                    ),
                    row["accepted"].as_bool().unwrap(),
                    "{input}; isolated={isolated}"
                );
                if isolated {
                    assert_eq!(terrain.dummy_cell_requested_coord(), (99, 98));
                }
            }
        }
    }

    #[test]
    fn gsi_04_01_lookup_allocation_probe_has_no_dummy_side_effect() {
        let mut terrain = flat_terrain(512, 2);
        terrain.test_set_native_allocated_cells(&[(0, 0), (511, 0)]);
        terrain.test_set_dummy_cell_level_slope(-4, 9);
        let _ = get_cellclass_fallback(Some(&terrain), -3, 0);
        assert_eq!(terrain.dummy_cell_requested_coord(), (-3, 0));

        assert!(terrain.cellclass_allocation_probe(0, 0));
        assert!(terrain.cellclass_allocation_probe(-1, 1));
        assert!(!terrain.cellclass_allocation_probe(1, 0));
        assert!(!terrain.cellclass_allocation_probe(512, 0));
        assert!(!terrain.cellclass_allocation_probe(-1, 0));
        assert_eq!(terrain.dummy_cell_requested_coord(), (-3, 0));
        assert_eq!(terrain.dummy_cell_level_slope(), (-4, 9));
    }

    #[test]
    fn playfield_absence_does_not_use_rectangular_or_unbounded_fallback() {
        assert!(!cell_is_in_playfield_height_aware((1, 1), None, None));
        assert!(!rect_is_in_playfield_height_aware(
            CellRect::single(1, 1),
            None,
            None,
        ));
    }

    /// A diamond bounds fixture chosen so the playable region is a clean interior:
    /// pass iff `12 < sx+sy <= 26` AND `sx-sy < 14` AND `sy-sx < 6` (flat terrain,
    /// so the height extension `h = 0`). Derived from the resolved formula in
    /// the canonical MapClass playfield predicate with these five values:
    ///   base=10, off_fc=2, off_100=1, off_104=10, off_108=6
    ///   LOW=off_100*2 = 2; HIGH=2+(off_108+off_100)*2 = 16;
    ///   RIGHT=(off_104+off_fc)*2-base = 14; LEFT=base-off_fc*2 = 6;
    /// so base+LOW=12 (strict low), base+HIGH=26 (inclusive high).
    fn diamond_bounds() -> PlayfieldBounds {
        PlayfieldBounds {
            base: 10,
            off_fc: 2,
            off_100: 1,
            off_104: 10,
            off_108: 6,
        }
    }

    fn occupancy_with_bounds(rect: CellRect) -> CellRectOccupancyContext<'static> {
        CellRectOccupancyContext {
            native_cells: None,
            rect,
            reservation_arg: -1,
            reservations: None,
            occupancy: None,
            terrain_object_cells: None,
            resolved_terrain: None,
            overlay_grid: None,
            playfield_bounds: Some(diamond_bounds()),
        }
    }

    #[test]
    fn gsi_04_05_reservation_rect_scan_wraps_and_empty_rects_still_test_corners() {
        let mut visited = Vec::new();
        assert!(scan_cell_rect(CellRect::new(i32::MAX, 0, 2, 1), |x, y| {
            visited.push((x, y));
            true
        }));
        assert!(
            visited.is_empty(),
            "wrapped endpoint is below the signed start, so native scan skips"
        );
        assert!(check_occupancy_rect(occupancy_with_bounds(CellRect::new(
            13, 13, 0, 0
        ))));
        assert!(!check_occupancy_rect(occupancy_with_bounds(CellRect::new(
            7, 6, 0, 0
        ))));
        assert!(!check_occupancy_rect(occupancy_with_bounds(CellRect::new(
            7, 6, -1, -1
        ))));
    }
}
