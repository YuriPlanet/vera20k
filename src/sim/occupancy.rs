//! Persistent per-cell occupancy grid — tracks which entities occupy each map cell.
//!
//! Replaces the ephemeral `build_occupancy_maps()` approach with an incrementally
//! maintained grid. Entities are added on spawn/move-in, removed on death/move-out.
//! Structures occupy all their foundation cells.
//!
//! Unified single grid with layer-tagged occupants (no separate ground/bridge maps).
//! Equivalent to the original engine's CellClass::FirstObject/AltObject linked lists.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/movement/locomotor (MovementLayer).
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

#[path = "occupancy_scan.rs"]
mod scan;

use std::collections::BTreeSet;

use crate::map::entities::EntityCategory;
use crate::sim::cell_map::CellMap;
use crate::sim::entity_store::EntitySlot;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::util::fixed_math::SimFixed;

/// UnitClass vehicle-occupation bit in both CellClass occupation planes.
pub(crate) const VEHICLE_OCCUPATION_BIT: u8 = 0x20;
/// Generic ObjectClass occupation bit used by landed AircraftClass objects.
pub const OBJECT_OCCUPATION_BIT: u8 = 0x40;
pub(crate) const BUILDING_OCCUPATION_BIT: u8 = 0x80;

/// Object identities on a CellClass ground/deck list. Terrain remains owned
/// by ProductionState; this view inserts its member between mobile objects
/// and the building tail, as the native AddContent registration paths do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellObjectMember {
    Entity(u64),
    Terrain(u64),
}

/// Like [`CellObjectMember`], carrying each entity occupant's optional cached
/// generational [`EntitySlot`] so hot grid walks skip id-index hashing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellObjectMemberSlot {
    Entity { id: u64, slot: Option<EntitySlot> },
    Terrain(u64),
}

/// Side length of gamemd's global airborne-object spatial bucket grid.
/// `FUN_00412870` constructs exactly 400 vectors as a 20 x 20 grid.
pub(crate) const AIR_SPATIAL_BUCKET_SIDE: u16 = 20;

/// Map a cell coordinate into gamemd's clamped 20 x 20 airborne spatial grid.
///
/// The native helpers divide each non-negative cell component by the matching
/// map span divided by 20, then clamp the bucket component to 19. Retail maps
/// are wider than 20 cells; the `max(1)` only keeps small focused fixtures from
/// dividing by zero while preserving the same partition for production maps.
pub(crate) fn air_spatial_bucket_index(rx: u16, ry: u16, map_width: u16, map_height: u16) -> u16 {
    let bucket_width = (map_width / AIR_SPATIAL_BUCKET_SIDE).max(1);
    let bucket_height = (map_height / AIR_SPATIAL_BUCKET_SIDE).max(1);
    let bx = (rx / bucket_width).min(AIR_SPATIAL_BUCKET_SIDE - 1);
    let by = (ry / bucket_height).min(AIR_SPATIAL_BUCKET_SIDE - 1);
    bx + by * AIR_SPATIAL_BUCKET_SIDE
}

/// Exact bucket-copy order used by `FUN_00412B40` for the airborne phase of
/// `Apply_area_damage`.
///
/// Bucket vectors themselves retain insertion order. This helper returns only
/// the vector order: center, east/north/south/west cardinal runs, then the
/// northwest/southwest/northeast/southeast corner runs. The native radius is
/// already ftol-truncated by the caller and values below two become one.
pub(crate) fn air_spatial_query_bucket_order(
    center_rx: u16,
    center_ry: u16,
    radius_cells: i32,
    map_width: u16,
    map_height: u16,
) -> impl Iterator<Item = u16> {
    /// The query's buckets, held inline: an AA scan or an airborne AoE asks
    /// for them each time it runs. Each cardinal run steps from a bucket on
    /// the center's row or column to the center, at most `SIDE - 1` steps,
    /// and each corner run takes at most the shorter of its two cardinal
    /// runs plus two, so the center and eight runs hold at most `1 + 8 *
    /// SIDE` buckets.
    struct BucketOrder {
        buckets: [u16; 1 + 8 * AIR_SPATIAL_BUCKET_SIDE as usize],
        len: usize,
    }

    impl BucketOrder {
        fn push(&mut self, bucket: u16) {
            self.buckets[self.len] = bucket;
            self.len += 1;
        }
    }

    fn step_bucket(bucket: u16, dx: i16, dy: i16) -> u16 {
        let side = i32::from(AIR_SPATIAL_BUCKET_SIDE);
        let bx = (i32::from(bucket % AIR_SPATIAL_BUCKET_SIDE) + i32::from(dx)).clamp(0, side - 1);
        let by = (i32::from(bucket / AIR_SPATIAL_BUCKET_SIDE) + i32::from(dy)).clamp(0, side - 1);
        (bx + by * side) as u16
    }

    fn push_cardinal(
        order: &mut BucketOrder,
        mut bucket: u16,
        center: u16,
        step_dx: i16,
        step_dy: i16,
    ) -> usize {
        let mut count = 0;
        while bucket != center {
            order.push(bucket);
            count += 1;
            bucket = step_bucket(bucket, step_dx, step_dy);
        }
        count
    }

    fn push_corner(
        order: &mut BucketOrder,
        center: u16,
        x_count: usize,
        y_count: usize,
        dx: i16,
        dy: i16,
    ) {
        if x_count == 0 || y_count == 0 {
            return;
        }
        let mut bucket = center;
        for _ in 0..x_count.min(y_count) {
            bucket = step_bucket(bucket, dx, dy);
            order.push(bucket);
        }
        if x_count > 1 && y_count > 1 {
            order.push(step_bucket(center, dx * 2, dy));
            order.push(step_bucket(center, dx, dy * 2));
        }
    }

    let radius = if radius_cells < 2 { 1 } else { radius_cells };
    let center = air_spatial_bucket_index(center_rx, center_ry, map_width, map_height);
    let mut order = BucketOrder {
        buckets: [0; 1 + 8 * AIR_SPATIAL_BUCKET_SIDE as usize],
        len: 0,
    };
    order.push(center);
    let endpoint = |dx: i32, dy: i32| {
        let rx = (i32::from(center_rx) + dx).clamp(0, i32::from(u16::MAX)) as u16;
        let ry = (i32::from(center_ry) + dy).clamp(0, i32::from(u16::MAX)) as u16;
        air_spatial_bucket_index(rx, ry, map_width, map_height)
    };

    let east = push_cardinal(&mut order, endpoint(radius, 0), center, -1, 0);
    let north = push_cardinal(&mut order, endpoint(0, -radius), center, 0, 1);
    let south = push_cardinal(&mut order, endpoint(0, radius), center, 0, -1);
    let west = push_cardinal(&mut order, endpoint(-radius, 0), center, 1, 0);

    push_corner(&mut order, center, west, north, -1, -1);
    push_corner(&mut order, center, west, south, -1, 1);
    push_corner(&mut order, center, east, north, 1, -1);
    push_corner(&mut order, center, east, south, 1, 1);
    order.buckets.into_iter().take(order.len)
}

/// The cell list Mark addresses for this object now: none unless its layer
/// query (vt+0x78, [`entity_layer`]) answers Ground, then the OnBridge
/// (`+0x8C`) one. `MapClass::Place_Down` (`0x005683C0`) and `Pick_Up`
/// (`0x005687F0`) ask that query for every object (`0x00568405`,
/// `0x00568835`) and touch the cell only on a Ground answer, passing OnBridge
/// to AddContent (`0x005684B1`); a Foot's Mark also asks it first
/// (`0x004D37A6`). A Ground answer does not depend on rules.
///
/// It answers for the object as it stands, marked or not, because Mark(UP)
/// asks after clearing +0x74. Whether the object is listed now also takes
/// `cell_marked`.
///
/// [`entity_layer`]: crate::sim::world::entity_layer
pub(crate) fn cell_list_layer_for_entity(
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<MovementLayer> {
    (crate::sim::world::entity_layer(entity, status, terrain, None)
        == crate::sim::world::display_layers::DisplayLayer::GROUND)
        .then_some(if status.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        })
}

/// Convert a coordinate's exact intra-cell position into the raw Infantry
/// occupation mask. The native selector has no sub-cell-1 result: center and
/// the northwest quadrant both select bit 0, while the other quadrants select
/// bits 2, 3, and 4.
pub(crate) fn infantry_raw_occupation_mask(sub_x: SimFixed, sub_y: SimFixed) -> u8 {
    let sub_cell =
        crate::sim::cell_kernel::infantry_preferred_spot(crate::sim::cell_kernel::CellQueryPoint {
            x: sub_x.to_num::<i32>(),
            y: sub_y.to_num::<i32>(),
        });
    1 << sub_cell
}

/// One cell's two independent raw occupation bytes.
///
/// These bytes and infantry owner identities are authoritative state. Bit
/// producers still use native destructive OR/clear semantics; owner identity is
/// the separate `InfantryOwnerIndex`/`AltInfantryOwnerIndex` projection.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct RawCellOccupation {
    ground: u8,
    deck: u8,
    #[serde(default)]
    ground_infantry_owner: Option<InternedId>,
    #[serde(default)]
    deck_infantry_owner: Option<InternedId>,
    /// VERA (Fix Original Gameplay Bugs, Phobos's `CellExt::InfantryCount`):
    /// the ground plane's infantry Marks less its infantry Clears, which only
    /// a grid that resets on it reads
    /// ([`RawCellOccupationGrid::follow_owner_reset_rule`]). Never saved,
    /// compared, printed or hashed: a load rebuilds it from the infantry
    /// standing on the map ([`RawCellOccupationGrid::rebuild_infantry_counts`]).
    #[serde(skip)]
    ground_infantry_count: i32,
}

/// The saved fields, without the infantry count.
impl std::fmt::Debug for RawCellOccupation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawCellOccupation")
            .field("ground", &self.ground)
            .field("deck", &self.deck)
            .field("ground_infantry_owner", &self.ground_infantry_owner)
            .field("deck_infantry_owner", &self.deck_infantry_owner)
            .finish()
    }
}

/// The saved fields, without the infantry count.
impl PartialEq for RawCellOccupation {
    fn eq(&self, other: &Self) -> bool {
        (
            self.ground,
            self.deck,
            self.ground_infantry_owner,
            self.deck_infantry_owner,
        ) == (
            other.ground,
            other.deck,
            other.ground_infantry_owner,
            other.deck_infantry_owner,
        )
    }
}

impl Eq for RawCellOccupation {}

impl RawCellOccupation {
    /// One plane of an object's Mark (`put`) or Clear: Mark ORs `mask` into
    /// the byte and stores the object's owner index beside it; Clear removes
    /// `mask` and resets the owner once functional sub-cells 2..4 (`0x1C`) are
    /// clear. Bits 0/1 do not retain it.
    ///
    /// An infantryman's write (`infantry`) keeps the ground plane's count,
    /// as Phobos's hooks `0x52182A` (Mark) and `0x5218C2` (Clear) do. With
    /// `reset_on_count` a Clear that takes it to 0 resets the owner too: a
    /// tree's bits (`0x04|0x08|0x10`) no longer keep it after the last man
    /// left.
    fn write(
        &mut self,
        layer: MovementLayer,
        mask: u8,
        owner: Option<InternedId>,
        put: bool,
        infantry: bool,
        reset_on_count: bool,
    ) {
        // As in Phobos, only the ground plane counts. A Clear on another
        // plane than its Mark (the deck needs the bridge bit only on Mark)
        // leaves the count one high, at the same hooks as Phobos's.
        let count = infantry && layer == MovementLayer::Ground;
        let (bits, retained_owner) = match layer {
            MovementLayer::Ground => (&mut self.ground, &mut self.ground_infantry_owner),
            MovementLayer::Bridge => (&mut self.deck, &mut self.deck_infantry_owner),
            MovementLayer::Air | MovementLayer::Underground => return,
        };
        if put {
            *bits |= mask;
            *retained_owner = owner;
            if count {
                self.ground_infantry_count = self.ground_infantry_count.wrapping_add(1);
            }
        } else {
            *bits &= !mask;
            let last_man_left = count && {
                self.ground_infantry_count = self.ground_infantry_count.wrapping_sub(1);
                reset_on_count && self.ground_infantry_count == 0
            };
            if *bits & 0x1C == 0 || last_man_left {
                *retained_owner = None;
            }
        }
    }
}

/// Identity of the CellClass holding a raw byte. All missing map slots share
/// one receiver; stamping its coordinate never changes this storage key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawCellKey {
    Real(u16, u16),
    Dummy,
}

impl RawCellKey {
    pub(crate) fn from_native(
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        cell: crate::map::cell_index::NativeCellIdentity,
    ) -> Self {
        match cell {
            crate::map::cell_index::NativeCellIdentity::Real(_) => {
                let (x, y) = terrain.native_cell_coord(cell);
                Self::Real(x as u16, y as u16)
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => Self::Dummy,
        }
    }
}

/// Sparse canonical storage for the raw ground/deck occupation bytes.
///
/// An absent entry is exactly `(ground = 0, deck = 0)`. Zero entries are
/// removed eagerly, so serialization and deterministic hashing have one
/// representation for an unoccupied cell. This state is independent of the
/// CellClass-style object lists.
///
/// Bounded per-cell dirty log for incremental [`crate::sim::world::EntryFacts`]
/// cell invalidation across phases and ticks. Starts as `all = true` on
/// `Default`, `Clone`, and `Deserialize` so fresh/cloned/restored grids force
/// an O(1) generation bump on first sync. Never serialized or hashed.
struct EntryCellTouchLog {
    cells: Vec<(u16, u16)>,
    all: bool,
}

impl Default for EntryCellTouchLog {
    fn default() -> Self {
        Self::everything()
    }
}

impl Clone for EntryCellTouchLog {
    fn clone(&self) -> Self {
        Self::everything()
    }
}

impl EntryCellTouchLog {
    const MAX_LOGGED: usize = 8192;

    const fn everything() -> Self {
        Self {
            cells: Vec::new(),
            all: true,
        }
    }

    #[inline]
    fn note(&mut self, rx: u16, ry: u16) {
        if self.all {
            return;
        }
        let coord = (rx, ry);
        if self.cells.last() == Some(&coord) {
            return;
        }
        if self.cells.len() >= Self::MAX_LOGGED {
            self.mark_all();
            return;
        }
        self.cells.push(coord);
    }

    #[inline]
    fn mark_all(&mut self) {
        self.cells.clear();
        self.all = true;
    }

    /// Drain all dirty coordinates since the last call, returning `true` if
    /// the whole cell cache must be invalidated (`all` was set). Retains
    /// backing `Vec` capacity across calls.
    #[inline]
    fn drain(&mut self, mut visit: impl FnMut((u16, u16))) -> bool {
        if self.all {
            self.all = false;
            self.cells.clear();
            return true;
        }
        for coord in self.cells.drain(..) {
            visit(coord);
        }
        false
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RawCellOccupationGrid {
    cells: CellMap<RawCellOccupation>,
    // The process-global fallback Cell is not Scenario save payload. Map
    // Resize reconstructs it: Cell47BC2D/30 owners=-1,47BD95/9B raw bytes=0.
    #[serde(skip)]
    dummy: RawCellOccupation,
    /// Monotonic counter bumped on raw cell occupation writes so parallel team
    /// prep can invalidate precomputed centers in O(1). Never serialized,
    /// compared, or hashed.
    #[serde(skip)]
    writes: u64,
    #[serde(skip)]
    entry_dirty: EntryCellTouchLog,
    /// VERA: whether an infantryman's Clear resets his cell's owner on its
    /// ground infantry count
    /// ([`crate::rules::ruleset::RuleSet::counts_cell_infantry_for_owner_reset`],
    /// set with the rules by `Simulation::resolve_type_handles`). Never saved,
    /// compared or printed.
    #[serde(skip)]
    counts_infantry: bool,
}

impl std::fmt::Debug for RawCellOccupationGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawCellOccupationGrid")
            .field("cells", &self.cells)
            .field("dummy", &self.dummy)
            .finish()
    }
}

/// Equal cells and fallback cell: what the grid reads.
impl PartialEq for RawCellOccupationGrid {
    fn eq(&self, other: &Self) -> bool {
        self.cells == other.cells && self.dummy == other.dummy
    }
}

impl Eq for RawCellOccupationGrid {}

impl RawCellOccupationGrid {
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_for_test() -> Self {
        Self::new()
    }

    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Monotonic counter bumped on every raw occupation mutation.
    #[inline]
    pub const fn writes(&self) -> u64 {
        self.writes
    }

    /// Drain real cells modified since the last call; returns `true` when the
    /// full table must be invalidated.
    #[inline]
    pub(crate) fn drain_entry_dirty(&mut self, visit: impl FnMut((u16, u16))) -> bool {
        self.entry_dirty.drain(visit)
    }

    fn dummy_mut(&mut self) -> &mut RawCellOccupation {
        self.writes = self.writes.wrapping_add(1);
        &mut self.dummy
    }

    pub fn bits_at(&self, key: RawCellKey, layer: MovementLayer) -> u8 {
        self.occupant_at(key, layer).0
    }

    /// Read both raw ground and bridge-deck occupation bytes + infantry owners
    /// for a real cell `(x, y)` in a single flat `CellMap` lookup.
    #[inline]
    pub(crate) fn occupants_both_at_xy(
        &self,
        x: u16,
        y: u16,
    ) -> ((u8, Option<InternedId>), (u8, Option<InternedId>)) {
        match self.cells.get(&(x, y)) {
            Some(cell) => (
                (cell.ground, cell.ground_infantry_owner),
                (cell.deck, cell.deck_infantry_owner),
            ),
            None => ((0, None), (0, None)),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn occupant_at_for_test(
        &self,
        key: RawCellKey,
        layer: MovementLayer,
    ) -> (u8, Option<InternedId>) {
        self.occupant_at(key, layer)
    }

    /// The receiver's raw byte on `layer` and the infantry owner retained
    /// beside it, from one lookup.
    pub(crate) fn occupant_at(
        &self,
        key: RawCellKey,
        layer: MovementLayer,
    ) -> (u8, Option<InternedId>) {
        let cell = match key {
            RawCellKey::Real(x, y) => self.cells.get(&(x, y)),
            RawCellKey::Dummy => Some(&self.dummy),
        };
        cell.map_or((0, None), |cell| match layer {
            MovementLayer::Ground => (cell.ground, cell.ground_infantry_owner),
            MovementLayer::Bridge => (cell.deck, cell.deck_infantry_owner),
            MovementLayer::Air | MovementLayer::Underground => (0, None),
        })
    }

    /// An object's Mark/Clear on the raw byte and owner index of the receiver
    /// it retained after the ground query: `InfantryClass` (`0x005217C0` /
    /// `0x00521850`) and `AnimClass` (`0x00426270` / `0x00426300`). In
    /// particular, a later missing lookup does not allocate a cell. `owner` is
    /// the object's vtable `+0x38` answer: an infantryman's house, `None` (-1)
    /// for an anim (`0x00410490`).
    pub fn write_occupant(
        &mut self,
        key: RawCellKey,
        layer: MovementLayer,
        mask: u8,
        owner: Option<InternedId>,
        put: bool,
    ) {
        // Only an infantryman's writes name an owner (an anim's are -1).
        let infantry = owner.is_some();
        let reset = self.counts_infantry;
        match key {
            RawCellKey::Real(x, y) if put => {
                if mask != 0 && matches!(layer, MovementLayer::Ground | MovementLayer::Bridge) {
                    self.writes = self.writes.wrapping_add(1);
                    self.entry_dirty.note(x, y);
                    self.cells
                        .get_or_insert_with((x, y), Default::default)
                        .write(layer, mask, owner, true, infantry, reset);
                }
            }
            RawCellKey::Real(x, y) => {
                self.writes = self.writes.wrapping_add(1);
                self.entry_dirty.note(x, y);
                self.update_and_prune(x, y, |cell| {
                    cell.write(layer, mask, None, false, infantry, reset)
                });
            }
            RawCellKey::Dummy => self
                .dummy_mut()
                .write(layer, mask, owner, put, infantry, reset),
        }
    }

    /// Whether an infantryman's Clear that leaves his cell's ground plane
    /// without infantry resets its owner ([`RawCellOccupation`]'s count).
    #[cfg(any(test, feature = "test-support"))]
    pub fn counts_infantry(&self) -> bool {
        self.counts_infantry
    }

    /// Reset (or not) a cell's owner on its count, as the game's rules ask
    /// ([`crate::rules::ruleset::RuleSet::counts_cell_infantry_for_owner_reset`]).
    pub(crate) fn follow_owner_reset_rule(&mut self, rules: &crate::rules::ruleset::RuleSet) {
        self.counts_infantry = rules.counts_cell_infantry_for_owner_reset();
    }

    /// Rebuild every cell's ground infantry count after a load, which does
    /// not save it: one for each ground-plane Mark an infantryman on the map
    /// holds, as `marks` lists them (cells with no entry count none). A cell
    /// a Mark names but the save has no entry for is left out: its Mark
    /// would have kept an entry.
    pub fn rebuild_infantry_counts(&mut self, marks: impl IntoIterator<Item = RawCellKey>) {
        self.cells
            .for_each_value_mut_transient(|cell| cell.ground_infantry_count = 0);
        self.dummy.ground_infantry_count = 0;
        for key in marks {
            let cell = match key {
                RawCellKey::Real(x, y) => self.cells.get_mut(&(x, y)),
                RawCellKey::Dummy => Some(&mut self.dummy),
            };
            if let Some(cell) = cell {
                cell.ground_infantry_count = cell.ground_infantry_count.wrapping_add(1);
            }
        }
    }

    /// Cells whose ground infantry count differs from `marks`, the Marks
    /// [`Self::rebuild_infantry_counts`] would count: `(cell, count, marks)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn infantry_count_mismatches(
        &self,
        marks: impl IntoIterator<Item = RawCellKey>,
    ) -> Vec<((u16, u16), i32, i32)> {
        let mut rebuilt = self.clone();
        rebuilt.rebuild_infantry_counts(marks);
        self.cells
            .iter()
            .filter_map(|((x, y), cell)| {
                let expected = rebuilt.cells.get(&(x, y))?.ground_infantry_count;
                (cell.ground_infantry_count != expected).then_some((
                    (x, y),
                    cell.ground_infantry_count,
                    expected,
                ))
            })
            .collect()
    }

    /// A cell's ground infantry count, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ground_infantry_count(&self, rx: u16, ry: u16) -> Option<i32> {
        self.cells
            .get(&(rx, ry))
            .map(|cell| cell.ground_infantry_count)
    }

    pub(crate) fn retain_process_dummy_from(&mut self, live: &Self) {
        *self.dummy_mut() = live.dummy;
    }

    pub(crate) fn saved_fallback_cell(&self) -> RawCellOccupation {
        self.dummy
    }

    pub(crate) fn restore_saved_fallback_cell(
        &mut self,
        cell: RawCellOccupation,
        houses: &crate::sim::houses::Houses,
    ) -> Result<(), &'static str> {
        if [cell.ground_infantry_owner, cell.deck_infantry_owner]
            .into_iter()
            .flatten()
            .any(|house| !houses.contains_key(&house))
        {
            return Err("fallback occupation names an unknown House");
        }
        *self.dummy_mut() = cell;
        Ok(())
    }

    pub(crate) fn reconstruct_dummy_for_map_resize(&mut self) {
        *self.dummy_mut() = RawCellOccupation::default();
    }

    pub fn dummy_for_hash(
        &self,
    ) -> Option<(u8, u8, Option<InternedId>, Option<InternedId>)> {
        (self.dummy != RawCellOccupation::default()).then_some((
            self.dummy.ground,
            self.dummy.deck,
            self.dummy.ground_infantry_owner,
            self.dummy.deck_infantry_owner,
        ))
    }

    pub fn mark_ground(&mut self, rx: u16, ry: u16, mask: u8) {
        self.mark_ground_at(RawCellKey::Real(rx, ry), mask);
    }

    /// Literal ground OR, preserving the independent Infantry owner. Terrain
    /// MarkOccupation71C110 may select Dummy from retained Object.Location
    /// even when PlaceDown5683C0 admitted a different real footprint cell.
    pub(crate) fn mark_ground_at(&mut self, key: RawCellKey, mask: u8) {
        if mask == 0 {
            return;
        }
        match key {
            RawCellKey::Real(rx, ry) => {
                self.writes = self.writes.wrapping_add(1);
                self.entry_dirty.note(rx, ry);
                self.cells
                    .get_or_insert_with((rx, ry), Default::default)
                    .ground |= mask;
            }
            RawCellKey::Dummy => self.dummy_mut().ground |= mask,
        }
    }

    pub(crate) fn clear_ground(&mut self, rx: u16, ry: u16, mask: u8) {
        self.clear_ground_at(RawCellKey::Real(rx, ry), mask);
    }

    /// Literal ground-bit AND, including TerrainLimbo71C9E7..71C9F6's
    /// retained CellClass receiver. Unlike UnmarkCellOccupancy this leaves
    /// the Infantry owner untouched, even on the shared Dummy.
    pub(crate) fn clear_ground_at(&mut self, key: RawCellKey, mask: u8) {
        match key {
            RawCellKey::Real(rx, ry) => {
                self.writes = self.writes.wrapping_add(1);
                self.entry_dirty.note(rx, ry);
                self.update_and_prune(rx, ry, |cell| cell.ground &= !mask);
            }
            RawCellKey::Dummy => self.dummy_mut().ground &= !mask,
        }
    }

    pub fn ground_bits(&self, rx: u16, ry: u16) -> u8 {
        self.cells.get(&(rx, ry)).map_or(0, |cell| cell.ground)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn ground_infantry_owner(&self, rx: u16, ry: u16) -> Option<InternedId> {
        self.cells
            .get(&(rx, ry))
            .and_then(|cell| cell.ground_infantry_owner)
    }

    /// Native: `InfantryClass::MarkCellOccupancy` @ `0x005217C0` (Infantry
    /// vtable `+0xF0`, `0x007EB148`) writes the owner **house index** — from
    /// vtable `+0x38` — after setting the quadrant bit.
    ///
    /// The interned house identity survives entity retirement and ownership
    /// changes, matching native's retained House index. Repair CanEnter uses
    /// this raw slot even when no infantry object remains in the selected list.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_ground_infantry_for_test(&mut self, rx: u16, ry: u16, mask: u8, owner: InternedId) {
        let key = RawCellKey::Real(rx, ry);
        self.write_occupant(key, MovementLayer::Ground, mask, Some(owner), true);
    }

    /// Native: `InfantryClass::UnmarkCellOccupancy` @ `0x00521850` (vtable
    /// `+0xF4`, `0x007EB14C`) resets the selected owner to `0xFFFFFFFF` only
    /// once `byte & 0x1C == 0`, i.e. after functional sub-cells 2..4 are all
    /// clear. Bits 0/1 do not retain it. Named without an owner, this Clear
    /// leaves the infantry count of Fix Original Gameplay Bugs alone.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn clear_ground_infantry(&mut self, rx: u16, ry: u16, mask: u8) {
        let key = RawCellKey::Real(rx, ry);
        self.write_occupant(key, MovementLayer::Ground, mask, None, false);
    }

    pub fn mark_deck(&mut self, rx: u16, ry: u16, mask: u8) {
        if mask != 0 {
            self.writes = self.writes.wrapping_add(1);
            self.entry_dirty.note(rx, ry);
            self.cells
                .get_or_insert_with((rx, ry), Default::default)
                .deck |= mask;
        }
    }

    pub(crate) fn clear_deck(&mut self, rx: u16, ry: u16, mask: u8) {
        self.writes = self.writes.wrapping_add(1);
        self.entry_dirty.note(rx, ry);
        self.update_and_prune(rx, ry, |cell| cell.deck &= !mask);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn deck_bits(&self, rx: u16, ry: u16) -> u8 {
        self.cells.get(&(rx, ry)).map_or(0, |cell| cell.deck)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn deck_infantry_owner(&self, rx: u16, ry: u16) -> Option<InternedId> {
        self.cells
            .get(&(rx, ry))
            .and_then(|cell| cell.deck_infantry_owner)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_deck_infantry_for_test(&mut self, rx: u16, ry: u16, mask: u8, owner: InternedId) {
        let key = RawCellKey::Real(rx, ry);
        self.write_occupant(key, MovementLayer::Bridge, mask, Some(owner), true);
    }

    fn update_and_prune(&mut self, rx: u16, ry: u16, update: impl FnOnce(&mut RawCellOccupation)) {
        let key = (rx, ry);
        let should_remove = self.cells.get_mut(&key).is_some_and(|cell| {
            update(cell);
            cell.ground == 0
                && cell.deck == 0
                && cell.ground_infantry_owner.is_none()
                && cell.deck_infantry_owner.is_none()
        });
        if should_remove {
            self.cells.remove(&key);
        }
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.cells.len()
    }

    /// Canonical coordinate-key iteration used by the deterministic hash.
    pub(crate) fn entries(
        &self,
    ) -> impl Iterator<Item = (u16, u16, u8, u8, Option<InternedId>, Option<InternedId>)> + '_ {
        self.cells.iter().map(|((rx, ry), cell)| {
            (
                rx,
                ry,
                cell.ground,
                cell.deck,
                cell.ground_infantry_owner,
                cell.deck_infantry_owner,
            )
        })
    }
}

/// Sparse authoritative storage for `CellClass`'s building hidden-object count.
///
/// This counter is independent of object lists and both raw occupation planes.
/// An absent entry is exactly zero; wrapping increments that reach zero and
/// guarded decrements that reach zero remove the sparse entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HiddenOccupationGrid {
    cells: CellMap<u32>,
}

impl HiddenOccupationGrid {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn count(&self, rx: u16, ry: u16) -> u32 {
        self.cells.get(&(rx, ry)).copied().unwrap_or(0)
    }

    /// A positive hidden count hides objects unless a ground building stands
    /// on the cell and accounts for its only contribution. Only a count of
    /// one needs the ground occupancy lookup.
    pub(crate) fn cell_hides_objects(&self, occupancy: &OccupancyGrid, rx: u16, ry: u16) -> bool {
        match self.count(rx, ry) {
            0 => false,
            1 => occupancy
                .first_building_on_layer(rx, ry, MovementLayer::Ground)
                .is_none(),
            _ => true,
        }
    }

    /// Apply the building's contribution. Return every cell we visited,
    /// including any explicit additions or removals, so the caller can
    /// invalidate the sleep decisions that read those cells.
    /// `ares` is the caller's `rules.ares_form()`, for the guarded decrement.
    pub(crate) fn enter_building(
        &mut self,
        origin: (u16, u16),
        foundation: &crate::rules::foundation::Foundation,
        profile: crate::rules::object_type::BuildingHiddenOccupancyProfile,
        map_size: Option<(u16, u16)>,
        ares: bool,
    ) -> Option<BTreeSet<(u16, u16)>> {
        if !profile.can_hide_things {
            return None;
        }

        let mut affected =
            hidden_diagonal_cells(origin, foundation, profile.occupy_height, map_size);
        for &cell in &affected {
            self.increment(cell);
        }
        for slot in 0..crate::rules::object_type::HIDDEN_OCCUPY_SLOT_COUNT {
            if let Some(offset) = profile.add_occupy[slot]
                && let Some(cell) = hidden_offset_cell(origin, offset, map_size)
            {
                affected.insert(cell);
                self.increment(cell);
            }
            if let Some(offset) = profile.remove_occupy[slot]
                && let Some(cell) = hidden_offset_cell(origin, offset, map_size)
            {
                affected.insert(cell);
                self.decrement_guarded(cell, ares);
            }
        }
        Some(affected)
    }

    /// Reverse the post-object-list contribution for one building. RemoveOccupy
    /// slots deliberately have no exit-side inverse. `ares` is the caller's
    /// `rules.ares_form()`, for the guarded decrement.
    pub(crate) fn exit_building(
        &mut self,
        origin: (u16, u16),
        foundation: &crate::rules::foundation::Foundation,
        profile: crate::rules::object_type::BuildingHiddenOccupancyProfile,
        map_size: Option<(u16, u16)>,
        ares: bool,
    ) -> Option<BTreeSet<(u16, u16)>> {
        if !profile.can_hide_things {
            return None;
        }

        let mut affected =
            hidden_diagonal_cells(origin, foundation, profile.occupy_height, map_size);
        for &cell in &affected {
            self.decrement_guarded(cell, ares);
        }
        for offset in profile.add_occupy.into_iter().flatten() {
            if let Some(cell) = hidden_offset_cell(origin, offset, map_size) {
                affected.insert(cell);
                self.decrement_guarded(cell, ares);
            }
        }
        Some(affected)
    }

    fn increment(&mut self, cell: (u16, u16)) {
        let next = self.count(cell.0, cell.1).wrapping_add(1);
        if next == 0 {
            self.cells.remove(&cell);
        } else {
            self.cells.insert(cell, next);
        }
    }

    fn decrement_guarded(&mut self, cell: (u16, u16), ares: bool) {
        let Some(current) = self.cells.get_mut(&cell) else {
            return;
        };
        // Installed Ares10015504 uses signed JLE; the original568A97 only
        // tests zero. Both share this counter owner, not separate grids.
        if ares && (*current as i32) <= 0 {
            return;
        }
        if *current == 1 {
            self.cells.remove(&cell);
        } else {
            *current -= 1;
        }
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.cells.len()
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (u16, u16, u32)> + '_ {
        self.cells.iter().map(|((rx, ry), &count)| (rx, ry, count))
    }
}

/// `CellClass+0xE0`, the single airborne object a cell holds (the AltObject
/// slot).
///
/// Raw storage only. The shared Foot air owner implements Cell487D70's
/// admission and ordered Foot4E00B0 notifications. Tracker membership and the
/// Foot's two cached Cells are independent of this grid.
///
/// Serialized verbatim alongside the raw occupation planes: which owner holds a
/// slot, and when it was released, is not reconstructible from entity positions
/// or locomotor phase.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AirSlotGrid {
    cells: CellMap<u64>,
}

impl AirSlotGrid {
    /// The object holding the cell's slot, if any.
    pub fn holder(&self, rx: u16, ry: u16) -> Option<u64> {
        self.cells.get(&(rx, ry)).copied()
    }

    /// Raw Cell+E0 write, without admission or a Foot notification. Native
    /// Foot4E00B0 also clears a matching old slot directly through this storage.
    pub(crate) fn set_holder(&mut self, cell: (i16, i16), owner: Option<u64>) {
        let cell = (cell.0 as u16, cell.1 as u16);
        if let Some(owner) = owner {
            self.cells.insert(cell, owner);
        } else {
            self.cells.remove(&cell);
        }
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.cells.len()
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (u16, u16, u64)> + '_ {
        self.cells.iter().map(|((rx, ry), &owner)| (rx, ry, owner))
    }
}

/// The OccupyHeight diagonals, exactly deduplicated. Ares 3.0
/// MapClass_AddContentAt_Foundation_OccupyHeight 10015420 (hook
/// `0x00568565`) and _RemoveContentAt_ 100154B0 (hook `0x00568997`) build
/// them with BuildingExt::GetCoveredCells (sort and unique over the whole
/// foundation) where gamemd dedupes through a 16x16 bitmap of foundation
/// offsets, which only a custom foundation of 16 or more cells across could
/// alias; the foundation is the full list (Ares 10015490 / 10015520, hooks
/// `0x00568411` / `0x00568841`, lift Place_Down's and Pick_Up's 32-cell
/// copy), as [`crate::rules::foundation::Foundation::cell_offsets`] is.
fn hidden_diagonal_cells(
    origin: (u16, u16),
    foundation: &crate::rules::foundation::Foundation,
    occupy_height: i32,
    map_size: Option<(u16, u16)>,
) -> BTreeSet<(u16, u16)> {
    let depth = occupy_height.saturating_sub(1).max(1);
    let mut cells = BTreeSet::new();
    for (dx, dy) in foundation.cell_offsets() {
        for k in 0..depth {
            let rx = i32::from(origin.0) + i32::from(dx) - k;
            let ry = i32::from(origin.1) + i32::from(dy) - k;
            if let Some(cell) = hidden_map_cell(rx, ry, map_size) {
                cells.insert(cell);
            }
        }
    }
    cells
}

fn hidden_offset_cell(
    origin: (u16, u16),
    offset: (i16, i16),
    map_size: Option<(u16, u16)>,
) -> Option<(u16, u16)> {
    hidden_map_cell(
        i32::from(origin.0) + i32::from(offset.0),
        i32::from(origin.1) + i32::from(offset.1),
        map_size,
    )
}

fn hidden_map_cell(rx: i32, ry: i32, map_size: Option<(u16, u16)>) -> Option<(u16, u16)> {
    let rx = u16::try_from(rx).ok()?;
    let ry = u16::try_from(ry).ok()?;
    if let Some((width, height)) = map_size.filter(|&(width, height)| width != 0 && height != 0)
        && (rx >= width || ry >= height)
    {
        return None;
    }
    Some((rx, ry))
}

/// Single occupant entry in a cell.
#[derive(Debug, Clone, Copy, Eq, serde::Serialize, serde::Deserialize)]
pub struct CellOccupant {
    pub entity_id: u64,
    pub layer: MovementLayer,
    /// Infantry sub-cell (2, 3, or 4). None for vehicles/structures.
    /// Lookup cache owned by GameEntity::sub_cell; restored after entity fixups.
    #[serde(skip)]
    pub sub_cell: Option<u8>,
    /// Whether this occupant is a structure, carried over from the insertion
    /// category. gamemd's per-cell building lookup walks the object list and
    /// returns only BuildingClass objects, so gates that ask "is there a
    /// building in this cell" must not be satisfied by a tank parked on it.
    /// Insertion order alone cannot answer that — a lone occupant carries no
    /// ordering information — so the category is recorded per occupant.
    #[serde(skip)]
    pub is_building: bool,
    /// Transient generational `EntityStore` slot hint for hot grid scans.
    /// Always validated against `EntityStore` generations; never serialized or
    /// compared as authoritative state.
    #[serde(skip)]
    pub(crate) slot: Option<EntitySlot>,
}

impl PartialEq for CellOccupant {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.entity_id == other.entity_id
            && self.layer == other.layer
            && self.sub_cell == other.sub_cell
            && self.is_building == other.is_building
    }
}

/// Requested insertion order for a cell's selected gamemd object list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellListInsertion {
    PrependNonBuilding,
    AppendBuilding,
}

impl CellListInsertion {
    pub fn from_category(category: EntityCategory) -> Self {
        if category == EntityCategory::Structure {
            Self::AppendBuilding
        } else {
            Self::PrependNonBuilding
        }
    }
}

/// Inline-1 occupant storage for a cell: most occupied cells hold a single
/// vehicle, building, or infantryman, so storing one occupant inline avoids a
/// per-cell heap `Vec` allocation and pointer chase on grid reads.
#[derive(Debug, Clone, Default)]
enum CellOccupantsStorage {
    #[default]
    Empty,
    One(CellOccupant),
    Many(Vec<CellOccupant>),
}

/// All occupants of a single cell.
#[derive(Debug, Clone, Default)]
pub struct CellOccupancy {
    storage: CellOccupantsStorage,
}

impl serde::Serialize for CellOccupancy {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(serde::Serialize)]
        #[serde(rename = "CellOccupancy")]
        struct CellOccupancyWire<'a> {
            occupants: &'a [CellOccupant],
        }
        CellOccupancyWire {
            occupants: self.as_slice(),
        }
        .serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for CellOccupancy {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(rename = "CellOccupancy")]
        struct CellOccupancyWire {
            occupants: Vec<CellOccupant>,
        }
        let wire = CellOccupancyWire::deserialize(deserializer)?;
        Ok(Self::from_vec(wire.occupants))
    }
}

impl crate::sim::cell_map::CellValue for CellOccupancy {
    #[inline]
    fn copy_cell_from(&mut self, source: &Self) {
        match (&mut self.storage, &source.storage) {
            (_, CellOccupantsStorage::Empty) => self.storage = CellOccupantsStorage::Empty,
            (_, CellOccupantsStorage::One(occ)) => self.storage = CellOccupantsStorage::One(*occ),
            (CellOccupantsStorage::Many(dst), CellOccupantsStorage::Many(src)) => {
                // Keep the destination's list allocation when a multi-occupant
                // cell updates during presentation sync.
                dst.clone_from(src);
            }
            (_, CellOccupantsStorage::Many(src)) => {
                self.storage = CellOccupantsStorage::Many(src.clone());
            }
        }
    }
}

impl crate::sim::cell_map::CellValue for RawCellOccupation {
    #[inline]
    fn copy_cell_from(&mut self, source: &Self) {
        *self = *source;
    }
}

impl CellOccupancy {
    fn from_vec(mut occupants: Vec<CellOccupant>) -> Self {
        let storage = match occupants.len() {
            0 => CellOccupantsStorage::Empty,
            1 => CellOccupantsStorage::One(occupants.pop().expect("len == 1")),
            _ => CellOccupantsStorage::Many(occupants),
        };
        Self { storage }
    }

    /// Borrow all occupants in this cell across layers.
    #[inline]
    pub fn as_slice(&self) -> &[CellOccupant] {
        match &self.storage {
            CellOccupantsStorage::Empty => &[],
            CellOccupantsStorage::One(occ) => std::slice::from_ref(occ),
            CellOccupantsStorage::Many(vec) => vec.as_slice(),
        }
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [CellOccupant] {
        match &mut self.storage {
            CellOccupantsStorage::Empty => &mut [],
            CellOccupantsStorage::One(occ) => std::slice::from_mut(occ),
            CellOccupantsStorage::Many(vec) => vec.as_mut_slice(),
        }
    }

    /// Whether this cell holds no occupants on any layer.
    #[inline]
    pub fn is_empty(&self) -> bool {
        matches!(self.storage, CellOccupantsStorage::Empty)
    }

    /// Total number of occupants across all layers.
    #[inline]
    pub fn len(&self) -> usize {
        self.as_slice().len()
    }

    /// Iterate all occupants across layers.
    #[inline]
    pub fn iter(&self) -> std::slice::Iter<'_, CellOccupant> {
        self.as_slice().iter()
    }

    /// First occupant in stored order, if any.
    #[inline]
    pub fn first(&self) -> Option<&CellOccupant> {
        self.as_slice().first()
    }

    fn insert_occupant(
        &mut self,
        new_occupant: CellOccupant,
        insertion: CellListInsertion,
        spare: &mut Vec<CellOccupant>,
    ) {
        match &mut self.storage {
            CellOccupantsStorage::Empty => {
                self.storage = CellOccupantsStorage::One(new_occupant);
            }
            CellOccupantsStorage::One(existing) => {
                let existing = *existing;
                let mut vec = std::mem::take(spare);
                vec.clear();
                vec.reserve(2);
                match insertion {
                    CellListInsertion::PrependNonBuilding => {
                        vec.push(new_occupant);
                        vec.push(existing);
                    }
                    CellListInsertion::AppendBuilding => {
                        vec.push(existing);
                        vec.push(new_occupant);
                    }
                }
                self.storage = CellOccupantsStorage::Many(vec);
            }
            CellOccupantsStorage::Many(vec) => match insertion {
                CellListInsertion::PrependNonBuilding => {
                    let index = vec
                        .iter()
                        .position(|o| o.layer == new_occupant.layer)
                        .unwrap_or(0);
                    vec.insert(index, new_occupant);
                }
                CellListInsertion::AppendBuilding => {
                    let index = vec
                        .iter()
                        .rposition(|o| o.layer == new_occupant.layer)
                        .map_or(vec.len(), |i| i + 1);
                    vec.insert(index, new_occupant);
                }
            },
        }
    }

    fn retain_occupants(
        &mut self,
        mut keep: impl FnMut(&CellOccupant) -> bool,
        spare: &mut Vec<CellOccupant>,
    ) {
        match &mut self.storage {
            CellOccupantsStorage::Empty => {}
            CellOccupantsStorage::One(occ) => {
                if !keep(occ) {
                    self.storage = CellOccupantsStorage::Empty;
                }
            }
            CellOccupantsStorage::Many(vec) => {
                vec.retain(keep);
                if vec.is_empty() {
                    let emptied = std::mem::take(vec);
                    if spare.capacity() == 0 {
                        *spare = emptied;
                    }
                    self.storage = CellOccupantsStorage::Empty;
                } else if vec.len() == 1 {
                    let only = vec.pop().expect("len == 1");
                    let emptied = std::mem::take(vec);
                    if spare.capacity() == 0 {
                        *spare = emptied;
                    }
                    self.storage = CellOccupantsStorage::One(only);
                }
            }
        }
    }

    /// All occupants on a selected movement layer in gamemd list order.
    #[inline]
    pub fn iter_layer(&self, layer: MovementLayer) -> impl Iterator<Item = &CellOccupant> + '_ {
        self.as_slice().iter().filter(move |o| o.layer == layer)
    }

    /// Read the selected CellClass object-list head at the time of the call.
    pub(crate) fn first_on_layer(&self, layer: MovementLayer) -> Option<u64> {
        self.iter_layer(layer).next().map(|object| object.entity_id)
    }

    /// Read the live successor after an object callback. Removal splices the
    /// list and clears the removed object's next pointer (CellClass::RemoveContent
    /// 0x0047EA90, clear at 0x0047EAF0), so an absent current member has no successor.
    /// Callers that require a pre-callback successor must read it before dispatch.
    pub(crate) fn next_on_layer(&self, layer: MovementLayer, current: u64) -> Option<u64> {
        let mut objects = self.iter_layer(layer);
        objects.find(|object| object.entity_id == current)?;
        objects.next().map(|object| object.entity_id)
    }

    /// Infantry occupants on a given layer, preserving layer-list order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn infantry(&self, layer: MovementLayer) -> impl Iterator<Item = (u64, u8)> + '_ {
        self.as_slice()
            .iter()
            .filter(move |o| o.layer == layer && o.sub_cell.is_some())
            .map(|o| (o.entity_id, o.sub_cell.unwrap()))
    }

    /// Whether this cell has any occupants on the given layer.
    #[inline]
    pub fn is_empty_on(&self, layer: MovementLayer) -> bool {
        !self.as_slice().iter().any(|o| o.layer == layer)
    }

    /// Whether this cell holds a structure on the given layer.
    ///
    /// Vehicles do not count: this is the predicate for gamemd's per-cell
    /// building lookup, which returns only BuildingClass objects.
    #[inline]
    pub fn has_building_on(&self, layer: MovementLayer) -> bool {
        self.as_slice()
            .iter()
            .any(|o| o.layer == layer && o.is_building)
    }

    /// Count occupants on a given layer.
    #[inline]
    pub fn count_on(&self, layer: MovementLayer) -> usize {
        self.as_slice().iter().filter(|o| o.layer == layer).count()
    }

    /// Snapshot one selected native Cell object list before callbacks mutate it.
    /// Native: `CellClass::Scatter_Objects` @ `0x00481670` re-reads `+0xE4`/`+0xE8`,
    /// snapshots all objects in an array, then dispatches `+0x174` over that
    /// saved order. Native481727..33 grows capacity by ten via40CE50; the
    /// allocation sets owned+0D at40CED5, permitting subsequent growth.
    /// Ten is not a recipient cap. There is no `CellClass::ScatterContent` in this
    /// program — the name this comment used to carry was invented.
    pub fn snapshot_layer(&self, layer: MovementLayer) -> Vec<u64> {
        self.iter_layer(layer)
            .map(|occupant| occupant.entity_id)
            .collect()
    }
}

/// Persistent per-cell occupancy index, owned by `ObjectSubstrate`.
///
/// These are actual ordered memberships, not a projection of current position or
/// locomotor phase. Cell Save483C10 -> Abstract410320 preserves the native heads;
/// Load4839F0 swizzles +E4/+E8 at483BAB/483BBC without re-running the layer query.
/// A grounded Jumpjet remains on its Cell list after initial Process changes its
/// phase to1. Rebuilding from the flight adapter would silently drop that member.
/// See tools/spatial_oracle/jumpjet_entry_discovery.{py,json,meta.json}.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct OccupancyGrid {
    cells: CellMap<CellOccupancy>,
    #[serde(skip)]
    targets: scan::TargetGrid,
    /// VERA-only: the emptied list of a cell an object last left, kept for
    /// the next vacant cell an object enters, so a cell crossing and a
    /// blocked mover's lift and put-back free and allocate nothing. Always
    /// empty; only its capacity is kept. Never saved, hashed or read.
    #[serde(skip)]
    spare_list: Vec<CellOccupant>,
    /// Monotonic counter bumped whenever a building enters cell occupancy
    /// (`CellListInsertion::AppendBuilding`), allowing Phase 1 parallel sleep
    /// and steady-AI commits to detect newly placed buildings in O(1). Never
    /// serialized or hashed.
    #[serde(skip)]
    building_entries: u64,
    /// Monotonic counter bumped whenever a building enters OR leaves cell
    /// occupancy, allowing line-of-fire / approach caches to detect any
    /// building layout change in O(1). Never serialized or hashed.
    #[serde(skip)]
    building_changes: u64,
    /// Monotonic counter bumped on every cell-membership addition (`add_with_slot`),
    /// allowing Phase 4a bullet commits to detect entity spawns, unlimbos, or moves
    /// separately from deaths/unmarks. Never serialized or hashed.
    #[serde(skip)]
    additions: u64,
    /// Monotonic counter bumped on every cell-membership mutation, so callers
    /// can tell whether membership changed between two points. Never serialized,
    /// never part of the state hash.
    #[serde(skip)]
    generation: u64,
    #[serde(skip)]
    entry_dirty: EntryCellTouchLog,
    /// Last `EntityStore::slot_layout_version` that cached `CellOccupant.slot`
    /// hints were synced to. Never serialized or hashed.
    #[serde(skip)]
    synced_layout: Option<u64>,
    /// True when any `CellOccupant` may have `slot == None`.
    #[serde(skip)]
    has_unresolved_slots: bool,
}

impl std::fmt::Debug for OccupancyGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut grid = f.debug_struct("OccupancyGrid");
        grid.field("cells", &self.cells)
            .field("spare_list", &self.spare_list)
            .field("generation", &self.generation);
        grid.finish()
    }
}

impl Default for OccupancyGrid {
    fn default() -> Self {
        Self::new()
    }
}

impl OccupancyGrid {
    /// Return `(has_ground_entity, has_bridge_entity)` for `(rx, ry)` from one
    /// flat `CellMap` lookup without constructing flattening iterators.
    #[inline]
    pub(crate) fn has_ground_and_deck_objects(&self, rx: u16, ry: u16) -> (bool, bool) {
        let Some(cell) = self.cells.get(&(rx, ry)) else {
            return (false, false);
        };
        let mut ground = false;
        let mut deck = false;
        for occupant in cell.as_slice() {
            match occupant.layer {
                MovementLayer::Ground => ground = true,
                MovementLayer::Bridge => deck = true,
                _ => {}
            }
            if ground && deck {
                break;
            }
        }
        (ground, deck)
    }

    /// Check identity/list invariants without reinterpreting saved membership
    /// through current terrain, alive state, phase, or a new admission query.
    /// Buildings may occur in several cells; neither that nor pending Uninit is
    /// a broken reference. Only the selected list may not repeat a pointer.
    pub(crate) fn validate_memberships(
        &self,
        entities: &crate::sim::entity_store::EntityStore,
    ) -> Result<(), String> {
        for (cell, occupants) in self.cells.iter() {
            let mut seen = BTreeSet::new();
            for occupant in occupants.as_slice() {
                if !matches!(
                    occupant.layer,
                    MovementLayer::Ground | MovementLayer::Bridge
                ) {
                    return Err(format!(
                        "cell {cell:?} has unsupported list {:?}",
                        occupant.layer
                    ));
                }
                if !seen.insert((occupant.layer as u8, occupant.entity_id)) {
                    return Err(format!(
                        "cell {cell:?} repeats object {} on {:?}",
                        occupant.entity_id, occupant.layer
                    ));
                }
                let Some(_entity) = entities.get(occupant.entity_id) else {
                    return Err(format!(
                        "cell {cell:?} references missing object {}",
                        occupant.entity_id
                    ));
                };
            }
        }
        Ok(())
    }

    /// Fix up lookup metadata after validating all saved object references.
    /// This changes neither selected-list membership nor list order. Native
    /// Cell lists store pointers: category and sub-cell information belong to
    /// the pointed-to objects, not to a second serialized Cell record.
    pub(crate) fn restore_memberships(
        &mut self,
        entities: &crate::sim::entity_store::EntityStore,
    ) -> Result<(), String> {
        self.validate_memberships(entities)?;
        for occupants in self.cells.values_mut() {
            for occupant in occupants.as_mut_slice() {
                let (slot, entity) = entities
                    .get_in_hot_slot(occupant.entity_id)
                    .expect("validated reference");
                occupant.slot = Some(slot);
                occupant.is_building = entity.category() == EntityCategory::Structure;
                occupant.sub_cell = if entity.category() == EntityCategory::Infantry {
                    entity.sub_cell()
                } else {
                    None
                };
            }
        }
        self.entry_dirty.mark_all();
        self.targets = scan::TargetGrid::default();
        self.synced_layout = Some(entities.slot_layout_version());
        self.has_unresolved_slots = false;
        Ok(())
    }

    /// Hash each native ground/deck list independently: the Vec's interleaving
    /// of the two lists is only Rust storage. Empty retained map buckets and the
    /// test-only generation counter do not change membership. This stronger Rust peer
    /// hash is not a claim that native64DAB0 directly folds Cell pointers.
    pub(crate) fn hash_memberships(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        b"cell-membership-v1".hash(hasher);
        let list_count: usize = self
            .cells
            .values()
            .map(|occupants| {
                [MovementLayer::Ground, MovementLayer::Bridge]
                    .into_iter()
                    .filter(|&layer| !occupants.is_empty_on(layer))
                    .count()
            })
            .sum();
        list_count.hash(hasher);
        for (cell, occupants) in self.cells.iter() {
            for layer in [MovementLayer::Ground, MovementLayer::Bridge] {
                let count = occupants.iter_layer(layer).count();
                if count == 0 {
                    continue;
                }
                cell.hash(hasher);
                layer.hash(hasher);
                count.hash(hasher);
                for occupant in occupants.iter_layer(layer) {
                    occupant.entity_id.hash(hasher);
                }
            }
        }
    }

    /// Rebuild occupancy from scratch by scanning all entities.
    /// Legacy construction/fixture adapter only. Snapshot restoration preserves
    /// the serialized lists and never calls this lossy phase-based projection.
    /// VERA-only: projects the CellClass lists from each entity's Mark state
    /// (`lifecycle.cell_marked`) and transport role; live play's lists come from Mark.
    #[cfg(test)]
    pub fn rebuild(entities: &crate::sim::entity_store::EntityStore) -> Self {
        let mut grid = Self::new();
        let mut ordered: Vec<(&GameEntity, crate::sim::entity_store::HotStatus)> =
            entities.values_with_status().collect();
        ordered.sort_by_key(|(entity, _)| entity.stable_id());
        for (entity, status) in ordered {
            // Global storage, native-alive, limbo, and cell-list membership are
            // independent facts. Only an object whose Mark transaction succeeded
            // participates in this rebuilt cache.
            if !status.cell_marked() {
                continue;
            }
            // Entities inside transports don't occupy cells.
            if entity.passenger_role().is_inside_transport() {
                continue;
            }
            let Some(layer) = cell_list_layer_for_entity(entity, status, None) else {
                continue;
            };
            let sid = entity.stable_id();
            let sub = if entity.category() == EntityCategory::Infantry {
                entity.sub_cell()
            } else {
                None
            };
            let insertion = CellListInsertion::from_category(entity.category());
            let slot = entities.slot_of(sid);
            for (rx, ry) in entity_occupancy_cells(entity) {
                grid.add_with_slot(rx, ry, sid, slot, layer, sub, insertion);
            }
        }
        grid
    }
}

impl GameEntity {
    /// Derived membership in this object's retained Mark footprint. Lifecycle
    /// admission and actual per-cell lists remain with their existing owners.
    /// This exposes a read decision across the app/core boundary, not the list.
    pub fn footprint_contains_cell(&self, cell: (u16, u16)) -> bool {
        entity_occupancy_cells(self).contains(&cell)
    }
}

/// The cells an object's Mark lists it in: its own cell, or a building's
/// occupy list (`vt+0x108`, Type `+0xDFC`), which Place_Down's AddContent
/// (`0x0047E8A0`) walks. The lists are row-major rectangles except
/// `3x3Refinery`'s, which omits `(2, 1)`.
pub(crate) fn entity_occupancy_cells(entity: &GameEntity) -> Vec<(u16, u16)> {
    if entity.category() != EntityCategory::Structure {
        return vec![(entity.position.rx(), entity.position.ry())];
    }
    entity
        .seldom
        .type_facts
        .foundation()
        .cell_offsets()
        .into_iter()
        .filter_map(|(dx, dy)| {
            Some((
                entity.position.rx().checked_add_signed(dx)?,
                entity.position.ry().checked_add_signed(dy)?,
            ))
        })
        .collect()
}

impl OccupancyGrid {
    /// Create an empty occupancy grid.
    pub fn new() -> Self {
        Self {
            cells: CellMap::new(),
            targets: scan::TargetGrid::default(),
            spare_list: Vec::new(),
            building_entries: 0,
            building_changes: 0,
            additions: 0,
            generation: 0,
            entry_dirty: EntryCellTouchLog::everything(),
            synced_layout: None,
            has_unresolved_slots: false,
        }
    }

    /// Keep cached `CellOccupant.slot` hints aligned with `entities`'s current
    /// layout version after `EntityStore::compact()`. O(1) no-op on ticks
    /// without compaction or unresolved entries.
    pub(crate) fn sync_entity_slots(&mut self, entities: &crate::sim::entity_store::EntityStore) {
        let version = entities.slot_layout_version();
        if self.synced_layout == Some(version) && !self.has_unresolved_slots {
            return;
        }
        let refresh_all = self.synced_layout != Some(version);
        self.cells.for_each_value_mut_transient(|cell| {
            for occ in cell.as_mut_slice() {
                if !refresh_all && occ.slot.is_some() {
                    continue;
                }
                occ.slot = entities.slot_of(occ.entity_id);
            }
        });
        self.synced_layout = Some(version);
        self.has_unresolved_slots = false;
    }

    /// Expose the underlying dense occupancy bitset `(side, side_shift, filled)`
    /// for bitmask-accelerated ring scans when no out-of-range coordinates exist.
    #[inline]
    pub(crate) fn dense_filled(&self) -> Option<(usize, u8, &[u64])> {
        self.cells.dense_filled()
    }

    /// Direct dense slot read after confirming the slot's bit in `dense_filled()`.
    #[inline]
    pub(crate) fn get_dense_slot(&self, slot: usize) -> Option<&CellOccupancy> {
        self.cells.get_dense_slot(slot)
    }

    /// Drain cells modified since the last call; returns `true` when the full
    /// `EntryFacts` cell table must be invalidated.
    #[inline]
    pub(crate) fn drain_entry_dirty(&mut self, visit: impl FnMut((u16, u16))) -> bool {
        self.entry_dirty.drain(visit)
    }

    /// Monotonic counter bumped whenever a building enters cell occupancy.
    #[inline]
    pub(crate) const fn building_entries(&self) -> u64 {
        self.building_entries
    }

    /// Monotonic counter bumped whenever a building enters or leaves cell occupancy.
    #[inline]
    pub(crate) const fn building_changes(&self) -> u64 {
        self.building_changes
    }

    /// Current mutation generation. Bumped on every `add`/`remove`/`remove_on_layer`
    /// (and thus `move_entity`). Compare across two points to detect whether cell
    /// membership changed in between. Transient — not hashed, resets to 0 on rebuild.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Monotonic counter bumped whenever an entity is added to any cell.
    #[inline]
    pub(crate) const fn additions(&self) -> u64 {
        self.additions
    }

    /// Bump `generation` on cell-membership mutation.
    #[inline]
    fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    /// Add an entity to a cell. For structures, caller must invoke once per
    /// foundation cell.
    pub fn add(
        &mut self,
        rx: u16,
        ry: u16,
        entity_id: u64,
        layer: MovementLayer,
        sub_cell: Option<u8>,
        insertion: CellListInsertion,
    ) {
        self.add_with_slot(rx, ry, entity_id, None, layer, sub_cell, insertion);
    }

    /// Add an entity to a cell together with its generational `EntityStore`
    /// slot hint for hot grid scans.
    #[inline]
    pub(crate) fn add_with_slot(
        &mut self,
        rx: u16,
        ry: u16,
        entity_id: u64,
        slot: Option<EntitySlot>,
        layer: MovementLayer,
        sub_cell: Option<u8>,
        insertion: CellListInsertion,
    ) {
        self.bump_generation();
        self.additions = self.additions.wrapping_add(1);
        self.entry_dirty.note(rx, ry);
        self.targets.note(rx, ry);
        let is_building = insertion == CellListInsertion::AppendBuilding;
        if is_building {
            self.building_entries = self.building_entries.wrapping_add(1);
            self.building_changes = self.building_changes.wrapping_add(1);
        }
        if slot.is_none() {
            self.has_unresolved_slots = true;
        }
        let new_occupant = CellOccupant {
            entity_id,
            layer,
            sub_cell,
            is_building,
            slot,
        };
        let spare = &mut self.spare_list;
        let occ = self
            .cells
            .get_or_insert_with((rx, ry), CellOccupancy::default);
        occ.insert_occupant(new_occupant, insertion, spare);
    }

    /// Remove an entity from a cell, walking ALL layers. No-op if entity not found.
    /// For structures, caller must invoke once per foundation cell.
    #[cfg(any(test, feature = "test-support"))]
    pub fn remove(&mut self, rx: u16, ry: u16, entity_id: u64) {
        self.bump_generation();
        self.additions = self.additions.wrapping_add(1);
        self.entry_dirty.note(rx, ry);
        self.targets.note(rx, ry);
        let spare = &mut self.spare_list;
        let mut removed_building = false;
        if let Some(occ) = self.cells.get_mut(&(rx, ry)) {
            occ.retain_occupants(
                |o| {
                    let keep = o.entity_id != entity_id;
                    if !keep && o.is_building {
                        removed_building = true;
                    }
                    keep
                },
                spare,
            );
            if occ.is_empty() {
                self.cells.remove(&(rx, ry));
            }
        }
        if removed_building {
            self.building_changes = self.building_changes.wrapping_add(1);
        }
    }

    /// Remove an entity from ONLY the given layer's object list in a cell.
    ///
    /// This is the gamemd-native `RemoveContent` behavior: it walks only the
    /// selected per-cell list (ground vs bridge/deck) chosen by the occupant's
    /// `OnBridge` byte at the call site, never the other layer. On a bridge cell
    /// crossing the removal must observe the OLD (pre-transition) layer. No-op
    /// if no matching-layer entry exists.
    ///
    /// For the single-entry-per-cell invariant this grid maintains (each entity is
    /// `add`ed exactly once per cell), the per-layer result equals the layer-agnostic
    /// `remove`; the per-layer form is the authoritative two-layer selector and keeps
    /// the remove/add halves on the verified independent layers.
    pub fn remove_on_layer(&mut self, rx: u16, ry: u16, entity_id: u64, layer: MovementLayer) {
        self.bump_generation();
        self.additions = self.additions.wrapping_add(1);
        self.entry_dirty.note(rx, ry);
        self.targets.note(rx, ry);
        let spare = &mut self.spare_list;
        let mut removed_building = false;
        if let Some(occ) = self.cells.get_mut(&(rx, ry)) {
            occ.retain_occupants(
                |o| {
                    let keep = !(o.entity_id == entity_id && o.layer == layer);
                    if !keep && o.is_building {
                        removed_building = true;
                    }
                    keep
                },
                spare,
            );
            if occ.is_empty() {
                self.cells.remove(&(rx, ry));
            }
        }
        if removed_building {
            self.building_changes = self.building_changes.wrapping_add(1);
        }
    }

    /// Move an entity from one cell to another (layer-agnostic remove + add).
    ///
    /// Convenience for callers that do NOT change the occupant's object-list layer
    /// across the move (teleport, same-layer steps).
    #[cfg(test)]
    pub fn move_entity(
        &mut self,
        old_rx: u16,
        old_ry: u16,
        new_rx: u16,
        new_ry: u16,
        entity_id: u64,
        layer: MovementLayer,
        sub_cell: Option<u8>,
        insertion: CellListInsertion,
    ) {
        self.remove(old_rx, old_ry, entity_id);
        self.add(new_rx, new_ry, entity_id, layer, sub_cell, insertion);
    }

    /// Get occupancy for a cell (all layers).
    pub fn get(&self, rx: u16, ry: u16) -> Option<&CellOccupancy> {
        self.cells.get(&(rx, ry))
    }

    /// Like [`Self::cell_objects`], preserving each entity occupant's optional
    /// generational slot hint.
    pub(crate) fn cell_objects_with_slots<'a, I>(
        &'a self,
        rx: u16,
        ry: u16,
        layer: MovementLayer,
        terrain_ids: I,
    ) -> impl Iterator<Item = CellObjectMemberSlot> + 'a
    where
        I: IntoIterator<Item = u64> + 'a,
        I::IntoIter: 'a,
    {
        let mut terrain = terrain_ids
            .into_iter()
            .filter(move |_| layer == MovementLayer::Ground)
            .peekable();
        let mut entities = self
            .get(rx, ry)
            .into_iter()
            .flat_map(move |cell| cell.iter_layer(layer))
            .peekable();
        std::iter::from_fn(move || {
            if terrain.peek().is_some() && entities.peek().is_none_or(|member| member.is_building) {
                return terrain.next().map(CellObjectMemberSlot::Terrain);
            }
            entities.next().map(|member| CellObjectMemberSlot::Entity {
                id: member.entity_id,
                slot: member.slot,
            })
        })
    }

    /// Borrow the live mixed list without allocating a replacement member
    /// vector. Callers decide whether to capture the next member before or
    /// after a receiver callback; those two native traversals are different.
    /// Terrain precedes buildings and follows mobile objects for the current
    /// terrain-first scenario registration. Generic native AddContent prepends
    /// every nonbuilding; this projection does not model later Terrain insertion.
    pub(crate) fn cell_objects<'a, I>(
        &'a self,
        rx: u16,
        ry: u16,
        layer: MovementLayer,
        terrain_ids: I,
    ) -> impl Iterator<Item = CellObjectMember> + 'a
    where
        I: IntoIterator<Item = u64> + 'a,
        I::IntoIter: 'a,
    {
        self.cell_objects_with_slots(rx, ry, layer, terrain_ids)
            .map(|member| match member {
                CellObjectMemberSlot::Entity { id, .. } => CellObjectMember::Entity(id),
                CellObjectMemberSlot::Terrain(id) => CellObjectMember::Terrain(id),
            })
    }

    /// First BuildingClass identity on a selected native list, preserving
    /// literal list order. Projectile collision supplies `Ground` because
    /// `Look_up_building_in_cell` @ `0x0047C520` walks `+0xE4` only and returns
    /// the first `What_Am_I() == 6`, so it never selects the deck list. (There
    /// is no `CellClass::GetBuilding` in this program.)
    /// Callers own native GameActive (`A8E9A0`) admission; this is the stored
    /// list query for an admitted active context. Health, dying and limbo are
    /// not query predicates: Mark owns list membership and lifetime. Original
    /// 47C520..54E is exercised by the consumed engineer_repair_admission
    /// controls in tools/spatial_oracle; inactive app/teardown lifetime is not
    /// inferred from ScenarioSession.started (a different native byte).
    pub fn first_building_on_layer(&self, rx: u16, ry: u16, layer: MovementLayer) -> Option<u64> {
        self.get(rx, ry)?
            .iter_layer(layer)
            .find(|occupant| occupant.is_building)
            .map(|occupant| occupant.entity_id)
    }

    /// Typed Cell query over a selected native list. Unit `47EBA0` and Infantry
    /// `47EC40` share this traversal; a nonzero native layer argument selects
    /// Bridge, otherwise Ground. Select the first category match before caller
    /// eligibility checks, without health, dying or limbo filters.
    /// Callers own native GameActive (`A8E9A0`) admission. Original Unit query
    /// and caller controls are consumed from `tools/spatial_oracle/cmin_dock`
    /// and `cell_entry_crush_tail`; this method owns stored-list selection only.
    pub fn first_category_on_layer(
        &self,
        rx: u16,
        ry: u16,
        layer: MovementLayer,
        category: EntityCategory,
        entities: &crate::sim::entity_store::EntityStore,
    ) -> Option<u64> {
        self.get(rx, ry)?.iter_layer(layer).find_map(|occupant| {
            entities
                .get(occupant.entity_id)
                .is_some_and(|entity| entity.category() == category)
                .then_some(occupant.entity_id)
        })
    }

    /// Check if a cell has no occupants on a given layer.
    pub fn is_empty_on_layer(&self, rx: u16, ry: u16, layer: MovementLayer) -> bool {
        self.cells
            .get(&(rx, ry))
            .is_none_or(|occ| occ.is_empty_on(layer))
    }

    /// Count total occupants on a layer in a cell.
    pub fn count_on_layer(&self, rx: u16, ry: u16, layer: MovementLayer) -> usize {
        self.cells
            .get(&(rx, ry))
            .map_or(0, |occ| occ.count_on(layer))
    }

    /// Cells whose selected native object list has at least one member.
    ///
    /// This exposes cell identity, not occupant order; callers that need the
    /// literal list must continue through [`Self::get`] and `iter_layer`.
    pub(crate) fn occupied_cells_on_layer(
        &self,
        layer: MovementLayer,
    ) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.cells
            .iter()
            .filter_map(move |(cell, occupants)| (!occupants.is_empty_on(layer)).then_some(cell))
    }

    /// Check if a specific entity is in a specific cell.
    pub fn contains_entity(&self, rx: u16, ry: u16, entity_id: u64) -> bool {
        self.cells
            .get(&(rx, ry))
            .is_some_and(|occ| occ.iter().any(|o| o.entity_id == entity_id))
    }

    /// The list (ground or deck) this cell links the entity in, if any.
    pub(crate) fn listed_layer(&self, rx: u16, ry: u16, entity_id: u64) -> Option<MovementLayer> {
        self.cells
            .get(&(rx, ry))?
            .iter()
            .find(|o| o.entity_id == entity_id)
            .map(|o| o.layer)
    }

    /// Total number of occupied cells (for diagnostics).
    #[cfg(any(test, feature = "test-support"))]
    pub fn occupied_cell_count(&self) -> usize {
        self.cells.len()
    }
}

impl OccupancyGrid {
    /// Bring `mirror`, the presentation copy of the world's grid, up to
    /// this one (docs/en/sim-thread.md).
    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self {
            cells,
            spare_list: _,
            building_entries: _,
            building_changes: _,
            additions: _,
            generation,
            targets: _,
            entry_dirty: _,
            synced_layout: _,
            has_unresolved_slots: _,
        } = self;
        cells.sync_into(&mut mirror.cells);
        mirror.generation = *generation;
        mirror.targets = scan::TargetGrid::default();
        mirror.entry_dirty.mark_all();
        mirror.synced_layout = None;
        mirror.has_unresolved_slots = true;
    }
}

impl RawCellOccupationGrid {
    /// Bring `mirror`, the presentation copy, up to this grid.
    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self {
            cells,
            dummy,
            writes: _,
            entry_dirty: _,
            counts_infantry,
        } = self;
        cells.sync_into(&mut mirror.cells);
        mirror.dummy = dummy.clone();
        mirror.entry_dirty.mark_all();
        mirror.counts_infantry = *counts_infantry;
    }
}

impl HiddenOccupationGrid {
    /// Bring `mirror`, the presentation copy, up to this grid.
    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self { cells } = self;
        cells.sync_into(&mut mirror.cells);
    }
}

impl AirSlotGrid {
    /// Bring `mirror`, the presentation copy, up to this grid.
    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self { cells } = self;
        cells.sync_into(&mut mirror.cells);
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    #[test]
    fn infantry_owner_indices_follow_selected_plane_and_functional_bits() {
        let mut grid = RawCellOccupationGrid::new();
        grid.mark_ground_infantry_for_test(7, 9, 1 << 2, InternedId::from_index(41));
        grid.mark_ground_infantry_for_test(7, 9, 1 << 3, InternedId::from_index(42));
        grid.mark_deck_infantry_for_test(7, 9, 1 << 4, InternedId::from_index(99));

        assert_eq!(grid.ground_bits(7, 9) & 0x1C, 0x0C);
        assert_eq!(
            grid.ground_infantry_owner(7, 9),
            Some(InternedId::from_index(42))
        );
        assert_eq!(
            grid.deck_infantry_owner(7, 9),
            Some(InternedId::from_index(99))
        );

        grid.clear_ground_infantry(7, 9, 1 << 3);
        assert_eq!(
            grid.ground_infantry_owner(7, 9),
            Some(InternedId::from_index(42))
        );
        grid.clear_ground_infantry(7, 9, 1 << 2);
        assert_eq!(grid.ground_infantry_owner(7, 9), None);
        assert_eq!(
            grid.deck_infantry_owner(7, 9),
            Some(InternedId::from_index(99))
        );
    }

    /// Rules with Fix Original Gameplay Bugs on or off.
    fn fix_rules(fix: bool) -> crate::rules::ruleset::RuleSet {
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            if fix {
                "[General]\nFixOriginalBugs=yes\n"
            } else {
                "[General]\nFixOriginalBugs=no\n"
            },
        ))
        .unwrap()
    }

    /// Fix Original Gameplay Bugs: a tree marks some of sub-cells 2..4 (`0x1C`; a retail temperate
    /// tree's `TemperateOccupationBits=4` is sub-cell 4, `0x10`), so natively
    /// an infantryman's Clear (`0x005218C8`) never resets a tree cell's owner
    /// and no other House's infantry may enter it again. Under Fix Original
    /// Gameplay Bugs the cell's infantry count resets it once the last man
    /// left (Phobos's `0x5218C2`); while one is still there, or for an
    /// anim's Clear, it stays. Off, the count is kept but never read.
    #[test]
    fn fix_original_bugs_resets_a_tree_cells_owner_when_its_last_man_leaves() {
        let tree = crate::sim::terrain_object::terrain_raw_occupation_mask(4);
        assert_eq!(tree, 0x10);
        let house = Some(InternedId::from_index(41));
        let key = RawCellKey::Real(5, 6);
        let ground = MovementLayer::Ground;
        for fix in [false, true] {
            let mut grid = RawCellOccupationGrid::new();
            grid.follow_owner_reset_rule(&fix_rules(fix));
            grid.mark_ground(5, 6, tree);
            // Two men, and between them a MakeInfantry anim's Mark and Clear
            // (owner -1), which do not count.
            grid.write_occupant(key, ground, 0x01, house, true);
            grid.write_occupant(key, ground, 0x01, None, true);
            grid.write_occupant(key, ground, 0x01, None, false);
            grid.write_occupant(key, ground, 0x01, house, true);
            assert_eq!(grid.ground_infantry_count(5, 6), Some(2));
            grid.write_occupant(key, ground, 0x01, house, false);
            assert_eq!(
                grid.ground_infantry_owner(5, 6),
                house,
                "fix {fix}: one man left"
            );
            grid.write_occupant(key, ground, 0x01, house, false);
            assert_eq!(grid.ground_bits(5, 6), tree);
            assert_eq!(
                grid.ground_infantry_owner(5, 6),
                if fix { None } else { house },
                "fix {fix}: the last man left"
            );
            // A deck Mark does not count.
            grid.write_occupant(key, MovementLayer::Bridge, 0x04, house, true);
            assert_eq!(grid.ground_infantry_count(5, 6), Some(0));
            // A cell without a tree resets as before either way.
            grid.write_occupant(RawCellKey::Real(9, 9), ground, 0x04, house, true);
            grid.write_occupant(RawCellKey::Real(9, 9), ground, 0x04, house, false);
            assert_eq!(grid.ground_infantry_owner(9, 9), None);
            assert_eq!(grid.entry_count(), 1);
            // The count is neither compared, printed nor saved.
            let mut counted = grid.clone();
            counted.write_occupant(key, ground, 0x01, house, true);
            counted.write_occupant(key, ground, 0x01, house, true);
            let mut fresh = grid.clone();
            fresh.write_occupant(key, ground, 0x01, house, true);
            assert_eq!(counted, fresh);
            assert_eq!(format!("{counted:?}"), format!("{fresh:?}"));
            assert_eq!(
                crate::util::save_codec::serialize(&counted).unwrap(),
                crate::util::save_codec::serialize(&fresh).unwrap()
            );
        }
    }

    /// After a load: the save holds no count and no switch, so a loaded
    /// grid counts none and resets on none until the rules and the infantry
    /// on the map rebuild them. A man still in the tree's cell keeps its
    /// owner; once he leaves, it is free.
    #[test]
    fn a_loaded_grid_rebuilds_its_infantry_counts_from_the_marks_held() {
        let tree = crate::sim::terrain_object::terrain_raw_occupation_mask(4);
        let house = Some(InternedId::from_index(41));
        let key = RawCellKey::Real(5, 6);
        let ground = MovementLayer::Ground;
        let mut live = RawCellOccupationGrid::new();
        live.follow_owner_reset_rule(&fix_rules(true));
        live.mark_ground(5, 6, tree);
        live.write_occupant(key, ground, 0x01, house, true);
        live.write_occupant(key, ground, 0x01, house, true);
        live.write_occupant(RawCellKey::Real(7, 7), ground, 0x08, house, true);
        assert!(
            live.infantry_count_mismatches([key, key, RawCellKey::Real(7, 7)])
                .is_empty()
        );
        assert_eq!(
            live.infantry_count_mismatches([key]),
            [((5, 6), 2, 1), ((7, 7), 1, 0)]
        );
        let saved = crate::util::save_codec::serialize(&live).unwrap();
        let mut loaded: RawCellOccupationGrid =
            crate::util::save_codec::deserialize(&saved).unwrap();
        assert!(!loaded.counts_infantry());
        assert_eq!(loaded.ground_infantry_count(5, 6), Some(0));
        loaded.follow_owner_reset_rule(&fix_rules(true));
        // A Mark the save has no cell for counts nowhere.
        loaded.rebuild_infantry_counts([key, key, RawCellKey::Real(7, 7), RawCellKey::Real(1, 1)]);
        assert_eq!(loaded.entry_count(), 2);
        assert_eq!(loaded.ground_infantry_count(5, 6), Some(2));
        assert_eq!(loaded.ground_infantry_count(7, 7), Some(1));
        loaded.write_occupant(key, ground, 0x01, house, false);
        assert_eq!(
            loaded.ground_infantry_owner(5, 6),
            house,
            "the second man is still there"
        );
        loaded.write_occupant(key, ground, 0x01, house, false);
        assert_eq!(
            loaded.ground_infantry_owner(5, 6),
            None,
            "the last man left"
        );
        // A rebuild starts from zero.
        loaded.rebuild_infantry_counts([]);
        assert_eq!(loaded.ground_infantry_count(7, 7), Some(0));
    }

    #[test]
    fn gsi_04_12_raw_occupation_clear_is_destructive_not_reference_counted() {
        let mut grid = RawCellOccupationGrid::new();
        grid.mark_ground(3, 4, VEHICLE_OCCUPATION_BIT);
        grid.mark_ground(3, 4, VEHICLE_OCCUPATION_BIT);
        assert_eq!(grid.ground_bits(3, 4), VEHICLE_OCCUPATION_BIT);

        grid.clear_ground(3, 4, VEHICLE_OCCUPATION_BIT);

        assert_eq!(grid.ground_bits(3, 4), 0);
        assert_eq!(grid.entry_count(), 0);
    }

    #[test]
    fn gsi_04_12_raw_occupation_ground_and_deck_planes_are_independent() {
        let mut grid = RawCellOccupationGrid::new();
        grid.mark_ground(11, 12, 0x21);
        grid.mark_deck(11, 12, 0xC0);
        assert_eq!(grid.ground_bits(11, 12), 0x21);
        assert_eq!(grid.deck_bits(11, 12), 0xC0);

        grid.clear_ground(11, 12, VEHICLE_OCCUPATION_BIT);
        assert_eq!(grid.ground_bits(11, 12), 0x01);
        assert_eq!(grid.deck_bits(11, 12), 0xC0);

        grid.clear_deck(11, 12, 0x40);
        assert_eq!(grid.ground_bits(11, 12), 0x01);
        assert_eq!(grid.deck_bits(11, 12), 0x80);
    }

    #[test]
    fn inline_occupancy_transitions_order_sync_and_serde_wire_format() {
        let mut grid = OccupancyGrid::new();
        grid.add(
            5,
            6,
            10,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
        assert!(matches!(
            grid.get(5, 6).unwrap().storage,
            CellOccupantsStorage::One(_)
        ));
        grid.add(
            5,
            6,
            20,
            MovementLayer::Ground,
            Some(2),
            CellListInsertion::PrependNonBuilding,
        );
        assert!(matches!(
            grid.get(5, 6).unwrap().storage,
            CellOccupantsStorage::Many(_)
        ));
        let ids: Vec<u64> = grid
            .get(5, 6)
            .unwrap()
            .iter_layer(MovementLayer::Ground)
            .map(|o| o.entity_id)
            .collect();
        assert_eq!(ids, vec![20, 10]);

        // Mirror sync handles Many -> One -> Empty transitions cleanly.
        let mut mirror = OccupancyGrid::new();
        grid.sync_into(&mut mirror);
        assert_eq!(
            mirror
                .get(5, 6)
                .unwrap()
                .iter_layer(MovementLayer::Ground)
                .map(|o| o.entity_id)
                .collect::<Vec<_>>(),
            vec![20, 10]
        );

        // Removing one downgrades Many back to inline One.
        grid.remove_on_layer(5, 6, 20, MovementLayer::Ground);
        assert!(matches!(
            grid.get(5, 6).unwrap().storage,
            CellOccupantsStorage::One(_)
        ));
        grid.sync_into(&mut mirror);
        assert!(matches!(
            mirror.get(5, 6).unwrap().storage,
            CellOccupantsStorage::One(_)
        ));
        assert_eq!(
            mirror
                .get(5, 6)
                .unwrap()
                .iter_layer(MovementLayer::Ground)
                .map(|o| o.entity_id)
                .collect::<Vec<_>>(),
            vec![10]
        );

        // Wire format keeps `{ occupants: Vec<CellOccupant> }` byte-identically.
        #[derive(serde::Serialize)]
        #[serde(rename = "CellOccupancy")]
        struct LegacyCellOccupancy {
            occupants: Vec<CellOccupant>,
        }
        let cell = grid.get(5, 6).unwrap();
        let legacy = LegacyCellOccupancy {
            occupants: cell.as_slice().to_vec(),
        };
        let bytes = crate::util::save_codec::serialize(cell).unwrap();
        assert_eq!(bytes, crate::util::save_codec::serialize(&legacy).unwrap());
        let restored: CellOccupancy = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(matches!(restored.storage, CellOccupantsStorage::One(_)));
        assert_eq!(restored.len(), 1);
        assert_eq!(restored.as_slice()[0].entity_id, 10);
        assert_eq!(restored.as_slice()[0].layer, MovementLayer::Ground);
        assert_eq!(restored.as_slice()[0].sub_cell, None);
        assert!(!restored.as_slice()[0].is_building);

        // Mixed Ground + Bridge ordering, Many -> Many sync, Many -> Empty
        // downgrade, serde for Empty/Many, and restore_memberships slot fill.
        grid.add(
            5,
            6,
            30,
            MovementLayer::Bridge,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        grid.add(
            5,
            6,
            40,
            MovementLayer::Ground,
            Some(3),
            CellListInsertion::PrependNonBuilding,
        );
        assert_eq!(
            grid.get(5, 6)
                .unwrap()
                .iter_layer(MovementLayer::Ground)
                .map(|o| o.entity_id)
                .collect::<Vec<_>>(),
            vec![40, 10]
        );
        assert_eq!(
            grid.get(5, 6)
                .unwrap()
                .iter_layer(MovementLayer::Bridge)
                .map(|o| o.entity_id)
                .collect::<Vec<_>>(),
            vec![30]
        );
        grid.sync_into(&mut mirror);
        assert_eq!(mirror.get(5, 6).unwrap().len(), 3);
        grid.add(
            5,
            6,
            50,
            MovementLayer::Bridge,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        grid.sync_into(&mut mirror);
        assert_eq!(
            mirror
                .get(5, 6)
                .unwrap()
                .iter_layer(MovementLayer::Bridge)
                .map(|o| o.entity_id)
                .collect::<Vec<_>>(),
            vec![50, 30]
        );

        // Serde round-trip for Many and Empty matches LegacyCellOccupancy bytes.
        let many_cell = grid.get(5, 6).unwrap();
        let many_legacy = LegacyCellOccupancy {
            occupants: many_cell.as_slice().to_vec(),
        };
        let many_bytes = crate::util::save_codec::serialize(many_cell).unwrap();
        assert_eq!(
            many_bytes,
            crate::util::save_codec::serialize(&many_legacy).unwrap()
        );
        let many_restored: CellOccupancy =
            crate::util::save_codec::deserialize(&many_bytes).unwrap();
        assert!(matches!(many_restored.storage, CellOccupantsStorage::Many(_)));
        assert_eq!(many_restored.len(), 4);

        let empty_cell = CellOccupancy::default();
        let empty_legacy = LegacyCellOccupancy {
            occupants: Vec::new(),
        };
        let empty_bytes = crate::util::save_codec::serialize(&empty_cell).unwrap();
        assert_eq!(
            empty_bytes,
            crate::util::save_codec::serialize(&empty_legacy).unwrap()
        );
        let empty_restored: CellOccupancy =
            crate::util::save_codec::deserialize(&empty_bytes).unwrap();
        assert!(empty_restored.is_empty());

        // `restore_memberships` repopulates generational slot hints.
        let mut store = crate::sim::entity_store::EntityStore::new();
        for id in [10u64, 30, 40, 50] {
            store.insert(GameEntity::test_default(id, "MTNK", "Americans", 5, 6));
        }
        grid.restore_memberships(&store).unwrap();
        for occ in grid.get(5, 6).unwrap().as_slice() {
            assert_eq!(occ.slot, store.slot_of(occ.entity_id));
        }

        // Remove all occupants (Many -> Empty) removes cell and syncs cleanly.
        for (id, layer) in [
            (50, MovementLayer::Bridge),
            (30, MovementLayer::Bridge),
            (40, MovementLayer::Ground),
            (10, MovementLayer::Ground),
        ] {
            grid.remove_on_layer(5, 6, id, layer);
        }
        assert!(grid.get(5, 6).is_none());
        grid.sync_into(&mut mirror);
        assert!(mirror.get(5, 6).is_none());
    }

    #[test]
    fn sync_entity_slots_refreshes_after_compaction_and_dense_filled_matches() {
        let mut store = crate::sim::entity_store::EntityStore::new();
        let mut grid = OccupancyGrid::new();
        // Spawn enough entities to trigger real slot relocation on compaction.
        let mut ids = Vec::new();
        for i in 1..=80u64 {
            let rx = (i % 16) as u16 + 2;
            let ry = (i / 16) as u16 + 2;
            store.insert(GameEntity::test_default(i, "MTNK", "Americans", rx, ry));
            let slot = store.slot_of(i);
            grid.add_with_slot(
                rx,
                ry,
                i,
                slot,
                MovementLayer::Ground,
                None,
                CellListInsertion::PrependNonBuilding,
            );
            ids.push((i, rx, ry));
        }
        let mut mirror = OccupancyGrid::new();
        grid.sync_into(&mut mirror);

        // Removing 70 of 80 entities triggers `EntityStore::compact()`,
        // relocating survivors and bumping `slot_layout_version`.
        let layout_before = store.slot_layout_version();
        for &(id, rx, ry) in &ids[..70] {
            grid.remove_on_layer(rx, ry, id, MovementLayer::Ground);
            store.remove(id);
        }
        assert_ne!(store.slot_layout_version(), layout_before);

        // Sync grid after compaction and verify every surviving slot hint is fresh
        // without causing `CellMap` full-rebuild churn.
        grid.sync_entity_slots(&store);
        for &(id, rx, ry) in &ids[70..] {
            let occ = grid
                .get(rx, ry)
                .unwrap()
                .iter()
                .find(|o| o.entity_id == id)
                .unwrap();
            assert_eq!(occ.slot, store.slot_of(id));
        }
        grid.sync_into(&mut mirror);
        assert_eq!(mirror.occupied_cell_count(), grid.occupied_cell_count());

        // Dense filled bitset agrees cell-for-cell with `get(rx, ry)`.
        let (side, shift, filled) = grid.dense_filled().expect("grid with coords <= 32 is dense");
        assert_eq!(side, 1 << shift);
        for rx in 0..32u16 {
            for ry in 0..32u16 {
                let slot = (usize::from(rx) << shift) | usize::from(ry);
                let bit = (filled[slot / 64] >> (slot % 64)) & 1 != 0;
                assert_eq!(bit, grid.get(rx, ry).is_some(), "({rx},{ry})");
                assert_eq!(
                    grid.get_dense_slot(slot).is_some(),
                    bit,
                    "dense slot ({rx},{ry})"
                );
            }
        }

        // An outside-dense coordinate disables `dense_filled` and still gets
        // its slot synced by `sync_entity_slots`.
        store.insert(GameEntity::test_default(999, "MTNK", "Americans", 2000, 5));
        grid.add(
            2000,
            5,
            999,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        assert!(grid.dense_filled().is_none());
        grid.sync_entity_slots(&store);
        assert_eq!(
            grid.get(2000, 5).unwrap().as_slice()[0].slot,
            store.slot_of(999)
        );
    }
}

#[cfg(any(test, feature = "test-support"))]
impl OccupancyGrid {
    /// [`Self::validate_memberships`] for a fixture's closing check.
    pub fn validate_memberships_for_test(
        &self,
        entities: &crate::sim::entity_store::EntityStore,
    ) -> Result<(), String> {
        self.validate_memberships(entities)
    }
}
