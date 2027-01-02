//! Two attention blocks over 64 tokens with four heads and a 128-wide feed-forward layer.
use super::*;
use alloc::{boxed::Box, vec, vec::Vec};

const UNIT: Requant = Requant { m: 32768, n: 15 };

#[derive(Default)]
struct Graph {
    values: Vec<Value>,
    ops: Vec<Op>,
}

impl Graph {
    fn add(&mut self, len: usize, build: impl FnOnce(usize) -> Op) -> usize {
        let dst = self.values.len();
        let op = build(dst);
        let dtype = if matches!(op, Op::MaskedSoftmax { .. }) {
            Dtype::I16
        } else {
            Dtype::I8
        };
        self.values.push(Value::new(dtype, len));
        self.ops.push(op);
        dst
    }
    fn gather(&mut self, src: usize, indices: impl Iterator<Item = u32>) -> usize {
        let indices: Vec<_> = indices.collect();
        self.add(indices.len(), |dst| Op::Gather { src, dst, indices })
    }
    fn project(&mut self, src: usize, width: usize) -> usize {
        let k = self.values[src].len / 64;
        self.add(64 * width, |dst| Op::GroupLinear {
            groups: 64,
            layer: Linear {
                src,
                dst,
                weights: (0..width * k)
                    .map(|i| i8::from(i % k == (i / k + dst) % k))
                    .collect(),
                bias: vec![0; width],
                segment: 0,
                requant: vec![UNIT; width],
                scales: vec![0x3f800000],
            },
        })
    }
    fn residual(&mut self, a: usize, b: usize) -> usize {
        let src = self.add(4096, |dst| Op::ResAdd { a, b, dst });
        self.add(4096, |dst| Op::GroupLayerNorm {
            groups: 64,
            layer: LayerNorm {
                src,
                dst,
                gamma: vec![8; 64],
                beta: vec![0; 64],
                requant: UNIT,
            },
        })
    }
    fn block(&mut self, x: usize, mask: usize) -> usize {
        let heads = || (0..4096).map(|i| (i / 1024) * 16 + (i % 1024 / 16) * 64 + i % 16);
        let q = self.project(x, 64);
        let q = self.gather(q, heads());
        let k = self.project(x, 64);
        let k = self.gather(
            k,
            (0..4096).map(|i| i / 1024 * 16 + i % 64 * 64 + i % 1024 / 64),
        );
        let v = self.project(x, 64);
        let v = self.gather(v, heads());
        let src = self.add(16384, |dst| {
            Op::BatchMatMul(BatchMatMul {
                a: q,
                b: k,
                dst,
                batch: 4,
                rows: 64,
                inner: 16,
                cols: 64,
                requant: Requant { m: 32768, n: 19 },
            })
        });
        let p = self.add(16384, |dst| Op::MaskedSoftmax {
            groups: 256,
            mask,
            layer: Softmax {
                src,
                dst,
                shift: 0,
                lut: Box::new(core::array::from_fn(|i| 32768 >> i.min(15))),
            },
        });
        let av = self.add(4096, |dst| {
            Op::BatchMatMul(BatchMatMul {
                a: p,
                b: v,
                dst,
                batch: 4,
                rows: 64,
                inner: 64,
                cols: 16,
                requant: Requant { m: 32768, n: 30 },
            })
        });
        let joined = self.gather(
            av,
            (0..4096).map(|i| i % 64 / 16 * 1024 + i / 64 * 16 + i % 16),
        );
        let y = self.project(joined, 64);
        let y = self.residual(x, y);
        let src = self.project(y, 128);
        let hidden = self.add(8192, |dst| Op::Relu { src, dst });
        let z = self.project(hidden, 64);
        self.residual(y, z)
    }
}

pub fn encoder() -> (Package, Vec<u8>) {
    let mut g = Graph::default();
    g.values.push(Value::new(Dtype::I8, 4160));
    let tokens = g.gather(0, 0..4096);
    let mask = g.gather(0, 4096..4160);
    let x = g.block(tokens, mask);
    let y = g.block(x, mask);
    let entities = g.gather(y, 0..47 * 64);
    let memory = g.gather(y, 63 * 64..4096);
    let value = g.add(1, |dst| {
        Op::Linear(Linear {
            src: memory,
            dst,
            weights: vec![1; 64],
            bias: vec![1],
            segment: 0,
            requant: vec![UNIT],
            scales: vec![0x3f800000],
        })
    });
    let names = vec![Default::default(); g.ops.len()];
    let model = Model::new(g.values, g.ops, vec![entities, memory, value]).unwrap();
    let input = (0..4096)
        .map(|i| ((i * 13 + i / 64) % 251) as u8)
        .chain((0..64).map(|i| u8::from(!(40..47).contains(&i))))
        .collect();
    (Package { model, names }, input)
}
