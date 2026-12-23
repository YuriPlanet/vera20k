//! MapCell4A9890/4A9CA0, RevealCell4AA050 and Tactical6D8700 cache authority.
//! Counters and ground knowledge stay with OwnerVisibility. MapCell4A9CA0
//! updates these derived cache bytes only for the cell it visits, leaving its
//! neighbors stale; RevealCell4AA050 also rewrites its neighbors' ground
//! frames. Native constructor47BD28/47BD2E initializes -2/-2;
//! the separate47BD3A store initializes the sight counter to1.

use super::{
    FogState, GROUND_OPEN, GROUND_VISIBLE, InternedId, OwnerVisibility, PlaneWrite, ShroudKnowledge,
};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ROW_NEIGHBORS};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[cfg(any(test, feature = "test-support"))]
#[path = "cell_reveal_fixture.rs"]
pub mod cell_reveal_fixture;

#[cfg(all(test, tests_sim_world))]
#[path = "cell_reveal_tests.rs"]
pub mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct MapCellEdgeCache {
    initialized: bool, // Cell140 bit2
    fog_open: bool,    // Cell140 bit1
    frames: [i8; 2],   // Cell120/121
    #[serde(default)]
    pending_fog: bool, // Cell140 bit40, independent of pending shroud bit20
    #[serde(default)]
    objects_fogged: bool, // Cell140 bit400000
}
impl Default for MapCellEdgeCache {
    fn default() -> Self {
        Self {
            initialized: false,
            fog_open: false,
            frames: [-2, -2],
            pending_fog: false,
            objects_fogged: false,
        }
    }
}
impl MapCellEdgeCache {
    /// This cell's state hash record.
    fn hash_record(&self) -> [u8; 4] {
        let Self {
            initialized,
            fog_open,
            frames: [first, second],
            ..
        } = *self;
        [
            u8::from(initialized),
            u8::from(fog_open),
            first as u8,
            second as u8,
        ]
    }
}

impl Hash for MapCellEdgeCache {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.initialized.hash(hasher);
        self.fog_open.hash(hasher);
        self.frames.hash(hasher);
        if self.pending_fog || self.objects_fogged {
            b"native-fog-cell-flags-v1".hash(hasher);
            self.pending_fog.hash(hasher);
            self.objects_fogged.hash(hasher);
        }
    }
}

/// The canonical map Dummy has one retained visibility record per represented
/// player plane, shared by every missing coordinate. Its coordinate/height
/// remain with NativeCellQuery; a miss does not invent a rectangular real cell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) struct DummyVisibility {
    knowledge: ShroudKnowledge,
    ground: u8,
    cache: MapCellEdgeCache,
}

#[derive(Clone, Copy)]
enum VisibilityCell {
    Real(usize),
    Dummy,
}

/// A resolved receiver, retaining the proof that its eight neighbours also
/// use their own grid indices. This is visit-local, not another cell cache.
#[derive(Clone, Copy)]
enum MapCellLookup {
    Interior(usize),
    Real(usize),
    Dummy,
}

impl MapCellLookup {
    fn key(self) -> VisibilityCell {
        match self {
            Self::Interior(index) | Self::Real(index) => VisibilityCell::Real(index),
            Self::Dummy => VisibilityCell::Dummy,
        }
    }
}

/// VERA's derived current-sight projection; the original Cell counter/cache
/// operation is shared. Sustained sources already have an indexed lifetime,
/// while action/weapon reveal pairs retain a transient visible observation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MapRevealProjection {
    Source,
    Transient,
    /// Map5673A0 S32=true: skip a fully initialized/open receiver first;
    /// uncached4A9CA0 final0, not a retained source admission.
    UncachedConditional,
    /// Map5673A0 final0: Cell4876F0, without MapCell cache initialization.
    Fire,
    /// Map5673A0/5678E0 skipReveal: clear pending fog without mapping.
    FogProtect,
    /// `MapClass::RevealArea @ 0x005678E0` entered for a source its house
    /// gate rejects (`0x00567AB0..0x00567B12`): the call happens and returns
    /// at `0x00567D88` before collecting or walking any cell.
    Rejected,
}

/// Synchronous MapCell receiver arguments. The coordinate is read after both
/// edge queries from the cached Cell pointer. A Dummy may have been restamped.
pub struct MapCellNotification {
    pub cell: (u16, u16),
    pub fresh: bool,
    pub clean_fog: bool,
}

/// The cells the two passes of `Map578100` can change
/// ([`FogState::sweep_pending_map_cell`],
/// [`FogState::refresh_map_cell_ground_frame`]), so an update visits what
/// changed rather than every allocated cell. Derived from the grids: when
/// `complete`, every pending cell is in `pending`, and every cell whose
/// cached ground frame differs from the one its ground bits and its
/// neighbours' give is in `changed`, beside a cell there, or beside the Dummy
/// while `dummy_changed`. The lists may repeat cells. A load clears
/// `complete`, and the next update visits every cell.
#[derive(Debug, Clone, Default)]
pub(super) struct EdgeCells {
    complete: bool,
    /// Cells whose pending bit rose since the last sweep.
    pub(super) pending: Vec<u32>,
    /// Cells whose ground bits or ground frame changed since the last
    /// refresh, other than by the refresh itself.
    changed: Vec<u32>,
    /// Whether the Dummy's ground bits or ground frame changed since then.
    dummy_changed: bool,
    /// Passes that hold cells taken from the lists and not yet visited. A
    /// nested update cannot see those cells, so it visits every cell.
    walking: u32,
}

impl EdgeCells {
    /// The lists of a grid whose cells all hold their constructor state: a
    /// cell without ground bits caches the -2 its frame gives.
    pub(super) fn complete() -> Self {
        Self {
            complete: true,
            ..Self::default()
        }
    }
}

/// VERA-only: the cells whose cached ground frame may differ from the one
/// [`OwnerVisibility::interior_edge_frame`] gives from the ground bits of the
/// cell and its grid neighbours, one bit each, so a sight border
/// ([`OwnerVisibility::refresh_ground_frames`]) recomputes only those of its
/// interior cells. A change to a cell's ground bits or ground frame lists the
/// cell in [`EdgeCells::changed`] ([`OwnerVisibility::list_edge_change`]),
/// which marks it and its neighbours. A frame stored through a cell lookup
/// without listing, whose neighbours may be the Dummy, marks its cell. The
/// border clears what it stores. Empty until built, which counts every cell:
/// a loaded or resized grid. Never saved or hashed.
#[derive(Debug, Clone, Default)]
pub(super) struct StaleFrames {
    bits: Vec<u64>,
}

impl StaleFrames {
    /// A grid of `len` cells that all hold their constructor state, whose -2
    /// frames are the ones their bits give.
    pub(super) fn current(len: usize) -> Self {
        Self {
            bits: vec![0; len.div_ceil(64)],
        }
    }

    fn is_stale(&self, index: usize) -> bool {
        self.bits
            .get(index / 64)
            .is_none_or(|word| word >> (index % 64) & 1 != 0)
    }

    fn mark(&mut self, index: usize) {
        if let Some(word) = self.bits.get_mut(index / 64) {
            *word |= 1 << (index % 64);
        }
    }

    /// Whether any of the cells `first..=last` is stale.
    fn any_within(&self, first: usize, last: usize) -> bool {
        crate::util::bit_span::span_words(first, last)
            .any(|(word, mask)| self.bits.get(word).is_none_or(|bits| bits & mask != 0))
    }

    /// Clear `index`, building the bits for `len` cells, all stale, first.
    fn clear(&mut self, index: usize, len: usize) {
        if self.bits.is_empty() {
            self.bits = vec![u64::MAX; len.div_ceil(64)];
        }
        self.bits[index / 64] &= !(1 << (index % 64));
    }
}

/// The smallest rectangle of cells that holds a list of cells, its corners
/// included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CellBounds {
    min: (u16, u16),
    max: (u16, u16),
}

impl CellBounds {
    /// The bounds of `cells`; `None` when there are none.
    pub(super) fn of(cells: &[(u16, u16)]) -> Option<Self> {
        let (&first, rest) = cells.split_first()?;
        let start = Self {
            min: first,
            max: first,
        };
        Some(rest.iter().fold(start, |bounds, &(x, y)| Self {
            min: (bounds.min.0.min(x), bounds.min.1.min(y)),
            max: (bounds.max.0.max(x), bounds.max.1.max(y)),
        }))
    }

    /// The rectangle from corner `min` to corner `max`.
    pub(super) fn from_corners(min: (u16, u16), max: (u16, u16)) -> Self {
        debug_assert!(min.0 <= max.0 && min.1 <= max.1, "corners {min:?}, {max:?}");
        Self { min, max }
    }
}

/// The cells one pass of a shroud-edge update must visit
/// ([`FogState::take_edge_cells`]).
#[derive(Debug, Default)]
pub struct ListedEdgeCells {
    /// For the sweep, the cells that may be pending; for the refresh, the
    /// cells whose ground bits or ground frame changed.
    pub cells: Vec<(u16, u16)>,
    /// For the refresh, whether the Dummy's ground bits changed, so that
    /// every cell beside it may read a new frame.
    pub beside_dummy: bool,
}

/// `Tactical::6D8700`'s gates for one channel of a cell: whether it is
/// explored or open at all (its fallback frame is -1 rather than -2), and
/// whether its frame reads its neighbours.
fn edge_frame_gates(ground: u8, cache: MapCellEdgeCache, fog_channel: bool) -> (bool, bool) {
    if fog_channel {
        (cache.initialized || cache.fog_open, cache.initialized)
    } else {
        (
            ground & (GROUND_VISIBLE | GROUND_OPEN) != 0,
            ground & GROUND_VISIBLE != 0,
        )
    }
}

/// Tactical::6D8700 (0x006D8700), original executable: read neighbour flags
/// only when the center gate admits that channel.
fn edge_frame(
    ground: u8,
    cache: MapCellEdgeCache,
    fog_channel: bool,
    mask: impl FnOnce() -> u8,
) -> i8 {
    let (any, eligible) = edge_frame_gates(ground, cache, fog_channel);
    if !eligible {
        return if any { -1 } else { -2 };
    }
    SHROUD_EDGE_LUT[usize::from(mask())] as i8
}

/// Whether a neighbour with these ground bits and cache sets its
/// [`EDGE_FRAME_BITS`] bit on the `[ground, fog]` channels: its visible bit,
/// or its cache's initialized bit, is clear.
fn edge_neighbor_clear(ground: u8, cache: MapCellEdgeCache) -> [bool; 2] {
    [ground & GROUND_VISIBLE == 0, !cache.initialized]
}

/// Independent clear inputs in bits 0 and 8, before a neighbour's bit weight.
fn packed_edge_input(ground: u8, cache: MapCellEdgeCache) -> u16 {
    let [ground, fog] = edge_neighbor_clear(ground, cache);
    u16::from(ground) | (u16::from(fog) << 8)
}

/// The neighbour bits of [`SHROUD_EDGE_LUT`]'s index, for [`ROW_NEIGHBORS`].
const EDGE_FRAME_BITS: [u8; 8] = [0x40, 0x80, 0x01, 0x20, 0x02, 0x10, 0x08, 0x04];

impl OwnerVisibility {
    /// VERA: drop every Cell140 bit400000 stamp on this plane, the real grid
    /// and the shared Dummy record alike. The bulk map stores write Cell12C
    /// bits18 and Cell140 bits3 only (native 577D90's loop,
    /// [`Self::store_bulk_map_cell`]), and `CellClass::CleanFog`'s
    /// `and 0xFFBFFFFF` (0x486C25) is the only native cleaner, so a whole-map
    /// reveal leaves the stamp behind and `IsAllFogged` (0x00457A10) still
    /// reads true for every building the reveal thawed.
    pub(super) fn clear_objects_fogged(&mut self) {
        for cache in &mut self.map_cell_edge_cache {
            cache.objects_fogged = false;
        }
        self.dummy_visibility.cache.objects_fogged = false;
    }

    /// VERA: put the Cell140 bit400000 stamp back on every cell a bulk reset
    /// store left unmapped, as `Full_Init`'s `FogCell` pass over the
    /// never-mapped cells leaves a new map (`initialize_fog_of_war`). The
    /// reset stores write no stamp, so without this a building whose
    /// foundation is only partly seen again never passes `IsAllFogged`
    /// (0x00457A10) and the returning fog cannot freeze it.
    pub(super) fn stamp_unmapped_objects_fogged(&mut self) {
        for cache in &mut self.map_cell_edge_cache {
            if !cache.initialized {
                cache.objects_fogged = true;
            }
        }
    }

    /// Store `index`'s ground bits, listing the cell for the next shroud-edge
    /// refresh when they change.
    pub(super) fn set_ground_bits(&mut self, index: usize, bits: u8) {
        if self.ground_flags[index] != bits {
            let changed = (self.ground_flags[index] ^ bits) & GROUND_VISIBLE != 0;
            self.ground_flags[index] = bits;
            if changed {
                self.update_edge_input(VisibilityCell::Real(index));
            }
            self.list_edge_change(index);
        }
    }

    /// List `index` for the next shroud-edge refresh ([`EdgeCells`]): its
    /// ground bits or ground frame changed. Its frame and its neighbours' may
    /// no longer be the ones their bits give ([`StaleFrames`]).
    fn list_edge_change(&mut self, index: usize) {
        self.edge_cells.changed.push(index as u32);
        let width = usize::from(self.width);
        let (x, y) = (index % width, index / width);
        for ny in y.saturating_sub(1)..=(y + 1).min(usize::from(self.height) - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                self.stale_frames.mark(ny * width + nx);
            }
        }
    }

    /// Cell140 bit2 is the fog neighbour input of Tactical6D8700. All its
    /// writers update the packed inputs before another cell can read them.
    fn set_cell_initialized(&mut self, key: VisibilityCell, initialized: bool) {
        let cache = self.map_cell_parts_mut(key).2;
        if cache.initialized != initialized {
            cache.initialized = initialized;
            self.update_edge_input(key);
        }
    }

    /// Pack only 6D8700's neighbour inputs: ground12C bit8 and cache140
    /// bit2. A source change updates one packed cell, not its neighbours.
    /// Dummy neighbours keep the original lookup path.
    fn update_edge_input(&mut self, key: VisibilityCell) {
        let VisibilityCell::Real(index) = key else {
            return;
        };
        if let Some(inputs) = self.edge_inputs_cache.get_mut() {
            inputs[index] =
                packed_edge_input(self.ground_flags[index], self.map_cell_edge_cache[index]);
        } // First read rebuilds from the authoritative grids.
    }

    /// What the ground channel of `Tactical::6D8700` reads of `key`, and the
    /// ground frame cached there.
    fn edge_inputs(&self, key: VisibilityCell) -> (u8, i8) {
        let (ground, cache) = self.map_cell_parts(key);
        (ground, cache.frames[0])
    }

    /// List `key` for the next shroud-edge refresh when its edge inputs
    /// differ from `before`.
    fn note_edge_inputs(&mut self, key: VisibilityCell, before: (u8, i8)) {
        let after = self.edge_inputs(key);
        if (before.0 ^ after.0) & GROUND_VISIBLE != 0 {
            self.update_edge_input(key);
        }
        if after == before {
            return;
        }
        match key {
            VisibilityCell::Real(index) => self.list_edge_change(index),
            VisibilityCell::Dummy => self.edge_cells.dummy_changed = true,
        }
    }

    /// Map577C90's per-cell receiver577D1F..577D47, unlike577AB0's
    /// counter overwrite. Reuse the unique Cell487690 leave arithmetic and
    /// clear knowledge/cache bits only when the resulting counter is>=0.
    /// Gap counts, edge-frame bytes and pending20 survive the flag clear.
    pub(super) fn store_reshrouded_map_cell(&mut self, cell: (u16, u16)) {
        let Some(index) = self.index(cell.0, cell.1) else {
            return;
        };
        if self.shroud_knowledge[index].leave_reshrouded() {
            self.clear_mapped_ground(index);
        }
        self.publish_knowledge(index);
    }

    /// `MapClass::Reset_Shroud @ 0x00577BB0`'s per-cell store
    /// (`0x00577C2E..0x00577C48`): Cell `+0x12C &= ~0x18` and Cell
    /// `+0x140 &= ~3` on every cell, leaving the shroud and gap counters
    /// (`+0x130`/`+0x134`) as they are.
    pub(super) fn store_cleared_map_cell(&mut self, cell: (u16, u16)) {
        let Some(index) = self.index(cell.0, cell.1) else {
            return;
        };
        self.shroud_knowledge[index].clear_mapped();
        self.clear_mapped_ground(index);
        self.publish_knowledge(index);
    }

    fn clear_mapped_ground(&mut self, index: usize) {
        self.set_ground_bits(
            index,
            self.ground_flags[index] & !(GROUND_VISIBLE | GROUND_OPEN),
        );
        self.set_cell_initialized(VisibilityCell::Real(index), false);
        self.map_cell_edge_cache[index].fog_open = false;
    }

    /// Original bulk577D90/577AB0 stores, including Cell12C bits18 and
    /// Cell140 bits3. These writers leave edge-frame bytes and pending20
    /// unchanged; their next4A9890 receiver reads the same cache authority.
    pub(super) fn store_bulk_map_cell(&mut self, cell: (u16, u16), reset: bool) {
        let Some(index) = self.index(cell.0, cell.1) else {
            return;
        };
        self.shroud_knowledge[index].store_bulk(reset);
        let ground = if reset {
            self.ground_flags[index] & !(GROUND_VISIBLE | GROUND_OPEN)
        } else {
            self.ground_flags[index] | GROUND_VISIBLE | GROUND_OPEN
        };
        self.set_ground_bits(index, ground);
        self.set_cell_initialized(VisibilityCell::Real(index), !reset);
        self.map_cell_edge_cache[index].fog_open = !reset;
        self.publish_knowledge(index);
    }

    /// `cell`'s index when it and its eight neighbours are real cells at
    /// their own coordinates inside this grid: their lookups then neither
    /// miss nor stamp the Dummy, so their visibility cells are plain indices
    /// ([`crate::map::resolved_terrain::ResolvedTerrainGrid::interior_cells`]).
    pub(super) fn interior_index(
        &self,
        cell: (u16, u16),
        cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<usize> {
        let (x, y) = (u32::from(cell.0), u32::from(cell.1));
        if x == 0 || y == 0 || x + 1 >= u32::from(self.width) || y + 1 >= u32::from(self.height) {
            return None;
        }
        if let Some(cells) = cells
            && !cells
                .terrain()
                .interior_cells()
                .is_some_and(|interior| interior.contains(cell))
        {
            return None;
        }
        Some(usize::from(cell.1) * usize::from(self.width) + usize::from(cell.0))
    }

    fn visibility_cell(
        &self,
        cell: (u16, u16),
        cells: Option<&NativeCellQuery<'_>>,
    ) -> VisibilityCell {
        self.lookup_map_cell(cell, cells).key()
    }

    fn readonly_visibility_cell(
        &self,
        cell: (u16, u16),
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> VisibilityCell {
        let coord = match terrain {
            Some(terrain) => match terrain.native_fixed_cell_index(cell.0 as i16, cell.1 as i16) {
                Some(identity) => {
                    let (x, y) = terrain.native_cell_coord(NativeCellIdentity::Real(identity));
                    (x as u16, y as u16)
                }
                None => return VisibilityCell::Dummy,
            },
            None => cell,
        };
        self.index(coord.0, coord.1)
            .map_or(VisibilityCell::Dummy, VisibilityCell::Real)
    }

    fn lookup_map_cell(
        &self,
        cell: (u16, u16),
        cells: Option<&NativeCellQuery<'_>>,
    ) -> MapCellLookup {
        if let Some(index) = self.interior_index(cell, cells) {
            return MapCellLookup::Interior(index);
        }
        let coord = match cells {
            Some(cells) => match cells.lookup((cell.0 as i16, cell.1 as i16)) {
                id @ NativeCellIdentity::Real(_) => {
                    let (x, y) = cells.coord(id);
                    (x as u16, y as u16)
                }
                NativeCellIdentity::Dummy => return MapCellLookup::Dummy,
            },
            None => cell,
        };
        self.index(coord.0, coord.1)
            .map_or(MapCellLookup::Dummy, MapCellLookup::Real)
    }

    /// Original6D8700..6D8ADA: center lookup/gates, eight signed WORD
    /// neighbor lookups and sign-extended7F4194 table byte. Missing neighbors
    /// read the canonical Dummy's retained flags and stamp its coordinate.
    fn map_cell_edge_frame(
        &self,
        cell: (u16, u16),
        fog_channel: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> i8 {
        let channel = usize::from(fog_channel);
        if let Some(index) = self.interior_index(cell, native_cells) {
            return self.interior_edge_frame(index, fog_channel);
        }
        let center = self.visibility_cell(cell, native_cells);
        self.center_edge_frame(center, fog_channel, || {
            let mut mask = 0u8;
            for ((dx, dy), bit) in ROW_NEIGHBORS.into_iter().zip(EDGE_FRAME_BITS) {
                let key = self.visibility_cell(
                    (
                        (cell.0 as i16).wrapping_add(dx) as u16,
                        (cell.1 as i16).wrapping_add(dy) as u16,
                    ),
                    native_cells,
                );
                let (ground, cache) = self.map_cell_parts(key);
                if edge_neighbor_clear(ground, cache)[channel] {
                    mask |= bit;
                }
            }
            mask
        })
    }

    /// The same `Tactical::6D8700` query with an already resolved interior
    /// index; it cannot read or restamp the shared Dummy.
    fn interior_edge_frame(&self, index: usize, fog_channel: bool) -> i8 {
        self.center_edge_frame(VisibilityCell::Real(index), fog_channel, || {
            self.interior_edge_masks(index)[usize::from(fog_channel)]
        })
    }

    /// [`Self::map_cell_edge_frame`] for `center` from its gates and the
    /// neighbour bits `mask` reads, which `6D8700` reads only for an
    /// eligible center.
    fn center_edge_frame(
        &self,
        center: VisibilityCell,
        fog_channel: bool,
        mask: impl FnOnce() -> u8,
    ) -> i8 {
        let (ground, cache) = self.map_cell_parts(center);
        edge_frame(ground, cache, fog_channel, mask)
    }

    fn interior_map_cell_frames(&self, index: usize) -> [i8; 2] {
        let masks = self.interior_edge_masks(index);
        let (ground, cache) = self.map_cell_parts(VisibilityCell::Real(index));
        [
            edge_frame(ground, cache, false, || masks[0]),
            edge_frame(ground, cache, true, || masks[1]),
        ]
    }

    /// The `[ground, fog]` neighbour bits of interior cell `index` that
    /// [`Self::map_cell_edge_frame`] sets. An interior cell's neighbours are
    /// the cells beside it in the grid, so reading them looks nothing up.
    fn interior_edge_masks(&self, index: usize) -> [u8; 2] {
        let inputs = self.edge_inputs_cache.get_or_init(|| {
            self.ground_flags
                .iter()
                .zip(self.map_cell_edge_cache.iter())
                .map(|(&ground, &cache)| packed_edge_input(ground, cache))
                .collect()
        });
        let width = usize::from(self.width);
        // Bits 0 and 8 hold the two clear inputs. Multiplying by the
        // native bit weight places both channels without cross-byte carries.
        let neighbours = [
            inputs[index - width - 1],
            inputs[index - width],
            inputs[index - width + 1],
            inputs[index - 1],
            inputs[index + 1],
            inputs[index + width - 1],
            inputs[index + width],
            inputs[index + width + 1],
        ];
        let packed = neighbours
            .into_iter()
            .zip(EDGE_FRAME_BITS)
            .fold(0u16, |mask, (input, bit)| mask | input * u16::from(bit));
        let answer = [packed as u8, (packed >> 8) as u8];
        debug_assert_eq!(answer, self.read_interior_edge_masks(index));
        answer
    }

    /// Direct source read for checking the packed inputs in debug builds.
    fn read_interior_edge_masks(&self, index: usize) -> [u8; 2] {
        let width = self.width as isize;
        let mut masks = [0u8; 2];
        for ((dx, dy), bit) in ROW_NEIGHBORS.into_iter().zip(EDGE_FRAME_BITS) {
            let neighbor = index.wrapping_add_signed(isize::from(dy) * width + isize::from(dx));
            let clear = edge_neighbor_clear(
                self.ground_flags[neighbor],
                self.map_cell_edge_cache[neighbor],
            );
            for (mask, clear) in masks.iter_mut().zip(clear) {
                if clear {
                    *mask |= bit;
                }
            }
        }
        masks
    }

    /// The two frames MapCell `0x004A9CA0` (`0x004A9D09..0x004A9D41`) and
    /// `0x004A9890` (`0x004A98FD..0x004A9935`) store after a reveal changes
    /// `key` (`cell`): the ground frame and its open bit, the edge-input
    /// note, then the fog frame and its open bit. The ground store writes
    /// only the cell's own ground frame and ground-open bit. The fog gate
    /// reads neither (6D8724..6D873A), so a proven interior receiver can read
    /// its center and neighbours once for both frames before either store.
    /// General lookups retain their shared-Dummy side effects and ordering.
    fn store_map_cell_frames(
        &mut self,
        lookup: MapCellLookup,
        cell: (u16, u16),
        before: (u8, i8),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> [i8; 2] {
        let key = lookup.key();
        let frames = match lookup {
            MapCellLookup::Interior(index) => Some(self.interior_map_cell_frames(index)),
            _ => None,
        };
        let frame = |vis: &Self, fog_channel: bool| match frames {
            Some(frames) => frames[usize::from(fog_channel)],
            None => vis.map_cell_edge_frame(cell, fog_channel, native_cells),
        };
        let ground = frame(self, false);
        let (_, flags, cache) = self.map_cell_parts_mut(key);
        cache.frames[0] = ground;
        if ground == -1 {
            *flags |= GROUND_OPEN;
        }
        self.note_edge_inputs(key, before);
        debug_assert!(
            match lookup {
                MapCellLookup::Interior(index) => {
                    frames == Some(self.interior_map_cell_frames(index))
                }
                _ => true,
            },
            "the ground store changed edge-query inputs of {cell:?}"
        );
        let fog = frame(self, true);
        let (_, _, cache) = self.map_cell_parts_mut(key);
        cache.frames[1] = fog;
        if fog == -1 {
            cache.fog_open = true;
        }
        [ground, fog]
    }

    /// Original MapCell4A9CA0 on this plane; see [`FogState::reveal_map_cell`].
    fn reveal_map_cell(
        &mut self,
        cell: (u16, u16),
        final_pass: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
        projection: MapRevealProjection,
    ) -> Option<MapCellNotification> {
        //4A9CA9 is distinct from each6D8713 center lookup below.
        let lookup = self.lookup_map_cell(cell, native_cells);
        let key = lookup.key();
        let before = self.edge_inputs(key);
        // Map5673A0/5678E0 clear bit40 before their skipReveal branch.
        self.map_cell_parts_mut(key).2.pending_fog = false;
        if projection == MapRevealProjection::FogProtect {
            return None;
        }
        if projection == MapRevealProjection::Fire {
            // Cell4876F0 ORs12C with18 and conditionally140 with20.
            // It neither initializes cache140 bits1/2 nor writes120/121.
            let (state, ground, _) = self.map_cell_parts_mut(key);
            state.fire_unshroud();
            *ground |= GROUND_VISIBLE | GROUND_OPEN;
            if let VisibilityCell::Real(index) = key {
                self.set_transient_visible(index);
                self.publish_knowledge(index);
            }
            self.note_edge_inputs(key, before);
            return None;
        }
        let (ground, old) = self.map_cell_parts(key);
        let fresh = !(old.initialized && ground & GROUND_VISIBLE != 0);
        self.set_cell_initialized(key, true);
        let (state, ground, _) = self.map_cell_parts_mut(key);
        if final_pass {
            state.leave();
        } else {
            state
                .reveal(*ground & (GROUND_VISIBLE | GROUND_OPEN) == (GROUND_VISIBLE | GROUND_OPEN));
        }
        if projection != MapRevealProjection::Source {
            state.project_reveal(matches!(key, VisibilityCell::Real(_)));
        }
        let open = state.open();
        // Cell487690 leaves12C untouched. Cell487630 only ORs18 when its
        // resulting counter is nonpositive; the separate sight projection
        // must neither clear retained ground bits nor add them early.
        if !final_pass && state.counter() <= 0 {
            *ground |= GROUND_VISIBLE | GROUND_OPEN;
        }
        if let VisibilityCell::Real(index) = key {
            if projection != MapRevealProjection::Source {
                self.tracked.transient.push(index as u32);
            }
            if !open {
                self.tracked.cleared.push(index as u32);
            }
            self.publish_knowledge(index);
        }
        let frames = self.store_map_cell_frames(lookup, cell, before, native_cells);
        if !fresh && old.frames == frames {
            return None;
        }
        let cell = match (key, native_cells) {
            (VisibilityCell::Dummy, Some(cells)) => {
                let coord = cells.coord(NativeCellIdentity::Dummy);
                (coord.0 as u16, coord.1 as u16)
            }
            _ => cell,
        };
        Some(MapCellNotification {
            cell,
            fresh,
            clean_fog: !old.initialized,
        })
    }

    /// [`Self::reveal_map_cell`] with `projection` [`MapRevealProjection::Source`]
    /// for each of `cells` in turn ([`FogState::reveal_source_map_cells`]).
    pub(super) fn reveal_source_cells(
        &mut self,
        cells: &[(u16, u16)],
        final_pass: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        for &cell in cells {
            self.reveal_map_cell(cell, final_pass, native_cells, MapRevealProjection::Source);
        }
    }

    /// Recompute and store each of `cells`' ground frame in turn
    /// ([`FogState::refresh_sight_border`]); `bounds` holds them all.
    pub(super) fn refresh_ground_frames(
        &mut self,
        cells: &[(u16, u16)],
        bounds: CellBounds,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        // Original Map::567DA0 retains the resolved cell across Tactical::6D8700
        // and stores only Cell+0x120 (0x00567F27..0x00567F34). Reuse an interior
        // index for that store without borrowing the counter and ground grids.
        // Native resolves the center first (0x00567EE6..0x00567F15); VERA's
        // fallback still computes the frame before resolving the store. Residual:
        // an off-map border with an off-map neighbour leaves the shared Dummy on
        // the border, visible only to a Dummy read before the next missing lookup.
        //
        // VERA-only: an interior cell whose frame is the one its bits give
        // ([`StaleFrames`]) would store the same frame again, so it is skipped,
        // and so is the whole border when every cell within its bounds is one.
        if self.frames_current_within(bounds, native_cells) {
            if cfg!(debug_assertions) {
                for &cell in cells {
                    let index = self
                        .interior_index(cell, native_cells)
                        .filter(|&index| !self.stale_frames.is_stale(index))
                        .unwrap_or_else(|| panic!("{cell:?} is outside its border's bounds"));
                    self.check_skipped_frame(cell, index);
                }
            }
            return;
        }
        for &cell in cells {
            let (key, frame) = match self.interior_index(cell, native_cells) {
                Some(index) if !self.stale_frames.is_stale(index) => {
                    self.check_skipped_frame(cell, index);
                    continue;
                }
                Some(index) => {
                    self.stale_frames.clear(index, self.ground_flags.len());
                    (
                        VisibilityCell::Real(index),
                        self.interior_edge_frame(index, false),
                    )
                }
                None => {
                    let frame = self.map_cell_edge_frame(cell, false, native_cells);
                    let key = self.visibility_cell(cell, native_cells);
                    if let VisibilityCell::Real(index) = key {
                        self.stale_frames.mark(index);
                    }
                    (key, frame)
                }
            };
            let cache = match key {
                VisibilityCell::Real(index) => &mut self.map_cell_edge_cache[index],
                VisibilityCell::Dummy => &mut self.dummy_visibility.cache,
            };
            cache.frames[0] = frame;
        }
    }

    /// Whether every cell within `bounds` is interior under `native_cells`
    /// ([`Self::interior_index`]) and holds the frame its bits give
    /// ([`StaleFrames`]), checked row by row.
    pub(super) fn frames_current_within(
        &self,
        bounds: CellBounds,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let ((x0, y0), (x1, y1)) = (bounds.min, bounds.max);
        if x0 == 0
            || y0 == 0
            || u32::from(x1) + 1 >= u32::from(self.width)
            || u32::from(y1) + 1 >= u32::from(self.height)
        {
            return false;
        }
        let interior = match native_cells {
            Some(cells) => match cells.terrain().interior_cells() {
                Some(interior) => Some(interior),
                None => return false,
            },
            None => None,
        };
        let width = usize::from(self.width);
        (y0..=y1).all(|y| {
            let row = usize::from(y) * width;
            !self
                .stale_frames
                .any_within(row + usize::from(x0), row + usize::from(x1))
                && interior.is_none_or(|interior| interior.contains_row(y, x0, x1))
        })
    }

    /// Debug builds with live-read checks: `cell`, which a border skips,
    /// holds the frame its bits give.
    fn check_skipped_frame(&self, cell: (u16, u16), index: usize) {
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || self.map_cell_edge_cache[index].frames[0]
                    == self.interior_edge_frame(index, false),
            "{cell:?}'s ground frame is not the one its bits give"
        );
    }

    fn map_cell_parts(&self, key: VisibilityCell) -> (u8, MapCellEdgeCache) {
        match key {
            VisibilityCell::Real(index) => {
                (self.ground_flags[index], self.map_cell_edge_cache[index])
            }
            VisibilityCell::Dummy => (self.dummy_visibility.ground, self.dummy_visibility.cache),
        }
    }

    fn map_cell_parts_mut(
        &mut self,
        key: VisibilityCell,
    ) -> (&mut ShroudKnowledge, &mut u8, &mut MapCellEdgeCache) {
        match key {
            VisibilityCell::Real(index) => (
                &mut self.shroud_knowledge[index],
                &mut self.ground_flags[index],
                &mut self.map_cell_edge_cache[index],
            ),
            VisibilityCell::Dummy => (
                &mut self.dummy_visibility.knowledge,
                &mut self.dummy_visibility.ground,
                &mut self.dummy_visibility.cache,
            ),
        }
    }

    pub fn hash_map_cell_edge_cache(&self, hasher: &mut impl Hasher) {
        // Every cell's fields, initialized or not: the reveal and edge-frame
        // readers consult `frames` and `fog_open` of uninitialized cells too.
        crate::util::state_hasher::hash_record_iter(
            self.map_cell_edge_cache.len(),
            self.map_cell_edge_cache.iter(),
            hasher,
            MapCellEdgeCache::hash_record,
        );
        if self
            .map_cell_edge_cache
            .iter()
            .any(|c| c.pending_fog || c.objects_fogged)
        {
            b"native-fog-cell-flags-v1".hash(hasher);
            for cache in &self.map_cell_edge_cache {
                cache.pending_fog.hash(hasher);
                cache.objects_fogged.hash(hasher);
            }
        }
        if self.dummy_visibility != DummyVisibility::default() {
            b"native-dummy-visibility-v1".hash(hasher);
            self.dummy_visibility.hash(hasher);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn map_cell_edge_cache_for_test(&self, cell: (u16, u16)) -> ([i8; 2], u32) {
        let cache = self.map_cell_edge_cache[self.index(cell.0, cell.1).unwrap()];
        (
            cache.frames,
            u32::from(cache.initialized) * 2 | u32::from(cache.fog_open),
        )
    }
}

/// Validate source projections through the same real/Dummy identity as the
/// receiver, including sparse native Cell registries. The supplied query must
/// be isolated so diagnostics cannot stamp the retained shared Dummy.
#[cfg(any(test, feature = "test-support"))]
impl FogState {
    pub fn assert_sight_projection_consistent(&self, cells: Option<&NativeCellQuery<'_>>) {
        for (&(id, viewer), admission) in &self.sight_admissions {
            if !admission.latched {
                continue;
            }
            let vis = &self.by_owner[&viewer];
            for &cell in &admission.cells {
                let key = vis.visibility_cell(cell, cells);
                let (ground, _) = vis.map_cell_parts(key);
                assert_eq!(
                    ground & (GROUND_VISIBLE | GROUND_OPEN),
                    GROUND_VISIBLE | GROUND_OPEN,
                    "source {id}: footprint cell {cell:?} lost its ground bits"
                );
            }
        }
        for vis in self.by_owner.values() {
            vis.assert_tracked();
        }
    }
}

impl FogState {
    /// Display::GrowShroud4ACAC0, Steam gamemd. Both
    /// passes scan the fixed512-square map in y-major order, admitting only
    /// In_Bounds568300. Capture every8&&!10 cell before any neighbor loses10.
    /// Existing pending140/20 bits participate too. Unlike578100, the
    /// receiver4ACDA0 changes neither counters nor cache bits/edge frames.
    pub fn grow_shroud(
        &mut self,
        viewer: InternedId,
        size: (i32, i32),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        self.radar_regrowth = true;
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        for y in 0..crate::map::cell_index::CellGrid::for_map_size(size.0, size.1).side() {
            for x in 0..crate::map::cell_index::CellGrid::for_map_size(size.0, size.1).side() {
                if !crate::map::playfield::size_diamond_contains(
                    size.0,
                    size.1,
                    (x as i16, y as i16),
                ) {
                    continue;
                }
                let key = vis.visibility_cell((x, y), native_cells);
                let (state, ground, _) = vis.map_cell_parts_mut(key);
                if *ground & (GROUND_VISIBLE | GROUND_OPEN) == GROUND_VISIBLE {
                    state.mark_pending();
                    if let VisibilityCell::Real(index) = key {
                        vis.publish_knowledge(index);
                    }
                }
            }
        }
        for y in 0..crate::map::cell_index::CellGrid::for_map_size(size.0, size.1).side() {
            for x in 0..crate::map::cell_index::CellGrid::for_map_size(size.0, size.1).side() {
                if !crate::map::playfield::size_diamond_contains(
                    size.0,
                    size.1,
                    (x as i16, y as i16),
                ) {
                    continue;
                }
                let cell = (x, y);
                let key = vis.visibility_cell(cell, native_cells);
                let before = vis.edge_inputs(key);
                let (state, ground, _) = vis.map_cell_parts_mut(key);
                //4ACB68 clears20 BEFORE4ACDA0 tests8, including closed cells.
                if !state.take_pending() {
                    continue;
                }
                let hide = *ground & GROUND_VISIBLE != 0;
                if hide {
                    *ground &= !(GROUND_VISIBLE | GROUND_OPEN);
                    state.hide();
                }
                vis.note_edge_inputs(key, before);
                if let VisibilityCell::Real(index) = key {
                    if hide {
                        vis.tracked.cleared.push(index as u32);
                    }
                    vis.publish_knowledge(index);
                }
                if hide {
                    for neighbor in cell_neighbors(cell) {
                        let key = vis.visibility_cell(neighbor, native_cells);
                        let before = vis.edge_inputs(key);
                        let (_, ground, _) = vis.map_cell_parts_mut(key);
                        *ground &= !GROUND_OPEN;
                        vis.note_edge_inputs(key, before);
                        if let VisibilityCell::Real(index) = key {
                            vis.publish_knowledge(index);
                        }
                    }
                }
            }
        }
    }

    /// The Map5673A0/5678E0 per-cell prelude clears pending fog even when
    /// subsequent full-knowledge or skipReveal gates reject the cell.
    pub fn clear_pending_fog(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            let key = vis.visibility_cell(cell, native_cells);
            vis.map_cell_parts_mut(key).2.pending_fog = false;
        }
    }

    /// SkipReveal's4A9DD0 route is admitted only for explored terrain whose
    /// fog bits1/2 are not both set. It leaves all sight counters untouched.
    pub fn admits_fog_reveal(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        self.by_owner.get_mut(&viewer).is_some_and(|vis| {
            let (ground, cache) = vis.map_cell_parts(vis.visibility_cell(cell, native_cells));
            !(cache.fog_open && cache.initialized) && ground & GROUND_VISIBLE != 0
        })
    }

    /// RevealFogCell4A9DD0 prelude, then its own fog edge cache. The world
    /// visits neighbors before delivering the returned notification/cleanup.
    pub fn begin_fog_reveal(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        let old = vis.map_cell_parts(key).1;
        vis.set_cell_initialized(key, true);
        vis.map_cell_parts_mut(key).2.pending_fog = false;
        let frame = vis.map_cell_edge_frame(cell, true, native_cells);
        let cache = vis.map_cell_parts_mut(key).2;
        cache.frames[1] = frame;
        if frame == -1 {
            cache.fog_open = true;
        }
        (!old.initialized || frame != old.frames[1]).then_some(MapCellNotification {
            cell,
            fresh: !old.initialized,
            clean_fog: !old.initialized,
        })
    }

    pub fn fog_cell_initialized(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        self.by_owner.get(&viewer).is_some_and(|vis| {
            vis.map_cell_parts(vis.visibility_cell(cell, native_cells))
                .1
                .initialized
        })
    }

    /// Mark initialized cells under fog, looking up the viewer once. An
    /// empty walk must leave an absent viewer's visibility plane unallocated.
    pub fn mark_pending_fog_cells(
        &mut self,
        viewer: InternedId,
        cells: impl IntoIterator<Item = (u16, u16)>,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        let mut iter = cells.into_iter();
        let Some(first) = iter.next() else {
            return;
        };
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        for cell in std::iter::once(first).chain(iter) {
            let key = vis.visibility_cell(cell, native_cells);
            let cache = vis.map_cell_parts_mut(key).2;
            if cache.initialized && !cache.fog_open {
                cache.pending_fog = true;
            }
        }
    }

    /// Clear pending flags after the shroud refresh and return those cells
    /// in walk order for fog regrowth.
    pub fn take_pending_fog_cells(
        &mut self,
        viewer: InternedId,
        cells: impl IntoIterator<Item = (u16, u16)>,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Vec<(u16, u16)> {
        let mut iter = cells.into_iter();
        let Some(first) = iter.next() else {
            return Vec::new();
        };
        let Some(vis) = self.by_owner.get_mut(&viewer) else {
            return Vec::new();
        };
        let mut pending = Vec::new();
        for cell in std::iter::once(first).chain(iter) {
            let key = vis.visibility_cell(cell, native_cells);
            if std::mem::take(&mut vis.map_cell_parts_mut(key).2.pending_fog) {
                pending.push(cell);
            }
        }
        pending
    }

    /// RegrowFogAtCell4ACC50 clears bits1/2 and the fog edge, retaining the
    /// terrain, counters and object-fog flag. Returns the old bits1/2 test.
    pub fn begin_fog_regrowth_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        self.radar_regrowth = true;
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        let old = vis.map_cell_parts(key).1;
        let was_known = old.initialized || old.fog_open;
        vis.set_cell_initialized(key, false);
        let cache = vis.map_cell_parts_mut(key).2;
        cache.fog_open = false;
        cache.frames[1] = -2;
        was_known
    }

    /// Neighbor rung4ACCF0..4ACD67. Returns whether to recurse, preserving
    /// the cached-pointer lookup before Tactical6D8700's own neighbor lookups.
    pub fn refresh_regrown_fog_neighbor(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        let own_cell = match (key, native_cells) {
            (VisibilityCell::Dummy, Some(cells)) => {
                let (x, y) = cells.coord(NativeCellIdentity::Dummy);
                (x as u16, y as u16)
            }
            _ => cell,
        };
        let frame = vis.map_cell_edge_frame(own_cell, true, native_cells);
        let cache = vis.map_cell_parts_mut(key).2;
        if frame == -2 && cache.frames[1] != -2 {
            return true;
        }
        if (cache.fog_open || frame != cache.frames[1]) && frame >= 0 && cache.frames[1] >= -1 {
            cache.frames[1] = frame;
            cache.fog_open = false;
            vis.set_cell_initialized(key, true);
        }
        false
    }

    pub fn is_cell_object_fogged(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        self.by_owner.get(&viewer).is_some_and(|vis| {
            vis.map_cell_parts(vis.visibility_cell(cell, native_cells))
                .1
                .objects_fogged
        })
    }

    /// `BuildingClass::IsAllFogged @ 0x00457A10`: every cell of `footprint`
    /// carries `viewer`'s FogCell stamp. FreezeInFog admits a building only
    /// then; VERA's translucent fog conceals a live enemy building by it too.
    pub fn all_cells_object_fogged(
        &self,
        viewer: InternedId,
        footprint: impl IntoIterator<Item = (u16, u16)>,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        footprint
            .into_iter()
            .all(|cell| self.is_cell_object_fogged(viewer, cell, native_cells))
    }

    /// Read-only `BuildingClass::IsAllFogged @ 0x00457A10` over a building's
    /// occupied cells, without allocating or stamping the simulation's
    /// canonical fallback Cell.
    pub fn building_all_fogged(
        &self,
        viewer: InternedId,
        building: &crate::sim::game_entity_state::GameEntity,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> bool {
        let vis = self.by_owner.get(&viewer);
        let is_fogged = |cell: (u16, u16)| {
            vis.is_some_and(|vis| {
                let key = vis.readonly_visibility_cell(cell, terrain);
                vis.map_cell_parts(key).1.objects_fogged
                    && !self.unit_sees_cell(viewer, cell, terrain)
            })
        };
        if building.category() != crate::map::entities::EntityCategory::Structure {
            return is_fogged((building.position.rx(), building.position.ry()));
        }
        building
            .seldom
            .type_facts
            .foundation()
            .cell_offsets()
            .filter_map(|(dx, dy)| {
                Some((
                    building.position.rx().checked_add_signed(dx)?,
                    building.position.ry().checked_add_signed(dy)?,
                ))
            })
            .all(is_fogged)
    }

    /// Client-crate fixtures: stamp or clean one cell as FogCell/CleanFog do.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cell_object_fogged_for_test(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        value: bool,
    ) {
        self.set_cell_object_fogged(viewer, cell, None, value);
    }

    pub fn set_cell_object_fogged(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
        value: bool,
    ) {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        vis.map_cell_parts_mut(key).2.objects_fogged = value;
    }

    /// Original Map567F70's cell receiver: only counter==0 is concealed.
    /// Negative sustained sight and positive shroud/gap counters survive;
    /// pending20, cache bits/frames and gap count are untouched.
    pub fn conceal_map_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        let before = vis.edge_inputs(key);
        let (state, ground, _) = vis.map_cell_parts_mut(key);
        if !state.conceal() {
            return;
        }
        *ground &= !(GROUND_VISIBLE | GROUND_OPEN);
        vis.note_edge_inputs(key, before);
        if let VisibilityCell::Real(index) = key {
            vis.tracked.cleared.push(index as u32);
            vis.publish_knowledge(index);
        }
    }

    /// First578100 pass, one allocated Cell: pending20 clears ground18 and
    /// cache3/20 before its synchronous notification. Ground frame bytes do
    /// not change until the second pass. Native notifies only old frame-2.
    pub fn sweep_pending_map_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self.by_owner.get_mut(&viewer)?;
        let key = vis.visibility_cell(cell, native_cells);
        let before = vis.edge_inputs(key);
        let (state, ground, cache) = vis.map_cell_parts_mut(key);
        if !state.pending() {
            return None;
        }
        state.sweep();
        *ground &= !(GROUND_VISIBLE | GROUND_OPEN);
        let notify = cache.frames[0] == -2;
        vis.set_cell_initialized(key, false);
        vis.map_cell_parts_mut(key).2.fog_open = false;
        vis.note_edge_inputs(key, before);
        if let VisibilityCell::Real(index) = key {
            vis.tracked.cleared.push(index as u32);
            vis.publish_knowledge(index);
        }
        notify.then_some(MapCellNotification {
            cell,
            fresh: true,
            clean_fog: false,
        })
    }

    /// Second578100 pass. Recompute every allocated Cell's ground channel
    /// through the sole Tactical6D8700 owner; changed frame-2 synchronously
    /// notifies. No counter, pending bit, fog channel or open-bit write. The
    /// stored frame is the one the ground bits give, so the cell is not
    /// listed for the next refresh ([`EdgeCells`]); it is marked for the next
    /// sight border ([`StaleFrames`]).
    pub fn refresh_map_cell_ground_frame(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self.by_owner.get_mut(&viewer)?;
        let frame = vis.map_cell_edge_frame(cell, false, native_cells);
        let key = vis.visibility_cell(cell, native_cells);
        let (_, _, cache) = vis.map_cell_parts_mut(key);
        if frame == cache.frames[0] {
            return None;
        }
        cache.frames[0] = frame;
        if let VisibilityCell::Real(index) = key {
            vis.stale_frames.mark(index);
        }
        (frame == -2).then_some(MapCellNotification {
            cell,
            fresh: true,
            clean_fog: false,
        })
    }

    /// Map5673A0 at567856..567870, selected S24=false/S32=true:
    /// skip only when both ground12C bits8/10 and cache140 bits1/2 are set.
    /// Applies the plane's waiting writes first ([`super::Planes`]).
    pub fn map_cell_fully_known(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let Some(vis) = self.by_owner.get_mut(&viewer) else {
            return false;
        };
        let key = vis.visibility_cell(cell, native_cells);
        let (ground, cache) = vis.map_cell_parts(key);
        ground & (GROUND_VISIBLE | GROUND_OPEN) == GROUND_VISIBLE | GROUND_OPEN
            && cache.initialized
            && cache.fog_open
    }

    /// Map567DA0 border tail for each of `cells` in turn: recompute only
    /// ground frame120 through Tactical6D8700. The native dirty138/6DA7D0 is
    /// presentation invalidation; no sight counter, ground bits, fog frame or
    /// discovery callback changes. Full A reconstruction per Fog view
    /// generation uses current knowledge and neighbours, replacing native
    /// dirty138/6DA7D0. The stored frame remains authoritative for later Cell
    /// change/notification decisions. A viewer without a plane gets one,
    /// whose cells read -2 as a missing plane does.
    pub fn refresh_sight_border(
        &mut self,
        viewer: InternedId,
        origin: (u16, u16, i32),
        radius: i32,
        inner: i32,
        ares: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        #[cfg(not(any(test, feature = "test-support", debug_assertions)))]
        if !ares
            && let Some(bounds) = super::sight_border_bounds(origin, radius, inner)
            && self.by_owner.border_is_noop(viewer, bounds, native_cells)
        {
            return;
        }
        let inputs = (origin, radius, inner, ares);
        if self.border_geometry.inputs != Some(inputs) {
            let walk = if ares {
                super::ares_border_into
            } else {
                super::sight_border_into
            };
            self.border_geometry.bounds =
                walk(origin, radius, inner, &mut self.border_geometry.cells);
            self.border_geometry.inputs = Some(inputs);
        }
        let Some(bounds) = self.border_geometry.bounds else {
            return;
        };
        self.by_owner.write(
            viewer,
            (self.width, self.height),
            PlaneWrite::Border { bounds },
            &self.border_geometry.cells,
            native_cells,
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn last_border_cells(&self) -> &[(u16, u16)] {
        &self.border_geometry.cells
    }

    /// Original Display4A9890, via Map653810/Execute16. Unlike4A9CA0 it
    /// does not touch sight/gap counters; unlike4AA050 it initializes both
    /// ground and fog edge channels. Fresh and changed are distinct: the
    /// receiver5865F0 runs only on changed, with the original fresh argument.
    /// Original leaf/frontier execution: tools/spatial_oracle/
    /// trigger_forced_map.{json,meta.json}, Steam gamemd. Its active caller
    /// is Execute16 at6DE3A8 through Map653810.
    /// The separate pending-fog bit40 clears before mapping. First fog
    /// initialization requests CleanFog486BF0 after notification.
    pub fn reveal_forced_map_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let lookup = vis.lookup_map_cell(cell, native_cells);
        let key = lookup.key();
        let before = vis.edge_inputs(key);
        let (ground, old) = vis.map_cell_parts(key);
        let fresh = !(old.initialized && ground & GROUND_VISIBLE != 0);
        vis.set_cell_initialized(key, true);
        let (state, ground, cache) = vis.map_cell_parts_mut(key);
        cache.pending_fog = false;
        *ground |= GROUND_VISIBLE;
        state.open_mapped();
        if let VisibilityCell::Real(index) = key {
            vis.publish_knowledge(index);
        }
        let frames = vis.store_map_cell_frames(lookup, cell, before, native_cells);
        //4A9981..4A9C48 interleaves the two channels for each neighbor.
        // The guarded recursive +90 arms cannot occur: a neighbor without
        // its eligible or open bit returns-2 in6D8700, not another frame.
        for neighbor in cell_neighbors(cell) {
            self.propagate_map_cell_edge(viewer, neighbor, false, native_cells);
            self.propagate_map_cell_edge(viewer, neighbor, true, native_cells);
        }
        if !fresh && old.frames == frames {
            return None;
        }
        let cell = match (key, native_cells) {
            (VisibilityCell::Dummy, Some(cells)) => {
                let coord = cells.coord(NativeCellIdentity::Dummy);
                (coord.0 as u16, coord.1 as u16)
            }
            _ => cell,
        };
        Some(MapCellNotification {
            cell,
            fresh,
            clean_fog: !old.initialized,
        })
    }

    /// Map receiver state: MapCell4A9CA0..4A9DC9's final0/1 leaves, or
    /// Map5673A0's fire4876F0 leaf without cache initialization/notification.
    /// Emit only when4A9D94 calls CellChangeNotify; fresh is its separate
    /// new-knowledge argument, independently of cache-change admission.
    /// Executed cell/cache/channel/Dummy controls:
    /// tools/spatial_oracle/trigger_action_values.{py,json,meta.json}.
    /// First initialization also requests the world owner's CleanFog486BF0.
    pub fn reveal_map_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        final_pass: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
        projection: MapRevealProjection,
    ) -> Option<MapCellNotification> {
        self.by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height))
            .reveal_map_cell(cell, final_pass, native_cells, projection)
    }

    /// [`Self::reveal_map_cell`] with `projection` [`MapRevealProjection::Source`]
    /// for each of `cells` in turn, for a viewer whose notifications no
    /// receiver hears: the plane is looked up once for the whole walk.
    pub fn reveal_source_map_cells(
        &mut self,
        viewer: InternedId,
        cells: &[(u16, u16)],
        final_pass: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        if cells.is_empty() {
            return;
        }
        self.by_owner.write(
            viewer,
            (self.width, self.height),
            PlaneWrite::Reveal { final_pass },
            cells,
            native_cells,
        );
    }

    /// [`OwnerVisibility::map_cell_edge_frame`] on `viewer`'s plane; -2
    /// without one.
    pub fn map_cell_edge_frame(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        fog_channel: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> i8 {
        self.by_owner.get(&viewer).map_or(-2, |vis| {
            vis.map_cell_edge_frame(cell, fog_channel, native_cells)
        })
    }

    /// `DisplayClass::RevealCell @ 0x004AA050` (DisplayClass vtable `+0x9C`)
    /// for `viewer`, on the ground bits (`Cell+0x12C`) and ground edge frame
    /// (`Cell+0x120`) that [`Self::map_cell_edge_frame`] reads. Its Tactical
    /// redraw marks (`0x006DA7D0`) are presentation.
    /// - The cell becomes explored (`0x08`); its frame is recomputed and
    ///   stored, and -1 opens it (`0x10`, `0x004AA05D..0x004AA0B4`).
    /// - Each neighbor in `0x0089F688` order that is not open has its frame
    ///   recomputed (`0x004AA0CA..0x004AA25E`). -1 opens it and stores the
    ///   frames of its own eight neighbors, but not its own; any other
    ///   non-negative frame is stored.
    /// - Its two recursive calls (`0x004AA171`, `0x004AA229`) need a neighbor
    ///   that is neither explored nor open and whose frame is not -2, which
    ///   the ground gate of `0x006D8700` (`0x006D88F4..0x006D890A`) never
    ///   returns.
    ///
    /// No shroud counter, `Cell+0x140` bit or fog frame (`+0x121`) is
    /// written. [`ShroudKnowledge::open`] projects explored ground, as does
    /// `MapClass::IsShrouded @ 0x00586360`, which reads `0x08` alone. A cell
    /// beside an unallocated cell can retain `0x08` without `0x10`; the next
    /// `CellClass::Reveal @ 0x00487630` tests those prior raw bits and completes
    /// `0x18` while retaining pending concealment for the later sweep.
    ///
    /// Returns CellChangeNotify's arguments when the explored bit or the frame
    /// changed (`0x004AA264..0x004AA27C`).
    pub fn reveal_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let center = vis.visibility_cell(cell, native_cells);
        let before = vis.edge_inputs(center);
        let (state, ground, _) = vis.map_cell_parts_mut(center);
        let fresh = *ground & GROUND_VISIBLE == 0;
        *ground |= GROUND_VISIBLE;
        state.open_mapped();
        if let VisibilityCell::Real(index) = center {
            vis.publish_knowledge(index);
        }
        let frame = self.map_cell_edge_frame(viewer, cell, false, native_cells);
        let vis = self.by_owner.get_mut(&viewer).unwrap();
        let (_, ground, cache) = vis.map_cell_parts_mut(center);
        let changed = fresh || frame != cache.frames[0];
        cache.frames[0] = frame;
        if frame == -1 {
            *ground |= GROUND_OPEN;
        }
        vis.note_edge_inputs(center, before);
        for neighbor in cell_neighbors(cell) {
            self.propagate_map_cell_edge(viewer, neighbor, false, native_cells);
        }
        if !changed {
            return None;
        }
        let cell = match (center, native_cells) {
            (VisibilityCell::Dummy, Some(cells)) => {
                let coord = cells.coord(NativeCellIdentity::Dummy);
                (coord.0 as u16, coord.1 as u16)
            }
            _ => cell,
        };
        Some(MapCellNotification {
            cell,
            fresh,
            clean_fog: false,
        })
    }

    /// Shared neighbor-channel responsibility in4A9890 and4AA050. It
    /// preserves native delta order and updates adjacent frames only when
    /// this neighbor becomes fully open; counters and notification remain
    /// with the calling entry. Tactical redraw is presentation-owned.
    pub fn propagate_map_cell_edge(
        &mut self,
        viewer: InternedId,
        neighbor: (u16, u16),
        fog_channel: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let key = self.by_owner[&viewer].visibility_cell(neighbor, native_cells);
        let (ground, cache) = self.by_owner[&viewer].map_cell_parts(key);
        if if fog_channel {
            cache.fog_open
        } else {
            ground & GROUND_OPEN != 0
        } {
            return false;
        }
        let frame = self.map_cell_edge_frame(viewer, neighbor, fog_channel, native_cells);
        if fog_channel && !cache.initialized && frame != -2 {
            return true;
        }
        let vis = self.by_owner.get_mut(&viewer).unwrap();
        let before = vis.edge_inputs(key);
        let (_, ground, cache) = vis.map_cell_parts_mut(key);
        let channel = usize::from(fog_channel);
        if frame == -1 {
            if fog_channel {
                cache.fog_open = true;
            } else {
                *ground |= GROUND_OPEN;
            }
            vis.note_edge_inputs(key, before);
            for next in cell_neighbors(neighbor) {
                let key = self.by_owner[&viewer].visibility_cell(next, native_cells);
                let frame = self.map_cell_edge_frame(viewer, next, fog_channel, native_cells);
                let vis = self.by_owner.get_mut(&viewer).unwrap();
                let before = vis.edge_inputs(key);
                vis.map_cell_parts_mut(key).2.frames[channel] = frame;
                vis.note_edge_inputs(key, before);
            }
        } else if frame >= 0 {
            cache.frames[channel] = frame;
            vis.note_edge_inputs(key, before);
        }
        false
    }

    pub(super) fn is_dummy_ground_unshrouded(&self, viewer: InternedId) -> bool {
        self.by_owner
            .get(&viewer)
            .is_some_and(|vis| vis.dummy_visibility.ground & GROUND_VISIBLE != 0)
    }
}

/// What `Map578100`'s walk takes from [`EdgeCells`]: the sweep's list
/// (`refresh` false) or the ground-frame refresh's.
impl FogState {
    /// Take what `viewer`'s next sweep, or with `refresh` its refresh, must
    /// visit on a walk over `terrain_size` storage, until
    /// [`Self::finish_edge_walk`]. `None` when it must visit every cell: the
    /// lists are incomplete, a walk that holds taken cells is under way, or
    /// this grid does not cover the storage, so a real cell can read the
    /// Dummy's knowledge.
    pub fn take_edge_cells(
        &mut self,
        viewer: InternedId,
        refresh: bool,
        terrain_size: (u16, u16),
    ) -> Option<ListedEdgeCells> {
        let width = self.width;
        let covers = terrain_size.0 <= self.width && terrain_size.1 <= self.height;
        let Some(vis) = self.by_owner.get_mut(&viewer) else {
            // Without a map plane neither pass reads or writes anything.
            return Some(ListedEdgeCells::default());
        };
        let edges = &mut vis.edge_cells;
        let listed = if refresh {
            std::mem::take(&mut edges.changed)
        } else {
            std::mem::take(&mut edges.pending)
        };
        let beside_dummy = refresh && std::mem::take(&mut edges.dummy_changed);
        let nested = edges.walking > 0;
        edges.walking += 1;
        if !edges.complete || !covers || nested {
            return None;
        }
        Some(ListedEdgeCells {
            cells: cells_of(&listed, width),
            beside_dummy,
        })
    }

    /// End the walk [`Self::take_edge_cells`] began.
    pub fn finish_edge_walk(&mut self, viewer: InternedId) {
        // A plane its callbacks created took nothing.
        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            vis.edge_cells.walking = vis.edge_cells.walking.saturating_sub(1);
        }
    }

    /// How many cells that pass's list holds now: a mark for
    /// [`Self::edge_cells_since`].
    pub fn edge_cells_listed(&self, viewer: InternedId, refresh: bool) -> usize {
        self.by_owner.get(&viewer).map_or(0, |vis| {
            if refresh {
                vis.edge_cells.changed.len()
            } else {
                vis.edge_cells.pending.len()
            }
        })
    }

    /// The cells that pass's list gained after `mark`, and for the refresh
    /// whether the Dummy's ground bits changed since the take.
    pub fn edge_cells_since(
        &self,
        viewer: InternedId,
        refresh: bool,
        mark: usize,
    ) -> ListedEdgeCells {
        let Some(vis) = self.by_owner.get(&viewer) else {
            return ListedEdgeCells::default();
        };
        let edges = &vis.edge_cells;
        let list = if refresh {
            &edges.changed
        } else {
            &edges.pending
        };
        ListedEdgeCells {
            cells: cells_of(list.get(mark..).unwrap_or_default(), self.width),
            beside_dummy: refresh && edges.dummy_changed,
        }
    }

    /// List `cells` for that pass of `viewer`'s next update.
    pub fn relist_edge_cells(
        &mut self,
        viewer: InternedId,
        refresh: bool,
        cells: impl IntoIterator<Item = (u16, u16)>,
    ) {
        let Some(vis) = self.by_owner.get_mut(&viewer) else {
            return;
        };
        for (x, y) in cells {
            if let Some(index) = vis.index(x, y) {
                let edges = &mut vis.edge_cells;
                if refresh {
                    edges.changed.push(index as u32);
                } else {
                    edges.pending.push(index as u32);
                }
            }
        }
    }

    /// Drop `viewer`'s lists for an update that visits every cell without
    /// them; the next listed update visits every cell too.
    pub fn untrack_edge_cells(&mut self, viewer: InternedId) {
        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            vis.edge_cells = EdgeCells::default();
        }
    }

    /// Mark `viewer`'s lists complete: its update just visited every cell.
    pub fn complete_edge_cells(&mut self, viewer: InternedId) {
        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            vis.edge_cells.complete = true;
        }
    }

    /// Whether `cell`'s ground frame reads its neighbours, the gate of
    /// [`Self::map_cell_edge_frame`] that decides its neighbour lookups.
    pub fn ground_frame_reads_neighbors(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        self.by_owner.get(&viewer).is_some_and(|vis| {
            let (ground, cache) = vis.map_cell_parts(vis.visibility_cell(cell, native_cells));
            edge_frame_gates(ground, cache, false).1
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FogState {
    /// Panics unless `viewer`'s lists, when complete, cover `cell` as
    /// [`EdgeCells`] promises. `beside_dummy`: the cell has an unallocated
    /// neighbour. `cells` must not stamp the canonical Dummy.
    pub fn assert_edge_cell_tracked(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        beside_dummy: bool,
        cells: &NativeCellQuery<'_>,
    ) {
        let Some(vis) = self.by_owner.get(&viewer) else {
            return;
        };
        let VisibilityCell::Real(index) = vis.visibility_cell(cell, Some(cells)) else {
            return;
        };
        let edges = &vis.edge_cells;
        if !edges.complete {
            return;
        }
        assert!(
            !vis.shroud_knowledge[index].pending() || edges.pending.contains(&(index as u32)),
            "{cell:?}: unlisted pending cell"
        );
        if self.map_cell_edge_frame(viewer, cell, false, Some(cells))
            == vis.map_cell_edge_cache[index].frames[0]
        {
            return;
        }
        let listed = std::iter::once((0, 0))
            .chain(ROW_NEIGHBORS)
            .any(|(dx, dy)| {
                let (x, y) = (
                    (cell.0 as i16).wrapping_add(dx) as u16,
                    (cell.1 as i16).wrapping_add(dy) as u16,
                );
                vis.index(x, y)
                    .is_some_and(|index| edges.changed.contains(&(index as u32)))
            });
        assert!(
            listed || beside_dummy && edges.dummy_changed,
            "{cell:?}: unlisted stale ground frame"
        );
    }
}

/// The cells at `indices` of a grid `width` wide.
fn cells_of(indices: &[u32], width: u16) -> Vec<(u16, u16)> {
    let width = u32::from(width);
    indices
        .iter()
        .map(|&index| ((index % width) as u16, (index / width) as u16))
        .collect()
}

/// The eight cells around `cell` in `0x0089F688` order, with the native signed
/// WORD adds.
fn cell_neighbors(cell: (u16, u16)) -> impl Iterator<Item = (u16, u16)> {
    crate::util::direction::DIRECTION_DELTAS
        .into_iter()
        .map(move |(dx, dy)| {
            (
                (cell.0 as i16).wrapping_add(dx as i16) as u16,
                (cell.1 as i16).wrapping_add(dy as i16) as u16,
            )
        })
}

/// Shroud edge frame lookup table.
///
/// Indexed by 8-bit neighbor bitmask (see `FogState::shroud_edge_mask_8bit`).
/// Values: 0xFF = no edge needed, 0xFE = fully surrounded, 0-46 = frame index.
#[rustfmt::skip]
pub const SHROUD_EDGE_LUT: [u8; 256] = [
    // 0x00–0x0F
    0xFF, 0x21, 0x02, 0x02, 0x22, 0x25, 0x02, 0x02,
    0x04, 0x1A, 0x06, 0x06, 0x04, 0x1A, 0x06, 0x06,
    // 0x10–0x1F
    0x23, 0x2D, 0x11, 0x11, 0x26, 0x29, 0x11, 0x11,
    0x04, 0x1A, 0x06, 0x06, 0x04, 0x1A, 0x06, 0x06,
    // 0x20–0x2F
    0x08, 0x15, 0x0A, 0x0A, 0x1B, 0x1F, 0x0A, 0x0A,
    0x0C, 0x17, 0x0E, 0x0E, 0x0C, 0x17, 0x0E, 0x0E,
    // 0x30–0x3F
    0x08, 0x15, 0x0A, 0x0A, 0x1B, 0x1F, 0x0A, 0x0A,
    0x0C, 0x17, 0x0E, 0x0E, 0x0C, 0x17, 0x0E, 0x0E,
    // 0x40–0x4F
    0x20, 0x24, 0x19, 0x19, 0x2C, 0x28, 0x19, 0x19,
    0x13, 0x1E, 0x14, 0x14, 0x13, 0x1E, 0x14, 0x14,
    // 0x50–0x5F
    0x27, 0x2B, 0x1D, 0x1D, 0x2A, 0x2E, 0x1D, 0x1D,
    0x13, 0x1E, 0x14, 0x14, 0x13, 0x1E, 0x14, 0x14,
    // 0x60–0x6F
    0x08, 0x15, 0x0A, 0x0A, 0x1B, 0x1F, 0x0A, 0x0A,
    0x0C, 0x17, 0x0E, 0x0E, 0x0C, 0x17, 0x0E, 0x0E,
    // 0x70–0x7F
    0x08, 0x15, 0x0A, 0x0A, 0x1B, 0x1F, 0x0A, 0x0A,
    0x0C, 0x17, 0x0E, 0x0E, 0x0C, 0x17, 0x0E, 0x0E,
    // 0x80–0x8F
    0x01, 0x01, 0x03, 0x03, 0x10, 0x10, 0x03, 0x03,
    0x05, 0x05, 0x07, 0x07, 0x05, 0x05, 0x07, 0x07,
    // 0x90–0x9F
    0x18, 0x18, 0x12, 0x12, 0x1C, 0x1C, 0x12, 0x12,
    0x05, 0x05, 0x07, 0x07, 0x05, 0x05, 0x07, 0x07,
    // 0xA0–0xAF
    0x09, 0x09, 0x0B, 0x0B, 0x16, 0x16, 0x0B, 0x0B,
    0x0D, 0x0D, 0xFE, 0xFE, 0x0D, 0x0D, 0xFE, 0xFE,
    // 0xB0–0xBF
    0x09, 0x09, 0x0B, 0x0B, 0x16, 0x16, 0x0B, 0x0B,
    0x0D, 0x0D, 0xFE, 0xFE, 0x0D, 0x0D, 0xFE, 0xFE,
    // 0xC0–0xCF
    0x01, 0x01, 0x03, 0x03, 0x10, 0x10, 0x03, 0x03,
    0x05, 0x05, 0x07, 0x07, 0x05, 0x05, 0x07, 0x07,
    // 0xD0–0xDF
    0x18, 0x18, 0x12, 0x12, 0x1C, 0x1C, 0x12, 0x12,
    0x05, 0x05, 0x07, 0x07, 0x05, 0x05, 0x07, 0x07,
    // 0xE0–0xEF
    0x09, 0x09, 0x0B, 0x0B, 0x16, 0x16, 0x0B, 0x0B,
    0x0D, 0x0D, 0xFE, 0xFE, 0x0D, 0x0D, 0xFE, 0xFE,
    // 0xF0–0xFF
    0x09, 0x09, 0x0B, 0x0B, 0x16, 0x16, 0x0B, 0x0B,
    0x0D, 0x0D, 0xFE, 0xFE, 0x0D, 0x0D, 0xFE, 0xFE,
];

#[cfg(all(test, tests_sim_world))]
mod pending_fog_sweep_tests {
    use super::FogState;
    use crate::sim::intern::{InternedId, StringInterner};
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    fn viewer_cache_hash(fog: &FogState, viewer: InternedId) -> u64 {
        let mut hasher = DefaultHasher::new();
        if let Some(vis) = fog.by_owner().get(&viewer) {
            vis.map_cell_edge_cache.hash(&mut hasher);
            vis.dummy_visibility.hash(&mut hasher);
        }
        hasher.finish()
    }

    #[test]
    fn viewer_scoped_pending_fog_sweeps_match_per_cell_calls() {
        let mut interner = StringInterner::new();
        let viewer = interner.intern("HouseA");
        let missing_viewer = interner.intern("HouseB");

        let mut single = FogState::new(6, 6);
        let cells = [(1, 1), (2, 2), (3, 3), (4, 4)];
        for &(x, y) in &[(1, 1), (2, 2), (3, 3)] {
            single.begin_fog_regrowth_cell(viewer, (x, y), None);
            let vis = single
                .by_owner_mut_for_test()
                .get_mut(&viewer)
                .expect("viewer plane");
            let key = vis.visibility_cell((x, y), None);
            vis.set_cell_initialized(key, true);
            vis.map_cell_parts_mut(key).2.fog_open = (x, y) == (2, 2);
        }
        let mut batched = single.clone();

        for &cell in &cells {
            single.mark_pending_fog_cells(viewer, std::iter::once(cell), None);
        }
        batched.mark_pending_fog_cells(viewer, cells, None);
        assert_eq!(
            viewer_cache_hash(&batched, viewer),
            viewer_cache_hash(&single, viewer)
        );

        // Empty walk must not allocate a plane for an absent viewer.
        batched.mark_pending_fog_cells(missing_viewer, std::iter::empty(), None);
        assert!(!batched.by_owner().contains_key(&missing_viewer));
        assert!(
            batched
                .take_pending_fog_cells(missing_viewer, cells, None)
                .is_empty()
        );

        let mut single_taken = Vec::new();
        for &cell in &cells {
            single_taken.extend(single.take_pending_fog_cells(viewer, std::iter::once(cell), None));
        }
        let batched_taken = batched.take_pending_fog_cells(viewer, cells, None);
        assert_eq!(batched_taken, vec![(1, 1), (3, 3)]);
        assert_eq!(batched_taken, single_taken);
        assert_eq!(
            viewer_cache_hash(&batched, viewer),
            viewer_cache_hash(&single, viewer)
        );
    }
}
