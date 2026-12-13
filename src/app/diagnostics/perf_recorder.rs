//! The perf build's per-frame CSV recorder.
//!
//! Compiled only with the `perf` feature. It writes one row per rendered
//! frame to `perf/perf-<unix_nanos>-<pid>.csv` under the process data folder
//! (or the working directory), with every SIM phase, render phase, path batch
//! counter, process counter and the GPU mean. All of these are derived timing
//! owned outside the simulation; nothing here is hashed or affects gameplay.
//!
//! This is a tool, not a game feature: the `perf` build records for the whole
//! run with no runtime toggle. The two timing ledgers it reads are forced on
//! by the `perf` cfg (`sim_tick.rs`, `render/mod.rs`).

use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::path::PathBuf;

use crate::sim::frame_profile::{FramePhases, PHASE_KEYS};
use crate::sim::movement::PathBatchStats;

use crate::app::diagnostics::state::{RENDER_PHASE_KEYS, RenderPhases};
use crate::app::process_stats::ProcessStatsSampler;
use crate::util::time::Duration;

/// Time spent executing on this thread. Reading the clock at the same
/// boundaries as the wall timers separates CPU work from blocked time.
pub struct CpuStart(Option<Duration>);

impl CpuStart {
    pub fn now() -> Self {
        Self(super::thread_load::calling_thread_cpu())
    }

    pub fn elapsed(self) -> Option<Duration> {
        Some(super::thread_load::calling_thread_cpu()?.saturating_sub(self.0?))
    }
}

/// Per-frame particle and render-pass counters recorded by the `perf` build.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderPerfStats {
    /// Draw start to hand-off, excluding simulation service.
    pub picture_cpu: Option<Duration>,
    /// Terrain, objects and other world preparation together.
    pub world_cpu: Option<Duration>,
    /// Encoding, including any submissions inside the draw.
    pub encoding_cpu: Option<Duration>,
    /// Elapsed time in surface acquisition.
    pub acquire: Duration,
    /// Waits on the preceding submission since the last picture. These can
    /// occur before drawing starts or during acquisition and are not additive.
    pub handoff_wait: Duration,
    /// Number of planned parents emitted by the visible object walk.
    pub object_plans: usize,
    /// Display effects, including building animations and particles.
    pub display_effects: Duration,
    pub render_particles: Duration,
    pub particles_drawn: usize,
    pub translucent_particles_drawn: usize,
    pub render_passes: usize,
    pub render_submissions: usize,
    pub packed_stages: usize,
    pub packed_waves: usize,
    pub packed_passes: usize,
    pub packed_pieces: usize,
}

/// Flush the buffered CSV every this many frames, besides `Drop`.
const FLUSH_EVERY: u64 = 120;

/// The SIM-side part of one perf row, captured at the tick's tail where the
/// live runtime is guaranteed home. Kept by the [`PerfRecorder`] so the
/// present — which may run beside a lent tick, when `home_runtime()` is
/// `None` — can read the most recently committed tick instead of seeing an
/// empty snapshot. This is what keeps the CSV from being ~99% blank under
/// load.
#[derive(Clone, Copy)]
struct PerfTickSnapshot {
    tick: u64,
    binary_frame: u32,
    objects: usize,
    houses: usize,
    particle_systems: usize,
    particles: usize,
    sim_particles: Option<Duration>,
    sim: Option<(FramePhases, Duration)>,
    path: Option<PathBatchStats>,
}

/// One frame's worth of recorded values, gathered by
/// [`PerfRecorder::record_frame`] from snapshots and derived ledgers only.
struct PerfRow {
    pub tick: u64,
    pub binary_frame: u32,
    pub wall_ms: f64,
    pub objects: usize,
    pub houses: usize,
    pub particle_systems: usize,
    pub particles: usize,
    pub sim_particles: Option<Duration>,
    /// The most recent completed SIM frame and its whole span.
    pub sim: Option<(FramePhases, Duration)>,
    pub render: Option<RenderPhases>,
    pub render_stats: RenderPerfStats,
    pub path: Option<PathBatchStats>,
    /// GPU mean from the destructive readback (windowed, lags a few frames).
    pub gpu_ms: Option<f32>,
}

pub struct PerfRecorder {
    writer: Option<BufWriter<File>>,
    /// The CSV is created at the first recorded frame, not at construction, so
    /// a state that never presents a match frame (a unit test, a menu-only
    /// session) leaves no empty file behind.
    opened: bool,
    frames: u64,
    /// Own sampler so recording never competes with the dashboard's sampler.
    process: ProcessStatsSampler,
    /// The latest committed tick's SIM snapshot, written at the tick tail
    /// (runtime home) and read at present time (runtime may be lent). Keeps
    /// the CSV's SIM columns populated while a tick is on the SIM thread.
    last_tick: Option<PerfTickSnapshot>,
}

impl Default for PerfRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl PerfRecorder {
    pub fn new() -> Self {
        Self {
            writer: None,
            opened: false,
            frames: 0,
            process: ProcessStatsSampler::default(),
            last_tick: None,
        }
    }

    /// Capture the committed tick's SIM snapshot. Called at the tick's tail,
    /// where the runtime is home; the rows of the draws that follow read it.
    pub fn note_committed_tick(&mut self, simulation: &crate::sim::world::Simulation) {
        let particle_counts = simulation.particle_systems().counts();
        self.last_tick = Some(PerfTickSnapshot {
            tick: simulation.session().tick(),
            binary_frame: simulation.session().binary_frame(),
            objects: simulation.entities().len(),
            houses: simulation.houses().len(),
            particle_systems: particle_counts.systems,
            particles: particle_counts.particles,
            sim_particles: simulation.frame_profile().last_particles(),
            sim: simulation.frame_profile().last_frame(),
            path: simulation.path_batch_stats(),
        });
    }

    /// Record one presented in-game frame: its wall time, render phases and
    /// GPU mean (from the destructive, windowed readback).
    ///
    /// The SIM fields come from the snapshot captured at the last committed
    /// tick's tail, not from `home_runtime()` — while a tick is lent to the
    /// SIM thread the runtime is away, and reading it here left ~99% of rows
    /// blank under load. The snapshot persists across all draws of that tick
    /// instead. It is the most recent tick, not a sum of the ticks this
    /// picture spans: a "where the frame went" diagnostic, not a billing
    /// ledger.
    pub fn record_frame(
        &mut self,
        wall_ms: f64,
        render: RenderPhases,
        render_stats: RenderPerfStats,
        gpu_ms: Option<f32>,
    ) {
        let (
            tick,
            binary_frame,
            objects,
            houses,
            particle_systems,
            particles,
            sim_particles,
            sim,
            path,
        ) = match self.last_tick {
            Some(snap) => (
                snap.tick,
                snap.binary_frame,
                snap.objects,
                snap.houses,
                snap.particle_systems,
                snap.particles,
                snap.sim_particles,
                snap.sim,
                snap.path,
            ),
            None => (0, 0, 0, 0, 0, 0, None, None, None),
        };
        self.record(PerfRow {
            tick,
            binary_frame,
            wall_ms,
            objects,
            houses,
            particle_systems,
            particles,
            sim_particles,
            sim,
            render: Some(render),
            render_stats,
            path,
            gpu_ms,
        });
    }

    fn open() -> Option<File> {
        let mut dir = crate::util::platform_dir::get()
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        dir.push("perf");
        if let Err(error) = std::fs::create_dir_all(&dir) {
            log::warn!("perf: cannot create {}: {error}", dir.display());
            return None;
        }
        let name = format!(
            "perf-{}-{}.csv",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
            std::process::id()
        );
        let path = dir.join(name);
        match File::create(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(Self::header().as_bytes()) {
                    log::warn!("perf: cannot write header to {}: {error}", path.display());
                    return None;
                }
                log::info!("perf: recording to {}", path.display());
                Some(file)
            }
            Err(error) => {
                log::warn!("perf: cannot create {}: {error}", path.display());
                None
            }
        }
    }

    /// The CSV header: base columns, then 30 SIM phases + total, 14 render
    /// phases, 12 particle/pass counters, 11 path-batch counters, 5 process
    /// counters, and the GPU mean.
    fn header() -> String {
        let mut columns = vec![
            "tick".to_owned(),
            "binary_frame".to_owned(),
            "wall_ms".to_owned(),
            "objects".to_owned(),
            "houses".to_owned(),
        ];
        columns.extend(PHASE_KEYS.iter().map(|key| format!("sim_{key}")));
        columns.push("sim_total_ms".to_owned());
        columns.extend(RENDER_PHASE_KEYS.iter().map(|key| format!("render_{key}")));
        columns.extend([
            "particle_systems".to_owned(),
            "particles".to_owned(),
            "sim_particles_ms".to_owned(),
            "render_particles_ms".to_owned(),
            "particles_drawn".to_owned(),
            "translucent_particles_drawn".to_owned(),
            "render_passes".to_owned(),
            "render_submissions".to_owned(),
            "packed_stages".to_owned(),
            "packed_waves".to_owned(),
            "packed_passes".to_owned(),
            "packed_pieces".to_owned(),
        ]);
        columns.extend([
            "path_waiting".to_owned(),
            "path_searched".to_owned(),
            "path_answered".to_owned(),
            "path_left_out".to_owned(),
            "path_steps".to_owned(),
            "path_urgency2_steps".to_owned(),
            "path_urgency1_steps".to_owned(),
            "path_last_ms".to_owned(),
            "path_mean_ms".to_owned(),
            "path_peak_ms".to_owned(),
            "path_samples".to_owned(),
        ]);
        columns.extend([
            "cpu_percent".to_owned(),
            "cpu_cores".to_owned(),
            "threads".to_owned(),
            "working_set_mb".to_owned(),
            "peak_working_set_mb".to_owned(),
            "picture_cpu_ms".to_owned(),
            "world_cpu_ms".to_owned(),
            "encoding_cpu_ms".to_owned(),
            "acquire_ms".to_owned(),
            "handoff_wait_ms".to_owned(),
            "object_plans".to_owned(),
            "display_effects_ms".to_owned(),
            "gpu_ms".to_owned(),
        ]);
        format!("{}\n", columns.join(","))
    }

    /// Format one row. `process` is sampled here so the recorder owns it.
    fn row(&mut self, sample: PerfRow) -> String {
        let ms = |duration: Duration| format!("{:.3}", duration.as_secs_f64() * 1000.0);
        let mut values = vec![
            sample.tick.to_string(),
            sample.binary_frame.to_string(),
            format!("{:.3}", sample.wall_ms),
            sample.objects.to_string(),
            sample.houses.to_string(),
        ];
        match sample.sim {
            Some((phases, total)) => {
                for slot in 0..PHASE_KEYS.len() {
                    values.push(ms(phases.get(slot)));
                }
                values.push(ms(total));
            }
            None => values.extend(std::iter::repeat_n(String::new(), PHASE_KEYS.len() + 1)),
        }
        match sample.render {
            Some(phases) => values.extend(
                phases
                    .spans()
                    .into_iter()
                    .map(|span| format!("{:.3}", span.as_secs_f64() * 1000.0)),
            ),
            None => values.extend(std::iter::repeat_n(String::new(), RENDER_PHASE_KEYS.len())),
        }
        values.extend([
            sample.particle_systems.to_string(),
            sample.particles.to_string(),
            sample.sim_particles.map_or_else(String::new, ms),
            ms(sample.render_stats.render_particles),
            sample.render_stats.particles_drawn.to_string(),
            sample.render_stats.translucent_particles_drawn.to_string(),
            sample.render_stats.render_passes.to_string(),
            sample.render_stats.render_submissions.to_string(),
            sample.render_stats.packed_stages.to_string(),
            sample.render_stats.packed_waves.to_string(),
            sample.render_stats.packed_passes.to_string(),
            sample.render_stats.packed_pieces.to_string(),
        ]);
        match sample.path {
            Some(path) => values.extend([
                path.waiting.to_string(),
                path.searched.to_string(),
                path.answered.to_string(),
                path.left_out.to_string(),
                path.steps.to_string(),
                path.urgency2_steps.to_string(),
                path.urgency1_steps.to_string(),
                format!("{:.3}", path.last_ms),
                format!("{:.3}", path.mean_ms),
                format!("{:.3}", path.peak_ms),
                path.samples.to_string(),
            ]),
            None => values.extend(std::iter::repeat_n(String::new(), 11)),
        }
        let process = self.process.sample();
        values.extend([
            format!("{:.2}", process.cpu_percent),
            process.cpu_cores.to_string(),
            process.threads.to_string(),
            format!("{:.1}", process.working_set_mb),
            format!("{:.1}", process.peak_working_set_mb),
        ]);
        let render = sample.render_stats;
        values.extend([
            render.picture_cpu.map_or_else(String::new, ms),
            render.world_cpu.map_or_else(String::new, ms),
            render.encoding_cpu.map_or_else(String::new, ms),
            ms(render.acquire),
            ms(render.handoff_wait),
            render.object_plans.to_string(),
            ms(render.display_effects),
        ]);
        values.push(
            sample
                .gpu_ms
                .map_or_else(String::new, |ms| format!("{ms:.3}")),
        );
        format!("{}\n", values.join(","))
    }

    fn record(&mut self, sample: PerfRow) {
        // Build the row first: it mutably borrows self (process sampler). Only
        // then take the writer, so the two mutable borrows do not overlap.
        let row = self.row(sample);
        if !self.opened {
            self.opened = true;
            self.writer = Self::open().map(BufWriter::new);
        }
        let failed = match self.writer.as_mut() {
            Some(writer) => writer.write_all(row.as_bytes()).is_err(),
            None => return,
        };
        if failed {
            log::warn!("perf: write failed; disabling recorder");
            self.writer = None;
            return;
        }
        self.frames += 1;
        if self.frames % FLUSH_EVERY == 0 {
            self.flush();
        }
    }

    pub fn flush(&mut self) {
        if let Some(writer) = self.writer.as_mut()
            && let Err(error) = writer.flush()
        {
            log::warn!("perf: flush failed: {error}");
        }
    }
}

impl Drop for PerfRecorder {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn phase_key_tables_are_consistent() {
        // The recorder zips these tables with the ledgers' span arrays; a
        // mismatch would silently misalign every CSV column.
        assert_eq!(PHASE_KEYS.len(), crate::sim::frame_profile::PHASE_COUNT);
        assert_eq!(RENDER_PHASE_KEYS.len(), RenderPhases::COUNT);
    }

    #[test]
    fn header_has_all_columns_in_order() {
        let header = PerfRecorder::header();
        let columns: Vec<&str> = header.trim_end().split(',').collect();
        assert_eq!(
            columns.len(),
            5 + PHASE_KEYS.len() + 1 + RENDER_PHASE_KEYS.len() + 12 + 11 + 5 + 7 + 1
        );
        assert_eq!(
            &columns[..5],
            &["tick", "binary_frame", "wall_ms", "objects", "houses"]
        );
        assert_eq!(columns[5], "sim_commands_ingress");
        assert_eq!(columns[5 + PHASE_KEYS.len()], "sim_total_ms");
        assert_eq!(columns[6 + PHASE_KEYS.len()], "render_snapshot");
        let particle_start = 6 + PHASE_KEYS.len() + RENDER_PHASE_KEYS.len();
        assert_eq!(
            &columns[particle_start..particle_start + 12],
            &[
                "particle_systems",
                "particles",
                "sim_particles_ms",
                "render_particles_ms",
                "particles_drawn",
                "translucent_particles_drawn",
                "render_passes",
                "render_submissions",
                "packed_stages",
                "packed_waves",
                "packed_passes",
                "packed_pieces",
            ]
        );
        assert_eq!(columns.last().copied(), Some("gpu_ms"));
    }

    #[test]
    fn a_new_recorder_creates_no_file_until_a_frame_is_recorded() {
        let recorder = PerfRecorder::new();
        assert!(!recorder.opened);
        assert!(recorder.writer.is_none());
    }

    fn perf_row(with_sim: bool) -> PerfRow {
        let sim = if with_sim {
            let mut phases = FramePhases::default();
            phases.set(0, Duration::from_millis(2));
            Some((phases, Duration::from_millis(40)))
        } else {
            None
        };
        PerfRow {
            tick: 7,
            binary_frame: 7,
            wall_ms: 16.5,
            objects: 100,
            houses: 30,
            particle_systems: if with_sim { 12 } else { 0 },
            particles: if with_sim { 340 } else { 0 },
            sim_particles: with_sim.then_some(Duration::from_micros(500)),
            sim,
            render: None,
            render_stats: RenderPerfStats {
                render_particles: Duration::from_micros(750),
                particles_drawn: 340,
                translucent_particles_drawn: 320,
                render_passes: 14,
                render_submissions: 1,
                packed_stages: 1,
                packed_waves: 3,
                packed_passes: 6,
                packed_pieces: 320,
                picture_cpu: Some(Duration::from_micros(7200)),
                world_cpu: Some(Duration::from_micros(4200)),
                encoding_cpu: None,
                acquire: Duration::from_micros(220),
                handoff_wait: Duration::from_micros(80),
                object_plans: 311,
                display_effects: Duration::from_micros(865),
            },
            path: None,
            gpu_ms: Some(3.25),
        }
    }

    #[test]
    fn a_snapshot_row_has_populated_sim_cells_and_one_without_does_not() {
        let mut recorder = PerfRecorder {
            writer: None,
            opened: true,
            frames: 0,
            process: ProcessStatsSampler::default(),
            last_tick: None,
        };
        let with = recorder.row(perf_row(true));
        let cells: Vec<&str> = with.trim_end().split(',').collect();
        // Base 5, then 30 sim phases + total all present when snapshot exists.
        assert_eq!(cells[5], "2.000", "first SIM phase from the snapshot");
        assert_eq!(
            cells[5 + PHASE_KEYS.len()],
            "40.000",
            "SIM total from the snapshot"
        );
        let particle_base = 5 + PHASE_KEYS.len() + 1 + RENDER_PHASE_KEYS.len();
        assert_eq!(
            &cells[particle_base..particle_base + 12],
            [
                "12", "340", "0.500", "0.750", "340", "320", "14", "1", "1", "3", "6", "320"
            ],
            "particle and packed-pass cells match recorded counters"
        );
        assert_eq!(cells.len(), PerfRecorder::header().split(',').count());
        assert_eq!(
            &cells[cells.len() - 8..],
            ["7.200", "4.200", "", "0.220", "0.080", "311", "0.865", "3.250"]
        );
        let without = recorder.row(perf_row(false));
        let cells: Vec<&str> = without.trim_end().split(',').collect();
        assert_eq!(cells[5], "", "no snapshot leaves SIM cells blank");
        assert_eq!(cells[5 + PHASE_KEYS.len()], "", "and no SIM total");
        assert_eq!(cells[particle_base], "0", "no SIM particle systems");
        assert_eq!(cells[particle_base + 1], "0", "no SIM particles");
        assert_eq!(cells[particle_base + 2], "", "blank sim_particles_ms");
        // Both rows keep the base columns and the GPU value.
        assert_eq!(cells[0], "7");
        assert_eq!(cells[3], "100", "objects");
        assert_eq!(cells[4], "30", "houses");
        assert_eq!(cells.last().copied(), Some("3.250"));
    }
}
