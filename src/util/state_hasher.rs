//! The portable 64-bit hashers behind the simulation state hash and the
//! rules, layer-stack and map identities that replays and saves compare, plus
//! the bulk-write helpers that keep hashing a 20,000-unit world cheap.
//!
//! [`StateHasher`] names the rules, layer-stack and map identities; it lives
//! in `util/` because `rules` hashes its own identities with it
//! (`IniFile::content_hash`, the processed registry, `Ruleset`'s
//! simulation-config hash) and `rules` may not depend on `sim`. The
//! rayon-backed batch digest over it stays in `sim::state_hasher`, which owns
//! the worker pool. [`FrameHasher`] digests the simulation state every
//! checked frame.

use std::hash::{Hash, Hasher};

/// A pinned, portable 64-bit hasher for the simulation state hash.
///
/// The hash names a simulation state for replay checks and A/B comparisons,
/// so it must not depend on the host: an integer written alone mixes as its
/// value whatever the word size, std passes integer slices as native-endian
/// bytes (little-endian on every supported target) at their own width, so a
/// `[usize]` goes through [`hash_indices`], and the algorithm is fixed here,
/// where std's `DefaultHasher` promises none. A write costs one
/// folded multiply, and long byte runs (the per-House fog grids) mix in four
/// independent lanes. Not for adversarial input.
pub struct StateHasher {
    state: u64,
}

/// Odd multipliers: 2^64 / the golden ratio, then three lane constants.
const MULTIPLIERS: [u64; 4] = [
    0x9e37_79b9_7f4a_7c15,
    0xc2b2_ae3d_27d4_eb4f,
    0x1656_67b1_9e37_79f9,
    0x85eb_ca77_c2b2_ae63,
];
/// The fractional digits of pi.
const SEED: u64 = 0x243f_6a88_85a3_08d3;

#[inline]
fn folded_multiply(value: u64, multiplier: u64) -> u64 {
    let product = u128::from(value) * u128::from(multiplier);
    (product as u64) ^ ((product >> 64) as u64)
}

impl StateHasher {
    pub fn new() -> Self {
        Self { state: SEED }
    }

    #[inline]
    fn mix(&mut self, value: u64) {
        self.state = folded_multiply(self.state ^ value, MULTIPLIERS[0]);
    }
}

/// Feed `items` to `hasher` as fixed-width records in bulk writes, after the
/// item count; `record` gives one item's little-endian bytes. A write per
/// field would cost a mix per field per item, and the grids this serves hold
/// a value per map cell.
pub fn hash_records<T, const N: usize>(
    items: &[T],
    hasher: &mut impl Hasher,
    record: impl Fn(&T) -> [u8; N],
) {
    hash_record_iter(items.len(), items, hasher, record);
}

/// [`hash_records`] over `len` items from any iterator, in the same batches,
/// so the bytes written match the slice form's exactly.
pub fn hash_record_iter<'a, T: 'a, const N: usize>(
    len: usize,
    items: impl IntoIterator<Item = &'a T>,
    hasher: &mut impl Hasher,
    record: impl Fn(&T) -> [u8; N],
) {
    const BATCH_BYTES: usize = 4096;
    const { assert!(N > 0 && N <= BATCH_BYTES) };
    len.hash(hasher);
    let mut buffer = [0u8; BATCH_BYTES];
    let mut items = items.into_iter();
    loop {
        // A record never crosses a write boundary. Cover only whole
        // records, even when the last one leaves unused bytes.
        let (batch, _) = buffer.as_chunks_mut::<N>();
        let mut count = 0;
        for (out, item) in batch.iter_mut().zip(&mut items) {
            *out = record(item);
            count += 1;
        }
        if count == 0 {
            break;
        }
        hasher.write(&buffer[..count * N]);
        if count < BATCH_BYTES / N {
            break;
        }
    }
}

/// Feed `indices` to `hasher` as a 64-bit target feeds a `[usize]`: the
/// count, then every index as eight little-endian bytes in one write. std
/// writes a `[usize]` at the native width, four bytes an index on wasm32.
pub fn hash_indices(indices: &[usize], hasher: &mut impl Hasher) {
    indices.len().hash(hasher);
    let bytes: Vec<u8> = indices
        .iter()
        .flat_map(|&index| (index as u64).to_le_bytes())
        .collect();
    hasher.write(&bytes);
}

impl Hasher for StateHasher {
    fn finish(&self) -> u64 {
        // MurmurHash3's fmix64, so every state bit reaches every hash bit.
        let mut hash = self.state;
        hash ^= hash >> 33;
        hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
        hash ^= hash >> 33;
        hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        hash ^ (hash >> 33)
    }

    fn write(&mut self, bytes: &[u8]) {
        let (blocks, rest) = bytes.as_chunks::<32>();
        if !blocks.is_empty() {
            let mut lanes = MULTIPLIERS.map(|multiplier| self.state ^ multiplier);
            for block in blocks {
                let (words, _) = block.as_chunks::<8>();
                for ((lane, multiplier), word) in lanes.iter_mut().zip(MULTIPLIERS).zip(words) {
                    *lane = folded_multiply(*lane ^ u64::from_le_bytes(*word), multiplier);
                }
            }
            for lane in lanes {
                self.mix(lane);
            }
        }
        let (words, rest) = rest.as_chunks::<8>();
        for word in words {
            self.mix(u64::from_le_bytes(*word));
        }
        let mut tail = [0u8; 8];
        tail[..rest.len()].copy_from_slice(rest);
        self.mix(u64::from_le_bytes(tail));
        self.mix(bytes.len() as u64);
    }

    fn write_u8(&mut self, value: u8) {
        self.mix(u64::from(value));
    }

    fn write_u16(&mut self, value: u16) {
        self.mix(u64::from(value));
    }

    fn write_u32(&mut self, value: u32) {
        self.mix(u64::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        self.mix(value);
    }

    fn write_u128(&mut self, value: u128) {
        self.mix(value as u64);
        self.mix((value >> 64) as u64);
    }

    fn write_usize(&mut self, value: usize) {
        self.mix(value as u64);
    }

    fn write_i8(&mut self, value: i8) {
        self.write_u8(value as u8);
    }

    fn write_i16(&mut self, value: i16) {
        self.write_u16(value as u16);
    }

    fn write_i32(&mut self, value: i32) {
        self.write_u32(value as u32);
    }

    fn write_i64(&mut self, value: i64) {
        self.write_u64(value as u64);
    }

    fn write_i128(&mut self, value: i128) {
        self.write_u128(value as u128);
    }

    fn write_isize(&mut self, value: isize) {
        self.write_u64(value as i64 as u64);
    }
}

/// A fixed, portable 64-bit hasher for the simulation state hash, made for
/// its long runs of small writes.
///
/// Every write becomes 64-bit words, and consecutive words go to four lanes
/// in turn, each folding its own words with a folded multiply. A word waits
/// on the word four before it rather than on the one just before, so four
/// multiplies overlap where [`StateHasher`] runs one at a time. The words
/// keep the hash independent of the host: an integer written alone is one
/// word of its value whatever the word size (`usize` and `isize` as 64-bit
/// values), and a byte run is its little-endian eight-byte words, the rest
/// zero-padded to one more word, and then its length. `finish` folds the
/// word count and the lanes in the order they take words, then mixes every
/// bit into every other. The same input hashes to other values than under
/// [`StateHasher`]. Not for adversarial input.
pub struct FrameHasher {
    /// The lanes in the order they take words: the first takes the next one.
    lanes: [u64; 4],
    /// How many words the lanes took.
    words: u64,
}

/// The four 64-bit words of pi's fractional digits after [`SEED`]: one
/// starting value per lane.
const LANE_SEEDS: [u64; 4] = [
    0x1319_8a2e_0370_7344,
    0xa409_3822_299f_31d0,
    0x082e_fa98_ec4e_6c89,
    0x4528_21e6_38d0_1377,
];

// Every method is `#[inline]`: the simulation crates call them field by
// field, and a release build does not inline across crates otherwise.
impl FrameHasher {
    #[inline]
    pub fn new() -> Self {
        Self {
            lanes: LANE_SEEDS,
            words: 0,
        }
    }

    /// The next word into the first lane, which then waits behind the other
    /// three.
    #[inline]
    fn mix(&mut self, word: u64) {
        let [next, second, third, fourth] = self.lanes;
        self.lanes = [
            second,
            third,
            fourth,
            folded_multiply(next ^ word, MULTIPLIERS[1]),
        ];
        self.words = self.words.wrapping_add(1);
    }
}

impl Default for FrameHasher {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Hasher for FrameHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mut hash = SEED ^ self.words;
        for (lane, multiplier) in self.lanes.into_iter().zip(MULTIPLIERS) {
            hash = folded_multiply(hash ^ lane, multiplier);
        }
        // MurmurHash3's fmix64, so every lane bit reaches every hash bit.
        hash ^= hash >> 33;
        hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
        hash ^= hash >> 33;
        hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        hash ^ (hash >> 33)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (blocks, rest) = bytes.as_chunks::<32>();
        if !blocks.is_empty() {
            // A block's four words, one to each lane: what four `mix` calls
            // do, with the lanes kept out of memory.
            let mut lanes = self.lanes;
            for block in blocks {
                let (words, _) = block.as_chunks::<8>();
                for (lane, word) in lanes.iter_mut().zip(words) {
                    *lane = folded_multiply(*lane ^ u64::from_le_bytes(*word), MULTIPLIERS[1]);
                }
            }
            self.lanes = lanes;
            self.words = self.words.wrapping_add(4 * blocks.len() as u64);
        }
        let (words, rest) = rest.as_chunks::<8>();
        for word in words {
            self.mix(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut tail = [0u8; 8];
            tail[..rest.len()].copy_from_slice(rest);
            self.mix(u64::from_le_bytes(tail));
        }
        self.mix(bytes.len() as u64);
    }

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.mix(u64::from(value));
    }

    #[inline]
    fn write_u16(&mut self, value: u16) {
        self.mix(u64::from(value));
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.mix(u64::from(value));
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.mix(value);
    }

    #[inline]
    fn write_u128(&mut self, value: u128) {
        self.mix(value as u64);
        self.mix((value >> 64) as u64);
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.mix(value as u64);
    }

    #[inline]
    fn write_i8(&mut self, value: i8) {
        self.write_u8(value as u8);
    }

    #[inline]
    fn write_i16(&mut self, value: i16) {
        self.write_u16(value as u16);
    }

    #[inline]
    fn write_i32(&mut self, value: i32) {
        self.write_u32(value as u32);
    }

    #[inline]
    fn write_i64(&mut self, value: i64) {
        self.write_u64(value as u64);
    }

    #[inline]
    fn write_i128(&mut self, value: i128) {
        self.write_u128(value as u128);
    }

    #[inline]
    fn write_isize(&mut self, value: isize) {
        self.write_u64(value as i64 as u64);
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::{FrameHasher, StateHasher, hash_indices, hash_records};
    use std::hash::{Hash, Hasher};

    fn hash(value: impl Hash) -> u64 {
        let mut hasher = StateHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    fn frame_hash(value: impl Hash) -> u64 {
        let mut hasher = FrameHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    /// The digest of `writes`, each fed to one `write` call.
    fn frame_writes(writes: &[&[u8]]) -> u64 {
        let mut hasher = FrameHasher::new();
        for bytes in writes {
            hasher.write(bytes);
        }
        hasher.finish()
    }

    /// The same values fed to fresh hashers give the same digest.
    #[test]
    fn a_frame_hash_is_deterministic() {
        let value = || (1u8, -2i32, 3usize, "four", [5u8; 40], vec![6u64; 9]);
        assert_eq!(frame_hash(value()), frame_hash(value()));
        assert_eq!(frame_hash(()), FrameHasher::default().finish());
    }

    /// An integer is one word of its value whatever the host's word size,
    /// and signed integers keep their sign through `isize`.
    #[test]
    fn frame_hash_integers_are_portable_words() {
        let words = |values: &[u64]| {
            let mut hasher = FrameHasher::new();
            for &value in values {
                hasher.write_u64(value);
            }
            hasher.finish()
        };
        assert_eq!(frame_hash(3usize), words(&[3]));
        assert_eq!(frame_hash(3u32), words(&[3]));
        assert_eq!(frame_hash(-1isize), words(&[u64::MAX]));
        assert_eq!(frame_hash(-1i64), words(&[u64::MAX]));
        assert_eq!(frame_hash(-1i32), words(&[u64::from(u32::MAX)]));
        assert_eq!(frame_hash((1u128 << 64) | 2), words(&[2, 1]));
        // A byte run is its little-endian words, the zero-padded rest, then
        // its length.
        let bytes: Vec<u8> = (1..=11).collect();
        assert_eq!(
            frame_writes(&[&bytes[..]]),
            words(&[
                u64::from_le_bytes([1, 2, 3, 4, 5, 6, 7, 8]),
                u64::from_le_bytes([9, 10, 11, 0, 0, 0, 0, 0]),
                11,
            ])
        );
        // Whole blocks take the lanes as word by word mixing does.
        let long: Vec<u8> = (0..72).collect();
        let long_words: Vec<u64> = long
            .chunks(8)
            .map(|word| u64::from_le_bytes(word.try_into().expect("eight bytes")))
            .chain([72])
            .collect();
        assert_eq!(frame_writes(&[&long[..]]), words(&long_words));
    }

    #[test]
    fn frame_hash_follows_byte_order_lengths_and_splits() {
        let bytes: Vec<u8> = (0..100).collect();
        let whole = frame_writes(&[&bytes[..]]);
        let reversed: Vec<u8> = bytes.iter().rev().copied().collect();
        assert_ne!(frame_writes(&[&reversed[..]]), whole);
        let mut swapped = bytes.clone();
        swapped.swap(0, 1);
        assert_ne!(frame_writes(&[&swapped[..]]), whole);
        assert_ne!(frame_writes(&[&bytes[..99]]), whole);
        let mut padded = bytes.clone();
        padded.push(0);
        assert_ne!(frame_writes(&[&padded[..]]), whole);
        for split in [1, 8, 32, 40, 99] {
            let (head, tail) = bytes.split_at(split);
            assert_ne!(frame_writes(&[head, tail]), whole, "split at {split}");
        }
        assert_ne!(frame_writes(&[b""]), frame_writes(&[]));
        // Words that trade places move the hash, as does a longer run.
        assert_ne!(frame_hash((1u64, 2u64)), frame_hash((2u64, 1u64)));
        assert_ne!(frame_hash([0u64; 4]), frame_hash([0u64; 8]));
    }

    /// 100 bytes cover all four lanes of three blocks, a whole word after
    /// them and a padded tail.
    #[test]
    fn every_byte_of_a_run_moves_the_frame_hash() {
        let bytes: Vec<u8> = (0..100).collect();
        let whole = frame_writes(&[&bytes[..]]);
        for index in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[index] ^= 1;
            assert_ne!(frame_writes(&[&changed[..]]), whole, "byte {index}");
        }
    }

    /// The frame hash is not the state hasher's: no digest of one reads as
    /// the other's.
    #[test]
    fn the_frame_hash_is_independent_of_the_state_hasher() {
        let mixed = (1u8, -2i32, 3usize, "four", [5u8; 40]);
        assert_ne!(frame_hash(mixed), hash(mixed));
        assert_ne!(frame_hash(Vec::<u64>::new()), hash(Vec::<u64>::new()));
        assert_ne!(frame_hash(()), StateHasher::new().finish());
        let bytes: Vec<u8> = (0..100).collect();
        assert_ne!(frame_hash(&bytes[..]), hash(&bytes[..]));
    }

    /// The hash must not change with the platform or the Rust release: CI
    /// hosts of every supported OS and CPU compare against these values.
    const PINNED_MIXED: u64 = 0x8d9b_cd19_8c88_70c7;
    const PINNED_EMPTY: u64 = 0x668d_3463_22a1_5e23;

    /// A wasm32 build hashes an index list as the 64-bit builds do.
    #[test]
    fn an_index_list_hashes_as_64_bit_words() {
        let mut indices = StateHasher::new();
        hash_indices(&[3, 70_000], &mut indices);
        assert_eq!(indices.finish(), hash([3u64, 70_000].as_slice()));
    }

    #[test]
    fn the_hash_of_fixed_values_is_pinned() {
        assert_eq!(
            (
                hash((1u8, -2i32, 3usize, "four", [5u8; 40])),
                hash(Vec::<u64>::new())
            ),
            (PINNED_MIXED, PINNED_EMPTY)
        );
    }

    #[test]
    fn byte_runs_split_differently_hash_differently() {
        let bytes: Vec<u8> = (0..100).collect();
        let whole = hash(&bytes[..]);
        assert_ne!(whole, hash((&bytes[..40], &bytes[40..])));
        assert_ne!(whole, hash(&bytes[..99]));
    }

    /// 100 bytes cover all four lanes of three blocks, a whole word after
    /// them and a padded tail.
    #[test]
    fn every_byte_of_a_run_moves_the_hash() {
        let bytes: Vec<u8> = (0..100).collect();
        let whole = hash(&bytes[..]);
        for index in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[index] ^= 1;
            assert_ne!(hash(&changed[..]), whole, "byte {index}");
        }
    }

    #[test]
    fn record_writes_keep_the_same_bytes_and_boundaries() {
        fn check<const N: usize>() {
            let width = 4096 / N;
            let records: Vec<[u8; N]> = (0..2 * width + 1)
                .map(|i| std::array::from_fn(|j| (i + 11 * j) as u8))
                .collect();
            for len in [0, 1, width - 1, width, width + 1, 2 * width, records.len()] {
                let mut expected = StateHasher::new();
                len.hash(&mut expected);
                for chunk in records[..len].chunks(width) {
                    expected.write(chunk.as_flattened());
                }
                let mut actual = StateHasher::new();
                hash_records(&records[..len], &mut actual, |record| *record);
                assert_eq!(
                    actual.finish(),
                    expected.finish(),
                    "{len} records of {N} bytes"
                );
                let mut filtered = StateHasher::new();
                let iter = records
                    .iter()
                    .enumerate()
                    .filter_map(|(i, v)| (i < len).then_some(v));
                super::hash_record_iter(len, iter, &mut filtered, |record| *record);
                assert_eq!(
                    filtered.finish(),
                    expected.finish(),
                    "{len} records of {N} bytes"
                );
            }
        }
        check::<1>();
        check::<4>();
        check::<5>();
        check::<17>();
        check::<4096>();
    }

    #[test]
    fn every_record_across_batches_moves_the_hash() {
        // 3000 four-byte records span three 4096-byte batches.
        let records: Vec<u32> = (0..3000).collect();
        let fold = |records: &[u32]| {
            let mut hasher = StateHasher::new();
            hash_records(records, &mut hasher, |value| value.to_le_bytes());
            hasher.finish()
        };
        let whole = fold(&records);
        for index in [0, 1023, 1024, 2047, 2048, 2999] {
            let mut changed = records.clone();
            changed[index] ^= 1;
            assert_ne!(fold(&changed), whole, "record {index}");
        }
        assert_ne!(fold(&records[..2999]), whole);
    }
}
