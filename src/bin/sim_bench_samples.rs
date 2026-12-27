//! Fixed-width benchmark records. Keep a short run in memory. For a long
//! run, write full blocks between measured frames and read them back only
//! for reports. No allocation depends on the requested run length.

use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::time::Duration;

const BLOCK: usize = 32_768;

#[derive(Default)]
pub(super) struct Samples<const N: usize> {
    len: u64,
    file: Option<File>,
    tail: Vec<u8>,
}

pub(super) fn percentile_rank(count: u64, fraction: f64) -> u64 {
    (count.saturating_sub(1) as f64 * fraction).round() as u64
}

pub(super) fn nanos(time: Duration) -> u64 {
    // A single interval would need to exceed 584 years to overflow.
    time.as_nanos().min(u128::from(u64::MAX - 1)) as u64
}

pub(super) struct Stats<const P: usize> {
    pub count: u64,
    pub total: Duration,
    pub mean_ms: f64,
    pub max_ms: f64,
    pub percentiles_ms: [f64; P],
}

impl<const N: usize> Samples<N> {
    const BYTES: usize = N * 8;

    pub fn len(&self) -> u64 {
        self.len
    }

    /// Flush before advancing so even a failed write leaves every completed
    /// frame available. Only complete blocks are read from the file.
    pub fn prepare(&mut self) -> io::Result<()> {
        if self.tail.len() == Self::BYTES * BLOCK {
            let file = match &mut self.file {
                Some(file) => file,
                slot => slot.insert(vera20k_core::util::file_system::temporary_file()?),
            };
            file.write_all(&self.tail)?;
            self.tail.clear();
        }
        Ok(())
    }

    pub fn push(&mut self, row: [u64; N]) {
        debug_assert!(self.tail.len() < Self::BYTES * BLOCK);
        for word in row {
            self.tail.extend_from_slice(&word.to_ne_bytes());
        }
        self.len += 1;
    }

    /// Visit rows in frame order, with a zero-based index. A report uses
    /// one read buffer regardless of how many blocks have spilled.
    pub fn visit(&self, mut emit: impl FnMut(u64, [u64; N]) -> io::Result<()>) -> io::Result<()> {
        let mut index = 0;
        let mut block = |bytes: &[u8]| -> io::Result<()> {
            for row in bytes.chunks_exact(Self::BYTES) {
                let words = std::array::from_fn(|i| {
                    u64::from_ne_bytes(row[i * 8..][..8].try_into().unwrap())
                });
                emit(index, words)?;
                index += 1;
            }
            Ok(())
        };
        if let Some(mut file) = self.file.as_ref() {
            file.rewind()?;
            let mut buffer = vec![0; Self::BYTES * BLOCK];
            let spilled = self.len - (self.tail.len() / Self::BYTES) as u64;
            for _ in 0..spilled / BLOCK as u64 {
                file.read_exact(&mut buffer)?;
                block(&buffer)?;
            }
        }
        block(&self.tail)
    }

    /// Columns of timings hold nanoseconds, with u64::MAX for unavailable
    /// CPU time. Rank only the included frames, retaining nanosecond precision.
    pub fn stats<const P: usize>(
        &self,
        column: usize,
        skip: u64,
        fractions: [f64; P],
    ) -> io::Result<Stats<P>> {
        let scan = |consume: &mut dyn FnMut(u64)| {
            self.visit(|i, row| {
                if i >= skip && row[column] != u64::MAX {
                    consume(row[column]);
                }
                Ok(())
            })
        };
        let mut total = Duration::ZERO;
        let mut count = 0;
        let mut max = 0;
        scan(&mut |ns| {
            total += Duration::from_nanos(ns);
            count += 1;
            max = max.max(ns);
        })?;
        let mut ranks = fractions.map(|p| percentile_rank(count, p));
        let mut values = [0u64; P];
        // Select the requested ranks one byte at a time, most significant
        // first. After each pass a rank is relative to its selected prefix.
        // All percentiles share the pass. Equal samples retain their weight.
        let mut mask = 0;
        let bytes = (u64::BITS - max.leading_zeros()).div_ceil(8);
        for byte in (0..bytes).rev() {
            let shift = byte * 8;
            let mut bins = [[0u64; 256]; P];
            scan(&mut |ns| {
                let bin = ((ns >> shift) & 255) as usize;
                for i in 0..P {
                    if ns & mask == values[i] {
                        bins[i][bin] += 1;
                    }
                }
            })?;
            for i in 0..P {
                for (bin, n) in bins[i].iter().copied().enumerate() {
                    if ranks[i] < n {
                        values[i] |= (bin as u64) << shift;
                        break;
                    }
                    ranks[i] -= n;
                }
            }
            mask |= 255u64 << shift;
        }
        let ms = |ns| Duration::from_nanos(ns).as_secs_f64() * 1000.0;
        Ok(Stats {
            count,
            total,
            mean_ms: total.as_secs_f64() * 1000.0 / count.max(1) as f64,
            max_ms: ms(max),
            percentiles_ms: values.map(ms),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_percentiles_match_sorting_with_warmup_missing_cpu_and_ties() {
        for n in [0, 1, 2, 37, BLOCK * 2 + 19] {
            let mut rows = Samples::default();
            let mut reference = Vec::new();
            for i in 0..n as u64 {
                let ns = match i % 7 {
                    0 => 0,
                    1 => 256,
                    2 => u64::MAX,
                    3 => (1 << 57) + i,
                    _ => (i * 99_991) % 1_000_000,
                };
                rows.prepare().unwrap();
                rows.push([i, ns]);
                reference.push(ns);
            }
            for skip in [0, n / 3, n + 1] {
                let mut sorted: Vec<_> = reference
                    .iter()
                    .skip(skip)
                    .copied()
                    .filter(|&value| value != u64::MAX)
                    .collect();
                sorted.sort_unstable();
                let fractions = [0.0, 0.5, 0.95, 0.99, 1.0];
                let stats = rows.stats(1, skip as u64, fractions).unwrap();
                assert_eq!(stats.count, sorted.len() as u64);
                assert_eq!(
                    stats.total,
                    sorted.iter().copied().map(Duration::from_nanos).sum()
                );
                for (fraction, got) in fractions.into_iter().zip(stats.percentiles_ms) {
                    let index = ((sorted.len() as f64 - 1.0) * fraction).round() as usize;
                    let expected = sorted.get(index).copied().unwrap_or(0);
                    assert_eq!(got, Duration::from_nanos(expected).as_secs_f64() * 1000.0);
                }
            }
        }
    }

    #[test]
    fn a_million_frames_keep_one_block_and_replay_every_row_in_order() {
        let mut rows = Samples::default();
        for i in 0..1_000_000u64 {
            rows.prepare().unwrap();
            rows.push([i, !i]);
            if i + 1 == BLOCK as u64 {
                assert!(rows.file.is_none());
            }
        }
        assert_eq!(rows.len(), 1_000_000);
        assert!(rows.tail.capacity() <= BLOCK * 16);
        assert!(rows.file.is_some());
        let mut read = 0;
        rows.visit(|i, row| {
            assert_eq!(row, [i, !i]);
            read += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(read, rows.len());
        let stats = rows.stats(0, 0, [0.50, 0.99]).unwrap();
        assert_eq!(
            stats.percentiles_ms,
            [500_000u64, 989_999].map(|ns| Duration::from_nanos(ns).as_secs_f64() * 1000.0)
        );
    }
}
