//! Unit tests of the primitives against their mathematical definitions
//! (computed independently in `i128`), and of the operators against a
//! naive reference written from the specification.

extern crate std;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use crate::graph::{FAST_BOUND, MAX_SEGMENT_I16, SEGMENT_BOUND};
use crate::*;

/// xorshift64*, for reproducible test data.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
}

/// `floor((acc·m + 2^(n−1)) / 2^n)`, saturated: the specification's
/// definition, not its sign–magnitude implementation.
fn requant_ref(acc: i64, rq: Requant, out: Dtype) -> i32 {
    let num = i128::from(acc) * i128::from(rq.m) + (1i128 << (rq.n - 1));
    let q = num.div_euclid(1i128 << rq.n);
    let max = i128::from(saturation(out));
    q.clamp(-max, max) as i32
}

fn normalized(rng: &mut Rng) -> Requant {
    match rng.range(0, 9) {
        0 => Requant {
            m: rng.range(1, 65_535) as u16,
            n: 62,
        },
        _ => Requant {
            m: rng.range(32_768, 65_535) as u16,
            n: rng.range(1, 62) as u8,
        },
    }
}

#[test]
fn requant_domain_and_normalization() {
    assert!(Requant { m: 32_768, n: 15 }.is_valid());
    assert!(Requant { m: 65_535, n: 1 }.is_valid());
    assert!(Requant { m: 1, n: 62 }.is_valid());
    assert!(!Requant { m: 32_767, n: 61 }.is_valid(), "not normalized");
    assert!(
        !Requant { m: 16_384, n: 14 }.is_valid(),
        "same scale as 32768/15"
    );
    assert!(!Requant { m: 0, n: 62 }.is_valid());
    assert!(!Requant { m: 40_000, n: 0 }.is_valid());
    assert!(!Requant { m: 40_000, n: 63 }.is_valid());
}

#[test]
fn requant_identity_scale_is_representable() {
    let identity = Requant { m: 32_768, n: 15 };
    for x in -32_767..=32_767 {
        assert_eq!(requant(x, identity, Dtype::I16), x as i32);
    }
}

#[test]
fn requant_edges_match_the_definition() {
    let accs = [
        0,
        1,
        -1,
        i64::from(i32::MIN),
        i64::from(i32::MAX),
        // K = 200,000 of -128 · 128: the widest W8A8 sum in the test suite.
        3_276_800_000,
        -3_276_800_000,
        // K = 262,144 W8A16 at full range plus a full-range bias.
        (1i64 << 40) + (1i64 << 31),
        -(1i64 << 40) - (1i64 << 31),
    ];
    for acc in accs {
        for n in [1u8, 2, 15, 16, 31, 32, 33, 47, 61, 62] {
            for m in [32_768u16, 32_769, 49_152, 65_535] {
                let rq = Requant { m, n };
                for out in [Dtype::I8, Dtype::I16] {
                    assert_eq!(
                        requant(acc, rq, out),
                        requant_ref(acc, rq, out),
                        "acc {acc}, m {m}, n {n}, {out:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn requant_ties_round_toward_positive_infinity() {
    // m/2^n = 1/2 exactly: ±(2k+1)/2 are ties.
    let half = Requant { m: 32_768, n: 16 };
    assert_eq!(requant(1, half, Dtype::I16), 1); // 0.5 → 1
    assert_eq!(requant(-1, half, Dtype::I16), 0); // -0.5 → 0
    assert_eq!(requant(3, half, Dtype::I16), 2); // 1.5 → 2
    assert_eq!(requant(-3, half, Dtype::I16), -1); // -1.5 → -1
    assert_eq!(requant(5, half, Dtype::I16), 3);
    assert_eq!(requant(-5, half, Dtype::I16), -2);
}

#[test]
fn requant_saturates_wide_magnitudes_before_narrowing() {
    // n < 32 with a wide accumulator: the magnitude's high word is set and
    // must saturate, never wrap to the other sign.
    let rq = Requant { m: 65_535, n: 1 };
    assert_eq!(requant(3_276_800_000, rq, Dtype::I16), 32_767);
    assert_eq!(requant(-3_276_800_000, rq, Dtype::I16), -32_767);
    assert_eq!(requant(1 << 40, rq, Dtype::I8), 127);
    assert_eq!(requant(-(1 << 40), rq, Dtype::I8), -127);
    // Narrow symmetric: -128 and -32768 are never written.
    let identity = Requant { m: 32_768, n: 15 };
    assert_eq!(requant(-128, identity, Dtype::I8), -127);
    assert_eq!(requant(-32_768, identity, Dtype::I16), -32_767);
}

#[test]
fn requant_random_matches_the_definition() {
    let mut rng = Rng(0x2026_1214);
    for _ in 0..200_000 {
        let rq = normalized(&mut rng);
        let acc = match rng.range(0, 3) {
            0 => rng.range(-(1 << 20), 1 << 20),
            1 => rng.range(i64::from(i32::MIN), i64::from(i32::MAX)),
            _ => rng.range(-(1 << 41), 1 << 41),
        };
        let out = if rng.next() & 1 == 0 {
            Dtype::I8
        } else {
            Dtype::I16
        };
        assert_eq!(
            requant(acc, rq, out),
            requant_ref(acc, rq, out),
            "{acc} {rq:?}"
        );
    }
}

#[test]
fn div_trunc_truncates_toward_zero() {
    assert_eq!(div_trunc(7, 2), 3);
    assert_eq!(div_trunc(-7, 2), -3);
    assert_eq!(div_trunc(-1, 3), 0);
    assert_eq!(div_trunc(-6, 3), -2);
    assert_eq!(div_trunc(i32::MIN, 1), i32::MIN);
    assert_eq!(div_trunc(i32::MIN, 2), -(1 << 30));
    assert_eq!(div_trunc(i32::MAX, 1), i32::MAX);
    let mut rng = Rng(7);
    for _ in 0..100_000 {
        let a = rng.range(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let b = rng.range(1, 70_000) as u32;
        let expected = (i64::from(a) / i64::from(b)) as i32; // Rust `/` truncates
        assert_eq!(div_trunc(a, b), expected);
    }
}

#[test]
fn isqrt_is_floor_sqrt() {
    for k in 0u32..=65_535 {
        let sq = k * k;
        assert_eq!(isqrt(sq), k);
        if sq > 0 {
            assert_eq!(isqrt(sq - 1), k - 1, "k² - 1 for k = {k}");
        }
        if k < 65_535 {
            assert_eq!(
                isqrt(sq + 1),
                if k == 0 { 1 } else { k },
                "k² + 1 for k = {k}"
            );
        }
    }
    assert_eq!(isqrt(u32::MAX), 65_535);
    assert_eq!(isqrt(65_026), 255);
}

// --- operators -------------------------------------------------------------

fn requants(rng: &mut Rng, n: usize) -> Vec<Requant> {
    (0..n)
        .map(|_| Requant {
            m: rng.range(32_768, 65_535) as u16,
            n: rng.range(8, 24) as u8,
        })
        .collect()
}

fn i8s(rng: &mut Rng, n: usize) -> Vec<i8> {
    (0..n).map(|_| rng.range(-128, 127) as i8).collect()
}

fn bytes_of(dtype: Dtype, values: &[i32]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in values {
        dtype.write(*v, &mut out);
    }
    out
}

fn run(model: &Model, rows: &[Vec<i32>]) -> Vec<u8> {
    let input: Vec<u8> = rows
        .iter()
        .flat_map(|r| bytes_of(model.input().dtype, r))
        .collect();
    let mut out = Vec::new();
    model.run(&input, &mut out).unwrap();
    out
}

/// The naive reference for `Linear`: exact `i128` dot products.
fn linear_ref(x: &[i32], weights: &[i8], bias: &[i32], params: &[Requant], out: Dtype) -> Vec<i32> {
    let k = x.len();
    weights
        .chunks_exact(k)
        .enumerate()
        .map(|(o, row)| {
            let acc: i128 = row
                .iter()
                .zip(x)
                .map(|(w, v)| i128::from(*w) * i128::from(*v))
                .sum::<i128>()
                + i128::from(bias[o]);
            requant_ref(acc as i64, params[o], out)
        })
        .collect()
}

fn linear_model(
    input: Value,
    outputs: usize,
    weights: Vec<i8>,
    bias: Vec<i32>,
    segment: usize,
    requant: Vec<Requant>,
    out: Dtype,
) -> Result<Model, ModelError> {
    Model::new(
        vec![input, Value::new(out, outputs)],
        vec![Op::Linear(Linear {
            src: 0,
            dst: 1,
            weights,
            bias,
            segment,
            requant,
            scales: vec![],
        })],
        vec![1],
    )
}

/// A model of one operator from value 0 to value 1.
fn single(input: Value, ops: Vec<Op>, output: Value) -> Result<Model, ModelError> {
    assert_eq!(ops.len(), 1);
    Model::new(vec![input, output], ops, vec![1])
}

#[test]
fn linear_fast_path_matches_exact_dot_products() {
    let mut rng = Rng(11);
    let (k, o) = (67, 5);
    let weights = i8s(&mut rng, k * o);
    let bias: Vec<i32> = (0..o)
        .map(|_| rng.range(-1 << 20, 1 << 20) as i32)
        .collect();
    let params = requants(&mut rng, o);
    let model = linear_model(
        Value::new(Dtype::I8, k),
        o,
        weights.clone(),
        bias.clone(),
        0,
        params.clone(),
        Dtype::I8,
    )
    .unwrap();
    let mut rows: Vec<Vec<i32>> = (0..32)
        .map(|_| (0..k).map(|_| rng.range(-128, 127) as i32).collect())
        .collect();
    rows.push(vec![-128; k]); // full −128: the input range is the full signed range
    rows.push(vec![127; k]);
    rows.push(vec![0; k]);
    let out = run(&model, &rows);
    let expected: Vec<u8> = rows
        .iter()
        .flat_map(|x| {
            bytes_of(
                Dtype::I8,
                &linear_ref(x, &weights, &bias, &params, Dtype::I8),
            )
        })
        .collect();
    assert_eq!(out, expected);
}

#[test]
fn linear_segments_add_exactly_and_bias_once() {
    // W8A16 K = 4,099: 16 segments of 256 and a 3-term tail.
    let mut rng = Rng(13);
    let (k, o) = (4_099, 3);
    // Each segment of 256 i8 weights at A_max 32768 must stay ≤ 2^30:
    // |w| ≤ 127 gives 256·127·32768 = 1,065,353,216 < 2^30.
    let weights: Vec<i8> = (0..k * o).map(|_| rng.range(-127, 127) as i8).collect();
    let bias = vec![i32::MAX, i32::MIN, 12_345];
    let params = vec![
        Requant { m: 65_535, n: 40 },
        Requant { m: 32_768, n: 30 },
        Requant { m: 50_000, n: 62 },
    ];
    let model = linear_model(
        Value::new(Dtype::I16, k),
        o,
        weights.clone(),
        bias.clone(),
        MAX_SEGMENT_I16,
        params.clone(),
        Dtype::I16,
    )
    .unwrap();
    let rows: Vec<Vec<i32>> = vec![
        vec![-32_768; k],
        vec![32_767; k],
        (0..k)
            .map(|i| if i % 2 == 0 { 32_767 } else { -32_768 })
            .collect(),
        (0..k).map(|_| rng.range(-32_768, 32_767) as i32).collect(),
    ];
    let out = run(&model, &rows);
    let expected: Vec<u8> = rows
        .iter()
        .flat_map(|x| {
            bytes_of(
                Dtype::I16,
                &linear_ref(x, &weights, &bias, &params, Dtype::I16),
            )
        })
        .collect();
    assert_eq!(out, expected);
}

#[test]
fn linear_segment_cancellation_and_wide_sum() {
    // Two segments that cancel exactly, and a W8A8 sum past 2^31.
    let k = 8;
    let weights: Vec<i8> = vec![127, 127, 127, 127, -127, -127, -127, -127];
    let model = linear_model(
        Value::new(Dtype::I8, k),
        1,
        weights.clone(),
        vec![0],
        4,
        vec![Requant { m: 32_768, n: 15 }],
        Dtype::I16,
    )
    .unwrap();
    assert_eq!(run(&model, &[vec![100; k]]), bytes_of(Dtype::I16, &[0]));

    // K = 200,000 of (−128)·(−128) = 3,276,800,000 > 2^31: four segments,
    // the last of 3,392 terms; rescaled by 2^-17 to 25,000.
    let k = 200_000;
    let model = linear_model(
        Value::new(Dtype::I8, k),
        1,
        vec![-128; k],
        vec![0],
        65_536,
        vec![Requant { m: 32_768, n: 32 }],
        Dtype::I16,
    )
    .unwrap();
    let out = run(&model, &[vec![-128; k]]);
    assert_eq!(out, bytes_of(Dtype::I16, &[25_000]));
}

#[test]
fn linear_rejects_unproven_rows() {
    // K = 512, all weights 127, bias 2^24, at the full A_max 32768:
    // 512·127·32768 + 2^24 = 2^31, one past i32 — must be segmented.
    let k = 512;
    let rq = vec![Requant { m: 32_768, n: 30 }];
    let unsegmented = linear_model(
        Value::new(Dtype::I16, k),
        1,
        vec![127; k],
        vec![1 << 24],
        0,
        rq.clone(),
        Dtype::I16,
    );
    assert!(unsegmented.is_err());
    let segmented = linear_model(
        Value::new(Dtype::I16, k),
        1,
        vec![127; k],
        vec![1 << 24],
        256,
        rq.clone(),
        Dtype::I16,
    );
    assert!(segmented.is_ok());
    // A segment over its length limit. At the limits (65,536 for i8, 256
    // for i16) a segment of full-range weights sums to exactly 2^30.
    assert!(
        linear_model(
            Value::new(Dtype::I16, k),
            1,
            vec![127; k],
            vec![0],
            512,
            rq.clone(),
            Dtype::I16
        )
        .is_err()
    );
    assert!(
        linear_model(
            Value::new(Dtype::I16, k),
            1,
            vec![-128; k],
            vec![0],
            256,
            rq.clone(),
            Dtype::I16
        )
        .is_ok()
    );
    // A non-normalized rescale.
    assert!(
        linear_model(
            Value::new(Dtype::I8, 4),
            1,
            vec![1; 4],
            vec![0],
            0,
            vec![Requant { m: 16_384, n: 14 }],
            Dtype::I8
        )
        .is_err()
    );
    assert_eq!(FAST_BOUND, i32::MAX as u64);
    assert_eq!(SEGMENT_BOUND, 1 << 30);
}

#[test]
fn i32_head_outputs_the_accumulator() {
    let input = Value::new(Dtype::I8, 3);
    let head = |segment, scales: Vec<u32>| {
        single(
            input,
            vec![Op::Linear(Linear {
                src: 0,
                dst: 1,
                weights: vec![1, -2, 3, -128, -128, -128],
                bias: vec![10, -1],
                segment,
                requant: vec![],
                scales,
            })],
            Value::new(Dtype::I32, 2),
        )
    };
    let model = head(0, vec![0x3c00_0000]).unwrap();
    assert_eq!(
        run(&model, &[vec![-128, 5, 7]]),
        bytes_of(Dtype::I32, &[-128 - 10 + 21 + 10, (128 - 5 - 7) * 128 - 1])
    );
    assert!(head(2, vec![0]).is_err(), "a segmented head");
    assert!(head(0, vec![]).is_err(), "a head without its scale");
    assert!(
        head(0, vec![0, 0]).is_err(),
        "a head with a scale per channel"
    );
    // Nothing reads an i32 head.
    let read = Model::new(
        vec![input, Value::new(Dtype::I32, 1), Value::new(Dtype::I32, 1)],
        vec![
            Op::Linear(Linear {
                src: 0,
                dst: 1,
                weights: vec![1, 1, 1],
                bias: vec![0],
                segment: 0,
                requant: vec![],
                scales: vec![0],
            }),
            Op::Relu { src: 1, dst: 2 },
        ],
        vec![2],
    );
    assert!(read.is_err());
}

#[test]
fn softmax_matches_the_definition() {
    let mut lut = [0u16; 256];
    for (i, e) in lut.iter_mut().enumerate() {
        *e = (65_535u32 >> (i / 16)).max(1) as u16;
    }
    let model = |dtype, len, shift| {
        single(
            Value::new(dtype, len),
            vec![Op::Softmax(Softmax {
                src: 0,
                dst: 1,
                shift,
                lut: Box::new(lut),
            })],
            Value::new(Dtype::I16, len),
        )
    };
    let m8 = model(Dtype::I8, 4, 0).unwrap();
    let x = [-128, 127, 0, 127];
    let exps: Vec<u32> = x
        .iter()
        .map(|v| u32::from(lut[((127 - v) as usize).min(255)]))
        .collect();
    let sum: u32 = exps.iter().sum();
    let expected: Vec<i32> = exps.iter().map(|e| (e * 32_767 / sum) as i32).collect();
    assert_eq!(run(&m8, &[x.to_vec()]), bytes_of(Dtype::I16, &expected));
    // A single element is 32767.
    assert_eq!(
        run(&model(Dtype::I8, 1, 0).unwrap(), &[vec![-5]]),
        bytes_of(Dtype::I16, &[32_767])
    );
    // i16 input with a shift; the index is capped at 255.
    let m16 = model(Dtype::I16, 2, 8).unwrap();
    let out = run(&m16, &[vec![-32_768, 32_767]]);
    let (e0, e1) = (u32::from(lut[255]), u32::from(lut[0]));
    assert_eq!(
        out,
        bytes_of(
            Dtype::I16,
            &[
                (e0 * 32_767 / (e0 + e1)) as i32,
                (e1 * 32_767 / (e0 + e1)) as i32
            ]
        )
    );
    // Shift rules and the table's first entry.
    assert!(model(Dtype::I8, 4, 1).is_err());
    assert!(model(Dtype::I16, 4, 9).is_err());
    let mut zero = lut;
    zero[0] = 0;
    assert!(
        single(
            Value::new(Dtype::I8, 2),
            vec![Op::Softmax(Softmax {
                src: 0,
                dst: 1,
                shift: 0,
                lut: Box::new(zero)
            })],
            Value::new(Dtype::I16, 2)
        )
        .is_err()
    );
    assert!(model(Dtype::I8, 4097, 0).is_err());
}

fn layer_norm_ref(x: &[i32], gamma: &[i16], beta: &[i32], rq: Requant, out: Dtype) -> Vec<i32> {
    let d = x.len() as i64;
    let trunc = |a: i64, b: i64| a / b; // Rust `/` on i64 truncates
    let mean = trunc(x.iter().map(|v| i64::from(*v)).sum(), d);
    let var = trunc(x.iter().map(|v| (i64::from(*v) - mean).pow(2)).sum(), d);
    let sigma = ((var + 1) as f64).sqrt().floor() as i64; // exact for these magnitudes
    x.iter()
        .zip(gamma.iter().zip(beta))
        .map(|(v, (g, b))| {
            let q = trunc((i64::from(*v) - mean) * i64::from(*g), sigma);
            requant_ref(q + i64::from(*b), rq, out)
        })
        .collect()
}

#[test]
fn layer_norm_matches_the_definition() {
    let mut rng = Rng(17);
    let d = 37;
    let gamma: Vec<i16> = (0..d)
        .map(|i| {
            if i == 0 {
                -32_768
            } else {
                rng.range(-32_768, 32_767) as i16
            }
        })
        .collect();
    let mut beta: Vec<i32> = (0..d)
        .map(|_| rng.range(-(1 << 20), 1 << 20) as i32)
        .collect();
    beta[1] = 1 << 30;
    beta[2] = -(1 << 30);
    let rq = Requant { m: 40_000, n: 20 };
    let model = single(
        Value::new(Dtype::I8, d),
        vec![Op::LayerNorm(LayerNorm {
            src: 0,
            dst: 1,
            gamma: gamma.clone(),
            beta: beta.clone(),
            requant: rq,
        })],
        Value::new(Dtype::I16, d),
    )
    .unwrap();
    let rows: Vec<Vec<i32>> = vec![
        vec![-128; d], // constant row: var = 0, σ = 1
        vec![7; d],
        (0..d)
            .map(|i| if i % 2 == 0 { 127 } else { -128 })
            .collect(),
        (0..d).map(|_| rng.range(-128, 127) as i32).collect(),
    ];
    let out = run(&model, &rows);
    let expected: Vec<u8> = rows
        .iter()
        .flat_map(|x| {
            bytes_of(
                Dtype::I16,
                &layer_norm_ref(x, &gamma, &beta, rq, Dtype::I16),
            )
        })
        .collect();
    assert_eq!(out, expected);
    // |β| over 2^30.
    let mut big = beta.clone();
    big[3] = (1 << 30) + 1;
    assert!(
        single(
            Value::new(Dtype::I8, d),
            vec![Op::LayerNorm(LayerNorm {
                src: 0,
                dst: 1,
                gamma,
                beta: big,
                requant: rq,
            })],
            Value::new(Dtype::I16, d),
        )
        .is_err()
    );
}

#[test]
fn deep_sets_graph_runs_end_to_end() {
    // Input: an id column, then 3 set members of 2 features and a mask.
    // value 0: [id, f00, f01, f10, f11, f20, f21, m0, m1, m2] (i8, 10)
    let identity = Requant { m: 32_768, n: 15 };
    let mut lut = [0i8; 256];
    for (i, v) in lut.iter_mut().enumerate() {
        *v = ((i as i32 - 128) / 2) as i8;
    }
    let pick_layer = |dst, columns: &[usize]| {
        Op::Linear(Linear {
            src: 0,
            dst,
            weights: pick(10, columns),
            bias: vec![0; columns.len()],
            segment: 0,
            requant: vec![identity; columns.len()],
            scales: vec![],
        })
    };
    let values = [10, 2, 6, 3, 2, 4, 4, 4, 4]
        .into_iter()
        .map(|len| Value::new(Dtype::I8, len))
        .collect();
    let ops = vec![
        // 1: embedding of the id, dim 2
        Op::Embedding(Embedding {
            column: 0,
            dst: 1,
            table: vec![1, 2, -3, 4, 100, -100],
        }),
        // 2: features (a Linear picking 6 entries)
        pick_layer(2, &[1, 2, 3, 4, 5, 6]),
        // 3: a copy of the request row's mask columns
        pick_layer(3, &[7, 8, 9]),
        // 4: pooled features, masked by columns 7..10 of the request row
        Op::MaskedSum(MaskedSum {
            src: 2,
            mask: 0,
            mask_column: 7,
            dst: 4,
            items: 3,
            requant: identity,
        }),
        // 5: [embedding, pooled], 6: relu, 7: lut, 8: residual
        Op::Concat {
            parts: vec![1, 4],
            dst: 5,
        },
        Op::Relu { src: 5, dst: 6 },
        Op::Lut {
            src: 6,
            dst: 7,
            table: Box::new(lut),
        },
        Op::ResAdd { a: 7, b: 5, dst: 8 },
    ];
    let model = Model::new(values, ops, vec![8, 3]).unwrap();
    let row = vec![2, 10, -20, 100, 100, 5, 5, 1, 1, 0];
    // embedding [100, -100]; pooled [110, 80]; concat [100, -100, 110, 80];
    // relu [100, 0, 110, 80]; lut x/2 [50, 0, 55, 40]; + concat saturated;
    // then the second output, the mask copy.
    assert_eq!(
        run(&model, core::slice::from_ref(&row)),
        bytes_of(Dtype::I8, &[127, -100, 127, 120, 1, 1, 0])
    );
    assert_eq!(model.output_row_bytes(), 7);
    // Static work: 2 + 60 + 30 + 6 + 4 + 4 + 4 + 4.
    assert_eq!(model.static_work(), 114);
    // An index past the table is refused, naming the row.
    let mut bad = row;
    bad[0] = 3;
    let input: Vec<u8> = bytes_of(Dtype::I8, &[vec![0; 10], bad].concat());
    assert_eq!(
        model.check_input(&input),
        Err(Refusal::EmbeddingIndex {
            row: 1,
            column: 0,
            index: 3
        })
    );
}

fn pick(k: usize, columns: &[usize]) -> Vec<i8> {
    columns
        .iter()
        .flat_map(|c| (0..k).map(move |i| i8::from(i == *c)))
        .collect()
}

#[test]
fn rows_are_independent_of_batching_and_order() {
    let mut rng = Rng(19);
    let (k, o) = (24, 64);
    let model = linear_model(
        Value::new(Dtype::I8, k),
        o,
        i8s(&mut rng, k * o),
        (0..o).map(|_| rng.range(-1000, 1000) as i32).collect(),
        0,
        requants(&mut rng, o),
        Dtype::I8,
    )
    .unwrap();
    let rows: Vec<Vec<i32>> = (0..64)
        .map(|_| (0..k).map(|_| rng.range(-128, 127) as i32).collect())
        .collect();
    let whole = run(&model, &rows);
    let one_by_one: Vec<u8> = rows
        .iter()
        .flat_map(|r| run(&model, core::slice::from_ref(r)))
        .collect();
    assert_eq!(whole, one_by_one);
    let reversed: Vec<Vec<i32>> = rows.iter().rev().cloned().collect();
    let back: Vec<u8> = run(&model, &reversed)
        .chunks(o)
        .rev()
        .flatten()
        .copied()
        .collect();
    assert_eq!(whole, back);
}

#[test]
fn sizes_past_a_32_bit_usize_are_refused_on_every_target() {
    let why = |values: Vec<Value>, ops: Vec<Op>, outputs: Vec<usize>| {
        Model::new(values, ops, outputs).unwrap_err().why
    };
    // An i16 value of 2^31 elements: 2^32 bytes, which a 32-bit row size
    // would wrap to 0.
    let huge = Value::new(Dtype::I16, 1 << 31);
    let embedding = Op::Embedding(Embedding {
        column: 0,
        dst: 1,
        table: vec![0],
    });
    let err = why(
        vec![Value::new(Dtype::I8, 1), huge],
        vec![embedding],
        vec![1],
    );
    assert!(err.contains("value 1 has 4294967296 bytes"), "{err}");
    // Three parts of 2^31 − 1 add up to 2^31 − 3 modulo 2^32.
    let part = Value::new(Dtype::I8, i32::MAX as usize);
    let err = why(
        vec![part, Value::new(Dtype::I8, i32::MAX as usize - 2)],
        vec![Op::Concat {
            parts: vec![0, 0, 0],
            dst: 1,
        }],
        vec![1],
    );
    assert!(err.contains("do not add up"), "{err}");
    // 256 outputs of 2^24 bytes: a 2^32-byte response row.
    let row = Value::new(Dtype::I8, 1 << 24);
    let err = why(
        vec![row, row],
        vec![Op::Relu { src: 0, dst: 1 }],
        vec![1; 256],
    );
    assert!(err.contains("response row of 4294967296 bytes"), "{err}");
}

#[test]
fn the_layer_norm_square_root_trace_is_the_constant() {
    use crate::graph::{LN_ISQRT_IN, LN_ISQRT_TRACE, isqrt_trace};
    assert_eq!(isqrt_trace(LN_ISQRT_IN as u32), LN_ISQRT_TRACE);
}

fn matrix(inner: usize) -> BatchMatMul {
    BatchMatMul {
        a: 0,
        b: 0,
        dst: 1,
        batch: 1,
        rows: 1,
        inner,
        cols: 1,
        requant: Requant { m: 32768, n: 15 },
    }
}

#[test]
fn batched_products_and_contract_round_trip() {
    let model = Model::new(
        vec![Value::new(Dtype::I8, 8), Value::new(Dtype::I8, 8)],
        vec![Op::BatchMatMul(BatchMatMul {
            batch: 2,
            rows: 2,
            cols: 2,
            ..matrix(2)
        })],
        vec![1],
    )
    .unwrap();
    assert_eq!(model.static_work(), 16);
    let package = Package {
        model,
        names: vec![Default::default()],
    };
    let mut bytes = package.encode();
    assert_eq!(bytes[6], 2);
    let parsed = Package::parse(&bytes).unwrap();
    assert_eq!(parsed, package);
    let mut out = Vec::new();
    parsed
        .model
        .run(&[1, 2, 3, 4, 128, 0, 0, 2], &mut out)
        .unwrap();
    assert_eq!(out, [7, 10, 15, 22, 127, 0, 0, 4]);
    bytes[6] = 1;
    assert!(Package::parse(&bytes).is_err());
}

#[test]
fn batch_product_full_range_limits() {
    let build = |m: BatchMatMul| {
        Model::new(
            vec![Value::new(Dtype::I8, m.inner), Value::new(Dtype::I8, 1)],
            vec![Op::BatchMatMul(m)],
            vec![1],
        )
    };
    assert!(build(matrix(131071)).is_ok());
    assert!(build(matrix(131072)).unwrap_err().why.contains("bound"));
    assert!(
        build(BatchMatMul {
            batch: usize::MAX,
            ..matrix(2)
        })
        .is_err()
    );
    assert!(
        build(BatchMatMul {
            cols: 0,
            ..matrix(2)
        })
        .is_err()
    );
    assert!(
        build(BatchMatMul {
            requant: Requant { m: 0, n: 15 },
            ..matrix(2)
        })
        .is_err()
    );
}

#[test]
fn probability_times_value() {
    let build = |k| {
        Model::new(
            vec![
                Value::new(Dtype::I8, k),
                Value::new(Dtype::I16, k),
                Value::new(Dtype::I8, 1),
            ],
            vec![
                Op::Softmax(Softmax {
                    src: 0,
                    dst: 1,
                    shift: 0,
                    lut: Box::new([1; 256]),
                }),
                Op::BatchMatMul(BatchMatMul {
                    a: 1,
                    dst: 2,
                    requant: Requant { m: 32768, n: 30 },
                    ..matrix(k)
                }),
            ],
            vec![2],
        )
    };
    assert!(build(511).is_ok());
    assert!(build(512).unwrap_err().why.contains("bound"));
    let model = build(64).unwrap();
    assert_eq!(model.proofs()[1][1].value, 268435456);
    let mut out = Vec::new();
    model.run(&[128; 64], &mut out).unwrap();
    assert_eq!(out, [129]);
}

fn attention() -> (Vec<Value>, Vec<Op>) {
    let mut values = vec![Value::new(Dtype::I8, 4); 9];
    values[0].len = 8;
    values[7].dtype = Dtype::I16;
    let identity = Requant { m: 32768, n: 15 };
    let product = |a, b, dst, requant| {
        Op::BatchMatMul(BatchMatMul {
            a,
            b,
            dst,
            batch: 1,
            rows: 2,
            inner: 2,
            cols: 2,
            requant,
        })
    };
    let ops = vec![
        Op::Gather {
            src: 0,
            dst: 1,
            indices: vec![0, 1, 2, 3],
        },
        Op::Gather {
            src: 0,
            dst: 2,
            indices: vec![4, 5, 6, 7],
        },
        Op::GroupLinear {
            groups: 2,
            layer: Linear {
                src: 1,
                dst: 3,
                weights: vec![1, 1, 1, -1],
                bias: vec![0; 2],
                segment: 0,
                requant: vec![identity; 2],
                scales: vec![0],
            },
        },
        Op::GroupLayerNorm {
            groups: 2,
            layer: LayerNorm {
                src: 3,
                dst: 4,
                gamma: vec![2; 2],
                beta: vec![0; 2],
                requant: identity,
            },
        },
        Op::Gather {
            src: 4,
            dst: 5,
            indices: vec![0, 2, 1, 3],
        },
        product(4, 5, 6, identity),
        Op::MaskedSoftmax {
            groups: 2,
            mask: 2,
            layer: Softmax {
                src: 6,
                dst: 7,
                shift: 0,
                lut: Box::new(core::array::from_fn(|i| 256 >> i.min(8))),
            },
        },
        product(7, 4, 8, Requant { m: 32768, n: 30 }),
    ];
    (values, ops)
}

#[test]
fn attention_reference_rows() {
    let (values, ops) = attention();
    let model = Model::new(values, ops, (3..=8).collect()).unwrap();
    assert_eq!(model.static_work(), 44);
    let package = Package {
        model,
        names: vec![Default::default(); 8],
    };
    let parsed = Package::parse(&package.encode()).unwrap();
    assert_eq!(parsed, package);
    for line in include_str!("reference/attention.tsv").lines() {
        let data: Vec<i16> = line
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let input: Vec<u8> = data[..8].iter().map(|v| *v as u8).collect();
        let mut expected: Vec<u8> = data[8..24].iter().map(|v| *v as u8).collect();
        for v in &data[24..28] {
            expected.extend(v.to_le_bytes());
        }
        expected.extend(data[28..].iter().map(|v| *v as u8));
        let mut out = Vec::new();
        parsed.model.run(&input, &mut out).unwrap();
        assert_eq!(out, expected, "{line}");
    }
}

#[test]
fn shared_key_mask_preserves_minimum_and_excludes_maximum() {
    let (mut values, mut ops) = attention();
    values[2].len = 2;
    ops[1] = Op::Gather {
        src: 0,
        dst: 2,
        indices: vec![4, 5],
    };
    if let Op::MaskedSoftmax { layer, .. } = &mut ops[6] {
        layer.src = 1;
    }
    let model = Model::new(values, ops, vec![7]).unwrap();
    let mut out = Vec::new();
    model
        .run(&[128, 127, 128, 127, 1, 0, 0, 0], &mut out)
        .unwrap();
    assert_eq!(out, [255, 127, 0, 0, 255, 127, 0, 0]);
}

#[test]
fn invalid_attention_shapes_and_parameters() {
    let (values, ops) = attention();
    let reject = |ops| assert!(Model::new(values.clone(), ops, vec![8]).is_err());
    for groups in [0, 3, usize::MAX] {
        for i in [2, 3, 6] {
            let mut bad = ops.clone();
            match &mut bad[i] {
                Op::GroupLinear { groups: g, .. }
                | Op::GroupLayerNorm { groups: g, .. }
                | Op::MaskedSoftmax { groups: g, .. } => *g = groups,
                _ => unreachable!(),
            }
            reject(bad);
        }
    }
    let mut bad = ops.clone();
    if let Op::Gather { indices, .. } = &mut bad[0] {
        indices[0] = 8;
    }
    reject(bad);
    let mut bad = ops.clone();
    if let Op::MaskedSoftmax { mask, .. } = &mut bad[6] {
        *mask = 0;
    }
    reject(bad);
    let mut bad = ops.clone();
    if let Op::MaskedSoftmax { layer, .. } = &mut bad[6] {
        layer.lut[0] = 0;
    }
    reject(bad);
    let mut bad = ops;
    if let Op::GroupLinear { layer, .. } = &mut bad[2] {
        layer.bias[0] = i32::MAX;
    }
    reject(bad);
}

#[path = "reference/encoder.rs"]
mod encoder;

#[test]
fn full_attention_encoder_fits_one_submission() {
    let (package, input) = encoder::encoder();
    let bytes = package.encode();
    let parsed = Package::parse(&bytes).unwrap();
    assert_eq!(parsed.encode(), bytes);
    let m = &parsed.model;
    // Per block: four layout copies, two residuals and two norms,
    // four heads of masked probabilities, one feed-forward activation.
    let work = 5_242_880 + 2 * (8 * 4096 + 16384 + 8192) + 4160 + 3072 + 64;
    assert_eq!(m.static_work(), work);
    assert!(m.static_work() <= 8_000_000);
    assert_eq!(m.input_row_bytes() + m.output_row_bytes(), 7233);
    let mut output = Vec::new();
    m.run(&input, &mut output).unwrap();
    assert_eq!(output.len(), 3073);
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest([bytes, input, output].concat());
    assert_eq!(
        digest.as_slice(),
        &[
            0x7c, 0x38, 0x74, 0xe0, 0x51, 0xe0, 0xd1, 0xec, 0xc0, 0xed, 0x65, 0x0f, 0x77, 0xc5,
            0x32, 0x82, 0x14, 0x1e, 0xa3, 0x35, 0x99, 0x8d, 0x34, 0x89, 0x86, 0xab, 0x3d, 0xa9,
            0x56, 0x58, 0x78, 0x80
        ]
    );
}
