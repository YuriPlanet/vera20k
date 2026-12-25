//! The `vera:decoder@1.0` imports ([`crate::decoder`]): the session blob the launcher handed over
//! with the module, and a log. A decoder reaches nothing else.

use crate::HOST_CALL_COST;
use crate::host::{Guest, MAX_DECODER_LOG, R, charge, check_buffer, copy_input, count_arg, fail, write};

/// Every decoder import: this module, its name, the function implementing it and its core Wasm
/// signature. `$wrap!` links one import into a runtime.
macro_rules! for_each_decoder_import {
    ($wrap:ident) => {
        $wrap!(decoder_host, "session_blob", session_blob(out: i32, cap: i32) -> i32);
        $wrap!(decoder_host, "log", log(ptr: i32, len: i32) -> ());
    };
}
pub(crate) use for_each_decoder_import;

const _: () = {
    let mut names = [""; vera20k_wasm_ext_abi::decoder::DECODER_IMPORTS.len()];
    let mut idx = 0usize;
    macro_rules! record {
        ($mod:ident, $name:literal, $f:ident ( $($arg:ident : $ty:ty),* ) -> $ret:ty) => {
            assert!(
                idx < names.len(),
                "for_each_decoder_import! has more entries than abi::decoder::DECODER_IMPORTS"
            );
            names[idx] = $name;
            idx += 1;
        };
    }
    for_each_decoder_import!(record);
    assert!(
        idx == names.len(),
        "for_each_decoder_import! has fewer entries than abi::decoder::DECODER_IMPORTS"
    );
    crate::host::assert_import_names_match(vera20k_wasm_ext_abi::decoder::DECODER_IMPORTS, &names);
};

/// Copies up to `cap` bytes of the session blob to `out`; the blob's whole length.
pub(crate) fn session_blob(g: &mut dyn Guest, out: i32, cap: i32) -> R<i32> {
    charge(g, HOST_CALL_COST)?;
    let cap = count_arg(cap, "capacity").map_err(|e| fail(g, e))?;
    let session = g.ctx().session.clone();
    let n = cap.min(session.len());
    if n > 0 {
        check_buffer(g, out, n, 1).map_err(|e| fail(g, e))?;
        charge(g, n as u64)?;
        write(g, out, &session[..n])?;
    }
    Ok(i32::try_from(session.len()).unwrap_or(i32::MAX))
}

pub(crate) fn log(g: &mut dyn Guest, ptr: i32, len: i32) -> R<()> {
    charge(g, HOST_CALL_COST)?;
    // Bound host memory independently of the guest's block-size budget.
    if len > 4096 {
        return Err(fail(g, crate::Invalid("decoder log line exceeds 4096 bytes".into())));
    }
    let bytes = copy_input(g, ptr, len)?;
    let log = &mut g.ctx_mut().decoder_log;
    if log.len() == MAX_DECODER_LOG {
        log.remove(0);
    }
    log.push(String::from_utf8_lossy(&bytes).into_owned());
    Ok(())
}
