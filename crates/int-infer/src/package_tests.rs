//! Package files: every operator survives encoding, and every broken rule
//! of the layout refuses the file. The arithmetic rules are covered by the
//! reference vectors' negative packages (`reference_tests.rs`).

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::package::HEADER_BYTES;
use crate::*;

const IDENTITY: Requant = Requant { m: 32_768, n: 15 };

/// A graph that uses every operator, with two outputs of different types.
fn every_operator() -> Package {
    let mut lut = [0u16; 256];
    for (i, e) in lut.iter_mut().enumerate() {
        *e = (1000 - i as u16 * 3).max(1);
    }
    let mut table = [0i8; 256];
    for (i, t) in table.iter_mut().enumerate() {
        *t = (i as i32 - 128).clamp(-100, 100) as i8;
    }
    let v = Value::new;
    let values = vec![
        v(Dtype::I8, 7),  // 0: request row
        v(Dtype::I8, 3),  // 1: embedding
        v(Dtype::I8, 3),  // 2: linear
        v(Dtype::I8, 3),  // 3: relu
        v(Dtype::I8, 3),  // 4: lut
        v(Dtype::I8, 3),  // 5: resadd
        v(Dtype::I16, 3), // 6: layernorm
        v(Dtype::I16, 3), // 7: softmax
        v(Dtype::I8, 1),  // 8: masked sum of 3 items of 1
        v(Dtype::I8, 4),  // 9: concat
        v(Dtype::I32, 2), // 10: i32 head
        v(Dtype::I16, 2), // 11: segmented w8a16
    ];
    let ops = vec![
        Op::Embedding(Embedding {
            column: 6,
            dst: 1,
            table: vec![1, 2, 3, -4, -5, -6],
        }),
        Op::Linear(Linear {
            src: 0,
            dst: 2,
            weights: (0..21).map(|i| i as i8 - 10).collect(),
            bias: vec![-7, 0, 7],
            segment: 0,
            requant: vec![
                IDENTITY,
                Requant { m: 65_535, n: 20 },
                Requant { m: 1, n: 62 },
            ],
            scales: vec![0x3c00_0000, 0x3c80_0000, 0x3d00_0000],
        }),
        Op::Relu { src: 2, dst: 3 },
        Op::Lut {
            src: 3,
            dst: 4,
            table: Box::new(table),
        },
        Op::ResAdd { a: 4, b: 1, dst: 5 },
        Op::LayerNorm(LayerNorm {
            src: 5,
            dst: 6,
            gamma: vec![-32_768, 1, 32_767],
            beta: vec![1 << 30, 0, -(1 << 30)],
            requant: Requant { m: 40_000, n: 30 },
        }),
        Op::Softmax(Softmax {
            src: 6,
            dst: 7,
            shift: 8,
            lut: Box::new(lut),
        }),
        Op::MaskedSum(MaskedSum {
            src: 5,
            mask: 0,
            mask_column: 3,
            dst: 8,
            items: 3,
            requant: IDENTITY,
        }),
        Op::Concat {
            parts: vec![8, 4],
            dst: 9,
        },
        Op::Linear(Linear {
            src: 9,
            dst: 10,
            weights: vec![1, -1, 2, -2, 127, -128, 0, 3],
            bias: vec![i32::MIN + 100_000, i32::MAX - 100_000],
            segment: 0,
            requant: vec![],
            scales: vec![0x3c00_0000],
        }),
        Op::Linear(Linear {
            src: 7,
            dst: 11,
            weights: vec![-128, 127, 5, 9, -9, 1],
            bias: vec![3, -3],
            segment: 2,
            requant: vec![IDENTITY, IDENTITY],
            scales: vec![],
        }),
    ];
    let names = [
        "emb", "fc", "", "gelu", "res", "ln", "sm", "pool", "cat", "logits", "k3",
    ];
    Package {
        model: Model::new(values, ops, vec![10, 11, 9]).unwrap(),
        names: names.iter().map(|n| String::from(*n)).collect(),
    }
}

fn refused(bytes: &[u8], why: &str) {
    match Package::parse(bytes) {
        Ok(_) => panic!("accepted a package that should be refused ({why})"),
        Err(e) => assert!(e.0.contains(why), "refused for {:?}, expected {why:?}", e.0),
    }
}

/// `bytes` with the header's file length set to the actual length.
fn fix_len(mut bytes: Vec<u8>) -> Vec<u8> {
    let len = bytes.len() as u64;
    bytes[8..16].copy_from_slice(&len.to_le_bytes());
    bytes
}

/// Offset of operator 0's record: after the header and 12 values.
const OP0: usize = HEADER_BYTES + 12 * 12;

#[test]
fn every_operator_round_trips() {
    let package = every_operator();
    let bytes = package.encode();
    assert_eq!(bytes.len() % 4, 0);
    let parsed = Package::parse(&bytes).unwrap();
    assert_eq!(parsed, package);
    assert_eq!(parsed.encode(), bytes);
    let mut out = Vec::new();
    parsed
        .model
        .run(&[1, 2, 3, 0x80, 127, 0, 1], &mut out)
        .unwrap();
    assert_eq!(out.len(), package.model.output_row_bytes());
    assert_eq!(out.len(), 2 * 4 + 2 * 2 + 4);
}

#[test]
fn layout_errors_are_refused() {
    let good = every_operator().encode();
    refused(&good[..good.len() - 4], "the header says");
    refused(&fix_len(good[..good.len() - 4].to_vec()), "truncated");
    refused(&fix_len([good.as_slice(), &[0; 4]].concat()), "trailing");
    let mut magic = good.clone();
    magic[0] = b'X';
    refused(&magic, "not a model package");
    let mut format = good.clone();
    format[4] = 2;
    refused(&format, "format 2");
    let mut contract = good.clone();
    contract[6] = 2;
    refused(&contract, "contract 2");
    let mut flags = good.clone();
    flags[28] = 1;
    refused(&flags, "not 0");
    let mut no_ops = good.clone();
    no_ops[20..24].copy_from_slice(&0u32.to_le_bytes());
    refused(&no_ops, "0 operators");
    // Value 0: a reserved byte, then an unknown width.
    let mut reserved = good.clone();
    reserved[HEADER_BYTES + 1] = 1;
    refused(&reserved, "value 0: reserved");
    let mut bits = good.clone();
    bits[HEADER_BYTES] = 12;
    refused(&bits, "12 bits");
    // Operator 0 (`Embedding`, name "emb" padded to 4).
    let mut code = good.clone();
    code[OP0] = 42;
    refused(&code, "unknown opcode 42");
    let mut op_flags = good.clone();
    op_flags[OP0 + 2] = 1;
    refused(&op_flags, "operator 0: reserved");
    let mut body_len = good.clone();
    body_len[OP0 + 4] += 2;
    refused(&body_len, "body of");
    body_len[OP0 + 4] += 2;
    refused(&body_len, "operator 0");
    let mut padding = good.clone();
    padding[OP0 + 12 + 3] = b'x';
    refused(&padding, "operator 0: reserved or padding");
    let mut ascii = good.clone();
    ascii[OP0 + 12] = 0xe9;
    refused(&ascii, "not ASCII");
    // A record whose dtype disagrees with the value table.
    let mut table_bits = good.clone();
    table_bits[OP0 + 16 + 8] = 16;
    refused(&table_bits, "the value is I8");
    // The proof table: a changed value, then an unknown key.
    let proof_at = good.len() - 20; // the last item: key, value, limit
    let mut proof = good.clone();
    proof[proof_at + 4] ^= 1;
    refused(&proof, "differs from the loader's");
    let mut key = good.clone();
    key[proof_at..proof_at + 4].copy_from_slice(&99u32.to_le_bytes());
    refused(&key, "unknown key 99");
    let huge = vec![0u8; MAX_PACKAGE_BYTES + 1];
    refused(&huge, "at most");
}

#[test]
fn graph_errors_are_refused() {
    let v = Value::new;
    let relu = |src, dst| Op::Relu { src, dst };
    let model = |values: Vec<Value>, ops, outputs| Model::new(values, ops, outputs);
    let x = v(Dtype::I8, 2);
    assert!(model(vec![x, x], vec![relu(0, 1)], vec![1]).is_ok());
    // A value read before it is written, written twice, never written.
    assert!(model(vec![x, x, x], vec![relu(2, 1), relu(0, 2)], vec![1]).is_err());
    assert!(model(vec![x, x], vec![relu(0, 1), relu(0, 1)], vec![1]).is_err());
    assert!(model(vec![x, x, x], vec![relu(0, 1)], vec![1]).is_err());
    assert!(model(vec![x, x], vec![relu(0, 0)], vec![1]).is_err());
    // Outputs: none, out of range.
    assert!(model(vec![x, x], vec![relu(0, 1)], vec![]).is_err());
    assert!(model(vec![x, x], vec![relu(0, 1)], vec![2]).is_err());
    // A type or length change where the operator keeps them.
    assert!(model(vec![x, v(Dtype::I16, 2)], vec![relu(0, 1)], vec![1]).is_err());
    assert!(model(vec![x, v(Dtype::I8, 3)], vec![relu(0, 1)], vec![1]).is_err());
    // ResAdd of different scales; -0 and 0 are the same scale.
    let scaled = |scale| Value { scale, ..x };
    let add = |a: Value, b: Value| {
        model(
            vec![a, b, a],
            vec![relu(0, 1), Op::ResAdd { a: 0, b: 1, dst: 2 }],
            vec![2],
        )
    };
    assert!(add(scaled(0x3f80_0000), scaled(0x3f80_0000)).is_ok());
    assert!(add(scaled(0), scaled(0x8000_0000)).is_ok());
    assert!(add(scaled(0x3f80_0000), scaled(0x4000_0000)).is_err());
    assert!(add(scaled(0x7fc0_0000), scaled(0x7fc0_0000)).is_err());
}
