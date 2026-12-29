//! App-owned network quality statistics for one online (relay-sequenced)
//! match: catch-up, ordered delivery, local cost and relay pacing.
//!
//! Wall-clock observations only; the deterministic simulation never reads
//! them. A world install resets them, the match's transport return closes
//! them (logged once as `Network quality:` and handed to the lobby's
//! `finish`), and the closed report stays for the external launch result
//! until the next install.

use std::collections::BTreeMap;

use crate::net::live_commands::{
    ClientLinkStats, DeliveryCounters, LinkState, NetworkRecoveryStatus,
};
use crate::ui::game_screen::GameScreen;
use crate::util::match_exit::Stage;
use crate::util::time::{Duration, Instant};

/// Fixed-width millisecond histogram: 0.25 ms buckets up to 256 ms, then one
/// overflow bucket. A whole match fits in a few KiB.
#[derive(Debug, Default)]
struct MsHistogram {
    counts: Vec<u32>,
    samples: u64,
}

const BUCKETS_PER_MS: f32 = 4.0;
const HISTOGRAM_BUCKETS: usize = 1024;

impl MsHistogram {
    fn record(&mut self, ms: f32) {
        if self.counts.is_empty() {
            self.counts = vec![0; HISTOGRAM_BUCKETS + 1];
        }
        let bucket = ((ms.max(0.0) * BUCKETS_PER_MS) as usize).min(HISTOGRAM_BUCKETS);
        self.counts[bucket] = self.counts[bucket].saturating_add(1);
        self.samples += 1;
    }

    /// The upper edge of the bucket holding the `fraction` quantile, in ms.
    fn quantile(&self, fraction: f64) -> Option<f32> {
        if self.samples == 0 {
            return None;
        }
        let rank = ((self.samples as f64) * fraction).ceil().max(1.0) as u64;
        let mut seen = 0u64;
        for (bucket, &count) in self.counts.iter().enumerate() {
            seen += u64::from(count);
            if seen >= rank {
                return Some((bucket + 1) as f32 / BUCKETS_PER_MS);
            }
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct NetworkQualityReport {
    /// Time the record watched the match in play; its catch-up, unfocused and
    /// slowed times are parts of it.
    pub played_seconds: f64,
    pub catch_up: CatchUpReport,
    pub network: DeliveryReport,
    pub performance: PerformanceReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub experience: Option<ExperienceReport>,
    pub pacing: PacingReport,
    pub outcome: OutcomeReport,
    /// Coarse OS and CPU architecture tag (e.g. `windows-x64`, `macos-arm64`,
    /// `wasm`); optional for older lobbies.
    pub platform: Option<&'static str>,
    /// Active simulation tick rate in frames per second.
    pub game_speed: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CatchUpReport {
    pub episodes: u32,
    pub seconds: f64,
    /// Frames the relay had sealed past the local simulation, at most.
    pub max_backlog_frames: u32,
    pub skipped_draws: u64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DeliveryReport {
    pub gaps: u64,
    pub repair_pulls: u64,
    /// First transmission of a local batch to receipt of its sealed frame.
    pub command_round_trip_ms: Option<RoundTripReport>,
    /// The playout reserve the pacer learned from late receipts, at most.
    pub max_jitter_reserve_ms: f64,
    pub underruns: u64,
    /// How late the waited-for frames arrived after their deadlines, summed
    /// and at most. A wait that ends in a recovery is counted, not timed.
    pub underrun_wait_ms: f64,
    pub max_underrun_wait_ms: f64,
    /// The relay hop as the relay client measured it; null without one.
    pub link: Option<LinkReport>,
}

/// One match's relay hop from the adaptive transport's own measurements
/// (`services/relay/adaptive-transport/spec.md` §10.1).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LinkReport {
    /// Median smoothed round trip to the relay.
    pub rtt_ms_p50: Option<u32>,
    /// Highest smoothed uplink loss.
    pub max_up_loss_permille: u16,
    /// Time the uplink spent lossy and congested (spec §5.2).
    pub up_lossy_seconds: f64,
    pub up_congested_seconds: f64,
    /// Resend timeouts of unacknowledged local batches (spec §4.5).
    pub rto_timeouts: u64,
    /// Stream gaps the relay's repeats or resends closed before any Pull.
    pub gaps_repaired_by_push: u64,
    /// Highest smoothed arrival jitter of the relay's new turns (spec §4.8).
    pub max_arrival_jitter_ms: f64,
}

impl From<&ClientLinkStats> for LinkReport {
    fn from(link: &ClientLinkStats) -> Self {
        let seconds = |state: LinkState| link.uplink_state_ms[state.index()] as f64 / 1000.0;
        Self {
            rtt_ms_p50: link.srtt_p50_ms,
            max_up_loss_permille: link.up_loss_permille_max,
            up_lossy_seconds: seconds(LinkState::Lossy),
            up_congested_seconds: seconds(LinkState::Congested),
            rto_timeouts: link.rto_timeouts,
            gaps_repaired_by_push: link.gaps_repaired_by_push,
            max_arrival_jitter_ms: link.jitter_max_us as f64 / 1000.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct RoundTripReport {
    pub mean: u64,
    pub max: u64,
    pub samples: u64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PerformanceReport {
    pub tick_ms_p50: Option<f32>,
    pub tick_ms_p99: Option<f32>,
    /// Presents per second while the picture keeps moving; a standing
    /// picture ends an interval (`NetworkQualityStats::picture_stood`).
    pub fps_p50: Option<f32>,
    /// The slowest twentieth of presented frames.
    pub fps_p5: Option<f32>,
    pub unfocused_seconds: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PacingReport {
    pub slowdowns: u32,
    /// The House named by each slowdown marker, in order.
    pub slowed_by: Vec<i8>,
    pub slowed_seconds: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct OutcomeReport {
    pub desync_frame: Option<u32>,
    pub reconnects: u32,
    pub started: bool,
    pub failure: Option<&'static str>,
    /// Each part of the start this game offered the relay, as long as the
    /// match has not started: two games' reports of one match differ in the
    /// part that differs.
    pub start_hash: Option<BTreeMap<&'static str, String>>,
    /// Subsystem digests captured at the deterministic desync barrier frame
    /// when a mid-match desync halts the game.
    pub desync_hash: Option<BTreeMap<&'static str, String>>,
}

/// Live values for the telemetry dashboard.
#[derive(Debug, Clone, Copy, Default)]
pub struct NetworkQualityLive {
    pub backlog_frames: u32,
    pub catching_up: bool,
    pub skipped_draws: u64,
    pub relay_slowed: bool,
}

// A slowdown list longer than this is still counted, not listed.
const MAX_SLOWED_BY: usize = 64;

/// Wall-clock diagnostics for an online match. Long intervals can have many
/// causes, so retain simulation and drawing evidence independently.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ExperienceReport {
    pub blocked_ms: Option<u64>,
    pub tick_intervals: u32,
    pub tick_gaps_250: u32,
    pub tick_gaps_1000: u32,
    pub tick_gap_max_ms: u32,
    pub frame_intervals: u32,
    pub frame_gaps_100: u32,
    pub frame_gaps_250: u32,
    pub frame_gap_max_ms: u32,
    pub peak_units: Option<u32>,
    pub speed: SpeedReport,
}

/// How slow the relay ran the match for a player who fell behind, and what
/// this game's time went to while it was behind itself.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SpeedReport {
    /// The relay's lowest frame rate while it ran the match slower than its
    /// game speed, and the average over that time (`slowed_seconds`).
    pub slowed_fps_min: Option<u16>,
    pub slowed_fps_mean: Option<f64>,
    /// How long this game was behind, each time from when it last kept up,
    /// and the parts of that time ([`Behind`]).
    pub behind_ms: u64,
    pub behind_tick_ms: u64,
    pub behind_draw_ms: u64,
    pub behind_screen_ms: u64,
    pub behind_network_ms: u64,
    /// The refresh rate of the last screen the window was on, if its system
    /// says.
    pub refresh_hz: Option<f64>,
    pub vsync: bool,
}

#[derive(Debug, Default)]
struct Intervals {
    previous: Option<Instant>,
    samples: u32,
    short: u32,
    long: u32,
    max_ms: u32,
}

impl Intervals {
    fn record(&mut self, now: Instant, short_ms: u32, long_ms: u32) {
        let Some(last) = self.previous.replace(now) else {
            return;
        };
        let ms = u32::try_from(now.saturating_duration_since(last).as_millis()).unwrap_or(u32::MAX);
        self.samples = self.samples.saturating_add(1);
        self.short = self.short.saturating_add(u32::from(ms >= short_ms));
        self.long = self.long.saturating_add(u32::from(ms >= long_ms));
        self.max_ms = self.max_ms.max(ms);
    }
}

/// Time this game was behind and its parts. A tick on the simulation thread
/// runs beside a draw, so the parts can add up to more than the whole.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Behind {
    time: Duration,
    /// Game ticks on either thread, and the match service around them.
    ticks: Duration,
    /// Drawing pictures, without the wait for a free one.
    draws: Duration,
    /// Waiting for a free picture: for the screen's refresh with VSync, or
    /// for the graphics card.
    screen: Duration,
    /// Waiting for a due frame from the relay.
    network: Duration,
}

/// One pass of the match service, for [`Speed::observe`].
#[derive(Debug, Clone, Copy)]
struct SpeedPass {
    now: Instant,
    /// Since the pass before it.
    elapsed: Duration,
    /// What the pass itself took.
    service: Duration,
    /// The frames waiting here, if they say how fast this PC runs the match.
    waiting: Option<u32>,
    /// The next frame is overdue and has not arrived.
    late: bool,
    /// The relay's frame rate, and whether that is below the game speed.
    rate: u16,
    slowed: bool,
}

#[derive(Debug, Default)]
struct Speed {
    slowed_min: Option<u16>,
    /// Frames the relay ran while it slowed the match.
    slowed_frames: f64,
    behind: Behind,
    /// The time since this game last kept up. It joins `behind` once the
    /// game counts as behind, so what made it fall behind is included.
    recent: Behind,
    waiting_since: Option<Instant>,
    counted: bool,
    refresh_millihertz: Option<u32>,
    vsync: bool,
}

impl Speed {
    /// Frames that wait this long make a game behind, and as many as
    /// [`Self::observe`] asks for: the relay's own rule
    /// (`vera20k_relay_protocol::PaceLag`), so this is the time that can
    /// slow a match.
    const BEHIND_AFTER: Duration = Duration::from_secs(2);

    fn observe(&mut self, pass: SpeedPass) {
        if pass.slowed {
            self.slowed_min = Some(self.slowed_min.map_or(pass.rate, |min| min.min(pass.rate)));
            self.slowed_frames += f64::from(pass.rate) * pass.elapsed.as_secs_f64();
        }
        self.recent.time += pass.elapsed;
        self.recent.ticks += pass.service;
        if pass.late {
            self.recent.network += pass.elapsed;
        }
        let backlog = u32::from(pass.rate / 8).max(4);
        if pass.waiting.is_some_and(|waiting| waiting >= backlog) {
            let since = *self.waiting_since.get_or_insert(pass.now);
            self.counted |= pass.now.saturating_duration_since(since) >= Self::BEHIND_AFTER;
            return;
        }
        // The frames behind a late one arrive with it.
        if self.counted || !pass.late {
            self.behind = self.behind();
            self.recent = Behind::default();
        }
        self.waiting_since = None;
        self.counted = false;
    }

    fn behind(&self) -> Behind {
        let (all, recent) = (self.behind, self.recent);
        if !self.counted {
            return all;
        }
        Behind {
            time: all.time + recent.time,
            ticks: all.ticks + recent.ticks,
            draws: all.draws + recent.draws,
            screen: all.screen + recent.screen,
            network: all.network + recent.network,
        }
    }

    /// `slowed` is how long the relay slowed the match.
    fn report(&self, slowed: Duration) -> SpeedReport {
        let behind = self.behind();
        let ms = |time: Duration| time.as_millis() as u64;
        let slowed = slowed.as_secs_f64();
        SpeedReport {
            slowed_fps_min: self.slowed_min.filter(|_| slowed > 0.0),
            slowed_fps_mean: (slowed > 0.0)
                .then(|| (self.slowed_frames / slowed * 10.0).round() / 10.0),
            behind_ms: ms(behind.time),
            behind_tick_ms: ms(behind.ticks),
            behind_draw_ms: ms(behind.draws),
            behind_screen_ms: ms(behind.screen),
            behind_network_ms: ms(behind.network),
            refresh_hz: self
                .refresh_millihertz
                .map(|millihertz| f64::from(millihertz) / 1000.0),
            vsync: self.vsync,
        }
    }
}

#[derive(Debug, Default)]
struct Experience {
    foreground: bool,
    ticks: Intervals,
    frames: Intervals,
    blocked_micros: Option<u64>,
    peak_units: Option<u32>,
    sampled_at: Option<Instant>,
    speed: Speed,
}

impl Experience {
    fn observe(&mut self, foreground: bool) {
        self.foreground = foreground;
        if !foreground {
            self.ticks.previous = None;
            self.frames.previous = None;
        }
    }

    fn tick(&mut self, now: Instant) {
        if self.foreground {
            self.ticks.record(now, 250, 1000);
        }
    }

    fn present(&mut self, now: Instant) {
        if self.foreground {
            self.frames.record(now, 100, 250);
        }
    }

    // Use the observer totals already maintained by each house, minus its
    // buildings. There is no scan of the units or change to the simulation.
    fn sample_units(&mut self, now: Instant, count: impl FnOnce() -> u32) {
        if self
            .sampled_at
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(1))
        {
            return;
        }
        self.sampled_at = Some(now);
        self.peak_units = Some(self.peak_units.unwrap_or(0).max(count()));
    }

    fn report(&self, played: Duration, slowed: Duration) -> Option<ExperienceReport> {
        if self.peak_units.is_none() && self.ticks.samples == 0 && self.frames.samples == 0 {
            return None;
        }
        // A clock spanning a suspended observation period cannot be
        // compared with the shorter observed play time.
        let blocked_ms = self
            .blocked_micros
            .map(|us| us / 1000)
            .filter(|&ms| u128::from(ms) <= played.as_millis());
        Some(ExperienceReport {
            blocked_ms,
            tick_intervals: self.ticks.samples,
            tick_gaps_250: self.ticks.short,
            tick_gaps_1000: self.ticks.long,
            tick_gap_max_ms: self.ticks.max_ms,
            frame_intervals: self.frames.samples,
            frame_gaps_100: self.frames.short,
            frame_gaps_250: self.frames.long,
            frame_gap_max_ms: self.frames.max_ms,
            peak_units: self.peak_units,
            speed: self.speed.report(slowed),
        })
    }
}

fn mobile_units(sim: &crate::sim::world::Simulation) -> u32 {
    sim.houses()
        .order()
        .iter()
        .filter_map(|id| {
            let house = sim.houses().get(id)?;
            if house.multiplay_passive() || sim.session().is_observer_house(*id) {
                return None;
            }
            let tracking = house.tracking();
            Some(
                tracking
                    .observer_units()
                    .saturating_sub(tracking.buildings())
                    .max(0) as u32,
            )
        })
        .fold(0, u32::saturating_add)
}

#[derive(Debug, Default)]
pub struct NetworkQualityStats {
    experience: Experience,
    active: bool,
    last_pass: Option<Instant>,
    deferrals_at_start: u64,
    live: NetworkQualityLive,
    catch_up_episodes: u32,
    catch_up: Duration,
    max_backlog_frames: u32,
    max_reserve_micros: u32,
    underruns: u64,
    underrun_wait_micros: u64,
    max_underrun_wait_micros: u64,
    played: Duration,
    unfocused: Duration,
    slowed: Duration,
    reconnecting: bool,
    reconnects: u32,
    slowdowns: u32,
    slowed_by: Vec<i8>,
    delivery: DeliveryCounters,
    /// What ended the match for this game alone.
    failure: Option<&'static str>,
    start_parts: Vec<(&'static str, u64)>,
    desync_parts: Vec<(&'static str, u64)>,
    platform: Option<&'static str>,
    game_speed: Option<u16>,
    tick_ms: MsHistogram,
    frame_ms: MsHistogram,
    last_present: Option<Instant>,
    closed: Option<NetworkQualityReport>,
}

/// Coarse OS + CPU architecture tag matching the lobby's `platformTag` rule
/// (`^[a-z0-9_-]{1,24}$`).
pub const fn current_platform() -> &'static str {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        "wasm"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows-x64"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "windows-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "macos-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "macos-x64"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x64"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "linux-arm64"
    }
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    {
        "android-arm64"
    }
    #[cfg(all(target_os = "android", target_arch = "x86_64"))]
    {
        "android-x64"
    }
    #[cfg(not(any(
        all(target_arch = "wasm32", target_os = "unknown"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "android", target_arch = "aarch64"),
        all(target_os = "android", target_arch = "x86_64"),
    )))]
    {
        "other"
    }
}

/// Capture the simulation's halted barrier frame, total world digest, and all
/// 34 subsystem digests for `outcome.desync_hash`.
pub fn desync_parts_for(
    sim: &crate::sim::world::Simulation,
) -> Vec<(&'static str, u64)> {
    // The lobby caps `desync_hash` at 64 entries (same bound as `start_hash`).
    const _: () = {
        const fn parts<T, const N: usize>(_: fn(&T) -> [(&'static str, u64); N]) -> usize {
            N
        }
        assert!(2 + parts(crate::sim::world::Simulation::state_hash_owners) <= 64);
    };
    let mut parts = Vec::with_capacity(36);
    parts.push(("barrier_frame", u64::from(sim.session().binary_frame())));
    parts.push(("world", sim.state_hash()));
    parts.extend(sim.state_hash_owners());
    parts
}

/// `outcome.failure` of a game that lost its graphics device.
pub const GRAPHICS_LOST: &str = "graphics_lost";

impl NetworkQualityReport {
    /// The report of a match that did not load here: nothing was played. Only
    /// one this game was `returning` to had started.
    pub fn of_failed_load(failure: &'static str, returning: bool) -> Self {
        NetworkQualityStats {
            failure: Some(failure),
            platform: Some(current_platform()),
            delivery: DeliveryCounters {
                started: returning,
                ..Default::default()
            },
            ..Default::default()
        }
        .summarize()
    }
}

impl NetworkQualityStats {
    /// A new world starts a new record; render deferrals are a process total.
    pub fn reset(&mut self, render_deferrals: u64) {
        *self = Self {
            deferrals_at_start: render_deferrals,
            platform: Some(current_platform()),
            ..Self::default()
        };
    }

    /// This game comes back to a match it left, and first replays what it
    /// missed as fast as this PC can. That says nothing of how the match runs:
    /// the record starts once it has caught up, the return as a reconnect.
    fn record_return(&mut self, render_deferrals: u64) {
        self.deferrals_at_start = render_deferrals;
        self.reconnects = 1;
    }

    /// The counters as the transport returns. The score screen still serves
    /// the link, and one that fails there took nothing from the match.
    fn record_last_delivery(&mut self, delivery: DeliveryCounters) {
        let in_match = self.last_pass.is_some() || delivery.desync_frame.is_some();
        let failure = if in_match {
            delivery.failure
        } else {
            self.delivery.failure
        };
        self.delivery = DeliveryCounters { failure, ..delivery };
    }

    /// The parts of the start a relay-sequenced match is about to offer.
    pub fn record_start_parts(&mut self, parts: Vec<(&'static str, u64)>) {
        self.start_parts = parts;
    }

    /// Subsystem digests captured once at the deterministic desync barrier frame.
    pub fn record_desync_parts(&mut self, parts: Vec<(&'static str, u64)>) {
        if self.desync_parts.is_empty() {
            self.desync_parts = parts;
        }
    }

    /// The graphics device is gone, which ends the match for this game alone,
    /// unless it already looks at the score.
    pub fn record_graphics_lost(&mut self) {
        if self.last_pass.is_some() {
            self.failure = Some(GRAPHICS_LOST);
        }
    }

    pub fn needs_desync_parts(&self) -> bool {
        self.desync_parts.is_empty()
    }

    pub fn record_tick(&mut self, tick_ms: f32, sim: &crate::sim::world::Simulation) {
        if self.active {
            self.tick_ms.record(tick_ms);
            let now = Instant::now();
            self.experience.tick(now);
            // The complete world is available here, even when the next tick
            // is immediately lent to the simulation thread.
            self.experience.sample_units(now, || mobile_units(sim));
        }
    }

    /// The presented picture stood through a pass (`redraw_gate`): the next
    /// present follows a picture that needed no draw, not a slow one, so it
    /// starts a new interval.
    pub fn picture_stood(&mut self) {
        self.last_present = None;
        self.experience.frames.previous = None;
    }

    /// One presented battlefield picture.
    pub fn record_present(&mut self, now: Instant) {
        if !self.active {
            return;
        }
        self.experience.present(now);
        if let Some(last) = self.last_present.replace(now) {
            self.frame_ms
                .record(now.saturating_duration_since(last).as_secs_f32() * 1000.0);
        }
    }

    /// What a presented battlefield picture took this thread, and its wait
    /// for a free picture to draw into.
    pub fn record_draw(&mut self, work: Duration, screen_wait: Duration) {
        if self.active {
            let recent = &mut self.experience.speed.recent;
            recent.draws += work;
            recent.screen += screen_wait;
        }
    }

    /// A tick the simulation thread ran, whose time no pass of the service
    /// holds.
    pub fn record_lent_tick(&mut self, cost: Duration) {
        if self.active {
            self.experience.speed.recent.ticks += cost;
        }
    }

    pub fn record_slowdown(&mut self, house: i8) {
        if !self.active {
            return;
        }
        self.slowdowns += 1;
        if self.slowed_by.len() < MAX_SLOWED_BY {
            self.slowed_by.push(house);
        }
    }

    #[cfg(feature = "telemetry-dashboard")]
    pub fn live(&self) -> Option<NetworkQualityLive> {
        self.active.then_some(self.live)
    }

    /// The closed report, or the running one while the match is still on.
    pub fn report(&self) -> Option<NetworkQualityReport> {
        self.closed
            .clone()
            .or_else(|| self.active.then(|| self.summarize()))
    }

    fn summarize(&self) -> NetworkQualityReport {
        let delivery = self.delivery;
        let fps = |ms: Option<f32>| ms.map(|ms| (1000.0 / ms * 10.0).round() / 10.0);
        let seconds = |span: Duration| (span.as_millis() as f64) / 1000.0;
        NetworkQualityReport {
            played_seconds: seconds(self.played),
            experience: self.experience.report(self.played, self.slowed),
            catch_up: CatchUpReport {
                episodes: self.catch_up_episodes,
                seconds: seconds(self.catch_up),
                max_backlog_frames: self.max_backlog_frames,
                skipped_draws: self.live.skipped_draws,
            },
            network: DeliveryReport {
                gaps: delivery.link.map_or(0, |link| link.gaps),
                repair_pulls: delivery.link.map_or(0, |link| link.repair_pulls),
                command_round_trip_ms: (delivery.round_trips > 0).then(|| RoundTripReport {
                    mean: delivery.round_trip_total_ms / delivery.round_trips,
                    max: delivery.round_trip_max_ms,
                    samples: delivery.round_trips,
                }),
                max_jitter_reserve_ms: f64::from(self.max_reserve_micros) / 1000.0,
                underruns: self.underruns,
                underrun_wait_ms: self.underrun_wait_micros as f64 / 1000.0,
                max_underrun_wait_ms: self.max_underrun_wait_micros as f64 / 1000.0,
                link: delivery.link.as_ref().map(LinkReport::from),
            },
            performance: PerformanceReport {
                tick_ms_p50: self.tick_ms.quantile(0.5),
                tick_ms_p99: self.tick_ms.quantile(0.99),
                fps_p50: fps(self.frame_ms.quantile(0.5)),
                fps_p5: fps(self.frame_ms.quantile(0.95)),
                unfocused_seconds: seconds(self.unfocused),
            },
            pacing: PacingReport {
                slowdowns: self.slowdowns,
                slowed_by: self.slowed_by.clone(),
                slowed_seconds: seconds(self.slowed),
            },
            outcome: OutcomeReport {
                desync_frame: delivery.desync_frame,
                reconnects: self.reconnects,
                started: delivery.started,
                failure: self.failure.or(delivery.failure),
                start_hash: (!delivery.started && !self.start_parts.is_empty()).then(|| {
                    self.start_parts
                        .iter()
                        .map(|&(part, digest)| (part, crate::net::live_commands::part_hex(digest)))
                        .collect()
                }),
                desync_hash: (delivery.desync_frame.is_some() && !self.desync_parts.is_empty())
                    .then(|| {
                        self.desync_parts
                            .iter()
                            .map(|&(part, digest)| {
                                (part, crate::net::live_commands::part_hex(digest))
                            })
                            .collect()
                    }),
            },
            platform: self.platform,
            game_speed: self.game_speed,
        }
    }
}

/// What an online match has got to, for the note on how it ends
/// ([`crate::util::match_exit`]), if this pass says anything about it. A film
/// `clip` in the middle of a mission is part of the match.
fn stage_reached(screen: &GameScreen, clip: bool, frame: Option<u32>) -> Option<Stage> {
    if clip || *screen == GameScreen::InGame {
        // Until its first frame it waits for the others to load.
        frame.filter(|&frame| frame > 0).map(|_| Stage::Play)
    } else {
        Some(Stage::Over)
    }
}

/// Sample one match service pass of an online match in progress, which began
/// at `started`.
pub fn observe_pass(
    platform: &crate::app::PlatformState,
    screen: &GameScreen,
    clip: bool,
    sim_runtime: &super::sim_host::SimHost,
    live_network: Option<&crate::net::live_commands::LiveCommandSession>,
    paused: bool,
    vsync: bool,
    started: Instant,
    stats: &mut NetworkQualityStats,
) {
    let in_game = *screen == GameScreen::InGame;
    if live_network.is_some() {
        // Also in a match that this game alone times, which has no report.
        let frame = sim_runtime
            .runtime()
            .map(|runtime| runtime.simulation.session().binary_frame());
        match stage_reached(screen, clip, frame) {
            Some(Stage::Over) => crate::util::match_exit::over(),
            Some(_) => crate::util::match_exit::playing(),
            None => {}
        }
    }
    if live_network.is_some_and(|live| live.restoring_match()) {
        stats.record_return(platform.frame_pacer.total_render_deferrals());
        return;
    }
    let now = Instant::now();
    let needs_desync = stats.needs_desync_parts();
    let sample = live_network
        .filter(|live| in_game && live.uses_sequenced_lockstep())
        .zip(sim_runtime.runtime())
        .map(|(live, runtime)| {
            let frame = runtime.simulation.session().binary_frame();
            let reconnecting = live.recovery_status(
                crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32,
                frame,
            ) == Some(NetworkRecoveryStatus::Reconnecting);
            // The frames that wait for the announcer at the end of a match are
            // neither a freeze nor a backlog.
            let result_hold = sim_runtime.house_outcome_wait_pending();
            let paused = paused || result_hold || runtime.simulation.session().scenario_paused();
            let delivery = live.delivery_counters().unwrap_or_default();
            // Use the match's active game speed ceiling (`match_speed`), not
            // transient relay lag-throttled `pace_fps`.
            let game_speed = live
                .match_speed()
                .map(|status| status.frames_per_second)
                .or_else(|| {
                    runtime
                        .simulation
                        .session()
                        .network_command_timing()
                        .map(|timing| timing.frames_per_second())
                })
                .filter(|&speed| (1..=240).contains(&speed));
            (
                live.relay_head_frame().unwrap_or(0).saturating_sub(frame),
                live.relay_slowed(),
                delivery,
                reconnecting,
                game_speed,
                paused,
                live.pace_backlog().filter(|_| !result_hold),
                live.relay_frames_per_second().unwrap_or_default(),
            )
        });
    // Capture `desync_hash` only from the full `home_runtime()`, never a
    // stripped `presentation_copy` while the sim worker holds the world.
    let desync_parts = sample
        .as_ref()
        .filter(|(_, _, delivery, ..)| needs_desync && delivery.desync_frame.is_some())
        .and_then(|_| {
            sim_runtime
                .home_runtime()
                .map(|runtime| desync_parts_for(&runtime.simulation))
        });
    let pacing = platform.frame_pacer.online_pacing_status();
    let deferrals = platform.frame_pacer.total_render_deferrals();
    let focused = platform.focus.window_active();
    let Some((backlog, slowed, delivery, reconnecting, game_speed, paused, waiting, rate)) =
        sample
    else {
        stats.last_pass = None;
        stats.experience.observe(false);
        return;
    };
    stats
        .experience
        .observe(focused && !paused && !reconnecting);
    stats.active = true;
    stats.platform.get_or_insert_with(current_platform);
    if let Some(speed) = game_speed {
        stats.game_speed = Some(speed);
    }
    if let Some(parts) = desync_parts {
        stats.record_desync_parts(parts);
    }
    let elapsed = stats
        .last_pass
        .replace(now)
        .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
    stats.played += elapsed;
    let catching_up = pacing.is_some_and(|pacing| pacing.catching_up);
    if catching_up {
        stats.catch_up += elapsed;
        if !stats.live.catching_up {
            stats.catch_up_episodes += 1;
        }
    }
    if !focused {
        stats.unfocused += elapsed;
    }
    if slowed {
        stats.slowed += elapsed;
    }
    if reconnecting && !stats.reconnecting {
        stats.reconnects += 1;
    }
    stats.reconnecting = reconnecting;
    if let Some(pacing) = pacing {
        stats.max_reserve_micros = stats.max_reserve_micros.max(pacing.reserve_micros);
        stats.underruns = pacing.underruns;
        stats.experience.blocked_micros = Some(pacing.blocked_micros);
        stats.underrun_wait_micros = pacing.underrun_wait_micros;
        stats.max_underrun_wait_micros = pacing.max_underrun_wait_micros;
    }
    let speed = &mut stats.experience.speed;
    // A system may throttle a hidden window; the pace reports leave it out too.
    let waiting = waiting.filter(|_| !platform.focus.window_hidden());
    speed.observe(SpeedPass {
        now,
        elapsed,
        service: now.saturating_duration_since(started),
        waiting: waiting.filter(|_| !reconnecting),
        late: waiting.is_some()
            && (reconnecting || pacing.is_some_and(|pacing| pacing.frame_late)),
        rate,
        slowed,
    });
    speed.vsync = vsync;
    speed.refresh_millihertz = platform.frame_pacer.screen_millihertz();
    stats.max_backlog_frames = stats.max_backlog_frames.max(backlog);
    stats.delivery = delivery;
    stats.live = NetworkQualityLive {
        backlog_frames: backlog,
        catching_up,
        skipped_draws: deferrals.saturating_sub(stats.deferrals_at_start),
        relay_slowed: slowed,
    };
}

/// Belt-and-suspenders capture on teardown if a desync arrived after the last
/// `observe_pass` before the transport returned.
pub fn capture_pending_desync(
    sim_runtime: &super::sim_host::SimHost,
    live_network: Option<&crate::net::live_commands::LiveCommandSession>,
    stats: &mut NetworkQualityStats,
) {
    if !stats.active || stats.closed.is_some() {
        return;
    }
    let Some(live) = live_network.filter(|live| live.uses_sequenced_lockstep()) else {
        return;
    };
    let Some(delivery) = live.delivery_counters() else {
        return;
    };
    let speed = live
        .match_speed()
        .map(|status| status.frames_per_second)
        .or_else(|| {
            sim_runtime
                .runtime()
                .and_then(|runtime| runtime.simulation.session().network_command_timing())
                .map(|timing| timing.frames_per_second())
        })
        .filter(|&speed| (1..=240).contains(&speed));
    let parts = (delivery.desync_frame.is_some() && stats.needs_desync_parts())
        .then(|| {
            sim_runtime
                .home_runtime()
                .map(|runtime| desync_parts_for(&runtime.simulation))
        })
        .flatten();
    stats.record_last_delivery(delivery);
    stats.platform.get_or_insert_with(current_platform);
    if let Some(speed) = speed {
        stats.game_speed = Some(speed);
    }
    if let Some(parts) = parts {
        stats.record_desync_parts(parts);
    }
}

/// Close the record as the online match returns its transport: the report it
/// closed, once, for the lobby's `finish`.
pub fn close(stats: &mut NetworkQualityStats) -> Option<NetworkQualityReport> {
    if !stats.active || stats.closed.is_some() {
        return None;
    }
    let report = stats.summarize();
    stats.active = false;
    match serde_json::to_string(&report) {
        Ok(json) => log::info!("Network quality: {json}"),
        Err(error) => log::warn!("Network quality report: {error}"),
    }
    stats.closed = Some(report.clone());
    Some(report)
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    #[test]
    fn a_match_plays_from_its_first_frame_until_it_leaves_the_screen() {
        let score = GameScreen::MissionResult {
            title: String::new(),
            detail: String::new(),
        };
        for (screen, clip, frame, stage) in [
            (GameScreen::InGame, false, None, None),
            (GameScreen::InGame, false, Some(0), None),
            (GameScreen::InGame, false, Some(1), Some(Stage::Play)),
            // A mission's film clip shows on the menu's screen, and so does
            // the vote on the next mission.
            (GameScreen::MainMenu, true, Some(0), None),
            (GameScreen::MainMenu, true, Some(900), Some(Stage::Play)),
            (GameScreen::MainMenu, false, Some(900), Some(Stage::Over)),
            (score, false, Some(900), Some(Stage::Over)),
        ] {
            assert_eq!(
                stage_reached(&screen, clip, frame),
                stage,
                "{screen:?} {clip} {frame:?}"
            );
        }
    }

    #[test]
    fn experience_separates_tick_and_draw_gaps_and_breaks_inactive_intervals() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut stats = NetworkQualityStats {
            active: true,
            played: Duration::from_secs(8),
            ..Default::default()
        };
        assert!(stats.summarize().experience.is_none());
        stats.experience.observe(true);
        for ms in [0, 249, 499, 1499] {
            stats.experience.tick(at(ms));
        }
        for ms in [0, 99, 199, 449] {
            stats.record_present(at(ms));
        }
        stats.picture_stood();
        stats.record_present(at(2499));
        stats.experience.observe(false);
        stats.experience.tick(at(3000));
        stats.record_present(at(3000));
        stats.experience.observe(true);
        stats.experience.tick(at(6000));
        stats.record_present(at(6000));
        stats.experience.blocked_micros = Some(154_999);
        let value = serde_json::to_value(stats.summarize()).unwrap();
        assert_eq!(
            value["experience"],
            serde_json::json!({
                "tick_intervals":3, "tick_gaps_250":2, "tick_gaps_1000":1, "tick_gap_max_ms":1000,
                "frame_intervals":3, "frame_gaps_100":2, "frame_gaps_250":1, "frame_gap_max_ms":250,
                "blocked_ms":154, "peak_units":null,
                "speed":{
                    "slowed_fps_min":null, "slowed_fps_mean":null, "behind_ms":0,
                    "behind_tick_ms":0, "behind_draw_ms":0, "behind_screen_ms":0,
                    "behind_network_ms":0, "refresh_hz":null, "vsync":false
                }
            })
        );
        stats.experience.blocked_micros = Some(9_000_000);
        assert!(stats.summarize().experience.unwrap().blocked_ms.is_none());
        stats.reset(0);
        assert!(stats.summarize().experience.is_none());
    }

    /// A 60 FPS match's passes. Before each the game draws a picture in 4 ms
    /// after a wait of 12 ms, beside a tick of 3 ms, and each takes 1 ms.
    struct Passes {
        stats: NetworkQualityStats,
        now: Instant,
        last: Instant,
    }

    impl Passes {
        fn new() -> Self {
            let now = Instant::now();
            Self {
                stats: NetworkQualityStats {
                    active: true,
                    ..NetworkQualityStats::default()
                },
                now,
                last: now,
            }
        }

        /// `count` passes 20 ms apart, each leaving `waiting` frames.
        fn run(&mut self, count: u32, waiting: Option<u32>, late: bool) {
            let ms = Duration::from_millis;
            for _ in 0..count {
                self.now += ms(20);
                self.stats.record_draw(ms(4), ms(12));
                self.stats.record_lent_tick(ms(3));
                let elapsed = self.now - std::mem::replace(&mut self.last, self.now);
                self.stats.experience.speed.observe(SpeedPass {
                    now: self.now,
                    elapsed,
                    service: ms(1),
                    waiting,
                    late,
                    rate: 60,
                    slowed: false,
                });
            }
        }

        /// `behind_*` in the report's order: all, ticks, draws, screen, network.
        fn behind(&self) -> [u64; 5] {
            let speed = self.stats.experience.speed.report(Duration::ZERO);
            [
                speed.behind_ms,
                speed.behind_tick_ms,
                speed.behind_draw_ms,
                speed.behind_screen_ms,
                speed.behind_network_ms,
            ]
        }
    }

    /// Frames make a game behind once they have waited two seconds, and the
    /// time counts from before the stall that left them, its cause included.
    #[test]
    fn time_behind_starts_with_the_stall_and_splits_by_cause() {
        let mut passes = Passes::new();
        passes.run(100, Some(6), false);
        // One draw takes a second longer, and 65 frames wait after it.
        let stall = Duration::from_secs(1);
        passes.now += stall;
        passes.stats.record_draw(stall, Duration::ZERO);
        passes.run(100, Some(65), false);
        assert_eq!(passes.behind(), [0; 5], "not yet two seconds");
        passes.run(1, Some(65), false);
        assert_eq!(passes.behind(), [3020, 404, 1404, 1212, 0]);
        // The pass that caught up is the last to count.
        passes.run(100, Some(6), false);
        assert_eq!(passes.behind()[0], 3040);

        // Two seconds without the next frame, which brings the ones behind it.
        let before = passes.behind();
        passes.run(100, Some(0), true);
        passes.run(101, Some(120), false);
        passes.run(100, Some(0), false);
        let [time, _, _, _, network] = passes.behind();
        assert_eq!((time - before[0], network), (202 * 20, 100 * 20));

        // Not behind: a backlog or a late frame made up in time, and frames
        // that wait in a paused match or a hidden window.
        let before = passes.behind();
        passes.run(50, Some(65), false);
        passes.run(1, Some(6), false);
        passes.run(50, Some(0), true);
        passes.run(50, Some(30), false);
        passes.run(200, None, false);
        assert_eq!(passes.behind(), before);
    }

    #[test]
    fn slowed_time_reports_the_relays_lowest_and_average_rate() {
        let now = Instant::now();
        let mut speed = Speed::default();
        let mut slowed_time = Duration::ZERO;
        let mut observe = |seconds, rate, slowed| {
            let elapsed = Duration::from_secs(seconds);
            if slowed {
                slowed_time += elapsed;
            }
            speed.observe(SpeedPass {
                now,
                elapsed,
                service: Duration::ZERO,
                waiting: Some(0),
                late: false,
                rate,
                slowed,
            });
            let report = speed.report(slowed_time);
            (report.slowed_fps_min, report.slowed_fps_mean)
        };
        assert_eq!(observe(60, 60, false), (None, None));
        assert_eq!(observe(3, 45, true), (Some(45), Some(45.0)));
        assert_eq!(observe(6, 26, true), (Some(26), Some(32.3)));
        assert_eq!(observe(60, 60, false), (Some(26), Some(32.3)));
    }

    #[test]
    fn sampled_peak_keeps_the_highest_observation_and_bounds_work() {
        let now = Instant::now();
        let mut stats = Experience::default();
        stats.sample_units(now, || 9);
        stats.sample_units(now + Duration::from_millis(999), || panic!("sampled twice"));
        stats.sample_units(now + Duration::from_secs(1), || 71_000);
        stats.sample_units(now + Duration::from_secs(2), || 600);
        let report = stats
            .report(Duration::from_secs(2), Duration::ZERO)
            .unwrap();
        assert_eq!(report.peak_units, Some(71_000));
        assert_eq!(report.tick_intervals, 0);
        assert_eq!(report.blocked_ms, None);
    }

    /// Quantiles read the bucket edge at or above the rank: one slow frame
    /// in twenty already sets the 5th-percentile frame rate.
    #[test]
    fn the_slowest_twentieth_sets_the_fifth_percentile() {
        let mut frames = MsHistogram::default();
        for _ in 0..19 {
            frames.record(16.0);
        }
        frames.record(100.0);
        assert_eq!(frames.quantile(0.5), Some(16.25));
        assert_eq!(frames.quantile(0.95), Some(16.25));
        frames.record(100.0);
        assert_eq!(frames.quantile(0.95), Some(100.25));
        assert_eq!(MsHistogram::default().quantile(0.5), None);
    }

    /// A present after a standing picture starts a new interval, so the
    /// frame rate reads how fast a moving picture draws, not how long one
    /// stood.
    #[test]
    fn a_standing_picture_starts_a_new_present_interval() {
        let mut stats = NetworkQualityStats {
            active: true,
            ..NetworkQualityStats::default()
        };
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        stats.record_present(start);
        stats.record_present(at(16));
        stats.picture_stood();
        stats.record_present(at(500));
        stats.record_present(at(516));
        let performance = stats.summarize().performance;
        assert_eq!(performance.fps_p5, Some(61.5));
        assert_eq!(performance.fps_p50, Some(61.5));
    }

    /// The lobby reads `finish`'s report by these names
    /// (docs/en/lobby-protocol.md) and drops one it cannot read; its tests read
    /// this report, every field filled.
    #[test]
    fn a_full_report_sends_the_pinned_names() {
        let mut stats = NetworkQualityStats {
            played: Duration::from_millis(754_500),
            catch_up_episodes: 3,
            catch_up: Duration::from_millis(12_250),
            max_backlog_frames: 45,
            max_reserve_micros: 37_500,
            underruns: 6,
            underrun_wait_micros: 90_250,
            max_underrun_wait_micros: 40_500,
            unfocused: Duration::from_millis(2_500),
            slowed: Duration::from_millis(8_750),
            reconnects: 1,
            slowdowns: 3,
            slowed_by: vec![2, 5, 2],
            delivery: DeliveryCounters {
                link: Some(ClientLinkStats {
                    uplink_state_ms: [700_000, 30_500, 24_000, 0],
                    srtt_p50_ms: Some(38),
                    up_loss_permille_max: 120,
                    rto_timeouts: 4,
                    gaps: 9,
                    gaps_repaired_by_push: 7,
                    repair_pulls: 2,
                    jitter_max_us: 18_750,
                    ..ClientLinkStats::default()
                }),
                round_trips: 400,
                round_trip_total_ms: 30_000,
                round_trip_max_ms: 250,
                desync_frame: Some(9_000),
                started: false,
                failure: Some("agreement_mismatch"),
            },
            platform: Some("linux-x64"),
            game_speed: Some(30),
            experience: Experience {
                ticks: Intervals {
                    samples: 22_400,
                    short: 5,
                    long: 1,
                    max_ms: 1_400,
                    ..Intervals::default()
                },
                frames: Intervals {
                    samples: 45_000,
                    short: 9,
                    long: 2,
                    max_ms: 1_450,
                    ..Intervals::default()
                },
                blocked_micros: Some(90_250),
                peak_units: Some(640),
                speed: Speed {
                    slowed_min: Some(19),
                    slowed_frames: 210.0,
                    behind: Behind {
                        time: Duration::from_millis(9_500),
                        ticks: Duration::from_millis(3_250),
                        draws: Duration::from_millis(2_125),
                        screen: Duration::from_millis(6_000),
                        network: Duration::from_millis(40),
                    },
                    refresh_millihertz: Some(59_940),
                    vsync: true,
                    ..Speed::default()
                },
                ..Experience::default()
            },
            ..NetworkQualityStats::default()
        };
        stats.live.skipped_draws = 17;
        for ms in [8.0, 9.5, 31.0] {
            stats.tick_ms.record(ms);
        }
        for ms in [16.0, 16.0, 49.8] {
            stats.frame_ms.record(ms);
        }
        stats.record_start_parts(vec![
            ("setup_seed", 7),
            ("houses", 0x0123_4567_89ab_cdef),
            ("world", u64::MAX),
        ]);
        stats.record_desync_parts(vec![
            ("barrier_frame", 9_030),
            ("houses", 0x0123_4567_89ab_cdef),
            ("world", u64::MAX),
        ]);
        crate::test_fixture::assert_sent_json(
            "tests/fixtures/lobby/network_quality.json",
            &serde_json::json!({
                "about": "A report as a game sends it with `finish` (`network_quality`, \
                    docs/en/lobby-protocol.md), every field filled. The game's test in \
                    src/app/match_runtime/network_quality.rs writes this file; a lobby \
                    keeps the report.",
                "report": stats.summarize(),
            }),
        );
    }

    /// Only a match the relay never started reports its start part by part.
    #[test]
    fn a_match_that_started_leaves_out_its_start_hash() {
        let mut stats = NetworkQualityStats::default();
        stats.record_start_parts(vec![("setup_seed", 7), ("world", u64::MAX)]);
        let start_hash = |stats: &NetworkQualityStats| {
            serde_json::to_value(stats.summarize()).unwrap()["outcome"]["start_hash"].clone()
        };
        assert_eq!(
            start_hash(&stats),
            serde_json::json!({"setup_seed": "0000000000000007", "world": "ffffffffffffffff"})
        );
        stats.delivery.started = true;
        assert_eq!(start_hash(&stats), serde_json::Value::Null);
    }

    /// A mid-game desync reports its subsystem digests at the barrier frame
    /// while leaving `start_hash` null; a normal match omits `desync_hash`.
    #[test]
    fn a_mid_game_desync_reports_its_desync_hash() {
        let mut stats = NetworkQualityStats::default();
        stats.delivery.started = true;
        stats.record_start_parts(vec![("setup_seed", 7)]);
        stats.record_desync_parts(vec![
            ("barrier_frame", 26_310),
            ("entities", 0x0123_4567_89ab_cdef),
            ("world", u64::MAX),
        ]);
        let before = serde_json::to_value(stats.summarize()).unwrap();
        assert_eq!(before["outcome"]["start_hash"], serde_json::Value::Null);
        assert_eq!(before["outcome"]["desync_hash"], serde_json::Value::Null);

        stats.delivery.desync_frame = Some(26_280);
        stats.delivery.failure = Some("desync");
        let after = serde_json::to_value(stats.summarize()).unwrap();
        assert_eq!(after["outcome"]["start_hash"], serde_json::Value::Null);
        assert_eq!(
            after["outcome"]["desync_hash"],
            serde_json::json!({
                "barrier_frame": "00000000000066c6",
                "entities": "0123456789abcdef",
                "world": "ffffffffffffffff"
            })
        );
    }

    /// A game that comes back to its match has nothing to report until it has
    /// caught up, and then no picture it skipped on the way.
    #[test]
    fn a_return_is_a_reconnect_and_its_catching_up_is_not_measured() {
        let mut stats = NetworkQualityStats::default();
        stats.reset(40);
        stats.record_return(300);
        stats.record_return(900);
        assert!(stats.report().is_none());
        assert_eq!(stats.deferrals_at_start, 900);
        assert_eq!(stats.summarize().outcome.reconnects, 1);
    }

    /// A match that was over is not one its link ended; a desync still counts.
    #[test]
    fn a_link_that_fails_on_the_score_screen_did_not_end_the_match() {
        let lost = DeliveryCounters {
            started: true,
            failure: Some("absent"),
            ..DeliveryCounters::default()
        };
        let desync = DeliveryCounters {
            desync_frame: Some(300),
            failure: Some("desync"),
            ..lost
        };
        let failure = |in_match: bool, seen: DeliveryCounters, last: DeliveryCounters| {
            let mut stats = NetworkQualityStats {
                last_pass: in_match.then(Instant::now),
                delivery: seen,
                ..NetworkQualityStats::default()
            };
            stats.record_last_delivery(last);
            assert!(stats.delivery.started);
            stats.delivery.failure
        };
        let played = DeliveryCounters::default();
        assert_eq!(failure(true, played, lost), Some("absent"));
        assert_eq!(failure(false, played, lost), None);
        assert_eq!(failure(false, lost, lost), Some("absent"));
        assert_eq!(failure(false, played, desync), Some("desync"));
    }

    /// A lost graphics device ends the match, whatever the relay did before.
    #[test]
    fn a_lost_graphics_device_is_what_ended_the_match() {
        let failure = |stats: &NetworkQualityStats| {
            serde_json::to_value(stats.summarize()).unwrap()["outcome"]["failure"].clone()
        };
        let mut stats = NetworkQualityStats::default();
        // The player already looked at the score.
        stats.record_graphics_lost();
        assert_eq!(failure(&stats), serde_json::Value::Null);
        stats.last_pass = Some(Instant::now());
        stats.delivery.failure = Some("absent");
        stats.record_graphics_lost();
        assert_eq!(failure(&stats), GRAPHICS_LOST);
        stats.reset(0);
        assert_eq!(failure(&stats), serde_json::Value::Null);
    }

    /// The compiled platform tag always matches the lobby's `platformTag` rule.
    #[test]
    fn current_platform_matches_lobby_tag_rule() {
        let tag = current_platform();
        assert!(!tag.is_empty() && tag.len() <= 24);
        assert!(
            tag.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        );
    }

    /// `desync_parts_for` stays within the lobby's 64-entry cap and emits only
    /// valid `reportName` keys alongside `barrier_frame` and `world`.
    #[test]
    fn desync_parts_for_emits_valid_lobby_keys_within_cap() {
        let sim = crate::sim::world::Simulation::new();
        let parts = desync_parts_for(&sim);
        assert!(parts.len() <= 64);
        assert_eq!(parts[0].0, "barrier_frame");
        assert_eq!(parts[1].0, "world");
        let mut unique = std::collections::BTreeSet::new();
        for &(key, _) in &parts {
            assert!(!key.is_empty() && key.len() <= 32, "invalid key length: {key}");
            assert!(
                key.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "invalid key char: {key}"
            );
            assert!(unique.insert(key), "duplicate key: {key}");
        }
    }

    /// The relay hop's report reads the uplink's time by state, and the gap
    /// and Pull counts come from the same measurements.
    #[test]
    fn the_link_report_reads_the_relay_clients_measurements() {
        let mut stats = NetworkQualityStats::default();
        stats.delivery.link = Some(ClientLinkStats {
            uplink_state_ms: [60_000, 2_500, 500, 1_000],
            srtt_p50_ms: Some(42),
            up_loss_permille_max: 31,
            rto_timeouts: 2,
            gaps: 5,
            gaps_repaired_by_push: 4,
            repair_pulls: 1,
            jitter_max_us: 12_345,
            ..ClientLinkStats::default()
        });
        let report = serde_json::to_value(stats.summarize()).unwrap();
        let network = &report["network"];
        assert_eq!(network["gaps"], 5);
        assert_eq!(network["repair_pulls"], 1);
        assert_eq!(
            network["link"],
            serde_json::json!({"rtt_ms_p50": 42, "max_up_loss_permille": 31,
                "up_lossy_seconds": 2.5, "up_congested_seconds": 0.5, "rto_timeouts": 2,
                "gaps_repaired_by_push": 4, "max_arrival_jitter_ms": 12.345})
        );
    }
}
