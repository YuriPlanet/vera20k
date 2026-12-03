//! Hidden run that turns one authored replay JSON into an MP4 of the real
//! tactical picture. It reuses the app's replay loader and playback cursor:
//! no simulation state is reconstructed here and no frame is drawn by a
//! substitute renderer.

use std::fmt::Display;
use std::num::NonZero;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};

use crate::app::diagnostics::replay_video::audio::{CHANNELS, ReplayAudioCapture, SAMPLE_RATE};
use crate::app::diagnostics::replay_video::encoder::{ReplayVideoEncoder, output_fps};
use crate::app::diagnostics::replay_video::watermark::ReplayWatermark;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::launch::ReplayVideoRequest;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::render::GameRenderOutput;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::{AppState, PlatformState};
use crate::ui::game_screen::GameScreen;
use crate::util::time::{Duration, Instant};

pub(crate) struct ReplayVideoSession {
    request: ReplayVideoRequest,
    encoder: Option<ReplayVideoEncoder>,
    outcome: Option<Result<()>>,
    /// Recorded ticks consumed so far; one render step consumes one tick.
    advanced: u64,
    /// Frames written to the encoder.
    encoded: u64,
    clock_ms: u64,
    tick_hz: u32,
    every: u32,
    fps: u32,
    /// Whether this rendered frame must be read back.
    capture_due: bool,
    /// The finished replay's last picture has been queued for readback.
    final_queued: bool,
    /// The whole-map camera has been installed on the first in-game frame.
    full_map_framed: bool,
    /// Live SFX and music pulled off the game's own mixers, when available.
    audio: Option<ReplayAudioCapture>,
    /// Raw f32le PCM written once the render finishes, then muxed by ffmpeg.
    audio_pcm: Option<PathBuf>,
}

impl ReplayVideoSession {
    pub(crate) fn new(request: ReplayVideoRequest) -> Self {
        Self {
            request,
            encoder: None,
            outcome: None,
            advanced: 0,
            encoded: 0,
            clock_ms: 0,
            tick_hz: 0,
            every: 1,
            fps: 1,
            capture_due: false,
            final_queued: false,
            full_map_framed: false,
            audio: None,
            audio_pcm: None,
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.request.width, self.request.height)
    }

    pub(crate) fn prepare_state(&mut self, state: &mut AppState) -> Result<()> {
        ensure!(
            state.platform.window.is_visible() == Some(false),
            "replay video window is not observably hidden"
        );
        let output = state.renderer.gpu.config();
        ensure!(
            output.width == self.request.width && output.height == self.request.height,
            "video surface is {}x{}, expected {}x{}",
            output.width,
            output.height,
            self.request.width,
            self.request.height
        );
        ensure!(
            output.usage.contains(wgpu::TextureUsages::COPY_SRC),
            "video swapchain lacks COPY_SRC readback usage"
        );
        let hz = self.request.replay.header.tick_hz;
        ensure!(
            (1..=1000).contains(&hz),
            "replay tick rate {hz} is out of range"
        );
        self.tick_hz = hz;
        self.every = self.request.every;
        self.fps = output_fps(hz, self.every)?;

        let startup = self.request.replay.standalone_startup()?;
        let loading = crate::app::loading::pump::LoadingRequest::replay(
            startup,
            self.request.map_beside.as_deref(),
        )?;
        state.match_state.match_diagnostics.begin_playback(
            Arc::clone(&self.request.replay),
            None,
            self.request.replay_sha256.clone(),
        );
        crate::app::loading::pump::begin_loading(state, loading);
        state.match_state.input.zoom_level = 1.0;
        state.match_state.input.zoom_target = 1.0;
        state
            .renderer
            .video
            .hide(self.request.hide_ui, self.request.hide_cursor);

        let watermark = ReplayWatermark::new(&self.request.replay_name, self.request.height)?;
        self.encoder = Some(ReplayVideoEncoder::start(
            &self.request.output,
            &self.request.ffmpeg,
            self.request.width,
            self.request.height,
            self.fps,
            watermark,
        )?);

        // Redirect the match's live output from speakers to offline mixers.
        // The service clock is already driven by this session's virtual tick
        // clock, so the PCM pulled below shares the video's timeline.
        let channels = NonZero::new(CHANNELS).context("audio capture channels")?;
        let rate = NonZero::new(SAMPLE_RATE).context("audio capture sample rate")?;
        self.audio = state.audio.capture_for_video(channels, rate);
        if self.audio.is_some() {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let stem = self
                .request
                .output
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("replay-video");
            let pcm = self.request.output.with_file_name(format!(
                ".{stem}.{}.{stamp}.audio.f32le",
                std::process::id()
            ));
            ensure!(
                !pcm.exists(),
                "temporary audio path already exists: {}",
                pcm.display()
            );
            self.audio_pcm = Some(pcm);
        }
        Ok(())
    }

    /// Advance one recorded tick for each rendered frame. The loading screen
    /// is pumped by the ordinary presented-frame boundary, as it is for a
    /// visible replay.
    pub(crate) fn drive_before_render(&mut self, state: &mut AppState) -> Result<()> {
        ensure!(
            self.outcome.is_none(),
            "replay video drove after its outcome"
        );
        match state.frontend.screen {
            GameScreen::Loading => return Ok(()),
            GameScreen::InGame => {}
            GameScreen::MissionResult {
                ref title,
                ref detail,
            } => {
                bail!("replay ended on {title}: {detail}")
            }
            _ => bail!("replay video left Loading before an InGame world was installed"),
        }
        self.capture_due = false;
        if self.request.full_map && !self.full_map_framed {
            // The playfield authority exists only once the map is installed.
            // Asset loading also queues the HD-art zoom ease, which would
            // otherwise pull the whole-map zoom back to 2.0 on this frame.
            state.renderer.hd_art_zoom.keep_match_zoom();
            crate::app::input::camera::frame_whole_tactical_view(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.settings,
            )
            .context("frame the whole map for the replay video")?;
            self.full_map_framed = true;
        }
        let replay_done = self.replay_done(&state.match_state);
        if !replay_done {
            // The ordinary audio pump reads a wall clock. A replay video runs
            // on its recorded tick clock instead; publish it before the pump
            // so event admission and PCM capture share one timeline.
            state.renderer.video.run_audio_at(self.clock_ms);
            crate::app::match_runtime::sim_tick::advance_in_game_runtime(
                state,
                self.clock_ms,
                false,
            );
            self.advanced += 1;
            // Derive the virtual clock from the exact tick count. Adding a
            // truncated whole-millisecond period per tick would drift away
            // from the encoder's timestamps by over a second per match.
            self.clock_ms = self.advanced * 1000 / u64::from(self.tick_hz);
            if let Some(audio) = self.audio.as_mut() {
                audio.pump(self.tick_hz);
            }
            if let Some(error) = state.match_state.match_diagnostics.playback_failure() {
                bail!("replay video playback failed: {error}");
            }
            if self.advanced % u64::from(self.every) == 0 {
                self.capture_due = true;
            }
        } else if !self.final_queued {
            // The last recorded tick may not fall on a sampling boundary.
            // Keep its picture so the video ends on the final game frame.
            self.capture_due = true;
            self.final_queued = true;
        }
        Ok(())
    }

    fn replay_done(&self, match_state: &MatchState) -> bool {
        if match_state.match_diagnostics.playback_failure().is_some() {
            return true;
        }
        let limit = self
            .request
            .max_ticks
            .is_some_and(|limit| self.advanced >= limit);
        limit || !match_state.match_diagnostics.playback_can_advance()
    }

    pub(crate) fn observe_after_render(
        &mut self,
        _platform: &PlatformState,
        _renderer: &RendererState,
        _diag: &DiagnosticsState,
        _frontend: &FrontendState,
        _match_state: &mut MatchState,
        _process_assets: &ProcessAssets,
        _settings: &RetailOptionsProfile,
        _output: &GameRenderOutput,
    ) -> Result<bool> {
        let due = self.capture_due;
        self.capture_due = false;
        Ok(due)
    }

    pub(crate) fn readback_timeout(&self) -> Result<Duration> {
        Ok(crate::render::screenshot::READBACK_TIMEOUT)
    }

    pub(crate) fn complete_after_readback(
        &mut self,
        _platform: &PlatformState,
        _renderer: &RendererState,
        _frontend: &FrontendState,
        match_state: &MatchState,
        _process_assets: &ProcessAssets,
        _settings: &RetailOptionsProfile,
        _format: wgpu::TextureFormat,
        pixels: &[u8],
    ) -> Result<()> {
        let encoder = self
            .encoder
            .as_mut()
            .context("replay video encoder is missing")?;
        encoder.push_frame(pixels)?;
        self.encoded += 1;
        if self.replay_done(match_state) && self.final_queued {
            let runtime = match_state
                .sim_runtime
                .runtime()
                .context("replay video finished without a live runtime")?;
            let verification = match_state
                .match_diagnostics
                .playback_verification(runtime)?;
            if let Some(verified) = &verification {
                log::info!(
                    "Replay video verified {} checkpoints through tick {}, final state {:016x}",
                    verified.checked_hashes,
                    verified.final_tick,
                    verified.final_state_hash
                );
            }
            let audio_frames = self.audio.as_ref().map_or(0, |capture| capture.frames());
            let audio_pcm = if let Some(audio) = self.audio.take() {
                match self.audio_pcm.take() {
                    Some(path) if audio.finish(&path)? => Some(path),
                    _ => None,
                }
            } else {
                None
            };
            let encoder = self
                .encoder
                .take()
                .context("video encoder was already closed")?;
            encoder.finish(audio_pcm.as_deref())?;
            log::info!(
                "Replay video wrote {} frames from {} recorded ticks and {} audio frames to {}",
                self.encoded,
                self.advanced,
                audio_frames,
                self.request.output.display()
            );
            self.outcome = Some(Ok(()));
        }
        Ok(())
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.outcome.is_some()
    }

    pub(crate) fn next_wake_deadline(&self) -> Instant {
        Instant::now()
    }

    pub(crate) fn fail(&mut self, error: impl Display) {
        if self.outcome.is_some() {
            return;
        }
        if let Some(encoder) = self.encoder.take() {
            encoder.abort();
        }
        if let Some(pcm) = self.audio_pcm.take() {
            let _ = std::fs::remove_file(pcm);
        }
        self.outcome = Some(Err(anyhow::anyhow!("{error}")));
    }

    pub(crate) fn take_outcome(&mut self) -> Result<()> {
        self.outcome.take().unwrap_or(Ok(()))
    }

    pub(crate) fn close_requested(&mut self) {
        self.fail("replay video window closed before encoding finished");
    }
}
