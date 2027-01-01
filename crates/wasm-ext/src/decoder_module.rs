//! One loaded content decoder ([`crate::decoder`]), over any [`Runtime`]: the same load checks and
//! rewrite as every module, the `vera:decoder@1.0` imports ([`crate::decoder_host`]) and a budget
//! per call. It holds the session blob the launcher handed over with it.
//!
//! - **Exports.** `buffer(i32) -> i32`, `open(i32, i32) -> i32`,
//!   `decrypt_block(i32, i64, i32, i32, i32) -> i32` and `close(i32)`, all of them; a module
//!   without one, or with another signature, does not load.
//! - **Faults.** Running out of budget, exceeding the wall-clock deadline, a trap or an invalid
//!   argument marks the instance faulted ([`DecoderModuleOn::is_faulted`]) so callers can reload
//!   from a fresh handoff instead of reusing potentially corrupted guest state.

use std::sync::Arc;
use std::time::Duration;

use wasmparser::ValType;

use crate::decoder::{DECODER_BUDGET_PER_BYTE, DECODER_CALL_BUDGET, DECODER_MEMORY};
use crate::host::Ctx;
use crate::instrument;
use crate::module::{self, Arg, Runtime, World, export_shaped, invoke, invoke_i32};
use crate::sections::Sections;
use crate::{Fault, LoadError, PAGE_BYTES};

/// Default per-call wall-clock deadline for native content decoders so a slow
/// or malicious decoder cannot stall callers past a few seconds even when a
/// large block carries a high operation budget on an interpreted backend.
pub const DECODER_CALL_DEADLINE: Duration = Duration::from_secs(10);

const EXPORTS: [(&str, &[ValType], &[ValType]); 4] = [
    ("buffer", &[ValType::I32], &[ValType::I32]),
    ("open", &[ValType::I32, ValType::I32], &[ValType::I32]),
    (
        "decrypt_block",
        &[ValType::I32, ValType::I64, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    ("close", &[ValType::I32], &[]),
];

fn describe(fault: Fault) -> String {
    match fault {
        Fault::Budget => "the decoder ran out of its operation budget".into(),
        Fault::Trap(why) => format!("the decoder trapped: {why}"),
        Fault::Invalid(why) => format!("the decoder made an invalid call: {why}"),
        Fault::Backlog(n) => format!("the decoder fell {n} records behind"),
    }
}

/// One loaded content decoder.
pub struct DecoderModuleOn<R> {
    rt: R,
    faulted: bool,
}

#[allow(private_bounds)]
impl<R: Runtime> DecoderModuleOn<R> {
    /// Checks the module (imports only from `vera:decoder@1.0`, the four exports), rewrites and
    /// instantiates it with `session` as its session blob; runs no code.
    pub fn load(bytes: &[u8], session: Vec<u8>) -> Result<Self, LoadError> {
        module::check(bytes, World::Decoder)?;
        let max_pages = (DECODER_MEMORY / PAGE_BYTES) as u64;
        let rewritten = instrument::rewrite(bytes, max_pages).map_err(LoadError::Invalid)?;
        for (name, params, results) in EXPORTS {
            if !export_shaped(&rewritten.exports, name, params, results)? {
                return Err(LoadError::Invalid(format!("a decoder exports {name}; this one does not")));
            }
        }
        let mut ctx = Ctx::new(Arc::new(Sections::default()));
        ctx.session = session.into();
        let mut rt = R::instantiate(&rewritten.bytes, ctx, World::Decoder).map_err(LoadError::Invalid)?;
        rt.set_deadline(Some(DECODER_CALL_DEADLINE));
        Ok(Self { rt, faulted: false })
    }

    /// Overrides the per-call wall-clock deadline enforced on native runtimes.
    pub fn set_deadline(&mut self, deadline: Duration) {
        self.rt.set_deadline(Some(deadline.max(Duration::from_millis(1))));
    }

    /// Whether any guest call on this instance trapped, exhausted its budget,
    /// exceeded its wall-clock deadline, or violated a host call invariant.
    /// Normal guest error returns (such as `open` or `decrypt_block` returning
    /// a negative status) leave this false.
    pub fn is_faulted(&self) -> bool {
        self.faulted
    }

    fn call(&mut self, name: &str, args: &[Arg], budget: u64) -> Result<i32, String> {
        match invoke_i32(&mut self.rt, name, args, budget) {
            Ok((_, value)) => Ok(value),
            Err(fault) => {
                self.faulted = true;
                Err(describe(fault))
            }
        }
    }

    /// Where the module's area of `len` bytes starts in its memory.
    fn area(&mut self, len: usize) -> Result<usize, String> {
        let asked = i32::try_from(len).map_err(|_| format!("{len} bytes are more than a decoder takes"))?;
        let ptr = self.call("buffer", &[Arg::I32(asked)], DECODER_CALL_BUDGET)?;
        usize::try_from(ptr)
            .ok()
            .filter(|&ptr| ptr != 0 && ptr.checked_add(len).is_some_and(|end| end <= self.rt.memory_len()))
            .ok_or_else(|| format!("the decoder has no room for {len} bytes"))
    }

    /// Opens the file whose whole header is `header`: the decoder's handle for it.
    pub fn open(&mut self, header: &[u8]) -> Result<u32, String> {
        let ptr = self.area(header.len())?;
        if !self.rt.write_memory(ptr, header) {
            return Err("cannot write the header to the decoder".into());
        }
        let handle = self.call("open", &[Arg::I32(ptr as i32), Arg::I32(header.len() as i32)], DECODER_CALL_BUDGET)?;
        u32::try_from(handle).map_err(|_| format!("the decoder refuses the file (error {handle})"))
    }

    /// Block `index` of open file `file`: its plaintext into `plain` from its sealed bytes; the
    /// plaintext's length.
    pub fn decrypt_block(&mut self, file: u32, index: u64, sealed: &[u8], plain: &mut [u8]) -> Result<usize, String> {
        let ptr = self.area(sealed.len().saturating_mul(2))?;
        let out = ptr + sealed.len();
        if !self.rt.write_memory(ptr, sealed) {
            return Err("cannot write the block to the decoder".into());
        }
        let budget = DECODER_CALL_BUDGET.saturating_add(DECODER_BUDGET_PER_BYTE.saturating_mul(sealed.len() as u64));
        let args = [
            Arg::I32(file as i32),
            Arg::I64(index as i64),
            Arg::I32(ptr as i32),
            Arg::I32(sealed.len() as i32),
            Arg::I32(out as i32),
        ];
        let n = self.call("decrypt_block", &args, budget)?;
        let n = usize::try_from(n).map_err(|_| format!("the block does not decrypt (error {n})"))?;
        let into = plain.get_mut(..n).ok_or_else(|| format!("the decoder returned {n} bytes, more than the block"))?;
        if !self.rt.read_memory(out, into) {
            return Err("cannot read the plaintext from the decoder".into());
        }
        Ok(n)
    }

    pub fn close(&mut self, file: u32) {
        if invoke(&mut self.rt, "close", &[Arg::I32(file as i32)], DECODER_CALL_BUDGET).is_err() {
            self.faulted = true;
        }
    }

    /// The lines the decoder logged since the last call.
    pub fn take_log(&mut self) -> Vec<String> {
        self.rt.with_ctx(|ctx| std::mem::take(&mut ctx.decoder_log))
    }
}
