//! Limits and saved state of the `vera:sim@1.1` inference imports
//! ([RFC 0003](../../../../docs/en/rfcs/0003-deterministic-integer-inference.md)
//! section 1).

/// Maximum delay in simulation frames.
pub const MAX_INFER_DELAY: i32 = 60;
pub const INFER_PENDING_WORK: u64 = 2 * INFER_FRAME_WORK;
pub const MAX_SLOW_REQUESTS: usize = 2;

/// Rows one `infer_run` or `infer_submit` call may evaluate (`max_rows`).
pub const MAX_INFER_ROWS: u32 = 64;
/// Static work all of a module's inference calls may use per frame.
pub const INFER_FRAME_WORK: u64 = 8_000_000;
/// Static work its `infer_run` calls may use per frame.
pub const INFER_RUN_WORK: u64 = 1_000_000;
/// Request plus response bytes its `infer_run` and `infer_submit` calls
/// may move per frame.
pub const INFER_FRAME_BYTES: u64 = 64 << 10;
/// Request bytes that may wait for `infer_take`.
pub const INFER_PENDING_BYTES: u64 = 128 << 10;
/// Evaluation costs one operation per this much static work, rounded up.
pub const INFER_WORK_PER_OP: u64 = 4096;
/// Bytes of the fixed part of `InferInfo` (appendix, "Inference layouts").
pub const INFER_INFO_BYTES: usize = 32;
/// Bytes `InferInfo` adds per output.
pub const INFER_INFO_OUTPUT_BYTES: usize = 12;

/// A request `infer_submit` queued and `infer_take` has not taken.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct InferRequest {
    pub ticket: u32,
    /// The model's index in the module's `vera.models` section.
    pub model: u32,
    pub rows: u32,
    /// Submission frame.
    pub frame: i32,
    /// The request rows, as copied from module memory.
    pub input: Vec<u8>,
    /// Zero in historical saves means availability in the next frame.
    #[serde(default)]
    pub delay_minus_one: u8,
}

impl InferRequest {
    pub fn due(&self) -> i64 {
        i64::from(self.frame) + 1 + i64::from(self.delay_minus_one)
    }
}

/// A module's inference state between frames (RFC 0003 section 5): the
/// next ticket and the requests waiting. Saves carry it, and the state hash
/// covers it; results are recomputed when taken.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct InferState {
    /// Tickets count from 1.
    pub next_ticket: u32,
    /// In ticket order.
    pub pending: Vec<InferRequest>,
}

impl Default for InferState {
    fn default() -> Self {
        Self {
            next_ticket: 1,
            pending: Vec::new(),
        }
    }
}

impl InferState {
    /// Request bytes waiting.
    pub fn pending_bytes(&self) -> u64 {
        self.pending.iter().map(|r| r.input.len() as u64).sum()
    }
}
