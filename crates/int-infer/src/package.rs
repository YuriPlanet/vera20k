//! The model package file (RFC 0001 appendix, "Model package"): a header,
//! the value table, the operator records, the output table and the proof
//! table, little endian, every record on a 4-byte boundary. [`Package::parse`]
//! refuses anything [`Model::new`] refuses, and also an unknown magic or
//! version, a wrong file length, truncation, trailing bytes, nonzero padding
//! or reserved bytes, a record that disagrees with the value table and a
//! proof record that differs from the one the loader proves itself.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::Dtype;
use crate::arith::Requant;
use crate::graph::{
    BatchMatMul, Embedding, LayerNorm, Linear, MAX_CONCAT, MAX_DOT, MAX_NORM, MAX_OPS, MAX_OUTPUTS,
    MAX_TABLE, MAX_VALUES, MaskedSum, Model, ModelError, Op, ProofItem, Softmax, Value, key,
};

pub const MAGIC: [u8; 4] = *b"SCIM";
/// The package layout version this engine reads.
pub const FORMAT: u16 = 1;
/// Original arithmetic contract.
pub const CONTRACT: u16 = 1;
pub const CONTRACT_V2: u16 = 2;
/// Largest package file.
pub const MAX_PACKAGE_BYTES: usize = 32 << 20;
/// Bytes of the header.
pub const HEADER_BYTES: usize = 32;

/// A checked model and its operators' names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub model: Model,
    /// One ASCII name per operator, possibly empty; no rule reads them.
    pub names: Vec<String>,
}

/// Why a package does not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageError(pub String);

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<ModelError> for PackageError {
    fn from(e: ModelError) -> Self {
        Self(format!("{e}"))
    }
}

mod opcode {
    pub const LINEAR: u16 = 1;
    pub const RELU: u16 = 2;
    pub const LUT: u16 = 3;
    pub const SOFTMAX: u16 = 4;
    pub const LAYER_NORM: u16 = 5;
    pub const RES_ADD: u16 = 6;
    pub const MASKED_SUM: u16 = 7;
    pub const CONCAT: u16 = 8;
    pub const EMBEDDING: u16 = 9;
    pub const BATCH_MAT_MUL: u16 = 10;
    pub const GATHER: u16 = 11;
    pub const GROUP_LINEAR: u16 = 12;
    pub const GROUP_LAYER_NORM: u16 = 13;
    pub const MASKED_SOFTMAX: u16 = 14;
}

fn err<T>(why: impl Into<String>) -> Result<T, PackageError> {
    Err(PackageError(why.into()))
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], PackageError> {
        let bytes = self
            .at
            .checked_add(len)
            .and_then(|end| self.data.get(self.at..end))
            .ok_or_else(|| PackageError(format!("truncated at byte {}", self.at)))?;
        self.at += len;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], PackageError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, PackageError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, PackageError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, PackageError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, PackageError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn index(&mut self) -> Result<usize, PackageError> {
        Ok(self.u32()? as usize)
    }

    fn zero(&mut self, len: usize) -> Result<(), PackageError> {
        let at = self.at;
        match self.take(len)?.iter().all(|b| *b == 0) {
            true => Ok(()),
            false => err(format!("reserved or padding bytes at {at} are not 0")),
        }
    }

    /// An array of `count` elements of `size` bytes and its padding to 4.
    fn array_of(&mut self, count: usize, size: usize) -> Result<&'a [u8], PackageError> {
        let len = count
            .checked_mul(size)
            .ok_or_else(|| PackageError(format!("{count} elements overflow")))?;
        let bytes = self.take(len)?;
        self.zero(len.wrapping_neg() % 4)?;
        Ok(bytes)
    }

    fn u16s(&mut self, count: usize) -> Result<Vec<u16>, PackageError> {
        let b = self.array_of(count, 2)?;
        Ok(b.as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect())
    }

    fn u32s(&mut self, count: usize) -> Result<Vec<u32>, PackageError> {
        let b = self.array_of(count, 4)?;
        Ok(b.as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect())
    }

    /// `bits` u8: 8, 16 or (if allowed) 32.
    fn bits(&mut self, i32_ok: bool) -> Result<Dtype, PackageError> {
        let bits = self.u8()?;
        match Dtype::from_bits(bits) {
            Some(Dtype::I32) if !i32_ok => err("i32 where only i8 or i16 is allowed"),
            Some(d) => Ok(d),
            None => err(format!("unknown type of {bits} bits")),
        }
    }

    fn done(&self) -> Result<(), PackageError> {
        match self.at == self.data.len() {
            true => Ok(()),
            false => err(format!("{} trailing bytes", self.data.len() - self.at)),
        }
    }
}

/// Checks a dtype a record repeats against the value table.
fn same(recorded: Dtype, value: Option<&Value>, what: &str) -> Result<(), PackageError> {
    match value {
        Some(v) if v.dtype == recorded => Ok(()),
        Some(v) => err(format!(
            "{what} records {recorded:?}, the value is {:?}",
            v.dtype
        )),
        None => err(format!("{what} names no value")),
    }
}

/// One record's body, read into its operator.
fn read_op(code: u16, r: &mut Reader<'_>, values: &[Value]) -> Result<Op, PackageError> {
    Ok(match code {
        opcode::GATHER => {
            let (src, dst, count) = (r.index()?, r.index()?, r.index()?);
            Op::Gather {
                src,
                dst,
                indices: r.u32s(count)?,
            }
        }
        opcode::BATCH_MAT_MUL => {
            let op = BatchMatMul {
                a: r.index()?,
                b: r.index()?,
                dst: r.index()?,
                batch: r.index()?,
                rows: r.index()?,
                inner: r.index()?,
                cols: r.index()?,
                requant: Requant {
                    m: r.u16()?,
                    n: r.u8()?,
                },
            };
            r.zero(1)?;
            Op::BatchMatMul(op)
        }
        opcode::LINEAR | opcode::GROUP_LINEAR => {
            let grouped = code == opcode::GROUP_LINEAR;
            let groups = if grouped { r.index()? } else { 1 };
            let (src, dst) = (r.index()?, r.index()?);
            let in_dtype = r.bits(false)?;
            let out_dtype = r.bits(true)?;
            r.zero(2)?;
            let (k, c, segment, scales) = (r.index()?, r.index()?, r.index()?, r.index()?);
            if k == 0 || c == 0 || k > MAX_DOT || c.checked_mul(k).is_none_or(|n| n > MAX_TABLE) {
                return err(format!("{c} × {k} weights"));
            }
            same(in_dtype, values.get(src), "input")?;
            same(out_dtype, values.get(dst), "output")?;
            if k.checked_mul(groups) != Some(values[src].len)
                || c.checked_mul(groups) != Some(values[dst].len)
            {
                return err(format!(
                    "{c} × {k} weights between values of {} and {}",
                    values[src].len, values[dst].len
                ));
            }
            let scales = r.u32s(scales)?;
            let weights = r.array_of(c * k, 1)?.iter().map(|b| *b as i8).collect();
            let bias = r.u32s(c)?.into_iter().map(|b| b as i32).collect();
            let requant = match out_dtype {
                Dtype::I32 => Vec::new(),
                _ => {
                    let m = r.u16s(c)?;
                    let n = r.array_of(c, 1)?;
                    m.iter()
                        .zip(n)
                        .map(|(m, n)| Requant { m: *m, n: *n })
                        .collect()
                }
            };
            let layer = Linear {
                src,
                dst,
                weights,
                bias,
                segment,
                requant,
                scales,
            };
            if grouped {
                Op::GroupLinear { groups, layer }
            } else {
                Op::Linear(layer)
            }
        }
        opcode::RELU => Op::Relu {
            src: r.index()?,
            dst: r.index()?,
        },
        opcode::LUT => {
            let (src, dst) = (r.index()?, r.index()?);
            let mut table = Box::new([0i8; 256]);
            for (t, b) in table.iter_mut().zip(r.take(256)?) {
                *t = *b as i8;
            }
            Op::Lut { src, dst, table }
        }
        opcode::SOFTMAX | opcode::MASKED_SOFTMAX => {
            let grouped = code == opcode::MASKED_SOFTMAX;
            let groups = if grouped { r.index()? } else { 1 };
            let mask = if grouped { r.index()? } else { 0 };
            let (src, dst) = (r.index()?, r.index()?);
            let in_dtype = r.bits(false)?;
            let shift = r.u8()?;
            r.zero(2)?;
            same(in_dtype, values.get(src), "input")?;
            let mut lut = Box::new([0u16; 256]);
            lut.copy_from_slice(&r.u16s(256)?);
            let layer = Softmax {
                src,
                dst,
                shift,
                lut,
            };
            if grouped {
                Op::MaskedSoftmax {
                    groups,
                    layer,
                    mask,
                }
            } else {
                Op::Softmax(layer)
            }
        }
        opcode::LAYER_NORM | opcode::GROUP_LAYER_NORM => {
            let grouped = code == opcode::GROUP_LAYER_NORM;
            let groups = if grouped { r.index()? } else { 1 };
            let (src, dst) = (r.index()?, r.index()?);
            let out_dtype = r.bits(false)?;
            let n = r.u8()?;
            let m = r.u16()?;
            let d = r.index()?;
            if !(1..=MAX_NORM).contains(&d) {
                return err(format!("length {d}, must be 1 to {MAX_NORM}"));
            }
            same(out_dtype, values.get(dst), "output")?;
            let gamma = r.u16s(d)?.into_iter().map(|g| g as i16).collect();
            let beta = r.u32s(d)?.into_iter().map(|b| b as i32).collect();
            let layer = LayerNorm {
                src,
                dst,
                gamma,
                beta,
                requant: Requant { m, n },
            };
            if grouped {
                Op::GroupLayerNorm { groups, layer }
            } else {
                Op::LayerNorm(layer)
            }
        }
        opcode::RES_ADD => {
            let (a, b, dst) = (r.index()?, r.index()?, r.index()?);
            let dtype = r.bits(false)?;
            r.zero(3)?;
            same(dtype, values.get(a), "first operand")?;
            Op::ResAdd { a, b, dst }
        }
        opcode::MASKED_SUM => {
            let (src, mask, mask_column, dst) = (r.index()?, r.index()?, r.index()?, r.index()?);
            let (items, features) = (r.index()?, r.index()?);
            let in_dtype = r.bits(false)?;
            let out_dtype = r.bits(false)?;
            let m = r.u16()?;
            let n = r.u8()?;
            r.zero(3)?;
            same(in_dtype, values.get(src), "input")?;
            same(out_dtype, values.get(dst), "output")?;
            if values[dst].len != features {
                return err(format!(
                    "{features} features into a value of {}",
                    values[dst].len
                ));
            }
            Op::MaskedSum(MaskedSum {
                src,
                mask,
                mask_column,
                dst,
                items,
                requant: Requant { m, n },
            })
        }
        opcode::CONCAT => {
            let (dst, count) = (r.index()?, r.index()?);
            if !(1..=MAX_CONCAT).contains(&count) {
                return err(format!("{count} parts, must be 1 to {MAX_CONCAT}"));
            }
            let parts = r.u32s(count)?.into_iter().map(|p| p as usize).collect();
            Op::Concat { parts, dst }
        }
        opcode::EMBEDDING => {
            let (column, dst) = (r.index()?, r.index()?);
            let dtype = r.bits(false)?;
            r.zero(3)?;
            let (vocab, dim) = (r.index()?, r.index()?);
            if vocab == 0 || dim == 0 || vocab.checked_mul(dim).is_none_or(|n| n > MAX_TABLE) {
                return err(format!("{vocab} × {dim} table"));
            }
            same(dtype, values.get(dst), "table")?;
            if values[dst].len != dim {
                return err(format!("rows of {dim} into a value of {}", values[dst].len));
            }
            let table = match dtype {
                Dtype::I8 => r
                    .array_of(vocab * dim, 1)?
                    .iter()
                    .map(|b| i16::from(*b as i8))
                    .collect(),
                _ => r.u16s(vocab * dim)?.into_iter().map(|v| v as i16).collect(),
            };
            Op::Embedding(Embedding { column, dst, table })
        }
        other => return err(format!("unknown opcode {other}")),
    })
}

impl Package {
    /// Reads and checks a package file. A package that parses encodes back
    /// to the same bytes ([`Package::encode`]), so its digest is the file's.
    pub fn parse(bytes: &[u8]) -> Result<Self, PackageError> {
        if bytes.len() > MAX_PACKAGE_BYTES {
            return err(format!(
                "{} bytes, at most {MAX_PACKAGE_BYTES}",
                bytes.len()
            ));
        }
        let mut r = Reader { data: bytes, at: 0 };
        if r.array::<4>()? != MAGIC {
            return err("not a model package");
        }
        let (format, contract) = (r.u16()?, r.u16()?);
        if format != FORMAT || !matches!(contract, CONTRACT | CONTRACT_V2) {
            return err(format!(
                "format {format}, contract {contract}; this game reads format {FORMAT}, contract {CONTRACT}"
            ));
        }
        let file_len = r.u64()?;
        if file_len != bytes.len() as u64 {
            return err(format!("{} bytes, the header says {file_len}", bytes.len()));
        }
        let (value_count, op_count, output_count) = (r.index()?, r.index()?, r.index()?);
        r.zero(4)?;
        if !(1..=MAX_VALUES).contains(&value_count)
            || !(1..=MAX_OPS).contains(&op_count)
            || !(1..=MAX_OUTPUTS).contains(&output_count)
        {
            return err(format!(
                "{value_count} values, {op_count} operators, {output_count} outputs"
            ));
        }
        let mut values = Vec::with_capacity(value_count);
        for index in 0..value_count {
            let at = |e: PackageError| PackageError(format!("value {index}: {}", e.0));
            let dtype = r.bits(true).map_err(at)?;
            r.zero(3).map_err(at)?;
            let len = r.index().map_err(at)?;
            let scale = r.u32().map_err(at)?;
            values.push(Value { dtype, len, scale });
        }
        let mut ops = Vec::with_capacity(op_count);
        let mut names = Vec::with_capacity(op_count);
        for index in 0..op_count {
            let at = |e: PackageError| PackageError(format!("operator {index}: {}", e.0));
            let code = r.u16().map_err(at)?;
            r.zero(2).map_err(at)?;
            let len = r.index().map_err(at)?;
            let name_len = usize::from(r.u16().map_err(at)?);
            r.zero(2).map_err(at)?;
            if !len.is_multiple_of(4) {
                return Err(at(PackageError(format!("body of {len} bytes"))));
            }
            let name = r.array_of(name_len, 1).map_err(at)?;
            if !name.is_ascii() {
                return Err(at(PackageError("the name is not ASCII".into())));
            }
            let mut body = Reader {
                data: r.take(len).map_err(at)?,
                at: 0,
            };
            ops.push(read_op(code, &mut body, &values).map_err(at)?);
            body.done().map_err(at)?;
            names.push(String::from_utf8_lossy(name).into_owned());
        }
        let outputs = r
            .u32s(output_count)?
            .into_iter()
            .map(|o| o as usize)
            .collect();
        let mut stored = Vec::with_capacity(op_count);
        for index in 0..op_count {
            let at = |e: PackageError| PackageError(format!("proof {index}: {}", e.0));
            let count = r.index().map_err(at)?;
            if count > key::LAST as usize {
                return Err(at(PackageError(format!("{count} items"))));
            }
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                let item = ProofItem {
                    key: r.u32().map_err(at)?,
                    value: r.u64().map_err(at)?,
                    limit: r.u64().map_err(at)?,
                };
                if !(1..=key::LAST).contains(&item.key) {
                    return Err(at(PackageError(format!("unknown key {}", item.key))));
                }
                items.push(item);
            }
            stored.push(items);
        }
        r.done()?;
        let model = Model::new(values, ops, outputs)?;
        for (index, (stored, proven)) in stored.iter().zip(model.proofs()).enumerate() {
            if stored != proven {
                return err(format!(
                    "operator {index}: the recorded proof {stored:?} differs from the loader's {proven:?}"
                ));
            }
        }
        let package = Self { model, names };
        if package.contract() != contract {
            return err(format!(
                "contract {contract} disagrees with the operator set"
            ));
        }
        // Saves store and digest `encode()`; it must be the file itself.
        if package.encode() != bytes {
            return err("the package does not encode back to its own bytes");
        }
        Ok(package)
    }

    /// Canonical minimum contract for this graph.
    pub fn contract(&self) -> u16 {
        if self.model.ops().iter().any(|op| {
            matches!(
                op,
                Op::BatchMatMul(_)
                    | Op::Gather { .. }
                    | Op::GroupLinear { .. }
                    | Op::GroupLayerNorm { .. }
                    | Op::MaskedSoftmax { .. }
            )
        }) {
            CONTRACT_V2
        } else {
            CONTRACT
        }
    }

    /// The package file.
    pub fn encode(&self) -> Vec<u8> {
        let model = &self.model;
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&FORMAT.to_le_bytes());
        out.extend_from_slice(&self.contract().to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes()); // file length, below
        for n in [
            model.values().len(),
            model.ops().len(),
            model.outputs().len(),
            0,
        ] {
            out.extend_from_slice(&(n as u32).to_le_bytes());
        }
        for v in model.values() {
            out.extend_from_slice(&[v.dtype.bits(), 0, 0, 0]);
            out.extend_from_slice(&(v.len as u32).to_le_bytes());
            out.extend_from_slice(&v.scale.to_le_bytes());
        }
        for (index, op) in model.ops().iter().enumerate() {
            let name = self.names.get(index).map_or("", String::as_str);
            let (code, body) = write_op(op, model.values());
            out.extend_from_slice(&code.to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(name.as_bytes());
            pad(&mut out);
            out.extend_from_slice(&body);
        }
        for o in model.outputs() {
            out.extend_from_slice(&(*o as u32).to_le_bytes());
        }
        for items in model.proofs() {
            out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for item in items {
                out.extend_from_slice(&item.key.to_le_bytes());
                out.extend_from_slice(&item.value.to_le_bytes());
                out.extend_from_slice(&item.limit.to_le_bytes());
            }
        }
        let len = out.len() as u64;
        out[8..16].copy_from_slice(&len.to_le_bytes());
        out
    }
}

fn pad(b: &mut Vec<u8>) {
    b.resize(b.len().next_multiple_of(4), 0);
}

fn write_op(op: &Op, values: &[Value]) -> (u16, Vec<u8>) {
    let mut b = Vec::new();
    let u32s = |b: &mut Vec<u8>, vs: &[usize]| {
        for v in vs {
            b.extend_from_slice(&(*v as u32).to_le_bytes());
        }
    };
    let bits = |v: usize| values[v].dtype.bits();
    let code = match op {
        Op::Gather { src, dst, indices } => {
            u32s(&mut b, &[*src, *dst, indices.len()]);
            for index in indices {
                b.extend_from_slice(&index.to_le_bytes());
            }
            opcode::GATHER
        }
        Op::BatchMatMul(m) => {
            u32s(&mut b, &[m.a, m.b, m.dst, m.batch, m.rows, m.inner, m.cols]);
            b.extend_from_slice(&m.requant.m.to_le_bytes());
            b.extend_from_slice(&[m.requant.n, 0]);
            opcode::BATCH_MAT_MUL
        }
        Op::Linear(l) | Op::GroupLinear { layer: l, .. } => {
            let grouped = matches!(op, Op::GroupLinear { .. });
            if grouped {
                u32s(&mut b, &[op.groups()]);
            }
            let (k, c) = (
                values[l.src].len / op.groups(),
                values[l.dst].len / op.groups(),
            );
            u32s(&mut b, &[l.src, l.dst]);
            b.extend_from_slice(&[bits(l.src), bits(l.dst), 0, 0]);
            u32s(&mut b, &[k, c, l.segment, l.scales.len()]);
            for s in &l.scales {
                b.extend_from_slice(&s.to_le_bytes());
            }
            b.extend(l.weights.iter().map(|w| *w as u8));
            pad(&mut b);
            for bias in &l.bias {
                b.extend_from_slice(&bias.to_le_bytes());
            }
            if !l.requant.is_empty() {
                for rq in &l.requant {
                    b.extend_from_slice(&rq.m.to_le_bytes());
                }
                pad(&mut b);
                b.extend(l.requant.iter().map(|rq| rq.n));
                pad(&mut b);
            }
            if grouped {
                opcode::GROUP_LINEAR
            } else {
                opcode::LINEAR
            }
        }
        Op::Relu { src, dst } => {
            u32s(&mut b, &[*src, *dst]);
            opcode::RELU
        }
        Op::Lut { src, dst, table } => {
            u32s(&mut b, &[*src, *dst]);
            b.extend(table.iter().map(|t| *t as u8));
            opcode::LUT
        }
        Op::Softmax(s) | Op::MaskedSoftmax { layer: s, .. } => {
            let grouped = matches!(op, Op::MaskedSoftmax { .. });
            if grouped {
                u32s(&mut b, &[op.groups()]);
            }
            if let Op::MaskedSoftmax { mask, .. } = op {
                u32s(&mut b, &[*mask]);
            }
            u32s(&mut b, &[s.src, s.dst]);
            b.extend_from_slice(&[bits(s.src), s.shift, 0, 0]);
            for e in s.lut.iter() {
                b.extend_from_slice(&e.to_le_bytes());
            }
            if grouped {
                opcode::MASKED_SOFTMAX
            } else {
                opcode::SOFTMAX
            }
        }
        Op::LayerNorm(n) | Op::GroupLayerNorm { layer: n, .. } => {
            let grouped = matches!(op, Op::GroupLayerNorm { .. });
            if grouped {
                u32s(&mut b, &[op.groups()]);
            }
            u32s(&mut b, &[n.src, n.dst]);
            b.extend_from_slice(&[bits(n.dst), n.requant.n]);
            b.extend_from_slice(&n.requant.m.to_le_bytes());
            u32s(&mut b, &[n.gamma.len()]);
            for g in &n.gamma {
                b.extend_from_slice(&g.to_le_bytes());
            }
            pad(&mut b);
            for beta in &n.beta {
                b.extend_from_slice(&beta.to_le_bytes());
            }
            if grouped {
                opcode::GROUP_LAYER_NORM
            } else {
                opcode::LAYER_NORM
            }
        }
        Op::ResAdd { a, b: other, dst } => {
            u32s(&mut b, &[*a, *other, *dst]);
            b.extend_from_slice(&[bits(*a), 0, 0, 0]);
            opcode::RES_ADD
        }
        Op::MaskedSum(m) => {
            let features = values[m.dst].len;
            u32s(
                &mut b,
                &[m.src, m.mask, m.mask_column, m.dst, m.items, features],
            );
            b.extend_from_slice(&[bits(m.src), bits(m.dst)]);
            b.extend_from_slice(&m.requant.m.to_le_bytes());
            b.extend_from_slice(&[m.requant.n, 0, 0, 0]);
            opcode::MASKED_SUM
        }
        Op::Concat { parts, dst } => {
            u32s(&mut b, &[*dst, parts.len()]);
            u32s(&mut b, parts);
            opcode::CONCAT
        }
        Op::Embedding(e) => {
            let y = values[e.dst];
            u32s(&mut b, &[e.column, e.dst]);
            b.extend_from_slice(&[y.dtype.bits(), 0, 0, 0]);
            u32s(&mut b, &[e.table.len() / y.len, y.len]);
            for v in &e.table {
                y.dtype.write(i32::from(*v), &mut b);
            }
            pad(&mut b);
            opcode::EMBEDDING
        }
    };
    (code, b)
}
