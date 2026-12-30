//! Match diagnostics owner (F10): the Rust-only diagnostic replay log and its
//! retry-safe file lifecycle.
//!
//! Diagnostic state lives beside the runtime, never inside `Simulation` —
//! recording is app-owned so it cannot perturb deterministic state, and the
//! segment's lifetime is owned by explicit app transitions:
//! - lazily opened on the first recorded frame or scenario service input of
//!   a runtime (fresh or restored timelines alike);
//! - a failed load retains the active segment untouched (the log no longer
//!   rides the simulation slot, so replacing or restoring a sim cannot drop
//!   it);
//! - a successful in-scenario load flushes (closes) the segment before the
//!   restored simulation commits, and the restored timeline lazily opens a
//!   new one;
//! - new match install, scenario teardown, and app exit flush before drop;
//! - a failed flush restores the log for retry — a segment is never lost
//!   silently — and a flush never overwrites a published segment: two
//!   segments closing at the same `(tick, unix second)` publish side by
//!   file, the later one under an incrementing name suffix.
//!
//! This JSON artifact is separate from the fixed native recording stream in
//! `sim::replay`.

use std::path::{Path, PathBuf};

use crate::sim::headless_scenario::recording::RecordingRun;
use crate::sim::replay::ReplayLog;
use crate::sim::replay::yrrp::Recording;
#[path = "match_diagnostics/replay_controls.rs"]
mod replay_controls;
pub use replay_controls::{ReplayBar, ReplayButton, ReplayTime};

/// App-owned diagnostic recording state for the running match.
pub struct MatchDiagnosticsState {
    /// The active diagnostic segment; `None` between segments. Opened lazily
    /// by the frame loop, closed by the lifecycle flush points above.
    replay_log: Option<ReplayLog>,
    /// What the segment's `.vrep` file holds besides the log.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    match_file: Option<MatchFile>,
    /// How the loaded match began, until its first frame opens a segment.
    saved_start: Option<Vec<u8>>,
    command_executions: Option<CommandExecutionLog>,
    /// Diagnostic probe the draw fills through `&AppState`, hence a `RefCell`.
    actor_presentation: std::cell::RefCell<Option<ActorPresentationProbe>>,
    replay_playback: Option<ReplayPlaybackState>,
    controls: replay_controls::Controls,
    replay_capture_output: Option<PathBuf>,
    replay_artifact_sha256: Option<String>,
    /// The startup refusal the active segment already logged.
    replay_startup_refusal: Option<String>,
    /// Epoch for the tooltip/message/beacon/timer wall-clock (`presentation_now_ms`
    /// = elapsed since match-diagnostics construction).
    wall_clock_epoch: crate::util::time::Instant,
    /// How finished replay segments are retained on disk. Injected once from
    /// `VERA.INI`; the compatibility default compresses as before. Kept on the
    /// app-owned diagnostics owner so no simulation code reads the setting.
    replay_retention: crate::util::config::ReplayConfig,
    /// Deferred F10/V fog-toggle request when a threaded tick was in flight.
    #[cfg(feature = "debug-tools")]
    pending_toggle_reveal: bool,
}

/// The map as the match loaded it, and the minutes a viewer can jump to.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
struct MatchFile {
    map: Vec<u8>,
    minutes: Option<crate::sim::replay::LiveMinutes>,
}

impl Default for MatchDiagnosticsState {
    fn default() -> Self {
        Self {
            replay_log: None,
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            match_file: None,
            saved_start: None,
            command_executions: None,
            actor_presentation: Default::default(),
            replay_playback: None,
            controls: Default::default(),
            replay_capture_output: None,
            replay_artifact_sha256: None,
            replay_startup_refusal: None,
            wall_clock_epoch: crate::util::time::Instant::now(),
            replay_retention: crate::util::config::ReplayConfig::default(),
            #[cfg(feature = "debug-tools")]
            pending_toggle_reveal: false,
        }
    }
}

impl MatchDiagnosticsState {
    /// Set the replay retention policy from the launch's `VERA.INI`. Called
    /// once when the app state is constructed; no simulation code reads it.
    pub fn set_replay_retention(&mut self, policy: crate::util::config::ReplayConfig) {
        self.replay_retention = policy;
    }

    /// Monotonic presentation wall-clock milliseconds for tooltips, messages,
    /// beacon labels, and superweapon timers. Deterministic captures override
    /// it from the committed simulation tick.
    pub fn presentation_now_ms(
        &self,
        diag: &crate::app::diagnostics::state::DiagnosticsState,
        sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    ) -> u64 {
        crate::app::diagnostics::state::diagnostic_presentation_ms(
            diag,
            sim_runtime.committed_tick(),
        )
        .unwrap_or_else(|| self.wall_clock_epoch.elapsed().as_millis() as u64)
    }
}

enum ReplayPlaybackState {
    Loading(std::sync::Arc<ReplayLog>),
    LoadingRecording(std::sync::Arc<Recording>),
    Playing(crate::sim::replay::ReplayPlayback),
    Failed(String),
}

/// One actual post-formation native command dispatch and its immediate
/// receiver state. This opt-in app observation is never saved or hashed.
pub struct CommandExecutionObservation {
    pub observed_at: ObservationTime,
    pub frame: u32,
    pub record: crate::sim::command::CommandRecord,
    pub applied: bool,
    pub actor: Option<u64>,
    pub motion: Option<ActorMotionObservation>,
    pub timing: Option<CommandTimingObservation>,
    pub destination: Option<crate::sim::components::NavTargetRef>,
    pub cell: Option<(u16, u16)>,
    pub mission: Option<(i32, i32)>,
}

/// Existing movement owners projected for app diagnostics; no mutable access.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ActorMotionObservation {
    pub actor_type: String,
    pub locomotor: Option<String>,
    pub applied_fraction: f64,
    pub applied_fraction_bits: u64,
    pub moving: Option<bool>,
    pub drive_destination: Option<crate::sim::components::DriveCoord>,
    pub drive_head: Option<crate::sim::components::DriveCoord>,
    pub mission: (i32, i32),
}
impl ActorMotionObservation {
    pub fn read(
        sim: &crate::sim::world::Simulation,
        entity: &crate::sim::game_entity::GameEntity,
    ) -> Self {
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::movement::track_process::TrackFamily;
        let (locomotor_kind, drive_track) = match entity.locomotor.as_ref() {
            Some(locomotor) => {
                let kind = locomotor.active_kind();
                let drive = (kind == LocomotorKind::Drive).then(|| {
                    [
                        locomotor.track_destination(TrackFamily::Drive),
                        locomotor.track_head(TrackFamily::Drive),
                    ]
                });
                (Some(kind), drive)
            }
            None => (None, None),
        };
        let mission = sim
            .entities()
            .mission(entity.stable_id())
            .unwrap_or_default();
        let bits = entity.foot_speed.native_applied_fraction().bits();
        Self {
            actor_type: sim.interner().resolve(entity.type_ref()).to_owned(),
            locomotor: locomotor_kind.map(|kind| format!("{kind:?}")),
            applied_fraction: f64::from_bits(bits),
            applied_fraction_bits: bits,
            moving: crate::sim::movement::motion_query::is_moving(entity),
            drive_destination: drive_track.and_then(|[destination, _]| destination),
            drive_head: drive_track.and_then(|[_, head]| head),
            mission: (mission.current().raw(), mission.queued().raw()),
        }
    }
}

/// App-only clocks for measurement. Neither clock enters commands or hashes.
#[derive(Clone, Copy, Debug)]
pub struct ObservationTime {
    pub instant: crate::util::time::Instant,
    pub unix_us: u64,
}
impl ObservationTime {
    pub fn now() -> Self {
        Self {
            instant: crate::util::time::Instant::now(),
            unix_us: crate::util::time::SystemTime::now()
                .duration_since(crate::util::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros() as u64,
        }
    }
}

pub type GpuCompletion = std::sync::Arc<std::sync::Mutex<Option<ObservationTime>>>;

#[derive(Clone)]
pub struct ActorPresentation {
    pub at: ObservationTime,
    pub frame: u32,
    pub screen: [f32; 2],
    pub body: u16,
    pub motion: ActorMotionObservation,
    pub gpu_done: GpuCompletion,
}
impl ActorPresentation {
    pub fn gpu_completed_at(&self) -> Option<ObservationTime> {
        *self
            .gpu_done
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}
struct ActorPresentationProbe {
    actor: u64,
    /// A passive trace of this actor in real-time replay playback. Capture
    /// drivers instead request an exact observation with GPU completion.
    replay_start: Option<crate::util::time::Instant>,
    committed_screen: [f32; 2],
    shp_frame: Option<u16>,
    pending: Option<(u32, [f32; 2], u16, ActorMotionObservation)>,
    submitted: Option<ActorPresentation>,
}
pub struct CommandTimingObservation {
    pub fps: Option<u16>,
    pub frame_send_rate: Option<u8>,
    pub max_ahead: Option<i32>,
}

#[derive(Default)]
pub struct CommandExecutionLog {
    records: Vec<CommandExecutionObservation>,
    overflowed: bool,
}
impl CommandExecutionLog {
    pub fn record(
        &mut self,
        sim: &crate::sim::world::Simulation,
        record: &crate::sim::command::CommandRecord,
        applied: bool,
    ) {
        let actor = crate::sim::command::MegaMissionRecord::decode(record)
            .map(|r| r.source_id)
            .or_else(|| crate::sim::command::StopRecord::decode(record).map(|r| r.entity_id));
        let actor = actor.and_then(|id| u64::try_from(id).ok());
        let is_timing = matches!(
            record.opcode(),
            crate::sim::command::TIMING_OPCODE | crate::sim::command::PROCESS_TIME_OPCODE
        );
        if actor.is_none() && !is_timing {
            return;
        }
        if self.records.len() >= 131072 {
            self.overflowed = true;
            return;
        }
        let entry = actor.and_then(|actor| sim.entities().get_with_hot(actor));
        self.records.push(CommandExecutionObservation {
            observed_at: ObservationTime::now(),
            frame: sim.session().binary_frame(),
            record: record.clone(),
            applied,
            actor,
            motion: entry.map(|(entity, _)| ActorMotionObservation::read(sim, entity)),
            timing: sim
                .session()
                .network_command_timing()
                .map(|timing| CommandTimingObservation {
                    fps: Some(timing.frames_per_second()),
                    frame_send_rate: Some(timing.frame_send_rate().get()),
                    max_ahead: sim.session().network_max_ahead_frames(),
                }),
            destination: entry.and_then(|(e, _)| e.navigation.nav_com()),
            cell: entry.map(|(e, _)| (e.position.rx(), e.position.ry())),
            mission: entry.map(|(_, hot)| {
                let m = hot.mission();
                (m.current().raw(), m.queued().raw())
            }),
        });
    }
}

pub struct ReplayLogFlush {
    pub path: PathBuf,
    pub tick_count: usize,
}

impl MatchDiagnosticsState {
    /// An actor trace is armed for this picture, including passive replay logging.
    pub fn traced_actor(&self) -> Option<u64> {
        self.actor_presentation
            .borrow()
            .as_ref()
            .map(|probe| probe.actor)
    }

    pub fn traces_actor_draws(&self) -> bool {
        self.traced_actor().is_some()
    }

    pub fn actor_presentation_observer_active(&self) -> bool {
        self.actor_presentation
            .borrow()
            .as_ref()
            .is_some_and(|probe| probe.replay_start.is_none())
    }

    pub fn observe_actor_presentation(&self, actor: u64) {
        self.start_actor_probe(actor, None);
    }
    fn start_actor_probe(&self, actor: u64, replay_start: Option<crate::util::time::Instant>) {
        *self.actor_presentation.borrow_mut() = Some(ActorPresentationProbe {
            actor,
            replay_start,
            committed_screen: [0.0; 2],
            shp_frame: None,
            pending: None,
            submitted: None,
        });
    }
    pub fn begin_presentation_observation(&self) {
        if let Some(probe) = self.actor_presentation.borrow_mut().as_mut() {
            probe.pending = None;
            probe.submitted = None;
        }
    }

    pub fn record_actor_draw(
        &self,
        actor: u64,
        traced: Option<&(u64, ActorMotionObservation)>,
        frame: u32,
        screen: [f32; 2],
        committed_screen: [f32; 2],
        body: u16,
        shp_frame: Option<u16>,
    ) {
        if let Some((id, motion)) = traced
            && *id == actor
            && let Some(probe) = self.actor_presentation.borrow_mut().as_mut()
            && probe.actor == actor
        {
            probe.committed_screen = committed_screen;
            probe.shp_frame = shp_frame;
            probe.pending = Some((frame, screen, body, motion.clone()));
        }
    }
    /// A later visibility pass removed this actor from the candidate picture.
    pub fn discard_actor_draw(&self, id: u64) {
        if let Some(probe) = self.actor_presentation.borrow_mut().as_mut()
            && probe.actor == id
        {
            probe.pending = None;
        }
    }

    pub fn commit_presentation_observation(&self) -> Option<GpuCompletion> {
        if let Some(probe) = self.actor_presentation.borrow_mut().as_mut() {
            if let Some(start) = probe.replay_start {
                if let Some((tick, screen, body, motion)) = probe.pending.take() {
                    log::info!(
                        "Replay actor {} {}: us={} tick={} drawn={:.3},{:.3} committed={:.3},{:.3} facing={} moving={:?} shp_frame={:?}",
                        probe.actor,
                        motion.actor_type,
                        start.elapsed().as_micros(),
                        tick,
                        screen[0],
                        screen[1],
                        probe.committed_screen[0],
                        probe.committed_screen[1],
                        body,
                        motion.moving,
                        probe.shp_frame,
                    );
                }
                return None;
            }
            probe.submitted =
                probe
                    .pending
                    .take()
                    .map(|(frame, screen, body, motion)| ActorPresentation {
                        at: ObservationTime::now(),
                        frame,
                        screen,
                        body,
                        motion,
                        gpu_done: Default::default(),
                    });
            return probe.submitted.as_ref().map(|frame| frame.gpu_done.clone());
        }
        None
    }
    pub fn actor_presentation(&self) -> Option<ActorPresentation> {
        self.actor_presentation.borrow().as_ref()?.submitted.clone()
    }
    pub fn end_presentation_observation(&self) {
        *self.actor_presentation.borrow_mut() = None;
    }
    pub fn is_replay_playback(&self) -> bool {
        self.replay_playback.is_some()
    }

    pub fn end_playback(&mut self) {
        self.replay_playback = None;
        self.controls = Default::default();
        self.replay_capture_output = None;
        self.replay_artifact_sha256 = None;
        self.end_presentation_observation();
    }

    pub fn begin_playback(
        &mut self,
        replay: std::sync::Arc<ReplayLog>,
        capture_output: Option<PathBuf>,
        replay_sha256: String,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(actor) = std::env::var("VERA20K_REPLAY_ACTOR")
            .ok()
            .and_then(|id| id.parse().ok())
        {
            self.start_actor_probe(actor, Some(crate::util::time::Instant::now()));
        }
        self.controls = Default::default();
        self.controls.controllers = replay
            .startup
            .as_deref()
            .map(|startup| startup.controller_names())
            .unwrap_or_default();
        self.replay_playback = Some(ReplayPlaybackState::Loading(replay));
        self.replay_capture_output = capture_output;
        self.replay_artifact_sha256 = Some(replay_sha256);
    }

    /// [`Self::begin_playback`] for a CnCNet client's recording.
    pub fn begin_recording(&mut self, recording: std::sync::Arc<Recording>) {
        self.end_playback();
        self.replay_playback = Some(ReplayPlaybackState::LoadingRecording(recording));
    }

    pub fn install_playback(
        &mut self,
        runtime: &mut crate::sim::runtime::SimRuntime,
        source: &crate::map::source::LoadedMapSource,
        map_hash: u64,
    ) -> anyhow::Result<Vec<crate::sim::trigger_runtime::TriggerEffect>> {
        use crate::sim::replay::ReplayPlayback;

        let playback = match self.replay_playback.take() {
            Some(ReplayPlaybackState::Loading(replay)) => {
                ReplayPlayback::prepare(runtime, replay, source, map_hash)
            }
            Some(ReplayPlaybackState::LoadingRecording(recording)) => {
                Ok(ReplayPlayback::for_recording(runtime, recording))
            }
            other => {
                self.replay_playback = other;
                anyhow::bail!("replay loader lost its immutable startup");
            }
        };
        match playback {
            Ok(mut playback) => {
                let effects = playback.take_initial_effects();
                if self.replay_capture_output.is_none()
                    && let Err(error) = playback.enable_seeking(runtime)
                {
                    log::warn!("Replay seeking unavailable: {error:#}");
                }
                self.replay_playback = Some(ReplayPlaybackState::Playing(playback));
                Ok(effects)
            }
            Err(error) => {
                self.replay_playback = Some(ReplayPlaybackState::Failed(format!("{error:#}")));
                Err(error)
            }
        }
    }

    pub fn playback_can_advance(&self) -> bool {
        matches!(&self.replay_playback, Some(ReplayPlaybackState::Playing(playback))
            if playback.can_advance() && !self.controls.paused
                && self.controls.drag.is_none() && playback.seek_progress().is_none())
    }

    /// The replay plays on: installed, not failed and not at its end.
    pub fn playback_playing(&self) -> bool {
        matches!(
            &self.replay_playback,
            Some(ReplayPlaybackState::Playing(playback))
                if !playback.is_finished() && playback.failure().is_none()
        )
    }

    pub fn playback_status(&self) -> Option<String> {
        Some(match self.replay_playback.as_ref()? {
            ReplayPlaybackState::Loading(_) | ReplayPlaybackState::LoadingRecording(_) => {
                crate::i18n::tr("VERA:LoadingReplay")
            }
            ReplayPlaybackState::Failed(error) => {
                crate::i18n::tr_fill("VERA:ReplayFailed", &[("error", error)])
            }
            ReplayPlaybackState::Playing(playback) => match playback.failure() {
                Some(error) => crate::i18n::tr_fill("VERA:ReplayFailed", &[("error", &error)]),
                None if self.controls.error.is_some() => crate::i18n::tr_fill(
                    "VERA:ReplayFailed",
                    &[("error", &self.controls.error.as_deref().unwrap_or_default())],
                ),
                None => {
                    let time = |frame: u32| {
                        replay_controls::clock(frame as usize, playback.tick_hz() as usize)
                    };
                    played_status(playback.is_finished(), playback.recording_run(), time)
                }
            },
        })
    }

    /// The recorded-state check for a finished playback. A failed or
    /// incomplete playback has no verification to report.
    pub fn playback_verification(
        &self,
        runtime: &crate::sim::runtime::SimRuntime,
    ) -> anyhow::Result<Option<crate::sim::replay::ReplayVerification>> {
        match &self.replay_playback {
            Some(ReplayPlaybackState::Playing(playback))
                if playback.failure().is_none() && playback.is_finished() =>
            {
                Ok(Some(playback.verification(runtime)?))
            }
            _ => Ok(None),
        }
    }

    pub fn playback_failure(&self) -> Option<&str> {
        match &self.replay_playback {
            Some(ReplayPlaybackState::Failed(error)) => Some(error.as_str()),
            Some(ReplayPlaybackState::Playing(playback)) => playback.failure(),
            _ => None,
        }
    }

    /// Disjoint borrows keep the recorder/observation owner beside playback;
    /// no caller moves the cursor out or temporarily disables the input gate.
    /// Whether a command execution log observes each applied command.
    pub fn observes_commands(&self) -> bool {
        self.command_executions.is_some()
    }

    pub fn playback_and_observations_mut(
        &mut self,
    ) -> (
        Option<&mut crate::sim::replay::ReplayPlayback>,
        Option<&mut CommandExecutionLog>,
    ) {
        let playback = match &mut self.replay_playback {
            Some(ReplayPlaybackState::Playing(playback)) => Some(playback),
            _ => None,
        };
        (playback, self.command_executions.as_mut())
    }

    pub fn playback_capture_ready(&self) -> bool {
        self.replay_capture_output.is_some()
            && match &self.replay_playback {
                Some(ReplayPlaybackState::Failed(_)) => true,
                Some(ReplayPlaybackState::Playing(playback)) => !playback.can_advance(),
                _ => false,
            }
    }

    pub fn playback_capture_requested(&self) -> bool {
        self.replay_capture_output.is_some()
    }

    /// The explicit automation flag captures the same final visible frame.
    /// Files are exclusively created; ordinary replay never writes a capture
    /// or exits automatically.
    pub fn complete_playback_capture(
        &mut self,
        runtime: &crate::sim::runtime::SimRuntime,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> anyhow::Result<()> {
        use anyhow::Context;
        use image::ImageEncoder;
        use std::io::Write;
        anyhow::ensure!(
            self.playback_capture_ready(),
            "replay capture is not complete"
        );
        anyhow::ensure!(
            pixels.len() as u64 == u64::from(width) * u64::from(height) * 4,
            "replay BGRA readback dimensions differ"
        );
        let path = self
            .replay_capture_output
            .as_ref()
            .context("replay capture path")?;
        let mut rgba = pixels.to_vec();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &rgba,
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )?;
        let verification = match &self.replay_playback {
            Some(ReplayPlaybackState::Playing(playback)) if playback.failure().is_none() => {
                Some(playback.verification(runtime)?)
            }
            _ => None,
        };
        if let Some(verified) = &verification {
            log::info!(
                "Rendered replay verified {} checkpoints through frame {}, final state {:016x}",
                verified.checked_hashes,
                verified.final_tick,
                verified.final_state_hash
            );
        }
        let receipt = serde_json::json!({
            "replay_sha256": self.replay_artifact_sha256,
            "png_sha256": crate::util::sha256::sha256_hex(&png),
            "width": width, "height": height, "status": self.playback_status(),
            "verification": verification,
            "recorded_final_state_hash": match &self.replay_playback {
                Some(ReplayPlaybackState::Playing(playback)) => playback.recorded_final_hash(), _ => None,
            },
        });
        for (output, bytes) in [
            (path.clone(), png),
            (
                path.with_extension("json"),
                serde_json::to_vec_pretty(&receipt)?,
            ),
        ] {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        self.replay_capture_output = None;
        Ok(())
    }

    pub fn begin_command_observation(&mut self) {
        self.command_executions = Some(CommandExecutionLog::default());
    }
    pub fn take_command_observations(
        &mut self,
    ) -> anyhow::Result<Vec<CommandExecutionObservation>> {
        let Some(log) = self.command_executions.as_mut() else {
            return Ok(Vec::new());
        };
        anyhow::ensure!(!log.overflowed, "command execution observation overflowed");
        Ok(std::mem::take(&mut log.records))
    }
    pub fn end_command_observation(&mut self) {
        self.command_executions = None;
    }

    /// Active diagnostic replay log, when recording has started for this segment.
    pub fn replay_log(&self) -> Option<&ReplayLog> {
        self.replay_log.as_ref()
    }

    /// Mutable access to the active diagnostic replay log, when recording.
    pub fn replay_log_mut(&mut self) -> Option<&mut ReplayLog> {
        self.replay_log.as_mut()
    }

    /// Whether the active replay segment still needs its initial startup
    /// record attached (before any ticks or scenario services are recorded).
    pub fn replay_startup_needed(&self) -> bool {
        !self.is_replay_playback()
            && self.replay_log.as_ref().is_none_or(|log| {
                log.startup.is_none()
                    && log.ticks.is_empty()
                    && log.initial_scenario_services.is_empty()
            })
    }

    #[cfg(feature = "debug-tools")]
    pub fn request_toggle_reveal(&mut self) {
        self.pending_toggle_reveal = true;
    }

    #[cfg(feature = "debug-tools")]
    pub fn take_toggle_reveal(&mut self) -> bool {
        std::mem::take(&mut self.pending_toggle_reveal)
    }

    /// Open before the first frame or scenario service input of this timeline.
    pub fn get_or_begin_replay(
        &mut self,
        runtime: &crate::sim::runtime::SimRuntime,
    ) -> Option<&mut ReplayLog> {
        if self.is_replay_playback() {
            return None;
        }
        let sim = &runtime.simulation;
        // Trainer changes are deliberately outside the ordinary command log.
        // The caller closes the valid prefix before the first such mutation;
        // never emit an apparently replayable continuation afterward.
        if sim.trainer_modified() {
            self.replay_log = None;
            return None;
        }
        if self.replay_log.is_none() {
            self.replay_startup_refusal = None;
        }
        Some(self.replay_log.get_or_insert_with(|| {
            let mut log = ReplayLog::new(crate::sim::replay::ReplayHeader {
                pixel_conversion_bounds: sim.session().pixel_conversion_bounds(),
                version: crate::sim::replay::REPLAY_VERSION,
                tick_hz: crate::app::types::SIM_TICK_HZ,
                seed: sim.session().seed(),
                map_name: sim.session().map_name().to_owned(),
                rules_hash: runtime.resources.rules.simulation_config_hash(),
            });
            log.metadata = Some(crate::sim::replay::ReplayMetadata::current());
            log
        }))
    }

    /// Attach startup only before any commands or scenario service has been
    /// recorded. The Simulation and accepted launch remain the sole owners.
    pub fn retain_replay_startup(
        &mut self,
        runtime: &crate::sim::runtime::SimRuntime,
        launch: Option<crate::sim::replay::ReplayLaunchInput<'_>>,
        source: Option<&crate::map::source::LoadedMapSource>,
        map_hash: Option<u64>,
        options: crate::sim::replay::ReplayStartOptions,
        session: &crate::app::match_runtime::session::MatchSession,
    ) {
        let Some(log) = self.replay_log.as_mut().filter(|log| {
            log.startup.is_none()
                && log.ticks.is_empty()
                && log.initial_scenario_services.is_empty()
        }) else {
            return;
        };
        let (Some(launch), Some(source), Some(map_hash)) = (launch, source, map_hash) else {
            return;
        };
        match crate::sim::replay::ReplayStartup::capture(
            runtime,
            launch,
            source,
            map_hash,
            crate::app::types::SIM_TICK_MS,
            options,
        )
        .and_then(|mut startup| {
            startup.room_inis = session.record_room_inis()?;
            Ok(startup)
        }) {
            Ok(startup) => {
                log.header.version = crate::sim::replay::REPLAY_VERSION;
                log.startup = Some(Box::new(startup));
            }
            Err(error) => {
                if let Some(refusal) = self.new_replay_startup_refusal(&error) {
                    log::warn!("This match's replay cannot be replayed: {refusal}");
                }
            }
        }
    }

    /// Go on recording a match that was loaded from a save. Call it before
    /// the loaded world's first frame or service input.
    pub fn resume_from_save(&mut self, start: Option<&[u8]>) {
        self.saved_start = start.map(<[u8]>::to_vec);
    }

    /// Open the loaded match's segment with the world as it is now.
    pub fn resume_replay(
        &mut self,
        runtime: &mut crate::sim::runtime::SimRuntime,
        every_frame_network: bool,
    ) {
        let Some(saved) = self.saved_start.take() else {
            return;
        };
        if !self.replay_startup_needed() || self.get_or_begin_replay(runtime).is_none() {
            return;
        }
        match crate::sim::replay::ReplayStartup::resume(
            &saved,
            &mut runtime.simulation,
            every_frame_network,
        ) {
            Ok(startup) => {
                if let Some(log) = self.replay_log.as_mut() {
                    log.header.version = crate::sim::replay::REPLAY_VERSION;
                    log.startup = Some(Box::new(startup));
                }
            }
            Err(error) => log::warn!("The loaded match has no replay: {error:#}"),
        }
    }

    /// Whether the next frame opens the segment of a loaded match.
    pub fn resumes_replay(&self) -> bool {
        self.saved_start.is_some()
    }

    /// The match's start for a save, so that its replay goes on after a load.
    pub fn replay_start_for_save(&self) -> Option<Vec<u8>> {
        self.saved_start.clone().or_else(|| {
            self.replay_log
                .as_ref()
                .and_then(|log| log.startup.as_ref())
                .and_then(|startup| startup.for_save())
        })
    }

    /// Keep what the match's own file needs besides the log: the map's bytes
    /// as they were loaded and, for a match that can jump, its minutes.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn begin_match_file(
        &mut self,
        source: Option<&crate::map::source::LoadedMapSource>,
        assets: Option<&crate::assets::asset_manager::AssetManager>,
    ) {
        use crate::sim::replay::LiveMinutes;
        let Some(log) = self
            .replay_log
            .as_ref()
            .filter(|log| self.match_file.is_none() && log.ticks.is_empty())
        else {
            return;
        };
        let battle = log
            .startup
            .as_deref()
            .is_some_and(|startup| startup.session().is_battle());
        let (true, Some(source), Some(assets)) = (battle, source, assets) else {
            return;
        };
        let map = crate::map::source::map_bytes(source, assets)
            .and_then(|map| log.check_packs(&map).map(|()| map));
        match map {
            Ok(map) => {
                let minutes = log.carries_actions().then(LiveMinutes::start);
                self.match_file = Some(MatchFile {
                    map,
                    minutes: minutes.and_then(|started| {
                        started
                            .inspect_err(|error| log::warn!("Replay minutes: {error:#}"))
                            .ok()
                    }),
                });
            }
            Err(error) => log::warn!("This match has no replay file: {error:#}"),
        }
    }

    /// Call with the world about to run its next frame.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn before_recorded_frame(
        &mut self,
        sim: &mut crate::sim::world::Simulation,
        checksums: &crate::sim::command_queue::FrameChecksumState,
    ) {
        if let (Some(log), Some(minutes)) = (
            self.replay_log.as_ref(),
            self.match_file
                .as_mut()
                .and_then(|file| file.minutes.as_mut()),
        ) {
            minutes.before_frame(log, sim, checksums);
        }
    }

    /// A segment reports each refusal once. A network match retries startup on
    /// every frame pass while it waits at frame zero, and gets the same answer.
    fn new_replay_startup_refusal(&mut self, error: &anyhow::Error) -> Option<String> {
        let refusal = format!("{error:#}");
        if self.replay_startup_refusal.as_deref() == Some(refusal.as_str()) {
            return None;
        }
        self.replay_startup_refusal = Some(refusal.clone());
        Some(refusal)
    }

    /// Persist and consume the active segment. `Ok(None)` when there is no
    /// segment or it recorded nothing. A successful write consumes the log so
    /// repeated teardown hooks cannot duplicate it; any failure restores it
    /// for a later retry. Writes `replay_tick{session_tick}_{unix_secs}.json`
    /// under `replays_dir`; when that name is already taken by an earlier
    /// segment of the same `(tick, second)`, the new segment publishes as
    /// `replay_tick{session_tick}_{unix_secs}_{n}.json` instead of replacing
    /// it (see [`reserve_segment_path`]).
    pub fn flush_to(
        &mut self,
        session_tick: u64,
        replays_dir: &Path,
        unix_secs: u64,
    ) -> anyhow::Result<Option<ReplayLogFlush>> {
        // The browser has no std::fs and nothing reads a segment back: it goes
        // straight to the host, or nowhere when the host takes no replays.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            let Some(log) = self.replay_log.take() else {
                return Ok(None);
            };
            if (log.ticks.is_empty() && log.initial_scenario_services.is_empty())
                || !crate::web::host::has_replay_callback()
            {
                return Ok(None);
            }
            let name = format!("replay_tick{session_tick}_{unix_secs}.json");
            let mut bytes = Vec::new();
            let written = log
                .write_json(&mut bytes)
                .and_then(|()| crate::web::host::hand_over_replay(&name, &bytes));
            if let Err(error) = written {
                self.replay_log = Some(log);
                return Err(error);
            }
            return Ok(Some(ReplayLogFlush {
                path: replays_dir.join(name),
                tick_count: log.ticks.len(),
            }));
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            if self.match_file.is_some() {
                match self.write_match_file(session_tick, replays_dir, unix_secs) {
                    // A match that an error cut off has no end to play back
                    // to, and a disk may be full. The plain log keeps the
                    // match's commands and hashes then.
                    Err(error) => log::error!("The match's replay file: {error:#}"),
                    written => return written,
                }
            }
            let logged =
                self.flush_to_with_writer(session_tick, replays_dir, unix_secs, |log, file| {
                    log.write_json(file)
                });
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            if logged.is_ok() {
                self.match_file = None;
            }
            logged
        }
    }

    /// The finished match as one `.vrep` file. Nothing else is written.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn write_match_file(
        &mut self,
        session_tick: u64,
        replays_dir: &Path,
        unix_secs: u64,
    ) -> anyhow::Result<Option<ReplayLogFlush>> {
        let Some(log) = self.replay_log.take() else {
            return Ok(None);
        };
        if log.ticks.is_empty() {
            self.match_file = None;
            return Ok(None);
        }
        let Some(mut file) = self.match_file.take() else {
            self.replay_log = Some(log);
            return Ok(None);
        };
        let written = (|| {
            crate::util::file_system::create_dir_all(replays_dir)?;
            let stem = format!("replay_tick{session_tick}_{unix_secs}");
            let path = std::iter::once(format!("{stem}.vrep"))
                .chain((1u32..).map(|n| format!("{stem}_{n}.vrep")))
                .map(|name| replays_dir.join(name))
                .find(|path| !path.exists())
                .expect("an unused name");
            log.write_match(&file.map, file.minutes.take(), &path)?;
            anyhow::Ok(path)
        })();
        match written {
            Ok(path) => {
                prune_old_segments(&path, self.replay_retention);
                Ok(Some(ReplayLogFlush {
                    path,
                    tick_count: log.ticks.len(),
                }))
            }
            Err(error) => {
                self.replay_log = Some(log);
                self.match_file = Some(file);
                Err(error)
            }
        }
    }

    fn flush_to_with_writer(
        &mut self,
        session_tick: u64,
        replays_dir: &Path,
        unix_secs: u64,
        write: impl FnOnce(&ReplayLog, &mut std::fs::File) -> anyhow::Result<()>,
    ) -> anyhow::Result<Option<ReplayLogFlush>> {
        let Some(log) = self.replay_log.take() else {
            return Ok(None);
        };
        if log.ticks.is_empty() && log.initial_scenario_services.is_empty() {
            return Ok(None);
        }

        let result = (|| {
            crate::util::file_system::create_dir_all(replays_dir)?;
            let (path, mut file) = reserve_segment_path(replays_dir, session_tick, unix_secs)?;
            // Keep the exclusively created handle through the write. Reopening
            // its path could truncate a replacement supplied after reservation.
            let written = write(&log, &mut file);
            drop(file);
            if let Err(error) = written {
                // Close before deleting so retry cleanup also works on Windows.
                let _ = crate::util::file_system::remove_file(&path);
                return Err(error.context(format!("Diagnostic log: {}", path.display())));
            }
            prune_old_segments(&path, self.replay_retention);
            Ok(Some(ReplayLogFlush {
                path,
                tick_count: log.ticks.len(),
            }))
        })();

        if result.is_err() {
            self.replay_log = Some(log);
        }
        result
    }

    /// Close the active segment at a timeline boundary (new match install or
    /// in-scenario load). Unlike the retry-safe teardown flush, a write
    /// failure here DISCARDS the segment: retaining it would let the next
    /// timeline's ticks append under the previous timeline's header, and a
    /// mixed-timeline artifact misleads exactly the desync investigation this
    /// log exists for. The loss is logged.
    pub fn close_segment_for_new_timeline(
        &mut self,
        session_tick: u64,
        replays_dir: &Path,
        unix_secs: u64,
    ) -> anyhow::Result<Option<ReplayLogFlush>> {
        let result = self.flush_to(session_tick, replays_dir, unix_secs);
        if result.is_err() {
            self.replay_log = None;
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            self.match_file = None;
        }
        self.saved_start = None;
        result
    }
}

use crate::app::recent_replays::{is_packed, segment_age};

/// Keep the newest match files and the newest diagnostic logs, counted apart,
/// and gzip all but the newest plain logs. The file just written always stays:
/// a restored match can finish on a lower tick in the same second, or after a
/// clock change, so its name need not sort last.
fn prune_old_segments(current: &Path, policy: crate::util::config::ReplayConfig) {
    if !policy.compress {
        return;
    }
    let Some(replays_dir) = current.parent() else {
        return;
    };
    let policy = policy.normalized();
    // The file just written fills one place of its own kind.
    let (new_match, new_segment) = if is_packed(current) { (1, 0) } else { (0, 1) };
    let keep_matches = policy.keep_segments - new_match;
    let keep = policy.keep_segments - new_segment;
    let keep_plain = policy.keep_plain_segments - new_segment;
    let Ok(entries) = crate::util::file_system::read_dir(replays_dir) else {
        return;
    };
    let (mut matches, mut segments): (Vec<_>, Vec<_>) = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.file_name() == current.file_name() || !entry.file_type().ok()?.is_file() {
                return None;
            }
            let age = segment_age(path.file_name()?.to_str()?)?;
            Some((age, path))
        })
        .partition(|(_, path)| is_packed(path));
    matches.sort_unstable();
    segments.sort_unstable();
    let old_matches = matches.len().saturating_sub(keep_matches);
    let total = segments.len();
    let delete_from = total.saturating_sub(keep);
    let archive_until = total.saturating_sub(keep_plain);
    for (index, (_, path)) in segments.iter().enumerate() {
        if index < delete_from || index >= archive_until {
            continue;
        }
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
            && let Err(error) = crate::util::gzip::gzip_file(path)
        {
            log::warn!(
                "Could not archive diagnostic log {}: {error}",
                path.display()
            );
        }
    }
    for (_, path) in matches[..old_matches]
        .iter()
        .chain(&segments[..delete_from])
    {
        if let Err(error) = crate::util::file_system::remove_file(path) {
            log::warn!(
                "Could not delete old diagnostic log {}: {error}",
                path.display()
            );
        }
    }
}

/// Reserve an unused publication name for one diagnostic segment.
///
/// Two distinct segments can legitimately close at the same simulation tick
/// inside the same Unix second — e.g. an in-scenario load closes the outgoing
/// timeline and the restored timeline replays back to the same close tick —
/// and for a desync investigation both command/hash traces are exactly what
/// must survive, so a later segment never replaces an earlier one. The first
/// segment at a `(tick, second)` keeps the canonical
/// `replay_tick{tick}_{secs}.json` name that existing consumers expect; a
/// colliding segment takes `replay_tick{tick}_{secs}_{n}.json` with an
/// incrementing `n`. Each candidate is claimed with an exclusive `create_new`
/// open, so concurrent or repeated flushes can never settle on the same path
/// even when they race past an existence check.
fn reserve_segment_path(
    replays_dir: &Path,
    session_tick: u64,
    unix_secs: u64,
) -> anyhow::Result<(PathBuf, std::fs::File)> {
    let stem = format!("replay_tick{session_tick}_{unix_secs}");
    let mut suffix: u32 = 0;
    loop {
        let path = if suffix == 0 {
            replays_dir.join(format!("{stem}.json"))
        } else {
            replays_dir.join(format!("{stem}_{suffix}.json"))
        };
        // A previous flush can have left a compressed segment or only
        // its history directory. Both still own this recording name.
        if crate::util::gzip::archive_path(&path).exists()
            || crate::app::recent_replays::archive_directory(&path).is_some_and(|dir| dir.exists())
        {
            suffix += 1;
            continue;
        }
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                suffix += 1;
            }
            Err(error) => {
                return Err(anyhow::Error::new(error).context(format!(
                    "Failed to reserve diagnostic-log name: {}",
                    path.display()
                )));
            }
        }
    }
}

/// The status line of a replay that plays or has ended. `run` is what a CnCNet
/// client's recording did so far, `time` a frame's place in it.
fn played_status(
    finished: bool,
    run: Option<&RecordingRun>,
    time: impl Fn(u32) -> String,
) -> String {
    use crate::i18n::{tr, tr_fill};

    // The recorded match took another course from here on.
    let differs = run.and_then(|run| run.first_difference);
    let status = match (finished, differs.map(|first| time(first.frame))) {
        (false, None) => tr("VERA:ReplayPlaying"),
        (true, None) => tr("VERA:ReplayEnded"),
        (false, Some(time)) => tr_fill("VERA:RecordingDiffers", &[("time", &time)]),
        (true, Some(time)) => tr_fill("VERA:RecordingEndedDiffers", &[("time", &time)]),
    };
    let Some(run) = run.filter(|_| finished) else {
        return status;
    };
    let unchecked = run.frames.saturating_sub(run.checksums);
    let notes = [
        (!run.complete).then(|| tr("VERA:RecordingCutOff")),
        (unchecked > 0).then(|| {
            tr_fill(
                "VERA:RecordingUnchecked",
                &[("count", &unchecked.to_string())],
            )
        }),
    ];
    // Whole sentences, before the line that ends without a full stop.
    let mut text = String::new();
    for note in notes.into_iter().flatten() {
        text += &note;
        if !note.ends_with('。') {
            text.push(' ');
        }
    }
    text + &status
}

#[cfg(all(test, tests_app_match))]
mod tests {
    #[test]
    fn the_status_line_says_from_when_a_recording_differs() {
        use super::{played_status, replay_controls::clock};
        use crate::sim::headless_scenario::recording::{ChecksumDifference, RecordingRun};

        let same = RecordingRun {
            complete: true,
            frames: 9_000,
            checksums: 9_000,
            ..RecordingRun::default()
        };
        let mut other = same.clone();
        other.first_difference = Some(ChecksumDifference {
            frame: 45 * 125,
            ..ChecksumDifference::default()
        });
        let status = |finished, run: Option<&RecordingRun>| {
            let text = played_status(finished, run, |frame| clock(frame as usize, 45));
            assert!(!text.contains('{') && !text.contains("VERA:"), "{text}");
            text
        };
        for finished in [false, true] {
            let differs = status(finished, Some(&other));
            assert!(differs.contains("02:05"), "{differs}");
            assert_ne!(differs, status(finished, Some(&same)));
            assert_eq!(status(finished, None), status(finished, Some(&same)));
        }
        assert_ne!(status(true, Some(&other)), status(false, Some(&other)));

        // What the end also says of a recording that was cut off, and of
        // frames that nothing was compared with.
        let mut cut = same.clone();
        cut.complete = false;
        let mut unchecked = same.clone();
        unchecked.checksums = 8_877;
        assert_eq!(status(false, Some(&cut)), status(false, None));
        assert_eq!(status(false, Some(&unchecked)), status(false, None));
        let ended = status(true, None);
        let note = |run| status(true, Some(run)).replacen(&ended, "", 1);
        assert_eq!(
            note(&cut),
            format!("{} ", crate::i18n::tr("VERA:RecordingCutOff"))
        );
        assert!(status(true, Some(&cut)).ends_with(&ended));
        assert!(note(&unchecked).contains("123"), "{}", note(&unchecked));
        assert!(!note(&cut).contains("123"));
    }

    use super::MatchDiagnosticsState;
    use crate::sim::replay::{ReplayHeader, ReplayLog};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST_PATH: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn actor_observer_is_active_before_a_draw_and_until_explicit_end() {
        let diagnostics = MatchDiagnosticsState::default();
        assert!(!diagnostics.actor_presentation_observer_active());
        diagnostics.observe_actor_presentation(7);
        assert!(diagnostics.actor_presentation_observer_active());
        assert!(diagnostics.actor_presentation().is_none());
        diagnostics.begin_presentation_observation();
        assert!(diagnostics.actor_presentation_observer_active());
        diagnostics.end_presentation_observation();
        assert!(!diagnostics.actor_presentation_observer_active());
        assert!(!diagnostics.traces_actor_draws());

        diagnostics.start_actor_probe(7, Some(crate::util::time::Instant::now()));
        assert!(diagnostics.traces_actor_draws());
        assert!(!diagnostics.actor_presentation_observer_active());
    }

    #[cfg(feature = "debug-tools")]
    #[test]
    fn trainer_modified_world_cannot_resume_normal_replay_recording() {
        use crate::sim::cheats::{CheatFlags, DebugSessionContext};
        use crate::sim::house_state::HouseState;
        let mut sim = crate::sim::world::Simulation::with_seed(17);
        let owner = sim.intern("Allies");
        sim.register_house(HouseState::new(owner, 0, None, true, 500, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let mut runtime = crate::sim::runtime::SimRuntime::from_simulation(sim);
        let mut diagnostics = MatchDiagnosticsState::default();
        assert!(diagnostics.get_or_begin_replay(&runtime).is_some());
        runtime
            .simulation
            .set_debug_session_context(DebugSessionContext::Offline);
        runtime
            .simulation
            .set_cheat_flags(CheatFlags {
                infinite_money: true,
                money_target: 1000,
                ..Default::default()
            })
            .unwrap();
        runtime
            .simulation
            .apply_debug_tools(crate::rules::ruleset::RuleSet::empty_for_test());
        assert!(diagnostics.get_or_begin_replay(&runtime).is_none());
        assert!(diagnostics.replay_log.is_none());
        runtime.simulation.clear_debug_tools();
        assert!(
            diagnostics.get_or_begin_replay(&runtime).is_none(),
            "switching off cannot make a mutated world replayable"
        );
    }

    fn test_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "vera20k-gsi-17-08-{}-{label}-{}",
            std::process::id(),
            NEXT_TEST_PATH.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn sample_log_with(seed: u64, map_name: &str, state_hash: u64) -> ReplayLog {
        let mut log = ReplayLog::new(ReplayHeader {
            pixel_conversion_bounds: Default::default(),
            version: crate::sim::replay::REPLAY_VERSION,
            tick_hz: 15,
            seed,
            map_name: map_name.to_owned(),
            rules_hash: 0x5678,
        });
        log.record_tick(41, Vec::new(), Some(state_hash));
        log
    }

    fn sample_log() -> ReplayLog {
        sample_log_with(0x1234, "gsi_17_08.map", 0x9abc)
    }

    fn diagnostics_with_segment() -> MatchDiagnosticsState {
        MatchDiagnosticsState {
            replay_log: Some(sample_log()),
            ..Default::default()
        }
    }

    #[test]
    fn a_segment_logs_its_replay_startup_refusal_once() {
        let runtime = crate::sim::runtime::SimRuntime::from_simulation(
            crate::sim::world::Simulation::with_seed(17),
        );
        let mut diagnostics = MatchDiagnosticsState::default();
        diagnostics.get_or_begin_replay(&runtime).unwrap();
        let refusal = anyhow::anyhow!("generated/legacy maps lack authored replay startup");
        assert!(diagnostics.new_replay_startup_refusal(&refusal).is_some());
        assert!(diagnostics.new_replay_startup_refusal(&refusal).is_none());
        // The next segment reports its own refusal.
        diagnostics.replay_log = None;
        diagnostics.get_or_begin_replay(&runtime).unwrap();
        assert!(diagnostics.new_replay_startup_refusal(&refusal).is_some());
    }

    #[test]
    fn source_grants_allow_an_automatic_replay_segment() {
        use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
        use crate::sim::house_state::HouseState;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        for (name, human) in [("Shared", true), ("Third", false)] {
            let owner = sim.intern(name);
            sim.register_house(HouseState::new(owner, 0, None, human, 0, 1));
        }
        sim.install_session_mode(ScenarioGameMode::Lan);
        sim.session_mut_for_test()
            .install_shared_house_sources_for_test(vec![0, 0], Some(0));
        sim.install_control_grants(vec![ControlGrant {
            source: 0,
            house: 1,
            level: ControlGrantLevel::FullControl,
        }])
        .unwrap();

        let runtime = crate::sim::runtime::SimRuntime::from_simulation(sim);
        let mut diagnostics = MatchDiagnosticsState::default();
        assert!(diagnostics.get_or_begin_replay(&runtime).is_some());
        assert!(diagnostics.replay_log.is_some());
        assert!(diagnostics.replay_startup_refusal.is_none());
    }

    #[test]
    fn gsi_17_08_success_writes_decodable_json_once_and_consumes_log() {
        let root = test_path("success");
        let mut diagnostics = diagnostics_with_segment();

        let flush = diagnostics
            .flush_to(41, &root, 1_234)
            .expect("flush succeeds")
            .expect("nonempty log flushes");
        assert!(diagnostics.replay_log.is_none());
        assert_eq!(flush.tick_count, 1);
        assert_eq!(flush.path, root.join("replay_tick41_1234.json"));

        let decoded = ReplayLog::load(&flush.path).expect("written JSON decodes");
        assert_eq!(decoded.header.seed, 0x1234);
        assert_eq!(decoded.header.map_name, "gsi_17_08.map");
        assert_eq!(decoded.ticks.len(), 1);
        assert_eq!(decoded.ticks[0].tick, 41);
        assert_eq!(decoded.ticks[0].state_hash, Some(0x9abc));

        assert!(
            diagnostics
                .flush_to(41, &root, 1_235)
                .expect("repeat is a no-op")
                .is_none()
        );
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// #1338 core regression: two different segments closed at the same
    /// simulation tick inside the same Unix second must both survive as their
    /// own decodable artifacts. Before the fix the second `std::fs::write`
    /// silently replaced the first segment's file.
    #[test]
    fn gsi_17_08_colliding_segments_publish_side_by_side_without_overwrite() {
        let root = test_path("collision");
        let mut first = diagnostics_with_segment();
        let mut second = MatchDiagnosticsState {
            replay_log: Some(sample_log_with(0xBEEF, "restored.map", 0x5555)),
            ..Default::default()
        };

        let first_flush = first
            .flush_to(41, &root, 1_234)
            .expect("first close succeeds")
            .expect("first segment flushes");
        let second_flush = second
            .flush_to(41, &root, 1_234)
            .expect("second close succeeds")
            .expect("second segment flushes");

        // The first segment keeps the canonical name for existing consumers;
        // the colliding segment takes an incrementing suffix.
        assert_eq!(first_flush.path, root.join("replay_tick41_1234.json"));
        assert_eq!(second_flush.path, root.join("replay_tick41_1234_1.json"));
        assert!(first.replay_log.is_none());
        assert!(second.replay_log.is_none());

        let first_log = ReplayLog::load(&first_flush.path).expect("first artifact decodes");
        let second_log = ReplayLog::load(&second_flush.path).expect("second artifact decodes");
        assert_eq!(first_log.header.seed, 0x1234);
        assert_eq!(first_log.ticks[0].state_hash, Some(0x9abc));
        assert_eq!(second_log.header.seed, 0xBEEF);
        assert_eq!(second_log.ticks[0].state_hash, Some(0x5555));

        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The realistic in-scenario-load shape from #1338: the outgoing timeline
    /// closes at (tick, second) via the new-timeline close path, the restored
    /// timeline replays back to the same close tick, and its teardown/exit
    /// flush lands on the identical facts. Both timelines' traces survive.
    #[test]
    fn replay_load_and_teardown_closes_at_same_tick_keep_both_segments() {
        let root = test_path("load-close-collision");
        let mut outgoing = diagnostics_with_segment();
        let first = outgoing
            .close_segment_for_new_timeline(41, &root, 1_234)
            .expect("load close succeeds")
            .expect("outgoing segment closes");
        assert_eq!(first.path, root.join("replay_tick41_1234.json"));

        // The restored timeline lazily opens a fresh segment (different
        // header), replays to the same tick, and leaves via a teardown flush.
        let mut restored = MatchDiagnosticsState {
            replay_log: Some(sample_log_with(0xAAAA, "restored.map", 0x1111)),
            ..Default::default()
        };
        let second = restored
            .flush_to(41, &root, 1_234)
            .expect("teardown flush succeeds")
            .expect("restored segment flushes");
        assert_eq!(second.path, root.join("replay_tick41_1234_1.json"));

        assert_eq!(ReplayLog::load(&first.path).unwrap().header.seed, 0x1234);
        assert_eq!(ReplayLog::load(&second.path).unwrap().header.seed, 0xAAAA);
        assert!(outgoing.replay_log.is_none());
        assert!(restored.replay_log.is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_match_without_a_replay_file_leaves_its_log() {
        let root = test_path("broke-off");
        let mut diagnostics = diagnostics_with_segment();
        diagnostics.match_file = Some(super::MatchFile {
            map: Vec::new(),
            minutes: None,
        });
        let flush = diagnostics.flush_to(41, &root, 1_234).unwrap().unwrap();
        assert_eq!(flush.path, root.join("replay_tick41_1234.json"));
        assert_eq!(ReplayLog::load(&flush.path).unwrap().header.seed, 0x1234);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        assert!(diagnostics.replay_log.is_none() && diagnostics.match_file.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn match_files_and_diagnostic_segments_are_pruned_apart() {
        let root = test_path("prune-apart");
        std::fs::create_dir_all(&root).unwrap();
        let kept = "a friend's match.vrep";
        std::fs::write(root.join(kept), b"kept").unwrap();
        // The CnCNet client's recordings are never the game's to delete.
        let recordings = (1..=30).map(|n| format!("replay_tick9_{n}.yrrp"));
        for name in recordings.clone() {
            std::fs::write(root.join(name), b"kept").unwrap();
        }
        for seconds in 1..=22 {
            std::fs::write(root.join(format!("replay_tick9_{seconds}.vrep")), b"").unwrap();
        }
        for seconds in 30..=55 {
            std::fs::write(root.join(format!("replay_tick9_{seconds}.json")), b"{}").unwrap();
        }
        // The match just written has the oldest name: it still stays.
        let current = root.join("replay_tick9_1.vrep");
        let off = crate::util::config::ReplayConfig {
            compress: false,
            keep_segments: 1,
            keep_plain_segments: 1,
        };
        super::prune_old_segments(&current, off);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 31 + 22 + 26);
        super::prune_old_segments(&current, Default::default());
        let exists = |name: &str| root.join(name).is_file();
        assert!(exists("replay_tick9_1.vrep"));
        assert!(exists(kept));
        assert!(!exists("replay_tick9_3.vrep") && exists("replay_tick9_4.vrep"));
        assert!(
            exists("replay_tick9_22.vrep"),
            "match files stay as written"
        );
        assert!(!exists("replay_tick9_35.json.gz") && exists("replay_tick9_36.json.gz"));
        assert!(exists("replay_tick9_55.json"));
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 31 + 20 + 20);
        assert!(recordings.into_iter().all(|name| exists(&name)));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn partial_write_failure_restores_the_segment_and_reuses_the_reserved_name() {
        use std::io::Write;
        struct PartialWriter<'a> {
            file: &'a mut std::fs::File,
            written: usize,
        }
        impl Write for PartialWriter<'_> {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.written != 0 {
                    return Err(std::io::Error::other("injected partial-write failure"));
                }
                let length = bytes.len().min(17);
                self.file.write_all(&bytes[..length])?;
                self.written = length;
                Ok(length)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                self.file.flush()
            }
        }
        let root = test_path("partial-write");
        let first = diagnostics_with_segment()
            .flush_to(41, &root, 1234)
            .unwrap()
            .unwrap();
        let original_bytes = std::fs::read(&first.path).unwrap();
        let mut second = MatchDiagnosticsState {
            replay_log: Some(sample_log_with(0xBEEF, "restored.map", 0x5555)),
            ..Default::default()
        };
        let error = second.flush_to_with_writer(41, &root, 1234, |log, file| {
            let mut writer = PartialWriter { file, written: 0 };
            let result = log.write_json(&mut writer);
            assert_eq!(
                writer.written, 17,
                "error follows a real nonempty file write"
            );
            result
        });
        assert!(error.is_err());
        assert_eq!(second.replay_log.as_ref().unwrap().header.seed, 0xBEEF);
        assert_eq!(
            second.replay_log.as_ref().unwrap().ticks[0].state_hash,
            Some(0x5555)
        );
        let candidate = root.join("replay_tick41_1234_1.json");
        assert!(!candidate.exists(), "partial reservation must be removed");
        assert_eq!(std::fs::read(&first.path).unwrap(), original_bytes);
        let retry = second.flush_to(41, &root, 1234).unwrap().unwrap();
        assert_eq!(retry.path, candidate);
        assert_eq!(ReplayLog::load(&retry.path).unwrap().header.seed, 0xBEEF);
        assert!(second.replay_log.is_none());
        assert!(second.flush_to(41, &root, 1234).unwrap().is_none());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn reserved_handle_does_not_reopen_a_replaced_path() {
        let root = test_path("reserved-handle");
        std::fs::create_dir_all(&root).unwrap();
        let (path, mut file) = super::reserve_segment_path(&root, 41, 1234).unwrap();
        let moved = root.join("original-reservation.json");
        std::fs::rename(&path, &moved).unwrap();
        std::fs::write(&path, b"replacement sentinel").unwrap();
        sample_log().write_json(&mut file).unwrap();
        drop(file);
        assert_eq!(std::fs::read(&path).unwrap(), b"replacement sentinel");
        assert_eq!(ReplayLog::load(&moved).unwrap().header.seed, 0x1234);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn retention_keeps_the_flushed_path_readable() {
        for (label, keep, seconds) in [("same-second", 1, 1234), ("clock-back", 2, 1200)] {
            let root = test_path(label);
            let old = diagnostics_with_segment()
                .flush_to(900, &root, 1234)
                .unwrap()
                .unwrap();
            let mut restored = diagnostics_with_segment();
            restored.set_replay_retention(crate::util::config::ReplayConfig {
                compress: true,
                keep_segments: keep,
                keep_plain_segments: 1,
            });
            let current = restored.flush_to(10, &root, seconds).unwrap().unwrap();
            assert!(current.path.is_file());
            assert!(!old.path.exists());
            assert_eq!(
                crate::util::gzip::archive_path(&old.path).is_file(),
                keep == 2
            );
            assert_eq!(ReplayLog::load(&current.path).unwrap().header.seed, 0x1234);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn retention_does_not_reuse_an_archived_recording_name() {
        for keep in [1, 2] {
            let root = test_path("archive-collision");
            let first = diagnostics_with_segment()
                .flush_to(41, &root, 1234)
                .unwrap()
                .unwrap();
            let preserved = if keep == 1 {
                // An older version of the game kept a history copy.
                let history = crate::app::recent_replays::archive_directory(&first.path).unwrap();
                std::fs::create_dir_all(&history).unwrap();
                let copy = history.join("match.json");
                std::fs::copy(&first.path, &copy).unwrap();
                copy
            } else {
                crate::util::gzip::archive_path(&first.path)
            };
            let mut next = diagnostics_with_segment();
            next.set_replay_retention(crate::util::config::ReplayConfig {
                compress: true,
                keep_segments: keep,
                keep_plain_segments: 1,
            });
            next.flush_to(42, &root, 1234).unwrap().unwrap();
            assert!(!first.path.exists());
            let mut last = MatchDiagnosticsState {
                replay_log: Some(sample_log_with(0xBEEF, "restored.map", 0x5555)),
                ..Default::default()
            };
            let last = last.flush_to(41, &root, 1234).unwrap().unwrap();
            assert_eq!(last.path, root.join("replay_tick41_1234_1.json"));
            assert_eq!(ReplayLog::load(&preserved).unwrap().header.seed, 0x1234);
            assert_eq!(ReplayLog::load(&last.path).unwrap().header.seed, 0xBEEF);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    /// With compression explicitly off, prune is a no-op: every segment stays
    /// plain JSON, so the newest match is identifiable by name/mtime in a file
    /// manager. This is the behaviour the setting exists to restore.
    #[test]
    fn compression_off_keeps_every_segment_as_plain_json() {
        let root = test_path("replay-retention-off");
        std::fs::create_dir_all(&root).unwrap();
        for secs in [100_u64, 200, 300, 400, 500, 600, 700] {
            let path = root.join(format!("replay_tick41_{secs}.json"));
            std::fs::write(&path, b"segment").unwrap();
        }
        let off = crate::util::config::ReplayConfig {
            compress: false,
            keep_segments: 2,
            keep_plain_segments: 1,
        };
        super::prune_old_segments(&root.join("replay_tick41_700.json"), off);
        let names: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 7, "nothing is archived or deleted when off");
        assert!(names.iter().all(|n| n.ends_with(".json")));
        assert!(names.iter().all(|n| !n.ends_with(".json.gz")));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// With compression on, the policy is honoured: newest `keep_plain` stay
    /// JSON, older ones are gzipped, and only the newest `keep_segments`
    /// survive. This proves the previously hardcoded 5/20 are now configurable.
    #[test]
    fn compression_on_honours_configured_counts() {
        let root = test_path("replay-retention-on");
        std::fs::create_dir_all(&root).unwrap();
        for secs in [100_u64, 200, 300, 400, 500, 600] {
            let path = root.join(format!("replay_tick41_{secs}.json"));
            std::fs::write(&path, b"segment").unwrap();
        }
        let on = crate::util::config::ReplayConfig {
            compress: true,
            keep_segments: 5,
            keep_plain_segments: 2,
        };
        super::prune_old_segments(&root.join("replay_tick41_600.json"), on);
        let count = |suffix: &str| {
            std::fs::read_dir(&root)
                .unwrap()
                .filter(|e| {
                    e.as_ref()
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .ends_with(suffix)
                })
                .count()
        };
        assert_eq!(count(".json"), 2, "only keep_plain newest stay plain");
        assert_eq!(count(".json.gz"), 3, "the older three are gzipped");
        let oldest = root.join("replay_tick41_100.json");
        assert!(
            !oldest.exists(),
            "segments beyond keep_segments are deleted"
        );
        let newest = root.join("replay_tick41_600.json");
        assert!(newest.exists(), "the newest segment stays plain JSON");
        std::fs::remove_dir_all(root).unwrap();
    }
}
