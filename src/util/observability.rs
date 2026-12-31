//! Lightweight liveness heartbeats and the main-loop watchdog.
//!
//! The simulation, frame hand-off and main event loop stamp monotonic clocks
//! with relaxed atomic stores. A dedicated `watchdog` thread reads those
//! stamps every second and logs where the process stopped advancing, while the
//! log writer remains an independent thread. Nothing here allocates or blocks
//! on a hot path; the browser build keeps the state but starts no thread.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

#[cfg(not(target_has_atomic = "64"))]
use std::sync::atomic::AtomicU32 as AtomicStamp;
#[cfg(not(target_has_atomic = "64"))]
use std::sync::atomic::AtomicU32 as AtomicCounter;
#[cfg(target_has_atomic = "64")]
use std::sync::atomic::AtomicU64 as AtomicStamp;
#[cfg(target_has_atomic = "64")]
use std::sync::atomic::AtomicU64 as AtomicCounter;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use std::sync::{Arc, Condvar, Mutex};

use crate::util::time::{Duration, Instant};

#[cfg(target_has_atomic = "64")]
type Stamp = u64;
#[cfg(not(target_has_atomic = "64"))]
type Stamp = u32;

/// The event-loop work in progress on the main thread. `UserModal`,
/// `Sleeping` and `ShuttingDown` suppress stall reports; `Loading` uses a
/// longer threshold.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle = 0,
    Draw = 1,
    Acquire = 2,
    HandoffWait = 3,
    Loading = 4,
    UserModal = 5,
    SimWait = 6,
    ShuttingDown = 7,
    /// The event loop intentionally chose an indefinite `ControlFlow::Wait`
    /// (minimised/occluded shell with no service wake, or Android suspended).
    Sleeping = 8,
}

impl Phase {
    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Idle,
            1 => Self::Draw,
            2 => Self::Acquire,
            3 => Self::HandoffWait,
            4 => Self::Loading,
            5 => Self::UserModal,
            6 => Self::SimWait,
            7 => Self::ShuttingDown,
            8 => Self::Sleeping,
            _ => Self::Idle,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Draw => "Draw",
            Self::Acquire => "Acquire",
            Self::HandoffWait => "HandoffWait",
            Self::Loading => "Loading",
            Self::UserModal => "UserModal",
            Self::SimWait => "SimWait",
            Self::ShuttingDown => "ShuttingDown",
            Self::Sleeping => "Sleeping",
        }
    }
}

/// Progress of the latest frame on the `frame-handoff` thread.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffStage {
    Idle = 0,
    Queued = 1,
    Submit = 2,
    Present = 3,
    Done = 4,
}

impl HandoffStage {
    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Idle,
            1 => Self::Queued,
            2 => Self::Submit,
            3 => Self::Present,
            4 => Self::Done,
            _ => Self::Idle,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Queued => "Queued",
            Self::Submit => "Submit",
            Self::Present => "Present",
            Self::Done => "Done",
        }
    }
}

/// Audio output state at startup, included in snapshots for diagnosis only.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioState {
    Disabled = 0,
    Starting = 1,
    Active = 2,
    Failed = 3,
}

impl AudioState {
    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Disabled,
            1 => Self::Starting,
            2 => Self::Active,
            3 => Self::Failed,
            _ => Self::Starting,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::Starting => "Starting",
            Self::Active => "Active",
            Self::Failed => "Failed",
        }
    }
}

struct Heartbeats {
    main_turn: AtomicStamp,
    main_frame_at: AtomicStamp,
    main_frame_seq: AtomicCounter,
    main_phase: AtomicU8,
    handoff_active: AtomicBool,
    handoff_stage: AtomicU8,
    handoff_since: AtomicStamp,
    acquire_active: AtomicBool,
    acquire_since: AtomicStamp,
    sim_running: AtomicBool,
    sim_since: AtomicStamp,
    sim_progress: AtomicStamp,
    sim_expected_long: AtomicBool,
    sim_ticks: AtomicCounter,
    audio_state: AtomicU8,
    log_writer_seq: AtomicCounter,
    log_flush_active: AtomicBool,
    log_flush_since: AtomicStamp,
}

impl Heartbeats {
    const fn new() -> Self {
        Self {
            main_turn: AtomicStamp::new(0),
            main_frame_at: AtomicStamp::new(0),
            main_frame_seq: AtomicCounter::new(0),
            main_phase: AtomicU8::new(Phase::Loading as u8),
            handoff_active: AtomicBool::new(false),
            handoff_stage: AtomicU8::new(HandoffStage::Idle as u8),
            handoff_since: AtomicStamp::new(0),
            acquire_active: AtomicBool::new(false),
            acquire_since: AtomicStamp::new(0),
            sim_running: AtomicBool::new(false),
            sim_since: AtomicStamp::new(0),
            sim_progress: AtomicStamp::new(0),
            sim_expected_long: AtomicBool::new(false),
            sim_ticks: AtomicCounter::new(0),
            audio_state: AtomicU8::new(AudioState::Starting as u8),
            log_writer_seq: AtomicCounter::new(0),
            log_flush_active: AtomicBool::new(false),
            log_flush_since: AtomicStamp::new(0),
        }
    }

    fn snapshot(&self, now: Stamp) -> StallSnapshot {
        let load_stamp = |slot: &AtomicStamp| load_stamp(slot);
        let main_phase = Phase::from_u8(self.main_phase.load(Ordering::Acquire));
        let handoff_outstanding = self.handoff_active.load(Ordering::Acquire);
        let acquire_active = self.acquire_active.load(Ordering::Acquire);
        let sim_running = self.sim_running.load(Ordering::Acquire);
        let log_flush_active = self.log_flush_active.load(Ordering::Acquire);
        let log_writer_seq = read_counter(&self.log_writer_seq);
        StallSnapshot {
            main_phase,
            main_turn_age_ns: elapsed_ns(now, load_stamp(&self.main_turn)),
            main_frame_age_ns: elapsed_ns(now, load_stamp(&self.main_frame_at)),
            frame_seq: read_counter(&self.main_frame_seq),
            tick_seq: read_counter(&self.sim_ticks),
            handoff_outstanding,
            handoff_stage: HandoffStage::from_u8(self.handoff_stage.load(Ordering::Acquire)),
            handoff_age_ns: if handoff_outstanding {
                elapsed_ns(now, load_stamp(&self.handoff_since))
            } else {
                0
            },
            acquire_active,
            acquire_age_ns: if acquire_active {
                elapsed_ns(now, load_stamp(&self.acquire_since))
            } else {
                0
            },
            sim_running,
            sim_expected_long: self.sim_expected_long.load(Ordering::Acquire),
            sim_age_ns: if sim_running {
                elapsed_ns(now, load_stamp(&self.sim_since))
            } else {
                0
            },
            sim_progress_age_ns: if sim_running {
                elapsed_ns(now, load_stamp(&self.sim_progress))
            } else {
                0
            },
            audio_state: AudioState::from_u8(self.audio_state.load(Ordering::Relaxed)),
            log_writer_seq,
            log_flush_active,
            log_flush_age_ns: if log_flush_active {
                elapsed_ns(now, load_stamp(&self.log_flush_since))
            } else {
                0
            },
        }
    }
}

static HEARTBEATS: Heartbeats = Heartbeats::new();

fn origin() -> Instant {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    *ORIGIN.get_or_init(Instant::now)
}

#[cfg(target_has_atomic = "64")]
fn now_stamp() -> Stamp {
    origin().elapsed().as_nanos() as u64
}

#[cfg(not(target_has_atomic = "64"))]
fn now_stamp() -> Stamp {
    origin().elapsed().as_millis() as u32
}

#[cfg(target_has_atomic = "64")]
fn elapsed_ns(now: Stamp, then: Stamp) -> u64 {
    now.wrapping_sub(then)
}

#[cfg(not(target_has_atomic = "64"))]
fn elapsed_ns(now: Stamp, then: Stamp) -> u64 {
    u64::from(now.wrapping_sub(then)).saturating_mul(1_000_000)
}

fn store_stamp(slot: &AtomicStamp, value: Stamp) {
    slot.store(value, Ordering::Relaxed);
}

fn load_stamp(slot: &AtomicStamp) -> Stamp {
    slot.load(Ordering::Relaxed)
}

fn bump_counter(slot: &AtomicCounter) {
    slot.fetch_add(1, Ordering::Relaxed);
}

fn read_counter(slot: &AtomicCounter) -> u64 {
    slot.load(Ordering::Relaxed) as u64
}

fn store_phase(phase: Phase) -> Phase {
    let previous = Phase::from_u8(HEARTBEATS.main_phase.swap(phase as u8, Ordering::AcqRel));
    previous
}

fn store_phase_if_background(phase: Phase) {
    let _ = HEARTBEATS
        .main_phase
        .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
            (current != Phase::UserModal as u8).then_some(phase as u8)
        });
}

fn wake_phase(current: Phase) -> Option<Phase> {
    (current == Phase::Sleeping).then_some(Phase::Idle)
}

/// One event-loop turn reached `about_to_wait`, `new_events` or `window_event`.
pub fn main_turn() {
    store_stamp(&HEARTBEATS.main_turn, now_stamp());
    // Any wake ends an intentional wait; `about_to_wait` sets the next working
    // phase after this.
    let _ = HEARTBEATS
        .main_phase
        .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
            wake_phase(Phase::from_u8(current)).map(|phase| phase as u8)
        });
}

/// A frame was handed to the driver.
pub fn main_frame() {
    store_stamp(&HEARTBEATS.main_frame_at, now_stamp());
    bump_counter(&HEARTBEATS.main_frame_seq);
}

/// Set the background main-loop phase without clearing a user-modal marker
/// left by a nested event loop.
pub fn set_background_phase(phase: Phase) {
    store_phase_if_background(phase);
}

pub fn current_phase() -> Phase {
    Phase::from_u8(HEARTBEATS.main_phase.load(Ordering::Acquire))
}

/// A read-only snapshot used by crash reports and the diagnostics exporter.
pub fn snapshot() -> StallSnapshot {
    HEARTBEATS.snapshot(now_stamp())
}

/// Milliseconds since the process-wide monotonic origin used by heartbeats.
/// Log lines carry this beside the wall clock so stalls can be matched to
/// watchdog reports without depending on wall-clock adjustments.
pub fn monotonic_millis() -> u64 {
    origin().elapsed().as_millis() as u64
}

/// Frame and simulation-tick context for a log record, if either has advanced.
/// Startup records and background work before a frame or tick return `None`.
pub fn log_context() -> Option<(u64, u64)> {
    let frame = read_counter(&HEARTBEATS.main_frame_seq);
    let tick = read_counter(&HEARTBEATS.sim_ticks);
    (frame != 0 || tick != 0).then_some((frame, tick))
}

/// The current heartbeat snapshot as one compact JSON object for `report.txt`.
pub fn heartbeat_json() -> String {
    let snapshot = snapshot();
    format!(
        concat!(
            "{{",
            "\"main_phase\":\"{}\",",
            "\"main_turn_age_ns\":{},",
            "\"main_frame_age_ns\":{},",
            "\"frame_seq\":{},",
            "\"tick_seq\":{},",
            "\"handoff_outstanding\":{},",
            "\"handoff_stage\":\"{}\",",
            "\"handoff_age_ns\":{},",
            "\"acquire_active\":{},",
            "\"acquire_age_ns\":{},",
            "\"sim_running\":{},",
            "\"sim_expected_long\":{},",
            "\"sim_age_ns\":{},",
            "\"sim_progress_age_ns\":{},",
            "\"audio_state\":\"{}\",",
            "\"log_writer_seq\":{},",
            "\"log_flush_active\":{},",
            "\"log_flush_age_ns\":{}",
            "}}"
        ),
        snapshot.main_phase.label(),
        snapshot.main_turn_age_ns,
        snapshot.main_frame_age_ns,
        snapshot.frame_seq,
        snapshot.tick_seq,
        snapshot.handoff_outstanding,
        snapshot.handoff_stage.label(),
        snapshot.handoff_age_ns,
        snapshot.acquire_active,
        snapshot.acquire_age_ns,
        snapshot.sim_running,
        snapshot.sim_expected_long,
        snapshot.sim_age_ns,
        snapshot.sim_progress_age_ns,
        snapshot.audio_state.label(),
        snapshot.log_writer_seq,
        snapshot.log_flush_active,
        snapshot.log_flush_age_ns,
    )
}

/// Restores the previous main-loop phase on drop, including early returns and
/// unwinding.
pub struct PhaseGuard {
    previous: Phase,
}

impl PhaseGuard {
    pub fn enter(phase: Phase) -> Self {
        let previous = store_phase(phase);
        Self { previous }
    }
}

impl Drop for PhaseGuard {
    fn drop(&mut self) {
        store_phase(self.previous);
    }
}

/// Marks a blocking user-visible modal dialog (system alert, file or folder
/// chooser) so a player's wait is not reported as a game stall. Nested guards
/// restore the outer modal marker first.
pub struct ModalGuard {
    previous: Phase,
}

impl ModalGuard {
    pub fn enter() -> Self {
        let previous = store_phase(Phase::UserModal);
        Self { previous }
    }
}

impl Drop for ModalGuard {
    fn drop(&mut self) {
        store_phase(self.previous);
    }
}

/// Run `action` while main-loop stall reports are suppressed.
pub fn with_user_modal<T>(action: impl FnOnce() -> T) -> T {
    let _guard = ModalGuard::enter();
    action()
}

/// Marks the beginning of `GpuContext::acquire_frame`.
pub struct AcquireGuard {
    previous: Phase,
}

impl AcquireGuard {
    fn enter() -> Self {
        store_stamp(&HEARTBEATS.acquire_since, now_stamp());
        HEARTBEATS.acquire_active.store(true, Ordering::Release);
        let previous = store_phase(Phase::Acquire);
        Self { previous }
    }
}

impl Drop for AcquireGuard {
    fn drop(&mut self) {
        HEARTBEATS.acquire_active.store(false, Ordering::Release);
        store_phase(self.previous);
    }
}

/// Record the surface-acquire wait; held until the guard drops.
pub fn enter_acquire() -> AcquireGuard {
    AcquireGuard::enter()
}

/// The hand-off thread accepted a frame.
pub fn handoff_queued() {
    store_stamp(&HEARTBEATS.handoff_since, now_stamp());
    HEARTBEATS
        .handoff_stage
        .store(HandoffStage::Queued as u8, Ordering::Release);
    HEARTBEATS.handoff_active.store(true, Ordering::Release);
}

/// Update the hand-off thread's current stage: queue submit or present.
pub fn handoff_stage(stage: HandoffStage) {
    HEARTBEATS
        .handoff_stage
        .store(stage as u8, Ordering::Release);
}

/// The hand-off thread finished the job (or failed it, leaving the panic for
/// the next wait).
pub fn handoff_finished() {
    HEARTBEATS
        .handoff_stage
        .store(HandoffStage::Done as u8, Ordering::Release);
    HEARTBEATS.handoff_active.store(false, Ordering::Release);
}

/// The simulation thread began a lent job.
pub fn sim_job_started() {
    let now = now_stamp();
    store_stamp(&HEARTBEATS.sim_since, now);
    store_stamp(&HEARTBEATS.sim_progress, now);
    HEARTBEATS.sim_running.store(true, Ordering::Release);
}

/// A batch or frame step inside the current simulation job completed.
pub fn sim_progress() {
    if HEARTBEATS.sim_running.load(Ordering::Relaxed) {
        store_stamp(&HEARTBEATS.sim_progress, now_stamp());
    }
}

/// The simulation thread finished (or caught a panic from) a lent job.
pub fn sim_job_finished() {
    HEARTBEATS.sim_running.store(false, Ordering::Release);
    bump_counter(&HEARTBEATS.sim_ticks);
}

/// Declare the current simulation work as an expected long operation, using
/// the longer simulation threshold until cleared.
pub fn set_sim_expected_long(expected: bool) {
    HEARTBEATS
        .sim_expected_long
        .store(expected, Ordering::Release);
}

/// Keeps `sim_expected_long` set for one synchronous long operation (for
/// example a fresh map load), restoring the previous value on return or panic.
pub struct SimExpectedLongGuard {
    previous: bool,
}

impl SimExpectedLongGuard {
    pub fn enter() -> Self {
        let previous = HEARTBEATS.sim_expected_long.swap(true, Ordering::AcqRel);
        Self { previous }
    }
}

impl Drop for SimExpectedLongGuard {
    fn drop(&mut self) {
        HEARTBEATS
            .sim_expected_long
            .store(self.previous, Ordering::Release);
    }
}

/// Audio state at startup; diagnostic context only.
pub fn set_audio_state(state: AudioState) {
    HEARTBEATS.audio_state.store(state as u8, Ordering::Relaxed);
}

/// Called by the log writer after each batch.
pub fn bump_log_writer() {
    bump_counter(&HEARTBEATS.log_writer_seq);
}

/// Marks the log writer as blocked in a flush until this guard drops, so the
/// watchdog can report a stuck flush even when the queue itself is empty.
pub struct LogFlushGuard {
    previous: bool,
}

impl LogFlushGuard {
    pub fn enter() -> Self {
        let previous = HEARTBEATS.log_flush_active.load(Ordering::Acquire);
        if !previous {
            // Stamp before publishing `active` so a snapshot can never see an
            // active flush with the previous flush's stale start time.
            store_stamp(&HEARTBEATS.log_flush_since, now_stamp());
            HEARTBEATS.log_flush_active.store(true, Ordering::Release);
        }
        Self { previous }
    }
}

impl Drop for LogFlushGuard {
    fn drop(&mut self) {
        if !self.previous {
            HEARTBEATS.log_flush_active.store(false, Ordering::Release);
        }
    }
}

/// Thresholds for classifying a stalled main loop.
#[derive(Clone, Copy, Debug)]
pub struct Thresholds {
    /// Normal interactive/match threshold.
    pub normal: Duration,
    /// Loading, first shader compilation and startup scans.
    pub loading: Duration,
    /// Simulation work declared expected-long.
    pub long_sim: Duration,
    /// How often a continuing stall is repeated in the log.
    pub repeat: Duration,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            normal: Duration::from_secs(3),
            loading: Duration::from_secs(15),
            long_sim: Duration::from_secs(15),
            repeat: Duration::from_secs(30),
        }
    }
}

/// A point-in-time snapshot of every heartbeat, with ages measured from one
/// monotonic read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StallSnapshot {
    pub main_phase: Phase,
    pub main_turn_age_ns: u64,
    pub main_frame_age_ns: u64,
    pub frame_seq: u64,
    pub tick_seq: u64,
    pub handoff_outstanding: bool,
    pub handoff_stage: HandoffStage,
    pub handoff_age_ns: u64,
    pub acquire_active: bool,
    pub acquire_age_ns: u64,
    pub sim_running: bool,
    pub sim_expected_long: bool,
    pub sim_age_ns: u64,
    pub sim_progress_age_ns: u64,
    pub audio_state: AudioState,
    pub log_writer_seq: u64,
    pub log_flush_active: bool,
    pub log_flush_age_ns: u64,
}

impl StallSnapshot {
    /// A snapshot with fresh main-loop heartbeats and no background work.
    pub fn fresh(now: Duration) -> Self {
        Self {
            main_phase: Phase::Idle,
            main_turn_age_ns: 0,
            main_frame_age_ns: 0,
            frame_seq: 0,
            tick_seq: 0,
            handoff_outstanding: false,
            handoff_stage: HandoffStage::Idle,
            handoff_age_ns: 0,
            acquire_active: false,
            acquire_age_ns: 0,
            sim_running: false,
            sim_expected_long: false,
            sim_age_ns: 0,
            sim_progress_age_ns: 0,
            audio_state: AudioState::Active,
            log_writer_seq: 0,
            log_flush_active: false,
            log_flush_age_ns: 0,
        }
        .with_age(now)
    }

    fn with_age(mut self, age: Duration) -> Self {
        let ns = age.as_nanos().min(u128::from(u64::MAX)) as u64;
        self.main_turn_age_ns = ns;
        self.main_frame_age_ns = ns;
        self
    }
}

/// What the watchdog believes stalled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StallKind {
    GpuHandoff(HandoffStage),
    GpuAcquire,
    SimTick,
    MainLoop,
}

impl StallKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::GpuHandoff(_) => "gpu-handoff",
            Self::GpuAcquire => "gpu-acquire",
            Self::SimTick => "sim-tick",
            Self::MainLoop => "main-loop/other",
        }
    }
}

/// A classified stall and how long its reported stage has been stuck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StallObservation {
    pub kind: StallKind,
    pub age_ns: u64,
}

/// Pure stall classifier shared by the watchdog thread and its unit tests.
pub fn classify(snapshot: &StallSnapshot, thresholds: &Thresholds) -> Option<StallObservation> {
    if matches!(
        snapshot.main_phase,
        Phase::UserModal | Phase::ShuttingDown | Phase::Sleeping
    ) {
        return None;
    }
    let loading = snapshot.main_phase == Phase::Loading;
    let threshold = if loading {
        thresholds.loading
    } else {
        thresholds.normal
    };
    // Independent workers are checked on their own age rather than only after
    // the main loop stalls: the event loop can keep servicing window messages
    // while the hand-off or simulation thread is already stuck.
    if snapshot.handoff_outstanding && snapshot.handoff_age_ns > duration_ns(threshold) {
        return Some(StallObservation {
            kind: StallKind::GpuHandoff(snapshot.handoff_stage),
            age_ns: snapshot.handoff_age_ns,
        });
    }
    if snapshot.acquire_active && snapshot.acquire_age_ns > duration_ns(threshold) {
        return Some(StallObservation {
            kind: StallKind::GpuAcquire,
            age_ns: snapshot.acquire_age_ns,
        });
    }
    if snapshot.sim_running {
        let sim_age_ns = snapshot.sim_age_ns.min(snapshot.sim_progress_age_ns);
        let sim_threshold = if snapshot.sim_expected_long {
            thresholds.long_sim
        } else {
            threshold
        };
        if sim_age_ns > duration_ns(sim_threshold) {
            return Some(StallObservation {
                kind: StallKind::SimTick,
                age_ns: sim_age_ns,
            });
        }
        // The main thread waits for a simulation that is still advancing or
        // has declared itself expected-long: not a stall.
        return None;
    }
    let main_age_ns = snapshot.main_turn_age_ns.min(snapshot.main_frame_age_ns);
    if main_age_ns <= duration_ns(threshold) {
        return None;
    }
    Some(StallObservation {
        kind: StallKind::MainLoop,
        age_ns: main_age_ns,
    })
}

fn duration_ns(duration: Duration) -> u64 {
    duration.as_nanos().min(u128::from(u64::MAX)) as u64
}

/// Human-readable WARN line for a detected stall.
pub fn format_stall(snapshot: &StallSnapshot, kind: StallKind, age: Duration) -> String {
    let handoff = if snapshot.handoff_outstanding {
        format!(
            "outstanding {:.1}s stage={}",
            snapshot.handoff_age_ns as f64 / 1e9,
            snapshot.handoff_stage.label()
        )
    } else {
        "idle".to_owned()
    };
    let acquire = if snapshot.acquire_active {
        format!("{:.1}s", snapshot.acquire_age_ns as f64 / 1e9)
    } else {
        "idle".to_owned()
    };
    let sim = if snapshot.sim_running {
        format!(
            "running {:.1}s progress={:.1}s ago{}",
            snapshot.sim_age_ns as f64 / 1e9,
            snapshot.sim_progress_age_ns as f64 / 1e9,
            if snapshot.sim_expected_long {
                " expected_long=true"
            } else {
                ""
            }
        )
    } else {
        "idle".to_owned()
    };
    let subject = match kind {
        StallKind::MainLoop | StallKind::GpuAcquire => "main loop stalled",
        StallKind::GpuHandoff(_) | StallKind::SimTick => "worker stalled",
    };
    format!(
        "{subject} {:.1}s ({}): frame={} tick={} phase={} handoff={} acquire={} sim={} audio={} log_seq={}",
        age.as_secs_f64(),
        kind.label(),
        snapshot.frame_seq,
        snapshot.tick_seq,
        snapshot.main_phase.label(),
        handoff,
        acquire,
        sim,
        snapshot.audio_state.label(),
        snapshot.log_writer_seq,
    )
}

/// What the watchdog thread writes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchdogEvent {
    Warn { kind: StallKind, age: Duration },
    Recovered { kind: StallKind, age: Duration },
}

/// Edge detector: warn once when a stall begins, repeat every `repeat_every`
/// while it lasts, and report its end once. Times are passed in so tests do
/// not sleep.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub struct WatchdogTracker {
    repeat_every: Duration,
    stalled: Option<(StallKind, Instant)>,
    last_warned: Instant,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
impl WatchdogTracker {
    pub fn new(thresholds: &Thresholds) -> Self {
        Self {
            repeat_every: thresholds.repeat,
            stalled: None,
            last_warned: Instant::now(),
        }
    }

    pub fn observe(
        &mut self,
        observation: Option<StallObservation>,
        now: Instant,
    ) -> Option<WatchdogEvent> {
        match observation {
            Some(observation) => {
                let observed_age = Duration::from_nanos(observation.age_ns);
                match self.stalled {
                    Some((kind, started)) if kind == observation.kind => {
                        if now.saturating_duration_since(self.last_warned) >= self.repeat_every {
                            self.last_warned = now;
                            Some(WatchdogEvent::Warn {
                                kind,
                                age: now.saturating_duration_since(started),
                            })
                        } else {
                            None
                        }
                    }
                    _ => {
                        let started = now.checked_sub(observed_age).unwrap_or(now);
                        self.stalled = Some((observation.kind, started));
                        self.last_warned = now;
                        Some(WatchdogEvent::Warn {
                            kind: observation.kind,
                            age: observed_age,
                        })
                    }
                }
            }
            None => self
                .stalled
                .take()
                .map(|(kind, started)| WatchdogEvent::Recovered {
                    kind,
                    age: now.saturating_duration_since(started),
                }),
        }
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
const HANG_DUMP_AFTER: Duration = Duration::from_secs(10);
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
const HANG_DUMP_AFTER_LONG: Duration = Duration::from_secs(30);
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
const HANG_DUMP_AFTER_LOADING: Duration = Duration::from_secs(60);

/// Requests one hang diagnostics capture per continuous stall. The latch
/// resets after recovery, so a later stall in the same run gets its own dump.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
#[derive(Default)]
pub struct HangCaptureLatch {
    requested: bool,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
impl HangCaptureLatch {
    pub fn observe(
        &mut self,
        observation: Option<StallObservation>,
        snapshot: &StallSnapshot,
    ) -> Option<(StallKind, Duration)> {
        match observation {
            Some(observation) => {
                let threshold = if matches!(snapshot.main_phase, Phase::Loading) {
                    HANG_DUMP_AFTER_LOADING
                } else if snapshot.sim_expected_long {
                    HANG_DUMP_AFTER_LONG
                } else {
                    HANG_DUMP_AFTER
                };
                let age = Duration::from_nanos(observation.age_ns);
                if !self.requested && age >= threshold {
                    self.requested = true;
                    Some((observation.kind, age))
                } else {
                    None
                }
            }
            None => {
                self.requested = false;
                None
            }
        }
    }

    /// Let a later watchdog tick retry when the capture thread could not be
    /// spawned.
    pub fn cancel(&mut self) {
        self.requested = false;
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn start_hang_capture(kind: StallKind, age: Duration, stall_line: String) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("hang-capture".to_owned())
        .spawn(
            move || match crate::util::crash::capture_hang(kind.label(), age, &stall_line) {
                Ok(summary) => log::warn!(target: "watchdog", "{summary}"),
                Err(error) => log::warn!(
                    target: "watchdog",
                    "could not capture hang diagnostics: {error}"
                ),
            },
        )
        .map(|_| ())
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
const LOG_WRITER_STALL_WATCH: Duration = Duration::from_secs(2);

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
struct WatchdogHandle {
    stop: Arc<(Mutex<bool>, Condvar)>,
    finished: Arc<(Mutex<bool>, Condvar)>,
    thread: std::thread::JoinHandle<()>,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn watchdog_slot() -> &'static Mutex<Option<WatchdogHandle>> {
    static SLOT: OnceLock<Mutex<Option<WatchdogHandle>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Start the `watchdog` thread once. The browser build has no thread.
pub fn start_watchdog() {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    start_native_watchdog();
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn start_native_watchdog() {
    let mut slot = watchdog_slot()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if slot.is_some() {
        return;
    }
    store_stamp(&HEARTBEATS.main_turn, now_stamp());
    crate::util::observability::store_phase_if_background(Phase::Loading);
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let finished = Arc::new((Mutex::new(false), Condvar::new()));
    let thread_stop = Arc::clone(&stop);
    let thread_finished = Arc::clone(&finished);
    let thread = std::thread::Builder::new()
        .name("watchdog".to_owned())
        .spawn(move || {
            let thresholds = Thresholds::default();
            let mut tracker = WatchdogTracker::new(&thresholds);
            let mut hang_latch = HangCaptureLatch::default();
            let mut log_backlog_since: Option<Instant> = None;
            let mut last_log_alert: Option<Instant> = None;
            let (lock, wake) = &*thread_stop;
            loop {
                let guard = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let (guard, _) = wake
                    .wait_timeout_while(guard, Duration::from_secs(1), |stop| !*stop)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if *guard {
                    break;
                }
                drop(guard);
                let snapshot = HEARTBEATS.snapshot(now_stamp());
                let observation = classify(&snapshot, &thresholds);
                let now = Instant::now();
                match tracker.observe(observation, now) {
                    Some(WatchdogEvent::Warn { kind, age }) => {
                        log::warn!(
                            target: "watchdog",
                            "{}",
                            format_stall(&snapshot, kind, age)
                        );
                    }
                    Some(WatchdogEvent::Recovered { kind, age }) => {
                        log::info!(
                            target: "watchdog",
                            "stall cleared after {:.1}s ({}): frame={} tick={} phase={}",
                            age.as_secs_f64(),
                            kind.label(),
                            snapshot.frame_seq,
                            snapshot.tick_seq,
                            snapshot.main_phase.label(),
                        );
                    }
                    None => {}
                }
                if let Some((kind, age)) = hang_latch.observe(observation, &snapshot) {
                    let stall_line = format_stall(&snapshot, kind, age);
                    if let Err(error) = start_hang_capture(kind, age, stall_line) {
                        hang_latch.cancel();
                        log::warn!(
                            target: "watchdog",
                            "could not start hang capture: {error}"
                        );
                    }
                }
                let backlog = crate::util::logging::log_queue_backlog();
                crate::util::diagnostics::tick_watchdog(monotonic_millis());
                let stalled_flush = snapshot
                    .log_flush_active
                    .then_some(Duration::from_nanos(snapshot.log_flush_age_ns))
                    .filter(|age| *age >= LOG_WRITER_STALL_WATCH);
                if backlog > 0 || stalled_flush.is_some() {
                    let since = *log_backlog_since.get_or_insert(now);
                    let stalled_for = stalled_flush
                        .unwrap_or_else(|| now.saturating_duration_since(since));
                    let due = last_log_alert.is_none_or(|last| {
                        now.saturating_duration_since(last) >= thresholds.repeat
                    });
                    if stalled_for >= LOG_WRITER_STALL_WATCH && due {
                        let message = match stalled_flush {
                            Some(flush_age) => format!(
                                "log writer stalled: flush in progress for {:.1}s ({backlog} queued records pending, writer seq {})",
                                flush_age.as_secs_f64(),
                                snapshot.log_writer_seq
                            ),
                            None => format!(
                                "log writer stalled: {backlog} queued records pending for {:.1}s",
                                stalled_for.as_secs_f64()
                            ),
                        };
                        // The writer thread itself may be the stalled component;
                        // bypass it so the report reaches disk.
                        crate::util::logging::write_watchdog_emergency(&message);
                        last_log_alert = Some(now);
                        log::error!(target: "watchdog", "{message}");
                    }
                } else {
                    log_backlog_since = None;
                    last_log_alert = None;
                }
            }
            let (done, wake_done) = &*thread_finished;
            *done
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            wake_done.notify_all();
        });
    match thread {
        Ok(thread) => {
            *slot = Some(WatchdogHandle {
                stop,
                finished,
                thread,
            });
        }
        Err(error) => log::warn!("Could not start the watchdog thread: {error}"),
    }
}

/// Stop and join the watchdog thread before the logger shuts down. Safe to
/// call more than once or when the thread never started.
pub fn stop_watchdog() {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    stop_native_watchdog();
}

const WATCHDOG_STOP_WAIT: Duration = Duration::from_millis(500);

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn stop_native_watchdog() {
    let handle = watchdog_slot()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(handle) = handle {
        stop_watchdog_handle(handle, WATCHDOG_STOP_WAIT);
    }
}

/// Ask the watchdog to stop and wait for it with a bound. A thread blocked in
/// emergency disk I/O or another stuck call is detached instead of blocking
/// the game's shutdown; a normal shutdown wakes and joins almost immediately.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn stop_watchdog_handle(handle: WatchdogHandle, wait: Duration) {
    let (lock, wake) = &*handle.stop;
    *lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    wake.notify_all();
    let (finished_lock, finished_wake) = &*handle.finished;
    let finished = finished_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (finished, _) = finished_wake
        .wait_timeout_while(finished, wait, |finished| !*finished)
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let completed = *finished;
    drop(finished);
    if completed {
        let _ = handle.thread.join();
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    fn minutes(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn snapshot_stalled(age: Duration) -> StallSnapshot {
        StallSnapshot::fresh(age)
    }

    #[test]
    fn stalled_handoff_reports_its_stage() {
        let thresholds = Thresholds::default();
        let mut snapshot = snapshot_stalled(minutes(4));
        snapshot.handoff_outstanding = true;
        snapshot.handoff_stage = HandoffStage::Present;
        snapshot.handoff_age_ns = duration_ns(minutes(4));
        let observation = classify(&snapshot, &thresholds).expect("handoff stall");
        assert_eq!(
            observation.kind,
            StallKind::GpuHandoff(HandoffStage::Present)
        );
        assert_eq!(observation.age_ns, duration_ns(minutes(4)));
        let line = format_stall(&snapshot, observation.kind, minutes(4));
        assert!(line.contains("gpu-handoff"));
        assert!(line.contains("stage=Present"));
    }

    #[test]
    fn independent_thread_stalls_are_reported_while_the_main_loop_stays_fresh() {
        let thresholds = Thresholds::default();
        let fresh = Duration::from_millis(100);
        let mut handoff = snapshot_stalled(fresh);
        handoff.handoff_outstanding = true;
        handoff.handoff_stage = HandoffStage::Submit;
        handoff.handoff_age_ns = duration_ns(minutes(4));
        assert_eq!(
            classify(&handoff, &thresholds).map(|observation| observation.kind),
            Some(StallKind::GpuHandoff(HandoffStage::Submit))
        );

        let mut sim = snapshot_stalled(fresh);
        sim.sim_running = true;
        sim.sim_age_ns = duration_ns(minutes(4));
        sim.sim_progress_age_ns = duration_ns(minutes(4));
        assert_eq!(
            classify(&sim, &thresholds).map(|observation| observation.kind),
            Some(StallKind::SimTick)
        );

        // Progress on the worker still clears the report even when the main
        // loop keeps running.
        sim.sim_progress_age_ns = duration_ns(fresh);
        assert_eq!(classify(&sim, &thresholds), None);

        // A suppressed main phase suppresses background reports too.
        sim.main_phase = Phase::UserModal;
        sim.sim_progress_age_ns = duration_ns(minutes(4));
        assert_eq!(classify(&sim, &thresholds), None);
    }

    #[test]
    fn stalled_surface_acquire_reports_gpu_acquire() {
        let thresholds = Thresholds::default();
        let mut snapshot = snapshot_stalled(minutes(4));
        snapshot.acquire_active = true;
        snapshot.acquire_age_ns = duration_ns(minutes(4));
        assert_eq!(
            classify(&snapshot, &thresholds).map(|observation| observation.kind),
            Some(StallKind::GpuAcquire)
        );
    }

    #[test]
    fn simulation_without_progress_reports_sim_tick_but_progressing_long_ticks_do_not() {
        let thresholds = Thresholds::default();
        let mut snapshot = snapshot_stalled(minutes(5));
        snapshot.sim_running = true;
        snapshot.sim_age_ns = duration_ns(minutes(5));
        snapshot.sim_progress_age_ns = duration_ns(minutes(5));
        assert_eq!(
            classify(&snapshot, &thresholds).map(|observation| observation.kind),
            Some(StallKind::SimTick)
        );

        // A batch reported progress just now: the main thread is waiting for
        // a live simulation, not a dead one.
        snapshot.sim_progress_age_ns = duration_ns(Duration::from_millis(100));
        assert_eq!(classify(&snapshot, &thresholds), None);

        // An expected-long job gets the longer threshold until cleared.
        snapshot.sim_age_ns = duration_ns(minutes(8));
        snapshot.sim_progress_age_ns = duration_ns(minutes(8));
        snapshot.sim_expected_long = true;
        assert_eq!(classify(&snapshot, &thresholds), None);
        snapshot.sim_age_ns = duration_ns(minutes(16));
        snapshot.sim_progress_age_ns = duration_ns(minutes(16));
        assert_eq!(
            classify(&snapshot, &thresholds).map(|observation| observation.kind),
            Some(StallKind::SimTick)
        );
    }

    #[test]
    fn loading_uses_its_longer_threshold_and_user_modal_suppresses_reports() {
        let thresholds = Thresholds::default();
        let mut loading = snapshot_stalled(minutes(4));
        loading.main_phase = Phase::Loading;
        assert_eq!(classify(&loading, &thresholds), None);

        loading.main_turn_age_ns = duration_ns(minutes(16));
        loading.main_frame_age_ns = duration_ns(minutes(16));
        assert_eq!(
            classify(&loading, &thresholds).map(|observation| observation.kind),
            Some(StallKind::MainLoop)
        );

        let mut modal = snapshot_stalled(minutes(300));
        modal.main_phase = Phase::UserModal;
        assert_eq!(classify(&modal, &thresholds), None);
    }

    #[test]
    fn sleeping_event_loop_suppresses_stall_reports() {
        let mut sleeping = snapshot_stalled(minutes(300));
        sleeping.main_phase = Phase::Sleeping;
        assert_eq!(classify(&sleeping, &Thresholds::default()), None);
        assert_eq!(Phase::from_u8(Phase::Sleeping as u8), Phase::Sleeping);
        assert_eq!(Phase::Sleeping.label(), "Sleeping");
    }

    #[test]
    fn waking_the_event_loop_clears_sleeping_but_keeps_other_phases() {
        assert_eq!(wake_phase(Phase::Sleeping), Some(Phase::Idle));
        for phase in [
            Phase::Idle,
            Phase::Draw,
            Phase::Acquire,
            Phase::HandoffWait,
            Phase::Loading,
            Phase::UserModal,
            Phase::SimWait,
            Phase::ShuttingDown,
        ] {
            assert_eq!(wake_phase(phase), None, "{phase:?} must be preserved");
        }
    }

    #[test]
    fn watchdog_tracker_warns_once_repeats_and_reports_recovery() {
        let thresholds = Thresholds::default();
        let mut tracker = WatchdogTracker::new(&thresholds);
        let base = Instant::now();
        let observation = StallObservation {
            kind: StallKind::GpuAcquire,
            age_ns: duration_ns(minutes(4)),
        };
        let first = tracker.observe(Some(observation), base);
        assert!(matches!(
            first,
            Some(WatchdogEvent::Warn {
                kind: StallKind::GpuAcquire,
                ..
            })
        ));
        assert_eq!(
            tracker.observe(Some(observation), base + Duration::from_secs(1)),
            None
        );
        let repeated = tracker.observe(Some(observation), base + Duration::from_secs(30));
        assert!(matches!(repeated, Some(WatchdogEvent::Warn { .. })));
        let recovered = tracker.observe(None, base + Duration::from_secs(32));
        assert!(matches!(recovered, Some(WatchdogEvent::Recovered { .. })));
        assert_eq!(tracker.observe(None, base + Duration::from_secs(33)), None);
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn hang_capture_latch_triggers_once_and_resets_after_recovery() {
        let thresholds = Thresholds::default();
        let mut latch = HangCaptureLatch::default();
        let at_9s = snapshot_stalled(Duration::from_secs(9));
        let observation = classify(&at_9s, &thresholds).expect("main loop stall");
        assert_eq!(latch.observe(Some(observation), &at_9s), None);

        let at_10s = snapshot_stalled(Duration::from_secs(10));
        let observation = classify(&at_10s, &thresholds).expect("main loop stall");
        assert_eq!(
            latch.observe(Some(observation), &at_10s),
            Some((StallKind::MainLoop, Duration::from_secs(10)))
        );
        assert_eq!(latch.observe(Some(observation), &at_10s), None);
        assert_eq!(latch.observe(None, &at_10s), None);
        assert!(latch.observe(Some(observation), &at_10s).is_some());
        latch.cancel();
        assert!(
            latch.observe(Some(observation), &at_10s).is_some(),
            "a failed capture start must be retryable during the same stall"
        );
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn hang_capture_latch_waits_for_loading_and_expected_long_stalls() {
        let thresholds = Thresholds::default();
        let mut latch = HangCaptureLatch::default();

        let mut loading = snapshot_stalled(Duration::from_secs(20));
        loading.main_phase = Phase::Loading;
        let observation = classify(&loading, &thresholds).expect("loading stall");
        assert_eq!(latch.observe(Some(observation), &loading), None);
        loading.main_turn_age_ns = duration_ns(Duration::from_secs(59));
        loading.main_frame_age_ns = duration_ns(Duration::from_secs(59));
        let observation = classify(&loading, &thresholds).expect("loading stall");
        assert_eq!(
            latch.observe(Some(observation), &loading),
            None,
            "loading keeps the longer 60 s threshold"
        );
        loading.main_turn_age_ns = duration_ns(Duration::from_secs(60));
        loading.main_frame_age_ns = duration_ns(Duration::from_secs(60));
        let observation = classify(&loading, &thresholds).expect("loading stall");
        assert!(latch.observe(Some(observation), &loading).is_some());
        assert_eq!(latch.observe(None, &loading), None);

        let mut sim = snapshot_stalled(Duration::from_secs(20));
        sim.sim_running = true;
        sim.sim_expected_long = true;
        sim.sim_age_ns = duration_ns(Duration::from_secs(20));
        sim.sim_progress_age_ns = duration_ns(Duration::from_secs(20));
        let observation = classify(&sim, &thresholds).expect("expected-long sim stall");
        assert_eq!(latch.observe(Some(observation), &sim), None);
        sim.sim_age_ns = duration_ns(Duration::from_secs(30));
        sim.sim_progress_age_ns = duration_ns(Duration::from_secs(30));
        let observation = classify(&sim, &thresholds).expect("expected-long sim stall");
        assert!(latch.observe(Some(observation), &sim).is_some());
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn stopping_a_stuck_watchdog_handle_is_bounded() {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let finished = Arc::new((Mutex::new(false), Condvar::new()));
        let thread = std::thread::spawn(|| std::thread::sleep(Duration::from_secs(2)));
        let handle = WatchdogHandle {
            stop: Arc::clone(&stop),
            finished,
            thread,
        };
        let started = Instant::now();
        stop_watchdog_handle(handle, Duration::from_millis(30));
        let elapsed = started.elapsed();
        assert!(
            *stop
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        );
        assert!(elapsed >= Duration::from_millis(30));
        assert!(elapsed < Duration::from_secs(1));
    }

    #[test]
    fn expected_long_guard_restores_the_flag_after_drop() {
        set_sim_expected_long(false);
        {
            let _guard = SimExpectedLongGuard::enter();
            assert!(super::snapshot().sim_expected_long);
        }
        assert!(!super::snapshot().sim_expected_long);

        // A guard nested inside an already expected-long operation keeps the
        // outer declaration alive.
        set_sim_expected_long(true);
        {
            let _guard = SimExpectedLongGuard::enter();
            assert!(super::snapshot().sim_expected_long);
        }
        assert!(super::snapshot().sim_expected_long);
        set_sim_expected_long(false);
    }

    #[test]
    fn log_flush_guard_marks_a_flush_in_progress_until_dropped() {
        assert!(!super::snapshot().log_flush_active);
        {
            let _guard = LogFlushGuard::enter();
            assert!(super::snapshot().log_flush_active);
        }
        let snapshot = super::snapshot();
        assert!(!snapshot.log_flush_active);
        assert_eq!(snapshot.log_flush_age_ns, 0);
    }

    #[test]
    fn modal_guard_restores_phase_after_return_and_panic() {
        set_background_phase(Phase::Draw);
        assert_eq!(with_user_modal(|| current_phase()), Phase::UserModal);
        assert_eq!(current_phase(), Phase::Draw);

        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_user_modal(|| panic!("modal body panicked"));
        }));
        assert!(caught.is_err());
        assert_eq!(current_phase(), Phase::Draw);
        set_background_phase(Phase::Idle);
    }
}
