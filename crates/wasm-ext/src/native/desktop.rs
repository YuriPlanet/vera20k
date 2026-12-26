use std::fmt::Write as _;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(super) use wasmtime::{
    Caller, Engine, Error, Extern, Instance, Linker, Memory, Module, Store, Val, ValType,
};
use wasmtime::{Config, Trap, WasmBacktrace};

use super::{Ctx, TrapKind};

/// Resolution of the decoder epoch ticker.
#[cfg(target_has_atomic = "64")]
const EPOCH_TICK: Duration = Duration::from_millis(25);

static DECODER_ENGINE: OnceLock<Engine> = OnceLock::new();
#[cfg(target_os = "macos")]
static DECODER_MACHINE_CODE_ENGINE: OnceLock<Option<Engine>> = OnceLock::new();

pub(super) fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = config();
        // Both supported Macs are 64-bit little-endian. Interpret guest code so
        // a notarized game can call it under the hardened runtime.
        #[cfg(target_os = "macos")]
        config.target("pulley64").expect("valid Pulley target");
        // Only reachable on a broken host configuration; the engine is the
        // same for every module, so this is not module data.
        Engine::new(&config).expect("the module engine configuration is valid")
    })
}

/// The decoder engine: identical to [`engine`] except epoch interruption is on
/// so a slow or malicious decoder call cannot stall the game past its
/// wall-clock deadline, without adding epoch checks to deterministic simulation
/// or client modules.
pub(super) fn decoder_engine() -> &'static Engine {
    DECODER_ENGINE.get_or_init(|| {
        let mut config = decoder_config();
        #[cfg(target_os = "macos")]
        config.target("pulley64").expect("valid Pulley target");
        Engine::new(&config).expect("the decoder engine configuration is valid")
    })
}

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

/// An engine of machine code where [`decoder_engine`] interprets (macOS): a
/// content decoder ([`crate::DecoderModuleOn`]) decrypts every block a game
/// reads, ten times as fast compiled. A process under the hardened runtime may
/// not run code it writes; its decoder is interpreted as every module is.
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

fn decoder_config() -> Config {
    let mut config = config();
    #[cfg(target_has_atomic = "64")]
    config.epoch_interruption(true);
    config
}

/// Gives a newly created decoder store a non-zero initial deadline before any
/// guest code runs.
pub(super) fn init_decoder_store(store: &mut Store<Ctx>) {
    #[cfg(target_has_atomic = "64")]
    store.set_epoch_deadline(1);
    #[cfg(not(target_has_atomic = "64"))]
    let _ = store;
}

#[cfg(target_has_atomic = "64")]
struct TickerState {
    active: usize,
    running: bool,
}

#[cfg(target_has_atomic = "64")]
struct EpochTicker {
    state: Mutex<TickerState>,
    wake: Condvar,
}

#[cfg(target_has_atomic = "64")]
fn epoch_ticker() -> &'static Arc<EpochTicker> {
    static TICKER: OnceLock<Arc<EpochTicker>> = OnceLock::new();
    TICKER.get_or_init(|| {
        Arc::new(EpochTicker {
            state: Mutex::new(TickerState {
                active: 0,
                running: false,
            }),
            wake: Condvar::new(),
        })
    })
}

#[cfg(target_has_atomic = "64")]
fn increment_decoder_epochs() {
    if let Some(engine) = DECODER_ENGINE.get() {
        engine.increment_epoch();
    }
    #[cfg(target_os = "macos")]
    if let Some(Some(engine)) = DECODER_MACHINE_CODE_ENGINE.get() {
        engine.increment_epoch();
    }
}

#[cfg(target_has_atomic = "64")]
struct RunningReset<'a>(&'a EpochTicker);

#[cfg(target_has_atomic = "64")]
impl Drop for RunningReset<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        state.running = false;
    }
}

#[cfg(target_has_atomic = "64")]
fn run_epoch_ticker(ticker: &EpochTicker) {
    let _reset = RunningReset(ticker);
    loop {
        let mut state = ticker.state.lock().unwrap_or_else(|e| e.into_inner());
        while state.active == 0 {
            state = ticker.wake.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        let next_tick = Instant::now() + EPOCH_TICK;
        loop {
            let remaining = next_tick.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (guard, timeout) = ticker
                .wake
                .wait_timeout(state, remaining)
                .unwrap_or_else(|e| e.into_inner());
            state = guard;
            if state.active == 0 || timeout.timed_out() {
                break;
            }
        }
        if state.active > 0 {
            drop(state);
            increment_decoder_epochs();
        }
    }
}

/// Active wall-clock deadline scope for a decoder call.
pub(super) struct DeadlineGuard {
    #[cfg(target_has_atomic = "64")]
    ticker: &'static Arc<EpochTicker>,
}

#[cfg(target_has_atomic = "64")]
impl Drop for DeadlineGuard {
    fn drop(&mut self) {
        let mut state = self.ticker.state.lock().unwrap_or_else(|e| e.into_inner());
        state.active = state.active.saturating_sub(1);
    }
}

/// Arms an epoch deadline for one decoder export call and wakes the ticker
/// while the call is in flight (zero background wakeups when idle). If spawning
/// the ticker thread fails transiently, logs a warning and retries lazily on
/// the next decoder call instead of permanently wedging.
pub(super) fn arm_deadline(store: &mut Store<Ctx>, deadline: Duration) -> DeadlineGuard {
    #[cfg(target_has_atomic = "64")]
    {
        let ticker = epoch_ticker();
        let (was_idle, need_spawn) = {
            let mut state = ticker.state.lock().unwrap_or_else(|e| e.into_inner());
            let idle = state.active == 0;
            state.active = state.active.saturating_add(1);
            let spawn = !state.running;
            if spawn {
                state.running = true;
            }
            (idle, spawn)
        };
        if need_spawn {
            let worker = Arc::clone(ticker);
            if let Err(error) = std::thread::Builder::new()
                .name("wasm-decoder-epoch".into())
                .spawn(move || run_epoch_ticker(&worker))
            {
                let mut state = ticker.state.lock().unwrap_or_else(|e| e.into_inner());
                state.running = false;
                eprintln!("warning: cannot start wasm decoder epoch ticker thread: {error}");
            }
        } else if was_idle {
            ticker.wake.notify_one();
        }
        // Add one guard tick so a tick that fires right after `set_epoch_deadline`
        // never cuts the full `deadline` short.
        let ticks = u64::try_from(deadline.as_millis().div_ceil(EPOCH_TICK.as_millis()))
            .unwrap_or(u64::MAX / 2)
            .max(1)
            .saturating_add(1);
        store.set_epoch_deadline(ticks);
        DeadlineGuard { ticker }
    }
    #[cfg(not(target_has_atomic = "64"))]
    {
        let _ = (store, deadline);
        DeadlineGuard {}
    }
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
        Some(Trap::Interrupt) => TrapKind::Deadline,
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
