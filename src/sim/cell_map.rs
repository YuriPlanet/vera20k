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
    // Exclusive physical storage in regional mode; dense and outside
    // containers are empty. Keys remain native absolute cell coordinates.
    regional: Option<RegionalCells<V>>,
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
            regional: None,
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

type CellKey = (u16,u16);

/// Measured publication of actual physical rows, not planner intervals.
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct RegionalBatchReport {
    pub writes:usize,
    pub regions:usize,
    pub threads:usize,
    pub overlap:bool,
}

#[derive(Clone)]
struct RegionalCells<V> {
    tile:u16,
    buckets:BTreeMap<CellKey,BTreeMap<CellKey,V>>,
    len:usize,
}

impl<V> RegionalCells<V> {
    fn owner(&self,key:CellKey)->CellKey {(key.0/self.tile,key.1/self.tile)}
    fn get(&self,key:&CellKey)->Option<&V> {
        self.buckets.get(&self.owner(*key))?.get(key)
    }
    fn get_mut(&mut self,key:&CellKey)->Option<&mut V> {
        let owner=self.owner(*key);
        self.buckets.get_mut(&owner)?.get_mut(key)
    }
    fn insert(&mut self,key:CellKey,value:V)->Option<V> {
        let owner=self.owner(key);
        let old=self.buckets.entry(owner).or_default().insert(key,value);
        self.len+=usize::from(old.is_none());
        old
    }
    fn remove(&mut self,key:&CellKey)->Option<V> {
        let owner=self.owner(*key);
        let bucket=self.buckets.get_mut(&owner)?;
        let value=bucket.remove(key)?;
        self.len-=1;
        if bucket.is_empty() {self.buckets.remove(&owner);}
        Some(value)
    }
    fn iter(&self)->impl Iterator<Item=(CellKey,&V)> {
        // Native global x-major walk order is not tile-major. Gather
        // only references and sort keys, never copy authoritative values.
        let mut refs:Vec<_>=self.buckets.values().flat_map(|b|b.iter())
            .map(|(&k,v)|(k,v)).collect();
        refs.sort_unstable_by_key(|(k,_)|*k);
        refs.into_iter()
    }
    fn iter_mut(&mut self)->impl Iterator<Item=(CellKey,&mut V)> {
        let mut refs:Vec<_>=self.buckets.values_mut().flat_map(|b|b.iter_mut())
            .map(|(&k,v)|(k,v)).collect();
        refs.sort_unstable_by_key(|(k,_)|*k);
        refs.into_iter()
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
        if self.regional.is_some() || mirror.regional.is_some() {
            // Presentation is not another authority. Until dirty-region
            // mirroring is implemented, make a full presentation copy.
            *mirror=self.clone();
            self.mark=Default::default();
            mirror.mark=Default::default();
            return;
        }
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
        self.regional.as_ref().map_or(self.filled_count+self.outside.len(),|r|r.len)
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
        (self.regional.is_none() && self.outside.is_empty() && !self.filled.is_empty()).then_some((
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
        if let Some(r)=&self.regional {return r.get(key);}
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
        if self.regional.is_some() {
            return self.regional.as_mut().expect("regional storage").get_mut(key);
        }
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
        ).chain(self.regional.iter().flat_map(|r|r.iter()))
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
        ).chain(self.regional.iter_mut().flat_map(|r|r.iter_mut()))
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
        self.outside.values_mut().for_each(&mut visit);
        if let Some(r)=&mut self.regional {
            for (_,value) in r.iter_mut() {visit(value);}
        }
    }
}

impl<V: Default> CellMap<V> {
    /// Consume the existing authoritative cells at a quiescent boundary.
    /// No native cell mutations, rebuilding or duplicate authoritative map.
    pub fn enable_regional_storage(&mut self,tile:u16)->bool {
        assert!((8..=512).contains(&tile));
        if let Some(r)=&self.regional {assert_eq!(r.tile,tile);return false;}
        let expected=self.len();
        let mut regional=RegionalCells{tile,buckets:BTreeMap::new(),len:0};
        for (word,bits) in std::mem::take(&mut self.filled).into_iter().enumerate() {
            for bit in SetBits(bits) {
                let slot=word*64+bit;
                let key=self.key_of(slot);
                regional.insert(key,std::mem::take(&mut self.slots[slot]));
            }
        }
        for (key,value) in std::mem::take(&mut self.outside) {regional.insert(key,value);}
        assert_eq!(regional.len,expected);
        self.slots=Vec::new();
        self.filled_count=0;
        self.changed_cells=Vec::new();
        self.reshaped=true;
        self.mark=Default::default();
        self.regional=Some(regional);
        true
    }

    /// Publish a proven unique-cell workset against the real regional maps.
    /// Validate every key before creating a destination bucket. The worker
    /// receives only the value of its assigned cell, never a map or another
    /// region's mutable reference. The caller owns all native side effects.
    pub fn publish_regional_unique<T:Send>(
        &mut self, edits:Vec<(CellKey,T)>, parallel:bool,
        apply:impl Fn(CellKey,Option<V>,T)->Option<V>+Sync,
    )->Option<RegionalBatchReport> where V:Send {
        self.publish_regional_unique_with_cohorts(edits, parallel,
            &mut crate::sim::regional_cohorts::RegionalCohortSchedule::default(), apply)
    }

    pub fn publish_regional_unique_with_cohorts<T:Send>(
        &mut self, edits:Vec<(CellKey,T)>, parallel:bool,
        cohorts:&mut crate::sim::regional_cohorts::RegionalCohortSchedule,
        apply:impl Fn(CellKey,Option<V>,T)->Option<V>+Sync,
    )->Option<RegionalBatchReport> where V:Send {
        let r=self.regional.as_mut()?;
        let mut by_region=BTreeMap::<CellKey,Vec<(CellKey,T)>>::new();
        let mut seen=std::collections::BTreeSet::new();
        for (key,payload) in edits {
            if !seen.insert(key) {return None;}
            by_region.entry(r.owner(key)).or_default().push((key,payload));
        }
        if seen.is_empty() {return Some(RegionalBatchReport::default());}
        for &owner in by_region.keys() {r.buckets.entry(owner).or_default();}
        let mut work=Vec::new();
        for (&owner,bucket) in r.buckets.iter_mut() {
            if let Some(items)=by_region.remove(&owner) {work.push((owner,bucket,items));}
        }
        assert!(by_region.is_empty());
        let run=|(owner,bucket,items):&mut (CellKey,&mut BTreeMap<CellKey,V>,Vec<(CellKey,T)>)| {
            let start=std::time::Instant::now();
            let thread=std::thread::current().id();
            let mut delta=0isize;
            for (key,payload) in items.drain(..) {
                let previous=bucket.remove(&key);
                delta-=previous.is_some() as isize;
                if let Some(value)=apply(key,previous,payload) {
                    assert!(bucket.insert(key,value).is_none());
                    delta+=1;
                }
            }
            (*owner,thread,start,std::time::Instant::now(),delta)
        };
        let (done, dispatch)=cohorts.dispatch(work, parallel, |job| Some(job.0), run);
        cohorts.record_physical_dispatch(dispatch);
        r.buckets.retain(|_,bucket|!bucket.is_empty());
        r.len=r.len.checked_add_signed(done.iter().map(|d|d.4).sum()).expect("regional cell count");
        let threads=done.iter().map(|d|d.1).collect::<std::collections::HashSet<_>>().len();
        let overlap=done.iter().enumerate().any(|(i,a)|done[i+1..].iter().any(|b|
            a.0!=b.0 && a.1!=b.1 && a.2<b.3 && b.2<a.3));
        Some(RegionalBatchReport{writes:seen.len(),regions:done.len(),threads,overlap})
    }

    /// Actual routing key for a real cell, including a not-yet-created
    /// record. This is not a capability to mutate a foreign cell.
    pub fn regional_owner(&self,key:CellKey)->Option<CellKey> {
        self.regional.as_ref().map(|r|r.owner(key))
    }

    pub fn regional_summary(&self)->Option<(usize,usize)> {
        self.regional.as_ref().map(|r|(r.buckets.len(),r.len))
    }

    /// Exact immutable view of an owned cell or a bounded neighbouring
    /// halo. No copy, no stale cache; caller cannot mutate the cell.
    /// None outside the declared Chebyshev halo (or absent cell).
    pub fn regional_read(&self,owner:CellKey,key:CellKey,halo:u16)->Option<&V> {
        let r=self.regional.as_ref()?;
        let tile=i64::from(r.tile);
        let h=i64::from(halo);
        let x=i64::from(owner.0)*tile;
        let y=i64::from(owner.1)*tile;
        let (kx,ky)=(i64::from(key.0),i64::from(key.1));
        if kx<x-h || ky<y-h || kx>=x+tile+h || ky>=y+tile+h {return None;}
        r.get(&key)
    }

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
        if self.regional.is_some() {
            let r = self.regional.as_mut().expect("regional storage");
            if r.get(&key).is_none() {r.insert(key,make());}
            return r.get_mut(&key).expect("inserted regional cell");
        }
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
        if let Some(r)=&mut self.regional {return r.insert(key,value);}
        if !is_dense(key) {
            self.reshaped = true;
            return self.outside.insert(key, value);
        }
        let slot = self.write_slot(key);
        self.fill_slot(slot, value)
    }

    #[inline]
    pub fn remove(&mut self, key: &(u16, u16)) -> Option<V> {
        if let Some(r)=&mut self.regional {return r.remove(key);}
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
    fn spatial_world_cells_preserve_actual_values_order_halo_and_mirror() {
        let mut dense=CellMap::new();
        for (key,value) in [((7,1),1u32),((8,1),2),((1,9),3),((1,1),4),((65535,0),5)] {
            dense.insert(key,value);
        }
        let mut regional=dense.clone();
        let bytes=crate::util::save_codec::serialize(&dense).unwrap();
        assert!(regional.enable_regional_storage(8));
        assert!(!regional.enable_regional_storage(8));
        assert!(regional.slots.is_empty() && regional.outside.is_empty());
        assert!(regional.dense_filled().is_none());
        assert_eq!(regional.regional_summary(),Some((4,5)));
        assert_eq!(crate::util::save_codec::serialize(&regional).unwrap(),bytes);
        assert_eq!(regional.regional_read((0,0),(7,1),0),Some(&1));
        assert_eq!(regional.regional_read((0,0),(8,1),0),None);
        assert_eq!(regional.regional_read((0,0),(8,1),1),Some(&2));
        assert_eq!(regional.regional_read((0,0),(65535,0),1),None);
        for map in [&mut dense,&mut regional] {
            *map.get_mut(&(8,1)).unwrap()+=10;
            assert_eq!(map.remove(&(7,1)),Some(1));
            *map.get_or_insert_with((12,4),||6)+=1;
            assert_eq!(map.insert((1,1),8),Some(4));
            for v in map.values_mut(){*v+=1;}
        }
        assert_eq!(regional,dense);
        assert_eq!(crate::util::save_codec::serialize(&regional).unwrap(),
            crate::util::save_codec::serialize(&dense).unwrap());
        let mut mirror=CellMap::new();
        regional.sync_into(&mut mirror);
        assert_eq!(regional,mirror);
        regional.remove(&(65535,0));
        regional.sync_into(&mut mirror);
        assert_eq!(regional,mirror);
        dense.sync_into(&mut mirror);
        assert_eq!(dense,mirror);
        assert!(mirror.regional_summary().is_none());
        let restored:CellMap<u32>=crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(restored.regional_summary().is_none());
        assert_eq!(crate::util::save_codec::serialize(&restored).unwrap(),bytes);
        eprintln!("spatial_world_cells actual_buckets=true canonical_bytes=true halo_bounds=true native_order=true presentation_sync=true");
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
