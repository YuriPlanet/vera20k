//! App-local wall-clock services for a running scenario.
//!
//! The deterministic simulation never reads wall time. The frame pacer decides
//! whether one outer event-loop iteration may admit a gameplay frame, while the
//! scenario elapsed clock supplies the score screen's match duration.

use crate::net::live_commands::{SUSTAIN_PERCENT, SequencedTiming};
use crate::util::time::{Duration, Instant};

const FRAME_BUCKET_SHIFT: u32 = 4;
const FRAME_BUCKET_MS: u64 = 1 << FRAME_BUCKET_SHIFT;
/// One pacer bucket as a span of time.
pub(crate) const FRAME_BUCKET: std::time::Duration =
    std::time::Duration::from_millis(FRAME_BUCKET_MS);
/// Wake interval of a match service pass that draws nothing (a hidden
/// window, or a visible one whose picture still stands or whose next draw
/// waits for its limit): half a pacer bucket, so an admitted frame is never
/// late by more than half a bucket. A visible window's loop wakes sooner for
/// a frame the local timer has due ([`LocalFramePacer::until_next_frame`]):
/// on this interval alone a one-bucket frame came out every 11, 11 and
/// 22 ms, the interval plus a pass, instead of every 16.
pub(crate) const SERVICE_WAKE: std::time::Duration =
    std::time::Duration::from_millis(FRAME_BUCKET_MS / 2);
/// A refresh gap the pacer forgives, so a pass at 60 Hz still finds a
/// one-bucket (GameSpeed 1, 60 FPS) frame on time.
const CADENCE_SLACK_BUCKETS: u32 = 2;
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
pub(crate) struct WallClockPeriod {
    #[cfg(windows)]
    held: bool,
}

impl WallClockPeriod {
    pub(crate) fn hold() -> Self {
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
pub(crate) fn wall_clock_ms() -> u64 {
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
pub(crate) struct LocalFramePacer {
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
    /// The last frame's tick time: one ticked inline, and one ticked on the
    /// simulation thread, whose time includes the copies its published frame
    /// forces.
    inline_frame_cost: Option<Duration>,
    lent_frame_cost: Option<Duration>,
    counts: LoopCounts,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct MotionInterval {
    start: Instant,
    duration: Duration,
}

impl MotionInterval {
    /// The confirmed pair reaches the latest pose at its scheduled deadline,
    /// and stays there if the next tick is late.
    pub(crate) fn fraction(self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.start).as_secs_f64() / self.duration.as_secs_f64())
            .min(1.) as f32
    }

    /// The gate may admit a VSync draw 1/16 of a refresh early. That slack
    /// alone cannot buy an extra picture. Leave the same work headroom as
    /// the high-refresh setting.
    pub(crate) fn repeat_fits(self, picture: Duration, work: Duration) -> bool {
        self.duration - self.duration / 16 > picture && work <= picture / 2 && !picture.is_zero()
    }

    /// Horizon runs on a 3-core console with simulation work offloaded to the
    /// worker thread, so reserving 1/4 of a 60 Hz frame leaves room for smooth
    /// unit interpolation between 30 Hz ticks even when draw work is ~9–12 ms.
    #[cfg(any(target_os = "horizon", test))]
    pub(crate) fn repeat_fits_horizon(self, picture: Duration, work: Duration) -> bool {
        self.duration - self.duration / 16 > picture
            && work.saturating_mul(4) <= picture.saturating_mul(3)
            && !picture.is_zero()
    }

    pub(crate) fn repeat_fits_for_platform(self, picture: Duration, work: Duration) -> bool {
        #[cfg(target_os = "horizon")]
        {
            self.repeat_fits_horizon(picture, work)
        }
        #[cfg(not(target_os = "horizon"))]
        {
            self.repeat_fits(picture, work)
        }
    }
}

/// Running counts the performance panel reads once a second: the frames
/// ticked on the main thread and on the simulation thread
/// ([`LocalFramePacer::record_frame_cost`]), and the event loop's turns
/// ([`LocalFramePacer::count_loop_turn`]). A loop that never rests shows in
/// the turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LoopCounts {
    pub(crate) inline_frames: u64,
    pub(crate) lent_frames: u64,
    pub(crate) turns: u64,
}

impl LoopCounts {
    /// The counts since `before`, or `None` when they started over.
    pub(crate) fn since(self, before: Self) -> Option<Self> {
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
pub(crate) enum OnlineFrameDecision {
    WaitingForCanonical,
    HoldUntil(Instant),
    Run,
    CatchUp,
}
impl OnlineFrameDecision {
    pub(crate) fn admits(self) -> bool {
        matches!(self, Self::Run | Self::CatchUp)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OnlinePacingStatus {
    pub(crate) reserve_micros: u32,
    pub(crate) underruns: u64,
    /// How late the waited-for frames arrived after their deadlines, summed
    /// and at most. A wait that ends in a recovery is counted, not timed.
    pub(crate) underrun_wait_micros: u64,
    pub(crate) max_underrun_wait_micros: u64,
    pub(crate) catching_up: bool,
}

/// A local playout schedule, never another simulation or relay timeline.
/// Receipt frames are immutable network facts; `next_frame` always comes
/// from Simulation. Late jitter changes only the bounded reserve; an early
/// receipt moves the origin, so no hold exceeds that reserve.
#[derive(Debug, Clone)]
struct OnlinePacer {
    origin_frame: u32,
    origin_at: Instant,
    receipt: SequencedTiming,
    reserve: Duration,
    decay_at: Instant,
    stable: Duration,
    underrun: Option<(u32, Instant)>,
    underruns: u64,
    // Match diagnostics only; playout never reads them.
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
            underrun: None,
            underruns: 0,
            underrun_wait: Duration::ZERO,
            max_underrun_wait: Duration::ZERO,
            catching_up: false,
        }
    }

    fn same_clock(&self, receipt: SequencedTiming) -> bool {
        self.receipt.frames_per_second == receipt.frames_per_second
            && self.receipt.clock_epoch == receipt.clock_epoch
    }

    /// A confirmed relay resume starts a new clock at its socket receipt.
    /// Retain only the bounded jitter estimate, never paused-time debt or an
    /// underrun from the intentionally closed frontier.
    fn reset_clock(&mut self, receipt: SequencedTiming, now: Instant) {
        let reserve = (self.receipt.frames_per_second == receipt.frames_per_second)
            .then_some(self.reserve)
            .unwrap_or_default();
        let (underruns, underrun_wait, max_underrun_wait) =
            (self.underruns, self.underrun_wait, self.max_underrun_wait);
        *self = Self::new(receipt, now);
        self.reserve = reserve.min(Duration::from_millis(20)).min(self.span(1));
        self.underruns = underruns;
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
    fn deadline(&self, frame: u32) -> Instant {
        let base = self.scheduled(frame);
        base.checked_add(self.reserve + self.span(self.turn() - 1))
            .unwrap_or(base)
    }

    fn learn(&mut self, required: Duration, now: Instant) {
        let required = required.min(Duration::from_millis(20)).min(self.span(1));
        if required > self.reserve {
            self.reserve = required;
            self.decay_at = now;
            self.stable = Duration::ZERO;
        }
    }

    fn observe(&mut self, receipt: SequencedTiming, now: Instant, recovering: bool) {
        if receipt.frame > self.receipt.frame {
            if !recovering && !self.catching_up {
                let interval = receipt
                    .received_at
                    .saturating_duration_since(self.receipt.received_at);
                self.learn(
                    interval.saturating_sub(self.span(receipt.frame - self.receipt.frame)),
                    now,
                );
            }
            // No frame beats the path's fastest delivery, so a receipt before
            // its scheduled time proves the origin late: a delayed first
            // receipt, or a re-anchor on a repair burst's arrival. Holding to
            // that origin would add a delay the reserve never reports.
            if receipt.received_at < self.scheduled(receipt.frame) {
                self.origin_frame = receipt.frame;
                self.origin_at = receipt.received_at;
            }
            self.receipt = receipt;
        }
        if !recovering && !self.catching_up && self.underrun.is_none() {
            // Stable delivery returns 1ms per second. Accrue it between
            // observations: a slow renderer catches up after most passes,
            // and each burst only pauses the decay instead of restarting it.
            self.stable += now.saturating_duration_since(self.decay_at);
            let seconds = self.stable.as_secs();
            self.reserve = self.reserve.saturating_sub(Duration::from_millis(seconds));
            self.stable -= Duration::from_secs(seconds);
        }
        self.decay_at = now;
    }

    fn decide(
        &mut self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        receipt: SequencedTiming,
        recovering: bool,
    ) -> OnlineFrameDecision {
        self.observe(receipt, now, recovering);
        let available = if next_frame <= frontier {
            frontier - next_frame + 1
        } else {
            0
        };
        let deadline = self.deadline(next_frame);
        if recovering {
            self.catching_up = true;
        }
        if available == 0 {
            if !recovering
                && !self.catching_up
                && now >= deadline
                && self.underrun.is_none_or(|(frame, _)| frame != next_frame)
            {
                self.underrun = Some((next_frame, deadline));
                self.underruns = self.underruns.saturating_add(1);
                self.stable = Duration::ZERO;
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
            self.learn(wait, now);
        }
        // A whole turn waiting is on time; two frames beyond it, or one
        // beyond it two frames late, is a backlog.
        let turn = self.turn();
        if !self.catching_up
            && (available >= turn + 2
                || (available > turn
                    && now.saturating_duration_since(self.deadline(next_frame)) > self.span(2)))
        {
            self.catching_up = true;
        }
        if self.catching_up {
            if recovering || available > 1 {
                return OnlineFrameDecision::CatchUp;
            }
            // A real recovery/new playout phase may re-anchor. Ordinary late
            // receipts never move the phase origin later.
            self.origin_frame = self.receipt.frame;
            self.origin_at = self.receipt.received_at;
            self.catching_up = false;
        }
        let deadline = self.deadline(next_frame);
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
pub(crate) struct ScenarioElapsedClock {
    start_bucket: u32,
    accumulated_buckets: u32,
    // A relay hold preserves the native clock's running intent. It is local
    // presentation state, never saved with Scenario+614/+61C.
    multiplayer_resume: Option<bool>,
}

/// Temporary source-clock continuation across the synchronous save write.
pub(crate) struct ScenarioClockSave {
    accumulated_buckets: u32,
    resume_source: bool,
}

impl ScenarioClockSave {
    pub(crate) fn accumulated_buckets(&self) -> u32 {
        self.accumulated_buckets
    }
}

impl Default for ScenarioElapsedClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ScenarioElapsedClock {
    pub(crate) const fn new() -> Self {
        Self {
            start_bucket: ELAPSED_CLOCK_STOPPED,
            accumulated_buckets: 0,
            multiplayer_resume: None,
        }
    }

    /// ScenarioSave689310 stops +614 and accumulates +61C before689378's
    /// stream write. The source resumes at689454 only if it was running.
    /// Original wrapping/bucket controls: storage_oracle/saved_game_layout.
    pub(crate) fn begin_save(&mut self, now_ms: u64) -> ScenarioClockSave {
        let resume_source = self
            .multiplayer_resume
            .unwrap_or(self.start_bucket != ELAPSED_CLOCK_STOPPED);
        self.pause(now_ms);
        ScenarioClockSave {
            accumulated_buckets: self.accumulated_buckets,
            resume_source,
        }
    }

    pub(crate) fn finish_save(&mut self, saved: ScenarioClockSave, now_ms: u64) {
        if saved.resume_source {
            self.resume(now_ms);
        }
    }

    /// ScenarioLoad689630..641 rearms the saved stopped +614 without
    /// resetting accumulated score time. PostRead683560 resets another timer.
    pub(crate) fn from_saved_accumulator(accumulated_buckets: u32, now_ms: u64) -> Self {
        Self {
            start_bucket: frame_bucket(now_ms),
            accumulated_buckets,
            multiplayer_resume: None,
        }
    }

    /// Arm a fresh scenario at zero elapsed time.
    ///
    /// gamemd provenance: Scenario elapsed clock; verified
    /// ScenarioClass__Start_Scenario @ 0x00683AB0 writes the current
    /// WallClock__Get16msBucket @ 0x006C8C40 value to ScenarioClass+0x614.
    pub(crate) fn start(&mut self, now_ms: u64) {
        self.accumulated_buckets = 0;
        self.multiplayer_resume = None;
        self.start_bucket = frame_bucket(now_ms);
    }

    /// Accumulate the current armed span and install retail's `-1` sentinel.
    ///
    /// gamemd provenance: Scenario elapsed clock; verified
    /// StateMachine__EnterPause @ 0x00683EB0 accumulates ScenarioClass+0x61C
    /// and sentinelizes ScenarioClass+0x614 in offline modes 0 and 5.
    pub(crate) fn pause(&mut self, now_ms: u64) {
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
    pub(crate) fn resume(&mut self, now_ms: u64) {
        if let Some(resume) = &mut self.multiplayer_resume {
            *resume = true;
        } else if self.start_bucket == ELAPSED_CLOCK_STOPPED {
            self.start_bucket = frame_bucket(now_ms);
        }
    }

    /// Compose the relay's completed-frame hold with native clock ownership.
    /// Native pause/resume calls still update their intent while this hold
    /// prevents time from accumulating; releasing it never undoes their stop.
    pub(crate) fn set_multiplayer_paused(&mut self, paused: bool, now_ms: u64) {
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
    pub(crate) fn stop(&mut self, now_ms: u64) -> i32 {
        self.stop_buckets(now_ms) / SCORE_BUCKETS_PER_SECOND
    }

    /// Stop the clock and return the raw signed Scenario+0x61C accumulator.
    /// The campaign score writer compares each raw counter after signed
    /// division by 60 (`0x006C9231..33`), so callers that choose a result must
    /// retain this value through that comparison.
    pub(crate) fn stop_buckets(&mut self, now_ms: u64) -> i32 {
        self.pause(now_ms);
        self.accumulated_buckets as i32
    }

    /// Forget any prior match and leave the clock disarmed.
    pub(crate) fn reset(&mut self) {
        *self = Self::new();
    }

    /// Sample the retail raw accumulator without changing clock state.
    fn elapsed_buckets(&self, now_ms: u64) -> u32 {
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
    pub(crate) fn elapsed_seconds(&self, now_ms: u64) -> i32 {
        (self.elapsed_buckets(now_ms) as i32) / SCORE_BUCKETS_PER_SECOND
    }
}

impl LocalFramePacer {
    /// The sequencer owns the agreed network cadence. Buffered complete
    /// frames, rather than a second local timer, admit recovery ticks.
    /// Frame zero is the startup handshake and must keep servicing its owner.
    pub(crate) fn admits_canonical_frame(frame: u32, committed_frontier: u32) -> bool {
        frame == 0 || frame <= committed_frontier
    }

    /// The catch-up service's budget before the next picture: 8 frames or
    /// 8 ms. VERA watching: a watcher catching up plays minutes of a match,
    /// so it runs 50 ms of them a picture, about 20 pictures a second
    /// (docs/Networking.md "Watching").
    pub(crate) fn permits_catch_up(
        attempts: usize,
        elapsed: std::time::Duration,
        watcher: bool,
    ) -> bool {
        if watcher {
            elapsed < std::time::Duration::from_millis(50)
        } else {
            attempts < 8 && elapsed < std::time::Duration::from_millis(8)
        }
    }

    pub(crate) const fn new() -> Self {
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
    pub(crate) fn begin_service_pass(&mut self, started: Instant, finished: usize, watcher: bool) {
        self.service_pass = Some((started, finished, watcher));
    }

    pub(crate) fn end_service(&mut self) {
        self.service_pass = None;
    }

    /// Record a frame's tick time, for [`Self::another_pass_follows`], and
    /// count the frame for the thread that ticked it.
    pub(crate) fn record_frame_cost(&mut self, cost: Duration, lent: bool) {
        if lent {
            self.lent_frame_cost = Some(cost);
            self.counts.lent_frames += 1;
        } else {
            self.inline_frame_cost = Some(cost);
            self.counts.inline_frames += 1;
        }
    }

    /// Count one turn of the event loop (`about_to_wait`).
    pub(crate) fn count_loop_turn(&mut self) {
        self.counts.turns += 1;
    }

    pub(crate) fn loop_counts(&self) -> LoopCounts {
        self.counts
    }

    /// Whether the catch-up service will run another pass after a frame
    /// admitted now: another frame is already due, and the budget
    /// ([`Self::permits_catch_up`]) is still open once this one has ticked.
    /// Ask after recording the frame's admission.
    ///
    /// Only one tick can run beside a draw, so only a service's last frame
    /// goes to the simulation thread (docs/sim-thread.md). The frame's time
    /// is [`Self::expected_frame_cost`]: a frame that only fills the budget
    /// because it was lent would otherwise keep every later one lent, one
    /// frame per service.
    pub(crate) fn another_pass_follows(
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
    /// ([`Self::online_frame_decision`]), asked here of a copy.
    pub(crate) fn another_online_pass_follows(
        &self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        receipt: Option<(SequencedTiming, bool)>,
    ) -> bool {
        self.catch_up_continues(now)
            && match receipt {
                Some((receipt, recovering)) if next_frame != 0 => {
                    receipt.frames_per_second != 0
                        && self
                            .online_copy(now, receipt)
                            .decide(now, next_frame, frontier, receipt, recovering)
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
    pub(crate) fn expected_frame_cost(&self) -> Duration {
        match (self.inline_frame_cost, self.lent_frame_cost) {
            (Some(inline), Some(lent)) => inline.min(lent),
            (inline, lent) => inline.or(lent).unwrap_or_default(),
        }
    }

    pub(crate) fn debug_speed(&self) -> u8 {
        self.debug_speed
    }

    /// Step the debug speed by one within 1x..=10x.
    #[cfg(feature = "dev-overlays")]
    pub(crate) fn change_debug_speed(&mut self, faster: bool) -> u8 {
        let speed = if faster {
            self.debug_speed + 1
        } else {
            self.debug_speed - 1
        };
        self.debug_speed = speed.clamp(1, MAX_DEBUG_SPEED);
        self.debug_speed
    }

    /// Whether the pass may run `next_frame` online: the online pacer decides
    /// ([`Self::online_frame_decision`]) with the inputs
    /// `sim_tick::online_pacing_inputs` gives. Without them (a held match, or
    /// no relay timing yet) the committed frontier alone admits the frame, as
    /// in [`Self::another_online_pass_follows`].
    pub(crate) fn admits_online_frame(
        &mut self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        inputs: Option<(SequencedTiming, bool)>,
        resuming: bool,
    ) -> bool {
        match inputs {
            Some((receipt, recovering)) => self
                .online_frame_decision(now, next_frame, frontier, receipt, resuming, recovering)
                .admits(),
            None => Self::admits_canonical_frame(next_frame, frontier),
        }
    }

    pub(crate) fn online_frame_decision(
        &mut self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        receipt: SequencedTiming,
        resuming: bool,
        recovering: bool,
    ) -> OnlineFrameDecision {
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
            .decide(now, next_frame, frontier, receipt, recovering)
    }

    /// Whether the next frame is admitted and its playout deadline has
    /// passed. A catch-up also admits buffered frames before their deadlines;
    /// those never hold a draw, or a player whose long draws leave a turn
    /// waiting would run ahead in bursts and then hold. Read-only
    /// continuation uses the same policy on a small derived copy; it cannot
    /// learn a second time or consume any simulation/network state.
    pub(crate) fn online_frame_due(
        &self,
        now: Instant,
        next_frame: u32,
        frontier: u32,
        receipt: SequencedTiming,
        recovering: bool,
    ) -> bool {
        if next_frame == 0 || receipt.frames_per_second == 0 {
            return false;
        }
        let mut online = self.online_copy(now, receipt);
        online
            .decide(now, next_frame, frontier, receipt, recovering)
            .admits()
            && now >= online.deadline(next_frame)
    }

    /// The online pacer as [`Self::online_frame_decision`] would find it,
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

    pub(crate) fn online_pacing_status(&self) -> Option<OnlinePacingStatus> {
        self.online.as_ref().map(|online| OnlinePacingStatus {
            reserve_micros: online.reserve.as_micros() as u32,
            underruns: online.underruns,
            underrun_wait_micros: online.underrun_wait.as_micros() as u64,
            max_underrun_wait_micros: online.max_underrun_wait.as_micros() as u64,
            catching_up: online.catching_up,
        })
    }

    pub(crate) fn reset_for_new_world(&mut self) {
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
    pub(crate) fn clear_render_continuation(&mut self) {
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
    pub(crate) fn defer_online_render(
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
    /// one a simulation-thread tick's end wakes (docs/sim-thread.md).
    pub(crate) fn count_frames_without_present(&mut self, completed_frames: u32) {
        self.frames_since_present = self.frames_since_present.saturating_add(completed_frames);
    }

    pub(crate) fn render_deferred(&self) -> bool {
        self.render_deferred
    }

    pub(crate) fn total_render_deferrals(&self) -> u64 {
        self.total_render_deferrals
    }

    /// Reset only after a successful presentation. A shell/loading surface
    /// cannot make the first battlefield presentation eligible for deferral.
    /// `battlefield_draw` is when a battlefield draw started; its time to
    /// this present feeds the smoothed draw cost (a quarter of each sample),
    /// and that time less `screen_wait`, the draw's wait for a free picture
    /// (`GpuContext::acquire_frame`), the smoothed draw work.
    pub(crate) fn record_presented(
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
    pub(crate) fn draw_work(&self) -> Duration {
        self.draw_work.unwrap_or_default()
    }

    /// Read the same interval used by `should_admit`, for diagnostics.
    pub(crate) fn budget_ms(&self, game_speed: u8, network_fps: Option<u16>) -> Option<f32> {
        pacing_timer(game_speed, network_fps).map(PacingTimer::length_ms)
    }

    pub(crate) fn should_admit(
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
    pub(crate) fn admitted_frame_start_ms(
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

    pub(crate) fn record_admitted_frame(&mut self, frame_start_ms: u64) {
        self.last_frame_start_ms = Some(frame_start_ms as u32);
    }

    /// Give the newly committed picture its own interval. Local frames use
    /// the timer Main_Tick armed before Logic; online frames use their
    /// existing playout deadline, even if a whole turn arrived at once.
    pub(crate) fn commit_motion_frame(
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
                    && (continuous
                        || span.repeat_fits_for_platform(picture_interval, self.draw_work()))
            })
            .map(|span| (native_frame.wrapping_add(1), span));
    }

    pub(crate) fn motion_interval(&self, frame: u32) -> Option<MotionInterval> {
        self.motion_frame
            .filter(|(id, _)| *id == frame)
            .map(|(_, span)| span)
    }

    /// Forget the prior pacing window so the next unpaused frame runs now.
    pub(crate) fn reset_for_immediate_frame(&mut self) {
        self.last_frame_start_ms = None;
        self.motion_frame = None;
    }

    /// Suppress another automatic frame until one full pacing window passes.
    ///
    /// This is for explicit single-step/capture work. Normal match entry and
    /// modal resume use `reset_for_immediate_frame`.
    pub(crate) fn reanchor(&mut self, now_ms: u64) {
        self.last_frame_start_ms = Some(now_ms as u32);
        self.motion_frame = None;
    }

    /// How long from `now_ms` until [`Self::should_admit`] admits the next
    /// frame, zero once it is due, so the frame loop can wake for it instead
    /// of finding it late on its next [`SERVICE_WAKE`]. `None` when no timer
    /// paces the match (GameSpeed 0 never waits) or no frame has run yet.
    pub(crate) fn until_next_frame(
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

    #[cfg(test)]
    fn next_deadline_ms(&self, game_speed: u8) -> Option<u64> {
        let timer = pacing_timer(game_speed, None)?;
        Some(u64::from(timer.due_ms(self.last_frame_start_ms?)))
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

pub(crate) const fn frame_bucket(now_ms: u64) -> u32 {
    (now_ms as u32) >> FRAME_BUCKET_SHIFT
}

/// `WallClock__Get16msBucket @ 0x006C8C40` now.
pub(crate) fn wall_clock_bucket() -> u32 {
    frame_bucket(wall_clock_ms())
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    fn push_receipt(at: Instant, frame: u32) -> SequencedTiming {
        SequencedTiming {
            frame,
            received_at: at,
            frames_per_second: 45,
            clock_epoch: 0,
            turn_frames: crate::net::live_commands::turn_frames(45),
        }
    }

    #[cfg(feature = "dev-overlays")]
    #[test]
    fn debug_speed_steps_within_1x_to_10x_and_resets_for_a_new_world() {
        let mut pacer = LocalFramePacer::new();
        assert_eq!(pacer.change_debug_speed(false), 1);
        for _ in 0..12 {
            pacer.change_debug_speed(true);
        }
        assert_eq!(pacer.debug_speed(), 10);
        pacer.reset_for_new_world();
        assert_eq!(pacer.debug_speed(), 1);
    }

    #[test]
    fn admitting_the_next_tick_keeps_the_committed_motion_clock() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(1_600);
        pacer.commit_motion_frame(14, 2, None, false, FRAME_BUCKET, start + ms(8), 1_608);
        // The next tick is on the simulation thread. Its previous picture
        // keeps its scheduled phase and stops at the known position.
        pacer.record_admitted_frame(1_632);
        let span = pacer.motion_interval(15).unwrap();
        assert_eq!(span.fraction(start + ms(16)), 0.5);
        assert_eq!(span.fraction(start + ms(80)), 1.);
        assert!(pacer.motion_interval(16).is_none());
        pacer.draw_work = Some(ms(12));
        pacer.commit_motion_frame(15, 2, None, false, FRAME_BUCKET, start + ms(40), 1_640);
        let loaded = pacer.motion_interval(16).unwrap();
        assert!(!loaded.repeat_fits(FRAME_BUCKET, pacer.draw_work()));
        assert!(loaded.repeat_fits_horizon(FRAME_BUCKET, pacer.draw_work()));
        assert!(!loaded.repeat_fits_horizon(FRAME_BUCKET, ms(13)));
        assert_eq!(loaded.fraction(start + ms(48)), 0.5);
        pacer.reset_for_new_world();
        assert!(pacer.motion_interval(16).is_none());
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
        assert!(!pacer.online_frame_due(resumed_at, 3, 3, resumed, false));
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
    fn early_receipt_moves_a_late_origin_and_repeated_queries_are_idempotent() {
        let start = Instant::now();
        // Playout runs the 45 Hz turn's two more frames behind receipt.
        let turn = Duration::from_nanos(2 * 1_000_000_000 / 45);
        let mut pacer = LocalFramePacer::new();
        let delayed = push_receipt(start + Duration::from_millis(15), 1);
        assert_eq!(
            pacer.online_frame_decision(delayed.received_at, 1, 1, delayed, false, false),
            OnlineFrameDecision::HoldUntil(delayed.received_at + turn)
        );
        // Frame 2 arrives 15ms before the delayed anchor's schedule. Holding it
        // to that schedule would delay every later frame without any reserve.
        let on_time = push_receipt(start + Duration::from_nanos(1_000_000_000 / 45), 2);
        for _ in 0..2 {
            assert_eq!(
                pacer.online_frame_decision(on_time.received_at, 2, 2, on_time, false, false),
                OnlineFrameDecision::HoldUntil(on_time.received_at + turn)
            );
        }
        assert_eq!(
            pacer.online.as_ref().unwrap().origin_at,
            on_time.received_at
        );
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 0);
        assert_eq!(pacer.online_pacing_status().unwrap().underruns, 0);
        assert_eq!(
            pacer.online.as_ref().unwrap().deadline(1_001),
            on_time.received_at + Duration::from_nanos(999 * 1_000_000_000 / 45) + turn
        );
        let duplicate = push_receipt(on_time.received_at + Duration::from_millis(15), 2);
        pacer.online_frame_decision(duplicate.received_at, 2, 2, duplicate, false, false);
        assert_eq!(
            pacer.online.as_ref().unwrap().origin_at,
            on_time.received_at
        );
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 0);
    }

    #[test]
    fn pushed_jitter_and_underruns_learn_once_with_bounded_reserve_and_slow_decay() {
        let start = Instant::now();
        let tick = Duration::from_nanos(1_000_000_000 / 45);
        let mut pacer = LocalFramePacer::new();
        pacer.online_frame_decision(start, 1, 1, push_receipt(start, 1), false, false);
        let late = push_receipt(start + tick + Duration::from_millis(15), 2);
        pacer.online_frame_decision(late.received_at, 2, 2, late, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 15_000);
        assert_eq!(
            pacer.online.as_ref().unwrap().origin_at,
            start,
            "ordinary jitter must not move the origin"
        );
        pacer.online_frame_decision(late.received_at, 2, 2, late, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 15_000);
        let burst = push_receipt(start + tick * 2 + Duration::from_millis(100), 3);
        pacer.online_frame_decision(burst.received_at, 3, 3, burst, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 20_000);

        pacer.reset_for_new_world();
        pacer.online_frame_decision(start, 1, 1, push_receipt(start, 1), false, false);
        pacer.online_frame_decision(late.received_at, 2, 2, late, false, false);
        let steady = push_receipt(start + Duration::from_nanos(93 * 1_000_000_000 / 45), 94);
        pacer.online_frame_decision(steady.received_at, 94, 94, steady, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 13_000);
        let due = pacer.online.as_ref().unwrap().deadline(95);
        assert_eq!(
            pacer.online_frame_decision(due, 95, 94, steady, false, false),
            OnlineFrameDecision::WaitingForCanonical
        );
        pacer.online_frame_decision(due + Duration::from_millis(2), 95, 94, steady, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().underruns, 1);
        let arrived = push_receipt(due + Duration::from_millis(30), 95);
        pacer.online_frame_decision(arrived.received_at, 95, 95, arrived, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 20_000);
    }

    /// The match report times each frame wait from the frame's deadline to
    /// its socket receipt.
    #[test]
    fn underrun_waits_are_timed_from_the_deadline_to_the_frame_receipt() {
        let start = Instant::now();
        let mut pacer = LocalFramePacer::new();
        let first = push_receipt(start, 1);
        pacer.online_frame_decision(start, 1, 1, first, false, false);
        // Frame 2 arrives 30 ms late; asking again while it is missing
        // starts no second wait.
        let due = pacer.online.as_ref().unwrap().deadline(2);
        for now in [due, due + Duration::from_millis(2)] {
            assert_eq!(
                pacer.online_frame_decision(now, 2, 1, first, false, false),
                OnlineFrameDecision::WaitingForCanonical
            );
        }
        let second = push_receipt(due + Duration::from_millis(30), 2);
        pacer.online_frame_decision(second.received_at, 2, 2, second, false, false);
        // Frame 3 is 5 ms late.
        let due = pacer.online.as_ref().unwrap().deadline(3);
        pacer.online_frame_decision(due, 3, 2, second, false, false);
        let third = push_receipt(due + Duration::from_millis(5), 3);
        pacer.online_frame_decision(third.received_at, 3, 3, third, false, false);
        // Frame 4's wait ends in a recovery: counted, not timed.
        let due = pacer.online.as_ref().unwrap().deadline(4);
        pacer.online_frame_decision(due, 4, 3, third, false, false);
        let fourth = push_receipt(due + Duration::from_millis(500), 4);
        pacer.online_frame_decision(fourth.received_at, 4, 4, fourth, false, true);
        let status = pacer.online_pacing_status().unwrap();
        assert_eq!(status.underruns, 3);
        assert_eq!(status.underrun_wait_micros, 35_000);
        assert_eq!(status.max_underrun_wait_micros, 30_000);
    }

    #[test]
    fn pushed_reserve_decays_across_render_paced_catch_up_bursts() {
        let start = Instant::now();
        let tick = Duration::from_nanos(1_000_000_000 / 45);
        let mut pacer = LocalFramePacer::new();
        pacer.online_frame_decision(start, 1, 1, push_receipt(start, 1), false, false);
        let late = push_receipt(start + tick + Duration::from_millis(15), 2);
        pacer.online_frame_decision(late.received_at, 2, 2, late, false, false);
        assert_eq!(pacer.online_pacing_status().unwrap().reserve_micros, 15_000);
        // A 15Hz renderer services three on-time frames per pass, so every
        // pass starts a short catch-up. Six seconds must still decay.
        let mut next = 3;
        for pass in 1..=90 {
            let frontier = 2 + pass * 3;
            let receipt = push_receipt(start + tick * (frontier - 1), frontier);
            let now = receipt.received_at + Duration::from_millis(1);
            while next <= frontier
                && pacer
                    .online_frame_decision(now, next, frontier, receipt, false, false)
                    .admits()
            {
                next += 1;
            }
        }
        assert!(next > 260, "the passes kept up");
        assert!(pacer.online_pacing_status().unwrap().reserve_micros <= 10_000);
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
        assert!(pacer.online_frame_due(bulk.received_at, 18, 20, bulk, true));
        assert!(!pacer.online_frame_due(bulk.received_at, 19, 20, bulk, true));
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

    /// At 45 Hz the relay sends three frames a turn, together when the last
    /// is due: playout spreads them a frame apart, a turn's span behind, and
    /// only frames past a turn and one more are a backlog.
    #[test]
    fn a_three_frame_turn_plays_evenly_and_catches_up_only_past_the_turn() {
        use OnlineFrameDecision::*;
        let start = Instant::now();
        let tick = Duration::from_nanos(1_000_000_000 / 45);
        let mut pacer = LocalFramePacer::new();
        let turn = push_receipt(start, 3);
        let mut decisions = Vec::new();
        for (now, next) in [(start, 1), (start, 2), (start + tick, 2), (start + tick, 3)] {
            decisions.push(pacer.online_frame_decision(now, next, 3, turn, false, false));
        }
        assert_eq!(
            decisions,
            [
                Run,
                HoldUntil(start + tick),
                Run,
                HoldUntil(start + tick * 2)
            ]
        );
        let mut pacer = LocalFramePacer::new();
        let ahead = push_receipt(start, 4);
        assert_eq!(
            pacer.online_frame_decision(start, 1, 4, ahead, false, false),
            Run
        );
        let mut pacer = LocalFramePacer::new();
        let backlog = push_receipt(start, 5);
        assert_eq!(
            pacer.online_frame_decision(start, 1, 5, backlog, false, false),
            CatchUp
        );
    }

    #[test]
    fn online_render_continuation_is_bounded_and_resets_only_on_present() {
        let now = crate::util::time::Instant::now();
        let mut pacer = LocalFramePacer::new();
        assert!(
            !pacer.defer_online_render(now, 8, true, Some((10, 100))),
            "first surface must present"
        );
        pacer.record_presented(now, Some(now), Duration::ZERO);
        assert!(pacer.defer_online_render(now, 32, true, Some((42, 400))));
        assert!(pacer.render_deferred());
        pacer.clear_render_continuation();
        assert!(
            !pacer.render_deferred(),
            "hidden/ineligible windows cancel the queued continuation"
        );
        assert_eq!(pacer.total_render_deferrals(), 1);
        assert!(pacer.defer_online_render(now, 32, true, Some((74, 400))));
        assert!(pacer.defer_online_render(now, 32, true, Some((106, 400))));
        assert!(
            !pacer.defer_online_render(now, 32, true, Some((138, 400))),
            "128 ticks force a present, below the 256-frame checksum history"
        );
        pacer.clear_render_continuation();
        assert!(
            !pacer.defer_online_render(now, 1, true, Some((139, 400))),
            "a failed acquisition cannot reset the budget"
        );
        pacer.record_presented(now, Some(now), Duration::ZERO);
        assert!(pacer.defer_online_render(now, 1, true, Some((44, 100))));
        assert!(!pacer.defer_online_render(
            now + std::time::Duration::from_millis(50),
            1,
            true,
            Some((45, 100))
        ));
        pacer.record_presented(now, None, Duration::ZERO);
        assert!(
            !pacer.defer_online_render(now, 1, true, Some((45, 100))),
            "a loading surface does not replace the first battlefield present"
        );
        pacer.record_presented(now, Some(now), Duration::ZERO);
        for _ in 0..8 {
            assert!(
                pacer.defer_online_render(now, 1, true, Some((45, 100))),
                "short chunks alone never force a present"
            );
        }
    }

    /// The draw waits for every frame the playout schedule has made due, not
    /// only for a backlog: with one 45 Hz turn received on time, its first
    /// frame is due at once and its second a frame later.
    #[test]
    fn an_on_time_frame_is_due_without_a_backlog() {
        let start = Instant::now();
        let tick = Duration::from_nanos(1_000_000_000 / 45);
        let pacer = LocalFramePacer::new();
        let turn = push_receipt(start, 3);
        assert!(pacer.online_frame_due(start, 1, 3, turn, false));
        assert!(!pacer.online_frame_due(start, 2, 3, turn, false));
        assert!(pacer.online_frame_due(start + tick, 2, 3, turn, false));
    }

    /// The picture may stand four recent draw times, at least 50 ms; each
    /// draw moves the smoothed time a quarter of the way.
    #[test]
    fn online_render_standing_is_four_recent_draw_times_at_least_50_ms() {
        let ms = Duration::from_millis;
        let mut pacer = LocalFramePacer::new();
        let mut now = Instant::now();
        // Draws of 5 ms, then 85 ms twice: smoothed 5, 25 and 40 ms. The
        // wait for the screen counts, as it is part of the time to present.
        for (draw, standing) in [(5, 50), (85, 100), (85, 160)] {
            let presented = now + ms(draw);
            pacer.record_presented(presented, Some(now), ms(draw));
            let before = presented + ms(standing - 1);
            assert!(pacer.defer_online_render(before, 1, true, Some((10, 20))));
            let at = presented + ms(standing);
            assert!(!pacer.defer_online_render(at, 1, true, Some((10, 20))));
            now = at;
        }
    }

    /// With VSync the main thread waits for a free picture inside the draw,
    /// for most of a refresh once two are queued. That wait is not the
    /// draw's work, which a scrolling view weighs against half a refresh.
    #[test]
    fn the_wait_for_the_screen_is_not_draw_work() {
        let ms = Duration::from_millis;
        let mut pacer = LocalFramePacer::new();
        let started = Instant::now();
        pacer.record_presented(started + ms(7), Some(started), ms(6));
        assert_eq!(pacer.draw_work(), ms(1));
        assert_eq!(pacer.draw_cost, Some(ms(7)));
    }

    #[test]
    fn online_render_continuation_requires_completed_work_and_next_canonical_frame() {
        let now = crate::util::time::Instant::now();
        for (completed, last_completed, next) in [
            (0, true, Some((10, 20))),
            (1, false, Some((10, 20))),
            (1, true, None), // offline, focus/modal/terminal, or exact-step exclusion
            (1, true, Some((0, 20))),
            (1, true, Some((21, 20))),
        ] {
            let mut pacer = LocalFramePacer::new();
            pacer.record_presented(now, Some(now), Duration::ZERO);
            assert!(!pacer.defer_online_render(now, completed, last_completed, next));
        }
    }

    #[test]
    fn canonical_frontier_admits_buffered_ticks_without_a_local_timer_and_bounds_work() {
        assert!(
            LocalFramePacer::admits_canonical_frame(0, 0),
            "startup keeps polling"
        );
        assert!(LocalFramePacer::admits_canonical_frame(17, 19));
        assert!(LocalFramePacer::admits_canonical_frame(19, 19));
        assert!(
            !LocalFramePacer::admits_canonical_frame(20, 19),
            "no missing frame is skipped"
        );
        assert!(LocalFramePacer::permits_catch_up(
            7,
            std::time::Duration::from_millis(7),
            false
        ));
        assert!(!LocalFramePacer::permits_catch_up(
            8,
            std::time::Duration::ZERO,
            false
        ));
        assert!(!LocalFramePacer::permits_catch_up(
            1,
            std::time::Duration::from_millis(8),
            false
        ));
    }

    /// VERA watching: a catching-up watcher's service goes on past 8 frames
    /// and 8 ms, to 50 ms, so a big battle's minutes are not played at one
    /// frame a picture (docs/Networking.md "Watching").
    #[test]
    fn a_catching_up_watcher_runs_long_passes() {
        let mut pacer = LocalFramePacer::new();
        let started = Instant::now();
        let later = started + std::time::Duration::from_millis(20);
        pacer.begin_service_pass(started, 8, true);
        assert!(pacer.catch_up_continues(later));
        assert!(!pacer.catch_up_continues(started + std::time::Duration::from_millis(50)));
        pacer.begin_service_pass(started, 8, false);
        assert!(!pacer.catch_up_continues(started));
    }

    #[test]
    fn network_fps_uses_millisecond_timer_and_resets_for_rematch() {
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(17);
        assert!(!pacer.should_admit(38, 0, Some(45), false));
        assert!(pacer.should_admit(39, 6, Some(45), false));
        assert_eq!(pacer.budget_ms(0, Some(45)), Some(22.0));
        assert!(!pacer.should_admit(49, 0, Some(0), false));
        assert!(pacer.should_admit(50, 0, Some(0), false));
        pacer.record_admitted_frame(u64::from(u32::MAX - 7));
        assert!(pacer.should_admit(8, 6, Some(60), false));
        pacer.reset_for_immediate_frame();
        assert!(pacer.should_admit(8, 6, Some(30), false));
    }

    /// Frames admitted over `duration_ms` by one pass per display refresh,
    /// each running its due frames as `service_match_runtime` does.
    fn frames_at_refresh(
        hz: u64,
        duration_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
    ) -> u32 {
        let mut pacer = LocalFramePacer::new();
        let mut frames = 0;
        for pass in 0..=duration_ms * hz / 1000 {
            let now = 1_000 + pass * 1000 / hz;
            let mut attempts = 0;
            while pacer.should_admit(now, game_speed, network_fps, false)
                && LocalFramePacer::permits_catch_up(attempts, std::time::Duration::ZERO, false)
            {
                let start = pacer.admitted_frame_start_ms(now, game_speed, network_fps);
                pacer.record_admitted_frame(start);
                frames += 1;
                attempts += 1;
            }
        }
        frames
    }

    #[test]
    fn a_60_hz_refresh_keeps_the_native_timer_cadence() {
        // 45 FPS arms 22 ms (55D55E): frames start at 1000 + 22k up to 4000.
        assert_eq!(frames_at_refresh(60, 3_000, 0, Some(45)), 137);
        // GameSpeed 2 waits two buckets (55D7BC): buckets 62, 64, ..., 250.
        assert_eq!(frames_at_refresh(60, 3_000, 2, None), 95);
    }

    #[test]
    fn a_60_hz_refresh_runs_intervals_shorter_than_a_refresh() {
        // GameSpeed 1 waits one bucket: buckets 62, 63, ..., 250.
        assert_eq!(frames_at_refresh(60, 3_000, 1, None), 189);
        // 60 FPS arms 16 ms: frames start at 1000 + 16k up to 4000.
        assert_eq!(frames_at_refresh(60, 3_000, 0, Some(60)), 188);
    }

    #[test]
    fn ninety_ticks_keeps_its_rate_offline_and_on_lan_at_sixty_hz_refresh() {
        let speed = crate::sim::game_options::GAME_SPEED_90_TPS;
        assert_eq!(frames_at_refresh(60, 3_000, speed, None), 271);
        assert_eq!(frames_at_refresh(60, 3_000, speed, Some(90)), 271);
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(1_000);
        assert!(!pacer.should_admit(1_011, speed, None, false));
        assert!(pacer.should_admit(1_012, speed, None, false));
        assert_eq!(pacer.admitted_frame_start_ms(1_017, speed, None), 1_012);
        assert!(!pacer.should_admit(1_012, speed, None, true));
        pacer.record_admitted_frame(1_012);
        pacer.record_admitted_frame(u64::from(u32::MAX - 7));
        assert!(pacer.should_admit(8, speed, None, false));
    }

    #[test]
    fn a_frame_late_by_a_whole_interval_restarts_from_now() {
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(1_000);
        assert_eq!(pacer.admitted_frame_start_ms(1_030, 0, Some(45)), 1_022);
        assert_eq!(pacer.admitted_frame_start_ms(1_054, 0, Some(45)), 1_054);
        // A one-bucket interval still forgives one 60 Hz refresh gap.
        assert_eq!(pacer.admitted_frame_start_ms(1_030, 1, None), 1_008);
        assert_eq!(pacer.admitted_frame_start_ms(1_040, 1, None), 1_040);
        assert_eq!(pacer.admitted_frame_start_ms(1_050, 3, None), 1_040);
        assert_eq!(pacer.admitted_frame_start_ms(1_090, 3, None), 1_090);
        pacer.record_admitted_frame(u64::from(u32::MAX - 7));
        assert_eq!(pacer.admitted_frame_start_ms(20, 0, Some(45)) as u32, 14);
    }
    #[test]
    fn wall_clock_process_probe() {
        if std::env::var_os("VERA20K_PACING_CLOCK_PROBE").is_some() {
            println!("VERA20K_PACING_CLOCK_MS={}", wall_clock_ms());
        }
    }

    #[test]
    fn wall_clock_continues_between_processes() {
        // Raw Mouse-saved Flash timestamps use the same clock after a cold
        // process restart. A new process must not install its own epoch.
        let before = wall_clock_ms() as u32;
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "app::match_runtime::frame_pacer::tests::wall_clock_process_probe",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("VERA20K_PACING_CLOCK_PROBE", "1")
            .output()
            .unwrap();
        let after = wall_clock_ms() as u32;
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let child: u64 = stdout
            .split_once("VERA20K_PACING_CLOCK_MS=")
            .expect("child clock sample")
            .1
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let child = child as u32;
        assert!(
            child.wrapping_sub(before) <= after.wrapping_sub(before),
            "new process clock {child} outside parent samples {before}..{after}"
        );
    }

    #[test]
    fn only_a_services_last_frame_has_no_pass_behind_it() {
        let started = Instant::now();
        let at = |millis| started + Duration::from_millis(millis);
        // GameSpeed 0 never waits, so a frame is always due: the budget
        // alone ends the service, after eight passes or eight milliseconds.
        let mut pacer = LocalFramePacer::new();
        assert!(!pacer.another_pass_follows(started, 0, 0, None));
        pacer.begin_service_pass(started, 0, false);
        assert!(pacer.another_pass_follows(started, 0, 0, None));
        pacer.begin_service_pass(started, 7, false);
        assert!(!pacer.another_pass_follows(started, 0, 0, None));
        // A frame takes the smaller of its last inline and lent times.
        pacer.begin_service_pass(started, 0, false);
        pacer.record_frame_cost(Duration::from_millis(9), true);
        assert!(!pacer.another_pass_follows(started, 0, 0, None));
        pacer.record_frame_cost(Duration::from_millis(5), false);
        assert_eq!(pacer.expected_frame_cost(), Duration::from_millis(5));
        assert!(pacer.another_pass_follows(at(2), 0, 0, None));
        assert!(!pacer.another_pass_follows(at(3), 0, 0, None));
        pacer.end_service();
        assert!(!pacer.another_pass_follows(started, 0, 0, None));

        // A timed speed's frame admitted on time has nothing due behind it.
        let mut paced = LocalFramePacer::new();
        paced.begin_service_pass(started, 0, false);
        paced.record_admitted_frame(32);
        assert!(!paced.another_pass_follows(started, 32, 1, None));
        assert!(paced.another_pass_follows(started, 32 + FRAME_BUCKET_MS, 1, None));
    }

    /// Online, the relay's frontier admits the next frame, not the local
    /// timer: a frame the relay has sealed is caught up in another pass, and
    /// one beyond its frontier is not.
    #[test]
    fn an_online_frame_the_relay_sealed_has_another_pass_behind_it() {
        let started = Instant::now();
        let mut pacer = LocalFramePacer::new();
        pacer.begin_service_pass(started, 0, false);
        let receipt = push_receipt(started, 40);
        assert!(pacer.another_online_pass_follows(started, 11, 40, Some((receipt, false))));
        assert!(!pacer.another_online_pass_follows(started, 41, 40, Some((receipt, false))));
        // Without the online clock (a pause), the frontier alone decides.
        assert!(pacer.another_online_pass_follows(started, 11, 40, None));
        assert!(!pacer.another_online_pass_follows(started, 41, 40, None));
        pacer.begin_service_pass(started, 7, false);
        assert!(!pacer.another_online_pass_follows(started, 11, 40, Some((receipt, false))));
    }

    #[test]
    fn timed_speeds_require_the_exact_bucket_distance() {
        for speed in MIN_TIMED_GAME_SPEED..=MAX_TIMED_GAME_SPEED {
            let mut pacer = LocalFramePacer::new();
            pacer.record_admitted_frame(32);
            let deadline = 32 + u64::from(speed) * FRAME_BUCKET_MS;
            assert!(!pacer.should_admit(deadline - 1, speed, None, false));
            assert!(pacer.should_admit(deadline, speed, None, false));
            assert_eq!(pacer.next_deadline_ms(speed), Some(deadline));
        }
    }

    /// The frame loop wakes for the next frame instead of finding it late on
    /// a service wake: the time left runs out in the bucket where
    /// `should_admit` first admits the frame.
    #[test]
    fn the_time_to_the_next_frame_ends_where_it_is_admitted() {
        let mut pacer = LocalFramePacer::new();
        // No frame has run yet: nothing to wait for.
        assert_eq!(pacer.until_next_frame(40, 2, None), None);
        pacer.record_admitted_frame(32);
        // GameSpeed 2 is two 16 ms buckets: due at 64.
        let left = |now_ms| pacer.until_next_frame(now_ms, 2, None);
        assert_eq!(left(40), Some(Duration::from_millis(24)));
        assert!(!pacer.should_admit(63, 2, None, false));
        assert_eq!(left(63), Some(Duration::from_millis(1)));
        assert!(pacer.should_admit(64, 2, None, false));
        assert_eq!(left(64), Some(Duration::ZERO));
        assert_eq!(left(90), Some(Duration::ZERO));
        // GameSpeed 0 never waits.
        assert_eq!(pacer.until_next_frame(40, 0, None), None);
    }

    #[test]
    fn native_signed_bucket_subtraction_stalls_at_uptime_rollover() {
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(u64::from(u32::MAX - 7));

        assert!(!pacer.should_admit(u64::from(u32::MAX) + 1, 1, None, false));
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
    fn multiplayer_clock_preserves_native_pause_and_resume_intent() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(0);
        clock.set_multiplayer_paused(true, 10 << 4);
        clock.pause(20 << 4); // A native hold enters while the relay is paused.
        clock.set_multiplayer_paused(false, 30 << 4);
        assert_eq!(clock.elapsed_buckets(40 << 4), 10);
        clock.set_multiplayer_paused(true, 40 << 4);
        // A native hold ends during the shared pause. Audio remains paused,
        // while this production owner must remember the elapsed resume.
        crate::app::match_runtime::scenario_pause::resume_with_owners(
            &mut clock,
            None,
            false,
            true,
            50 << 4,
        );
        assert_eq!(clock.elapsed_buckets(60 << 4), 10);
        clock.set_multiplayer_paused(false, 70 << 4);
        assert_eq!(clock.elapsed_buckets(80 << 4), 20);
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
}
