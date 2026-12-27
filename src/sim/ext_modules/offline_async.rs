//! A3 experimental offline controller. Only this module's owner-side half
//! has Simulation access. The worker owns its Wasm instance and RNG; its
//! sole observation is an immutable, bounded standard-seat image.
//! Not a default launch mode; no lockstep, replay or save continuation.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, TryLockError, atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering}};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use vera20k_wasm_ext::{ActionParams, Export, Fault, FindPage, Invalid, Order, Query, SimHost,
    ModuleState, SimModule, Status, property_name};
use vera20k_wasm_ext_abi::{async_v1 as codes, ingress_v1, snapshot_v1 as wire};
use crate::sim::ext_state::{DispatchState, OrderReceipt, OrderTicket};
use super::ingress::{self, IngressOwner, IngressProducer, MailError, MailOutcome, MailStatus, MailTicket, Proposal};

use crate::rules::ruleset::RuleSet;
use crate::sim::{rng::SimRng, scenario_session::ScenarioSession, world::Simulation};
use super::{ASYNC_SLOT_MARKER, ModuleSource, SimExtModulesExt,
    ext_runtime, ext_runtime_mut, ext_slots, orders::order_house_allowed,
    snapshot_view::{SeatSnapshot, capture_standard_snapshot}};

const STARTING: u8 = 0;
const IDLE: u8 = 1;
const THINKING: u8 = 2;
const CHECKPOINTED: u8 = 3;
const FAULTED: u8 = 4;
const STOPPED: u8 = 5;

/// SavedSlot's existing bytes field carries this versioned offline-only
/// envelope, not a synchronous Wasm module. No save-layout fields change.
const CHECKPOINT_MAGIC: &[u8] = b"VERA.ASYNC.CP\x01";
const CHECKPOINT_HEADER: usize = 4 + 4 + 4 + 8 + 8 + 8 + 4 + 1;

#[derive(Clone)]
pub(super) struct WorkerCheckpoint {
    request: u64,
    next_sequence: u64,
    observed_frame: Option<u32>,
    started: bool,
    state: ModuleState,
    rng: SimRng,
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Binary logic frames, not wall-clock time.
    pub snapshot_interval: u32,
    /// Maximum observation age at owner admission (in binary frames).
    pub max_observation_lag: u32,
    /// Includes pending and unacknowledged terminal receipts.
    pub mailbox_capacity: usize,
}
impl Default for Config {
    fn default() -> Self { Self { snapshot_interval: 4, max_observation_lag: 60, mailbox_capacity: 256 } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerPhase { Starting, Idle, Thinking, Checkpointed, Faulted, Stopped }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointStatus {
    Running,
    Waiting,
    Ready { observed_frame: Option<u32>, next_sequence: u64, generation: u64 },
}
#[derive(Clone, Debug)]
pub struct Diagnostics {
    pub phase: WorkerPhase,
    pub generation: u64,
    pub restart_attempts: u8,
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
    pub snapshot_refused: u64,
    pub submitted: u64,
    pub acknowledged: u64,
    pub native_queued: u64,
    pub native_refused: u64,
    pub completed: u64,
    pub mailbox_busy: u64,
    pub stale: u64,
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
    submitted: AtomicU64,
    acknowledged: AtomicU64,
    #[cfg(all(test, tests_sim_ext))]
    pause: AtomicBool,
    failure: Mutex<Option<String>>,
    checkpoint_request: AtomicU64,
    checkpoint: Mutex<Option<Arc<WorkerCheckpoint>>>,
}

pub(super) struct Controller {
    shared: Arc<Shared>,
    thread: Thread,
    bytes: Arc<[u8]>,
    generation: u64,
    restart_attempts: u8,
    checkpoint_serial: u64,
    last_checkpoint: Option<Arc<WorkerCheckpoint>>,
    house: usize,
    config: Config,
    published: u64,
    replaced: u64,
    publication_busy: u64,
    last_snapshot_frame: Option<u32>,
    last_capture_attempt: Option<u32>,
    last_snapshot_bytes: usize,
    snapshot_micros: u64,
    snapshot_refused: u64,
    inbox: IngressOwner,
    start_frame: u32,
    sealed: VecDeque<(MailTicket, Arc<Proposal>)>,
    inflight: Vec<(MailTicket, OrderTicket)>,
    completions: VecDeque<(MailTicket, MailOutcome)>,
    receipt_cursor: u64,
    native_queued: u64,
    native_refused: u64,
    completed: u64,
    mailbox_busy: u64,
    stale: u64,
}

impl Drop for Controller {
    fn drop(&mut self) {
        // Never join from the simulation: a running guest may still use the
        // rest of `CALL_BUDGET`. It cannot read any new world state or mutate
        // it after owner drop.
        self.shared.stop.store(true, Ordering::Release);
        // No wait/retry during drop. The owner is going away regardless;
        // even if rotation is busy no producer has a route to the world.
        let _ = self.inbox.try_rotate(self.start_frame);
        self.thread.unpark();
    }
}

fn micros(start: Instant) -> u64 { start.elapsed().as_micros().min(u64::MAX as u128) as u64 }

/// Whether the world plays back a replay, whose commands are the recorded
/// ones. The app marks a replay's world before each frame.
pub(super) fn replaying(sim: &Simulation) -> bool {
    sim.debug_session_context() == crate::sim::cheats::DebugSessionContext::Replay
        || sim.session().replay_observer()
}

pub(super) fn session_allowed(session: &ScenarioSession) -> bool {
    session.is_offline_skirmish()
        && !session.execution_topology().is_lockstep() && !session.replay_observer()
}

fn authority(sim: &Simulation, seat: u8) -> Option<usize> {
    if !session_allowed(sim.session()) || replaying(sim) { return None; }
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
    validate_config(config)?;
    if bytes == ASYNC_SLOT_MARKER || ext_slots(sim.ext_modules()).iter().any(|s| s.source == ModuleSource::Bot(seat)) {
        return Err("offline async AI requires an unoccupied seat module slot".into());
    }
    if bytes.is_empty() || bytes.len() > crate::map::ext_module_pack::MAX_MODULE_BYTES {
        return Err("async guest violates module source size limit".into());
    }
    let controller = spawn_controller(sim.session(), seat, house, config, Arc::from(bytes), 1, 0, None, 0)?;
    sim.install_ext_module(rules, ModuleSource::Bot(seat), ASYNC_SLOT_MARKER)?;
    ext_runtime_mut(sim.ext_modules_mut()).async_workers.insert(seat, controller);
    Ok(())
}

fn validate_config(config: Config) -> Result<(), String> {
    if config.snapshot_interval == 0 || config.snapshot_interval > 120 {
        return Err("snapshot interval must be 1..=120 frames".into());
    }
    if config.max_observation_lag < config.snapshot_interval || config.max_observation_lag > 600
        || config.mailbox_capacity == 0 || config.mailbox_capacity > 4096 {
        return Err("invalid async mailbox or lag limits".into());
    }
    Ok(())
}

fn spawn_controller(session: &ScenarioSession, seat: u8, house: usize, config: Config,
    bytes: Arc<[u8]>, generation: u64, restart_attempts: u8,
    checkpoint: Option<Arc<WorkerCheckpoint>>, receipt_cursor: u64,
) -> Result<Controller, String> {
    let start_frame = session.binary_frame();
    let watermark = checkpoint.as_ref().map_or(0, |cp| cp.next_sequence);
    let (inbox, producer) = IngressOwner::new_with_watermark(
        config.mailbox_capacity, start_frame, generation, watermark)
        .map_err(|e| format!("async mailbox: {e:?}"))?;
    let shared = Arc::new(Shared::default());
    // All tickets below this watermark were settled and acknowledged at the
    // checkpoint. Preserve totals/IDs; native per-instance counters restart.
    shared.submitted.store(watermark, Ordering::Relaxed);
    shared.acknowledged.store(watermark, Ordering::Relaxed);
    let thread_shared = Arc::clone(&shared);
    let thread_bytes = Arc::clone(&bytes);
    let thread_checkpoint = checkpoint.clone();
    let seed = session.seed() as u64 ^ (u64::from(seat) + 1).wrapping_mul(0x9e3779b97f4a7c15);
    let handle = thread::Builder::new().name(format!("vera-ai-seat-{seat}-g{generation}"))
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                worker_main(&thread_bytes, seat, seed, &thread_shared, producer, thread_checkpoint)
            }));
            match result {
                Ok(Ok(())) => thread_shared.phase.store(STOPPED, Ordering::Release),
                other => {
                    let reason = match other {
                        Ok(Err(e)) => e,
                        Err(payload) => payload.downcast_ref::<String>().cloned()
                            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                            .map_or_else(|| "worker panic".to_owned(), |s| format!("worker panic: {s}")),
                        Ok(Ok(())) => "worker ended".into(),
                    };
                    if let Ok(mut failure) = thread_shared.failure.lock() { *failure = Some(reason); }
                    thread_shared.phase.store(FAULTED, Ordering::Release);
                }
            }
        }).map_err(|e| format!("cannot spawn async AI: {e}"))?;
    let controller = Controller { shared, thread: handle.thread().clone(), bytes, generation,
        restart_attempts, checkpoint_serial: 0, last_checkpoint: checkpoint, house, config,
        published: 0, replaced: 0, publication_busy: 0, last_snapshot_frame: None,
        last_capture_attempt: None, last_snapshot_bytes: 0, snapshot_micros: 0, snapshot_refused: 0,
        inbox, start_frame, sealed: VecDeque::new(), inflight: Vec::new(),
        completions: VecDeque::new(), receipt_cursor, native_queued: 0,
        native_refused: 0, completed: 0, mailbox_busy: 0, stale: 0 };
    // No join, including on failed install or replacement.
    drop(handle);
    Ok(controller)
}

pub fn diagnostics(sim: &Simulation, seat: u8) -> Option<Diagnostics> {
    let c = ext_runtime(sim.ext_modules())?.async_workers.get(&seat)?;
    let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
    Some(Diagnostics {
        phase: match c.shared.phase.load(Ordering::Acquire) {
            IDLE => WorkerPhase::Idle, THINKING => WorkerPhase::Thinking,
            CHECKPOINTED => WorkerPhase::Checkpointed,
            FAULTED => WorkerPhase::Faulted, STOPPED => WorkerPhase::Stopped,
            STARTING => WorkerPhase::Starting,
            _ => WorkerPhase::Faulted,
        },
        generation: c.generation, restart_attempts: c.restart_attempts,
        published: c.published, replaced: c.replaced, publication_busy: c.publication_busy,
        last_snapshot_frame: c.last_snapshot_frame, last_snapshot_bytes: c.last_snapshot_bytes,
        snapshot_micros: c.snapshot_micros, callbacks: get(&c.shared.callbacks),
        host_ops: get(&c.shared.host_ops), worker_micros: get(&c.shared.worker_micros),
        logs: get(&c.shared.logs), snapshot_refused: c.snapshot_refused,
        submitted: get(&c.shared.submitted), acknowledged: get(&c.shared.acknowledged),
        native_queued: c.native_queued, native_refused: c.native_refused,
        completed: c.completed, mailbox_busy: c.mailbox_busy, stale: c.stale,
    })
}

/// Trusted owner-side request. This does not block or interrupt a callback.
/// The worker keeps processing snapshots/acks until its mailbox is empty,
/// then parks at a between-callback checkpoint. The caller may cancel.
pub fn request_checkpoint(sim: &mut Simulation, seat: u8) -> Result<u64, String> {
    let house = authority(sim, seat).ok_or("async checkpoint authority gone")?;
    let c = ext_runtime_mut(sim.ext_modules_mut()).async_workers.get_mut(&seat)
        .ok_or("async checkpoint seat absent")?;
    if c.house != house || c.shared.phase.load(Ordering::Acquire) >= FAULTED {
        return Err("async checkpoint seat inactive".into());
    }
    let current = c.shared.checkpoint_request.load(Ordering::Acquire);
    if current != 0 { return Ok(current); }
    c.checkpoint_serial = c.checkpoint_serial.checked_add(1).ok_or("checkpoint request exhausted")?;
    c.shared.checkpoint_request.store(c.checkpoint_serial, Ordering::Release);
    c.thread.unpark();
    Ok(c.checkpoint_serial)
}

pub fn checkpoint_status(sim: &Simulation, seat: u8) -> Result<CheckpointStatus, String> {
    let c = ext_runtime(sim.ext_modules()).and_then(|rt| rt.async_workers.get(&seat))
        .ok_or("async checkpoint seat absent")?;
    if authority(sim, seat) != Some(c.house) || c.shared.phase.load(Ordering::Acquire) >= FAULTED {
        return Err("async checkpoint seat inactive".into());
    }
    if c.shared.checkpoint_request.load(Ordering::Acquire) == 0 {
        return Ok(CheckpointStatus::Running);
    }
    let slot = ext_slots(sim.ext_modules()).iter().find(|s| s.source == ModuleSource::Bot(seat)
        && s.module.bytes() == ASYNC_SLOT_MARKER && s.disabled.is_none())
        .ok_or("async checkpoint slot absent")?;
    if !slot.orders.is_empty() { return Ok(CheckpointStatus::Waiting); }
    Ok(c.ready_checkpoint().map_or(CheckpointStatus::Waiting, |cp| CheckpointStatus::Ready {
        observed_frame: cp.observed_frame, next_sequence: cp.next_sequence, generation: c.generation,
    }))
}

/// Release/cancel a save barrier. There is never a synchronous join or
/// wait on the simulation thread. A new request gets a new request token.
pub fn resume_checkpoint(sim: &mut Simulation, seat: u8) -> bool {
    let Some(c) = ext_runtime_mut(sim.ext_modules_mut()).async_workers.get_mut(&seat) else { return false; };
    if let Some(cp) = c.ready_checkpoint() {
        c.last_checkpoint = Some(cp);
    }
    c.shared.checkpoint_request.store(0, Ordering::Release);
    c.thread.unpark();
    true
}

impl Controller {
    fn ready_checkpoint(&self) -> Option<Arc<WorkerCheckpoint>> {
        let request = self.shared.checkpoint_request.load(Ordering::Acquire);
        if request == 0 || self.shared.phase.load(Ordering::Acquire) != CHECKPOINTED
            || !self.sealed.is_empty() || !self.inflight.is_empty() || !self.completions.is_empty() {
            return None;
        }
        let cp = self.shared.checkpoint.try_lock().ok()?.as_ref()?.clone();
        if cp.request != request || self.inbox.try_empty_watermark() != Ok(Some(cp.next_sequence)) {
            return None;
        }
        Some(cp)
    }

    pub(super) fn save_slot(&self, mut saved: super::SavedSlot) -> Result<super::SavedSlot, String> {
        let cp = self.ready_checkpoint()
            .ok_or_else(|| format!("async {:?} needs a settled checkpoint before saving", saved.source))?;
        if !saved.orders.is_empty() || saved.disabled.is_some() {
            return Err("async checkpoint has pending native orders or inactive slot".into());
        }
        let mut bytes = Vec::with_capacity(CHECKPOINT_MAGIC.len() + CHECKPOINT_HEADER + self.bytes.len());
        bytes.extend_from_slice(CHECKPOINT_MAGIC);
        bytes.extend_from_slice(&self.config.snapshot_interval.to_le_bytes());
        bytes.extend_from_slice(&self.config.max_observation_lag.to_le_bytes());
        bytes.extend_from_slice(&(self.config.mailbox_capacity as u32).to_le_bytes());
        bytes.extend_from_slice(&self.generation.to_le_bytes());
        bytes.extend_from_slice(&cp.next_sequence.to_le_bytes());
        // Option encoded without reserving a valid u32 frame.
        bytes.extend_from_slice(&cp.observed_frame.map_or(u64::MAX, u64::from).to_le_bytes());
        bytes.extend_from_slice(&(u32::try_from(self.house).map_err(|_| "async house index overflow")?).to_le_bytes());
        bytes.push(self.restart_attempts);
        bytes.extend_from_slice(&self.bytes);
        saved.bytes = bytes;
        saved.state = cp.state.clone();
        saved.rng = cp.rng.clone();
        saved.started = cp.started;
        Ok(saved)
    }
}

/// Decode only the versioned, settled offline checkpoint envelope. The
/// saved guest is loaded/restored on a new worker, never on the simulation
/// thread. The native slot remains the inert marker and has no saved orders.
pub(super) fn restore_controller(
    session: &ScenarioSession, houses: &crate::sim::houses::Houses,
    claims: &super::claims::DomainClaims, saved: &super::SavedSlot,
) -> Result<(u8, Controller), String> {
    let ModuleSource::Bot(seat) = saved.source else { return Err("async checkpoint is not a bot".into()); };
    if !session_allowed(session) || saved.disabled.is_some() || !saved.orders.is_empty()
        || saved.memory_seats != 0 {
        return Err("async checkpoint needs an active settled offline bot".into());
    }
    let data = saved.bytes.strip_prefix(CHECKPOINT_MAGIC).ok_or("unsupported async checkpoint version")?;
    if data.len() <= CHECKPOINT_HEADER { return Err("truncated async checkpoint".into()); }
    // Header width checked above; slices below have fixed, known lengths.
    let u32_at = |offset: usize| -> Result<u32, String> {
        Ok(u32::from_le_bytes(data[offset..offset+4].try_into().map_err(|_| "async u32 header")?))
    };
    let u64_at = |offset: usize| -> Result<u64, String> {
        Ok(u64::from_le_bytes(data[offset..offset+8].try_into().map_err(|_| "async u64 header")?))
    };
    let config = Config { snapshot_interval: u32_at(0)?, max_observation_lag: u32_at(4)?,
        mailbox_capacity: u32_at(8)? as usize };
    validate_config(config)?;
    let generation = u64_at(12)?.checked_add(1).filter(|&g| g > 1).ok_or("invalid async generation")?;
    let next_sequence = u64_at(20)?;
    if next_sequence > i64::MAX as u64 { return Err("invalid async sequence".into()); }
    let observed = u64_at(28)?;
    let observed_frame = if observed == u64::MAX { None } else {
        Some(u32::try_from(observed).map_err(|_| "invalid async observation frame")?)
    };
    if observed_frame.is_some_and(|f| f > session.binary_frame())
        || saved.started != observed_frame.is_some()
        || (!saved.started && next_sequence != 0) || !saved.rng.valid_checkpoint() {
        return Err("invalid async checkpoint state or observation frame".into());
    }
    let house = u32_at(36)? as usize;
    let restart_attempts = data[40];
    let bytes = &data[CHECKPOINT_HEADER..];
    if restart_attempts > 1 || bytes == ASYNC_SLOT_MARKER
        || bytes.len() > crate::map::ext_module_pack::MAX_MODULE_BYTES
        || !claims.bot_policy_of_seat(seat).is_some_and(crate::skirmish_launch::BotSeatPolicy::is_standard_player)
        || !order_house_allowed(houses, claims, saved.source, house) {
        return Err("invalid async checkpoint grant, guest size or retry budget".into());
    }
    let checkpoint = Arc::new(WorkerCheckpoint { request: 0, next_sequence, observed_frame,
        started: saved.started, state: saved.state.clone(), rng: saved.rng.clone() });
    let controller = spawn_controller(session, seat, house, config, Arc::from(bytes), generation,
        restart_attempts, Some(checkpoint), 0)?;
    Ok((seat, controller))
}

/// The native drain must fail closed if the sentinel is orphaned, even
/// before the next module safe point notices a worker fault/stop.
pub(super) fn live_for_drain(ext: &super::ExtModules, source: ModuleSource) -> bool {
    let ModuleSource::Bot(seat) = source else { return false; };
    ext_runtime(ext).and_then(|rt| rt.async_workers.get(&seat)).is_some_and(|c|
        !c.shared.stop.load(Ordering::Acquire) && c.shared.phase.load(Ordering::Acquire) < FAULTED)
}

/// Explicit terminal stop. The existing native AI fallback takes over.
/// The old worker is never joined and this slot is not reusable in-match.
pub fn stop(sim: &mut Simulation, seat: u8) -> bool {
    let Some(index) = ext_slots(sim.ext_modules()).iter().position(|s|
        s.source == ModuleSource::Bot(seat) && s.module.bytes() == ASYNC_SLOT_MARKER && s.disabled.is_none())
    else { return false; };
    if let Some(c) = ext_runtime_mut(sim.ext_modules_mut()).async_workers.remove(&seat) { drop(c); }
    super::disable_ext_module(sim, index, Export::Frame, Fault::Invalid("offline async AI stopped".into()));
    true
}

#[cfg(all(test, tests_sim_ext))]
pub(super) fn pause_for_test(sim: &Simulation, seat: u8, pause: bool) {
    let c = ext_runtime(sim.ext_modules()).unwrap().async_workers.get(&seat).unwrap();
    c.shared.pause.store(pause, Ordering::Release);
    c.thread.unpark();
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
            c.advance(sim, rules, seat)
        };
        match result {
            Ok(()) => { ext_runtime_mut(sim.ext_modules_mut()).async_workers.insert(seat, c); }
            Err(reason) => {
                let reason = format!("async seat {seat} generation {} guest {:08x} at frame {}: {reason}",
                    c.generation, super::fnv1a(c.bytes.iter().copied()), sim.session().binary_frame());
                // A clean init or a settled checkpoint is safe only if no
                // proposal has been accepted since that recovery point.
                // Never replay a possibly paid/executed command from a
                // stale checkpoint. The native fallback handles the rest.
                let checkpoint = c.last_checkpoint.clone();
                let watermark = checkpoint.as_ref().map_or(0, |cp| cp.next_sequence);
                let retry = authority(sim, seat) == Some(c.house)
                    && c.shared.phase.load(Ordering::Acquire) == FAULTED
                    && c.restart_attempts == 0
                    && c.shared.submitted.load(Ordering::Acquire) == watermark
                    && c.inbox.try_empty_watermark() == Ok(Some(watermark))
                    && c.sealed.is_empty() && c.inflight.is_empty() && c.completions.is_empty()
                    && ext_slots(sim.ext_modules())[index].orders.is_empty();
                if retry {
                    let house = c.house;
                    let config = c.config;
                    let bytes = Arc::clone(&c.bytes);
                    let next = c.generation.checked_add(1);
                    let cursor = ext_runtime(sim.ext_modules()).map_or(0,
                        |rt| rt.receipt_journal.latest_cursor(seat));
                    drop(c);
                    let notice = format!("async seat {seat} fault at frame {}: {reason}; trying one fresh instance",
                        sim.session().binary_frame());
                    log::warn!(target: "ext_module", "{notice}");
                    sim.ext_modules_mut().keep_log(notice.clone());
                    sim.post_module_notice(notice);
                    let replacement = next.ok_or_else(|| "async generation exhausted".to_owned())
                        .and_then(|generation| spawn_controller(sim.session(), seat, house, config,
                            bytes, generation, 1, checkpoint, cursor));
                    match replacement {
                        Ok(new) => { ext_runtime_mut(sim.ext_modules_mut()).async_workers.insert(seat, new); }
                        Err(error) => super::disable_ext_module(sim, index, Export::Frame,
                            Fault::Invalid(format!("{reason}; restart failed: {error}"))),
                    }
                } else {
                    drop(c);
                    super::disable_ext_module(sim, index, Export::Frame, Fault::Invalid(reason));
                }
            }
        }
    }
}

fn terminal(receipt: OrderReceipt) -> MailOutcome {
    match receipt.state {
        DispatchState::Cancelled => MailOutcome::Cancelled,
        DispatchState::NotDispatched => MailOutcome::Refused,
        DispatchState::ReceiverResults if receipt.applied == receipt.requested && receipt.refused == 0 => MailOutcome::Applied,
        DispatchState::ReceiverResults if receipt.applied == 0 => MailOutcome::Refused,
        DispatchState::ReceiverResults => MailOutcome::Indeterminate,
    }
}

fn mail_fault(e: MailError) -> String { format!("async mailbox: {e:?}") }

impl Controller {
    fn advance(&mut self, sim: &mut Simulation, rules: &RuleSet, seat: u8) -> Result<(), String> {
        let frame = sim.session().binary_frame();
        let earliest = frame.saturating_sub(self.config.max_observation_lag).max(self.start_frame);
        match self.inbox.try_advance_window(earliest, frame) {
            Ok(()) => {}
            Err(MailError::Busy) => { self.mailbox_busy += 1; return Ok(()); }
            Err(e) => return Err(mail_fault(e)),
        }
        // Existing native receiver receipts are our only execution evidence.
        // Gap/overflow cannot fabricate Applied; abandon correlation explicitly.
        let page = ingress::recent_receipts(sim, seat, self.receipt_cursor, self.config.mailbox_capacity)
            .ok_or("async receipt grant gone")?;
        self.receipt_cursor = page.next;
        if page.gap {
            for (ticket, _) in self.inflight.drain(..) {
                self.completions.push_back((ticket, MailOutcome::Indeterminate));
            }
        } else {
            for item in page.receipts {
                if let Some(i) = self.inflight.iter().position(|(_, native)| *native == item.receipt.ticket) {
                    let (ticket, _) = self.inflight.swap_remove(i);
                    self.completions.push_back((ticket, terminal(item.receipt)));
                }
            }
        }
        // Retry completion, never execution, on busy transport.
        if !self.flush_completions()? { return Ok(()); }
        match self.inbox.try_seal() {
            Ok(batch) => self.sealed.extend(batch),
            Err(MailError::Busy) => { self.mailbox_busy += 1; return Ok(()); }
            Err(e) => return Err(mail_fault(e)),
        }
        // One finite ready batch, bounded at each safe point by the
        // existing native queue entry limit, not a new AI/APM quota.
        for _ in 0..super::MAX_ORDERS_PER_FRAME {
            let Some((ticket, proposal)) = self.sealed.front().cloned() else { break; };
            match self.inbox.try_admit_sealed(ticket) {
                Ok(()) => {}
                Err(MailError::Busy) => { self.mailbox_busy += 1; break; }
                Err(MailError::StaleFrame) => {
                    self.stale += 1;
                    self.sealed.pop_front();
                    self.completions.push_back((ticket, MailOutcome::Refused));
                    continue;
                }
                Err(e) => return Err(mail_fault(e)),
            }
            self.sealed.pop_front();
            // Authorization was checked at this owner safe point, and the
            // same standard order validator and subsequent native drain
            // recheck actors, targeting, house, context and native limits.
            let source = ModuleSource::Bot(seat);
            let (ordinal, result) = sim.with_module_host(rules, source, |host| {
                let ordinal = host.orders.iter().filter(|o| o.frame == frame).count() as u32;
                (ordinal, host.queue_order_at(frame, ordinal, &proposal.order))
            });
            match result {
                Ok((ingress_v1::QUEUED, Status::Ok)) => {
                    self.native_queued += 1;
                    self.inflight.push((ticket, OrderTicket { source, house: self.house, frame, ordinal }));
                }
                // Unexpected duplicate with a fresh owner ordinal is not
                // proof of a second execution or of this ticket's result.
                Ok((ingress_v1::DUPLICATE, Status::Ok)) => {
                    self.completions.push_back((ticket, MailOutcome::Indeterminate));
                }
                _ => {
                    self.native_refused += 1;
                    self.completions.push_back((ticket, MailOutcome::Refused));
                }
            }
        }
        let _ = self.flush_completions()?;
        self.publish(sim, rules, seat)
    }

    fn flush_completions(&mut self) -> Result<bool, String> {
        while let Some(&(ticket, outcome)) = self.completions.front() {
            match self.inbox.try_complete(ticket, outcome) {
                Ok(()) => { self.completions.pop_front(); self.completed += 1; }
                Err(MailError::Busy) => { self.mailbox_busy += 1; return Ok(false); }
                Err(e) => return Err(mail_fault(e)),
            }
        }
        Ok(true)
    }

    fn publish(&mut self, sim: &Simulation, rules: &RuleSet, seat: u8) -> Result<(), String> {
        if self.shared.checkpoint_request.load(Ordering::Acquire) != 0
            && self.shared.phase.load(Ordering::Acquire) == CHECKPOINTED { return Ok(()); }
        let frame = sim.session().binary_frame();
        if self.last_capture_attempt.is_some_and(|prev| frame.saturating_sub(prev) < self.config.snapshot_interval) {
            return Ok(());
        }
        self.last_capture_attempt = Some(frame);
        let start = Instant::now();
        let image = match capture_standard_snapshot(sim, rules, seat).map_err(|e| e.0)? {
            Ok(image) => image,
            Err(Status::Refused) => {
                self.snapshot_refused += 1;
                self.snapshot_micros = micros(start);
                return Err("Bot observation exceeds the visible object limit".into());
            }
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

pub mod player_worker;
mod external_bridge;

/// Operations of one worker callback: 100 frames of a bot in the game thread.
/// A worker thinks beside the match, so it gets more than a bot does, but a
/// guest that never returns still stops.
const CALL_BUDGET: u64 = 100 * super::BOT_FRAME_BUDGET;

fn worker_main(bytes: &[u8], seat: u8, seed: u64, shared: &Shared, producer: IngressProducer,
    checkpoint: Option<Arc<WorkerCheckpoint>>,
) -> Result<(), String> {
    let limits = ModuleSource::Bot(seat).limits();
    let mut module = match checkpoint.as_ref() {
        Some(cp) => SimModule::restore_copilot(bytes, limits, &cp.state),
        None => SimModule::load_copilot(bytes, limits),
    }.map_err(|e| e.to_string())?;
    if !module.has_export(Export::Frame) || [Export::Rules, Export::Events, Export::Decide, Export::Message].iter()
        .any(|&export| module.has_export(export)) {
        return Err("offline async guest must export on_frame and no live-world callbacks".into());
    }
    let mut rng = checkpoint.as_ref().map_or_else(|| SimRng::new(seed), |cp| cp.rng.clone());
    let mut started = checkpoint.as_ref().is_some_and(|cp| cp.started);
    let mut next_sequence = checkpoint.as_ref().map_or(0, |cp| cp.next_sequence);
    let mut observed_frame = checkpoint.as_ref().and_then(|cp| cp.observed_frame);
    drop(checkpoint);
    while !shared.stop.load(Ordering::Acquire) {
        shared.phase.store(IDLE, Ordering::Release);
        let request = shared.checkpoint_request.load(Ordering::Acquire);
        if request != 0 && producer.try_empty_watermark() == Ok(Some(next_sequence)) {
            // The single producer is between callbacks. No submit or ack can
            // race this capture; the owner can only drain an already-empty
            // transport. Copy guest memory on this worker, not the game thread.
            let cp = Arc::new(WorkerCheckpoint { request, next_sequence, observed_frame,
                started, state: module.state(), rng: rng.clone() });
            *shared.checkpoint.lock().map_err(|_| "async checkpoint poisoned")? = Some(cp);
            shared.phase.store(CHECKPOINTED, Ordering::Release);
            while shared.checkpoint_request.load(Ordering::Acquire) == request
                && !shared.stop.load(Ordering::Acquire) {
                thread::park_timeout(Duration::from_millis(10));
            }
            // Discard the pre-barrier image. After resume the owner will
            // publish a new legal projection; no retained world reference.
            let _ = shared.latest.lock().map_err(|_| "snapshot mailbox poisoned")?.take();
            continue;
        }
        let image = shared.latest.lock().map_err(|_| "snapshot mailbox poisoned")?.take();
        let Some(image) = image else { thread::park_timeout(Duration::from_millis(10)); continue; };
        if shared.stop.load(Ordering::Acquire) { break; }
        shared.phase.store(THINKING, Ordering::Release);
        // The test seam stalls only the worker, after taking a real image.
        #[cfg(all(test, tests_sim_ext))]
        while shared.pause.load(Ordering::Acquire) && !shared.stop.load(Ordering::Acquire) {
            thread::park_timeout(Duration::from_millis(10));
        }
        if shared.stop.load(Ordering::Acquire) { break; }
        let start = Instant::now();
        observed_frame = Some(image.frame());
        let mut host = WorkerHost { image, encoded: None, rng: &mut rng, shared, producer: &producer,
            next_sequence: &mut next_sequence, seat, log_lines: 0 };
        if !started {
            for export in [Export::Init, Export::ScenarioStart] {
                module.call(export, CALL_BUDGET, &mut host).map_err(|e| e.to_string())?;
                host.log_lines = 0;
            }
            started = true;
        }
        let ops = module.call(Export::Frame, CALL_BUDGET, &mut host).map_err(|e| e.to_string())?;
        shared.callbacks.fetch_add(1, Ordering::Relaxed);
        shared.host_ops.store(ops, Ordering::Relaxed);
        shared.worker_micros.store(micros(start), Ordering::Relaxed);
    }
    Ok(())
}

/// A module's line as one line of the log file.
fn log_text(line: &str) -> String {
    line.chars().take(super::SHOWN_LOG_CHARS).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

// All inherited optional imports refuse as Unsupported. No simulation,
// rules, world pointers, triggers, live kind/name lookups or direct writes.
struct WorkerHost<'a> {
    image: Arc<SeatSnapshot>,
    encoded: Option<Arc<[u8]>>,
    rng: &'a mut SimRng,
    shared: &'a Shared,
    producer: &'a IngressProducer,
    next_sequence: &'a mut u64,
    seat: u8,
    /// Lines logged in this call of an export.
    log_lines: u32,
}
impl SimHost for WorkerHost<'_> {
    fn frame(&mut self) -> i32 { self.image.frame() as i32 }
    fn random(&mut self, lo: i32, hi: i32) -> i32 { super::random::module_random(self.rng, lo, hi) }
    /// To this machine's log file only, never the players' message list. On a
    /// LAN the module is another player's, so what one call writes is
    /// bounded like a shown line: the rest is only counted.
    fn log(&mut self, line: &str) {
        self.shared.logs.fetch_add(1, Ordering::Relaxed);
        if self.log_lines < super::MAX_SHOWN_LOG_LINES {
            self.log_lines += 1;
            log::info!(target: "copilot", "module (seat {}): {}", u16::from(self.seat) + 1, log_text(line));
        }
    }
    fn has_kind(&mut self, _: i32, _: i32) -> bool { false }
    fn lookup(&mut self, _: i32, _: &str) -> Result<(i32, Status), Invalid> { Ok((0, Status::Unsupported)) }
    fn name_of(&mut self, _: i32, _: i32) -> Result<(String, Status), Invalid> { Ok((String::new(), Status::Unsupported)) }
    fn get(&mut self, reference: i64, prop: i32) -> Result<(i64, Status), Invalid> {
        let name = property_name(prop).unwrap_or("");
        if name == "SeatHouse" && matches!(super::decode_ref(reference)?, Some(super::Ref::Global)) {
            return Ok((self.image.seat(), Status::Ok));
        }
        let value = if reference == self.image.seat() {
            wire::HOUSE_FIELDS.iter().position(|&n| n == name).map(|i| self.image.house_fields()[i])
        } else if let Some(row) = self.image.object(reference) {
            wire::OBJECT_FIELDS.iter().position(|&n| n == name).map(|i| row.fields[i])
        } else { return Ok((0, Status::Gone)); };
        Ok(value.map_or((0, Status::Unsupported), |v| (v.value, v.status)))
    }
    fn snapshot_capture(&mut self) -> Result<(Arc<[u8]>, Status), Invalid> {
        // Every read in this callback observes the same immutable image.
        let bytes = self.encoded.get_or_insert_with(|| self.image.encode().into());
        Ok((Arc::clone(bytes), Status::Ok))
    }
    fn copilot_intents(&mut self)->Result<(Vec<u8>,Status),Invalid> {
        Ok(self.image.intent_bytes().map_or((Vec::new(),Status::Unsupported),|bytes|(bytes.to_vec(),Status::Ok)))
    }
    fn async_submit(&mut self, order: &Order) -> Result<(i64, Status), Invalid> {
        if self.shared.stop.load(Ordering::Acquire) { return Ok((codes::REVOKED, Status::Ok)); }
        let sequence = *self.next_sequence;
        let ticket = i64::try_from(sequence).ok().and_then(|n| n.checked_add(1))
            .ok_or_else(|| Invalid("async ticket exhausted".into()))?;
        let proposal = Proposal { observed_frame: self.image.frame(), grant_generation:self.image.grant_generation(), order: order.clone() };
        let code = match self.producer.try_submit(sequence, proposal) {
            Ok(_) => {
                *self.next_sequence += 1;
                self.shared.submitted.fetch_add(1, Ordering::Relaxed);
                ticket
            }
            Err(MailError::Busy) => codes::BUSY,
            Err(MailError::Backpressure) => codes::BACKPRESSURE,
            Err(MailError::StaleFrame) => codes::STALE,
            Err(MailError::Revoked) => codes::REVOKED,
            Err(e) => return Err(Invalid(mail_fault(e))),
        };
        Ok((code, Status::Ok))
    }
    fn async_receipt(&mut self, ticket: i64, ack: bool) -> Result<(i64, Status), Invalid> {
        let Some(sequence) = ticket.checked_sub(1).and_then(|n| u64::try_from(n).ok()) else {
            return Ok((0, Status::Refused));
        };
        let status = match self.producer.try_receipt(sequence) {
            Ok(status) => status,
            Err(MailError::Busy) => return Ok((codes::BUSY, Status::Ok)),
            Err(MailError::RetiredOrUnknown) => return Ok((0, Status::Gone)),
            Err(e) => return Err(Invalid(mail_fault(e))),
        };
        let code = match status {
            MailStatus::Queued => codes::QUEUED,
            MailStatus::Sealed => codes::SEALED,
            MailStatus::Executing => codes::EXECUTING,
            MailStatus::Terminal(MailOutcome::Applied) => codes::APPLIED,
            MailStatus::Terminal(MailOutcome::Refused) => codes::REFUSED,
            MailStatus::Terminal(MailOutcome::Cancelled) => codes::CANCELLED,
            MailStatus::Terminal(MailOutcome::Indeterminate) => codes::INDETERMINATE,
        };
        if ack {
            if !matches!(status, MailStatus::Terminal(_)) { return Ok((0, Status::Refused)); }
            match self.producer.try_ack(sequence) {
                Ok(()) => { self.shared.acknowledged.fetch_add(1, Ordering::Relaxed); }
                Err(MailError::Busy) => return Ok((codes::BUSY, Status::Ok)),
                Err(MailError::RetiredOrUnknown) => return Ok((0, Status::Gone)),
                Err(e) => return Err(Invalid(mail_fault(e))),
            }
        }
        Ok((code, Status::Ok))
    }
    fn set(&mut self, _: i64, _: i32, _: i64) -> Result<Status, Invalid> { Ok(Status::Unsupported) }
    fn find(&mut self, _: &Query, _: usize) -> Result<(FindPage, Status), Invalid> { Ok((FindPage::default(), Status::Unsupported)) }
    fn var_get(&mut self, _: i64, _: i32) -> Result<(i64, Status), Invalid> { Ok((0, Status::Unsupported)) }
    fn var_set(&mut self, _: i64, _: i32, _: i64) -> Result<Status, Invalid> { Ok(Status::Unsupported) }
    fn action(&mut self, _: i32, _: i64, _: &ActionParams, _: &str) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
}
