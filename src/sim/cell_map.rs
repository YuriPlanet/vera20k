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

/// Values are contiguous and x-major. The same bits control membership,
/// ordered walks and empty-region skips during target searches. A clear
/// bit leaves an unused default value in the slot. Outside keys still
/// merge in coordinate order for saves and checksums.
#[derive(Clone)]
pub struct CellMap<V> {
    side: usize,
    side_shift: u8,
    slots: Vec<V>,
    filled: Vec<u64>,
    filled_count: usize,
    outside: BTreeMap<(u16, u16), V>,
    // The presentation copy needs only the cells written since its last
    // sync, unless the shape or outside entries changed.
    changed_cells: Vec<u64>,
    reshaped: bool,
    mark: crate::util::synced::SyncMark,
}

impl<V> Default for CellMap<V> {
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
            mark: Default::default(),
        }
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
    pub fn sync_into(&mut self, mirror: &mut Self) {
        // Each pair shares one change interval. Switching partners or
        // roles retires both earlier links and starts with a full copy.
        if self.reshaped || mirror.reshaped || !self.mark.knows(&mirror.mark) {
            self.mark = Default::default();
            mirror.mark = Default::default();
            mirror.side = self.side;
            mirror.side_shift = self.side_shift;
            mirror.slots.clone_from(&self.slots);
            mirror.filled.clone_from(&self.filled);
            mirror.outside.clone_from(&self.outside);
            mirror.changed_cells.resize(self.filled.len(), 0);
        } else {
            for (word, &written) in self.changed_cells.iter().enumerate() {
                let changed = written | mirror.changed_cells[word];
                if changed == 0 {
                    continue;
                }
                mirror.filled[word] = self.filled[word];
                for bit in SetBits(changed) {
                    let slot = word * 64 + bit;
                    mirror.slots[slot].clone_from(&self.slots[slot]);
                }
            }
        }
        mirror.filled_count = self.filled_count;
        self.changed_cells.fill(0);
        mirror.changed_cells.fill(0);
        self.reshaped = false;
        mirror.reshaped = false;
        self.mark.synced(&mirror.mark);
    }
}

impl<V> CellMap<V> {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.filled_count + self.outside.len()
    }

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

    #[inline]
    fn contains_slot(&self, slot: usize) -> bool {
        self.filled
            .get(slot / 64)
            .is_some_and(|word| word & (1 << (slot % 64)) != 0)
    }

    /// The side, its shift and exactly the occupied slots, if all cells
    /// are representable in the dense grid.
    #[inline]
    pub fn dense_filled(&self) -> Option<(usize, u8, &[u64])> {
        (self.outside.is_empty() && !self.filled.is_empty()).then_some((
            self.side,
            self.side_shift,
            &self.filled,
        ))
    }

    #[inline]
    pub fn get_dense_slot(&self, slot: usize) -> Option<&V> {
        self.contains_slot(slot).then(|| &self.slots[slot])
    }

    #[inline]
    pub fn get(&self, key: &(u16, u16)) -> Option<&V> {
        if let Some(slot) = self.slot_of(*key) {
            self.get_dense_slot(slot)
        } else if is_dense(*key) {
            None
        } else {
            self.outside.get(key)
        }
    }

    #[inline]
    fn live_slot_mut(&mut self, key: (u16, u16)) -> Option<usize> {
        let slot = self.slot_of(key)?;
        if !self.contains_slot(slot) {
            return None;
        }
        self.changed_cells[slot / 64] |= 1 << (slot % 64);
        Some(slot)
    }

    #[inline]
    pub fn get_mut(&mut self, key: &(u16, u16)) -> Option<&mut V> {
        if !is_dense(*key) {
            let value = self.outside.get_mut(key)?;
            self.reshaped = true;
            return Some(value);
        }
        let slot = self.live_slot_mut(*key)?;
        Some(&mut self.slots[slot])
    }

    pub fn iter(&self) -> impl Iterator<Item = ((u16, u16), &V)> + '_ {
        let inside = self
            .filled
            .iter()
            .enumerate()
            .flat_map(|(word, &bits)| SetBits(bits).map(move |bit| word * 64 + bit))
            .map(|slot| (self.key_of(slot), &self.slots[slot]));
        merge_by_key(
            inside,
            self.outside.iter().map(|(&key, value)| (key, value)),
        )
    }

    pub fn values(&self) -> impl Iterator<Item = &V> + '_ {
        self.iter().map(|(_, value)| value)
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = ((u16, u16), &mut V)> + '_ {
        self.reshaped = true;
        let (side, shift) = (self.side, self.side_shift);
        let inside = self
            .slots
            .chunks_exact_mut(64)
            .zip(self.filled.iter().copied())
            .enumerate()
            .filter(|&(_, (_, bits))| bits != 0)
            .flat_map(move |(word, (chunk, bits))| {
                chunk
                    .iter_mut()
                    .enumerate()
                    .filter_map(move |(bit, value)| {
                        let slot = word * 64 + bit;
                        let key = ((slot >> shift) as u16, (slot & (side - 1)) as u16);
                        (bits & (1 << bit) != 0).then_some((key, value))
                    })
            });
        merge_by_key(
            inside,
            self.outside.iter_mut().map(|(&key, value)| (key, value)),
        )
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> + '_ {
        self.iter_mut().map(|(_, value)| value)
    }

    /// Refresh transient lookup hints without invalidating the presentation.
    pub fn for_each_value_mut_transient(&mut self, mut visit: impl FnMut(&mut V)) {
        for (word, &bits) in self.filled.iter().enumerate() {
            for bit in SetBits(bits) {
                visit(&mut self.slots[word * 64 + bit]);
            }
        }
        self.outside.values_mut().for_each(visit);
    }
}

impl<V: Default> CellMap<V> {
    /// Grow before the first insert or when a cell exceeds the current
    /// side. Only occupied slots need to move to their new row offsets.
    #[cold]
    fn grow(&mut self, needed: usize) {
        let side = (needed + 1).next_power_of_two().max(INITIAL_SIDE);
        debug_assert!(side >= self.side && side <= SIDE);
        let shift = side.trailing_zeros() as u8;
        let mut slots = Vec::with_capacity(side * side);
        slots.resize_with(side * side, V::default);
        let mut filled = vec![0; side * side / 64];
        for (word, &bits) in self.filled.iter().enumerate() {
            if bits == 0 {
                continue;
            }
            let (x, y) = self.key_of(word * 64);
            let base = ((x as usize) << shift) | y as usize;
            filled[base / 64] = bits;
            for bit in SetBits(bits) {
                slots[base + bit] = std::mem::take(&mut self.slots[word * 64 + bit]);
            }
        }
        self.side = side;
        self.side_shift = shift;
        self.slots = slots;
        self.filled = filled;
        self.changed_cells.resize(self.filled.len(), 0);
        self.reshaped = true;
    }

    #[inline]
    fn write_slot(&mut self, key: (u16, u16)) -> usize {
        let x = usize::from(key.0);
        let y = usize::from(key.1);
        if self.slots.is_empty() || (x | y) >= self.side {
            self.grow(x.max(y));
        }
        let slot = (x << self.side_shift) | y;
        let mask = 1 << (slot % 64);
        self.changed_cells[slot / 64] |= mask;
        slot
    }

    #[inline]
    fn fill_slot(&mut self, slot: usize, value: V) -> Option<V> {
        let old = std::mem::replace(&mut self.slots[slot], value);
        let mask = 1 << (slot % 64);
        let word = &mut self.filled[slot / 64];
        if *word & mask != 0 {
            return Some(old);
        }
        *word |= mask;
        self.filled_count += 1;
        None
    }

    #[inline]
    pub fn get_or_insert_with(&mut self, key: (u16, u16), make: impl FnOnce() -> V) -> &mut V {
        if !is_dense(key) {
            self.reshaped = true;
            return self.outside.entry(key).or_insert_with(make);
        }
        let slot = self.write_slot(key);
        if !self.contains_slot(slot) {
            self.fill_slot(slot, make());
        }
        &mut self.slots[slot]
    }

    #[inline]
    pub fn insert(&mut self, key: (u16, u16), value: V) -> Option<V> {
        if !is_dense(key) {
            self.reshaped = true;
            return self.outside.insert(key, value);
        }
        let slot = self.write_slot(key);
        self.fill_slot(slot, value)
    }

    #[inline]
    pub fn remove(&mut self, key: &(u16, u16)) -> Option<V> {
        if !is_dense(*key) {
            self.reshaped = true;
            return self.outside.remove(key);
        }
        let slot = self.live_slot_mut(*key)?;
        self.filled[slot / 64] &= !(1 << (slot % 64));
        self.filled_count -= 1;
        Some(std::mem::take(&mut self.slots[slot]))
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

impl<V: PartialEq> PartialEq for CellMap<V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl<V: Eq> Eq for CellMap<V> {}

impl<V: fmt::Debug> fmt::Debug for CellMap<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<V: Serialize> Serialize for CellMap<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (key, value) in self.iter() {
            map.serialize_entry(&key, value)?;
        }
        map.end()
    }
}

impl<'de, V: Default + Deserialize<'de>> Deserialize<'de> for CellMap<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CellMapVisitor<V>(PhantomData<V>);

        impl<'de, V: Default + Deserialize<'de>> Visitor<'de> for CellMapVisitor<V> {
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

#[cfg(all(test, tests_sim_base))]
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
        assert!(source.changed_cells.is_empty());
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

        // A live default and an empty cell must remain distinguishable.
        source.insert((88, 14), 0);
        source.sync_into(&mut mirror);
        assert_eq!(mirror.get(&(88, 14)), Some(&0));
        source.remove(&(88, 14));
        source.sync_into(&mut mirror);
        assert_eq!(mirror.get(&(88, 14)), None);
        assert!(mirror.get_dense_slot(usize::MAX).is_none());

        // Renew a dirty copy and switch between independent sources.
        mirror.insert((8, 7), 0);
        mirror.remove(&(200, 6));
        *mirror.get_mut(&(3, 4)).unwrap() = 55;
        source.sync_into(&mut mirror);
        assert_eq!(mirror, source);
        let mut other = source.clone();
        other.insert((8, 7), 99);
        other.sync_into(&mut mirror);
        assert_eq!(mirror, other);
        source.sync_into(&mut mirror);
        assert_eq!(mirror, source);
        mirror.insert((204, 5), 4);
        mirror.sync_into(&mut other);
        source.sync_into(&mut mirror);
        assert_eq!(mirror, source);
        assert_eq!(other.get(&(204, 5)), Some(&4));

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
    fn values_become_visible_only_after_construction() {
        let mut cells = CellMap::new();
        let k = (1, 3);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cells.get_or_insert_with(k, || panic!("no value"));
        }));
        assert!(failed.is_err());
        assert_eq!(cells.len(), 0);
        assert_eq!(cells.get(&k), None);
        cells.insert(k, 0u32);
        assert_eq!(
            *cells.get_or_insert_with(k, || panic!("unexpected second construction")),
            0
        );
    }

    #[test]
    fn retail_keys_keep_the_retail_side_until_an_extended_key_arrives() {
        let mut cells: CellMap<u32> = CellMap::new();
        cells.insert((10, 12), 10);
        assert_eq!(cells.side, super::INITIAL_SIDE);
        cells.insert((200, 100), 20);
        assert_eq!(cells.side, 256);
        cells.insert((511, 3), 1);
        cells.insert((2, 511), 2);
        cells.insert((u16::MAX, 0), 3);
        assert_eq!(cells.side, super::RETAIL_SIDE);

        cells.insert((600, 1), 4);
        assert_eq!(cells.side, super::SIDE);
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
