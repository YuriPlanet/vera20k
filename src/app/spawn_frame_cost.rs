//! Spawn-only test switch `VERA20K_SPAWN_FRAME_COST=<frame>`
//! (tools/spawn/README.md): from that simulation frame on, a `-SPAWN` launch
//! records what its match costs the main thread, and its
//! `spawn_result.json` reports it as `frame_cost`. `tools.scale_bench` times
//! the client with it. Read only for `-SPAWN` launches; ordinary play never
//! consults it, and nothing here reaches the simulation.
//!
//! What it counts is the main thread's own CPU time (`thread_load`), so a
//! wait for the display, the frame hand-off or a tick on the simulation
//! thread costs nothing:
//!
//! - **a picture**: from the draw's start to its hand-off, the part of
//!   `render_frame` after the match service;
//! - **a simulation frame's service**: every `service_match_runtime` pass,
//!   which runs a finished tick's tail and prepares and lends the next (the
//!   frame the draw reads and the world copy, docs/en/sim-thread.md), less the
//!   ticks it ran inline. Passes that draw nothing count too.
//!
//! The two add up to what one picture of one simulation frame costs, whatever
//! the picture rate and the tick rate happened to be.

use crate::app::diagnostics::thread_load::calling_thread_cpu;
use crate::util::time::{Duration, Instant};

/// Optional tactical viewpoint for the launcher's measured battle. Read
/// once during map loading, before the first rendered sample.
pub fn requested_view() -> Option<(u16, u16)> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        FrameCost::requested()?;
        parse_view(&std::env::var("VERA20K_SPAWN_CAMERA_CELL").ok()?)
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        None
    }
}

#[cfg(any(test, not(all(target_arch = "wasm32", target_os = "unknown"))))]
fn parse_view(value: &str) -> Option<(u16, u16)> {
    let (x, y) = value.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// A launch's record. Empty until the match reaches its first frame to count.
#[derive(Debug, Default)]
pub struct FrameCost {
    /// The first simulation frame to count from.
    from_frame: u32,
    /// The simulation frame the last service pass saw, once counting.
    frames: Option<(u32, u32)>,
    /// Each drawn picture's main-thread time.
    pictures: Vec<Duration>,
    last_present: Option<Instant>,
    present_intervals: Vec<Duration>,
    intermediate_pictures: usize,
    infantry_pictures: usize,
    jumpjet_pictures: usize,
    fly_pictures: usize,
    shp_drive_pictures: usize,
    hover_pictures: usize,
    ship_pictures: usize,
    buffered_voxels: crate::render::unit_pose_cache::BufferedDraws,
    last_population_bucket: Option<u32>,
    fewest_mobile: Option<usize>,
    /// The service passes' main-thread time, inline ticks included.
    service: Duration,
    /// The inline ticks' main-thread time inside `service`.
    inline_ticks: Duration,
    /// Each simulation frame's own time, on whichever thread ran it.
    ticks: Vec<Duration>,
    /// How many of `ticks` ran on the simulation thread.
    lent: u32,
}

/// The calling thread's CPU time at the start of a counted span; `None`
/// while nothing counts, so an ordinary launch reads no clock.
#[derive(Debug, Clone, Copy)]
pub struct Span(Option<Duration>);

impl Span {
    fn elapsed(self) -> Option<Duration> {
        Some(calling_thread_cpu()?.saturating_sub(self.0?))
    }
}

impl FrameCost {
    /// The record a launch keeps, from `VERA20K_SPAWN_FRAME_COST`.
    pub fn requested() -> Option<Self> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            Self::from_value(std::env::var("VERA20K_SPAWN_FRAME_COST").ok().as_deref())
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            None
        }
    }

    /// An unset or unparsable value keeps no record.
    #[cfg_attr(
        all(target_arch = "wasm32", target_os = "unknown"),
        expect(dead_code, reason = "the browser build reads no test switch")
    )]
    fn from_value(value: Option<&str>) -> Option<Self> {
        let from_frame = value?.trim().parse().ok()?;
        log::info!("Spawn test switch: counting frame cost from frame {from_frame}");
        Some(Self {
            from_frame,
            ..Self::default()
        })
    }

    /// The match is at simulation frame `frame`.
    pub fn observe_frame(&mut self, frame: u32) {
        if frame >= self.from_frame {
            let first = self.frames.map_or(frame, |(first, _)| first);
            self.frames = Some((first, frame));
        }
    }

    /// What a frame pass measured, once the record counts.
    pub fn count(&mut self, sample: Sample<'_>) {
        if !self.counting() {
            return;
        }
        match sample {
            Sample::Service(span) => {
                if let Some(spent) = span.elapsed() {
                    self.service += spent;
                }
            }
            Sample::InlineTick(span) => {
                if let Some(spent) = span.elapsed() {
                    self.inline_ticks += spent;
                }
            }
            Sample::Picture(span) => {
                if let Some(spent) = span.elapsed() {
                    self.pictures.push(spent);
                }
            }
            Sample::Tick { took, lent } => {
                self.ticks.push(took);
                self.lent += u32::from(lent);
            }
            Sample::Battlefield {
                at,
                motion,
                buffered,
                population,
            } => self.battlefield_presented(at, motion, buffered, population),
        }
    }

    /// Cost probe for an actual battlefield hand-off. Count the population
    /// at most once per hundred logic frames, beside the per-picture timer.
    fn battlefield_presented(
        &mut self,
        at: Instant,
        motion: IntermediateMotion,
        buffered: crate::render::unit_pose_cache::BufferedDraws,
        population: impl FnOnce() -> Option<usize>,
    ) {
        let Some((_, frame)) = self.frames else {
            return;
        };
        self.buffered_voxels.atlas += buffered.atlas;
        self.buffered_voxels.gpu += buffered.gpu;
        self.buffered_voxels.cpu += buffered.cpu;
        if let Some(last) = self.last_present.replace(at) {
            self.present_intervals
                .push(at.saturating_duration_since(last));
        }
        if motion.any {
            self.intermediate_pictures += 1;
            self.jumpjet_pictures += usize::from(motion.jumpjet);
            self.fly_pictures += usize::from(motion.fly);
            self.infantry_pictures += usize::from(motion.infantry);
            self.shp_drive_pictures += usize::from(motion.shp_drive);
            self.hover_pictures += usize::from(motion.hover);
            self.ship_pictures += usize::from(motion.ship);
        }
        let bucket = frame / 100;
        if self.last_population_bucket != Some(bucket)
            && let Some(n) = population()
        {
            self.fewest_mobile = Some(self.fewest_mobile.map_or(n, |last| last.min(n)));
            self.last_population_bucket = Some(bucket);
        }
    }

    fn counting(&self) -> bool {
        self.frames.is_some()
    }

    /// What `spawn_result.json` carries; `None` before the first counted
    /// picture and simulation frame.
    pub fn report(&self) -> Option<FrameCostReport> {
        let (first_frame, last_frame) = self.frames?;
        if self.pictures.is_empty() || self.ticks.is_empty() {
            return None;
        }
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let mean = |times: &[Duration]| ms(times.iter().sum()) / times.len() as f64;
        let mut pictures = self.pictures.clone();
        pictures.sort_unstable();
        let mut ticks = self.ticks.clone();
        ticks.sort_unstable();
        let at = |sorted: &[Duration], fraction: f64| {
            ms(sorted[((sorted.len() - 1) as f64 * fraction).round() as usize])
        };
        let mut present_intervals = self.present_intervals.clone();
        present_intervals.sort_unstable();
        let draw_ms = mean(&pictures);
        // A simulation frame's service: the passes' time, less the ticks
        // they ran themselves, over the frames they served.
        let service_ms =
            ms(self.service.saturating_sub(self.inline_ticks)) / self.ticks.len() as f64;
        Some(FrameCostReport {
            first_frame,
            last_frame,
            frame_ms: draw_ms + service_ms,
            draw_ms,
            draw_p50_ms: at(&pictures, 0.5),
            draw_p99_ms: at(&pictures, 0.99),
            service_ms,
            pictures: pictures.len(),
            present_p99_ms: (!present_intervals.is_empty()).then(|| at(&present_intervals, 0.99)),
            intermediate_pictures: self.intermediate_pictures,
            infantry_pictures: self.infantry_pictures,
            jumpjet_pictures: self.jumpjet_pictures,
            fly_pictures: self.fly_pictures,
            shp_drive_pictures: self.shp_drive_pictures,
            hover_pictures: self.hover_pictures,
            ship_pictures: self.ship_pictures,
            buffered_voxels: self.buffered_voxels,
            fewest_mobile: self.fewest_mobile,
            tick_ms: mean(&ticks),
            tick_p99_ms: at(&ticks, 0.99),
            ticks: ticks.len(),
            lent_ticks: self.lent,
        })
    }
}

/// `spawn_result.json`'s `frame_cost` (tools/spawn/README.md): milliseconds
/// of the main thread's CPU time, but for the ticks' own wall time.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FrameCostReport {
    /// The simulation frames the record spans.
    pub first_frame: u32,
    pub last_frame: u32,
    /// One picture and one simulation frame's service: `draw_ms + service_ms`.
    pub frame_ms: f64,
    /// The mean picture, its median and its 99th percentile.
    pub draw_ms: f64,
    pub draw_p50_ms: f64,
    pub draw_p99_ms: f64,
    /// The mean simulation frame's service, without the frame's own tick.
    pub service_ms: f64,
    pub pictures: usize,
    /// Wall time between battlefield hand-offs. This ends before display scanout.
    pub present_p99_ms: Option<f64>,
    /// Battlefield pictures with a moving unit sampled between adjacent ticks.
    pub intermediate_pictures: usize,
    /// Hand-offs with a submitted infantry body origin strictly between its endpoints.
    pub infantry_pictures: usize,
    /// Intermediate pictures containing motion from each flight locomotor.
    pub jumpjet_pictures: usize,
    pub fly_pictures: usize,
    /// Intermediate translations of vessels, hover units and non-voxel Drive units.
    pub ship_pictures: usize,
    /// Uncached stable voxel draws with live native byte depth, by colour source.
    pub buffered_voxels: crate::render::unit_pose_cache::BufferedDraws,
    pub hover_pictures: usize,
    pub shp_drive_pictures: usize,
    /// Lowest live, on-map mobile population among the sampled pictures.
    pub fewest_mobile: Option<usize>,
    /// The mean simulation frame's own wall time and its 99th percentile.
    pub tick_ms: f64,
    pub tick_p99_ms: f64,
    pub ticks: usize,
    /// The simulation frames that ran on the simulation thread.
    pub lent_ticks: u32,
}

/// Plain snapshot of intermediate-picture motion kinds from the presented frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct IntermediateMotion {
    pub any: bool,
    pub jumpjet: bool,
    pub fly: bool,
    pub infantry: bool,
    pub shp_drive: bool,
    pub hover: bool,
    pub ship: bool,
}

/// What a frame pass measured, for [`FrameCost::count`].
pub enum Sample<'a> {
    /// A `service_match_runtime` pass ended.
    Service(Span),
    /// A tick run inline by the service ended.
    InlineTick(Span),
    /// A picture was handed off.
    Picture(Span),
    /// A simulation frame took `took` on its thread: the simulation thread
    /// when `lent`.
    Tick { took: Duration, lent: bool },
    /// A battlefield picture was handed off `at`, with the unit motion it
    /// drew, its buffered voxel draws and the live mobile population.
    Battlefield {
        at: Instant,
        motion: IntermediateMotion,
        buffered: crate::render::unit_pose_cache::BufferedDraws,
        population: &'a dyn Fn() -> Option<usize>,
    },
}

/// Start a span on the calling thread; it counts only while `cost` does.
pub fn begin(cost: Option<&FrameCost>) -> Span {
    let counting = cost.is_some_and(FrameCost::counting);
    Span(counting.then(calling_thread_cpu).flatten())
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn measured_view_requires_a_pair_of_cell_coordinates() {
        assert_eq!(parse_view(" 66, 232 "), Some((66, 232)));
        for value in ["", "64", "1,2,3", "-1,1", "4,65536", "1,"] {
            assert_eq!(parse_view(value), None);
        }
    }

    #[test]
    fn the_switch_reads_a_frame_and_counts_from_it() {
        assert!(FrameCost::from_value(None).is_none());
        assert!(FrameCost::from_value(Some("soon")).is_none());
        let mut cost = FrameCost::from_value(Some(" 300 ")).expect("a frame");
        cost.observe_frame(299);
        assert!(!cost.counting());
        cost.observe_frame(300);
        cost.observe_frame(450);
        assert_eq!(cost.frames, Some((300, 450)));
    }

    #[test]
    fn a_frame_costs_its_picture_and_its_service_without_inline_ticks() {
        let ms = Duration::from_millis;
        let mut cost = FrameCost {
            frames: Some((300, 302)),
            pictures: vec![ms(4), ms(6), ms(8), ms(6)],
            // Two simulation frames' passes, one of which ran its 20 ms tick.
            service: ms(32),
            inline_ticks: ms(20),
            ticks: vec![ms(20), ms(30)],
            lent: 1,
            ..FrameCost::default()
        };
        let report = cost.report().expect("pictures and ticks were counted");
        assert_eq!((report.draw_ms, report.service_ms), (6.0, 6.0));
        assert_eq!(report.frame_ms, 12.0);
        assert_eq!((report.draw_p50_ms, report.draw_p99_ms), (6.0, 8.0));
        assert_eq!((report.tick_ms, report.tick_p99_ms), (25.0, 30.0));
        assert_eq!(
            (report.pictures, report.ticks, report.lent_ticks),
            (4, 2, 1)
        );
        // Nothing to report before a picture is counted.
        cost.pictures.clear();
        assert_eq!(cost.report(), None);
    }
}
