//! A3 experimental offline controller. Only this module's owner-side half
//! has Simulation access. The worker owns its Wasm instance and RNG; its
//! sole observation is an immutable, bounded standard-seat image.
//! Not a default launch mode; no lockstep, replay or save continuation.
use std::sync::{Arc, Mutex, TryLockError, atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering}};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use vera20k_wasm_ext::{ActionParams, Export, Fault, FindPage, Invalid, Query, SimHost,
    SimModule, Status, property_name};
use vera20k_wasm_ext_abi::snapshot_v1 as wire;
use crate::rules::ruleset::RuleSet;
use crate::sim::{rng::SimRng, scenario_session::{ScenarioGameMode, ScenarioSession}, world::Simulation};
use super::{ASYNC_SLOT_MARKER, ModuleSource, SimExtModulesExt, REF_GLOBAL,
    ext_runtime, ext_runtime_mut, ext_slots, orders::order_house_allowed,
    snapshot_view::{SeatSnapshot, capture_standard_snapshot}};

const STARTING: u8 = 0;
const IDLE: u8 = 1;
const THINKING: u8 = 2;
const FAULTED: u8 = 3;
const STOPPED: u8 = 4;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Binary logic frames, not wall-clock time.
    pub snapshot_interval: u32,
}
impl Default for Config {
    fn default() -> Self { Self { snapshot_interval: 4 } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerPhase { Starting, Idle, Thinking, Faulted, Stopped }
#[derive(Clone, Debug)]
pub struct Diagnostics {
    pub phase: WorkerPhase,
    pub published: u64,
    pub replaced: u64,
    pub publication_busy: u64,
    pub last_snapshot_frame: Option<u32>,
    pub last_snapshot_bytes: usize,
    pub snapshot_micros: u64,
    pub callbacks: u64,
    pub host_ops: u64,
    pub worker_micros: u64,
    pub logs: u64,
}
#[derive(Default)]
struct Shared {
    latest: Mutex<Option<Arc<SeatSnapshot>>>,
    stop: AtomicBool,
    phase: AtomicU8,
    callbacks: AtomicU64,
    host_ops: AtomicU64,
    worker_micros: AtomicU64,
    logs: AtomicU64,
    failure: Mutex<Option<String>>,
}

pub(super) struct Controller {
    shared: Arc<Shared>,
    thread: Thread,
    house: usize,
    config: Config,
    published: u64,
    replaced: u64,
    publication_busy: u64,
    last_snapshot_frame: Option<u32>,
    last_snapshot_bytes: usize,
    snapshot_micros: u64,
}

impl Drop for Controller {
    fn drop(&mut self) {
        // Never join from the simulation. Compatibility interpreters have
        // no instruction quota; a currently running guest may not return.
        // It cannot read any new world state or mutate it after owner drop.
        self.shared.stop.store(true, Ordering::Release);
        self.thread.unpark();
    }
}

fn micros(start: Instant) -> u64 { start.elapsed().as_micros().min(u64::MAX as u128) as u64 }

pub(super) fn session_allowed(session: &ScenarioSession) -> bool {
    session.game_mode() == ScenarioGameMode::Skirmish
        && !session.execution_topology().is_lockstep() && !session.replay_observer()
}

fn authority(sim: &Simulation, seat: u8) -> Option<usize> {
    if !session_allowed(sim.session()) || sim.replay_presentation_enabled() { return None; }
    let claims = sim.ext_modules().claims();
    let house = claims.bot_house(seat)?;
    if !claims.bot_policy_of_seat(seat).is_some_and(crate::skirmish_launch::BotSeatPolicy::is_standard_player)
        || !order_house_allowed(sim.houses(), claims, ModuleSource::Bot(seat), house) {
        return None;
    }
    Some(house)
}

/// Trusted native opt-in. Must be called before this seat has a module.
/// The caller establishes standard-seat claims using normal launch code.
/// Never accepts a caller-selected foreign house or a replay/network seat.
pub fn install(sim: &mut Simulation, rules: &RuleSet, seat: u8, bytes: &[u8],
    config: Config) -> Result<(), String> {
    let house = authority(sim, seat).ok_or("offline async AI requires a standard computer seat in offline skirmish")?;
    if config.snapshot_interval == 0 || config.snapshot_interval > 120 {
        return Err("snapshot interval must be 1..=120 frames".into());
    }
    if bytes == ASYNC_SLOT_MARKER || ext_slots(sim.ext_modules()).iter().any(|s| s.source == ModuleSource::Bot(seat)) {
        return Err("offline async AI requires an unoccupied seat module slot".into());
    }
    if bytes.len() > 16 * 1024 * 1024 { return Err("async guest exceeds preview source size limit".into()); }
    let shared = Arc::new(Shared::default());
    let thread_shared = Arc::clone(&shared);
    let bytes = bytes.to_vec();
    let seed = sim.session().seed() as u64 ^ (u64::from(seat) + 1).wrapping_mul(0x9e3779b97f4a7c15);
    let handle = thread::Builder::new().name(format!("vera-ai-seat-{seat}"))
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                worker_main(&bytes, seat, seed, &thread_shared)
            }));
            match result {
                Ok(Ok(())) => thread_shared.phase.store(STOPPED, Ordering::Release),
                other => {
                    let reason = match other { Ok(Err(e)) => e, _ => "worker panic".into() };
                    if let Ok(mut failure) = thread_shared.failure.lock() { *failure = Some(reason); }
                    thread_shared.phase.store(FAULTED, Ordering::Release);
                }
            }
        }).map_err(|e| format!("cannot spawn async AI: {e}"))?;
    let controller = Controller { shared, thread: handle.thread().clone(), house, config,
        published: 0, replaced: 0, publication_busy: 0, last_snapshot_frame: None,
        last_snapshot_bytes: 0, snapshot_micros: 0 };
    // Detach: even failure to install the slot cannot join a guest.
    drop(handle);
    sim.install_ext_module(rules, ModuleSource::Bot(seat), ASYNC_SLOT_MARKER)?;
    ext_runtime_mut(sim.ext_modules_mut()).async_workers.insert(seat, controller);
    Ok(())
}

pub fn diagnostics(sim: &Simulation, seat: u8) -> Option<Diagnostics> {
    let c = ext_runtime(sim.ext_modules())?.async_workers.get(&seat)?;
    let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
    Some(Diagnostics {
        phase: match c.shared.phase.load(Ordering::Acquire) {
            IDLE => WorkerPhase::Idle, THINKING => WorkerPhase::Thinking,
            FAULTED => WorkerPhase::Faulted, STOPPED => WorkerPhase::Stopped,
            _ => WorkerPhase::Starting,
        },
        published: c.published, replaced: c.replaced, publication_busy: c.publication_busy,
        last_snapshot_frame: c.last_snapshot_frame, last_snapshot_bytes: c.last_snapshot_bytes,
        snapshot_micros: c.snapshot_micros, callbacks: get(&c.shared.callbacks),
        host_ops: get(&c.shared.host_ops), worker_micros: get(&c.shared.worker_micros),
        logs: get(&c.shared.logs),
    })
}

// Called once at the existing module safe point, before synchronous guests.
// No blocking lock, guest call, join or mutable world pointer in this path.
pub(super) fn drive(sim: &mut Simulation, rules: &RuleSet) {
    if ext_runtime(sim.ext_modules()).is_none_or(|rt| rt.async_workers.is_empty()) { return; }
    let workers = std::mem::take(&mut ext_runtime_mut(sim.ext_modules_mut()).async_workers);
    for (seat, mut c) in workers {
        let Some(index) = ext_slots(sim.ext_modules()).iter().position(|s|
            s.source == ModuleSource::Bot(seat) && s.module.bytes() == ASYNC_SLOT_MARKER && s.disabled.is_none())
        else { continue; };
        let result = if authority(sim, seat) != Some(c.house) {
            Err("async seat authority revoked".into())
        } else if c.shared.phase.load(Ordering::Acquire) >= FAULTED {
            Err(c.shared.failure.try_lock().ok().and_then(|f| f.clone()).unwrap_or_else(|| "worker ended".into()))
        } else {
            c.publish(sim, rules, seat)
        };
        match result {
            Ok(()) => { ext_runtime_mut(sim.ext_modules_mut()).async_workers.insert(seat, c); }
            Err(reason) => {
                drop(c);
                super::disable_ext_module(sim, index, Export::Frame, Fault::Invalid(reason));
            }
        }
    }
}

impl Controller {
    fn publish(&mut self, sim: &Simulation, rules: &RuleSet, seat: u8) -> Result<(), String> {
        let frame = sim.session().binary_frame();
        if self.last_snapshot_frame.is_some_and(|prev| frame.saturating_sub(prev) < self.config.snapshot_interval) {
            return Ok(());
        }
        let start = Instant::now();
        let image = match capture_standard_snapshot(sim, rules, seat).map_err(|e| e.0)? {
            Ok(image) => image,
            Err(Status::Refused) => return Ok(()), // oversized image: no partial visibility
            Err(status) => return Err(format!("snapshot unavailable: {status:?}")),
        };
        self.snapshot_micros = micros(start);
        match self.shared.latest.try_lock() {
            Ok(mut slot) => {
                self.last_snapshot_bytes = image.wire_bytes();
                if slot.replace(image).is_some() { self.replaced += 1; }
                self.last_snapshot_frame = Some(frame);
                self.published += 1;
            }
            Err(TryLockError::WouldBlock) => { self.publication_busy += 1; return Ok(()); }
            Err(TryLockError::Poisoned(_)) => return Err("snapshot mailbox poisoned".into()),
        }
        self.thread.unpark();
        Ok(())
    }
}

fn worker_main(bytes: &[u8], seat: u8, seed: u64, shared: &Shared) -> Result<(), String> {
    let mut module = SimModule::load(bytes, ModuleSource::Bot(seat).limits()).map_err(|e| e.to_string())?;
    if !module.has_export(Export::Frame) || [Export::Rules, Export::Events, Export::Decide, Export::Message].iter()
        .any(|&export| module.has_export(export)) {
        return Err("offline async guest must export on_frame and no live-world callbacks".into());
    }
    let mut rng = SimRng::new(seed);
    let mut started = false;
    while !shared.stop.load(Ordering::Acquire) {
        shared.phase.store(IDLE, Ordering::Release);
        let image = shared.latest.lock().map_err(|_| "snapshot mailbox poisoned")?.take();
        let Some(image) = image else { thread::park_timeout(Duration::from_millis(10)); continue; };
        if shared.stop.load(Ordering::Acquire) { break; }
        shared.phase.store(THINKING, Ordering::Release);
        let start = Instant::now();
        let mut host = WorkerHost { image, rng: &mut rng, shared };
        if !started {
            for export in [Export::Init, Export::ScenarioStart] {
                module.call(export, u64::MAX, &mut host).map_err(|e| e.to_string())?;
            }
            started = true;
        }
        let ops = module.call(Export::Frame, u64::MAX, &mut host).map_err(|e| e.to_string())?;
        shared.callbacks.fetch_add(1, Ordering::Relaxed);
        shared.host_ops.store(ops, Ordering::Relaxed);
        shared.worker_micros.store(micros(start), Ordering::Relaxed);
    }
    Ok(())
}

// All inherited optional imports refuse as Unsupported. No simulation,
// rules, world pointers, triggers, live kind/name lookups or direct writes.
struct WorkerHost<'a> {
    image: Arc<SeatSnapshot>,
    rng: &'a mut SimRng,
    shared: &'a Shared,
}
impl SimHost for WorkerHost<'_> {
    fn frame(&mut self) -> i32 { self.image.frame() as i32 }
    fn random(&mut self, lo: i32, hi: i32) -> i32 { super::random::module_random(self.rng, lo, hi) }
    fn log(&mut self, _: &str) { self.shared.logs.fetch_add(1, Ordering::Relaxed); }
    fn has_kind(&mut self, _: i32, _: i32) -> bool { false }
    fn lookup(&mut self, _: i32, _: &str) -> Result<(i32, Status), Invalid> { Ok((0, Status::Unsupported)) }
    fn name_of(&mut self, _: i32, _: i32) -> Result<(String, Status), Invalid> { Ok((String::new(), Status::Unsupported)) }
    fn get(&mut self, reference: i64, prop: i32) -> Result<(i64, Status), Invalid> {
        let name = property_name(prop).unwrap_or("");
        if reference == REF_GLOBAL && name == "SeatHouse" { return Ok((self.image.seat(), Status::Ok)); }
        let value = if reference == self.image.seat() {
            wire::HOUSE_FIELDS.iter().position(|&n| n == name).map(|i| self.image.house_fields()[i])
        } else if let Some(row) = self.image.object(reference) {
            wire::OBJECT_FIELDS.iter().position(|&n| n == name).map(|i| row.fields[i])
        } else { return Ok((0, Status::Gone)); };
        Ok(value.map_or((0, Status::Unsupported), |v| (v.value, v.status)))
    }
    fn snapshot_capture(&mut self) -> Result<(Vec<u8>, Status), Invalid> { Ok((self.image.encode(), Status::Ok)) }
    fn set(&mut self, _: i64, _: i32, _: i64) -> Result<Status, Invalid> { Ok(Status::Unsupported) }
    fn find(&mut self, _: &Query, _: usize) -> Result<(FindPage, Status), Invalid> { Ok((FindPage::default(), Status::Unsupported)) }
    fn var_get(&mut self, _: i64, _: i32) -> Result<(i64, Status), Invalid> { Ok((0, Status::Unsupported)) }
    fn var_set(&mut self, _: i64, _: i32, _: i64) -> Result<Status, Invalid> { Ok(Status::Unsupported) }
    fn action(&mut self, _: i32, _: i64, _: &ActionParams, _: &str) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
}
