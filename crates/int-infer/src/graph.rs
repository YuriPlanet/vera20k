//! The operator graph (RFC 0003 section 4.2), its load-time checks and
//! proofs, and the scalar reference evaluation.
//!
//! Value 0 is a request row. Every operator writes one value that no other
//! operator writes and reads only values written before it. A response row
//! is the graph's outputs one after another, each in its own type. Every
//! value is a vector of `i8` or `i16`, except the output of an `i32` logits
//! head, which no operator reads.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use crate::Dtype;
use crate::arith::{Requant, div_trunc, isqrt, requant, saturate};

/// Longest dot product (`K`).
pub const MAX_DOT: usize = 262_144;
/// Longest segment of a segmented dot product, by activation type.
pub const MAX_SEGMENT_I8: usize = 65_536;
pub const MAX_SEGMENT_I16: usize = 256;
/// Bound on one segment's partial sum.
pub const SEGMENT_BOUND: u64 = 1 << 30;
/// Bound on an unsegmented row: `Σ|w|·A_max + |b|`.
pub const FAST_BOUND: u64 = i32::MAX as u64;
/// Length range of `Softmax` and `LayerNorm`, and the most items `MaskedSum`
/// adds.
pub const MAX_NORM: usize = 4096;
/// Largest `|β|` of `LayerNorm`.
pub const MAX_BETA: u64 = 1 << 30;
/// Largest `Softmax` shift for `i16` input.
pub const MAX_SOFTMAX_SHIFT: u8 = 8;
/// Most parts of a `Concat`.
pub const MAX_CONCAT: usize = 1024;
/// Most values, operators and outputs of a graph.
pub const MAX_VALUES: usize = 65_536;
pub const MAX_OPS: usize = 65_536;
pub const MAX_OUTPUTS: usize = 256;
/// Largest element count of a weight matrix or an embedding table.
pub const MAX_TABLE: usize = i32::MAX as usize;
/// Largest byte size of a value and of a response row, so every size a
/// model has fits a 32-bit `usize`. Sizes are computed in `u64`, so a
/// model loads or is refused alike on every target.
pub const MAX_VALUE_BYTES: u64 = i32::MAX as u64;

/// A value's shape: `len` elements of `dtype`. `scale` is the bit pattern
/// of an IEEE 754 `f32` real scale for the module's own use; no integer
/// rule reads it except that `ResAdd` adds values of equal scales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Value {
    pub dtype: Dtype,
    pub len: usize,
    pub scale: u32,
}

impl Value {
    pub const fn new(dtype: Dtype, len: usize) -> Self {
        Self {
            dtype,
            len,
            scale: 0,
        }
    }

    /// Its byte size, which [`Model::new`] keeps at most
    /// [`MAX_VALUE_BYTES`].
    pub const fn bytes(self) -> u64 {
        (self.len as u64).saturating_mul(self.dtype.size() as u64)
    }
}

/// `acc_o = Σ_k x_k · w_{o,k} + b_o`, exact, then rescaled per output
/// channel to the type of `dst`, or, when `dst` is `i32`, the accumulator
/// itself (a logits head).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linear {
    pub src: usize,
    pub dst: usize,
    /// `C × K` weights, row-major, per-channel symmetric `i8`; `K` is the
    /// length of `src` and `C` of `dst`.
    pub weights: Vec<i8>,
    pub bias: Vec<i32>,
    /// 0: one `i32` accumulator per row. Otherwise the segment length: each
    /// segment sums in `i32` and segments add exactly in a wide integer.
    pub segment: usize,
    /// One per output channel; none for an `i32` head.
    pub requant: Vec<Requant>,
    /// The weights' real scales (`f32` bits) for the module's own use. An
    /// `i32` head has exactly one, so its logits are comparable.
    pub scales: Vec<u32>,
}

/// Looks up row `input[column]` of `table` (`vocab × len(dst)`, of the type
/// of `dst`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Embedding {
    /// A column of the request row (value 0).
    pub column: usize,
    pub dst: usize,
    pub table: Vec<i16>,
}

/// `src` holds `items` rows of `len(dst)` features; sums the rows whose
/// mask element is not 0 and rescales the sums to the type of `dst`. The
/// mask is `items` elements of `mask` from `mask_column` on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaskedSum {
    pub src: usize,
    pub mask: usize,
    pub mask_column: usize,
    pub dst: usize,
    pub items: usize,
    pub requant: Requant,
}

/// Integer softmax with a 256-entry exponent table; `dst` is `i16` at
/// scale 1/32767.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Softmax {
    pub src: usize,
    pub dst: usize,
    /// Right shift of `max − x` before the lookup: 0 for `i8` input,
    /// `0..=8` for `i16`.
    pub shift: u8,
    /// `lut[0] ≥ 1`.
    pub lut: Box<[u16; 256]>,
}

/// Integer layer normalization of an `i8` vector, rescaled to the type of
/// `dst`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerNorm {
    pub src: usize,
    pub dst: usize,
    /// Per element, full `i16` range.
    pub gamma: Vec<i16>,
    /// Per element, `|β| ≤ 2^30`.
    pub beta: Vec<i32>,
    pub requant: Requant,
}

/// Row-major [batch, rows, inner] × [batch, inner, cols].
/// The left side may carry i16 probabilities. The right side is i8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchMatMul {
    pub a: usize,
    pub b: usize,
    pub dst: usize,
    pub batch: usize,
    pub rows: usize,
    pub inner: usize,
    pub cols: usize,
    pub requant: Requant,
}

/// One operator of the closed set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    BatchMatMul(BatchMatMul),
    /// Apply shared parameters to equal contiguous groups.
    GroupLinear {
        groups: usize,
        layer: Linear,
    },
    GroupLayerNorm {
        groups: usize,
        layer: LayerNorm,
    },
    /// A nonzero mask selects a key. One mask row may serve every group.
    MaskedSoftmax {
        groups: usize,
        mask: usize,
        layer: Softmax,
    },
    /// Static selection, permutation or replication of elements.
    Gather {
        src: usize,
        dst: usize,
        indices: Vec<u32>,
    },
    Linear(Linear),
    Relu {
        src: usize,
        dst: usize,
    },
    /// `i8` to `i8` through 256 bytes indexed by `x + 128`.
    Lut {
        src: usize,
        dst: usize,
        table: Box<[i8; 256]>,
    },
    Softmax(Softmax),
    LayerNorm(LayerNorm),
    /// Same type, length and scale; widened sum saturated to the narrow
    /// range.
    ResAdd {
        a: usize,
        b: usize,
        dst: usize,
    },
    MaskedSum(MaskedSum),
    /// The parts one after another, all of the type of `dst`.
    Concat {
        parts: Vec<usize>,
        dst: usize,
    },
    Embedding(Embedding),
}

impl Op {
    pub(crate) fn groups(&self) -> usize {
        match self {
            Self::GroupLinear { groups, .. }
            | Self::GroupLayerNorm { groups, .. }
            | Self::MaskedSoftmax { groups, .. } => *groups,
            _ => 1,
        }
    }

    /// The value this operator writes.
    pub fn dst(&self) -> usize {
        match self {
            Op::GroupLinear { layer, .. } => layer.dst,
            Op::GroupLayerNorm { layer, .. } => layer.dst,
            Op::MaskedSoftmax { layer, .. } => layer.dst,
            Op::Gather { dst, .. }
            | Op::BatchMatMul(BatchMatMul { dst, .. })
            | Op::Linear(Linear { dst, .. })
            | Op::Relu { dst, .. }
            | Op::Lut { dst, .. }
            | Op::Softmax(Softmax { dst, .. })
            | Op::LayerNorm(LayerNorm { dst, .. })
            | Op::ResAdd { dst, .. }
            | Op::MaskedSum(MaskedSum { dst, .. })
            | Op::Concat { dst, .. }
            | Op::Embedding(Embedding { dst, .. }) => *dst,
        }
    }

    /// The values this operator reads.
    pub fn sources(&self) -> Vec<usize> {
        match self {
            Op::GroupLinear { layer, .. } => vec![layer.src],
            Op::GroupLayerNorm { layer, .. } => vec![layer.src],
            Op::MaskedSoftmax { layer, mask, .. } => vec![layer.src, *mask],
            Op::Gather { src, .. }
            | Op::Linear(Linear { src, .. })
            | Op::Relu { src, .. }
            | Op::Lut { src, .. }
            | Op::Softmax(Softmax { src, .. })
            | Op::LayerNorm(LayerNorm { src, .. }) => vec![*src],
            Op::BatchMatMul(BatchMatMul { a, b, .. }) | Op::ResAdd { a, b, .. } => vec![*a, *b],
            Op::MaskedSum(m) => vec![m.src, m.mask],
            Op::Concat { parts, .. } => parts.clone(),
            Op::Embedding(_) => vec![0],
        }
    }
}

/// Keys of the proof items (RFC 0003 section 4.6).
pub mod key {
    pub const K: u32 = 1;
    pub const DOT_MAX: u32 = 2;
    pub const SEG_LEN: u32 = 3;
    pub const SEG_COUNT: u32 = 4;
    pub const SEG_MAX: u32 = 5;
    pub const WIDE_MAX: u32 = 6;
    pub const REQUANT_MAX: u32 = 7;
    pub const LN_SUM_MAX: u32 = 8;
    pub const LN_DIFF_MAX: u32 = 9;
    pub const LN_SUMSQ_MAX: u32 = 10;
    pub const ISQRT_IN_MAX: u32 = 11;
    pub const ISQRT_ITER_MAX: u32 = 12;
    pub const SIGMA_MAX: u32 = 13;
    pub const LN_CG_MAX: u32 = 14;
    pub const LN_BETA_MAX: u32 = 15;
    pub const LN_Z_MAX: u32 = 16;
    pub const SM_DIFF_MAX: u32 = 17;
    pub const SM_SUM_MAX: u32 = 18;
    pub const SM_NUM_MAX: u32 = 19;
    pub const MS_SUM_MAX: u32 = 20;
    pub const RA_SUM_MAX: u32 = 21;
    /// The largest key.
    pub const LAST: u32 = RA_SUM_MAX;
}

/// One proven bound of an operator: the largest value its parameters let
/// an intermediate reach, and the limit it must not exceed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProofItem {
    pub key: u32,
    pub value: u64,
    pub limit: u64,
}

/// Why a model does not load: the operator, then the broken rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelError {
    /// The operator's index, `None` for the graph as a whole.
    pub op: Option<usize>,
    pub why: String,
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.op {
            Some(op) => write!(f, "operator {op}: {}", self.why),
            None => f.write_str(&self.why),
        }
    }
}

/// Why a well-formed request is refused before any work is charged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// An `Embedding` index outside its table: row, column, index.
    EmbeddingIndex {
        row: usize,
        column: usize,
        index: i32,
    },
}

/// A checked model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    values: Vec<Value>,
    ops: Vec<Op>,
    outputs: Vec<usize>,
    work: u64,
    proofs: Vec<Vec<ProofItem>>,
    /// Each `Embedding`'s request column and table rows, for
    /// [`Model::check_input`].
    embeddings: Vec<(usize, usize)>,
}

impl Model {
    /// Checks the graph and proves every bound its operators rely on.
    pub fn new(values: Vec<Value>, ops: Vec<Op>, outputs: Vec<usize>) -> Result<Self, ModelError> {
        let graph = |why: String| ModelError { op: None, why };
        let Some(input) = values.first() else {
            return Err(graph("a model has at least one value".into()));
        };
        if !matches!(input.dtype, Dtype::I8 | Dtype::I16) {
            return Err(graph(format!(
                "the input is {:?}, not i8 or i16",
                input.dtype
            )));
        }
        if values.len() > MAX_VALUES || ops.len() > MAX_OPS {
            return Err(graph(format!(
                "{} values and {} operators, at most {MAX_VALUES} and {MAX_OPS}",
                values.len(),
                ops.len()
            )));
        }
        if let Some(i) = values.iter().position(|v| v.len == 0) {
            return Err(graph(format!("value {i} is empty")));
        }
        if let Some(i) = values.iter().position(|v| v.bytes() > MAX_VALUE_BYTES) {
            return Err(graph(format!(
                "value {i} has {} bytes, at most {MAX_VALUE_BYTES}",
                values[i].bytes()
            )));
        }
        if ops.is_empty() {
            return Err(graph("a model has at least one operator".into()));
        }
        let mut written = vec![false; values.len()];
        written[0] = true;
        let mut work = 0u64;
        let mut proofs = Vec::with_capacity(ops.len());
        for (index, op) in ops.iter().enumerate() {
            let at = |why: String| ModelError {
                op: Some(index),
                why,
            };
            for src in op.sources() {
                match written.get(src) {
                    Some(true) => {}
                    _ => return Err(at(format!("reads value {src} before it is written"))),
                }
                if values[src].dtype == Dtype::I32 {
                    return Err(at(format!("reads value {src}, an i32 head")));
                }
            }
            let dst = op.dst();
            match written.get_mut(dst) {
                Some(w) if !*w => *w = true,
                _ => return Err(at(format!("writes value {dst} twice or out of range"))),
            }
            let cost = check(op, &values).map_err(at)?;
            let items = prove(op, &values).map_err(at)?;
            if let Some(item) = items.iter().find(|i| i.value > i.limit) {
                return Err(at(format!(
                    "bound {} = {} exceeds {}",
                    item.key, item.value, item.limit
                )));
            }
            proofs.push(items);
            work = work.saturating_add(cost);
        }
        if let Some(i) = written.iter().position(|w| !w) {
            return Err(graph(format!("value {i} is never written")));
        }
        if outputs.is_empty() || outputs.len() > MAX_OUTPUTS {
            return Err(graph(format!(
                "{} outputs, must be 1 to {MAX_OUTPUTS}",
                outputs.len()
            )));
        }
        if let Some(o) = outputs.iter().find(|o| **o >= values.len()) {
            return Err(graph(format!("output {o} is not a value")));
        }
        let response = outputs
            .iter()
            .fold(0u64, |sum, o| sum.saturating_add(values[*o].bytes()));
        if response > MAX_VALUE_BYTES {
            return Err(graph(format!(
                "a response row of {response} bytes, at most {MAX_VALUE_BYTES}"
            )));
        }
        let embeddings = ops
            .iter()
            .filter_map(|op| match op {
                Op::Embedding(e) => Some((e.column, e.table.len() / values[e.dst].len)),
                _ => None,
            })
            .collect();
        Ok(Self {
            values,
            ops,
            outputs,
            work,
            proofs,
            embeddings,
        })
    }

    pub fn input(&self) -> Value {
        self.values[0]
    }

    pub fn ops(&self) -> &[Op] {
        &self.ops
    }

    /// The shape of every value, request row first.
    pub fn values(&self) -> &[Value] {
        &self.values
    }

    /// The values a response row holds, in order.
    pub fn outputs(&self) -> &[usize] {
        &self.outputs
    }

    /// Bytes of one request row, at most [`MAX_VALUE_BYTES`].
    pub fn input_row_bytes(&self) -> usize {
        self.values[0].bytes() as usize
    }

    /// Bytes of one response row, at most [`MAX_VALUE_BYTES`].
    pub fn output_row_bytes(&self) -> usize {
        self.outputs
            .iter()
            .map(|o| self.values[*o].bytes() as usize)
            .sum()
    }

    /// Work per row, from the shapes alone: `K × C` per `Linear`, elements
    /// read per other operator.
    pub fn static_work(&self) -> u64 {
        self.work
    }

    /// Each operator's proof items (RFC 0003 section 4.6), in the order a
    /// package records them.
    pub fn proofs(&self) -> &[Vec<ProofItem>] {
        &self.proofs
    }

    /// Checks what only the request data can break: every `Embedding`
    /// index. `input` holds whole rows.
    pub fn check_input(&self, input: &[u8]) -> Result<(), Refusal> {
        let row_bytes = self.input_row_bytes();
        if self.embeddings.is_empty() {
            return Ok(());
        }
        for (row, bytes) in input.chunks_exact(row_bytes).enumerate() {
            for &(column, vocab) in &self.embeddings {
                let index = self.values[0].dtype.read(bytes, column);
                if usize::try_from(index).map_or(true, |i| i >= vocab) {
                    return Err(Refusal::EmbeddingIndex { row, column, index });
                }
            }
        }
        Ok(())
    }

    /// Runs every whole row of `input` and appends the response rows to
    /// `out`. Rows are independent: any batching or order gives the same
    /// bytes.
    pub fn run(&self, input: &[u8], out: &mut Vec<u8>) -> Result<(), Refusal> {
        self.check_input(input)?;
        let input_value = self.values[0];
        let mut row: Vec<Vec<i32>> = vec![Vec::new(); self.values.len()];
        for bytes in input.chunks_exact(self.input_row_bytes()) {
            row[0].clear();
            row[0].extend((0..input_value.len).map(|i| input_value.dtype.read(bytes, i)));
            for op in &self.ops {
                let next = eval(op, &row, &self.values);
                row[op.dst()] = next;
            }
            for o in &self.outputs {
                let dtype = self.values[*o].dtype;
                for value in &row[*o] {
                    dtype.write(*value, out);
                }
            }
        }
        Ok(())
    }
}

/// Whether two `f32` bit patterns are equal reals (`0 = −0`, NaN equals
/// nothing), without floating point.
fn same_scale(a: u32, b: u32) -> bool {
    let nan = |x: u32| x & 0x7fff_ffff > 0x7f80_0000;
    !nan(a) && !nan(b) && (a == b || (a | b) & 0x7fff_ffff == 0)
}

/// Checks one operator's types and shapes against the value table; returns
/// its work per row.
fn check(op: &Op, values: &[Value]) -> Result<u64, String> {
    let narrow = |v: Value, what: &str| match v.dtype {
        Dtype::I8 | Dtype::I16 => Ok(()),
        Dtype::I32 => Err(format!("{what} must be i8 or i16")),
    };
    let elems = |len: usize| len as u64;
    let groups = op.groups();
    if groups == 0 || !values[op.dst()].len.is_multiple_of(groups) {
        return Err("groups must evenly divide the output".into());
    }
    match op {
        Op::BatchMatMul(m) => {
            let (a, b, y) = (values[m.a], values[m.b], values[m.dst]);
            narrow(y, "matrix output")?;
            let size = |r: usize, c: usize| m.batch.checked_mul(r)?.checked_mul(c);
            if b.dtype != Dtype::I8
                || m.inner > MAX_DOT
                || size(m.rows, m.inner) != Some(a.len)
                || size(m.inner, m.cols) != Some(b.len)
                || size(m.rows, m.cols) != Some(y.len)
            {
                return Err("invalid batch matrix dimensions or right operand type".into());
            }
            Ok(elems(y.len) * elems(m.inner))
        }
        Op::Linear(l) | Op::GroupLinear { layer: l, .. } => {
            let (x, y) = (values[l.src], values[l.dst]);
            if !x.len.is_multiple_of(groups) {
                return Err("incomplete linear group".into());
            }
            let (k, c) = (x.len / groups, y.len / groups);
            if k > MAX_DOT || c.checked_mul(k).is_none_or(|n| n > MAX_TABLE) {
                return Err(format!("{c} × {k} weights, K at most {MAX_DOT}"));
            }
            if l.weights.len() != c * k || l.bias.len() != c {
                return Err(format!(
                    "{} weights and {} biases for {c} × {k}",
                    l.weights.len(),
                    l.bias.len()
                ));
            }
            let requants = if y.dtype == Dtype::I32 { 0 } else { c };
            if l.requant.len() != requants {
                return Err(format!(
                    "{} rescales for {requants} channels",
                    l.requant.len()
                ));
            }
            Ok(elems(k) * elems(y.len))
        }
        Op::Gather { src, dst, indices } => {
            let (x, y) = (values[*src], values[*dst]);
            if x.dtype != y.dtype
                || indices.len() != y.len
                || indices.iter().any(|i| *i as usize >= x.len)
            {
                return Err("invalid gather type, length or index".into());
            }
            Ok(elems(y.len))
        }
        Op::Relu { src, dst } => {
            if values[*src].dtype != values[*dst].dtype || values[*src].len != values[*dst].len {
                return Err("ReLU keeps type and length".into());
            }
            Ok(elems(values[*src].len))
        }
        Op::Lut { src, dst, .. } => {
            let (x, y) = (values[*src], values[*dst]);
            if x.dtype != Dtype::I8 || y.dtype != Dtype::I8 || x.len != y.len {
                return Err("a lookup table maps i8 to i8 of the same length".into());
            }
            Ok(elems(x.len))
        }
        Op::Softmax(s) | Op::MaskedSoftmax { layer: s, .. } => {
            let (x, y) = (values[s.src], values[s.dst]);
            if let Op::MaskedSoftmax { mask, .. } = op {
                let len = values[*mask].len;
                if len != y.len && len != y.len / groups {
                    return Err("mask must cover one or all groups".into());
                }
            }
            if y.dtype != Dtype::I16 || y.len != x.len {
                return Err("softmax writes i16 of its input's length".into());
            }
            Ok(elems(x.len))
        }
        Op::LayerNorm(n) | Op::GroupLayerNorm { layer: n, .. } => {
            let (x, y) = (values[n.src], values[n.dst]);
            if x.dtype != Dtype::I8 {
                return Err("layer normalization reads i8".into());
            }
            narrow(y, "layer normalization output")?;
            if y.len != x.len {
                return Err("layer normalization keeps the length".into());
            }
            Ok(elems(x.len))
        }
        Op::ResAdd { a, b, dst } => {
            let (a, b, y) = (values[*a], values[*b], values[*dst]);
            if a.dtype != b.dtype || a.dtype != y.dtype || a.len != b.len || a.len != y.len {
                return Err("adds values of different types or lengths".into());
            }
            if !same_scale(a.scale, b.scale) {
                return Err("adds values of different scales".into());
            }
            Ok(elems(a.len))
        }
        Op::MaskedSum(m) => {
            let (x, mask, y) = (values[m.src], values[m.mask], values[m.dst]);
            narrow(y, "masked sum output")?;
            if m.items.checked_mul(y.len) != Some(x.len) {
                return Err(format!(
                    "{} elements for {} items of {}",
                    x.len, m.items, y.len
                ));
            }
            if m.mask_column
                .checked_add(m.items)
                .is_none_or(|end| end > mask.len)
            {
                return Err(format!(
                    "mask columns {}..{} of a {}-element value",
                    m.mask_column,
                    m.mask_column.saturating_add(m.items),
                    mask.len
                ));
            }
            Ok(elems(x.len))
        }
        Op::Concat { parts, dst } => {
            let y = values[*dst];
            if parts.is_empty() || parts.len() > MAX_CONCAT {
                return Err(format!("{} parts, must be 1 to {MAX_CONCAT}", parts.len()));
            }
            if parts.iter().any(|p| values[*p].dtype != y.dtype) {
                return Err("concatenates different types".into());
            }
            let len = parts
                .iter()
                .fold(0u64, |sum, p| sum.saturating_add(values[*p].len as u64));
            if len != y.len as u64 {
                return Err("parts do not add up to the output's length".into());
            }
            Ok(elems(y.len))
        }
        Op::Embedding(e) => {
            let y = values[e.dst];
            narrow(y, "embedding")?;
            if e.column >= values[0].len {
                return Err(format!(
                    "column {} of a {}-element request row",
                    e.column, values[0].len
                ));
            }
            if e.table.is_empty() || e.table.len() % y.len != 0 || e.table.len() > MAX_TABLE {
                return Err(format!("{} entries for rows of {}", e.table.len(), y.len));
            }
            if y.dtype == Dtype::I8 && e.table.iter().any(|v| i8::try_from(*v).is_err()) {
                return Err("an i8 table entry is out of range".into());
            }
            Ok(elems(y.len))
        }
    }
}

/// `A_max` of a value: the magnitude of its type's full range.
fn a_max(v: Value) -> u64 {
    v.dtype.magnitude()
}

/// `max_c (acc_bound_c · M_c + 2^(n_c − 1))` over the channels whose
/// `(M, n)` lie in the domain, or the reasons it does not.
fn requant_item(
    bounds: impl Iterator<Item = u64>,
    params: &[Requant],
) -> Result<ProofItem, String> {
    if let Some(rq) = params.iter().find(|rq| !rq.is_valid()) {
        return Err(format!(
            "rescale (M {}, n {}) is outside M ∈ [1, 65535], n ∈ [1, 62] or not normalized \
             (M < 32768 needs n = 62)",
            rq.m, rq.n
        ));
    }
    let value = bounds
        .zip(params)
        .map(|(b, rq)| u128::from(b) * u128::from(rq.m) + (1u128 << (rq.n - 1)))
        .max()
        .unwrap_or(0);
    Ok(ProofItem {
        key: key::REQUANT_MAX,
        value: u64::try_from(value).unwrap_or(u64::MAX),
        limit: (1 << 62) - 1,
    })
}

/// `LayerNorm`'s largest square root input, `d · 255² / d + 1`, the same
/// for every length `d`.
pub(crate) const LN_ISQRT_IN: u64 = 255 * 255 + 1;
/// [`isqrt_trace`] of [`LN_ISQRT_IN`], which a test recomputes: loading a
/// package must not run the loop once per `LayerNorm`.
pub(crate) const LN_ISQRT_TRACE: (u64, u64) = (65_026, 255);

/// The largest intermediate of [`isqrt`]'s 16-bit restoring loop over every
/// input `0..=v_max`, and the largest root.
#[cfg(test)]
pub(crate) fn isqrt_trace(v_max: u32) -> (u64, u64) {
    let (mut top, mut root_max) = (0u64, 0u64);
    for v in 0..=v_max {
        let (mut rem, mut res, mut one) = (u64::from(v), 0u64, 1u64 << 14);
        for _ in 0..8 {
            let t = res + one;
            top = top.max(t).max(rem);
            if rem >= t {
                rem -= t;
                res = (res >> 1) + one;
            } else {
                res >>= 1;
            }
            top = top.max(res);
            one >>= 2;
        }
        root_max = root_max.max(res);
    }
    (top, root_max)
}

/// The proof items of a checked operator, in record order.
fn prove(op: &Op, values: &[Value]) -> Result<Vec<ProofItem>, String> {
    let item = |key: u32, value: u64, limit: u64| ProofItem { key, value, limit };
    let i32_max = i32::MAX as u64;
    Ok(match op {
        Op::BatchMatMul(m) => {
            // The triangle inequality also bounds every partial sum.
            let k = m.inner as u64;
            let bound = k * a_max(values[m.a]) * a_max(values[m.b]);
            vec![
                item(key::K, k, MAX_DOT as u64),
                item(key::DOT_MAX, bound, FAST_BOUND),
                requant_item(core::iter::once(bound), &[m.requant])?,
            ]
        }
        Op::Linear(l) | Op::GroupLinear { layer: l, .. } => {
            let (x, y) = (values[l.src], values[l.dst]);
            let (k, a) = (x.len / op.groups(), a_max(x));
            let rows = || l.weights.chunks_exact(k).zip(&l.bias);
            let dot =
                |(row, bias): (&[i8], &i32)| row_sum(row) * a + u64::from(bias.unsigned_abs());
            let dot_max = rows().map(dot).max().unwrap_or(0);
            let mut items = vec![item(key::K, k as u64, MAX_DOT as u64)];
            if l.segment == 0 {
                items.push(item(key::DOT_MAX, dot_max, FAST_BOUND));
            } else {
                let max_segment = match x.dtype {
                    Dtype::I8 => MAX_SEGMENT_I8,
                    _ => MAX_SEGMENT_I16,
                };
                let count = k.div_ceil(l.segment);
                let seg_max = (0..count)
                    .map(|s| {
                        let span = s * l.segment..k.min((s + 1) * l.segment);
                        l.weights
                            .chunks_exact(k)
                            .map(|row| row_sum(&row[span.clone()]))
                            .max()
                            .unwrap_or(0)
                            * a
                    })
                    .max()
                    .unwrap_or(0);
                items.push(item(key::SEG_LEN, l.segment as u64, max_segment as u64));
                items.push(item(key::SEG_COUNT, count as u64, MAX_DOT as u64));
                items.push(item(key::SEG_MAX, seg_max, SEGMENT_BOUND));
                items.push(item(key::WIDE_MAX, dot_max, i64::MAX as u64));
            }
            if y.dtype == Dtype::I32 {
                if l.segment != 0 {
                    return Err("an i32 head cannot be segmented".into());
                }
                if l.scales.len() != 1 {
                    return Err(format!(
                        "an i32 head has one weight scale, not {}",
                        l.scales.len()
                    ));
                }
            } else {
                items.push(requant_item(rows().map(dot), &l.requant)?);
            }
            items
        }
        Op::LayerNorm(n) | Op::GroupLayerNorm { layer: n, .. } => {
            let d = values[n.src].len / op.groups();
            if !(1..=MAX_NORM).contains(&d) {
                return Err(format!("length {d}, must be 1 to {MAX_NORM}"));
            }
            if n.gamma.len() != d || n.beta.len() != d {
                return Err(format!(
                    "{} γ and {} β for length {d}",
                    n.gamma.len(),
                    n.beta.len()
                ));
            }
            let beta = n
                .beta
                .iter()
                .map(|b| u64::from(b.unsigned_abs()))
                .max()
                .unwrap_or(0);
            if beta > MAX_BETA {
                return Err(format!("|β| = {beta} exceeds 2^30"));
            }
            let gamma = n
                .gamma
                .iter()
                .map(|g| u64::from(g.unsigned_abs()))
                .max()
                .unwrap_or(0);
            let d = d as u64;
            let sum_sq = d * 255 * 255;
            let v_max = sum_sq / d + 1;
            debug_assert_eq!(v_max, LN_ISQRT_IN);
            let (top, sigma) = LN_ISQRT_TRACE;
            let cg = 255 * gamma;
            let mut items = vec![
                item(key::LN_SUM_MAX, d * 128, i32_max),
                item(key::LN_DIFF_MAX, 255, 255),
                item(key::LN_SUMSQ_MAX, sum_sq, i32_max),
                item(key::ISQRT_IN_MAX, v_max, 65_535),
                item(key::ISQRT_ITER_MAX, top, 65_535),
                item(key::SIGMA_MAX, sigma, 255),
                item(key::LN_CG_MAX, cg, i32_max),
                item(key::LN_BETA_MAX, beta, MAX_BETA),
                item(key::LN_Z_MAX, cg + beta, i32_max),
            ];
            items.push(requant_item(core::iter::once(cg + beta), &[n.requant])?);
            items
        }
        Op::Softmax(s) | Op::MaskedSoftmax { layer: s, .. } => {
            let mut x = values[s.src];
            x.len /= op.groups();
            if !(1..=MAX_NORM).contains(&x.len) {
                return Err(format!("length {}, must be 1 to {MAX_NORM}", x.len));
            }
            let shift_max = match x.dtype {
                Dtype::I8 => 0,
                _ => MAX_SOFTMAX_SHIFT,
            };
            if s.shift > shift_max {
                return Err(format!("shift {} for {:?} input", s.shift, x.dtype));
            }
            if s.lut[0] == 0 {
                return Err("exponent table entry 0 is 0".into());
            }
            let e = u64::from(s.lut.iter().copied().max().unwrap_or(0));
            vec![
                item(key::SM_DIFF_MAX, 2 * a_max(x) - 1, u64::from(u32::MAX)),
                item(key::SM_SUM_MAX, x.len as u64 * e, i32_max),
                item(key::SM_NUM_MAX, e * 32_767, i32_max),
            ]
        }
        Op::MaskedSum(m) => {
            if !(1..=MAX_NORM).contains(&m.items) {
                return Err(format!("{} items, must be 1 to {MAX_NORM}", m.items));
            }
            let sum = m.items as u64 * a_max(values[m.src]);
            vec![
                item(key::MS_SUM_MAX, sum, 1 << 27),
                requant_item(core::iter::once(sum), &[m.requant])?,
            ]
        }
        Op::ResAdd { a, .. } => vec![item(key::RA_SUM_MAX, 2 * a_max(values[*a]), 65_536)],
        Op::Gather { .. }
        | Op::Relu { .. }
        | Op::Lut { .. }
        | Op::Concat { .. }
        | Op::Embedding(_) => Vec::new(),
    })
}

/// `Σ|w|`.
fn row_sum(weights: &[i8]) -> u64 {
    weights.iter().map(|w| u64::from(w.unsigned_abs())).sum()
}

/// Evaluates one checked operator for one row.
fn eval(op: &Op, row: &[Vec<i32>], values: &[Value]) -> Vec<i32> {
    match op {
        Op::BatchMatMul(m) => {
            let y = values[m.dst];
            let mut result = Vec::with_capacity(y.len);
            for (i, left) in row[m.a].chunks_exact(m.inner).enumerate() {
                let base = (i / m.rows) * m.inner * m.cols;
                for j in 0..m.cols {
                    let dot: i32 = left
                        .iter()
                        .enumerate()
                        .map(|(k, x)| x * row[m.b][base + k * m.cols + j])
                        .sum();
                    result.push(requant(i64::from(dot), m.requant, y.dtype));
                }
            }
            result
        }
        Op::Gather { src, indices, .. } => indices.iter().map(|i| row[*src][*i as usize]).collect(),
        Op::GroupLinear { groups, layer: l } => row[l.src]
            .chunks_exact(values[l.src].len / groups)
            .flat_map(|x| linear(l, x, values[l.dst].dtype))
            .collect(),
        Op::GroupLayerNorm { groups, layer: n } => row[n.src]
            .chunks_exact(values[n.src].len / groups)
            .flat_map(|x| layer_norm(n, x, values[n.dst].dtype))
            .collect(),
        Op::MaskedSoftmax {
            groups,
            layer: s,
            mask,
        } => {
            let width = values[s.src].len / groups;
            row[s.src]
                .chunks_exact(width)
                .zip(row[*mask].chunks_exact(width).cycle())
                .flat_map(|(x, m)| softmax(s, x, Some(m)))
                .collect()
        }
        Op::Linear(l) => linear(l, &row[l.src], values[l.dst].dtype),
        Op::Relu { src, .. } => row[*src].iter().map(|v| (*v).max(0)).collect(),
        Op::Lut { src, table, .. } => row[*src]
            .iter()
            .map(|v| i32::from(table[(*v + 128) as usize]))
            .collect(),
        Op::Softmax(s) => softmax(s, &row[s.src], None),
        Op::LayerNorm(n) => layer_norm(n, &row[n.src], values[n.dst].dtype),
        Op::ResAdd { a, b, dst } => {
            let dtype = values[*dst].dtype;
            row[*a]
                .iter()
                .zip(&row[*b])
                .map(|(x, y)| saturate(i64::from(*x) + i64::from(*y), dtype))
                .collect()
        }
        Op::MaskedSum(m) => {
            let y = values[m.dst];
            let mask = &row[m.mask][m.mask_column..m.mask_column + m.items];
            // |sum| ≤ items · A_max ≤ 2^27.
            let mut sums = vec![0i32; y.len];
            for (item, selected) in row[m.src].chunks_exact(y.len).zip(mask) {
                if *selected != 0 {
                    for (sum, v) in sums.iter_mut().zip(item) {
                        *sum += *v;
                    }
                }
            }
            sums.into_iter()
                .map(|s| requant(i64::from(s), m.requant, y.dtype))
                .collect()
        }
        Op::Concat { parts, .. } => parts.iter().flat_map(|p| row[*p].iter().copied()).collect(),
        Op::Embedding(e) => {
            let dim = values[e.dst].len;
            let index = row[0][e.column] as usize;
            e.table[index * dim..(index + 1) * dim]
                .iter()
                .map(|v| i32::from(*v))
                .collect()
        }
    }
}

fn linear(l: &Linear, x: &[i32], out: Dtype) -> Vec<i32> {
    let k = x.len();
    l.weights
        .chunks_exact(k)
        .enumerate()
        .map(|(o, row)| {
            let acc: i64 = if l.segment == 0 {
                // The row bound (≤ 2^31 − 1, bias included) holds for every
                // partial sum in any order.
                let dot = row
                    .iter()
                    .zip(x)
                    .fold(0i32, |acc, (w, v)| acc.wrapping_add(i32::from(*w) * *v));
                i64::from(dot.wrapping_add(l.bias[o]))
            } else {
                let segments = row
                    .chunks(l.segment)
                    .zip(x.chunks(l.segment))
                    .map(|(w, v)| {
                        let part = w
                            .iter()
                            .zip(v)
                            .fold(0i32, |acc, (w, v)| acc.wrapping_add(i32::from(*w) * *v));
                        i64::from(part)
                    })
                    .sum::<i64>();
                segments + i64::from(l.bias[o])
            };
            match out {
                Dtype::I32 => acc as i32,
                dtype => requant(acc, l.requant[o], dtype),
            }
        })
        .collect()
}

fn softmax(s: &Softmax, x: &[i32], mask: Option<&[i32]>) -> Vec<i32> {
    let valid = |i: usize| mask.is_none_or(|m| m[i] != 0);
    let Some(max) = x
        .iter()
        .enumerate()
        .filter(|(i, _)| valid(*i))
        .map(|(_, v)| *v)
        .max()
    else {
        return vec![0; x.len()];
    };
    let exps: Vec<u32> = x
        .iter()
        .enumerate()
        .map(|(i, v)| {
            if !valid(i) {
                return 0;
            }
            let d = (max - *v) as u32;
            u32::from(s.lut[(d >> s.shift).min(255) as usize])
        })
        .collect();
    let sum: u32 = exps.iter().sum();
    exps.iter().map(|e| (e * 32_767 / sum) as i32).collect()
}

fn layer_norm(n: &LayerNorm, x: &[i32], out: Dtype) -> Vec<i32> {
    let d = x.len() as u32;
    let mean = div_trunc(x.iter().sum::<i32>(), d);
    let sum_sq: u32 = x.iter().map(|v| ((*v - mean) * (*v - mean)) as u32).sum();
    let sigma = isqrt(sum_sq / d + 1);
    x.iter()
        .zip(n.gamma.iter().zip(&n.beta))
        .map(|(v, (gamma, beta))| {
            let q = div_trunc((*v - mean) * i32::from(*gamma), sigma);
            requant(i64::from(q + *beta), n.requant, out)
        })
        .collect()
}
