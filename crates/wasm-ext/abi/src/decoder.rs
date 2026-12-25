//! The decoder world: the Wasm module a launcher hands the engine to read encrypted map and mod
//! files (`vera20k_util::util::content_crypt`), under `vera:decoder@1.0`.
//!
//! The engine writes into the area `buffer(len) -> ptr` returns and calls `open(ptr, len) -> i32`
//! with a file's whole header (a handle from 0 up, or a negative error),
//! `decrypt_block(handle, index: i64, in_ptr, in_len, out_ptr) -> i32` with one sealed block (the
//! plaintext's length, or a negative error) and `close(handle)`. The module reaches the engine
//! only through the imports below: the session blob the launcher handed over with it, and a log.
//! It never touches the game, so the engine runs it outside the simulation; it is never saved
//! or hashed.

/// The import module name.
pub const DECODER_IMPORT_MODULE: &str = "vera:decoder@1.0";

/// Every import: name and signature.
pub const DECODER_IMPORTS: &[(&str, &str)] = &[
    // Copies up to `cap` bytes of the session blob to `out`; the blob's whole length.
    ("session_blob", "(out: ptr, cap: i32) -> len: i32"),
    // One line of the decoder's log.
    ("log", "(ptr, len: i32)"),
];

/// The module's memory at most.
pub const DECODER_MEMORY: usize = 64 << 20;
/// Operations for a call that is not a block's.
pub const DECODER_CALL_BUDGET: u64 = 50_000_000;
/// Operations per sealed byte of a block, on top of [`DECODER_CALL_BUDGET`].
pub const DECODER_BUDGET_PER_BYTE: u64 = 400;
