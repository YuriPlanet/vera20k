//! App-local wall-clock services for a running scenario.
//!
//! The deterministic simulation never reads wall time. The frame pacer decides
//! whether one outer event-loop iteration may admit a gameplay frame, while the
//! scenario elapsed clock supplies the score screen's match duration.

use crate::net::live_commands::{NetworkRecoveryStatus, SUSTAIN_PERCENT, SequencedTiming};
use crate::util::time::{Duration, Instant};

const FRAME_BUCKET_SHIFT: u32 = 4;
const FRAME_BUCKET_MS: u64 = 1 << FRAME_BUCKET_SHIFT;
/// One pacer bucket as a span of time.
pub const FRAME_BUCKET: std::time::Duration =
    std::time::Duration::from_millis(FRAME_BUCKET_MS);
/// Wake interval of a match service pass that draws nothing (a hidden
/// window, or a visible one whose picture still stands or whose next draw
/// waits for its limit): half a pacer bucket, so an admitted frame is never
/// late by more than half a bucket. A visible window's loop wakes sooner for
/// a frame the local timer has due ([`LocalFramePacer::until_next_frame`]):
/// on this interval alone a one-bucket frame came out every 11, 11 and
/// 22 ms, the interval plus a pass, instead of every 16.
pub const SERVICE_WAKE: std::time::Duration =
    std::time::Duration::from_millis(FRAME_BUCKET_MS / 2);
/// A refresh gap the pacer forgives, so a pass at 60 Hz still finds a
/// one-bucket (GameSpeed 1, 60 FPS) frame on time.
const CADENCE_SLACK_BUCKETS: u32 = 2;
/// Simulation slice a catching-up watcher spends per presented picture:
/// long enough to spend most CPU time simulating instead of rendering, short
/// enough that Escape, Tab, and window events respond promptly. On browser
/// WebAssembly, keep the slice well below the 100 ms watch pull retry window so
/// WebSocket replies reach Rust before retries fire.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const WATCHER_CATCH_UP_SLICE: Duration = Duration::from_millis(40);
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
const WATCHER_CATCH_UP_SLICE: Duration = Duration::from_millis(120);
/// The shortest time an online continuation may leave the picture standing
/// (`defer_online_render`).
const MIN_RENDER_STANDING: Duration = Duration::from_millis(50);
/// Half the native 256-frame checksum history (`CHECKSUM_HISTORY_LEN`): the
/// LAN live capture reads that history once per presented frame.
const MAX_TICKS_BETWEEN_PRESENTS: u32 = 128;
const MIN_TIMED_GAME_SPEED: u8 = 1;
const MAX_TIMED_GAME_SPEED: u8 = 6;
const ELAPSED_CLOCK_STOPPED: u32 = u32::MAX;
const SCORE_BUCKETS_PER_SECOND: i32 = 60;

#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    fn timeGetTime() -> u32;
    fn timeBeginPeriod(period_ms: u32) -> u32;
    fn timeEndPeriod(period_ms: u32) -> u32;
}

/// The timer period gamemd asks Windows for, in milliseconds.
#[cfg(windows)]
const WALL_CLOCK_PERIOD_MS: u32 = 1;

/// Windows' 1 ms timer period, held for as long as this value lives.
///
/// gamemd holds it for its whole run: the static initializer `0x0040EB90`
/// builds the global system timer through `0x005D5870`, which calls
/// `timeBeginPeriod(1)`, and registers `0x0040EBC0` with `atexit`, which ends
/// it through `0x005D5880` (`timeEndPeriod(1)`). [`wall_clock_ms`] reads
/// `timeGetTime`, whose default precision "can be five milliseconds or more"
/// until a period is requested, and since Windows 10 version 2004 a request
/// by another program no longer covers this one:
/// learn.microsoft.com/en-us/windows/win32/api/timeapi/nf-timeapi-timegettime
/// learn.microsoft.com/en-us/windows/win32/api/timeapi/nf-timeapi-timebeginperiod
/// Other platforms' clocks need no request, so there this holds nothing.
pub struct WallClockPeriod {
    #[cfg(windows)]
    held: bool,
}

impl WallClockPeriod {
    pub fn hold() -> Self {
        Self {
            #[cfg(windows)]
            held: {
                // SAFETY: timeBeginPeriod takes a millisecond count by value
                // and returns TIMERR_NOERROR (0) or TIMERR_NOCANDO.
                let held = unsafe { timeBeginPeriod(WALL_CLOCK_PERIOD_MS) } == 0;
                if !held {
                    log::warn!("Windows refused the {WALL_CLOCK_PERIOD_MS} ms timer period");
                }
                held
            },
        }
    }
}

impl Drop for WallClockPeriod {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.held {
            // SAFETY: ends the one successful request above, with its period.
            unsafe { timeEndPeriod(WALL_CLOCK_PERIOD_MS) };
        }
    }
}

/// Return system uptime for the app's wall-clock consumers.
///
/// Original6C8C40/50 reads timeGetTime, then selects the low32 millisecond
/// word before shifting. Keep a continuing system clock across process
/// restarts: Mouse5BE092 retains raw Power Flash timestamps. Consumers select
/// their own units/word; the deterministic simulation never reads this clock.
/// Windows: learn.microsoft.com/en-us/windows/win32/api/timeapi/nf-timeapi-timegettime
/// Darwin RAW includes sleep (Apple Libc/gen/clock_gettime.c); Linux BOOTTIME
/// includes suspend (docs.kernel.org/core-api/timekeeping.html). Exact historic
/// Windows suspend behavior is not established by the same-boot restart proof.
pub fn wall_clock_ms() -> u64 {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        static START: std::sync::OnceLock<crate::util::time::Instant> = std::sync::OnceLock::new();
        START
            .get_or_init(crate::util::time::Instant::now)
            .elapsed()
            .as_millis() as u64
    }
    #[cfg(windows)]
    {
        // SAFETY: timeGetTime takes no arguments and returns the process-wide
        // Windows uptime counter as an unsigned 32-bit millisecond word.
        u64::from(unsafe { timeGetTime() })
    }
    #[cfg(unix)]
    {
        #[cfg(target_os = "macos")]
        let clock = libc::CLOCK_MONOTONIC_RAW;
        #[cfg(target_os = "linux")]
        let clock = libc::CLOCK_BOOTTIME;
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let clock = libc::CLOCK_MONOTONIC;
        let mut sample = std::mem::MaybeUninit::<libc::timespec>::uninit();
        // SAFETY: sample points to writable, aligned timespec storage. The
        // valid system clock writes it on success, checked before reading.
        let result = unsafe { libc::clock_gettime(clock, sample.as_mut_ptr()) };
        assert_eq!(
            result,
            0,
            "presentation uptime: {}",
            std::io::Error::last_os_error()
        );
        // SAFETY: the successful clock_gettime call initialized both fields.
        let sample = unsafe { sample.assume_init() };
        (sample.tv_sec as u64) * 1_000 + (sample.tv_nsec as u64) / 1_000_000
    }
}

#[derive(Debug, Default)]
pub struct LocalFramePacer {
    last_frame_start_ms: Option<u32>,
    /// Draw interval of the last committed binary frame. A new tick can be
    /// admitted on the worker while this frame is still on the screen.
    motion_frame: Option<(u32, MotionInterval)>,
    last_presented: Option<crate::util::time::Instant>,
    /// Recent battlefield draw time, from the draw's start to its present,
    /// smoothed over a few draws.
    draw_cost: Option<Duration>,
    /// The same without the draw's wait for a free picture: what a draw
    /// costs this thread.
    draw_work: Option<Duration>,
    frames_since_present: u32,
    render_deferred: bool,
    total_render_deferrals: u64,
    online: Option<OnlinePacer>,
    /// DEBUG ONLY, not a gamemd feature: frames run per paced pass in an
    /// offline Skirmish, 1 to `MAX_DEBUG_SPEED`, set by the Ctrl+Shift dev
    /// chord. Every frame keeps its own transaction, so the simulation and its
    /// replay log are unchanged.
    debug_speed: u8,
    /// The pass `App::service_match_runtime`'s catch-up loop is running: when
    /// the service started, how many passes it has finished and whether it
    /// has a catching-up watcher's budget. `None` outside the loop and when
    /// the service may not catch up.
    service_pass: Option<(Instant, usize, bool)>,
    /// Whether any pass in the active watcher service slice deferred its
    /// presentation/camera tail so `finish_watcher_catch_up_burst` is owed.
    watcher_tail_deferred: bool,
    /// The last frame's tick time: one ticked inline, and one ticked on the
    /// simulation thread, whose time includes the copies its published frame
    /// forces.
    inline_frame_cost: Option<Duration>,
    lent_frame_cost: Option<Duration>,
    counts: LoopCounts,
}

#[derive(Debug, Clone, Copy)]
pub struct MotionInterval {
    start: Instant,
    duration: Duration,
}

impl MotionInterval {
    /// The confirmed pair reaches the latest pose at its scheduled deadline,
    /// and stays there if the next tick is late.
    pub fn fraction(self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.start).as_secs_f64() / self.duration.as_secs_f64())
            .min(1.) as f32
    }

    /// Allow a refresh of work headroom at short intervals. A longer
    /// span can still fit two draws and a full draw's worth of service
    /// time. Never schedule another picture on the VSync slack alone.
    pub fn repeat_fits(self, picture: Duration, work: Duration) -> bool {
        !picture.is_zero()
            && self.duration - self.duration / 16 > picture
            && work <= (picture / 2).max(self.duration / 3)
    }
}

/// Running counts the performance panel reads once a second: the frames
/// ticked on the main thread and on the simulation thread
/// ([`LocalFramePacer::record_frame_cost`]), and the event loop's turns
/// ([`LocalFramePacer::count_loop_turn`]). A loop that never rests shows in
/// the turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoopCounts {
    pub inline_frames: u64,
    pub lent_frames: u64,
    pub turns: u64,
}

impl LoopCounts {
    /// The counts since `before`, or `None` when they started over.
    pub fn since(self, before: Self) -> Option<Self> {
        Some(Self {
            inline_frames: self.inline_frames.checked_sub(before.inline_frames)?,
            lent_frames: self.lent_frames.checked_sub(before.lent_frames)?,
            turns: self.turns.checked_sub(before.turns)?,
        })
    }
}

#[cfg(feature = "dev-overlays")]
const MAX_DEBUG_SPEED: u8 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnlineFrameDecision {
    WaitingForCanonical,
    HoldUntil(Instant),
    Run,
    CatchUp,
}
impl OnlineFrameDecision {
    pub fn admits(self) -> bool {
        matches!(self, Self::Run | Self::CatchUp)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct OnlinePacingStatus {
    pub reserve_micros: u32,
    pub underruns: u64,
    /// How late the waited-for frames arrived after their deadlines, summed
    /// and at most. A wait that ends in a recovery is counted, not timed.
    pub underrun_wait_micros: u64,
    pub max_underrun_wait_micros: u64,
    /// Non-overlapping observed stalls from the first blocked decision until receipt.
    pub blocked_micros: u64,
    pub catching_up: bool,
}

/// The pacer uses the most recent receipt. Diagnostics also need the
/// earlier instant at which the particular frame it waited for arrived.
#[derive(Clone, Copy, Debug)]
pub struct OnlinePacingInputs {
    pub timing: SequencedTiming,
    pub recovery: Option<NetworkRecoveryStatus>,
    pub frame_received_at: Option<Instant>,
    /// Only a live player with tick headroom can use post-stall pacing.
    pub smooth_recovery: bool,
    /// All remaining frames through this receipt have no records or markers.
    pub empty_tail: bool,
}

/// Window over which the minimum non-negative arrival offset must stay
/// elevated before `OnlinePacer` advances `origin_at` to track clock drift or
/// a standing route latency increase. Long enough that transient jitter bursts
/// and single-turn repairs include on-time receipts (keeping the floor at
/// zero), while bounding even ±100 ppm clock skew to well under a millisecond.
const ORIGIN_DRIFT_WINDOW: Duration = Duration::from_secs(4);
/// Maximum normal forward origin advance rate when peak lateness fits inside
/// `max_reserve()` (250 ppm = 1 ms per 4 s, well above typical quartz clock
/// skew without absorbing temporary 4-10 s congestion bursts).
const ORIGIN_DRIFT_MAX_PPM: u64 = 250;
/// Minimum number of fresh steady-state receipts in one `ORIGIN_DRIFT_WINDOW`
/// before advancing `origin_at` (regardless of cadence), so post-stall bursts
/// and sparse watcher pull-phase jitter cannot wobble `origin_at`.
const ORIGIN_DRIFT_MIN_RECEIPTS: u32 = 30;

/// Minimum inter-receipt excess gap that resets the steady-state floor window,
/// so a multi-second packet stall mid-window cannot combine with surrounding
/// receipts to advance `origin_at`.
const ORIGIN_DRIFT_STALL_RESET: Duration = Duration::from_secs(1);
/// Maximum turn span eligible for forward `origin_at` floor tracking.
/// Relay-pushed player turns span 67-125 ms across 10-90 Hz, whereas
/// pull-based watcher turns span >= 200 ms (undelayed) or >= 1,200 ms
/// (delayed) and carry ~100 ms of pull-phase jitter that should not advance
/// `origin_at`.
const ORIGIN_DRIFT_MAX_TURN_SPAN: Duration = Duration::from_millis(150);

/// Require this many consecutive, regularly arriving late turns before
/// the empty tail of a turn can be spaced.
const LATE_TURNS_FOR_SPACING: u8 = 3;

/// A local playout schedule, never another simulation or relay timeline.
/// Receipt frames are immutable network facts; `next_frame` always comes
/// from Simulation. Transient late jitter changes only the bounded reserve;
/// an early receipt moves the origin immediately, and a sustained positive
/// arrival floor advances the origin so clock skew or route shifts never leave
/// deadlines permanently in the past.
#[derive(Debug, Clone)]
struct OnlinePacer {
    origin_frame: u32,
    origin_at: Instant,
    receipt: SequencedTiming,
    reserve: Duration,
    decay_at: Instant,
    stable: Duration,
    /// Consecutive late turns now arriving at the normal cadence.
    regular_late_turns: u8,
    /// Preserve the deadline used by an admitted, spaced frame for the
    /// confirmed motion interval. It never advances the next frame.
    spaced_frame: Option<(u32, Instant)>,
    /// Socket time of a significant wait, to ease off the last tick of
    /// jitter reserve more slowly while the link recovers.
    last_stall: Option<Instant>,
    /// Peak arrival lateness (`received_at - scheduled(frame)`) seen during
    /// the current `stable` decay interval, so reserve decay returns unused
    /// headroom at 1 ms/s without decaying below active link jitter.
    decay_peak_late: Duration,
    /// First receipt timestamp of the current steady-state floor window
    /// (`None` until a non-early receipt opens the window, so prior silence
    /// never counts toward window duration), the min/max lateness observed
    /// across it, and how many fresh receipts contributed.
    floor_window_start: Option<Instant>,
    floor_min_late: Option<Duration>,
    floor_max_late: Duration,
    floor_receipts: u32,
    /// Bounded credit for prior forward floor advances (capped at
    /// `max_reserve()`). If latency later drops and `origin_at` snaps back
    /// early, restoring up to this credit into `reserve` keeps deadlines
    /// continuous instead of fast-forwarding into a `CatchUp` burst.
    origin_advanced: Duration,
    underrun: Option<(u32, Instant)>,
    underruns: u64,
    // The start of a real wait, shared by stall recovery and diagnostics.
    blocked_since: Option<Instant>,
    // Cumulative diagnostics only.
    blocked: Duration,
    underrun_wait: Duration,
    max_underrun_wait: Duration,
    catching_up: bool,
}
impl OnlinePacer {
    fn new(receipt: SequencedTiming, now: Instant) -> Self {
        Self {
            origin_frame: receipt.frame,
            origin_at: receipt.received_at,
            receipt,
            reserve: Duration::ZERO,
            decay_at: now,
            stable: Duration::ZERO,
            regular_late_turns: 0,
            spaced_frame: None,
            last_stall: None,
            decay_peak_late: Duration::ZERO,
            floor_window_start: None,
            floor_min_late: None,
            floor_max_late: Duration::ZERO,
            floor_receipts: 0,
            origin_advanced: Duration::ZERO,
            underrun: None,
            underruns: 0,
            blocked_since: None,
            blocked: Duration::ZERO,
            underrun_wait: Duration::ZERO,
            max_underrun_wait: Duration::ZERO,
            catching_up: false,
        }
    }

    fn reset_floor_window(&mut self) {
        self.floor_window_start = None;
        self.floor_min_late = None;
        self.floor_max_late = Duration::ZERO;
        self.floor_receipts = 0;
    }

    fn same_clock(&self, receipt: SequencedTiming) -> bool {
        self.receipt.frames_per_second == receipt.frames_per_second
            && self.receipt.clock_epoch == receipt.clock_epoch
    }

    fn single_turn(&self, receipt: SequencedTiming) -> bool {
        receipt.turn_frames == self.receipt.turn_frames
            && receipt.frame.checked_sub(self.receipt.frame) == Some(self.turn())
    }

    fn max_reserve(&self) -> Duration {
        // Absorb real arrival jitter and single-turn piggyback repairs (~67 ms
        // at 30-90 Hz) without adding latency on clean links (where learned
        // reserve stays near zero and decays at 1 ms/s).
        Duration::from_millis(80).min(self.span(self.turn().max(2)))
    }

    /// Number of frames intentionally buffered by `self.reserve` at the active
    /// tick rate, so `decide` does not mistake reserve-held turns for backlog.
    fn reserve_frames(&self) -> u32 {
        (self
            .reserve
            .as_nanos()
            .saturating_mul(u128::from(self.receipt.frames_per_second))
            .div_ceil(1_000_000_000)) as u32
    }

    /// A confirmed relay resume starts a new clock at its socket receipt.
    /// Retain only the bounded jitter estimate, never paused-time debt or an
    /// underrun from the intentionally closed frontier.
    fn reset_clock(&mut self, receipt: SequencedTiming, now: Instant) {
        let reserve = (self.receipt.frames_per_second == receipt.frames_per_second)
            .then_some(self.reserve)
            .unwrap_or_default();
        let blocked = self.blocked;
        let (underruns, underrun_wait, max_underrun_wait) =
            (self.underruns, self.underrun_wait, self.max_underrun_wait);
        *self = Self::new(receipt, now);
        self.reserve = reserve.min(self.max_reserve());
        self.underruns = underruns;
        self.blocked = blocked;
        self.underrun_wait = underrun_wait;
        self.max_underrun_wait = max_underrun_wait;
    }

    fn span(&self, frames: u32) -> Duration {
        // One division of the whole frame distance avoids rounded per-tick
        // drift (45Hz is not an integral number of milliseconds/nanoseconds).
        Duration::from_nanos(
            u64::from(frames) * 1_000_000_000 / u64::from(self.receipt.frames_per_second),
        )
    }

    /// The schedule's receipt time for `frame`, before the reserve.
    fn scheduled(&self, frame: u32) -> Instant {
        if frame >= self.origin_frame {
            self.origin_at
                .checked_add(self.span(frame - self.origin_frame))
                .unwrap_or(self.origin_at)
        } else {
            self.origin_at
                .checked_sub(self.span(self.origin_frame - frame))
                .unwrap_or(self.origin_at)
        }
    }

    /// The relay seals a turn's frames at once, sent when its last frame is
    /// due (relay README, ordering); a watcher's come in larger runs.
    fn turn(&self) -> u32 {
        self.receipt.turn_frames.max(1)
    }

    /// A turn's frames arrive together, so playout runs a turn's span behind
    /// the schedule to play them evenly until the next turn arrives.
    fn base_deadline(&self, frame: u32) -> Instant {
        let base = self.scheduled(frame);
        base.checked_add(self.span(self.turn() - 1)).unwrap_or(base)
    }

    fn deadline(&self, frame: u32) -> Instant {
        if let Some((admitted, due)) = self.spaced_frame
            && frame == admitted
        {
            return due;
        }
        let base = self.base_deadline(frame);
        base.checked_add(self.reserve).unwrap_or(base)
    }

    fn learn(&mut self, required: Duration, now: Instant) {
        let required = required.min(self.max_reserve());
        if required > self.reserve {
            self.reserve = required;
            self.decay_at = now;
            self.stable = Duration::ZERO;
            self.decay_peak_late = Duration::ZERO;
        }
    }

    fn observe(&mut self, receipt: SequencedTiming, now: Instant, recovering: bool) {
        if receipt.frame > self.receipt.frame {
            let scheduled = self.scheduled(receipt.frame);
            let interval = receipt
                .received_at
                .saturating_duration_since(self.receipt.received_at);
            let expected = self.span(receipt.frame - self.receipt.frame);
            let interval_jitter = interval.saturating_sub(expected);
            let late = receipt.received_at.saturating_duration_since(scheduled);
            if !recovering && !self.catching_up {
                self.regular_late_turns = if late > self.max_reserve()
                    && self.single_turn(receipt)
                    && interval.abs_diff(expected) <= SERVICE_WAKE / 2
                {
                    self.regular_late_turns.saturating_add(1)
                } else {
                    0
                };
                self.decay_peak_late = self.decay_peak_late.max(late);
                self.learn(interval_jitter.max(late), now);
            }
            // No frame beats the path's fastest delivery, so a receipt before
            // its scheduled time proves the origin late: a delayed first
            // receipt, or a re-anchor on a repair burst's arrival. Holding to
            // that origin would add a delay the reserve never reports.
            if receipt.received_at < scheduled {
                let early = scheduled.saturating_duration_since(receipt.received_at);
                self.origin_frame = receipt.frame;
                self.origin_at = receipt.received_at;
                if !recovering && !self.catching_up && !self.origin_advanced.is_zero() {
                    let credit = early.min(self.origin_advanced);
                    self.origin_advanced = self.origin_advanced.saturating_sub(credit);
                    // Restore credit directly without resetting `stable` or
                    // `decay_at`, so gradual latency drains (streams of small
                    // early snaps) keep decaying at 1 ms/s instead of pegging
                    // reserve at `max_reserve()`.
                    self.reserve = self.reserve.saturating_add(credit).min(self.max_reserve());
                }
                self.reset_floor_window();
            } else if !recovering
                && !self.catching_up
                && self.span(self.turn()) <= ORIGIN_DRIFT_MAX_TURN_SPAN
            {
                // Conversely, if every steady-state receipt over a full window
                // arrives late relative to `origin_at`, the client's monotonic
                // clock is running faster than the relay (or route delay has
                // shifted up). Cap normal forward steps to ~250 ppm so
                // temporary 4-10 s congestion stays in `reserve` without
                // snap-back hitching, while immediately rescuing standing
                // shifts whose peak exceeds `max_reserve()`.
                if interval_jitter >= ORIGIN_DRIFT_STALL_RESET {
                    self.reset_floor_window();
                }
                let window_start = *self.floor_window_start.get_or_insert(receipt.received_at);
                self.floor_min_late = Some(self.floor_min_late.map_or(late, |min| min.min(late)));
                self.floor_max_late = self.floor_max_late.max(late);
                self.floor_receipts = self.floor_receipts.saturating_add(1);
                let window_elapsed = receipt.received_at.saturating_duration_since(window_start);
                if self.floor_receipts >= ORIGIN_DRIFT_MIN_RECEIPTS
                    && window_elapsed >= ORIGIN_DRIFT_WINDOW
                {
                    if let Some(min_late) = self.floor_min_late
                        && !min_late.is_zero()
                    {
                        let drift_cap = Duration::from_nanos(
                            (window_elapsed
                                .as_nanos()
                                .saturating_mul(u128::from(ORIGIN_DRIFT_MAX_PPM))
                                / 1_000_000)
                                .min(u128::from(u64::MAX)) as u64,
                        );
                        let excess = self.floor_max_late.saturating_sub(self.max_reserve());
                        let shift = min_late.min(drift_cap.max(excess));
                        if !shift.is_zero()
                            && let Some(shifted) = self.origin_at.checked_add(shift)
                        {
                            self.origin_at = shifted;
                            self.origin_advanced = self
                                .origin_advanced
                                .saturating_add(shift)
                                .min(self.max_reserve());
                            self.decay_peak_late = self.decay_peak_late.saturating_sub(shift);
                            let mut next_reserve = self.reserve.saturating_sub(shift);
                            if !excess.is_zero() {
                                // Preserve the window's observed jitter above
                                // the new origin even if underruns cleared
                                // `decay_peak_late` while reserve was maxed.
                                let post_shift_jitter = self
                                    .floor_max_late
                                    .saturating_sub(shift)
                                    .min(self.max_reserve());
                                next_reserve = next_reserve.max(post_shift_jitter);
                            }
                            self.reserve = next_reserve;
                        }
                    }
                    self.reset_floor_window();
                }
            }
            self.receipt = receipt;
        }
        if recovering || self.catching_up {
            self.regular_late_turns = 0;
            self.last_stall = None;
            self.reset_floor_window();
            self.decay_peak_late = Duration::ZERO;
        }
        if !recovering && !self.catching_up && self.underrun.is_none() {
            // Stable delivery normally returns 1ms per second down to the recent
            // second's observed peak lateness, so steady jitter or clock skew
            // does not sawtooth into repeated underruns. Accrue it between
            // observations: a slow renderer catches up after most passes, and
            // each burst only pauses the decay instead of restarting it.
            self.stable += now.saturating_duration_since(self.decay_at);
            let seconds = self.stable.as_secs();
            if seconds > 0 {
                let floor = self.decay_peak_late.min(self.reserve);
                // After a real gap, taper only the final tick of reserve
                // for at most a minute. Never add reserve or raise its cap.
                let taper = self.reserve <= self.span(1)
                    && self.last_stall.is_some_and(|at| {
                        now.saturating_duration_since(at) < Duration::from_secs(60)
                    });
                let decay = Duration::from_millis(seconds);
                let decay = if taper { decay / 2 } else { decay };
                self.reserve = self.reserve.saturating_sub(decay).max(floor);
                self.stable -= Duration::from_secs(seconds);
                self.decay_peak_late = Duration::ZERO;
            }
        }
        self.decay_at = now;
    }

    fn decide(
        &mut self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        input: OnlinePacingInputs,
    ) -> OnlineFrameDecision {
        let receipt = input.timing;
        let recovering = input.recovery.is_some();
        self.spaced_frame = None;
        if !input.smooth_recovery {
            self.last_stall = None;
        }
        self.observe(receipt, now, recovering);
        let available = if next_frame <= frontier {
            frontier - next_frame + 1
        } else {
            0
        };
        if recovering {
            self.catching_up = true;
        }
        if available == 0 {
            if !recovering
                && !self.catching_up
                && self.underrun.is_none_or(|(frame, _)| frame != next_frame)
            {
                let deadline = self.deadline(next_frame);
                if now < deadline {
                    return OnlineFrameDecision::WaitingForCanonical;
                }
                self.underrun = Some((next_frame, deadline));
                self.blocked_since = Some(now);
                self.underruns = self.underruns.saturating_add(1);
                self.stable = Duration::ZERO;
                self.decay_peak_late = Duration::ZERO;
            }
            return OnlineFrameDecision::WaitingForCanonical;
        }
        if let Some((frame, deadline)) = self.underrun.take()
            && frame == next_frame
            && !recovering
        {
            let wait = receipt.received_at.saturating_duration_since(deadline);
            self.underrun_wait = self.underrun_wait.saturating_add(wait);
            self.max_underrun_wait = self.max_underrun_wait.max(wait);
            // Learn the total reserve required above the current zero-reserve
            // schedule (not just excess `wait` beyond the prior reserve), so
            // reserve neither stalls at half the shortfall nor double-counts
            // what `observe` already learned or absorbed into `origin_at`.
            let required = receipt
                .received_at
                .saturating_duration_since(self.base_deadline(frame));
            self.learn(required, now);
        }
        // A whole turn plus the frames intentionally buffered by `self.reserve`
        // waiting is on time; two frames beyond that, or more than a turn when
        // already two frames past its reserve-aware deadline, is a backlog.
        let turn = self.turn();
        if !self.catching_up
            && available > turn
            && (available >= turn + self.reserve_frames() + 2
                || now.saturating_duration_since(self.deadline(next_frame)) > self.span(2))
        {
            self.catching_up = true;
            self.reset_floor_window();
            self.decay_peak_late = Duration::ZERO;
        }
        if self.catching_up {
            self.regular_late_turns = 0;
            self.last_stall = None;
            if recovering || available > 1 {
                return OnlineFrameDecision::CatchUp;
            }
            // A real recovery/new playout phase may re-anchor.
            self.origin_frame = self.receipt.frame;
            self.origin_at = self.receipt.received_at;
            self.catching_up = false;
            self.origin_advanced = Duration::ZERO;
            self.reset_floor_window();
            self.decay_peak_late = Duration::ZERO;
        }
        let mut deadline = self.deadline(next_frame);
        // Keep the first frame and any work at their usual deadline. Space
        // only an already complete, empty suffix. A newer turn cancels
        // this hold automatically; it never shifts the playout origin.
        if input.smooth_recovery
            && input.empty_tail
            && self.regular_late_turns >= LATE_TURNS_FOR_SPACING
            && self.reserve == self.max_reserve()
            && frontier == self.receipt.frame
            && available < turn
            && let Some(spaced) = self
                .receipt
                .received_at
                .checked_add(self.span(turn - available))
            && let Some(limit) = deadline.checked_add(self.span(1))
        {
            deadline = deadline.max(spaced.min(limit));
            if now >= deadline {
                self.spaced_frame = Some((next_frame, deadline));
            }
        }
        if now >= deadline {
            OnlineFrameDecision::Run
        } else {
            OnlineFrameDecision::HoldUntil(deadline)
        }
    }
}

/// App-owned elapsed-time clock used by the end-of-match score dialog.
///
/// This is deliberately separate from deterministic simulation time: changing
/// game speed changes the number of gameplay frames, not the wall duration the
/// retail score screen reports.
#[derive(Debug)]
pub struct ScenarioElapsedClock {
    start_bucket: u32,
    accumulated_buckets: u32,
    // A relay hold preserves the native clock's running intent. It is local
    // presentation state, never saved with Scenario+614/+61C.
    multiplayer_resume: Option<bool>,
    /// VERA: the players choose their dropship loadouts.
    choosing: bool,
}

/// Temporary source-clock continuation across the synchronous save write.
pub struct ScenarioClockSave {
    accumulated_buckets: u32,
    resume_source: bool,
}

impl ScenarioClockSave {
    pub fn accumulated_buckets(&self) -> u32 {
        self.accumulated_buckets
    }
}

impl Default for ScenarioElapsedClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ScenarioElapsedClock {
    pub const fn new() -> Self {
        Self {
            start_bucket: ELAPSED_CLOCK_STOPPED,
            accumulated_buckets: 0,
            multiplayer_resume: None,
            choosing: false,
        }
    }

    /// ScenarioSave689310 stops +614 and accumulates +61C before689378's
    /// stream write. The source resumes at689454 only if it was running.
    /// Original wrapping/bucket controls: storage_oracle/saved_game_layout.
    pub fn begin_save(&mut self, now_ms: u64) -> ScenarioClockSave {
        let resume_source = self
            .multiplayer_resume
            .unwrap_or(self.start_bucket != ELAPSED_CLOCK_STOPPED);
        self.pause(now_ms);
        ScenarioClockSave {
            accumulated_buckets: self.accumulated_buckets,
            resume_source,
        }
    }

    pub fn finish_save(&mut self, saved: ScenarioClockSave, now_ms: u64) {
        if saved.resume_source {
            self.resume(now_ms);
        }
    }

    /// ScenarioLoad689630..641 rearms the saved stopped +614 without
    /// resetting accumulated score time. PostRead683560 resets another timer.
    pub fn from_saved_accumulator(accumulated_buckets: u32, now_ms: u64) -> Self {
        Self {
            start_bucket: frame_bucket(now_ms),
            accumulated_buckets,
            multiplayer_resume: None,
            choosing: false,
        }
    }

    /// Arm a fresh scenario at zero elapsed time.
    ///
    /// gamemd provenance: Scenario elapsed clock; verified
    /// ScenarioClass__Start_Scenario @ 0x00683AB0 writes the current
    /// WallClock__Get16msBucket @ 0x006C8C40 value to ScenarioClass+0x614.
    pub fn start(&mut self, now_ms: u64) {
        self.accumulated_buckets = 0;
        self.multiplayer_resume = None;
        self.choosing = false;
        self.start_bucket = frame_bucket(now_ms);
    }

    /// VERA: the score's time starts with the battle. The first call after
    /// the players chose their dropship loadouts counts from zero, running or
    /// stopped as the clock is.
    pub fn count_from_battle(&mut self, choosing: bool, now_ms: u64) {
        if self.choosing && !choosing {
            self.accumulated_buckets = 0;
            if self.start_bucket != ELAPSED_CLOCK_STOPPED {
                self.start_bucket = frame_bucket(now_ms);
            }
        }
        self.choosing = choosing;
    }

    /// Accumulate the current armed span and install retail's `-1` sentinel.
    ///
    /// gamemd provenance: Scenario elapsed clock; verified
    /// StateMachine__EnterPause @ 0x00683EB0 accumulates ScenarioClass+0x61C
    /// and sentinelizes ScenarioClass+0x614 in offline modes 0 and 5.
    pub fn pause(&mut self, now_ms: u64) {
        if let Some(resume) = &mut self.multiplayer_resume {
            *resume = false;
        }
        self.accumulate_and_stop(now_ms);
    }

    fn accumulate_and_stop(&mut self, now_ms: u64) {
        if self.start_bucket == ELAPSED_CLOCK_STOPPED {
            return;
        }
        self.accumulated_buckets = self
            .accumulated_buckets
            .wrapping_add(frame_bucket(now_ms).wrapping_sub(self.start_bucket));
        self.start_bucket = ELAPSED_CLOCK_STOPPED;
    }

    /// Re-arm a stopped clock without charging the stopped span.
    ///
    /// gamemd provenance: Scenario elapsed clock; verified
    /// StateMachine__ExitPause @ 0x00683FB0 writes a fresh 16-ms bucket to
    /// ScenarioClass+0x614 when leaving an offline modal pause.
    pub fn resume(&mut self, now_ms: u64) {
        if let Some(resume) = &mut self.multiplayer_resume {
            *resume = true;
        } else if self.start_bucket == ELAPSED_CLOCK_STOPPED {
            self.start_bucket = frame_bucket(now_ms);
        }
    }

    /// Compose the relay's completed-frame hold with native clock ownership.
    /// Native pause/resume calls still update their intent while this hold
    /// prevents time from accumulating; releasing it never undoes their stop.
    pub fn set_multiplayer_paused(&mut self, paused: bool, now_ms: u64) {
        match (paused, self.multiplayer_resume) {
            (true, None) => {
                self.multiplayer_resume = Some(self.start_bucket != ELAPSED_CLOCK_STOPPED);
                self.accumulate_and_stop(now_ms);
            }
            (false, Some(resume)) => {
                self.multiplayer_resume = None;
                if resume {
                    self.resume(now_ms);
                }
            }
            _ => {}
        }
    }

    /// Stop the clock and return the signed, truncating score-dialog seconds.
    pub fn stop(&mut self, now_ms: u64) -> i32 {
        self.stop_buckets(now_ms) / SCORE_BUCKETS_PER_SECOND
    }

    /// Stop the clock and return the raw signed Scenario+0x61C accumulator.
    /// The campaign score writer compares each raw counter after signed
    /// division by 60 (`0x006C9231..33`), so callers that choose a result must
    /// retain this value through that comparison.
    pub fn stop_buckets(&mut self, now_ms: u64) -> i32 {
        self.pause(now_ms);
        self.accumulated_buckets as i32
    }

    /// Forget any prior match and leave the clock disarmed.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Sample the retail raw accumulator without changing clock state.
    pub fn elapsed_buckets(&self, now_ms: u64) -> u32 {
        self.accumulated_buckets
            .wrapping_add(if self.start_bucket != ELAPSED_CLOCK_STOPPED {
                frame_bucket(now_ms).wrapping_sub(self.start_bucket)
            } else {
                0
            })
    }

    /// gamemd provenance: Score elapsed-time formatting; verified
    /// ScoreDialog__WndProc @ 0x005C9B10 reads ScenarioClass+0x614/+0x61C,
    /// treats the wrapped accumulator as signed, and divides it by 60.
    /// The browser match report reads it after abort/outcome stopped the
    /// clock; the observer's credits counter reads it while it runs.
    pub fn elapsed_seconds(&self, now_ms: u64) -> i32 {
        (self.elapsed_buckets(now_ms) as i32) / SCORE_BUCKETS_PER_SECOND
    }
}

impl LocalFramePacer {
    /// The sequencer owns the agreed network cadence. Buffered complete
    /// frames, rather than a second local timer, admit recovery ticks.
    /// Frame zero is the startup handshake and must keep servicing its owner.
    pub fn admits_canonical_frame(frame: u32, committed_frontier: u32) -> bool {
        frame == 0 || frame <= committed_frontier
    }

    /// The catch-up service's budget before the next picture: 8 frames or
    /// 8 ms for normal play. VERA watching: a watcher catching up plays
    /// minutes of a match at fast-forward speed, so it runs up to
    /// `WATCHER_CATCH_UP_SLICE` per picture (docs/en/Networking.md "Watching").
    pub fn permits_catch_up(
        attempts: usize,
        elapsed: std::time::Duration,
        watcher: bool,
    ) -> bool {
        if watcher {
            elapsed < WATCHER_CATCH_UP_SLICE
        } else {
            attempts < 8 && elapsed < std::time::Duration::from_millis(8)
        }
    }

    pub const fn new() -> Self {
        Self {
            last_frame_start_ms: None,
            motion_frame: None,
            last_presented: None,
            draw_cost: None,
            draw_work: None,
            frames_since_present: 0,
            render_deferred: false,
            total_render_deferrals: 0,
            online: None,
            debug_speed: 1,
            service_pass: None,
            watcher_tail_deferred: false,
            inline_frame_cost: None,
            lent_frame_cost: None,
            counts: LoopCounts {
                inline_frames: 0,
                lent_frames: 0,
                turns: 0,
            },
        }
    }

    /// Note the pass the catch-up service is about to run, its
    /// `finished`-th, in a service that began at `started`, with a catching-up
    /// watcher's budget when `watcher`.
    pub fn begin_service_pass(&mut self, started: Instant, finished: usize, watcher: bool) {
        if finished == 0 {
            self.watcher_tail_deferred = false;
        }
        self.service_pass = Some((started, finished, watcher));
    }

    pub fn end_service(&mut self) {
        self.service_pass = None;
        self.watcher_tail_deferred = false;
    }

    /// Record that a pass inside the current watcher service slice deferred its
    /// presentation/camera tail to `finish_watcher_catch_up_burst`.
    pub fn mark_watcher_tail_deferred(&mut self) {
        self.watcher_tail_deferred = true;
    }

    /// Take and clear whether any pass in the current service slice deferred
    /// its presentation/camera tail.
    pub fn take_watcher_tail_deferred(&mut self) -> bool {
        std::mem::take(&mut self.watcher_tail_deferred)
    }

    /// Whether the current service pass is inside a catching-up watcher's
    /// fast-forward slice (`finish_watcher_catch_up_burst` runs after the
    /// slice exits).
    pub fn in_watcher_service_slice(&self) -> bool {
        self.service_pass
            .is_some_and(|(_, _, watcher)| watcher)
    }

    /// Record a frame's tick time, for [`Self::another_pass_follows`], and
    /// count the frame for the thread that ticked it.
    pub fn record_frame_cost(&mut self, cost: Duration, lent: bool) {
        if lent {
            self.lent_frame_cost = Some(cost);
            self.counts.lent_frames += 1;
        } else {
            self.inline_frame_cost = Some(cost);
            self.counts.inline_frames += 1;
        }
    }

    /// Count one turn of the event loop (`about_to_wait`).
    pub fn count_loop_turn(&mut self) {
        self.counts.turns += 1;
    }

    pub fn loop_counts(&self) -> LoopCounts {
        self.counts
    }

    /// Whether the catch-up service will run another pass after a frame
    /// admitted now: another frame is already due, and the budget
    /// ([`Self::permits_catch_up`]) is still open once this one has ticked.
    /// Ask after recording the frame's admission.
    ///
    /// Only one tick can run beside a draw, so only a service's last frame
    /// goes to the simulation thread (docs/en/sim-thread.md). The frame's time
    /// is [`Self::expected_frame_cost`]: a frame that only fills the budget
    /// because it was lent would otherwise keep every later one lent, one
    /// frame per service.
    pub fn another_pass_follows(
        &self,
        now: Instant,
        now_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
    ) -> bool {
        self.catch_up_continues(now) && self.should_admit(now_ms, game_speed, network_fps, false)
    }

    /// [`Self::another_pass_follows`] for sequenced online play, whose frames
    /// the relay's frontier and the online pacer admit, not the local timer:
    /// the service continues while the next frame is admitted
    /// ([`Self::online_input_decision`]), asked here of a copy.
    pub fn another_online_pass_follows(
        &self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        inputs: Option<OnlinePacingInputs>,
    ) -> bool {
        self.catch_up_continues(now)
            && match inputs {
                Some(inputs) if next_frame != 0 => {
                    inputs.timing.frames_per_second != 0
                        && self
                            .online_copy(now, inputs.timing)
                            .decide(now, next_frame, frontier, inputs)
                            .admits()
                }
                _ => Self::admits_canonical_frame(next_frame, frontier),
            }
    }

    /// Whether the catch-up budget stays open after a frame admitted now.
    fn catch_up_continues(&self, now: Instant) -> bool {
        self.service_pass
            .is_some_and(|(started, finished, watcher)| {
                Self::permits_catch_up(
                    finished + 1,
                    now.saturating_duration_since(started) + self.expected_frame_cost(),
                    watcher,
                )
            })
    }

    /// What the next frame's tick is expected to take on this thread: the
    /// smaller of the last inline and the last lent time, zero before either.
    pub fn expected_frame_cost(&self) -> Duration {
        match (self.inline_frame_cost, self.lent_frame_cost) {
            (Some(inline), Some(lent)) => inline.min(lent),
            (inline, lent) => inline.or(lent).unwrap_or_default(),
        }
    }

    pub fn debug_speed(&self) -> u8 {
        self.debug_speed
    }

    /// Step the debug speed by one within 1x..=10x.
    #[cfg(feature = "dev-overlays")]
    pub fn change_debug_speed(&mut self, faster: bool) -> u8 {
        let speed = if faster {
            self.debug_speed + 1
        } else {
            self.debug_speed - 1
        };
        self.debug_speed = speed.clamp(1, MAX_DEBUG_SPEED);
        self.debug_speed
    }

    /// Whether the pass may run `next_frame` online: the online pacer decides
    /// ([`Self::online_input_decision`]) with the inputs
    /// `sim_tick::online_pacing_inputs` gives. Without them (a held match, or
    /// no relay timing yet) the committed frontier alone admits the frame, as
    /// in [`Self::another_online_pass_follows`].
    pub fn admits_online_frame(
        &mut self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        inputs: Option<OnlinePacingInputs>,
        resuming: bool,
    ) -> bool {
        // Close only a real, previously observed wait. A backlog can arrive
        // in one drain and trigger catch-up immediately. The first missing
        // frame unblocked play even though the latest receipt is newer.
        if let Some(online) = &mut self.online
            && let Some(since) = online.blocked_since
        {
            match inputs {
                Some(input)
                    if !resuming
                        && online.same_clock(input.timing)
                        && input.recovery != Some(NetworkRecoveryStatus::Reconnecting)
                        && online
                            .underrun
                            .is_some_and(|(frame, _)| frame == next_frame) =>
                {
                    if next_frame <= frontier {
                        online.blocked_since = None;
                        if let Some(at) = input.frame_received_at {
                            let waited = at.min(now).saturating_duration_since(since);
                            online.blocked = online.blocked.saturating_add(waited);
                            if input.smooth_recovery
                                && input.recovery.is_none()
                                && online.single_turn(input.timing)
                                && waited >= online.span(1)
                            {
                                online.last_stall = Some(at.min(now));
                            }
                        }
                    }
                }
                _ => online.blocked_since = None,
            }
        }
        match inputs {
            Some(input) => self
                .online_input_decision(now, next_frame, frontier, input, resuming)
                .admits(),
            None => Self::admits_canonical_frame(next_frame, frontier),
        }
    }

    fn online_input_decision(
        &mut self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        input: OnlinePacingInputs,
        resuming: bool,
    ) -> OnlineFrameDecision {
        let receipt = input.timing;
        // A retained transaction already owns its pacing admission. Missing
        // canonical bytes still block it; a local reserve never does.
        if next_frame == 0 || resuming {
            return if Self::admits_canonical_frame(next_frame, frontier) {
                OnlineFrameDecision::Run
            } else {
                OnlineFrameDecision::WaitingForCanonical
            };
        }
        if receipt.frames_per_second == 0 {
            return OnlineFrameDecision::WaitingForCanonical;
        }
        match self.online.as_mut() {
            Some(online) if !online.same_clock(receipt) => online.reset_clock(receipt, now),
            None => self.online = Some(OnlinePacer::new(receipt, now)),
            _ => {}
        }
        self.online
            .as_mut()
            .unwrap()
            .decide(now, next_frame, frontier, input)
    }

    /// Advance an idle service wake only for a frame with another committed
    /// frame behind it. Advancing the last one would drain the buffer
    /// sooner just before the next turn can arrive late.
    pub fn buffered_frame_wake(
        &self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        receipt: SequencedTiming,
    ) -> Option<Instant> {
        let online = self.online.as_ref()?;
        if next_frame == 0
            || next_frame >= frontier
            || !online.same_clock(receipt)
            || receipt.frame < online.receipt.frame
            || online.catching_up
            || self.expected_frame_cost() >= SERVICE_WAKE
        {
            return None;
        }
        // An observed deadline already includes the full jitter reserve.
        // Polling for it would add up to another service interval.
        if receipt.frame == online.receipt.frame {
            let due = online.deadline(next_frame);
            return (due > now).then_some(due);
        }
        if next_frame <= online.receipt.frame || online.reserve > SERVICE_WAKE {
            return None;
        }
        // The socket wake may precede the next idle probe. Preview the
        // new receipt without learning jitter or closing a wait twice.
        let mut preview = online.clone();
        let decision = preview.decide(
            now,
            next_frame,
            frontier,
            OnlinePacingInputs {
                timing: receipt,
                recovery: None,
                frame_received_at: None,
                smooth_recovery: true,
                empty_tail: false,
            },
        );
        if preview.reserve > SERVICE_WAKE {
            return None;
        }
        match decision {
            OnlineFrameDecision::HoldUntil(at) => Some(at),
            OnlineFrameDecision::Run => Some(now),
            OnlineFrameDecision::WaitingForCanonical | OnlineFrameDecision::CatchUp => None,
        }
    }

    /// Skip looking through the frame queue until spacing is possible.
    /// The receipt about to be observed can contribute at most one turn.
    pub fn may_space_empty_tail(&self) -> bool {
        self.online
            .as_ref()
            .is_some_and(|p| p.regular_late_turns >= LATE_TURNS_FOR_SPACING - 1)
    }

    /// A receipt closing a real wait can resume an idle loop immediately.
    /// The normal service pass still owns the admission and stall accounting.
    pub fn closes_frame_stall(&self, frame: u32, frontier: u32, receipt: SequencedTiming) -> bool {
        self.online.as_ref().is_some_and(|p| {
            p.underrun.is_some_and(|(missing, _)| missing == frame)
                && p.receipt.frame.checked_add(1) == Some(frame)
                && frame <= frontier
                && frontier == receipt.frame
                && p.single_turn(receipt)
                && p.same_clock(receipt)
                && !p.catching_up
                && self.expected_frame_cost() < SERVICE_WAKE
                && p.blocked_since.is_some_and(|since| {
                    receipt.received_at.saturating_duration_since(since) >= p.span(1)
                })
        })
    }

    /// Catch-up can re-anchor playout on the last frame of the burst.
    /// If another turn has arrived while that frame is still held, wake
    /// at its deadline even when it carries no commands.
    pub fn has_buffered_clock_anchor(&self, frame: u32) -> bool {
        self.online
            .as_ref()
            .is_some_and(|online| frame == online.origin_frame && frame < online.receipt.frame)
    }

    /// Whether the next frame is admitted and its playout deadline has
    /// passed. A catch-up also admits buffered frames before their deadlines;
    /// those never hold a draw, or a player whose long draws leave a turn
    /// waiting would run ahead in bursts and then hold. Read-only
    /// continuation uses the same policy on a small derived copy; it cannot
    /// learn a second time or consume any simulation/network state.
    pub fn online_input_due(
        &self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        input: OnlinePacingInputs,
    ) -> bool {
        let receipt = input.timing;
        if next_frame == 0 || receipt.frames_per_second == 0 {
            return false;
        }
        let mut online = self.online_copy(now, receipt);
        online.decide(now, next_frame, frontier, input).admits()
            && now >= online.deadline(next_frame)
    }

    /// The online pacer as [`Self::online_input_decision`] would find it,
    /// for read-only questions.
    fn online_copy(&self, now: Instant, receipt: SequencedTiming) -> OnlinePacer {
        let mut online = self
            .online
            .as_ref()
            .cloned()
            .unwrap_or_else(|| OnlinePacer::new(receipt, now));
        if !online.same_clock(receipt) {
            online.reset_clock(receipt, now);
        }
        online
    }

    pub fn online_pacing_status(&self) -> Option<OnlinePacingStatus> {
        self.online.as_ref().map(|online| OnlinePacingStatus {
            reserve_micros: online.reserve.as_micros() as u32,
            underruns: online.underruns,
            underrun_wait_micros: online.underrun_wait.as_micros() as u64,
            max_underrun_wait_micros: online.max_underrun_wait.as_micros() as u64,
            blocked_micros: online.blocked.as_micros() as u64,
            catching_up: online.catching_up,
        })
    }

    pub fn reset_for_new_world(&mut self) {
        self.reset_for_immediate_frame();
        self.online = None;
        self.draw_cost = None;
        self.draw_work = None;
        self.debug_speed = 1;
        self.inline_frame_cost = None;
        self.lent_frame_cost = None;
    }

    /// Clear a queued continuation on entry or loss of render eligibility.
    /// Neither operation pretends its surface was presented.
    pub fn clear_render_continuation(&mut self) {
        self.render_deferred = false;
    }

    /// Yield to winit between online chunks while the next frame is due, so
    /// each picture shows every frame the playout schedule has made due: a
    /// player who draws slower than the match rate shows a steady number of
    /// frames per picture instead of falling behind and catching up in
    /// bursts. Only completed transactions count; neither a blocked frame
    /// nor a modal may defer. The picture stands at most
    /// `online_render_standing`, and at most `MAX_TICKS_BETWEEN_PRESENTS`
    /// run between two presents.
    pub fn defer_online_render(
        &mut self,
        now: crate::util::time::Instant,
        completed_frames: u32,
        last_frame_completed: bool,
        next_canonical: Option<(u32, u32)>,
    ) -> bool {
        self.frames_since_present = self.frames_since_present.saturating_add(completed_frames);
        self.render_deferred = completed_frames > 0
            && last_frame_completed
            && next_canonical.is_some_and(|(frame, frontier)| frame > 0 && frame <= frontier)
            && self.last_presented.is_some_and(|last| {
                now.saturating_duration_since(last) < self.online_render_standing()
            })
            && self.frames_since_present < MAX_TICKS_BETWEEN_PRESENTS;
        if self.render_deferred {
            self.total_render_deferrals = self.total_render_deferrals.saturating_add(1);
        }
        self.render_deferred
    }

    /// How long a continuation may leave the picture standing, at least
    /// `MIN_RENDER_STANDING`: long enough that the simulation may take
    /// `SUSTAIN_PERCENT` of the time between presents, the share the relay
    /// expects a player's tick cost to hold before it slows the match, and a
    /// recent draw time the rest.
    fn online_render_standing(&self) -> Duration {
        self.draw_cost
            .map_or(MIN_RENDER_STANDING, |cost| {
                cost * SUSTAIN_PERCENT / (100 - SUSTAIN_PERCENT)
            })
            .max(MIN_RENDER_STANDING)
    }

    /// Frames a service completed without a draw judging them, such as the
    /// one a simulation-thread tick's end wakes (docs/en/sim-thread.md).
    pub fn count_frames_without_present(&mut self, completed_frames: u32) {
        self.frames_since_present = self.frames_since_present.saturating_add(completed_frames);
    }

    pub fn render_deferred(&self) -> bool {
        self.render_deferred
    }

    pub fn total_render_deferrals(&self) -> u64 {
        self.total_render_deferrals
    }

    /// Reset only after a successful presentation. A shell/loading surface
    /// cannot make the first battlefield presentation eligible for deferral.
    /// `battlefield_draw` is when a battlefield draw started; its time to
    /// this present feeds the smoothed draw cost (a quarter of each sample),
    /// and that time less `screen_wait`, the draw's wait for a free picture
    /// (`GpuContext::acquire_frame`), the smoothed draw work.
    pub fn record_presented(
        &mut self,
        now: Instant,
        battlefield_draw: Option<Instant>,
        screen_wait: Duration,
    ) {
        self.last_presented = battlefield_draw.map(|_| now);
        if let Some(started) = battlefield_draw {
            let cost = now.saturating_duration_since(started);
            let work = cost.saturating_sub(screen_wait);
            self.draw_cost = Some(self.draw_cost.map_or(cost, |old| (old * 3 + cost) / 4));
            self.draw_work = Some(self.draw_work.map_or(work, |old| (old * 3 + work) / 4));
        }
        self.frames_since_present = 0;
        self.render_deferred = false;
    }

    /// The recent battlefield draw work ([`Self::record_presented`]), zero
    /// before the first one.
    pub fn draw_work(&self) -> Duration {
        self.draw_work.unwrap_or_default()
    }

    /// Read the same interval used by `should_admit`, for diagnostics.
    pub fn budget_ms(&self, game_speed: u8, network_fps: Option<u16>) -> Option<f32> {
        pacing_timer(game_speed, network_fps).map(PacingTimer::length_ms)
    }

    pub fn should_admit(
        &self,
        now_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
        paused: bool,
    ) -> bool {
        if paused {
            return false;
        }
        // MainTick55D4FB chooses 1000/FPS for network games, and
        // MainThrottle55E1BC consumes that millisecond timer. Offline pacing
        // retains its distinct 16ms bucket clock (55E2B4).
        pacing_timer(game_speed, network_fps)
            .zip(self.last_frame_start_ms)
            .is_none_or(|(timer, start)| timer.elapsed(now_ms, start) >= timer.length(start) as i32)
    }

    /// Start to record for a frame `should_admit` admitted at `now_ms`.
    ///
    /// Main__ThrottleFrame (`0x0055E2B4` buckets, `0x0055E1BC` milliseconds)
    /// waits until the interval elapses, so the next Main_Tick arms its timer
    /// (`0x0055D7A8` buckets, `0x0055D568` milliseconds) at the due moment.
    /// VERA checks only between presented passes, and `service_match_runtime`
    /// runs every frame due by then. A frame found late by less than its
    /// interval, or by less than `CADENCE_SLACK_BUCKETS` (one 60 Hz refresh
    /// plus jitter, for intervals shorter than that), keeps its due time, so
    /// the display refresh cannot stretch the cadence. Later frames restart
    /// from now, as native does.
    ///
    /// Residuals: native restarts from now after any overrun, so a hitch
    /// shorter than that window here runs the missed frames next instead.
    /// Native also runs input and rendering inside the millisecond wait
    /// (55E23F..55E271) and keeps that overshoot.
    pub fn admitted_frame_start_ms(
        &self,
        now_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
    ) -> u64 {
        let Some((timer, start)) =
            pacing_timer(game_speed, network_fps).zip(self.last_frame_start_ms)
        else {
            return now_ms;
        };
        let late = i64::from(timer.elapsed(now_ms, start)) - i64::from(timer.length(start));
        if !(0..i64::from(timer.cadence_window())).contains(&late) {
            return now_ms;
        }
        // Only the low 32-bit millisecond word is recorded, as natively.
        let due = timer.due_ms(start);
        now_ms.wrapping_sub(u64::from((now_ms as u32).wrapping_sub(due)))
    }

    pub fn record_admitted_frame(&mut self, frame_start_ms: u64) {
        self.last_frame_start_ms = Some(frame_start_ms as u32);
    }

    /// The start [`Self::record_admitted_frame`] or [`Self::reanchor`] last
    /// recorded, on the full millisecond clock `now_ms` reads: the paced start
    /// of the last Main_Tick, from which its audio pump measures its gate
    /// (`sim_tick::pump_audio_service`). `None` before the first frame and
    /// after [`Self::reset_for_immediate_frame`].
    pub fn last_frame_start(&self, now_ms: u64) -> Option<u64> {
        self.last_frame_start_ms
            .map(|start| now_ms.wrapping_sub(u64::from((now_ms as u32).wrapping_sub(start))))
    }

    /// Give the newly committed picture its own interval. Local frames use
    /// the timer Main_Tick armed before Logic; online frames use their
    /// existing playout deadline, even if a whole turn arrived at once.
    pub fn commit_motion_frame(
        &mut self,
        native_frame: u32,
        game_speed: u8,
        network_fps: Option<u16>,
        sequenced: bool,
        picture_interval: Duration,
        now: Instant,
        wall_ms: u64,
    ) {
        let interval = if sequenced {
            self.online
                .as_ref()
                .filter(|p| !p.catching_up)
                .map(|p| MotionInterval {
                    start: p.deadline(native_frame),
                    duration: p.span(1),
                })
        } else {
            pacing_timer(game_speed, network_fps)
                .zip(self.last_frame_start_ms)
                .and_then(|(timer, start)| {
                    let elapsed =
                        Duration::from_millis(u64::from((wall_ms as u32).wrapping_sub(start)));
                    let duration =
                        Duration::from_millis(u64::from(timer.due_ms(start).wrapping_sub(start)));
                    // An overdue local worker frame has already spent its
                    // entire interval before it can be drawn. Sample the
                    // confirmed poses while the next tick runs. Bound a
                    // stall to four clock buckets and leave admission,
                    // audio and network deadlines on their own clocks.
                    if network_fps.is_none()
                        && elapsed >= duration
                        && self.lent_frame_cost.is_some_and(|cost| cost > picture_interval)
                    {
                        return Some(MotionInterval {
                            start: now,
                            duration: elapsed.min(4 * FRAME_BUCKET),
                        });
                    }
                    Some(MotionInterval {
                        start: now.checked_sub(elapsed)?,
                        duration,
                    })
                })
        };
        // Once sampled, consecutive ticks at this speed keep their visual
        // timeline. Slow draws suppress repeats; a fluctuating cost mustn't
        // alternate between this pose and one a full tick ahead. The 90 TPS
        // preset alternates between intervals differing by one millisecond.
        self.motion_frame = interval
            .filter(|span| {
                let continuous = self.motion_frame.is_some_and(|(previous, old)| {
                    previous == native_frame
                        && old.duration.abs_diff(span.duration) <= Duration::from_millis(1)
                });
                self.debug_speed == 1
                    && !span.duration.is_zero()
                    && (continuous || span.repeat_fits(picture_interval, self.draw_work()))
            })
            .map(|span| (native_frame.wrapping_add(1), span));
    }

    pub fn motion_interval(&self, frame: u32) -> Option<MotionInterval> {
        self.motion_frame
            .filter(|(id, _)| *id == frame)
            .map(|(_, span)| span)
    }

    /// Forget the prior pacing window so the next unpaused frame runs now.
    pub fn reset_for_immediate_frame(&mut self) {
        self.last_frame_start_ms = None;
        self.motion_frame = None;
    }

    /// Suppress another automatic frame until one full pacing window passes.
    ///
    /// This is for explicit single-step/capture work. Normal match entry and
    /// modal resume use `reset_for_immediate_frame`.
    pub fn reanchor(&mut self, now_ms: u64) {
        self.last_frame_start_ms = Some(now_ms as u32);
        self.motion_frame = None;
    }

    /// How long from `now_ms` until [`Self::should_admit`] admits the next
    /// frame, zero once it is due, so the frame loop can wake for it instead
    /// of finding it late on its next [`SERVICE_WAKE`]. `None` when no timer
    /// paces the match (GameSpeed 0 never waits) or no frame has run yet.
    pub fn until_next_frame(
        &self,
        now_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
    ) -> Option<Duration> {
        let (timer, start) = pacing_timer(game_speed, network_fps).zip(self.last_frame_start_ms)?;
        // Signed: the millisecond word wraps, and a due frame reads negative.
        let left = timer.due_ms(start).wrapping_sub(now_ms as u32) as i32;
        Some(Duration::from_millis(left.max(0) as u64))
    }
}

/// The timer Main_Tick arms for the next frame: network FPS arms
/// milliseconds (`0x0055D55E`), offline GameSpeed arms 16 ms buckets
/// (`0x0055D7BC`). GameSpeed 0 never waits.
#[derive(Debug, Clone, Copy)]
enum PacingTimer {
    Buckets(u32),
    Milliseconds(u32),
    /// VERA's extra preset uses alternating 11/12 ms deadlines. A fixed
    /// 11 ms interval would run at 90.9 ticks/s instead of the requested 90.
    NinetyHz,
}

impl PacingTimer {
    /// Signed wrapping time since `start` in the timer's unit, as
    /// Main__ThrottleFrame subtracts it (`0x0055E1DB`, `0x0055E2C8`).
    fn elapsed(self, now_ms: u64, start: u32) -> i32 {
        if matches!(self, Self::Buckets(_)) {
            frame_bucket(now_ms).wrapping_sub(start >> FRAME_BUCKET_SHIFT) as i32
        } else {
            (now_ms as u32).wrapping_sub(start) as i32
        }
    }

    fn length(self, start: u32) -> u32 {
        match self {
            Self::Buckets(length) | Self::Milliseconds(length) => length,
            Self::NinetyHz => {
                let phase = u64::from(start) * 90 % 1000;
                (1000 - phase).div_ceil(90) as u32
            }
        }
    }

    fn due_ms(self, start: u32) -> u32 {
        if matches!(self, Self::Buckets(_)) {
            ((start >> FRAME_BUCKET_SHIFT).wrapping_add(self.length(start))) << FRAME_BUCKET_SHIFT
        } else {
            start.wrapping_add(self.length(start))
        }
    }

    /// Lateness, in the timer's unit, that still keeps the due time.
    fn cadence_window(self) -> u32 {
        let slack = if matches!(self, Self::Buckets(_)) {
            CADENCE_SLACK_BUCKETS
        } else {
            CADENCE_SLACK_BUCKETS << FRAME_BUCKET_SHIFT
        };
        self.length(0).max(slack)
    }

    fn length_ms(self) -> f32 {
        match self {
            Self::Buckets(length) => (length << FRAME_BUCKET_SHIFT) as f32,
            Self::Milliseconds(length) => length as f32,
            Self::NinetyHz => 1000.0 / 90.0,
        }
    }
}

fn pacing_timer(game_speed: u8, network_fps: Option<u16>) -> Option<PacingTimer> {
    if let Some(fps) = network_fps {
        return Some(if fps == 90 {
            PacingTimer::NinetyHz
        } else {
            PacingTimer::Milliseconds(network_interval_ms(fps))
        });
    }
    (game_speed != 0).then(|| {
        if game_speed == crate::sim::game_options::GAME_SPEED_90_TPS {
            PacingTimer::NinetyHz
        } else {
            PacingTimer::Buckets(u32::from(
                game_speed.clamp(MIN_TIMED_GAME_SPEED, MAX_TIMED_GAME_SPEED),
            ))
        }
    })
}

fn network_interval_ms(frames_per_second: u16) -> u32 {
    // MainTick55D499 has the explicit FPS0 fallback of33 milliseconds.
    if frames_per_second == 0 {
        33
    } else {
        1000 / u32::from(frames_per_second)
    }
}

pub const fn frame_bucket(now_ms: u64) -> u32 {
    (now_ms as u32) >> FRAME_BUCKET_SHIFT
}

/// `WallClock__Get16msBucket @ 0x006C8C40` now.
pub fn wall_clock_bucket() -> u32 {
    frame_bucket(wall_clock_ms())
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn repeat_budget_accounts_for_the_time_between_worlds() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let span = |n| MotionInterval {
            start,
            duration: ms(n),
        };
        assert!(!span(17).repeat_fits(ms(16), ms(3)));
        assert!(span(20).repeat_fits(ms(16), ms(8)));
        assert!(!span(20).repeat_fits(ms(16), ms(9)));
        assert!(span(48).repeat_fits(ms(16), ms(16)));
        assert!(!span(48).repeat_fits(ms(16), ms(17)));
        assert!(!span(64).repeat_fits(Duration::ZERO, ms(5)));
    }

    #[test]
    fn late_local_motion_starts_on_publication_and_never_reschedules_the_simulation() {
        let now = Instant::now();
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(0);
        pacer.record_frame_cost(2 * FRAME_BUCKET, true);
        assert!(pacer.should_admit(32, 1, None, false));
        pacer.commit_motion_frame(7, 1, None, false, FRAME_BUCKET, now, 32);
        let span = pacer.motion_interval(8).unwrap();
        assert_eq!(span.fraction(now + FRAME_BUCKET), 0.5);
        assert_eq!(span.fraction(now + 3 * FRAME_BUCKET), 1.0);
        assert!(pacer.motion_interval(7).is_none());
        assert_eq!(pacer.last_frame_start(32), Some(0));
        assert!(pacer.should_admit(32, 1, None, false));

        pacer.commit_motion_frame(8, 1, None, false, FRAME_BUCKET, now, 800);
        assert_eq!(pacer.motion_interval(9).unwrap().duration, 4 * FRAME_BUCKET);
        pacer.reset_for_immediate_frame();
        assert!(pacer.motion_interval(9).is_none());
    }

    #[test]
    fn on_time_local_and_network_motion_keep_their_deadlines() {
        let now = Instant::now();
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(0);
        pacer.record_frame_cost(2 * FRAME_BUCKET, true);
        pacer.commit_motion_frame(2, 2, None, false, FRAME_BUCKET, now, 8);
        assert_eq!(pacer.motion_interval(3).unwrap().fraction(now), 0.25);
        pacer.commit_motion_frame(3, 1, Some(25), false, FRAME_BUCKET, now, 80);
        assert_eq!(pacer.motion_interval(4).unwrap().fraction(now), 1.0);
        pacer.commit_motion_frame(4, 0, None, false, FRAME_BUCKET, now, 120);
        assert!(pacer.motion_interval(5).is_none());
    }

    fn pacing_input(timing: SequencedTiming, recovering: bool) -> OnlinePacingInputs {
        OnlinePacingInputs {
            timing,
            recovery: recovering.then_some(NetworkRecoveryStatus::Reconnecting),
            frame_received_at: Some(timing.received_at),
            smooth_recovery: false,
            empty_tail: false,
        }
    }

    impl LocalFramePacer {
        fn online_frame_decision(
            &mut self,
            now: Instant,
            next_frame: u32,
            frontier: u32,
            receipt: SequencedTiming,
            resuming: bool,
            recovering: bool,
        ) -> OnlineFrameDecision {
            self.online_input_decision(
                now,
                next_frame,
                frontier,
                pacing_input(receipt, recovering),
                resuming,
            )
        }
    }

    fn push_receipt(at: Instant, frame: u32) -> SequencedTiming {
        SequencedTiming {
            frame,
            received_at: at,
            frames_per_second: 45,
            clock_epoch: 0,
            turn_frames: crate::net::live_commands::turn_frames(45),
        }
    }

    #[test]
    fn only_a_single_turn_closing_an_observed_stall_wakes_the_idle_loop() {
        let start = Instant::now();
        let initial = push_receipt(start, 3);
        let at = start + Duration::from_millis(70);
        let next = push_receipt(at + Duration::from_millis(40), 6);
        let mut pacer = LocalFramePacer::new();
        pacer.online_frame_decision(start, 1, 3, initial, false, false);
        assert!(!pacer.closes_frame_stall(4, 6, next));
        assert_eq!(
            pacer.online_frame_decision(at, 4, 3, initial, false, false),
            OnlineFrameDecision::WaitingForCanonical
        );
        assert!(!pacer.closes_frame_stall(4, 3, next));
        assert!(!pacer.closes_frame_stall(5, 6, next));
        assert!(!pacer.closes_frame_stall(4, 9, push_receipt(next.received_at, 9)));
        assert!(!pacer.closes_frame_stall(4, 6, push_receipt(at, 6)));
        assert!(!pacer.closes_frame_stall(
            4,
            6,
            SequencedTiming {
                clock_epoch: 1,
                ..next
            }
        ));
        pacer.record_frame_cost(SERVICE_WAKE, false);
        assert!(!pacer.closes_frame_stall(4, 6, next));
        pacer.record_frame_cost(Duration::from_millis(1), false);
        assert!(pacer.closes_frame_stall(4, 6, next));
        assert_eq!(pacer.online_pacing_status().unwrap().blocked_micros, 0);
        let mut input = pacing_input(next, false);
        input.smooth_recovery = true;
        assert!(pacer.admits_online_frame(next.received_at, 4, 6, Some(input), false));
        assert_eq!(pacer.online_pacing_status().unwrap().blocked_micros, 40_000);
        assert!(!pacer.closes_frame_stall(4, 6, next));
        assert_eq!(
            pacer.online.as_ref().unwrap().last_stall,
            Some(next.received_at)
        );
    }

    #[test]
    fn recovery_tapers_only_the_last_tick_and_expires() {
        let start = Instant::now();
        let receipt = push_receipt(start, 3);
        let mut online = OnlinePacer::new(receipt, start);
        online.last_stall = Some(start);
        online.reserve = Duration::from_millis(23);
        let second = Duration::from_secs(1);
        online.observe(receipt, start + second, false);
        assert_eq!(online.reserve, Duration::from_millis(22));
        online.observe(receipt, start + second * 2, false);
        assert_eq!(online.reserve, Duration::from_micros(21_500));
        online.decay_at = start + second * 59;
        online.observe(receipt, start + second * 60, false);
        assert_eq!(online.reserve, Duration::from_micros(20_500));
        online.reset_clock(receipt, start + second * 61);
        assert!(online.last_stall.is_none());
    }

    #[test]
    fn only_a_stable_late_turn_spaces_its_empty_tail_and_keeps_one_deadline() {
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let turn = Duration::from_nanos(3 * 1_000_000_000 / 45);
        let tick = Duration::from_nanos(1_000_000_000 / 45);
        let mut input = pacing_input(push_receipt(start, 3), false);
        input.smooth_recovery = true;
        assert!(pacer.admits_online_frame(start, 1, 3, Some(input), false));
        for n in 1..=4 {
            let at = start + turn * n + Duration::from_millis(100);
            let end = 3 + n * 3;
            input.timing = push_receipt(at, end);
            input.frame_received_at = Some(at);
            input.empty_tail = false;
            assert!(pacer.admits_online_frame(at, end - 2, end, Some(input), false));
            assert_eq!(pacer.may_space_empty_tail(), n >= 3);
            input.empty_tail = pacer.may_space_empty_tail();
            if n < 4 {
                assert!(pacer.admits_online_frame(at, end - 1, end, Some(input), false));
            }
        }
        let at = input.timing.received_at;
        let original = pacer.online.as_ref().unwrap().deadline(14);
        assert_eq!(pacer.online.as_ref().unwrap().regular_late_turns, 3);
        assert!(!pacer.online_input_due(at, 14, 15, input));
        assert!(pacer.online_input_due(
            at,
            14,
            15,
            OnlinePacingInputs {
                empty_tail: false,
                ..input
            }
        ));
        assert!(pacer.online_input_due(
            at,
            14,
            15,
            OnlinePacingInputs {
                smooth_recovery: false,
                ..input
            }
        ));
        assert!(!pacer.admits_online_frame(at, 14, 15, Some(input), false));
        let due = original + tick;
        assert!(due > at && due < at + tick);
        assert!(pacer.admits_online_frame(due, 14, 15, Some(input), false));
        assert_eq!(pacer.online.as_ref().unwrap().deadline(14), due);
        let newer = push_receipt(due + Duration::from_millis(1), 18);
        input.timing = newer;
        assert!(pacer.admits_online_frame(newer.received_at, 15, 18, Some(input), false));
        assert_eq!(pacer.online.as_ref().unwrap().regular_late_turns, 0);
        assert!(!pacer.may_space_empty_tail());
    }

    #[test]
    fn idle_wake_uses_the_buffered_deadline_without_admitting_a_frame() {
        let start = Instant::now();
        let receipt = push_receipt(start, 3);
        let mut pacer = LocalFramePacer::new();
        assert_eq!(pacer.buffered_frame_wake(start, 2, 3, receipt), None);
        assert!(
            pacer
                .online_frame_decision(start, 1, 3, receipt, false, false)
                .admits()
        );
        let due = start + Duration::from_nanos(1_000_000_000 / 45);
        let now = due - Duration::from_millis(3);
        assert_eq!(pacer.buffered_frame_wake(now, 2, 3, receipt), Some(due));
        assert_eq!(pacer.buffered_frame_wake(due, 2, 3, receipt), None);
        assert_eq!(pacer.buffered_frame_wake(now, 0, 3, receipt), None);
        assert_eq!(pacer.buffered_frame_wake(now, 3, 3, receipt), None);
        assert_eq!(pacer.buffered_frame_wake(now, 4, 3, receipt), None);
        assert_eq!(
            pacer.online_frame_decision(now, 2, 3, receipt, false, false),
            OnlineFrameDecision::HoldUntil(due)
        );
        assert_eq!(
            pacer.online_frame_decision(due, 2, 3, receipt, false, false),
            OnlineFrameDecision::Run
        );
        assert_eq!(pacer.online_pacing_status().unwrap().underruns, 0);
    }

    #[test]
    fn fresh_command_wake_previews_the_turn_without_changing_the_clock() {
        let start = Instant::now();
        let initial = push_receipt(start, 3);
        let mut pacer = LocalFramePacer::new();
        pacer.online_frame_decision(start, 1, 3, initial, false, false);
        let turn = Duration::from_nanos(3 * 1_000_000_000 / 45);
        let due = start + turn;
        let fresh = push_receipt(due, 6);
        assert_eq!(pacer.buffered_frame_wake(due, 4, 6, fresh), Some(due));
        // A later wake on the same event still needs just one admission.
        let later = due + Duration::from_millis(2);
        assert_eq!(pacer.buffered_frame_wake(later, 4, 6, fresh), Some(later));
        assert_eq!(pacer.online.as_ref().unwrap().receipt.frame, 3);
        assert_eq!(pacer.online_pacing_status().unwrap().underruns, 0);
        assert_eq!(
            pacer.online_frame_decision(later, 4, 6, fresh, false, false),
            OnlineFrameDecision::Run
        );
        assert_eq!(pacer.buffered_frame_wake(later, 4, 6, fresh), None);
        assert_eq!(pacer.buffered_frame_wake(later, 4, 6, initial), None);
    }

    #[test]
    fn fresh_command_wake_honours_the_reserve_and_rejects_a_new_spike() {
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        pacer.online_frame_decision(start, 1, 3, push_receipt(start, 3), false, false);
        let at = start + Duration::from_nanos(3 * 1_000_000_000 / 45);
        let reserve = Duration::from_millis(5);
        pacer.online.as_mut().unwrap().reserve = reserve;
        let next = push_receipt(at, 6);
        assert_eq!(
            pacer.buffered_frame_wake(at, 4, 6, next),
            Some(at + reserve)
        );
        let late = at + Duration::from_millis(30);
        assert_eq!(
            pacer.buffered_frame_wake(late, 4, 6, push_receipt(late, 6)),
            None
        );
        assert_eq!(pacer.online.as_ref().unwrap().reserve, reserve);
        assert_eq!(pacer.online.as_ref().unwrap().receipt.frame, 3);
        assert_eq!(
            pacer.online_frame_decision(at, 4, 6, next, false, false),
            OnlineFrameDecision::HoldUntil(at + reserve)
        );
    }

    #[test]
    fn a_large_reserve_keeps_the_timed_wake_but_disables_receipt_previews() {
        let start = Instant::now();
        let receipt = push_receipt(start, 3);
        let mut pacer = LocalFramePacer::new();
        pacer.online_frame_decision(start, 1, 3, receipt, false, false);
        let at = start + Duration::from_nanos(3 * 1_000_000_000 / 45);
        let next = push_receipt(at, 6);
        let reserve = SERVICE_WAKE + Duration::from_micros(1);
        pacer.online.as_mut().unwrap().reserve = reserve;
        assert_eq!(pacer.buffered_frame_wake(at, 4, 6, next), None);
        let due = at + reserve;
        assert_eq!(
            pacer.online_frame_decision(at, 4, 6, next, false, false),
            OnlineFrameDecision::HoldUntil(due)
        );
        assert_eq!(pacer.buffered_frame_wake(at, 4, 6, next), Some(due));
        assert_eq!(pacer.buffered_frame_wake(due, 4, 6, next), None);
        assert_eq!(pacer.online.as_ref().unwrap().reserve, reserve);
    }

    #[test]
    fn held_clock_anchor_can_wake_only_after_another_turn_is_buffered() {
        let start = Instant::now();
        let initial = push_receipt(start, 3);
        let mut pacer = LocalFramePacer::new();
        pacer.online_frame_decision(start, 1, 3, initial, false, false);
        let turn = Duration::from_nanos(3 * 1_000_000_000 / 45);
        pacer.online.as_mut().unwrap().reserve = turn;
        assert!(!pacer.has_buffered_clock_anchor(3));
        assert_eq!(pacer.buffered_frame_wake(start, 3, 3, initial), None);
        let at = start + turn;
        let next = push_receipt(at, 6);
        let due = at + Duration::from_nanos(2 * 1_000_000_000 / 45);
        assert_eq!(
            pacer.online_frame_decision(at, 3, 6, next, false, false),
            OnlineFrameDecision::HoldUntil(due)
        );
        assert!(pacer.has_buffered_clock_anchor(3));
        assert!(!pacer.has_buffered_clock_anchor(4));
        assert_eq!(pacer.buffered_frame_wake(at, 3, 6, next), Some(due));
        assert_eq!(pacer.buffered_frame_wake(due, 3, 6, next), None);
    }

    #[test]
    fn idle_wake_defers_clock_changes_recovery_and_busy_clients() {
        let start = Instant::now();
        let receipt = push_receipt(start, 3);
        let mut pacer = LocalFramePacer::new();
        pacer.online_frame_decision(start, 1, 3, receipt, false, false);
        let mut changed = receipt;
        changed.clock_epoch += 1;
        assert_eq!(pacer.buffered_frame_wake(start, 2, 3, changed), None);
        assert_eq!(
            pacer.buffered_frame_wake(start, 2, 6, push_receipt(start, 6)),
            None
        );
        pacer.record_frame_cost(SERVICE_WAKE, false);
        assert_eq!(pacer.buffered_frame_wake(start, 2, 3, receipt), None);
        pacer.record_frame_cost(Duration::from_millis(1), false);
        pacer.online.as_mut().unwrap().catching_up = true;
        assert_eq!(pacer.buffered_frame_wake(start, 2, 3, receipt), None);
    }

    #[test]
    fn confirmed_resume_reanchors_once_without_pause_debt_or_losing_jitter_reserve() {
        let start = Instant::now();
        let tick = Duration::from_nanos(1_000_000_000 / 45);
        let mut pacer = LocalFramePacer::new();
        pacer.online_frame_decision(start, 1, 1, push_receipt(start, 1), false, false);
        let late = push_receipt(start + tick + Duration::from_millis(15), 2);
        pacer.online_frame_decision(late.received_at, 2, 2, late, false, false);
        let resumed_at = start + Duration::from_secs(30);
        let resumed = SequencedTiming {
            clock_epoch: 1,
            ..push_receipt(resumed_at, 2)
        };
        // A frame, the reserve and the 45 Hz turn's two more frames.
        let due = resumed_at + tick * 3 + Duration::from_millis(15);
        assert!(!pacer.online_input_due(resumed_at, 3, 3, pacing_input(resumed, false)));
        for _ in 0..2 {
            assert_eq!(
                pacer.online_frame_decision(resumed_at, 3, 3, resumed, false, false),
                OnlineFrameDecision::HoldUntil(due)
            );
        }
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 15_000);
        assert_eq!(
            pacer.online_frame_decision(due, 3, 3, resumed, false, false),
            OnlineFrameDecision::Run
        );
        assert_eq!(pacer.online.as_ref().unwrap().origin_at, resumed_at);
    }

    #[test]
    fn pushed_recovery_preserves_canonical_gaps_and_transaction_resume_then_resets() {
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let first = push_receipt(start, 1);
        pacer.online_frame_decision(start, 1, 1, first, false, false);
        let bulk = push_receipt(start + Duration::from_nanos(19 * 1_000_000_000 / 45), 20);
        for next in 2..20 {
            assert_eq!(
                pacer.online_frame_decision(bulk.received_at, next, 20, bulk, false, true),
                OnlineFrameDecision::CatchUp
            );
        }
        // Catch-up admits frame 19 before its deadline; only frames past
        // their deadlines hold the draw.
        assert!(pacer.online_input_due(bulk.received_at, 18, 20, pacing_input(bulk, true)));
        assert!(!pacer.online_input_due(bulk.received_at, 19, 20, pacing_input(bulk, true)));
        let delayed_service = bulk.received_at + Duration::from_millis(80);
        assert_eq!(
            pacer.online_frame_decision(delayed_service, 20, 20, bulk, false, false),
            OnlineFrameDecision::Run
        );
        assert!(!pacer.online_pacing_status().unwrap().catching_up);
        assert_eq!(pacer.online.as_ref().unwrap().origin_at, bulk.received_at);
        assert_eq!(
            pacer.online_frame_decision(delayed_service, 20, 20, bulk, false, false),
            OnlineFrameDecision::Run
        );
        assert_eq!(pacer.online.as_ref().unwrap().origin_at, bulk.received_at);
        assert_eq!(
            pacer.online_frame_decision(bulk.received_at, 21, 20, bulk, true, false),
            OnlineFrameDecision::WaitingForCanonical
        );
        assert_eq!(
            pacer.online_frame_decision(bulk.received_at, 21, 21, bulk, true, false),
            OnlineFrameDecision::Run,
            "a retained transaction must ignore a future playout deadline"
        );
        assert_eq!(
            pacer.online_frame_decision(bulk.received_at, 0, 0, bulk, false, false),
            OnlineFrameDecision::Run
        );
        pacer.reset_for_new_world();
        assert!(pacer.online_pacing_status().is_none());
        let restart = push_receipt(bulk.received_at + Duration::from_secs(10), 1);
        // A fresh schedule plays a turn's span behind its first receipt.
        assert_eq!(
            pacer.online_frame_decision(restart.received_at, 1, 1, restart, false, false),
            OnlineFrameDecision::HoldUntil(
                restart.received_at + Duration::from_nanos(2 * 1_000_000_000 / 45)
            )
        );
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 0);
    }

    #[test]
    fn jitter_reserve_absorbs_turn_scale_jitter_without_adding_clean_link_delay() {
        let start = Instant::now();
        let turn = Duration::from_nanos(3 * 1_000_000_000 / 45);
        let mut pacer = LocalFramePacer::new();

        // Clean on-time delivery keeps reserve at zero.
        pacer.online_frame_decision(start, 1, 3, push_receipt(start, 3), false, false);
        let clean = push_receipt(start + turn, 6);
        pacer.online_frame_decision(clean.received_at, 4, 6, clean, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 0);

        // 45 ms jitter on a lossy/jittery link is learned past the old 20 ms cap.
        let jittered = push_receipt(start + turn * 2 + Duration::from_millis(45), 9);
        pacer.online_frame_decision(jittered.received_at, 7, 9, jittered, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 45_000);

        // Extreme spikes still bound at one turn (~66.7 ms at 45 Hz) / 80 ms.
        let huge = push_receipt(start + turn * 3 + Duration::from_millis(120), 12);
        pacer.online_frame_decision(huge.received_at, 10, 12, huge, false, false);
        assert_eq!(
            pacer.online_pacing_status().unwrap().reserve_micros,
            turn.as_micros() as u32
        );
    }

    #[test]
    fn multi_turn_playout_with_learned_reserve_does_not_oscillate_or_catch_up() {
        for fps in [30u16, 45, 60, 90] {
            let turn_frames = crate::net::live_commands::turn_frames(fps);
            let turn_span =
                Duration::from_nanos(u64::from(turn_frames) * 1_000_000_000 / u64::from(fps));
            let receipt_at = |at: Instant, frame: u32| SequencedTiming {
                frame,
                received_at: at,
                frames_per_second: fps,
                clock_epoch: 0,
                turn_frames,
            };

            let start = Instant::now();
            let mut pacer = LocalFramePacer::new();
            let mut next_frame = 1u32;
            let mut frontier = turn_frames;
            let mut latest = receipt_at(start, frontier);

            // Simulate 12 consecutive turns: Turn 2 arrives 50 ms late (learning
            // reserve > 1 frame at every rate), Turn 5 drops and arrives together
            // with Turn 6 as a single-turn piggyback repair, and all other turns
            // arrive on schedule.
            let mut arrivals = Vec::new();
            for turn_idx in 1..12u32 {
                let frame_end = (turn_idx + 1) * turn_frames;
                let nominal = start + turn_span * turn_idx;
                let arrived = match turn_idx {
                    1 => nominal + Duration::from_millis(50),
                    4 => continue, // dropped turn, repaired by turn 5 piggyback
                    _ => nominal,
                };
                arrivals.push((arrived, frame_end));
            }

            let mut arrival_idx = 0usize;
            let mut now = start;
            let end_time = start + turn_span * 13;
            while now <= end_time {
                while arrival_idx < arrivals.len() && arrivals[arrival_idx].0 <= now {
                    let (at, frame_end) = arrivals[arrival_idx];
                    frontier = frame_end;
                    latest = receipt_at(at, frame_end);
                    arrival_idx += 1;
                }
                loop {
                    match pacer.online_frame_decision(now, next_frame, frontier, latest, false, false)
                    {
                        OnlineFrameDecision::Run => {
                            next_frame += 1;
                        }
                        OnlineFrameDecision::CatchUp => {
                            panic!(
                                "fps={fps} turn={turn_frames} frame={next_frame} frontier={frontier} \
                                 reserve={}us triggered spurious CatchUp oscillation",
                                pacer.online_pacing_status().unwrap().reserve_micros
                            );
                        }
                        OnlineFrameDecision::HoldUntil(_)
                        | OnlineFrameDecision::WaitingForCanonical => break,
                    }
                }
                now += Duration::from_millis(2);
            }
            assert!(
                next_frame > frontier,
                "fps={fps}: expected all frames played smoothly (next={next_frame}, frontier={frontier})"
            );
            assert!(
                pacer.online_pacing_status().unwrap().reserve_micros >= 35_000,
                "fps={fps}: test must actually exercise reserve > 1 frame"
            );
        }
    }

    #[test]
    fn fast_client_clock_drift_tracks_origin_without_accumulating_underruns() {
        let fps = 60u16;
        let turn_frames = crate::net::live_commands::turn_frames(fps);
        let receipt_at = |at: Instant, frame: u32| SequencedTiming {
            frame,
            received_at: at,
            frames_per_second: fps,
            clock_epoch: 0,
            turn_frames,
        };
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let mut next_frame = 1u32;
        let mut frontier = turn_frames;
        let mut latest = receipt_at(start, frontier);
        pacer.online_frame_decision(start, next_frame, frontier, latest, false, false);

        // Simulate 45 minutes (40,500 turns at 60 Hz) with a +60 ppm faster
        // client monotonic clock (~162 ms cumulative skew, >2x max_reserve).
        let turns = 45 * 60 * 15u32;
        let mut now = start;
        let mut next_turn_idx = 1u32;
        let turn_arrival = |turn_idx: u32| -> Instant {
            let nominal_ns = u64::from(turn_idx * turn_frames) * 1_000_000_000 / u64::from(fps);
            let skewed_ns = nominal_ns + nominal_ns * 60 / 1_000_000;
            start + Duration::from_nanos(skewed_ns)
        };
        let end_time = turn_arrival(turns) + Duration::from_millis(100);
        while now <= end_time {
            while next_turn_idx <= turns && turn_arrival(next_turn_idx) <= now {
                let at = turn_arrival(next_turn_idx);
                frontier = (next_turn_idx + 1) * turn_frames;
                latest = receipt_at(at, frontier);
                next_turn_idx += 1;
            }
            loop {
                match pacer.online_frame_decision(now, next_frame, frontier, latest, false, false) {
                    OnlineFrameDecision::Run => next_frame += 1,
                    OnlineFrameDecision::CatchUp => {
                        panic!("clock drift triggered spurious CatchUp at frame {next_frame}");
                    }
                    OnlineFrameDecision::HoldUntil(_)
                    | OnlineFrameDecision::WaitingForCanonical => break,
                }
            }
            now += Duration::from_millis(16);
        }

        assert!(next_frame > frontier);
        let status = pacer.online_pacing_status().unwrap();
        // Each 60 Hz turn drifts only ~4 µs at +60 ppm, so an occasional 16 ms
        // poll can land inside that 4 µs window before the next turn arrives.
        // Total wait stays sub-millisecond over 45 minutes instead of hundreds
        // of seconds.
        assert!(status.underruns <= 25, "status={status:?}");
        assert!(status.underrun_wait_micros < 1_000, "status={status:?}");
        assert!(status.max_underrun_wait_micros <= 100, "status={status:?}");
        assert!(
            status.reserve_micros <= 1_000,
            "reserve should stay near zero while origin tracks drift: {status:?}"
        );
        let origin_shift = pacer
            .online
            .as_ref()
            .unwrap()
            .origin_at
            .saturating_duration_since(start);
        assert!(
            origin_shift >= Duration::from_millis(160)
                && origin_shift <= Duration::from_millis(163),
            "origin should track ~162 ms clock skew, got {origin_shift:?}"
        );
    }

    #[test]
    fn standing_route_latency_shift_absorbs_into_origin_and_returns_reserve_to_zero() {
        let fps = 45u16;
        let turn_frames = crate::net::live_commands::turn_frames(fps);
        let receipt_at = |at: Instant, frame: u32| SequencedTiming {
            frame,
            received_at: at,
            frames_per_second: fps,
            clock_epoch: 0,
            turn_frames,
        };
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let mut next_frame = 1u32;
        let mut frontier = turn_frames;
        let mut latest = receipt_at(start, frontier);
        pacer.online_frame_decision(start, next_frame, frontier, latest, false, false);

        // 0..4s: baseline (+0 ms)
        // 4..18s: standing +35 ms route shift (< max_reserve)
        // 18..32s: standing +155 ms route shift (+120 ms jump, > max_reserve)
        // 32..36s: route recovers back to +35 ms (-120 ms improvement)
        let turns = 36 * 15u32;
        let turn_arrival = |turn_idx: u32| -> Instant {
            let nominal_ns = u64::from(turn_idx * turn_frames) * 1_000_000_000 / u64::from(fps);
            let extra_ms = if turn_idx < 4 * 15 {
                0
            } else if turn_idx < 18 * 15 {
                35
            } else if turn_idx < 32 * 15 {
                155
            } else {
                35
            };
            start + Duration::from_nanos(nominal_ns) + Duration::from_millis(extra_ms)
        };

        let mut next_turn_idx = 1u32;
        let mut now = start;
        let mut checked_35 = false;
        let mut checked_155 = false;
        let mut underruns_after_155_settle = None;
        let end_time = turn_arrival(turns) + Duration::from_millis(120);
        while now <= end_time {
            while next_turn_idx <= turns && turn_arrival(next_turn_idx) <= now {
                let at = turn_arrival(next_turn_idx);
                frontier = (next_turn_idx + 1) * turn_frames;
                latest = receipt_at(at, frontier);
                next_turn_idx += 1;
            }
            loop {
                match pacer.online_frame_decision(now, next_frame, frontier, latest, false, false) {
                    OnlineFrameDecision::Run | OnlineFrameDecision::CatchUp => next_frame += 1,
                    OnlineFrameDecision::HoldUntil(_)
                    | OnlineFrameDecision::WaitingForCanonical => break,
                }
            }
            let elapsed = now.saturating_duration_since(start);
            if !checked_35 && elapsed >= Duration::from_secs(16) {
                checked_35 = true;
                let status = pacer.online_pacing_status().unwrap();
                let origin_shift = pacer
                    .online
                    .as_ref()
                    .unwrap()
                    .origin_at
                    .saturating_duration_since(start);
                // Shifts within max_reserve() advance gradually (~1 ms per 4 s)
                // so temporary congestion stays in reserve without snap-back
                // hitching, while origin + reserve stays locked at 35 ms.
                assert!(
                    origin_shift >= Duration::from_millis(2)
                        && origin_shift <= Duration::from_millis(4),
                    "+35 ms shift should creep gradually: origin_shift={origin_shift:?}"
                );
                let total_ms = origin_shift.as_micros() + u128::from(status.reserve_micros);
                assert!(
                    (34_000..=36_000).contains(&total_ms),
                    "origin + reserve must continuously cover +35 ms: shift={origin_shift:?} status={status:?}"
                );
            }
            if !checked_155 && elapsed >= Duration::from_secs(28) {
                checked_155 = true;
                let status = pacer.online_pacing_status().unwrap();
                let origin_shift = pacer
                    .online
                    .as_ref()
                    .unwrap()
                    .origin_at
                    .saturating_duration_since(start);
                assert!(
                    origin_shift >= Duration::from_millis(88),
                    "+155 ms shift (> max_reserve) must immediately rescue excess into origin: {origin_shift:?}"
                );
                underruns_after_155_settle = Some(status.underruns);
            }
            if let Some(before) = underruns_after_155_settle
                && elapsed >= Duration::from_secs(31)
                && elapsed < Duration::from_secs(32)
            {
                assert_eq!(
                    pacer.online_pacing_status().unwrap().underruns,
                    before,
                    "no further underruns once +155 ms excess is rescued into origin"
                );
            }
            now += Duration::from_millis(10);
        }
        assert!(checked_35 && checked_155);
        // After the route drops back from +155 ms to +35 ms, origin snaps back promptly.
        let final_origin_shift = pacer
            .online
            .as_ref()
            .unwrap()
            .scheduled(latest.frame)
            .saturating_duration_since(
                start
                    + Duration::from_nanos(
                        u64::from(latest.frame - turn_frames) * 1_000_000_000 / u64::from(fps),
                    ),
            );
        assert_eq!(final_origin_shift, Duration::from_millis(35));
    }

    #[test]
    fn steady_link_jitter_does_not_sawtooth_decay_into_repeated_underruns() {
        let fps = 60u16;
        let turn_frames = crate::net::live_commands::turn_frames(fps);
        let receipt_at = |at: Instant, frame: u32| SequencedTiming {
            frame,
            received_at: at,
            frames_per_second: fps,
            clock_epoch: 0,
            turn_frames,
        };
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let mut next_frame = 1u32;
        let mut frontier = turn_frames;
        let mut latest = receipt_at(start, frontier);
        pacer.online_frame_decision(start, next_frame, frontier, latest, false, false);

        // 0..30s: repeating 0..3 ms jitter every 6 turns; 30..40s: clean 0 ms.
        let pattern_ms = [0u64, 2, 1, 3, 0, 2];
        let turns = 40 * 15u32;
        let turn_arrival = |turn_idx: u32| -> Instant {
            let nominal_ns = u64::from(turn_idx * turn_frames) * 1_000_000_000 / u64::from(fps);
            let jitter_ms = if turn_idx < 30 * 15 {
                pattern_ms[(turn_idx as usize) % pattern_ms.len()]
            } else {
                0
            };
            start + Duration::from_nanos(nominal_ns) + Duration::from_millis(jitter_ms)
        };

        let mut next_turn_idx = 1u32;
        let mut now = start;
        let mut underruns_at_2s = None;
        let mut reserve_at_29s = None;
        let end_time = turn_arrival(turns) + Duration::from_millis(100);
        while now <= end_time {
            while next_turn_idx <= turns && turn_arrival(next_turn_idx) <= now {
                let at = turn_arrival(next_turn_idx);
                frontier = (next_turn_idx + 1) * turn_frames;
                latest = receipt_at(at, frontier);
                next_turn_idx += 1;
            }
            loop {
                match pacer.online_frame_decision(now, next_frame, frontier, latest, false, false) {
                    OnlineFrameDecision::Run => next_frame += 1,
                    OnlineFrameDecision::CatchUp => {
                        panic!("steady 3 ms jitter triggered spurious CatchUp");
                    }
                    OnlineFrameDecision::HoldUntil(_)
                    | OnlineFrameDecision::WaitingForCanonical => break,
                }
            }
            let elapsed = now.saturating_duration_since(start);
            if underruns_at_2s.is_none() && elapsed >= Duration::from_secs(2) {
                underruns_at_2s = Some(pacer.online_pacing_status().unwrap().underruns);
            }
            if reserve_at_29s.is_none() && elapsed >= Duration::from_secs(29) {
                let status = pacer.online_pacing_status().unwrap();
                assert_eq!(
                    status.underruns,
                    underruns_at_2s.unwrap(),
                    "reserve must hold active 3 ms jitter floor without sawtooth underruns"
                );
                reserve_at_29s = Some(status.reserve_micros);
            }
            now += Duration::from_millis(4);
        }
        assert_eq!(reserve_at_29s, Some(3_000));
        assert_eq!(
            pacer.online_pacing_status().unwrap().reserve_micros,
            0,
            "reserve must decay back to zero once jitter stops"
        );
    }

    #[test]
    fn observed_blocking_excludes_overdue_time_repeats_recovery_and_clock_resets() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let receipt = |frame, ms, clock_epoch| SequencedTiming {
            frame,
            received_at: at(ms),
            frames_per_second: 60,
            clock_epoch,
            turn_frames: 4,
        };
        let mut pacer = LocalFramePacer::new();
        let first = receipt(4, 0, 0);
        pacer.online_frame_decision(start, 1, 4, first, false, false);
        for ms in [250, 260] {
            assert_eq!(
                pacer.online_frame_decision(at(ms), 5, 4, first, false, false),
                OnlineFrameDecision::WaitingForCanonical
            );
        }
        let next = receipt(8, 280, 0);
        let input = |timing, recovery, frame_received_at| {
            Some(OnlinePacingInputs {
                timing,
                recovery,
                frame_received_at,
                smooth_recovery: false,
                empty_tail: false,
            })
        };
        pacer.admits_online_frame(at(310), 5, 8, input(next, None, Some(at(280))), false);
        let status = pacer.online_pacing_status().unwrap();
        assert_eq!(status.blocked_micros, 30_000);
        assert!(status.underrun_wait_micros > status.blocked_micros);
        // Re-anchor, then interrupt a wait with a second epoch change.
        let resumed = receipt(8, 320, 1);
        pacer.admits_online_frame(at(500), 9, 8, input(resumed, None, None), false);
        let shifted = receipt(12, 900, 2);
        pacer.admits_online_frame(at(900), 9, 12, input(shifted, None, Some(at(900))), false);
        pacer.admits_online_frame(at(1100), 13, 12, input(shifted, None, None), false);
        pacer.admits_online_frame(
            at(1110),
            13,
            12,
            input(shifted, Some(NetworkRecoveryStatus::Reconnecting), None),
            false,
        );
        pacer.admits_online_frame(
            at(1250),
            13,
            16,
            input(receipt(16, 1240, 2), None, Some(at(1240))),
            false,
        );
        assert_eq!(pacer.online_pacing_status().unwrap().blocked_micros, 30_000);
    }

    #[test]
    fn catch_up_after_a_multi_turn_drain_counts_only_the_first_delayed_frame() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let input = |frame, ms, recovery, first| {
            Some(OnlinePacingInputs {
                timing: SequencedTiming {
                    frame,
                    received_at: at(ms),
                    frames_per_second: 60,
                    clock_epoch: 0,
                    turn_frames: 4,
                },
                recovery,
                frame_received_at: first,
                smooth_recovery: false,
                empty_tail: false,
            })
        };
        let mut pacer = LocalFramePacer::new();
        pacer.admits_online_frame(start, 1, 4, input(4, 0, None, Some(start)), false);
        assert!(!pacer.admits_online_frame(at(100), 5, 4, input(4, 0, None, None), false));
        let backlog = Some(NetworkRecoveryStatus::CatchingUp { frames: 36 });
        assert!(!pacer.admits_online_frame(at(600), 5, 4, input(4, 0, backlog, None), false));
        let burst = input(40, 770, backlog, Some(at(700)));
        assert!(pacer.admits_online_frame(at(780), 5, 40, burst, false));
        pacer.admits_online_frame(at(782), 6, 40, burst, false);
        assert_eq!(
            pacer.online_pacing_status().unwrap().blocked_micros,
            600_000
        );
    }

    #[test]
    fn underrun_recovery_learns_total_lateness_without_stalling_or_double_counting() {
        let fps = 60u16;
        let turn_frames = crate::net::live_commands::turn_frames(fps);
        let turn_span =
            Duration::from_nanos(u64::from(turn_frames) * 1_000_000_000 / u64::from(fps));
        let receipt_at = |at: Instant, frame: u32| SequencedTiming {
            frame,
            received_at: at,
            frames_per_second: fps,
            clock_epoch: 0,
            turn_frames,
        };

        // Case A: Dropped turn repaired on time by the next turn while reserve
        // is already > half a turn (35 ms vs 66.7 ms turn). `observe` sees zero
        // inter-receipt jitter and zero lateness for frame 16; underrun recovery
        // must learn the full 1-turn requirement instead of stalling on wait (31.7 ms).
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let r1 = receipt_at(start, 4);
        pacer.online_frame_decision(start, 1, 4, r1, false, false);
        // Learn 35 ms reserve from turn 2, then return on-time at turn 3.
        let r2 = receipt_at(start + turn_span + Duration::from_millis(35), 8);
        pacer.online_frame_decision(r2.received_at, 5, 8, r2, false, false);
        let r3 = receipt_at(start + turn_span * 2, 12);
        pacer.online_frame_decision(r3.received_at, 9, 12, r3, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 35_000);

        // Turn 4 (frames 13..=16) is dropped; frame 13 underruns after 3*turn + 35ms.
        let underrun_at = start + turn_span * 3 + Duration::from_millis(36);
        assert_eq!(
            pacer.online_frame_decision(underrun_at, 13, 12, r3, false, false),
            OnlineFrameDecision::WaitingForCanonical
        );
        // Turn 5 (frames 17..=20) repairs turn 4 on schedule at 4*turn (~31.7ms wait < 35ms reserve).
        let r5 = receipt_at(start + turn_span * 4, 20);
        pacer.online_frame_decision(r5.received_at, 13, 20, r5, false, false);
        assert_eq!(
            pacer.online_pacing_status().unwrap().reserve_micros,
            turn_span.as_micros() as u32,
            "underrun recovery must learn total base-deadline lateness, not excess wait"
        );

        // Case B: No double-counting when observe() already learns the spike.
        let mut pacer2 = LocalFramePacer::new();
        let a1 = receipt_at(start, 4);
        pacer2.online_frame_decision(start, 1, 4, a1, false, false);
        let a2 = receipt_at(start + turn_span + Duration::from_millis(10), 8);
        pacer2.online_frame_decision(a2.received_at, 5, 8, a2, false, false);
        let a3 = receipt_at(start + turn_span * 2, 12);
        pacer2.online_frame_decision(a3.received_at, 9, 12, a3, false, false);
        assert_eq!(
            pacer2.online_pacing_status().unwrap().reserve_micros,
            10_000
        );
        let underrun2_at = start + turn_span * 3 + Duration::from_millis(12);
        assert_eq!(
            pacer2.online_frame_decision(underrun2_at, 13, 12, a3, false, false),
            OnlineFrameDecision::WaitingForCanonical
        );
        let a4 = receipt_at(start + turn_span * 3 + Duration::from_millis(25), 16);
        pacer2.online_frame_decision(a4.received_at, 13, 16, a4, false, false);
        assert_eq!(
            pacer2.online_pacing_status().unwrap().reserve_micros,
            25_000,
            "must learn exact 25 ms requirement without double-counting to 40 ms"
        );
    }

    #[test]
    fn stall_or_transient_spikes_do_not_advance_origin() {
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let r0 = push_receipt(start, 3);
        pacer.online_frame_decision(start, 1, 3, r0, false, false);

        // A 5-second packet stall followed by 35 post-stall receipts (>= min
        // receipts, spanning ~2.3 s < ORIGIN_DRIFT_WINDOW) must not shift
        // origin_at forward (prior silence must not count toward window span).
        for idx in 1..=35u32 {
            let nominal = Duration::from_nanos(u64::from(idx * 3) * 1_000_000_000 / 45);
            let stall = push_receipt(start + nominal + Duration::from_secs(5), (idx + 1) * 3);
            pacer.online_frame_decision(
                stall.received_at,
                idx * 3 + 1,
                stall.frame,
                stall,
                false,
                false,
            );
        }
        assert_eq!(
            pacer.online.as_ref().unwrap().origin_at,
            start,
            "post-stall burst spanning < ORIGIN_DRIFT_WINDOW must not move origin"
        );

        // A mid-window 4.5-second stall with 25 pre-stall and 10 post-stall
        // receipts (35 total >= ORIGIN_DRIFT_MIN_RECEIPTS, total span > 6 s)
        // must reset the floor window via ORIGIN_DRIFT_STALL_RESET instead of
        // combining pre- and post-stall packets to advance origin_at.
        let mut pacer_mid = LocalFramePacer::new();
        pacer_mid.online_frame_decision(start, 1, 3, r0, false, false);
        for idx in 1..=25u32 {
            let nominal = Duration::from_nanos(u64::from(idx * 3) * 1_000_000_000 / 45);
            let pre = push_receipt(start + nominal + Duration::from_millis(40), (idx + 1) * 3);
            pacer_mid.online_frame_decision(
                pre.received_at,
                idx * 3 + 1,
                pre.frame,
                pre,
                false,
                false,
            );
        }
        for idx in 26..=35u32 {
            let nominal = Duration::from_nanos(u64::from(idx * 3) * 1_000_000_000 / 45);
            let after_stall = push_receipt(
                start + nominal + Duration::from_millis(4_500),
                (idx + 1) * 3,
            );
            pacer_mid.online_frame_decision(
                after_stall.received_at,
                idx * 3 + 1,
                after_stall.frame,
                after_stall,
                false,
                false,
            );
        }
        assert_eq!(
            pacer_mid.online.as_ref().unwrap().origin_at,
            start,
            "mid-window stall must reset floor window instead of advancing origin"
        );

        // Transient +40 ms jitter spikes mixed with on-time packets over 10 seconds
        // keep the window floor at 0 and leave origin_at anchored at start.
        let mut pacer2 = LocalFramePacer::new();
        pacer2.online_frame_decision(start, 1, 3, r0, false, false);
        for idx in 1..=150u32 {
            let extra = if idx % 5 == 0 {
                Duration::from_millis(40)
            } else {
                Duration::ZERO
            };
            let nominal = Duration::from_nanos(u64::from(idx * 3) * 1_000_000_000 / 45);
            let r = push_receipt(start + nominal + extra, (idx + 1) * 3);
            pacer2.online_frame_decision(r.received_at, idx * 3 + 1, r.frame, r, false, false);
        }
        assert_eq!(
            pacer2.online.as_ref().unwrap().origin_at,
            start,
            "transient spikes mixed with on-time arrivals must not advance origin"
        );
    }

    #[test]
    fn route_shift_with_active_jitter_preserves_post_shift_jitter_reserve() {
        let fps = 60u16;
        let turn_frames = crate::net::live_commands::turn_frames(fps);
        let receipt_at = |at: Instant, frame: u32| SequencedTiming {
            frame,
            received_at: at,
            frames_per_second: fps,
            clock_epoch: 0,
            turn_frames,
        };
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let mut next_frame = 1u32;
        let mut frontier = turn_frames;
        let mut latest = receipt_at(start, frontier);
        pacer.online_frame_decision(start, next_frame, frontier, latest, false, false);

        // Standing +60 ms shift combined with 0..20 ms jitter (80 ms peak >
        // 66.7 ms max_reserve): once +60 ms absorbs into origin, reserve must
        // keep the ~20 ms active jitter headroom instead of dropping to 6.7 ms.
        let jitter_pattern = [0u64, 10, 20, 5, 15, 0];
        let turns = 14 * 15u32;
        let turn_arrival = |turn_idx: u32| -> Instant {
            let nominal_ns = u64::from(turn_idx * turn_frames) * 1_000_000_000 / u64::from(fps);
            let jitter = jitter_pattern[(turn_idx as usize) % jitter_pattern.len()];
            start + Duration::from_nanos(nominal_ns) + Duration::from_millis(60 + jitter)
        };
        let mut next_turn_idx = 1u32;
        let mut now = start;
        let mut underruns_after_settle = None;
        let mut checked_steady_after_settle = false;
        let end_time = turn_arrival(turns) + Duration::from_millis(120);
        while now <= end_time {
            while next_turn_idx <= turns && turn_arrival(next_turn_idx) <= now {
                let at = turn_arrival(next_turn_idx);
                frontier = (next_turn_idx + 1) * turn_frames;
                latest = receipt_at(at, frontier);
                next_turn_idx += 1;
            }
            loop {
                match pacer.online_frame_decision(now, next_frame, frontier, latest, false, false) {
                    OnlineFrameDecision::Run | OnlineFrameDecision::CatchUp => next_frame += 1,
                    OnlineFrameDecision::HoldUntil(_)
                    | OnlineFrameDecision::WaitingForCanonical => break,
                }
            }
            let elapsed = now.saturating_duration_since(start);
            if underruns_after_settle.is_none() && elapsed >= Duration::from_secs(5) {
                let status = pacer.online_pacing_status().unwrap();
                let origin_shift = pacer
                    .online
                    .as_ref()
                    .unwrap()
                    .origin_at
                    .saturating_duration_since(start);
                // Peak 80 ms exceeds max_reserve (~66.7 ms) by ~13.3 ms, so
                // origin rescues that excess while reserve stays at max_reserve
                // covering all [46.7..66.7 ms] arrivals with zero follow-ups.
                assert!(
                    origin_shift >= Duration::from_millis(13)
                        && origin_shift <= Duration::from_millis(15),
                    "origin should rescue ~13.3 ms excess beyond max_reserve: {origin_shift:?}"
                );
                assert!(
                    status.reserve_micros >= 65_000,
                    "post-shift reserve must keep full active jitter headroom: {status:?}"
                );
                underruns_after_settle = Some(status.underruns);
            }
            if !checked_steady_after_settle
                && elapsed >= Duration::from_secs(13)
                && elapsed < Duration::from_secs(14)
            {
                checked_steady_after_settle = true;
                assert_eq!(
                    pacer.online_pacing_status().unwrap().underruns,
                    underruns_after_settle.unwrap(),
                    "preserved post-shift jitter reserve must prevent follow-up underruns"
                );
            }
            now += Duration::from_millis(8);
        }
        assert!(checked_steady_after_settle);
    }

    #[test]
    fn negative_clock_skew_combined_drift_jitter_and_delayed_watcher_track_cleanly() {
        let start = Instant::now();

        // 1. Negative clock skew (-60 ppm) at 60 Hz snaps earlier with 0 underruns and 0 reserve.
        let fps = 60u16;
        let turn_frames = crate::net::live_commands::turn_frames(fps);
        let mut pacer_neg = LocalFramePacer::new();
        let make_receipt = |at: Instant, frame: u32, turn_frames: u32| SequencedTiming {
            frame,
            received_at: at,
            frames_per_second: fps,
            clock_epoch: 0,
            turn_frames,
        };
        let mut latest = make_receipt(start, turn_frames, turn_frames);
        pacer_neg.online_frame_decision(start, 1, turn_frames, latest, false, false);
        for idx in 1..=(10 * 60 * 15u32) {
            let nominal_ns = u64::from(idx * turn_frames) * 1_000_000_000 / u64::from(fps);
            let skewed_ns = nominal_ns - nominal_ns * 60 / 1_000_000;
            latest = make_receipt(
                start + Duration::from_nanos(skewed_ns),
                (idx + 1) * turn_frames,
                turn_frames,
            );
            pacer_neg.online_frame_decision(
                latest.received_at,
                idx * turn_frames + 1,
                latest.frame,
                latest,
                false,
                false,
            );
        }
        let neg_status = pacer_neg.online_pacing_status().unwrap();
        assert_eq!(neg_status.underruns, 0);
        assert_eq!(neg_status.reserve_micros, 0);

        // 2. Combined +60 ppm fast clock + 0..3 ms steady jitter over 10 minutes.
        let mut pacer_combo = LocalFramePacer::new();
        let mut next_frame = 1u32;
        let mut frontier = turn_frames;
        let mut latest_combo = make_receipt(start, frontier, turn_frames);
        pacer_combo.online_frame_decision(start, next_frame, frontier, latest_combo, false, false);
        let jitter_pattern = [0u64, 2, 1, 3, 0, 2];
        let combo_turns = 10 * 60 * 15u32;
        let combo_arrival = |idx: u32| -> Instant {
            let nominal_ns = u64::from(idx * turn_frames) * 1_000_000_000 / u64::from(fps);
            let skewed_ns = nominal_ns + nominal_ns * 60 / 1_000_000;
            let jitter_ms = jitter_pattern[(idx as usize) % jitter_pattern.len()];
            start + Duration::from_nanos(skewed_ns) + Duration::from_millis(jitter_ms)
        };
        let mut idx = 1u32;
        let mut now = start;
        let end = combo_arrival(combo_turns) + Duration::from_millis(100);
        while now <= end {
            while idx <= combo_turns && combo_arrival(idx) <= now {
                let at = combo_arrival(idx);
                frontier = (idx + 1) * turn_frames;
                latest_combo = make_receipt(at, frontier, turn_frames);
                idx += 1;
            }
            loop {
                match pacer_combo.online_frame_decision(
                    now,
                    next_frame,
                    frontier,
                    latest_combo,
                    false,
                    false,
                ) {
                    OnlineFrameDecision::Run => next_frame += 1,
                    OnlineFrameDecision::CatchUp => {
                        panic!("combined drift+jitter triggered CatchUp at frame {next_frame}");
                    }
                    OnlineFrameDecision::HoldUntil(_)
                    | OnlineFrameDecision::WaitingForCanonical => break,
                }
            }
            now += Duration::from_millis(16);
        }
        let combo_status = pacer_combo.online_pacing_status().unwrap();
        assert!(combo_status.underruns <= 10, "{combo_status:?}");
        assert!(
            combo_status.underrun_wait_micros < 5_000,
            "{combo_status:?}"
        );
        assert!(
            combo_status.reserve_micros >= 2_500 && combo_status.reserve_micros <= 4_000,
            "{combo_status:?}"
        );

        // 3. Both delayed watchers (`turn_frames = 72`, 1.2 s/turn at 60 Hz)
        // and undelayed watchers (`turn_frames = 11`, 244 ms/turn at 45 Hz)
        // with 0..100 ms pull-phase jitter must not wobble origin_at or
        // trigger CatchUp.
        for (watch_fps, watch_turn, turns_to_run) in
            [(60u16, 72u32, 250u32), (45u16, 11u32, 400u32)]
        {
            let watch_receipt = |at: Instant, frame: u32| SequencedTiming {
                frame,
                received_at: at,
                frames_per_second: watch_fps,
                clock_epoch: 0,
                turn_frames: watch_turn,
            };
            let mut pacer_watch = LocalFramePacer::new();
            let w0 = watch_receipt(start, watch_turn);
            pacer_watch.online_frame_decision(start, 1, watch_turn, w0, false, false);
            let mut watch_advances = 0u32;
            let mut prev_origin_at = start;
            for w_idx in 1..=turns_to_run {
                let nominal_ns =
                    u64::from(w_idx * watch_turn) * 1_000_000_000 / u64::from(watch_fps);
                let pull_phase_ms = u64::from((w_idx * 37) % 100);
                let wr = watch_receipt(
                    start + Duration::from_nanos(nominal_ns) + Duration::from_millis(pull_phase_ms),
                    (w_idx + 1) * watch_turn,
                );
                let decision = pacer_watch.online_frame_decision(
                    wr.received_at,
                    w_idx * watch_turn + 1,
                    wr.frame,
                    wr,
                    false,
                    false,
                );
                assert_ne!(decision, OnlineFrameDecision::CatchUp);
                let cur_origin_at = pacer_watch.online.as_ref().unwrap().origin_at;
                if cur_origin_at > prev_origin_at {
                    watch_advances += 1;
                }
                prev_origin_at = cur_origin_at;
            }
            assert_eq!(
                watch_advances, 0,
                "pull-based watcher ({watch_fps} Hz, turn={watch_turn}) must not wobble origin on pull-phase jitter"
            );
        }

        // 4. Gradual latency drain after an absorbed shift must let 1 ms/s
        // decay run instead of pegging reserve at max_reserve() on every tiny
        // early snap.
        let mut pacer_drain = LocalFramePacer::new();
        let d0 = make_receipt(start, turn_frames, turn_frames);
        pacer_drain.online_frame_decision(start, 1, turn_frames, d0, false, false);
        let mut drain_next = 1u32;
        let mut drain_frontier = turn_frames;
        let mut drain_latest = d0;
        let drain_turns = 200 * 15u32; // 20 s at +155 ms, 120 s linear drain to 0, 60 s clean
        let drain_arrival = |turn_idx: u32| -> Instant {
            let nominal_ns = u64::from(turn_idx * turn_frames) * 1_000_000_000 / u64::from(fps);
            let delay_us = if turn_idx < 20 * 15 {
                155_000u64
            } else if turn_idx < 140 * 15 {
                let step = u64::from(turn_idx - 20 * 15);
                155_000u64.saturating_sub(step * 155_000 / (120 * 15))
            } else {
                0u64
            };
            start + Duration::from_nanos(nominal_ns) + Duration::from_micros(delay_us)
        };
        let mut d_turn = 1u32;
        let mut d_now = start;
        let mut drain_reserve_sum = 0u128;
        let mut drain_samples = 0u128;
        let d_end = drain_arrival(drain_turns) + Duration::from_millis(80);
        while d_now <= d_end {
            while d_turn <= drain_turns && drain_arrival(d_turn) <= d_now {
                let at = drain_arrival(d_turn);
                drain_frontier = (d_turn + 1) * turn_frames;
                drain_latest = make_receipt(at, drain_frontier, turn_frames);
                d_turn += 1;
            }
            loop {
                match pacer_drain.online_frame_decision(
                    d_now,
                    drain_next,
                    drain_frontier,
                    drain_latest,
                    false,
                    false,
                ) {
                    OnlineFrameDecision::Run | OnlineFrameDecision::CatchUp => drain_next += 1,
                    OnlineFrameDecision::HoldUntil(_)
                    | OnlineFrameDecision::WaitingForCanonical => break,
                }
            }
            let elapsed = d_now.saturating_duration_since(start);
            if elapsed >= Duration::from_secs(30) && elapsed <= Duration::from_secs(140) {
                drain_reserve_sum +=
                    u128::from(pacer_drain.online_pacing_status().unwrap().reserve_micros);
                drain_samples += 1;
            }
            d_now += Duration::from_millis(8);
        }
        let mean_drain_reserve_us = drain_reserve_sum / drain_samples.max(1);
        assert!(
            mean_drain_reserve_us < 25_000,
            "gradual drain after rescue must decay reserve smoothly (mean={}us)",
            mean_drain_reserve_us
        );
        assert_eq!(
            pacer_drain.online_pacing_status().unwrap().reserve_micros,
            0,
            "reserve must return to 0 after gradual drain finishes"
        );
    }

    #[test]
    fn flapping_congestion_does_not_oscillate_or_trigger_catch_up() {
        let fps = 60u16;
        let turn_frames = crate::net::live_commands::turn_frames(fps);
        let receipt_at = |at: Instant, frame: u32| SequencedTiming {
            frame,
            received_at: at,
            frames_per_second: fps,
            clock_epoch: 0,
            turn_frames,
        };
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let mut next_frame = 1u32;
        let mut frontier = turn_frames;
        let mut latest = receipt_at(start, frontier);
        pacer.online_frame_decision(start, next_frame, frontier, latest, false, false);

        // 5 minutes of 0 ms / +50 ms delay flapping every 10 seconds (15 full
        // on/off cycles, modeling intermittent upload/stream bufferbloat).
        let turns = 5 * 60 * 15u32;
        let turn_arrival = |turn_idx: u32| -> Instant {
            let nominal_ns = u64::from(turn_idx * turn_frames) * 1_000_000_000 / u64::from(fps);
            let ten_sec_slot = (turn_idx / (10 * 15)) % 2;
            let delay_ms = if ten_sec_slot == 1 { 50 } else { 0 };
            start + Duration::from_nanos(nominal_ns) + Duration::from_millis(delay_ms)
        };
        let mut next_turn_idx = 1u32;
        let mut now = start;
        let mut long_waits = 0u32;
        let mut prev_wait_us = 0u64;
        let end_time = turn_arrival(turns) + Duration::from_millis(80);
        while now <= end_time {
            while next_turn_idx <= turns && turn_arrival(next_turn_idx) <= now {
                let at = turn_arrival(next_turn_idx);
                frontier = (next_turn_idx + 1) * turn_frames;
                latest = receipt_at(at, frontier);
                next_turn_idx += 1;
            }
            loop {
                match pacer.online_frame_decision(now, next_frame, frontier, latest, false, false) {
                    OnlineFrameDecision::Run => next_frame += 1,
                    OnlineFrameDecision::CatchUp => {
                        panic!(
                            "10 s on/off +50 ms congestion triggered CatchUp at frame {next_frame}"
                        );
                    }
                    OnlineFrameDecision::HoldUntil(_)
                    | OnlineFrameDecision::WaitingForCanonical => break,
                }
            }
            let status = pacer.online_pacing_status().unwrap();
            if status.underrun_wait_micros > prev_wait_us {
                if status.underrun_wait_micros - prev_wait_us > 20_000 {
                    long_waits += 1;
                }
                prev_wait_us = status.underrun_wait_micros;
            }
            now += Duration::from_millis(4);
        }
        assert!(
            long_waits <= 2,
            "flapping congestion must not repeat >20 ms stalls across cycles ({long_waits} long waits)"
        );
    }

    #[test]
    fn scenario_elapsed_clock_excludes_explicit_modal_time() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(10 << 4);
        clock.pause(70 << 4);
        assert_eq!(clock.elapsed_seconds(10_000 << 4), 1);

        clock.resume(1_070 << 4);
        assert_eq!(clock.stop(1_130 << 4), 2);
        // A stopped clock (abort/outcome) still reports its accumulated time.
        assert_eq!(clock.elapsed_seconds(5_000 << 4), 2);
    }

    #[test]
    fn multiplayer_clock_save_restores_intent_without_releasing_the_hold() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(0);
        clock.set_multiplayer_paused(true, 10 << 4);
        let saved = clock.begin_save(20 << 4);
        assert_eq!(saved.accumulated_buckets(), 10);
        clock.finish_save(saved, 30 << 4);
        assert_eq!(clock.elapsed_buckets(40 << 4), 10);
        clock.set_multiplayer_paused(false, 50 << 4);
        assert_eq!(clock.elapsed_buckets(60 << 4), 20);
    }

    #[test]
    fn multiplayer_clock_terminal_stop_reset_and_load_drop_resume_intent() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(0);
        clock.set_multiplayer_paused(true, 10 << 4);
        assert_eq!(clock.stop_buckets(20 << 4), 10);
        clock.set_multiplayer_paused(false, 30 << 4);
        assert_eq!(clock.elapsed_buckets(40 << 4), 10);
        clock.set_multiplayer_paused(true, 50 << 4);
        clock.reset();
        clock.set_multiplayer_paused(false, 60 << 4);
        assert_eq!(clock.elapsed_buckets(70 << 4), 0);
        clock.set_multiplayer_paused(true, 80 << 4);
        clock.start(90 << 4);
        assert_eq!(clock.elapsed_buckets(100 << 4), 10);
        let loaded = ScenarioElapsedClock::from_saved_accumulator(77, 110 << 4);
        assert_eq!(loaded.elapsed_buckets(120 << 4), 87);
    }

    #[test]
    fn scenario_elapsed_clock_preserves_native_rollover_arithmetic() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(u64::from(u32::MAX - 15));

        // timeGetTime wraps before the >>4. Native's uncorrected unsigned
        // subtraction becomes negative only when the score path casts to i32.
        assert_eq!(clock.elapsed_seconds(u64::from(u32::MAX) + 1), -4_473_924);
    }

    #[test]
    fn the_scores_time_starts_with_the_battle() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(0);
        clock.count_from_battle(true, 0);
        clock.count_from_battle(true, 60_000);
        clock.count_from_battle(false, 60_000);
        assert_eq!(clock.elapsed_buckets(60_000), 0);
        clock.count_from_battle(false, 61_600);
        assert_eq!(clock.elapsed_buckets(61_600), 100);
    }

    #[test]
    fn saved_elapsed_clock_matches_original_executable() {
        #[derive(serde::Deserialize)]
        struct Input {
            name: String,
            elapsed_before: [u32; 3],
            milliseconds: Vec<u64>,
        }
        #[derive(serde::Deserialize)]
        struct Boundary {
            after: [u32; 3],
        }
        #[derive(serde::Deserialize)]
        struct Case {
            input: Input,
            saved_elapsed: [u32; 3],
            loaded_elapsed: [u32; 3],
            boundaries: Vec<Boundary>,
        }
        #[derive(serde::Deserialize)]
        struct Corpus {
            scenario_elapsed_clock: Vec<Case>,
        }
        let corpus: Corpus = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/saved_game_layout.json",
        ))
        .unwrap();
        assert_eq!(corpus.scenario_elapsed_clock.len(), 6);
        for case in corpus.scenario_elapsed_clock {
            let input = case.input;
            let mut clock = ScenarioElapsedClock {
                start_bucket: input.elapsed_before[0],
                accumulated_buckets: input.elapsed_before[2],
                ..ScenarioElapsedClock::new()
            };
            let saved = clock.begin_save(input.milliseconds[0]);
            assert_eq!(clock.start_bucket, case.saved_elapsed[0], "{}", input.name);
            assert_eq!(
                saved.accumulated_buckets(),
                case.saved_elapsed[2],
                "{}",
                input.name
            );
            let saved_accumulator = saved.accumulated_buckets();
            clock.finish_save(saved, input.milliseconds[1]);
            let source_after = case.boundaries[0].after;
            assert_eq!(clock.start_bucket, source_after[0], "{}", input.name);
            assert_eq!(clock.accumulated_buckets, source_after[2], "{}", input.name);

            // The final native clock call rearms the loaded elapsed timer.
            // Its opaque middle word and the separate post-read auxiliary
            // timer have no corresponding app clock state.
            let loaded = ScenarioElapsedClock::from_saved_accumulator(
                saved_accumulator,
                *input.milliseconds.last().unwrap(),
            );
            assert_eq!(
                loaded.start_bucket, case.loaded_elapsed[0],
                "{}",
                input.name
            );
            assert_eq!(
                loaded.accumulated_buckets, case.loaded_elapsed[2],
                "{}",
                input.name
            );
        }
    }

    /// Main_Tick's audio pump measures its `> 33 ms` gate at the tick's paced
    /// start (`sim_tick::pump_audio_service`). At Fast, `Main::ThrottleFrame
    /// @ 0x0055E160` starts ticks 32 ms apart, so `AudioSystem::Pump @
    /// 0x00406F70` passes on every other tick, 64 ms apart, on any display.
    /// The pass that takes a threaded tick back follows the display, and
    /// measured there the gate also passes sooner.
    #[test]
    fn paced_tick_starts_pass_the_audio_gate_every_other_tick_at_fast() {
        use crate::audio::arbiter::AudioServiceClock;
        let gaps = |pumps: &[u64]| pumps.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();
        for refresh_hz in [60, 75, 120, 144] {
            let mut pacer = LocalFramePacer::new();
            let (mut tick_gate, mut pass_gate) =
                (AudioServiceClock::default(), AudioServiceClock::default());
            let (mut tick_pumps, mut pass_pumps) = (Vec::new(), Vec::new());
            let mut tick_out = false;
            // Ten seconds of display passes.
            for pass in 0..10 * refresh_hz {
                let now_ms = 1_000 + pass * 1_000 / refresh_hz;
                // A pass first takes back the tick the last one admitted.
                if std::mem::take(&mut tick_out) {
                    let start = pacer.last_frame_start(now_ms).unwrap();
                    if tick_gate.admit(start) {
                        tick_pumps.push(start);
                    }
                    if pass_gate.admit(now_ms) {
                        pass_pumps.push(now_ms);
                    }
                }
                if pacer.should_admit(now_ms, 2, None, false) {
                    let start = pacer.admitted_frame_start_ms(now_ms, 2, None);
                    pacer.record_admitted_frame(start);
                    tick_out = true;
                }
            }
            // The first tick starts off a bucket boundary, the rest on one.
            let tick_gaps = gaps(&tick_pumps[1..]);
            assert!(tick_gaps.len() > 100, "{refresh_hz} Hz");
            assert!(
                tick_gaps.iter().all(|&gap| gap == 64),
                "{refresh_hz} Hz: {tick_gaps:?}"
            );
            assert!(
                gaps(&pass_pumps).iter().any(|&gap| gap < 64),
                "{refresh_hz} Hz"
            );
        }
    }

    /// The pacer keeps a start's low 32-bit word, as Main_Tick does; the
    /// pump's gate reads it back on the full clock, across the word's wrap.
    #[test]
    fn last_frame_start_reads_the_recorded_word_on_the_full_clock() {
        let mut pacer = LocalFramePacer::new();
        assert_eq!(pacer.last_frame_start(5_000), None);
        let start = (1u64 << 32) - 8;
        pacer.record_admitted_frame(start);
        assert_eq!(pacer.last_frame_start(start), Some(start));
        assert_eq!(pacer.last_frame_start(start + 40), Some(start));
        pacer.reanchor(start + 100);
        assert_eq!(pacer.last_frame_start(start + 120), Some(start + 100));
        pacer.reset_for_immediate_frame();
        assert_eq!(pacer.last_frame_start(start + 140), None);
    }

    #[test]
    fn permits_catch_up_gives_watchers_full_fast_forward_slice() {
        assert!(LocalFramePacer::permits_catch_up(
            7,
            Duration::from_millis(7),
            false
        ));
        assert!(!LocalFramePacer::permits_catch_up(
            8,
            Duration::from_millis(1),
            false
        ));
        assert!(!LocalFramePacer::permits_catch_up(
            1,
            Duration::from_millis(8),
            false
        ));
        assert!(LocalFramePacer::permits_catch_up(
            500,
            WATCHER_CATCH_UP_SLICE - Duration::from_millis(1),
            true
        ));
        assert!(!LocalFramePacer::permits_catch_up(
            1,
            WATCHER_CATCH_UP_SLICE,
            true
        ));
    }
}
