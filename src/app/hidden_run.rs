//! The hidden runs the app drives itself, with no player and no window
//! anyone sees: a tactical capture, or a map picture for the setup screens'
//! previews. Both render offscreen at a fixed size, are pumped from
//! `about_to_wait`, get no simulation step from the ordinary frame loop, read
//! back the frames they ask for, and end the process with one outcome.

use std::fmt::Display;

use anyhow::Result;
use winit::dpi::PhysicalSize;

use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::diagnostics::tactical_capture::session::TacticalCaptureSession;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::state::FrontendState;
use crate::app::map_picture::session::MapPictureSession;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::render::GameRenderOutput;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::util::time::{Duration, Instant};

/// A run only a desktop process starts (`crate::entry`'s capture and
/// map-picture launches): a shell capture, or a [`HiddenRun`]. The browser
/// build starts neither, so there it always reports none, which leaves the
/// runs' code out of the browser package.
pub(crate) struct DesktopRun<T>(Option<T>);

/// The browser build: it has no command line to start a desktop run from.
const BROWSER: bool = cfg!(all(
    feature = "wasm",
    target_arch = "wasm32",
    target_os = "unknown"
));

impl<T> DesktopRun<T> {
    pub(crate) const NONE: Self = Self(None);

    pub(crate) fn new(run: T) -> Self {
        Self(Some(run))
    }

    pub(crate) fn as_ref(&self) -> Option<&T> {
        if BROWSER { None } else { self.0.as_ref() }
    }

    pub(crate) fn as_mut(&mut self) -> Option<&mut T> {
        if BROWSER { None } else { self.0.as_mut() }
    }

    pub(crate) fn is_some(&self) -> bool {
        self.as_ref().is_some()
    }

    pub(crate) fn is_none(&self) -> bool {
        self.as_ref().is_none()
    }
}

pub(crate) enum HiddenRun {
    Capture(Box<TacticalCaptureSession>),
    Picture(Box<MapPictureSession>),
    /// Replay a recorded match to an MP4 of the real game picture.
    #[cfg(feature = "video")]
    ReplayVideo(Box<crate::app::diagnostics::replay_video::session::ReplayVideoSession>),
}

impl HiddenRun {
    /// The fixed size of the hidden window's frame.
    pub(crate) fn size(&self) -> (u32, u32) {
        match self {
            Self::Capture(session) => (session.request().width(), session.request().height()),
            Self::Picture(session) => session.size(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.size(),
        }
    }

    /// The Ares setting a capture's `--ares` gives its start, if any.
    pub(crate) fn ares_setting(&self) -> Option<crate::util::ares_launch::AresSetting> {
        match self {
            Self::Capture(session) => session.request().ares_setting(),
            Self::Picture(_) => None,
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => None,
        }
    }

    /// What the run is called in its failure messages.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Capture(_) => "tactical capture",
            Self::Picture(_) => "map picture",
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => "replay video",
        }
    }

    pub(crate) fn prepare_state(&mut self, state: &mut AppState) -> Result<()> {
        match self {
            Self::Capture(session) => session.prepare_state(state),
            Self::Picture(session) => {
                let request = session.prepare(
                    &mut state.platform,
                    &state.config,
                    &state.maps,
                    &mut state.process_assets,
                )?;
                crate::app::loading::pump::begin_loading(state, request);
                state.match_state.input.zoom_level = 1.0;
                state.match_state.input.zoom_target = 1.0;
                Ok(())
            }
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.prepare_state(state),
        }
    }

    pub(crate) fn drive_before_render(&mut self, state: &mut AppState) -> Result<()> {
        match self {
            Self::Capture(session) => session.drive_before_render(state),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.drive_before_render(state),
            Self::Picture(session) => session.drive_before_render(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.settings,
            ),
        }
    }

    /// Whether to read this frame back.
    pub(crate) fn observe_after_render(
        &mut self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        shell_art: &ShellArt,
        frontend: &FrontendState,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        settings: &RetailOptionsProfile,
        output: &GameRenderOutput,
    ) -> Result<bool> {
        match self {
            Self::Capture(session) => session.observe_after_render(
                platform,
                config,
                renderer,
                diag,
                shell_art,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                settings,
                output,
            ),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.observe_after_render(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                settings,
                output,
            ),
            Self::Picture(session) => session.observe_after_render(frontend, match_state, output),
        }
    }

    pub(crate) fn readback_timeout(&self) -> Result<Duration> {
        match self {
            Self::Capture(session) => session.readback_timeout(),
            Self::Picture(session) => session.readback_timeout(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.readback_timeout(),
        }
    }

    /// Take the frame read back; true once the run is over.
    pub(crate) fn complete_after_readback(
        &mut self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        process_assets: &ProcessAssets,
        settings: &RetailOptionsProfile,
        format: wgpu::TextureFormat,
        pixels: &[u8],
    ) -> Result<bool> {
        match self {
            Self::Capture(session) => session
                .complete_after_readback(
                    platform,
                    config,
                    renderer,
                    frontend,
                    match_state,
                    rules,
                    overlay_registry,
                    process_assets,
                    settings,
                    format,
                    pixels,
                )
                .map(|()| true),
            Self::Picture(session) => session.complete_after_readback(
                renderer,
                match_state,
                overlay_registry,
                process_assets,
                format,
                pixels,
            ),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => {
                session.complete_after_readback(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    process_assets,
                    settings,
                    format,
                    pixels,
                )?;
                Ok(session.is_finished())
            }
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        match self {
            Self::Capture(session) => session.is_finished(),
            Self::Picture(session) => session.is_finished(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.is_finished(),
        }
    }

    pub(crate) fn next_wake_deadline(&self) -> Instant {
        match self {
            Self::Capture(session) => session.next_wake_deadline(),
            Self::Picture(session) => session.next_wake_deadline(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.next_wake_deadline(),
        }
    }

    pub(crate) fn fail(&mut self, error: impl Display) {
        match self {
            Self::Capture(session) => session.fail(error),
            Self::Picture(session) => session.fail(error),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.fail(error),
        }
    }

    pub(crate) fn take_outcome(&mut self) -> Result<()> {
        match self {
            Self::Capture(session) => session.take_outcome(),
            Self::Picture(session) => session.take_outcome(),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.take_outcome(),
        }
    }

    pub(crate) fn close_requested(&mut self) {
        match self {
            Self::Capture(session) => {
                session.fail("tactical-capture window closed before bundle completion")
            }
            Self::Picture(session) => session.fail("the map-picture window was closed"),
            #[cfg(feature = "video")]
            Self::ReplayVideo(session) => session.close_requested(),
        }
    }

    /// Whether the surface may take this size; a refused one ends the run.
    pub(crate) fn accepts_size(&mut self, size: PhysicalSize<u32>) -> bool {
        let (width, height) = self.size();
        if size == PhysicalSize::new(width, height) {
            return true;
        }
        let kind = match self {
            Self::Capture(_) => "tactical-capture",
            Self::Picture(_) => "map-picture",
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => "replay-video",
        };
        self.fail(format!(
            "{kind} surface resized to {}x{}, expected {width}x{height}",
            size.width, size.height
        ));
        false
    }

    /// The hidden window gained focus. A capture admits no focus and ends;
    /// a map picture ignores it. True when the run ends.
    pub(crate) fn reject_focus(&mut self) -> bool {
        match self {
            Self::Capture(session) => {
                session.record_focus_violation();
                true
            }
            Self::Picture(_) => false,
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => false,
        }
    }

    /// Input reached the hidden window. It is never dispatched: a capture
    /// counts it as a violation and ends, a map picture drops it. True when
    /// the run ends.
    pub(crate) fn reject_input(&mut self, kind: &str) -> bool {
        match self {
            Self::Capture(session) => {
                session.record_input_violation(kind);
                true
            }
            Self::Picture(_) => false,
            #[cfg(feature = "video")]
            Self::ReplayVideo(_) => false,
        }
    }
}
