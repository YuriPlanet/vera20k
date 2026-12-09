//! A map keyed by native cell coordinates, dense over gamemd's cell array.

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, Serializer};

/// Initial dense side length; grows by powers of two on demand up to [`SIDE`].
const INITIAL_SIDE: usize = 64;
/// Cells per side of gamemd's fixed cell array, the largest retail side.
const RETAIL_SIDE: usize = crate::map::cell_index::CELL_ROW_STRIDE as usize;
/// Cells per side of the largest cell array a map can select.
const SIDE: usize = crate::map::cell_index::MAX_CELL_SIDE as usize;
// Every dense side is a power of two (64..=1024), so coordinates map to flat
// slots with a single shift+or and decode back with a shift and mask.
const _: () = assert!(
    INITIAL_SIDE.is_power_of_two()
        && RETAIL_SIDE.is_power_of_two()
        && SIDE.is_power_of_two()
        && INITIAL_SIDE <= RETAIL_SIDE
        && RETAIL_SIDE <= SIDE
        && (INITIAL_SIDE * INITIAL_SIDE).is_multiple_of(64)
);

/// A `BTreeMap<(u16, u16), V>` with O(1) lookups: each native cell has a
/// dense slot in one flat array.
///
/// It keeps the sorted map's observable behavior: iteration visits keys in
/// ascending `(x, y)` order, and equality, `Debug` and serde see the same
/// entries (serde writes the same map, so saves stay byte-identical). Slots
/// are x-major (`(x << side_shift) | y`), so key order is storage order, and a
/// bitset of filled slots lets iteration skip empty runs. Dense storage stays
/// unallocated until the first dense insert and grows by powers of two from
/// `64` up to `1024`, so small fixtures and 256-cell retail battles keep a
/// tight L2 footprint with zero strip indirection. Keys outside the largest
/// array, which no real cell produces, keep a sorted map of their own.
pub(crate) struct CellMap<V> {
    own: Cells<V>,
    mark: crate::util::synced::SyncMark,
}

/// A map's cells, and what changed in them since the presentation's last sync.
#[derive(Clone)]
struct Cells<V> {
    /// Dense cells per side: power of two in `INITIAL_SIDE..=SIDE`.
    side: usize,
    /// `log2(side)`, cached so lookups never call `trailing_zeros`.
    side_shift: u8,
    /// Flat x-major cell storage (`side * side` entries), empty until the
    /// first dense insert.
    slots: Vec<Option<V>>,
    /// One bit per slot, set while the slot holds a value.
    filled: Vec<u64>,
    filled_count: usize,
    outside: BTreeMap<(u16, u16), V>,
    /// One bit per dense slot written since the last sync, so a sync that a
    /// moving crowd dirties still copies only the cells that changed. Empty
    /// until dense storage is written.
    changed_cells: Vec<u64>,
    /// The layout or `outside` changed since the last sync.
    reshaped: bool,
}

impl<V> Default for CellMap<V> {
    fn default() -> Self {
        Self {
            own: Cells::default(),
            mark: crate::util::synced::SyncMark::new(),
        }
    }
}

impl<V> Default for Cells<V> {
    fn default() -> Self {
        Self {
            side: INITIAL_SIDE,
            side_shift: INITIAL_SIDE.trailing_zeros() as u8,
            slots: Vec::new(),
            filled: Vec::new(),
            filled_count: 0,
            outside: BTreeMap::new(),
            changed_cells: Vec::new(),
            reshaped: true,
        }
    }
}

impl<V: Clone> Clone for CellMap<V> {
    fn clone(&self) -> Self {
        Self {
            own: self.own.clone(),
            mark: self.mark.clone(),
        }
    }
}

/// Mark `slot` written since the last sync, in a dense map of `side` slots per
/// strip.
#[inline]
fn note_slot(changed_cells: &mut Vec<u64>, side: usize, slot: usize) {
    let words = side * side / 64;
    if changed_cells.len() < words {
        changed_cells.resize(words, 0);
    }
    changed_cells[slot / 64] |= 1 << (slot % 64);
}

/// A cell value the presentation copy can bring up to date in place.
///
/// [`CellMap::sync_into`] copies only the cells a write reached; for a value
/// that owns a `Vec` (the occupancy lists) an ordinary `clone_from` would drop
/// and reallocate the destination's storage on every sync. This lets the value
/// reuse it instead.
pub(crate) trait CellValue: Clone {
    fn copy_cell_from(&mut self, source: &Self);
}

impl CellValue for u32 {
    #[inline]
    fn copy_cell_from(&mut self, source: &Self) {
        *self = *source;
    }
}

impl CellValue for u64 {
    #[inline]
    fn copy_cell_from(&mut self, source: &Self) {
        *self = *source;
    }
}

/// Whether `key` lies in the largest dense array rather than `outside`.
fn is_dense((x, y): (u16, u16)) -> bool {
    usize::from(x) < SIDE && usize::from(y) < SIDE
}

/// Merge two key-ordered entry streams into one.
fn merge_by_key<T>(
    inside: impl Iterator<Item = ((u16, u16), T)>,
    outside: impl Iterator<Item = ((u16, u16), T)>,
) -> impl Iterator<Item = ((u16, u16), T)> {
    let mut inside = inside.peekable();
    let mut outside = outside.peekable();
    std::iter::from_fn(move || match (inside.peek(), outside.peek()) {
        (Some((a, _)), Some((b, _))) if b < a => outside.next(),
        (Some(_), _) => inside.next(),
        (None, _) => outside.next(),
    })
}

impl<V: Clone> CellMap<V> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.own.len()
    }
}

impl<V: Clone + CellValue> CellMap<V> {
    /// Bring `mirror`, the presentation copy, up to this map: the cells
    /// written since the last sync into it, or all of it when it is another
    /// copy or the layout changed.
    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let (cells, copy) = (&mut self.own, &mut mirror.own);
        let full = cells.reshaped || !self.mark.knows(&mirror.mark);
        if full {
            copy.side = cells.side;
            copy.side_shift = cells.side_shift;
            copy.slots.clone_from(&cells.slots);
            copy.outside.clone_from(&cells.outside);
        } else if !cells.slots.is_empty() {
            for (word, bits) in cells.changed_cells.iter().enumerate() {
                let mut bits = *bits;
                while bits != 0 {
                    let slot = word * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    match (&mut copy.slots[slot], &cells.slots[slot]) {
                        (Some(target), Some(source)) => target.copy_cell_from(source),
                        (target, source) => *target = source.clone(),
                    }
                }
            }
        }
        copy.filled.clone_from(&cells.filled);
        copy.filled_count = cells.filled_count;
        cells.changed_cells.iter_mut().for_each(|word| *word = 0);
        cells.reshaped = false;
        self.mark.synced(&mirror.mark);
    }
}

impl<V: Clone> CellMap<V> {
    #[inline]
    pub(crate) fn get(&self, key: &(u16, u16)) -> Option<&V> {
        self.own.get(key)
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, key: &(u16, u16)) -> Option<&mut V> {
        self.own.get_mut(key)
    }

    /// The value at `key`, inserting `make()` first when the cell is empty.
    #[inline]
    pub(crate) fn get_or_insert_with(
        &mut self,
        key: (u16, u16),
        make: impl FnOnce() -> V,
    ) -> &mut V {
        self.own.get_or_insert_with(key, make)
    }

    #[inline]
    pub(crate) fn insert(&mut self, key: (u16, u16), value: V) -> Option<V> {
        self.own.insert(key, value)
    }

    #[inline]
    pub(crate) fn remove(&mut self, key: &(u16, u16)) -> Option<V> {
        self.own.remove(key)
    }

    /// Entries in ascending `(x, y)` order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = ((u16, u16), &V)> + '_ {
        self.own.iter()
    }

    /// Mutable entries in ascending `(x, y)` order.
    fn iter_mut(&mut self) -> impl Iterator<Item = ((u16, u16), &mut V)> + '_ {
        self.own.iter_mut()
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> + '_ {
        self.iter().map(|(_, value)| value)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> + '_ {
        self.iter_mut().map(|(_, value)| value)
    }

    /// Visit every occupied entry mutably to refresh derived transient hints
    /// (such as cached `EntitySlot`s) without marking cells changed for
    /// presentation sync.
    pub(crate) fn for_each_value_mut_transient(&mut self, mut visit: impl FnMut(&mut V)) {
        for (word, &bits) in self.own.filled.iter().enumerate() {
            if bits == 0 {
                continue;
            }
            let base = word * 64;
            for bit in SetBits(bits) {
                if let Some(value) = self.own.slots[base + bit].as_mut() {
                    visit(value);
                }
            }
        }
        for value in self.own.outside.values_mut() {
            visit(value);
        }
    }

    /// Expose the dense L1-resident occupancy bitset `(side, side_shift, filled)`
    /// when every entry lives in the dense x-major array (`outside` is empty).
    #[inline]
    pub(crate) fn dense_filled(&self) -> Option<(usize, u8, &[u64])> {
        (self.own.outside.is_empty() && !self.own.filled.is_empty())
            .then_some((self.own.side, self.own.side_shift, &self.own.filled))
    }

    /// Read a dense slot `(x << side_shift) | y` whose bit in `dense_filled()`
    /// was already tested nonzero.
    #[inline]
    pub(crate) fn get_dense_slot(&self, slot: usize) -> Option<&V> {
        self.own.slots.get(slot)?.as_ref()
    }
}

impl<V: Clone> Cells<V> {
    #[inline]
    fn len(&self) -> usize {
        self.filled_count + self.outside.len()
    }

    /// The dense slot of `key`; `None` when it lies outside the current side.
    #[inline]
    fn slot_of(&self, (x, y): (u16, u16)) -> Option<usize> {
        let (x, y) = (usize::from(x), usize::from(y));
        ((x | y) < self.side).then_some((x << self.side_shift) | y)
    }

    #[inline]
    fn key_of(&self, slot: usize) -> (u16, u16) {
        (
            (slot >> self.side_shift) as u16,
            (slot & (self.side - 1)) as u16,
        )
    }

    /// Relay the dense storage out to the smallest power-of-two side covering
    /// `needed_coord` (up to [`SIDE`]).
    #[cold]
    fn grow(&mut self, needed_coord: usize) {
        let new_side = (needed_coord + 1)
            .next_power_of_two()
            .max(INITIAL_SIDE)
            .min(SIDE);
        debug_assert!(new_side > self.side && new_side <= SIDE && new_side.is_power_of_two());
        let new_shift = new_side.trailing_zeros() as u8;
        self.reshaped = true;
        self.changed_cells.clear();
        if self.slots.is_empty() {
            self.side = new_side;
            self.side_shift = new_shift;
            return;
        }
        let old_side = std::mem::replace(&mut self.side, new_side);
        let old_shift = std::mem::replace(&mut self.side_shift, new_shift);
        let old_mask = old_side - 1;
        let mut old_slots = std::mem::replace(&mut self.slots, vec![None; new_side * new_side]);
        let old_filled = std::mem::replace(&mut self.filled, vec![0; new_side * new_side / 64]);
        for (word, mut bits) in old_filled.into_iter().enumerate() {
            while bits != 0 {
                let old_slot = word * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let x = old_slot >> old_shift;
                let y = old_slot & old_mask;
                let new_slot = (x << new_shift) | y;
                self.slots[new_slot] = old_slots[old_slot].take();
                self.filled[new_slot / 64] |= 1 << (new_slot % 64);
            }
        }
    }

    #[inline]
    fn ensure_dense_slot(&mut self, key: (u16, u16)) -> usize {
        let (x, y) = (usize::from(key.0), usize::from(key.1));
        if (x | y) >= self.side {
            self.grow(x.max(y));
        }
        if self.slots.is_empty() {
            let total = self.side * self.side;
            self.slots = vec![None; total];
            self.filled = vec![0; total / 64];
            self.changed_cells.clear();
            self.reshaped = true;
        }
        (x << self.side_shift) | y
    }

    #[inline]
    fn get(&self, key: &(u16, u16)) -> Option<&V> {
        let (x, y) = (usize::from(key.0), usize::from(key.1));
        if (x | y) < self.side {
            let slot = (x << self.side_shift) | y;
            if self
                .filled
                .get(slot >> 6)
                .is_none_or(|&word| word & (1u64 << (slot & 63)) == 0)
            {
                return None;
            }
            return self.slots.get(slot)?.as_ref();
        }
        if (x | y) < SIDE {
            return None;
        }
        self.outside.get(key)
    }

    #[inline]
    fn get_mut(&mut self, key: &(u16, u16)) -> Option<&mut V> {
        let (x, y) = (usize::from(key.0), usize::from(key.1));
        if (x | y) < self.side {
            let slot = (x << self.side_shift) | y;
            if self
                .filled
                .get(slot >> 6)
                .is_none_or(|&word| word & (1u64 << (slot & 63)) == 0)
            {
                return None;
            }
            let value = self.slots.get_mut(slot)?.as_mut()?;
            note_slot(&mut self.changed_cells, self.side, slot);
            return Some(value);
        }
        if (x | y) < SIDE {
            return None;
        }
        if let Some(value) = self.outside.get_mut(key) {
            self.reshaped = true;
            Some(value)
        } else {
            None
        }
    }

    #[inline]
    fn get_or_insert_with(&mut self, key: (u16, u16), make: impl FnOnce() -> V) -> &mut V {
        if !is_dense(key) {
            self.reshaped = true;
            return self.outside.entry(key).or_insert_with(make);
        }
        let slot = self.ensure_dense_slot(key);
        note_slot(&mut self.changed_cells, self.side, slot);
        let value = &mut self.slots[slot];
        let was_filled = value.is_some();
        let value = value.get_or_insert_with(make);
        if !was_filled {
            self.filled[slot / 64] |= 1 << (slot % 64);
            self.filled_count += 1;
        }
        value
    }

    #[inline]
    fn insert(&mut self, key: (u16, u16), value: V) -> Option<V> {
        if !is_dense(key) {
            self.reshaped = true;
            return self.outside.insert(key, value);
        }
        let slot = self.ensure_dense_slot(key);
        note_slot(&mut self.changed_cells, self.side, slot);
        let previous = self.slots[slot].replace(value);
        if previous.is_none() {
            self.filled[slot / 64] |= 1 << (slot % 64);
            self.filled_count += 1;
        }
        previous
    }

    #[inline]
    fn remove(&mut self, key: &(u16, u16)) -> Option<V> {
        let Some(slot) = self.slot_of(*key) else {
            return if is_dense(*key) {
                None
            } else {
                self.reshaped = true;
                self.outside.remove(key)
            };
        };
        let value = self.slots.get_mut(slot)?.take()?;
        note_slot(&mut self.changed_cells, self.side, slot);
        self.filled[slot / 64] &= !(1 << (slot % 64));
        self.filled_count -= 1;
        Some(value)
    }

    fn iter(&self) -> impl Iterator<Item = ((u16, u16), &V)> + '_ {
        let inside = self
            .filled
            .iter()
            .enumerate()
            .flat_map(|(word, &bits)| SetBits(bits).map(move |bit| word * 64 + bit))
            .map(|slot| {
                let value = self.slots[slot].as_ref();
                (self.key_of(slot), value.expect("filled slot"))
            });
        merge_by_key(
            inside,
            self.outside.iter().map(|(&key, value)| (key, value)),
        )
    }

    /// Mutable entries in ascending `(x, y)` order.
    fn iter_mut(&mut self) -> impl Iterator<Item = ((u16, u16), &mut V)> + '_ {
        let (side, side_shift) = (self.side, self.side_shift);
        self.reshaped = true;
        let inside = self
            .slots
            .chunks_exact_mut(64)
            .zip(self.filled.iter().copied())
            .enumerate()
            .filter(|&(_, (_, bits))| bits != 0)
            .flat_map(move |(word, (chunk, _))| {
                let base = word * 64;
                chunk.iter_mut().enumerate().filter_map(move |(bit, value)| {
                    let slot = base + bit;
                    let key = ((slot >> side_shift) as u16, (slot & (side - 1)) as u16);
                    value.as_mut().map(|value| (key, value))
                })
            });
        merge_by_key(
            inside,
            self.outside.iter_mut().map(|(&key, value)| (key, value)),
        )
    }
}

/// Positions of the set bits of a word, lowest first.
struct SetBits(u64);

impl Iterator for SetBits {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        (self.0 != 0).then(|| {
            let bit = self.0.trailing_zeros() as usize;
            self.0 &= self.0 - 1;
            bit
        })
    }
}

impl<V: Clone + PartialEq> PartialEq for CellMap<V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl<V: Clone + Eq> Eq for CellMap<V> {}

impl<V: Clone + fmt::Debug> fmt::Debug for CellMap<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<V: Clone + Serialize> Serialize for CellMap<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (key, value) in self.iter() {
            map.serialize_entry(&key, value)?;
        }
        map.end()
    }
}

impl<'de, V: Clone + Deserialize<'de>> Deserialize<'de> for CellMap<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CellMapVisitor<V>(PhantomData<V>);

        impl<'de, V: Clone + Deserialize<'de>> Visitor<'de> for CellMapVisitor<V> {
            type Value = CellMap<V>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map from cell coordinates")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut map = CellMap::new();
                while let Some((key, value)) = access.next_entry::<(u16, u16), V>()? {
                    map.insert(key, value);
                }
                Ok(map)
            }
        }

        deserializer.deserialize_map(CellMapVisitor(PhantomData))
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::CellMap;
    use std::collections::BTreeMap;

    /// One coordinate: the array's first and last index, the first index
    /// outside it, the largest key, a run across the first strip boundary
    /// (x = 8) and runs across the retail side, where an extended key grows
    /// the map, and across the largest array's edge.
    fn coordinate(n: u64) -> u16 {
        match n % 7 {
            0 => 0,
            1 => (super::SIDE - 1) as u16,
            2 => super::SIDE as u16,
            3 => u16::MAX,
            4 => (n / 7 % 16) as u16,
            5 => (super::RETAIL_SIDE as u16 - 12) + (n / 7 % 24) as u16,
            _ => (super::SIDE as u16 - 12) + (n / 7 % 24) as u16,
        }
    }

    #[test]
    fn behaves_like_a_sorted_map() {
        let mut cells: CellMap<u32> = CellMap::new();
        let mut sorted: BTreeMap<(u16, u16), u32> = BTreeMap::new();
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut removed = 0;
        for step in 0..20_000u32 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            // The operation and the two coordinates read disjoint bits.
            let at = (
                coordinate((state >> 8) & 0xffff),
                coordinate((state >> 24) & 0xffff),
            );
            match state % 4 {
                0 => assert_eq!(cells.insert(at, step), sorted.insert(at, step)),
                1 => {
                    let gone = cells.remove(&at);
                    assert_eq!(gone, sorted.remove(&at));
                    removed += usize::from(gone.is_some());
                }
                2 => {
                    *cells.get_or_insert_with(at, || 7) += 1;
                    *sorted.entry(at).or_insert(7) += 1;
                }
                _ => {
                    if let Some(value) = cells.get_mut(&at) {
                        *value += 2;
                    }
                    if let Some(value) = sorted.get_mut(&at) {
                        *value += 2;
                    }
                }
            }
            assert_eq!(cells.get(&at), sorted.get(&at));
            assert_eq!(cells.len(), sorted.len());
        }
        assert!(removed > 1000, "only {removed} removals found an entry");
        assert!(
            cells
                .iter()
                .map(|(key, &value)| (key, value))
                .eq(sorted.clone())
        );
        for value in cells.values_mut() {
            *value ^= 1;
        }
        for value in sorted.values_mut() {
            *value ^= 1;
        }
        assert!(
            cells
                .iter_mut()
                .map(|(key, value)| (key, *value))
                .eq(sorted.clone())
        );
        assert_eq!(format!("{cells:?}"), format!("{sorted:?}"));

        // Emptied by removals, the map is indistinguishable from a new one.
        for key in sorted.keys() {
            cells.remove(key);
        }
        assert!(cells == CellMap::new());
        assert_eq!(cells.len(), 0);
        assert_eq!(format!("{cells:?}"), "{}");
        assert_eq!(
            crate::util::save_codec::serialize(&cells).unwrap(),
            crate::util::save_codec::serialize(&BTreeMap::<(u16, u16), u32>::new()).unwrap()
        );
    }

    #[test]
    fn sync_brings_a_mirror_up_to_the_cells_written_since_its_last_copy() {
        let mut source: CellMap<u32> = CellMap::new();
        let mut mirror: CellMap<u32> = CellMap::new();
        assert!(source.get_mut(&(3, 4)).is_none());
        assert!(source.remove(&(3, 4)).is_none());
        assert!(source.own.changed_cells.is_empty());
        source.insert((3, 4), 1);
        source.sync_into(&mut mirror);
        assert_eq!(mirror.get(&(3, 4)), Some(&1));

        // One cell in a strip the mirror already holds, one in a strip it
        // has never allocated.
        source.insert((3, 5), 2);
        source.insert((200, 6), 3);
        source.sync_into(&mut mirror);
        assert_eq!(mirror.get(&(3, 4)), Some(&1));
        assert_eq!(mirror.get(&(3, 5)), Some(&2));
        assert_eq!(mirror.get(&(200, 6)), Some(&3));

        // An emptied cell clears in the mirror beside the cells it keeps.
        source.remove(&(3, 5));
        source.sync_into(&mut mirror);
        assert_eq!(mirror.get(&(3, 4)), Some(&1));
        assert_eq!(mirror.get(&(3, 5)), None);
        assert_eq!(mirror.get(&(200, 6)), Some(&3));

        // Empty-to-empty sync followed by first dense allocation and an
        // in-place `outside` mutation both replicate cleanly into `mirror`.
        let mut empty_src: CellMap<u32> = CellMap::new();
        let mut empty_dst: CellMap<u32> = CellMap::new();
        empty_src.sync_into(&mut empty_dst);
        empty_src.insert((12, 13), 42);
        empty_src.sync_into(&mut empty_dst);
        assert_eq!(empty_dst.get(&(12, 13)), Some(&42));

        let far = (u16::MAX, 1);
        empty_src.insert(far, 7);
        empty_src.sync_into(&mut empty_dst);
        assert_eq!(empty_dst.get(&far), Some(&7));
        *empty_src.get_mut(&far).unwrap() = 99;
        empty_src.sync_into(&mut empty_dst);
        assert_eq!(empty_dst.get(&far), Some(&99));
    }

    #[test]
    fn retail_keys_keep_the_retail_side_until_an_extended_key_arrives() {
        let mut cells: CellMap<u32> = CellMap::new();
        cells.insert((10, 12), 10);
        assert_eq!(cells.own.side, super::INITIAL_SIDE);
        cells.insert((200, 100), 20);
        assert_eq!(cells.own.side, 256);
        cells.insert((511, 3), 1);
        cells.insert((2, 511), 2);
        cells.insert((u16::MAX, 0), 3);
        assert_eq!(cells.own.side, super::RETAIL_SIDE);

        cells.insert((600, 1), 4);
        assert_eq!(cells.own.side, super::SIDE);
        assert_eq!(
            cells
                .iter()
                .map(|(key, &value)| (key, value))
                .collect::<Vec<_>>(),
            [
                ((2, 511), 2),
                ((10, 12), 10),
                ((200, 100), 20),
                ((511, 3), 1),
                ((600, 1), 4),
                ((u16::MAX, 0), 3)
            ]
        );
    }

    #[test]
    fn saves_the_same_bytes_as_a_sorted_map() {
        let entries = [
            ((3, 4), 1u64),
            ((511, 0), 2),
            ((0, 600), 3),
            ((700, 2), 4),
            ((3, 3), 5),
        ];
        let cells: CellMap<u64> =
            entries
                .iter()
                .copied()
                .fold(CellMap::new(), |mut map, (k, v)| {
                    map.insert(k, v);
                    map
                });
        let sorted: BTreeMap<(u16, u16), u64> = entries.into_iter().collect();
        let bytes = crate::util::save_codec::serialize(&cells).unwrap();
        assert_eq!(bytes, crate::util::save_codec::serialize(&sorted).unwrap());
        let restored: CellMap<u64> = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored, cells);
    }
}
