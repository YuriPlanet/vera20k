pub(super) use wasmtime::{
    Caller, Engine, Error, Extern, Instance, Linker, Memory, Module, Store, Val, ValType,
};
use std::fmt::Write as _;
use std::sync::OnceLock;

use wasmtime::{Config, Trap, WasmBacktrace};

pub(super) fn common_engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| Engine::new(&config()).expect("valid runtime configuration"))
}

use super::{Ctx, TrapKind};

/// Compiling a module can succeed even when macOS will kill the process on
/// the first instruction it generates. Check the signature once, before
/// trying native code. Fall back to Pulley if the flags are unavailable.

#[cfg(target_os = "macos")]
fn hardened_runtime() -> Option<bool> {
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::number::CFNumber;
    use core_foundation::string::{CFString, CFStringRef};
    use security_framework::os::macos::code_signing::{Flags, SecCode};

    const SIGNATURE_RUNTIME: i64 = 0x10000; // kSecCodeSignatureRuntime
    unsafe extern "C" {
        static kSecCodeInfoFlags: CFStringRef;
        fn SecCodeCopySigningInformation(
            code: CFTypeRef,
            flags: u32,
            info: *mut CFDictionaryRef,
        ) -> i32;
    }

    let code = SecCode::for_self(Flags::NONE).ok()?;
    let mut info = std::ptr::null();
    // SAFETY: the API accepts a live SecCode, writes a retained dictionary
    // on success and exposes kSecCodeInfoFlags as a borrowed string key.
    unsafe {
        if SecCodeCopySigningInformation(code.as_CFTypeRef(), 0, &mut info) != 0 || info.is_null() {
            return None;
        }
        let info = CFDictionary::<CFString, CFType>::wrap_under_create_rule(info);
        let flags = info
            .find(kSecCodeInfoFlags)?
            .downcast::<CFNumber>()?
            .to_i64()?;
        Some(flags & SIGNATURE_RUNTIME != 0)
    }
}

/// A separate engine for native decoder code where the process permits it.
/// A process under the hardened runtime may not run code it writes.
pub(super) fn decoder_machine_code_engine() -> Option<&'static Engine> {
    #[cfg(target_os = "macos")]
    {
        DECODER_MACHINE_CODE_ENGINE
            .get_or_init(|| {
                if hardened_runtime()? {
                    return None;
                }
                Engine::new(&decoder_config()).ok()
            })
            .as_ref()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// The settings every engine here shares.
fn config() -> Config {
    let mut config = Config::new();
    config.consume_fuel(false);
    config.cranelift_nan_canonicalization(false);
    config.wasm_simd(false);
    config.wasm_relaxed_simd(false);
    config.wasm_multi_memory(false);
    config.wasm_memory64(false);
    config.wasm_tail_call(false);
    // Threads and reference types are off in this feature set; the load
    // checks enforce the full allowlist with wasmparser before compiling.
    config
}






pub(super) fn trap_kind(error: &wasmtime::Error) -> TrapKind {
    match error.downcast_ref::<Trap>() {
        Some(Trap::UnreachableCodeReached) => TrapKind::Unreachable,
        Some(Trap::MemoryOutOfBounds | Trap::HeapMisaligned) => TrapKind::MemoryOutOfBounds,
        Some(Trap::TableOutOfBounds) => TrapKind::TableOutOfBounds,
        Some(Trap::IndirectCallToNull) => TrapKind::IndirectCallToNull,
        Some(Trap::BadSignature) => TrapKind::BadSignature,
        Some(Trap::IntegerOverflow) => TrapKind::IntegerOverflow,
        Some(Trap::IntegerDivisionByZero) => TrapKind::IntegerDivisionByZero,
        Some(Trap::BadConversionToInteger) => TrapKind::BadConversionToInteger,
        Some(Trap::StackOverflow) => TrapKind::StackOverflow,
        _ => TrapKind::Other,
    }
}

/// Longest diagnostic kept in a stop reason: the raw error, then leading Wasm
/// frames. It bounds saves and player-visible stop reasons.
const MAX_TRAP_DETAIL_CHARS: usize = 2048;

/// Wasmtime's raw error chain and captured Wasm backtrace as one bounded line.
///
/// Wasmtime's own `Display` puts the backtrace before the trap text; this
/// puts the root cause first so truncation cannot drop the error itself. Each
/// frame carries its function index, function and module offsets, and name
/// when Wasmtime knows one. Wasmtime captures at most 20 frames by default.
/// The diagnostic names the runtime that stopped the module; the stop itself
/// stays the same on every runtime.
pub(super) fn trap_detail(error: &Error) -> Option<String> {
    let backtrace = error.downcast_ref::<WasmBacktrace>();
    let backtrace_text = backtrace.map(ToString::to_string);
    let mut causes: Vec<String> = error
        .chain()
        .map(ToString::to_string)
        .filter(|cause| backtrace_text.as_deref() != Some(cause.as_str()))
        .collect();
    if causes.is_empty() {
        return None;
    }
    causes.reverse();

    let mut detail = String::from("wasmtime error: ");
    for (index, cause) in causes.iter().enumerate() {
        if index > 0 {
            detail.push_str(": ");
        }
        detail.extend(
            cause
                .chars()
                .map(|c| if c == '\n' || c == '\r' { ' ' } else { c }),
        );
    }
    if let Some(backtrace) = backtrace {
        detail.push_str("; wasm backtrace:");
        for (index, frame) in backtrace.frames().iter().enumerate() {
            let _ = write!(detail, "; #{index} func_index={}", frame.func_index());
            if let Some(offset) = frame.func_offset() {
                let _ = write!(detail, " func_offset={offset:#x}");
            }
            if let Some(offset) = frame.module_offset() {
                let _ = write!(detail, " module_offset={offset:#x}");
            }
            if let Some(name) = frame.func_name() {
                let _ = write!(detail, " name={name:?}");
            }
        }
    }
    if detail.chars().count() > MAX_TRAP_DETAIL_CHARS {
        detail = detail.chars().take(MAX_TRAP_DETAIL_CHARS - 1).collect();
        detail.push('…');
    }
    Some(detail)
}

pub(super) fn instantiate(
    linker: &Linker<Ctx>,
    store: &mut Store<Ctx>,
    module: &Module,
) -> Result<Instance, Error> {
    linker.instantiate(store, module)
}

pub(super) fn host_stop(_: crate::host::Stop) -> Error {
    Error::msg("stopped by a host call")
}
