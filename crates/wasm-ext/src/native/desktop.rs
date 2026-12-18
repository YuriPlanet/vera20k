use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(super) use wasmtime::{
    Caller, Engine, Error, Extern, Instance, Linker, Memory, Module, Store, Val, ValType,
};
use wasmtime::{Config, Trap};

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

/// An engine of machine code where [`decoder_engine`] interprets (macOS): a
/// content decoder ([`crate::DecoderModuleOn`]) decrypts every block a game
/// reads, ten times as fast compiled. A process under the hardened runtime may
/// not run code it writes; its decoder is interpreted as every module is.
pub(super) fn decoder_machine_code_engine() -> Option<&'static Engine> {
    #[cfg(target_os = "macos")]
    {
        DECODER_MACHINE_CODE_ENGINE
            .get_or_init(|| Engine::new(&decoder_config()).ok())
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
struct EpochTicker {
    active: Mutex<usize>,
    wake: Condvar,
}

#[cfg(target_has_atomic = "64")]
fn epoch_ticker() -> &'static Arc<EpochTicker> {
    static TICKER: OnceLock<Arc<EpochTicker>> = OnceLock::new();
    TICKER.get_or_init(|| {
        let ticker = Arc::new(EpochTicker {
            active: Mutex::new(0),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&ticker);
        let _ = std::thread::Builder::new()
            .name("wasm-decoder-epoch".into())
            .spawn(move || run_epoch_ticker(&worker));
        ticker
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
fn run_epoch_ticker(ticker: &EpochTicker) {
    loop {
        let mut active = ticker.active.lock().unwrap_or_else(|e| e.into_inner());
        while *active == 0 {
            active = ticker.wake.wait(active).unwrap_or_else(|e| e.into_inner());
        }
        let next_tick = Instant::now() + EPOCH_TICK;
        loop {
            let remaining = next_tick.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (guard, timeout) = ticker
                .wake
                .wait_timeout(active, remaining)
                .unwrap_or_else(|e| e.into_inner());
            active = guard;
            if *active == 0 || timeout.timed_out() {
                break;
            }
        }
        if *active > 0 {
            drop(active);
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
        let mut active = self.ticker.active.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
    }
}

/// Arms an epoch deadline for one decoder export call and wakes the ticker
/// while the call is in flight (zero background wakeups when idle).
pub(super) fn arm_deadline(store: &mut Store<Ctx>, deadline: Duration) -> DeadlineGuard {
    #[cfg(target_has_atomic = "64")]
    {
        let ticker = epoch_ticker();
        let was_idle = {
            let mut active = ticker.active.lock().unwrap_or_else(|e| e.into_inner());
            let idle = *active == 0;
            *active = active.saturating_add(1);
            idle
        };
        if was_idle {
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
