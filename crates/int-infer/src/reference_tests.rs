//! Reference vectors written by an independent integer implementation of
//! RFC 0003 (`src/reference/`):
//!
//! - `raw/*.scim`: packages, and for those with short rows the first 64
//!   request rows and their response rows (`*.head64.in`, `*.head64.out`).
//!   The rows begin with the boundary cases: all zero, all minimum, all
//!   maximum, alternating extremes, constant rows, single extremes and each
//!   first-layer channel's largest positive and negative accumulators.
//! - `raw/neg/*.scim`: packages every loader must refuse, one broken rule
//!   each (`negatives.tsv`).
//! - `ops/*.tsv`: rescale, truncating division and integer square root
//!   cases, including `i32::MIN`, wide accumulators up to 2^41, exact ties
//!   of both signs, shifts 1 and 62 and every `k² ± 1`.
//! - `SHA256SUMS`, `oracle.tsv`: digests of every package, its full request
//!   rows and its responses (`oracle.tsv` per batch size and row order;
//!   every row of a package has the same digest). `RAW-SHA256SUMS`: digests
//!   of the files here. The `w8a8_k200000` package and rows are generated
//!   instead (the `k200000` tests).

extern crate std;

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use std::collections::HashMap;

use sha2::{Digest, Sha256};

use crate::*;

/// `(path, bytes)` of files under `src/reference`.
macro_rules! files {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_bytes!(concat!("reference/", $path)))),*]
    };
}

/// Every file of `src/reference`, by its path there.
const FILES: &[(&str, &[u8])] = files![
    "RAW-SHA256SUMS",
    "SHA256SUMS",
    "oracle.tsv",
    "negatives.tsv",
    "raw/edge.head64.in",
    "raw/edge.head64.out",
    "raw/edge.scim",
    "raw/mid.head64.in",
    "raw/mid.head64.out",
    "raw/mid.scim",
    "raw/neg/i32_head_multiscale.scim",
    "raw/neg/i32_head_segmented.scim",
    "raw/neg/ln_beta.scim",
    "raw/neg/noncanonical_mn.scim",
    "raw/neg/over_bound.scim",
    "raw/neg/shift_range.scim",
    "raw/neg/softmax_ds_i16.scim",
    "raw/neg/softmax_ds_i8.scim",
    "raw/neg/truncated.scim",
    "raw/small.head64.in",
    "raw/small.head64.out",
    "raw/small.scim",
    "raw/w8a16_k4099.scim",
    "raw/w8a8_k67.head64.in",
    "raw/w8a8_k67.head64.out",
    "raw/w8a8_k67.scim",
    "ops/div_trunc.tsv",
    "ops/isqrt.tsv",
    "ops/requant.tsv",
];

fn read(rel: &str) -> Vec<u8> {
    match FILES.iter().find(|(path, _)| *path == rel) {
        Some((_, bytes)) => bytes.to_vec(),
        None => panic!("{rel} is not a reference file"),
    }
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `digest  path` lines.
fn sums(rel: &str) -> HashMap<String, String> {
    String::from_utf8(read(rel))
        .unwrap()
        .lines()
        .map(|l| {
            let (digest, path) = l.split_once("  ").unwrap();
            (path.to_owned(), digest.to_owned())
        })
        .collect()
}

/// Tab-separated rows after the header line, parsed as integers.
fn table(rel: &str) -> Vec<Vec<i64>> {
    String::from_utf8(read(rel))
        .unwrap()
        .lines()
        .skip(1)
        .map(|l| l.split('\t').map(|v| v.parse().unwrap()).collect())
        .collect()
}

const PACKAGES: [&str; 5] = ["small", "mid", "edge", "w8a8_k67", "w8a16_k4099"];

#[test]
fn files_match_their_digests() {
    let raw = sums("RAW-SHA256SUMS");
    assert_eq!(raw.len(), 25);
    for (path, digest) in &raw {
        assert_eq!(&sha256(&read(path)), digest, "{path}");
    }
}

#[test]
fn packages_load_and_encode_to_the_same_bytes() {
    let suite = sums("SHA256SUMS");
    for name in PACKAGES {
        let bytes = read(&format!("raw/{name}.scim"));
        assert_eq!(sha256(&bytes), suite[&format!("{name}.scim")], "{name}");
        let package = Package::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(package.encode(), bytes, "{name}");
    }
}

#[test]
fn first_rows_match_the_reference() {
    for name in ["small", "mid", "edge", "w8a8_k67"] {
        let package = Package::parse(&read(&format!("raw/{name}.scim"))).unwrap();
        let input = read(&format!("raw/{name}.head64.in"));
        let expected = read(&format!("raw/{name}.head64.out"));
        assert_eq!(input.len(), 64 * package.model.input_row_bytes());
        let mut out = Vec::new();
        package.model.run(&input, &mut out).unwrap();
        assert_eq!(out, expected, "{name}");
        // Row by row, and in reverse order, the bytes are the same.
        let row = package.model.input_row_bytes();
        let out_row = package.model.output_row_bytes();
        let mut reversed = Vec::new();
        for r in input.chunks(row).rev() {
            package.model.run(r, &mut reversed).unwrap();
        }
        let back: Vec<u8> = reversed.chunks(out_row).rev().flatten().copied().collect();
        assert_eq!(back, expected, "{name} reversed");
    }
}

#[test]
fn negative_packages_are_refused() {
    let expected = [
        ("over_bound", "exceeds 2147483647"),
        ("noncanonical_mn", "not normalized"),
        ("shift_range", "n 63"),
        ("truncated", "the header says"),
        ("ln_beta", "exceeds 2^30"),
        ("softmax_ds_i8", "shift 1 for I8"),
        ("softmax_ds_i16", "shift 9 for I16"),
        ("i32_head_segmented", "cannot be segmented"),
        ("i32_head_multiscale", "one weight scale"),
    ];
    let listed: Vec<String> = String::from_utf8(read("negatives.tsv"))
        .unwrap()
        .lines()
        .map(|l| l.split('\t').next().unwrap().to_owned())
        .collect();
    assert_eq!(listed.len(), expected.len());
    for (name, why) in expected {
        assert!(listed.iter().any(|l| l == name), "{name}");
        match Package::parse(&read(&format!("raw/neg/{name}.scim"))) {
            Ok(_) => panic!("{name}: accepted"),
            Err(e) => assert!(e.0.contains(why), "{name}: refused for {:?}", e.0),
        }
    }
}

#[test]
fn rescale_cases_match_the_reference() {
    let rows = table("ops/requant.tsv");
    assert!(rows.len() > 1000);
    for r in rows {
        let rq = Requant {
            m: r[1] as u16,
            n: r[2] as u8,
        };
        assert!(rq.is_valid(), "{r:?}");
        let out = Dtype::from_bits(r[3] as u8).unwrap();
        assert_eq!(i64::from(requant(r[0], rq, out)), r[4], "{r:?}");
    }
}

#[test]
fn division_and_square_root_cases_match_the_reference() {
    for r in table("ops/div_trunc.tsv") {
        assert_eq!(
            i64::from(div_trunc(r[0] as i32, r[1] as u32)),
            r[2],
            "{r:?}"
        );
    }
    for r in table("ops/isqrt.tsv") {
        assert_eq!(i64::from(isqrt(r[0] as u32)), r[1], "{r:?}");
    }
}

/// The `w8a8_k200000` case: one `Linear` layer of 200,000 `i8` features to
/// four `i16` outputs in segments of 65,536, whose package (800 KB) and
/// 4,096 request rows (819 MB) are not kept here. Both come from SplitMix64,
/// and the test checks the digests `SHA256SUMS` lists for the package, the
/// rows and the responses.
///
/// Arithmetic is on `u64`, wrapping. `mix(z)`: `z = (z ^ z >> 30) *
/// 0xBF58476D1CE4E5B9; z = (z ^ z >> 27) * 0x94D049BB133111EB; z ^ z >> 31`.
/// `draw(s, j) = mix(s + (j + 1) * 0x9E3779B97F4A7C15)` is output `j` of
/// SplitMix64 from state `s`, and `i8(d)` its top byte, two's complement.
/// A stream's state is `20261214 ^` the first eight bytes, little endian, of
/// the SHA-256 of its tag: `w8a8_k200000` for the package, `input:w8a8_k200000`
/// for the rows.
///
/// - Weights, channel by channel: −128; 127 for `k < 132104`, else 0; 127 in
///   even segments and −127 in odd ones; `i8(draw(P, k))`. Biases 0, −1024,
///   `(draw(P, 200000) >> 43) − 2^20` and `(draw(P, 200001) >> 43) − 2^20`.
///   Rescales (32768, 33), (32768, 32), (32768, 32), (56195, 24); weight
///   scales 0.01, request scale 1/64, response scale 0, operator name
///   `k200000`.
/// - Rows 0 to 18 are the boundary rows (`boundary_row`). Random row `r`,
///   file row `19 + r`, uses draws `r · 200001` on: the first selects small
///   values when it is a multiple of 10, then each feature `k` is
///   `((d >> 32) % 17) − 8` of draw `d = r · 200001 + 1 + k` in a small row,
///   `i8(d)` in another.
mod k200000 {
    use super::*;

    const FEATURES: usize = 200_000;
    const CHANNELS: usize = 4;
    const ROWS: usize = 4096;
    const BOUNDARY_ROWS: usize = 19;
    const SEGMENT: usize = 65_536;

    fn mix(mut z: u64) -> u64 {
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn draw(state: u64, j: u64) -> u64 {
        mix(state.wrapping_add((j + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)))
    }

    fn top_i8(d: u64) -> i8 {
        (d >> 56) as u8 as i8
    }

    fn state(tag: &str) -> u64 {
        let digest = Sha256::digest(tag.as_bytes());
        20_261_214 ^ u64::from_le_bytes(digest[..8].try_into().unwrap())
    }

    fn weight(package: u64, channel: usize, k: usize) -> i8 {
        match channel {
            0 => -128,
            1 if k < 132_104 => 127,
            1 => 0,
            2 if (k / SEGMENT).is_multiple_of(2) => 127,
            2 => -127,
            _ => top_i8(draw(package, k as u64)),
        }
    }

    fn package() -> Package {
        let stream = state("w8a8_k200000");
        let weights = (0..CHANNELS)
            .flat_map(|c| (0..FEATURES).map(move |k| weight(stream, c, k)))
            .collect();
        let random_bias = |j: u64| (draw(stream, j) >> 43) as i32 - (1 << 20);
        let linear = Linear {
            src: 0,
            dst: 1,
            weights,
            bias: alloc::vec![0, -1024, random_bias(200_000), random_bias(200_001)],
            segment: SEGMENT,
            requant: [(32_768, 33), (32_768, 32), (32_768, 32), (56_195, 24)]
                .map(|(m, n)| Requant { m, n })
                .to_vec(),
            scales: alloc::vec![0.01f32.to_bits(); CHANNELS],
        };
        let input = Value {
            scale: (1.0f32 / 64.0).to_bits(),
            ..Value::new(Dtype::I8, FEATURES)
        };
        let values = alloc::vec![input, Value::new(Dtype::I16, CHANNELS)];
        let model = Model::new(values, alloc::vec![Op::Linear(linear)], alloc::vec![1]).unwrap();
        Package {
            model,
            names: alloc::vec!["k200000".to_owned()],
        }
    }

    /// Row `row` of the first [`BOUNDARY_ROWS`]: zeros; all −128, 127 and
    /// −127; alternating −128 and 127 from either end; all 5 and all −3;
    /// `(k % 7) − 3`; −128 first and 127 last among zeros; then for each
    /// channel 127 where its weight is not negative and −128 elsewhere, and
    /// the opposite.
    fn boundary_row(package: u64, row: usize, x: &mut [i8]) {
        let (lo, hi) = (i8::MIN, i8::MAX);
        x.fill(0);
        for (k, x) in x.iter_mut().enumerate() {
            *x = match row {
                0 | 9 | 10 => 0,
                1 => lo,
                2 => hi,
                3 => -127,
                4 => [lo, hi][k % 2],
                5 => [hi, lo][k % 2],
                6 => 5,
                7 => -3,
                8 => (k % 7) as i8 - 3,
                _ => {
                    let c = (row - 11) / 2;
                    let up = weight(package, c, k) >= 0;
                    if up == (row - 11).is_multiple_of(2) {
                        hi
                    } else {
                        lo
                    }
                }
            };
        }
        match row {
            9 => x[0] = lo,
            10 => x[FEATURES - 1] = hi,
            _ => {}
        }
    }

    fn random_row(input: u64, r: usize, x: &mut [i8]) {
        let base = r as u64 * (FEATURES as u64 + 1);
        let small = draw(input, base).is_multiple_of(10);
        for (k, x) in x.iter_mut().enumerate() {
            let d = draw(input, base + 1 + k as u64);
            *x = if small {
                ((d >> 32) % 17) as i8 - 8
            } else {
                top_i8(d)
            };
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn generated_package_rows_and_responses_match_the_reference_digests() {
        let suite = sums("SHA256SUMS");
        let package = package();
        assert_eq!(state("w8a8_k200000"), 0x4D4F_2A9F_93BB_3E3D);
        assert_eq!(state("input:w8a8_k200000"), 0xBED9_263D_B1A8_9148);
        assert_eq!(draw(0, 0), 0xe220_a839_7b1d_cdaf);
        let bytes = package.encode();
        assert_eq!(bytes.len(), 800_276);
        assert_eq!(sha256(&bytes), suite["w8a8_k200000.scim"]);
        assert_eq!(Package::parse(&bytes).unwrap().encode(), bytes);

        let (weights, input) = (state("w8a8_k200000"), state("input:w8a8_k200000"));
        let mut rows = Sha256::new();
        let mut responses = Sha256::new();
        let mut batch = alloc::vec![0i8; 64 * FEATURES];
        let mut out = Vec::new();
        for first in (0..ROWS).step_by(64) {
            for (i, x) in batch.chunks_mut(FEATURES).enumerate() {
                match first + i {
                    row if row < BOUNDARY_ROWS => boundary_row(weights, row, x),
                    row => random_row(input, row - BOUNDARY_ROWS, x),
                }
            }
            let bytes: Vec<u8> = batch.iter().map(|&x| x as u8).collect();
            rows.update(&bytes);
            out.clear();
            package.model.run(&bytes, &mut out).unwrap();
            responses.update(&out);
        }
        let hex = |digest: &[u8]| -> String { digest.iter().map(|b| format!("{b:02x}")).collect() };
        assert_eq!(hex(&rows.finalize()), suite["w8a8_k200000.in"]);
        let responses = hex(&responses.finalize());
        assert_eq!(responses, suite["w8a8_k200000.out"]);
        let oracle = String::from_utf8(read("oracle.tsv")).unwrap();
        let listed: Vec<&str> = oracle
            .lines()
            .filter(|l| l.starts_with("w8a8_k200000\t"))
            .map(|l| l.rsplit('\t').next().unwrap())
            .collect();
        assert_eq!(listed.len(), 10);
        assert!(listed.iter().all(|&digest| digest == responses));
    }
}
